// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Status bar widget.
//!
//! # The two messages are two columns of one assembled row
//!
//! BLUE22 §B.8 lists this control's defect as "multiple segments by hand, the last position
//! hard-coded". The strip really is a row of segments — a transient message on the leading side and
//! a permanent one on the trailing side — so `StatusBar::segment_boxes` derives both boxes from
//! one set of terms: the strip's padding, the grip's own box, and the trailing edge. The permanent
//! column is as wide as the grip's reserve and ends at the trailing edge (the `FlexEnd` statement),
//! and the transient column fills the room that is left (the `fill` statement). Neither position is
//! a literal, and neither segment is placed against the other's assumption.
//!
//! The grip keeps its own derived box (it is a corner affordance, not a row segment), and its
//! reserve is read from that box — the reserve is a width the permanent column carries rather than
//! a subtraction from the message's width.

use crate::compat::{Rc, RefCell, String, ToString, Vec};
use crate::core::{Color, HorizontalAlignment, ObjectId, Point, Rect};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::widget::capability::coercion::expect_string;
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::metrics::{dimensions, effective_font};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
/// Status bar widget — shows status messages and permanent widgets.
///
/// Holds two independent strings: a transient `message` on the left and a
/// `permanent_message` on the right. The transient message is cleared when its
/// caller-supplied timeout elapses; the permanent message stays until replaced.
/// See [`StatusBar::show_message`].
///
pub struct StatusBar {
    base: BaseWidget,
    message: String,
    permanent_message: String,
    size_grip_enabled: bool,
    /// Remaining lifetime of the transient message, or `None` for "until replaced".
    ///
    /// Stored as the timeout itself plus [`StatusBar::elapsed_ms`] rather than an
    /// absolute deadline: the widget is driven by `Widget::tick(delta_ms)`, which has
    /// no clock, so a deadline in milliseconds-since-start would need one it does not
    /// have.
    message_deadline_ms: Option<u64>,
    /// Milliseconds accumulated against [`StatusBar::message_deadline_ms`].
    elapsed_ms: u64,
    /// Emitted with the new message text whenever a **visible** message change occurs —
    /// including the empty string emitted by [`StatusBar::clear_message`]. A disabled status
    /// bar shows no message, so [`StatusBar::show_message`] stores the value without emitting;
    /// see that method's "Disabled contract" section. Changing the permanent message does
    /// **not** emit it.
    pub message_changed: Signal1<String>,
    /// Child widgets shown on the strip.
    widgets: Vec<StatusSlot>,
    /// The press origin of an active size-grip drag and the last delta reported.
    grip_drag: Option<(Point, (i32, i32))>,
    /// Emitted while the size grip is dragged, with the total delta since the press.
    ///
    /// The status bar does not resize anything itself: it has no window handle and no
    /// layout authority, so it reports the gesture and the host applies it. Emitting a
    /// total delta (rather than per-frame increments) lets a host that missed a frame
    /// still resize to the right place.
    pub size_grip_dragged: Signal1<(i32, i32)>,
    /// The cached child boxes, keyed by [`Self::slot_signature`].
    ///
    /// `slot_bands` is read by the painter, the hit test, `text_area` and `widget_rect` in one
    /// frame. Deriving it once per geometry/child-set revision means those readers share one
    /// run instead of each allocating a fresh `Vec` (G-P04).
    slot_bands_cache: SlotBandsCache,
}

/// The cached child boxes and the signature they were built for.
type SlotBandsCache = RefCell<Option<(u64, Rc<Vec<(usize, Rect)>>)>>;

/// One child placed on the status strip.
struct StatusSlot {
    content: StatusContent,
    permanent: bool,
    /// Share of the segment's leftover width, or `0` for a fixed-width slot.
    ///
    /// Zero is the default, so a strip that never sets a factor keeps the exact
    /// boxes it had before the factor existed (M-017).
    stretch: u32,
}

/// How a slot addresses its control.
///
/// The two forms are kept apart rather than unified behind a `Box<dyn Widget>` because an
/// id-backed child lives in the widget registry, not in this control: boxing it here would
/// make the status bar a second owner of a control the host mounted.
enum StatusContent {
    /// A child this status bar owns.
    Owned(Box<dyn Widget>),
    /// A child mounted elsewhere and addressed by id.
    Registered(ObjectId),
}

impl StatusContent {
    /// The width the slot asks for.
    ///
    /// A registered child is read through the runtime so its own `size_hint` still decides
    /// the band; a control with no hint falls back to its current width, then to the strip's
    /// default slot width.
    fn width_hint(&self) -> u32 {
        match self {
            StatusContent::Owned(widget) => widget.size_hint().width,
            StatusContent::Registered(id) => {
                let hinted =
                    crate::widget::runtime::read_widget(*id, |widget| widget.size_hint().width)
                        .unwrap_or(0);
                if hinted > 0 {
                    hinted
                } else {
                    // A fixed slot width: reading the current geometry here would feed the
                    // band width back into the next layout pass and let a stretched slot
                    // grow on every frame.
                    STATUS_ID_SLOT_WIDTH
                }
            }
        }
    }

    fn widget(&self) -> Option<&dyn Widget> {
        match self {
            StatusContent::Owned(widget) => Some(widget.as_ref()),
            StatusContent::Registered(_) => None,
        }
    }

    fn widget_mut(&mut self) -> Option<&mut (dyn Widget + '_)> {
        match self {
            StatusContent::Owned(widget) => Some(widget.as_mut()),
            StatusContent::Registered(_) => None,
        }
    }

    fn registered_id(&self) -> Option<ObjectId> {
        match self {
            StatusContent::Owned(_) => None,
            StatusContent::Registered(id) => Some(*id),
        }
    }
}

