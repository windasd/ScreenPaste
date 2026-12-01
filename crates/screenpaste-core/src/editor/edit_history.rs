//! A minimal undo/redo stack of reversible edit commands (C# `EditHistory.cs`).
//!
//! A command is a pair of closures over the editor state `Ctx`, which the caller lends to
//! [`EditHistory::undo`] / [`EditHistory::redo`]. The C# `Changed` event is
//! [`EditHistory::version`]: a counter bumped exactly where C# raised it, so the window can
//! refresh its undo/redo buttons when it moves.

use std::fmt;
use std::rc::Rc;

/// One reversible edit: what undoes it and what does it again.
pub struct Command<Ctx> {
    pub undo: Rc<dyn Fn(&mut Ctx)>,
    pub redo: Rc<dyn Fn(&mut Ctx)>,
}

impl<Ctx> Clone for Command<Ctx> {
    fn clone(&self) -> Self {
        Command {
            undo: Rc::clone(&self.undo),
            redo: Rc::clone(&self.redo),
        }
    }
}

impl<Ctx> fmt::Debug for Command<Ctx> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Command")
    }
}

/// What a run of changes merged by [`EditHistory::push_or_merge`] changes: one property of
/// one target (an annotation id, say, and "width").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeKey {
    pub target: u64,
    pub property: &'static str,
}

/// A minimal undo/redo stack of reversible edit commands. Changes recorded with
/// [`EditHistory::push_or_merge`] under one key, one after another, are one undo step: a
/// slider dragged over a selected annotation changes it many times.
pub struct EditHistory<Ctx> {
    undo: Vec<Command<Ctx>>,
    redo: Vec<Command<Ctx>>,
    /// The key the top command may still take changes of.
    merge_key: Option<MergeKey>,
    version: u64,
}

impl<Ctx> Default for EditHistory<Ctx> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Ctx> fmt::Debug for EditHistory<Ctx> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditHistory")
            .field("undo", &self.undo.len())
            .field("redo", &self.redo.len())
            .field("merge_key", &self.merge_key)
            .field("version", &self.version)
            .finish()
    }
}

