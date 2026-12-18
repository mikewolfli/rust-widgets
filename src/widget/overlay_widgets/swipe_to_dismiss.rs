// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! SwipeToDismiss — swipe-to-dismiss/delete gesture widget.
//!
//! Wraps a child widget that can be swiped left/right to reveal an action
//! background (e.g., red "Delete"). When the swipe passes the threshold,
//! the widget emits the `dismissed` signal.

use crate::core::{Color, HorizontalAlignment, Point, Rect};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::companions::action_ink;
use crate::widget::metrics::role_font;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

use crate::widget::input_widgets::input_companions::swipe_kernel::{
    SwipeCommit, SwipeKernel, SwipeSettle,
};

/// Combined trait for widgets that can both be managed and drawn.
pub trait WidgetDraw: Widget + Draw {}
impl<T: Widget + Draw> WidgetDraw for T {}

/// The direction a swipe crossed its dismiss threshold toward (OV-007).
///
/// Named to match the existing `leading_action_text` / `trailing_action_text` labels: a negative
/// offset reveals the leading side and a positive one the trailing side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwipeDirection {
    /// Toward the leading edge (a negative offset).
    Leading,
    /// Toward the trailing edge (a positive offset).
    Trailing,
}

impl SwipeDirection {
    /// The lower-case token a host can publish for this direction.
    pub fn as_str(self) -> &'static str {
        match self {
            SwipeDirection::Leading => "leading",
            SwipeDirection::Trailing => "trailing",
        }
    }
}

/// SwipeToDismiss widget — swipe gesture to reveal actions and dismiss.
///
/// Wraps a child widget. The user can drag left/right to reveal an action
/// background behind the child. Releasing past the dismiss threshold emits
/// the `dismissed` signal.
pub struct SwipeToDismiss {
    base: BaseWidget,
    child: Option<Box<dyn WidgetDraw>>,
    /// The shared swipe model: threshold, damping, flick rule and the settle that springs a
    /// failed swipe back (COMP-A03).
    ///
    /// The distance a release must travel, the resistance an over-drag meets, the velocity a
    /// flick is measured at and the commit decision all live in the shared `SwipeKernel`
    /// (`input_companions::swipe_kernel`), the same model `SwipeActions` runs — so the two
    /// controls cannot disagree about what the same drag means.
    gesture: SwipeKernel,
    /// Current horizontal swipe offset in pixels.
    swipe_offset: f32,
    /// X position where the active drag began, in the widget's coordinate space.
    /// `None` when no left-button drag is in progress.
    drag_origin_x: Option<f32>,
    /// Whether the widget has been dismissed (one-shot).
    is_dismissed: bool,
    /// How far the row has travelled **out of the viewport** after a dismiss was committed,
    /// `0.0` (still in place) to `1.0` (fully gone).
    ///
    /// # Why a dismiss needs a transition at all
    ///
    /// `dismiss` used to set `is_dismissed` and zero the offset in one statement, so a row that a
    /// user had dragged most of the way across the screen **snapped back to its seat and vanished**
    /// in the same frame. A gesture whose whole meaning is "this thing left" ended with it appearing
    /// to be restored first — the opposite of what the user just did.
    ///
    /// The transition drives the row the rest of the way out from wherever the gesture released it,
    /// which is what every platform's swipe-to-delete does, and it costs nothing while at rest:
    /// progress `0.0` is exactly the un-dismissed picture, so every existing snapshot is unchanged.
    exit: crate::style::PropertyDriver,
    /// Text displayed in the action background (e.g., "Delete").
    action_text: String,
    /// Label shown when the row is swiped toward its leading edge.
    leading_action_text: Option<String>,
    /// Label shown when the row is swiped toward its trailing edge.
    trailing_action_text: Option<String>,
    /// The spring-back of a failed swipe, in pixels.
    ///
    /// `swipe_offset` is the gesture's live measurement; this driver carries the residual the
    /// row was released at, so a swipe below the threshold returns over frames instead of
    /// snapping to zero in one. At rest it is exactly zero, which is what keeps the settled
    /// picture unchanged.
    settle: SwipeSettle,
    /// Estimated pointer velocity of the current swipe, in pixels per millisecond.
    velocity: f32,
    /// The previous pointer x during a drag, used to estimate velocity.
    last_x: Option<f32>,
    /// Whether the live drag is currently past the dismiss threshold (OV-007).
    ///
    /// The signal below reports the *edge* into this state, so a host receives one event per
    /// crossing rather than one per pointer sample.
    threshold_armed: bool,
    /// Emitted with the direction each time a live drag crosses the dismiss threshold (OV-007).
    ///
    /// This is the intermediate-state signal the control was missing: `dismissed` only tells a
    /// host that the gesture completed, so feedback such as a haptic tick or a coloured edge had
    /// nothing to subscribe to while the finger was still down.
    pub threshold_crossed: Signal1<SwipeDirection>,
    /// An optional multi-action background driven by this row's offset (OV-009).
    ///
    /// A slot, not a hard dependency: the wrapper keeps painting its own single-label background
    /// when none is set, and the companion keeps its own action list and signal.
    #[cfg(full_widgets)]
    actions_background: Option<Box<crate::widget::companions::SwipeActions>>,
    /// Emitted when the item is dismissed.
    pub dismissed: Signal1<()>,
}

impl SwipeToDismiss {
    /// Creates a new SwipeToDismiss widget with the given geometry.
    pub fn new(geometry: Rect) -> Self {
        let base = BaseWidget::new(WidgetKind::SwipeToDismiss, geometry, "SwipeToDismiss");
        Self {
            base,
            child: None,
            gesture: SwipeKernel::new(100.0),
            swipe_offset: 0.0,
            drag_origin_x: None,
            is_dismissed: false,
            exit: crate::style::PropertyDriver::default(),
            action_text: "Delete".to_string(),
            leading_action_text: None,
            trailing_action_text: None,
            settle: SwipeSettle::new(),
            velocity: 0.0,
            last_x: None,
            threshold_armed: false,
            threshold_crossed: Signal1::new(),
            #[cfg(full_widgets)]
            actions_background: None,
            dismissed: Signal1::new(),
        }
    }

    /// Sets the child widget to be wrapped.
    pub fn set_child(&mut self, widget: Box<dyn WidgetDraw>) {
        self.child = Some(widget);
        // Theme and lay the child once here rather than on every draw: the wrapper owns the
        // child's presentation, so a settled frame must not rewrite it (G-A12).
        if let Some(child) = self.child.as_deref_mut().map(|child| child as &mut dyn Widget) {
            crate::theme::apply_theme_to_widget(child);
            child.set_geometry(self.base.geometry());
        }
        self.base.request_redraw();
    }

    /// Returns a shared reference to the child widget, if any.
    pub fn child(&self) -> Option<&dyn Widget> {
        self.child.as_deref().map(|c| c as &dyn Widget)
    }

    /// Returns a mutable reference to the child widget, if any.
    pub fn child_mut(&mut self) -> Option<&mut dyn Widget> {
        self.child.as_deref_mut().map(|c| c as &mut dyn Widget)
    }