/// Width used for an id-backed slot whose control publishes no size hint and has no geometry.
const STATUS_ID_SLOT_WIDTH: u32 = 80;
impl StatusBar {
    /// Creates an empty status bar with the size grip enabled.
    ///
    /// `geometry` is in parent-relative logical pixels; the size hint is 400x24.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::StatusBar, geometry, "StatusBar"),
            message: String::new(),
            permanent_message: String::new(),
            size_grip_enabled: true,
            message_deadline_ms: None,
            elapsed_ms: 0,
            message_changed: Signal1::new(),
            widgets: Vec::new(),
            grip_drag: None,
            size_grip_dragged: Signal1::new(),
            slot_bands_cache: RefCell::new(None),
        }
    }
    /// Returns the transient message, or `""` when none is shown.
    pub fn message(&self) -> &str {
        &self.message
    }
    /// Returns the permanent message, or `""` when none is set.
    pub fn permanent_message(&self) -> &str {
        &self.permanent_message
    }
    /// Returns whether the resize grip is drawn. Defaults to `true`.
    ///
    /// The grip is the three diagonals [`StatusBar::draw`] paints in the strip's
    /// trailing corner, and `StatusBar::size_grip_rect` reserves the message's room
    /// for it. Disabling this flag removes both the ink and the reserve.
    pub fn size_grip_enabled(&self) -> bool {
        self.size_grip_enabled
    }
    /// Shows a transient message for `timeout_ms` milliseconds.
    ///
    /// A non-zero timeout schedules clearing through [`Widget::tick`]: the widget
    /// accumulates the frame deltas the runtime already delivers and calls
    /// [`StatusBar::clear_message`] when the timeout elapses. `0` keeps the message
    /// until it is replaced or cleared explicitly, which is what the property writer
    /// and the existing callers expect.
    ///
    /// Emits `message_changed` and requests a redraw.
    ///
    /// # Disabled contract
    ///
    /// A status message is user-visible text; a disabled status bar does not show it, so
    /// announcing the change would report a transition the user never saw. The message is
    /// still stored (the host owns the data) and the suppression is queryable through
    /// [`StatusBar::message_changed_suppression_reason`].
    pub fn show_message(&mut self, message: impl Into<String>, timeout_ms: u64) {
        self.message = message.into();
        self.elapsed_ms = 0;
        self.message_deadline_ms = (timeout_ms > 0).then_some(timeout_ms);
        // The strip paints the message, so a change to it is visible whether or not a host is
        // listening on `message_changed`. Request the repaint **before** the enabled check, so a
        // message stored while disabled still paints when the control is re-enabled.
        self.base.request_redraw();
        if !self.base.is_enabled() {
            // See `message_changed_suppression_reason`.
            return;
        }
        self.message_changed.emit(self.message.clone());
    }
    /// Clears the transient message and emits `message_changed` with an empty
    /// string. The permanent message is untouched.
    ///
    /// Gated by `enabled` for the same reason as [`StatusBar::show_message`].
    pub fn clear_message(&mut self) {
        self.message.clear();
        self.message_deadline_ms = None;
        self.elapsed_ms = 0;
        self.base.request_redraw();
        if !self.base.is_enabled() {
            // See `message_changed_suppression_reason`.
            return;
        }
        self.message_changed.emit(String::new());
    }

    /// Reports why the next message change would **not** emit `message_changed`, or `None`
    /// when the signal will fire.
    ///
    /// Without this, a host that wrote a message and observed no signal could not tell
    /// "the status bar is disabled" from "the message was already what I wrote".
    pub fn message_changed_suppression_reason(&self) -> Option<&'static str> {
        if !self.base.is_enabled() {
            return Some(
                "message_changed suppressed: the status bar is disabled, so the message is \
                 not user-visible",
            );
        }
        None
    }
    /// Replaces the permanent message and requests a redraw.
    ///
    /// Unlike the transient message this is not reported through
    /// `message_changed`, so a listener relying on that signal will miss it.
    pub fn set_permanent_message(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        if self.permanent_message == msg {
            return;
        }
        self.permanent_message = msg;
        self.base.request_redraw();
    }
    /// Enables or disables the resize grip and requests a redraw. See
    /// [`StatusBar::size_grip_enabled`] — the flag removes both the grip's ink and the
    /// room its box reserves for the permanent message.
    pub fn set_size_grip_enabled(&mut self, enabled: bool) {
        if self.size_grip_enabled == enabled {
            return;
        }
        self.size_grip_enabled = enabled;
        self.base.request_redraw();
    }
    /// Appends a transient child widget and returns its index.
    ///
    /// A transient widget sits in the message column, right-aligned, and yields to the
    /// permanent segment and the grip. It does not affect the default strip: with no
    /// children installed every box is exactly where it was.
    pub fn add_widget(&mut self, widget: Box<dyn Widget>) -> usize {
        self.add_widget_with_stretch(widget, 0)
    }

    /// Appends a transient child with a stretch factor and returns its index.
    ///
    /// The factor distributes the message segment's leftover width: `0` is the
    /// historical fixed box, and two slots with the same positive factor receive
    /// equal shares (M-017).
    pub fn add_widget_with_stretch(&mut self, widget: Box<dyn Widget>, stretch: u32) -> usize {
        self.widgets.push(StatusSlot {
            content: StatusContent::Owned(widget),
            permanent: false,
            stretch,
        });
        self.base.request_redraw();
        self.widgets.len() - 1
    }

    /// Appends an already-mounted control as a transient child and returns its index (RW-2).
    ///
    /// The control is addressed by id and placed through [`crate::set_widget_geometry`]; the
    /// status bar does not take ownership of it. `stretch` shares the message segment's leftover
    /// width exactly as [`Self::add_widget_with_stretch`] does.
    pub fn add_widget_id(&mut self, widget: ObjectId, stretch: u32) -> usize {
        self.widgets.push(StatusSlot {
            content: StatusContent::Registered(widget),
            permanent: false,
            stretch,
        });
        self.base.request_redraw();
        self.widgets.len() - 1
    }

    /// Appends a permanent child widget and returns its index.
    ///
    /// A permanent widget sits in the permanent column, right-aligned before the grip.
    pub fn add_permanent_widget(&mut self, widget: Box<dyn Widget>) -> usize {
        self.add_permanent_widget_with_stretch(widget, 0)
    }

    /// Appends a permanent child with a stretch factor and returns its index.
    ///
    /// See [`Self::add_widget_with_stretch`] for how the factor shares the
    /// segment's leftover width (M-017).
    pub fn add_permanent_widget_with_stretch(
        &mut self,
        widget: Box<dyn Widget>,
        stretch: u32,
    ) -> usize {
        self.widgets.push(StatusSlot {
            content: StatusContent::Owned(widget),
            permanent: true,
            stretch,
        });
        self.base.request_redraw();
        self.widgets.len() - 1
    }

    /// Appends an already-mounted control as a permanent child and returns its index (RW-2).
    ///
    /// See [`Self::add_widget_id`] for the ownership contract.
    pub fn add_permanent_widget_id(&mut self, widget: ObjectId, stretch: u32) -> usize {
        self.widgets.push(StatusSlot {
            content: StatusContent::Registered(widget),
            permanent: true,
            stretch,
        });
        self.base.request_redraw();
        self.widgets.len() - 1
    }

    /// Removes the child at `index`, returning it when the index was in range.
    pub fn remove_widget(&mut self, index: usize) -> Option<Box<dyn Widget>> {
        if index >= self.widgets.len() {
            return None;
        }
        let slot = self.widgets.remove(index);
        self.base.request_redraw();
        match slot.content {
            StatusContent::Owned(widget) => Some(widget),
            StatusContent::Registered(_) => None,
        }
    }

    /// The id of the child at `index` when it was added by id, or `None`.
    ///
    /// An owned child has no id to report: it belongs to this control, so reporting an id
    /// would be a second ownership path.
    pub fn widget_id(&self, index: usize) -> Option<ObjectId> {
        self.widgets.get(index).and_then(|slot| slot.content.registered_id())
    }

    /// The number of child widgets on the strip.
    pub fn widget_count(&self) -> usize {
        self.widgets.len()
    }

    /// The child at `index`.
    pub fn widget(&self, index: usize) -> Option<&dyn Widget> {
        self.widgets.get(index).and_then(|slot| slot.content.widget())
    }

    /// The child at `index`, mutably.
    pub fn widget_mut(&mut self, index: usize) -> Option<&mut (dyn Widget + '_)> {
        self.widgets.get_mut(index).and_then(|slot| slot.content.widget_mut())
    }

    /// Whether the child at `index` is permanent.
    pub fn widget_is_permanent(&self, index: usize) -> Option<bool> {
        self.widgets.get(index).map(|slot| slot.permanent)
    }

    /// The child's stretch factor, or `None` when the index is out of range.
    pub fn widget_stretch(&self, index: usize) -> Option<u32> {
        self.widgets.get(index).map(|slot| slot.stretch)
    }

    /// Sets the child's stretch factor and repaints.
    ///
    /// Changing the factor re-lays out the segment, so the next frame reflects the
    /// new share immediately. An out-of-range index is ignored (M-017).
    pub fn set_widget_stretch(&mut self, index: usize, stretch: u32) {
        let Some(slot) = self.widgets.get_mut(index) else {
            return;
        };
        if slot.stretch == stretch {
            return;
        }
        slot.stretch = stretch;
        self.base.request_redraw();
    }

    /// The box every child occupies, in insertion order.
    fn slot_bands(&self) -> Rc<Vec<(usize, Rect)>> {
        let key = self.slot_signature();
        if let Some((cached_key, bands)) = self.slot_bands_cache.borrow().as_ref() {
            if *cached_key == key {
                return Rc::clone(bands);
            }
        }
        let bands = Rc::new(self.compute_slot_bands());
        *self.slot_bands_cache.borrow_mut() = Some((key, Rc::clone(&bands)));
        bands
    }

    /// A fold over the facts [`Self::compute_slot_bands`] reads.
    fn slot_signature(&self) -> u64 {
        let rect = self.geometry();
        let mut signature = (rect.x as u32 as u64).rotate_left(7)
            ^ (rect.y as u32 as u64).rotate_left(15)
            ^ (rect.width as u64).rotate_left(27)
            ^ (rect.height as u64).rotate_left(39);
        // The grip's flag and its derived reserve are inputs to `segment_boxes`, so they
        // belong in the key: a cached band that predates `set_size_grip_enabled(false)`
        // kept the child at the old, grip-reserved x and left the message short of the
        // corner.
        signature = signature.rotate_left(3)
            ^ ((self.size_grip_enabled as u64) << 55)
            ^ ((self.grip_reserve(rect) as u64).rotate_left(43));
        for (index, slot) in self.widgets.iter().enumerate() {
            let hint_width = slot.content.width_hint();
            signature = signature.rotate_left(4)
                ^ (index as u64)
                ^ (hint_width as u64).rotate_left(20)
                ^ ((slot.permanent as u64) << 52)
                ^ ((slot.stretch as u64) << 48);
        }
        signature
    }

    /// Rebuilds the child boxes; [`Self::slot_bands`] is the cached entry point.
    fn compute_slot_bands(&self) -> Vec<(usize, Rect)> {
        let band = self.geometry();
        let (message, permanent) = self.segment_boxes(band);
        let mut placed = Vec::with_capacity(self.widgets.len());
        for want_permanent in [true, false] {
            let area = if want_permanent { permanent } else { message };
            // The slots of this segment in insertion order, with their hint widths.
            let members: Vec<(usize, &StatusSlot, u32)> = self
                .widgets
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.permanent == want_permanent)
                .map(|(index, slot)| (index, slot, slot.content.width_hint()))
                .collect();
            if members.is_empty() {
                continue;
            }
            // Leftover width is what the fixed boxes and the gaps leave. It is shared
            // by the stretch factors; with no positive factor every width stays the
            // hint width, which is the pre-factor layout exactly (M-017).
            let gaps = 4u32.saturating_mul(members.len().saturating_sub(1) as u32);
            let used: u32 = members.iter().map(|(_, _, width)| *width).sum::<u32>() + gaps;
            let leftover = area.width.saturating_sub(used);
            let total_stretch: u32 = members.iter().map(|(_, slot, _)| slot.stretch).sum();
            let mut widths: Vec<u32> = members.iter().map(|(_, _, width)| *width).collect();
            if leftover > 0 && total_stretch > 0 {
                let mut assigned = 0u32;
                for (position, (_, slot, _)) in members.iter().enumerate() {
                    if slot.stretch == 0 {
                        continue;
                    }
                    let share = (u64::from(leftover) * u64::from(slot.stretch)
                        / u64::from(total_stretch)) as u32;
                    widths[position] = widths[position].saturating_add(share);
                    assigned = assigned.saturating_add(share);
                }
                // Any integer-division remainder goes to the first stretched slot so
                // the boxes exactly tile the segment instead of leaving a sliver.
                if assigned < leftover {
                    if let Some(position) = members.iter().position(|(_, slot, _)| slot.stretch > 0)
                    {
                        widths[position] = widths[position].saturating_add(leftover - assigned);
                    }
                }
            }
            let mut cursor = area.x + area.width as i32;
            for (position, (index, _, _)) in members.iter().enumerate() {
                let width = widths[position].min(area.width);
                let rect = Rect::new(cursor - width as i32, area.y, width, area.height);
                cursor = rect.x - 4;
                placed.push((*index, rect));
            }
        }
        placed.sort_by_key(|(index, _)| *index);
        placed
    }

    /// The box of the child at `index`, or `None` when the index is out of range.
    pub fn widget_rect(&self, index: usize) -> Option<Rect> {
        self.slot_bands().iter().copied().find(|(slot, _)| *slot == index).map(|(_, rect)| rect)
    }

    /// The part of `area` left after the children of one kind on its trailing side.
    fn text_area(&self, area: Rect, permanent: bool) -> Rect {
        let mut right = area.x + area.width as i32;
        for (index, rect) in self.slot_bands().iter().copied() {
            if self.widgets[index].permanent != permanent {
                continue;
            }
            right = right.min(rect.x - 4);
        }
        Rect::new(area.x, area.y, (right - area.x).max(0) as u32, area.height)
    }

    /// The size grip's public geometry, or `None` when the grip is disabled.
    ///
    /// A host that resizes its window from the status bar reads this instead of reconstructing
    /// the strip's arithmetic: the exposed box and the painted grip are one derivation (M-10).
    pub fn grip_rect(&self) -> Option<Rect> {
        self.size_grip_rect(self.geometry())
    }

    /// Whether `pos` lies in the size grip's hit region.
    pub fn grip_at(&self, pos: Point) -> bool {
        self.grip_rect().is_some_and(|grip| grip.contains_point(pos))
    }

    /// Whether a size-grip drag is in progress.
    pub fn is_grip_dragging(&self) -> bool {
        self.grip_drag.is_some()
    }

    /// The size grip's own box, or `None` when the grip is off.
    ///
    /// # Why the grip is a box and not a `- 14` literal
    ///
    /// The grip was drawn from `rect.x + width - 14` with three lines spanning 12 px, while the
    /// permanent message reserved `20` for it — two unrelated numbers for one object, so the
    /// measure of "how much room does the grip need" and the measure of "how much room does the
    /// grip use" could not be kept in agreement by inspection. The reserve and the drawing now
    /// read the same box.
    ///
    /// `STATUS_GRIP_SIZE` is a named constant because it is also the answer to "how far from the
    /// strip's corner does the grip sit", which is what the reserve is derived from.
    fn size_grip_rect(&self, band: Rect) -> Option<Rect> {
        if !self.size_grip_enabled {
            return None;
        }
        let size = dimensions::STATUS_GRIP_SIZE.min(band.width).min(band.height);
        // Inset from the corner by the strip's own padding, so the grip's distance from the edge
        // is the same fact as the message's distance from the edge.
        let inset = dimensions::STATUS_BAR_PADDING_H;
        Some(Rect::new(
            band.x + band.width.saturating_sub(size + inset) as i32,
            band.y + band.height.saturating_sub(size + inset) as i32,
            size,
            size,
        ))
    }

    /// The width the permanent message must leave for the grip: 0 when there is no grip.
    ///
    /// Derived from the grip's own box (plus its leading gap), so a wider grip narrows the
    /// message rather than the two overlapping. It is handed to the row as the trailing column's
    /// own width, so the message column's `fill` cannot absorb it.
    fn grip_reserve(&self, band: Rect) -> u32 {
        match self.size_grip_rect(band) {
            Some(grip) => {
                { band.x + band.width as i32 - grip.x + dimensions::STATUS_BAR_PADDING_H as i32 }
                    .max(0) as u32
            }
            None => 0,
        }
    }

    /// The transient message's box and the permanent message's box.
    ///
    /// # Why the segments are assembled rather than subtracted
    ///
    /// The permanent message used to be drawn at `rect.x + 6` with a width of
    /// `rect.width - reserved` and `HorizontalAlignment::Right` — a right-anchored label expressed
    /// as "start at the leading edge and be as wide as everything except the grip", which is a
    /// different statement from "sit against the trailing edge". The two agree only while nothing
    /// else is on the strip; the moment the message needs a box of its own, or the grip's reserve
    /// changes, the spelling has to be re-derived. Anchoring the column to the trailing edge makes
    /// the anchor a property of the derivation, which is how it cannot be forgotten at a call site.
    ///
    /// # The row, expressed as arithmetic
    ///
    /// The two columns used to be handed to a `FlexLayout` rebuilt on every call — two widgets, a
    /// composite, a layout and a `Vec` of results per frame, to place two rectangles whose
    /// relationship is three numbers. The row was `JustifyContent::FlexEnd` with a `fill` leading
    /// column and zero gap, and that resolves to exactly this:
    ///
    /// * the trailing column's drawn width is `max(reserve, padding)`: the `fill` column cannot
    ///   absorb it, so "the reserve is a size the column carries" and "the column is at least that
    ///   wide" are the same statement;
    /// * its box ends at the strip's trailing edge — the `FlexEnd` anchor;
    /// * both columns declare the strip's padding as a leading margin, so the transient box starts
    ///   one padding inside the leading edge and stops one padding short of the trailing column.
    ///   The two leading margins are the gap between the columns.
    ///
    /// The trailing column is clamped to the strip's own width, and the leading one to the strip's
    /// own box: a strip narrower than the reserve would otherwise place a column outside the
    /// control it belongs to (`FlexLayout` resolves the same squeeze by scaling both columns).
    fn segment_boxes(&self, band: Rect) -> (Rect, Rect) {
        let padding = dimensions::STATUS_BAR_PADDING_H;
        let permanent_width = self.grip_reserve(band).max(padding).min(band.width);
        let permanent_x = band.x + band.width.saturating_sub(permanent_width) as i32;
        let message_x = band.x + padding.min(band.width) as i32;
        let message_width = (permanent_x - padding as i32 - message_x).max(0) as u32;
        (
            Rect::new(message_x, band.y, message_width, band.height),
            Rect::new(permanent_x, band.y, permanent_width, band.height),
        )
    }
}

