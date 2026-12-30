// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Native surface for **self-drawn** widgets on macOS.
//!
//! Registers an `NSView` subclass (`RustWidgetsCanvasView`) whose `drawRect:`
//! pulls one RGBA frame out of `crate::widget::runtime` and blits it into the
//! view's CoreGraphics context. That is the entire contract: the widget owns its
//! pixels, this view owns the window region they land in.
//!
//! See `docs/plans/custom_widget_mounting.md` for why this is one capability rather
//! than a `create_*` method per self-drawn widget kind.
//!
//! # Feature gate
//!
//! This module needs `crate::widget::runtime` to look widgets up by id and to
//! render frames, and `widget::runtime` does not exist in `mini`/`embedded`
//! builds (see `src/widget/mod.rs`). It is therefore gated on the same pair
//! conditions — a profile that has no widget registry has no way to host a
//! self-drawn surface, and `supports_surfaces()` reports `false` accordingly.
//!
//! Without this gate the `mini` profile fails to build with seven errors about a
//! missing `widget::runtime`, which is a worse outcome than simply not offering
//! the capability.

// The `cocoa` 0.24 bindings are deprecated in favour of `objc2`, and every deprecated item this
// module names comes from them. That is a deliberate state, not drift: this is the **legacy**
// macOS backend, kept beside `platform/macos_objc2` so a host can choose either (see
// `docs/plans/platform_optional_backends.md`). Migrating these call sites one by one would
// recreate the objc2 backend a second time (principle #101), so the deprecation notices are
// silenced for this module only — never crate-wide, where they still guard new code.
#![allow(deprecated)]
#![cfg(all(target_os = "macos", feature = "cocoa-legacy", widgets_unstripped))]

use super::cg;
use super::types::{self as macos_types, CocoaHandle, HandleKind, MacOSPlatform};
use crate::core::{Color, ObjectId, Point, Rect, Size};
use crate::event::Event;
use crate::platform::types::MousePhase;
use cocoa::appkit::NSWindow;
use cocoa::base::{id, nil, BOOL, NO, YES};
use cocoa::foundation::{
    NSArray, NSAutoreleasePool, NSNotFound, NSPoint, NSRange, NSRect, NSSize, NSString, NSUInteger,
};
use objc::declare::ClassDecl;
use objc::runtime::{Class, Object, Protocol, Sel};
use objc::{class, msg_send, sel, sel_impl};
use std::collections::HashMap;
use std::os::raw::c_void;
use std::sync::{Mutex, OnceLock};

mod canvas_views;
pub(crate) use canvas_views::{forget_window_canvas, release_canvas_view};
use canvas_views::{
    is_window_canvas, retain_canvas_view, set_window_canvas, window_canvas_for, window_canvases,
};

/// `OBJC_ASSOCIATION_ASSIGN` (0): borrow the value rather than retaining it.
///
/// The associated value here is a plain integer id, not an object, so no
/// ownership policy applies. Declared locally because the `objc` crate exposes
/// the constant only through the `objc-sys` surface.
pub(super) const OBJC_ASSOCIATION_ASSIGN: usize = 0;

/// `OBJC_ASSOCIATION_RETAIN_NONATOMIC` (1): retain the associated object, without atomicity.
///
/// Used to give the per-window resize delegate an owner that lives as long as its window
/// (ENG-C5); AppKit only touches it on the main thread, so nonatomic is sufficient.
const OBJC_ASSOCIATION_RETAIN_NONATOMIC: usize = 1;

/// `NSRange` in the spelling `ClassDecl::add_method` accepts.
///
/// `cocoa`'s `NSRange` does not implement `objc::Encode`, and both the type (another crate) and
/// the trait (another crate) are foreign, so the impl cannot live on either. This newtype is
/// layout-identical to `NSRange` (`#[repr(transparent)]`), which is what AppKit passes to every
/// `NSTextInputClient` range parameter, and its `Encode` supplies the runtime's own
/// `{_NSRange=QQ}` encoding.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct EncodedRange(NSRange);

// SAFETY: `EncodedRange` is `#[repr(transparent)]` over `NSRange`, whose two `NSUInteger`
// fields are the only members; the encoding describes exactly that struct.
unsafe impl objc::Encode for EncodedRange {
    fn encode() -> objc::Encoding {
        let unit = <NSUInteger as objc::Encode>::encode();
        let encoding = format!("{{_NSRange={}{}}}", unit.as_str(), unit.as_str());
        // SAFETY: the string is a well-formed Objective-C type encoding owned by this call.
        unsafe { objc::Encoding::from_str(&encoding) }
    }
}

#[link(name = "objc")]
unsafe extern "C" {
    /// Returns the associated value for `key` on `object`, or null.
    pub(super) fn objc_getAssociatedObject(object: *mut c_void, key: *const c_void) -> *mut c_void;
    /// Sets the associated value for `key` on `object`.
    pub(super) fn objc_setAssociatedObject(
        object: *mut c_void,
        key: *const c_void,
        value: *mut c_void,
        policy: usize,
    );
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSAccessibilityButtonRole: id;
    static NSAccessibilityStaticTextRole: id;
    static NSAccessibilityTextFieldRole: id;
    static NSAccessibilityCheckBoxRole: id;
    static NSAccessibilityRadioButtonRole: id;
    static NSAccessibilitySliderRole: id;
    static NSAccessibilityProgressIndicatorRole: id;
    static NSAccessibilityListRole: id;
    static NSAccessibilityTableRole: id;
    static NSAccessibilityImageRole: id;
    static NSAccessibilityLinkRole: id;
    static NSAccessibilityGroupRole: id;
    static NSAccessibilityWindowRole: id;
    static NSAccessibilityMenuRole: id;
    static NSAccessibilityMenuItemRole: id;
    static NSAccessibilityTabGroupRole: id;
    static NSAccessibilityComboBoxRole: id;
    static NSAccessibilityIncrementorRole: id;
    static NSAccessibilityOutlineRole: id;
    static NSAccessibilityUnknownRole: id;
    static NSAccessibilitySwitchSubrole: id;
}

/// Returns the `NSString` key used for the widget-id association.
///
/// A canvas view stores its widget id as an **associated object** rather than an
/// ivar: `ClassDecl` needs the ivar layout finalised before `register()`, which
/// does not compose with the `OnceLock` class cache every sibling module uses.
/// AppKit owns the associated object and releases it with the view.
fn association_key() -> id {
    static KEY: OnceLock<usize> = OnceLock::new();
    let ptr = *KEY.get_or_init(|| {
        // SAFETY: `alloc`/`init_str` are the standard NSString constructors and
        // the value is retained by the process for its whole lifetime.
        unsafe { NSString::alloc(nil).init_str("RustWidgetsCanvasWidgetId") as id as usize }
    });
    ptr as id
}

