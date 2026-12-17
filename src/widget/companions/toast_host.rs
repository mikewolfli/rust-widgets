//! `ToastHost` — a bounded toast queue with expiry and overflow policy.

use crate::compat::{String, ToString, Vec};
use crate::core::{Color, Font, Point, Rect, Size};
use crate::event::{Event, EventHandler};
use crate::impl_draw_bridge;
use crate::impl_widget_property_hooks;
use crate::property_names_of;
use crate::render::RenderContext;
use crate::signal::{EventSignalRef, Signal1};
use crate::widget::capability::coercion::{expect_u32, expect_usize};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::menu_toolbar::popup_reveal::PopupReveal;
use crate::widget::metrics::{effective_font, estimate_text_width};
use crate::widget::special_widgets::toast::{Toast, ToastItem, ToastLevel};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};

use super::helpers::{expect_token, surface_ink};

// ---------------------------------------------------------------------------
// COMP-12 ToastHost
// ---------------------------------------------------------------------------

/// Where a toast host anchors its rows.
///
/// # Relationship to `ToastStack`'s anchor
///
/// The host accepts the four corners plus two centred positions; `ToastStack` implements only
/// the corners. The two are therefore distinct types (principle #49), not duplicate spellings:
/// this six-position set is a strict superset, and the stack's anchor converts into it through
/// `From`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastAnchor {
    /// Top-left.
    TopLeft,
    /// Top-centre.
    TopCenter,
    /// Top-right.
    TopRight,
    /// Bottom-left, the default.
    #[default]
    BottomLeft,
    /// Bottom-centre.
    BottomCenter,
    /// Bottom-right.
    BottomRight,
}

impl ToastAnchor {
    /// The published token.
    pub fn as_str(self) -> &'static str {
        match self {
            ToastAnchor::TopLeft => "top_left",
            ToastAnchor::TopCenter => "top_center",
            ToastAnchor::TopRight => "top_right",
            ToastAnchor::BottomLeft => "bottom_left",
            ToastAnchor::BottomCenter => "bottom_center",
            ToastAnchor::BottomRight => "bottom_right",
        }
    }
    /// Parses the published token.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "top_left" => Some(ToastAnchor::TopLeft),
            "top_center" => Some(ToastAnchor::TopCenter),
            "top_right" => Some(ToastAnchor::TopRight),
            "bottom_left" => Some(ToastAnchor::BottomLeft),
            "bottom_center" => Some(ToastAnchor::BottomCenter),
            "bottom_right" => Some(ToastAnchor::BottomRight),
            _ => None,
        }
    }
    fn is_top(self) -> bool {
        matches!(self, ToastAnchor::TopLeft | ToastAnchor::TopCenter | ToastAnchor::TopRight)
    }
}

/// Which end of a toast host receives the newest row.
///
/// The toast stack owns the single definition (principle #54); this path is the companion's
/// historical spelling of the same type. The host's constructor states `NewestAtTop` explicitly,
/// which is its historical default.
pub use crate::widget::special_widgets::toast::ToastStackingDirection;

/// What a toast host does when a push arrives and every slot is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastOverflowPolicy {
    /// Discard the oldest visible toast and show the new one.
    #[default]
    DropOldest,
    /// Reject the new toast.
    DropNewest,
    /// Hold the new toast until a visible slot frees up.
    Queue,
}

impl ToastOverflowPolicy {
    /// The published token.
    pub fn as_str(self) -> &'static str {
        match self {
            ToastOverflowPolicy::DropOldest => "drop_oldest",
            ToastOverflowPolicy::DropNewest => "drop_newest",
            ToastOverflowPolicy::Queue => "queue",
        }
    }
    /// Parses the published token.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "drop_oldest" => Some(ToastOverflowPolicy::DropOldest),
            "drop_newest" => Some(ToastOverflowPolicy::DropNewest),
            "queue" => Some(ToastOverflowPolicy::Queue),
            _ => None,
        }
    }
}

/// A toast owned by a [`ToastHost`]: the message plus its host-assigned id and deadline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedToast {
    id: u64,
    message: String,
    level: ToastLevel,
    duration_ms: u32,
    deadline_ms: u64,
    action_label: Option<String>,
}

impl HostedToast {
    /// The host-assigned id.
    pub fn id(&self) -> u64 {
        self.id
    }
    /// The message.
    pub fn message(&self) -> &str {
        &self.message
    }
    /// The severity level.
    pub fn level(&self) -> ToastLevel {
        self.level
    }
    /// The duration this toast was admitted with.
    pub fn duration_ms(&self) -> u32 {
        self.duration_ms
    }
    /// The monotonic time at which it expires.
    pub fn deadline_ms(&self) -> u64 {
        self.deadline_ms
    }
    /// The optional action label carried by the pushed toast.
    pub fn action_label(&self) -> Option<&str> {
        self.action_label.as_deref()
    }
}

/// Height of one host-owned toast row.
const TOAST_ROW_HEIGHT: u32 = 38;
/// Gap between toast rows.
const TOAST_ROW_GAP: u32 = 6;
/// Inset from the anchored edge.
const TOAST_INSET: u32 = 8;