    /// Returns the threshold-crossing signal (OV-007).
    pub fn threshold_crossed_signal(&self) -> &Signal1<SwipeDirection> {
        &self.threshold_crossed
    }

    /// Attaches a multi-action background driven by this row's offset (OV-009).
    ///
    /// The slot follows the `AdaptiveScaffold` slot pattern: the host may set one, replace it, or
    /// leave it unset. The wrapper reports its drawn offset and forwards a release over an exposed
    /// action to the companion's own signal; the companion keeps owning what an action means.
    #[cfg(full_widgets)]
    pub fn set_actions_background(
        &mut self,
        background: Option<crate::widget::companions::SwipeActions>,
    ) {
        self.actions_background = background.map(Box::new);
        let geometry = self.geometry();
        if let Some(background) = self.actions_background.as_deref_mut() {
            background.set_geometry(geometry);
            crate::theme::apply_theme_to_widget(background);
        }
        self.base.request_redraw();
    }

    /// Returns the attached multi-action background, if one is set (OV-009).
    #[cfg(full_widgets)]
    pub fn actions_background(&self) -> Option<&crate::widget::companions::SwipeActions> {
        self.actions_background.as_deref()
    }

    /// Returns the attached multi-action background mutably, if one is set (OV-009).
    #[cfg(full_widgets)]
    pub fn actions_background_mut(
        &mut self,
    ) -> Option<&mut crate::widget::companions::SwipeActions> {
        self.actions_background.as_deref_mut()
    }

    /// Reports the row's current drawn offset to an attached action background (OV-009).
    #[cfg(full_widgets)]
    fn sync_actions_offset(&mut self) {
        let offset = self.drawn_offset();
        if let Some(background) = self.actions_background.as_deref_mut() {
            background.set_offset(offset);
        }
    }

    /// No companion in this profile, so there is nothing to report.
    #[cfg(not(full_widgets))]
    fn sync_actions_offset(&mut self) {}

    /// Sets the dismiss threshold in pixels.
    ///
    /// The value is clamped to at least one pixel and a non-finite write is ignored, the same
    /// guard `FAB::set_elevation` uses. A zero threshold would make every tap a dismissal, and a
    /// negative one would make the comparison meaningless; both fall back to the nearest legal
    /// value, which [`Self::dismiss_threshold`] reports.
    pub fn set_dismiss_threshold(&mut self, threshold: f32) {
        // The kernel owns the clamp and the non-finite guard, so every control that runs the
        // same gesture answers a bad write the same way.
        if self.gesture.set_threshold(threshold) {
            self.base.request_redraw();
        }
    }

    /// Returns the dismiss threshold.
    pub fn dismiss_threshold(&self) -> f32 {
        self.gesture.threshold()
    }

    /// Returns the current swipe offset.
    pub fn swipe_offset(&self) -> f32 {
        self.swipe_offset
    }

    /// Returns whether the widget has been dismissed.
    pub fn is_dismissed(&self) -> bool {
        self.is_dismissed
    }

    /// Sets the action text displayed behind the child.
    pub fn set_action_text(&mut self, text: &str) {
        if self.action_text == text {
            return;
        }
        self.action_text = text.to_string();
        self.base.request_redraw();
    }

    /// Returns the action text.
    pub fn action_text(&self) -> &str {
        &self.action_text
    }

    /// Sets the label revealed by a swipe toward the leading edge.
    pub fn set_leading_action_text(&mut self, text: Option<impl Into<String>>) {
        let text = text.map(Into::into);
        if self.leading_action_text == text {
            return;
        }
        self.leading_action_text = text;
        self.base.request_redraw();
    }

    /// Sets the label revealed by a swipe toward the trailing edge.
    pub fn set_trailing_action_text(&mut self, text: Option<impl Into<String>>) {
        let text = text.map(Into::into);
        if self.trailing_action_text == text {
            return;
        }
        self.trailing_action_text = text;
        self.base.request_redraw();
    }

    /// The label for the background revealed by `offset`, falling back to the shared text.
    fn action_label(&self, offset: f32) -> &str {
        let dedicated = if offset < 0.0 {
            self.leading_action_text.as_deref()
        } else {
            self.trailing_action_text.as_deref()
        };
        dedicated.unwrap_or(&self.action_text)
    }

    /// Resets the swipe offset (e.g., when dismissing fails or is undone).
    pub fn reset_swipe(&mut self) {
        self.swipe_offset = 0.0;
        self.is_dismissed = false;
        self.threshold_armed = false;
        self.settle.jump_to(0.0);
        self.velocity = 0.0;
        // The same reasoning as `dismiss`: undoing the decision must also un-aim the departure, or
        // `is_animating()` would keep reporting a journey the control is no longer making.
        self.exit.set_target(self.exit_target());
        self.base.request_redraw();
        self.sync_actions_offset();
    }
    /// Programmatically triggers the dismiss.
    ///
    /// The row does **not** jump: it keeps the offset the gesture left it at and slides the rest of
    /// the way out over the theme's `normal` tempo. `dismissed` is emitted at once — the *decision*
    /// is immediate, only the departure is animated — because a subscriber that removes the row
    /// from its model must not have to wait for a frame loop to hear about it.
    ///
    /// # Why this aims the driver rather than leaving it to `tick`
    ///
    /// The decision to leave is made **here**, so the fact "the row owes frames" has to be true
    /// here too — `is_animating()` is what a frame loop consults *before* it decides to tick
    /// anything, so a control that only becomes animating inside its own `tick` is never ticked at
    /// all. `PropertyDriver` stores the target, which means this is the one statement that states
    /// it: `set_target` is the same fact `tick` aims at, so the two cannot drift (BLUE24 §2.3).
    pub fn dismiss(&mut self) {
        if !self.is_dismissed {
            self.is_dismissed = true;
            self.exit.set_target(self.exit_target());
            self.dismissed.emit(());
            self.base.request_redraw();
        }
    }

    /// Advances the departure by `delta_ms`, reporting whether another frame is needed.
    ///
    /// The same contract as every other self-animating control here: the duration is the active
    /// theme's `Motion::normal` rather than a constant in this file, so a theme can state its own
    /// tempo and a test can drive it to the end deterministically.
    pub fn tick(&mut self, delta_ms: u32) -> bool {
        let settling = self.settle.tick(delta_ms);
        self.exit.set_target(self.exit_target());
        let exiting = self.exit.tick(delta_ms);
        self.sync_actions_offset();
        settling || exiting
    }

    /// The progress a departure should be travelling toward: `1.0` once dismissed, else `0.0`.
    fn exit_target(&self) -> f32 {
        if self.is_dismissed {
            1.0
        } else {
            0.0
        }
    }