thread_local! {
    /// True while `keyDown:` is inside `interpretKeyEvents:`.
    ///
    /// AppKit calls back into the `NSTextInputClient` methods synchronously from that call. The
    /// flag is the same one the objc2 canvas keeps, and it exists for the same reason: a
    /// callback that consumed the key must stop `key_down` from also forwarding it as text.
    static IME_INTERPRETING: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// Set by an `NSTextInputClient` callback that consumed the key.
    static IME_HANDLED: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// The `NSView` subclass backing every self-drawn mount.
fn canvas_view_class() -> *const Class {
    static CLASS: OnceLock<usize> = OnceLock::new();
    (*CLASS.get_or_init(|| {
        let superclass = class!(NSView);
        let mut decl = ClassDecl::new("RustWidgetsCanvasView", superclass).expect(
            "the Objective-C runtime refused to declare RustWidgetsCanvasView; a class \
                 with that name is already registered, so the widget surface cannot be hosted",
        );
        // SAFETY: both selectors are NSView API; the function pointers have the
        // ABI AppKit calls them with (`drawRect:` takes an NSRect by value, which
        // `objc`'s `extern "C" fn(&Object, Sel, NSRect)` reproduces).
        unsafe {
            // `NSTextInputClient` is how AppKit hands composition and committed text to a view
            // that is not an `NSTextView`. Declaring the protocol is what makes the view an
            // input-client candidate; the methods below are the callbacks themselves. The
            // protocol is registered by AppKit, so a runtime without it (a stripped test host)
            // simply skips the declaration rather than failing class registration.
            if let Some(protocol) = Protocol::get("NSTextInputClient") {
                decl.add_protocol(protocol);
            }
            decl.add_method(sel!(drawRect:), draw_rect as extern "C" fn(&Object, Sel, NSRect));
            decl.add_method(
                sel!(isFlipped),
                is_flipped as extern "C" fn(&Object, Sel) -> cocoa::base::BOOL,
            );
            decl.add_method(
                sel!(isAccessibilityElement),
                accessibility_element as extern "C" fn(&Object, Sel) -> BOOL,
            );
            decl.add_method(
                sel!(accessibilityRole),
                accessibility_role as extern "C" fn(&Object, Sel) -> id,
            );
            decl.add_method(
                sel!(accessibilitySubrole),
                accessibility_subrole as extern "C" fn(&Object, Sel) -> id,
            );
            decl.add_method(
                sel!(accessibilityValue),
                accessibility_value as extern "C" fn(&Object, Sel) -> id,
            );
            decl.add_method(
                sel!(accessibilityLabel),
                accessibility_label as extern "C" fn(&Object, Sel) -> id,
            );
            // Input forwarding: the widget owns its own interaction model, so the
            // view's only job is to translate AppKit events and hand them over.
            decl.add_method(sel!(mouseDown:), mouse_down as extern "C" fn(&Object, Sel, id));
            decl.add_method(sel!(mouseUp:), mouse_up as extern "C" fn(&Object, Sel, id));
            decl.add_method(sel!(mouseDragged:), mouse_dragged as extern "C" fn(&Object, Sel, id));
            // Plain movement, which is what drives hover. AppKit sends this only because the
            // tracking area above asks for `NSTrackingMouseMoved`; see that constant for why a
            // surface without it has no hover at all. Its absence was a real gap, not a style
            // choice: the other two backends both deliver a button-less move.
            decl.add_method(sel!(mouseMoved:), mouse_moved as extern "C" fn(&Object, Sel, id));
            // Secondary button. AppKit routes the right button through its own responder
            // methods, so without these a context menu (or any right-drag) never reached a
            // widget — the sibling `windows::canvas` has had the equivalent
            // `WM_RBUTTONDOWN`/`WM_RBUTTONUP` arms all along, and `MousePhase` carried the
            // `Secondary*` variants for exactly this purpose (rule #54: one enum, two
            // backends, and only one of them consuming it is a half-wired feature).
            decl.add_method(
                sel!(rightMouseDown:),
                right_mouse_down as extern "C" fn(&Object, Sel, id),
            );
            decl.add_method(sel!(rightMouseUp:), right_mouse_up as extern "C" fn(&Object, Sel, id));
            // Hover: AppKit calls both through the tracking area installed in
            // `updateTrackingAreas`, which is how a control learns the pointer entered or
            // left. **Both** selectors have to be registered: the area requests
            // `NSTrackingMouseEntered` as well, and an unimplemented responder method
            // raises rather than being ignored (see `mouse_entered`).
            decl.add_method(sel!(mouseEntered:), mouse_entered as extern "C" fn(&Object, Sel, id));
            decl.add_method(sel!(mouseExited:), mouse_exited as extern "C" fn(&Object, Sel, id));
            decl.add_method(
                sel!(updateTrackingAreas),
                update_tracking_areas as extern "C" fn(&Object, Sel),
            );
            decl.add_method(sel!(keyDown:), key_down as extern "C" fn(&Object, Sel, id));
            decl.add_method(sel!(keyUp:), key_up as extern "C" fn(&Object, Sel, id));
            // IME: the `NSTextInputClient` callbacks. AppKit's input method calls these from
            // `interpretKeyEvents:` (which `key_down` invokes first) and when the system input
            // window changes. Without them the backend declared `ime: true` in
            // `platform_impl.rs` while no composition could ever reach a widget (P-202).
            decl.add_method(
                sel!(hasMarkedText),
                has_marked_text as extern "C" fn(&Object, Sel) -> cocoa::base::BOOL,
            );
            decl.add_method(
                sel!(markedRange),
                marked_range as extern "C" fn(&Object, Sel) -> EncodedRange,
            );
            decl.add_method(
                sel!(selectedRange),
                selected_range as extern "C" fn(&Object, Sel) -> EncodedRange,
            );
            decl.add_method(
                sel!(validAttributesForMarkedText),
                valid_attributes_for_marked_text as extern "C" fn(&Object, Sel) -> id,
            );
            decl.add_method(
                sel!(attributedSubstringForProposedRange:actualRange:),
                attributed_substring
                    as extern "C" fn(&Object, Sel, EncodedRange, *mut c_void) -> id,
            );
            decl.add_method(
                sel!(setMarkedText:selectedRange:replacementRange:),
                set_marked_text as extern "C" fn(&Object, Sel, id, EncodedRange, EncodedRange),
            );
            decl.add_method(
                sel!(insertText:replacementRange:),
                insert_text as extern "C" fn(&Object, Sel, id, EncodedRange),
            );
            decl.add_method(sel!(unmarkText), unmark_text as extern "C" fn(&Object, Sel));
            decl.add_method(
                sel!(doCommandBySelector:),
                do_command_by_selector as extern "C" fn(&Object, Sel, Sel),
            );
            decl.add_method(
                sel!(firstRectForCharacterRange:actualRange:),
                first_rect_for_character_range
                    as extern "C" fn(&Object, Sel, EncodedRange, *mut c_void) -> NSRect,
            );
            decl.add_method(
                sel!(characterIndexForPoint:),
                character_index_for_point as extern "C" fn(&Object, Sel, NSPoint) -> NSUInteger,
            );
            // Touch: AppKit delivers finger contacts through these responder methods
            // rather than the mouse path. Without them the gesture engine never saw a
            // `TouchBegin`, so all eleven recognisers were reachable only from tests.
            //
            // Registered only with the `touch` capability: `Event::Touch*` does not
            // exist without it (see `crate::event::types`), so the handlers below are
            // gated the same way and a build without `touch` has nothing to install.
            #[cfg(feature = "touch")]
            {
                decl.add_method(
                    sel!(touchesBeganWithEvent:),
                    touches_began as extern "C" fn(&Object, Sel, id),
                );
                decl.add_method(
                    sel!(touchesMovedWithEvent:),
                    touches_moved as extern "C" fn(&Object, Sel, id),
                );
                decl.add_method(
                    sel!(touchesEndedWithEvent:),
                    touches_ended as extern "C" fn(&Object, Sel, id),
                );
                decl.add_method(
                    sel!(touchesCancelledWithEvent:),
                    touches_cancelled as extern "C" fn(&Object, Sel, id),
                );
            }
            decl.add_method(
                sel!(acceptsFirstResponder),
                accepts_first_responder as extern "C" fn(&Object, Sel) -> cocoa::base::BOOL,
            );
        }
        (decl.register() as *const Class) as usize
    })) as *const Class
}

/// The view uses AppKit's **native** coordinate system (`isFlipped == NO`).
///
/// Reporting `YES` made AppKit place the view's origin at the top of the
/// window's content area, so a canvas at `(0, 0)` received `drawRect:` with a
/// rect of `(0, -28, 900, 648)` — the title-bar offset — and rendered entirely
/// above the visible region. Keeping the default keeps the drawn rect aligned
/// with the view's own bounds; the blit itself is orientation-preserving (see
/// `cg::blit_rgba`), so no flip is needed here either.
extern "C" fn is_flipped(_this: &Object, _cmd: Sel) -> cocoa::base::BOOL {
    cocoa::base::NO
}

/// `-acceptsFirstResponder` returns YES so the canvas can receive key events.
extern "C" fn accepts_first_responder(_this: &Object, _cmd: Sel) -> cocoa::base::BOOL {
    YES
}

/// Tells the library that AppKit is about to redraw one of its own views for `id`.
///
/// # Why the platform's own repaint is announced
///
/// A canvas view owns its pixels, so asking AppKit (`setNeedsDisplay:`) is the platform's
/// job and not something to route back through the library (BLUE24 §7.1). But the library
/// still has to **know**, or three things stop being true at once: the frame's damage account
/// would describe repaints the platform made without it, the still-frame guarantee would be
/// unprovable, and a mixed window would submit one interaction twice (BLUE24 §7.2).
///
/// This is the macOS spelling of the same announcement `platform::linux::canvas`
/// makes; both reach the one ledger, so a frame's account is the same whichever backend
/// produced it.
fn note_platform_surface_repaint(id: ObjectId) {
    crate::notify_platform_surface_repaint(id, None);
}

/// `-mouseExited:` clears the hover target.
///
/// AppKit delivers this through a tracking area (installed in `updateTrackingAreas`),
/// and it is the one case the coordinate-based hover transition cannot observe: the
/// pointer is outside the view, so a previously hovered control would stay
/// highlighted. Repainting is requested so the cleared state becomes visible.
extern "C" fn mouse_exited(this: &Object, _cmd: Sel, _event: id) {
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view.
        unsafe {
            let view = this as *const Object as id;
            crate::widget::runtime::clear_hover(Point::new(0, 0));
            let _: () = msg_send![view, setNeedsDisplay: YES];
            // The hover that just cleared belonged to this view's widget, so the redraw is
            // this surface's; announcing it keeps the frame's account complete (§7.2).
            if let Some(widget_id) = widget_id_of(view) {
                note_platform_surface_repaint(widget_id);
            }
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while handling mouseExited:");
    }
}

/// `-mouseEntered:` re-establishes the hover target.
///
/// # Why an enter handler is required, not merely symmetric
///
/// The tracking area installed by [`install_tracking_area`] requests both
/// `NSTrackingMouseEntered` **and** `NSTrackingMouseExited`. AppKit therefore sends
/// `-mouseEntered:` to the owner whenever the pointer crosses in, and a view that does
/// not implement the selector does not merely miss the event: AppKit's default
/// `NSView` implementation of the tracking-area protocol calls
/// `doesNotRecognizeSelector:`, which raises `NSInvalidArgumentException`. A foreign
/// exception cannot unwind through Rust, so the process **aborts**.
///
/// It is also a real capability gap: `clear_hover` runs on the way out and nothing ever
/// re-enters, so a control hovered by moving *into* the surface (rather than by moving
/// within it) stayed unhighlighted. `-mouseEntered:` carries a coordinate in window
/// space, which is converted the same way a click is and handed to the router, so the
/// control under the pointer is entered exactly as a move would enter it.
extern "C" fn mouse_entered(this: &Object, _cmd: Sel, event: id) {
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view; `event` is the NSEvent AppKit passed to
        // the tracking-area message, valid for the duration of this call.
        unsafe {
            let view = this as *const Object as id;
            let Some(widget_id) = widget_id_of(view) else { return };
            let Some(local) = event_local_point(view, event) else { return };
            let origin = view_origin(view);
            let position = Point::new(origin.x + local.x, origin.y + local.y);
            // Routed rather than applied directly: the router is what owns the enter/leave
            // pair and updates the previous-target cell, so an enter delivered here and a
            // move delivered beside it cannot produce two enters for one control.
            crate::platform::platform_facts().route_pointer_event(
                widget_id,
                &Event::MouseMove { pos: position },
                position,
            );
            let _: () = msg_send![view, setNeedsDisplay: YES];
            note_platform_surface_repaint(widget_id);
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while handling mouseEntered:");
    }
}

/// Installs the tracking area that makes `-mouseExited:` fire.
///
/// AppKit rebuilds tracking areas whenever the view's geometry changes, so the areas
/// are replaced rather than appended — appending on every call would leak an area per
/// resize. `NSTrackingActiveInKeyWindow` is used so hover follows the same rule as
/// clicks (an inactive window does not highlight controls under the pointer).
///
/// # Safety
/// `view` must be a live `NSView` and the call must run on the main thread.
unsafe fn install_tracking_area(view: id) {
    let existing: id = msg_send![view, trackingAreas];
    if existing != nil {
        let count: usize = msg_send![existing, count];
        for _ in 0..count {
            let area: id = msg_send![existing, objectAtIndex: 0usize];
            if area != nil {
                let _: () = msg_send![view, removeTrackingArea: area];
            }
        }
    }
    let bounds: NSRect = msg_send![view, bounds];
    let area: id = msg_send![class!(NSTrackingArea), alloc];
    let area: id = msg_send![area,
        initWithRect: bounds
        options: TRACKING_ACTIVE_IN_KEY_WINDOW | TRACKING_MOUSE_ENTERED | TRACKING_MOUSE_EXITED | TRACKING_MOUSE_MOVED | TRACKING_IN_VISIBLE_RECT
        owner: view
        userInfo: std::ptr::null::<Object>()];
    if area != nil {
        let _: () = msg_send![view, addTrackingArea: area];
        let _: () = msg_send![area, release];
    }
}

/// `NSTrackingArea` option: report enter/exit while the window is key.
const TRACKING_ACTIVE_IN_KEY_WINDOW: usize = 0x0040;
/// `NSTrackingArea` option: send `-mouseEntered:`.
const TRACKING_MOUSE_ENTERED: usize = 0x0001;
/// `NSTrackingArea` option: send `-mouseExited:`.
const TRACKING_MOUSE_EXITED: usize = 0x0002;
/// `NSTrackingArea` option: send `-mouseMoved:` while the pointer is inside.
///
/// # Why hover needs this one specifically
///
/// AppKit delivers `-mouseMoved:` **only** to a view that asked for it. `-mouseDragged:`
/// (button held) and the tracking-area enter/exit pair are separate messages, so a
/// surface that registers only those three learns where the pointer *is* when a button
/// goes down and when it crosses the boundary — but never while it travels between two
/// controls inside the view.
///
/// That is the whole of hover: `widget::runtime::dispatch_pointer_event` synthesises the
/// `MouseEnter`/`MouseLeave` pair from a plain move (see `dispatch_hover_transition`), and
/// Windows (`WM_MOUSEMOVE`) and GTK (`connect_motion_notify_event`) both deliver one with
/// no button held. Without this option the macOS canvas was the one backend where no
/// control ever highlighted under the pointer.
const TRACKING_MOUSE_MOVED: usize = 0x0004;
/// `NSTrackingArea` option: track within the view's visible rect.
const TRACKING_IN_VISIBLE_RECT: usize = 0x0080;

/// `-updateTrackingAreas` reinstalls the tracking area after a geometry change.
extern "C" fn update_tracking_areas(this: &Object, _cmd: Sel) {
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view.
        unsafe {
            let view = this as *const Object as id;
            install_tracking_area(view);
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while updating tracking areas");
    }
}

/// Converts an AppKit event's window location into canvas-local coordinates.
///
/// `locationInWindow` is bottom-up; the canvas is flipped, so the conversion has
/// to go through `convertPoint:fromView:` rather than subtracting.
///
/// # Safety
/// `view` and `event` must be live AppKit objects; `event` may be null, which reads as `None`.
unsafe fn event_local_point(view: id, event: id) -> Option<Point> {
    if event == nil {
        return None;
    }
    let window_point: NSPoint = msg_send![event, locationInWindow];
    Some(local_point(view, window_point))
}

/// Reads an AppKit event's modifier flags, or `0` for a null event.
///
/// `NSEvent`'s `modifierFlags` is the same source [`super::accelerator::map_modifiers`] reads
/// for keys, so a pointer press and a key press report the same bitfield for the same held keys.
///
/// # Safety
/// `event` must be a live `NSEvent` or null; a null event reads as zero modifiers.
unsafe fn ns_event_modifier_flags(event: id) -> u64 {
    if event == nil {
        return 0;
    }
    let flags: u64 = msg_send![event, modifierFlags];
    flags
}

/// Reads `NSEvent.clickCount`, the number of presses in the current click run.
///
/// Returns `0` for a null event, which callers compare with `>= 2`, so a missing
/// event degrades to a single click rather than panicking. `clickCount` is an
/// `NSInteger`, i.e. `isize` in the C ABI the runtime uses here.
///
/// # Safety
/// `event` must be a live `NSEvent` or null; a null event reads as zero clicks.
unsafe fn click_count(event: id) -> isize {
    if event == nil {
        return 0;
    }
    msg_send![event, clickCount]
}

/// Returns the canvas view's origin within its parent.
///
/// AppKit reports pointer positions in view-local space, but widget geometry in this
/// library is absolute, so the origin is added back before hit-testing. `frame` is
/// read live rather than cached because AppKit is free to move the view (auto layout,
/// a resize) without telling this module.
///
/// # Safety
/// `view` must be a live `NSView` on the main thread.
unsafe fn view_origin(view: id) -> Point {
    let frame: NSRect = msg_send![view, frame];
    Point::new(frame.origin.x as i32, frame.origin.y as i32)
}

/// Reads the modifier bitfield out of an AppKit event using the shared mapping.
extern "C" fn mouse_down(this: &Object, _cmd: Sel, event: id) {
    // A second primary press inside the system's double-click interval is its own
    // event ([`Event::MouseDoubleClick`]), not a press with a higher count: widgets
    // that act on a double click (an in-place editor, a list row) match on the
    // variant. AppKit reports the run length in `clickCount`, which is where the
    // interval's own definition lives, so this module never re-derives one.
    // SAFETY: `event` is the NSEvent AppKit passed to this selector; `clickCount` is
    // read-only NSView API and the call is bounded by the `catch_unwind` in
    // `forward_mouse` for the dispatch half. A null event is handled inside
    // `click_count`, which returns 0.
    if unsafe { click_count(event) } >= 2 {
        forward_mouse(this, event, MousePhase::DoubleClick);
        return;
    }
    forward_mouse(this, event, MousePhase::Press);
}

extern "C" fn mouse_up(this: &Object, _cmd: Sel, event: id) {
    forward_mouse(this, event, MousePhase::Release);
}

extern "C" fn mouse_dragged(this: &Object, _cmd: Sel, event: id) {
    forward_mouse(this, event, MousePhase::Drag);
}

/// `-mouseMoved:` — the pointer travelled with **no** button held.
///
/// A drag and a move both reach the widget as [`Event::MouseMove`], but they are not the
/// same repaint obligation: a drag must redraw on every sample, a hover move only when
/// the hover target changes. [`MousePhase::Move`] carries that distinction into
/// [`forward_mouse`].
extern "C" fn mouse_moved(this: &Object, _cmd: Sel, event: id) {
    forward_mouse(this, event, MousePhase::Move);
}

/// `-rightMouseDown:` — the secondary button went down.
///
/// A distinct responder method from `-mouseDown:`, so the phase (and therefore the
/// button the widget sees) cannot be confused with the primary one.
extern "C" fn right_mouse_down(this: &Object, _cmd: Sel, event: id) {
    forward_mouse(this, event, MousePhase::SecondaryPress);
}

/// `-rightMouseUp:` — the secondary button came up.
extern "C" fn right_mouse_up(this: &Object, _cmd: Sel, event: id) {
    forward_mouse(this, event, MousePhase::SecondaryRelease);
}

/// Which touch responder method AppKit called.
#[cfg(feature = "touch")]
#[derive(Clone, Copy)]
enum TouchPhase {
    Began,
    Moved,
    Ended,
    /// AppKit withdrew the contact: abandon the gesture without committing it.
    Cancelled,
}

/// `-touchesBeganWithEvent:` — one or more fingers landed on the canvas.
#[cfg(feature = "touch")]
extern "C" fn touches_began(this: &Object, _cmd: Sel, event: id) {
    forward_touches(this, event, TouchPhase::Began);
}

/// `-touchesMovedWithEvent:` — a tracked finger moved.
#[cfg(feature = "touch")]
extern "C" fn touches_moved(this: &Object, _cmd: Sel, event: id) {
    forward_touches(this, event, TouchPhase::Moved);
}

/// `-touchesEndedWithEvent:` — a tracked finger lifted.
#[cfg(feature = "touch")]
extern "C" fn touches_ended(this: &Object, _cmd: Sel, event: id) {
    forward_touches(this, event, TouchPhase::Ended);
}

/// `-touchesCancelledWithEvent:` — AppKit withdrew the contact.
///
/// Carried as its own `Cancelled` phase rather than an end (D09-EVT-02): a cancelled
/// contact must still terminate the recogniser's tracking (a `TouchBegin` with no
/// terminator leaves `PinchGesture` holding a phantom finger), but it must **not** be
/// treated as a successful lift. The internal cancel event lets controls reset their
/// latches without firing `clicked`/`toggled`/a stroke commit.
#[cfg(feature = "touch")]
extern "C" fn touches_cancelled(this: &Object, _cmd: Sel, event: id) {
    forward_touches(this, event, TouchPhase::Cancelled);
}

/// Translates AppKit touches into widget touch events and delivers them.
///
/// # Why the gesture engine needs this
///
/// `is_touch()` accepts only `Touch*` and gesture variants, so with no backend emitting
/// `TouchBegin` the engine's `process` was never reached by real input and all eleven
/// recognisers were exercised only by unit tests. AppKit reports finger contacts here
/// rather than through `mouseDown:`.
///
/// # Coordinates
///
/// `NSTouch` reports a *normalized* position in `0.0..=1.0` relative to the view, which
/// is resolution-independent and unaffected by the view's backing scale. It is scaled by
/// the view's bounds and then offset by the canvas origin, so a touch and a click at the
/// same place resolve to the same absolute point.
///
/// # Identity
///
/// `NSTouch.identity` is a stable per-contact object, which is exactly what `TouchId`
/// must be for the recognisers to follow a finger across move and end. Its pointer is
/// used as the id: AppKit guarantees it identifies the contact for its whole lifetime,
/// and the address is only ever compared for equality.
///
/// # Feature gate
///
/// Compiled only with `touch`, together with the four responder methods that call it:
/// `Event::TouchBegin`/`TouchMove`/`TouchEnd` are themselves gated in
/// `crate::event::types`, so there is nothing to translate without the capability.
#[cfg(feature = "touch")]
fn forward_touches(this: &Object, event: id, phase: TouchPhase) {
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view; `event` is the NSEvent AppKit passed
        // to the selector, valid for the duration of this call.
        unsafe {
            let view = this as *const Object as id;
            if event == nil {
                return;
            }
            let Some(widget_id) = widget_id_of(view) else { return };
            let origin = view_origin(view);
            let bounds: NSRect = msg_send![view, bounds];

            // `touchesBeganWithEvent:` carries the new contacts in the event's touch
            // set; the moved/ended variants report the same contacts, so all three read
            // the event's set rather than a per-phase selector.
            let all_touches: id = msg_send![event, touchesMatchingPhase: 0u64 inView: view];
            if all_touches == nil {
                return;
            }
            let count: u64 = msg_send![all_touches, count];
            let mut delivered = false;
            for index in 0..count {
                let touch: id = msg_send![all_touches, objectAtIndex: index];
                if touch == nil {
                    continue;
                }
                let normalized: NSPoint = msg_send![touch, normalizedPosition];
                let local_x = (normalized.x * bounds.size.width).round() as i32;
                let local_y = (normalized.y * bounds.size.height).round() as i32;
                // The touch id is the contact's identity pointer. `TouchId` is a u64,
                // and the recognisers only compare it, never dereference it.
                let identity: id = msg_send![touch, identity];
                let touch_id = identity as u64;
                let position = Point::new(origin.x + local_x, origin.y + local_y);
                let translated = match phase {
                    TouchPhase::Began => Event::TouchBegin { pos: position, touch_id },
                    TouchPhase::Moved => Event::TouchMove { pos: position, touch_id },
                    TouchPhase::Ended => Event::TouchEnd { pos: position, touch_id },
                    // The internal touch-cancel event: the translator and touch-aware
                    // controls clear state without synthesising a completed release
                    // (D09-EVT-02).
                    TouchPhase::Cancelled => {
                        crate::event::translator::touch_cancel(position, touch_id)
                    }
                };
                if crate::platform::platform_facts().route_pointer_event(
                    widget_id,
                    &translated,
                    position,
                ) {
                    delivered = true;
                }
            }
            if delivered {
                let _: () = msg_send![view, setNeedsDisplay: YES];
                note_platform_surface_repaint(widget_id);
            }
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while forwarding a touch event");
    }
}
/// Translates an AppKit mouse event into a widget [`Event`] and delivers it.
///
/// Routing goes through the platform's hit test so a click on a widget nested inside
/// the mounted one reaches that widget, rather than always reaching the surface owner.
fn forward_mouse(this: &Object, event: id, phase: MousePhase) {
    // Input may start an animation; move an idle heartbeat to the next millisecond so the first
    // frame is not one idle interval late (PL4-01).
    crate::platform::macos_heartbeat::expedite();
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view; `event` is an NSEvent AppKit
        // passed to the selector, valid for the duration of this call.
        unsafe {
            let view = this as *const Object as id;
            let Some(widget_id) = widget_id_of(view) else { return };
            let Some(local) = event_local_point(view, event) else { return };
            let origin = view_origin(view);
            let position = Point::new(origin.x + local.x, origin.y + local.y);
            let modifiers = super::accelerator::map_modifiers(ns_event_modifier_flags(event));
            let translated = match phase {
                MousePhase::Press => Event::mouse_press_with(position.x, position.y, 1, modifiers),
                MousePhase::Release => Event::MouseRelease { pos: position, button: 1, modifiers },
                MousePhase::Drag | MousePhase::Move => Event::MouseMove { pos: position },
                MousePhase::SecondaryPress => Event::mouse_press_with(
                    position.x,
                    position.y,
                    crate::event::mouse_button::SECONDARY,
                    modifiers,
                ),
                MousePhase::SecondaryRelease => Event::MouseRelease {
                    pos: position,
                    button: crate::event::mouse_button::SECONDARY,
                    modifiers,
                },
                MousePhase::DoubleClick => {
                    Event::mouse_double_click(position.x, position.y, 1, modifiers)
                }
            };
            // A hover move that stayed inside the same control changes nothing on screen.
            // It used to repaint the whole window anyway, which made pointer movement over a
            // large window cost a full software frame per sample. Reading the hover target
            // before and after is the exact question the move can change; every other phase
            // (press, release, drag, double click) owes a repaint unconditionally.
            let hover_before = if matches!(phase, MousePhase::Move) {
                crate::widget::runtime::hovered_widget()
            } else {
                None
            };
            let delivered = crate::platform::platform_facts().route_pointer_event(
                widget_id,
                &translated,
                position,
            );
            if !delivered {
                log::debug!("[macos] canvas: mouse event dropped, id={widget_id} is not mounted");
                return;
            }
            if matches!(
                phase,
                MousePhase::Press | MousePhase::SecondaryPress | MousePhase::DoubleClick
            ) {
                // A click can move focus to a nested control; take the keyboard so
                // subsequent keys are delivered to this view.
                let window: id = msg_send![view, window];
                if window != nil {
                    let _: () = msg_send![window, makeFirstResponder: view];
                }
            }
            let hover_changed = !matches!(phase, MousePhase::Move)
                || hover_before != crate::widget::runtime::hovered_widget();
            if !hover_changed {
                return;
            }
            // The widget's state changed, so ask AppKit to repaint it. Telling the library
            // too is what keeps a frame's account complete and stops the native and
            // self-painted worlds from counting one interaction twice (BLUE24 §7.2).
            let _: () = msg_send![view, setNeedsDisplay: YES];
            note_platform_surface_repaint(widget_id);
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while forwarding a mouse event");
    }
}

/// Translates a key event into a widget [`Event`] and delivers it.
///
/// AppKit's input method gets first refusal through `interpretKeyEvents:`. When the input
/// method consumes the key (a marked-text update, a commit, or a plain character it turned
/// into `insertText:`) the callback sets `IME_HANDLED` and this path stops. Everything else —
/// arrows, Tab, chords — falls through to the translation below, so no key is swallowed.
///
/// Non-printing keys go through as [`Event::KeyPress`]; printable characters are
/// delivered as [`Event::TextInput`] so the widget's text path (including its
/// auto-pairing and IME handling) is the one that runs.
///
/// Tab is consumed here to move focus: it is not a printable character, so forwarding
/// it to the widget would be a no-op and the user could never leave the first control.
extern "C" fn key_down(this: &Object, _cmd: Sel, event: id) {
    crate::platform::macos_heartbeat::expedite();
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view; `event` is the NSEvent AppKit
        // delivered to this selector.
        unsafe {
            let view = this as *const Object as id;
            let Some(widget_id) = widget_id_of(view) else { return };
            // Give the input method first refusal. `interpretKeyEvents:` calls back into the
            // `NSTextInputClient` methods registered on this class; the callbacks set
            // `IME_HANDLED` when they consumed the event. The flag is reset afterwards so a
            // callback invoked later (an asynchronous composition update) cannot affect the
            // next key.
            IME_INTERPRETING.set(true);
            IME_HANDLED.set(false);
            let events = NSArray::arrayWithObjects(nil, &[event]);
            let _: () = msg_send![view, interpretKeyEvents: events];
            let handled = IME_HANDLED.get();
            IME_INTERPRETING.set(false);
            if handled {
                return;
            }
            let translated_key = super::types::translate_key_event(event);
            let modifiers = translated_key.modifiers;
            // AppKit reports Tab as keycode 48 with no printable characters. The
            // widget-layer modifier bit for Shift is 1 (see `Modifiers::from_event_bits`).
            const WIDGET_SHIFT: u32 = 1;
            // A control chord is a command, not content: `⌘C`/`⌃C` must reach the
            // control's key handler (67 with the primary bit) instead of being typed as
            // the letter `c`. Option is deliberately *not* a chord here: on macOS it is
            // how a text field types an accented character (`⌥e` → `´`).
            const WIDGET_CONTROL: u32 = 2;
            const WIDGET_META: u32 = 8;
            if u32::from(translated_key.appkit_key_code) == KEY_TAB {
                crate::widget::window::focus_next_in_window(modifiers & WIDGET_SHIFT == 0);
                let _: () = msg_send![view, setNeedsDisplay: YES];
                note_platform_surface_repaint(widget_id);
                return;
            }
            let chord = modifiers & (WIDGET_CONTROL | WIDGET_META) != 0;
            let translated = if chord {
                // `charactersIgnoringModifiers` is the key's text with ⌘/⌃ stripped, so
                // `⌘A` answers `"a"`. The framework key code for that is `65` (upper
                // case), which is what `LineEdit` matches for `Primary+A`.
                Event::KeyPress {
                    key: translated_key.logical_key_with_ignored_modifiers,
                    modifiers,
                }
            } else if let Some(text) = translated_key.text {
                Event::TextInput { text }
            } else {
                Event::KeyPress { key: translated_key.logical_key, modifiers }
            };
            // Keys follow focus: with nothing focused, the surface owner keeps them.
            let target = crate::widget::runtime::focused_widget().unwrap_or(widget_id);
            if !crate::widget::runtime::dispatch_event(target, &translated) {
                log::debug!("[macos] canvas: key event dropped, id={target} is not mounted");
                return;
            }
            let _: () = msg_send![view, setNeedsDisplay: YES];
            note_platform_surface_repaint(target);
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while forwarding a key event");
    }
}

/// AppKit's key-up selector.
///
/// # Why the release half has to be forwarded
///
/// `Event::KeyRelease` is published and consumed (`base.rs` turns it into `key_up`), but no
/// backend produced it before this arm: a control that tracks a held key could never learn it came
/// up. AppKit sends `keyUp:` for every key it sent `keyDown:` for, so registering the method is
/// what makes the variant reachable. `windows::types` has the same fix on Win32 and
/// `linux::canvas` on GTK, so the three desktop backends agree.
///
/// No printable-character branch: a release produces no text, so `KeyRelease` is the only event
/// this can be. Tab is not special-cased either — focus traversal happened on the press, and
/// repeating it here would move focus twice for one Tab.
extern "C" fn key_up(this: &Object, _cmd: Sel, event: id) {
    crate::platform::macos_heartbeat::expedite();
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view; `event` is the NSEvent AppKit
        // delivered to this selector.
        unsafe {
            let view = this as *const Object as id;
            let Some(widget_id) = widget_id_of(view) else { return };
            let translated_key = super::types::translate_key_event(event);
            let released = Event::KeyRelease {
                key: translated_key.logical_key_with_ignored_modifiers,
                modifiers: translated_key.modifiers,
            };
            // Keys follow focus, the same rule `key_down` applies, so a release reaches the
            // control its press did.
            let target = crate::widget::runtime::focused_widget().unwrap_or(widget_id);
            if !crate::widget::runtime::dispatch_event(target, &released) {
                log::debug!("[macos] canvas: key release dropped, id={target} is not mounted");
                return;
            }
            let _: () = msg_send![view, setNeedsDisplay: YES];
            note_platform_surface_repaint(target);
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while forwarding a key release event");
    }
}

/// AppKit virtual key code for Tab (not a character code).
const KEY_TAB: u32 = 48;

// ── NSTextInputClient ──
//
// AppKit calls these on the canvas view. Each one mirrors the objc2 canvas
// (`macos_objc2/native.rs`, BLUE28 B28.12) so both macOS backends drive the same
// `MacOsImeBridge` state machine identically. The bridge is shared with
// `Platform::ime_bridge()` (see `macos::types::ime_bridge`), which is what lets a composition
// reach the control the widget runtime has focused.

/// `-hasMarkedText`: whether a composition is in progress.
extern "C" fn has_marked_text(_this: &Object, _cmd: Sel) -> cocoa::base::BOOL {
    if super::types::ime_bridge().has_marked_text() {
        YES
    } else {
        NO
    }
}

/// `-markedRange`: the composed range in UTF-16 units, or `NSNotFound` when nothing is marked.
extern "C" fn marked_range(_this: &Object, _cmd: Sel) -> EncodedRange {
    match super::types::ime_bridge().get_marked_text() {
        Some(text) => EncodedRange(NSRange::new(0, text.encode_utf16().count() as NSUInteger)),
        None => EncodedRange(NSRange::new(NSNotFound as NSUInteger, 0)),
    }
}

/// `-selectedRange`: the caret sits at the end of the composition, matching objc2.
extern "C" fn selected_range(_this: &Object, _cmd: Sel) -> EncodedRange {
    let length =
        super::types::ime_bridge().get_marked_text().map_or(0, |text| text.encode_utf16().count());
    EncodedRange(NSRange::new(length as NSUInteger, 0))
}

/// `-validAttributesForMarkedText`: plain text needs no attributes, so the set is empty.
extern "C" fn valid_attributes_for_marked_text(_this: &Object, _cmd: Sel) -> id {
    // SAFETY: `+[NSArray array]` returns an autoreleased empty array owned by the call's pool.
    unsafe { NSArray::array(nil) }
}

/// `-attributedSubstringForProposedRange:actualRange:`: the widget layer owns the text, so the
/// surface has none to hand back.
extern "C" fn attributed_substring(
    _this: &Object,
    _cmd: Sel,
    _range: EncodedRange,
    actual_range: *mut c_void,
) -> id {
    if !actual_range.is_null() {
        // SAFETY: AppKit passes a writable `NSRange` out-parameter or null; the null case is
        // checked, and `NSRange` is the type AppKit named in the selector.
        unsafe { *(actual_range as *mut NSRange) = NSRange::new(0, 0) };
    }
    nil
}

/// `-setMarkedText:selectedRange:replacementRange:`: records the composition and delivers it as
/// `Event::ImePreedit` to the focused control.
extern "C" fn set_marked_text(
    this: &Object,
    _cmd: Sel,
    string: id,
    selected_range: EncodedRange,
    _replacement_range: EncodedRange,
) {
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view; `string` is the object AppKit passed.
        unsafe {
            let text = if string == nil {
                // AppKit spells "remove the marked text" as a nil argument. Treating it as an
                // empty composition is what actually clears the state (and matches what the GTK
                // context does on `preedit-end`); returning early would leave the old preedit
                // painted.
                String::new()
            } else {
                let Some(text) = text_of(string) else { return };
                text
            };
            if IME_INTERPRETING.get() {
                IME_HANDLED.set(true);
            }
            let bridge = super::types::ime_bridge();
            let bridge_had_focus = bridge.focused_widget_id().is_some();
            bridge.set_marked_text(
                &text,
                selected_range.0.location as i32,
                selected_range.0.location.saturating_add(selected_range.0.length) as i32,
            );
            // The bridge delivers both updates and withdrawals when it has focus.
            if !bridge_had_focus {
                if let Some(target) = ime_target(this) {
                    let composition = bridge.composition().unwrap_or_default();
                    let _ = crate::platform::ime::deliver_composition_owned(target, composition);
                }
            }
            redraw_canvas(this);
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while updating IME composition");
    }
}

/// `-insertText:replacementRange:`: a commit at the end of a composition, or a plain key AppKit
/// translated into text.
extern "C" fn insert_text(this: &Object, _cmd: Sel, string: id, _replacement_range: EncodedRange) {
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view; `string` is the object AppKit passed.
        unsafe {
            let Some(text) = text_of(string) else { return };
            if IME_INTERPRETING.get() {
                IME_HANDLED.set(true);
            }
            let bridge = super::types::ime_bridge();
            if bridge.has_marked_text() {
                // A commit at the end of a composition. `commit_text` clears the marked range and
                // delivers `Event::ImeCommit` to the bridge's focused widget.
                if bridge.focused_widget_id().is_some() {
                    bridge.commit_text(&text);
                } else if let Some(target) = ime_target(this) {
                    // No runtime focus reached the bridge, but this canvas still knows which
                    // control it presents: clear the preview, then commit there.
                    bridge.discard_marked_text();
                    let _ = crate::platform::ime::deliver_composition_owned(
                        target,
                        crate::platform::ime::ImeComposition::default(),
                    );
                    let _ = crate::platform::ime::deliver_commit(target, &text);
                }
            } else if let Some(target) = ime_target(this) {
                // A plain key that AppKit translated into text. It travels as `TextInput` so a
                // control's text path runs exactly as it did before IME was wired.
                if !crate::widget::runtime::dispatch_event(target, &Event::TextInput { text }) {
                    log::debug!("[macos] canvas: IME text dropped, id={target} is not mounted");
                }
            }
            redraw_canvas(this);
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while forwarding IME text");
    }
}

/// `-unmarkText`: the input method withdrew its composition without committing.
extern "C" fn unmark_text(this: &Object, _cmd: Sel) {
    clear_composition(this);
}

/// `-doCommandBySelector:`: `interpretKeyEvents:` reached a command key it did not turn into
/// text. A composition can no longer become text, so it is discarded; the key itself is **not**
/// marked handled, which is what lets `key_down` forward it as a `KeyPress`.
extern "C" fn do_command_by_selector(this: &Object, _cmd: Sel, _selector: Sel) {
    clear_composition(this);
}

/// `-firstRectForCharacterRange:actualRange:`: return the focused control's caret anchor in screen
/// coordinates.
extern "C" fn first_rect_for_character_range(
    this: &Object,
    _cmd: Sel,
    range: EncodedRange,
    actual_range: *mut c_void,
) -> NSRect {
    if !actual_range.is_null() {
        // SAFETY: see `attributed_substring`; the caller owns the out-parameter.
        unsafe { *(actual_range as *mut NSRange) = range.0 };
    }
    // SAFETY: `this` is the live canvas view AppKit is asking about.
    unsafe {
        let view = this as *const Object as id;
        let position = super::types::ime_bridge().candidate_window_position();
        let rect =
            NSRect::new(NSPoint::new(position.x as f64, position.y as f64), NSSize::new(1.0, 1.0));
        let window: id = msg_send![view, window];
        if window == nil {
            rect
        } else {
            let bounds: NSRect = msg_send![view, bounds];
            let view_rect = NSRect::new(
                NSPoint::new(rect.origin.x, bounds.size.height - rect.origin.y - rect.size.height),
                rect.size,
            );
            let window_rect: NSRect = msg_send![view, convertRect: view_rect toView: nil];
            NSWindow::convertRectToScreen_(window, window_rect)
        }
    }
}

/// `-characterIndexForPoint:`: the surface has no indexable text (the control owns it).
extern "C" fn character_index_for_point(_this: &Object, _cmd: Sel, _point: NSPoint) -> NSUInteger {
    0
}

/// Discards the bridge's composition and clears the widget's preview.
///
/// AppKit calls `unmarkText` and `doCommandBySelector:` even when nothing is marked, so the work
/// is conditional: an arrow key must not emit an empty `ImePreedit` per keystroke.
fn clear_composition(this: &Object) {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let bridge = super::types::ime_bridge();
        if !bridge.has_marked_text() {
            return;
        }
        let bridge_had_focus = bridge.focused_widget_id().is_some();
        bridge.discard_marked_text();
        if !bridge_had_focus {
            // An empty composition is how a control is told to stop painting its preedit; the
            // GTK backend sends the same event on `preedit-end`.
            if let Some(target) = ime_target(this) {
                let _ = crate::platform::ime::deliver_composition_owned(
                    target,
                    crate::platform::ime::ImeComposition::default(),
                );
            }
        }
        redraw_canvas(this);
    }));
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while clearing IME composition");
    }
}