impl Widget for StatusBar {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    /// A status bar paints its own band and positions its children inside it, so descendants
    /// are clipped to the control's rectangle.
    fn children_clip(&self) -> Option<Rect> {
        Some(self.geometry())
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(400, 24)
    }

    /// Advances the transient message's timeout.
    ///
    /// Returns `true` while the message still has time left, which is the same
    /// "a frame is owed" contract every animating control uses. The timeout is the
    /// widget's own promise (`show_message(_, timeout_ms)`), so it must be honoured
    /// here rather than by a caller that already passed the value in.
    fn tick(&mut self, delta_ms: u32) -> bool {
        let Some(timeout_ms) = self.message_deadline_ms else {
            return false;
        };
        self.elapsed_ms = self.elapsed_ms.saturating_add(u64::from(delta_ms));
        if self.elapsed_ms >= timeout_ms {
            self.clear_message();
            false
        } else {
            true
        }
    }

    fn is_animating(&self) -> bool {
        self.message_deadline_ms.is_some()
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why this is explicit per control
    ///
    /// `connect_event` validates a name against the capability table and registers a hub slot; only
    /// `event_signal_dyn` joins that name to the signal the control actually emits. Without it a name
    /// is valid and inert, which is the silent failure `tools/check_event_signal_dyn.sh` exists to
    /// make impossible. The arm set is checked against the capability's published names, so this
    /// list cannot drift from what the control advertises.
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        #[allow(unused_imports)]
        use crate::widget::capability::CapabilityValue;
        match name {
            "message_changed" => {
                Some(EventSignalRef::mapped("message_changed", &self.message_changed, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "size_grip_dragged" => {
                Some(EventSignalRef::mapped("size_grip_dragged", &self.size_grip_dragged, |v| {
                    crate::widget::capability::CapabilityValue::Tuple(crate::compat::Vec::from([
                        crate::widget::capability::CapabilityValue::Int(v.0 as i64),
                        crate::widget::capability::CapabilityValue::Int(v.1 as i64),
                    ]))
                }))
            }
            _ => None,
        }
    }
}

impl WidgetProperties for StatusBar {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "message" => Ok(CapabilityValue::String(self.message().to_string())),
            "size_grip_enabled" => Ok(CapabilityValue::Bool(self.size_grip_enabled())),
            "permanent_message" => Ok(CapabilityValue::String(self.permanent_message().to_string())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "message" => {
                // Timeout 0 means "until replaced", which is what a property
                // write means: the caller wants this text to stay put, not to
                // expire on a timer it never asked for.
                self.show_message(expect_string(value)?, 0);
                Ok(())
            }
            "size_grip_enabled" => {
                self.set_size_grip_enabled(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "permanent_message" => {
                self.set_permanent_message(crate::widget::capability::coercion::expect_string(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["message",  "size_grip_enabled", "permanent_message",BASE_PROPERTY_NAMES]
    }
}

impl EventHandler for StatusBar {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        match event {
            Event::MousePress { pos, button: 1, .. } => {
                if self.base.is_enabled()
                    && self
                        .size_grip_rect(self.geometry())
                        .is_some_and(|grip| grip.contains_point(*pos))
                {
                    self.grip_drag = Some((*pos, (0, 0)));
                }
            }
            Event::MouseMove { pos } => {
                let Some((origin, _)) = self.grip_drag else {
                    return;
                };
                let delta = (pos.x.saturating_sub(origin.x), pos.y.saturating_sub(origin.y));
                if let Some((_, last)) = self.grip_drag.as_mut() {
                    *last = delta;
                }
                self.size_grip_dragged.emit(delta);
            }
            // A release outside the control is never delivered, so leaving the strip must
            // end the gesture too; otherwise the next button-less move keeps dragging.
            Event::MouseRelease { .. } | Event::MouseLeave { .. } => {
                self.grip_drag = None;
            }
            _ => {}
        }
        // A child takes the events aimed at its own box. The boxes are recomputed here
        // rather than cached, so a relayout cannot leave a stale hit region behind.
        if let Event::MousePress { pos, .. }
        | Event::MouseRelease { pos, .. }
        | Event::MouseMove { pos } = event
        {
            let bands = self.slot_bands();
            for (index, band) in bands.iter().copied() {
                if band.contains_point(*pos) {
                    match &mut self.widgets[index].content {
                        StatusContent::Owned(widget) => {
                            widget.set_geometry(band);
                            widget.handle_event(event);
                        }
                        // An id-backed child is mounted in the widget tree, so the tree
                        // painter and dispatcher reach it. This is the placement half only.
                        StatusContent::Registered(widget_id) => {
                            crate::set_widget_geometry(
                                *widget_id,
                                band.x,
                                band.y,
                                band.width,
                                band.height,
                            );
                        }
                    }
                }
            }
        }
    }
}

impl Draw for StatusBar {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        let style = self.style();
        // Background
        //
        // From the style, not a literal. This painted `Color::rgb(240, 240, 240)` and so
        // stayed light in a dark theme — a light band across the bottom of a dark window.
        // The literal survives only as the fallback for a style with no colour set.
        let band = style.background_color.unwrap_or(Color::rgb(240, 240, 240));
        context.face_with_gradient_corners(
            rect,
            band,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        context.draw_line(
            Point::new(rect.x, rect.y),
            Point::new(rect.x + rect.width as i32, rect.y),
            style.border_color.unwrap_or_else(|| band.contrast_color().with_alpha(60)),
        );

        // The **effective font** — the resolved theme/caller font — so both messages honour the
        // theme body font and the user's text scale (D09-STYLE-01).
        let font = effective_font(style);

        // Glue the strip's ink to the strip's own fill, rather than to a literal: the fill is
        // what the theme resolved, so the ink follows it into either appearance.
        let ink = style.text_color.unwrap_or_else(|| band.contrast_color());

        // The two segments: the message fills the room the permanent column and the grip leave,
        // and the permanent message is anchored to the trailing edge. One derivation for both, so
        // neither can be positioned against the other's assumption.
        let (message_box, permanent_box) = self.segment_boxes(rect);
        // Temporary message (left side). Child widgets occupy the column's trailing
        // side, so the text yields to them; with no children the box is unchanged.
        let message_box = self.text_area(message_box, false);
        if !self.message.is_empty() {
            context.draw_text_fitted_ellipsis(
                context.text_line(message_box, font),
                &self.message,
                font,
                ink,
                HorizontalAlignment::Left,
            );
        }
        // Permanent message (right side, before the size grip).
        let permanent_box = self.text_area(permanent_box, true);
        if !self.permanent_message.is_empty() {
            // Muted relative to the main message. The old form blended the ink *toward the
            // band*, which on a dark appearance pulled light text 40% of the way toward a dark
            // band — i.e. it lowered the contrast it was meant to preserve, and the light-mode
            // fallback was a hardcoded `rgb(80,80,80)`, so the two branches disagreed about
            // which appearance they were describing. Blending toward the *band* by a smaller
            // amount, then asserting a legible ratio, is the same visual intent without the
            // direction error.
            let muted = ink.blend(&band, 0.25).legible_on(band, 4.5);
            // The box is the column's own interior, panned to the right within it: the column is at
            // least as wide as the grip's reserve, and the text is anchored to the column's
            // trailing edge rather than to the strip's.
            context.draw_text_fitted_ellipsis(
                context.text_line(permanent_box, font),
                &self.permanent_message,
                font,
                muted,
                HorizontalAlignment::Right,
            );
        }
        // Size grip (bottom-right corner). Drawn inside the box the reserve above was derived
        // from, so the message stops exactly where the grip begins.
        if let Some(grip) = self.size_grip_rect(rect) {
            let grip_ink =
                style.border_color.unwrap_or_else(|| band.contrast_color().with_alpha(120));
            // Three diagonals across the grip's own box, so the ink scales with the box rather
            // than with three separate `i * 4` and `+ 12` literals.
            let step = (grip.width / 3).max(1) as i32;
            for i in 0..3 {
                let offset = i * step;
                context.draw_line(
                    Point::new(grip.x + offset, grip.y + grip.height as i32 - 1),
                    Point::new(grip.x + grip.width as i32 - 1, grip.y + offset),
                    grip_ink,
                );
            }
        }

        // Child widgets are painted last, each in the box the same band derivation reports,
        // so their hit boxes and their pixels agree.
        let bands = self.slot_bands();
        for (index, band) in bands.iter().copied() {
            match &mut self.widgets[index].content {
                StatusContent::Owned(widget) => {
                    widget.set_geometry(band);
                    if let Some(drawable) = crate::widget::draw_bridge::draw_of(widget.as_mut()) {
                        drawable.draw(context);
                    }
                }
                StatusContent::Registered(widget_id) => {
                    crate::set_widget_geometry(*widget_id, band.x, band.y, band.width, band.height);
                }
            }
        }
        self.base.paint_disabled_veil(context, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Rect;

    /// The grip's drawn box and the room reserved for it are one derivation.
    ///
    /// They were two unrelated numbers: the grip was drawn from `rect.x + width - 14` with three
    /// lines spanning 12 px, while the permanent message reserved `20` for it. A wider grip, or
    /// a strip narrow enough for the difference to show, put the message on top of the grip.
    #[test]
    fn the_size_grip_and_its_reserve_are_one_derivation() {
        let band = Rect::new(0, 0, 240, 24);
        let mut bar = StatusBar::new(band);

        // A fresh status bar shows a grip; turning it off reserves nothing at all, which is the
        // half the previous code could not express (it reserved `4` for a grip it never drew).
        bar.set_size_grip_enabled(false);
        assert!(bar.size_grip_rect(band).is_none(), "a disabled grip has no box");
        assert_eq!(bar.grip_reserve(band), 0, "and nothing is reserved for it");

        bar.set_size_grip_enabled(true);
        let grip = bar.size_grip_rect(band).expect("the grip is enabled");
        let reserve = bar.grip_reserve(band);

        // The grip is inside the strip, and the reserve reaches from the strip's trailing edge
        // to the grip's own leading edge (plus the strip's padding as the gap).
        assert!(grip.x >= band.x, "the grip must not leave the strip: {grip:?}");
        assert!(
            grip.x + grip.width as i32 <= band.x + band.width as i32,
            "and must not run past it: {grip:?}"
        );
        assert_eq!(
            reserve,
            (band.x + band.width as i32 - grip.x) as u32 + dimensions::STATUS_BAR_PADDING_H,
            "the message's reserve is measured from the grip's own box"
        );
        // The message's box therefore stops at or before the grip's leading edge.
        let message_right = band.x + band.width as i32 - reserve as i32;
        assert!(
            message_right <= grip.x,
            "a right-aligned message must not be painted under the grip:              message ends at {message_right}, grip starts at {}",
            grip.x
        );
    }

    /// The grip scales with the shared size rather than a private set of literals.
    #[test]
    fn the_grip_uses_the_shared_size() {
        let band = Rect::new(0, 0, 240, 24);
        let mut bar = StatusBar::new(band);
        bar.set_size_grip_enabled(true);
        let grip = bar.size_grip_rect(band).expect("enabled");
        assert_eq!(grip.width, dimensions::STATUS_GRIP_SIZE);
        assert_eq!(grip.height, dimensions::STATUS_GRIP_SIZE);
        assert_eq!(
            band.x + band.width as i32 - (grip.x + grip.width as i32),
            dimensions::STATUS_BAR_PADDING_H as i32,
            "the grip keeps the strip's own padding from the corner"
        );
    }

    #[test]
    fn statusbar_creation_defaults() {
        let sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        assert!(sb.message().is_empty());
        assert!(sb.permanent_message().is_empty());
        assert!(sb.size_grip_enabled());
    }

    #[test]
    fn statusbar_show_message() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        assert!(sb.message().is_empty());
        sb.show_message("Ready", 3000);
        assert_eq!(sb.message(), "Ready");
    }

    #[test]
    fn statusbar_message_timeout_clears_on_tick() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        sb.show_message("Busy", 50);
        assert!(sb.is_animating(), "a timed message owes frames");
        assert!(sb.tick(20), "still inside the timeout");
        assert_eq!(sb.message(), "Busy");
        assert!(!sb.tick(40), "the frame that crosses the deadline is the last");
        assert!(sb.message().is_empty(), "the timeout must clear the message");
        assert!(!sb.is_animating());
    }

    #[test]
    fn statusbar_message_without_timeout_persists() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        sb.show_message("Ready", 0);
        assert!(!sb.is_animating());
        assert!(!sb.tick(10_000));
        assert_eq!(sb.message(), "Ready", "timeout 0 means until replaced");
    }

    #[test]
    fn statusbar_clear_message() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        sb.show_message("Busy", 5000);
        assert_eq!(sb.message(), "Busy");
        sb.clear_message();
        assert!(sb.message().is_empty());
    }

    #[test]
    fn statusbar_permanent_message() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        assert!(sb.permanent_message().is_empty());
        sb.set_permanent_message("Line: 1  Col: 1");
        assert_eq!(sb.permanent_message(), "Line: 1  Col: 1");
        sb.set_permanent_message("");
        assert!(sb.permanent_message().is_empty());
    }

    #[test]
    fn statusbar_size_grip() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        assert!(sb.size_grip_enabled());
        sb.set_size_grip_enabled(false);
        assert!(!sb.size_grip_enabled());
        sb.set_size_grip_enabled(true);
        assert!(sb.size_grip_enabled());
    }

    #[test]
    fn statusbar_geometry_delegation() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        sb.set_geometry(Rect::new(0, 700, 800, 24));
        assert_eq!(sb.geometry(), Rect::new(0, 700, 800, 24));
    }

    #[test]
    fn statusbar_visibility() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        assert!(sb.is_visible());
        sb.hide();
        assert!(!sb.is_visible());
        sb.show();
        assert!(sb.is_visible());
    }

    #[test]
    fn statusbar_signal_accessors() {
        let sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        let _ = &sb.message_changed;
    }

    #[test]
    fn statusbar_id_kind() {
        let sb_a = StatusBar::new(Rect::new(0, 0, 800, 24));
        let sb_b = StatusBar::new(Rect::new(0, 0, 800, 24));
        assert_ne!(sb_a.id(), sb_b.id());
        assert_eq!(sb_a.kind(), WidgetKind::StatusBar);
        assert_eq!(sb_b.kind(), WidgetKind::StatusBar);
    }

    #[test]
    fn statusbar_draw_produces_svg_output() {
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        sb.show_message("Ready", 3000);
        let svg = crate::widget::svg::render_to_svg(&mut sb);
        assert!(svg.starts_with("<svg"));
    }

    /// The permanent message is anchored to the strip's trailing edge, clear of the grip.
    ///
    /// # What this pins
    ///
    /// BLUE22 §F.2.2 records this control's defect as "the last segment's position hard-coded".
    /// The old form drew the permanent message from `rect.x + 6` with a width of
    /// `rect.width - reserved` and right alignment — a *right-anchored* label expressed as "start at
    /// the leading edge and be wide" — so the anchor was width arithmetic rather than a statement
    /// about the edge. The row now expresses it as `justify_content = FlexEnd`.
    ///
    /// The assertion is the relation that matters: the segment reaches the strip's trailing edge,
    /// and the grip sits inside the room it reserved. The segment's drawn width is
    /// `max(reserve, padding)`, so the test states the containment rather than an equality that
    /// would encode the derivation's arithmetic.
    #[test]
    fn the_permanent_segment_reaches_the_trailing_edge_and_clears_the_grip() {
        let strip = Rect::new(0, 0, 400, 24);
        let mut sb = StatusBar::new(strip);
        sb.set_size_grip_enabled(true);
        sb.set_permanent_message("Line: 1");

        let (_, permanent) = sb.segment_boxes(strip);
        let grip = sb.size_grip_rect(strip).expect("the grip is enabled");
        assert_eq!(
            permanent.x + permanent.width as i32,
            strip.x + strip.width as i32,
            "the permanent segment must reach the strip's trailing edge: {permanent:?}"
        );
        assert!(
            grip.x >= permanent.x,
            "and the grip must still be inside it, so the message clears the corner: \
             segment {permanent:?}, grip {grip:?}"
        );
        assert!(
            permanent.width >= sb.grip_reserve(strip),
            "the segment carries at least the grip's reserve, so the message cannot reach the \
             corner: segment width {}, reserve {}",
            permanent.width,
            sb.grip_reserve(strip)
        );
    }

    /// The transient message fills the room the permanent one and the grip leave.
    #[test]
    fn the_transient_segment_yields_to_the_permanent_one_and_the_grip() {
        let strip = Rect::new(0, 0, 400, 24);
        let mut sb = StatusBar::new(strip);
        sb.show_message("Ready", 0);
        sb.set_permanent_message("Line: 1");

        let (message, permanent) = sb.segment_boxes(strip);
        assert_eq!(
            message.x,
            dimensions::STATUS_BAR_PADDING_H as i32,
            "the message starts at the strip's own padding: {message:?}"
        );
        assert!(
            message.x + message.width as i32 <= permanent.x,
            "the two segments must not overlap: message {message:?}, permanent {permanent:?}"
        );
        assert_eq!(
            permanent.x + permanent.width as i32,
            strip.x + strip.width as i32,
            "and the permanent one keeps the trailing edge"
        );
    }

    /// Turning the grip off lets the permanent message use the room the grip reserved.
    ///
    /// The reserve is derived from the grip's own box, so a strip with no grip reserves nothing
    /// rather than keeping a constant's worth of empty space.
    #[test]
    fn without_a_grip_the_permanent_segment_reaches_the_corner() {
        let strip = Rect::new(0, 0, 400, 24);
        let mut sb = StatusBar::new(strip);
        sb.set_size_grip_enabled(false);
        sb.set_permanent_message("Line: 1");
        assert_eq!(sb.grip_reserve(strip), 0, "no grip reserves no room");
        let (_, permanent) = sb.segment_boxes(strip);
        assert_eq!(
            permanent.x + permanent.width as i32,
            strip.x + strip.width as i32,
            "the segment now reaches the strip's trailing edge: {permanent:?}"
        );
    }

    // ── Enabled contract (BLUE19 T-5 follow-up) ───────────────────────────

    #[test]
    fn statusbar_disabled_does_not_announce_a_message_the_user_cannot_see() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let seen = Arc::new(AtomicUsize::new(0));
        let mut sb = StatusBar::new(Rect::new(0, 0, 800, 24));
        {
            let seen = seen.clone();
            sb.message_changed.connect(move |_| {
                seen.fetch_add(1, Ordering::SeqCst);
            });
        }

        sb.show_message("Ready", 0);
        assert_eq!(seen.load(Ordering::SeqCst), 1, "the enabled path must reach a listener");
        assert_eq!(sb.message(), "Ready");

        sb.set_enabled(false);
        sb.show_message("Hidden", 0);
        assert_eq!(sb.message(), "Hidden", "the message is still stored; the host owns the data");
        assert_eq!(
            seen.load(Ordering::SeqCst),
            1,
            "a disabled status bar must not announce text the user cannot see"
        );
        assert!(sb.message_changed_suppression_reason().is_some());

        sb.set_enabled(true);
        assert!(sb.message_changed_suppression_reason().is_none());
        sb.clear_message();
        assert_eq!(seen.load(Ordering::SeqCst), 2, "re-enabling restores the signal");
        assert_eq!(sb.message(), "");
    }