/// A toast queue with visible/queued caps, expiry and a bounded overflow policy.
///
/// `Toast` and `ToastItem` provide the payload; this control provides the lifecycle their own
/// documents assign to the host: automatic expiry, a queue cap, and an explicit overflow
/// policy. It paints its visible rows and dismisses the row clicked.
///
/// A host that shares a screen edge with a `Snackbar` or a `ToastStack` joins their `OverlayStack`
/// through [`Self::set_overlay_offset`], so the controls stack instead of painting over each other
/// (SP-124). With no stack the offset stays zero and the picture is unchanged.
pub struct ToastHost {
    base: BaseWidget,
    visible: Vec<HostedToast>,
    queued: Vec<HostedToast>,
    max_visible: usize,
    max_queued: usize,
    default_duration_ms: u32,
    anchor: ToastAnchor,
    stacking_direction: ToastStackingDirection,
    overflow_policy: ToastOverflowPolicy,
    next_id: u64,
    now_ms: u64,
    /// A host-assigned offset that clears the controls reserved before it (SP-124).
    ///
    /// Zero is the unstacked picture, so a host that never joins an `OverlayStack` paints
    /// exactly the same rows as before.
    overlay_offset: i32,
    /// The newest row's rise-in/fall-out reveal (W10-05).
    reveal: PopupReveal,
    /// The exit reveal started when a row is removed (W10-05).
    exit: PopupReveal,
    /// The row that just left and the rectangle it occupied while exiting (W14-01).
    exiting: Option<(HostedToast, Rect)>,
    /// Emitted with the id of a toast removed by its deadline.
    pub toast_expired: Signal1<u64>,
    /// Emitted with the id of a toast removed by [`Self::dismiss`], a policy drop or
    /// [`Self::dismiss_all`].
    pub toast_dismissed: Signal1<u64>,
    /// Emitted with the number of toasts already waiting when a push was rejected.
    pub queue_overflow: Signal1<usize>,
    /// Emitted with the id of a toast whose action label was pressed.
    pub toast_activated: Signal1<u64>,
}

