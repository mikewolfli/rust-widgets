// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use super::command::UndoCommand;
use super::types::*;
use crate::compat::{format, Box, String, VecDeque};

/// Undo/Redo stack with configurable capacity.
pub struct UndoStack {
    undo_stack: VecDeque<Entry>,
    redo_stack: VecDeque<Entry>,
    max_capacity: usize,
    /// Revision of the saved state, or `None` before any save.
    ///
    /// Revisions identify **content**, not stack depth. Depth was wrong twice over: a branch
    /// replacement (`push` → `mark_clean` → `undo` → `push`) and a merge both change the
    /// document without changing the depth, so a depth index reported "clean" for state that
    /// never matched the save. Each [`Entry`] records the revision of the document after it is
    /// applied; the current revision moves with undo/redo and is compared to this value.
    ///
    /// Eviction can leave the saved content *below* the retained stack, at which point no
    /// undo/redo can return to it. That state is recorded in [`Self::saved_reachable`] rather
    /// than by clearing this field, so an unreachable save still reports dirty.
    saved_revision: Option<u64>,
    /// Whether the saved content is still reachable by undo/redo.
    ///
    /// `saved_revision` alone could not express this: clearing it to `None` on eviction made
    /// [`Self::is_clean`] fall back to its "empty stack is clean" rule, so a stack whose save
    /// had just been evicted reported clean the moment it emptied. Keeping the revision and
    /// flagging it unreachable makes the empty-as-clean rule apply only when *no* save was ever
    /// taken, while a save that no longer exists still reads as dirty.
    saved_reachable: bool,
    /// Revision of the empty/base state. Advances as entries are evicted from the bottom.
    base_revision: u64,
    /// Monotonic source of the next revision number.
    next_revision: u64,
    /// Whether the next push must start a new entry instead of merging.
    ///
    /// A control that wants an edit session to be its own undo step (an in-place editor
    /// cancels the whole session as one unit) seals the run at its boundary. Without this,
    /// the first keystroke of the session could fold into the entry on top and the session
    /// would no longer be separable from the edit before it.
    merge_barrier: bool,
}

/// A command on the stack, paired with the document revision it produces.
///
/// The revision is what lets [`UndoStack::is_clean`] recognise "returned to the saved state"
/// after an undo/redo rather than merely "same number of commands": a merge or a branch
/// replacement changes content at the same depth, which a positional index cannot see.
struct Entry {
    command: Box<dyn UndoCommand>,
    after_revision: u64,
}

/// Default number of undo entries retained by [`UndoStack::new`].
///
/// A typing burst is now merged into one entry (I-002), so a document edit costs many fewer
/// entries than it used to; the previous bound of 100 was reached quickly by a single paragraph
/// and evicted history the user still expected. The bound lives here so `new` and its
/// documentation cannot drift, and `with_capacity` remains the explicit override.
pub const DEFAULT_UNDO_CAPACITY: usize = 1000;

