// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Mouse and keyboard combination patterns used to bind plot interactions.
//!
//! A pattern names the modifiers that must be held and the gesture it triggers.
//! By default the pattern requires a superset of its modifiers (so `Ctrl+Wheel`
//! still matches when Shift is also held); [`EventPattern::with_exact_modifiers`]
//! requires an exact modifier match instead.

use std::fmt;
use std::ops::{BitOr, BitOrAssign};

/// A bit set of keyboard modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers(u8);

impl Modifiers {
    /// No modifiers held.
    pub const NONE: Self = Self(0);
    /// Shift key.
    pub const SHIFT: Self = Self(1 << 0);
    /// Control key.
    pub const CTRL: Self = Self(1 << 1);
    /// Alt / Option key.
    pub const ALT: Self = Self(1 << 2);
    /// Meta / Command / Super key.
    pub const META: Self = Self(1 << 3);

    /// Raw bit representation.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Builds a modifier set, dropping bits outside the known set.
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & 0x0F)
    }

    /// Whether no modifier is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every modifier in `other` is present in `self`.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Whether at least one modifier in `other` is present in `self`.
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Returns `self` without the modifiers in `other`.
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Union of two modifier sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOr for Modifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for Modifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl fmt::Display for Modifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<&str> = Vec::new();
        if self.contains(Self::CTRL) {
            parts.push("Ctrl");
        }
        if self.contains(Self::ALT) {
            parts.push("Alt");
        }
        if self.contains(Self::SHIFT) {
            parts.push("Shift");
        }
        if self.contains(Self::META) {
            parts.push("Meta");
        }
        if parts.is_empty() {
            write!(f, "None")
        } else {
            write!(f, "{}", parts.join("+"))
        }
    }
}

/// A mouse button identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Primary button.
    Left,
    /// Middle button / wheel click.
    Middle,
    /// Secondary button.
    Right,
    /// Back/auxiliary button.
    Back,
    /// Forward/auxiliary button.
    Forward,
    /// A platform-specific button number.
    Other(u8),
}

/// A mouse action a pattern can match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseAction {
    /// Button pressed.
    Press,
    /// Button released.
    Release,
    /// Double click.
    DoubleClick,
    /// Pointer moved.
    Move,
    /// Wheel turned (see [`InputEvent::Wheel`]).
    Wheel,
}

/// A keyboard action a pattern can match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyAction {
    /// Key pressed.
    Press,
    /// Key released.
    Release,
    /// Auto-repeat while held.
    Repeat,
}

/// A normalized input event consumed by [`EventPattern::matches`].
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    /// A mouse button event.
    Mouse {
        /// Modifiers held during the event.
        modifiers: Modifiers,
        /// Button involved.
        button: MouseButton,
        /// Action performed.
        action: MouseAction,
    },
    /// A wheel event. `delta` is positive when scrolling up/away from the user.
    Wheel {
        /// Modifiers held during the event.
        modifiers: Modifiers,
        /// Signed wheel delta.
        delta: f64,
    },
    /// A key event. `key` uses the host's key name, e.g. `"Space"` or `"S"`.
    Key {
        /// Modifiers held during the event.
        modifiers: Modifiers,
        /// Key name.
        key: String,
        /// Action performed.
        action: KeyAction,
    },
}

/// What gesture a pattern binds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternKind {
    /// A mouse event with an optional specific button.
    Mouse {
        /// Required button, or `None` to accept any button.
        button: Option<MouseButton>,
        /// Required action.
        action: MouseAction,
    },
    /// A wheel event.
    Wheel,
    /// A key event with a required key name.
    Key {
        /// Required key name.
        key: String,
        /// Required key action.
        action: KeyAction,
    },
}

/// A mouse/keyboard combination pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPattern {
    /// Modifiers the event must carry.
    pub modifiers: Modifiers,
    /// When `true` the event's modifiers must equal [`Self::modifiers`] exactly.
    pub exact_modifiers: bool,
    /// The gesture being bound.
    pub kind: PatternKind,
}

