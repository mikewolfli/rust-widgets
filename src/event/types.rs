// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Event types and handler trait.
use crate::compat::{Box, String, Vec};
use crate::core::{Point, Size};
// `Cow` is what keeps a constant event name from being copied into an owned `String`; see
// `Event::Custom`.
use alloc::borrow::Cow;
/// A unique identifier for a touch contact point (used by `touch` and `holographic` features).
pub type TouchId = u64;

/// The mouse button codes carried by [`Event::MousePress`] and friends.
///
/// These are named because every widget that cares about a *specific* button was
/// comparing against a bare literal (`button == 1`), which made the two facts that
/// matter — "is this the primary button?" and "is this a secondary click that
/// should open a context menu?" — impossible to grep for and easy to mistype.
///
/// The numbering follows the platform convention shared by the desktop backends:
/// 1 is primary, 2 is secondary, 3 is middle.
pub mod mouse_button {
    /// The primary (usually left) button, used for activation.
    pub const PRIMARY: u32 = 1;
    /// The secondary (usually right) button, used to open a context menu.
    pub const SECONDARY: u32 = 2;
    /// The middle button.
    pub const MIDDLE: u32 = 3;
}

/// Why a widget received or lost keyboard focus.
///
/// # Why the reason must travel with the event
///
/// "This widget has focus" and "the user is navigating with the keyboard" are two
/// different facts, and only the second should draw a focus ring. The rule is exactly
/// this distinction: what is drawn as a focus ring is
/// `activeFocus && (reason == Tab | Backtab | Shortcut)`.
///
/// Without the reason, a control can only know *that* it is focused, so it either
/// draws a ring on every click (which looks broken on a mouse-driven desktop) or
/// never draws one (which makes keyboard navigation invisible). Neither is a
/// tuning problem: the information was simply not delivered.
///
/// The variants mirror the standard toolkit `FocusReason` set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FocusReason {
    /// A pointer press moved focus — clicking must not show a focus ring.
    Pointer,
    /// `Tab` moved focus forward; the canonical "the user is on the keyboard" signal.
    #[default]
    Tab,
    /// `Shift+Tab` (or `Backtab`) moved focus backward. Also keyboard navigation,
    /// but some controls animate the ring's entry from the other side.
    BackTab,
    /// A keyboard accelerator or `Shortcut` invoked the widget.
    Shortcut,
    /// The application moved focus itself (dialogs, form focus order, programmatic
    /// `focus_widget`), with no user navigation behind it.
    Programmatic,
}

impl FocusReason {
    /// Whether a control should paint a focus ring for this reason.
    ///
    /// A pointer press is the one reason that must **not**: the pointer already tells
    /// the user where they are, and a ring drawn under the cursor reads as a stuck
    /// highlight. This is the standard rule. This is a method rather than a call site
    /// predicate so the one place that knows the answer is the one place that names
    /// the reasons — a new variant must be classified here, not at each draw site.
    pub fn draws_focus_ring(self) -> bool {
        match self {
            FocusReason::Pointer => false,
            FocusReason::Tab | FocusReason::BackTab | FocusReason::Shortcut => true,
            // Programmatic focus is the application saying "this control is current".
            // Showing the ring reflects what the application asked for, and without it
            // a form that focuses its first field on open would look unfocused.
            FocusReason::Programmatic => true,
        }
    }

    /// Whether this reason came from the keyboard.
    ///
    /// Read by controls that change *how* they respond (a list that scrolls its
    /// selection into view on a keyboard move, but not on a click).
    pub fn is_keyboard(self) -> bool {
        matches!(self, FocusReason::Tab | FocusReason::BackTab | FocusReason::Shortcut)
    }
}

/// Screen orientation enum.
///
/// This is the **event payload** vocabulary: the four states a host reports to the event
/// loop. It is deliberately not the same type as
/// [`crate::platform::ScreenOrientation`], which models the platform's physical device
/// orientation (iOS' four interface orientations) and is consumed by lifecycle queries.
/// The two sets of names differ (`Landscape` vs `LandscapeLeft`/`LandscapeRight`), so they
/// are separate types with separate mappings rather than one enum (principle #49).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenOrientation {
    /// Device in portrait orientation.
    Portrait,
    /// Device in landscape orientation.
    Landscape,
    /// Device in reverse portrait orientation (180° rotated).
    ReversePortrait,
    /// Device in reverse landscape orientation (180° rotated).
    ReverseLandscape,
}