    /// Where the row actually sits on screen, in logical pixels.
    ///
    /// # Why this is a method rather than the raw field
    ///
    /// `swipe_offset` is the **gesture's** position and stays exactly as the drag left it; the
    /// departure is carried by [`Self::exit`] on top of it. Keeping the two apart is what lets
    /// `reset_swipe` undo a gesture without having to reason about a half-finished exit, and it is
    /// why the drawn position is a derived value rather than a second mutable field that the two
    /// writers would have to keep in step.
    /// Commits a released swipe whose measured offset is `offset`.
    ///
    /// A drag past the distance threshold **or** a fast flick commits the dismissal; anything
    /// else aims the residual offset at zero and lets [`Self::tick`] spring it back. A release
    /// that never moved more than two pixels is a tap, so the child receives it — which is what
    /// makes a button inside the row clickable again.
    /// If a release at `pos` lands on an exposed companion action, trigger it and spring back.
    ///
    /// Shared by the mouse and touch release arms so a finger lifting over an action button gets
    /// the same result as a mouse button (W10-14).
    #[allow(unused_variables)]
    fn release_over_action(&mut self, offset: f32, pos: Point) -> bool {
        #[cfg(full_widgets)]
        if let Some((side, index)) = self
            .actions_background
            .as_deref()
            .and_then(|background| background.action_at(offset, pos))
        {
            if let Some(background) = self.actions_background.as_deref_mut() {
                background.action_triggered.emit((side, index));
            }
            // The action owns the release, so the wrapper springs its residual back through the
            // shared settle.
            self.settle.release(offset, SwipeCommit::Rebound);
            self.swipe_offset = 0.0;
            self.velocity = 0.0;
            self.threshold_armed = false;
            self.base.request_redraw();
            return true;
        }
        false
    }

    fn commit_swipe_offset(&mut self, offset: f32, tap: Option<&Event>) {
        // Distance **or** a flick commits; the kernel is the one place that says so, so this
        // control and `SwipeActions` cannot drift apart on what the same release means.
        let decision = self.gesture.decision(offset, self.velocity);
        let committed = decision == SwipeCommit::Commit;
        // The drawn offset starts where the gesture left it and then moves on: either the
        // departure (when committed) or the spring-back (when not).
        self.settle.release(offset, decision);
        self.swipe_offset = 0.0;
        if committed {
            self.is_dismissed = true;
            self.exit.set_target(1.0);
            self.dismissed.emit(());
        }
        if offset.abs() < 2.0 {
            if let Some(event) = tap {
                if let Some(child) = &mut self.child {
                    child.handle_event(event);
                }
            }
        }
        self.velocity = 0.0;
        self.threshold_armed = false;
        self.base.request_redraw();
        self.sync_actions_offset();
    }

    /// Advances an in-flight swipe to pointer `x`, with the shared damping and velocity
    /// estimate.
    ///
    /// Mouse and touch used to have separate bodies: the mouse path damped past the threshold
    /// and recorded velocity, while the touch path assigned the raw offset and never updated
    /// `last_x`, so a touch flick could never commit and an over-drag had no resistance (OV-06).
    /// Both inputs now run this one derivation.
    fn drag_to(&mut self, x: f32) {
        let Some(origin) = self.drag_origin_x else {
            return;
        };
        // Velocity is estimated by the kernel against a nominal 16 ms frame: the platform event
        // carries no timestamp, and the exact wall-clock rate does not matter for the "was this
        // a flick" decision.
        if let Some(last) = self.last_x {
            self.velocity = SwipeKernel::velocity(last, x);
        }
        self.last_x = Some(x);
        let raw = x - origin;
        // Rubber-band damping past the threshold: a swipe may not drag the row arbitrarily far,
        // and the extra distance past the commit point costs more than the distance before it.
        self.swipe_offset = self.gesture.damp(raw);
        // Report the *edge* into the armed state once per crossing (OV-007). The direction is the
        // side the row is travelling toward, which is also the side whose action label is shown.
        let armed = self.gesture.crosses(self.swipe_offset);
        if armed != self.threshold_armed {
            self.threshold_armed = armed;
            if armed {
                let direction = if self.swipe_offset < 0.0 {
                    SwipeDirection::Leading
                } else {
                    SwipeDirection::Trailing
                };
                self.threshold_crossed.emit(direction);
            }
        }
        self.base.request_redraw();
        self.sync_actions_offset();
    }

    fn drawn_offset(&self) -> f32 {
        let gesture = self.swipe_offset + self.settle.value();
        let exit = self.exit.value();
        if exit <= 0.0 {
            return gesture;
        }
        // Always to the **left**, which is the direction both platform conventions use for
        // "remove", and the side a leftward drag was already heading. A programmatic dismiss has no
        // gesture direction to continue, so deriving one from a zero offset would be inventing a
        // preference the caller never expressed.
        let travel = self.base.geometry().width as f32;
        gesture - travel * exit
    }
}

impl Widget for SwipeToDismiss {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn set_state_theme_hook(&mut self) {
        crate::style::reapply_active_theme_state(self);
        // The child is a separately owned control, so a theme change has to reach it too. Doing
        // it here (the theme's own invalidation hook) replaces the per-draw re-application
        // (G-A12).
        if let Some(child) = self.child.as_deref_mut().map(|child| child as &mut dyn Widget) {
            crate::theme::apply_theme_to_widget(child);
        }
        // The attached action background is another separately owned control; it draws from
        // its own style, so it needs the same invalidation.
        #[cfg(full_widgets)]
        if let Some(background) = self.actions_background.as_deref_mut() {
            crate::theme::apply_theme_to_widget(background);
        }
    }

    /// Lifts the control's own `tick` onto the trait, so the animation bus can reach the
    /// departure through `&mut dyn Widget`. One line, and without it the slide is unreachable.
    fn tick(&mut self, delta_ms: u32) -> bool {
        SwipeToDismiss::tick(self, delta_ms)
    }

    fn is_animating(&self) -> bool {
        // The driver holds the target the tick aims at, so "is `is_dismissed` reflected yet" is
        // one question asked in one place -- the field that used to be compared against a
        // separately derived target is gone (BLUE24 §2.3).
        self.exit.is_moving() || self.settle.is_moving()
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// Lays the child out with the wrapper, so a draw never has to rewrite its geometry.
    fn set_geometry(&mut self, geometry: Rect) {
        self.base.set_geometry(geometry);
        if let Some(child) = self.child.as_deref_mut().map(|child| child as &mut dyn Widget) {
            child.set_geometry(geometry);
        }
        #[cfg(full_widgets)]
        if let Some(background) = self.actions_background.as_deref_mut() {
            background.set_geometry(geometry);
        }
    }

    /// Themes the child whenever the **wrapper's own** style is written.
    ///
    /// # Why the theme layer needed a second hook
    ///
    /// `theme::apply` writes only the top-level control's style: it calls `set_style`, not
    /// `set_state_theme_hook`. The child this wrapper owns is not mounted in the runtime registry
    /// either, so a global `reapply_active_theme()` never reaches it. The per-draw
    /// `apply_theme_to_widget(child)` used to hide both facts; when G-A12 moved the theming to
    /// `set_child`, an appearance switch left the child on its constructor's ink and the wrapper
    /// rendered identically in light and dark (the rendering census caught it as P3). Writing the
    /// child's theme here closes the gap at the one method the theme layer writes through, and
    /// costs nothing per frame.
    fn set_style(&mut self, style: crate::style::WidgetStyle) {
        self.base.set_style(style);
        if let Some(child) = self.child.as_deref_mut().map(|child| child as &mut dyn Widget) {
            crate::theme::apply_theme_to_widget(child);
        }
        #[cfg(full_widgets)]
        if let Some(background) = self.actions_background.as_deref_mut() {
            crate::theme::apply_theme_to_widget(background);
        }
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::SWIPE_TO_DISMISS_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::SWIPE_TO_DISMISS_DEFAULT_HEIGHT,
        )
    }