impl UndoStack {
    /// Creates a new `UndoStack` with the default capacity ([`DEFAULT_UNDO_CAPACITY`]).
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_UNDO_CAPACITY)
    }

    /// Creates a new `UndoStack` with the specified maximum capacity.
    pub fn with_capacity(max: usize) -> Self {
        UndoStack {
            undo_stack: VecDeque::with_capacity(max.min(128)),
            redo_stack: VecDeque::new(),
            max_capacity: max,
            saved_revision: None,
            saved_reachable: true,
            base_revision: 0,
            next_revision: 1,
            merge_barrier: false,
        }
    }

    /// Push a new command onto the undo stack, clearing the redo stack.
    ///
    /// If the previous command has a compatible merge policy, this will
    /// attempt to merge the new command into the previous one instead of
    /// pushing a separate entry.
    pub fn push(&mut self, command: Box<dyn UndoCommand>) {
        // Try merging with the last command, unless a boundary was declared since the last
        // push. The barrier is one-shot: the command that crosses it is stored separately,
        // and the next push may merge into it normally.
        let may_merge = !self.merge_barrier;
        self.merge_barrier = false;
        if may_merge && self.merge_policy_allows(&*command) {
            if let Some(last) = self.undo_stack.back_mut() {
                if last.command.try_merge(command.as_ref()) {
                    // Merge succeeded: no new entry, but the content changed, so the merged
                    // command gets a fresh revision — it is no longer the saved content even
                    // though the stack depth did not change.
                    self.redo_stack.clear();
                    let revision = self.next_revision;
                    self.next_revision += 1;
                    last.after_revision = revision;
                    return;
                }
            }
        }

        self.redo_stack.clear();

        let revision = self.next_revision;
        self.next_revision += 1;
        self.push_undo_entry(Entry { command, after_revision: revision });
    }

    /// Append to the undo stack, enforcing `max_capacity` and advancing the base revision.
    ///
    /// Shared by [`push`](Self::push) and [`redo`](Self::redo). `redo` used to append with a
    /// bare `Vec::push`, so it bypassed both: with `set_max_capacity` lowered while commands sat
    /// on the redo stack, redoing grew the stack past its own bound (unbounded memory in a
    /// long-lived editor session that re-tunes capacity) and left the saved-state marker pointing
    /// at the wrong entry. Returns `false` when nothing was retained (zero-capacity stacks).
    fn push_undo_entry(&mut self, entry: Entry) -> bool {
        if self.max_capacity == 0 {
            // Zero-capacity stacks retain nothing, but the command still changed the document
            // and must be recorded. Dropping the entry without advancing the content revision
            // left `current_revision` at the saved one, so `mark_clean` → `push` reported clean
            // even though the document had diverged. The revision moves; no entry is stored.
            self.base_revision = entry.after_revision;
            self.invalidate_saved_if_unreachable();
            return false;
        }
        if self.undo_stack.len() >= self.max_capacity {
            if let Some(evicted) = self.undo_stack.pop_front() {
                self.advance_base_past(evicted.after_revision);
            }
        }
        self.undo_stack.push_back(entry);
        true
    }

    /// Undo the most recent command, moving it to the redo stack.
    ///
    /// # Why a failed undo keeps the command
    ///
    /// `command.undo()` is popped first and only pushed onto the redo stack on success. On error
    /// the command was therefore on **neither** stack: the history lost an entry, so the next
    /// `undo()` would skip past it and `redo()` could never bring it back. A partial-failure undo
    /// must not corrupt the history, so the command is put back on the undo stack before the error
    /// is returned — the caller sees the failure and the stack is exactly as it was.
    pub fn undo(&mut self) -> Result<(), String> {
        let mut entry = self.undo_stack.pop_back().ok_or_else(|| {
            format!(
                "nothing to undo: the undo stack is empty ({} redoable command(s) pending); a command must be applied before it can be undone",
                self.redo_stack.len()
            )
        })?;
        match entry.command.undo() {
            Ok(()) => {
                self.redo_stack.push_back(entry);
                Ok(())
            }
            Err(err) => {
                // Restore the command to the top of the undo stack so the history is unchanged.
                self.undo_stack.push_back(entry);
                Err(err)
            }
        }
    }

    /// Redo the most recently undone command, moving it back to the undo stack.
    pub fn redo(&mut self) -> Result<(), String> {
        let mut entry = self.redo_stack.pop_back().ok_or_else(|| {
            format!(
                "nothing to redo: the redo stack is empty ({} undoable command(s) pending); a command must be undone before it can be redone",
                self.undo_stack.len()
            )
        })?;
        match entry.command.redo() {
            Ok(()) => {
                // Through `push_undo_entry`, not a bare push: redoing must not be able to grow the
                // stack past `max_capacity` or desynchronise the saved-state marker. `push`
                // already enforced both; this path did not, so a capacity lowered while the redo
                // stack was populated was silently violated on the way back.
                self.push_undo_entry(entry);
                Ok(())
            }
            Err(err) => {
                // A failed `redo` used to pop the command and drop it on error, losing it from
                // both stacks so it could never be retried. Put it back so the history is
                // unchanged and the command remains retryable — the mirror of `undo`'s recovery.
                self.redo_stack.push_back(entry);
                Err(err)
            }
        }
    }

    /// Declares that the next pushed command must not merge into the entry on top.
    ///
    /// This is the "this is a new edit session" signal: the caller wants the next edit to
    /// be undoable on its own rather than folded into the run that preceded it. The barrier
    /// is consumed by the next [`Self::push`], whether or not that push stores an entry.
    pub fn seal_merge_run(&mut self) {
        self.merge_barrier = true;
    }

    /// Returns `true` if there are commands available to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns `true` if there are commands available to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Returns the number of commands in the undo stack.
    pub fn undo_count(&self) -> usize {
        self.undo_stack.len()
    }

    /// Returns the number of commands in the redo stack.
    pub fn redo_count(&self) -> usize {
        self.redo_stack.len()
    }

    /// Returns the human-readable text of the next command to undo.
    pub fn undo_text(&self) -> Option<String> {
        self.undo_stack.back().map(|e| e.command.description().text)
    }

    /// Returns the human-readable text of the next command to redo.
    pub fn redo_text(&self) -> Option<String> {
        self.redo_stack.back().map(|e| e.command.description().text)
    }

    /// Mark the current state as "clean" (e.g., saved).
    pub fn mark_clean(&mut self) {
        self.saved_revision = Some(self.current_revision());
        self.saved_reachable = true;
    }

    /// Returns `true` if the current state is the "clean" (saved) state.
    ///
    /// A stack with no saved marker is clean only when empty. Once `mark_clean()` has been
    /// called, the stack is clean only when the current **content revision** matches the saved
    /// one — not merely when the stack depth happens to line up, which is what made a branch
    /// replacement and a post-save merge both misreport clean.
    pub fn is_clean(&self) -> bool {
        match self.saved_revision {
            Some(saved) => self.saved_reachable && self.current_revision() == saved,
            // No save was ever taken: only the base state (an empty stack) counts as clean.
            None => self.undo_stack.is_empty(),
        }
    }

    /// Clear all commands from both undo and redo stacks.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.saved_revision = None;
        self.saved_reachable = true;
        self.base_revision = 0;
        self.next_revision = 1;
        self.merge_barrier = false;
    }

    /// Discards the newest undo entries until at most `len` remain.
    ///
    /// The discarded commands are **not** applied: the caller is responsible for the
    /// document's current content (an in-place editor that cancels has already restored its
    /// own copy). The redo stack is cleared, because the discarded entries are the branch
    /// redo would have extended. If the saved state was one of the discarded entries it is
    /// no longer reachable through undo, so the stack reports dirty rather than clean.
    pub fn truncate_undo(&mut self, len: usize) {
        self.redo_stack.clear();
        while self.undo_stack.len() > len {
            let Some(entry) = self.undo_stack.pop_back() else { break };
            if self.saved_revision == Some(entry.after_revision) {
                self.saved_reachable = false;
            }
        }
        self.merge_barrier = false;
    }

    /// Set the maximum capacity, dropping oldest commands if the new limit
    /// is smaller than the current undo stack length.
    pub fn set_max_capacity(&mut self, max: usize) {
        self.max_capacity = max;
        while self.undo_stack.len() > self.max_capacity {
            let Some(evicted) = self.undo_stack.pop_front() else { break };
            self.advance_base_past(evicted.after_revision);
        }
    }

    /// The revision of the document's current state: after the top entry, or the base state
    /// when the stack is empty.
    fn current_revision(&self) -> u64 {
        self.undo_stack.back().map(|e| e.after_revision).unwrap_or(self.base_revision)
    }

    /// Record that the base state has advanced to `revision` because the entry that produced it
    /// was evicted. A saved state below that revision is no longer reachable by undo.
    fn advance_base_past(&mut self, revision: u64) {
        self.base_revision = revision;
        self.invalidate_saved_if_unreachable();
    }

    /// Flag the saved state unreachable when it now sits below the base revision.
    ///
    /// The saved revision is kept (see the field docs); only the reachability flag flips, so
    /// [`Self::is_clean`] reports dirty instead of falling back to the empty-stack rule.
    fn invalidate_saved_if_unreachable(&mut self) {
        if let Some(saved) = self.saved_revision {
            if saved < self.base_revision {
                self.saved_reachable = false;
            }
        }
    }

    /// Check whether the command's merge policy tells us to attempt merging.
    fn merge_policy_allows(&self, command: &dyn UndoCommand) -> bool {
        if self.undo_stack.is_empty() {
            return false;
        }
        command.merge_policy() == MergePolicy::WithPrevious
    }
}