/// Asks AppKit to repaint this canvas and records the native redraw for the frame ledger.
fn redraw_canvas(this: &Object) {
    // SAFETY: `this` is the live canvas view AppKit called; the call runs on the main thread.
    unsafe {
        let view = this as *const Object as id;
        let _: () = msg_send![view, setNeedsDisplay: YES];
        if let Some(target) = ime_target(this) {
            note_platform_surface_repaint(target);
        }
    }
}

/// The control an IME callback should deliver to: the widget runtime's focus, or this view's
/// widget when no control has taken focus.
///
/// The fallback keeps a composition usable on a surface whose control never received a click (a
/// canvas created with focus already inside it), and it is the same rule the key path applies
/// (`focused_widget().unwrap_or(widget_id)`).
fn ime_target(this: &Object) -> Option<ObjectId> {
    // SAFETY: `this` is the live canvas view AppKit is calling back for.
    unsafe {
        crate::widget::runtime::focused_widget()
            .or_else(|| widget_id_of(this as *const Object as id))
    }
}

/// Reads the text AppKit passes to `insertText:`/`setMarkedText:`.
///
/// The argument is documented as an `NSString` or an `NSAttributedString`; both are accepted and
/// anything else is ignored rather than reinterpreted.
///
/// # Safety
/// `object` must be the argument AppKit supplied to one of those selectors.
unsafe fn text_of(object: id) -> Option<String> {
    if object == nil {
        return None;
    }
    let is_string: cocoa::base::BOOL = msg_send![object, isKindOfClass: class!(NSString)];
    let string_object: id = if is_string == YES {
        object
    } else {
        let is_attributed: cocoa::base::BOOL =
            msg_send![object, isKindOfClass: class!(NSAttributedString)];
        if is_attributed != YES {
            return None;
        }
        msg_send![object, string]
    };
    let utf8: *const std::os::raw::c_char = msg_send![string_object, UTF8String];
    if utf8.is_null() {
        return None;
    }
    Some(std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned())
}