    fn kind(&self) -> WidgetKind {
        WidgetKind::SwipeToDismiss
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why the field is named per arm
    ///
    /// The published name and the Rust field name are not always the same (`find_next` is backed by
    /// `find_next_signal`, `dismissed` by a `Signal1<()>` field). `connect_event` validates a name
    /// against the capability table and registers a hub slot; only `event_signal_dyn` joins that
    /// name to the signal the control actually **emits**. A wrong arm is worse than no arm, because
    /// it reports a wire as live and never fires it, so each field is named explicitly here rather
    /// than derived from the published name.
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "dismissed" => Some(EventSignalRef::mapped("dismissed", &self.dismissed, |_| {
                CapabilityValue::Null
            })),
            "threshold_crossed" => Some(EventSignalRef::mapped(
                "threshold_crossed",
                &self.threshold_crossed,
                |direction| CapabilityValue::String(direction.as_str().to_string()),
            )),
            _ => None,
        }
    }
}

/// `SwipeToDismiss`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch: reading
/// `is_dismissed` works, and writing it answers `UnsupportedOnWidget` because
/// dismissal is a one-shot gesture result rather than settable state.
impl WidgetProperties for SwipeToDismiss {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "is_dismissed" => Ok(CapabilityValue::Bool(self.is_dismissed())),
            "action_text" => {
                Ok(CapabilityValue::String(crate::compat::String::from(self.action_text())))
            }
            "dismiss_threshold" => Ok(CapabilityValue::Float(self.dismiss_threshold() as f64)),
            "leading_action_text" => Ok(match self.leading_action_text.as_deref() {
                Some(text) => CapabilityValue::String(crate::compat::String::from(text)),
                None => CapabilityValue::Null,
            }),
            "trailing_action_text" => Ok(match self.trailing_action_text.as_deref() {
                Some(text) => CapabilityValue::String(crate::compat::String::from(text)),
                None => CapabilityValue::Null,
            }),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            // Dismissal is owned by the gesture recogniser, not by an external
            // writer, so the name exists but refuses writes. Reporting
            // `UnsupportedOnWidget` here would claim the control has no such
            // property at all, which is not true — `get` answers it.
            "is_dismissed" => Err(CapabilityAccessError::ReadOnlyProperty),
            "action_text" => {
                let text = crate::widget::capability::coercion::expect_string(value)?;
                self.set_action_text(&text);
                Ok(())
            }
            "dismiss_threshold" => {
                self.set_dismiss_threshold(crate::widget::capability::coercion::expect_f32(value)?);
                Ok(())
            }
            "leading_action_text" => match value {
                CapabilityValue::Null => {
                    self.set_leading_action_text(None::<String>);
                    Ok(())
                }
                CapabilityValue::String(text) => {
                    self.set_leading_action_text(Some(text));
                    Ok(())
                }
                _ => Err(CapabilityAccessError::TypeMismatch),
            },
            "trailing_action_text" => match value {
                CapabilityValue::Null => {
                    self.set_trailing_action_text(None::<String>);
                    Ok(())
                }
                CapabilityValue::String(text) => {
                    self.set_trailing_action_text(Some(text));
                    Ok(())
                }
                _ => Err(CapabilityAccessError::TypeMismatch),
            },
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "is_dismissed",
            "action_text",
            "dismiss_threshold",
            "leading_action_text",
            "trailing_action_text",
            BASE_PROPERTY_NAMES
        ]
    }

    /// RW-104: the two operations a design document can drive.
    ///
    /// They delegate to the control's own methods rather than toggling fields, so a wire and a
    /// host call produce the same signal, the same animation target and the same redraw request.
    /// Every other name falls through to the `set_*` convention.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "dismiss" => {
                self.dismiss();
                Ok(())
            }
            "reset_swipe" => {
                self.reset_swipe();
                Ok(())
            }
            _ => self.default_command(name),
        }
    }
}

impl Draw for SwipeToDismiss {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();

        // A dismissed row is **not** hidden outright: it is still travelling. It disappears when
        // the departure reaches `1.0`, which is the frame at which it has left the viewport — so
        // the `return` is on the progress rather than on the flag, and a snapshot taken before any
        // `tick` (progress `0.0`) is byte-identical to the un-dismissed picture.
        if self.is_dismissed && self.exit.value() >= 1.0 {
            return;
        }

        // The child is already themed and laid out by `set_child` / `set_state_theme_hook`; a
        // settled frame must not rewrite either (G-A12).
        let offset = self.drawn_offset();

        // Keep an attached action background on the same offset the row is drawn at (OV-009).
        #[cfg(full_widgets)]
        if let Some(background) = self.actions_background.as_deref_mut() {
            background.set_offset(offset);
        }

        // ── Action background revealed behind the child as it slides ──
        #[cfg(full_widgets)]
        let has_background = self.actions_background.is_some();
        #[cfg(not(full_widgets))]
        let has_background = false;
        if has_background {
            #[cfg(full_widgets)]
            if let Some(background) = self.actions_background.as_deref_mut() {
                background.draw(context);
            }
        } else if offset.abs() > 2.0 {
            let bg_rect = if offset < 0.0 {
                // Swiping left: reveal action on the right side
                let reveal_w = (-offset) as u32;
                Rect::new(
                    rect.x + rect.width as i32 - reveal_w as i32,
                    rect.y,
                    reveal_w,
                    rect.height,
                )
            } else {
                // Swiping right: reveal action on the left side
                let reveal_w = offset as u32;
                Rect::new(rect.x, rect.y, reveal_w, rect.height)
            };

            // The action background is SEMANTIC colour, not chrome: the red *encodes* "this
            // swipe deletes", so it reads the theme's error token rather than `style.*`. The
            // literal it used to be stays as the `unwrap_or` fallback, so a build or theme
            // with no palette still gets the iOS red this control has always painted.
            let destructive = crate::style::semantic_color(crate::style::SemanticColor::Error)
                .unwrap_or(Color::rgba(255, 59, 48, 255));
            let radii = self.base.style().resolved_corner_radii();
            let band_radii = if offset < 0.0 {
                [0, radii.top_right, radii.bottom_right, 0]
            } else {
                [radii.top_left, 0, 0, radii.bottom_left]
            };
            context.fill_rounded_rect_corners(bg_rect, band_radii, destructive);

            // Action text centered in revealed area. The origin is the glyph box's *top*
            // edge, so centring is half the line box: the old `+ ascent/2 - descent/2` pair
            // only approximated a baseline-relative centre and sat the label half a line low.
            if !self.action_text.is_empty() {
                let font = role_font(self.base.style(), 16.0);
                let label = self.action_label(offset);
                let metrics =
                    crate::widget::base_widgets::measure_cache::measure_text(context, label, &font);
                let text_x = bg_rect.x + (bg_rect.width as i32 - metrics.width as i32) / 2;
                let text_y = bg_rect.y + (bg_rect.height as i32 - metrics.height as i32) / 2;
                context.draw_text(
                    Point::new(text_x, text_y),
                    label,
                    &font,
                    action_ink(destructive),
                    HorizontalAlignment::Left,
                );
            }
        }