/// Gesture complexity / detection tier classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureClass {
    /// Single-point gesture (tap, long-press, swipe).
    Single,
    /// Multi-point gesture (pinch, rotate).
    Multi,
    /// Holographic/3D gesture (Z-axis detected, gated behind `holographic` feature).
    #[cfg(feature = "holographic")]
    Holographic,
}
/// Event payload variants routed through the event loop.
#[derive(Debug, Clone)]
pub enum Event {
    /// Legacy pointer/button press payload.
    ///
    /// This is a legacy variant kept for backward compatibility.
    /// Use `MousePress` instead.
    MouseDown((Point, u32)),
    /// Legacy pointer/button release payload.
    ///
    /// This is a legacy variant kept for backward compatibility.
    /// Use `MouseRelease` instead.
    MouseUp((Point, u32)),
    /// Legacy pointer move payload.
    ///
    /// This is a legacy variant kept for backward compatibility.
    /// Use `MouseMove` instead.
    MouseMoveLegacy((Point, u32)),
    /// Legacy keyboard press payload.
    ///
    /// This is a legacy variant kept for backward compatibility.
    /// Use `KeyPress` instead.
    KeyDown((u32, u32)),
    /// Legacy keyboard release payload.
    ///
    /// This is a legacy variant kept for backward compatibility.
    /// Use `KeyRelease` instead.
    KeyUp((u32, u32)),
    /// Focus gained, with the reason it moved.
    ///
    /// The reason is part of the payload rather than a separate query because a
    /// control must decide "draw a focus ring?" *while handling the event*, and a
    /// later lookup on a shared focus manager could already describe a different
    /// move. Use [`FocusReason::draws_focus_ring`] rather than matching on the
    /// variants at each draw site.
    FocusGained {
        /// What caused the focus to move to this widget.
        reason: FocusReason,
    },
    /// Legacy focus lost event.
    ///
    /// This is a legacy variant kept for backward compatibility.
    /// Use the `focus_lost` signal on `BaseWidget` instead.
    FocusLost,
    /// Pointer moved inside active surface.
    ///
    /// Sent for every hover motion; it does not imply a button is held. Use
    /// [`Event::PointerMove`] when stylus pressure or tilt is needed.
    MouseMove {
        /// New pointer position, relative to the window origin (not the widget).
        pos: Point,
    },
    /// Pointer/button press.
    ///
    /// The press is not delivered to the widget under the pointer until the
    /// backend has hit-tested it; `pos` is still window-relative.
    MousePress {
        /// Press position, relative to the window origin.
        pos: Point,
        /// Which button was pressed; see [`mouse_button`].
        button: u32,
        /// Keyboard modifiers held during the press, using the same convention as
        /// [`Event::KeyPress`].
        ///
        /// # Why a press carries this
        ///
        /// `Modifiers::SHIFT`/`CTRL` on a press are what selects a *range* or *toggles*
        /// one row — the [`SelectionMode::Extended`](crate::widget::SelectionMode::Extended)
        /// interaction model. Without the field on the event there was no path for the
        /// platform's modifier state to reach a widget at all, so the mode was
        /// unimplementable rather than merely unimplemented. `0` means no modifier, so
        /// the zero value is the plain click.
        modifiers: u32,
    },
    /// Pointer double-click.
    ///
    /// The press that starts the gesture is reported separately as
    /// [`Event::MousePress`], so a handler that acts on both must guard against
    /// firing twice.
    MouseDoubleClick {
        /// Click position, relative to the window origin.
        pos: Point,
        /// Which button was double-clicked; see [`mouse_button`].
        button: u32,
        /// Keyboard modifiers held during the double-click, using the same convention as
        /// [`Event::KeyPress`].
        ///
        /// # Why a double-click carries this
        ///
        /// A double-click is a press pair, and the press that starts it already carries the
        /// modifier state; dropping it here would make an extended-selection double-click
        /// indistinguishable from a plain one. `0` means no modifier held.
        modifiers: u32,
    },
    /// Pointer/button release.
    ///
    /// Every press is expected to be followed by a release, including presses
    /// drained by [`Event::MouseLeave`], so handlers can rely on it to end a drag.
    MouseRelease {
        /// Release position, relative to the window origin.
        pos: Point,
        /// Which button was released; see [`mouse_button`].
        button: u32,
        /// Keyboard modifiers held during the release, using the same convention as
        /// [`Event::KeyPress`].
        ///
        /// # Why a release carries this
        ///
        /// A release that ends a range-select drag must know whether `Shift`/`Ctrl` is still
        /// held: the press that started the drag carried the modifier state, but the user may
        /// have released or pressed a modifier while dragging. Without the field on the event
        /// the ending handler had no way to ask, so it had to remember the press's state and
        /// iterate from a stale value. `0` means no modifier held.
        modifiers: u32,
    },
    /// Pointer entered widget bounds.
    MouseEnter {
        /// Entry position, relative to the window origin.
        pos: Point,
    },
    /// Pointer left widget bounds.
    MouseLeave {
        /// Exit position, relative to the window origin.
        pos: Point,
    },
    /// Keyboard key press.
    KeyPress {
        /// Key code in the framework's convention; see [`crate::shortcut::Key::from_key_code`].
        key: u32,
        /// Modifier bitmask in the framework's convention, where the Meta bit
        /// means the primary accelerator; see
        /// [`crate::shortcut::Modifiers::from_event_bits`].
        modifiers: u32,
    },
    /// Keyboard key release.
    KeyRelease {
        /// Key code, using the same convention as [`Event::KeyPress`].
        key: u32,
        /// Modifier bitmask, using the same convention as [`Event::KeyPress`].
        modifiers: u32,
    },
    /// Text committed by keyboard layout, IME, virtual keyboard, or paste-like input.
    TextInput {
        /// The committed text. Already filtered through the active keyboard
        /// layout, so it is not derivable from a raw key code.
        text: String,
    },
    /// IME preedit/composition text changed without committing to the widget value.
    ImePreedit {
        /// The composition string under construction.
        text: String,
        /// Byte offset of the insertion point within `text`, for anchoring the
        /// candidate window, or `None` when the input method asked for the
        /// composition cursor to be hidden (Wayland text-input-v3 sends
        /// `cursor_begin == cursor_end == -1` for that).
        cursor: Option<usize>,
    },
    /// IME composition committed text to the widget value.
    ImeCommit {
        /// The final, committed text; the matching preedit must be discarded.
        text: String,
    },
    /// Surrounding text the input method asked the control to delete.
    ///
    /// `before` and `after` count UTF-8 bytes immediately outside the selection
    /// (or the collapsed caret when nothing is selected); the selection itself is
    /// excluded and stays selected over the same characters. This is the shape of
    /// Wayland text-input-v3's `delete_surrounding_text`, and it is applied by the
    /// control between discarding the previous preedit and inserting a commit or
    /// new preedit, as the protocol's `done` ordering requires.
    ImeDeleteSurrounding {
        /// Bytes before the selection (or caret) to delete.
        before: usize,
        /// Bytes after the selection (or caret) to delete.
        after: usize,
    },
    /// Repaint request.
    Paint,
    /// Resize notification.
    Resize {
        /// The new content size in logical pixels.
        size: Size,
    },
    /// Timer fired.
    Timer {
        /// Identifier of the timer that fired, as passed when the timer was armed.
        id: u32,
    },
    /// Mouse wheel / scroll event.
    ///
    /// The delta is in wheel notches rather than pixels, and its sign is the
    /// reverse of the platform "scroll amount": a positive `delta.y` means the
    /// content moves down (one notch toward the user). One notch is also the
    /// conventional multiplier for a line scroll, `-delta.y` lines.
    Wheel {
        /// Scroll delta: `y` is vertical (positive = scroll down), `x` is
        /// horizontal (positive = scroll right), both in wheel notches.
        delta: Point,
        /// Modifier bitmask, using the same convention as [`Event::KeyPress`].
        modifiers: u32,
    },
    /// A request to show the context menu at a pointer position.
    ///
    /// The event is delivered **in addition to** the input that caused it, never instead of
    /// it: a secondary-button press still reaches the control as [`Event::MousePress`] (so a
    /// control that starts a selection or opens its own popup keeps doing so), and the runtime
    /// then sends this variant so the control can emit a menu request. A Menu/Application key
    /// press is mapped to this variant by [`crate::event::translator`].
    ///
    /// `pos` is window-relative, matching every other pointer variant.
    ContextMenu {
        /// Position at which the menu should appear, relative to the window origin.
        pos: Point,
    },
    /// Free-form custom event payload.
    Custom {
        /// The event name the sender and receiver agree on.
        ///
        /// A `Cow` rather than an owned `String`: the names this crate posts are `const`s, and
        /// every `Custom` event used to heap-allocate one merely to copy a compile-time string.
        /// A host with a runtime-computed name still passes an owned string; the type says which
        /// case the sender is in, and only the owned case allocates.
        name: Cow<'static, str>,
        /// Opaque payload; the framework does not interpret it.
        payload: Vec<u8>,
    },
    /// One animation frame is due, carrying the request id it was posted for.
    ///
    /// A dedicated variant rather than a `Custom` event named `"animation_frame"` with the id
    /// encoded in an eight-byte payload. That encoding allocated a `String` for the name and a
    /// `Vec<u8>` for the id **on every frame** (60–120 Hz while anything is animating), and it
    /// forced the receiver to decode bytes back into an integer it had just encoded. The id is
    /// carried directly here.
    ///
    /// `crate::event::r#loop::request_animation_frame` is the producer; the loop's dispatch
    /// phase is the consumer. The legacy `Custom` encoding is still *accepted* so a host that
    /// replicates it — or an event captured before this variant existed — keeps working.
    AnimationFrame(u64),
    /// Screen orientation changed (portrait ↔ landscape).
    OrientationChanged {
        /// The orientation now in effect.
        orientation: ScreenOrientation,
    },
    /// Event loop shutdown signal.
    Quit,
    /// The host's window has been asked to close (a close button, a window-manager shortcut,
    /// or a platform terminate request).
    ///
    /// # Why this is an event and not a `Quit`
    ///
    /// [`Event::Quit`] is the loop's **shutdown** signal: the loop has already decided to stop
    /// and the event is the notification. A close request is the opposite — a *proposal* the
    /// application may refuse (unsaved changes, a running job), which is why it must reach the
    /// target's handlers first. A framework with no such variant could only terminate, so an
    /// application could not implement "save before quit".
    WindowCloseRequest,
    // ── Touch / Gesture events (gated behind `touch` feature) ──
    /// Finger touched surface (replaces MouseDown on touch devices).
    #[cfg(feature = "touch")]
    TouchBegin {
        /// Touch position, relative to the window origin.
        pos: Point,
        /// Identifies the finger for the whole contact, so multi-touch streams
        /// can be separated.
        touch_id: TouchId,
    },
    /// Finger lifted from surface (replaces MouseUp on touch devices).
    #[cfg(feature = "touch")]
    TouchEnd {
        /// Touch position, relative to the window origin.
        pos: Point,
        /// The contact identifier reported by the matching [`Event::TouchBegin`].
        touch_id: TouchId,
    },
    /// Finger moved on surface (replaces MouseMove on touch devices).
    #[cfg(feature = "touch")]
    TouchMove {
        /// Current touch position, relative to the window origin.
        pos: Point,
        /// The contact identifier reported by the matching [`Event::TouchBegin`].
        touch_id: TouchId,
    },
    /// Quick tap-and-release gesture (≈ click).
    #[cfg(feature = "touch")]
    Tap {
        /// Tap position, relative to the window origin.
        pos: Point,
    },
    /// Two rapid taps in succession (≈ double-click).
    #[cfg(feature = "touch")]
    DoubleTap {
        /// Position of the second tap, relative to the window origin.
        pos: Point,
    },
    /// Finger held stationary ≥ 500ms.
    #[cfg(feature = "touch")]
    LongPress {
        /// Press position, relative to the window origin.
        pos: Point,
    },
    /// Rapid linear finger motion.
    #[cfg(feature = "touch")]
    Swipe {
        /// Where the swipe started, relative to the window origin.
        start: Point,
        /// Where the swipe ended, relative to the window origin.
        end: Point,
        /// Swipe speed, in logical pixels per second.
        velocity: f32,
    },
    /// Two-finger pinch (scale < 1 = zoom out, > 1 = zoom in).
    #[cfg(feature = "touch")]
    Pinch {
        /// Size ratio against the previous emitted separation: `1.0` means no
        /// change, below `1.0` is a pinch in, above `1.0` a spread out. The
        /// value is **incremental** — each event is relative to the last one
        /// emitted — so a consumer that wants a total multiplies the values it
        /// receives rather than reading one cumulative number.
        scale: f32,
        /// The midpoint between the two touches in window coordinates.
        ///
        /// A pinch that is only a scale cannot place what it zooms: this is the
        /// anchor a map or an image zooms around. Carried on the event rather
        /// than derived by the consumer, because the recogniser is the only
        /// party that has both touch positions at the moment it emits.
        center: Point,
    },
    /// Two-finger rotation in radians.
    #[cfg(feature = "touch")]
    Rotate {
        /// Rotation since the gesture began, in radians; positive is clockwise
        /// in screen space (y grows downward).
        angle: f32,
    },
    /// Finger drag with motion tracking.
    #[cfg(feature = "touch")]
    Drag {
        /// Current finger position, relative to the window origin.
        pos: Point,
        /// The contact identifier reported by the matching [`Event::TouchBegin`].
        touch_id: TouchId,
        /// Movement since the previous drag event, in logical pixels. This is a
        /// per-event step, not an offset from the gesture start.
        delta: Point,
    },
    /// Two-finger tap (≈ right-click equivalent on touchscreens).
    #[cfg(feature = "touch")]
    TwoFingerTap {
        /// Tap position, relative to the window origin.
        pos: Point,
    },
    /// Two-finger swipe (e.g., page navigation with two fingers).
    #[cfg(feature = "touch")]
    TwoFingerSwipe {
        /// Midpoint between the two fingers when the swipe started.
        centroid_start: Point,
        /// Midpoint between the two fingers when the swipe ended.
        centroid_end: Point,
        /// Swipe speed, in logical pixels per second.
        velocity: f32,
    },
    /// Three or more fingers moving together in one direction.
    ///
    /// # Why this is not a `TwoFingerSwipe` with a count
    ///
    /// A two-finger swipe is a distinct, widely-matched gesture (page back/forward, a
    /// trackpad's two-finger scroll). Folding a three-finger gesture into the same variant
    /// would make every existing consumer treat it as that gesture; a separate variant lets a
    /// host opt in to the three-finger meaning without changing what the two-finger one means.
    #[cfg(feature = "touch")]
    MultiFingerSwipe {
        /// How many fingers took part, at least 3.
        fingers: u8,
        /// Midpoint of the contacts when the swipe started.
        centroid_start: Point,
        /// Midpoint of the contacts when the swipe ended.
        centroid_end: Point,
        /// Swipe speed, in logical pixels per second.
        velocity: f32,
    },
    /// Velocity-based fling/flick with vector velocity (vx, vy).
    #[cfg(feature = "touch")]
    Fling {
        /// Position the fling originated from, relative to the window origin; it
        /// does not track the pointer, as the finger has already left.
        pos: Point,
        /// Initial velocity as a vector in logical pixels per second: `x` is
        /// horizontal, `y` vertical (positive `y` is downward).
        velocity: Point,
        /// The contact identifier reported by the matching [`Event::TouchBegin`].
        touch_id: TouchId,
    },
    // ── Holographic / 3D events (BLUE8 P4-5, gated behind `holographic` feature) ──
    /// 3D touch/gesture with depth information (holographic).
    #[cfg(feature = "holographic")]
    HolographicTouch {
        /// Touch position projected onto the interaction plane.
        pos: Point,
        /// Distance along the Z axis in **centimetres**; positive is toward the
        /// user.
        depth: f32,
        /// The contact identifier for the whole gesture.
        touch_id: TouchId,
    },
    // ── Pointer / Stylus events (BLUE11 R8.1) ──
    /// Pointer/stylus press with pressure and tilt.
    PointerPress {
        /// Press position, relative to the window origin.
        pos: Point,
        /// Which button or barrel switch was pressed; see [`mouse_button`].
        button: u32,
        /// Tip pressure in the normalized range `0.0..=1.0`, where `1.0` is the
        /// device maximum. A mouse reports `0.5` on press.
        pressure: f32,
        /// Stylus tilt away from the surface normal about the X axis; `0.0` is
        /// upright. The sign convention is device-specific.
        tilt_x: f32,
        /// Stylus tilt about the Y axis; `0.0` is upright. The sign convention is
        /// device-specific.
        tilt_y: f32,
    },
    /// Pointer/stylus move with pressure and tilt.
    PointerMove {
        /// Current position, relative to the window origin.
        pos: Point,
        /// Tip pressure in the normalized range `0.0..=1.0`; `0.0` while hovering
        /// without contact.
        pressure: f32,
        /// Stylus tilt about the X axis; `0.0` is upright.
        tilt_x: f32,
        /// Stylus tilt about the Y axis; `0.0` is upright.
        tilt_y: f32,
    },
    /// Pointer/stylus release with pressure.
    PointerRelease {
        /// Release position, relative to the window origin.
        pos: Point,
        /// Which button or barrel switch was released; see [`mouse_button`].
        button: u32,
        /// Tip pressure at the moment of release, in the normalized range
        /// `0.0..=1.0`; `0.0` when the tip was already lifted away.
        pressure: f32,
    },
    // ── Gamepad Events (BLUE11 R8.3) ──
    //
    // Removed: `GamepadPress` / `GamepadRelease` / `GamepadAxis` / `GamepadConnected` /
    // `GamepadDisconnected` were declared here, constructed by their own helpers, and
    // otherwise unused — no platform backend produced one, no widget handled one, and no
    // gate covered the family (`tools/check_event_producers.sh` checked gestures only).
    // Five variants with no producer and no consumer are a contract the library does not
    // honour; the scope of this crate is desktop/tablet/mobile UI, and no backend reads a
    // gamepad API. They are removed rather than kept as an aspiration (principle #5).
    // `tools/check_event_variants_have_a_producer.sh` now checks every variant, so the
    // family cannot come back without a producer.
}
impl Event {
    /// Creates a mouse press event with no modifiers held.
    pub fn mouse_press(x: i32, y: i32, button: u32) -> Self {
        Self::MousePress { pos: Point::new(x, y), button, modifiers: 0 }
    }
    /// Creates a mouse press event carrying the modifier state it was made under.
    ///
    /// This is the form the platform backends use: they read the live modifier state
    /// (for example Win32 `GetKeyState`) and pass it through so a widget can tell a
    /// plain click from a `Shift`/`Ctrl` click.
    pub fn mouse_press_with(x: i32, y: i32, button: u32, modifiers: u32) -> Self {
        Self::MousePress { pos: Point::new(x, y), button, modifiers }
    }
    /// Returns the modifier bitmask carried by a pointer event, or `0` for a kind that
    /// carries none.
    ///
    /// Pointers are not the only source of modifiers, and most pointer events do not
    /// carry them; this returns the field when it exists so a handler does not have to
    /// match on the variant just to read it.
    pub fn modifiers(&self) -> u32 {
        match self {
            Self::MousePress { modifiers, .. }
            | Self::KeyPress { modifiers, .. }
            | Self::KeyRelease { modifiers, .. }
            | Self::MouseRelease { modifiers, .. }
            | Self::MouseDoubleClick { modifiers, .. }
            | Self::Wheel { modifiers, .. } => *modifiers,
            _ => 0,
        }
    }