/// Translates AppKit's dirty rectangle into a half-open band of frame rows.
///
/// The canvas reports `isFlipped == NO`, so AppKit's `drawRect:` rectangle has its origin at the
/// view's bottom-left while a frame buffer starts at its top row. The intersection is clamped to
/// the pixel bounds; `None` means "present the whole frame", which is also the answer for the
/// null/empty rectangle AppKit may pass.
fn dirty_row_range(dirty: NSRect, width: u32, height: u32) -> Option<(usize, usize)> {
    if width == 0 || height == 0 {
        return None;
    }
    if !dirty.origin.x.is_finite()
        || !dirty.origin.y.is_finite()
        || !dirty.size.width.is_finite()
        || !dirty.size.height.is_finite()
        || dirty.size.width <= 0.0
        || dirty.size.height <= 0.0
    {
        return None;
    }
    let width = width as f64;
    let height = height as f64;
    let min_x = dirty.origin.x.max(0.0);
    let max_x = (dirty.origin.x + dirty.size.width).min(width);
    let min_y = dirty.origin.y.max(0.0);
    let max_y = (dirty.origin.y + dirty.size.height).min(height);
    if max_x <= min_x || max_y <= min_y {
        return None;
    }
    if min_x <= 0.0 && max_x >= width && min_y <= 0.0 && max_y >= height {
        return None;
    }
    let first_row = (height - max_y).floor().max(0.0) as usize;
    let last_row = (height - min_y).ceil().min(height) as usize;
    (first_row < last_row).then_some((first_row, last_row))
}