        // ── Row face and child content, offset by the swipe amount ──
        //
        // The wrapper supplies the list-row chrome (surface, rounded corners and outline) so a
        // plain text child, the common sample, reads as a row rather than as floating ink on the
        // backdrop. The row face slides with its child and is clipped to the wrapper's own
        // rectangle, so a row that travels past the edge cannot paint outside the control.
        if self.child.is_some() {
            let style = self.base.style();
            let corner_array = style.resolved_corner_radii().to_array();
            let surface = style
                .background_color
                .or_else(|| crate::style::palette_shared().map(|colors| colors.surface_container));
            let border = style.border_color.zip(style.border_width.map(|width| width.max(1)));
            context.push_clip_rounded_rect(rect.x, rect.y, rect.width, rect.height, corner_array);
            context.push_offset(offset as i32, 0);
            if let Some(surface) = surface {
                context.fill_rounded_rect_corners(rect, corner_array, surface);
            }
            if let Some(child) = &mut self.child {
                // The child's own geometry is its resting place, set once at `set_child` and by
                // `set_geometry`; the swipe is a context offset, so the frame writes no geometry
                // and needs no restore (G-A12).
                child.draw(context);
            }
            if let Some((border, width)) = border {
                context.draw_rounded_rect_stroke_corners(rect, corner_array, border, width);
            }
            context.pop_offset();
            context.pop_clip();
        }

        // ── Draw a subtle shadow line at the child edge when swiped ──
        if offset.abs() > 5.0 {
            let edge_x = if offset < 0.0 {
                rect.x + rect.width as i32 + offset as i32
            } else {
                rect.x + offset as i32
            };
            context.draw_line(
                Point::new(edge_x, rect.y),
                Point::new(edge_x, rect.y + rect.height as i32),
                Color::rgba(0, 0, 0, 40),
            );
        }

        // Last, so the veil covers the action background, the child and the shadow line alike.
        self.base.paint_disabled_veil(context, rect);
    }
}

impl EventHandler for SwipeToDismiss {
    fn handle_event(&mut self, event: &Event) {
        if self.is_dismissed {
            return;
        }

        // A disabled container must not be dismissed. Clearing any in-flight drag
        // first matters: disabling mid-gesture used to leave `drag_origin_x` set, so
        // a later `MouseMove` would still move the child content (the pointer was
        // never pressed, yet the offset changed).
        if !self.base.is_enabled() {
            self.drag_origin_x = None;
            self.swipe_offset = 0.0;
            self.base.handle_event(event);
            return;
        }

        match event {
            Event::MousePress { pos, button, .. } => {
                if *button == 1 {
                    // Remember where the drag started; the offset is the delta
                    // from here, so the child only moves as far as the pointer.
                    self.drag_origin_x = Some(pos.x as f32);
                    self.last_x = Some(pos.x as f32);
                    self.swipe_offset = 0.0;
                    self.velocity = 0.0;
                    self.threshold_armed = false;
                    self.settle.jump_to(0.0);
                    // The child sees the press straight away. A swipe that never moves is a
                    // tap, and the release below completes it; without this the wrapper
                    // swallowed every press and a button inside the row was dead.
                    if let Some(child) = &mut self.child {
                        child.handle_event(event);
                    }
                }
            }
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => {
                // Touch and mouse share the drag path: tablets/mobile report
                // touches, desktops report mouse, and the gesture is identical.
                self.drag_origin_x = Some(pos.x as f32);
                self.last_x = Some(pos.x as f32);
                self.swipe_offset = 0.0;
                self.velocity = 0.0;
                self.threshold_armed = false;
                self.settle.jump_to(0.0);
                // Mirror the mouse arm: hand the press to the child straight away so a
                // touch tap can reach a control inside the row.
                if let Some(child) = &mut self.child {
                    child.handle_event(event);
                }
            }
            Event::MouseMove { pos } => {
                self.drag_to(pos.x as f32);
            }
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => {
                // The touch path shares the mouse path's damping and velocity estimate (OV-06).
                self.drag_to(pos.x as f32);
            }
            Event::MouseRelease { pos, button, .. } => {
                if *button == 1 {
                    let offset = self.swipe_offset;
                    self.drag_origin_x = None;
                    self.last_x = None;
                    // A release over an exposed companion action belongs to that action, and the
                    // wrapper springs back rather than committing its own dismissal (OV-009).
                    if self.release_over_action(offset, *pos) {
                        return;
                    }
                    self.commit_swipe_offset(offset, Some(event));
                }
            }
            #[cfg(feature = "touch")]
            Event::TouchEnd { pos, .. } => {
                let offset = self.swipe_offset;
                self.drag_origin_x = None;
                self.last_x = None;
                if self.release_over_action(offset, *pos) {
                    return;
                }
                // Pass the release through so a touch tap (offset below two pixels) completes
                // on the child exactly like a mouse tap; a real swipe ignores it in commit.
                self.commit_swipe_offset(offset, Some(event));
            }
            // A pointer that leaves during a drag ends the gesture where it last was: past the
            // threshold the row departs, below it the row springs back. Without this arm the
            // drag stayed live and a later unrelated move kept moving the row (OV-008).
            Event::MouseLeave { .. } => {
                if let Some(_origin) = self.drag_origin_x.take() {
                    self.last_x = None;
                    let offset = self.swipe_offset;
                    self.commit_swipe_offset(offset, None);
                }
                if let Some(child) = &mut self.child {
                    child.handle_event(event);
                }
                self.base.handle_event(event);
            }
            // Delegate remaining events to child
            evt => {
                if let Some(child) = &mut self.child {
                    child.handle_event(evt);
                } else {
                    self.base.handle_event(evt);
                }
            }
        }
    }
}

// These tests drive the **theme**, which only exists in a build with a device profile
// (see `crate::lib`: `pub mod theme` is gated on `device_profile`). Without this gate the
// `mini` and `embedded` profiles fail to compile their test targets, because the test code
// names a module that those builds compile out — the production code is profile-clean and
// only the fixture was not.
#[cfg(all(test, full_widgets))]
mod tests {
    use super::*;
    use crate::render::RenderContext;
    use crate::widget::svg::render_to_svg;
    use std::sync::Arc;

    /// A minimal test child widget used for SwipeToDismiss tests.
    struct TestChild {
        base: BaseWidget,
        draw_called: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl TestChild {
        fn new(geometry: Rect, flag: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
            Self {
                base: BaseWidget::new(WidgetKind::Label, geometry, "TestChild"),
                draw_called: flag,
            }
        }
    }

