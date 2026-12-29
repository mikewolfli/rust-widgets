// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Absolute positioning: each child carries its own anchor, offset, size and margins.
//!
//! # Reachability
//!
//! **State:** Production caller: the declarative document path. A `"absolute"` layout node
//! builds an `AbsoluteLayout`, and each child's `x`/`y`/`width`/`height`/`anchor` attributes are
//! stored on it through [`place_widget_in_absolute_layout`](crate::layout::declarative)
//! (API2-01). The solver is therefore reachable from a saved document, not only from tests.
//!
//! A complete solver algebra: the public setters are the solver's contract even where a document
//! does not exercise every one of them.
#![allow(dead_code)]
#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;
use super::{ChildInfo, Layout, LayoutContext};
use crate::compat::{Any, Box, HashMap, RefCell, Vec};
use crate::core::{ObjectId, Point, Rect, Size};
use crate::widget::Widget;
/// A positioned child in an absolute layout, with optional size and anchor.
///
/// # What `anchor` means here
///
/// The anchor picks which part of **the child** is placed at `(x, y)`. `Anchor::TopRight`
/// therefore puts the child's top-right corner at `(x, y)`, which is *not* the same as
/// "pin the child to the parent's right edge" — that needs the parent's width, and is what
/// [`AbsolutePosition::to_rect_in_parent`] provides. Keeping both spellings distinct matters:
/// the self-relative one composes with a parent-relative offset (`x = parent.width - inset`),
/// while the parent-relative one is what a caller actually means by "top-right corner of the
/// window".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AbsolutePosition {
    /// Horizontal offset of the anchored edge, in pixels, increasing to the
    /// right. May be negative to place a child off the left edge of the parent.
    pub x: i32,
    /// Vertical offset of the anchored edge, in pixels, increasing downwards. May
    /// be negative to place a child above the top edge of the parent.
    pub y: i32,
    /// Explicit width in pixels, or `None` to fall back to the child's own width
    /// hint. `Some(0)` is honoured as a zero-width rect and is not treated as
    /// "unset".
    pub width: Option<u32>,
    /// Explicit height in pixels, or `None` to fall back to the child's own height
    /// hint. `Some(0)` is honoured as a zero-height rect.
    pub height: Option<u32>,
    /// Which part of the child is pinned to `(x, y)`, or — via
    /// [`AbsolutePosition::to_rect_in_parent`] — which edge of the parent it is measured
    /// from.
    pub anchor: Anchor,
    /// Per-edge insets applied inside the parent before the anchor is resolved.
    ///
    /// Order is left, top, right, bottom. All zero preserves the previous geometry, so
    /// margins are strictly additive.
    pub margins: (i32, i32, i32, i32),
    /// Distance from the child's top edge to its text baseline, used by the baseline
    /// anchors.
    pub baseline: i32,
    /// Whether the child fills the parent's box (inset by `margins`).
    ///
    /// A filling position ignores `anchor`, `x`, `y`, `width`, and `height`; the other
    /// fields remain readable so switching `fill` off restores the previous placement.
    pub fill: bool,
}
impl AbsolutePosition {
    /// Creates a position at pixel offset `(x, y)` with the child's own size and
    /// [`Anchor::TopLeft`] (so `(x, y)` is the child's top-left corner).
    pub fn new(x: i32, y: i32) -> Self {
        Self {
            x,
            y,
            width: None,
            height: None,
            anchor: Anchor::TopLeft,
            margins: (0, 0, 0, 0),
            baseline: 0,
            fill: false,
        }
    }

    /// A position that fills the parent's box, inset by the four margins.
    ///
    /// This is the equivalent of a declarative UI `fill` anchor: the child tracks every
    /// parent resize without the caller recomputing width or height.
    pub fn fill() -> Self {
        Self { fill: true, ..Self::new(0, 0) }
    }

    /// A position that centres the child in the parent.
    pub fn center_in() -> Self {
        Self::new(0, 0).with_anchor_only(Anchor::Center)
    }

    /// Sets per-edge margins (left, top, right, bottom).
    pub fn with_margins(mut self, left: i32, top: i32, right: i32, bottom: i32) -> Self {
        self.margins = (left, top, right, bottom);
        self
    }

    /// Sets the distance from the child's top edge to its baseline.
    ///
    /// Only the baseline anchors read it; a negative value is accepted because a font's
    /// ascent may legitimately be reported as a signed metric.
    pub fn with_baseline(mut self, baseline: i32) -> Self {
        self.baseline = baseline;
        self
    }