/// `-drawRect:` renders the mounted widget and blits the frame.
///
/// Wrapped in `catch_unwind` because AppKit calls this from its own run loop; a
/// panic unwinding through an Objective-C frame is undefined behaviour.
///
/// The size still comes from `bounds`, never from `rect` (see the note below): a partial
/// invalidation hands a smaller rectangle, and sizing the frame from it would stretch the picture.
/// The rectangle is not ignored, though — it becomes the row band the blit converts and clips to,
/// so a cursor blink or a progress-bar step no longer pays a full-window conversion.
extern "C" fn draw_rect(this: &Object, _cmd: Sel, rect: NSRect) {
    let outcome = std::panic::catch_unwind(|| {
        // SAFETY: `this` is the live canvas view AppKit is asking to draw.
        unsafe {
            let view = this as *const Object as id;
            let Some(widget_id) = widget_id_of(view) else {
                log::error!("[macos] canvas: drawRect: on a view with no associated widget id");
                return;
            };
            // The size comes from `bounds`, not from `rect`: AppKit passes the *dirty*
            // rectangle to `drawRect:`, which for a partial invalidation is smaller
            // than the view. Sizing the frame from it would render the view into a
            // buffer the size of the damaged band, and the image would then be drawn
            // stretched into the wrong place.
            //
            // `render_frame_cached` rather than `render_frame`: it carries the previous
            // frame forward and repaints only the damage, so a widget in
            // `RepaintMode::Dirty` does not re-rasterise the whole view for a small
            // `setNeedsDisplayInRect:`. The returned frame is complete because
            // `CGContextDrawImage` presents a whole image.
            let bounds: NSRect = msg_send![view, bounds];
            let width = bounds.size.width.round().max(1.0) as u32;
            let height = bounds.size.height.round().max(1.0) as u32;
            let size = Size::new(width, height);
            // The cached frame is a full frame, so limiting the conversion to the damaged rows is
            // safe: rows outside the band are neither converted nor composited (the blit clips).
            let dirty_rows = dirty_row_range(rect, width, height);

            // A window's content view paints the window's own chrome **and every child**
            // (`render_frame_tree_cached_shared`), whereas a mounted surface is one widget in its
            // own box (`render_frame_cached`). Without this branch the client area of every cocoa window
            // stayed blank: `create_window` installed a plain `NSView` and ordinary controls are
            // never mounted surfaces, so nothing ever drew them. This is the cocoa spelling of
            // the window painter Linux, Windows and the objc2 backend each already have
            // (`render_frame_tree`); the cached form reuses the previous frame for an exposure
            // that follows no content change, rather than re-rasterising the whole tree.
            // See `docs/log/log-20261016-3.md` §11.
            let frame = if is_window_canvas(view) {
                // The view stores the **host** id `create_window` returned, while
                // `render_frame_tree_cached_shared` looks the widget up by its **registry** id;
                // translate here
                // (the same boundary the objc2 backend translates at). No association yet means
                // the window has not been adopted by a widget — a normal transient just after
                // `create_window`, so it is a debug note, not an error.
                let Some(widget) = crate::widget::runtime::widget_id_for_host_window(widget_id)
                else {
                    log::debug!(
                        "[macos] canvas: drawRect: host id={widget_id} has no owning widget yet; \
                         nothing to paint"
                    );
                    return;
                };
                crate::widget::runtime::render_frame_tree_cached_shared(widget, size, Color::WHITE)
            } else {
                crate::widget::runtime::render_frame_cached_shared(widget_id, size, Color::WHITE)
            };
            let Some(frame) = frame else {
                // The widget is not mounted (dropped while the view survived) or
                // refused to paint. Say so instead of leaving an unexplained blank.
                log::error!(
                    "[macos] canvas: drawRect: widget id={widget_id} produced no frame \
                     (unmounted, or it does not implement Draw)"
                );
                return;
            };
            // BLUE29 B29.13: when this window asked for the presentation path, offer the finished
            // frame to it instead of blitting. `true` means the frame is already on the target, so
            // blitting again would draw it twice through two paths.
            #[cfg(all(feature = "gpu", feature = "raw-window-handle"))]
            {
                let intent_key = crate::widget::runtime::widget_id_for_host_window(widget_id)
                    .unwrap_or(widget_id);
                if crate::render::present::window_intent(intent_key)
                    != crate::render::present::FramePresentation::Default
                {
                    // The sublayer stays attached after a target is dropped, so it is shown again
                    // here — a window that came back from `Default` must be able to present.
                    // SAFETY: this is `drawRect:` (already inside the canvas' unsafe block), i.e.
                    // the main thread, and `view` is live.
                    super::canvas_present::set_presented_layer_visible(view, true);
                }
                if super::canvas_present::present_through_target(
                    intent_key,
                    widget_id,
                    width,
                    height,
                    &frame,
                    dirty_rows,
                    is_window_canvas(view),
                ) {
                    return;
                }
                // This frame goes out as a blit, so the (possibly stale) presented sublayer must
                // not cover it. `has_target` keeps the default path free of any AppKit call.
                if crate::render::present::has_target(intent_key) {
                    // SAFETY: as above — main thread, live view.
                    super::canvas_present::set_presented_layer_visible(view, false);
                }
            }
            // `[NSGraphicsContext currentContext]` is a **class** method. Asking
            // the view for `currentContext` sends an unknown selector and AppKit
            // raises `NSInvalidArgumentException`, which aborts the process
            // because a foreign exception cannot unwind through Rust.
            // `[NSGraphicsContext currentContext]` is a **class** method. Asking
            let context: id = msg_send![class!(NSGraphicsContext), currentContext];
            if context == nil {
                log::error!(
                    "[macos] canvas: drawRect: +[NSGraphicsContext currentContext] was nil"
                );
                return;
            }
            let native: cg::CGContextRef = msg_send![context, CGContext];
            if !cg::blit_rgba(native, width, height, &frame, dirty_rows) {
                log::error!("[macos] canvas: drawRect: blit failed for {width}x{height}");
            }
        }
    });
    if outcome.is_err() {
        log::error!("[macos] canvas: panic while drawing a self-drawn widget");
    }
}