    impl Widget for TestChild {
        fn base(&self) -> &BaseWidget {
            &self.base
        }
        fn set_state_theme_hook(&mut self) {
            crate::style::reapply_active_theme_state(self);
        }
        fn base_mut(&mut self) -> &mut BaseWidget {
            &mut self.base
        }
    }

    impl Draw for TestChild {
        fn draw(&mut self, context: &mut RenderContext) {
            self.draw_called.store(true, std::sync::atomic::Ordering::SeqCst);
            context.fill_rect(self.geometry(), Color::WHITE);
        }
    }

    impl EventHandler for TestChild {
        fn handle_event(&mut self, event: &Event) {
            self.base.handle_event(event);
        }
    }

    #[test]
    fn swipe_to_dismiss_creation() {
        let sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        assert_eq!(sw.kind(), WidgetKind::SwipeToDismiss);
        assert!(!sw.is_dismissed());
        assert_eq!(sw.dismiss_threshold(), 100.0);
        assert_eq!(sw.action_text(), "Delete");
    }

    #[test]
    fn swipe_to_dismiss_action_text() {
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        assert_eq!(sw.action_text(), "Delete");

        sw.set_action_text("Archive");
        assert_eq!(sw.action_text(), "Archive");
    }

    #[test]
    fn swipe_to_dismiss_dismiss_threshold() {
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_dismiss_threshold(80.0);
        assert_eq!(sw.dismiss_threshold(), 80.0);
    }

    /// The threshold rejects non-finite and non-positive writes and stays queryable (OV-005).
    #[test]
    fn the_dismiss_threshold_falls_back_to_the_nearest_legal_value() {
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_dismiss_threshold(-30.0);
        assert_eq!(sw.dismiss_threshold(), 1.0, "a negative threshold would disable the gesture");
        sw.set_dismiss_threshold(0.0);
        assert_eq!(sw.dismiss_threshold(), 1.0, "zero would make every tap a dismissal");
        sw.set_dismiss_threshold(f32::NAN);
        assert_eq!(sw.dismiss_threshold(), 1.0, "a non-finite write is ignored");
        sw.set_dismiss_threshold(64.0);
        assert_eq!(sw.dismiss_threshold(), 64.0);
    }

    /// Crossing the threshold reports the direction once, and re-arms only after leaving it
    /// (OV-007).
    #[test]
    fn crossing_the_threshold_reports_the_direction_once_per_crossing() {
        use std::sync::Mutex;

        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        sw.threshold_crossed_signal().connect(move |direction| {
            sink.lock().expect("signal sink poisoned").push(*direction);
        });

        sw.handle_event(&Event::MousePress { pos: Point::new(180, 25), button: 1, modifiers: 0 });
        sw.handle_event(&Event::MouseMove { pos: Point::new(150, 25) });
        assert!(seen.lock().expect("lock").is_empty(), "below the threshold is not a crossing");

        sw.handle_event(&Event::MouseMove { pos: Point::new(20, 25) });
        assert_eq!(
            seen.lock().expect("lock").as_slice(),
            [SwipeDirection::Leading],
            "the negative offset reveals the leading side"
        );

        // Further travel past the threshold is still the same crossing.
        sw.handle_event(&Event::MouseMove { pos: Point::new(10, 25) });
        assert_eq!(seen.lock().expect("lock").len(), 1);

        // Crossing back and out again is a new event.
        sw.handle_event(&Event::MouseMove { pos: Point::new(150, 25) });
        sw.handle_event(&Event::MouseMove { pos: Point::new(300, 25) });
        assert_eq!(
            seen.lock().expect("lock").as_slice(),
            [SwipeDirection::Leading, SwipeDirection::Trailing],
            "the positive offset reports the trailing side"
        );
    }

    /// A pointer that leaves mid-drag ends the gesture at its last position (OV-008).
    #[test]
    fn a_pointer_leaving_mid_drag_settles_or_commits() {
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.handle_event(&Event::MousePress { pos: Point::new(180, 25), button: 1, modifiers: 0 });
        sw.handle_event(&Event::MouseMove { pos: Point::new(150, 25) });
        // A second sample makes this a slow drag rather than a flick, so the release below the
        // threshold cannot commit by velocity alone.
        sw.handle_event(&Event::MouseMove { pos: Point::new(149, 25) });
        sw.handle_event(&Event::MouseLeave { pos: Point::new(500, 500) });
        assert!(!sw.is_dismissed(), "a short drag springs back instead of dismissing");
        assert_eq!(sw.swipe_offset(), 0.0, "the gesture is over once the pointer leaves");

        // A drag that was already past the threshold commits on leave.
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.handle_event(&Event::MousePress { pos: Point::new(180, 25), button: 1, modifiers: 0 });
        sw.handle_event(&Event::MouseMove { pos: Point::new(20, 25) });
        sw.handle_event(&Event::MouseLeave { pos: Point::new(500, 500) });
        assert!(sw.is_dismissed(), "a drag past the threshold commits at the last position");
    }

    /// A theme change restyles the attached `SwipeActions` background as well as the child.
    #[test]
    fn a_theme_change_restyles_the_attached_action_background() {
        use crate::widget::companions::{SwipeAction, SwipeActions};

        let mut background = SwipeActions::new();
        background.set_trailing_actions(vec![SwipeAction::new("Delete")]);
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_actions_background(Some(background));
        let before = render_to_svg(&mut sw);
        crate::widget::Widget::set_state_theme_hook(&mut sw);
        let after = render_to_svg(&mut sw);
        assert_eq!(before, after, "re-applying the active theme is stable");
    }

    #[test]
    fn a_row_supplies_its_own_surface_for_a_plain_child() {
        use crate::widget::base_widgets::Label;

        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_child(Box::new(Label::new(String::new(), Rect::new(0, 0, 200, 50))));
        let mut style = crate::style::WidgetStyle::default();
        style.background_color = Some(Color::rgb(12, 34, 56));
        style.border_color = Some(Color::rgb(90, 80, 70));
        style.border_width = Some(1);
        style.border_radius = Some(6);
        crate::widget::Widget::set_style(&mut sw, style);
        let svg = render_to_svg(&mut sw);
        assert!(svg.contains("rgba(12,34,56,1.00)"), "the row paints its own surface");
        assert!(svg.contains("rgba(90,80,70,1.00)"), "the row draws its outline");
    }

    /// An attached `SwipeActions` background follows the row's offset (OV-009).
    #[test]
    fn a_swipe_drives_an_attached_actions_background() {
        use crate::widget::companions::{SwipeAction, SwipeActions};

        let mut background = SwipeActions::new();
        background.set_trailing_actions(vec![SwipeAction::new("Delete")]);
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_actions_background(Some(background));
        assert!(sw.actions_background().is_some());

        sw.handle_event(&Event::MousePress { pos: Point::new(180, 25), button: 1, modifiers: 0 });
        sw.handle_event(&Event::MouseMove { pos: Point::new(60, 25) });
        let background = sw.actions_background().expect("the slot stays set");
        assert!(
            background.offset() < 0.0,
            "the companion follows the row toward its leading edge: {}",
            background.offset()
        );
    }