impl ToastHost {
    /// Creates an empty host with five visible rows and a ten-entry queue.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::ToastHost, geometry, "ToastHost"),
            visible: Vec::new(),
            queued: Vec::new(),
            max_visible: 5,
            max_queued: 10,
            default_duration_ms: 3000,
            anchor: ToastAnchor::BottomLeft,
            stacking_direction: ToastStackingDirection::NewestAtTop,
            overflow_policy: ToastOverflowPolicy::DropOldest,
            next_id: 1,
            now_ms: 0,
            overlay_offset: 0,
            reveal: PopupReveal::new(true),
            exit: PopupReveal::new(true),
            exiting: None,
            toast_expired: Signal1::new(),
            toast_dismissed: Signal1::new(),
            queue_overflow: Signal1::new(),
            toast_activated: Signal1::new(),
        }
    }

    /// Pushes a `Toast` using the host's last observed clock.
    ///
    /// Call [`Self::expire_toasts`] with the host clock once per frame, or use
    /// [`Self::push_at`] to supply the timestamp explicitly.
    pub fn push(&mut self, toast: Toast) -> Option<u64> {
        self.push_at(toast, self.now_ms)
    }

    /// Pushes a `Toast` at an explicit monotonic time.
    ///
    /// CP2-5: this converts the `Toast` to the shared `ToastItem` and admits it through
    /// [`Self::push_item`], so the documented "the host accepts both payload spellings" promise
    /// has one admission path instead of a sibling that nothing calls.
    pub fn push_at(&mut self, toast: Toast, now_ms: u64) -> Option<u64> {
        self.now_ms = self.now_ms.max(now_ms);
        let duration = if toast.ttl_ms() == 0 { self.default_duration_ms } else { toast.ttl_ms() };
        let item = ToastItem {
            // `push_item` documents that the item's own string id is not the host id; the queue's
            // numeric id is assigned by `hosted`.
            id: String::new(),
            message: toast.message().to_string(),
            level: toast.level(),
            ttl_ms: duration,
            action_label: toast.action_label().map(String::from),
        };
        self.push_item(item)
    }

    /// Pushes an existing `ToastItem` at the host's last observed clock.
    ///
    /// The item's string `id` is not used as the host id: the queue's signals carry the
    /// stable numeric id the host assigns, so `toast_expired` and `toast_dismissed` identify
    /// the same entry they admitted.
    pub fn push_item(&mut self, item: ToastItem) -> Option<u64> {
        let duration = if item.ttl_ms == 0 { self.default_duration_ms } else { item.ttl_ms };
        let hosted = self.hosted(item.message, item.level, duration, item.action_label);
        self.admit(hosted)
    }

    /// Expires every visible toast whose deadline has passed, then promotes queued entries.
    ///
    /// Returns the number expired.
    pub fn expire_toasts(&mut self, now_ms: u64) -> usize {
        self.now_ms = self.now_ms.max(now_ms);
        let now = self.now_ms;
        let visible_before = self.visible.len();
        let expired: Vec<u64> = self
            .visible
            .iter()
            .filter(|toast| toast.deadline_ms <= now)
            .map(|toast| toast.id)
            .collect();
        let mut removals: Vec<(usize, Rect)> = self
            .visible
            .iter()
            .enumerate()
            .filter(|(_, toast)| toast.deadline_ms <= now)
            .map(|(index, _)| (index, self.row_rect(index).unwrap_or_else(|| self.geometry())))
            .collect();
        let mut staged = None;
        for (index, rect) in removals.drain(..).rev() {
            let toast = self.visible.remove(index);
            staged = Some((toast, rect));
        }
        for id in &expired {
            self.toast_expired.emit(*id);
        }
        if let Some((toast, rect)) = staged {
            self.exiting = Some((toast, rect));
            self.begin_exit();
        }
        self.promote();
        // `push` documents this as a once-per-frame call. Requesting a repaint unconditionally
        // made an empty queue re-rasterise the whole window on every frame; only an expiry or a
        // promotion changes a pixel.
        if !expired.is_empty() || self.visible.len() != visible_before {
            #[cfg(not(alloc_frugal))]
            self.submit_rows_changed();
            self.base.request_redraw();
        }
        expired.len()
    }

    /// Dismisses one toast (visible or queued) by id.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let removed = self.remove_id(id);
        if removed {
            self.toast_dismissed.emit(id);
            self.begin_exit();
            self.promote();
            #[cfg(not(alloc_frugal))]
            self.submit_rows_changed();
            self.base.request_redraw();
        }
        removed
    }

    /// Dismisses every visible and queued toast. Returns how many were removed.
    pub fn dismiss_all(&mut self) -> usize {
        let mut ids = Vec::new();
        let visible_count = self.visible.len();
        let rects: Vec<Rect> = (0..visible_count)
            .map(|index| self.row_rect(index).unwrap_or_else(|| self.geometry()))
            .collect();
        let mut staged = None;
        for (index, toast) in self.visible.drain(..).enumerate() {
            ids.push(toast.id);
            if index == 0 {
                staged = Some((toast, rects[index]));
            }
        }
        for toast in self.queued.drain(..) {
            ids.push(toast.id);
        }
        for id in &ids {
            self.toast_dismissed.emit(*id);
        }
        if let Some((toast, rect)) = staged {
            self.exiting = Some((toast, rect));
        }
        if !ids.is_empty() {
            self.reveal.jump_to(true);
            self.begin_exit();
            #[cfg(not(alloc_frugal))]
            self.submit_rows_changed();
        }
        self.base.request_redraw();
        ids.len()
    }

    /// Returns the visible rows, oldest first.
    pub fn visible_toasts(&self) -> &[HostedToast] {
        &self.visible
    }

    /// Returns the waiting rows, oldest first.
    pub fn queued_toasts(&self) -> &[HostedToast] {
        &self.queued
    }

    /// Returns the host's last observed clock.
    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// Sets the visible-row cap. Extras move to the queue, or overflow if it is full.
    pub fn set_max_visible(&mut self, max_visible: usize) {
        let max_visible = max_visible.max(1);
        self.max_visible = max_visible;
        let mut changed = false;
        while self.visible.len() > self.max_visible {
            let rect = self.row_rect(0).unwrap_or_else(|| self.geometry());
            let extra = self.visible.remove(0);
            changed = true;
            if self.queued.len() < self.max_queued {
                self.queued.insert(0, extra);
            } else {
                self.toast_dismissed.emit(extra.id);
                self.queue_overflow.emit(self.queued.len() + 1);
                self.exiting = Some((extra, rect));
                self.begin_exit();
            }
        }
        if changed {
            #[cfg(not(alloc_frugal))]
            self.submit_rows_changed();
        }
        self.base.request_redraw();
    }

    /// Returns the visible-row cap.
    pub fn max_visible(&self) -> usize {
        self.max_visible
    }

    /// Sets the waiting-row cap, clamped to `1..=64`; extras are dropped and reported.
    ///
    /// The visible cap's counterpart: a shrink removes the oldest waiting rows and reports each
    /// through `toast_dismissed` and `queue_overflow`, so a host counting deliveries sees them.
    pub fn set_max_queued(&mut self, max_queued: usize) {
        let max_queued = max_queued.clamp(1, 64);
        self.max_queued = max_queued;
        let mut changed = false;
        while self.queued.len() > self.max_queued {
            let extra = self.queued.remove(0);
            self.toast_dismissed.emit(extra.id);
            self.queue_overflow.emit(self.queued.len() + 1);
            changed = true;
        }
        if changed {
            #[cfg(not(alloc_frugal))]
            self.submit_rows_changed();
        }
        self.base.request_redraw();
    }

    /// Returns the waiting-row cap.
    pub fn max_queued(&self) -> usize {
        self.max_queued
    }

    /// Sets the duration used when a pushed toast has no ttl of its own.
    pub fn set_default_duration_ms(&mut self, duration_ms: u32) {
        self.default_duration_ms = duration_ms.max(100);
    }

    /// Returns the default duration.
    pub fn default_duration_ms(&self) -> u32 {
        self.default_duration_ms
    }

    /// Sets the anchor corner.
    pub fn set_anchor(&mut self, anchor: ToastAnchor) {
        if self.anchor != anchor {
            self.anchor = anchor;
            self.base.request_redraw();
        }
    }

    /// Returns the anchor.
    pub fn anchor(&self) -> ToastAnchor {
        self.anchor
    }

    /// Sets the stacking direction.
    pub fn set_stacking_direction(&mut self, direction: ToastStackingDirection) {
        if self.stacking_direction != direction {
            self.stacking_direction = direction;
            self.base.request_redraw();
        }
    }

    /// Returns the stacking direction.
    pub fn stacking_direction(&self) -> ToastStackingDirection {
        self.stacking_direction
    }

    /// Sets the overflow policy.
    pub fn set_overflow_policy(&mut self, policy: ToastOverflowPolicy) {
        self.overflow_policy = policy;
    }

    /// Returns the overflow policy.
    pub fn overflow_policy(&self) -> ToastOverflowPolicy {
        self.overflow_policy
    }

    /// The host-assigned offset that clears another overlay control (SP-124).
    pub fn overlay_offset(&self) -> i32 {
        self.overlay_offset
    }

    /// Moves the host's rows clear of the controls stacked before it (SP-124).
    ///
    /// The sign follows the anchor: a bottom-anchored host rises by `offset`, a top-anchored one
    /// descends. Zero leaves every row where it was, so a single host is unaffected.
    pub fn set_overlay_offset(&mut self, offset: i32) {
        if self.overlay_offset == offset {
            return;
        }
        self.overlay_offset = offset;
        self.base.request_redraw();
    }

    /// The vertical space the visible rows currently claim in a host's stack.
    ///
    /// An empty host claims nothing: unlike `ToastStack` it paints no resting row, so reserving
    /// space for it would push a neighbouring snackbar up for an invisible control.
    pub fn overlay_height(&self) -> u32 {
        let rows = self.visible.len() as u32;
        if rows == 0 {
            return 0;
        }
        rows.saturating_mul(TOAST_ROW_HEIGHT)
            .saturating_add(rows.saturating_sub(1).saturating_mul(TOAST_ROW_GAP))
    }

    /// Builds the host's copy of a toast with the next id and deadline.
    fn hosted(
        &mut self,
        message: String,
        level: ToastLevel,
        duration_ms: u32,
        action_label: Option<String>,
    ) -> HostedToast {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let duration_ms = duration_ms.max(100);
        HostedToast {
            id,
            message,
            level,
            duration_ms,
            deadline_ms: self.now_ms.saturating_add(u64::from(duration_ms)),
            action_label,
        }
    }

    /// Applies the overflow policy and admits or rejects `toast`.
    fn admit(&mut self, toast: HostedToast) -> Option<u64> {
        let id = toast.id;
        if self.visible.len() < self.max_visible {
            self.visible.push(toast);
            self.begin_enter();
            #[cfg(not(alloc_frugal))]
            self.submit_rows_changed();
            self.base.request_redraw();
            return Some(id);
        }
        match self.overflow_policy {
            ToastOverflowPolicy::Queue => {
                if self.queued.len() < self.max_queued {
                    self.queued.push(toast);
                    #[cfg(not(alloc_frugal))]
                    self.submit_rows_changed();
                    Some(id)
                } else {
                    self.queue_overflow.emit(self.queued.len() + 1);
                    None
                }
            }
            ToastOverflowPolicy::DropNewest => {
                self.queue_overflow.emit(self.visible.len() + self.queued.len() + 1);
                None
            }
            ToastOverflowPolicy::DropOldest => {
                if self.visible.is_empty() {
                    self.queue_overflow.emit(1);
                    return None;
                }
                let rect = self.row_rect(0).unwrap_or_else(|| self.geometry());
                let dropped = self.visible.remove(0);
                self.toast_dismissed.emit(dropped.id);
                self.visible.push(toast);
                self.exiting = Some((dropped, rect));
                self.begin_enter();
                self.begin_exit();
                #[cfg(not(alloc_frugal))]
                self.submit_rows_changed();
                self.base.request_redraw();
                Some(id)
            }
        }
    }

    /// Removes `id` from whichever list holds it.
    fn remove_id(&mut self, id: u64) -> bool {
        if let Some(position) = self.visible.iter().position(|toast| toast.id == id) {
            let rect = self.row_rect(position).unwrap_or_else(|| self.geometry());
            let toast = self.visible.remove(position);
            self.exiting = Some((toast, rect));
            return true;
        }
        if let Some(position) = self.queued.iter().position(|toast| toast.id == id) {
            self.queued.remove(position);
            return true;
        }
        false
    }

    /// Moves queued toasts into free visible slots, restarting their clock.
    fn promote(&mut self) {
        let mut promoted = false;
        while self.visible.len() < self.max_visible && !self.queued.is_empty() {
            let mut toast = self.queued.remove(0);
            toast.deadline_ms = self.now_ms.saturating_add(u64::from(toast.duration_ms));
            self.visible.push(toast);
            promoted = true;
        }
        if promoted {
            self.begin_enter();
            #[cfg(not(alloc_frugal))]
            self.submit_rows_changed();
        }
    }

    /// Announces the row count to accessibility after a row is added or removed (W14-07).
    #[cfg(not(alloc_frugal))]
    fn submit_rows_changed(&self) {
        if let Some(id) = crate::widget::runtime::registry_id_of(self.base.id()) {
            crate::widget::a11y_submit::submit_state_changed(id);
        }
    }

    /// Starts the newest row's rise-in reveal.
    fn begin_enter(&mut self) {
        self.reveal.jump_to(false);
        self.reveal.set_open(true);
    }

    /// Starts the exit reveal for a row that just left.
    fn begin_exit(&mut self) {
        if self.exiting.is_none() {
            return;
        }
        self.exit.jump_to(true);
        self.exit.set_open(false);
        if !self.exit.is_animating() {
            self.exiting = None;
        }
    }

    /// The painted rectangle of visible row `index`, including the rise-in offset.
    fn visual_row_rect(&self, index: usize) -> Option<Rect> {
        let row = self.row_rect(index)?;
        if index + 1 != self.visible.len() || !self.reveal.is_animating() {
            return Some(row);
        }
        let progress = self.reveal.value().clamp(0.0, 1.0);
        let slide = ((TOAST_ROW_HEIGHT as f32) * (1.0 - progress)).round() as i32;
        let y = if self.anchor.is_top() {
            row.y.saturating_sub(slide)
        } else {
            row.y.saturating_add(slide)
        };
        Some(Rect::new(row.x, y, row.width, row.height))
    }

    /// The rectangle of visible row `index`.
    fn row_rect(&self, index: usize) -> Option<Rect> {
        if index >= self.visible.len() {
            return None;
        }
        let rect = self.geometry();
        let count = self.visible.len();
        // `stack_index` is measured from the visual top of the stack, so the same stacking
        // direction reads the same way whether the host is anchored at the top or the bottom.
        let stack_index = match self.stacking_direction {
            ToastStackingDirection::NewestAtTop => count - 1 - index,
            ToastStackingDirection::NewestAtBottom => index,
        };
        let width = rect.width.saturating_sub(TOAST_INSET * 2).max(1);
        let x = match self.anchor {
            ToastAnchor::TopLeft | ToastAnchor::BottomLeft => rect.x + TOAST_INSET as i32,
            ToastAnchor::TopCenter | ToastAnchor::BottomCenter => {
                rect.center().x - width as i32 / 2
            }
            ToastAnchor::TopRight | ToastAnchor::BottomRight => {
                rect.right() - TOAST_INSET as i32 - width as i32
            }
        };
        let pitch = TOAST_ROW_HEIGHT + TOAST_ROW_GAP;
        let y = if self.anchor.is_top() {
            rect.y + TOAST_INSET as i32 + (stack_index as u32 * pitch) as i32
        } else {
            let below = (count - 1 - stack_index) as u32;
            rect.bottom() - TOAST_INSET as i32 - (TOAST_ROW_HEIGHT + below * pitch) as i32
        };
        // A host-stacked overlay moves away from the edge it is anchored to; at rest the offset
        // is zero and this is the same row the unstacked host painted.
        let y = if self.anchor.is_top() {
            y.saturating_add(self.overlay_offset)
        } else {
            y.saturating_sub(self.overlay_offset)
        };
        Some(Rect::new(x, y, width, TOAST_ROW_HEIGHT))
    }
}

