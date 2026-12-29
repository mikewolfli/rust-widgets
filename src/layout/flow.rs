// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;
use super::hints::ChildInfo;
use super::types::LayoutContext;
use super::Layout;
use crate::compat::{Any, Box, Vec};
use crate::core::{ObjectId, Rect, Size, TextDirection};
use crate::widget::Widget;
use core::cell::RefCell;
use core::fmt;

/// Internal child entry: the widget id and the size the widget reported when it was added.
///
/// # Why no `Box<dyn Widget>`
///
/// Holding the widget made the layout `!Send` (so it could not join the shared layout
/// registry) and bypassed the crate's id-based layout protocol. The hint is the one fact this
/// layout needs from the widget, so it is captured at registration and the widget is dropped;
/// a caller that has the live widget (or richer hints) supplies them through
/// [`Layout::arrange`](crate::layout::Layout::arrange) (G-402).
struct FlowChild {
    widget_id: ObjectId,
    /// Default size used when no hint is supplied for this child.
    default_size: Size,
}

impl FlowChild {
    fn size_hint(&self) -> Size {
        self.default_size
    }
}
/// Direction of child arrangement in a flow layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlowDirection {
    /// Children are laid out left to right; wrapping starts a new row below.
    #[default]
    Horizontal,
    /// Children are laid out top to bottom; wrapping starts a new column to
    /// the right.
    Vertical,
}
/// Alignment strategy for items within each flow line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlowAlignment {
    /// Items are packed against the start edge, honouring [`FlowLayoutConfig::spacing`].
    #[default]
    Start,
    /// Items are grouped in the middle of the content box. The offset is
    /// computed from the *total* item extent including spacing, applied
    /// identically on both axes.
    Center,
    /// Items are packed against the far edge of the content box.
    End,
    /// Free space is distributed *between* items, leaving no space at either
    /// end. With a single item this is a no-op, and if the items overflow the
    /// spacing becomes negative.
    SpaceBetween,
    /// Free space is placed before, between, and after items. Unlike
    /// [`FlowAlignment::SpaceBetween`] this also applies with a single item.
    SpaceAround,
}
/// Configuration for a flow layout: direction, alignment, spacing, padding, and wrapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowLayoutConfig {
    /// Axis along which children are arranged.
    pub direction: FlowDirection,
    /// How items are positioned within each line after the flow pass.
    pub alignment: FlowAlignment,
    /// Gap in logical pixels between adjacent items, and between wrapped lines.
    /// May be negative. Defaults to `8`.
    pub spacing: i32,
    /// Inset in logical pixels applied on **all four** sides of the available
    /// rectangle before children are placed, and included in
    /// [`FlowLayout::preferred_size`]. Defaults to `8`.
    pub padding: i32,
    /// When `true`, items that would cross the far edge of the content box
    /// start a new line (or column) instead of overflowing. Defaults to `false`.
    pub wrap: bool,
}
impl Default for FlowLayoutConfig {
    fn default() -> Self {
        Self {
            direction: FlowDirection::Horizontal,
            alignment: FlowAlignment::Start,
            spacing: 8,
            padding: 8,
            wrap: false,
        }
    }
}
/// The last nominal layout, paired with every input the solve read (LAY-005).
///
/// `child_rect` answers a one-child query from this snapshot instead of re-running the
/// wrap-and-place solve (G-158). The inputs — the rect, the config, the reading direction
/// and the child-size revision — are compared on every hit, so a mutation through any
/// entry point (including the documented manual [`FlowLayout::invalidate_size_cache`] for
/// a live child's changed hint) forces the same re-solve the trait default performed.
#[derive(Debug)]
struct FlowLayoutSnapshot {
    rect: Rect,
    config: FlowLayoutConfig,
    text_direction: TextDirection,
    size_revision: u64,
    entries: Vec<(ObjectId, Rect)>,
}

/// A flow layout that arranges children sequentially in a given direction.
///
/// Supports wrapping when `wrap` is enabled in the config — children
/// overflow to the next line (for horizontal) or column (for vertical).
pub struct FlowLayout {
    config: FlowLayoutConfig,
    children: Vec<FlowChild>,
    /// Reading direction. `None` follows [`crate::core::default_text_direction`] (the locale /
    /// language default), while an explicit value pins this layout. The getter always answers an
    /// effective direction, so every caller sees the same value the placement used.
    text_direction: Option<TextDirection>,
    /// Bumped by every mutation that can change what the children measure as.
    ///
    /// [`Self::child_sizes`] is asked for by `preferred_size`, `minimum_size`, `arrange` and
    /// the two update paths, and a `size_hint` may contain text measurement. Without a
    /// cross-pass cache one measurement pass re-asked every child two or three times (C-26).
    size_revision: u64,
    /// The last measured `Vec<Size>`, paired with the revision it was measured at.
    ///
    /// `RefCell` because every reader takes `&self` (`Layout`'s measure methods are
    /// immutable); the cache is a pure memo of an immutable-for-this-revision answer.
    /// [`Self::invalidate_size_cache`] is the hook for a live child whose own hint changed
    /// without a structural mutation.
    size_cache: RefCell<Option<(u64, Vec<Size>)>>,
    /// The last nominal layout and the inputs it was computed from (LAY-005); see
    /// [`FlowLayoutSnapshot`].
    last_layout: RefCell<Option<FlowLayoutSnapshot>>,
}
impl fmt::Debug for FlowLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FlowLayout")
            .field("config", &self.config)
            .field("children", &format_args!("{} children", self.children.len()))
            .finish()
    }
}
impl FlowLayout {
    /// Creates an empty layout with the default configuration (horizontal,
    /// start-aligned, spacing 8, padding 8, wrapping off).
    pub fn new() -> Self {
        Self {
            config: FlowLayoutConfig::default(),
            children: Vec::new(),
            text_direction: None,
            size_revision: 0,
            size_cache: RefCell::new(None),
            last_layout: RefCell::new(None),
        }
    }
    /// Creates an empty layout with the supplied configuration.
    pub fn with_config(mut config: FlowLayoutConfig) -> Self {
        // Negative padding has no defined meaning and previously reached `2 * padding as u32`,
        // which overflowed in debug builds. Reject it here so every entry point (construction,
        // field, and device-scaled reads) agrees on a non-negative inset.
        if config.padding < 0 {
            log::warn!(
                "FlowLayout: negative padding {} is undefined; treating it as 0",
                config.padding
            );
            config.padding = 0;
        }
        Self {
            config,
            children: Vec::new(),
            text_direction: None,
            size_revision: 0,
            size_cache: RefCell::new(None),
            last_layout: RefCell::new(None),
        }
    }

    /// Drops the cached child measurements and advances the revision.
    ///
    /// Every structural mutation calls this. A caller that mutates a live child in place (so
    /// its [`Widget::size_hint`] changed without this layout seeing the mutation) must call it
    /// too; otherwise the previous pass's sizes are reused, which is the cache contract.
    pub fn invalidate_size_cache(&mut self) {
        self.size_revision = self.size_revision.wrapping_add(1);
        *self.size_cache.get_mut() = None;
    }

    /// The reading direction used when placing children.
    pub fn text_direction(&self) -> TextDirection {
        self.text_direction.unwrap_or_else(crate::core::default_text_direction)
    }