    /// Returns the event's modifiers as the typed [`Modifiers`](crate::shortcut::Modifiers)
    /// set, applying the framework bitmask conversion.
    ///
    /// This is the single typed entry point for event modifiers, so widgets do not have to
    /// spell out the conversion at every call site.
    pub fn modifiers_typed(&self) -> crate::shortcut::Modifiers {
        crate::shortcut::Modifiers::from_event_bits(self.modifiers())
    }

    /// Whether the `KeyPress` currently being delivered is a keyboard auto-repeat (W-204).
    ///
    /// # This is a fact about the stream, not about a detached value
    ///
    /// A platform repeats a held key by sending another `KeyPress` with no `KeyRelease` in
    /// between. The event loop tracks the held keys and scopes the answer around the delivery of
    /// that press, so every node on the capture/target/bubble route sees the same fact. Adding a
    /// field to the `KeyPress` variant would have broken the 553 existing literal
    /// constructions and exhaustive patterns across the crate; the accessor keeps code that does
    /// not care about repeats byte-for-byte unchanged.
    ///
    /// Returns `false` for every other event kind and outside a dispatch (asking a detached
    /// event is meaningless: two copies of the same press can reach different handlers with
    /// different repeat state). Consumers that need the old behaviour simply ignore this.
    pub fn is_key_repeat(&self) -> bool {
        matches!(self, Self::KeyPress { .. }) && crate::event::key_repeat::is_dispatch_repeat()
    }
    /// Creates a mouse release event.
    ///
    /// `modifiers` uses the same convention as [`Event::mouse_press_with`]; pass `0` when no
    /// modifier is held.
    pub fn mouse_release(x: i32, y: i32, button: u32, modifiers: u32) -> Self {
        Self::MouseRelease { pos: Point::new(x, y), button, modifiers }
    }
    /// Creates a mouse double-click event.
    ///
    /// `modifiers` uses the same convention as [`Event::mouse_press_with`]; pass `0` when no
    /// modifier is held.
    pub fn mouse_double_click(x: i32, y: i32, button: u32, modifiers: u32) -> Self {
        Self::MouseDoubleClick { pos: Point::new(x, y), button, modifiers }
    }
    /// Creates a mouse move event.
    pub fn mouse_move(x: i32, y: i32) -> Self {
        Self::MouseMove { pos: Point::new(x, y) }
    }
    /// Creates a mouse enter event.
    pub fn mouse_enter(x: i32, y: i32) -> Self {
        Self::MouseEnter { pos: Point::new(x, y) }
    }
    /// Creates a mouse leave event.
    pub fn mouse_leave(x: i32, y: i32) -> Self {
        Self::MouseLeave { pos: Point::new(x, y) }
    }
    /// Creates a key press event.
    pub fn key_press(key: u32, modifiers: u32) -> Self {
        Self::KeyPress { key, modifiers }
    }
    /// Creates a key release event.
    pub fn key_release(key: u32, modifiers: u32) -> Self {
        Self::KeyRelease { key, modifiers }
    }
    /// Creates a committed text input event.
    pub fn text_input(text: impl Into<String>) -> Self {
        Self::TextInput { text: text.into() }
    }
    /// Creates an IME preedit/composition event with a visible composition cursor.
    pub fn ime_preedit(text: impl Into<String>, cursor: usize) -> Self {
        Self::ImePreedit { text: text.into(), cursor: Some(cursor) }
    }
    /// Creates an IME preedit/composition event whose composition cursor is hidden.
    pub fn ime_preedit_hidden(text: impl Into<String>) -> Self {
        Self::ImePreedit { text: text.into(), cursor: None }
    }
    /// Creates an IME commit event.
    pub fn ime_commit(text: impl Into<String>) -> Self {
        Self::ImeCommit { text: text.into() }
    }
    /// Creates an IME surrounding-text deletion event.
    pub fn ime_delete_surrounding(before: usize, after: usize) -> Self {
        Self::ImeDeleteSurrounding { before, after }
    }
    /// Creates a paint/repaint request event.
    pub fn paint() -> Self {
        Self::Paint
    }
    /// Creates a resize event.
    pub fn resize(width: u32, height: u32) -> Self {
        Self::Resize { size: Size::new(width, height) }
    }
    /// Creates a timer event.
    pub fn timer(id: u32) -> Self {
        Self::Timer { id }
    }
    /// Creates a mouse wheel event.
    pub fn wheel(delta_x: i32, delta_y: i32, modifiers: u32) -> Self {
        Self::Wheel { delta: Point::new(delta_x, delta_y), modifiers }
    }
    /// Creates a context-menu request at `(x, y)`.
    ///
    /// A keyboard-originated request has no pointer position; a host that maps the Menu key
    /// supplies the focused control's caret rectangle origin (or any anchor it wants the menu
    /// clamped to), so the event still carries a concrete `pos` rather than an `Option`.
    pub fn context_menu(x: i32, y: i32) -> Self {
        Self::ContextMenu { pos: Point::new(x, y) }
    }
    // ── Touch / Gesture constructors ──
    /// Creates a touch begin event.
    #[cfg(feature = "touch")]
    pub fn touch_begin(x: i32, y: i32, touch_id: TouchId) -> Self {
        Self::TouchBegin { pos: Point::new(x, y), touch_id }
    }
    /// Creates a touch end event.
    #[cfg(feature = "touch")]
    pub fn touch_end(x: i32, y: i32, touch_id: TouchId) -> Self {
        Self::TouchEnd { pos: Point::new(x, y), touch_id }
    }
    /// Creates a touch move event.
    #[cfg(feature = "touch")]
    pub fn touch_move(x: i32, y: i32, touch_id: TouchId) -> Self {
        Self::TouchMove { pos: Point::new(x, y), touch_id }
    }
    /// Creates a tap gesture event.
    #[cfg(feature = "touch")]
    pub fn tap(x: i32, y: i32) -> Self {
        Self::Tap { pos: Point::new(x, y) }
    }
    /// Creates a double-tap gesture event.
    #[cfg(feature = "touch")]
    pub fn double_tap(x: i32, y: i32) -> Self {
        Self::DoubleTap { pos: Point::new(x, y) }
    }
    /// Creates a long-press gesture event.
    #[cfg(feature = "touch")]
    pub fn long_press(x: i32, y: i32) -> Self {
        Self::LongPress { pos: Point::new(x, y) }
    }
    /// Creates a swipe gesture event.
    #[cfg(feature = "touch")]
    pub fn swipe(start_x: i32, start_y: i32, end_x: i32, end_y: i32, velocity: f32) -> Self {
        Self::Swipe { start: Point::new(start_x, start_y), end: Point::new(end_x, end_y), velocity }
    }
    /// Creates a pinch gesture event anchored at the window origin.
    #[cfg(feature = "touch")]
    pub fn pinch(scale: f32) -> Self {
        Self::Pinch { scale, center: Point::new(0, 0) }
    }
    /// Creates a pinch gesture event anchored at `(x, y)`.
    #[cfg(feature = "touch")]
    pub fn pinch_at(scale: f32, x: i32, y: i32) -> Self {
        Self::Pinch { scale, center: Point::new(x, y) }
    }
    /// Creates a window-close request event.
    pub fn window_close_request() -> Self {
        Self::WindowCloseRequest
    }
    /// Creates a rotate gesture event.
    #[cfg(feature = "touch")]
    pub fn rotate(angle: f32) -> Self {
        Self::Rotate { angle }
    }
    /// Creates a drag event.
    #[cfg(feature = "touch")]
    pub fn drag(x: i32, y: i32, touch_id: TouchId, delta_x: i32, delta_y: i32) -> Self {
        Self::Drag { pos: Point::new(x, y), touch_id, delta: Point::new(delta_x, delta_y) }
    }
    /// Creates a two-finger tap gesture event.
    #[cfg(feature = "touch")]
    pub fn two_finger_tap(x: i32, y: i32) -> Self {
        Self::TwoFingerTap { pos: Point::new(x, y) }
    }
    /// Creates a two-finger swipe gesture event.
    #[cfg(feature = "touch")]
    pub fn two_finger_swipe(
        start_x: i32,
        start_y: i32,
        end_x: i32,
        end_y: i32,
        velocity: f32,
    ) -> Self {
        Self::TwoFingerSwipe {
            centroid_start: Point::new(start_x, start_y),
            centroid_end: Point::new(end_x, end_y),
            velocity,
        }
    }
    /// Creates a swipe event for three or more fingers.
    #[cfg(feature = "touch")]
    pub fn multi_finger_swipe(
        fingers: u8,
        start_x: i32,
        start_y: i32,
        end_x: i32,
        end_y: i32,
        velocity: f32,
    ) -> Self {
        Self::MultiFingerSwipe {
            fingers: fingers.max(3),
            centroid_start: Point::new(start_x, start_y),
            centroid_end: Point::new(end_x, end_y),
            velocity,
        }
    }
    /// Creates a fling gesture event.
    #[cfg(feature = "touch")]
    pub fn fling(x: i32, y: i32, vx: i32, vy: i32, touch_id: TouchId) -> Self {
        Self::Fling { pos: Point::new(x, y), velocity: Point::new(vx, vy), touch_id }
    }

