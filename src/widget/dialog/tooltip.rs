// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Tooltip widget — a popup label that appears on hover for context info.
//!
//! The Tooltip widget displays a short text label near a target widget when the
//! pointer hovers over it. It supports configurable show/hide delays, custom colors,
//! padding, and maximum width. Tooltips are rendered as rounded rectangles with
//! semi-transparent dark backgrounds and white text.

use crate::core::HorizontalAlignment;
use crate::core::ObjectId;
use crate::core::{Color, Font, Rect, Size};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::style::animation::{MotionSlot, PropertyDriver};
use crate::widget::capability::coercion::{expect_bool, expect_string};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::metrics::{dimensions, ControlMetrics};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// Default delay (ms) before the tooltip appears after mouse enters the target.
const DEFAULT_SHOW_DELAY_MS: u64 = 500;
/// Default delay (ms) before the tooltip hides after mouse leaves the target.
const DEFAULT_HIDE_DELAY_MS: u64 = 200;
/// Default padding inside the tooltip (pixels).
const DEFAULT_PADDING: i32 = 6;
/// Default font size for tooltip text.
const DEFAULT_FONT_SIZE: f32 = 12.0;
/// Default maximum width of the tooltip before text wraps.
const DEFAULT_MAX_WIDTH: u32 = 300;
/// Default background colour, used as the last resort behind [`Tooltip`]'s own
/// `background_color` field when neither an explicit style nor the theme resolves one.
const DEFAULT_BG_COLOR: Color = Color::rgba(40, 40, 40, 220);
/// Default text colour, the counterpart of [`DEFAULT_BG_COLOR`].
const DEFAULT_TEXT_COLOR: Color = Color::WHITE;
/// Timer id used for show-delay scheduling.
const TIMER_SHOW_ID: u32 = 1;
/// Timer id used for hide-delay scheduling.
const TIMER_HIDE_ID: u32 = 2;

/// One run of rich text inside a tooltip bubble.
///
/// A plain tooltip has one run — the whole label in one colour. A caller that wants a
/// highlighted fragment (a shortcut, a warning, a unit) installs several runs through
/// [`Tooltip::set_spans`], each with its own colour and weight. The runs are laid out on one
/// line in order, so the bubble is still a tooltip rather than a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooltipSpan {
    /// The text this run contributes.
    pub text: String,
    /// The colour overrides the bubble's resolved ink when set.
    pub color: Option<Color>,
    /// Whether the run is painted in the bubble font's bold face.
    pub bold: bool,
}

impl TooltipSpan {
    /// Creates a plain run in the bubble's own ink and weight.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), color: None, bold: false }
    }

    /// Sets the run's colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets the run's weight.
    pub fn with_bold(mut self, bold: bool) -> Self {
        self.bold = bold;
        self
    }
}

/// The inputs that decide how a tooltip label wraps.
#[derive(PartialEq, Eq)]
struct TooltipWrapKey {
    text_hash: u64,
    family_hash: u64,
    size_bits: u32,
    weight: u16,
    bold: bool,
    italic: bool,
    /// Tracking and word spacing change where a line breaks, so they are part of the key.
    letter_spacing_bits: u32,
    word_spacing_bits: u32,
    available: u32,
    wrap: bool,
}

/// The last wrap result, so a still frame does no measuring or allocation.
struct TooltipWrapCache {
    key: TooltipWrapKey,
    lines: Rc<Vec<String>>,
    width: u32,
}

/// One styled run on a laid-out tooltip line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RichRun {
    text: String,
    color: Option<Color>,
    bold: bool,
}

/// The rich runs laid out into lines, with the widest line's advance.
struct RichLines {
    /// One entry per painted line; a line is one or more runs left to right.
    lines: Vec<Vec<RichRun>>,
    /// The widest line's advance, which is the card's content width.
    width: u32,
    /// Whether this is the historical single line (wrapping off).
    single_line: bool,
}

/// Cached rich layout keyed by the runs, the resolved font and the wrap surface.
///
/// A rich tooltip measured every run twice per frame — once for the card width and once while
/// painting — and repeated both on every frame that changed no text. The layout is a function
/// of the runs and the resolved font, so it is derived once per revision (G-P10).
struct RichLinesCache {
    key: u64,
    lines: Rc<RichLines>,
}

/// Appends `text` to `line`, merging with the previous run when the style is identical.
///
/// Merging is not cosmetic: the word breaker emits a space run and a word run separately, and
/// keeping them apart would double the paint calls for a single span. Two runs with the same
/// colour and weight are one run by definition.
fn push_rich_run(line: &mut Vec<RichRun>, text: &str, color: Option<Color>, bold: bool) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = line.last_mut() {
        if last.color == color && last.bold == bold {
            last.text.push_str(text);
            return;
        }
    }
    line.push(RichRun { text: text.to_string(), color, bold });
}

/// Tooltip widget — a popup label attached to a target widget.
///
/// The tooltip appears when the pointer hovers over the target widget and
/// disappears after the pointer leaves. Both delays are configurable.
pub struct Tooltip {
    base: BaseWidget,
    text: String,
    target_widget: Option<ObjectId>,
    show_delay: u64,
    hide_delay: u64,
    visible: bool,
    background_color: Color,
    text_color: Color,
    padding: i32,
    font_size: f32,
    max_width: u32,
    /// Rich-text runs painted instead of the single `text` label when non-empty.
    spans: Vec<TooltipSpan>,
    /// Whether the label wraps at the bubble's maximum width instead of eliding.
    wrap: bool,
    /// The rectangle the bubble is positioned against, when one was supplied.
    anchor: Option<Rect>,
    /// Tracks whether the pointer is currently hovering over the target area.
    hovering: bool,
    /// What the bubble is fading towards: `1.0` shown, `0.0` hidden.
    ///
    /// # Why the fade is a field and not a fourth boolean
    ///
    /// A tooltip is the canonical *delayed* control: it waits out the show delay, appears,
    /// and — the part a reader actually notices — lingers after the pointer leaves so it can
    /// be read. It used to switch on and off across two `Event::Timer` ids, which made both
    /// the fade and the two delays a function of how often the host sent those events
    /// instead of a function of time. `fade` is driven by [`Tooltip::tick`] from `delta_ms`,
    /// and the delays are elapsed-time counters on the same clock — so the 450 ms a tooltip
    /// stays readable is 450 ms on every host, and `tick` is what the frame bus owns.
    fade: PropertyDriver,
    /// Milliseconds the pointer has rested on the target while a show is pending.
    show_elapsed_ms: u64,
    /// Milliseconds the pointer has been away while a hide is pending.
    hide_elapsed_ms: u64,
    /// Tracks whether a show delay is counting down.
    show_pending: bool,
    /// Tracks whether a hide delay is counting down.
    hide_pending: bool,
    /// Wrapped label cache keyed by text, font identity and available width (M-11).
    wrap_cache: RefCell<Option<TooltipWrapCache>>,
    /// Rich-run layout cache keyed by the runs, the resolved font and the wrap surface (G-P10).
    rich_cache: RefCell<Option<RichLinesCache>>,
}