    /// Linearly interpolates the offset and size of two positions.
    ///
    /// This is the pure primitive a host uses to animate an anchored child: the layout
    /// itself stays stateless, while an animation controller can call this with its own
    /// progress and hand the result back as an ordinary [`AbsolutePosition`].
    pub fn lerp(from: Self, to: Self, progress: f32) -> Self {
        let t = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
        let blend = |a: i32, b: i32| -> i32 { a + ((b - a) as f32 * t).round() as i32 };
        let blend_size = |a: Option<u32>, b: Option<u32>| -> Option<u32> {
            match (a, b) {
                (Some(a), Some(b)) => Some(blend(a as i32, b as i32).max(0) as u32),
                _ => a.or(b),
            }
        };
        Self {
            x: blend(from.x, to.x),
            y: blend(from.y, to.y),
            width: blend_size(from.width, to.width),
            height: blend_size(from.height, to.height),
            anchor: if t < 0.5 { from.anchor } else { to.anchor },
            margins: (
                blend(from.margins.0, to.margins.0),
                blend(from.margins.1, to.margins.1),
                blend(from.margins.2, to.margins.2),
                blend(from.margins.3, to.margins.3),
            ),
            baseline: blend(from.baseline, to.baseline),
            fill: if t < 0.5 { from.fill } else { to.fill },
        }
    }
    /// Sets an explicit size in pixels, overriding the child's size hint.
    ///
    /// Zero is a valid size and yields an empty rect.
    pub fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = Some(width);
        self.height = Some(height);
        self
    }
    /// Sets the anchor and *replaces* `(x, y)` with the given pixel offsets.
    ///
    /// Note this overwrites any earlier `x`/`y`, including the ones passed to
    /// [`Self::new`]; to keep the existing offsets use [`Self::with_anchor_only`].
    pub fn with_anchor(mut self, anchor: Anchor, offset_x: i32, offset_y: i32) -> Self {
        self.anchor = anchor;
        self.x = offset_x;
        self.y = offset_y;
        self
    }
    /// Sets the anchor, keeping any previously set `(x, y)` offsets.
    pub fn with_anchor_only(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }
    /// Resolves this position into a concrete pixel rect, measuring the anchor against
    /// **the child's own box**.
    ///
    /// `child_size` supplies the width/height for axes where `width`/`height` is
    /// `None`. `parent_size` is unused here: this spelling places the child's own anchored
    /// corner at `(x, y)`, so `Anchor::TopRight` puts the child's top-right corner at the
    /// caller's point rather than pinning it to the parent's right edge. Offsets are
    /// unclamped, so the returned rect may fall partly or wholly outside the parent, and
    /// negative resulting `x`/`y` values are returned as-is rather than clamped to zero.
    ///
    /// For "pin to the parent's edge", use [`Self::to_rect_in_parent`].
    pub fn to_rect(self, _parent_size: Size, child_size: Size) -> Rect {
        let width = self.width.unwrap_or(child_size.width);
        let height = self.height.unwrap_or(child_size.height);
        let (x, y) = match self.anchor {
            Anchor::TopLeft => (self.x, self.y),
            Anchor::TopCenter => {
                let x = self.x - (width as i32) / 2;
                (x, self.y)
            }
            Anchor::TopRight => {
                let x = self.x - width as i32;
                (x, self.y)
            }
            Anchor::CenterLeft => {
                let y = self.y - (height as i32) / 2;
                (self.x, y)
            }
            Anchor::Center => {
                let x = self.x - (width as i32) / 2;
                let y = self.y - (height as i32) / 2;
                (x, y)
            }
            Anchor::CenterRight => {
                let x = self.x - width as i32;
                let y = self.y - (height as i32) / 2;
                (x, y)
            }
            Anchor::BottomLeft => {
                let y = self.y - height as i32;
                (self.x, y)
            }
            Anchor::BottomCenter => {
                let x = self.x - (width as i32) / 2;
                let y = self.y - height as i32;
                (x, y)
            }
            Anchor::BottomRight => {
                let x = self.x - width as i32;
                let y = self.y - height as i32;
                (x, y)
            }
            Anchor::BaselineLeft => (self.x, self.y - self.baseline),
            Anchor::BaselineCenter => (self.x - (width as i32) / 2, self.y - self.baseline),
            Anchor::BaselineRight => (self.x - width as i32, self.y - self.baseline),
        };
        Rect::new(x, y, width, height)
    }

    /// Resolves this position the way an [`AbsoluteLayout`] places a child.
    ///
    /// A position that fills the parent or declares per-edge margins is measured against the
    /// parent box ([`Self::to_rect_in_parent`]); every other position keeps the historical
    /// self-relative resolution ([`Self::to_rect`]), so existing geometry is unchanged.
    pub fn resolve(&self, parent_size: Size, child_size: Size) -> Rect {
        if self.fill || self.margins != (0, 0, 0, 0) {
            self.to_rect_in_parent(parent_size, child_size)
        } else {
            self.to_rect(parent_size, child_size)
        }
    }

    /// Resolves this position into a rect **anchored to the parent's box**.
    ///
    /// Here `(x, y)` is an inset measured from the anchored edge of `parent_size`, which is
    /// what a caller means by "the top-right corner of the window": `BottomRight` with
    /// `(8, 8)` puts the child 8px in from the bottom-right, whatever the window's size.
    /// A centred anchor splits the remaining space, and the child may still overflow a
    /// parent smaller than it.
    ///
    /// This is the operation [`Self::to_rect`]'s `parent_size` parameter was reserved for;
    /// it is a separate method rather than a change to `to_rect` so that the existing
    /// self-relative behaviour — which snapshots and callers already depend on — is
    /// untouched.
    pub fn to_rect_in_parent(self, parent_size: Size, child_size: Size) -> Rect {
        let (ml, mt, mr, mb) = self.margins;
        let pw = (parent_size.width as i32 - ml - mr).max(0);
        let ph = (parent_size.height as i32 - mt - mb).max(0);
        if self.fill {
            return Rect::new(ml, mt, pw as u32, ph as u32);
        }
        let width = self.width.unwrap_or(child_size.width);
        let height = self.height.unwrap_or(child_size.height);
        let x = match self.anchor.horizontal() {
            HorizontalAnchor::Start => self.x,
            HorizontalAnchor::Center => (pw - width as i32) / 2 + self.x,
            HorizontalAnchor::End => pw - width as i32 - self.x,
        };
        let y = match self.anchor.vertical() {
            VerticalAnchor::Start => self.y,
            VerticalAnchor::Center => (ph - height as i32) / 2 + self.y,
            VerticalAnchor::End => ph - height as i32 - self.y,
            VerticalAnchor::Baseline => self.y - self.baseline,
        };
        Rect::new(ml + x, mt + y, width, height)
    }
}
impl Default for AbsolutePosition {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

/// How an [`AbsoluteTransition`] redistributes time across its duration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransitionEasing {
    /// Constant speed.
    #[default]
    Linear,
    /// Smoothstep: starts and ends at rest, which keeps an anchored child from popping.
    Smooth,
}

impl TransitionEasing {
    /// Maps a linear fraction to an eased fraction in `0.0..=1.0`.
    pub fn apply(self, progress: f32) -> f32 {
        let t = progress.clamp(0.0, 1.0);
        match self {
            TransitionEasing::Linear => t,
            TransitionEasing::Smooth => t * t * (3.0 - 2.0 * t),
        }
    }
}

/// An in-flight interpolation between two [`AbsolutePosition`]s.
///
/// A layout is stateless, so the clock has to live outside it. A host that wants an anchored
/// child to move keeps one of these, advances it from its frame callback, and hands
/// [`Self::sample`] to the layout as an ordinary position. Nothing moves unless the host
/// creates a transition, which is what keeps every existing absolute layout byte-identical.
#[derive(Debug, Clone, Copy)]
pub struct AbsoluteTransition {
    from: AbsolutePosition,
    to: AbsolutePosition,
    duration_ms: u32,
    elapsed_ms: u32,
    easing: TransitionEasing,
}

impl AbsoluteTransition {
    /// Starts a transition from `from` to `to` over `duration_ms`.
    ///
    /// A zero duration is a completed transition: [`Self::advance`] returns `false` and
    /// [`Self::sample`] answers `to`.
    pub fn new(from: AbsolutePosition, to: AbsolutePosition, duration_ms: u32) -> Self {
        Self { from, to, duration_ms, elapsed_ms: 0, easing: TransitionEasing::default() }
    }

    /// The same transition with an explicit easing curve.
    pub fn with_easing(mut self, easing: TransitionEasing) -> Self {
        self.easing = easing;
        self
    }

    /// Advances the clock, returning whether another frame is still owed.
    pub fn advance(&mut self, delta_ms: u32) -> bool {
        if !self.is_animating() {
            return false;
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms).min(self.duration_ms);
        self.is_animating()
    }