crate::impl_default_via_new!(UndoStack);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::{Box, MiniToString};
    use std::time::SystemTime;

    // ── Test helpers ──

    /// Monotonic command-id source for the test fixtures.
    ///
    /// This used to be a `static mut NEXT_ID: u64` incremented inside an
    /// `unsafe` block. Rust's test harness runs tests on multiple threads, so
    /// that was a genuine data race (and `static mut` is a hard error in Rust
    /// 2024). An atomic gives the same unique-id behaviour without `unsafe`.
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn next_command_id() -> CommandId {
        CommandId(NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }

    /// A basic command that does NOT merge. Used for most tests.
    struct TextCommand {
        id: CommandId,
        text: String,
        applied: String,
    }

    impl TextCommand {
        fn new(text: &str, initial: &str) -> Self {
            let id = next_command_id();
            TextCommand { id, text: text.to_string(), applied: initial.to_string() }
        }
    }

    impl UndoCommand for TextCommand {
        fn id(&self) -> CommandId {
            self.id
        }

        fn description(&self) -> CommandDescription {
            CommandDescription {
                text: format!("Edit: {}", self.text),
                timestamp_ms: SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
                command_type: "TextCommand",
            }
        }

        fn execute(&mut self) -> Result<(), String> {
            self.applied.push_str(&self.text);
            Ok(())
        }

        fn undo(&mut self) -> Result<(), String> {
            let len = self.applied.len();
            let remove_len = self.text.len();
            if remove_len > len {
                return Err(format!(
                    "cannot undo appending {} byte(s): only {} byte(s) are applied",
                    remove_len, len
                ));
            }
            self.applied.truncate(len - remove_len);
            Ok(())
        }

        fn merge_policy(&self) -> MergePolicy {
            MergePolicy::Never
        }
    }

    /// A command that supports merging with previous. Used for merge tests.
    struct MergeableTextCommand {
        id: CommandId,
        text: String,
        applied: String,
    }

    impl MergeableTextCommand {
        fn new(text: &str, initial: &str) -> Self {
            let id = next_command_id();
            MergeableTextCommand { id, text: text.to_string(), applied: initial.to_string() }
        }
    }

    impl UndoCommand for MergeableTextCommand {
        fn id(&self) -> CommandId {
            self.id
        }

        fn description(&self) -> CommandDescription {
            CommandDescription {
                text: format!("Edit: {}", self.text),
                timestamp_ms: SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
                command_type: "TextCommand",
            }
        }

        fn execute(&mut self) -> Result<(), String> {
            self.applied.push_str(&self.text);
            Ok(())
        }

        fn undo(&mut self) -> Result<(), String> {
            let len = self.applied.len();
            let remove_len = self.text.len();
            if remove_len > len {
                return Err(format!(
                    "cannot undo appending {} byte(s): only {} byte(s) are applied",
                    remove_len, len
                ));
            }
            self.applied.truncate(len - remove_len);
            Ok(())
        }

        fn merge_policy(&self) -> MergePolicy {
            MergePolicy::WithPrevious
        }

        fn try_merge(&mut self, previous: &dyn UndoCommand) -> bool {
            if previous.description().command_type != "TextCommand" {
                return false;
            }
            // Combine text and applied state so undoing once undoes the merged operation.
            let prev_action = previous.description().text.replacen("Edit: ", "", 1);
            self.text.push_str(&prev_action);
            self.applied.push_str(&prev_action);
            true
        }
    }

    /// A command whose `redo` fails once, then succeeds, for testing redo-failure recovery.
    struct FlakyRedoCommand {
        id: CommandId,
        text: String,
        applied: String,
        attempts: std::cell::Cell<u32>,
    }

    impl FlakyRedoCommand {
        fn new(text: &str, initial: &str) -> Self {
            FlakyRedoCommand {
                id: next_command_id(),
                text: text.to_string(),
                applied: initial.to_string(),
                attempts: std::cell::Cell::new(0),
            }
        }
    }

    impl UndoCommand for FlakyRedoCommand {
        fn id(&self) -> CommandId {
            self.id
        }

        fn description(&self) -> CommandDescription {
            CommandDescription {
                text: format!("Edit: {}", self.text),
                timestamp_ms: SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
                command_type: "FlakyRedoCommand",
            }
        }

        fn execute(&mut self) -> Result<(), String> {
            self.applied.push_str(&self.text);
            Ok(())
        }

        fn undo(&mut self) -> Result<(), String> {
            let len = self.applied.len();
            let remove_len = self.text.len();
            if remove_len > len {
                return Err(format!(
                    "cannot undo appending {} byte(s): only {} byte(s) are applied",
                    remove_len, len
                ));
            }
            self.applied.truncate(len - remove_len);
            Ok(())
        }

        fn redo(&mut self) -> Result<(), String> {
            let n = self.attempts.get();
            self.attempts.set(n + 1);
            if n == 0 {
                return Err("first redo fails".to_string());
            }
            self.applied.push_str(&self.text);
            Ok(())
        }

        fn merge_policy(&self) -> MergePolicy {
            MergePolicy::Never
        }
    }

    // ── Tests ──

    #[test]
    fn test_push_undo_redo() {
        let mut stack = UndoStack::new();
        let mut cmd = TextCommand::new("hello", "");
        cmd.execute().unwrap();

        stack.push(Box::new(cmd));
        assert!(stack.can_undo());
        assert_eq!(stack.undo_count(), 1);
        assert!(!stack.can_redo());

        // Undo
        stack.undo().unwrap();
        assert!(!stack.can_undo());
        assert!(stack.can_redo());

        // Redo
        stack.redo().unwrap();
        assert!(stack.can_undo());
        assert!(!stack.can_redo());
    }

    #[test]
    fn test_multiple_undos() {
        let mut stack = UndoStack::new();

        let mut c1 = TextCommand::new("A", "");
        c1.execute().unwrap();
        stack.push(Box::new(c1));

        let mut c2 = TextCommand::new("B", "");
        c2.execute().unwrap();
        stack.push(Box::new(c2));

        let mut c3 = TextCommand::new("C", "");
        c3.execute().unwrap();
        stack.push(Box::new(c3));

        assert_eq!(stack.undo_count(), 3);

        stack.undo().unwrap();
        stack.undo().unwrap();
        assert_eq!(stack.undo_count(), 1);
        assert_eq!(stack.redo_count(), 2);

        stack.redo().unwrap();
        assert_eq!(stack.undo_count(), 2);
        assert_eq!(stack.redo_count(), 1);
    }

    /// A failed `undo()` must leave the history exactly as it was.
    ///
    /// Pins the defect: `undo` popped the command and only pushed it onto the redo stack on
    /// success, so a command whose `undo()` returned `Err` landed on **neither** stack -- the
    /// next `undo()` skipped past it and `redo()` could never restore it. A `TextCommand` whose
    /// applied text is shorter than what it means to remove makes `undo()` fail.
    #[test]
    fn a_failed_undo_keeps_the_command_on_the_stack() {
        let mut stack = UndoStack::new();

        // `undo` removes `text.len()` bytes, so applying "abc" but asking to remove "abcdef"
        // (via a longer `text`) makes `undo()` fail.
        let mut bad = TextCommand::new("abcdef", "abc");
        // Do NOT execute: applied is "abc" (3 bytes) and undo wants to remove 6.
        let _ = &mut bad;
        stack.push(Box::new(bad));
        stack.push({
            let mut good = TextCommand::new("ok", "");
            good.execute().unwrap();
            Box::new(good)
        });

        assert_eq!(stack.undo_count(), 2);

        // Undo the good command, then the bad one: the bad undo fails.
        stack.undo().expect("the good command undoes");
        let err = stack.undo().expect_err("the command whose undo fails must report the error");
        assert!(err.contains("cannot undo"), "the error is the command's own: {err}");

        // The failed command must still be undoable, and nothing must have reached the redo stack.
        assert!(stack.can_undo(), "the failed command must remain on the undo stack");
        assert_eq!(stack.undo_count(), 1, "exactly the failed command is left");
        assert_eq!(stack.redo_count(), 1, "only the successful undo moved to redo");
    }

    #[test]
    fn test_redo_cleared_on_new_push() {
        let mut stack = UndoStack::new();

        let mut c1 = TextCommand::new("X", "");
        c1.execute().unwrap();
        stack.push(Box::new(c1));

        stack.undo().unwrap();
        assert!(stack.can_redo());

        // New push after undo should clear redo stack.
        let mut c2 = TextCommand::new("Y", "");
        c2.execute().unwrap();
        stack.push(Box::new(c2));

        assert!(!stack.can_redo());
        assert_eq!(stack.undo_count(), 1);
    }

    #[test]
    fn test_capacity_limit() {
        let mut stack = UndoStack::with_capacity(3);

        for i in 0..5 {
            let mut cmd = TextCommand::new(&i.to_string(), "");
            cmd.execute().unwrap();
            stack.push(Box::new(cmd));
        }

        // Only the 3 most recent should remain.
        assert_eq!(stack.undo_count(), 3);
    }

    #[test]
    fn test_mark_clean() {
        let mut stack = UndoStack::new();
        assert!(stack.is_clean(), "Empty stack should be clean");

        let mut c1 = TextCommand::new("A", "");
        c1.execute().unwrap();
        stack.push(Box::new(c1));

        assert!(!stack.is_clean(), "After push, should not be clean");

        stack.mark_clean();
        assert!(stack.is_clean(), "After mark_clean, should be clean");

        stack.undo().unwrap();
        assert!(!stack.is_clean(), "After undo, should not be clean");

        stack.redo().unwrap();
        assert!(stack.is_clean(), "After redo back, should be clean again");
    }

    #[test]
    fn test_merge_policy() {
        let mut stack = UndoStack::new();

        let mut c1 = MergeableTextCommand::new("A", "");
        c1.execute().unwrap();
        stack.push(Box::new(c1));

        let mut c2 = MergeableTextCommand::new("B", "");
        c2.execute().unwrap();
        stack.push(Box::new(c2));

        // After merge, there should be only one command in the stack.
        assert_eq!(stack.undo_count(), 1, "Commands should have merged");

        // Undoing the merged command should undo both A and B.
        stack.undo().unwrap();
        assert!(!stack.can_undo());
    }

    #[test]
    fn test_command_descriptions() {
        let mut stack = UndoStack::new();

        let mut cmd = TextCommand::new("Insert Hello", "");
        cmd.execute().unwrap();
        stack.push(Box::new(cmd));

        let undo_text = stack.undo_text();
        assert!(undo_text.is_some());

        let text = undo_text.unwrap();
        assert!(
            text.contains("Insert Hello"),
            "Description should contain action text, got: {}",
            text
        );

        stack.undo().unwrap();
        let redo_text = stack.redo_text();
        assert!(redo_text.is_some());
        assert!(redo_text.unwrap().contains("Insert Hello"));
    }

    #[test]
    fn test_clear() {
        let mut stack = UndoStack::new();

        let mut c1 = TextCommand::new("A", "");
        c1.execute().unwrap();
        stack.push(Box::new(c1));

        let mut c2 = TextCommand::new("B", "");
        c2.execute().unwrap();
        stack.push(Box::new(c2));

        stack.mark_clean();

        stack.undo().unwrap();

        stack.clear();
        assert!(!stack.can_undo());
        assert!(!stack.can_redo());
        assert_eq!(stack.undo_count(), 0);
        assert_eq!(stack.redo_count(), 0);
        assert!(stack.is_clean(), "After clear, stack should be clean");
    }

    #[test]
    fn test_undo_on_empty_stack_fails() {
        let mut stack = UndoStack::new();
        let result = stack.undo();
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("nothing to undo") && err.contains("empty"), "{err}");
    }

    #[test]
    fn test_redo_on_empty_stack_fails() {
        let mut stack = UndoStack::new();
        let result = stack.redo();
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("nothing to redo") && err.contains("empty"), "{err}");
    }

    #[test]
    fn test_set_max_capacity_drops_oldest() {
        let mut stack = UndoStack::with_capacity(10);

        for i in 0..5 {
            let mut cmd = TextCommand::new(&i.to_string(), "");
            cmd.execute().unwrap();
            stack.push(Box::new(cmd));
        }

        assert_eq!(stack.undo_count(), 5);

        stack.set_max_capacity(2);
        assert_eq!(stack.undo_count(), 2);
    }

    #[test]
    fn test_default_impl() {
        let stack: UndoStack = Default::default();
        assert_eq!(stack.undo_count(), 0);
        assert_eq!(stack.redo_count(), 0);
        assert!(stack.is_clean());
    }

    #[test]
    fn test_zero_capacity_push_does_not_panic() {
        let mut stack = UndoStack::with_capacity(0);
        // Regression: pushing onto a zero-capacity stack used to call
        // `Vec::remove(0)` on an empty vector and panic.
        stack.push(Box::new(TextCommand::new("x", "")));
        assert_eq!(stack.undo_count(), 0);
        assert!(stack.undo().is_err());
    }

    #[test]
    fn test_set_max_capacity_zero_clears_and_accepts_pushes() {
        let mut stack = UndoStack::with_capacity(10);
        stack.push(Box::new(TextCommand::new("a", "")));
        stack.push(Box::new(TextCommand::new("b", "")));
        stack.set_max_capacity(0);
        assert_eq!(stack.undo_count(), 0);
        // New pushes are dropped without panicking.
        stack.push(Box::new(TextCommand::new("c", "")));
        assert_eq!(stack.undo_count(), 0);
    }

    /// `redo` must honour `max_capacity` exactly as `push` does.
    ///
    /// It used a bare `Vec::push`, so lowering the capacity while commands sat on the redo
    /// stack and then redoing grew the undo stack past its own bound. The bound is what caps
    /// memory in a long-lived editor session, and `is_clean()` keys off the saved-state
    /// revision, which the same code path advances.
    #[test]
    fn test_redo_respects_max_capacity() {
        let mut stack = UndoStack::with_capacity(10);
        for i in 0..5 {
            let mut cmd = TextCommand::new(&format!("c{i}"), "");
            cmd.execute().unwrap();
            stack.push(Box::new(cmd));
        }
        for _ in 0..3 {
            stack.undo().unwrap();
        }
        assert_eq!(stack.undo_count(), 2);
        assert_eq!(stack.redo_count(), 3);

        // The capacity drops below what the redo path would produce.
        stack.set_max_capacity(2);

        stack.redo().unwrap();
        assert!(
            stack.undo_count() <= 2,
            "redo grew the stack past max_capacity=2: {}",
            stack.undo_count()
        );
        stack.redo().unwrap();
        assert!(
            stack.undo_count() <= 2,
            "redo grew the stack past max_capacity=2: {}",
            stack.undo_count()
        );
    }

    /// Redoing all the way back to the saved state must report `is_clean`.
    ///
    /// The saved-state revision is advanced by capacity eviction; a redo that appended without
    /// the fixup left `is_clean()` unable to identify the state the document was saved at.
    #[test]
    fn test_redo_keeps_clean_index_in_step() {
        let mut stack = UndoStack::with_capacity(8);
        for text in ["a", "b"] {
            let mut cmd = TextCommand::new(text, "");
            cmd.execute().unwrap();
            stack.push(Box::new(cmd));
        }
        stack.mark_clean();
        assert!(stack.is_clean());

        let mut cmd = TextCommand::new("c", "");
        cmd.execute().unwrap();
        stack.push(Box::new(cmd));
        assert!(!stack.is_clean());

        stack.undo().unwrap();
        assert!(stack.is_clean(), "undoing back to the saved state must be clean");

        stack.redo().unwrap();
        assert!(!stack.is_clean(), "redoing away from the saved state must be dirty");

        stack.undo().unwrap();
        assert!(stack.is_clean(), "undo must return to the saved state again");
    }

    /// A failed `redo` must leave the history unchanged and the command retryable.
    ///
    /// `redo` used to pop the command first and only push it onto the undo stack on success,
    /// so a command whose `redo()` returned `Err` landed on **neither** stack — it could never
    /// be retried. The mirror of `a_failed_undo_keeps_the_command_on_the_stack`.
    #[test]
    fn a_failed_redo_keeps_the_command_retryable() {
        let mut stack = UndoStack::new();

        let mut cmd = FlakyRedoCommand::new("x", "");
        cmd.execute().unwrap();
        stack.push(Box::new(cmd));

        assert_eq!(stack.undo_count(), 1);
        assert_eq!(stack.redo_count(), 0);

        stack.undo().unwrap();
        assert_eq!(stack.undo_count(), 0);
        assert_eq!(stack.redo_count(), 1);

        // The first redo fails: the command must stay on the redo stack, untouched.
        let err = stack.redo().expect_err("the first redo must fail");
        assert!(err.contains("first redo fails"), "the error is the command's own: {err}");
        assert_eq!(stack.undo_count(), 0, "a failed redo must not move the command to undo");
        assert_eq!(stack.redo_count(), 1, "a failed redo must keep the command on redo");
        assert_eq!(
            stack.redo_text().map(|s| s.contains("x")),
            Some(true),
            "the redo order must be unchanged by the failure"
        );

        // The command is still there and can complete on the next attempt.
        stack.redo().expect("the command must be retryable");
        assert_eq!(stack.undo_count(), 1);
        assert_eq!(stack.redo_count(), 0);
    }

    /// Pushing a new command after undoing past the saved state is dirty, not clean.
    ///
    /// Depth used to be the only record of the saved state: `push` → `mark_clean` → `undo` →
    /// `push` reproduced the same depth, so `is_clean()` reported the document clean even though
    /// the new content diverged from the save. The saved state now tracks the content revision,
    /// so a branch replacement is dirty.
    #[test]
    fn a_branch_replacement_after_undo_is_dirty() {
        let mut stack = UndoStack::new();

        let mut a = TextCommand::new("A", "");
        a.execute().unwrap();
        stack.push(Box::new(a));
        stack.mark_clean();
        assert!(stack.is_clean());

        stack.undo().unwrap();
        assert!(!stack.is_clean(), "undoing away from the saved state must be dirty");

        let mut b = TextCommand::new("B", "");
        b.execute().unwrap();
        stack.push(Box::new(b));

        // Same depth as the saved state, but different content: the saved state sat on the redo
        // stack and was cleared by this push.
        assert!(!stack.is_clean(), "a new branch after undo must be dirty");
    }

    /// A merge that changes content without changing depth is dirty.
    ///
    /// `push A` → `mark_clean` → `push B` where B merges into A leaves one entry at the same
    /// depth, but the content is no longer what was saved. Depth reported clean; the content
    /// revision reports dirty.
    #[test]
    fn a_merge_after_save_is_dirty() {
        let mut stack = UndoStack::new();

        let mut a = MergeableTextCommand::new("A", "");
        a.execute().unwrap();
        stack.push(Box::new(a));
        stack.mark_clean();
        assert!(stack.is_clean());

        let mut b = MergeableTextCommand::new("B", "");
        b.execute().unwrap();
        stack.push(Box::new(b));

        assert_eq!(stack.undo_count(), 1, "the commands merged into a single entry");
        assert!(!stack.is_clean(), "a merge after save must be dirty");
    }

    /// With history disabled, a push must still mark the document dirty.
    ///
    /// Zero-capacity stacks retain no entries, but the document still changed. The push used to
    /// return after dropping the command without touching `base_revision`, so `mark_clean` → push
    /// left `current_revision` equal to the saved one and `is_clean()` reported clean despite the
    /// edit.
    #[test]
    fn a_zero_capacity_push_still_dirties_the_document() {
        let mut stack = UndoStack::with_capacity(0);
        stack.mark_clean();
        assert!(stack.is_clean(), "the freshly saved empty state is clean");

        let mut cmd = TextCommand::new("x", "");
        cmd.execute().unwrap();
        stack.push(Box::new(cmd));

        assert_eq!(stack.undo_count(), 0, "zero capacity retains nothing");
        assert!(
            !stack.is_clean(),
            "an applied command on a zero-capacity stack must still mark the document dirty"
        );
    }

    /// Shrinking capacity to zero evicts the saved point, which must stay dirty.
    ///
    /// `push` → `mark_clean` → `push` (dirty) → `set_max_capacity(0)` evicts every reachable
    /// entry. Clearing `saved_revision` there made the now-empty stack fall back to the
    /// empty-is-clean rule, so dropping history reported the document as saved though nothing was.
    #[test]
    fn shrinking_capacity_to_zero_keeps_the_document_dirty() {
        let mut stack = UndoStack::with_capacity(1);
        let mut a = TextCommand::new("a", "");
        a.execute().unwrap();
        stack.push(Box::new(a));
        stack.mark_clean();
        assert!(stack.is_clean());

        let mut b = TextCommand::new("b", "");
        b.execute().unwrap();
        stack.push(Box::new(b));
        assert!(!stack.is_clean(), "the second push is not the saved content");

        stack.set_max_capacity(0);
        assert_eq!(stack.undo_count(), 0);
        assert!(
            !stack.is_clean(),
            "evicting the saved point while dirty must not report the empty stack as clean"
        );
    }

    /// Evicting an unreachable saved point leaves the stack dirty, even when the
    /// remaining content happens to match the evicted revision.
    #[test]
    fn evicting_an_unreachable_save_leaves_the_stack_dirty() {
        let mut stack = UndoStack::with_capacity(3);
        let mut a = TextCommand::new("a", "");
        a.execute().unwrap();
        stack.push(Box::new(a));
        stack.mark_clean();

        for text in ["b", "c", "d"] {
            let mut cmd = TextCommand::new(text, "");
            cmd.execute().unwrap();
            stack.push(Box::new(cmd));
        }
        // The saved revision was evicted from the bottom of the stack.
        assert_eq!(stack.undo_count(), 3);
        assert!(!stack.is_clean(), "a save evicted by capacity is no longer reachable");

        // A no-op redo must not change the dirty verdict either.
        assert!(stack.redo().is_err(), "nothing is redoable after the save was evicted");
        assert!(!stack.is_clean(), "the unreachable save must never read as clean");
    }

    /// A genuine `mark_clean` reports clean and survives normal undo/redo.
    #[test]
    fn a_genuine_mark_clean_is_reachable_and_clean() {
        let mut stack = UndoStack::with_capacity(8);
        let mut a = TextCommand::new("a", "");
        a.execute().unwrap();
        stack.push(Box::new(a));

        let mut b = TextCommand::new("b", "");
        b.execute().unwrap();
        stack.push(Box::new(b));
        stack.mark_clean();
        assert!(stack.is_clean(), "mark_clean records the current revision as reachable");

        // Undoing away is dirty; undoing back is clean again.
        stack.undo().unwrap();
        assert!(!stack.is_clean(), "undoing off the saved state is dirty");
        stack.redo().unwrap();
        assert!(stack.is_clean(), "returning to the saved state is clean");
    }

    /// Undo back to a saved state that is still on the stack reports clean, and
    /// the state below it stays dirty.
    #[test]
    fn undo_return_to_saved_reports_clean() {
        let mut stack = UndoStack::with_capacity(8);
        for text in ["a", "b"] {
            let mut cmd = TextCommand::new(text, "");
            cmd.execute().unwrap();
            stack.push(Box::new(cmd));
        }
        stack.mark_clean();
        assert!(stack.is_clean());

        let mut c = TextCommand::new("c", "");
        c.execute().unwrap();
        stack.push(Box::new(c));
        assert!(!stack.is_clean());

        stack.undo().unwrap();
        assert!(stack.is_clean(), "undoing back to the saved revision is clean");

        stack.undo().unwrap();
        assert!(!stack.is_clean(), "undoing past the saved state is dirty");
    }
}