impl Tooltip {
    /// Creates a new Tooltip widget with the given text and geometry.
    ///
    /// The tooltip starts hidden with default show/hide delays, default
    /// semi-transparent dark background, white text, 6px padding, 12px font
    /// size, and 300px max width. No target widget is set initially.
    pub fn new(text: &str, geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Tooltip, geometry, "Tooltip"),
            text: text.to_string(),
            target_widget: None,
            show_delay: DEFAULT_SHOW_DELAY_MS,
            hide_delay: DEFAULT_HIDE_DELAY_MS,
            visible: false,
            background_color: DEFAULT_BG_COLOR,
            text_color: DEFAULT_TEXT_COLOR,
            padding: DEFAULT_PADDING,
            font_size: DEFAULT_FONT_SIZE,
            max_width: DEFAULT_MAX_WIDTH,
            spans: Vec::new(),
            wrap: false,
            anchor: None,
            hovering: false,
            fade: PropertyDriver::at(0.0, MotionSlot::Fast),
            show_elapsed_ms: 0,
            hide_elapsed_ms: 0,
            show_pending: false,
            hide_pending: false,
            wrap_cache: RefCell::new(None),
            rich_cache: RefCell::new(None),
        }
    }

    /// Sets the tooltip text content.
    ///
    /// A same-value write is a no-op: the string is the tooltip's whole payload (WDGT-12).
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.text == text {
            return;
        }
        self.text = text;
        self.base.request_redraw();
    }

    /// Returns the tooltip text content.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the rich-text runs, empty when the tooltip paints its plain label.
    pub fn spans(&self) -> &[TooltipSpan] {
        &self.spans
    }

    /// Installs rich-text runs, replacing the plain label while they are present.
    ///
    /// An empty vector restores the plain label. A run whose `color` is unset uses the bubble's
    /// resolved ink, and a bold run uses the bubble font's bold face. Wrapping and rich runs are
    /// **orthogonal** (DLG-010): with [`Tooltip::set_wrap`] off the runs are painted on one line
    /// in order, exactly as before; with it on the runs break at spaces and explicit newlines
    /// through the same line-breaking surface the plain label uses, and each run keeps its own
    /// colour and weight on every line.
    pub fn set_spans(&mut self, spans: Vec<TooltipSpan>) {
        if self.spans == spans {
            return;
        }
        self.spans = spans;
        self.base.request_redraw();
    }

    /// Removes the rich-text runs, restoring the plain label.
    pub fn clear_spans(&mut self) {
        if self.spans.is_empty() {
            return;
        }
        self.spans.clear();
        self.base.request_redraw();
    }

    /// Returns whether the label wraps at the bubble's maximum width.
    pub fn wrap(&self) -> bool {
        self.wrap
    }

    /// Enables or disables word wrapping.
    ///
    /// Off by default, which is the single-line elided bubble the control has always
    /// painted. On, the label breaks at spaces (and at explicit newlines) and the bubble
    /// grows a line at a time, up to the caller's `max_width`.
    pub fn set_wrap(&mut self, wrap: bool) {
        if self.wrap == wrap {
            return;
        }
        self.wrap = wrap;
        self.base.request_redraw();
    }

    /// Returns the rectangle the bubble is positioned against, if any.
    pub fn anchor_rect(&self) -> Option<Rect> {
        self.anchor
    }

    /// Positions the bubble against `anchor` instead of centring it in the control.
    ///
    /// The bubble is placed below the anchor, flipped above when there is no room, and
    /// clamped inside the control's own rectangle. This is the "follow the thing the
    /// tooltip describes" placement; without an anchor the bubble stays centred, which is
    /// what keeps the default frame unchanged.
    pub fn set_anchor_rect(&mut self, anchor: Rect) {
        if self.anchor == Some(anchor) {
            return;
        }
        self.anchor = Some(anchor);
        self.base.request_redraw();
    }

    /// Removes the anchor, returning the bubble to its centred placement.
    pub fn clear_anchor(&mut self) {
        if self.anchor.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Immediately shows the tooltip, jumping the fade to its shown end.
    ///
    /// "Immediately" is the contract: a caller that calls `show` wants the bubble now, not a
    /// fade toward it, so the transition is snapped rather than retargeted.
    pub fn show(&mut self) {
        self.show_pending = false;
        self.hide_pending = false;
        self.show_elapsed_ms = 0;
        self.hide_elapsed_ms = 0;
        self.visible = true;
        self.fade.jump_to(1.0);
        self.base.request_redraw();
    }

    /// Immediately hides the tooltip, jumping the fade to its hidden end.
    pub fn hide(&mut self) {
        self.hide_pending = false;
        self.show_pending = false;
        self.show_elapsed_ms = 0;
        self.hide_elapsed_ms = 0;
        self.visible = false;
        self.fade.jump_to(0.0);
        self.base.request_redraw();
    }

    /// How opaque the bubble currently is, in `0.0..=1.0`.
    ///
    /// Exposed so the fade can be asserted without depending on a rendered pixel — the
    /// tooltip's whole timing contract is this one number moving on `tick`.
    pub fn fade_progress(&self) -> f32 {
        self.fade.value()
    }

    /// Advances the tooltip's delays and fade by `delta_ms`.
    ///
    /// # What this single entry point replaces
    ///
    /// Two `Event::Timer` ids used to do this work: one fired the pending show, one the
    /// pending hide, and neither carried a duration — so the elapsed time was whatever the
    /// host's timer interval happened to be, and the fade had no intermediate states at all.
    /// Here the show/hide delays are elapsed counters and the fade is a `PropertyDriver`, both
    /// stepped from the same `delta_ms` the frame bus hands every animation in the crate.
    pub fn tick(&mut self, delta_ms: u32) -> bool {
        let mut owes_frame = false;
        if self.show_pending {
            self.show_elapsed_ms = self.show_elapsed_ms.saturating_add(u64::from(delta_ms));
            if self.show_elapsed_ms >= self.show_delay {
                // A delayed show is a *fade in*, not a snap: `visible` flips so the bubble is
                // on the painted path, and the transition carries it up from transparent.
                self.show_pending = false;
                self.visible = true;
            }
            // The countdown itself wants frames even before the bubble is visible, or the
            // delay would only elapse while something else happened to repaint.
            owes_frame = true;
        }
        if self.hide_pending {
            self.hide_elapsed_ms = self.hide_elapsed_ms.saturating_add(u64::from(delta_ms));
            if self.hide_elapsed_ms >= self.hide_delay {
                self.hide_pending = false;
                self.visible = false;
            }
            owes_frame = true;
        }
        // The target is the shown state while visible, the hidden state otherwise; a `show`
        // that has not yet elapsed leaves `visible` false, so the bubble stays faded out
        // until the delay is up — which is what makes the delay *and* the fade one mechanism.
        let target = if self.visible { 1.0 } else { 0.0 };
        self.fade.set_target(target);
        if self.fade.tick(delta_ms) {
            owes_frame = true;
        }
        if owes_frame {
            self.request_frame_repaint(Some(self.damage_bounds()));
        }
        owes_frame
    }

    /// Submits one animated frame as damage bounded by the painted box plus the shared
    /// margin, so an animation tick does not bump the global structure generation.
    ///
    /// `bounds` is supplied by [`Self::tick`], because the animation sweep calls `tick`
    /// while it holds the widget registry; passing the rectangle keeps that path from
    /// asking the runtime to read the geometry back. A control that is unmounted falls
    /// back to [`BaseWidget::request_redraw`], which keeps the redraw signal contract for
    /// host-owned controls.
    fn request_frame_repaint(&self, bounds: Option<Rect>) {
        let _ = bounds;
        #[cfg(not(alloc_frugal))]
        {
            if let Some(id) = crate::widget::runtime::registry_id_of(self.id()) {
                let narrow = crate::widget::runtime::repaint_mode(id)
                    != crate::widget::runtime::RepaintMode::Full;
                if narrow || bounds.is_none() {
                    let damage = bounds
                        .or_else(|| crate::widget::runtime::painted_box_with_damage_margin(id))
                        .unwrap_or_else(|| self.damage_bounds());
                    crate::widget::runtime::request_repaint_rect(id, damage);
                    // The replaced `request_redraw` emitted this signal; keep it.
                    self.base.redraw_requested.emit();
                    return;
                }
            }
        }
        self.base.request_redraw();
    }

    /// This control's own rectangle grown by the shared damage margin.
    fn damage_bounds(&self) -> Rect {
        let rect = self.geometry();
        let margin = crate::widget::metrics::DAMAGE_MARGIN;
        let offset = margin as i32;
        Rect::new(
            rect.x.saturating_sub(offset),
            rect.y.saturating_sub(offset),
            rect.width.saturating_add(margin).saturating_add(margin),
            rect.height.saturating_add(margin).saturating_add(margin),
        )
    }

    /// Returns whether the tooltip is currently visible.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Reports the tooltip's own shown-state.
    ///
    /// Deliberately distinct from [`Widget::is_visible`], which this widget
    /// overrides to hide `BaseWidget::visible`. The property contract publishes
    /// the inherited `visible` for the control, so the popup state is published
    /// under the `shown` name instead; without this separation the base property
    /// would be unreachable.
    pub fn is_shown(&self) -> bool {
        self.visible
    }

    /// Sets the tooltip's own shown-state, scheduling nothing.
    ///
    /// The counterpart to [`is_shown`](Self::is_shown); it routes through the
    /// existing `show` / `hide` accessors so the pending-timer bookkeeping stays
    /// consistent.
    pub fn set_shown(&mut self, shown: bool) {
        if shown {
            self.show();
        } else {
            self.hide();
        }
    }

    /// Returns the bubble's fill colour.
    ///
    /// The last step of `draw`'s resolution order — explicit style, then the theme, then
    /// this field — so a caller can override the bubble without restyling the whole control.
    pub fn background_color(&self) -> Color {
        self.background_color
    }

    /// Sets the bubble's fill colour and requests a redraw.
    ///
    /// Written straight onto the widget rather than onto its style so it survives the
    /// theme's own application, which would otherwise replace the widget's style record.
    pub fn set_background_color(&mut self, color: Color) {
        if self.background_color == color {
            return;
        }
        self.background_color = color;
        self.base.request_redraw();
    }

    /// Returns the colour the bubble's text is drawn in.
    ///
    /// Read only when the bubble is opaque enough for the default contrast colour to be
    /// unreadable; `draw` otherwise uses the bubble's own contrast colour.
    pub fn text_color(&self) -> Color {
        self.text_color
    }

    /// Sets the colour the bubble's text is drawn in and requests a redraw.
    pub fn set_text_color(&mut self, color: Color) {
        if self.text_color == color {
            return;
        }
        self.text_color = color;
        self.base.request_redraw();
    }

    /// Sets the target widget id that this tooltip is attached to.
    /// The tooltip responds to mouse enter/leave events associated with
    /// this target by scheduling show/hide.
    pub fn set_target(&mut self, target: ObjectId) {
        self.target_widget = Some(target);
    }

    /// Returns the target widget id, if any.
    pub fn target(&self) -> Option<ObjectId> {
        self.target_widget
    }

    /// Sets the show delay in milliseconds.
    /// This is the time the pointer must hover before the tooltip appears.
    pub fn set_show_delay(&mut self, ms: u64) {
        self.show_delay = ms;
    }

    /// Sets the hide delay in milliseconds.
    /// This is the time after the pointer leaves before the tooltip disappears.
    pub fn set_hide_delay(&mut self, ms: u64) {
        self.hide_delay = ms;
    }

    /// Calculates the preferred size of the tooltip based on the text content
    /// and the configured padding.
    ///
    /// # What this estimates, and why it changed
    ///
    /// The width is an estimate from the **character** count, not the byte count. The old
    /// body used `self.text.len()`, which is UTF-8 **bytes**: for ASCII the two happen to
    /// agree, but for a CJK label three characters reported roughly three times their real
    /// width, so a Chinese tooltip reserved far more room than its own `draw` used. The live
    /// long-text path already measures through `context.measure_text`; this stays a cheap
    /// estimate because [`Widget::size_hint`] has no render context, and it is documented as
    /// such rather than presented as a measurement.
    ///
    /// Zero-width characters are ignored by the count where the platform agrees with
    /// `char::is_control`; a control character occupies no ink in any font this crate ships.
    pub fn preferred_size(&self) -> Size {
        if self.text.is_empty() && self.spans.is_empty() {
            return Size::new((self.padding as u32) * 2, (self.padding as u32) * 2 + 16);
        }
        // The hint measures with the **same font the bubble draws with** (D09-STYLE-02): a themed
        // body font, or the caller's own `font_size` when the style names none.
        let font = self.bubble_font();
        // Rich runs are measured as the sum of their glyph counts; the hint has no render
        // context, so this is the same estimate as the plain path, applied per run.
        let glyphs: f32 = if self.spans.is_empty() {
            self.text.chars().filter(|c| !c.is_control()).count() as f32
        } else {
            self.spans
                .iter()
                .map(|span| span.text.chars().filter(|c| !c.is_control()).count() as f32)
                .sum()
        };
        // A proportional face averages a little over half an em; this is the same constant
        // the old estimate used and is the honest resolution of a hint without a context.
        let char_width = font.size() * 0.6;
        let estimated_width = (glyphs * char_width).ceil() as u32;
        let line_height = (font.size() * 1.4).ceil() as u32;

        // The hint's horizontal padding is the one `draw` adds to the painted bubble,
        // `TOOLTIP_PADDING_H` at each end. Using the caller-visible `padding` field here made
        // the hint four pixels narrower than the frame it describes at the default values.
        let width = (estimated_width + dimensions::TOOLTIP_PADDING_H * 2).min(self.max_width);
        // Wrapping is the one mode the hint can state honestly as a count: the label breaks
        // at the width cap, so the height is that many lines. Without wrapping the label is
        // one line and elides, which is what the old fixed height described.
        let height = if self.wrap {
            let line_width = width.saturating_sub(dimensions::TOOLTIP_PADDING_H * 2).max(1);
            let lines = estimated_width.saturating_add(line_width - 1) / line_width;
            line_height.saturating_mul(lines.max(1)).saturating_add((self.padding as u32) * 2)
        } else {
            line_height + (self.padding as u32) * 2
        };
        Size::new(width, height)
    }

    /// The plain wrapped lines this tooltip paints, or `None` when rich runs own the layout.
    ///
    /// `None` is a statement about **which layout is in use**, not "there is no text": the rich
    /// branch paints `rich_lines` and never reads this vector. Returning an `Option` instead of an
    /// empty `Rc<Vec<String>>` removes the placeholder allocation the old `match` made on every
    /// frame a rich tooltip painted (R5-01).
    fn plain_lines(&self, context: &RenderContext, font: &Font) -> Option<Rc<Vec<String>>> {
        if self.spans.is_empty() {
            let label = if self.text.is_empty() { "Tooltip" } else { self.text.as_str() };
            Some(self.wrapped_lines(context, label, font))
        } else {
            None
        }
    }

    /// The lines the plain label is painted on.
    ///
    /// Without wrapping this is the label itself, unchanged. With wrapping the text breaks
    /// at spaces and at explicit newlines, measured against the bubble's content width.
    /// A word longer than the cap is kept whole on its own line and elided by the fitted
    /// draw, rather than being split mid-word.
    fn wrapped_lines(&self, context: &RenderContext, text: &str, font: &Font) -> Rc<Vec<String>> {
        let control_width = self.geometry().width.saturating_sub(dimensions::TOOLTIP_PADDING_H * 2);
        let available =
            if self.wrap { self.max_width.min(control_width).max(1) } else { control_width.max(1) };
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let text_hash = hasher.finish();
        let mut family = DefaultHasher::new();
        font.family().hash(&mut family);
        let key = TooltipWrapKey {
            text_hash,
            family_hash: family.finish(),
            size_bits: font.size().to_bits(),
            weight: font.weight(),
            bold: font.is_bold(),
            italic: font.is_italic(),
            letter_spacing_bits: font.letter_spacing().to_bits(),
            word_spacing_bits: font.word_spacing().to_bits(),
            available,
            wrap: self.wrap,
        };
        if let Some(cache) = self.wrap_cache.borrow().as_ref() {
            if cache.key == key {
                return Rc::clone(&cache.lines);
            }
        }
        let lines = if !self.wrap {
            vec![text.to_string()]
        } else {
            let mut lines: Vec<String> = Vec::new();
            for paragraph in text.split('\n') {
                let mut current = String::new();
                for word in paragraph.split(' ') {
                    let candidate = if current.is_empty() {
                        word.to_string()
                    } else {
                        let mut candidate = current.clone();
                        candidate.push(' ');
                        candidate.push_str(word);
                        candidate
                    };
                    if current.is_empty()
                        || context.measure_text(&candidate, font).width <= available
                    {
                        current = candidate;
                    } else {
                        lines.push(core::mem::take(&mut current));
                        current = word.to_string();
                    }
                }
                lines.push(current);
            }
            if lines.is_empty() {
                lines.push(String::new());
            }
            lines
        };
        let width =
            lines.iter().map(|line| context.measure_text(line, font).width).max().unwrap_or(0);
        let lines = Rc::new(lines);
        *self.wrap_cache.borrow_mut() =
            Some(TooltipWrapCache { key, lines: Rc::clone(&lines), width });
        lines
    }

    /// The rich runs laid out into lines, served from a keyed cache.
    ///
    /// # Why the runs break lines rather than living on one row (DLG-010)
    ///
    /// The two properties used to exclude each other: setting runs painted one line and ignored
    /// `wrap`, and enabling `wrap` with runs set dropped the runs. Rich text is a *style* per
    /// fragment, not a layout mode, so the layout is the same one the plain label takes: split
    /// at explicit newlines, break at spaces when the next word would pass the available width,
    /// and keep every run's colour and weight across every line it lands on.
    ///
    /// The layout is cached against the runs, the resolved font and the wrap surface, so a still
    /// frame measures nothing.
    fn rich_lines(&self, context: &RenderContext, font: &Font) -> Rc<RichLines> {
        let control_width = self.geometry().width.saturating_sub(dimensions::TOOLTIP_PADDING_H * 2);
        let available =
            if self.wrap { self.max_width.min(control_width).max(1) } else { control_width.max(1) };
        let mut hasher = DefaultHasher::new();
        font.family().hash(&mut hasher);
        font.size().to_bits().hash(&mut hasher);
        font.weight().hash(&mut hasher);
        font.is_bold().hash(&mut hasher);
        font.is_italic().hash(&mut hasher);
        font.letter_spacing().to_bits().hash(&mut hasher);
        font.word_spacing().to_bits().hash(&mut hasher);
        self.wrap.hash(&mut hasher);
        available.hash(&mut hasher);
        for span in &self.spans {
            span.text.hash(&mut hasher);
            span.color.hash(&mut hasher);
            span.bold.hash(&mut hasher);
        }
        let key = hasher.finish();
        if let Some(cache) = self.rich_cache.borrow().as_ref() {
            if cache.key == key {
                return Rc::clone(&cache.lines);
            }
        }
        let lines = if self.wrap {
            self.wrap_rich_runs(context, font, available)
        } else {
            let runs: Vec<RichRun> = self
                .spans
                .iter()
                .filter(|span| !span.text.is_empty())
                .map(|span| RichRun { text: span.text.clone(), color: span.color, bold: span.bold })
                .collect();
            // One line, preserving the inner spaces of each run exactly as the single-line path
            // always did.
            let width = runs
                .iter()
                .map(|run| context.measure_text(&run.text, &font.with_bold(run.bold)).width)
                .fold(0u32, u32::saturating_add);
            RichLines {
                lines: if runs.is_empty() { Vec::new() } else { vec![runs] },
                width,
                single_line: true,
            }
        };
        let lines = Rc::new(lines);
        *self.rich_cache.borrow_mut() = Some(RichLinesCache { key, lines: Rc::clone(&lines) });
        lines
    }

    /// Breaks the rich runs at explicit newlines and at spaces that would overflow `available`.
    fn wrap_rich_runs(&self, context: &RenderContext, font: &Font, available: u32) -> RichLines {
        let space = context.measure_text(" ", font).width.max(1);
        let mut lines: Vec<Vec<RichRun>> = Vec::new();
        let mut current: Vec<RichRun> = Vec::new();
        let mut current_width: u32 = 0;

        for span in &self.spans {
            let span_font = font.with_bold(span.bold);
            for (paragraph_index, paragraph) in span.text.split('\n').enumerate() {
                if paragraph_index > 0 {
                    // An explicit newline ends the line even when it is empty.
                    lines.push(core::mem::take(&mut current));
                    current_width = 0;
                }
                for word in paragraph.split(' ').filter(|word| !word.is_empty()) {
                    let word_width = context.measure_text(word, &span_font).width;
                    let gap = if current_width == 0 { 0 } else { space };
                    if current_width > 0 && current_width + gap + word_width > available {
                        lines.push(core::mem::take(&mut current));
                        current_width = 0;
                    }
                    if current_width > 0 {
                        push_rich_run(&mut current, " ", span.color, span.bold);
                        current_width = current_width.saturating_add(space);
                    }
                    push_rich_run(&mut current, word, span.color, span.bold);
                    current_width = current_width.saturating_add(word_width);
                }
            }
        }
        lines.push(current);

        let width = lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|run| context.measure_text(&run.text, &font.with_bold(run.bold)).width)
                    .fold(0u32, u32::saturating_add)
            })
            .max()
            .unwrap_or(0);
        RichLines { lines, width, single_line: false }
    }

    /// The bubble rectangle for a bubble of `size`.
    ///
    /// Centred in the control unless an anchor was supplied, in which case it sits below
    /// the anchor, flips above when that would leave the control, and is clamped inside it.
    fn bubble_rect(&self, rect: Rect, size: Size) -> Rect {
        let Some(anchor) = self.anchor else {
            return ControlMetrics::center_in(rect, size);
        };
        const GAP: i32 = 6;
        let max_x = (rect.x + rect.width as i32 - size.width as i32).max(rect.x);
        let max_y = (rect.y + rect.height as i32 - size.height as i32).max(rect.y);
        let x = (anchor.x + anchor.width as i32 / 2 - size.width as i32 / 2).clamp(rect.x, max_x);
        let below = anchor.y + anchor.height as i32 + GAP;
        let above = anchor.y - size.height as i32 - GAP;
        let y = if below + size.height as i32 <= rect.y + rect.height as i32 || above < rect.y {
            below
        } else {
            above
        }
        .clamp(rect.y, max_y);
        Rect::new(x, y, size.width, size.height)
    }

    /// The font the bubble draws its label with: the resolved `style.font` when set, otherwise the
    /// caller-configured `font_size` in the crate's default sans-serif face.
    ///
    /// Named once so `preferred_size` (the hint) and `draw` cannot measure with different fonts
    /// (D09-STYLE-02). The theme body font reaches a tooltip through `style.font`, so a text-scale
    /// preference now enlarges the bubble as well as its ink.
    fn bubble_font(&self) -> Font {
        self.style()
            .font
            .clone()
            .unwrap_or_else(|| Font::simple_interned("sans-serif", self.font_size))
    }
}

