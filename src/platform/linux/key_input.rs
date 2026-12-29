// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use gtk::gdk;

/// The printable character `event` committed, if any.
///
/// Callers deliver the character through the pooled text-input entry (G-606) and so never build
/// an owned `String` for it.
pub(crate) fn printable_char(event: &gdk::EventKey) -> Option<char> {
    // A control chord is a command, not content. Without this test `Ctrl+C` produced the
    // printable `c` and a field inserted it instead of copying: the keyval is `c` whether or not
    // Control is held, so the modifier state is the only thing that can tell the two apart.
    let state = event.state();
    if state.intersects(
        gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::MOD1_MASK
            | gdk::ModifierType::SUPER_MASK,
    ) {
        return None;
    }
    let ch = event.keyval().to_unicode()?;
    if ch.is_control() {
        return None;
    }
    Some(ch)
}

/// Translates GTK modifier state into the widget-layer bitfield.
///
/// The widget-layer convention is shift = 1, control = 2, alt = 4,
/// meta/command = 8 (see `Modifiers::from_event_bits`). GTK reports the Super
/// (Windows/Command) key as `SUPER_MASK`, which maps to bit 3.
///
/// The key-event form is a thin wrapper over [`modifier_state_bits`] so a pointer press
/// and a key press report the same bitfield for the same held keys: a `Shift` click has
/// to be distinguishable from a plain one, or extended selection cannot work.
pub(crate) fn modifier_bits(event: &gdk::EventKey) -> u32 {
    modifier_state_bits(event.state())
}

/// Translates a GTK [`gdk::ModifierType`] state into the widget-layer bitfield.
pub(crate) fn modifier_state_bits(state: gdk::ModifierType) -> u32 {
    // Widget-layer bits (see `Modifiers::from_event_bits`).
    const WIDGET_SHIFT: u32 = 1;
    const WIDGET_CONTROL: u32 = 2;
    const WIDGET_ALT: u32 = 4;
    const WIDGET_META: u32 = 8;
    let mut bits = 0u32;
    if state.contains(gdk::ModifierType::SHIFT_MASK) {
        bits |= WIDGET_SHIFT;
    }
    if state.contains(gdk::ModifierType::CONTROL_MASK) {
        bits |= WIDGET_CONTROL;
    }
    if state.contains(gdk::ModifierType::MOD1_MASK) {
        bits |= WIDGET_ALT;
    }
    if state.contains(gdk::ModifierType::SUPER_MASK) {
        bits |= WIDGET_META;
    }
    bits
}

/// Whether any pointer button is held during a motion event.
///
/// GTK reports `GDK_MOTION_NOTIFY` for both a hover and a drag; the button mask in
/// the event's state is the only thing that tells them apart. The distinction matters
/// for repainting: a drag moves the control under the pointer, so every sample owes a
/// frame, while a hover that stayed over the same control changed nothing on screen and
/// repainting the whole area for it made pointer motion over a large window cost a
/// software frame per sample.
#[cfg(not(alloc_frugal))]
pub(crate) fn pointer_button_down(state: gdk::ModifierType) -> bool {
    state.intersects(
        gdk::ModifierType::BUTTON1_MASK
            | gdk::ModifierType::BUTTON2_MASK
            | gdk::ModifierType::BUTTON3_MASK
            | gdk::ModifierType::BUTTON4_MASK
            | gdk::ModifierType::BUTTON5_MASK,
    )
}

/// Whether a GDK keyval is Tab, which the library consumes to move focus.
///
/// Kept as a named predicate because the raw keyval (`0xFF09`) is otherwise an
/// unexplained magic number at the call site.
#[cfg(not(alloc_frugal))]
pub(crate) fn gdk_keyval_is_tab(keyval: u32) -> bool {
    keyval == KEY_TAB
}

/// Whether the widget-layer modifier bits describe a control chord.
///
/// Control, Alt and Super are commands rather than content: their keys must reach the
/// control's key handler with a framework key code, not be typed as the bare character.
/// Alt is included because [`printable_char`] already refuses it (on GTK, `Mod1` is the
/// Alt/Meta key and `Alt+letter` is a shortcut, not text).
pub(crate) fn is_control_chord(modifiers: u32) -> bool {
    const WIDGET_CONTROL: u32 = 2;
    const WIDGET_ALT: u32 = 4;
    const WIDGET_META: u32 = 8;
    modifiers & (WIDGET_CONTROL | WIDGET_ALT | WIDGET_META) != 0
}