    /// Sets the reading direction.
    ///
    /// Right-to-left mirrors every child horizontally inside the content box, so the first
    /// child of a horizontal flow begins at the right edge and a wrapped line runs towards
    /// the left. The sizes and the wrap decision are unchanged; only the physical origin is
    /// mirrored, which is what makes an RTL flow read in the same order as its text.
    pub fn set_text_direction(&mut self, direction: TextDirection) {
        self.text_direction = Some(direction);
    }
    /// Appends a widget, capturing its current [`Widget::size_hint`] as its default size.
    ///
    /// The layout does not retain the widget (see the child-entry docs): a later hint change
    /// is supplied through the hint channel, or through [`Self::set_child_size`]. Children are
    /// laid out in insertion order.
    pub fn add_child(&mut self, child: Box<dyn Widget>) {
        let widget_id = child.id();
        let default_size = child.size_hint();
        self.children.push(FlowChild { widget_id, default_size });
        self.invalidate_size_cache();
    }
    /// Removes the child at `index`.
    ///
    /// Returns `None` as it always has for children registered by id only: the layout does
    /// not own widgets, so there is nothing to hand back. The entry is removed either way.
    pub fn remove_child(&mut self, index: usize) -> Option<Box<dyn Widget>> {
        if index < self.children.len() {
            self.children.remove(index);
            self.invalidate_size_cache();
        }
        None
    }
    /// Override the recorded size for a child.
    ///
    /// The recorded size is the only size source for children registered by id
    /// ([`Layout::add_widget`]) and the size captured from a child added with
    /// [`FlowLayout::add_child`]. Changing it is how a caller whose child's hint changed
    /// in place tells this layout about the change; a caller that has `ChildInfo` values
    /// can instead pass them to [`Layout::arrange`]. It is a no-op when no child has the
    /// given id.
    pub fn set_child_size(&mut self, widget_id: ObjectId, size: Size) {
        if let Some(child) = self.children.iter_mut().find(|c| c.widget_id == widget_id) {
            if child.default_size != size {
                child.default_size = size;
                self.invalidate_size_cache();
            }
        }
    }

    /// Removes every child, returning no ownership (owned widgets are dropped).
    pub fn clear_children(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.invalidate_size_cache();
        }
    }
    /// Returns the number of children currently registered.
    pub fn child_count(&self) -> usize {
        self.children.len()
    }

    /// Provides the measured child sizes to `read`, measuring at most once per revision.
    ///
    /// Every size consumer in this file goes through here. The first consumer after a
    /// mutation measures every child's hint once and stores the result; `preferred_size`,
    /// `minimum_size`, `layout`, `arrange` and both update paths then reuse that same
    /// `Vec<Size>` until the next mutation (C-26).
    fn child_sizes<R>(&self, read: impl FnOnce(&[Size]) -> R) -> R {
        {
            let cache = self.size_cache.borrow();
            if let Some((revision, sizes)) = cache.as_ref() {
                if *revision == self.size_revision {
                    return read(sizes);
                }
            }
        }
        let sizes: Vec<Size> = self.children.iter().map(|child| child.size_hint()).collect();
        *self.size_cache.borrow_mut() = Some((self.size_revision, sizes));
        let cache = self.size_cache.borrow();
        let (_, sizes) = cache.as_ref().expect(
            "the size cache must be Some immediately after it is filled; the previous line installed it for this revision",
        );
        read(sizes)
    }

    /// Computes a rectangle for each child, in the order the children were
    /// added.
    ///
    /// `available_rect` is the layout's own area in parent-relative logical
    /// pixels; the returned rectangles use the same coordinate space, already
    /// inset by [`FlowLayoutConfig::padding`]. A child whose size hint exceeds
    /// the remaining space is still placed at the next slot and is allowed to
    /// overflow when `wrap` is off.
    pub fn layout(&self, available_rect: Rect) -> Vec<Rect> {
        self.child_sizes(|sizes| self.layout_sized(available_rect, sizes))
    }
    /// Lays `sizes` out, one entry per child, in flow order.
    ///
    /// # Why the sizes are a parameter
    ///
    /// [`layout`](Self::layout) reads them from the children's own `size_hint`; the hint-aware
    /// [`Layout::arrange`] path reads them from the caller's `ChildInfo`. Both then run the
    /// same line breaker — `wrap::break_lines` and `wrap::place_lines`, the implementation
    /// `WrapLayout` uses too — so "where does this line end" has one answer in the crate
    /// (LAY-N08).
    fn layout_sized(&self, available_rect: Rect, sizes: &[Size]) -> Vec<Rect> {
        self.layout_sized_with(available_rect, sizes, self.config.spacing, self.config.padding)
    }

    /// The hint-aware arrangement with the gap and padding as parameters (LAY-003).
    ///
    /// [`Layout::arrange`] passes the configured values (the nominal path),
    /// and [`Layout::arrange_with_context`] passes the
    /// device-scaled ones; the child-size resolution and the solver are shared so the two
    /// entries cannot disagree about anything but the scale.
    fn arrange_sized_with(
        &self,
        rect: Rect,
        children: &[ChildInfo],
        spacing: i32,
        padding: i32,
        out: &mut dyn FnMut(ObjectId, Rect),
    ) {
        self.child_sizes(|fallback| {
            let sizes: Vec<Size> = self
                .children
                .iter()
                .enumerate()
                .map(|(index, child)| {
                    let hint = fallback.get(index).copied().unwrap_or_else(|| child.size_hint());
                    ChildInfo::find_at(children, index, child.widget_id)
                        .map_or(hint, |info| info.resolved_size(hint))
                })
                .collect();
            for (index, child_rect) in
                self.layout_sized_with(rect, &sizes, spacing, padding).into_iter().enumerate()
            {
                if let Some(child) = self.children.get(index) {
                    out(child.widget_id, child_rect);
                }
            }
        });
    }
    /// The body of [`layout_sized`](Self::layout_sized) with the gap and padding as parameters.
    ///
    /// Splitting them out is what lets [`Layout::update_with_context`] scale the device-sensitive
    /// numbers without a second copy of the solver (the previous shape had no context-aware path
    /// at all, so a flow inside a scaled window kept nominal gaps).
    fn layout_sized_with(
        &self,
        available_rect: Rect,
        sizes: &[Size],
        spacing: i32,
        padding: i32,
    ) -> Vec<Rect> {
        // S-47: clamp a negative padding (which a directly-mutated config could still hold)
        // before the `* 2 as u32` so the inset arithmetic can never overflow; a huge positive
        // padding saturates the content rect to zero instead of folding the error into a
        // bogus geometry.
        let padding = padding.max(0);
        let content_rect = Rect::new(
            available_rect.x.saturating_add(padding),
            available_rect.y.saturating_add(padding),
            available_rect.width.saturating_sub(2 * padding as u32),
            available_rect.height.saturating_sub(2 * padding as u32),
        );
        let direction = match self.config.direction {
            FlowDirection::Horizontal => crate::layout::WrapDirection::Horizontal,
            FlowDirection::Vertical => crate::layout::WrapDirection::Vertical,
        };
        let available_main = match direction {
            crate::layout::WrapDirection::Horizontal => content_rect.width,
            crate::layout::WrapDirection::Vertical => content_rect.height,
        } as i32;
        let lines = crate::layout::wrap::break_lines(
            sizes,
            direction,
            spacing,
            available_main,
            self.config.wrap,
        );
        let mut rects = crate::layout::wrap::place_lines(
            sizes,
            &lines,
            direction,
            self.wrap_alignment(),
            spacing,
            // A flow has one spacing for both axes; `run_spacing` is the wrap layout's split of
            // the two, and a flow is the `None` case.
            spacing,
            content_rect,
        );
        if self.text_direction().is_right_to_left() {
            crate::layout::wrap::mirror_horizontally(&mut rects, content_rect);
        }
        rects
    }
    /// The flow alignment expressed in the shared wrap vocabulary.
    ///
    /// The two enums carry the same five names; keeping the conversion in one place means a
    /// future variant has one compiler error to point at instead of silently falling through a
    /// `_` arm to `Start`.
    fn wrap_alignment(&self) -> crate::layout::WrapAlignment {
        match self.config.alignment {
            FlowAlignment::Start => crate::layout::WrapAlignment::Start,
            FlowAlignment::Center => crate::layout::WrapAlignment::Center,
            FlowAlignment::End => crate::layout::WrapAlignment::End,
            FlowAlignment::SpaceBetween => crate::layout::WrapAlignment::SpaceBetween,
            FlowAlignment::SpaceAround => crate::layout::WrapAlignment::SpaceAround,
        }
    }
    /// Returns the size the layout would like for its children, including
    /// [`FlowLayoutConfig::padding`] on both sides.
    ///
    /// This ignores `wrap` entirely even though [`FlowLayout::layout`] honours
    /// it, so a wrapping layout reports the size needed to keep everything on
    /// one line rather than the wrapped footprint. Gaps are counted between
    /// children only, never around them.
    pub fn preferred_size(&self) -> Size {
        // S-46: `spacing` is documented to allow negative values, so it must be summed as a
        // signed quantity. The old body cast it to `u32` first, which overflowed (debug panic)
        // or wrapped (release) for `spacing = -1`. Accumulate in `i64`, then clamp to zero.
        let count = self.children.len() as i32;
        let gap_total: i64 =
            if count > 1 { (count - 1) as i64 * self.config.spacing as i64 } else { 0 };
        // S-47: a negative padding is rejected at construction, and clamped here as a second
        // line of defence so a directly-mutated config cannot overflow the `* 2`.
        let padding = self.config.padding.max(0) as i64;
        // Clamp the accumulated extent into the representable range so a huge positive
        // padding saturates instead of wrapping around to a bogus small size (S-47).
        let clamp_extent = |v: i64| -> u32 { v.clamp(0, u32::MAX as i64) as u32 };
        self.child_sizes(|sizes| match self.config.direction {
            FlowDirection::Horizontal => {
                let width: i64 =
                    sizes.iter().map(|size| size.width as i64).sum::<i64>() + gap_total;
                let height: i64 = sizes.iter().map(|size| size.height as i64).max().unwrap_or(0);
                Size::new(clamp_extent(width + 2 * padding), clamp_extent(height + 2 * padding))
            }
            FlowDirection::Vertical => {
                let height: i64 =
                    sizes.iter().map(|size| size.height as i64).sum::<i64>() + gap_total;
                let width: i64 = sizes.iter().map(|size| size.width as i64).max().unwrap_or(0);
                Size::new(clamp_extent(width + 2 * padding), clamp_extent(height + 2 * padding))
            }
        })
    }
}
crate::impl_default_via_new!(FlowLayout);