    /// Creates a holographic (3D) touch event.
    #[cfg(feature = "holographic")]
    pub fn holographic_touch(x: i32, y: i32, depth: f32, touch_id: TouchId) -> Self {
        Self::HolographicTouch { pos: Point::new(x, y), depth, touch_id }
    }

    /// Creates a pointer press event.
    pub fn pointer_press(pos: Point, button: u32, pressure: f32, tilt_x: f32, tilt_y: f32) -> Self {
        Event::PointerPress { pos, button, pressure, tilt_x, tilt_y }
    }

    /// Creates a pointer move event.
    pub fn pointer_move(pos: Point, pressure: f32, tilt_x: f32, tilt_y: f32) -> Self {
        Event::PointerMove { pos, pressure, tilt_x, tilt_y }
    }

    /// Creates a pointer release event.
    pub fn pointer_release(pos: Point, button: u32, pressure: f32) -> Self {
        Event::PointerRelease { pos, button, pressure }
    }

    /// Creates an orientation changed event.
    ///
    /// A host with a screen-orientation observer (an iOS host's
    /// `UIDevice.orientationDidChangeNotification`, an Android host's
    /// `onConfigurationChanged`) posts this after it has reported the new client size through
    /// `queue_resize_trigger`. The library has no observer of its own on those platforms — it
    /// stores no UIKit/`Activity` handle — so the host is the producer, the same division
    /// `queue_resize_trigger` documents.
    pub fn orientation_changed(orientation: ScreenOrientation) -> Self {
        Self::OrientationChanged { orientation }
    }