    /// Whether the transition has time left to run.
    pub fn is_animating(&self) -> bool {
        self.elapsed_ms < self.duration_ms
    }

    /// The raw fraction of the duration that has elapsed.
    pub fn progress(&self) -> f32 {
        if self.duration_ms == 0 {
            return 1.0;
        }
        self.elapsed_ms as f32 / self.duration_ms as f32
    }

    /// The interpolated position at the current clock reading.
    pub fn sample(&self) -> AbsolutePosition {
        AbsolutePosition::lerp(self.from, self.to, self.easing.apply(self.progress()))
    }

    /// Ends the transition immediately, returning the destination position.
    pub fn finish(&mut self) -> AbsolutePosition {
        self.elapsed_ms = self.duration_ms;
        self.to
    }
}
/// Anchor point for absolute positioning.
///
/// Determines which corner or edge of a child widget is pinned to the
/// specified (x, y) coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Anchor {
    /// Top-left corner of the child is at `(x, y)`. This is the default and is
    /// the only anchor that places the child without an offset.
    #[default]
    TopLeft,
    /// Top edge centred on `x`: the child is shifted left by half its width.
    TopCenter,
    /// Top-right corner is at `(x, y)`: the child is shifted left by its width.
    TopRight,
    /// Left edge centred on `y`: the child is shifted up by half its height.
    CenterLeft,
    /// Centre of the child is at `(x, y)`.
    Center,
    /// Right edge centred on `y`: shifted left by its width and up by half its
    /// height.
    CenterRight,
    /// Bottom-left corner is at `(x, y)`: shifted up by its height.
    BottomLeft,
    /// Bottom edge centred on `x`: shifted left by half its width and up by its
    /// height.
    BottomCenter,
    /// Bottom-right corner is at `(x, y)`.
    BottomRight,
    /// The child's text baseline is placed at `y`, with its left edge at `x`.
    BaselineLeft,
    /// The child's text baseline is placed at `y`, centred horizontally on `x`.
    BaselineCenter,
    /// The child's text baseline is placed at `y`, with its right edge at `x`.
    BaselineRight,
}
/// Which edge of a parent box an anchor measures from, on one axis.
///
/// The nine anchors are the product of these two axes, so a caller that only needs "is it
/// centred horizontally?" asks one question instead of matching nine variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HorizontalAnchor {
    /// Measured from the left edge (`x` is an inset from the left).
    Start,
    /// Centred in the parent, with `x` as a signed nudge.
    Center,
    /// Measured from the right edge (`x` is an inset from the right).
    End,
}

/// Which edge of a parent box an anchor measures from, on the vertical axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerticalAnchor {
    /// Measured from the top edge.
    Start,
    /// Measured from the child's own text baseline, whose offset from the top edge is
    /// carried by [`AbsolutePosition::baseline`].
    Baseline,
    /// Centred in the parent, with `y` as a signed nudge.
    Center,
    /// Measured from the bottom edge.
    End,
}

impl Anchor {
    /// The horizontal half of this anchor.
    pub fn horizontal(self) -> HorizontalAnchor {
        match self {
            Anchor::TopLeft | Anchor::CenterLeft | Anchor::BottomLeft | Anchor::BaselineLeft => {
                HorizontalAnchor::Start
            }
            Anchor::TopCenter | Anchor::Center | Anchor::BottomCenter | Anchor::BaselineCenter => {
                HorizontalAnchor::Center
            }
            Anchor::TopRight
            | Anchor::CenterRight
            | Anchor::BottomRight
            | Anchor::BaselineRight => HorizontalAnchor::End,
        }
    }

    /// The vertical half of this anchor.
    pub fn vertical(self) -> VerticalAnchor {
        match self {
            Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight => VerticalAnchor::Start,
            Anchor::CenterLeft | Anchor::Center | Anchor::CenterRight => VerticalAnchor::Center,
            Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => VerticalAnchor::End,
            Anchor::BaselineLeft | Anchor::BaselineCenter | Anchor::BaselineRight => {
                VerticalAnchor::Baseline
            }
        }
    }

    /// The stable token this anchor travels as in a declarative document.
    pub const fn token(self) -> &'static str {
        match self {
            Anchor::TopLeft => "top_left",
            Anchor::TopCenter => "top_center",
            Anchor::TopRight => "top_right",
            Anchor::CenterLeft => "center_left",
            Anchor::Center => "center",
            Anchor::CenterRight => "center_right",
            Anchor::BottomLeft => "bottom_left",
            Anchor::BottomCenter => "bottom_center",
            Anchor::BottomRight => "bottom_right",
            Anchor::BaselineLeft => "baseline_left",
            Anchor::BaselineCenter => "baseline_center",
            Anchor::BaselineRight => "baseline_right",
        }
    }

    /// The inverse of [`Self::token`], or `None` for a token this build does not name.
    pub fn from_token(token: &str) -> Option<Self> {
        Some(match token {
            "top_left" => Anchor::TopLeft,
            "top_center" => Anchor::TopCenter,
            "top_right" => Anchor::TopRight,
            "center_left" => Anchor::CenterLeft,
            "center" => Anchor::Center,
            "center_right" => Anchor::CenterRight,
            "bottom_left" => Anchor::BottomLeft,
            "bottom_center" => Anchor::BottomCenter,
            "bottom_right" => Anchor::BottomRight,
            "baseline_left" => Anchor::BaselineLeft,
            "baseline_center" => Anchor::BaselineCenter,
            "baseline_right" => Anchor::BaselineRight,
            _ => return None,
        })
    }
}