/// Normalises a GDK keyval to the framework's logical key-code convention.
///
/// # Why this exists
///
/// GDK reports a keyval, not a virtual-key code: Return is `0xFF0D` (65293), Escape
/// `0xFF1B` (65307), Backspace `0xFF08`. The control layer matches `13`/`27`/`8`
/// (see [`crate::event::key_codes`]), so forwarding the raw keyval left Enter and
/// Escape dead in every text control. The mapping lives here, at the platform boundary,
/// so a control does not have to know two conventions (principle #101).
///
/// A printable key is folded to its upper-case ASCII code **only for a control chord**:
/// `Ctrl+A` arrives as keyval `a` (97) but the widget layer matches `65`.
pub(crate) fn logical_key(keyval: u32, control_chord: bool) -> u32 {
    use crate::event::key_codes as keys;

    let named = match keyval {
        KEY_RETURN | KEY_KP_ENTER => keys::ENTER,
        KEY_ESCAPE => keys::ESCAPE,
        KEY_BACKSPACE => keys::BACKSPACE,
        KEY_DELETE => keys::DELETE,
        KEY_LEFT => keys::LEFT,
        KEY_UP => keys::UP,
        KEY_RIGHT => keys::RIGHT,
        KEY_DOWN => keys::DOWN,
        KEY_HOME => keys::HOME,
        KEY_END => keys::END,
        KEY_PAGE_UP => keys::PAGE_UP,
        KEY_PAGE_DOWN => keys::PAGE_DOWN,
        KEY_TAB => keys::TAB,
        KEY_F1 => keys::F1,
        KEY_F2 => keys::F2,
        KEY_F3 => keys::F3,
        KEY_F4 => keys::F4,
        KEY_F5 => keys::F5,
        KEY_F6 => keys::F6,
        KEY_F7 => keys::F7,
        KEY_F8 => keys::F8,
        KEY_F9 => keys::F9,
        KEY_F10 => keys::F10,
        KEY_F11 => keys::F11,
        KEY_F12 => keys::F12,
        _ => 0,
    };
    if named != 0 {
        return named;
    }
    if control_chord {
        if let Some(ch) = char::from_u32(keyval) {
            if let Some(code) = keys::ascii_key_code(ch) {
                return code;
            }
        }
    }
    keyval
}

/// GDK keyvals for the keys the framework names. The values are GDK's documented
/// `GDK_KEY_*` constants; they are spelled here rather than imported because the
/// `gdk` crate exposes them as individual items and the set is small and fixed.
const KEY_RETURN: u32 = 0xFF0D;
const KEY_KP_ENTER: u32 = 0xFF8D;
const KEY_ESCAPE: u32 = 0xFF1B;
const KEY_BACKSPACE: u32 = 0xFF08;
const KEY_DELETE: u32 = 0xFFFF;
const KEY_LEFT: u32 = 0xFF51;
const KEY_UP: u32 = 0xFF52;
const KEY_RIGHT: u32 = 0xFF53;
const KEY_DOWN: u32 = 0xFF54;
const KEY_HOME: u32 = 0xFF50;
const KEY_END: u32 = 0xFF57;
const KEY_PAGE_UP: u32 = 0xFF55;
const KEY_PAGE_DOWN: u32 = 0xFF56;
const KEY_F1: u32 = 0xFFBE;
const KEY_F2: u32 = 0xFFBF;
const KEY_F3: u32 = 0xFFC0;
const KEY_F4: u32 = 0xFFC1;
const KEY_F5: u32 = 0xFFC2;
const KEY_F6: u32 = 0xFFC3;
const KEY_F7: u32 = 0xFFC4;
const KEY_F8: u32 = 0xFFC5;
const KEY_F9: u32 = 0xFFC6;
const KEY_F10: u32 = 0xFFC7;
const KEY_F11: u32 = 0xFFC8;
const KEY_F12: u32 = 0xFFC9;

/// GDK keyval for Tab.
const KEY_TAB: u32 = 0xFF09;