impl Layout for FlowLayout {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    /// The one-line footprint: what this flow would occupy without wrapping.
    fn size_hint(&self) -> Size {
        self.preferred_size()
    }

    /// The floor: the largest child on the cross axis, and either the largest child (when
    /// wrapping is allowed) or the whole run on the main axis.
    fn minimum_size(&self) -> Size {
        let padding = (self.config.padding.max(0) as u32).saturating_mul(2);
        self.child_sizes(|sizes| {
            let mut main = 0u32;
            let mut cross = 0u32;
            for size in sizes {
                let (child_main, child_cross) = match self.config.direction {
                    FlowDirection::Horizontal => (size.width, size.height),
                    FlowDirection::Vertical => (size.height, size.width),
                };
                main = if self.config.wrap {
                    main.max(child_main)
                } else {
                    main.saturating_add(child_main)
                };
                cross = cross.max(child_cross);
            }
            match self.config.direction {
                FlowDirection::Horizontal => {
                    Size::new(main.saturating_add(padding), cross.saturating_add(padding))
                }
                FlowDirection::Vertical => {
                    Size::new(cross.saturating_add(padding), main.saturating_add(padding))
                }
            }
        })
    }

    /// The wrapped height at a given width, which is the question a height-for-width parent
    /// asks a horizontal flow. A vertical flow's height does not depend on its width.
    fn height_for_width(&self, width: u32, height: u32) -> u32 {
        if self.config.direction != FlowDirection::Horizontal {
            return height;
        }
        let padding = self.config.padding.max(0);
        let inner = width.saturating_sub((padding as u32).saturating_mul(2));
        if inner == 0 || self.children.is_empty() {
            return height;
        }
        self.child_sizes(|sizes| {
            let lines = crate::layout::wrap::break_lines(
                sizes,
                crate::layout::WrapDirection::Horizontal,
                self.config.spacing,
                inner as i32,
                self.config.wrap,
            );
            let row_heights: i32 = lines
                .iter()
                .map(|line| line.iter().map(|index| sizes[*index].height as i32).max().unwrap_or(0))
                .sum();
            let gaps = (lines.len() as i32 - 1).max(0) * self.config.spacing;
            (row_heights + gaps + 2 * padding).max(0) as u32
        })
    }

    fn add_widget(&mut self, widget_id: ObjectId, _stretch: u32) {
        // Push to the unified children list so layout and update stay in sync.
        if !self.children.iter().any(|c| c.widget_id == widget_id) {
            // Use a reasonable default size (100x100) so layout doesn't collapse
            // children added without a widget reference. The caller can later
            // set the actual size via `set_child_size` or by supplying `ChildInfo`
            // through `arrange`.
            self.children.push(FlowChild { widget_id, default_size: Size::new(100, 100) });
            self.invalidate_size_cache();
        }
    }

    fn remove_widget(&mut self, widget_id: ObjectId) {
        let before = self.children.len();
        self.children.retain(|c| c.widget_id != widget_id);
        if self.children.len() != before {
            self.invalidate_size_cache();
        }
    }

    fn update(&self, rect: Rect, widgets: &mut dyn FnMut(ObjectId, Rect)) {
        let positions = self.layout(rect);
        for (i, child_rect) in positions.iter().enumerate() {
            if let Some(child) = self.children.get(i) {
                widgets(child.widget_id, *child_rect);
            }
        }
        // The nominal emissions are captured with the inputs the solve read, so `child_rect`
        // can answer a one-child query from the snapshot (LAY-005) instead of re-solving.
        let entries: Vec<(ObjectId, Rect)> = self
            .children
            .iter()
            .zip(positions.iter())
            .map(|(child, child_rect)| (child.widget_id, *child_rect))
            .collect();
        *self.last_layout.borrow_mut() = Some(FlowLayoutSnapshot {
            rect,
            config: self.config,
            text_direction: self.text_direction(),
            size_revision: self.size_revision,
            entries,
        });
    }