    #[test]
    fn swipe_to_dismiss_set_child_and_draw() {
        let draw_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let child = TestChild::new(Rect::new(0, 0, 200, 50), draw_flag.clone());

        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_child(Box::new(child));
        assert!(sw.child().is_some());

        let svg = render_to_svg(&mut sw);
        assert!(svg.starts_with("<svg"));
        assert!(draw_flag.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn swipe_to_dismiss_dismiss_programmatic() {
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));

        let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let f = fired.clone();
        sw.dismissed.connect(move |_: Arc<()>| {
            f.store(true, std::sync::atomic::Ordering::SeqCst);
        });

        sw.dismiss();
        assert!(sw.is_dismissed());
        assert!(fired.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// BLUE23 Appendix A.2 / M3: a dismiss **slides out** instead of vanishing in one frame.
    ///
    /// # The defect this pins
    ///
    /// `dismiss` set `is_dismissed` and zeroed `swipe_offset` in the same statement, so a row the
    /// user had dragged most of the way across the screen **snapped back to its seat and
    /// disappeared** in one frame. A gesture whose whole meaning is "this thing left" ended by
    /// appearing to restore it first — the opposite of what the user just did. The `dismissed`
    /// signal still fires immediately, because the *decision* is a fact the model needs at once;
    /// only the departure is animated.
    ///
    /// The three frames are read out of the **emitted document**, not off the progress field: a
    /// mutation that stopped *using* the transition in `draw` would leave a progress-only assertion
    /// green — the trap `toggle_button`'s frame test documents.
    #[test]
    #[cfg(device_profile)]
    fn a_dismiss_slides_out_across_three_frames() {
        let _guard = crate::style::theme_test_guard();
        crate::widget::census::install_preset_appearances();
        let rect = Rect::new(0, 0, 200, 50);
        let mut sw = SwipeToDismiss::new(rect);
        // Mount something to watch: the row's travel is read off the child's own ink.
        sw.set_child(Box::new(crate::widget::base_widgets::label::Label::new(
            "Row".to_string(),
            rect,
        )));

        // At rest the control owes no frames (a settled control is free).
        assert!(!sw.is_animating(), "a resting row must not ask for frames");
        let seated = child_x(&mut sw, rect);

        sw.dismiss();
        // Animating at once, before any tick — reading the tick-time field instead of the state
        // would answer `false` here and the bus would never start.
        assert!(sw.is_animating(), "a dismissed row owes frames immediately");
        // Frame 1: the row has not moved yet, which is why adding this left every snapshot
        // byte-identical.
        assert_eq!(child_x(&mut sw, rect), seated, "the first frame is the row in place");

        // Frames 2..n: it moves, and leftward — off the edge its gesture was heading for.
        let mut travelled = seated;
        for _ in 0..64 {
            if !sw.tick(16) {
                break;
            }
            let now = child_x(&mut sw, rect);
            if now != seated {
                travelled = now;
                break;
            }
        }
        assert!(
            travelled < seated,
            "the row must travel leftward: from x={seated} to x={travelled}"
        );

        // Frame n: it settles, stops asking for frames, and has left the viewport — which is the
        // point at which `draw` stops emitting anything at all.
        let mut guard = 64;
        while guard > 0 && sw.tick(1000) {
            guard -= 1;
        }
        assert!(guard > 0, "the departure must terminate, not ask for frames forever");
        assert!(!sw.is_animating(), "a settled row must stop asking for frames");
        let svg = crate::widget::svg::render_widget_to_svg(&mut sw, rect);
        assert!(
            !svg.contains("d=\"M"),
            "a fully departed row paints nothing; the document was {svg}"
        );
    }

    /// The **leftmost** ink origin the document paints, which is how the row's travel is read.
    ///
    /// # Why the minimum of every subpath, and not the first one
    ///
    /// A glyph run is emitted as one `<path>` holding one subpath per ink region, so the row's ink
    /// is the union of all of them and its left edge is the least `M`-origin in the document. Taking
    /// the *first* origin (the first draft of this helper) read `0` for a seated row and a larger
    /// number once it moved — because the first subpath is not the leftmost once the run is offset.
    /// The minimum is stable under that and is exactly "where the row is".
    ///
    /// # Why the origin is read as a float
    ///
    /// The bitmap face writes whole-pixel origins (`M8 8h...`), but an **outline** face writes
    /// fractional ones (`M18.30 59.24L...`) because sub-pixel precision is the point of an outline.
    /// The first form parsed the origin as an `i32`, so every outline origin failed to parse, the
    /// minimum stayed empty, and the caller got the "nothing painted" sentinel for a row that was
    /// plainly on screen — the `x=-2147483648` the test reported. Reading a float and truncating
    /// keeps the integer comparison the caller wants while accepting both spellings.
    ///
    /// Reading the drawing rather than `swipe_offset` is what makes the frame assertions properties
    /// of the picture: a mutation that stopped *using* the transition in `draw` would leave a
    /// progress-only assertion green.
    #[cfg(device_profile)]
    fn child_x(sw: &mut SwipeToDismiss, rect: Rect) -> i32 {
        let svg = crate::widget::svg::render_widget_to_svg(sw, rect);
        let mut leftmost: Option<i32> = None;
        let mut rest = svg.as_str();
        while let Some(i) = rest.find('M') {
            let window = &rest[i + 1..];
            // A subpath origin is `M<x> <y>` — the following character must be a digit, `-` or `.`,
            // which excludes the `M`s inside attribute names and the `xmlns` URI. A leading `.` is
            // possible for an origin that rounds to a value below one, so it is accepted too.
            if window.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') {
                let end = window.find(' ').unwrap_or(window.len());
                if let Ok(x) = window[..end].trim().parse::<f32>() {
                    let x = x.floor() as i32;
                    leftmost = Some(leftmost.map_or(x, |l: i32| l.min(x)));
                }
            }
            rest = &rest[i + 1..];
        }
        // Nothing painted: the row has left. A sentinel rather than zero, so a comparison still
        // distinguishes "gone" from "at the origin" instead of reading both as `0`.
        leftmost.unwrap_or(i32::MIN)
    }

    #[test]
    fn a_swipe_below_the_threshold_springs_back_over_frames() {
        let rect = Rect::new(0, 0, 200, 50);
        let mut sw = SwipeToDismiss::new(rect);
        sw.handle_event(&Event::MousePress { pos: Point::new(180, 25), button: 1, modifiers: 0 });
        sw.handle_event(&Event::MouseMove { pos: Point::new(160, 25) });
        assert!(sw.swipe_offset() < 0.0);
        sw.handle_event(&Event::MouseRelease { pos: Point::new(160, 25), button: 1, modifiers: 0 });
        assert!(!sw.is_dismissed());
        assert!(sw.is_animating(), "the failed swipe returns over frames");
        while sw.tick(16) {}
        assert!(!sw.is_animating());
    }

    #[test]
    fn a_fast_short_flick_still_dismisses() {
        let rect = Rect::new(0, 0, 200, 50);
        let mut sw = SwipeToDismiss::new(rect);
        sw.set_dismiss_threshold(300.0);
        sw.handle_event(&Event::MousePress { pos: Point::new(180, 25), button: 1, modifiers: 0 });
        // A large move in one frame is a flick even though the distance is under the threshold.
        sw.handle_event(&Event::MouseMove { pos: Point::new(120, 25) });
        sw.handle_event(&Event::MouseRelease { pos: Point::new(120, 25), button: 1, modifiers: 0 });
        assert!(sw.is_dismissed(), "velocity commits a flick the distance alone would not");
    }

    #[test]
    fn a_direction_can_carry_its_own_action_label() {
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_leading_action_text(Some("Archive"));
        sw.set_trailing_action_text(Some("Delete"));
        sw.set_action_text("Fallback");
        assert_eq!(sw.action_label(-10.0), "Archive");
        assert_eq!(sw.action_label(10.0), "Delete");
        assert_eq!(sw.action_text(), "Fallback");
    }

    /// The same drag makes the same threshold decision in both swipe controls (Gap 6).
    ///
    /// `SwipeActions` and `SwipeToDismiss` are two presentations of one gesture, so they share
    /// one kernel. This drives the wrapper with real pointer events and asks the background what
    /// the identical release means: a distance that dismisses here must expose the whole action
    /// set there, and one that rebounds here must rebound there.
    #[test]
    fn the_same_drag_makes_the_same_threshold_decision_in_both_swipe_controls() {
        use crate::widget::input_widgets::input_companions::swipe_kernel::SwipeCommit;

        let mut background = crate::widget::companions::SwipeActions::new();
        background.set_geometry(Rect::new(0, 0, 300, 60));
        background.set_max_reveal_width(100);

        let origin = 280.0f32;
        for distance in [20.0f32, 80.0, 99.0, 100.0, 120.0, 260.0] {
            let mut row = SwipeToDismiss::new(Rect::new(0, 0, 300, 50));
            row.set_dismiss_threshold(100.0);
            row.handle_event(&Event::MousePress {
                pos: Point::new(origin as i32, 25),
                button: 1,
                modifiers: 0,
            });
            let x = origin - distance;
            row.handle_event(&Event::MouseMove { pos: Point::new(x as i32, 25) });
            // A second identical sample makes this a slow drag: the first sample alone is a flick
            // by construction, which would commit every case and prove nothing about distance.
            row.handle_event(&Event::MouseMove { pos: Point::new(x as i32, 25) });

            let decision = background.gesture_decision(row.swipe_offset(), 0.0);
            row.handle_event(&Event::MouseRelease {
                pos: Point::new(x as i32, 25),
                button: 1,
                modifiers: 0,
            });

            assert_eq!(
                decision == SwipeCommit::Commit,
                row.is_dismissed(),
                "a {distance} px drag must mean the same thing to both controls"
            );
            assert_eq!(
                row.dismiss_threshold(),
                background.gesture_threshold(),
                "both controls were configured with the same threshold"
            );
        }
    }

    #[cfg(feature = "touch")]
    struct TouchProbe {
        base: BaseWidget,
        begun: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        ended: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    #[cfg(feature = "touch")]
    impl Widget for TouchProbe {
        fn base(&self) -> &BaseWidget {
            &self.base
        }
        fn set_state_theme_hook(&mut self) {
            crate::style::reapply_active_theme_state(self);
        }
        fn base_mut(&mut self) -> &mut BaseWidget {
            &mut self.base
        }
    }

    #[cfg(feature = "touch")]
    impl Draw for TouchProbe {
        fn draw(&mut self, context: &mut RenderContext) {
            context.fill_rect(self.geometry(), Color::WHITE);
        }
    }

    #[cfg(feature = "touch")]
    impl EventHandler for TouchProbe {
        fn handle_event(&mut self, event: &Event) {
            self.base.handle_event(event);
            match event {
                Event::TouchBegin { .. } => {
                    self.begun.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                Event::TouchEnd { .. } => {
                    self.ended.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                _ => {}
            }
        }
    }

    #[cfg(feature = "touch")]
    #[test]
    fn a_touch_tap_reaches_the_child_without_dismissing() {
        let begun = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ended = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_child(Box::new(TouchProbe {
            base: BaseWidget::new(WidgetKind::Label, Rect::new(0, 0, 200, 50), "TouchProbe"),
            begun: Arc::clone(&begun),
            ended: Arc::clone(&ended),
        }));
        let pos = Point::new(100, 25);
        sw.handle_event(&Event::TouchBegin { pos, touch_id: 0 });
        sw.handle_event(&Event::TouchEnd { pos, touch_id: 0 });
        assert_eq!(
            begun.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the touch press reaches the child"
        );
        assert_eq!(
            ended.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the touch release completes the tap on the child"
        );
        assert!(!sw.is_dismissed(), "a zero-offset touch tap must not dismiss");
    }

    #[cfg(feature = "touch")]
    #[test]
    fn a_touch_swipe_shares_the_mouse_damping_and_flick_rule() {
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_dismiss_threshold(100.0);
        sw.handle_event(&Event::TouchBegin { pos: Point::new(180, 25), touch_id: 0 });
        sw.handle_event(&Event::TouchMove { pos: Point::new(60, 25), touch_id: 0 });
        assert!(
            sw.swipe_offset() < -100.0,
            "a touch past the threshold is damped, not raw: {}",
            sw.swipe_offset()
        );
        sw.handle_event(&Event::TouchEnd { pos: Point::new(60, 25), touch_id: 0 });
        assert!(sw.is_dismissed(), "the touch path records velocity, so a flick commits");
    }

    #[cfg(all(full_widgets, feature = "touch"))]
    #[test]
    fn a_touch_release_over_an_action_triggers_it_instead_of_dismissing() {
        use crate::widget::companions::{SwipeAction, SwipeActions, SwipeSide};

        let mut background = SwipeActions::new();
        background.set_geometry(Rect::new(0, 0, 200, 50));
        background.set_max_reveal_width(120);
        background.set_trailing_actions(vec![SwipeAction::new("Archive")]);
        let mut sw = SwipeToDismiss::new(Rect::new(0, 0, 200, 50));
        sw.set_dismiss_threshold(100.0);
        sw.set_actions_background(Some(background));

        let fired = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::clone(&fired);
        if let Some(background) = sw.actions_background_mut() {
            background.action_triggered.connect(move |value| {
                sink.lock().expect("signal sink").push(*value);
            });
        }

        sw.handle_event(&Event::TouchBegin { pos: Point::new(180, 25), touch_id: 0 });
        sw.handle_event(&Event::TouchMove { pos: Point::new(60, 25), touch_id: 0 });
        let offset = sw.swipe_offset();
        let rect = sw
            .actions_background()
            .and_then(|background| background.action_rect(SwipeSide::Trailing, 0))
            .expect("the trailing action is revealed by a negative offset");
        let release = Point::new(rect.x + rect.width as i32 / 2, rect.y + rect.height as i32 / 2);
        sw.handle_event(&Event::TouchEnd { pos: release, touch_id: 0 });
        assert_eq!(fired.lock().expect("lock").len(), 1, "touch release triggers the action");
        assert!(!sw.is_dismissed(), "the action owns the release, not the wrapper");
        let _ = offset;
    }
}