/// The trailing rectangle an action label occupies inside `row`.
fn action_rect_for(row: Rect, label: &str, font: &Font) -> Rect {
    let available = row.width.saturating_sub(16);
    let width = estimate_text_width(label, font, 1.0).saturating_add(12).min(available).max(1);
    Rect::new(row.x + row.width as i32 - 8 - width as i32, row.y, width, row.height)
}

/// The theme colour for a severity stripe.
fn toast_level_color(level: ToastLevel) -> Color {
    match level {
        ToastLevel::Info => Color::PRIMARY,
        ToastLevel::Success => Color::SUCCESS,
        ToastLevel::Warning => Color::WARNING,
        ToastLevel::Error => Color::ERROR,
    }
}

impl EventHandler for ToastHost {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button: 1, .. } => self.handle_press_at(*pos),
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => {
                self.base.set_pressed(self.press_target_at(*pos).is_some());
                self.base.request_redraw();
            }
            #[cfg(feature = "touch")]
            Event::TouchEnd { pos, .. } => {
                self.base.set_pressed(false);
                self.handle_press_at(*pos);
                self.base.request_redraw();
            }
            #[cfg(feature = "touch")]
            event if crate::event::translator::is_touch_cancel(event) => {
                self.base.set_pressed(false);
                self.base.request_redraw();
            }
            _ => {}
        }
    }
}