impl Widget for Tooltip {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// Disabling the tooltip retires everything it has in flight (WC6-08).
    ///
    /// `handle_event` returns before every arm while disabled, so the disable gate alone only
    /// stopped a *new* `MouseEnter` from arming a countdown. Two states outlived it:
    ///
    /// * an already armed show countdown kept elapsing on `tick` and faded the bubble in over a
    ///   disabled anchor;
    /// * a bubble that was already shown never received the `MouseLeave` that would hide it (the
    ///   gate swallowed it), so `hovering` stayed set and the fade stayed at its shown end.
    ///
    /// Clearing the hover flag and calling [`Tooltip::hide`] — which cancels both countdowns and
    /// jumps the fade to its hidden end — is the same shape `AppBar::set_enabled` uses for a press
    /// that is still armed. The default body is repeated because an override cannot call it.
    fn set_enabled(&mut self, enabled: bool) {
        if self.base.is_enabled() == enabled {
            return;
        }
        if !enabled {
            self.hovering = false;
            self.hide();
        }
        self.base.set_enabled(enabled);
        if !enabled {
            self.base.set_pressed(false);
            self.base.set_grabbed(false);
            self.base.set_hovered(false);
        }
        #[cfg(not(alloc_frugal))]
        if !enabled
            && crate::widget::runtime::focused_widget()
                == crate::widget::runtime::registry_id_of(self.base.id())
        {
            crate::widget::runtime::clear_focus();
        }
        self.set_state_theme_hook();
        self.base.request_redraw();
        #[cfg(not(alloc_frugal))]
        if let Some(id) = crate::widget::runtime::registry_id_of(self.base.id()) {
            crate::widget::a11y_submit::submit_state_changed(id);
        }
    }