impl EventPattern {
    /// Creates a pattern with no required modifiers and subset modifier matching.
    pub fn new(kind: PatternKind) -> Self {
        Self { modifiers: Modifiers::NONE, exact_modifiers: false, kind }
    }

    /// Pattern for a mouse button press.
    pub fn mouse_press(button: MouseButton) -> Self {
        Self::new(PatternKind::Mouse { button: Some(button), action: MouseAction::Press })
    }

    /// Pattern for a mouse button release.
    pub fn mouse_release(button: MouseButton) -> Self {
        Self::new(PatternKind::Mouse { button: Some(button), action: MouseAction::Release })
    }

    /// Pattern for a mouse double click.
    pub fn double_click(button: MouseButton) -> Self {
        Self::new(PatternKind::Mouse { button: Some(button), action: MouseAction::DoubleClick })
    }

    /// Pattern for any mouse move regardless of button.
    pub fn mouse_move() -> Self {
        Self::new(PatternKind::Mouse { button: None, action: MouseAction::Move })
    }

    /// Pattern for the mouse wheel.
    pub fn wheel() -> Self {
        Self::new(PatternKind::Wheel)
    }

    /// Pattern for a key press.
    pub fn key_press(key: impl Into<String>) -> Self {
        Self::new(PatternKind::Key { key: key.into(), action: KeyAction::Press })
    }

    /// Pattern for a key release.
    pub fn key_release(key: impl Into<String>) -> Self {
        Self::new(PatternKind::Key { key: key.into(), action: KeyAction::Release })
    }

    /// Pattern for key auto-repeat.
    pub fn key_repeat(key: impl Into<String>) -> Self {
        Self::new(PatternKind::Key { key: key.into(), action: KeyAction::Repeat })
    }

    /// Requires at least these modifiers (additional modifiers are still accepted).
    pub fn with_modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self.exact_modifiers = false;
        self
    }

    /// Requires exactly these modifiers.
    pub fn with_exact_modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self.exact_modifiers = true;
        self
    }

    /// Whether `event` satisfies this pattern.
    pub fn matches(&self, event: &InputEvent) -> bool {
        let event_modifiers = match event {
            InputEvent::Mouse { modifiers, .. }
            | InputEvent::Wheel { modifiers, .. }
            | InputEvent::Key { modifiers, .. } => *modifiers,
        };
        let modifiers_match = if self.exact_modifiers {
            event_modifiers == self.modifiers
        } else {
            event_modifiers.contains(self.modifiers)
        };
        if !modifiers_match {
            return false;
        }
        match (&self.kind, event) {
            (
                PatternKind::Mouse { button, action },
                InputEvent::Mouse { button: event_button, action: event_action, .. },
            ) => {
                button.is_none_or(|required| required == *event_button) && *action == *event_action
            }
            (PatternKind::Wheel, InputEvent::Wheel { .. }) => true,
            (
                PatternKind::Key { key, action },
                InputEvent::Key { key: event_key, action: event_action, .. },
            ) => key == event_key && action == event_action,
            _ => false,
        }
    }
}