impl ToastHost {
    /// Resolves the toast row under `pos` to its id and whether the action label was hit.
    fn press_target_at(&self, pos: Point) -> Option<(u64, bool)> {
        let font = effective_font(self.base.style());
        (0..self.visible.len()).find_map(|index| {
            // Accept the painted row while it is still arriving and its settled seat, so a
            // press on a freshly pushed toast does not miss while the reveal is in flight.
            let painted = self.visual_row_rect(index)?;
            let row = if painted.contains(pos) {
                painted
            } else {
                let seat = self.row_rect(index)?;
                if seat.contains(pos) {
                    seat
                } else {
                    return None;
                }
            };
            let toast = &self.visible[index];
            let on_action = toast
                .action_label
                .as_deref()
                .is_some_and(|label| action_rect_for(row, label, font).contains(pos));
            Some((toast.id, on_action))
        })
    }

    /// Handles a primary press at `pos` from either a mouse or a touch release (W14-02).
    fn handle_press_at(&mut self, pos: Point) {
        match self.press_target_at(pos) {
            Some((id, true)) => {
                self.toast_activated.emit(id);
                self.dismiss(id);
            }
            Some((id, false)) => {
                self.dismiss(id);
            }
            None => {}
        }
    }
}

/// Paints one toast row, including its severity stripe and optional action button (W14-06).
fn paint_toast_row(
    context: &mut RenderContext,
    surface: Color,
    ink: Color,
    font: &Font,
    row: Rect,
    toast: &HostedToast,
    alpha: u8,
) {
    context.fill_rect(row, surface.blend(&ink, 0.10).with_alpha(alpha));
    context.draw_rect(row, surface.blend(&ink, 0.30).with_alpha(alpha));
    let stripe = Rect::new(row.x, row.y, 4.min(row.width), row.height);
    context.fill_rect(stripe, toast_level_color(toast.level()).with_alpha(alpha));
    let action = toast.action_label.as_deref().map(|label| action_rect_for(row, label, font));
    let text_left = stripe.x + stripe.width as i32 + 8;
    let text_right = action.map(|rect| rect.x - 4).unwrap_or_else(|| row.x + row.width as i32 - 8);
    let text = Rect::new(text_left, row.y, (text_right - text_left).max(0) as u32, row.height);
    context.draw_text_fitted_ellipsis(
        text,
        &toast.message,
        font,
        ink.with_alpha(alpha),
        crate::core::HorizontalAlignment::Left,
    );
    if let (Some(label), Some(action)) = (toast.action_label.as_deref(), action) {
        // The action label carries a button surface and border so the painted target matches
        // the padded hit rectangle the press path tests (W14-06).
        context.fill_rect(action, surface.blend(&ink, 0.10).with_alpha(alpha));
        context.draw_rect(action, surface.blend(&ink, 0.30).with_alpha(alpha));
        context.draw_text_line_ellipsis(
            action,
            label,
            font,
            ink.with_alpha(alpha),
            crate::core::HorizontalAlignment::Right,
        );
    }
}

impl Draw for ToastHost {
    fn draw(&mut self, context: &mut RenderContext) {
        let style = self.style();
        let (surface, ink) = surface_ink(style);
        let font = effective_font(style);
        let has_exit = self.exiting.is_some() && !self.exit.is_closed();
        if self.visible.is_empty() && !has_exit {
            // The empty queue still paints its resting slot, so it is visible and theme-aware.
            let rect = self.geometry();
            context.fill_rect(rect, surface.with_alpha(32));
            context.draw_rect(rect, surface.blend(&ink, 0.18));
            // The resting slot is the control's whole visible surface, so it answers the pointer
            // through the shared hover layer like the queue below (W5-04).
            self.base.paint_hover_wash(context, rect);
            return;
        }
        if self.visible.is_empty() {
            let rect = self.geometry();
            context.fill_rect(rect, surface.with_alpha(32));
            context.draw_rect(rect, surface.blend(&ink, 0.18));
        }
        let count = self.visible.len();
        let entering = self.reveal.is_animating();
        let reveal = self.reveal.value().clamp(0.0, 1.0);
        for index in 0..count {
            let Some(row) = self.visual_row_rect(index) else {
                continue;
            };
            let toast = &self.visible[index];
            let alpha =
                if index + 1 == count && entering { (reveal * 255.0).round() as u8 } else { 255 };
            paint_toast_row(context, surface, ink, font, row, toast, alpha);
        }
        if let Some((toast, seat)) = self.exiting.as_ref() {
            let progress = self.exit.value().clamp(0.0, 1.0);
            if progress > 0.0 {
                let slide = ((TOAST_ROW_HEIGHT as f32) * (1.0 - progress)).round() as i32;
                let y = if self.anchor.is_top() {
                    seat.y.saturating_sub(slide)
                } else {
                    seat.y.saturating_add(slide)
                };
                let row = Rect::new(seat.x, y, seat.width, seat.height);
                let alpha = (progress * 255.0).round() as u8;
                paint_toast_row(context, surface, ink, font, row, toast, alpha);
            }
        }
        // The host paints no interaction state of its own, so the shared hover layer is what
        // answers the pointer (W5-04).
        self.base.paint_hover_wash(context, self.geometry());
    }
}