    /// Creates a quit event.
    pub fn quit() -> Self {
        Self::Quit
    }

    /// Returns the `GestureClass` for touch/gesture variants, or `None` for non-gesture events.
    pub fn gesture_class(&self) -> Option<GestureClass> {
        match self {
            #[cfg(feature = "touch")]
            Self::Tap { .. }
            | Self::DoubleTap { .. }
            | Self::LongPress { .. }
            | Self::Swipe { .. }
            | Self::Fling { .. }
            | Self::Drag { .. } => Some(GestureClass::Single),
            #[cfg(feature = "touch")]
            Self::Pinch { .. }
            | Self::Rotate { .. }
            | Self::TwoFingerTap { .. }
            | Self::TwoFingerSwipe { .. }
            | Self::MultiFingerSwipe { .. } => Some(GestureClass::Multi),
            #[cfg(feature = "holographic")]
            Self::HolographicTouch { .. } => Some(GestureClass::Holographic),
            _ => None,
        }
    }

    /// Returns `true` if the event is a touch-related variant.
    pub fn is_touch(&self) -> bool {
        #[cfg(feature = "touch")]
        {
            matches!(
                self,
                Self::TouchBegin { .. }
                    | Self::TouchEnd { .. }
                    | Self::TouchMove { .. }
                    | Self::Tap { .. }
                    | Self::DoubleTap { .. }
                    | Self::LongPress { .. }
                    | Self::Swipe { .. }
                    | Self::Pinch { .. }
                    | Self::Rotate { .. }
                    | Self::Drag { .. }
                    | Self::TwoFingerTap { .. }
                    | Self::TwoFingerSwipe { .. }
                    | Self::MultiFingerSwipe { .. }
                    | Self::Fling { .. }
            ) || {
                #[cfg(feature = "holographic")]
                {
                    matches!(self, Self::HolographicTouch { .. })
                }
                #[cfg(not(feature = "holographic"))]
                {
                    false
                }
            }
        }
        #[cfg(not(feature = "touch"))]
        {
            #[cfg(feature = "holographic")]
            {
                matches!(self, Self::HolographicTouch { .. })
            }
            #[cfg(not(feature = "holographic"))]
            {
                false
            }
        }
    }

    /// Returns `true` if this event begins a pointer gesture (mouse, stylus or touch).
    ///
    /// The three input families each have a press-start variant, and the runtime's pointer
    /// router treats them identically so a press latches its target regardless of the device
    /// (D09-EVT-01). The legacy `MouseDown` spelling is included so a host that still emits it
    /// keeps the same ownership guarantee.
    pub fn starts_pointer_gesture(&self) -> bool {
        match self {
            Self::MousePress { .. } | Self::PointerPress { .. } | Self::MouseDown(_) => true,
            #[cfg(feature = "touch")]
            Self::TouchBegin { .. } => true,
            _ => false,
        }
    }

    /// Returns `true` if this event ends a pointer gesture (mouse, stylus or touch).
    ///
    /// This is the counterpart of [`Event::starts_pointer_gesture`]: the runtime releases
    /// pointer capture once a gesture-ending event has been delivered, so the next press can
    /// take a fresh target. A `TouchCancel` is a gesture end too — it stops the gesture even
    /// though it must not activate the control (that distinction is the consumer's).
    pub fn ends_pointer_gesture(&self) -> bool {
        match self {
            Self::MouseRelease { .. } | Self::PointerRelease { .. } | Self::MouseUp(_) => true,
            #[cfg(feature = "touch")]
            Self::TouchEnd { .. } => true,
            // The internal touch-cancel event lives in the `touch`-gated translator module,
            // so it is only recognisable when that capability is compiled in.
            #[cfg(feature = "touch")]
            _ => crate::event::translator::is_touch_cancel(self),
            #[cfg(not(feature = "touch"))]
            _ => false,
        }
    }

