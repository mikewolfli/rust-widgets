// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! SplashScreen — the startup screen shown while an application initialises.
//!
//! # Why this is its own control
//!
//! A splash screen looks like a centred panel, but the behaviour that makes it a
//! distinct control is not its appearance: it is dismissed **by the program, when
//! initialisation finishes**, not by the user. That inverts the event model every
//! other overlay follows — a `ModalBottomSheet` waits for a drag, a `Banner` waits
//! for a click, and a `Snackbar` waits for a timeout — so presenting it as one of
//! those would mean every host re-deriving "this one I close myself".
//!
//! It also owns a progress value, because the question a splash screen answers is
//! "how much longer", and a host that has to mount a separate progress bar just to
//! answer it pays an extra widget for the same information.
//!
//! # Reachability
//!
//! Registered in the widget factory (so it is constructible by name from the
//! declarative path, CSS selectors and the C ABI), publishes a property contract,
//! and has interaction and lifecycle tests.

use crate::core::{Color, HorizontalAlignment, Point, Rect, Size};
use crate::event::key_codes;
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::{GenericSignal, Signal1};
use crate::style::{MotionSlot, PropertyDriver};
use crate::widget::capability::coercion::{expect_bool, expect_f32, expect_string};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::metrics::effective_font;
use crate::widget::{BaseWidget, Draw, IconSource, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

/// Bar height of the progress indicator, in logical pixels.
const BAR_HEIGHT: u32 = 4;
/// Margin between the screen edge and the progress bar.
const BAR_MARGIN: u32 = 24;
/// Vertical gap between the title and the progress bar.
const TITLE_GAP: u32 = 24;
/// Gap between the logo band and the title below it.
const SECTION_GAP: i32 = 12;
/// Line advance from the title to the subtitle when one is set.
const BODY_GAP: i32 = TITLE_GAP as i32 - 2;

/// Splash screen with a title, an optional logo block, and optional progress.
///
/// # Why progress is optional rather than always drawn
///
/// An indeterminate splash — one where the host has no progress to report — should
/// not show an empty bar, because a bar stuck at zero reads as "hung". With
/// `progress` unset the control draws no bar at all; setting it switches to a
/// determinate bar, and the two states are visibly different.
pub struct SplashScreen {
    base: BaseWidget,
    title: String,
    subtitle: String,
    progress: Option<f32>,
    /// An optional brand/logo icon drawn in the logo band (OV-03).
    logo: Option<IconSource>,
    /// The shortest time the screen stays up before `finish` announces completion (OV-04).
    ///
    /// `0` keeps the historical behaviour: `finish` emits immediately.
    min_display_ms: u32,
    /// Milliseconds accumulated through `tick` since the screen was created.
    visible_ms: u32,
    /// Whether `finish` arrived before the minimum display time had elapsed.
    finish_pending: bool,
    /// Whether a deferred finish should also run the dismissal once it fires.
    exit_when_finished: bool,
    /// Whether a dismiss (skip) affordance is offered.
    ///
    /// Separate from the control's own dismissal, which the host performs by
    /// unmounting it or calling [`Self::finish`]. A splash that can also be
    /// *skipped* requires this to be enabled, and it is off by default because
    /// most splash screens are not skippable.
    skippable: bool,
    /// The label drawn on the skip affordance (OV-010).
    skip_text: String,
    /// Whether a press on the skip affordance is waiting for a matching release (OV-001).
    skip_armed: bool,
    /// How far the screen has faded out: `1.0` fully present, `0.0` gone.
    ///
    /// # Why the fade is opt-in and starts settled
    ///
    /// The host owns the dismissal -- [`Self::finish`] deliberately does not hide the control, so a
    /// host may unmount it, keep it, or fade it. What was missing was the *means*: there was no way
    /// to express "fade out" at all, so a host that wanted the smooth exit every platform uses had
    /// to build it out of raw opacity itself. [`Self::fade_out`] aims this driver at zero and the
    /// draw scales with it, so the transition is the control's and the decision stays the host's.
    ///
    /// It rests at `1.0` because a splash screen is **shown the moment it is mounted** -- unlike a
    /// dialog, which is created hidden. A control born mid-fade would flash into existence.
    opacity: PropertyDriver,
    /// Whether [`Self::finish`] also dismisses the screen.
    auto_hide_on_finish: bool,
    /// Whether the fade currently in flight should hide the control when it completes.
    hide_when_faded: bool,
    /// Whether a requested fade still owes its completion notification.
    fade_pending: bool,
    /// Emitted when the screen is finished, with the title.
    pub finished: Signal1<String>,
    /// Emitted when the user skips, with the title.
    pub skipped: Signal1<String>,
    /// Emitted once when a requested fade reaches zero opacity.
    pub fade_out_finished: GenericSignal,
}

impl SplashScreen {
    /// Creates a splash screen with `title` and no progress.
    pub fn new(geometry: Rect, title: impl Into<String>) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::SplashScreen, geometry, "SplashScreen"),
            title: title.into(),
            subtitle: String::new(),
            progress: None,
            logo: None,
            min_display_ms: 0,
            visible_ms: 0,
            finish_pending: false,
            exit_when_finished: false,
            skippable: false,
            skip_text: String::from("Skip"),
            skip_armed: false,
            // At rest fully present: a splash screen is shown the moment it is mounted, so it must
            // not animate itself into existence.
            opacity: PropertyDriver::at(1.0, MotionSlot::Normal),
            auto_hide_on_finish: false,
            hide_when_faded: false,
            fade_pending: false,
            finished: Signal1::new(),
            skipped: Signal1::new(),
            fade_out_finished: GenericSignal::new(),
        }
    }

    /// Returns the title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sets the title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        if self.title == title {
            return;
        }
        self.title = title;
        self.base.request_redraw();
    }

    /// Returns the subtitle, empty when unset.
    pub fn subtitle(&self) -> &str {
        &self.subtitle
    }

    /// Sets the subtitle.
    pub fn set_subtitle(&mut self, subtitle: impl Into<String>) {
        let subtitle = subtitle.into();
        if self.subtitle == subtitle {
            return;
        }
        self.subtitle = subtitle;
        self.base.request_redraw();
    }

    /// Returns the progress fraction in `0.0..=1.0`, or `None` when indeterminate.
    pub fn progress(&self) -> Option<f32> {
        self.progress
    }

    /// Sets the progress fraction, clamped to `0.0..=1.0`.
    ///
    /// A `NaN` falls back to `0.0` rather than clamping to an arbitrary end: `NaN` cannot be
    /// ordered, so the documented answer is the start of the determinate range. `None` still
    /// means indeterminate, which is the separate state a host uses when it has no progress to
    /// report at all (OV-006).
    pub fn set_progress(&mut self, progress: Option<f32>) {
        let progress =
            progress.map(|value| if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) });
        if self.progress == progress {
            return;
        }
        self.progress = progress;
        self.base.request_redraw();
    }

    /// Returns the optional logo icon (OV-03).
    pub fn logo(&self) -> Option<IconSource> {
        self.logo
    }

    /// Sets a logo icon drawn in the logo band (OV-03).
    ///
    /// `None` restores the accent-filled block, which is the historical picture.
    pub fn set_logo(&mut self, logo: Option<IconSource>) {
        if self.logo == logo {
            return;
        }
        self.logo = logo;
        self.base.request_redraw();
    }

    /// Returns the minimum display time in milliseconds (OV-04).
    pub fn min_display_ms(&self) -> u32 {
        self.min_display_ms
    }

    /// Sets the minimum display time in milliseconds (OV-04).
    ///
    /// A `finish` that arrives earlier is deferred until the time has elapsed. `0` (the
    /// default) keeps the historical immediate announcement.
    pub fn set_min_display_ms(&mut self, milliseconds: u32) {
        if self.min_display_ms == milliseconds {
            return;
        }
        self.min_display_ms = milliseconds;
        // Lowering the threshold past a pending finish lets the next tick report it; raising it
        // holds the pending completion a little longer.
    }

    /// Whether the user may skip this screen.
    pub fn is_skippable(&self) -> bool {
        self.skippable
    }

    /// Enables or disables the skip affordance.
    pub fn set_skippable(&mut self, skippable: bool) {
        if self.skippable == skippable {
            return;
        }
        self.skippable = skippable;
        if !skippable {
            self.skip_armed = false;
        }
        self.base.request_redraw();
    }

    /// Returns the skip affordance's label (OV-010).
    pub fn skip_text(&self) -> &str {
        &self.skip_text
    }

    /// Sets the skip affordance's label (OV-010); the default is the historical `"Skip"`.
    pub fn set_skip_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.skip_text == text {
            return;
        }
        self.skip_text = text;
        self.base.request_redraw();
    }

    /// Marks initialisation complete, emitting `finished`.
    ///
    /// The screen does not hide itself: whether to unmount, fade, or keep the
    /// control mounted is the host's decision, and a control that removed itself
    /// from the tree could not be reused for a restart. A host that wants the fade calls
    /// [`Self::fade_out`] as well -- see that method for why the two are separate.
    pub fn finish(&mut self) {
        if self.min_display_ms > 0 && self.visible_ms < self.min_display_ms {
            // The host finished initialising before the screen had been up long enough: hold the
            // announcement until `tick` reaches the threshold, so the splash does not flash (OV-04).
            self.finish_pending = true;
            return;
        }
        self.emit_finished();
    }

    /// Announces completion and, when the host asked for it, starts the exit.
    fn emit_finished(&mut self) {
        self.finish_pending = false;
        self.finished.emit(self.title.clone());
        // Auto-hide is the "load finished → fade → remove" pipeline as one decision: the host
        // opted in by setting the flag, so `finish` starts the exit instead of leaving it to
        // a second call that every host would have to remember. A deferred `dismiss` sets the
        // same intent through `exit_when_finished`.
        if self.auto_hide_on_finish || self.exit_when_finished {
            self.exit_when_finished = false;
            self.begin_dismiss();
        }
    }

    /// Whether [`Self::finish`] automatically dismisses the screen.
    pub fn auto_hide_on_finish(&self) -> bool {
        self.auto_hide_on_finish
    }

    /// Enables or disables the automatic dismissal on [`Self::finish`].
    pub fn set_auto_hide_on_finish(&mut self, enabled: bool) {
        self.auto_hide_on_finish = enabled;
    }

    /// Finishes, fades out, and hides the screen when the fade completes.
    ///
    /// The assembled exit pipeline: a host that only wants the conventional splash behaviour
    /// calls this one method instead of stitching `finish` + `fade_out` + a hide callback
    /// together, and the completion is reported by [`Self::fade_out_finished`].
    pub fn dismiss(&mut self) {
        // `finish` owns the minimum-display gate; marking the intent here means a deferred
        // completion still runs the exit once the threshold is reached (OV-04).
        self.exit_when_finished = true;
        self.finish();
    }

    /// Starts the fade and arranges for the control to hide when it reaches zero.
    fn begin_dismiss(&mut self) {
        self.hide_when_faded = true;
        self.fade_out();
    }

    /// How far the screen has faded: `1.0` fully present, `0.0` gone.
    pub fn opacity(&self) -> f32 {
        self.opacity.value()
    }

    /// Begins fading the screen out, for a host that wants a smooth exit.
    ///
    /// # Why this is separate from [`Self::finish`]
    ///
    /// `finish` **announces** that initialisation is done and leaves the dismissal to the host,
    /// which is right: a host may want to unmount immediately, keep the splash up for a beat, or
    /// fade it. Those are three different policies and none is the control's to pick. But only two
    /// of the three were expressible -- the fade had no spelling at all, so "smooth exit" meant the
    /// host reaching past this control into the raw opacity channel. `fade_out` gives the third
    /// policy a name while leaving the choice where it belongs: a host that calls only `finish`
    /// still gets exactly the abrupt exit it always had.
    ///
    /// The frames that follow come from [`Widget::tick`], so the host must run a frame loop for the
    /// fade to progress -- the same requirement every animated control in the crate has.
    pub fn fade_out(&mut self) {
        self.opacity.set_target(0.0);
        self.fade_pending = true;
        self.base.request_redraw();
    }

    /// The skip hint rectangle, when the screen is skippable.
    ///
    /// Sits at the bottom-right, above the progress bar, matching where the
    /// platform splash conventions place it.
    fn skip_rect(&self) -> Option<Rect> {
        if !self.skippable {
            return None;
        }
        let rect = self.geometry();
        let width = 64.min(rect.width);
        let height = 28.min(rect.height);
        Some(Rect::new(
            rect.x + rect.width as i32 - width as i32 - BAR_MARGIN as i32,
            rect.y + rect.height as i32 - height as i32 - BAR_MARGIN as i32 - BAR_HEIGHT as i32 - 8,
            width,
            height,
        ))
    }

    /// Whether `pos` is over the skip affordance.
    fn is_over_skip(&self, pos: Point) -> bool {
        self.skip_rect().is_some_and(|skip| {
            pos.x >= skip.x
                && pos.x < skip.x + skip.width as i32
                && pos.y >= skip.y
                && pos.y < skip.y + skip.height as i32
        })
    }

    /// The progress bar rectangle, when progress is determinate.
    fn bar_rect(&self) -> Option<Rect> {
        let _ = self.progress?;
        let rect = self.geometry();
        if rect.width <= BAR_MARGIN * 2 {
            return None;
        }
        Some(Rect::new(
            rect.x + BAR_MARGIN as i32,
            rect.y + rect.height as i32 - BAR_MARGIN as i32 - BAR_HEIGHT as i32,
            rect.width - BAR_MARGIN * 2,
            BAR_HEIGHT,
        ))
    }
}