/// A size constraint with optional min/max bounds for each axis.
#[derive(Debug, Clone, Copy)]
pub struct Constraint {
    /// Lower bound in pixels applied before `max_width`. `None` means no minimum.
    pub min_width: Option<u32>,
    /// Upper bound in pixels applied after `min_width`. `None` means no maximum.
    /// If it is smaller than `min_width` the minimum wins, because the minimum is
    /// applied first.
    pub max_width: Option<u32>,
    /// Lower bound in pixels applied before `max_height`. `None` means no minimum.
    pub min_height: Option<u32>,
    /// Upper bound in pixels applied after `min_height`. `None` means no maximum;
    /// `min_height` wins when the two conflict.
    pub max_height: Option<u32>,
    /// Desired width/height ratio, applied *after* all min/max clamps and possibly
    /// undoing them. `None` disables ratio correction.
    pub aspect_ratio: Option<f32>,
}
impl Constraint {
    /// Creates an unconstrained size (every bound `None`), leaving any size it is
    /// applied to unchanged.
    pub fn new() -> Self {
        Self {
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            aspect_ratio: None,
        }
    }
    /// Sets the minimum width in pixels.
    pub fn with_min_width(mut self, width: u32) -> Self {
        self.min_width = Some(width);
        self
    }
    /// Sets the maximum width in pixels.
    pub fn with_max_width(mut self, width: u32) -> Self {
        self.max_width = Some(width);
        self
    }
    /// Sets the minimum height in pixels.
    pub fn with_min_height(mut self, height: u32) -> Self {
        self.min_height = Some(height);
        self
    }
    /// Sets the maximum height in pixels.
    pub fn with_max_height(mut self, height: u32) -> Self {
        self.max_height = Some(height);
        self
    }
    /// Sets the target width/height ratio (e.g. `2.0` for twice as wide as tall).
    pub fn with_aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = Some(ratio);
        self
    }
    /// Clamps `size` to the configured pixel bounds and then corrects it to the
    /// aspect ratio.
    ///
    /// Minima are applied before maxima, so a minimum larger than the matching
    /// maximum wins. Ratio correction shrinks the wider axis relative to the other
    /// and runs last, so it can produce a size outside `min_*`/`max_*`.
    ///
    /// A zero or negative `aspect_ratio` is *not* rejected: a ratio of `0.0`
    /// collapses the width, and a negative ratio cannot be represented in `u32`
    /// so the cast saturates instead of panicking.
    pub fn apply(&self, size: Size) -> Size {
        let mut width = size.width;
        let mut height = size.height;
        if let Some(min) = self.min_width {
            width = width.max(min);
        }
        if let Some(max) = self.max_width {
            width = width.min(max);
        }
        if let Some(min) = self.min_height {
            height = height.max(min);
        }
        if let Some(max) = self.max_height {
            height = height.min(max);
        }
        if let Some(ratio) = self.aspect_ratio {
            // A zero or non-finite ratio cannot describe an aspect, so it changes
            // nothing (principle #50: degenerate input is ignored, not propagated).
            if !(ratio.is_finite() && ratio > 0.0) {
                return Size::new(width, height);
            }
            // `height` is clamped to >= 1 so the division below cannot hit zero.
            let height_f = height.max(1) as f32;
            let current_ratio = width as f32 / height_f;
            if current_ratio > ratio {
                width = (height_f * ratio).round() as u32;
            } else {
                height = (width as f32 / ratio).round() as u32;
            }
        }
        Size::new(width, height)
    }
}
crate::impl_default_via_new!(Constraint);
/// An absolute-position layout manager.
///
/// Children are placed at explicit (x, y) coordinates with optional
/// constraints (min/max size, aspect ratio).  No automatic arrangement
/// or reflow is performed.
///
/// # Why the layout does not own widgets
///
/// The entry list used to hold `Option<Box<dyn Widget>>`, which made this layout
/// `!Send` (so it could not join `SharedLayoutRegistry`)
/// and bypassed the crate's id-based layout protocol. The widget's own size hint is captured
/// when it is added — the one fact this layout needed from it — and the box is dropped.
/// Geometry therefore flows through `ObjectId` + an `update` callback like every other
/// layout (G-402).
pub struct AbsoluteLayout {
    children: Vec<AbsoluteEntry>,
    /// Membership index, so `has_child`/`widget_count` are O(1) instead of scanning the
    /// entry list once per entry (G-155).
    members: HashMap<ObjectId, ()>,
    /// The last resolved pass, keyed by the rect it was computed from (LY3-02).
    ///
    /// Absolute was the one layout with no LAY-005-style cache, so a no-op pass — a `Moved`
    /// trigger, a parent re-entering this panel at an unchanged rect — rebuilt every child's
    /// rectangle. The key is the whole parent rect (including its origin, which the resolution
    /// ignores but which costs nothing to compare); every mutator clears it.
    last_layout: RefCell<Option<(Rect, Vec<Rect>)>>,
}

/// A single child of an absolute layout: its id, captured size hint, position, and
/// size constraint.
///
/// # Why one entry instead of parallel `widget_ids`/`children` lists
///
/// The two lists had no identity link, so a remove that only touched the ids left a stale
/// `None` slot, and a later `update` sent a surviving widget the geometry of a deleted
/// sibling (S-56). Holding id, size hint, position, and constraint in one place means
/// `add`/`remove`/`clear` can never drift apart.
struct AbsoluteEntry {
    widget_id: ObjectId,
    /// The `size_hint` the widget reported when it was added, or `None` for a child
    /// registered by id only.
    size_hint: Option<Size>,
    position: AbsolutePosition,
    constraint: Option<Constraint>,
}

impl AbsoluteLayout {
    /// Creates a layout with no children.
    pub fn new() -> Self {
        Self { children: Vec::new(), members: HashMap::new(), last_layout: RefCell::new(None) }
    }