    /// Child widgets take the trailing side of their own segment; with none, both
    /// message boxes are exactly where they always were.
    #[test]
    fn child_widgets_claim_the_trailing_side_of_their_segment() {
        use crate::widget::Label;

        let band = Rect::new(0, 0, 300, 24);
        let mut bar = StatusBar::new(band);
        let (before_message, before_permanent) = bar.segment_boxes(band);

        let transient =
            bar.add_widget(Box::new(Label::new("st".to_string(), Rect::new(0, 0, 0, 0))));
        assert_eq!(bar.widget_count(), 1);
        assert_eq!(bar.widget_is_permanent(transient), Some(false));
        let transient_box = bar.widget_rect(transient).expect("a placed child has a box");
        assert_eq!(
            transient_box.x + transient_box.width as i32,
            before_message.x + before_message.width as i32,
            "a transient child is right-aligned in the message column"
        );
        let message = bar.text_area(before_message, false);
        assert!(message.width <= before_message.width);
        assert_eq!(message.x, before_message.x);

        let permanent =
            bar.add_permanent_widget(Box::new(Label::new("p".to_string(), Rect::new(0, 0, 0, 0))));
        assert_eq!(bar.widget_is_permanent(permanent), Some(true));
        let permanent_box = bar.widget_rect(permanent).expect("the permanent child has a box");
        assert_eq!(
            permanent_box.x + permanent_box.width as i32,
            before_permanent.x + before_permanent.width as i32,
            "a permanent child is right-aligned in the permanent column"
        );

        assert!(bar.remove_widget(transient).is_some());
        assert!(bar.remove_widget(99).is_none());
        assert_eq!(bar.widget_count(), 1);
    }