    fn size_hint(&self) -> Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::TOOLTIP_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::TOOLTIP_HEIGHT,
        )
    }

    /// One frame of the delays and the fade. The frame bus calls this; nothing else does.
    fn tick(&mut self, delta_ms: u32) -> bool {
        Tooltip::tick(self, delta_ms)
    }

    /// A pending delay or a mid-fade bubble owes frames; one fully shown or hidden does not.
    fn is_animating(&self) -> bool {
        if self.show_pending || self.hide_pending {
            return true;
        }
        // The driver holds the target, so the comparison that used to re-derive it from
        // `visible` here is the driver's own `is_moving` -- one statement of the fact, and the
        // tick path aims at the same one.
        self.fade.is_moving()
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

/// `Tooltip`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_dialog.in.rs` / `access_write_dialog.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before.
///
/// The legacy table served a `visible` arm for this kind, but there is a name
/// collision to resolve: this widget overrides [`Widget::is_visible`] to return its
/// *popup* state, so a `visible` arm here would shadow the shared `visible` that
/// [`base_property_get`] serves — the two would be indistinguishable and the base
/// one unreachable. The popup state is therefore published as `shown`, and bare
/// `visible` keeps meaning what it means for every other control.
impl WidgetProperties for Tooltip {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "text" => Ok(CapabilityValue::String(self.text().to_string())),
            "shown" => Ok(CapabilityValue::Bool(self.is_shown())),
            "wrap" => Ok(CapabilityValue::Bool(self.wrap())),
            "background_color" => Ok(CapabilityValue::Color(self.background_color())),
            "text_color" => Ok(CapabilityValue::Color(self.text_color())),
            "show_delay" => Ok(CapabilityValue::UInt(self.show_delay)),
            "hide_delay" => Ok(CapabilityValue::UInt(self.hide_delay)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "text" => {
                self.set_text(&expect_string(value)?);
                Ok(())
            }
            "shown" => {
                self.set_shown(expect_bool(value)?);
                Ok(())
            }
            "wrap" => {
                self.set_wrap(expect_bool(value)?);
                Ok(())
            }
            "background_color" => {
                let color = match value {
                    CapabilityValue::Color(color) => color,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_background_color(color);
                Ok(())
            }
            "text_color" => {
                let color = match value {
                    CapabilityValue::Color(color) => color,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_text_color(color);
                Ok(())
            }
            "show_delay" => {
                let ms = crate::widget::capability::coercion::expect_usize(value)? as u64;
                self.set_show_delay(ms);
                Ok(())
            }
            "hide_delay" => {
                let ms = crate::widget::capability::coercion::expect_usize(value)? as u64;
                self.set_hide_delay(ms);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "text",
            "shown",
            "wrap",
            "background_color",
            "text_color",
            "show_delay",
            "hide_delay",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `tooltip` publishes.
    ///
    /// `show` and `hide` map onto the widget's real methods and take no payload
    /// (each also cancels any pending timer). `set_text` carries the text the
    /// caller wants shown, so a bare invocation is reported as needing one
    /// rather than being called unknown.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "show" => {
                self.show();
                Ok(())
            }
            "hide" => {
                self.hide();
                Ok(())
            }
            "set_text" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl EventHandler for Tooltip {
    fn handle_event(&mut self, event: &Event) {
        // A disabled tooltip is suspended: entering or leaving its anchor must not open the
        // bubble or start either countdown.
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MouseEnter { pos: _ } => {
                if !self.hovering {
                    self.hovering = true;
                    // Cancel any pending hide and restart the show countdown from zero, so the
                    // delay is measured from *this* entry and not from an earlier one.
                    self.hide_pending = false;
                    self.hide_elapsed_ms = 0;
                    // A zero delay shows at once, which is the same path `tick` would take on
                    // its first frame — stated here so `show_delay == 0` needs no frame to fire.
                    if self.show_delay == 0 {
                        self.show();
                    } else {
                        self.show_elapsed_ms = 0;
                        self.show_pending = true;
                        self.base.request_redraw();
                    }
                }
            }
            Event::MouseLeave { pos: _ } => {
                if self.hovering {
                    self.hovering = false;
                    // Cancel any pending show and restart the hide countdown.
                    self.show_pending = false;
                    self.show_elapsed_ms = 0;
                    if self.hide_delay == 0 {
                        self.hide();
                    } else {
                        self.hide_elapsed_ms = 0;
                        self.hide_pending = true;
                        self.base.request_redraw();
                    }
                }
            }
            // The legacy timer path drives the same `tick` the frame bus does, at a nominal
            // frame's worth of time, so a host that has not moved to the bus sees the tooltip
            // it always did. It is a fallback, not the clock: the delays are measured in
            // milliseconds, not in how often this event arrives.
            Event::Timer { id } => {
                if *id == TIMER_SHOW_ID || *id == TIMER_HIDE_ID {
                    self.tick(16);
                }
            }
            _ => {
                self.base.handle_event(event);
            }
        }
    }
}

impl Draw for Tooltip {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }

        // Chrome colours resolve explicit style first, then the theme's resolved style for
        // this control, and only then a literal. Every colour below used to be a literal —
        // and the whole body used to be skipped unless the tooltip was already showing — so
        // the census reported `ink = 0` *and* no response to a light/dark switch.
        //
        // The theme reads are the cached shared snapshots, so no manager lock is held across
        // the draw (the mutex is not re-entrant).
        let style = self.base.style();
        // One palette-snapshot read supplies both the window fill and the fallback ink; the
        // previous path resolved a separate widget style and then took the manager lock again
        // for the same frame (G-P13).
        let (window_fill, theme_ink) = {
            match crate::style::palette_shared() {
                Some(colors) => (colors.background, Some(colors.foreground)),
                None => (Color::WHITE, None),
            }
        };
        let ink = style.text_color.or(theme_ink).unwrap_or(self.text_color);
        // # Why the inverse surface leads
        //
        // A tooltip is the canonical *inverted* bubble: in a light appearance it is dark, in a
        // dark one it is light. The `Surface` role resolves to `surface_container`, which is
        // one step off the page — close enough in the light preset that a bubble painted in it
        // is hard to tell from the frame behind it (BLUE21 AR3's finding). `inverse_surface`
        // states the relationship directly: it is *deliberately* the far end of the axis, and
        // it is the token a theme author tunes.
        //
        // # The defect this replaces (measured, not inferred)
        //
        // The branch that read `inverse_surface` was guarded by `own != window_fill`, where `own`
        // is `self.background_color` — whose **default is `DEFAULT_BG_COLOR`, not the window
        // fill** (`rgba(40,40,40,220)`). The guard was therefore taken on every default-constructed
        // tooltip and the role below it was unreachable: the bubble painted the same
        // `rgba(40,40,40,0.86)` in the dark appearance *and* the light one, and the light bubble
        // sat on a `rgba(240,240,240)` window at 1.72:1 from it. Measured with
        // `tests/tooltip_paint_probe.rs`, which shows the tooltip and settles the fade:
        //
        //     appearance=Dark   bubble fill=rgba(40,40,40,0.86)
        //     appearance=Light  bubble fill=rgba(40,40,40,0.86)   <- the appearance is ignored
        //
        // That is BLUE21 AR3 exactly, and the fix is the same shape `snackbar` already uses: the
        // role pair leads, the caller's own colour wins over it, and the old arithmetic survives
        // only as the fallback for a theme that predates the roles.
        //
        // # Why the pair, and not just the surface
        //
        // `inverse_surface` names a surface whose ink is `on_inverse_surface`. Reading only the
        // surface and then deriving the ink with `contrast_color()` throws away the second half
        // of what the theme said: a theme that pairs a low-contrast surface with a deliberate
        // ink would be overridden by the derivation, and `contrast_color()` picks black or white
        // — neither of which is a colour a theme author chose.
        let caller_color = style.background_color.filter(|_| !style.theme_derived);
        // The surface and its ink are decided **together**, before the fade: the ink belongs to
        // the colour the theme stated, and the fade is a compositing step applied to the surface
        // afterwards. Deriving the ink from the faded fill would make the label change colour as
        // the bubble fades in, which is not what a fade is.
        let inverse_surface = crate::style::layer_color(crate::style::LayerColor::InverseSurface);
        let (bubble_fill, text_color) = match caller_color {
            // A caller's own colour wins outright. Its ink is derived, because the caller chose
            // only a surface and gave us no ink to honour.
            Some(explicit) => (explicit, explicit.contrast_color()),
            None => match inverse_surface {
                // The theme states the pair, so both halves are honoured as stated.
                Some(surface) => {
                    let ink = crate::style::layer_color(crate::style::LayerColor::OnInverseSurface)
                        .unwrap_or_else(|| surface.contrast_color());
                    (surface, ink)
                }
                // A theme that predates the roles: the old derivation, kept so the control still
                // has an answer. `theme_derived` backgrounds are ignored because the resolved
                // `Surface` role is the too-close-to-the-page value this control must not adopt;
                // `own` is only `DEFAULT_BG_COLOR` here, which is why the guard below reads the
                // **caller's** colour rather than the field.
                None => {
                    let own = self.background_color;
                    let surface =
                        if own != window_fill { own } else { window_fill.blend(&ink, 0.85) };
                    (surface, surface.contrast_color())
                }
            },
        };
        // The bubble is blended toward the window by however far the fade has run, so the
        // control still has a rendered body in every state instead of vanishing at rest — and a
        // mid-fade bubble is genuinely between the two, which is what a fade *means*. The old
        // form was a two-state dim (shown or 45% toward the window) with nothing in between;
        // the fade now comes from `tick`, so it moves over time rather than snapping.
        let bubble_color = window_fill.blend(&bubble_fill, self.fade.value());

        let font = self.bubble_font();

        // ── What is painted ──
        //
        // The plain label is wrapped into lines only when the caller enabled wrapping;
        // without it the vector holds exactly the one label the control has always drawn, so
        // the single-line path below is byte-identical to the pre-wrap one. Rich runs take the
        // same layout surface (DLG-010): with wrapping off they are one row, exactly as before;
        // with it on they break at spaces and newlines with their styles intact.
        let rich = if self.spans.is_empty() { None } else { Some(self.rich_lines(context, &font)) };
        // `None` is not "no text": rich runs own the layout, so the plain path is not used on
        // this paint. The old form materialised an empty `Rc<Vec<String>>` placeholder here,
        // one allocation per frame for a value nothing read (R5-01).
        let lines = self.plain_lines(context, &font);

        // Measured content width: the widest wrapped line, or the widest rich line. Either way
        // the bubble is capped by `max_width` and by the control itself.
        let text_width = match &rich {
            Some(rich) => rich.width,
            None => {
                // The wrap cache measured every line when it built them; a still frame reads the
                // widest one instead of measuring the whole label again (M-11).
                self.wrap_cache.borrow().as_ref().map(|cache| cache.width).unwrap_or(0)
            }
        };

        // ── The bubble actually painted ──
        //
        // A tooltip is a **bubble of its own height**, centred in the area it was given (or
        // placed against its anchor), not a panel shaped like its container.
        // `total_width = ..max(rect.width)` and `total_height = ..max(rect.height)` did the
        // opposite: the bubble was *at least* the control's size, so the 240x120 census cell
        // drew a full-canvas 240x120 rounded rectangle (`tooltip.svg` carried `<rect x="0"
        // y="0" width="240" height="120" rx="4"/>`) with its label stranded at y = 6 — a
        // poorly filled panel rather than a tooltip. The height is
        // [`dimensions::TOOLTIP_HEIGHT`] for a single line and the measured line count plus
        // padding once wrapping is on, and the width is the label's own advance plus
        // [`dimensions::TOOLTIP_PADDING_H`].
        let content_width = text_width.min(self.max_width);
        let total_width = (content_width + dimensions::TOOLTIP_PADDING_H * 2).min(rect.width);
        let single_line = self.spans.is_empty() && !self.wrap;
        let measured_line_height = context.measure_text("M", &font).height.max(1);
        // A wrapped rich set grows one line at a time, exactly like a wrapped plain label; the
        // unwrapped rich set keeps the single-line frame it has always painted.
        let rich_lines =
            rich.as_ref().filter(|rich| !rich.single_line).map(|rich| rich.lines.len());
        let bubble_height = match rich_lines {
            Some(count) => measured_line_height
                .saturating_mul(count.max(1) as u32)
                .saturating_add(dimensions::TOOLTIP_PADDING_V * 2),
            None if single_line || !self.spans.is_empty() => dimensions::TOOLTIP_HEIGHT,
            None => measured_line_height
                .saturating_mul(lines.as_ref().map_or(1, |lines| lines.len().max(1)) as u32)
                .saturating_add(dimensions::TOOLTIP_PADDING_V * 2),
        };
        let bubble = self.bubble_rect(rect, Size::new(total_width.max(1), bubble_height));
        // The corner is the vertical padding, so the radius scales with the bubble's own
        // edging rather than being a fourth literal for a 24 px box.
        let corner_radius = dimensions::TOOLTIP_PADDING_V;

        // Draw rounded rectangle background
        context.fill_rounded_rect(bubble, corner_radius, bubble_color);

        // Draw the label **vertically centred** in the bubble, horizontally at the bubble's
        // own padding.
        //
        // The origin is the glyph box's top-left, so a top-aligned label sat at
        // `bubble.y + padding`; more importantly the old code positioned it from the *control's*
        // rectangle while the bubble was centred, so once the bubble stopped filling its
        // rectangle the two would have been placed from different boxes. `text_line` derives the
        // line box from the bubble itself, which is the same box the fill just painted.
        //
        // The band is widened by the fitted draw's own inset so a label that fits is neither
        // shifted nor elided by those 3 px. This was the single-line body, and the plain
        // unwrapped case still takes exactly this path once, so its frame is unchanged.
        let fit_inset = crate::render::TEXT_FIT_MARGIN as i32;
        if let Some(rich) = &rich {
            // Rich runs, left to right on each line. Each run is fitted to what is left of the
            // bubble, so a long run elides rather than painting outside it.
            let left = bubble.x + dimensions::TOOLTIP_PADDING_H as i32;
            let right = bubble.x + bubble.width as i32 - dimensions::TOOLTIP_PADDING_H as i32;
            for (line_index, runs) in rich.lines.iter().enumerate() {
                let line_y = if rich.single_line {
                    context.text_line(bubble, &font).y
                } else {
                    bubble.y
                        + dimensions::TOOLTIP_PADDING_V as i32
                        + line_index as i32 * measured_line_height as i32
                };
                let mut x = left;
                for run in runs {
                    if x >= right {
                        break;
                    }
                    let run_font = font.with_bold(run.bold);
                    let advance = context.measure_text(&run.text, &run_font).width as i32;
                    let remaining = (right - x).max(1) as u32;
                    let band = Rect::new(
                        x - fit_inset,
                        line_y,
                        remaining.saturating_add((2 * fit_inset) as u32),
                        measured_line_height,
                    );
                    context.draw_text_fitted_ellipsis(
                        band,
                        &run.text,
                        &run_font,
                        run.color.unwrap_or(text_color),
                        HorizontalAlignment::Left,
                    );
                    x += advance;
                }
            }
        } else if let Some(lines) = &lines {
            let text_x = bubble.x + dimensions::TOOLTIP_PADDING_H as i32;
            let band_width = (bubble.width.saturating_sub(dimensions::TOOLTIP_PADDING_H * 2) as i32
                + 2 * fit_inset)
                .max(1) as u32;
            let line = context.text_line(bubble, &font);
            // The single-line band is the line box `text_line` derived, so the unwrapped
            // frame stays byte-identical; a wrapped bubble uses the measured line advance
            // so its rows cannot overlap.
            let band_height = if single_line { line.height.max(1) } else { measured_line_height };
            for (index, text) in lines.iter().enumerate() {
                let line_y = if single_line {
                    line.y
                } else {
                    bubble.y
                        + dimensions::TOOLTIP_PADDING_V as i32
                        + index as i32 * measured_line_height as i32
                };
                context.draw_text_fitted_ellipsis(
                    Rect::new(text_x - fit_inset, line_y, band_width, band_height),
                    text,
                    &font,
                    text_color,
                    HorizontalAlignment::Left,
                );
            }
        }
        self.base.paint_disabled_veil(context, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Point;
    use crate::widget::svg::render_to_svg;

    #[test]
    fn tooltip_default_creation() {
        let tooltip = Tooltip::new("Hello", Rect::new(0, 0, 100, 40));
        assert_eq!(tooltip.kind(), WidgetKind::Tooltip);
        assert_eq!(tooltip.text(), "Hello");
        assert!(!tooltip.is_visible());
        assert!(tooltip.target().is_none());
        assert_eq!(tooltip.geometry(), Rect::new(0, 0, 100, 40));
    }

    #[test]
    fn tooltip_show_hide() {
        let mut tooltip = Tooltip::new("Test", Rect::new(0, 0, 100, 40));
        assert!(!tooltip.is_visible());

        tooltip.show();
        assert!(tooltip.is_visible());

        tooltip.hide();
        assert!(!tooltip.is_visible());
    }

    #[test]
    fn tooltip_text_accessor() {
        let mut tooltip = Tooltip::new("Initial", Rect::new(0, 0, 100, 40));
        assert_eq!(tooltip.text(), "Initial");

        tooltip.set_text("Updated");
        assert_eq!(tooltip.text(), "Updated");

        tooltip.set_text("");
        assert_eq!(tooltip.text(), "");
    }

    #[test]
    fn tooltip_preferred_size_empty_text() {
        let tooltip = Tooltip::new("", Rect::new(0, 0, 100, 40));
        let size = tooltip.preferred_size();
        assert!(size.width >= 12);
        assert!(size.height >= 28);
    }

    #[test]
    fn tooltip_preferred_size_with_text() {
        let tooltip = Tooltip::new("Hello World", Rect::new(0, 0, 100, 40));
        let size = tooltip.preferred_size();
        // Should be larger than empty padding alone
        assert!(size.width >= 12);
        assert!(size.height >= 28);
    }

    /// The width estimate counts **characters**, not UTF-8 bytes: the old body used
    /// `text.len()`, so a CJK tooltip reserved roughly three times the room its own draw
    /// needed. `"你好世界"` is four characters (12 bytes) and must be no wider than four
    /// ASCII characters at the same font size.
    #[test]
    fn tooltip_preferred_size_counts_characters_not_bytes() {
        let ascii = Tooltip::new("abcd", Rect::new(0, 0, 600, 40));
        let cjk = Tooltip::new("你好世界", Rect::new(0, 0, 600, 40));
        assert_eq!(
            cjk.preferred_size().width,
            ascii.preferred_size().width,
            "four characters must measure the same whatever their byte length"
        );
        assert_eq!("你好世界".len(), 12, "12 bytes, so the byte-based estimate was 3x too wide");
    }

    #[test]
    fn tooltip_target_widget() {
        let mut tooltip = Tooltip::new("Info", Rect::new(0, 0, 100, 40));
        assert!(tooltip.target().is_none());

        tooltip.set_target(42);
        assert_eq!(tooltip.target(), Some(42));
    }

    #[test]
    fn tooltip_delays() {
        let mut tooltip = Tooltip::new("Delayed", Rect::new(0, 0, 100, 40));
        // Default delays
        assert_eq!(tooltip.show_delay, 500);
        assert_eq!(tooltip.hide_delay, 200);

        tooltip.set_show_delay(1000);
        assert_eq!(tooltip.show_delay, 1000);

        tooltip.set_hide_delay(300);
        assert_eq!(tooltip.hide_delay, 300);
    }

    /// The show delay is measured in milliseconds, and nothing before it elapses shows the bubble.
    ///
    /// This replaces an assertion that a *single* timer event fired the pending show. That test
    /// encoded the defect: the delay was however long the host took to send the timer, so it was
    /// 500 ms on one host and 32 ms on another. The delay is now a duration on `tick`'s clock,
    /// which is what this asserts — including the part the old test could not state at all, that
    /// the bubble stays hidden *until* the delay is up.
    #[test]
    fn the_show_delay_is_measured_in_milliseconds() {
        let mut tooltip = Tooltip::new("Tooltip", Rect::new(0, 0, 100, 40));
        assert!(!tooltip.is_visible());
        assert!(!tooltip.show_pending);
        assert!(!tooltip.hovering);

        tooltip.handle_event(&Event::MouseEnter { pos: Point::new(10, 10) });
        assert!(tooltip.hovering, "the pointer is on the target");
        assert!(tooltip.show_pending, "and the delay is counting down");
        assert!(!tooltip.is_visible(), "but the bubble is not up yet");

        // Just short of the delay: still hidden. This is the assertion the old form could not
        // make, because it had no notion of *how long* had passed.
        assert!(tooltip.tick(DEFAULT_SHOW_DELAY_MS as u32 - 1), "the countdown owes frames");
        assert!(!tooltip.is_visible(), "the delay must not be short-circuited");

        // The final millisecond completes it.
        tooltip.tick(1);
        assert!(tooltip.is_visible());
        assert!(!tooltip.show_pending);
    }

    /// WC6-08: disabling the tooltip retires a countdown and a bubble that are already in flight.
    ///
    /// The disabled gate alone only stopped a *new* entry, so an armed show countdown faded the
    /// bubble in over a disabled anchor, and a shown bubble never received the `MouseLeave` that
    /// would hide it — `hovering` stayed set and the fade stayed at its shown end.
    #[test]
    fn disabling_retires_an_armed_countdown_and_a_shown_bubble() {
        // (a) An armed show countdown must not complete after the disable.
        let mut armed = Tooltip::new("Tooltip", Rect::new(0, 0, 100, 40));
        armed.handle_event(&Event::MouseEnter { pos: Point::new(10, 10) });
        assert!(armed.show_pending, "the entry armed the countdown");
        armed.set_enabled(false);
        assert!(!armed.show_pending, "the countdown is retired with the disable");
        assert!(!armed.tick(DEFAULT_SHOW_DELAY_MS as u32), "and nothing is left to step");
        assert!(!armed.is_visible(), "the bubble must not appear on a disabled anchor");

        // (b) A bubble that is already shown must be retired, not stranded.
        let mut shown = Tooltip::new("Tooltip", Rect::new(0, 0, 100, 40));
        shown.handle_event(&Event::MouseEnter { pos: Point::new(10, 10) });
        shown.tick(DEFAULT_SHOW_DELAY_MS as u32);
        assert!(shown.is_visible());
        shown.set_enabled(false);
        assert!(!shown.hovering, "the hover flag goes with the disable");
        assert!(!shown.is_visible(), "the bubble is off screen immediately");
        assert_eq!(shown.fade_progress(), 0.0, "and the fade is snapped to its hidden end");
        assert!(!shown.is_animating(), "a retired tooltip owes no frames");

        // Re-enabling does not resurrect any of it.
        shown.set_enabled(true);
        assert!(!shown.is_visible());
        assert!(!shown.hovering);
    }

    /// The full lifecycle, with both delays measured in milliseconds and a fade through it.
    #[test]
    fn tooltip_event_mouse_leave_hides_after_its_own_delay() {
        let mut tooltip = Tooltip::new("Tooltip", Rect::new(0, 0, 100, 40));
        tooltip.handle_event(&Event::MouseEnter { pos: Point::new(10, 10) });
        tooltip.tick(DEFAULT_SHOW_DELAY_MS as u32);
        assert!(tooltip.is_visible(), "the show delay has elapsed");

        // The pointer leaves: still visible, because the hide delay is what keeps a tooltip
        // readable after the pointer has moved on — the whole reason it exists.
        tooltip.handle_event(&Event::MouseLeave { pos: Point::new(0, 0) });
        assert!(!tooltip.hovering);
        assert!(tooltip.hide_pending, "the hide delay is counting down");
        assert!(tooltip.is_visible(), "still readable until the delay elapses");

        tooltip.tick(DEFAULT_HIDE_DELAY_MS as u32 - 1);
        assert!(tooltip.is_visible(), "one millisecond short is still shown");

        tooltip.tick(1);
        assert!(!tooltip.is_visible());
        assert!(!tooltip.hide_pending);
    }

    /// The bubble fades in and out rather than snapping, and settles at both ends.
    ///
    /// A fade is what the show/hide delays are *for*: the delay waits, then the bubble arrives
    /// gradually. The old form had no intermediate state — the bubble was either drawn or blended
    /// 45% toward the window in one step.
    #[test]
    fn the_bubble_fades_rather_than_snapping() {
        let mut tooltip = Tooltip::new("Tooltip", Rect::new(0, 0, 100, 40));
        assert_eq!(tooltip.fade_progress(), 0.0, "a fresh tooltip starts hidden");

        tooltip.show();
        assert_eq!(tooltip.fade_progress(), 1.0, "`show` is immediate, so the fade is snapped");

        // A zero hide delay hides at once, and "at once" includes the fade — a caller that
        // asked for no delay asked for the bubble to be gone, not to fade over the next frames.
        tooltip.handle_event(&Event::MouseEnter { pos: Point::new(10, 10) });
        tooltip.set_hide_delay(0);
        tooltip.handle_event(&Event::MouseLeave { pos: Point::new(0, 0) });
        assert!(!tooltip.is_visible(), "a zero hide delay hides at once");
        assert_eq!(tooltip.fade_progress(), 0.0, "and snaps the fade with it");

        // A *delayed* hide is the one that walks the fade: the bubble stays visible through the
        // delay, then fades out over the frames that follow it.
        tooltip.set_hide_delay(50);
        tooltip.show();
        tooltip.handle_event(&Event::MouseEnter { pos: Point::new(10, 10) });
        tooltip.handle_event(&Event::MouseLeave { pos: Point::new(0, 0) });
        assert!(tooltip.is_visible(), "still readable through the delay");
        assert_eq!(tooltip.fade_progress(), 1.0, "and fully faded in while it waits");
        // Walk the delay out; the bubble then goes invisible while the fade is still full.
        for _ in 0..4 {
            tooltip.tick(16);
        }
        assert!(!tooltip.is_visible(), "the delay has elapsed");
        let after_delay = tooltip.fade_progress();
        assert!(after_delay < 1.0, "the fade starts once the delay expires: {after_delay}");
        assert!(after_delay > 0.0, "and has only just started: {after_delay}");

        // A single frame moves it part of the way, and further frames settle it at zero.
        assert!(tooltip.tick(16), "a mid-fade bubble owes frames");
        let partway = tooltip.fade_progress();
        assert!(partway < 1.0, "the fade must have started: {partway}");
        assert!(partway > 0.0, "and not jumped to the end: {partway}");

        for _ in 0..40 {
            tooltip.tick(16);
        }
        assert_eq!(tooltip.fade_progress(), 0.0, "the fade settles fully hidden");
        assert!(!tooltip.tick(16), "and then owes no more frames");
    }

    #[test]
    fn tooltip_immediate_show_with_zero_delay() {
        let mut tooltip = Tooltip::new("Fast", Rect::new(0, 0, 100, 40));
        tooltip.set_show_delay(0);
        assert!(!tooltip.is_visible());
        assert!(!tooltip.hovering);

        tooltip.handle_event(&Event::MouseEnter { pos: Point::new(5, 5) });
        assert!(tooltip.hovering);
        assert!(tooltip.is_visible()); // shown immediately because delay is 0
    }

    #[test]
    fn tooltip_svg_output_visible() {
        let mut tooltip = Tooltip::new("SVG Tooltip", Rect::new(0, 0, 140, 30));
        tooltip.show();

        let svg = render_to_svg(&mut tooltip);
        assert!(svg.starts_with("<svg"), "SVG should start with <svg, got: {svg:.60}");
        assert!(svg.ends_with("</svg>"), "SVG should end with </svg>");
    }

    #[test]
    fn tooltip_svg_output_hidden() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = crate::style::theme_test_guard();
        let mut tooltip = Tooltip::new("Hidden", Rect::new(0, 0, 100, 30));
        // A tooltip that is not showing is dimmed, not omitted: `draw` used to `return`
        // early here, so a tooltip that had been created but not hovered painted nothing at
        // all — the defect the rendering census reported as `ink = 0`.
        let svg = render_to_svg(&mut tooltip);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
        let fill_count = svg.matches("fill=").count();
        assert!(
            fill_count > 1,
            "a hidden tooltip must still paint its bubble, got only the background fill: {svg}"
        );

        // Shown and hidden must still be distinguishable, so the fix did not simply paint
        // the same frame in both states.
        let mut open = Tooltip::new("Hidden", Rect::new(0, 0, 100, 30));
        open.show();
        let shown = render_to_svg(&mut open);
        assert_ne!(svg, shown, "showing the tooltip must change what is painted");
    }

    /// A shown tooltip inverts: its bubble is at the *far* end of the theme's axis from the
    /// window it sits on, so it is legible in either appearance.
    ///
    /// # The defect this pins
    /// The bubble colour came from `self.background_color` whenever that differed from the
    /// window fill — and it **always** did, because the field defaults to `DEFAULT_BG_COLOR`
    /// (`rgba(40,40,40,220)`) rather than to the window. The branch that read the theme's
    /// `inverse_surface` was therefore unreachable, and the bubble painted the same colour in
    /// both appearances. Measured from the rendered SVG:
    ///
    /// ```text
    /// appearance=Dark   bubble fill=rgba(40,40,40,0.86)   vs window rgba(18,18,18)  ->  1.27:1
    /// appearance=Light  bubble fill=rgba(40,40,40,0.86)   -> the appearance was ignored
    /// ```
    ///
    /// 1.27:1 is not a tooltip, it is a smudge — and in the light appearance the bubble was
    /// dark while the theme's own stated `inverse_surface` was light, so the control was
    /// contradicting the theme rather than merely ignoring it.
    ///
    /// # Why the assertion is a *relation* and not a colour
    ///
    /// Asserting `rgba(228,225,229)` would pin the preset, and the whole point of the fix is
    /// that the value is the theme's to choose. What must hold for any theme is the
    /// relationship the role states: the bubble is darker than its window in a light
    /// appearance and lighter than it in a dark one, and its ink is legible on it.
    #[test]
    fn a_shown_bubble_inverts_against_its_window() {
        use crate::style::AppearanceMode;
        use crate::widget::svg::render_widget_to_svg_on;

        // The luminance of the bubble: the one chrome `<rect>` that is inset from the frame.
        // Identified by geometry rather than by colour, because the whole point is that the
        // colour is what is under test — matching on "not the backdrop colour" silently picked
        // the backdrop itself whenever the backdrop differed from the string passed in.
        fn bubble_luminance(svg: &str, frame_width: i32, frame_height: i32) -> f64 {
            luminance_of_inset_rect(svg, frame_width, frame_height)
        }

        let _guard = crate::style::theme_test_guard();
        for (appearance, window_is_dark) in
            [(AppearanceMode::Dark, true), (AppearanceMode::Light, false)]
        {
            crate::style::theme_manager().set_appearance(appearance);
            // The window the bubble sits on is the active theme's own background — NOT the
            // hard-coded white `render_to_svg` composites over.
            //
            // # The defect an earlier revision of this test had
            //
            // It rendered with `render_to_svg`, whose backdrop is a constant `Color::WHITE` (see
            // that function's docs). So in the *dark* appearance the "window" this test compared
            // against was white, the bubble was a light grey, and the two were **not** inverses —
            // yet the assertion passed, because it only checked the bubble's absolute luminance
            // and never once looked at the window. A test named `inverts_against_its_window` that
            // does not read the window proves nothing about the inversion it claims to guard.
            let window = crate::style::palette_shared()
                .map(|colors| colors.background)
                .unwrap_or(crate::core::Color::WHITE);
            assert_eq!(
                is_dark(window),
                window_is_dark,
                "the {appearance:?} appearance must have a {} window for this test to mean \
                 anything; got {window:?}",
                if window_is_dark { "dark" } else { "light" }
            );

            let bounds = Rect::new(0, 0, 140, 30);
            let mut tooltip = Tooltip::new("hint", bounds);
            tooltip.show();
            let svg = render_widget_to_svg_on(&mut tooltip, bounds, window);

            let bubble = bubble_luminance(&svg, 140, 30);
            // The window is the endpoint of the axis, so "inverted" is simply "on the other side
            // of the midpoint from the window".
            if window_is_dark {
                assert!(
                    bubble > 0.5,
                    "in the dark appearance the bubble must be LIGHT (inverse of the window), \
                     got luminance {bubble:.3}:\n{svg}"
                );
            } else {
                assert!(
                    bubble < 0.5,
                    "in the light appearance the bubble must be DARK (inverse of the window), \
                     got luminance {bubble:.3}:\n{svg}"
                );
            }
            // The relation, stated directly: the bubble and its window are on opposite sides of
            // the midpoint. This is the assertion the test's name promises, and the one that
            // fails if the bubble ever stops inverting (e.g. it is painted in the window's own
            // colour).
            let window_lum = luminance(window);
            assert!(
                (bubble > 0.5) != (window_lum > 0.5),
                "the bubble (luminance {bubble:.3}) and its {appearance:?} window
                 (luminance {window_lum:.3}) must be on opposite sides of the midpoint"
            );
        }
    }

    /// `true` when a colour reads as dark (its relative luminance is at or below the midpoint).
    fn is_dark(color: crate::core::Color) -> bool {
        luminance(color) <= 0.5
    }

    /// The WCAG relative luminance of a colour, on the same scale the assertions use.
    fn luminance(color: crate::core::Color) -> f64 {
        fn linear(channel: u8) -> f64 {
            let c = f64::from(channel) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    /// The luminance of the one chrome `<rect>` inset from the frame — the bubble.
    ///
    /// Found by geometry (`x y width height`: the backdrop spans the whole frame, the bubble does
    /// not) rather than by colour, because the colour is what is under test.
    fn luminance_of_inset_rect(svg: &str, frame_width: i32, frame_height: i32) -> f64 {
        let fill = svg
            .lines()
            .filter(|line| line.contains("<rect") && line.contains("fill="))
            .find(|line| {
                let numbers: Vec<i32> =
                    line.split('"').filter_map(|part| part.parse::<i32>().ok()).collect();
                numbers.len() >= 4 && (numbers[2] < frame_width || numbers[3] < frame_height)
            })
            .unwrap_or_else(|| panic!("no inset bubble rect in:\n{svg}"));
        let rgb =
            fill.split("rgba(").nth(1).and_then(|rest| rest.split(')').next()).expect("a fill");
        let channels: Vec<f64> = rgb
            .split(',')
            .take(3)
            .map(|c| c.trim().parse::<f64>().expect("a channel") / 255.0)
            .collect();
        let linear = |c: f64| {
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(channels[0]) + 0.7152 * linear(channels[1]) + 0.0722 * linear(channels[2])
    }

    /// The `(y, height)` of the bubble's rounded rectangle in the document.
    fn bubble_box(svg: &str) -> (i32, i32) {
        let chunk = svg
            .split("<rect ")
            .find(|chunk| chunk.contains("rx=\""))
            .unwrap_or_else(|| panic!("the tooltip paints no rounded bubble:\n{svg}"));
        let y = chunk
            .split("y=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .and_then(|value| value.parse::<i32>().ok())
            .expect("a bubble y");
        let height = chunk
            .split("height=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .and_then(|value| value.parse::<i32>().ok())
            .expect("a bubble height");
        (y, height)
    }

    /// Rich-text runs are painted in their own colours and weights.
    #[test]
    fn rich_text_spans_paint_their_own_runs() {
        let _guard = crate::style::theme_test_guard();
        let mut plain = Tooltip::new("Ctrl+S to save", Rect::new(0, 0, 200, 40));
        plain.show();
        let plain_svg = render_to_svg(&mut plain);
        assert!(!plain_svg.contains("rgba(255,0,0"));

        let mut rich = Tooltip::new("Ctrl+S to save", Rect::new(0, 0, 200, 40));
        rich.set_spans(vec![
            TooltipSpan::new("Ctrl+S").with_color(Color::rgb(255, 0, 0)).with_bold(true),
            TooltipSpan::new(" to save"),
        ]);
        rich.show();
        let rich_svg = render_to_svg(&mut rich);

        assert_eq!(rich.spans().len(), 2);
        assert!(
            rich_svg.contains("rgba(255,0,0,1.00)"),
            "the first run must paint in its own colour: {rich_svg}"
        );
        assert_ne!(plain_svg, rich_svg);

        rich.clear_spans();
        assert!(rich.spans().is_empty());
        assert_eq!(plain_svg, render_to_svg(&mut rich), "clearing restores the plain label");
    }

    /// Rich runs and wrapping are orthogonal (DLG-010).
    ///
    /// # The defect this pins
    ///
    /// Setting runs painted them on one line and ignored `wrap`; enabling `wrap` with runs set
    /// dropped the runs. The assertions pin both halves: the runs still paint in their own
    /// colours once wrapping is on, and the bubble actually grows the line count.
    #[test]
    fn rich_runs_and_wrapping_are_orthogonal() {
        let _guard = crate::style::theme_test_guard();
        let long = "alpha beta gamma delta epsilon zeta theta iota";
        let mut rich = Tooltip::new("", Rect::new(0, 0, 200, 120));
        rich.set_spans(vec![
            TooltipSpan::new("alpha beta gamma ").with_color(Color::rgb(255, 0, 0)),
            TooltipSpan::new("delta epsilon zeta theta iota")
                .with_color(Color::rgb(0, 0, 255))
                .with_bold(true),
        ]);
        rich.set_text(long);
        rich.show();

        let (_, single_height) = bubble_box(&render_to_svg(&mut rich));
        assert_eq!(single_height, dimensions::TOOLTIP_HEIGHT as i32, "no wrap keeps one row");
        let single_hint = rich.preferred_size().height;

        rich.set_wrap(true);
        let svg = render_to_svg(&mut rich);
        let (_, wrapped_height) = bubble_box(&svg);
        assert!(
            wrapped_height > single_height,
            "wrapping must apply to rich runs too: single={single_height} wrapped={wrapped_height}"
        );
        assert!(
            svg.contains("rgba(255,0,0,1.00)"),
            "the first run keeps its colour across the break: {svg}"
        );
        assert!(
            svg.contains("rgba(0,0,255,1.00)"),
            "the second run keeps its colour across the break: {svg}"
        );
        assert!(
            rich.preferred_size().height > single_hint,
            "the size hint reports the extra lines as well"
        );
    }

    /// An anchor places the bubble next to the thing it describes.
    #[test]
    fn an_anchor_places_the_bubble_next_to_it() {
        let mut free = Tooltip::new("hint", Rect::new(0, 0, 300, 300));
        free.show();
        let (free_y, _) = bubble_box(&render_to_svg(&mut free));

        let anchor = Rect::new(100, 100, 40, 20);
        let mut anchored = Tooltip::new("hint", Rect::new(0, 0, 300, 300));
        anchored.set_anchor_rect(anchor);
        anchored.show();
        let (anchored_y, _) = bubble_box(&render_to_svg(&mut anchored));

        assert_eq!(anchored.anchor_rect(), Some(anchor));
        assert!(
            anchored_y >= anchor.y + anchor.height as i32,
            "an anchored bubble sits below its anchor: bubble y={anchored_y}, anchor bottom={}",
            anchor.y + anchor.height as i32
        );
        assert_ne!(free_y, anchored_y, "the anchor must move the bubble");

        anchored.clear_anchor();
        assert_eq!(anchored.anchor_rect(), None);
        assert_eq!(free_y, bubble_box(&render_to_svg(&mut anchored)).0);
    }

    /// Wrapping breaks the label at spaces and grows the bubble a line at a time.
    #[test]
    fn wrapping_grows_the_bubble() {
        let long = "Tooltip words that must wrap onto more lines than one";
        let mut single = Tooltip::new(long, Rect::new(0, 0, 200, 80));
        single.show();
        let (_, single_height) = bubble_box(&render_to_svg(&mut single));

        let mut wrapped = Tooltip::new(long, Rect::new(0, 0, 200, 80));
        wrapped.set_wrap(true);
        wrapped.show();
        let (_, wrapped_height) = bubble_box(&render_to_svg(&mut wrapped));

        assert!(wrapped.wrap());
        assert_eq!(single_height, dimensions::TOOLTIP_HEIGHT as i32);
        assert!(
            wrapped_height > single_height,
            "a wrapped bubble needs more lines: single={single_height}, wrapped={wrapped_height}"
        );
        assert!(wrapped.preferred_size().height > single.preferred_size().height);
    }

    /// The size hint adds the same horizontal padding the painted bubble does.
    ///
    /// # The defect this pins
    ///
    /// `preferred_size` used the caller-visible `padding` field while `draw` used
    /// `TOOLTIP_PADDING_H`, so the hint described a bubble four pixels narrower than the
    /// one that was painted at the default values.
    #[test]
    fn the_size_hint_uses_the_painted_horizontal_padding() {
        let mut tooltip = Tooltip::new("M", Rect::new(0, 0, 100, 40));
        tooltip.font_size = 10.0;

        // One glyph at the hint's 0.6 em estimate, plus the paint's padding at both ends.
        let glyphs = 6;
        assert_eq!(
            tooltip.preferred_size().width,
            glyphs + dimensions::TOOLTIP_PADDING_H * 2,
            "the hint must reserve the bubble's own edging"
        );
    }

    /// Rich runs never materialise the plain line vector (R5-01).
    ///
    /// The placeholder was not just wasteful: it made the two layouts look interchangeable at
    /// the type level. `None` states which one is in use, and the rich branch alone owns the text.
    #[test]
    fn rich_runs_do_not_build_a_placeholder_line_vector() {
        use crate::core::Size;
        use crate::render::SoftwarePaintBackend;

        let mut backend = SoftwarePaintBackend::new(Size::new(120, 40), 1.0);
        let context = RenderContext::new(&mut backend);

        let plain = Tooltip::new("Hint", Rect::new(0, 0, 100, 40));
        assert!(
            plain.plain_lines(&context, &plain.bubble_font()).is_some(),
            "a plain tooltip paints the wrapped label"
        );

        let mut rich = Tooltip::new("", Rect::new(0, 0, 100, 40));
        rich.set_spans(vec![TooltipSpan::new("bold").with_bold(true)]);
        assert!(
            rich.plain_lines(&context, &rich.bubble_font()).is_none(),
            "the rich path owns the layout; no placeholder vector is built"
        );
    }

    /// A disabled tooltip ignores the hover that would open it.
    #[test]
    fn a_disabled_tooltip_does_not_open_on_hover() {
        let mut tooltip = Tooltip::new("Hint", Rect::new(0, 0, 100, 40));
        tooltip.set_enabled(false);
        tooltip.handle_event(&Event::MouseEnter { pos: Point::new(5, 5) });
        for _ in 0..80 {
            tooltip.tick(16);
        }
        assert!(!tooltip.is_visible(), "a suspended tooltip must not start its show countdown");

        tooltip.set_enabled(true);
        tooltip.handle_event(&Event::MouseEnter { pos: Point::new(5, 5) });
        for _ in 0..80 {
            tooltip.tick(16);
        }
        assert!(tooltip.is_visible(), "re-enabling restores the hover behaviour");
    }
}