    /// Drops the cached pass after any mutation (LY3-02).
    fn invalidate_last_layout(&mut self) {
        self.last_layout.get_mut().take();
    }
    /// Adds a child at an absolute position, with no size constraint.
    ///
    /// Children are laid out in insertion order; the new child is appended last. The
    /// widget's size hint is captured here; the layout does not retain the widget itself.
    pub fn add_child(&mut self, child: Box<dyn Widget>, position: AbsolutePosition) {
        let widget_id = child.id();
        let size_hint = child.size_hint();
        self.invalidate_last_layout();
        self.members.insert(widget_id, ());
        self.children.push(AbsoluteEntry {
            widget_id,
            size_hint: Some(size_hint),
            position,
            constraint: None,
        });
    }
    /// Adds a child at an absolute position, clamping its size to `constraint`
    /// before the rect is computed.
    pub fn add_child_with_constraint(
        &mut self,
        child: Box<dyn Widget>,
        position: AbsolutePosition,
        constraint: Constraint,
    ) {
        let widget_id = child.id();
        let size_hint = child.size_hint();
        self.invalidate_last_layout();
        self.members.insert(widget_id, ());
        self.children.push(AbsoluteEntry {
            widget_id,
            size_hint: Some(size_hint),
            position,
            constraint: Some(constraint),
        });
    }
    /// Removes the child at insertion index `index`.
    ///
    /// Returns `None` as it always has for id-only children: the layout no longer owns the
    /// widget (see the type docs), so there is no box to hand back. Indices of children after
    /// `index` shift down by one.
    pub fn remove_child(&mut self, index: usize) -> Option<Box<dyn Widget>> {
        if index < self.children.len() {
            self.invalidate_last_layout();
            let removed = self.children.remove(index);
            if !self.children.iter().any(|entry| entry.widget_id == removed.widget_id) {
                self.members.remove(&removed.widget_id);
            }
        }
        None
    }
    /// Removes every child, dropping them, and forgets all recorded widget ids.
    ///
    /// Position and constraint state goes with them; the layout is left empty, as
    /// if freshly constructed.
    pub fn clear_children(&mut self) {
        self.invalidate_last_layout();
        self.children.clear();
        self.members.clear();
    }
    /// Number of children currently registered, including children added by widget
    /// id via [`Layout::add_widget`] that have no owned widget handle.
    pub fn child_count(&self) -> usize {
        self.children.len()
    }
    /// Computes the pixel rect for every child inside `parent_rect`.
    ///
    /// Each child's size hint is passed through its constraint, then through
    /// [`AbsolutePosition::to_rect`]. The returned vector is index-aligned with
    /// the children, and `parent_rect`'s origin is ignored — results are relative
    /// to the parent, not absolute screen coordinates. This is a pure computation:
    /// nothing on the layout is mutated.
    pub fn layout(&self, parent_rect: Rect) -> Vec<Rect> {
        let parent_size = parent_rect.size();
        let mut positions = Vec::new();
        for entry in &self.children {
            let child_size = entry.size_hint.unwrap_or(Size::new(0, 0));
            let constrained_size = entry
                .constraint
                .as_ref()
                .map(|constraint| constraint.apply(child_size))
                .unwrap_or(child_size);
            let rect = entry.position.resolve(parent_size, constrained_size);
            positions.push(rect);
        }
        positions
    }
    /// Resolves `positions` against `container` using the given child sizes,
    /// without consulting any registered children.
    ///
    /// Intended for tests and previews. Sizes are *not* constrained and only the
    /// pairs present in both slices are used, so the result is at most
    /// `min(positions.len(), sizes.len())` rects long.
    pub fn calculate_positions(
        &self,
        container: &Rect,
        positions: &[AbsolutePosition],
        sizes: &[Size],
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        let parent_size = container.size();
        for (position, size) in positions.iter().zip(sizes.iter()) {
            let rect = position.resolve(parent_size, *size);
            rects.push(rect);
        }
        rects
    }
    /// Replaces the position of the child at insertion index `index`.
    ///
    /// Returns `true` if a child was updated and `false` if `index` is out of
    /// range; any existing size constraint is preserved.
    pub fn set_position(&mut self, index: usize, position: AbsolutePosition) -> bool {
        if let Some(entry) = self.children.get_mut(index) {
            entry.position = position;
            self.invalidate_last_layout();
            true
        } else {
            false
        }
    }

    /// The entry for `id`, if this layout holds it.
    fn entry_for(&self, id: ObjectId) -> Option<&AbsoluteEntry> {
        self.children.iter().find(|entry| entry.widget_id == id)
    }

    /// The entry for `id` mutably, if this layout holds it.
    fn entry_for_mut(&mut self, id: ObjectId) -> Option<&mut AbsoluteEntry> {
        self.children.iter_mut().find(|entry| entry.widget_id == id)
    }

    /// The position recorded for `id`, if this layout holds it (RW-50).
    ///
    /// # Why an id-addressed read exists next to the index-addressed one
    ///
    /// [`Self::position_at`] takes an insertion index, which is the order the layout happens to
    /// hold its children in. A host dragging one node knows the **control** it is dragging, not
    /// where that control sits in this layout's vector, and converting between the two is both
    /// error-prone and O(n).
    pub fn position_of(&self, id: ObjectId) -> Option<&AbsolutePosition> {
        self.entry_for(id).map(|entry| &entry.position)
    }

    /// Replaces the position of `id`, keeping its size constraint (RW-50).
    ///
    /// Returns `true` when the layout holds `id`. Use [`Self::set_position_for_point`] for the
    /// common drag case, which changes the offset and keeps the child's size and anchor.
    pub fn set_position_for(&mut self, id: ObjectId, position: AbsolutePosition) -> bool {
        match self.entry_for_mut(id) {
            Some(entry) => {
                entry.position = position;
                self.invalidate_last_layout();
                true
            }
            None => false,
        }
    }

    /// Moves `id` to `point`, keeping its recorded size, anchor, fill and margins (RW-50).
    ///
    /// # Why this does not build a fresh `AbsolutePosition`
    ///
    /// A drag changes **where** the child is, not how it is sized or anchored. Replacing the whole
    /// position with `AbsolutePosition::new(x, y)` would drop an explicit `width`/`height` the
    /// document declared, so the control would jump to its size hint on the first drag frame.
    pub fn set_position_for_point(&mut self, id: ObjectId, point: Point) -> bool {
        match self.entry_for_mut(id) {
            Some(entry) => {
                entry.position.x = point.x;
                entry.position.y = point.y;
                self.invalidate_last_layout();
                true
            }
            None => false,
        }
    }

    /// Places `id` at exactly `rect` (RW-50).
    ///
    /// This replaces the whole position — offset, explicit size, anchor, margins and `fill` — so
    /// the resolved rectangle is the one given. A host that dropped a control on a canvas wants
    /// "put it here, this big", not "put it here while a previous `fill` keeps overriding the
    /// size". The size constraint is preserved, as with [`Self::set_position`].
    pub fn set_rect_for(&mut self, id: ObjectId, rect: Rect) -> bool {
        match self.entry_for_mut(id) {
            Some(entry) => {
                entry.position =
                    AbsolutePosition::new(rect.x, rect.y).with_size(rect.width, rect.height);
                self.invalidate_last_layout();
                true
            }
            None => false,
        }
    }

    /// The rectangle `id` resolves to inside `parent_rect` (RW-50).
    ///
    /// Computed by the same [`AbsolutePosition::resolve`] the layout pass uses, so a host that
    /// drags one node can preview its new rectangle without re-solving the whole tree.
    pub fn rect_for(&self, id: ObjectId, parent_rect: Rect) -> Option<Rect> {
        let entry = self.entry_for(id)?;
        let child_size = entry.size_hint.unwrap_or(Size::new(0, 0));
        let constrained = entry
            .constraint
            .as_ref()
            .map(|constraint| constraint.apply(child_size))
            .unwrap_or(child_size);
        Some(entry.position.resolve(parent_rect.size(), constrained))
    }
    /// Attaches or replaces the size constraint of the child at insertion index
    /// `index`.
    ///
    /// Returns `true` if a child was updated and `false` if `index` is out of
    /// range. The child's position is left untouched. Use
    /// [`Self::remove_constraint`] to return the child to its unconstrained size.
    pub fn set_constraint(&mut self, index: usize, constraint: Constraint) -> bool {
        if let Some(entry) = self.children.get_mut(index) {
            entry.constraint = Some(constraint);
            self.invalidate_last_layout();
            true
        } else {
            false
        }
    }