impl Widget for SplashScreen {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// A full-window surface, so the hint is the smallest desktop window rather
    /// than a content-sized box: this control fills whatever it is given.
    fn size_hint(&self) -> Size {
        Size::new(
            crate::widget::metrics::dimensions::SPLASH_SCREEN_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::SPLASH_SCREEN_DEFAULT_HEIGHT,
        )
    }

    /// Advances the fade by `delta_ms`; `true` while there is still movement.
    ///
    /// A settled screen costs no frames: the driver reports false the step it reaches its target, so
    /// a splash that was never faded owes nothing and one that has finished fading stops.
    fn tick(&mut self, delta_ms: u32) -> bool {
        self.visible_ms = self.visible_ms.saturating_add(delta_ms);
        if self.finish_pending && self.visible_ms >= self.min_display_ms {
            self.emit_finished();
        }
        let moving = self.opacity.tick(delta_ms);
        // The completion is reported on the step the fade settles, not by polling opacity:
        // a caller watching `fade_out_finished` must be able to hide the control once rather
        // than comparing floats every frame.
        if self.fade_pending && !moving && self.opacity.value() <= 0.0 {
            self.fade_pending = false;
            if self.hide_when_faded {
                self.hide_when_faded = false;
                self.base.hide();
            }
            self.fade_out_finished.emit();
        }
        moving || self.finish_pending || self.fade_pending
    }