    /// Returns the canonical spelling of this event (W-001).
    ///
    /// # Why the aliases are still here, and what this is for
    ///
    /// `MouseDown`, `MouseUp`, `MouseMoveLegacy`, `KeyDown` and `KeyUp` are legacy tuple spellings
    /// kept so an existing host or control keeps compiling and keeps receiving exactly the variant
    /// it posts. Removing them would break that API; keeping them as a *second* dispatch path
    /// would require every dispatch-side rule (auto-repeat tracking, the double-click judgement,
    /// the gesture feed, the accelerator hook) to spell each rule twice.
    ///
    /// This converts an alias to the modern variant it forwards to, so dispatch-side code can
    /// make its decision on one canonical form while delivery still uses the spelling the host
    /// posted. An event that is already canonical is returned unchanged, which makes the call
    /// free on the modern path.
    ///
    /// `MouseMoveLegacy` carries a device id and `MouseMove` does not: the legacy field is
    /// dropped, which is what makes the two the same event for every consumer in this crate (no
    /// handler reads the legacy device id).
    pub fn into_canonical(self) -> Self {
        match self {
            Self::MouseDown((pos, button)) => Self::MousePress { pos, button, modifiers: 0 },
            Self::MouseUp((pos, button)) => Self::MouseRelease { pos, button, modifiers: 0 },
            Self::MouseMoveLegacy((pos, _device)) => Self::MouseMove { pos },
            Self::KeyDown((key, modifiers)) => Self::KeyPress { key, modifiers },
            Self::KeyUp((key, modifiers)) => Self::KeyRelease { key, modifiers },
            other => other,
        }
    }