    /// Dragging the grip reports the total delta since the press and stops on release.
    #[test]
    fn the_size_grip_reports_a_drag() {
        use std::sync::{Arc, Mutex};

        let band = Rect::new(0, 0, 300, 24);
        let mut bar = StatusBar::new(band);
        let drags = Arc::new(Mutex::new(Vec::new()));
        let sink = drags.clone();
        bar.size_grip_dragged.connect(move |delta| {
            sink.lock().unwrap().push(*delta);
        });

        let grip = bar.size_grip_rect(band).expect("the grip is enabled");
        bar.handle_event(&Event::mouse_press(grip.x + 2, grip.y + 2, 1));
        assert!(bar.is_grip_dragging());
        bar.handle_event(&Event::mouse_move(grip.x + 12, grip.y + 7));
        bar.handle_event(&Event::mouse_move(grip.x + 22, grip.y + 9));
        assert_eq!(
            &*drags.lock().unwrap(),
            &[(10, 5), (20, 7)],
            "deltas are from the press origin"
        );
        bar.handle_event(&Event::mouse_release(grip.x + 22, grip.y + 9, 1, 0));
        assert!(!bar.is_grip_dragging());
        bar.handle_event(&Event::mouse_move(grip.x + 40, grip.y + 40));
        assert_eq!(drags.lock().unwrap().len(), 2, "a released grip reports nothing more");
    }