/// Reads the widget id associated with a canvas view.
///
/// Uses `objc_getAssociatedObject`, not KVC: `setValue:forKey:` requires the
/// class to be KVC-compliant for that key, and a plain `NSView` subclass is not
/// — it raises `NSUnknownKeyException`, which aborts the process because a
/// foreign exception cannot unwind through Rust.
///
/// # Safety
/// `view` must be a live `NSView` on the main thread.
unsafe fn widget_id_of(view: id) -> Option<ObjectId> {
    let value = objc_getAssociatedObject(view as *mut c_void, association_key() as *const c_void);
    if value.is_null() {
        return None;
    }
    let id = value as ObjectId;
    (id != 0).then_some(id)
}

/// # Safety
/// `view` must be a live canvas view on the AppKit main thread.
unsafe fn accessibility_target(view: id) -> Option<ObjectId> {
    let id = widget_id_of(view)?;
    if is_window_canvas(view) {
        crate::widget::runtime::widget_id_for_host_window(id)
    } else {
        Some(id)
    }
}

/// # Safety
/// `view` must be a live canvas view on the AppKit main thread.
unsafe fn accessibility_widget_role(view: id) -> Option<crate::platform::accessibility::A11yRole> {
    accessibility_target(view).and_then(|id| {
        crate::widget::runtime::with_widget(id, |widget| {
            crate::platform::accessibility::A11yRole::from(widget.kind())
        })
    })
}

extern "C" fn accessibility_element(this: &Object, _: Sel) -> BOOL {
    // SAFETY: AppKit invokes this selector on its live canvas on the main thread.
    let outcome = std::panic::catch_unwind(|| unsafe {
        let view = this as *const Object as id;
        accessibility_target(view)
            .and_then(|id| crate::widget::runtime::with_widget(id, |_| ()))
            .is_some()
    });
    match outcome {
        Ok(true) => YES,
        Ok(false) => NO,
        Err(_) => {
            log::error!("[macos] canvas: panic while reading accessibility element");
            NO
        }
    }
}

extern "C" fn accessibility_role(this: &Object, _: Sel) -> id {
    // SAFETY: AppKit calls on the main thread; its immutable role constants live for the process.
    let outcome = std::panic::catch_unwind(|| unsafe {
        use crate::platform::accessibility::A11yRole;
        let view = this as *const Object as id;
        let role = accessibility_widget_role(view);
        match role {
            Some(A11yRole::Button | A11yRole::Switch) => NSAccessibilityButtonRole,
            Some(A11yRole::Label | A11yRole::Heading | A11yRole::Paragraph) => {
                NSAccessibilityStaticTextRole
            }
            Some(A11yRole::TextField) => NSAccessibilityTextFieldRole,
            Some(A11yRole::CheckBox) => NSAccessibilityCheckBoxRole,
            Some(A11yRole::RadioButton) => NSAccessibilityRadioButtonRole,
            Some(A11yRole::Slider) => NSAccessibilitySliderRole,
            Some(A11yRole::ProgressBar) => NSAccessibilityProgressIndicatorRole,
            Some(A11yRole::List) => NSAccessibilityListRole,
            Some(A11yRole::Table) => NSAccessibilityTableRole,
            Some(A11yRole::Image) => NSAccessibilityImageRole,
            Some(A11yRole::Link) => NSAccessibilityLinkRole,
            Some(A11yRole::Group | A11yRole::StatusBar | A11yRole::ToolTip) => {
                NSAccessibilityGroupRole
            }
            Some(A11yRole::Window | A11yRole::Dialog | A11yRole::Alert) => {
                NSAccessibilityWindowRole
            }
            Some(A11yRole::Menu) => NSAccessibilityMenuRole,
            Some(A11yRole::MenuItem) => NSAccessibilityMenuItemRole,
            Some(A11yRole::Tab) => NSAccessibilityTabGroupRole,
            Some(A11yRole::ComboBox) => NSAccessibilityComboBoxRole,
            Some(A11yRole::SpinButton) => NSAccessibilityIncrementorRole,
            Some(A11yRole::Tree) => NSAccessibilityOutlineRole,
            Some(A11yRole::Unknown) => NSAccessibilityUnknownRole,
            None => nil,
        }
    });
    outcome.unwrap_or_else(|_| {
        log::error!("[macos] canvas: panic while reading accessibility role");
        nil
    })
}

extern "C" fn accessibility_subrole(this: &Object, _: Sel) -> id {
    // SAFETY: AppKit calls on the main thread; its immutable constant lives for the process.
    let outcome = std::panic::catch_unwind(|| unsafe {
        let view = this as *const Object as id;
        match accessibility_widget_role(view) {
            Some(crate::platform::accessibility::A11yRole::Switch) => NSAccessibilitySwitchSubrole,
            _ => nil,
        }
    });
    outcome.unwrap_or_else(|_| {
        log::error!("[macos] canvas: panic while reading accessibility subrole");
        nil
    })
}

extern "C" fn accessibility_value(this: &Object, _: Sel) -> id {
    // SAFETY: AppKit calls on the main thread with an active autorelease pool.
    let outcome = std::panic::catch_unwind(|| unsafe {
        let view = this as *const Object as id;
        let value = accessibility_target(view).and_then(|id| {
            crate::widget::runtime::with_widget(id, |widget| {
                crate::platform::accessibility::A11yState::checked_from_widget(widget)
                    .map(|(checked, mixed)| if mixed { -1 } else { isize::from(checked) })
            })
            .flatten()
        });
        value.map_or(nil, |value| msg_send![class!(NSNumber), numberWithInteger: value])
    });
    outcome.unwrap_or_else(|_| {
        log::error!("[macos] canvas: panic while reading accessibility value");
        nil
    })
}

extern "C" fn accessibility_label(this: &Object, _: Sel) -> id {
    // SAFETY: AppKit invokes this on its live canvas with an active autorelease pool.
    let outcome = std::panic::catch_unwind(|| unsafe {
        let view = this as *const Object as id;
        let label = accessibility_target(view).and_then(|id| {
            crate::widget::runtime::with_widget(id, |widget| widget.accessible_name())
        });
        label.map_or(nil, |label| NSString::alloc(nil).init_str(&label).autorelease())
    });
    outcome.unwrap_or_else(|_| {
        log::error!("[macos] canvas: panic while reading accessibility label");
        nil
    })
}

/// Associates `widget_id` with `view`.
///
/// The id is stored directly as a pointer-sized value (no boxing, no retention),
/// which is safe here because it is a plain integer and the association is
/// cleaned up by AppKit when the view is released.
///
/// # Safety
/// `view` must be a live `NSView` and the call must run on the main thread.
unsafe fn set_widget_id(view: id, widget_id: ObjectId) {
    objc_setAssociatedObject(
        view as *mut c_void,
        association_key() as *const c_void,
        widget_id as *mut c_void,
        OBJC_ASSOCIATION_ASSIGN,
    );
}

/// Creates a canvas content view for the window registered under `host_id`.
///
/// The view is sized to the window's content area, tagged with `host_id`, marked as a window
/// canvas, and recorded in [`window_canvases`] so a repaint request can reach it. Returns `None`
/// when the view could not be allocated.
///
/// # Safety
///
/// Must be called on the AppKit main thread with `host_id` already registered.
pub(crate) unsafe fn make_window_canvas(host_id: ObjectId, width: u32, height: u32) -> Option<id> {
    let class = canvas_view_class();
    let allocated: id = msg_send![class, alloc];
    let view: id = msg_send![
        allocated,
        initWithFrame: NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(width as f64, height as f64),
        )
    ];
    if view == nil {
        log::error!("[macos] create_window: canvas view allocation failed");
        return None;
    }
    set_widget_id(view, host_id);
    set_window_canvas(view);
    crate::compat::lock(window_canvases()).insert(host_id, view as usize);
    Some(view)
}

/// Side table from mounted `ObjectId` to its canvas view pointer.
///
/// Needed so resize/unmount can reach the view again; the widget id itself lives
/// on the view as an associated object.
fn mounted_views() -> &'static Mutex<HashMap<ObjectId, usize>> {
    static VIEWS: OnceLock<Mutex<HashMap<ObjectId, usize>>> = OnceLock::new();
    VIEWS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Returns the canvas view for a mounted id, if any.
pub(crate) fn view_for(id: ObjectId) -> Option<id> {
    let table = crate::compat::lock(mounted_views());
    table.get(&id).map(|ptr| *ptr as id)
}

/// Detaches and releases the mounted canvas view for `id`.
///
/// This is the destroy-side half of the mount/unmount pair (PF-X03), shared by
/// `unmount_surface_impl` and `destroy_widget` so a surface destroyed without an explicit unmount
/// still releases the side table's reference. Without it every such surface leaked one `NSView`
/// and `view_for` kept resolving the stale view (INF-01).
///
/// Returns whether a view was mounted for `id`.
pub(crate) fn detach_canvas_view(id: ObjectId) -> bool {
    let view = crate::compat::lock(mounted_views()).remove(&id);
    let Some(view) = view else {
        return false;
    };
    // SAFETY: the side-table entry was removed just above, so the module's reference is the one
    // being released. `removeFromSuperview` first drops the superview's reference (zero when the
    // table's is the only other one), then the table's own reference is released — the same order
    // `macos_objc2::native::remove_native_view` uses.
    unsafe {
        let _: () = msg_send![view as id, removeFromSuperview];
        release_canvas_view(view as id);
    }
    true
}