    /// Attaches or clears the size constraint of the child at insertion index `index`.
    ///
    /// `None` removes the constraint, so the child is sized by its own hint again. Returns
    /// `true` when a child was updated and `false` when `index` is out of range; an
    /// already-unconstrained child is still a valid update.
    pub fn set_constraint_optional(
        &mut self,
        index: usize,
        constraint: Option<Constraint>,
    ) -> bool {
        if let Some(entry) = self.children.get_mut(index) {
            entry.constraint = constraint;
            self.invalidate_last_layout();
            true
        } else {
            false
        }
    }

    /// Removes the size constraint of the child at insertion index `index`.
    ///
    /// Returns `true` if `index` was in range, including when the child had no constraint.
    pub fn remove_constraint(&mut self, index: usize) -> bool {
        self.set_constraint_optional(index, None)
    }
    /// Borrows the position of the child at insertion index `index`, or `None` if
    /// `index` is out of range.
    pub fn position_at(&self, index: usize) -> Option<&AbsolutePosition> {
        self.children.get(index).map(|entry| &entry.position)
    }
    /// Borrows the constraint of the child at insertion index `index`.
    ///
    /// Returns `None` both when `index` is out of range and when that child has no
    /// constraint, so callers cannot distinguish the two cases from the return
    /// value alone.
    pub fn constraint_at(&self, index: usize) -> Option<&Constraint> {
        self.children.get(index).and_then(|entry| entry.constraint.as_ref())
    }

    /// The pre-rename spelling of [`Self::position_at`] (DX-12).
    #[deprecated(
        since = "4.2.0",
        note = "renamed to `position_at`; the id-addressed read is `position_of`"
    )]
    pub fn get_position(&self, index: usize) -> Option<&AbsolutePosition> {
        self.position_at(index)
    }

    /// The pre-rename spelling of [`Self::constraint_at`] (DX-12).
    #[deprecated(since = "4.2.0", note = "renamed to `constraint_at`")]
    pub fn get_constraint(&self, index: usize) -> Option<&Constraint> {
        self.constraint_at(index)
    }
}
crate::impl_default_via_new!(AbsoluteLayout);

impl Layout for AbsoluteLayout {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn add_widget(&mut self, widget_id: ObjectId, _stretch: u32) {
        // Dedupe against the unified entry list, not a parallel id list (S-56).
        // `insert` returning `None` means the id was absent; the `compat::HashMap` may be a
        // `BTreeMap` under `alloc_frugal`, so a std-only `hash_map::Entry` cannot be named here.
        if self.members.insert(widget_id, ()).is_none() {
            self.invalidate_last_layout();
            self.children.push(AbsoluteEntry {
                widget_id,
                size_hint: None,
                position: AbsolutePosition::new(0, 0),
                constraint: None,
            });
        }
    }

    fn remove_widget(&mut self, widget_id: ObjectId) {
        self.invalidate_last_layout();
        self.children.retain(|entry| entry.widget_id != widget_id);
        self.members.remove(&widget_id);
    }

    fn update(&self, rect: Rect, widgets: &mut dyn FnMut(ObjectId, Rect)) {
        // A pass for the rect the previous one already resolved replays the cached rectangles
        // (LY3-02). The borrow is held across the callback, as every other layout's cache does:
        // the callback writes geometry and may request a repaint, and neither re-enters here.
        if let Some((cached_rect, positions)) = self.last_layout.borrow().as_ref() {
            if *cached_rect == rect {
                for (entry, child_rect) in self.children.iter().zip(positions.iter()) {
                    widgets(entry.widget_id, *child_rect);
                }
                return;
            }
        }
        let positions = self.layout(rect);
        for (i, child_rect) in positions.iter().enumerate() {
            if let Some(entry) = self.children.get(i) {
                widgets(entry.widget_id, *child_rect);
            }
        }
        *self.last_layout.borrow_mut() = Some((rect, positions));
    }

    // G-403: the trait no longer defaults these entries; each forward reproduces the previous fallback behaviour.
    fn update_with_context(
        &self,
        rect: Rect,
        context: &LayoutContext,
        widgets: &mut dyn FnMut(ObjectId, Rect),
    ) {
        let min_touch = context.min_touch_size;
        self.update(rect, &mut |id, child| {
            widgets(id, crate::layout::types::grow_to_min_touch_size(child, min_touch))
        });
    }

    fn arrange(&self, rect: Rect, children: &[ChildInfo], widgets: &mut dyn FnMut(ObjectId, Rect)) {
        let _ = children;
        self.update(rect, widgets);
    }

    fn arrange_with_context(
        &self,
        rect: Rect,
        children: &[ChildInfo],
        context: &LayoutContext,
        widgets: &mut dyn FnMut(ObjectId, Rect),
    ) {
        let _ = context;
        self.arrange(rect, children, widgets);
    }

    fn child_ids(&self) -> Vec<ObjectId> {
        let mut seen: HashMap<ObjectId, ()> = HashMap::new();
        let mut ids: Vec<ObjectId> = Vec::with_capacity(self.children.len());
        for entry in &self.children {
            if seen.insert(entry.widget_id, ()).is_none() {
                ids.push(entry.widget_id);
            }
        }
        ids
    }

    fn has_child(&self, id: ObjectId) -> bool {
        self.members.contains_key(&id)
    }

    fn widget_count(&self) -> usize {
        self.members.len()
    }

    fn index_of(&self, id: ObjectId) -> Option<usize> {
        let mut seen: HashMap<ObjectId, ()> = HashMap::new();
        for entry in &self.children {
            if seen.insert(entry.widget_id, ()).is_none() && entry.widget_id == id {
                return Some(seen.len() - 1);
            }
        }
        None
    }

    fn child_rect(&self, id: ObjectId, rect: Rect) -> Option<Rect> {
        // The entry list is addressable by id, so this is a direct lookup rather than a full
        // `update` pass: the child's hint and its constraint decide its rectangle.
        if !self.has_child(id) {
            return None;
        }
        let entry = self.children.iter().find(|entry| entry.widget_id == id)?;
        let child_size = entry.size_hint.unwrap_or(Size::new(0, 0));
        let constrained_size = entry
            .constraint
            .as_ref()
            .map(|constraint| constraint.apply(child_size))
            .unwrap_or(child_size);
        Some(entry.position.resolve(rect.size(), constrained_size))
    }