impl Widget for ToastHost {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn set_state_theme_hook(&mut self) {
        crate::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn size_hint(&self) -> Size {
        Size::new(320, 200)
    }
    fn tick(&mut self, delta_ms: u32) -> bool {
        let mut moving = self.reveal.tick(delta_ms);
        moving |= self.exit.tick(delta_ms);
        let mut settled = false;
        if !self.exit.is_animating() && self.exiting.is_some() {
            self.exiting = None;
            settled = true;
        }
        if moving || settled {
            self.base.request_redraw();
        }
        moving
    }
    fn is_animating(&self) -> bool {
        self.reveal.is_animating() || self.exit.is_animating()
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    fn event_signal_dyn(&self, name: &str) -> Option<EventSignalRef> {
        match name {
            "toast_expired" => {
                Some(EventSignalRef::mapped("toast_expired", &self.toast_expired, |value| {
                    CapabilityValue::UInt(*value)
                }))
            }
            "toast_dismissed" => {
                Some(EventSignalRef::mapped("toast_dismissed", &self.toast_dismissed, |value| {
                    CapabilityValue::UInt(*value)
                }))
            }
            "queue_overflow" => {
                Some(EventSignalRef::mapped("queue_overflow", &self.queue_overflow, |value| {
                    CapabilityValue::UInt(*value as u64)
                }))
            }
            "toast_activated" => {
                Some(EventSignalRef::mapped("toast_activated", &self.toast_activated, |value| {
                    CapabilityValue::UInt(*value)
                }))
            }
            _ => None,
        }
    }
}

impl WidgetProperties for ToastHost {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "max_visible" => Ok(CapabilityValue::UInt(self.max_visible as u64)),
            "overlay_offset" => Ok(CapabilityValue::Int(i64::from(self.overlay_offset))),
            "max_queued" => Ok(CapabilityValue::UInt(self.max_queued as u64)),
            "default_duration_ms" => Ok(CapabilityValue::UInt(u64::from(self.default_duration_ms))),
            "anchor" => Ok(CapabilityValue::String(self.anchor.as_str().to_string())),
            "stacking_direction" => {
                Ok(CapabilityValue::String(self.stacking_direction.as_str().to_string()))
            }
            "overflow_policy" => {
                Ok(CapabilityValue::String(self.overflow_policy.as_str().to_string()))
            }
            _ => base_property_get(self, name),
        }
    }
    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "max_visible" => {
                self.set_max_visible(expect_usize(value)?);
                Ok(())
            }
            "max_queued" => {
                self.set_max_queued(expect_usize(value)?);
                Ok(())
            }
            "overlay_offset" => {
                let offset =
                    match value {
                        CapabilityValue::Int(offset) => i32::try_from(offset)
                            .map_err(|_| CapabilityAccessError::TypeMismatch)?,
                        CapabilityValue::UInt(offset) => i32::try_from(offset)
                            .map_err(|_| CapabilityAccessError::TypeMismatch)?,
                        _ => return Err(CapabilityAccessError::TypeMismatch),
                    };
                self.set_overlay_offset(offset);
                Ok(())
            }
            "default_duration_ms" => {
                self.set_default_duration_ms(expect_u32(value)?);
                Ok(())
            }
            "anchor" => {
                self.set_anchor(expect_token(value, ToastAnchor::from_name)?);
                Ok(())
            }
            "stacking_direction" => {
                self.set_stacking_direction(expect_token(
                    value,
                    ToastStackingDirection::from_name,
                )?);
                Ok(())
            }
            "overflow_policy" => {
                self.set_overflow_policy(expect_token(value, ToastOverflowPolicy::from_name)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }
    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "max_visible",
            "max_queued",
            "overlay_offset",
            "default_duration_ms",
            "anchor",
            "stacking_direction",
            "overflow_policy",
            BASE_PROPERTY_NAMES
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::special_widgets::snackbar::{OverlayKind, OverlayStack};

    #[test]
    fn a_host_stack_offset_moves_the_rows_without_changing_the_anchor() {
        let mut host = ToastHost::new(Rect::new(0, 0, 320, 200));
        host.push_item(ToastItem::new("a", "first", ToastLevel::Info, 3_000));
        let unstacked = host.row_rect(0).expect("one visible row");
        assert_eq!(host.overlay_height(), TOAST_ROW_HEIGHT);

        host.set_overlay_offset(24);
        assert_eq!(host.overlay_offset(), 24);
        let shifted = host.row_rect(0).expect("one visible row");
        assert_eq!(shifted.y, unstacked.y - 24, "a bottom anchor rises by the offset");

        host.set_anchor(ToastAnchor::TopLeft);
        host.set_overlay_offset(0);
        let top_unstacked = host.row_rect(0).expect("one visible row");
        host.set_overlay_offset(24);
        assert_eq!(
            host.row_rect(0).expect("one visible row").y,
            top_unstacked.y + 24,
            "a top anchor descends by the offset"
        );
    }

    /// The shared stack seats a toast host clear of a snackbar (SP-124).
    #[test]
    fn the_overlay_stack_seats_a_toast_host_clear_of_a_snackbar() {
        let mut host = ToastHost::new(Rect::new(0, 0, 320, 200));
        host.push_item(ToastItem::new("a", "first", ToastLevel::Info, 3_000));

        let mut stack = OverlayStack::new();
        stack.reserve(OverlayKind::Snackbar, 48);
        stack.reserve(OverlayKind::ToastHost, host.overlay_height());
        assert_eq!(stack.offset(OverlayKind::Snackbar), 0);
        assert_eq!(stack.offset(OverlayKind::ToastHost), 54, "height plus the gap");

        let unstacked = host.row_rect(0).expect("one visible row");
        host.set_overlay_offset(stack.offset(OverlayKind::ToastHost));
        assert_eq!(host.row_rect(0).expect("one visible row").y, unstacked.y - 54);
    }

    #[test]
    fn a_toast_leaves_the_visible_queue_on_its_deadline() {
        let mut host = ToastHost::new(Rect::new(0, 0, 320, 200));
        let mut toast = Toast::new(Rect::new(0, 0, 200, 48), "Saved");
        toast.set_ttl_ms(1_000);
        let id = host.push_at(toast, 10).expect("the queue admits a toast");
        assert_eq!(host.visible_toasts().len(), 1);
        // The deadline is one second after admission, so half a second changes nothing.
        assert_eq!(host.expire_toasts(500), 0);
        assert_eq!(host.expire_toasts(1_010), 1);
        assert!(host.visible_toasts().is_empty());
        // An expired toast cannot be dismissed a second time.
        assert!(!host.dismiss(id));
    }

    #[test]
    fn an_action_label_is_kept_painted_and_activated() {
        use std::sync::{Arc, Mutex};

        let mut host = ToastHost::new(Rect::new(0, 0, 320, 200));
        let mut toast = Toast::new(Rect::new(0, 0, 200, 48), "Saved");
        toast.set_action_label(Some("Undo"));
        let id = host.push_at(toast, 0).expect("the queue admits a toast");
        assert_eq!(host.visible_toasts()[0].action_label(), Some("Undo"));
        assert!(host.event_signal_dyn("toast_activated").is_some());

        let fired = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&fired);
        host.toast_activated.connect(move |id| sink.lock().unwrap().push(*id));
        host.reveal.jump_to(true);
        let row = host.row_rect(0).expect("one visible row");
        let font = effective_font(host.base.style());
        let action = action_rect_for(row, "Undo", font);
        let pos = crate::core::Point::new(
            action.x + action.width as i32 / 2,
            action.y + action.height as i32 / 2,
        );
        host.handle_event(&Event::MousePress { pos, button: 1, modifiers: 0 });
        assert_eq!(*fired.lock().unwrap(), vec![id]);
        assert!(host.visible_toasts().is_empty(), "the action row is removed");
    }