impl MacOSPlatform {
    /// Creates the canvas view and adds it to the parent window's content view.
    pub(crate) fn mount_surface_impl(&self, parent: ObjectId, id: ObjectId, rect: Rect) -> bool {
        if !macos_types::is_main_thread() {
            log::error!(
                "[macos] mount_surface: refused off the AppKit main thread (parent={parent}, id={id})"
            );
            return false;
        }
        if !crate::widget::runtime::is_mounted(id) {
            log::error!(
                "[macos] mount_surface: id={id} is not in widget::runtime; \
                 call runtime::register before mounting"
            );
            return false;
        }
        let Some(parent_handle) = self.get_handle(parent) else {
            log::error!("[macos] mount_surface: unknown parent window {parent}");
            return false;
        };
        if !matches!(parent_handle.kind, HandleKind::Window) {
            log::error!(
                "[macos] mount_surface: parent {parent} is {:?}, expected a Window",
                parent_handle.kind
            );
            return false;
        }

        // SAFETY: the main-thread guard above satisfies AppKit's requirement.
        // Every message send targets a selector declared on the canvas class or
        // on NSView/NSWindow. The widget id is carried on the view itself, so it
        // survives independently of the Rust-side side table.
        let view: id = unsafe {
            let pool = NSAutoreleasePool::new(nil);
            let class = canvas_view_class();
            let allocated: id = msg_send![class, alloc];
            let view: id = msg_send![
                allocated,
                initWithFrame: NSRect::new(
                    NSPoint::new(rect.x as f64, rect.y as f64),
                    NSSize::new(rect.width as f64, rect.height as f64),
                )
            ];
            if view == nil {
                log::error!("[macos] mount_surface: canvas view allocation failed");
                pool.drain();
                return false;
            }
            set_widget_id(view, id);
            let content_view = NSWindow::contentView(MacOSPlatform::as_id(parent_handle));
            if content_view == nil {
                log::error!("[macos] mount_surface: window {parent} has no content view");
                // Nothing took a reference to the view, so its `alloc` reference is the only one.
                release_canvas_view(view);
                pool.drain();
                return false;
            }
            let _: () = msg_send![content_view, addSubview: view];
            // `addSubview:` retained the view. The side table takes its own reference (the same
            // retain/release pair `macos_objc2::native::store_native_view` keeps), and the `alloc`
            // reference is then dropped: without this the view left behind one owned reference per
            // mount/unmount cycle and every cycle leaked an `NSView`.
            retain_canvas_view(view);
            release_canvas_view(view);
            let _: () = msg_send![view, setNeedsDisplay: YES];
            // The view is being revealed, which is the platform repainting a surface the
            // library just mounted. Announcing it keeps the frame that reveals it accounted
            // for like every other platform redraw (§7.2).
            note_platform_surface_repaint(id);
            pool.drain();

            crate::compat::lock(mounted_views()).insert(id, view as usize);
            view
        };

        crate::widget::runtime::set_geometry(id, rect);
        self.state.register_widget_with_id(
            id,
            HandleKind::Canvas,
            "CodeEditor",
            rect.x,
            rect.y,
            rect.width,
            rect.height,
        );
        // Poison recovery, not a panic cascade (PL6-01): `unmount_surface_impl` already reads the
        // same lock this way, so one panic cannot make every later mount fail.
        crate::compat::lock(&self.handles)
            .insert(id, CocoaHandle { ptr: view as usize, kind: HandleKind::Canvas });
        self.a11y_bridge.register_handle(id, view as usize);
        log::debug!(
            "[macos] mount_surface: id={id} mounted at ({}, {}, {}, {})",
            rect.x,
            rect.y,
            rect.width,
            rect.height
        );
        true
    }

    /// Resizes a mounted canvas view.
    pub(crate) fn resize_surface_impl(&self, id: ObjectId, rect: Rect) -> bool {
        if !macos_types::is_main_thread() {
            log::error!("[macos] resize_surface: refused off the AppKit main thread");
            return false;
        }
        let Some(view) = view_for(id) else {
            log::error!("[macos] resize_surface: id={id} is not mounted");
            return false;
        };
        // SAFETY: `view` was produced by mount_surface_impl and is only
        // removed by unmount_surface_impl.
        unsafe {
            // Two messages, not `setFrame:display:`.
            //
            // `setFrame:` alone is not enough: AppKit does not schedule a display pass for
            // a frame change on its own, so a moved or resized surface keeps its old pixels
            // until some unrelated invalidation happens to arrive (BLUE14 F-5). The
            // historical spelling of that fix was the two-argument `setFrame:display:`,
            // but **`NSView` on macOS does not respond to it** — neither the SDK's own
            // `NSView` nor this subclass does (`swift -e` probe:
            // `NSView().responds(to: Selector(("setFrame:display:"))) == false`). Sending it
            // raised `unrecognized selector sent to instance`, and because a foreign
            // exception cannot unwind through Rust, the process aborted — the code-editor
            // demo died on its first layout pass. `setFrame:` plus an explicit
            // `setNeedsDisplay:` expresses the same intent with messages AppKit does
            // implement, and coalesces the redraw into the next display cycle.
            let _: () = msg_send![
                view,
                setFrame: NSRect::new(
                    NSPoint::new(rect.x as f64, rect.y as f64),
                    NSSize::new(rect.width as f64, rect.height as f64),
                )
            ];
            let _: () = msg_send![view, setNeedsDisplay: YES];
        }
        // The platform is now going to repaint this surface at its new geometry; announce it
        // exactly as `mount_surface_impl` does, so the frame account stays complete.
        note_platform_surface_repaint(id);
        crate::widget::runtime::set_geometry(id, rect);
        true
    }

    /// Marks the canvas view as needing display.
    ///
    /// Used when a widget is mutated from outside the event loop (a menu action
    /// or tool-bar button), so the change becomes visible without waiting for an
    /// unrelated invalidation.
    ///
    /// `id` may name a mounted surface, or a window / a control inside one. The latter two have no
    /// canvas of their own — the window's content view paints the whole tree — so they resolve
    /// through [`window_canvas_for`]. Without that resolution the repaint request the library makes
    /// for a window (and for every control, which the same walk requests) reached nothing, and the
    /// window stayed blank.
    pub(crate) fn invalidate_surface_impl(&self, id: ObjectId) -> bool {
        let Some(view) = view_for(id).or_else(|| window_canvas_for(id)) else {
            return false;
        };
        if !macos_types::is_main_thread() {
            log::error!("[macos] invalidate_surface: refused off the AppKit main thread");
            return false;
        }
        // SAFETY: `view` came from the side table populated by mount_surface_impl;
        // setNeedsDisplay: is a valid NSView selector.
        unsafe {
            let _: () = msg_send![view, setNeedsDisplay: YES];
        }
        true
    }

    /// Marks one rectangle of the canvas view as needing display.
    ///
    /// # Why AppKit can narrow this
    ///
    /// `setNeedsDisplayInRect:` exists on `NSView` and takes a rectangle in the view's
    /// own coordinate space, which for a non-flipped view has its origin at the
    /// bottom-left. The caller's rectangle is in the library's top-down space, so the
    /// y coordinate is mirrored here — passing it through unchanged would invalidate a
    /// band the same distance from the *other* edge.
    ///
    /// Returns `false` off the main thread, for an unknown id, or for an empty
    /// rectangle, so the caller falls back to invalidating the whole view.
    pub(crate) fn invalidate_surface_rect_impl(&self, id: ObjectId, rect: Rect) -> bool {
        let Some(view) = view_for(id) else {
            return false;
        };
        if !macos_types::is_main_thread() {
            log::error!("[macos] invalidate_surface_rect: refused off the AppKit main thread");
            return false;
        }
        if rect.width == 0 || rect.height == 0 {
            return false;
        }

        // SAFETY: `view` came from the side table populated by mount_surface_impl.
        // `bounds` and `isFlipped` are valid NSView getters; the former returns an
        // `NSRect`, which cocoa's binding represents as the same four CGFloats AppKit
        // uses.
        let (bounds_height, view_is_flipped) = unsafe {
            let bounds: NSRect = msg_send![view, bounds];
            let flipped: cocoa::base::BOOL = msg_send![view, isFlipped];
            (bounds.size.height, flipped != cocoa::base::NO)
        };

        let y = if view_is_flipped {
            rect.y as f64
        } else {
            bounds_height - (rect.y as f64 + rect.height as f64)
        };

        let target = NSRect::new(
            NSPoint::new(rect.x as f64, y),
            NSSize::new(rect.width as f64, rect.height as f64),
        );
        // SAFETY: `target` is a valid NSRect for the duration of the call, and
        // setNeedsDisplayInRect: is a valid NSView selector taking one NSRect by value.
        unsafe {
            let _: () = msg_send![view, setNeedsDisplayInRect: target];
        }
        true
    }

    /// Removes a mounted canvas view from its window.
    pub(crate) fn unmount_surface_impl(&self, id: ObjectId) -> bool {
        if !macos_types::is_main_thread() {
            log::error!("[macos] unmount_surface: refused off the AppKit main thread");
            return false;
        }
        if view_for(id).is_none() {
            log::error!("[macos] unmount_surface: id={id} is not mounted");
            return false;
        }
        self.a11y_bridge.unregister_handle(id);
        if !detach_canvas_view(id) {
            log::error!("[macos] unmount_surface: id={id} disappeared during detach");
            return false;
        }
        crate::compat::lock(&self.handles).remove(&id);
        self.state.destroy_widget(id);
        true
    }
}

/// Converts a point in a non-flipped AppKit view into **widget** coordinates (top-down, local).
///
/// Split out of [`local_point`] because it is pure arithmetic and therefore testable without a
/// live `NSView`: the whole point of the function is the subtraction, and a missing subtraction
/// is invisible on a machine with no display (it made every click land on the mirrored control).
pub(crate) fn widget_point(view_height: f64, local: NSPoint) -> Point {
    Point::new(local.x.round() as i32, (view_height - local.y).round() as i32)
}

/// Converts a window-space AppKit point into canvas-local coordinates.
///
/// NSWindow reports bottom-up window coordinates and the canvas is **not** flipped
/// ([`is_flipped`] returns `NO`, see its note on why), so `convertPoint:fromView:` answers a
/// `y` measured from the view's **bottom** edge. Widget geometry counts from the top, so
/// [`widget_point`] subtracts it from the view's height — without that every click was mirrored
/// vertically and landed on whichever control sat at `height - y`, which made a press on the top
/// row arrive as a press on the bottom row (or on empty space, so nothing happened at all).
///
/// `bounds`, not `frame`: same size, but `bounds` is expressed in the view's own coordinate
/// space and carries no superview offset.
///
/// # Safety
///
/// `view` must be a live canvas view.
pub(crate) unsafe fn local_point(view: id, window_point: NSPoint) -> Point {
    let local: NSPoint = msg_send![view, convertPoint: window_point fromView: nil];
    let bounds: NSRect = msg_send![view, bounds];
    widget_point(bounds.size.height, local)
}

// ═══════════════════════════════════════════════════════════════════════════════
// Window resize reporting
// ═══════════════════════════════════════════════════════════════════════════════

/// Association key holding the logical widget id on a window.
fn window_association_key() -> id {
    static KEY: OnceLock<usize> = OnceLock::new();
    let ptr = *KEY.get_or_init(|| {
        // SAFETY: standard NSString construction; the value lives for the process.
        unsafe { NSString::alloc(nil).init_str("RustWidgetsWindowWidgetId") as id as usize }
    });
    ptr as id
}

/// The `NSWindowDelegate` subclass that reports resizes.
///
/// # Why a delegate rather than a notification observer
///
/// A window resized by the user must re-run the host's layout. AppKit reports this
/// through `windowDidResize:`, and the delegate is the documented receiver. The window
/// id travels as an associated object because `ClassDecl` needs its ivars finalised
/// before `register()` — the same constraint the canvas view class documents.
fn window_delegate_class() -> *const Class {
    static CLASS: OnceLock<usize> = OnceLock::new();
    (*CLASS.get_or_init(|| {
        let superclass = class!(NSObject);
        let mut decl = ClassDecl::new("RustWidgetsWindowDelegate", superclass)
            .expect("the Objective-C runtime refused to declare the RustWidgetsWindowDelegate class; the widget backend cannot register the window delegate");
        // SAFETY: `windowDidResize:` is `NSWindowDelegate` API and takes the notifying
        // `NSWindow *`; the function pointer reproduces that ABI. The registered
        // implementation must have the safe `extern "C"` ABI `objc::declare` accepts,
        // so the `unsafe fn` body is wrapped by `window_did_resize_impl`.
        unsafe {
            decl.add_method(
                sel!(windowDidResize:),
                window_did_resize_impl as extern "C" fn(&Object, Sel, id),
            );
            // The close veto, focus announcements and the point-carrying move notification.
            // These are the same delegate the resize path already uses, so a window has one
            // object observing every lifecycle fact instead of several competing observers.
            decl.add_method(
                sel!(windowShouldClose:),
                window_should_close_impl as extern "C" fn(&Object, Sel, id) -> BOOL,
            );
            decl.add_method(
                sel!(windowDidBecomeKey:),
                window_did_become_key_impl as extern "C" fn(&Object, Sel, id),
            );
            decl.add_method(
                sel!(windowDidResignKey:),
                window_did_resign_key_impl as extern "C" fn(&Object, Sel, id),
            );
            decl.add_method(
                sel!(windowDidMove:),
                window_did_move_impl as extern "C" fn(&Object, Sel, id),
            );
        }
        (decl.register() as *const Class) as usize
    })) as *const Class
}