    /// M-017: a positive stretch factor shares the segment's leftover width, and the
    /// default `0` keeps the exact fixed boxes the strip always had.
    #[test]
    fn a_stretch_factor_shares_the_leftover_width() {
        use crate::widget::Label;

        let mut bar = StatusBar::new(Rect::new(0, 0, 400, 24));
        let plain = bar.add_widget(Box::new(Label::new("x".to_string(), Rect::new(0, 0, 40, 20))));
        let expected = bar.widget(plain).expect("the widget is installed").size_hint().width;
        let plain_rect = bar.widget_rect(plain).expect("the widget has a box");
        assert_eq!(plain_rect.width, expected, "a factor of zero is the historical fixed width");

        let mut bar = StatusBar::new(Rect::new(0, 0, 400, 24));
        let left = bar.add_widget_with_stretch(
            Box::new(Label::new("x".to_string(), Rect::new(0, 0, 40, 20))),
            1,
        );
        let right = bar.add_widget_with_stretch(
            Box::new(Label::new("x".to_string(), Rect::new(0, 0, 40, 20))),
            1,
        );
        let left_rect = bar.widget_rect(left).expect("the first slot has a box");
        let right_rect = bar.widget_rect(right).expect("the second slot has a box");
        assert!(
            left_rect.width > expected && right_rect.width > expected,
            "the leftover width was shared"
        );
        assert!(
            (left_rect.width as i32 - right_rect.width as i32).abs() <= 1,
            "equal factors receive equal shares (one integer remainder): {left_rect:?} {right_rect:?}"
        );
    }