    #[test]
    fn max_queued_is_clamped_and_shrinks_the_existing_queue() {
        use std::sync::{Arc, Mutex};

        let mut host = ToastHost::new(Rect::new(0, 0, 320, 200));
        host.set_max_visible(1);
        host.set_overflow_policy(ToastOverflowPolicy::Queue);
        for name in ["a", "b", "c", "d"] {
            host.push_item(ToastItem::new(name, name, ToastLevel::Info, 3_000));
        }
        assert_eq!(host.queued_toasts().len(), 3);

        let dismissed = Arc::new(Mutex::new(Vec::new()));
        let dismissed_sink = Arc::clone(&dismissed);
        host.toast_dismissed.connect(move |id| dismissed_sink.lock().unwrap().push(*id));
        let overflow = Arc::new(Mutex::new(Vec::new()));
        let overflow_sink = Arc::clone(&overflow);
        host.queue_overflow.connect(move |count| overflow_sink.lock().unwrap().push(*count));

        host.set_max_queued(0);
        assert_eq!(host.max_queued(), 1, "zero is clamped to one waiting slot");
        assert_eq!(host.queued_toasts().len(), 1);
        assert_eq!(dismissed.lock().unwrap().len(), 2);
        assert!(!overflow.lock().unwrap().is_empty());

        host.set_max_queued(1_000);
        assert_eq!(host.max_queued(), 64, "the queue cap is bounded at 64");
    }

    #[test]
    fn toasts_animate_in_and_out() {
        let mut host = ToastHost::new(Rect::new(0, 0, 320, 200));
        let id =
            host.push_item(ToastItem::new("a", "first", ToastLevel::Info, 3_000)).expect("visible");
        assert!(host.is_animating(), "a pushed toast arrives through its reveal");
        for _ in 0..1_000 {
            if !host.is_animating() {
                break;
            }
            host.tick(16);
        }
        assert!(!host.is_animating(), "the arrival reveal settles");

        assert!(host.dismiss(id));
        assert!(host.is_animating(), "removal starts the exit reveal");
        for _ in 0..1_000 {
            if !host.is_animating() {
                break;
            }
            host.tick(16);
        }
        assert!(!host.is_animating(), "the exit reveal settles");
    }

    #[test]
    fn the_exit_reveal_consumes_the_exiting_row_and_clears_its_seat() {
        let _guard = crate::style::theme_test_guard();
        let mut host = ToastHost::new(Rect::new(0, 0, 320, 200));
        let id =
            host.push_item(ToastItem::new("a", "first", ToastLevel::Info, 3_000)).expect("visible");
        host.reveal.jump_to(true);
        let settled = crate::widget::svg::render_to_svg(&mut host);
        assert!(host.exiting.is_none(), "a visible row has no exit seat");

        assert!(host.dismiss(id));
        assert!(host.exiting.is_some(), "the removed row takes the exit seat");
        assert!(host.is_animating(), "the exit reveal owes frames");
        host.tick(16);
        let leaving = crate::widget::svg::render_to_svg(&mut host);
        assert_ne!(leaving, settled, "the exiting row is painted while it leaves");
        host.tick(16);
        let later = crate::widget::svg::render_to_svg(&mut host);
        assert_ne!(later, leaving, "each frame consumes the exit reveal value");

        for _ in 0..1_000 {
            if !host.is_animating() {
                break;
            }
            host.tick(16);
        }
        assert!(host.exiting.is_none(), "the exit seat clears when the reveal settles");
    }