    /// Returns `true` when this event is one of the legacy alias spellings (W-001).
    ///
    /// Dispatch code that wants to preserve the alias for delivery while deciding on the
    /// canonical form uses this to know whether [`Self::into_canonical`] changed anything.
    pub fn is_legacy_alias(&self) -> bool {
        matches!(
            self,
            Self::MouseDown(_)
                | Self::MouseUp(_)
                | Self::MouseMoveLegacy(_)
                | Self::KeyDown(_)
                | Self::KeyUp(_)
        )
    }
}
/// Trait implemented by event targets.
pub trait EventHandler {
    /// Handle a single dispatched event.
    fn handle_event(&mut self, event: &Event);
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Serializes the tests that share the process-global async-task queue.
    ///
    /// `channel()` is one `static` for the whole process, and `drain_tasks` drains **everything**
    /// queued — including tasks scheduled by other tests running in parallel in the same binary. The
    /// task-queue tests assert on *their own* tasks' side effects, so without this lock another test's
    /// `drain_tasks` call could consume a test's follow-up task (or deliver an unrelated one first),
    /// making the assertions depend on scheduling order. The lock makes each such test observe only
    /// its own drain by running them one at a time.
    ///
    /// This mirrors the guard convention used elsewhere (`layout/inspector.rs`, `style/stylesheet.rs`,
    /// `image/cache.rs`): a lazily-initialised `Mutex<()>` whose guard is held for the test's duration.
    /// The **canonical** guard for the event task queue.
    ///
    /// `pub(crate)` rather than private because this is the one lock over the queue singleton: the
    /// rule `tools/check_test_guard_uniqueness.sh` enforces is "exactly one function *declares* the
    /// lock, and it is the named, shared one", and a second lock over one resource excludes nothing.
    /// Keeping it reachable is what lets another test module driving `channel()` delegate here
    /// instead of declaring a rival lock.
    #[cfg(not(alloc_frugal))]
    pub(crate) fn task_queue_test_guard() -> std::sync::MutexGuard<'static, ()> {
        static GUARD: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
        GUARD
            .get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(feature = "touch")]
    #[test]
    fn touch_begin_creation() {
        let e = Event::touch_begin(10, 20, 1);
        match e {
            Event::TouchBegin { pos, touch_id } => {
                assert_eq!(pos.x, 10);
                assert_eq!(pos.y, 20);
                assert_eq!(touch_id, 1);
            }
            _ => panic!("expected TouchBegin"),
        }
    }

    #[cfg(feature = "touch")]
    #[test]
    fn touch_end_creation() {
        let e = Event::touch_end(30, 40, 2);
        match e {
            Event::TouchEnd { pos, touch_id } => {
                assert_eq!(pos.x, 30);
                assert_eq!(pos.y, 40);
                assert_eq!(touch_id, 2);
            }
            _ => panic!("expected TouchEnd"),
        }
    }

    #[cfg(feature = "touch")]
    #[test]
    fn tap_gesture_class_is_single() {
        let e = Event::tap(5, 10);
        assert_eq!(e.gesture_class(), Some(GestureClass::Single));
    }

    #[cfg(feature = "touch")]
    #[test]
    fn pinch_gesture_class_is_multi() {
        let e = Event::pinch(0.5);
        assert_eq!(e.gesture_class(), Some(GestureClass::Multi));
    }

    #[test]
    fn mouse_event_gesture_class_is_none() {
        let e = Event::mouse_press(1, 2, 0);
        assert_eq!(e.gesture_class(), None);
    }

    /// W4-29 (principle #95): a press, the release that ends it, and the double-click that
    /// starts the next gesture carry the modifier bits in the same field, under the same
    /// convention, and the constructors round-trip the value they are given.
    #[test]
    fn pointer_payloads_carry_modifiers_symmetrically() {
        let shift = u32::from(crate::shortcut::Modifiers::SHIFT.bits());
        let press = Event::MousePress { pos: Point::new(10, 20), button: 1, modifiers: shift };
        assert_eq!(press.modifiers(), shift);
        assert_eq!(Event::mouse_release(10, 20, 1, shift).modifiers(), shift);
        assert_eq!(Event::mouse_double_click(10, 20, 1, shift).modifiers(), shift);
        assert_eq!(
            Event::mouse_release(10, 20, 1, shift).modifiers_typed(),
            crate::shortcut::Modifiers::SHIFT,
            "a release reads back through the same typed conversion as a press"
        );
        // `0` is the plain gesture for every one of them.
        assert_eq!(Event::mouse_press(10, 20, 1).modifiers(), 0);
        assert_eq!(Event::mouse_release(10, 20, 1, 0).modifiers(), 0);
        assert_eq!(Event::mouse_double_click(10, 20, 1, 0).modifiers(), 0);

        match Event::mouse_release(3, 4, 1, shift) {
            Event::MouseRelease { pos, button, modifiers } => {
                assert_eq!(pos, Point::new(3, 4));
                assert_eq!(button, 1);
                assert_eq!(modifiers, shift);
            }
            other => panic!("expected MouseRelease, got {other:?}"),
        }
        match Event::mouse_double_click(5, 6, 2, shift) {
            Event::MouseDoubleClick { pos, button, modifiers } => {
                assert_eq!(pos, Point::new(5, 6));
                assert_eq!(button, 2);
                assert_eq!(modifiers, shift);
            }
            other => panic!("expected MouseDoubleClick, got {other:?}"),
        }
    }

    /// W-001: every legacy spelling forwards to the modern variant, and a modern event is
    /// returned unchanged (so the canonical call costs nothing on the normal path).
    #[test]
    fn a_legacy_alias_canonicalizes_to_its_modern_variant() {
        let p = Point::new(12, 34);
        assert!(matches!(
            Event::MouseDown((p, 1)).into_canonical(),
            Event::MousePress { pos, button: 1, modifiers: 0 } if pos == p
        ));
        assert!(matches!(
            Event::MouseUp((p, 1)).into_canonical(),
            Event::MouseRelease { pos, button: 1, .. } if pos == p
        ));
        assert!(matches!(
            Event::MouseMoveLegacy((p, 7)).into_canonical(),
            Event::MouseMove { pos } if pos == p
        ));
        assert!(matches!(
            Event::KeyDown((65, 3)).into_canonical(),
            Event::KeyPress { key: 65, modifiers: 3 }
        ));
        assert!(matches!(
            Event::KeyUp((65, 3)).into_canonical(),
            Event::KeyRelease { key: 65, modifiers: 3 }
        ));

        assert!(Event::MouseDown((p, 1)).is_legacy_alias());
        assert!(!Event::MousePress { pos: p, button: 1, modifiers: 0 }.is_legacy_alias());
        // A non-alias event is returned unchanged: same variant, same payload.
        let modern = Event::mouse_move(1, 2);
        assert!(matches!(
            modern.clone().into_canonical(),
            Event::MouseMove { pos } if pos == Point::new(1, 2)
        ));
    }

    /// A context-menu request is a pointer-shaped event with no modifier payload of its own.
    #[test]
    fn context_menu_carries_its_position_and_no_modifiers() {
        match Event::context_menu(7, 9) {
            Event::ContextMenu { pos } => assert_eq!(pos, Point::new(7, 9)),
            _ => panic!("expected ContextMenu"),
        }
        assert_eq!(Event::context_menu(7, 9).modifiers(), 0);
    }

    #[test]
    fn text_input_and_ime_events_carry_unicode_text() {
        match Event::text_input("你好") {
            Event::TextInput { text } => assert_eq!(text, "你好"),
            _ => panic!("expected TextInput"),
        }
        match Event::ime_preedit("に", 1) {
            Event::ImePreedit { text, cursor } => {
                assert_eq!(text, "に");
                assert_eq!(cursor, Some(1));
            }
            _ => panic!("expected ImePreedit"),
        }
        match Event::ime_preedit_hidden("に") {
            Event::ImePreedit { text, cursor } => {
                assert_eq!(text, "に");
                assert_eq!(cursor, None, "a hidden composition cursor carries no offset");
            }
            _ => panic!("expected ImePreedit"),
        }
        match Event::ime_delete_surrounding(3, 1) {
            Event::ImeDeleteSurrounding { before, after } => {
                assert_eq!((before, after), (3, 1));
            }
            _ => panic!("expected ImeDeleteSurrounding"),
        }
        match Event::ime_commit("本") {
            Event::ImeCommit { text } => assert_eq!(text, "本"),
            _ => panic!("expected ImeCommit"),
        }
    }

    #[cfg(feature = "touch")]
    #[test]
    fn is_touch_true_for_touch_variants() {
        assert!(Event::touch_begin(0, 0, 0).is_touch());
        assert!(Event::touch_end(0, 0, 0).is_touch());
        assert!(Event::touch_move(0, 0, 0).is_touch());
        assert!(Event::tap(0, 0).is_touch());
        assert!(Event::double_tap(0, 0).is_touch());
        assert!(Event::long_press(0, 0).is_touch());
        assert!(Event::swipe(0, 0, 10, 10, 100.0).is_touch());
        assert!(Event::pinch(1.0).is_touch());
        assert!(Event::rotate(0.5).is_touch());
        assert!(Event::drag(0, 0, 0, 1, 1).is_touch());
        assert!(Event::two_finger_tap(0, 0).is_touch());
        assert!(Event::two_finger_swipe(0, 0, 10, 10, 50.0).is_touch());
        assert!(Event::fling(0, 0, 1, 1, 0).is_touch());
    }

    #[test]
    fn is_touch_false_for_mouse_variants() {
        assert!(!Event::mouse_press(1, 2, 0).is_touch());
        assert!(!Event::mouse_move(1, 2).is_touch());
        assert!(!Event::key_press(32, 0).is_touch());
        assert!(!Event::paint().is_touch());
        assert!(!Event::quit().is_touch());
    }

    #[cfg(feature = "touch")]
    #[test]
    fn swipe_fields_correct() {
        let e = Event::swipe(0, 0, 100, 200, 500.0);
        match e {
            Event::Swipe { start, end, velocity } => {
                assert_eq!(start.x, 0);
                assert_eq!(start.y, 0);
                assert_eq!(end.x, 100);
                assert_eq!(end.y, 200);
                assert!((velocity - 500.0).abs() < f32::EPSILON);
            }
            _ => panic!("expected Swipe"),
        }
    }

    #[cfg(feature = "touch")]
    #[test]
    fn two_finger_tap_creation() {
        let e = Event::two_finger_tap(15, 25);
        match e {
            Event::TwoFingerTap { pos } => {
                assert_eq!(pos.x, 15);
                assert_eq!(pos.y, 25);
            }
            _ => panic!("expected TwoFingerTap"),
        }
    }

    #[cfg(feature = "touch")]
    #[test]
    fn two_finger_tap_gesture_class_is_multi() {
        let e = Event::two_finger_tap(10, 20);
        assert_eq!(e.gesture_class(), Some(GestureClass::Multi));
    }

    #[cfg(feature = "touch")]
    #[test]
    fn two_finger_swipe_fields_correct() {
        let e = Event::two_finger_swipe(0, 0, 100, 200, 300.0);
        match e {
            Event::TwoFingerSwipe { centroid_start, centroid_end, velocity } => {
                assert_eq!(centroid_start.x, 0);
                assert_eq!(centroid_start.y, 0);
                assert_eq!(centroid_end.x, 100);
                assert_eq!(centroid_end.y, 200);
                assert!((velocity - 300.0).abs() < f32::EPSILON);
            }
            _ => panic!("expected TwoFingerSwipe"),
        }
    }

    #[cfg(feature = "touch")]
    #[test]
    fn two_finger_swipe_gesture_class_is_multi() {
        let e = Event::two_finger_swipe(0, 0, 10, 10, 50.0);
        assert_eq!(e.gesture_class(), Some(GestureClass::Multi));
    }

    #[cfg(feature = "touch")]
    #[test]
    fn fling_creation() {
        let e = Event::fling(50, 60, 10, -5, 3);
        match e {
            Event::Fling { pos, velocity, touch_id } => {
                assert_eq!(pos.x, 50);
                assert_eq!(pos.y, 60);
                assert_eq!(velocity.x, 10);
                assert_eq!(velocity.y, -5);
                assert_eq!(touch_id, 3);
            }
            _ => panic!("expected Fling"),
        }
    }

    #[cfg(feature = "touch")]
    #[test]
    fn fling_gesture_class_is_single() {
        let e = Event::fling(0, 0, 100, 50, 0);
        assert_eq!(e.gesture_class(), Some(GestureClass::Single));
    }

    #[cfg(feature = "touch")]
    #[test]
    fn is_touch_true_for_new_gesture_variants() {
        assert!(Event::two_finger_tap(0, 0).is_touch());
        assert!(Event::two_finger_swipe(0, 0, 10, 10, 50.0).is_touch());
        assert!(Event::fling(0, 0, 1, 1, 0).is_touch());
    }

    #[test]
    fn orientation_changed_creation() {
        let e = Event::orientation_changed(ScreenOrientation::Landscape);
        match e {
            Event::OrientationChanged { orientation } => {
                assert_eq!(orientation, ScreenOrientation::Landscape);
            }
            _ => panic!("expected OrientationChanged"),
        }
    }

    #[test]
    fn orientation_changed_not_touch() {
        let e = Event::orientation_changed(ScreenOrientation::Portrait);
        assert!(!e.is_touch());
    }

    #[cfg(feature = "touch")]
    #[test]
    fn drag_fields_correct() {
        let e = Event::drag(50, 60, 1, 5, -3);
        match e {
            Event::Drag { pos, touch_id, delta } => {
                assert_eq!(pos.x, 50);
                assert_eq!(pos.y, 60);
                assert_eq!(touch_id, 1);
                assert_eq!(delta.x, 5);
                assert_eq!(delta.y, -3);
            }
            _ => panic!("expected Drag"),
        }
    }

    #[test]
    fn pointer_press_constructor() {
        let e = Event::pointer_press(Point::new(10, 20), 0, 0.5, 0.1, 0.2);
        match e {
            Event::PointerPress { pos, button, pressure, tilt_x, tilt_y } => {
                assert_eq!(pos, Point::new(10, 20));
                assert_eq!(button, 0);
                assert!((pressure - 0.5).abs() < 1e-6);
                assert!((tilt_x - 0.1).abs() < 1e-6);
                assert!((tilt_y - 0.2).abs() < 1e-6);
            }
            _ => panic!("Expected PointerPress"),
        }
    }

    #[test]
    fn pointer_move_constructor() {
        let e = Event::pointer_move(Point::new(30, 40), 0.8, -0.1, 0.3);
        match e {
            Event::PointerMove { pos, .. } => {
                assert_eq!(pos, Point::new(30, 40));
            }
            _ => panic!("Expected PointerMove"),
        }
    }

    #[test]
    fn pointer_release_constructor() {
        let e = Event::pointer_release(Point::new(50, 60), 1, 0.0);
        match e {
            Event::PointerRelease { pos, button, .. } => {
                assert_eq!(pos, Point::new(50, 60));
                assert_eq!(button, 1);
            }
            _ => panic!("Expected PointerRelease"),
        }
    }

    /// A task that calls `drain_tasks` again must not deadlock, and its nested work
    /// must be collected by a later drain.
    ///
    /// The old `drain_tasks` ran tasks while holding the receiver mutex, so a task
    /// re-entering it re-locked a non-reentrant mutex and hung forever.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn drain_tasks_is_reentrant_without_deadlock() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        let _guard = task_queue_test_guard();

        let outer_ran = std::sync::Arc::new(AtomicUsize::new(0));
        let nested_ran = std::sync::Arc::new(AtomicUsize::new(0));

        let nested = std::sync::Arc::clone(&nested_ran);
        schedule_task(1, move || {
            // Re-enters `drain_tasks` from inside a task. Before the fix this blocked on
            // the already-held mutex; now it drains whatever else is queued and returns.
            nested.fetch_add(1, Ordering::SeqCst);
            drain_tasks();
        });

        let outer = std::sync::Arc::clone(&outer_ran);
        schedule_task(2, move || {
            outer.fetch_add(1, Ordering::SeqCst);
        });

        drain_tasks();

        assert_eq!(outer_ran.load(Ordering::SeqCst), 1, "both tasks run in the first drain");
        assert_eq!(nested_ran.load(Ordering::SeqCst), 1);
    }

    /// A task scheduled from inside a task is picked up by the next drain.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn a_task_may_schedule_more_work_for_the_next_drain() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        let _guard = task_queue_test_guard();

        let followup_ran = std::sync::Arc::new(AtomicUsize::new(0));
        let followup = std::sync::Arc::clone(&followup_ran);
        schedule_task(10, move || {
            schedule_task(11, move || {
                followup.fetch_add(1, Ordering::SeqCst);
            });
        });

        drain_tasks();
        assert_eq!(followup_ran.load(Ordering::SeqCst), 0, "the follow-up is not run inline");

        drain_tasks();
        assert_eq!(
            followup_ran.load(Ordering::SeqCst),
            1,
            "the follow-up scheduled by a task is delivered on the next drain"
        );
    }

    /// One panicking task must not stop the tasks queued behind it.
    ///
    /// The old drain ran tasks under the receiver lock, so a panic poisoned it and the
    /// next drain's `let Ok(rx) = ... else { return }` silently discarded everything.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn a_panicking_task_does_not_starve_later_tasks() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        let _guard = task_queue_test_guard();

        let later_ran = std::sync::Arc::new(AtomicUsize::new(0));

        schedule_task(20, || panic!("intentional task panic"));
        let later = std::sync::Arc::clone(&later_ran);
        schedule_task(21, move || {
            later.fetch_add(1, Ordering::SeqCst);
        });

        // The panic is caught and reported; the call itself still returns. Another test
        // running the same global queue concurrently can drain these tasks itself, so retry
        // a bounded number of times until the counter observes the task that ran.
        for _ in 0..1000 {
            drain_tasks();
            if later_ran.load(Ordering::SeqCst) >= 1 {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(later_ran.load(Ordering::SeqCst), 1, "the task after the panic still runs");

        // And the receiver is not poisoned: a later task drains normally.
        let after = std::sync::Arc::clone(&later_ran);
        schedule_task(22, move || {
            after.fetch_add(1, Ordering::SeqCst);
        });
        for _ in 0..1000 {
            drain_tasks();
            if later_ran.load(Ordering::SeqCst) >= 2 {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(
            later_ran.load(Ordering::SeqCst),
            2,
            "poisoning must not silently skip every future task"
        );
    }
}

/// Scheduling priority for queued events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventPriority {
    /// High-priority events (e.g. quit/system control).
    High,
    /// Normal-priority events (default user/application traffic).
    Normal,
    /// Idle-priority events, delivered when no higher-priority events exist.
    Idle,
}

/// Async task that can be scheduled on the event loop (BLUE11 R8.2).
pub struct AsyncTask {
    /// Unique task ID.
    pub id: u64,
    /// The closure to execute.
    pub task: Box<dyn FnOnce() + Send>,
}

impl AsyncTask {
    /// Boxes `f` as a task carrying `id`.
    ///
    /// `id` is chosen by the caller and is not checked for uniqueness; it is
    /// carried so a scheduler can refer to the task, and `AsyncTask` itself never
    /// reads it.
    pub fn new<F>(id: u64, f: F) -> Self
    where
        F: FnOnce() + Send + 'static,
    {
        Self { id, task: Box::new(f) }
    }
}

#[cfg(not(alloc_frugal))]
use crate::compat::mpsc::{self, TryRecvError};
#[cfg(not(alloc_frugal))]
use crate::compat::{Mutex, OnceLock};

#[cfg(not(alloc_frugal))]
fn channel() -> &'static (mpsc::Sender<AsyncTask>, Mutex<mpsc::Receiver<AsyncTask>>) {
    static CHANNEL: OnceLock<(mpsc::Sender<AsyncTask>, Mutex<mpsc::Receiver<AsyncTask>>)> =
        OnceLock::new();
    CHANNEL.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        (tx, Mutex::new(rx))
    })
}