    /// RW-2: an id-backed slot is placed by this control but owned by the caller, so it has no
    /// box here and its removal returns nothing.
    #[test]
    fn an_id_backed_slot_has_no_owned_box() {
        let mut bar = StatusBar::new(Rect::new(0, 0, 400, 24));
        let index = bar.add_widget_id(0x51, 0);
        assert_eq!(bar.widget_id(index), Some(0x51));
        assert!(bar.widget(index).is_none(), "an id-backed slot owns no widget");
        assert!(bar.widget_rect(index).is_some(), "the slot still gets a box on the strip");
        let _svg = crate::widget::svg::render_to_svg(&mut bar);
        assert!(bar.remove_widget(index).is_none(), "removal returns no owned box");
        assert_eq!(bar.widget_count(), 0);
    }

    /// Toggling the grip re-lays the cached child bands.
    ///
    /// # The defect this pins
    ///
    /// `slot_signature` hashed the geometry and slots but not `size_grip_enabled`, while the
    /// band arithmetic reads it through `grip_reserve`. After a cache was filled, disabling
    /// the grip returned the old bands: the child kept the grip-reserved x and the message
    /// still stopped short of the corner.
    #[test]
    fn disabling_the_grip_relays_out_the_children() {
        let mut bar = StatusBar::new(Rect::new(0, 0, 240, 24));
        bar.add_widget(Box::new(crate::widget::Label::new(
            "child".to_string(),
            Rect::new(0, 0, 10, 10),
        )));
        // Fill the cache with the grip enabled.
        let before = bar.slot_bands();
        let before_band = before[0].1;

        bar.set_size_grip_enabled(false);
        let after = bar.slot_bands();
        assert!(
            after[0].1 != before_band,
            "removing the grip reserve must re-lay the child: {before_band:?} -> {:?}",
            after[0].1
        );
    }

    /// A disabled bar must not arm a grip drag; leaving the strip must end one.
    #[test]
    fn the_grip_drag_is_gated_on_enabled_and_cleared_on_leave() {
        let mut bar = StatusBar::new(Rect::new(0, 0, 800, 24));
        let grip = bar.size_grip_rect(bar.geometry()).expect("the grip is enabled");
        let grab = Point::new(grip.x + 1, grip.y + 1);

        bar.set_enabled(false);
        bar.handle_event(&Event::mouse_press(grab.x, grab.y, 1));
        assert!(!bar.is_grip_dragging(), "a disabled bar must not start a grip drag");

        bar.set_enabled(true);
        bar.handle_event(&Event::mouse_press(grab.x, grab.y, 1));
        assert!(bar.is_grip_dragging());
        bar.handle_event(&Event::MouseLeave { pos: Point::new(-1, -1) });
        assert!(!bar.is_grip_dragging(), "leaving the strip must end the gesture");
    }
}