    #[test]
    fn an_action_label_paints_a_button_surface() {
        let _guard = crate::style::theme_test_guard();
        let mut plain = ToastHost::new(Rect::new(0, 0, 320, 200));
        plain.push_item(ToastItem::new("a", "Saved", ToastLevel::Info, 3_000));
        plain.reveal.jump_to(true);
        let plain_svg = crate::widget::svg::render_to_svg(&mut plain);

        let mut actionable = ToastHost::new(Rect::new(0, 0, 320, 200));
        let mut item = ToastItem::new("a", "Saved", ToastLevel::Info, 3_000);
        item.action_label = Some(String::from("Undo"));
        actionable.push_item(item);
        actionable.reveal.jump_to(true);
        let action_svg = crate::widget::svg::render_to_svg(&mut actionable);
        assert!(
            action_svg.matches("<rect").count() > plain_svg.matches("<rect").count(),
            "the action label adds a button fill and border to the row"
        );
    }

    #[cfg(feature = "touch")]
    #[test]
    fn touch_release_activates_a_toast_action_and_cancel_clears_the_press() {
        use std::sync::{Arc, Mutex};

        let mut host = ToastHost::new(Rect::new(0, 0, 320, 200));
        let mut toast = Toast::new(Rect::new(0, 0, 200, 48), "Saved");
        toast.set_action_label(Some("Undo"));
        let id = host.push_at(toast, 0).expect("the queue admits a toast");
        host.reveal.jump_to(true);
        let row = host.row_rect(0).expect("one visible row");
        let font = effective_font(host.base.style());
        let action = action_rect_for(row, "Undo", font);
        let pos =
            Point::new(action.x + action.width as i32 / 2, action.y + action.height as i32 / 2);

        host.handle_event(&Event::TouchBegin { pos, touch_id: 0 });
        assert!(host.base.is_pressed(), "touch begin marks the row held");
        host.handle_event(&crate::event::translator::touch_cancel(pos, 0));
        assert!(!host.base.is_pressed(), "touch cancel clears the press");
        assert_eq!(host.visible_toasts().len(), 1, "cancel does not activate the action");

        let fired = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&fired);
        host.toast_activated.connect(move |id| sink.lock().unwrap().push(*id));
        host.handle_event(&Event::TouchBegin { pos, touch_id: 0 });
        host.handle_event(&Event::TouchEnd { pos, touch_id: 0 });
        assert_eq!(*fired.lock().unwrap(), vec![id], "touch release activates the action");
        assert!(host.visible_toasts().is_empty(), "the action row is removed");
    }

    #[cfg(not(alloc_frugal))]
    struct A11yRecorder {
        states: std::sync::Mutex<Vec<crate::core::ObjectId>>,
    }

    #[cfg(not(alloc_frugal))]
    impl A11yRecorder {
        fn new() -> Self {
            Self { states: std::sync::Mutex::new(Vec::new()) }
        }
        fn state_count(&self) -> usize {
            self.states.lock().expect("not poisoned").len()
        }
    }

    #[cfg(not(alloc_frugal))]
    impl crate::platform::accessibility::AccessibilityBridge for A11yRecorder {
        fn set_accessibility_name(&self, _id: crate::core::ObjectId, _name: &str) {}
        fn accessibility_name(&self, _id: crate::core::ObjectId) -> Option<String> {
            None
        }
        fn notify_name_changed(&self, _id: crate::core::ObjectId) {}
        fn notify_value_changed(&self, _id: crate::core::ObjectId) {}
        fn notify_state_changed(&self, id: crate::core::ObjectId) {
            self.states.lock().expect("not poisoned").push(id);
        }
        fn notify_focus_changed(&self, _id: crate::core::ObjectId) {}
    }

    #[cfg(not(alloc_frugal))]
    struct A11yGuard;

    #[cfg(not(alloc_frugal))]
    impl Drop for A11yGuard {
        fn drop(&mut self) {
            let _ = crate::widget::a11y_submit::uninstall_bridge();
        }
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn row_additions_and_removals_submit_an_accessibility_state_update() {
        let recorder: &'static A11yRecorder = Box::leak(Box::new(A11yRecorder::new()));
        crate::widget::a11y_submit::install_bridge(recorder);
        let _guard = A11yGuard;
        let id =
            crate::widget::runtime::register(Box::new(ToastHost::new(Rect::new(0, 0, 320, 200))))
                .expect("mount the toast host");
        let after_mount = recorder.state_count();

        let toast_id = crate::widget::runtime::with_widget_mut(id, |widget| {
            crate::widget::capability::coercion::widget_as_mut::<ToastHost>(widget).and_then(
                |host| host.push_item(ToastItem::new("a", "Saved", ToastLevel::Info, 3_000)),
            )
        })
        .flatten()
        .expect("the host admits the toast");
        assert!(
            recorder.state_count() > after_mount,
            "adding a row announces its accessibility state"
        );

        let before_remove = recorder.state_count();
        crate::widget::runtime::with_widget_mut(id, |widget| {
            if let Some(host) =
                crate::widget::capability::coercion::widget_as_mut::<ToastHost>(widget)
            {
                host.dismiss(toast_id);
            }
        });
        assert!(
            recorder.state_count() > before_remove,
            "removing a row announces its accessibility state"
        );
        crate::widget::runtime::unregister(id);
    }
}