impl fmt::Display for EventPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.modifiers.is_empty() {
            write!(f, "{}", self.modifiers)?;
            if !self.exact_modifiers {
                write!(f, "*")?;
            }
            write!(f, "+")?;
        }
        match &self.kind {
            PatternKind::Mouse { button, action } => {
                if let Some(button) = button {
                    write!(f, "{:?}+", button)?;
                }
                write!(f, "{:?}", action)
            }
            PatternKind::Wheel => write!(f, "Wheel"),
            PatternKind::Key { key, action } => write!(f, "{}:{:?}", key, action),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse(modifiers: Modifiers, button: MouseButton, action: MouseAction) -> InputEvent {
        InputEvent::Mouse { modifiers, button, action }
    }

    #[test]
    fn modifiers_combine_and_query() {
        let combined = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(combined.bits(), Modifiers::CTRL.bits() | Modifiers::SHIFT.bits());
        assert!(combined.contains(Modifiers::CTRL));
        assert!(combined.contains(Modifiers::SHIFT));
        assert!(!combined.contains(Modifiers::ALT));
        assert!(combined.intersects(Modifiers::SHIFT));
        assert!(!combined.intersects(Modifiers::META));
        assert_eq!(combined.without(Modifiers::CTRL), Modifiers::SHIFT);
        assert_eq!(Modifiers::from_bits_truncate(0xFF).bits(), 0x0F);
        assert!(Modifiers::NONE.is_empty());
        assert_eq!(format!("{combined}"), "Ctrl+Shift");
        assert_eq!(format!("{}", Modifiers::NONE), "None");
    }

    #[test]
    fn mouse_press_pattern_requires_button_and_action() {
        let pattern = EventPattern::mouse_press(MouseButton::Left);
        assert!(pattern.matches(&mouse(Modifiers::NONE, MouseButton::Left, MouseAction::Press)));
        assert!(!pattern.matches(&mouse(Modifiers::NONE, MouseButton::Right, MouseAction::Press)));
        assert!(!pattern.matches(&mouse(Modifiers::NONE, MouseButton::Left, MouseAction::Release)));
    }

    #[test]
    fn mouse_move_accepts_any_button() {
        let pattern = EventPattern::mouse_move();
        assert!(pattern.matches(&mouse(Modifiers::SHIFT, MouseButton::Right, MouseAction::Move)));
        assert!(!pattern.matches(&mouse(Modifiers::NONE, MouseButton::Left, MouseAction::Press)));
    }

    #[test]
    fn wheel_pattern_matches_only_wheel_events() {
        let pattern = EventPattern::wheel().with_modifiers(Modifiers::CTRL);
        let wheel_event = InputEvent::Wheel { modifiers: Modifiers::CTRL, delta: 1.0 };
        let wheel_with_shift =
            InputEvent::Wheel { modifiers: Modifiers::CTRL | Modifiers::SHIFT, delta: -1.0 };
        assert!(pattern.matches(&wheel_event));
        assert!(pattern.matches(&wheel_with_shift), "subset matching allows extra modifiers");
        assert!(!pattern.matches(&mouse(Modifiers::CTRL, MouseButton::Left, MouseAction::Press)));
        assert!(!EventPattern::wheel().with_modifiers(Modifiers::ALT).matches(&wheel_event));
    }

    #[test]
    fn key_patterns_match_name_and_action() {
        let press = EventPattern::key_press("S").with_modifiers(Modifiers::CTRL);
        let event = InputEvent::Key {
            modifiers: Modifiers::CTRL,
            key: "S".to_string(),
            action: KeyAction::Press,
        };
        assert!(press.matches(&event));
        let release_event = InputEvent::Key {
            modifiers: Modifiers::CTRL,
            key: "S".to_string(),
            action: KeyAction::Release,
        };
        assert!(!press.matches(&release_event));
        assert!(EventPattern::key_release("S").matches(&release_event));
        assert!(!EventPattern::key_press("A").matches(&event));
    }

    #[test]
    fn exact_modifier_matching_rejects_extra_keys() {
        let exact =
            EventPattern::mouse_press(MouseButton::Left).with_exact_modifiers(Modifiers::CTRL);
        assert!(exact.matches(&mouse(Modifiers::CTRL, MouseButton::Left, MouseAction::Press)));
        assert!(!exact.matches(&mouse(
            Modifiers::CTRL | Modifiers::SHIFT,
            MouseButton::Left,
            MouseAction::Press
        )));
        assert!(!exact.matches(&mouse(Modifiers::NONE, MouseButton::Left, MouseAction::Press)));
    }

    #[test]
    fn pattern_display_is_readable() {
        let pattern =
            EventPattern::key_press("Z").with_exact_modifiers(Modifiers::CTRL | Modifiers::ALT);
        assert_eq!(format!("{pattern}"), "Ctrl+Alt+Z:Press");
        assert_eq!(format!("{}", EventPattern::wheel()), "Wheel");
    }
}