    // G-403: the trait no longer defaults these entries; each forward reproduces the previous fallback behaviour.
    fn arrange_with_context(
        &self,
        rect: Rect,
        children: &[ChildInfo],
        context: &LayoutContext,
        out: &mut dyn FnMut(ObjectId, Rect),
    ) {
        // LAY-003: the context is consumed, not dropped. Gap and padding follow the
        // **larger** of the layout scale and the text scale — the same reading
        // `update_with_context` below applies, because a device whose text is set larger
        // needs more room between controls even at the same DPI. The context's remaining
        // field, `min_touch_size`, has no meaningful use on this entry: the hint-aware path
        // is a geometry query callers pin against exact rects, so growing a child here
        // would break that contract — the touch floor stays an update-path concern.
        let scale = context.layout_scale.max(context.font_scale);
        let spacing = (self.config.spacing as f32 * scale).round() as i32;
        let padding = (self.config.padding.max(0) as f32 * scale).round() as i32;
        self.arrange_sized_with(rect, children, spacing, padding, out);
    }

    /// The one-child query, answered from the cached nominal layout while every input the
    /// solve read still matches (LAY-005): a hit test must not re-run the wrap-and-place
    /// solve. Otherwise it falls back to the trait default's update-and-capture, which is
    /// also what repopulates the snapshot.
    fn child_rect(&self, id: ObjectId, rect: Rect) -> Option<Rect> {
        if !self.has_child(id) {
            return None;
        }
        if let Some(snapshot) = self.last_layout.borrow().as_ref() {
            if snapshot.rect == rect
                && snapshot.config == self.config
                && snapshot.text_direction == self.text_direction()
                && snapshot.size_revision == self.size_revision
            {
                return snapshot.entries.iter().find(|(child, _)| *child == id).map(|(_, r)| *r);
            }
        }
        let mut found = None;
        self.update(rect, &mut |child, child_rect| {
            if child == id && found.is_none() {
                found = Some(child_rect);
            }
        });
        found
    }

    /// Lays the children out from their own hints (LAY-N01).
    ///
    /// [`update`](Self::update) reads each child widget's
    /// [`size_hint`](crate::widget::Widget::size_hint); this path prefers the caller's
    /// [`ChildInfo`] and falls back to that same `size_hint` for an axis the child left
    /// unconstrained. A declarative flow (whose children were added by id and therefore have no
    /// widget to ask) keeps its `100x100` default in both paths.
    fn arrange(&self, rect: Rect, children: &[ChildInfo], out: &mut dyn FnMut(ObjectId, Rect)) {
        // The nominal path keeps the configured gap and padding so every existing caller's
        // geometry is byte-identical; `LayoutContext::default()` is deliberately not used
        // here, because it reads the platform's text scale and is not the nominal answer.
        self.arrange_sized_with(rect, children, self.config.spacing, self.config.padding, out);
    }

    /// The device-aware path (BLUE22 §B.6 rule 7 for this layout).
    ///
    /// Gap and padding follow the **larger** of the layout scale and the text scale, the same
    /// reading [`WrapLayout`](crate::layout::WrapLayout) uses: a HiDPI screen needs more logical
    /// spacing, and a larger text preference needs more room between controls even at the same
    /// DPI. `FlowLayout` had no context-aware path at all, so a flow inside a scaled window kept
    /// nominal gaps while every sibling layout grew its own.
    fn update_with_context(
        &self,
        rect: Rect,
        context: &LayoutContext,
        widgets: &mut dyn FnMut(ObjectId, Rect),
    ) {
        let scale = context.layout_scale.max(context.font_scale);
        let spacing = (self.config.spacing as f32 * scale).round() as i32;
        let padding = (self.config.padding.max(0) as f32 * scale).round() as i32;
        self.child_sizes(|sizes| {
            for (index, child_rect) in
                self.layout_sized_with(rect, sizes, spacing, padding).into_iter().enumerate()
            {
                if let Some(child) = self.children.get(index) {
                    widgets(child.widget_id, child_rect);
                }
            }
        })
    }

    fn child_ids(&self) -> Vec<ObjectId> {
        self.children.iter().map(|c| c.widget_id).collect()
    }

    fn has_child(&self, id: ObjectId) -> bool {
        self.children.iter().any(|c| c.widget_id == id)
    }

    fn widget_count(&self) -> usize {
        self.children.len()
    }

    fn index_of(&self, id: ObjectId) -> Option<usize> {
        self.children.iter().position(|child| child.widget_id == id)
    }

    fn clear(&mut self) {
        self.clear_children();
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// A layout never given a direction follows the language default, and an explicit value pins
    /// it (EX4-03).
    #[test]
    fn an_unset_direction_follows_the_language_default() {
        let previous = crate::core::default_text_direction();
        crate::core::set_default_text_direction(TextDirection::RightToLeft);
        let mut layout = FlowLayout::new();
        assert_eq!(layout.text_direction(), TextDirection::RightToLeft);
        layout.set_text_direction(TextDirection::LeftToRight);
        assert_eq!(layout.text_direction(), TextDirection::LeftToRight);
        crate::core::set_default_text_direction(previous);
    }

    /// Minimal test widget that returns a fixed size hint.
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

    /// A widget that counts how often its hint is asked for, for the cross-pass cache (C-26).
    struct CountingWidget {
        id: ObjectId,
        size: Size,
        hints: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }
    impl CountingWidget {
        fn new(
            id: ObjectId,
            width: u32,
            height: u32,
            hints: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        ) -> Self {
            Self { id, size: Size::new(width, height), hints }
        }
    }
    impl crate::event::EventHandler for CountingWidget {
        fn handle_event(&mut self, _event: &crate::event::Event) {}
    }
    impl Widget for CountingWidget {
        fn id(&self) -> ObjectId {
            self.id
        }
        fn size_hint(&self) -> Size {
            self.hints.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.size
        }
    }

    // --- Empty layout tests ---

    #[test]
    fn test_empty_layout_returns_empty() {
        let layout = FlowLayout::new();
        let positions = layout.layout(Rect::new(0, 0, 300, 200));
        assert!(positions.is_empty());
    }

    #[test]
    fn test_empty_layout_center_alignment() {
        let mut layout = FlowLayout::new();
        layout.config.alignment = FlowAlignment::Center;
        let positions = layout.layout(Rect::new(0, 0, 300, 200));
        assert!(positions.is_empty());
    }

    // --- Child positioning tests via add_child (with full widget) ---

    #[test]
    fn test_horizontal_positions_children_in_a_row() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.spacing = 10;
        layout.config.padding = 0;

        layout.add_child(Box::new(TestWidget::new(1, 40, 20)));
        layout.add_child(Box::new(TestWidget::new(2, 60, 30)));

        let positions = layout.layout(Rect::new(0, 0, 300, 200));
        assert_eq!(positions.len(), 2);
        // First child at (0, 0), second immediately after with 10px spacing
        assert_eq!(positions[0], Rect::new(0, 0, 40, 20));
        assert_eq!(positions[1], Rect::new(50, 0, 60, 30));
    }