/// Schedules a closure to run on the event loop thread.
///
/// Safe to call from any thread; the task will be delivered to the event loop
/// via a global `mpsc` channel. The event loop drains tasks each frame via
/// [`drain_tasks()`].
#[cfg(not(alloc_frugal))]
pub fn schedule_task<F>(id: u64, f: F)
where
    F: FnOnce() + Send + 'static,
{
    let task = AsyncTask::new(id, f);
    let (tx, _) = channel();
    // The channel lives for the program's lifetime, so send will never fail.
    let _ = tx.send(task);
}

/// Drain all pending async tasks (called by event loop each frame).
///
/// # Why the receiver lock is released before the tasks run
///
/// The tasks are arbitrary user code, and this function is called at the top of
/// every loop iteration. Running them while holding the receiver's mutex had two
/// failure modes: a task that itself calls `drain_tasks` (a task scheduling more
/// work is the normal case) re-entered the non-reentrant `std::sync::Mutex` and
/// deadlocked; and a task that panicked left the mutex poisoned, after which every
/// later drain's `lock()` returned `Err` and the `let Ok(..) else { return }`
/// silently skipped **all** future tasks.
///
/// So the queue is drained into a local buffer under the lock, the lock is
/// released, and only then are the tasks run. Work a task schedules lands in the
/// channel and is picked up by the next drain. Each task is isolated with
/// `catch_unwind` so one panic does not stop the tasks queued behind it.
#[cfg(not(alloc_frugal))]
pub fn drain_tasks() {
    let (_, rx_mutex) = channel();
    let mut tasks: Vec<AsyncTask> = Vec::new();
    {
        // Recover a poisoned guard rather than bailing: a poisoned lock still holds a
        // sound receiver, and dropping the tasks behind the poison is exactly the
        // silent-skip bug this avoids.
        let rx = rx_mutex.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match rx.try_recv() {
                Ok(task) => tasks.push(task),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
    }
    // The lock is released here: a task may call `drain_tasks` again or schedule more
    // work without deadlocking, and a panicking task cannot poison the receiver.
    for task in tasks {
        let id = task.id;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task.task));
        if let Err(e) = result {
            log::error!("[event] Async task {id} panicked: {e:?}");
        }
    }
}