    fn clear(&mut self) {
        self.clear_children();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::HashMap;

    /// Minimal owned widget used to exercise the layout's `add_child` path.
    struct TestWidget {
        id: ObjectId,
        size: Size,
    }
    impl TestWidget {
        fn new(id: ObjectId, width: u32, height: u32) -> Self {
            Self { id, size: Size::new(width, height) }
        }
    }
    impl crate::event::EventHandler for TestWidget {
        fn handle_event(&mut self, _event: &crate::event::Event) {}
    }
    impl Widget for TestWidget {
        fn id(&self) -> ObjectId {
            self.id
        }
        fn size_hint(&self) -> Size {
            self.size
        }
    }

    // ── S-56: identity and geometry stay aligned across add/remove ──────────────────

    #[test]
    fn remove_keeps_identity_and_geometry_aligned() {
        let mut layout = AbsoluteLayout::new();
        layout.add_widget(1, 0);
        layout.set_position(0, AbsolutePosition::new(10, 10));
        layout.add_child(Box::new(TestWidget::new(2, 20, 20)), AbsolutePosition::new(50, 50));

        assert_eq!(layout.child_count(), 2);
        layout.remove_widget(1);
        assert_eq!(layout.child_count(), 1, "removing an id-only child must drop its slot");

        let mut rects = HashMap::new();
        layout.update(Rect::new(0, 0, 100, 100), &mut |id, rect| {
            rects.insert(id, rect);
        });

        assert_eq!(rects.len(), 1, "the deleted sibling is gone from the update");
        assert_eq!(
            rects.get(&2),
            Some(&Rect::new(50, 50, 20, 20)),
            "the survivor keeps its own geometry, not the deleted sibling's"
        );
    }

    #[test]
    fn removing_any_position_keeps_survivors_aligned() {
        let mut layout = AbsoluteLayout::new();
        for (id, x) in [(1u64, 10i32), (2, 20), (3, 30)] {
            layout.add_widget(id, 0);
            let index = layout.child_count() - 1;
            layout.set_position(index, AbsolutePosition::new(x, 0));
        }
        layout.remove_widget(2); // middle

        assert_eq!(layout.child_ids(), vec![1, 3]);
        let mut rects = HashMap::new();
        layout.update(Rect::new(0, 0, 100, 100), &mut |id, rect| {
            rects.insert(id, rect);
        });
        assert_eq!(rects.get(&1).map(|r| r.x), Some(10));
        assert_eq!(rects.get(&3).map(|r| r.x), Some(30));
    }

    /// RW-50: a host dragging one node addresses it by id, not by the layout's vector index.
    #[test]
    fn a_child_can_be_moved_by_id() {
        let mut layout = AbsoluteLayout::new();
        layout.add_child(Box::new(TestWidget::new(1, 20, 20)), AbsolutePosition::new(10, 10));
        layout.add_child(Box::new(TestWidget::new(2, 30, 30)), AbsolutePosition::new(50, 50));

        assert!(layout.set_position_for_point(2, Point::new(5, 7)));
        let moved = layout.position_of(2).expect("id 2 is a child");
        assert_eq!((moved.x, moved.y), (5, 7), "the offset moved");
        assert_eq!(moved.width, None, "the drag must not invent an explicit size");
        assert_eq!(
            layout.rect_for(2, Rect::new(0, 0, 200, 200)),
            Some(Rect::new(5, 7, 30, 30)),
            "the resolved rect uses the child's own size hint"
        );

        // A rect-addressed write replaces the whole position, so `fill` cannot keep overriding it.
        assert!(layout.set_rect_for(2, Rect::new(1, 2, 40, 50)));
        let placed = layout.position_of(2).expect("id 2 is a child");
        assert_eq!((placed.x, placed.y), (1, 2));
        assert_eq!((placed.width, placed.height), (Some(40), Some(50)));

        // An unknown id is reported rather than silently ignored.
        assert!(!layout.set_position_for_point(999, Point::new(0, 0)));
        assert!(layout.position_of(999).is_none());
        assert!(layout.set_position_for(1, AbsolutePosition::fill()));
        assert!(layout.position_of(1).is_some_and(|position| position.fill));
    }

    #[test]
    fn duplicate_register_does_not_add_a_second_entry() {
        let mut layout = AbsoluteLayout::new();
        layout.add_widget(1, 0);
        layout.add_widget(1, 0);
        assert_eq!(layout.child_count(), 1);
        assert_eq!(layout.child_ids(), vec![1]);
    }

    // ── S-55: `dyn Layout::clear` must reach the concrete clear_children ─────────────

    #[test]
    fn dyn_clear_removes_absolute_children() {
        let mut layout: Box<dyn Layout> = Box::new(AbsoluteLayout::new());
        layout.add_widget(1, 0);
        layout.add_widget(2, 0);
        assert!(layout.has_child(1));

        layout.clear();
        assert!(!layout.has_child(1));
        assert!(!layout.has_child(2));
        assert!(layout.child_ids().is_empty());

        // A repeat clear is a no-op, not a panic or a re-emission.
        layout.clear();
        assert!(layout.child_ids().is_empty());
    }

    #[test]
    fn test_absolute_position() {
        let pos =
            AbsolutePosition::new(100, 100).with_size(50, 50).with_anchor_only(Anchor::Center);
        let rect = pos.to_rect(Size::new(200, 200), Size::new(50, 50));
        assert_eq!(rect.x, 75);
        assert_eq!(rect.y, 75);
        assert_eq!(rect.width, 50);
        assert_eq!(rect.height, 50);
    }
    #[test]
    fn test_constraint() {
        let constraint = Constraint::new()
            .with_min_width(50)
            .with_max_width(100)
            .with_min_height(50)
            .with_max_height(100);
        let size = constraint.apply(Size::new(200, 200));
        assert_eq!(size.width, 100);
        assert_eq!(size.height, 100);
        let size = constraint.apply(Size::new(30, 30));
        assert_eq!(size.width, 50);
        assert_eq!(size.height, 50);
    }
    #[test]
    fn test_aspect_ratio() {
        let constraint = Constraint::new().with_aspect_ratio(2.0);
        let size = constraint.apply(Size::new(200, 100));
        assert_eq!(size.width, 200);
        assert_eq!(size.height, 100);
        let size = constraint.apply(Size::new(200, 200));
        assert_eq!(size.width, 200);
        assert_eq!(size.height, 100);
    }

    /// `to_rect_in_parent` measures the anchor from the **parent's** edge, which is what
    /// "the bottom-right corner of the window" actually means. `to_rect` measures it against
    /// the child's own box and is unchanged, so both spellings now exist and differ.
    #[test]
    fn anchored_in_parent_pins_to_the_parents_edges() {
        let parent = Size::new(400, 300);
        let child = Size::new(60, 40);

        // 8px in from the bottom-right, whatever the parent's size.
        let corner = AbsolutePosition::new(8, 8)
            .with_anchor_only(Anchor::BottomRight)
            .to_rect_in_parent(parent, child);
        assert_eq!(corner, Rect::new(400 - 60 - 8, 300 - 40 - 8, 60, 40));

        // Centred, with the offsets acting as a nudge.
        let centred = AbsolutePosition::new(0, 0)
            .with_anchor_only(Anchor::Center)
            .to_rect_in_parent(parent, child);
        assert_eq!(centred, Rect::new(170, 130, 60, 40));

        // Top-left is the identity: x/y stay absolute.
        let top_left = AbsolutePosition::new(5, 6)
            .with_anchor_only(Anchor::TopLeft)
            .to_rect_in_parent(parent, child);
        assert_eq!(top_left, Rect::new(5, 6, 60, 40));

        // And it genuinely differs from the self-relative spelling for the same anchor.
        let position = AbsolutePosition::new(400, 300).with_anchor_only(Anchor::BottomRight);
        assert_eq!(
            position.to_rect(parent, child),
            Rect::new(400 - 60, 300 - 40, 60, 40),
            "the old spelling places the child's own corner at the given point"
        );
        assert_eq!(
            position.to_rect_in_parent(parent, child),
            Rect::new(400 - 60 - 400, 300 - 40 - 300, 60, 40),
            "the new spelling treats the point as an inset from the parent's edge"
        );
    }

    /// Anchors now express declarative-UI placement: a fill position tracks the parent,
    /// per-edge margins inset it, and a baseline anchor lines text up on its own baseline.
    #[test]
    fn fill_margins_and_baseline_express_declarative_anchors() {
        let parent = Size::new(200, 100);
        let filled = AbsolutePosition::fill()
            .with_margins(4, 6, 8, 10)
            .to_rect_in_parent(parent, Size::new(10, 10));
        assert_eq!(filled, Rect::new(4, 6, 200 - 4 - 8, 100 - 6 - 10));

        let centred = AbsolutePosition::center_in().to_rect_in_parent(parent, Size::new(20, 40));
        assert_eq!(centred, Rect::new(90, 30, 20, 40));

        let baseline = AbsolutePosition::new(10, 50)
            .with_anchor_only(Anchor::BaselineLeft)
            .with_baseline(12)
            .to_rect_in_parent(parent, Size::new(30, 20));
        assert_eq!(baseline, Rect::new(10, 38, 30, 20));

        // Interpolation is the animation primitive for an anchored child.
        let animated = AbsolutePosition::lerp(
            AbsolutePosition::new(0, 0),
            AbsolutePosition::new(100, 40).with_size(20, 20),
            0.5,
        );
        assert_eq!((animated.x, animated.y), (50, 20));
        assert_eq!(
            (animated.width, animated.height),
            (Some(20), Some(20)),
            "an unset size keeps the defined endpoint rather than interpolating from zero"
        );
    }

    /// `AbsoluteLayout` honours a fill position and per-edge margins, not just the pure
    /// `AbsolutePosition` resolver.
    #[test]
    fn the_layout_applies_fill_and_margins() {
        let mut layout = AbsoluteLayout::new();
        layout.add_widget(1, 0);
        layout.set_position(0, AbsolutePosition::fill().with_margins(4, 6, 8, 10));
        let rects = layout.layout(Rect::new(0, 0, 200, 100));
        assert_eq!(rects[0], Rect::new(4, 6, 188, 84));

        // A position with no fill and no margins keeps the historical self-relative answer.
        layout.set_position(0, AbsolutePosition::new(10, 20));
        let rects = layout.layout(Rect::new(0, 0, 200, 100));
        assert_eq!(rects[0], Rect::new(10, 20, 0, 0));
    }

    /// DX-12: the index-addressed getters read `*_at`, and the old spelling still answers.
    ///
    /// `position_of` is addressed by control id, so the index-addressed pair was the odd one out
    /// (`get_position` / `get_constraint` next to a bare-noun `position_of`). The rename follows
    /// the crate's no-`get_` getter convention; the old names stay as delegating shims so a 4.1
    /// caller keeps compiling.
    #[test]
    fn the_index_addressed_getters_use_the_at_spelling() {
        let mut layout = AbsoluteLayout::new();
        layout.add_widget(7, 0);
        layout.set_position(0, AbsolutePosition::new(10, 20));
        assert_eq!(layout.position_at(0), layout.position_of(7));
        assert!(layout.constraint_at(0).is_none(), "no constraint was set");
        assert_eq!(layout.position_at(9), None, "an out-of-range index has no position");

        #[allow(deprecated)]
        {
            assert_eq!(layout.get_position(0), layout.position_at(0));
            assert_eq!(layout.get_constraint(0).is_none(), layout.constraint_at(0).is_none());
        }
    }

    /// A transition owns the clock, advances over frames, and reports when it is at rest.
    #[test]
    fn a_transition_animates_an_anchored_child_over_frames() {
        let from = AbsolutePosition::new(0, 0);
        let to = AbsolutePosition::new(100, 40);
        let mut transition =
            AbsoluteTransition::new(from, to, 200).with_easing(TransitionEasing::Smooth);
        assert!(transition.is_animating());
        assert_eq!(transition.sample().x, 0, "the first frame starts at the origin");
        assert!(transition.advance(100));
        assert_eq!(transition.progress(), 0.5);
        assert_eq!(transition.sample().x, 50);
        assert!(!transition.advance(100), "the last frame ends the transition");
        assert_eq!(transition.sample().x, 100);

        // A zero-duration transition is already complete.
        let mut instant = AbsoluteTransition::new(from, to, 0);
        assert!(!instant.advance(16));
        assert_eq!(instant.sample().x, 100);
        assert_eq!(instant.finish().x, 100);
    }

    /// The anchor's axis decomposition must be a total function that agrees with the nine
    /// explicit variants — the property that makes it safe to use as the single source.
    #[test]
    fn every_anchor_decomposes_onto_its_axes() {
        for (anchor, horizontal, vertical) in [
            (Anchor::TopLeft, HorizontalAnchor::Start, VerticalAnchor::Start),
            (Anchor::TopCenter, HorizontalAnchor::Center, VerticalAnchor::Start),
            (Anchor::TopRight, HorizontalAnchor::End, VerticalAnchor::Start),
            (Anchor::CenterLeft, HorizontalAnchor::Start, VerticalAnchor::Center),
            (Anchor::Center, HorizontalAnchor::Center, VerticalAnchor::Center),
            (Anchor::CenterRight, HorizontalAnchor::End, VerticalAnchor::Center),
            (Anchor::BottomLeft, HorizontalAnchor::Start, VerticalAnchor::End),
            (Anchor::BottomCenter, HorizontalAnchor::Center, VerticalAnchor::End),
            (Anchor::BottomRight, HorizontalAnchor::End, VerticalAnchor::End),
        ] {
            assert_eq!(anchor.horizontal(), horizontal, "{anchor:?}");
            assert_eq!(anchor.vertical(), vertical, "{anchor:?}");
        }
    }

    /// G-402: the entry list no longer owns widgets, so the layout can join a `Send` registry.
    #[test]
    fn absolute_layout_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<AbsoluteLayout>();
    }
}