    /// A pending fade owes frames even when the opacity driver already sits at its end.
    ///
    /// The completion (hide + `fade_out_finished`) lives in [`Widget::tick`], so a second
    /// `fade_out()` after the driver settled at `0.0` would otherwise never be finished: the
    /// frame bus only calls `tick` while this answers `true`.
    fn is_animating(&self) -> bool {
        self.opacity.is_moving() || self.finish_pending || self.fade_pending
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
            "finished" => Some(EventSignalRef::mapped("finished", &self.finished, |v| {
                CapabilityValue::String(v.clone())
            })),
            "skipped" => Some(EventSignalRef::mapped("skipped", &self.skipped, |v| {
                CapabilityValue::String(v.clone())
            })),
            "fade_out_finished" => {
                Some(EventSignalRef::unit("fade_out_finished", &self.fade_out_finished))
            }
            _ => None,
        }
    }
}

impl WidgetProperties for SplashScreen {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title.clone())),
            "subtitle" => Ok(CapabilityValue::String(self.subtitle.clone())),
            "progress" => match self.progress {
                Some(value) => Ok(CapabilityValue::Float(f64::from(value))),
                None => Ok(CapabilityValue::Null),
            },
            "skippable" => Ok(CapabilityValue::Bool(self.skippable)),
            // The optional logo, as the same structured descriptor a button publishes. `Null`
            // means "no logo", which is the accent-filled block the control paints by default.
            "logo" => match self.logo {
                None => Ok(CapabilityValue::Null),
                Some(crate::widget::IconSource::Builtin(name)) => Ok(CapabilityValue::IconSpec(
                    crate::widget::icon_source::IconSpec::Builtin(name),
                )),
                // A borrowed static geometry has no document form, so the read refuses rather
                // than reporting the logo as absent.
                Some(crate::widget::IconSource::StaticGeometry(_)) => {
                    Err(CapabilityAccessError::IconSourceNotPersistable)
                }
            },
            "auto_hide_on_finish" => Ok(CapabilityValue::Bool(self.auto_hide_on_finish())),
            "min_display_ms" => Ok(CapabilityValue::UInt(self.min_display_ms() as u64)),
            "skip_text" => Ok(CapabilityValue::String(self.skip_text().to_string())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "title" => {
                self.set_title(expect_string(value)?);
                Ok(())
            }
            "subtitle" => {
                self.set_subtitle(expect_string(value)?);
                Ok(())
            }
            "progress" => match value {
                // `Null` is the documented way to return to indeterminate, so a
                // host can stop reporting progress without rebuilding the control.
                CapabilityValue::Null => {
                    self.set_progress(None);
                    Ok(())
                }
                other => {
                    self.set_progress(Some(expect_f32(other)?));
                    Ok(())
                }
            },
            "skippable" => {
                self.set_skippable(expect_bool(value)?);
                Ok(())
            }
            "logo" => match value {
                CapabilityValue::Null => {
                    self.set_logo(None);
                    Ok(())
                }
                CapabilityValue::IconSpec(crate::widget::icon_source::IconSpec::Builtin(name)) => {
                    self.set_logo(Some(crate::widget::IconSource::Builtin(name)));
                    Ok(())
                }
                // A resource descriptor needs the host's resolver, which a property write does not
                // have.
                CapabilityValue::IconSpec(crate::widget::icon_source::IconSpec::Resource {
                    ..
                }) => Err(CapabilityAccessError::ResourceResolutionRequired),
                _ => Err(CapabilityAccessError::TypeMismatch),
            },
            "auto_hide_on_finish" => {
                self.set_auto_hide_on_finish(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "min_display_ms" => {
                self.set_min_display_ms(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "skip_text" => {
                self.set_skip_text(crate::widget::capability::coercion::expect_string(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "title",
            "subtitle",
            "progress",
            "skippable",
            "logo",
            "auto_hide_on_finish",
            "min_display_ms",
            "skip_text",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `splash_screen` publishes.
    ///
    /// `finish` maps onto the widget's real `finish`, which emits `finished`;
    /// unmounting the control stays the host's decision. `set_progress` and
    /// `set_title` carry the fraction and the title, so those are answered as
    /// needing a payload rather than being called unknown.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "finish" => {
                self.finish();
                Ok(())
            }
            "set_progress" | "set_title" | "set_logo" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl EventHandler for SplashScreen {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }

        match event {
            Event::MousePress { pos, button: 1, .. } if self.is_over_skip(*pos) => {
                // Arm the press; the release is what commits (OV-001).
                self.skip_armed = true;
            }
            Event::MouseRelease { pos, button: 1, .. } => {
                if self.skip_armed {
                    self.skip_armed = false;
                    if self.is_over_skip(*pos) {
                        self.skipped.emit(self.title.clone());
                    }
                }
            }
            Event::MouseLeave { .. } => {
                self.skip_armed = false;
                self.base.set_pressed(false);
            }
            // Escape skips only when the screen is skippable: a splash that cannot
            // be dismissed must not quietly disappear on a stray key press.
            Event::KeyPress { key: key_codes::ESCAPE, modifiers: _ } if self.skippable => {
                self.skipped.emit(self.title.clone());
            }
            // Other events are not relevant for this widget
            _ => {}
        }
    }
}

impl Draw for SplashScreen {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();

        // Chrome colours resolve explicit style first, then the theme's resolved style for
        // this control, and only then a literal. The theme step is what makes an appearance
        // switch visible; the panel, the progress bar and the skip affordance used to be
        // hardcoded literals, so light and dark rendered identically.
        //
        // The theme reads take and release the global manager's lock internally, so no
        // guard is held across the draw (the mutex is not re-entrant).
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("splash_screen");
        let surface = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::rgb(28, 34, 45));
        // The splash panel is a `Surface`-role control, and `Surface` resolves to the
        // window's own fill — which would leave the panel indistinguishable from the frame
        // behind it. A resolved surface equal to the theme's background is therefore
        // re-derived one step toward the ink, the same distinction `Colors::input_background`
        // draws for a field.
        // One cached palette read supplies both the window fill and the accent (G-A01).
        let palette = crate::style::palette_shared();
        let themed_background = palette.as_ref().map(|colors| colors.background);
        let surface = match themed_background {
            Some(window_fill) if surface == window_fill => {
                let ink = style
                    .text_color
                    .or_else(|| theme.as_ref().and_then(|t| t.text_color))
                    .unwrap_or(Color::rgb(238, 242, 248));
                window_fill.blend(&ink, 0.08)
            }
            _ => surface,
        };
        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::rgb(238, 242, 248));
        let border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .unwrap_or_else(|| surface.blend(&ink, 0.3));
        // The accent is the theme's `primary`: the hue a theme is expected to vary most, so
        // the logo block and the completed portion of the bar follow the appearance.
        let accent =
            palette.as_ref().map(|colors| colors.primary).unwrap_or(Color::rgb(66, 133, 214));
        // The subtitle and the unfilled track are dimmer than the ink but still readable on
        // the surface, so they are derived from it rather than being two more literals.
        let muted_ink = ink.blend(&surface, 0.4);
        let track = surface.blend(&ink, 0.16);

        // ── The fade ──
        //
        // One value applied to every colour this control paints, at the single point where they are
        // all in hand. Scaling each `fill_*` call instead would be eight places to remember and seven
        // ways to leave a part of the screen behind at full strength -- which is what a "fade" that
        // misses the logo or the progress bar looks like. `opacity()` is 1.0 unless a host called
        // `fade_out`, so an unfaded screen multiplies by an identity and is byte-identical.
        let opacity = self.opacity.value();
        if opacity <= 0.0 {
            // Fully faded: nothing left to paint. Stated as an early return rather than as
            // multiply-by-zero on each colour, because a zero-alpha plane is still an element in the
            // document and the census reads elements.
            return;
        }
        let fade = |color: Color| -> Color {
            if opacity >= 1.0 {
                color
            } else {
                color.with_alpha((color.a as f32 * opacity) as u8)
            }
        };
        let surface = fade(surface);
        let ink = fade(ink);
        let border = fade(border);
        let accent = fade(accent);
        let muted_ink = fade(muted_ink);
        let track = fade(track);

        context.face_with_gradient_corners(
            rect,
            surface,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );

        let centre_x = rect.x + (rect.width / 2) as i32;

        // The stack (logo, title, subtitle) is centred as a whole, and the logo is only
        // drawn when there is room for it **plus** the text that follows.
        //
        // The logo used to be placed at `text_y - logo - 16` while `text_y` was itself
        // derived from the box's centre, so at the sizes this control is actually given the
        // logo started at `y = -20` — above its own top edge, and in the SVG snapshot above
        // the picture. It was not merely misplaced: the text that the logo was supposed to
        // sit above was pushed to the middle of the box regardless, so an empty frame would
        // have looked *correct* while the logo was the only thing out of place.
        let logo = 48.min(rect.width).min(rect.height / 3);
        let logo_band = if logo >= 16 { logo as i32 + SECTION_GAP } else { 0 };
        let text_block = TITLE_GAP as i32 + if self.subtitle.is_empty() { 0 } else { BODY_GAP };
        // The progress bar is anchored to the bottom edge (`bar_rect`), so the centred stack has to
        // end above it. Without this reservation a screen that carries both a subtitle and progress
        // painted the subtitle *through* the bar at the sizes this control is given — visible only
        // once a sample supplied both (the empty sample had neither).
        let bar_band = if self.bar_rect().is_some() {
            BAR_HEIGHT as i32 + BAR_MARGIN as i32 + SECTION_GAP
        } else {
            0
        };
        let stack_top =
            rect.y + ((rect.height as i32 - logo_band - text_block - bar_band) / 2).max(0);
        let text_y = stack_top + logo_band;

        if logo_band > 0 {
            let logo_rect = Rect::new(centre_x - logo as i32 / 2, stack_top, logo, logo);
            // A caller-supplied brand mark replaces the accent block (OV-03); without one the
            // historical block is painted untouched.
            match self.logo {
                Some(source) => {
                    if let Err(error) =
                        crate::widget::paint_icon(context, source.into(), logo_rect, accent)
                    {
                        log::warn!("splash logo could not be painted: {error:?}");
                    }
                }
                None => context.fill_rect(logo_rect, accent),
            }
        }

        context.draw_text(
            Point::new(centre_x, text_y),
            &self.title,
            effective_font(style),
            ink,
            HorizontalAlignment::Center,
        );

        if !self.subtitle.is_empty() {
            context.draw_text(
                Point::new(centre_x, text_y + BODY_GAP),
                &self.subtitle,
                effective_font(style),
                muted_ink,
                HorizontalAlignment::Center,
            );
        }

        if let (Some(bar), Some(progress)) = (self.bar_rect(), self.progress) {
            context.fill_rect(bar, track);
            let filled = (bar.width as f32 * progress).round() as u32;
            if filled > 0 {
                context
                    .fill_rect(Rect::new(bar.x, bar.y, filled.min(bar.width), bar.height), accent);
            }
        }

        // The skip affordance's label is centred vertically by its own glyph box: the
        // renderer's origin is the glyph's top-left, so half the font height is the right
        // offset — `(height + 12) / 2` assumed a 12 px baseline convention the renderer does
        // not use, which pushed the label below the button.
        if let Some(skip) = self.skip_rect() {
            context.draw_rect(skip, border);
            let skip_font = effective_font(style);
            let label = self.skip_text.as_str();
            let label_height =
                crate::widget::base_widgets::measure_cache::measure_text(context, label, skip_font)
                    .height as i32;
            context.draw_text(
                Point::new(
                    skip.x + skip.width as i32 / 2,
                    skip.y + (skip.height as i32 - label_height) / 2,
                ),
                label,
                skip_font,
                muted_ink,
                HorizontalAlignment::Center,
            );
        }

        // The screen paints no interaction state of its own, so the shared layers are what answer
        // the pointer and a disabled control (W5-04, W5-03).
        self.base.paint_hover_wash(context, rect);
        self.base.paint_disabled_veil(context, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn screen(width: u32, height: u32) -> SplashScreen {
        SplashScreen::new(Rect::new(0, 0, width, height), "Booting")
    }

    #[test]
    fn new_screen_is_indeterminate() {
        let splash = screen(320, 240);
        assert_eq!(splash.progress(), None);
        assert_eq!(splash.bar_rect(), None, "no progress means no bar is reserved");
    }

    #[test]
    fn setting_progress_draws_a_bar_and_clamps() {
        let mut splash = screen(320, 240);
        splash.set_progress(Some(0.5));
        assert_eq!(splash.progress(), Some(0.5));
        assert!(splash.bar_rect().is_some(), "a determinate screen reserves the bar");

        splash.set_progress(Some(4.0));
        assert_eq!(splash.progress(), Some(1.0), "over-unity progress clamps");
        splash.set_progress(Some(-2.0));
        assert_eq!(splash.progress(), Some(0.0), "negative progress clamps");
    }

    #[test]
    fn nan_progress_is_treated_as_zero_not_as_an_arbitrary_end() {
        let mut splash = screen(320, 240);
        splash.set_progress(Some(f32::NAN));
        assert_eq!(splash.progress(), Some(0.0));
    }

    #[test]
    fn progress_can_return_to_indeterminate() {
        let mut splash = screen(320, 240);
        splash.set_progress(Some(0.75));
        splash.set_progress(None);
        assert_eq!(splash.progress(), None);
        assert_eq!(splash.bar_rect(), None);
    }

    #[test]
    fn finish_emits_with_the_title_and_does_not_hide() {
        let mut splash = screen(320, 240);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        splash.finished.connect(move |title| {
            sink.lock().expect("signal sink poisoned").push(title.as_ref().clone());
        });

        splash.finish();
        assert_eq!(seen.lock().expect("lock").as_slice(), ["Booting"]);
        assert!(splash.base.is_visible(), "finishing must not hide the control itself");
    }

    /// `fade_out` fades the screen, and a screen that was never asked to is untouched.
    ///
    /// # The defect this pins
    ///
    /// The control had no way to express a fade at all. `finish` announced that initialisation was
    /// done and left the dismissal to the host -- which is right -- but "fade it out" was one of the
    /// three policies a host might pick and the only one with no spelling, so a host wanting the
    /// smooth exit every platform uses had to reach past this control into the raw opacity channel.
    /// The assertions keep that boundary: a default screen paints at full strength (**the first half
    /// is what makes this a test of an opt-in feature rather than of a global dimming**), and a faded
    /// one paints less -- at each step, not just at the end.
    #[test]
    fn fade_out_diminishes_the_screen_and_a_default_one_is_untouched() {
        use crate::widget::svg::render_to_svg;
        let _theme_guard = crate::style::theme_test_guard();

        // A screen that was never asked to fade is fully opaque and owes no frames.
        let mut fresh = screen(320, 240);
        assert_eq!(fresh.opacity(), 1.0, "a fresh splash is fully present");
        assert!(!fresh.is_animating(), "and owes no frames");
        let full = render_to_svg(&mut fresh);
        assert!(full.contains("rgba("), "a fresh screen paints its panel: {full}");

        // A faded one: the same geometry, less opacity.
        let mut fading = screen(320, 240);
        let untouched = render_to_svg(&mut fading);
        fading.fade_out();
        assert!(fading.is_animating(), "fading owes frames");
        assert!(fading.tick(30), "still fading after one step");
        let mid = fading.opacity();
        assert!(mid > 0.0 && mid < 1.0, "it passes through an interior value (got {mid})");
        let dimmed = render_to_svg(&mut fading);
        assert_ne!(dimmed, untouched, "a fading screen must not paint the same picture");

        // And it settles gone, painting **nothing of its own**. The renderer always emits the canvas
        // fill, so "paints nothing" is asserted against what a control with no panel produces -- a
        // stricter spelling than "no colour follows", which a transparent-but-present panel passes.
        while fading.tick(1000) {}
        assert_eq!(fading.opacity(), 0.0, "and settles fully faded");
        assert!(!fading.is_animating(), "owing no further frames");
        let gone = render_to_svg(&mut fading);
        // The gap between the partial and the settled frame is the assertion: the fade kept
        // progressing after the mid-step sample rather than stalling at a dim panel. The canvas fill
        // the renderer always emits is why this is stated as "fewer lines than the mid frame" and not
        // as "no colour at all" -- the latter is satisfied by a transparent panel, which is the very
        // thing the early return exists to avoid emitting.
        assert!(
            gone.lines().count() < dimmed.lines().count(),
            "the fade must keep going after the mid step, so the settled frame paints less:\n\
             mid={dimmed}\ngone={gone}"
        );
        assert!(
            gone.lines().count() < full.lines().count(),
            "and less than the unfaded screen:\nfull={full}\ngone={gone}"
        );
    }

    /// A second `fade_out` after the driver settled at zero still reports completion.
    ///
    /// `fade_out` latched `fade_pending`, but `is_animating()` ignored it: with the opacity
    /// driver already at its end the frame bus never called `tick`, so `fade_out_finished` never
    /// fired and `fade_pending` / `hide_when_faded` stayed latched.
    #[test]
    fn a_fade_out_after_a_settled_fade_still_reports_completion() {
        let mut splash = screen(320, 240);
        splash.fade_out();
        while splash.tick(1000) {}
        assert_eq!(splash.opacity(), 0.0);

        let seen = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&seen);
        splash.fade_out_finished.connect(move || {
            *sink.lock().expect("lock") += 1;
        });

        splash.fade_out();
        assert!(splash.is_animating(), "the pending completion owes a frame");
        assert!(!splash.tick(16), "the settle frame completes and stops");
        assert_eq!(*seen.lock().expect("lock"), 1, "the completion is reported");
        assert!(!splash.is_animating(), "and nothing is left latched");
    }

    #[test]
    fn skip_is_off_by_default_and_escape_does_nothing() {
        let mut splash = screen(320, 240);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        splash.skipped.connect(move |title| {
            sink.lock().expect("signal sink poisoned").push(title.as_ref().clone());
        });

        assert!(!splash.is_skippable());
        assert!(splash.skip_rect().is_none(), "no affordance is reserved when unskippable");
        splash.handle_event(&Event::KeyPress { key: 27, modifiers: 0 });
        assert!(seen.lock().expect("lock").is_empty(), "Escape must not skip");

        splash.set_skippable(true);
        splash.handle_event(&Event::KeyPress { key: 27, modifiers: 0 });
        assert_eq!(seen.lock().expect("lock").as_slice(), ["Booting"]);
    }

    #[test]
    fn clicking_the_skip_area_emits_but_clicking_elsewhere_does_not() {
        let mut splash = screen(400, 300);
        splash.set_skippable(true);
        let skip = splash.skip_rect().expect("skippable screens reserve the area");

        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        splash.skipped.connect(move |title| {
            sink.lock().expect("signal sink poisoned").push(title.as_ref().clone());
        });

        splash.handle_event(&Event::MousePress {
            pos: Point::new(skip.x + skip.width as i32 / 2, skip.y + skip.height as i32 / 2),
            button: 1,
            modifiers: 0,
        });
        assert!(seen.lock().expect("lock").is_empty(), "a press alone must not commit");
        splash.handle_event(&Event::MouseRelease {
            pos: Point::new(skip.x + skip.width as i32 / 2, skip.y + skip.height as i32 / 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(seen.lock().expect("lock").as_slice(), ["Booting"]);

        splash.handle_event(&Event::MousePress { pos: Point::new(5, 5), button: 1, modifiers: 0 });
        splash.handle_event(&Event::MouseRelease {
            pos: Point::new(5, 5),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(seen.lock().expect("lock").len(), 1, "a click away from Skip is ignored");
    }

    /// A press on Skip that is released elsewhere is cancelled (OV-001).
    #[test]
    fn a_skip_press_released_outside_does_not_emit() {
        let mut splash = screen(400, 300);
        splash.set_skippable(true);
        let skip = splash.skip_rect().expect("skippable screens reserve the area");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        splash.skipped.connect(move |title| {
            sink.lock().expect("signal sink poisoned").push(title.as_ref().clone());
        });

        splash.handle_event(&Event::MousePress {
            pos: Point::new(skip.x + 2, skip.y + 2),
            button: 1,
            modifiers: 0,
        });
        splash.handle_event(&Event::MouseRelease {
            pos: Point::new(5, 5),
            button: 1,
            modifiers: 0,
        });
        assert!(
            seen.lock().expect("lock").is_empty(),
            "a release away from the affordance cancels the skip"
        );
    }

    /// The skip label is a settable property whose default is the historical string (OV-010).
    #[test]
    fn the_skip_label_is_settable() {
        let mut splash = screen(400, 300);
        assert_eq!(splash.skip_text(), "Skip");
        splash.set_skip_text("Continue");
        assert_eq!(splash.skip_text(), "Continue");
    }

    #[test]
    fn properties_round_trip_through_the_contract() {
        let mut splash = screen(320, 240);

        assert!(splash.set("title", CapabilityValue::String("Init".to_string())).is_ok());
        assert_eq!(splash.get("title").expect("readable"), CapabilityValue::String("Init".into()));

        assert!(splash.set("subtitle", CapabilityValue::String("loading".to_string())).is_ok());
        assert_eq!(splash.subtitle(), "loading");

        assert!(splash.set("progress", CapabilityValue::Float(0.25)).is_ok());
        assert_eq!(splash.get("progress").expect("readable"), CapabilityValue::Float(0.25));

        assert!(splash.set("progress", CapabilityValue::Null).is_ok());
        assert_eq!(splash.get("progress").expect("readable"), CapabilityValue::Null);

        assert!(splash.set("skippable", CapabilityValue::Bool(true)).is_ok());
        assert!(splash.is_skippable());
    }

    #[test]
    fn a_mismatched_value_kind_is_refused_rather_than_coerced() {
        let mut splash = screen(320, 240);
        assert_eq!(
            splash.set("title", CapabilityValue::Bool(true)),
            Err(CapabilityAccessError::TypeMismatch)
        );
        assert_eq!(
            splash.set("skippable", CapabilityValue::String("yes".to_string())),
            Err(CapabilityAccessError::TypeMismatch)
        );
    }

    #[test]
    fn the_declared_property_names_match_what_the_contract_answers() {
        let splash = screen(320, 240);
        for name in splash.property_names() {
            assert!(
                splash.get(name).is_ok(),
                "{name} is declared but the contract refuses to read it"
            );
        }
    }

    #[test]
    fn auto_hide_finishes_fades_and_removes_the_screen() {
        let mut splash = screen(320, 240);
        splash.set_auto_hide_on_finish(true);
        assert!(splash.auto_hide_on_finish());
        let done = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&done);
        splash.fade_out_finished.connect(move || {
            *sink.lock().expect("lock") += 1;
        });
        splash.finish();
        assert!(splash.base.is_visible(), "the screen stays up while the fade runs");
        while splash.tick(1000) {}
        assert_eq!(*done.lock().expect("lock"), 1, "the fade reports its completion");
        assert!(!splash.base.is_visible(), "auto-hide removes the screen after the fade");
        // A second finish is an independent run and reports exactly one more completion.
        splash.finish();
        while splash.tick(1000) {}
        assert_eq!(*done.lock().expect("lock"), 2);
    }

    #[test]
    fn dismiss_is_the_whole_exit_in_one_call() {
        let mut splash = screen(320, 240);
        let finished = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&finished);
        splash.finished.connect(move |_| {
            *sink.lock().expect("lock") += 1;
        });
        splash.dismiss();
        assert_eq!(*finished.lock().expect("lock"), 1, "dismiss also announces completion");
        while splash.tick(1000) {}
        assert!(!splash.base.is_visible(), "and removes the screen once the fade settles");
    }

    #[test]
    fn a_minimum_display_time_defers_finish() {
        let mut splash = screen(320, 240);
        splash.set_min_display_ms(100);
        assert_eq!(splash.min_display_ms(), 100);
        let done = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&done);
        splash.finished.connect(move |_| {
            *sink.lock().expect("lock") += 1;
        });
        splash.finish();
        assert_eq!(*done.lock().expect("lock"), 0, "the screen has only just appeared");
        assert!(splash.tick(50), "a pending finish keeps the frame bus alive");
        assert_eq!(*done.lock().expect("lock"), 0);
        splash.tick(50);
        assert_eq!(*done.lock().expect("lock"), 1, "the threshold releases the announcement");
    }

    #[test]
    fn a_logo_can_replace_the_accent_block() {
        let mut splash = screen(320, 240);
        assert_eq!(splash.logo(), None);
        splash.set_logo(Some(IconSource::Builtin(crate::widget::IconName::Home)));
        assert_eq!(splash.logo(), Some(IconSource::Builtin(crate::widget::IconName::Home)));
        splash.set_logo(None);
        assert_eq!(splash.logo(), None);
    }
}