impl<Ctx> EditHistory<Ctx> {
    pub fn new() -> Self {
        EditHistory {
            undo: Vec::new(),
            redo: Vec::new(),
            merge_key: None,
            version: 0,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Moves on whenever the history changes (C# `Changed`): compare it with the value last
    /// seen to know whether to refresh.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Record an already-applied command.
    pub fn push(&mut self, undo: impl Fn(&mut Ctx) + 'static, redo: impl Fn(&mut Ctx) + 'static) {
        self.merge_key = None;
        self.undo.push(Command {
            undo: Rc::new(undo),
            redo: Rc::new(redo),
        });
        self.redo.clear();
        self.changed();
    }

    /// Record an already-applied change of `key`. Right after another change of the same
    /// key, and before [`EditHistory::seal`], it joins that one: undoing goes back to before
    /// the first, redoing on to after the last.
    pub fn push_or_merge(
        &mut self,
        key: MergeKey,
        undo: impl Fn(&mut Ctx) + 'static,
        redo: impl Fn(&mut Ctx) + 'static,
    ) {
        if self.merge_key.as_ref() == Some(&key) {
            if let Some(top) = self.undo.last_mut() {
                top.redo = Rc::new(redo);
                self.redo.clear();
                self.changed();
                return;
            }
        }
        self.push(undo, redo);
        self.merge_key = Some(key);
    }

    /// The changes so far are one step; the next one starts another (a drag ended).
    pub fn seal(&mut self) {
        self.merge_key = None;
    }

    /// Drop all history (used when returning to the selection step).
    pub fn clear(&mut self) {
        self.merge_key = None;
        self.undo.clear();
        self.redo.clear();
        self.changed();
    }

    pub fn undo(&mut self, ctx: &mut Ctx) {
        self.merge_key = None;
        let Some(cmd) = self.undo.pop() else {
            return;
        };
        (cmd.undo)(ctx);
        self.redo.push(cmd);
        self.changed();
    }

    pub fn redo(&mut self, ctx: &mut Ctx) {
        self.merge_key = None;
        let Some(cmd) = self.redo.pop() else {
            return;
        };
        (cmd.redo)(ctx);
        self.undo.push(cmd);
        self.changed();
    }

    fn changed(&mut self) {
        self.version = self.version.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from EditHistoryTests.cs. The C# tests used string keys; here the property
    // name carries them, on one target.

    fn key(property: &'static str) -> MergeKey {
        MergeKey {
            target: 1,
            property,
        }
    }

    /// A command that sets the value.
    fn set(v: i32) -> impl Fn(&mut i32) + 'static {
        move |now| *now = v
    }

    /// Apply `v` to `value` and record that change of `key`, as the window does.
    fn change(history: &mut EditHistory<i32>, value: &mut i32, key: MergeKey, v: i32) {
        let before = std::mem::replace(value, v);
        history.push_or_merge(key, set(before), set(v));
    }

    #[test]
    fn push_or_merge_joins_changes_of_one_key_into_one_undo_step() {
        let mut history = EditHistory::new();
        let mut value = 0;

        for v in [1, 2, 3] {
            change(&mut history, &mut value, key("width"), v);
        }
        history.undo(&mut value);

        assert_eq!(value, 0); // back to before the first change
        assert!(!history.can_undo());
        history.redo(&mut value);
        assert_eq!(value, 3); // to after the last
    }

    #[test]
    fn seal_starts_a_new_undo_step() {
        let mut history = EditHistory::new();
        let mut value = 0;

        change(&mut history, &mut value, key("width"), 1);
        history.seal();
        change(&mut history, &mut value, key("width"), 2);
        history.undo(&mut value);

        assert_eq!(value, 1);
        assert!(history.can_undo());
    }

    #[test]
    fn another_key_or_another_command_starts_a_new_undo_step() {
        let mut history = EditHistory::new();
        let mut value = 0;

        change(&mut history, &mut value, key("width"), 1);
        change(&mut history, &mut value, key("colour"), 2);
        history.push(|_: &mut i32| {}, |_: &mut i32| {});
        change(&mut history, &mut value, key("colour"), 3);

        history.undo(&mut value);
        assert_eq!(value, 2);
        history.undo(&mut value); // the plain command
        history.undo(&mut value);
        assert_eq!(value, 1);
    }

    #[test]
    fn an_undo_ends_the_merge() {
        let mut history = EditHistory::new();
        let mut value = 0;

        change(&mut history, &mut value, key("width"), 1);
        history.undo(&mut value);
        history.redo(&mut value);
        change(&mut history, &mut value, key("width"), 2);
        history.undo(&mut value);

        assert_eq!(value, 1);
    }

    #[test]
    fn another_target_starts_a_new_undo_step() {
        let mut history = EditHistory::new();
        let mut value = 0;
        let other = MergeKey {
            target: 2,
            property: "width",
        };

        change(&mut history, &mut value, key("width"), 1);
        change(&mut history, &mut value, other, 2);
        history.undo(&mut value);

        assert_eq!(value, 1);
    }

    // Replaces the C# Changed event's subscribers.
    #[test]
    fn version_moves_where_csharp_raised_changed() {
        let mut history: EditHistory<i32> = EditHistory::new();
        let mut value = 0;
        let v0 = history.version();

        history.push_or_merge(key("width"), set(0), set(1));
        let v1 = history.version();
        history.push_or_merge(key("width"), set(1), set(2)); // merged: still a change
        let v2 = history.version();
        history.seal(); // not a change
        let v3 = history.version();
        history.undo(&mut value);
        let v4 = history.version();
        history.undo(&mut value); // nothing to undo: not a change
        let v5 = history.version();
        history.redo(&mut value);
        let v6 = history.version();
        history.clear();
        let v7 = history.version();

        assert!(v1 > v0 && v2 > v1 && v4 > v3 && v6 > v5 && v7 > v6);
        assert_eq!(v3, v2);
        assert_eq!(v5, v4);
        assert_eq!(value, 2);
    }
}