/// Installs the process-wide frame heartbeat.
///
/// Called once from `MacOSPlatform::run()` before `-[NSApplication run]`, so the tick exists for the
/// whole session regardless of how many windows are created (including none). The heartbeat itself
/// lives in [`crate::platform::macos_heartbeat`], because the rule it encodes — which run-loop
/// modes may drive a frame — is the same rule the objc2 backend needs.
///
/// # Why this backend asks for every mode
///
/// `-[NSApplication run]` only pumps AppKit; this heartbeat **is** the frame loop, so it has to fire
/// in the default mode as well as inside AppKit's tracking loops. The objc2 backend drives frames
/// from its own loop and asks for the narrower scope.
///
/// # The defect this replaced
///
/// The heartbeat used to be an `NSTimer` installed with `scheduledTimerWithTimeInterval:…`, which
/// puts it in `NSDefaultRunLoopMode` only. AppKit runs a window drag / live resize in
/// `NSEventTrackingRunLoopMode` and never returns to the process's own loop until the mouse is
/// released, so for the whole drag nothing drained the trigger queue: the `Resized` trigger
/// `windowDidResize:` queues was never dispatched, the client area kept the layout it had when the
/// drag began, and no animation advanced. See the shared module's docs for the fix and the
/// measurements.
///
/// # Safety
///
/// Must be called on the AppKit main thread with an active run loop (i.e. from `run()`), because
/// the timer is added to that thread's main run loop.
pub(crate) unsafe fn install_frame_heartbeat() {
    // Start the display link before the timer so the first tick already has a presented-time
    // deadline. A host where CoreVideo is unavailable answers `false`; the heartbeat then keeps its
    // fixed interval and `supports_vsync_frame` stays `false`.
    let _ = super::display_link::start();
    let _ = crate::platform::macos_heartbeat::install(
        crate::platform::macos_heartbeat::HeartbeatScope::EveryMode,
    );
}

/// Safe-ABI trampoline registered as the `windowDidResize:` implementation.
///
/// `objc::declare::ClassDecl::add_method` only accepts the **safe**
/// `extern "C" fn(&Object, Sel, ..)` form, and Rust forbids casting an
/// `unsafe extern "C" fn` item to a safe one (E0605). The wrapper therefore
/// exists purely to give the runtime a safe pointer; every unsafe operation
/// stays inside `window_did_resize`.
extern "C" fn window_did_resize_impl(this: &Object, cmd: Sel, notification: id) {
    // SAFETY: AppKit invokes this only through the `windowDidResize:` selector,
    // which guarantees `this` is the delegate object and `notification` is the
    // `NSNotification` for the window that resized.
    unsafe { window_did_resize(this, cmd, notification) }
}

/// Safe-ABI trampoline for the close veto.
extern "C" fn window_should_close_impl(this: &Object, _cmd: Sel, _window: id) -> BOOL {
    // SAFETY: AppKit invokes this only through `windowShouldClose:`, so `this` is the
    // delegate object carrying the associated widget id.
    unsafe { window_should_close(this) }
}

/// Asks the shared window policy whether this window may close.
unsafe fn window_should_close(this: &Object) -> BOOL {
    let widget_id = associated_widget_id(this, window_association_key());
    if widget_id == 0 {
        return YES;
    }
    // Returning `NO` from `windowShouldClose:` is how AppKit refuses the close. The
    // decision (handler + `WindowCloseRequest`) lives in the shared policy module.
    if !crate::platform::window_control::request_window_close(widget_id) {
        return NO;
    }
    let _ = crate::close_widget(widget_id);
    YES
}

/// Safe-ABI trampoline for `windowDidBecomeKey:`.
extern "C" fn window_did_become_key_impl(this: &Object, _cmd: Sel, _notification: id) {
    // SAFETY: AppKit invokes this only through `windowDidBecomeKey:`; `this` is the delegate.
    unsafe { notify_become_key(this) }
}

unsafe fn notify_become_key(this: &Object) {
    let widget_id = associated_widget_id(this, window_association_key());
    if widget_id != 0 {
        crate::platform::window_control::notify_window_focus(widget_id, true);
    }
}

/// Safe-ABI trampoline for `windowDidResignKey:`.
extern "C" fn window_did_resign_key_impl(this: &Object, _cmd: Sel, _notification: id) {
    // SAFETY: AppKit invokes this only through `windowDidResignKey:`; `this` is the delegate.
    unsafe { notify_resign_key(this) }
}

unsafe fn notify_resign_key(this: &Object) {
    let widget_id = associated_widget_id(this, window_association_key());
    if widget_id != 0 {
        crate::platform::window_control::notify_window_focus(widget_id, false);
    }
}

/// Safe-ABI trampoline for `windowDidMove:`.
extern "C" fn window_did_move_impl(this: &Object, _cmd: Sel, notification: id) {
    // SAFETY: AppKit invokes this only through `windowDidMove:`; `this` is the delegate and
    // `notification.object` is the window that moved.
    unsafe { window_did_move(this, notification) }
}

unsafe fn window_did_move(this: &Object, notification: id) {
    let widget_id = associated_widget_id(this, window_association_key());
    if widget_id == 0 {
        return;
    }
    let window: id = msg_send![notification, object];
    if window == nil {
        return;
    }
    let frame: NSRect = msg_send![window, frame];
    crate::platform::window_control::notify_window_moved(
        widget_id,
        crate::core::Point::new(frame.origin.x.round() as i32, frame.origin.y.round() as i32),
    );
}

/// `windowDidResize:` — records the new client size and queues a `Resized` trigger.
///
/// # Safety
/// `this` must be the delegate object and `notification` a live resize notification, as AppKit guarantees.
unsafe fn window_did_resize(this: &Object, _cmd: Sel, notification: id) {
    let host_id = associated_widget_id(this, window_association_key());
    if host_id == 0 {
        return;
    }
    // `NSNotification.object` is the window that resized.
    let window: id = msg_send![notification, object];
    if window == nil {
        return;
    }
    // The content rect excludes the title bar, which is the area the layout may use.
    // `contentView` reports it directly and is simpler than converting a frame rect.
    let content: id = msg_send![window, contentView];
    if content == nil {
        return;
    }
    let bounds: NSRect = msg_send![content, bounds];
    let width = bounds.size.width.max(0.0) as u32;
    let height = bounds.size.height.max(0.0) as u32;
    if width == 0 || height == 0 {
        return;
    }
    // The delegate is associated with the **host** id `create_window` returned
    // (`src/platform/macos/platform_impl.rs`), while the trigger queue, `window_client_size`
    // and the layout pass all speak the **widget-registry** id. Translating here is the same
    // boundary `drawRect:` translates at; without it the queue refuses the id and the layout
    // never re-runs after the user resizes the window (the defect this closes).
    //
    // No association yet means the window has not been adopted by a widget — a normal
    // transient just after `create_window` — so it is a debug note, not an error.
    let Some(widget_id) = crate::widget::runtime::widget_id_for_host_window(host_id) else {
        log::debug!(
            "[macos] windowDidResize: host id={host_id} has no owning widget yet; \
             nothing to lay out"
        );
        return;
    };
    // The trigger is queued on the process-wide resize queue the host polls.
    // A refusal is reported rather than discarded: it means this resize produced no layout
    // run at all, which is exactly the failure a silent `;` hides.
    if !crate::queue_resize_trigger(widget_id, width, height) {
        log::warn!(
            "[macos] windowDidResize: resize for widget {widget_id} (host {host_id}) was \
             refused by the resize queue; the layout will not re-run"
        );
    }
}

/// Association key holding the resize delegate on its window.
///
/// `NSWindow.delegate` is a **weak** (`assign`) property, so the window does not own its delegate.
/// The delegate is attached under this key with a retaining policy instead, which gives it
/// exactly the lifetime the old comment claimed the window provided (ENG-C5).
fn resize_delegate_key() -> id {
    static KEY: OnceLock<usize> = OnceLock::new();
    let ptr = *KEY.get_or_init(|| {
        // SAFETY: standard NSString construction; the value lives for the process.
        unsafe { NSString::alloc(nil).init_str("RustWidgetsResizeDelegate") as id as usize }
    });
    ptr as id
}

/// Installs the resize delegate on `window` and tags it with `widget_id`.
///
/// The frame heartbeat is **not** started here; it lives on the process-wide timer
/// [`install_frame_heartbeat`] installs from `run()`, so a session ticks whether or not a window
/// exists (feedback §十.2). This function only wires resize reporting.
///
/// # Safety
///
/// `window` must be a live `NSWindow` on the AppKit main thread.
pub(crate) unsafe fn install_resize_delegate(window: id, widget_id: ObjectId) {
    // `NSWindow.delegate` does not retain its delegate (it is a weak property), so the `+1`
    // reference `new` hands back had no owner: every real window leaked one delegate (ENG-C5).
    // Attaching the delegate to the window as a retained associated object makes its lifetime
    // match the window, which is what the previous comment assumed AppKit provided.
    let delegate: id = msg_send![window_delegate_class(), new];
    objc_setAssociatedObject(
        delegate as *mut c_void,
        window_association_key() as *const c_void,
        widget_id as *mut c_void,
        OBJC_ASSOCIATION_ASSIGN,
    );
    // Order matters: associate (retains), balance `new`, then hand the weak slot the object that
    // the association now owns.
    objc_setAssociatedObject(
        window as *mut c_void,
        resize_delegate_key() as *const c_void,
        delegate as *mut c_void,
        OBJC_ASSOCIATION_RETAIN_NONATOMIC,
    );
    let _: () = msg_send![delegate, release];
    let _: () = msg_send![window, setDelegate: delegate];
}

/// Reads the logical widget id associated with `object`, or 0 when absent.
///
/// # Safety
///
/// `object` must be a live Objective-C object.
unsafe fn associated_widget_id(object: &Object, key: id) -> ObjectId {
    let value =
        objc_getAssociatedObject(object as *const Object as *mut c_void, key as *const c_void);
    value as ObjectId
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_class_is_declared_once() {
        let first = canvas_view_class();
        let second = canvas_view_class();
        assert_eq!(first, second, "the OnceLock must return a stable class pointer");
        assert!(!first.is_null());
    }

    #[test]
    fn association_key_is_stable() {
        let first = association_key();
        let second = association_key();
        assert_eq!(first, second);
        assert_ne!(first, nil);
    }

    #[test]
    fn view_for_unknown_id_is_none() {
        assert!(view_for(0xABCD).is_none());
    }

    /// The canvas is **not** flipped, so AppKit's `y` counts up from the bottom while widget
    /// geometry counts down from the top. Dropping the subtraction turned every click into its
    /// own mirror image: a press on the top row arrived as a press on the bottom row, which is
    /// how "the demo's controls do not react" looked from the outside.
    #[test]
    fn a_bottom_up_view_point_maps_to_top_down_widget_coordinates() {
        // 760-tall view: the top edge is widget y = 0, the bottom edge widget y = 760.
        assert_eq!(widget_point(760.0, NSPoint::new(20.0, 760.0)), Point::new(20, 0));
        assert_eq!(widget_point(760.0, NSPoint::new(20.0, 0.0)), Point::new(20, 760));
        // A press 20 px below the top edge is 740 px up from the bottom.
        assert_eq!(widget_point(760.0, NSPoint::new(95.0, 740.0)), Point::new(95, 20));
        // `x` is untouched: only the vertical axis is inverted.
        assert_eq!(widget_point(760.0, NSPoint::new(1180.0, 380.0)), Point::new(1180, 380));
    }
}

// probe