    #[test]
    fn test_vertical_positions_children_in_a_column() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Vertical;
        layout.config.spacing = 5;
        layout.config.padding = 0;

        layout.add_child(Box::new(TestWidget::new(1, 40, 20)));
        layout.add_child(Box::new(TestWidget::new(2, 30, 50)));

        let positions = layout.layout(Rect::new(0, 0, 300, 200));
        assert_eq!(positions.len(), 2);
        assert_eq!(positions[0], Rect::new(0, 0, 40, 20));
        assert_eq!(positions[1], Rect::new(0, 25, 30, 50));
    }

    #[test]
    fn test_horizontal_wrap_to_next_row() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.spacing = 0;
        layout.config.padding = 0;
        layout.config.wrap = true;

        // Three 60px children in a 125px-wide container: row1 gets two, row2 gets one.
        layout.add_child(Box::new(TestWidget::new(1, 60, 20)));
        layout.add_child(Box::new(TestWidget::new(2, 60, 20)));
        layout.add_child(Box::new(TestWidget::new(3, 60, 20)));

        let positions = layout.layout(Rect::new(0, 0, 125, 100));
        assert_eq!(positions.len(), 3);
        assert_eq!(positions[0], Rect::new(0, 0, 60, 20)); // row 1, child 1
        assert_eq!(positions[1], Rect::new(60, 0, 60, 20)); // row 1, child 2
        assert_eq!(positions[2], Rect::new(0, 20, 60, 20)); // row 2, child 3
    }

    #[test]
    fn test_vertical_wrap_to_next_column() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Vertical;
        layout.config.spacing = 0;
        layout.config.padding = 0;
        layout.config.wrap = true;

        // Three 50px children in a 105px-tall container: col1 gets two, col2 gets one.
        layout.add_child(Box::new(TestWidget::new(1, 30, 50)));
        layout.add_child(Box::new(TestWidget::new(2, 30, 50)));
        layout.add_child(Box::new(TestWidget::new(3, 30, 50)));

        let positions = layout.layout(Rect::new(0, 0, 200, 105));
        assert_eq!(positions.len(), 3);
        assert_eq!(positions[0], Rect::new(0, 0, 30, 50)); // col 1, child 1
        assert_eq!(positions[1], Rect::new(0, 50, 30, 50)); // col 1, child 2
        assert_eq!(positions[2], Rect::new(30, 0, 30, 50)); // col 2, child 3
    }

    #[test]
    fn test_layout_honors_padding() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.spacing = 0;
        layout.config.padding = 10;

        layout.add_child(Box::new(TestWidget::new(1, 40, 20)));

        let positions = layout.layout(Rect::new(0, 0, 100, 50));
        assert_eq!(positions.len(), 1);
        // Content starts at (10, 10) due to padding
        assert_eq!(positions[0], Rect::new(10, 10, 40, 20));
    }

    #[test]
    fn test_horizontal_preserves_child_taller_than_container() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.spacing = 0;
        layout.config.padding = 0;

        // Layout preserves the child; the parent renderer owns clipping.
        layout.add_child(Box::new(TestWidget::new(1, 50, 30)));

        let positions = layout.layout(Rect::new(0, 0, 200, 20));
        assert_eq!(positions, vec![Rect::new(0, 0, 50, 30)]);
    }

    #[test]
    fn test_horizontal_preserves_children_after_height_overflow() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.spacing = 0;
        layout.config.padding = 0;

        // Two children: the second exceeds height but remains addressable.
        layout.add_child(Box::new(TestWidget::new(1, 50, 20)));
        layout.add_child(Box::new(TestWidget::new(2, 50, 30)));

        let positions = layout.layout(Rect::new(0, 0, 200, 25));
        assert_eq!(positions.len(), 2);
        assert_eq!(positions[0], Rect::new(0, 0, 50, 20));
        assert_eq!(positions[1], Rect::new(50, 0, 50, 30));
    }

    #[test]
    fn test_add_widget_sets_default_size() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.padding = 0;
        layout.config.spacing = 0;

        layout.add_widget(42, 0); // no widget ref → uses default_size 100x100

        let positions = layout.layout(Rect::new(0, 0, 300, 200));
        assert_eq!(positions.len(), 1);
        assert_eq!(positions[0], Rect::new(0, 0, 100, 100));
    }

    #[test]
    fn test_set_child_size_overrides_default() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.padding = 0;
        layout.config.spacing = 0;

        layout.add_widget(42, 0);
        layout.set_child_size(42, Size::new(50, 30));

        let positions = layout.layout(Rect::new(0, 0, 300, 200));
        assert_eq!(positions.len(), 1);
        assert_eq!(positions[0], Rect::new(0, 0, 50, 30));
    }

    #[test]
    fn test_preferred_size_with_children() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.spacing = 10;
        layout.config.padding = 0;

        layout.add_child(Box::new(TestWidget::new(1, 40, 20)));
        layout.add_child(Box::new(TestWidget::new(2, 60, 30)));

        // width = 40 + 10 + 60 = 110, height = max(20,30) = 30
        assert_eq!(layout.preferred_size(), Size::new(110, 30));
    }

    /// A wrapped flow has to align **each line on its own**. The offset used to be computed
    /// from every child's extent, so with more than one row each row was shifted by a number
    /// that had nothing to do with it — and `End` could push the early rows off the top-left.
    #[test]
    fn wrapped_rows_are_aligned_per_line_not_against_the_whole_set() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.alignment = FlowAlignment::End;
        layout.config.spacing = 0;
        layout.config.padding = 0;
        layout.config.wrap = true;

        // 100 wide box, 40-wide items: two per row, so two rows of two.
        for id in 1..=4 {
            layout.add_child(Box::new(TestWidget::new(id, 40, 10)));
        }
        let positions = layout.layout(Rect::new(0, 0, 100, 200));
        assert_eq!(positions.len(), 4);

        // Each row holds two items, so it must occupy exactly 80 of the 100 available and
        // be pushed right by the remaining 20 — the *same* 20 for both rows. The old
        // whole-set offset computed 100 - 160 = -60 and moved every row to x = -60, which
        // parked the first item 60px off the left edge of its own box.
        for row in 0..2 {
            let first = positions[row * 2];
            let second = positions[row * 2 + 1];
            assert_eq!(first.x, 20, "row {row} is not right-aligned: {first:?}");
            assert_eq!(second.x, 60, "row {row} is not right-aligned: {second:?}");
            assert_eq!(
                second.x + second.width as i32,
                100,
                "row {row} does not reach the right edge"
            );
        }
        // Two lines: a row is a shared `y`, and the second line is below the first.
        assert_eq!(positions[0].y, positions[1].y, "the first row is one line");
        assert_eq!(positions[2].y, positions[3].y, "the second row is one line");
        assert!(positions[2].y > positions[0].y, "the second line is below the first");
    }

    /// With wrapping off there is a single line, so the aligned result must be unchanged
    /// from the simple whole-set arithmetic callers already depend on.
    #[test]
    fn a_single_line_still_uses_the_whole_set_alignment() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.alignment = FlowAlignment::Center;
        layout.config.spacing = 10;
        layout.config.padding = 0;

        layout.add_child(Box::new(TestWidget::new(1, 40, 20)));
        layout.add_child(Box::new(TestWidget::new(2, 40, 20)));

        // 90 used in a 200 box: 55 of slack on each side.
        let positions = layout.layout(Rect::new(0, 0, 200, 100));
        assert_eq!(positions[0].x, 55);
        assert_eq!(positions[1].x, 105);
    }

    // ── S-44: SpaceAround must stay symmetric and in-bounds ──────────────────────────

    #[test]
    fn space_around_is_symmetric_and_in_bounds() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.alignment = FlowAlignment::SpaceAround;
        layout.config.spacing = 0;
        layout.config.padding = 0;
        layout.add_child(Box::new(TestWidget::new(1, 10, 10)));
        layout.add_child(Box::new(TestWidget::new(2, 10, 10)));

        let positions = layout.layout(Rect::new(0, 0, 100, 40));
        // 20 used by items, 80 left: a 40 gap between them, 20 before and 20 after.
        assert_eq!(positions[0], Rect::new(20, 0, 10, 10));
        assert_eq!(positions[1], Rect::new(70, 0, 10, 10));
        assert_eq!(positions[0].x, 100 - (positions[1].x + positions[1].width as i32));
    }

    #[test]
    fn space_around_pays_the_base_gap_and_handles_remainders() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.alignment = FlowAlignment::SpaceAround;
        layout.config.spacing = 10;
        layout.config.padding = 0;
        for id in [1, 2, 3] {
            layout.add_child(Box::new(TestWidget::new(id, 30, 10)));
        }
        let positions = layout.layout(Rect::new(0, 0, 160, 40));
        assert_eq!(positions.len(), 3);
        let lead = positions[0].x;
        let trail = 160 - (positions[2].x + positions[2].width as i32);
        assert_eq!(lead, trail, "the run is centred, not left-padded");
        for (i, pos) in positions.iter().enumerate() {
            assert!(
                pos.x >= 0 && pos.x + pos.width as i32 <= 160,
                "item {i} ran off the line: {pos:?}"
            );
        }
    }

    #[test]
    fn space_around_single_item_and_vertical_are_symmetric() {
        let mut horizontal = FlowLayout::new();
        horizontal.config.direction = FlowDirection::Horizontal;
        horizontal.config.alignment = FlowAlignment::SpaceAround;
        horizontal.config.spacing = 0;
        horizontal.config.padding = 0;
        horizontal.add_child(Box::new(TestWidget::new(1, 10, 10)));
        let positions = horizontal.layout(Rect::new(0, 0, 100, 40));
        assert_eq!(positions[0].x, 45, "a lone item is centred");

        let mut vertical = FlowLayout::new();
        vertical.config.direction = FlowDirection::Vertical;
        vertical.config.alignment = FlowAlignment::SpaceAround;
        vertical.config.spacing = 0;
        vertical.config.padding = 0;
        vertical.add_child(Box::new(TestWidget::new(1, 10, 10)));
        vertical.add_child(Box::new(TestWidget::new(2, 10, 10)));
        let positions = vertical.layout(Rect::new(0, 0, 40, 100));
        assert_eq!(positions[0], Rect::new(0, 20, 10, 10));
        assert_eq!(positions[1], Rect::new(0, 70, 10, 10));
    }

    // ── S-45: minor-axis centring uses the line's max extent ──────────────────────────

    #[test]
    fn minor_axis_centering_uses_the_lines_max_extent() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.alignment = FlowAlignment::Center;
        layout.config.spacing = 0;
        layout.config.padding = 0;
        layout.add_child(Box::new(TestWidget::new(1, 10, 10)));
        layout.add_child(Box::new(TestWidget::new(2, 10, 10)));

        // Two 10x10 children in a 100x100 box: the line's max height is 10, so the
        // vertical centre is (100 - 10) / 2 = 45, not (100 - 20) / 2 = 40.
        let positions = layout.layout(Rect::new(0, 0, 100, 100));
        assert_eq!(positions[0].y, 45);
        assert_eq!(positions[1].y, 45);
    }

    #[test]
    fn wrapped_minor_axis_centering_uses_real_line_heights() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.alignment = FlowAlignment::Center;
        layout.config.spacing = 0;
        layout.config.padding = 0;
        layout.config.wrap = true;
        // Two rows in a 100px box: row 1 is 30 tall, row 2 is 20 tall.
        layout.add_child(Box::new(TestWidget::new(1, 40, 10)));
        layout.add_child(Box::new(TestWidget::new(2, 40, 30)));
        layout.add_child(Box::new(TestWidget::new(3, 40, 20)));

        let positions = layout.layout(Rect::new(0, 0, 100, 100));
        // Block height = 30 + 20 = 50, centre = (100 - 50) / 2 = 25.
        assert_eq!(positions[0].y, 25);
        assert_eq!(positions[1].y, 25);
        assert_eq!(positions[2].y, 55);
    }

    // ── S-46: negative spacing is legal and must measure/place consistently ───────────

    #[test]
    fn negative_spacing_measures_and_places_consistently() {
        let mut layout = FlowLayout::new();
        layout.config.direction = FlowDirection::Horizontal;
        layout.config.spacing = -1;
        layout.config.padding = 0;
        layout.add_child(Box::new(TestWidget::new(1, 10, 10)));
        layout.add_child(Box::new(TestWidget::new(2, 10, 10)));

        // Width = 10 + (-1) + 10 = 19; previously this panicked on the u32 cast.
        assert_eq!(layout.preferred_size(), Size::new(19, 10));
        let positions = layout.layout(Rect::new(0, 0, 100, 40));
        assert_eq!(positions[1].x, 9, "the second child overlaps by the negative spacing");
    }

    /// D08-L-01: a legal negative spacing must not be mistaken for a line break.
    ///
    /// Horizontal, `wrap = false`, padding 0, spacing -10, `SpaceBetween`, two 10×10
    /// children in a 100×40 area. The second child's initial x (0) equals the content
    /// origin, and with alignment applied coordinates can fall behind it, so the old
    /// "major <= origin means a new line" split the single line and left both children at
    /// x = 0. The free space of one line must instead push them apart.
    #[test]
    fn negative_spacing_with_space_between_keeps_one_line() {
        let mut layout = FlowLayout::with_config(FlowLayoutConfig {
            direction: FlowDirection::Horizontal,
            alignment: FlowAlignment::SpaceBetween,
            spacing: -10,
            wrap: false,
            padding: 0,
        });
        layout.add_child(Box::new(TestWidget::new(1, 10, 10)));
        layout.add_child(Box::new(TestWidget::new(2, 10, 10)));
        let positions = layout.layout(Rect::new(0, 0, 100, 40));
        assert_eq!(positions.len(), 2);
        assert_eq!(positions[0].y, positions[1].y, "both children stay on one line");
        assert_eq!(positions[0].x, 0);
        assert_eq!(positions[1].x, 90, "SpaceBetween spreads the single line's free space");
    }

    /// D08-L-01: the Vertical direction has the symmetric defect and must be fixed too.
    #[test]
    fn negative_spacing_with_space_between_keeps_one_column() {
        let mut layout = FlowLayout::with_config(FlowLayoutConfig {
            direction: FlowDirection::Vertical,
            alignment: FlowAlignment::SpaceBetween,
            spacing: -10,
            wrap: false,
            padding: 0,
        });
        layout.add_child(Box::new(TestWidget::new(1, 10, 10)));
        layout.add_child(Box::new(TestWidget::new(2, 10, 10)));
        let positions = layout.layout(Rect::new(0, 0, 40, 100));
        assert_eq!(positions[0].x, positions[1].x, "both children stay in one column");
        assert_eq!(positions[0].y, 0);
        assert_eq!(positions[1].y, 90);
    }

    /// A genuine wrap still splits into the recorded lines even with negative spacing, so the
    /// fix does not collapse two real lines into one.
    #[test]
    fn wrapping_still_splits_lines_with_negative_spacing() {
        let mut layout = FlowLayout::with_config(FlowLayoutConfig {
            direction: FlowDirection::Horizontal,
            alignment: FlowAlignment::Start,
            spacing: -5,
            wrap: true,
            padding: 0,
        });
        // Three 10-wide children in a 15-wide area with spacing -5: the first two fit on
        // the first line, the third wraps.
        for id in 1..=3 {
            layout.add_child(Box::new(TestWidget::new(id, 10, 10)));
        }
        let positions = layout.layout(Rect::new(0, 0, 15, 100));
        assert_eq!(positions[0].y, 0);
        assert_eq!(positions[1].y, 0, "the second child still fits on the first line");
        assert!(positions[2].y > 0, "the third child wraps to a new line");
    }

    // ── S-47: negative padding is rejected, not folded into geometry ──────────────────

    #[test]
    fn negative_padding_is_clamped_to_zero_at_construction() {
        let layout = FlowLayout::with_config(FlowLayoutConfig {
            direction: FlowDirection::Horizontal,
            alignment: FlowAlignment::Start,
            spacing: 0,
            padding: -1,
            wrap: false,
        });
        assert_eq!(layout.preferred_size(), Size::new(0, 0));
    }

    #[test]
    fn a_directly_mutated_negative_padding_does_not_panic() {
        let mut layout = FlowLayout::new();
        layout.config.padding = -1;
        layout.config.spacing = 0;
        layout.add_child(Box::new(TestWidget::new(1, 10, 10)));
        let positions = layout.layout(Rect::new(0, 0, 100, 50));
        assert_eq!(positions[0], Rect::new(0, 0, 10, 10));
    }

    #[test]
    fn a_huge_padding_saturates_instead_of_wrapping() {
        let mut layout = FlowLayout::new();
        layout.config.padding = i32::MAX;
        layout.config.spacing = 0;
        layout.add_child(Box::new(TestWidget::new(1, 10, 10)));
        // No panic, and the reported preferred size saturates rather than wrapping negative.
        let size = layout.preferred_size();
        assert!(size.width >= 10 && size.height >= 10);
    }

    // ── S-55: `dyn Layout::clear` must reach the concrete clear_children ──────────────

    #[test]
    fn dyn_clear_removes_flow_children() {
        let mut layout: Box<dyn Layout> = Box::new(FlowLayout::new());
        layout.add_widget(1, 0);
        assert!(layout.has_child(1));
        layout.clear();
        assert!(!layout.has_child(1));
        assert!(layout.child_ids().is_empty());
        // A repeat clear is a no-op, not a panic or a re-emission.
        layout.clear();
        assert!(layout.child_ids().is_empty());
    }

    // ── LAY-N01 / LAY-N08 ─────────────────────────────────────────────────────────

    /// The hint-aware path takes the child's stated size, including wrapping on it.
    #[test]
    fn arrange_lays_children_out_from_their_hints() {
        let mut layout = FlowLayout::new();
        layout.config.padding = 0;
        layout.config.spacing = 0;
        // The same `wrap` flag `update` honours: the hint channel changes where a size comes
        // from, not whether the layout wraps.
        layout.config.wrap = true;
        for id in 1..=3u64 {
            layout.add_widget(id, 0);
        }
        let children: Vec<crate::layout::ChildInfo> = (1..=3u64)
            .map(|id| crate::layout::ChildInfo::new(id, crate::layout::Hints::fixed(40, 10)))
            .collect();

        let mut placed = crate::compat::HashMap::new();
        layout.arrange(Rect::new(0, 0, 90, 100), &children, &mut |id, rect| {
            placed.insert(id, rect);
        });

        // The declarative 100x100 default is replaced by the stated 40x10, so three of them no
        // longer fit in one 90 px row and the third wraps.
        assert_eq!(placed[&1], Rect::new(0, 0, 40, 10));
        assert_eq!(placed[&2], Rect::new(40, 0, 40, 10));
        assert_eq!(placed[&3], Rect::new(0, 10, 40, 10));
    }

    /// LAY-N08: `FlowLayout` and `WrapLayout` are two front-ends over one line breaker. For the
    /// same sizes, spacing, alignment, padding and box they must produce the same rectangles —
    /// anything else means a second line-breaking implementation survived the convergence.
    #[test]
    fn flow_and_wrap_agree_on_the_same_sizes() {
        use crate::layout::{WrapAlignment, WrapDirection, WrapLayout};

        let sizes = [(1u64, 40u32, 20u32), (2, 30, 35), (3, 55, 15), (4, 10, 10)];
        let alignments = [
            (FlowAlignment::Start, WrapAlignment::Start),
            (FlowAlignment::Center, WrapAlignment::Center),
            (FlowAlignment::End, WrapAlignment::End),
            (FlowAlignment::SpaceBetween, WrapAlignment::SpaceBetween),
            (FlowAlignment::SpaceAround, WrapAlignment::SpaceAround),
        ];
        let rect = Rect::new(0, 0, 70, 80);

        for (flow_alignment, wrap_alignment) in alignments {
            for horizontal in [true, false] {
                for spacing in [0i32, 5, -3] {
                    let mut flow = FlowLayout::new();
                    flow.config.direction = if horizontal {
                        FlowDirection::Horizontal
                    } else {
                        FlowDirection::Vertical
                    };
                    flow.config.alignment = flow_alignment;
                    flow.config.spacing = spacing;
                    flow.config.padding = 6;
                    flow.config.wrap = true;

                    let mut wrap = WrapLayout::new(
                        if horizontal {
                            WrapDirection::Horizontal
                        } else {
                            WrapDirection::Vertical
                        },
                        wrap_alignment,
                        spacing,
                        6,
                    );
                    for &(id, width, height) in &sizes {
                        flow.add_child(Box::new(TestWidget::new(id, width, height)));
                        wrap.add_widget(id, 0);
                        wrap.set_child_size(id, Size::new(width, height));
                    }

                    let mut flow_rects = crate::compat::HashMap::new();
                    for (index, child_rect) in flow.layout(rect).into_iter().enumerate() {
                        flow_rects.insert(sizes[index].0, child_rect);
                    }
                    let mut wrap_rects = crate::compat::HashMap::new();
                    wrap.update(rect, &mut |id, child_rect| {
                        wrap_rects.insert(id, child_rect);
                    });

                    for &(id, _, _) in &sizes {
                        assert_eq!(
                            flow_rects.get(&id),
                            wrap_rects.get(&id),
                            "{flow_alignment:?} horizontal={horizontal} spacing={spacing}: \
                             child {id} differs"
                        );
                    }
                }
            }
        }
    }

    /// The device-aware path scales both the gap and the padding, the same reading the wrap
    /// layout uses.
    #[test]
    fn update_with_context_scales_flow_spacing_and_padding() {
        let mut layout = FlowLayout::new();
        layout.config.padding = 8;
        layout.config.spacing = 8;
        layout.add_child(Box::new(TestWidget::new(1, 30, 20)));
        layout.add_child(Box::new(TestWidget::new(2, 30, 20)));

        let context = crate::layout::LayoutContext {
            layout_scale: 2.0,
            font_scale: 1.0,
            min_touch_size: Size::new(0, 0),
        };
        let mut placed = crate::compat::HashMap::new();
        layout.update_with_context(Rect::new(0, 0, 200, 100), &context, &mut |id, rect| {
            placed.insert(id, rect);
        });

        // Padding 8 -> 16, spacing 8 -> 16.
        assert_eq!(placed[&1], Rect::new(16, 16, 30, 20));
        assert_eq!(placed[&2], Rect::new(16 + 30 + 16, 16, 30, 20));
    }

    /// A right-to-left flow mirrors the physical origin of every child inside the padded
    /// content box, without changing sizes or where the line breaks.
    #[test]
    fn right_to_left_mirrors_the_arrangement() {
        let mut layout = FlowLayout::new();
        layout.config.padding = 0;
        layout.config.spacing = 10;
        layout.config.wrap = true;
        layout.set_text_direction(TextDirection::RightToLeft);
        assert!(layout.text_direction().is_right_to_left());
        layout.add_child(Box::new(TestWidget::new(1, 40, 20)));
        layout.add_child(Box::new(TestWidget::new(2, 40, 20)));
        layout.add_child(Box::new(TestWidget::new(3, 40, 20)));

        let rects = layout.layout(Rect::new(0, 0, 100, 100));
        // 40 + 10 + 40 fits in 100, so items 1 and 2 share the first row and 3 wraps.
        assert_eq!(rects[0], Rect::new(60, 0, 40, 20), "the first child begins at the right edge");
        assert_eq!(rects[1], Rect::new(10, 0, 40, 20), "and the row runs towards the left");
        assert_eq!(rects[2], Rect::new(60, 30, 40, 20), "the wrapped row mirrors too");

        // Mirroring is an involution: switching back restores the LTR geometry.
        layout.set_text_direction(TextDirection::LeftToRight);
        let ltr = layout.layout(Rect::new(0, 0, 100, 100));
        assert_eq!(ltr[0].x, 0);
        assert_eq!(ltr[1].x, 50);
    }

    /// The flow answers the upward channel: a preferred one-line size, a wrap-aware floor,
    /// and the height it needs at a given width.
    #[test]
    fn the_flow_aggregates_its_size_and_answers_height_for_width() {
        let mut layout = FlowLayout::new();
        layout.config.padding = 0;
        layout.config.spacing = 0;
        layout.config.wrap = true;
        for id in 1..=3 {
            layout.add_child(Box::new(TestWidget::new(id, 40, 20)));
        }
        assert_eq!(layout.size_hint(), Size::new(120, 20));
        assert_eq!(layout.minimum_size(), Size::new(40, 20), "wrapping removes the sum floor");
        assert_eq!(layout.height_for_width(90, 1_000), 40, "two rows at 90 px");
        assert_eq!(layout.height_for_width(200, 1_000), 20, "one row at 200 px");

        layout.config.wrap = false;
        assert_eq!(layout.minimum_size(), Size::new(120, 20), "no wrap means the run is the floor");
    }

    /// C-26 / G-402: `add_child` captures each widget's hint exactly once, and no later
    /// layout pass re-asks a widget the layout no longer owns.
    #[test]
    fn add_child_captures_each_hint_once_and_layout_does_not_re_ask() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let hints = Arc::new(AtomicUsize::new(0));
        let mut layout = FlowLayout::new();
        layout.add_child(Box::new(CountingWidget::new(1, 40, 20, Arc::clone(&hints))));
        layout.add_child(Box::new(CountingWidget::new(2, 60, 30, Arc::clone(&hints))));
        assert_eq!(hints.load(Ordering::Relaxed), 2, "one hint read per registration");

        hints.store(0, Ordering::Relaxed);
        let rect = Rect::new(0, 0, 400, 300);
        let _ = layout.preferred_size();
        let _ = layout.minimum_size();
        let _ = layout.layout(rect);
        layout.arrange(rect, &[], &mut |_, _| {});
        assert_eq!(
            hints.load(Ordering::Relaxed),
            0,
            "the layout no longer owns the widget, so it reads the captured size instead"
        );

        layout.invalidate_size_cache();
        let _ = layout.preferred_size();
        assert_eq!(hints.load(Ordering::Relaxed), 0, "invalidation does not resurrect a widget");
    }

    /// G-402: without the owned widget the flow can join a `Send` layout registry.
    #[test]
    fn flow_layout_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<FlowLayout>();
    }

    /// LAY-005: the one-child query answers from the cached nominal layout while every
    /// input the solve read still matches, and any mutation — including a direct config
    /// field write, which has no invalidation hook — forces a fresh answer.
    #[test]
    fn child_rect_answers_from_the_cached_layout_and_tracks_mutations() {
        let mut layout = FlowLayout::new();
        layout.add_widget(1, 0);
        layout.add_widget(2, 0);
        layout.set_child_size(1, Size::new(30, 10));
        layout.set_child_size(2, Size::new(30, 10));
        layout.config.spacing = 4;
        layout.config.padding = 0;
        let rect = Rect::new(0, 0, 100, 40);
        // The fallback solve answers even before any update populated the snapshot.
        assert_eq!(layout.child_rect(2, rect), Some(Rect::new(34, 0, 30, 10)));
        // A config write is part of the fingerprint: the stale gap is not returned.
        layout.config.spacing = 0;
        assert_eq!(layout.child_rect(2, rect), Some(Rect::new(30, 0, 30, 10)));
        assert_eq!(layout.child_rect(9, rect), None, "a foreign id is not placed");
    }

    /// LAY-003: `arrange_with_context` consumes the context — a 2x device scale doubles the
    /// gap on the hint-aware path, while the nominal `arrange` keeps the configured one.
    #[test]
    fn arrange_with_context_scales_the_gap() {
        let mut layout = FlowLayout::new();
        layout.config.spacing = 10;
        layout.config.padding = 0;
        layout.add_widget(1, 0);
        layout.add_widget(2, 0);
        layout.set_child_size(1, Size::new(30, 10));
        layout.set_child_size(2, Size::new(30, 10));
        let rect = Rect::new(0, 0, 100, 40);
        let mut nominal = Vec::new();
        layout.arrange(rect, &[], &mut |id, r| nominal.push((id, r)));
        assert_eq!(nominal[1].1, Rect::new(40, 0, 30, 10));

        let context =
            LayoutContext { layout_scale: 2.0, font_scale: 1.0, min_touch_size: Size::new(0, 0) };
        let mut scaled = Vec::new();
        layout.arrange_with_context(rect, &[], &context, &mut |id, r| scaled.push((id, r)));
        assert_eq!(scaled[1].1, Rect::new(50, 0, 30, 10), "the gap doubled to 20");
    }
}
