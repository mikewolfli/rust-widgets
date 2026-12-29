// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Icon widget — renders simple geometric icon representations.
//!
//! The Icon widget displays recognizable geometric shapes for common icon names
//! (Check, Cross, Arrow, Star, Heart, Search, Menu, Close, Plus, Minus, Info,
//! Warning, Error, etc.). Each icon is drawn using basic shapes — lines, circles,
//! rectangles, and paths — through the render context.

#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;
use core::fmt::{self, Formatter};

use crate::core::{Color, HorizontalAlignment, Point, Rect};
#[cfg(widgets_unstripped)]
use crate::event::{Event, EventHandler};
#[cfg(all(widgets_unstripped, feature = "image"))]
use crate::image::Image;
use crate::render::RenderContext;
#[cfg(widgets_unstripped)]
use crate::widget::capability::coercion::{expect_f64, expect_string};
#[cfg(widgets_unstripped)]
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
#[cfg(widgets_unstripped)]
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
#[cfg(widgets_unstripped)]
use crate::widget::capability::WidgetProperties;
#[cfg(widgets_unstripped)]
use crate::widget::icon_source::IconSource;
#[cfg(widgets_unstripped)]
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
#[cfg(widgets_unstripped)]
use crate::{impl_widget_property_hooks, property_names_of};

// The icon resources live in `crates/rust-widgets-icons`: the name table, the SVG path table and
// the flattened fallback polygons. This control draws them; it does not define them.
pub use rust_widgets_icons::{IconData, IconName};

pub use rust_widgets_icons::UPSTREAM_ALIASES;
pub use rust_widgets_icons::{designer_alias, is_designer_alias, DESIGNER_ALIASES};

/// BT.601 luma — the single greyscale formula the disabled paths share.
///
/// The BT.601 luma one disabled icon grey is derived from.
///
/// Unconditional rather than gated on `icons`/`image`: `Icon::disabled_tint` is part of the
/// control's draw on every profile, and the vector and bitmap sources must share one formula.
/// The control itself is `widgets_unstripped`-only, so a sized profile that names `icons`
/// explicitly compiles the helper without a caller; that combination is allowed to carry it.
#[cfg_attr(not(widgets_unstripped), allow(dead_code))]
fn disabled_luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000) as u8
}

/// Draws `name`'s icon outline into `rect`, in `color`.
///
/// # Why this is a free function and not a method on [`Icon`]
///
/// A control often needs to paint an *icon glyph* inside its own `draw` — a disclosure
/// chevron on a combo box, a star on a rating, a play/pause mark on a media bar. Those
/// controls own their layout and cannot hand a sub-`Icon` widget to the tree, so they need the
/// outline-drawing primitive itself rather than the widget.
///
/// They used to fake it with `draw_text("▼")` — a Unicode *symbol glyph* passed through the
/// text pipeline. That is wrong on two counts: no bundled face covers those codepoints
/// (measured: U+25B2/U+25B6/U+25BC/U+25BE/U+25C0/U+2605/U+2606/U+2713 are absent from every
/// shipped face), so each fell back to an 8x8 bitmap block; and a symbol is a font shape the
/// viewer's engine may substitute, whereas an icon is geometry.
///
/// # The two sources, resolved in the same order the widget uses
///
/// With the `icons` feature on, `name.data_opt()` gives the bundled Material Symbols outline,
/// flattened through [`flatten_paths`](crate::render::path::flatten_paths) and filled by
/// [`RenderContext::fill_path_non_zero`](crate::render::RenderContext::fill_path_non_zero) — the
/// same non-zero winding rule the glyph rasteriser applies, which is the part the two share. (The
/// glyph rasteriser has its **own** outline flattener; the two produce the same packed
/// `(points, contours)` shape but are separate implementations, and this comment says so rather
/// than claiming a reuse that does not exist.) Without the feature (or for a name that
/// is not a token), the generated fallback geometry draws instead. Both paths are the ones
/// `Icon::draw_icon` takes, so an inline icon and an [`Icon`] widget cannot render
/// differently.
///
/// A `rect` with zero width or height draws nothing, and a name that neither the data nor the
/// fallback table knows draws the question-mark placeholder — the same honest degradation the
/// widget gives.
pub fn draw_icon_at(ctx: &mut RenderContext, rect: Rect, color: Color, name: IconName) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    #[cfg(feature = "icons")]
    if let Some(data) = name.data_opt() {
        if let Err(error) = draw_outline_in(ctx, rect, color, &data, IconTransform::IDENTITY) {
            log::error!("icon '{}' could not be painted: {error:?}", data.name);
        }
        return;
    }
    // The placeholder is part of the contract: a name that neither the data nor the fallback table
    // knows must degrade the way the widget does, not paint nothing. `draw_fallback_in`'s answer was
    // discarded here, so a catalogue token with no fallback contours was silently invisible on a
    // build without `icons`.
    if !draw_fallback_in(ctx, rect, color, name.as_str(), IconTransform::IDENTITY) {
        draw_unknown_in(ctx, rect, color);
    }
}

/// Draws the question-mark placeholder for a name that has no geometry.
///
/// One implementation for the [`Icon`] widget and the inline helper, which is what makes an unknown
/// name look the same in both — the contract `draw_icon_at` documents.
fn draw_unknown_in(ctx: &mut RenderContext, rect: Rect, color: Color) {
    let size = rect.width as i32;
    if size == 0 || rect.height == 0 {
        return;
    }
    // Built once: the placeholder face is a constant, and a constructor per draw allocated its
    // family name for a glyph that never changes.
    static UNKNOWN_FONT: crate::compat::OnceLock<crate::core::Font> =
        crate::compat::OnceLock::new();
    let font = UNKNOWN_FONT.get_or_init(|| crate::core::Font::simple("sans-serif", 12.0));
    ctx.draw_text(
        Point::new(rect.x + size / 4, rect.y + size * 3 / 4),
        "?",
        font,
        color,
        HorizontalAlignment::Left,
    );
}

/// The resolved, borrowed view of an icon source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconRef<'a> {
    /// One of the crate's built-in names.
    Builtin(IconName),
    /// Validated or caller-supplied static path geometry.
    StaticGeometry(&'a IconData),
}

impl<'a> From<&'a IconData> for IconRef<'a> {
    fn from(data: &'a IconData) -> Self {
        Self::StaticGeometry(data)
    }
}

impl From<IconName> for IconRef<'_> {
    fn from(name: IconName) -> Self {
        Self::Builtin(name)
    }
}

impl From<crate::widget::icon_source::IconSource> for IconRef<'_> {
    fn from(source: crate::widget::icon_source::IconSource) -> Self {
        match source {
            crate::widget::icon_source::IconSource::Builtin(name) => Self::Builtin(name),
            crate::widget::icon_source::IconSource::StaticGeometry(data) => {
                Self::StaticGeometry(data)
            }
        }
    }
}

/// Result of attempting to paint an icon into a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconPaintOutcome {
    /// The source was drawn into a non-empty slot.
    Drawn,
    /// The slot had no area, so painting was skipped.
    SkippedEmptySlot,
}

/// Why a typed icon could not be painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconPaintError {
    /// Static path geometry is unavailable in this stripped build profile.
    UnsupportedSourceForProfile,
    /// The design grid is zero, so no device scale can be derived from it.
    ///
    /// A host-built [`IconData`] can carry `grid: 0`; the flattener treats that as a zero scale
    /// rather than panicking, which would silently flatten the whole outline onto one point. It is
    /// named here so a validation report says *why* instead of "empty".
    ZeroGrid,
    /// The path data was malformed or exceeded a geometry budget.
    InvalidGeometry(crate::render::path::FlattenError),
    /// The data parsed but contained no drawable contours.
    EmptyGeometry,
    /// The render command rejected the prepared compound path.
    Backend(crate::render::CompoundPathError),
}

impl core::fmt::Display for IconPaintError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSourceForProfile => {
                f.write_str("static path geometry is unavailable in this build profile")
            }
            Self::ZeroGrid => {
                f.write_str("the design grid is zero, so no device scale can be derived")
            }
            Self::InvalidGeometry(_) => {
                f.write_str("the path data is malformed or exceeds a geometry budget")
            }
            Self::EmptyGeometry => f.write_str("the path data contains no drawable contours"),
            Self::Backend(_) => {
                f.write_str("the render backend rejected the prepared compound path")
            }
        }
    }
}

impl core::error::Error for IconPaintError {}

/// The design facts about a source that can be checked **before** any slot size is known.
///
/// The first of §19.3's two validation stages; see [`validate_icon`] for exactly which questions it
/// answers and which it deliberately leaves to [`paint_icon`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconSourceMetadata {
    /// The source's design grid.
    pub grid: u16,
    /// How many closed contours the source declares.
    pub contour_count: usize,
}

/// The device box a source occupies inside a slot, and the design extent it came from.
///
/// What a caller asks *before* drawing, so the room it reserves and the glyph that lands in it come
/// from one rule instead of two. `Icon::icon_rect`, `ToolButton::icon_rect` and `Chip::chip_width`
/// each derive their own box today; a caller that has to know where content will actually land asks
/// here rather than restating the fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconMetrics {
    /// The box the content occupies inside the slot it was measured for.
    pub bounds: Rect,
    /// The source's own extent in design units — its grid, which is square for geometry.
    pub source_extent: u32,
}

impl IconMetrics {
    /// Whether the slot had no area, i.e. nothing would be painted.
    ///
    /// A separate question from "did painting fail": [`paint_icon`] answers an empty slot with
    /// [`IconPaintOutcome::SkippedEmptySlot`], deliberately not an error, and a layout asks this for
    /// the same reason. Neither uses a failure to mean "no room".
    pub fn is_empty(&self) -> bool {
        self.bounds.width == 0 || self.bounds.height == 0
    }
}

/// The square a glyph is drawn in inside `slot` — the crate's one geometry fit rule.
///
/// `contain`, square, centred: the side is the slot's smaller dimension, so a slot that is not square
/// cannot stretch the glyph on one axis. The previous form scaled by `slot.width` on **both** axes,
/// so a 40x12 slot drew a 40x40 icon — 28 px taller than the box the caller reserved, clipped by
/// whatever the backend happened to clip.
///
/// **One control does pass a slot that is not square**, and this rule changes its pixels: `Stepper`
/// insets its `−`/`+` marks by `min(w, h) / 4` inside a 48x44 button, so each mark slot is 26x22.
/// Its glyphs therefore shrink from 26 px to 22 px and move to the centre of that slot — which is
/// the rule working, not a regression: a 26 px glyph does not fit a 22 px slot, and §19.4 requires a
/// paint to stay inside the slot the caller reserved. `snapshots/svg/stepper.svg` records the new
/// output, and `tools/check_svg_snapshots.sh` is what caught the change. The other slots the crate's
/// controls pass are square (`Icon::icon_rect`, `ToolButton::icon_rect`, `TAB_ICON_SIDE`,
/// `CHIP_ICON_SIDE`, …), so for them the rule is behaviour preserving.
fn glyph_box(slot: Rect) -> Rect {
    let side = slot.width.min(slot.height);
    Rect::new(
        slot.x + ((slot.width - side) / 2) as i32,
        slot.y + ((slot.height - side) / 2) as i32,
        side,
        side,
    )
}

/// The geometry a source resolves to, before any device size is applied.
enum SourceGeometry {
    /// SVG `d` on a design grid, drawn through the shared flattener.
    ///
    /// By value: [`IconData`] is `Copy` and its `paths` are `&'static`, so this carries the whole
    /// geometry without borrowing the table it came from.
    #[cfg(any(feature = "icons", widgets_unstripped))]
    Outline(IconData),
    /// The generated polygon table: already flattened, so its contour count is the table's.
    ///
    /// Borrowed, not copied: the table is `&'static`, and its grid travels with it so the extent a
    /// caller measures and the grid a draw scales by come from the same entry.
    Fallback(&'static rust_widgets_icons::IconFallback),
}

/// Which geometry a source resolves to, or why it resolves to none.
fn source_geometry(source: IconRef<'_>) -> Result<SourceGeometry, IconPaintError> {
    match source {
        IconRef::Builtin(name) => {
            #[cfg(feature = "icons")]
            if let Some(data) = name.data_opt() {
                return Ok(SourceGeometry::Outline(data));
            }
            match fallback_entry(name.as_str()) {
                // A token the generated table does not know has no geometry at all, which is a
                // failure rather than a zero-sized success: reporting it keeps "drew nothing" from
                // being indistinguishable from "drew an empty icon".
                None => Err(IconPaintError::EmptyGeometry),
                Some(entry) => Ok(SourceGeometry::Fallback(entry)),
            }
        }
        IconRef::StaticGeometry(data) => {
            #[cfg(any(feature = "icons", widgets_unstripped))]
            {
                Ok(SourceGeometry::Outline(*data))
            }
            #[cfg(not(any(feature = "icons", widgets_unstripped)))]
            {
                let _ = data;
                Err(IconPaintError::UnsupportedSourceForProfile)
            }
        }
    }
}

/// Measures where a source's content lands inside `slot`.
///
/// The measurement half of [`paint_icon`]: both call `glyph_box`, so a reserved box and a painted
/// glyph cannot disagree. An empty slot measures empty rather than failing — see
/// [`IconMetrics::is_empty`].
///
/// A source with no drawable geometry is an error (`EmptyGeometry`, or
/// `UnsupportedSourceForProfile` on a build without an outline path), not a zero-sized box, so a
/// caller cannot mistake "this source is broken" for "there is no room".
pub fn measure_icon(source: IconRef<'_>, slot: Rect) -> Result<IconMetrics, IconPaintError> {
    let extent = match source_geometry(source)? {
        #[cfg(any(feature = "icons", widgets_unstripped))]
        SourceGeometry::Outline(data) => u32::from(data.grid),
        SourceGeometry::Fallback(entry) => u32::from(entry.grid),
    };
    Ok(IconMetrics { bounds: glyph_box(slot), source_extent: extent })
}

/// Validates a source's **size-independent** geometry, reporting what a draw would submit.
///
/// Stage one of §19.3's two, and deliberately only stage one. It answers the questions that are
/// properties of the *source*:
///
/// * the design grid is usable (non-zero);
/// * every `d` parses — which is also what rejects non-finite coordinates and features the parser
///   does not express;
/// * the geometry declares at least one contour, and no more than
///   [`MAX_OUTLINE_CONTOURS`](crate::render::path::MAX_OUTLINE_CONTOURS).
///
/// # What it deliberately does not answer, and why
///
/// The **point** budget is not a source property. The flattener subdivides curves to a fixed
/// device-space tolerance, so the vertex count depends on the box the icon is drawn in: a source
/// that fits the budget at 24 px can exceed it at 400 px, and a source whose whole outline is
/// smaller than one pixel at 24 px produces no contour at all while being perfectly valid data.
/// Judging either here would report a size as a property of the source. Both are therefore reported
/// by [`paint_icon`] for the size actually asked for, through
/// [`IconPaintError::InvalidGeometry`] and [`IconPaintError::EmptyGeometry`].
///
/// Contour count *is* a source property (one per `d` subpath) and is not rounded by device
/// placement, so it is checked here.
pub fn validate_icon(source: IconRef<'_>) -> Result<IconSourceMetadata, IconPaintError> {
    match source_geometry(source)? {
        #[cfg(any(feature = "icons", widgets_unstripped))]
        SourceGeometry::Outline(data) => {
            use crate::render::path::{parse, MAX_OUTLINE_CONTOURS};
            if data.grid == 0 {
                return Err(IconPaintError::ZeroGrid);
            }
            let mut contour_count = 0usize;
            for d in data.paths {
                let subpaths = parse(d).map_err(|error| {
                    IconPaintError::InvalidGeometry(crate::render::path::FlattenError::Parse(error))
                })?;
                for subpath in &subpaths {
                    if subpath.segments.is_empty() {
                        continue;
                    }
                    contour_count += 1;
                    if contour_count > MAX_OUTLINE_CONTOURS {
                        return Err(IconPaintError::InvalidGeometry(
                            crate::render::path::FlattenError::TooManyContours,
                        ));
                    }
                }
            }
            if contour_count == 0 {
                return Err(IconPaintError::EmptyGeometry);
            }
            Ok(IconSourceMetadata { grid: data.grid, contour_count })
        }
        SourceGeometry::Fallback(entry) => {
            if entry.grid == 0 {
                return Err(IconPaintError::ZeroGrid);
            }
            if entry.contours.is_empty() {
                return Err(IconPaintError::EmptyGeometry);
            }
            Ok(IconSourceMetadata { grid: entry.grid, contour_count: entry.contours.len() })
        }
    }
}

/// Paints a typed icon source into the supplied slot.
///
/// Geometry uses the same non-zero outline path as [`Icon`] and the legacy free drawing
/// functions. Built-in names retain the generated fallback when bundled outlines are disabled.
pub fn paint_icon(
    ctx: &mut RenderContext,
    source: IconRef<'_>,
    slot: Rect,
    color: Color,
) -> Result<IconPaintOutcome, IconPaintError> {
    paint_icon_with_transform(ctx, source, slot, color, IconTransform::IDENTITY)
}

/// [`paint_icon`] with an explicit draw-time transform.
///
/// This is the entry point a caller uses when the picture depends on something the icon source
/// does not carry — the RTL mirror is the motivating case. Keeping the transform an argument
/// rather than making `paint_icon` stateful means the free function stays usable from a control's
/// `draw`, where there is no `Icon` widget to ask.
pub fn paint_icon_with_transform(
    ctx: &mut RenderContext,
    source: IconRef<'_>,
    slot: Rect,
    color: Color,
    transform: IconTransform,
) -> Result<IconPaintOutcome, IconPaintError> {
    if slot.width == 0 || slot.height == 0 {
        return Ok(IconPaintOutcome::SkippedEmptySlot);
    }

    match source {
        IconRef::Builtin(name) => {
            #[cfg(feature = "icons")]
            if let Some(data) = name.data_opt() {
                draw_outline_in(ctx, slot, color, &data, transform)?;
                return Ok(IconPaintOutcome::Drawn);
            }
            // The generated table is what a build without the bundled outlines draws. Its `false`
            // means the token is in neither table -- there is no geometry at all -- which is an
            // `EmptyGeometry` failure, not a draw. Ignoring the return would make "nothing was
            // drawn" indistinguishable from "an icon was drawn", which is what §19.4 forbids an
            // outcome from doing.
            if draw_fallback_in(ctx, slot, color, name.as_str(), transform) {
                Ok(IconPaintOutcome::Drawn)
            } else {
                Err(IconPaintError::EmptyGeometry)
            }
        }
        IconRef::StaticGeometry(data) => {
            #[cfg(any(feature = "icons", widgets_unstripped))]
            {
                draw_outline_in(ctx, slot, color, data, transform)?;
                Ok(IconPaintOutcome::Drawn)
            }
            #[cfg(not(any(feature = "icons", widgets_unstripped)))]
            {
                let _ = (ctx, data, color, transform);
                Err(IconPaintError::UnsupportedSourceForProfile)
            }
        }
    }
}

/// Draws the icon named `name` into `rect`, in `color`, reporting whether an icon was drawn.
///
/// # Why this exists alongside [`draw_icon_at`]
///
/// Some controls take their icon as a **host-supplied string** rather than an [`IconName`] —
/// `BottomNavigationBar::add_nav_item(icon, label)` and `AdaptiveScaffold::add_nav_item` are the
/// two in this crate. The string API is deliberate: it is how a host names an icon it registered
/// itself with [`register_icon`](crate::widget::register_icon), which an `IconName` enum cannot
/// express. It is also the API's weakness: the string may be anything, including a *symbol
/// character* (`★`, `☰`, `✉`) that no bundled face covers, which then degrades to an 8x8 bitmap
/// through the text path.
///
/// This function closes that gap without changing the API: it resolves `name` exactly the way
/// `Icon::draw_icon` does (a bundled token, then a host registration, then the generated
/// fallback), and **returns `false` when it resolved nothing** so the caller can keep whatever text
/// behaviour it had. A host that passes `"star"` now gets a real outline; a host that still passes
/// `"★"` keeps the old result rather than losing its icon.
///
/// # The return value is the compatibility contract
///
/// `false` means "this string is not an icon I know" — not an error. The caller decides what a
/// non-icon string means, which is what lets the migration from symbol strings to token names be a
/// change a host opts into rather than one this crate forces on it.
pub fn draw_icon_named(ctx: &mut RenderContext, rect: Rect, color: Color, name: &str) -> bool {
    if rect.width == 0 || rect.height == 0 {
        return false;
    }
    match resolve_named_icon(name) {
        #[cfg(any(feature = "icons", widgets_unstripped))]
        Some(NamedIcon::Outline(data)) => {
            if let Err(error) = draw_outline_in(ctx, rect, color, &data, IconTransform::IDENTITY) {
                log::error!("icon '{}' could not be painted: {error:?}", data.name);
            }
            true
        }
        Some(NamedIcon::Fallback(token)) => {
            draw_fallback_in(ctx, rect, color, token, IconTransform::IDENTITY)
        }
        None => false,
    }
}

/// Whether a name would resolve to drawable icon geometry.
///
/// The measurement half of [`draw_icon_named`]: a layout that has to reserve room for an icon asks
/// this, and the paint asks the drawing function, and both read the same resolution so a reserved
/// slot and a painted glyph cannot disagree about whether a name is an icon.
pub fn icon_token_is_drawable(name: &str) -> bool {
    resolve_named_icon(name).is_some()
}

/// Draws a legacy widget icon `Image` into `slot`, reporting whether
/// anything was painted.
///
/// # The one seam for widgets that still hold an `Image`
///
/// A control that kept its old `Option<Image>` icon next to a typed [`IconSource`] used to repeat
/// this in its own `draw`. Several of them reserved the slot and then painted something else
/// entirely -- a placeholder dot -- or nothing at all, because the repeated attempt was never
/// finished. One function states the fit rule (`fit_image_into`) and the "the bytes are borrowed,
/// never transcoded per frame" rule once.
///
/// Returns `false` for a non-RGBA8 or empty image rather than painting a stand-in: that is the
/// honest answer for "this image cannot be drawn", and the caller decides what it means.
/// Normalising at assignment time (the crate's `normalize_rgba8_image`) is what keeps a realistic
/// setter from producing such an image in the first place.
#[cfg(feature = "image")]
pub fn draw_icon_image(
    context: &mut RenderContext,
    image: &crate::image::Image,
    slot: Rect,
) -> bool {
    let crate::image::ImageData::Rgba8(pixels) = &image.inner.data else {
        return false;
    };
    if pixels.is_empty() {
        return false;
    }
    let fitted = crate::widget::icon_source::fit_image_into(image.width(), image.height(), slot);
    context.draw_image_scaled(
        fitted.x,
        fitted.y,
        fitted.width,
        fitted.height,
        image.width(),
        image.height(),
        pixels,
    );
    true
}

/// What a host-supplied icon name resolved to.
enum NamedIcon {
    /// A bundled or host-registered outline, drawn through `draw_outline_in`.
    ///
    /// Gated exactly like that function: a build with no outline path cannot resolve a name to one,
    /// so the variant is not merely unused there — it is unrepresentable.
    #[cfg(any(feature = "icons", widgets_unstripped))]
    Outline(IconData),
    /// Generated fallback geometry for a token with no outline. The token is the **canonical**
    /// one, so an alias input draws the same fallback geometry as the glyph it stands for.
    Fallback(&'static str),
}

/// Resolves a host-supplied icon name, in the order both entry points document.
///
/// Factored out of [`draw_icon_named`] so the "is this name an icon" question and the "draw this
/// name as an icon" question cannot drift apart.
fn resolve_named_icon(name: &str) -> Option<NamedIcon> {
    // Designer names resolve to the glyph that truthfully stands in for them. `from_name`
    // deliberately stays canonical/token-only because it is generated; this is the alias-aware
    // door the widget and the inline-drawing helpers use.
    let canonical = IconName::from_name_or_alias(name);
    // The bundled outline and the host registration both draw through `draw_outline_in`, which
    // exists only where an outline can be drawn at all. Gating this block the same way keeps a
    // build without an outline path compiling: there the token/registration lookups are skipped
    // and the generated fallback below answers instead, exactly as `Icon::draw_icon` does.
    #[cfg(any(feature = "icons", widgets_unstripped))]
    {
        #[cfg(feature = "icons")]
        if let Some(known) = canonical {
            if let Some(data) = known.data_opt() {
                return Some(NamedIcon::Outline(data));
            }
        }
        // The runtime registry lives in the unstripped widget set — it is a lock and a table, which
        // a sized profile drops — while the bundled outlines come with `icons` alone. The two are
        // separate conditions, so a build with `icons` on a sized profile reaches the outlines and
        // no registry, which is what this gate says. A host name is looked up verbatim, not as an
        // alias: the alias table belongs to this crate's vocabulary.
        #[cfg(widgets_unstripped)]
        if let Some(data) = crate::widget::display_widgets::icon_data_set::lookup_registered(name) {
            return Some(NamedIcon::Outline(data));
        }
    }
    // The generated fallback geometry is the answer on a build with no outline path, and the
    // last resort everywhere else. A name that is not one of this crate's tokens was never an
    // icon, which is what `None` reports to the caller. A host name was handled above; only a
    // canonical token can reach the fallback table. The token is `'static` because it comes from
    // the enum, which is what lets `NamedIcon::Fallback` carry it.
    let token = canonical.map(|icon| icon.as_str())?;
    if fallback_entry(token).is_some() {
        return Some(NamedIcon::Fallback(token));
    }
    None
}

/// The fallback geometry for `token`, reached through the enum's declaration index.
///
/// `fallback` is indexed by `IconName`'s declaration order, so a token that parses to a
/// variant is one integer index away (G-38). A linear scan compared the token against all 69
/// entries per icon per frame; the index lookup is what replaces it. The name comparison keeps
/// that ordering a checked invariant rather than an assumption: a table that drifted out of order
/// answers `None` here and the caller draws the placeholder rather than the wrong icon.
///
/// # Why an empty entry answers `None`
///
/// The table is **dense** but layered: only the curated tokens a control in this crate names
/// carry polygons, and a catalogue token's entry is empty (see `rust-widgets-icons`'s
/// `fallback.rs` header for why the other 4,248 outlines are not duplicated into every build).
/// Answering `Some` for an entry with no contours would claim there is geometry to draw and then
/// paint nothing, which is the one outcome §19.4 forbids: "nothing was drawn" must not be
/// reported as "an icon was drawn".
fn fallback_entry(token: &str) -> Option<&'static rust_widgets_icons::IconFallback> {
    let name = IconName::from_name(token)?;
    rust_widgets_icons::icon_fallback()
        .get(name as usize)
        .filter(|entry| entry.name == token && !entry.contours.is_empty())
}

/// Draws `name` as a **square** icon centred within `box_rect`, `side` device pixels across.
///
/// # Why the square is separate from the box
///
/// Every control that paints a disclosure arrow, a check mark or a star has a *box* for it —
/// the column a combo box reserves, the cell a rating gives a star — and the icon must be a
/// centred square inside that box, not stretched to its aspect ratio. A stretched icon is a
/// distorted icon, so the two measurements are taken apart here rather than at each call site.
///
/// The `side` is clamped to the box so an over-large request cannot paint outside the slot
/// the control reserved.
pub fn draw_icon_centered(
    ctx: &mut RenderContext,
    box_rect: Rect,
    side: u32,
    color: Color,
    name: IconName,
) {
    let side = side.min(box_rect.width).min(box_rect.height) as i32;
    if side <= 0 {
        return;
    }
    let rect = Rect::new(
        box_rect.x + (box_rect.width as i32 - side) / 2,
        box_rect.y + (box_rect.height as i32 - side) / 2,
        side as u32,
        side as u32,
    );
    draw_icon_at(ctx, rect, color, name);
}

/// Draws `data`'s outline into `rect`, the geometry path shared by [`Icon`] and [`draw_icon_at`].
///
/// Needed whenever either caller exists: the free `draw_icon_at` uses it when the `icons` feature
/// is on, and `Icon::draw_outline_data` uses it for a host-registered outline even with the feature
/// off (registering one must not require the bundled table).
#[cfg(any(feature = "icons", widgets_unstripped))]
fn draw_outline_in(
    ctx: &mut RenderContext,
    rect: Rect,
    color: Color,
    data: &IconData,
    transform: IconTransform,
) -> Result<(), IconPaintError> {
    #[cfg(all(not(alloc_frugal), any(feature = "icons", widgets_unstripped)))]
    use crate::render::path::flatten::flatten_static_paths;
    #[cfg(alloc_frugal)]
    use crate::render::path::flatten_paths;
    use crate::render::path::{IconPlacement, MAX_OUTLINE_CONTOURS, MAX_OUTLINE_POINTS};

    // The shared fit rule: a square glyph centred in the slot, so the box `measure_icon` reports and
    // the box this draws in are the same box.
    let rect = glyph_box(rect);
    if rect.width == 0 || rect.height == 0 {
        return Err(IconPaintError::EmptyGeometry);
    }
    let placement = IconPlacement::new(rect.x, rect.y, rect.width as f32, data.grid);
    let mut points = [Point::new(0, 0); MAX_OUTLINE_POINTS];
    let mut contours = [(0usize, 0usize); MAX_OUTLINE_CONTOURS];
    #[cfg(alloc_frugal)]
    let count = flatten_paths(data.paths, placement, &mut points, &mut contours);
    #[cfg(not(alloc_frugal))]
    let count = flatten_static_paths(data.paths, placement, &mut points, &mut contours);
    let count = count.map_err(IconPaintError::InvalidGeometry)?;
    if count == 0 {
        return Err(IconPaintError::EmptyGeometry);
    }
    let point_count = contours[..count].iter().map(|&(_, end)| end).max().unwrap_or(0);
    let centre = Point::new(
        rect.x.saturating_add((rect.width / 2) as i32),
        rect.y.saturating_add((rect.height / 2) as i32),
    );
    transform.apply(&mut points[..point_count], centre);
    ctx.fill_path_non_zero(&points[..point_count], &contours[..count], color)
        .map_err(IconPaintError::Backend)
}

/// A draw-time transform for icon geometry: mirroring and a plane rotation.
///
/// The default is the identity, which leaves the historical picture byte-identical. The
/// transform is applied to the flattened outline's points around the glyph box's centre, so a
/// flip mirrors the artwork rather than moving the box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconTransform {
    /// Clockwise rotation in radians.
    pub rotation: f32,
    /// Mirror the artwork horizontally (about the vertical centre line).
    pub flip_horizontal: bool,
    /// Mirror the artwork vertically (about the horizontal centre line).
    pub flip_vertical: bool,
}

impl IconTransform {
    /// The identity transform: no rotation, no mirroring.
    pub const IDENTITY: Self = Self { rotation: 0.0, flip_horizontal: false, flip_vertical: false };

    /// Whether this transform leaves every point where it was.
    pub fn is_identity(&self) -> bool {
        self.rotation == 0.0 && !self.flip_horizontal && !self.flip_vertical
    }

    /// Maps `point` around `centre`.
    fn map(&self, point: Point, centre: Point) -> Point {
        if self.is_identity() {
            return point;
        }
        let mut dx = (point.x - centre.x) as f32;
        let mut dy = (point.y - centre.y) as f32;
        if self.flip_horizontal {
            dx = -dx;
        }
        if self.flip_vertical {
            dy = -dy;
        }
        let (sin, cos) = self.rotation.sin_cos();
        let x = dx * cos - dy * sin;
        let y = dx * sin + dy * cos;
        Point::new(centre.x + x.round() as i32, centre.y + y.round() as i32)
    }

    /// Applies the transform to every point in `points`.
    fn apply(&self, points: &mut [Point], centre: Point) {
        if self.is_identity() {
            return;
        }
        for point in points {
            *point = self.map(*point, centre);
        }
    }
}

/// The largest point count one fallback icon expands to, taken from the table itself.
///
/// `draw_fallback_in` draws into fixed stack arrays, the same way the outline path does. Sizing
/// them from the table is what makes that safe: the constant is evaluated at compile time, so a
/// regenerated icon set cannot silently overflow the buffers. Short (fewer than three points)
/// contours are counted even though the draw skips them, because the buffer's bound must hold
/// for every entry, not just the ones drawn today.
const MAX_FALLBACK_POINTS: usize = {
    let fallback = rust_widgets_icons::icon_fallback();
    let mut entry = 0;
    let mut max = 0;
    while entry < fallback.len() {
        let mut contour = 0;
        let mut total = 0;
        while contour < fallback[entry].contours.len() {
            total += fallback[entry].contours[contour].len();
            contour += 1;
        }
        if total > max {
            max = total;
        }
        entry += 1;
    }
    max
};

/// The largest contour count one fallback icon expands to, taken from the table itself.
const MAX_FALLBACK_CONTOURS: usize = {
    let fallback = rust_widgets_icons::icon_fallback();
    let mut entry = 0;
    let mut max = 0;
    while entry < fallback.len() {
        if fallback[entry].contours.len() > max {
            max = fallback[entry].contours.len();
        }
        entry += 1;
    }
    max
};

/// Draws `token`'s generated fallback geometry into `rect`; unknown tokens draw nothing here
/// (the caller falls back to the placeholder).
fn draw_fallback_in(
    ctx: &mut RenderContext,
    rect: Rect,
    color: Color,
    token: &str,
    transform: IconTransform,
) -> bool {
    // Indexed, not scanned: this runs per named icon per frame on a build with no outline path.
    let Some(fallback) = fallback_entry(token) else {
        return false;
    };
    // The same square fit the outline path uses, so the two sources cannot land in different boxes.
    let rect = glyph_box(rect);
    if rect.width == 0 || rect.height == 0 {
        return false;
    }
    let mut points = [Point::new(0, 0); MAX_FALLBACK_POINTS];
    let mut contours = [(0usize, 0usize); MAX_FALLBACK_CONTOURS];
    let mut point_count = 0usize;
    let mut contour_count = 0usize;
    let grid = f32::from(fallback.grid);
    let scale = rect.width as f32 / grid;
    let origin_x = rect.x as f32;
    let origin_y = rect.y as f32;
    for contour in fallback.contours {
        if contour.len() < 3 {
            continue;
        }
        if point_count + contour.len() > points.len() || contour_count == contours.len() {
            // The buffers are sized from this table, so this cannot happen; stopping rather than
            // indexing past them keeps a table that grew at runtime from being a memory error.
            break;
        }
        let start = point_count;
        for &(gx, gy) in contour.iter() {
            points[point_count] = Point::new(
                (origin_x + gx as f32 * scale).round() as i32,
                (origin_y + (gy as f32 + grid) * scale).round() as i32,
            );
            point_count += 1;
        }
        contours[contour_count] = (start, point_count);
        contour_count += 1;
    }
    let centre = Point::new(
        rect.x.saturating_add((rect.width / 2) as i32),
        rect.y.saturating_add((rect.height / 2) as i32),
    );
    transform.apply(&mut points[..point_count], centre);
    if point_count == 0 {
        // `fallback_entry` already refuses an empty entry; this covers a table whose contours
        // exist but flatten to nothing after the short-contour filter above, so "drew nothing"
        // is never reported as a draw.
        return false;
    }
    if let Err(error) =
        ctx.fill_path_non_zero(&points[..point_count], &contours[..contour_count], color)
    {
        log::error!("fallback icon '{}' could not be submitted: {error:?}", fallback.name);
    }
    true
}

/// How long one animation frame is shown before [`Icon`] advances, in milliseconds.
///
/// This is the **default** cadence, not a hard-coded one: [`Icon::set_frame_interval_ms`] lets a
/// caller whose frames were authored at a different rate say so. It is not read from the theme,
/// because frames are the caller's own pixels and the caller chose their timing by choosing
/// their frame count. A list of `n` frames therefore loops every `n * frame_interval_ms`
/// milliseconds, which is `n * ICON_FRAME_INTERVAL_MS` until the setter is used.
#[cfg(widgets_unstripped)]
pub const ICON_FRAME_INTERVAL_MS: u32 = 100;

/// The visual state an [`Icon`] paints in.
///
/// `Normal` is the default and resolves exactly as the icon did before this type existed, so a
/// control that never calls [`Icon::set_state`] keeps its historical pixels. The other two states
/// only tint the resolved colour; they never overwrite the caller's stored colour.
#[cfg(widgets_unstripped)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconState {
    /// The ordinary appearance: the resolved colour is painted unchanged.
    #[default]
    Normal,
    /// A muted appearance: the colour is desaturated towards grey and its alpha halved.
    ///
    /// This is the same treatment a widget disabled through [`Widget::set_enabled`] receives, so a
    /// control can express "this action is unavailable" without also taking the icon out of the
    /// event path.
    ///
    /// [`Widget::set_enabled`]: crate::widget::Widget::set_enabled
    Disabled,
    /// An emphasised appearance: the colour is pulled slightly towards [`Color::PRIMARY`].
    Selected,
}

/// Icon widget — renders a simple geometric icon.
///
/// Gated on `widgets_unstripped`: this is a *widget*, and the reduced profiles do not carry the
/// widget set. The `IconName` vocabulary and the `draw_icon_at` / `draw_icon_centered` primitives
/// above are **not** gated, because a control on any profile paints an inline icon through them.
///
/// The icon is drawn using basic shapes (lines, circles, filled rects) through
/// the render context. The widget supports all common icon names defined in
/// `IconName` and renders a recognizable geometric representation for each.
///
/// # Colour
///
/// The icon's colour is resolved in this order:
///
/// 1. [`Icon::set_color`] / the `color` style property, when either was used.
/// 2. The active theme's resolved text colour for an icon, so an icon follows a
///    light/dark switch along with the text beside it.
/// 3. [`Color::PRIMARY`], the historical default.
///
/// Before step 2 existed the icon was the one themed control that did **not**
/// follow the theme: it hardcoded `Color::PRIMARY` in its constructor, so a dark
/// theme left every icon a bright blue that clashed with the rest of the surface.
///
/// # Sizing and layout
///
/// [`Icon::size`] gives the side of a square bounding box, which is centred in
/// the widget's geometry and clipped to it: if the requested size is larger than
/// the geometry, the icon is drawn at the geometry's smaller dimension and the
/// extra is not scaled down proportionally. A zero-width or zero-height geometry
/// draws nothing.
///
/// # Disabled appearance
///
/// When the widget is disabled, or when [`Icon::set_state`] was given [`IconState::Disabled`], the
/// icon is rendered with a desaturated version of the resolved colour. When the style supplies a
/// surface colour the grey is composed against it, and the result's alpha is halved. The resolved
/// colour is recomputed on the next draw, so the stored value is unaffected; a caller's explicit
/// colour survives both states.
///
/// # States, density and frames
///
/// [`IconState`] adds a `Selected` tint on top of `Normal` and `Disabled`. [`Icon::set_scale_factor`]
/// selects a higher-density registered source at `2.0` or above without resizing the glyph.
/// [`Icon::set_frames`] replaces the drawn outline with an image sequence, advanced by
/// [`Widget::tick`] every [`ICON_FRAME_INTERVAL_MS`] milliseconds unless
/// [`Icon::set_frame_interval_ms`] selected a different cadence. All three default to the
/// historical behaviour, so an icon that never calls them paints exactly as before.
#[cfg(widgets_unstripped)]
pub struct Icon {
    base: BaseWidget,
    icon_name: String,
    icon_source: Option<IconSource>,
    size: f32,
    /// An explicit colour, if one was set. `None` means "follow the theme".
    color: Option<Color>,
    /// The explicit paint state. Defaults to [`IconState::Normal`].
    state: IconState,
    /// The device scale factor the icon is being painted at. `1.0` is the default.
    scale_factor: f32,
    /// An optional movie: `draw` shows one frame instead of the vector outline.
    #[cfg(feature = "image")]
    frames: crate::compat::Vec<Image>,
    /// Which frame [`Icon::tick`] last selected.
    #[cfg(feature = "image")]
    frame_index: usize,
    /// Milliseconds accumulated towards the next frame advance.
    #[cfg(feature = "image")]
    frame_elapsed_ms: u32,
    /// How long each animation frame is shown, in milliseconds.
    ///
    /// Defaults to [`ICON_FRAME_INTERVAL_MS`], the historical fixed cadence. A caller whose
    /// frames were authored at a different rate can now say so instead of being forced onto
    /// the crate's 100 ms grid; the value is clamped to at least one millisecond by the setter.
    #[cfg(feature = "image")]
    frame_interval_ms: u32,
    /// Scratch buffer for a state-tinted frame, reused across draws.
    #[cfg(feature = "image")]
    frame_tint: crate::compat::Vec<u8>,
    /// Bumped whenever [`Icon::set_frames`] replaces the movie.
    #[cfg(feature = "image")]
    frames_generation: u64,
    /// The frame, state and generation the tint buffer was produced from.
    ///
    /// A still icon in a disabled or selected state used to re-run the whole per-pixel tint on
    /// every frame. The result is a function of the source frame and the state, so the key is
    /// that triple; a hit means the buffer already holds the picture.
    #[cfg(feature = "image")]
    frame_tint_key: Option<(u64, usize, bool, bool)>,
    /// The draw-time mirror and rotation applied to the icon's geometry.
    ///
    /// The identity is the default, so an icon that never asks for a transform paints exactly
    /// as it always did.
    transform: IconTransform,
    /// Whether this icon mirrors horizontally when the ambient text direction is right-to-left.
    ///
    /// The direction is read at draw time rather than captured here, so a runtime language switch
    /// mirrors (or un-mirrors) the icon on the next frame without the widget being rebuilt.
    rtl_mirror: bool,
}

#[cfg(widgets_unstripped)]
impl Icon {
    /// Creates a new Icon widget with the given geometry.
    ///
    /// Defaults to a "check" icon with size 24. The colour is left unset so the
    /// icon follows the active theme; [`Icon::color`] reports the colour that
    /// will actually be used.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Icon, geometry, "Icon"),
            icon_name: "check".to_string(),
            icon_source: None,
            size: 24.0,
            color: None,
            state: IconState::Normal,
            scale_factor: 1.0,
            #[cfg(feature = "image")]
            frames: crate::compat::Vec::new(),
            #[cfg(feature = "image")]
            frame_index: 0,
            #[cfg(feature = "image")]
            frame_elapsed_ms: 0,
            #[cfg(feature = "image")]
            frame_interval_ms: ICON_FRAME_INTERVAL_MS,
            #[cfg(feature = "image")]
            frame_tint: crate::compat::Vec::new(),
            #[cfg(feature = "image")]
            frames_generation: 0,
            #[cfg(feature = "image")]
            frame_tint_key: None,
            transform: IconTransform::IDENTITY,
            rtl_mirror: false,
        }
    }

    /// Sets the icon by name. Accepts any string; unrecognized names
    /// render as a simple question mark shape.
    ///
    /// The name is stored verbatim and matched case-sensitively at draw time
    /// against [`IconName::as_str`] tokens and the documented designer aliases
    /// ([`DESIGNER_ALIASES`]), so an unknown or differently-cased name does not fail: it draws
    /// the placeholder shape instead. Setting a name requests a redraw.
    pub fn set_icon(&mut self, name: &str) {
        if self.icon_name == name && self.icon_source.is_none() {
            return;
        }
        self.icon_name = name.to_string();
        self.icon_source = None;
        self.base.request_redraw();
    }

    /// Returns the current legacy name, or the canonical token for a typed built-in source.
    ///
    /// For the legacy string setter, this is whatever was last passed (or the default `"check"`),
    /// not a canonicalised token: an unrecognised name is returned as-is even though it draws as
    /// the placeholder. Typed built-in sources return their canonical token.
    pub fn icon(&self) -> &str {
        match self.icon_source {
            Some(IconSource::Builtin(name)) => name.as_str(),
            Some(IconSource::StaticGeometry(_)) => "",
            None => &self.icon_name,
        }
    }

    /// Sets the icon using an `IconName` enum variant.
    ///
    /// Equivalent to [`Icon::set_icon`] with the variant's canonical string, so
    /// the name always resolves to a real icon.
    pub fn set_icon_enum(&mut self, icon: IconName) {
        self.set_icon(icon.as_str());
    }

    /// Sets the icon from a built-in token or static geometry.
    ///
    /// This replaces any previous legacy name. `icon()` continues to return the canonical token
    /// for `Builtin`; it returns an empty string for custom geometry, which has no token name.
    pub fn set_icon_source(&mut self, source: IconSource) {
        self.icon_name.clear();
        self.icon_source = Some(source);
        self.base.request_redraw();
    }

    /// Returns the typed icon source, if one was most recently assigned.
    pub fn icon_source(&self) -> Option<IconSource> {
        self.icon_source
    }

    /// Clears both the typed source and legacy icon name.
    pub fn clear_icon_source(&mut self) {
        self.icon_source = None;
        self.icon_name.clear();
        self.base.request_redraw();
    }

    /// Sets the explicit paint state.
    ///
    /// [`IconState::Normal`] paints the resolved colour unchanged. [`IconState::Disabled`]
    /// desaturates it towards grey and halves its alpha; [`IconState::Selected`] pulls it slightly
    /// towards [`Color::PRIMARY`]. The state only affects the colour used by `draw`; the stored
    /// colour, and [`Icon::explicit_color`], are never modified.
    ///
    /// A widget disabled through [`Widget::set_enabled`] is painted in the disabled state
    /// regardless of this value, so the two ways of saying "unavailable" cannot disagree.
    ///
    /// [`Widget::set_enabled`]: crate::widget::Widget::set_enabled
    pub fn set_state(&mut self, state: IconState) {
        if self.state == state {
            return;
        }
        self.state = state;
        self.base.request_redraw();
    }

    /// Returns the explicit paint state. Defaults to [`IconState::Normal`].
    pub fn state(&self) -> IconState {
        self.state
    }

    /// Sets the device scale factor used to choose among registered source densities.
    ///
    /// At `2.0` or more a source registered at density `2` is preferred for the same name; below
    /// that the ordinary density-`1` source is used. Values below `1.0`, or non-finite values, are
    /// clamped to `1.0`, so the default is the historical, unscaled lookup.
    ///
    /// This does not rescale the drawn geometry: the icon always occupies its requested logical
    /// size. It selects which source is drawn into that size.
    pub fn set_scale_factor(&mut self, factor: f32) {
        let factor = if factor.is_finite() { factor.max(1.0) } else { 1.0 };
        if (self.scale_factor - factor).abs() <= f32::EPSILON {
            return;
        }
        self.scale_factor = factor;
        self.base.request_redraw();
    }

    /// Returns the device scale factor used for source selection. Defaults to `1.0`.
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// Sets the icon size in logical pixels.
    ///
    /// The size is the length of the icon's square bounding box, not its
    /// stroke or glyph height. Values are clamped to a minimum of `4.0` to keep
    /// the icon legible. Requests a redraw.
    pub fn set_size(&mut self, size: f32) {
        let size = size.max(4.0);
        if self.size == size {
            return;
        }
        self.size = size;
        self.base.request_redraw();
    }

    /// The draw-time transform applied to the icon's geometry.
    pub fn icon_transform(&self) -> IconTransform {
        self.transform
    }

    /// Mirrors this icon horizontally when the ambient text direction is right-to-left.
    ///
    /// # What is read, and when
    ///
    /// The boolean records the widget's **intent**; the direction is read from
    /// [`crate::style::environment()`] at draw time. So a language switch that changes the ambient
    /// direction takes effect on the next frame without the widget being rebuilt, and an icon that
    /// never asks for this behaviour paints exactly as before (the default is `false`).
    ///
    /// This composes with [`Self::set_icon_flip`] by exclusive-or rather than by overwriting it:
    /// an explicit horizontal flip plus RTL mirroring cancels, which is the only reading under
    /// which both setters stay independent. The existing mirroring primitives are unchanged.
    pub fn set_rtl_mirror(&mut self, enabled: bool) {
        if self.rtl_mirror == enabled {
            return;
        }
        self.rtl_mirror = enabled;
        self.base.request_redraw();
    }

    /// Whether this icon mirrors itself in a right-to-left environment.
    pub fn rtl_mirror(&self) -> bool {
        self.rtl_mirror
    }

    /// The transform actually used for painting: the explicit transform with the RTL mirror
    /// applied when the ambient direction asks for one.
    ///
    /// Kept separate from [`Self::icon_transform`] so the getter reports what the caller set,
    /// while the draw path reports what is painted. Mixing the two would make a language switch
    /// look like the caller had changed the explicit transform.
    fn effective_transform(&self) -> IconTransform {
        let mut transform = self.transform;
        if self.rtl_mirror
            && crate::style::environment::environment().text_direction.is_right_to_left()
        {
            transform.flip_horizontal = !transform.flip_horizontal;
        }
        transform
    }

    /// Sets a mirror on either axis. The default is no mirroring.
    pub fn set_icon_flip(&mut self, horizontal: bool, vertical: bool) {
        if self.transform.flip_horizontal == horizontal && self.transform.flip_vertical == vertical
        {
            return;
        }
        self.transform.flip_horizontal = horizontal;
        self.transform.flip_vertical = vertical;
        self.base.request_redraw();
    }

    /// Rotates the drawn geometry clockwise by `degrees`.
    ///
    /// The rotation happens about the glyph box's centre at draw time, so the control's
    /// geometry and hit area do not change. A non-finite angle is refused.
    pub fn set_icon_rotation(&mut self, degrees: f32) {
        if !degrees.is_finite() {
            return;
        }
        let radians = degrees.to_radians();
        if (self.transform.rotation - radians).abs() <= f32::EPSILON {
            return;
        }
        self.transform.rotation = radians;
        self.base.request_redraw();
    }

    /// The clockwise rotation in degrees.
    pub fn icon_rotation_degrees(&self) -> f32 {
        self.transform.rotation.to_degrees()
    }

    /// Returns the icon size in logical pixels.
    ///
    /// This is the requested square bounding-box length, which may exceed the
    /// widget's own extent; see `icon_rect` for how it is fitted into the
    /// geometry.
    pub fn size(&self) -> f32 {
        self.size
    }

    /// Sets an explicit icon colour, overriding the theme.
    ///
    /// The colour is used for every shape in the icon; there is no separate
    /// stroke and fill colour. Requests a redraw.
    pub fn set_color(&mut self, color: Color) {
        if self.color == Some(color) {
            return;
        }
        self.color = Some(color);
        self.base.request_redraw();
    }

    /// Clears an explicit colour, returning the icon to theme resolution.
    pub fn clear_color(&mut self) {
        self.color = None;
        self.base.request_redraw();
    }

    /// Returns the colour this icon will actually be drawn in.
    ///
    /// Resolves in the order documented on the type: an explicit colour, then the
    /// widget style's text colour (which is what the theme populates), then
    /// [`Color::PRIMARY`].
    pub fn color(&self) -> Color {
        self.resolve_color()
    }

    /// The colour an explicit setter stored, if any.
    ///
    /// Separate from [`Icon::color`] so a caller can tell "not set" from "set to
    /// the same value the theme would have chosen".
    pub fn explicit_color(&self) -> Option<Color> {
        self.color
    }

    /// Replaces the icon's animation frames.
    ///
    /// A non-empty frame list makes the widget draw an image instead of its vector outline or
    /// generated fallback. [`Widget::tick`] advances one frame every
    /// [`ICON_FRAME_INTERVAL_MS`] milliseconds (or every [`Icon::frame_interval_ms`] when the
    /// caller changed it) and loops at the end. Passing an empty list restores the normal
    /// outline drawing, which is the default.
    ///
    /// Frames are adopted wholesale: the setter compares lengths, dimensions and the pixel
    /// buffer's identity and returns early only when the new list is the same list. Buffer
    /// identity is an O(frames) check, so re-supplying a large movie no longer walks every
    /// pixel; a same-content list in a *fresh* allocation is adopted (its pixels are
    /// unchanged) and therefore restarts the loop at frame zero.
    #[cfg(feature = "image")]
    pub fn set_frames(&mut self, frames: crate::compat::Vec<Image>) {
        if frame_lists_identical(&self.frames, &frames) {
            return;
        }
        self.frames = frames;
        self.frame_index = 0;
        self.frame_elapsed_ms = 0;
        self.frames_generation = self.frames_generation.wrapping_add(1);
        self.frame_tint_key = None;
        self.base.request_redraw();
    }

    /// Returns the current animation frames. Empty when the widget draws its outline.
    #[cfg(feature = "image")]
    pub fn frames(&self) -> &[Image] {
        &self.frames
    }

    /// Returns how long one animation frame is shown, in milliseconds.
    ///
    /// This is [`ICON_FRAME_INTERVAL_MS`] unless a caller changed it through
    /// [`Icon::set_frame_interval_ms`].
    #[cfg(feature = "image")]
    pub fn frame_interval_ms(&self) -> u32 {
        self.frame_interval_ms
    }

    /// Sets how long one animation frame is shown, in milliseconds.
    ///
    /// The interval is clamped to at least one millisecond, because a zero-length frame would
    /// make [`Icon::tick`]'s accumulator loop forever without consuming time. The default is
    /// [`ICON_FRAME_INTERVAL_MS`], so a caller that never calls this keeps the historical
    /// playback rate.
    #[cfg(feature = "image")]
    pub fn set_frame_interval_ms(&mut self, interval_ms: u32) {
        let interval = interval_ms.max(1);
        if self.frame_interval_ms == interval {
            return;
        }
        self.frame_interval_ms = interval;
        self.base.request_redraw();
    }

    /// The colour to draw with, after theme resolution and state tinting.
    ///
    /// [`IconState::Normal`] returns [`Icon::resolve_color`] untouched, which is what keeps the
    /// default picture byte-identical. A disabled widget (through the base flag or through
    /// [`IconState::Disabled`]) is desaturated towards grey, composed against the widget's own
    /// surface colour when one is set, and its alpha is halved. A selected icon is blended a
    /// little towards [`Color::PRIMARY`].
    fn draw_color(&self) -> Color {
        let base = self.resolve_color();
        if !self.base.is_enabled() || self.state == IconState::Disabled {
            return self.disabled_tint(base);
        }
        if self.state == IconState::Selected {
            return base.blend(&Color::PRIMARY.with_alpha(base.a), 0.35);
        }
        base
    }

    /// The muted colour a disabled icon paints in.
    ///
    /// The grey is the BT.601 luma of the resolved channels — the same [`disabled_luma`] the
    /// bitmap path applies — so a path-table icon and a picture cannot disagree about what
    /// "disabled" looks like. When the control's style supplies a surface colour, the grey is
    /// composed against it so the muted ink sits on the surface it is actually drawn over; without
    /// one, the grey is used directly and the result is the historical disabled colour.
    fn disabled_tint(&self, base: Color) -> Color {
        let grey = disabled_luma(base.r, base.g, base.b);
        let alpha = base.a / 2;
        let grey = Color::rgba(grey, grey, grey, base.a);
        let composed = match self.style().background_color {
            Some(surface) => grey.blend(&surface.with_alpha(base.a), 0.25),
            None => grey,
        };
        Color::rgba(composed.r, composed.g, composed.b, alpha)
    }

    /// The colour to draw with, after theme resolution.
    fn resolve_color(&self) -> Color {
        if let Some(explicit) = self.color {
            return explicit;
        }
        if let Some(themed) = self.style().text_color {
            return themed;
        }
        Color::PRIMARY
    }

    // ── Drawing helpers ──

    /// Returns the icon bounding rect centered in the widget geometry.
    fn icon_rect(&self) -> Rect {
        let rect = self.geometry();
        let size = self.size as u32;
        let x = rect.x + ((rect.width as i32) - size as i32) / 2;
        let y = rect.y + ((rect.height as i32) - size as i32) / 2;
        Rect::new(x.max(rect.x), y.max(rect.y), size.min(rect.width), size.min(rect.height))
    }

    /// Paints the current animation frame into the icon's square box.
    ///
    /// The frame is fitted exactly like [`draw_icon_image`](super::icon::draw_icon_image) fits a
    /// single image, so switching between a still image and a movie does not move the ink. A
    /// disabled or selected state tints the pixels through a reused scratch buffer: the tint is the
    /// same desaturation and alpha reduction [`Icon::draw_color`] applies to vector outlines, so the
    /// two source kinds cannot disagree about what "disabled" looks like.
    #[cfg(feature = "image")]
    fn draw_frames(&mut self, ctx: &mut RenderContext) {
        let Some(frame) = self.frames.get(self.frame_index) else {
            return;
        };
        let rect = self.icon_rect();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let crate::image::ImageData::Rgba8(pixels) = &frame.inner.data else {
            return;
        };
        if pixels.is_empty() {
            return;
        }
        let fitted =
            crate::widget::icon_source::fit_image_into(frame.width(), frame.height(), rect);
        let disabled = !self.base.is_enabled() || self.state == IconState::Disabled;
        let selected = self.state == IconState::Selected && self.base.is_enabled();
        if !disabled && !selected {
            // The frame is fitted into the box, so the destination is usually a different size
            // from the source frame; the draw resamples instead of cropping a block out of it.
            ctx.draw_image_scaled(
                fitted.x,
                fitted.y,
                fitted.width,
                fitted.height,
                frame.width(),
                frame.height(),
                pixels,
            );
            return;
        }
        // The tint is a pure function of the frame, the dither state and the source buffer's
        // generation, so a still control re-runs the per-pixel loop only when one of those
        // changes rather than on every frame.
        let key = (self.frames_generation, self.frame_index, disabled, selected);
        if self.frame_tint_key != Some(key) || self.frame_tint.is_empty() {
            self.frame_tint.clear();
            self.frame_tint.extend_from_slice(pixels);
            if disabled {
                for chunk in self.frame_tint.as_chunks_mut::<4>().0 {
                    let luma = disabled_luma(chunk[0], chunk[1], chunk[2]);
                    chunk[0] = luma;
                    chunk[1] = luma;
                    chunk[2] = luma;
                    chunk[3] /= 2;
                }
            } else {
                let (r, g, b) =
                    (Color::PRIMARY.r as f32, Color::PRIMARY.g as f32, Color::PRIMARY.b as f32);
                for chunk in self.frame_tint.as_chunks_mut::<4>().0 {
                    chunk[0] = (chunk[0] as f32 * 0.65 + r * 0.35).round() as u8;
                    chunk[1] = (chunk[1] as f32 * 0.65 + g * 0.35).round() as u8;
                    chunk[2] = (chunk[2] as f32 * 0.65 + b * 0.35).round() as u8;
                }
            }
            self.frame_tint_key = Some(key);
        }
        // The tinted buffer has the frame's own extent, so it needs the same resample.
        ctx.draw_image_scaled(
            fitted.x,
            fitted.y,
            fitted.width,
            fitted.height,
            frame.width(),
            frame.height(),
            &self.frame_tint,
        );
    }

    /// Draws the icon, preferring the bundled outline data and falling back to generated geometry.
    ///
    /// # The order, and why each step is where it is
    ///
    /// 1. **A built-in token with the `icons` feature on** → its real Material Symbols outline
    ///    ([`IconName::data`]). This is the crate's own vocabulary and it wins, so enabling the
    ///    feature only ever *adds* a path a caller asked for (the historical snapshots stay valid).
    /// 2. **A host-registered name** → the host's outline ([`register_icon`](crate::widget::register_icon)),
    ///    drawn through the same code as a built-in one. A name that is not an [`IconName`] token
    ///    can only be a host icon, which is exactly the case a host registers for.
    /// 3. **Anything else that matches a token** → the generated fallback geometry. The fallback
    ///    must not link the SVG parser, so a build without `icons` draws coarse polygons rather
    ///    than real outlines; that is what keeps the default build byte-identical.
    /// 4. **No match** → the question-mark placeholder.
    ///
    /// # Why the fallback is *derived* rather than hand-drawn
    ///
    /// The fallback used to be 31 hand-written `draw_*` methods — a second source of truth that
    /// could disagree with the SVG data. It did: `Close` and `Cross` were drawn by one method while
    /// the data held two distinct outlines. [`ICON_FALLBACK`](rust_widgets_icons::icon_fallback())
    /// is generated from the **same** `tools/material_symbols/<token>.svg` files as `ICON_DATA`, so
    /// the two paths cannot describe different shapes for one token.
    fn draw_icon(&self, ctx: &mut RenderContext) {
        if let Some(source) = self.icon_source {
            if let Err(error) = paint_icon_with_transform(
                ctx,
                source.into(),
                self.icon_rect(),
                self.draw_color(),
                self.effective_transform(),
            ) {
                log::error!("typed icon could not be painted: {error:?}");
            }
            return;
        }
        #[cfg(feature = "icons")]
        {
            if let Some(name) = IconName::from_name_or_alias(&self.icon_name) {
                // `Some` because the feature is on: the outline is known to exist, so a `None`
                // here would mean the gate let a tokened name through without data.
                if let Some(data) = name.data_opt() {
                    self.draw_outline(ctx, &data);
                    return;
                }
            }
        }
        // A host-registered icon: the name is not one of this crate's tokens, so it can only have
        // come from the registry. It is drawn through the same `draw_outline` a built-in uses, so a
        // registered icon and a bundled one cannot render differently.
        if let Some(data) = crate::widget::display_widgets::icon_data_set::lookup_registered_scaled(
            &self.icon_name,
            self.scale_factor,
        ) {
            self.draw_outline_data(ctx, &data);
            return;
        }
        self.draw_fallback(ctx);
    }

    /// Draws an icon from the generated fallback geometry
    /// ([`IconFallback`](rust_widgets_icons::IconFallback)).
    ///
    /// The token's geometry is looked up in [`ICON_FALLBACK`](rust_widgets_icons::icon_fallback());
    /// all contours are filled together, so oppositely-wound counters remain empty. A name that is
    /// not a token draws the question mark.
    fn draw_fallback(&self, ctx: &mut RenderContext) {
        let rect = self.icon_rect();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let token = IconName::from_name_or_alias(&self.icon_name)
            .map(|name| name.as_str())
            .unwrap_or_else(|| self.icon_name.as_str());
        if !draw_fallback_in(ctx, rect, self.draw_color(), token, self.effective_transform()) {
            self.draw_unknown(ctx);
        }
    }

    /// Draws an icon from outline data — the one path both a bundled and a host icon take.
    ///
    /// All contours are submitted as one non-zero winding fill, so opposite-wound counters remain
    /// empty. Data that does not fit the fixed scratch, or that does not parse, is refused rather
    /// than truncated; the failure is reported through the crate logger.
    ///
    /// # Why this is not gated on `icons`
    ///
    /// A host's registered icon is outline data the host supplied, and it must draw on a build
    /// without the crate's bundled table — that is the whole point of registering one. Only
    /// [`Self::draw_outline`], the bundled-table convenience, needs the feature.
    fn draw_outline_data(&self, ctx: &mut RenderContext, data: &IconData) {
        let rect = self.icon_rect();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        // One geometry path, shared with the free `draw_icon_at` a control uses to paint an icon
        // inline, so an `Icon` widget and a control-drawn icon cannot render differently.
        if let Err(error) =
            draw_outline_in(ctx, rect, self.draw_color(), data, self.effective_transform())
        {
            log::error!("icon '{}' could not be painted: {error:?}", data.name);
        }
    }

    /// Draws an icon from the crate's **bundled** outline table.
    ///
    /// A thin wrapper over [`Self::draw_outline_data`], which does the work; this exists so a call
    /// site in the `icons` path names the bundled table rather than passing a `&IconData` it had to
    /// fetch itself.
    #[cfg(feature = "icons")]
    fn draw_outline(&self, ctx: &mut RenderContext, data: &IconData) {
        self.draw_outline_data(ctx, data);
    }

    /// Draws an unknown icon as a question mark.
    fn draw_unknown(&self, ctx: &mut RenderContext) {
        draw_unknown_in(ctx, self.icon_rect(), self.draw_color());
    }
}

/// Whether two frame lists carry the same frames by identity.
///
/// Used so [`Icon::set_frames`] can return early when the caller re-supplies the list it already
/// owns, which is the same early-return rule every other setter follows. Lengths and dimensions
/// are compared directly, and each frame's pixel buffer is compared by pointer and length, so
/// the check is O(frames) rather than O(pixels) — a large movie no longer costs a full pixel
/// walk just to be told it is unchanged. A same-content list in a fresh allocation is not
/// identity-equal and is adopted; its pixels are identical, so the visible result is too.
#[cfg(all(widgets_unstripped, feature = "image"))]
fn frame_lists_identical(left: &[Image], right: &[Image]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right.iter()).all(|(a, b)| {
            a.width() == b.width()
                && a.height() == b.height()
                && same_pixel_buffer(&a.inner.data, &b.inner.data)
        })
}

/// Whether two image payloads point at the same buffer with the same length.
///
/// The variant discriminant is part of the test, so an RGBA buffer and an RGB buffer that
/// happen to share a byte length are never called equal.
#[cfg(all(widgets_unstripped, feature = "image"))]
fn same_pixel_buffer(left: &crate::image::ImageData, right: &crate::image::ImageData) -> bool {
    if core::mem::discriminant(left) != core::mem::discriminant(right) {
        return false;
    }
    let (left, right) = (left.as_bytes(), right.as_bytes());
    left.len() == right.len() && left.as_ptr() == right.as_ptr()
}

#[cfg(widgets_unstripped)]
impl Widget for Icon {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        // The icon's **own** requested box, not a fixed 24: `set_size` is a documented
        // property that requests a redraw, so a layout that asked this control how much room
        // it wanted and was always told 24 ignored the very setting the caller just made —
        // `Icon::new(rect)` followed by `set_size(48.0)` reserved a 24px slot. The value is
        // rounded to whole pixels because a size hint is in logical pixels, and floored at 1
        // so a degenerate box is still addressable.
        let side = self.size.round().max(1.0) as u32;
        crate::core::Size::new(side, side)
    }

    /// Advances a frame animation by `delta_ms`.
    ///
    /// One frame is shown for [`Icon::frame_interval_ms`] milliseconds, which defaults to
    /// [`ICON_FRAME_INTERVAL_MS`]; the list loops at the end. The return value is `true` while
    /// the list still owes frames (that is, while it has more than one frame), matching the
    /// trait contract a frame loop relies on. A still icon returns `false` and costs nothing on
    /// the animation bus.
    fn tick(&mut self, delta_ms: u32) -> bool {
        #[cfg(feature = "image")]
        {
            if self.frames.len() < 2 {
                return false;
            }
            let interval = self.frame_interval_ms.max(1);
            self.frame_elapsed_ms = self.frame_elapsed_ms.saturating_add(delta_ms);
            let mut advanced = false;
            while self.frame_elapsed_ms >= interval {
                self.frame_elapsed_ms -= interval;
                self.frame_index = (self.frame_index + 1) % self.frames.len();
                advanced = true;
            }
            if advanced {
                self.base.request_frame_repaint();
            }
            true
        }
        #[cfg(not(feature = "image"))]
        {
            let _ = delta_ms;
            false
        }
    }

    /// Whether the icon owns more than one frame and therefore keeps asking for animation frames.
    fn is_animating(&self) -> bool {
        #[cfg(feature = "image")]
        {
            self.frames.len() > 1
        }
        #[cfg(not(feature = "image"))]
        {
            false
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

/// `Icon`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before.
#[cfg(widgets_unstripped)]
impl WidgetProperties for Icon {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "icon_name" => Ok(CapabilityValue::String(self.icon().to_string())),
            "icon_source" => match self.icon_source() {
                None => Ok(CapabilityValue::Null),
                Some(IconSource::Builtin(name)) => Ok(CapabilityValue::IconSpec(
                    crate::widget::icon_source::IconSpec::Builtin(name),
                )),
                // A borrowed static-geometry source has no document representation, so reading it
                // back as one would be a lie; the caller is told instead.
                Some(IconSource::StaticGeometry(_)) => {
                    Err(CapabilityAccessError::IconSourceNotPersistable)
                }
            },
            "size" => Ok(CapabilityValue::Float(f64::from(self.size()))),
            // Reports the *resolved* colour, which is what a reader wants: the
            // colour a draw would use, whether that came from a setter or the
            // theme.
            "color" => Ok(CapabilityValue::String(self.resolve_color().to_hex_rgba())),
            "icon_rotation" => Ok(CapabilityValue::Float(f64::from(self.icon_rotation_degrees()))),
            "icon_flip" => Ok(CapabilityValue::String(
                match (self.transform.flip_horizontal, self.transform.flip_vertical) {
                    (false, false) => "none",
                    (true, false) => "horizontal",
                    (false, true) => "vertical",
                    (true, true) => "both",
                }
                .to_string(),
            )),
            #[cfg(feature = "image")]
            "frame_interval_ms" => Ok(CapabilityValue::UInt(self.frame_interval_ms() as u64)),
            "icon" => Ok(CapabilityValue::String(crate::compat::String::from(self.icon()))),
            "rtl_mirror" => Ok(CapabilityValue::Bool(self.rtl_mirror())),
            "scale_factor" => Ok(CapabilityValue::Float(self.scale_factor() as f64)),
            "state" => Ok(CapabilityValue::String(
                match self.state() {
                    IconState::Normal => "normal",
                    IconState::Disabled => "disabled",
                    IconState::Selected => "selected",
                }
                .to_string(),
            )),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "icon_name" => {
                self.set_icon(&expect_string(value)?);
                Ok(())
            }
            "icon_source" => {
                match value {
                    // `Icon` keeps one active icon state, so clearing the typed source clears the
                    // legacy name with it — the setter pair documents that rule.
                    CapabilityValue::Null => self.clear_icon_source(),
                    CapabilityValue::IconSpec(crate::widget::icon_source::IconSpec::Builtin(
                        name,
                    )) => self.set_icon_source(IconSource::Builtin(name)),
                    // A resource ID needs a host resolver; turning it into a path here would be
                    // guessing at the host's resource policy.
                    CapabilityValue::IconSpec(crate::widget::icon_source::IconSpec::Resource {
                        ..
                    }) => return Err(CapabilityAccessError::ResourceResolutionRequired),
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                }
                Ok(())
            }
            "size" => {
                self.set_size(expect_f64(value)? as f32);
                Ok(())
            }
            "color" => match value {
                // `Null` restores "follow the theme", which is the state a fresh icon
                // starts in; the getter then reports whatever the theme resolves.
                CapabilityValue::Null => {
                    self.clear_color();
                    Ok(())
                }
                other => {
                    let raw = expect_string(other)?;
                    let color =
                        Color::parse_hex(&raw).ok_or(CapabilityAccessError::TypeMismatch)?;
                    self.set_color(color);
                    Ok(())
                }
            },
            "icon_rotation" => {
                self.set_icon_rotation(expect_f64(value)? as f32);
                Ok(())
            }
            "icon_flip" => {
                let token = expect_string(value)?;
                let (horizontal, vertical) = match token.as_str() {
                    "none" => (false, false),
                    "horizontal" => (true, false),
                    "vertical" => (false, true),
                    "both" => (true, true),
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_icon_flip(horizontal, vertical);
                Ok(())
            }
            #[cfg(feature = "image")]
            "frame_interval_ms" => {
                self.set_frame_interval_ms(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "icon" => {
                let text = crate::widget::capability::coercion::expect_string(value)?;
                self.set_icon(&text);
                Ok(())
            }
            "rtl_mirror" => {
                self.set_rtl_mirror(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "scale_factor" => {
                self.set_scale_factor(crate::widget::capability::coercion::expect_f32(value)?);
                Ok(())
            }
            "state" => {
                let token = crate::widget::capability::coercion::expect_string(value)?;
                let next = match token.as_str() {
                    "normal" => IconState::Normal,
                    "disabled" => IconState::Disabled,
                    "selected" => IconState::Selected,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_state(next);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        #[cfg(feature = "image")]
        {
            property_names_of![
                "icon_name",
                "icon_source",
                "size",
                "color",
                "icon_rotation",
                "icon_flip",
                "frame_interval_ms",
                "icon",
                "rtl_mirror",
                "scale_factor",
                "state",
                BASE_PROPERTY_NAMES
            ]
        }
        #[cfg(not(feature = "image"))]
        {
            property_names_of![
                "icon_name",
                "icon_source",
                "size",
                "color",
                "icon_rotation",
                "icon_flip",
                "icon",
                "rtl_mirror",
                "scale_factor",
                "state",
                BASE_PROPERTY_NAMES
            ]
        }
    }

    /// Applies resolver-produced content through the same `icon_source` property the host reads.
    fn set_resolved_icon_source(
        &mut self,
        source: Option<IconSource>,
    ) -> Result<(), CapabilityAccessError> {
        match source {
            Some(source) => self.set_icon_source(source),
            None => self.clear_icon_source(),
        }
        Ok(())
    }

    /// Runs one of the commands `icon` publishes.
    ///
    /// Both published names assign state: `set_icon_name` a name and `set_size` a
    /// pixel size. Neither has a zero-argument meaning in this control's API, so both
    /// are refused as [`CapabilityAccessError::OutOfRange`] — use `set("icon_name", ..)`
    /// / `set("size", ..)` — rather than reported as unknown.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "set_icon_name" | "set_size" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

#[cfg(widgets_unstripped)]
impl Draw for Icon {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        // A frame list is an image source of its own: it replaces the outline entirely, exactly as
        // an explicit `Image` source does on the other controls. Disabled and selected tinting is
        // applied by `draw_frames`, so the state contract holds for both source kinds.
        #[cfg(feature = "image")]
        if !self.frames.is_empty() {
            self.draw_frames(context);
            return;
        }
        // `draw_color` reads the base enabled flag and the explicit state; the draw path no longer
        // pins a colour into `self.color`, so it cannot clobber a caller's explicit setting.
        self.draw_icon(context);
    }
}

#[cfg(widgets_unstripped)]
impl EventHandler for Icon {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
    }
}

#[cfg(all(test, widgets_unstripped))]
mod tests {
    use super::*;

    #[test]
    fn icon_default_creation() {
        let icon = Icon::new(Rect::new(0, 0, 24, 24));
        assert_eq!(icon.kind(), WidgetKind::Icon);
        assert_eq!(icon.icon(), "check");
        assert!((icon.size() - 24.0).abs() < f32::EPSILON);
        assert_eq!(icon.color(), Color::PRIMARY);
    }

    #[test]
    fn icon_set_icon_and_color() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon("heart");
        assert_eq!(icon.icon(), "heart");

        icon.set_icon_enum(IconName::Star);
        assert_eq!(icon.icon(), "star");

        icon.set_color(Color::RED);
        assert_eq!(icon.color(), Color::RED);

        icon.set_size(32.0);
        assert!((icon.size() - 32.0).abs() < f32::EPSILON);
    }

    // ── Theme-driven colour ──────────────────────────────────────────────

    /// A freshly created icon reports the fallback colour, and an explicit setter
    /// still wins over it.
    #[test]
    fn colour_resolution_prefers_an_explicit_setter() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        assert_eq!(icon.explicit_color(), None, "a new icon follows the theme");
        assert_eq!(icon.color(), Color::PRIMARY, "with no theme, the fallback stands");

        icon.set_color(Color::RED);
        assert_eq!(icon.explicit_color(), Some(Color::RED));
        assert_eq!(icon.color(), Color::RED);

        icon.clear_color();
        assert_eq!(icon.explicit_color(), None, "clearing returns the icon to the theme");
        assert_eq!(icon.color(), Color::PRIMARY);
    }

    /// The icon picks up the text colour from its `WidgetStyle`, which is what the
    /// theme populates. Before this the icon ignored `WidgetStyle` entirely and
    /// stayed `Color::PRIMARY` through a theme switch.
    #[test]
    fn colour_resolution_follows_the_widget_style() {
        use crate::style::WidgetStyle;

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        let themed = Color::rgba(7, 8, 9, 255);
        icon.set_style(WidgetStyle::default().with_text_color(themed));

        assert_eq!(icon.color(), themed, "the style's text colour must drive the icon");

        // An explicit colour still outranks the style.
        icon.set_color(Color::RED);
        assert_eq!(icon.color(), Color::RED);
    }

    /// Drawing a disabled icon must not destroy the caller's colour.
    ///
    /// # The defect this pins
    ///
    /// `Icon::draw` pins a grey for the disabled appearance and then restored `self.color = None`
    /// — not the value it had saved. A `set_color(red)` icon therefore **permanently** lost red
    /// the first time it was painted disabled: re-enabling it painted the theme colour, not the
    /// caller's. The draw path may not write a control's resolved state, and the pre-draw value is
    /// exactly the state that says so.
    #[test]
    fn drawing_disabled_does_not_discard_an_explicit_colour() {
        use crate::render::{PaintBackend, RenderContext, SoftwarePaintBackend};
        use crate::widget::draw::Draw;

        let bounds = Rect::new(0, 0, 24, 24);
        let mut icon = Icon::new(bounds);
        icon.set_icon("heart");
        icon.set_color(Color::RED);

        let mut surface = SoftwarePaintBackend::new(bounds.size(), 1.0);
        surface.begin_frame(Color::WHITE);
        {
            let mut context = RenderContext::new(&mut surface);
            icon.draw(&mut context);
        }

        assert_eq!(
            icon.explicit_color(),
            Some(Color::RED),
            "a normal draw must leave the caller's colour untouched"
        );

        // Disable, draw, and re-check: this is the path that used to reset the pin to `None`.
        icon.set_enabled(false);
        surface.begin_frame(Color::WHITE);
        {
            let mut context = RenderContext::new(&mut surface);
            icon.draw(&mut context);
        }
        assert_eq!(
            icon.explicit_color(),
            Some(Color::RED),
            "a disabled draw must restore the caller's colour, not clear it"
        );
        icon.set_enabled(true);
        assert_eq!(icon.color(), Color::RED, "re-enabling must paint the caller's colour again");
    }

    /// The `color` property is readable and writable, and a malformed value is
    /// rejected rather than silently ignored.
    #[test]
    fn the_color_property_round_trips_and_rejects_garbage() {
        use crate::widget::capability::WidgetProperties;

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        assert!(icon.property_names().contains(&"color"));

        icon.set("color", CapabilityValue::String("#11223344".to_string()))
            .expect("a hex colour must be accepted");
        assert_eq!(icon.color(), Color::rgba(0x11, 0x22, 0x33, 0x44));

        assert_eq!(
            icon.set("color", CapabilityValue::String("not-a-colour".to_string())),
            Err(CapabilityAccessError::TypeMismatch),
            "an unparsable colour must be reported"
        );
    }

    /// Every variant round-trips through `as_str` -> `from_name`.
    ///
    /// # Why this walks `ALL` rather than a hand-written list
    ///
    /// It used to spell out all 31 variants by hand, which meant a variant added to the enum but
    /// forgotten here — or a stale entry for one that had been removed — needed a test edit to
    /// stay honest. Walking `ALL` covers every variant the type declares, by construction, so the
    /// test cannot fall behind the enum.
    #[test]
    fn icon_name_enum_roundtrip() {
        for name in IconName::ALL {
            let s = name.as_str();
            let parsed = IconName::from_name(s);
            assert!(parsed.is_some(), "Failed to parse icon name: {s}");
            assert_eq!(parsed.unwrap(), name);
        }
        // And the enum must have more than one variant, so an `ALL` that accidentally fell empty
        // cannot make the loop above pass vacuously.
        assert!(IconName::ALL.len() > 1, "the enum must declare more than one icon");
    }

    /// Every designer alias points at a real, drawable variant and accepts both spellings.
    ///
    /// The table is deliberately small: an alias is only added when the reused glyph is a
    /// truthful stand-in. This test keeps the two halves of that claim together — the target must
    /// be in `ALL` (so it has data), and the designer spelling must resolve through the same
    /// `from_name` door a host uses.
    #[test]
    fn designer_aliases_resolve_to_real_glyphs() {
        assert!(!IconName::designer_aliases().is_empty());
        for (alias, target) in IconName::designer_aliases() {
            assert!(
                IconName::ALL.contains(target),
                "alias {alias:?} points outside the glyph-bearing vocabulary"
            );
            assert_eq!(IconName::from_name_or_alias(alias), Some(*target), "{alias}");
            let underscored = alias.replace('-', "_");
            assert_eq!(IconName::from_name_or_alias(&underscored), Some(*target), "{underscored}");
            // The generated parser stays token-only, which is what keeps its producer's
            // `--check` byte-identical.
            assert_eq!(IconName::from_name(alias), None, "{alias} is an alias, not a token");
            assert_eq!(IconName::canonical_token_for_alias(alias), Some(target.as_str()));
            assert!(is_designer_alias(alias));
        }
        // RW-36: the six names that used to have no truthful stand-in now have their own real
        // outlines, so the designer spelling resolves to that variant rather than the
        // question-mark placeholder.
        assert_eq!(IconName::from_name_or_alias("debug-bug"), Some(IconName::DebugBug));
        assert_eq!(IconName::from_name_or_alias("tools-terminal"), Some(IconName::ToolsTerminal));
        assert_eq!(IconName::from_name_or_alias("test-flask"), Some(IconName::TestFlask));
    }

    /// The RTL mirror is intent, and the direction is read at draw time.
    ///
    /// This is the behaviour a language switch needs: the same widget mirrors without being
    /// rebuilt, and an explicit flip composes with the automatic one by exclusive-or.
    #[test]
    fn the_rtl_mirror_follows_the_ambient_direction() {
        use crate::core::TextDirection;
        use crate::style::environment::{
            install_environment, uninstall_environment, DefaultEnvironment, EnvironmentProvider,
        };

        struct Rtl;
        impl EnvironmentProvider for Rtl {
            fn text_direction(&self) -> TextDirection {
                TextDirection::RightToLeft
            }
        }

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        assert!(!icon.rtl_mirror());
        assert!(!icon.effective_transform().flip_horizontal);

        let previous = install_environment(Box::new(Rtl));
        icon.set_rtl_mirror(true);
        assert!(icon.rtl_mirror());
        assert!(
            icon.effective_transform().flip_horizontal,
            "an RTL environment must mirror an icon that asked for it"
        );
        assert!(
            !icon.icon_transform().flip_horizontal,
            "the getter reports what the caller set, not the ambient mirror"
        );

        icon.set_icon_flip(true, false);
        assert!(
            !icon.effective_transform().flip_horizontal,
            "the explicit flip and the RTL mirror cancel"
        );

        let _previous = install_environment(Box::new(DefaultEnvironment));
        assert!(
            icon.effective_transform().flip_horizontal,
            "an LTR environment leaves the explicit flip alone"
        );
        icon.set_icon_flip(false, false);
        icon.set_rtl_mirror(false);
        assert!(!icon.effective_transform().flip_horizontal);

        drop(previous);
        uninstall_environment();
    }

    #[test]
    fn icon_svg_output_check() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon("check");

        let svg = crate::widget::svg::render_to_svg(&mut icon);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
    }

    #[test]
    fn static_compound_icon_preserves_holes_and_replaces_legacy_state() {
        use crate::render::{PaintBackend, RenderContext, SoftwarePaintBackend};
        use crate::widget::draw::Draw;

        static RING: IconData =
            IconData { name: "ring", grid: 24, paths: &["M2-2H22V-22H2Z M7-7V-17H17V-7Z"] };
        let bounds = Rect::new(0, 0, 24, 24);
        let mut icon = Icon::new(bounds);
        let source = IconSource::static_geometry(&RING);
        icon.set_icon_source(source);
        assert_eq!(icon.icon_source(), Some(source));
        assert!(icon.icon().is_empty(), "static geometry has no legacy token name");

        let mut backend = SoftwarePaintBackend::new(bounds.size(), 1.0);
        backend.begin_frame(Color::TRANSPARENT);
        {
            let mut context = RenderContext::new(&mut backend);
            icon.draw(&mut context);
        }
        backend.end_frame();
        let pixels = backend.frame_rgba();
        let alpha_at = |x: usize, y: usize| pixels[(y * 24 + x) * 4 + 3];
        assert_eq!(alpha_at(12, 12), 0, "opposite-wound inner contours must remain transparent");
        assert_eq!(alpha_at(3, 12), 255, "the surrounding contour must be filled");

        icon.set_icon("check");
        assert_eq!(icon.icon_source(), None, "a legacy setter replaces the typed source");
        assert_eq!(icon.icon(), "check");
        icon.set_icon_source(source);
        icon.clear_icon_source();
        assert_eq!(icon.icon_source(), None);
        assert!(icon.icon().is_empty(), "clearing removes rather than revives a prior source");

        let builtin = IconSource::builtin(IconName::Info);
        icon.set_icon_source(builtin);
        assert_eq!(icon.icon_source(), Some(builtin));
        assert_eq!(icon.icon(), "info", "typed built-ins expose their canonical legacy token");
        icon.set_icon("warning");
        assert_eq!(icon.icon_source(), None, "the legacy setter also replaces a typed built-in");
        assert_eq!(icon.icon(), "warning");
    }

    #[test]
    fn the_icon_source_property_round_trips_and_refuses_a_runtime_only_source() {
        use crate::widget::icon_source::{IconColorMode, IconSpec};

        static RING: IconData =
            IconData { name: "ring", grid: 24, paths: &["M2-2H22V-22H2Z M7-7V-17H17V-7Z"] };

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        assert_eq!(icon.get("icon_source"), Ok(CapabilityValue::Null), "a fresh icon has none");
        assert!(icon.property_names().contains(&"icon_source"), "the name must be published");

        // The persisted value is what a document carries, so it must survive the write *and* the
        // read, and the control's own getter must agree with it.
        icon.set("icon_source", CapabilityValue::IconSpec(IconSpec::Builtin(IconName::Info)))
            .expect("a built-in token is persistable");
        assert_eq!(icon.icon_source(), Some(IconSource::Builtin(IconName::Info)));
        assert_eq!(
            icon.get("icon_source"),
            Ok(CapabilityValue::IconSpec(IconSpec::Builtin(IconName::Info)))
        );
        assert_eq!(icon.icon(), "info", "one active state: the legacy name reports the token");

        // A resource descriptor needs the host's resolver, which a property write does not have.
        assert_eq!(
            icon.set(
                "icon_source",
                CapabilityValue::IconSpec(IconSpec::Resource {
                    id: "project/icons/a".into(),
                    color_mode: IconColorMode::Monochrome,
                })
            ),
            Err(CapabilityAccessError::ResourceResolutionRequired)
        );

        // A runtime-only source has no document form, so reading it back refuses rather than
        // reporting `Null`, which a caller cannot tell apart from "this icon has no source".
        icon.set_icon_source(IconSource::static_geometry(&RING));
        assert_eq!(icon.get("icon_source"), Err(CapabilityAccessError::IconSourceNotPersistable));

        // `Null` clears both channels, so they cannot disagree after a reset.
        icon.set("icon_source", CapabilityValue::Null).expect("null clears the source");
        assert_eq!(icon.icon_source(), None);
        assert!(icon.icon().is_empty(), "clearing the typed source clears the legacy name too");
    }

    #[test]
    fn icon_svg_output_star() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon_enum(IconName::Star);

        let svg = crate::widget::svg::render_to_svg(&mut icon);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
    }

    #[test]
    fn icon_svg_output_warning() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon("warning");

        let svg = crate::widget::svg::render_to_svg(&mut icon);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
    }

    #[test]
    fn icon_event_forwarding() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        // Should not panic
        icon.handle_event(&Event::MouseMove { pos: Point::new(10, 10) });
        icon.handle_event(&Event::MousePress { pos: Point::new(10, 10), button: 1, modifiers: 0 });
    }

    #[test]
    fn icon_unknown_fallback() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon("nonexistent");

        let svg = crate::widget::svg::render_to_svg(&mut icon);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
    }

    // ── The bundled outline path (opt-in `icons` feature) ────────────────

    /// Every token draws real ink through the data path, and no two draw the same picture.
    ///
    /// # Why this is a rendering test and not only a data test
    ///
    /// `tests/icon_data_integrity_test.rs` proves the *data* is complete and distinct. It cannot
    /// prove the data reaches the screen: a draw path that parsed nothing, or filled nothing, would
    /// leave that test green while every icon rendered blank. This renders each token through the
    /// real pipeline and asserts the emitted geometry is non-empty — the "no silent placeholder"
    /// check ICON-4 asks for, one level below the census gate.
    /// `alloc_frugal` rather than `not(feature = "mini")`: the two are the same condition
    /// (`alloc_frugal` *is* `feature = "mini"`, defined in `build.rs`), and rule #47 requires
    /// the profile gate to be spelled through the alias so the same fact is not written two
    /// ways across the tree.
    #[cfg(all(feature = "icons", not(alloc_frugal)))]
    #[test]
    fn every_tokened_icon_draws_a_distinct_outline() {
        use crate::widget::svg::render_to_svg;
        use std::collections::HashMap;

        // Two things are asked here, because the catalogue makes them different questions.
        //
        // 1. **Every** token draws its data. A token whose data never reached the draw renders no
        //    `<path>` at all, which is the failure this half exists to catch.
        // 2. The **curated** tokens draw distinct pictures. That is the `Close == Cross` rule, and
        //    it belongs to the vocabulary this crate names itself. It cannot be asked of the whole
        //    catalogue: upstream's own families differ by a unit at most (`keyboard_arrow_down` vs
        //    `expand_more`, which `chevron_down` resolves to) and render as one picture, which is
        //    upstream's choice rather than a defect here. `tests/icon_data_integrity_test.rs`
        //    checks the catalogue's *data* for unrecorded duplicates, which is where a misrouted
        //    token would show.
        let aliases: HashMap<&'static str, rust_widgets_icons::IconName> =
            rust_widgets_icons::UPSTREAM_ALIASES.iter().copied().collect();
        let declared_alias = |a: &str, b: &str| {
            aliases.get(a).is_some_and(|canonical| canonical.as_str() == b)
                || aliases.get(b).is_some_and(|canonical| canonical.as_str() == a)
        };

        let mut seen: HashMap<String, &'static str> = HashMap::new();
        for (index, token) in IconName::ALL.into_iter().enumerate() {
            let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
            icon.set_icon_enum(token);
            let svg = render_to_svg(&mut icon);
            // The data path emits `<path>` fills; the hand-drawn fallback emits `<line>`/`<circle>`.
            assert!(
                svg.contains("<path"),
                "{token:?} rendered no outline path, so the data did not reach the draw: {svg}"
            );
            if index >= IconName::CURATED_TOKENS {
                continue;
            }
            if let Some(other) = seen.get(&svg) {
                assert!(
                    declared_alias(token.as_str(), other),
                    "{token:?} draws the same picture as {other}, and the data does not record \
                     them as upstream aliases"
                );
            } else {
                seen.insert(svg, token.as_str());
            }
        }
    }

    /// With the feature off, a tokened icon still draws — through the generated fallback.
    ///
    /// This is the property that keeps a default build's snapshots from being *empty*: the data
    /// path must not become the *only* path, or a build without the payload would render nothing.
    ///
    /// # Why the assertion is `<path>` and not `<line>`
    ///
    /// It used to assert `<line>`, because the fallback was 31 hand-written methods that drew line
    /// and circle primitives. The fallback is now derived from the same Material Symbols outlines as
    /// the data (see `icon_fallback_data`), so it emits filled `<path>` polygons — the same kind of
    /// geometry the `icons` build emits, from the same source. Asserting `<path>` is therefore the
    /// stronger check: it proves the fallback drew a real outline, not that a particular primitive
    /// survived.
    #[cfg(not(feature = "icons"))]
    #[test]
    fn a_tokened_icon_still_draws_without_the_data() {
        use crate::widget::svg::render_to_svg;

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon_enum(IconName::Check);
        let svg = render_to_svg(&mut icon);
        assert!(
            svg.contains("<path"),
            "the generated fallback must still draw a real outline: {svg}"
        );
        // And it must be a *check*, not the unknown placeholder: a fallback that fell through to
        // `draw_unknown` would still contain no `<path>` (it draws text), so this is the assertion
        // that the token was actually found in the fallback table.
        assert!(!svg.contains("?"), "the fallback must find the token, not draw the placeholder");
    }

    // ── The generated fallback table (BLUE25 follow-up: fallback shares the data's source) ──

    /// The fallback table lines up with `IconName`, and its geometry is the curated prefix.
    ///
    /// # Why this is a source-level test and not a rendering one
    ///
    /// `every_tokened_icon_draws_a_distinct_outline` renders through the *data* path; the fallback
    /// is a different table, so it needs its own check. Running in `cfg(test)` of the widget module
    /// is what makes it run on a build **without** `data` too, where the fallback is the only
    /// geometry an icon has.
    ///
    /// # Why the table is layered, and what this asserts about it
    ///
    /// The table is dense — one entry per `IconName`, because it is indexed by the variant's
    /// discriminant — but only the first [`FALLBACK_GEOMETRY_ENTRIES`] carry polygons: the curated
    /// tokens a control in this crate names directly. Flattening the catalogue's 4,248 outlines
    /// here would add ~12 MB of constants to every build without `data`, `mini` and `embedded`
    /// included, for geometry those profiles never draw.
    ///
    /// So the assertions are: the order matches the enum, every entry has a usable grid, the
    /// entries **inside** the prefix are real polygons, the entries outside it are empty, and no
    /// two prefix entries draw one picture. That last one is the `Close == Cross` rule, and it is
    /// why the catalogue's entries must stay empty: upstream aliases its own names, so a complete
    /// table could not satisfy it.
    #[test]
    fn the_fallback_table_is_complete_and_distinct() {
        let fallback = rust_widgets_icons::icon_fallback();

        assert_eq!(
            fallback.len(),
            IconName::ALL.len(),
            "the fallback table and the IconName variants disagree on how many icons exist"
        );
        let geometry = rust_widgets_icons::FALLBACK_GEOMETRY_ENTRIES;
        assert!(geometry > 0, "the fallback table carries no geometry at all");
        assert!(
            geometry <= fallback.len(),
            "the fallback geometry prefix ({geometry}) is longer than the table ({})",
            fallback.len()
        );

        for (index, (entry, variant)) in fallback.iter().zip(IconName::ALL.iter()).enumerate() {
            assert_eq!(
                entry.name,
                variant.as_str(),
                "the fallback table's order has drifted from IconName's declaration order"
            );
            assert!(entry.grid > 0, "{:?} has a zero grid, so it cannot be scaled", entry.name);
            if index >= geometry {
                assert!(
                    entry.contours.is_empty(),
                    "{:?} is outside the curated prefix but carries fallback geometry, which \
                     puts a per-icon constant into every build without `data`",
                    entry.name
                );
                continue;
            }
            assert!(!entry.contours.is_empty(), "{:?} has no fallback geometry", entry.name);
            let mut points = 0usize;
            for contour in entry.contours {
                assert!(
                    contour.len() >= 3,
                    "{:?} has a contour of {} points, which cannot be a polygon",
                    entry.name,
                    contour.len()
                );
                points += contour.len();
            }
            assert!(points > 0, "{:?} flattened to geometry with no points", entry.name);
        }

        // No two *drawn* entries share their whole geometry: the `Close == Cross` rule, applied to
        // the fallback, since both tables are derived from the same source and must stay distinct.
        let drawn: Vec<&rust_widgets_icons::IconFallback> =
            fallback.iter().filter(|entry| !entry.contours.is_empty()).collect();
        for (index, entry) in drawn.iter().enumerate() {
            for other in &drawn[index + 1..] {
                let same = entry.contours.len() == other.contours.len()
                    && entry.contours.iter().zip(other.contours.iter()).all(|(a, b)| a == b);
                assert!(
                    !same,
                    "{:?} and {:?} have identical fallback geometry, so two names draw one \
                     picture",
                    entry.name, other.name
                );
            }
        }
    }

    /// A catalogue token draws no fallback geometry, and says so instead of painting nothing.
    ///
    /// # Why this is asserted rather than assumed
    ///
    /// The dense layered table makes "this token has an entry" and "this token has geometry" two
    /// different questions. Reporting the second as the first is exactly the outcome §19.4 forbids:
    /// `draw_fallback_in` answers `false`, so `Icon` draws its "unknown" mark and `draw_icon_at`
    /// reports `EmptyGeometry` — visible failures rather than an invisible no-op.
    #[cfg(not(feature = "icons"))]
    #[test]
    fn a_catalogue_token_has_no_fallback_geometry_and_says_so() {
        use crate::widget::svg::render_to_svg;

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon_enum(IconName::Alarm);
        let svg = render_to_svg(&mut icon);
        assert!(
            !svg.contains("<path"),
            "a catalogue token must not paint fallback geometry it does not carry: {svg}"
        );
    }

    // ── Measure / validate: one box rule, two honest stages ───────────────────

    /// A slot that is not square must not stretch the glyph, and the box `measure_icon` reports
    /// must be the box a draw lands in — otherwise a caller reserving room from the measurement
    /// would reserve the wrong room.
    #[cfg(feature = "icons")]
    #[test]
    fn measure_icon_is_square_contain_and_matches_where_the_glyph_is_drawn() {
        use crate::core::Size;
        use crate::render::{PaintBackend, RenderContext, SoftwarePaintBackend};

        let wide = Rect::new(10, 20, 40, 12);
        let metrics =
            measure_icon(IconRef::Builtin(IconName::Info), wide).expect("a bundled token measures");
        assert_eq!(
            (metrics.bounds.width, metrics.bounds.height),
            (12, 12),
            "the square side is the slot's smaller dimension"
        );
        assert_eq!((metrics.bounds.x, metrics.bounds.y), (24, 20), "centred in the slot");
        assert!(!metrics.is_empty());

        // Where the glyph actually lands: the rasterised ink must stay inside the measured box.
        // Reading the pixels rather than the geometry is what makes this a check of the draw and not
        // a restatement of the measurement.
        let mut backend = SoftwarePaintBackend::new(Size::new(64, 40), 1.0);
        backend.begin_frame(Color::TRANSPARENT);
        {
            let mut ctx = RenderContext::new(&mut backend);
            paint_icon(&mut ctx, IconRef::Builtin(IconName::Info), wide, Color::BLACK)
                .expect("the bundled outline paints");
        }
        backend.end_frame();
        let mut ink = 0usize;
        let (left, top) = (metrics.bounds.x, metrics.bounds.y);
        let (right, bottom) =
            (left + metrics.bounds.width as i32, top + metrics.bounds.height as i32);
        for y in 0..40i32 {
            for x in 0..64i32 {
                let alpha = PaintBackend::frame_rgba(&backend)[((y * 64 + x) * 4 + 3) as usize];
                if alpha == 0 {
                    continue;
                }
                ink += 1;
                assert!(
                    (left..right).contains(&x) && (top..bottom).contains(&y),
                    "ink at ({x}, {y}) escapes the measured box {left}..{right} x {top}..{bottom}"
                );
            }
        }
        assert!(ink > 0, "the glyph must actually paint inside its box");

        // A square slot measures back to itself, which is what every existing caller passes and why
        // this rule is behaviour preserving for them.
        let square = Rect::new(4, 5, 16, 16);
        assert_eq!(
            measure_icon(IconRef::Builtin(IconName::Save), square).expect("measures").bounds,
            square
        );
        assert_eq!(metrics.source_extent, u32::from(IconName::Info.data().grid));
    }

    #[test]
    fn measure_icon_reports_an_empty_slot_as_empty_rather_than_failing() {
        let metrics = measure_icon(IconRef::Builtin(IconName::Info), Rect::new(0, 0, 0, 8))
            .expect("an empty slot is not an error");
        assert!(metrics.is_empty());
    }

    /// Stage one answers the source questions, including the contour budget, which is not rounded by
    /// device placement.
    #[cfg(feature = "icons")]
    #[test]
    fn validate_icon_reports_the_source_budget_and_refuses_the_undrawable() {
        let metadata =
            validate_icon(IconRef::Builtin(IconName::Info)).expect("a bundled token validates");
        assert_eq!(metadata.grid, IconName::Info.data().grid);
        assert!(metadata.contour_count >= 1);

        static HOLE: IconData = IconData {
            name: "validate-hole",
            grid: 24,
            paths: &["M2-2H22V-22H2Z M7-7V-17H17V-7Z"],
        };
        let two = validate_icon(IconRef::StaticGeometry(&HOLE)).expect("two subpaths validate");
        assert_eq!(two.contour_count, 2, "one contour per `d` subpath");
        assert_eq!(two.grid, 24);

        // Zero grid, unparseable data, and no geometry at all are three distinct refusals.
        static ZERO_GRID: IconData = IconData { name: "zero", grid: 0, paths: &["M0 0L1 0Z"] };
        assert_eq!(
            validate_icon(IconRef::StaticGeometry(&ZERO_GRID)),
            Err(IconPaintError::ZeroGrid)
        );

        static BROKEN: IconData = IconData { name: "broken", grid: 24, paths: &["M0 0L oops"] };
        assert!(matches!(
            validate_icon(IconRef::StaticGeometry(&BROKEN)),
            Err(IconPaintError::InvalidGeometry(crate::render::path::FlattenError::Parse(_)))
        ));

        // An empty `d` parses and declares no contour, so it is `EmptyGeometry` rather than a
        // passing zero-contour success.
        static NO_CONTOURS: IconData = IconData { name: "none", grid: 24, paths: &[""] };
        assert_eq!(
            validate_icon(IconRef::StaticGeometry(&NO_CONTOURS)),
            Err(IconPaintError::EmptyGeometry)
        );
    }

    /// A source that is valid but finer than one device pixel at a small size really does draw
    /// nothing — and that is **stage two**'s answer, reported at paint time for the size asked for,
    /// not a stage-one refusal of the source. Both halves are asserted so neither can quietly take
    /// over the other's job.
    #[test]
    fn a_source_too_fine_for_the_slot_is_refused_at_paint_time_not_at_validation() {
        use crate::core::Size;
        use crate::render::{PaintBackend, RenderContext, SoftwarePaintBackend};

        static TINY: IconData = IconData { name: "tiny", grid: 960, paths: &["M0 0L10 0L10 -10Z"] };
        assert!(
            validate_icon(IconRef::StaticGeometry(&TINY)).is_ok(),
            "the source itself is valid"
        );

        let mut backend = SoftwarePaintBackend::new(Size::new(24, 24), 1.0);
        backend.begin_frame(Color::TRANSPARENT);
        let mut ctx = RenderContext::new(&mut backend);
        assert_eq!(
            paint_icon(
                &mut ctx,
                IconRef::StaticGeometry(&TINY),
                Rect::new(0, 0, 24, 24),
                Color::BLACK
            ),
            Err(IconPaintError::EmptyGeometry),
            "at 24 px the whole outline is sub-pixel, which paint reports for that size"
        );
    }

    /// An icon the geometry table does not know must not report a successful draw.
    #[test]
    fn painting_a_token_with_no_geometry_is_a_failure_not_a_silent_success() {
        use crate::core::Size;
        use crate::render::{PaintBackend, RenderContext, SoftwarePaintBackend};

        // Every `IconName` variant is covered by the generated table (asserted elsewhere), so this
        // exercises the *token* path through a name that is not one: `draw_icon_named` returns
        // `false` for it, and `paint_icon`'s fallback arm must not claim `Drawn`.
        let mut backend = SoftwarePaintBackend::new(Size::new(24, 24), 1.0);
        backend.begin_frame(Color::TRANSPARENT);
        let mut ctx = RenderContext::new(&mut backend);
        assert!(!draw_icon_named(&mut ctx, Rect::new(0, 0, 24, 24), Color::BLACK, "not-an-icon"));
        assert!(!icon_token_is_drawable("not-an-icon"));
    }

    // ── Host-registered icons (`register_icon`) ───────────────────────────────

    /// A registered icon **draws**, through the real pipeline, on any build.
    ///
    /// # Why this is a rendering test and not a registry test
    ///
    /// `icon_registry`'s own test proves the table stores and returns what was registered. It
    /// cannot prove the draw path *consults* it — a registry nothing reads is a dead entry point.
    /// This registers an outline under a name no `IconName` covers, renders it, and asserts real
    /// geometry came out: the wiring, not the storage.
    ///
    /// It runs on both feature states on purpose. A build without `icons` has no bundled table, and
    /// a host icon must still draw there — that is the case the registry exists for, and gating the
    /// test on `icons` would leave the important half unverified.
    #[test]
    fn a_registered_icon_draws_through_the_real_pipeline() {
        use crate::widget::svg::render_to_svg;
        use crate::widget::{clear_registered_icons, register_icon};

        clear_registered_icons();
        // A closed triangle on the 960-grid, `y` negative upward — the same convention the bundled
        // data uses, so this exercises the normal placement path rather than a special case.
        assert!(register_icon("host_probe", &["M480-200 240-440l480 480-240-240Z"]));

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon("host_probe");
        let svg = render_to_svg(&mut icon);

        assert!(
            svg.contains("<path"),
            "a registered icon must draw real geometry, not fall through to the placeholder: {svg}"
        );
        // The placeholder draws text; a `?` here would mean the name was not found, i.e. the draw
        // path did not consult the registry.
        assert!(!svg.contains("?"), "the registered name must resolve, not draw the placeholder");

        clear_registered_icons();
    }

    /// A name that is neither a built-in token nor registered still draws the placeholder.
    ///
    /// The control for the test above: if any name reached real geometry, the previous test would
    /// pass for the wrong reason.
    ///
    /// # Why the discriminator is the picture, not `<path>`
    ///
    /// `draw_unknown` draws a `?`, and the text layer rasterises a glyph to per-pixel `<path>`
    /// rectangles — so "contains no `<path>`" would be false for the placeholder too, and an
    /// earlier revision of this test asserted exactly that wrongly. The real difference is *what*
    /// is drawn: a registered icon emits its own outline (many points, spanning the box), while
    /// the placeholder emits the `?` glyph's pixels. Comparing against the placeholder's own output
    /// is the honest check.
    #[test]
    fn an_unknown_name_still_draws_the_placeholder() {
        use crate::widget::clear_registered_icons;
        use crate::widget::svg::render_to_svg;

        clear_registered_icons();
        let mut unknown = Icon::new(Rect::new(0, 0, 24, 24));
        unknown.set_icon("definitely_not_a_token");
        let unknown_svg = render_to_svg(&mut unknown);

        // A registered icon draws a *different* picture from the placeholder.
        let mut registered = Icon::new(Rect::new(0, 0, 24, 24));
        crate::widget::register_icon(
            "probe_for_placeholder",
            &["M480-200 240-440l480 480-240-240Z"],
        );
        registered.set_icon("probe_for_placeholder");
        let registered_svg = render_to_svg(&mut registered);
        clear_registered_icons();

        assert_ne!(
            unknown_svg, registered_svg,
            "an unknown name must not draw what a registered icon draws"
        );
        // And the unknown name's picture must not be empty: a placeholder is still ink.
        assert!(
            unknown_svg.contains("<path") || unknown_svg.contains("<rect"),
            "the placeholder must draw something: {unknown_svg}"
        );
    }

    /// An icon on a non-960 grid must land inside the box it was given.
    ///
    /// # The defect this pins
    ///
    /// `IconPlacement::map` translated design y by a **hard-coded 960** (`y + 960`) instead of by the
    /// caller's own grid. Every bundled icon is on a 960 grid, so nothing in the crate's own
    /// vocabulary noticed; a host icon registered with `register_icon_on_grid(.., 24)` — the
    /// documented way to bring a 24-unit viewBox such as Lucide's — was pushed `960 - 24` grid units
    /// too far, i.e. 40 boxes below the rect it was asked to draw in.
    ///
    /// # Why the test is at the placement level
    ///
    /// [`draw_outline_in`](super::draw_outline_in) calls
    /// `IconPlacement::new(rect.x, rect.y, rect.width, data.grid)`, so the grid reaches the mapping —
    /// and the mapping is what is under test. Asserting through a rendered widget would only
    /// exercise the bundled 960 grid, where the constant and the grid coincide.
    #[test]
    fn a_non_960_grid_is_placed_inside_its_box() {
        use crate::render::path::{flatten_paths, IconPlacement};

        // A 24-unit grid drawn 24 px square at (10, 20): the box is x 10..34, y 20..44.
        let placement = IconPlacement::new(10, 20, 24.0, 24);
        let mut points = [Point::new(0, 0); 16];
        let mut contours = [(0usize, 0usize); 4];
        // A triangle with its apex on the grid's **top** row (design y = -24, which maps to the
        // box's top edge) and its base at design y = -15.
        let count = flatten_paths(&["M0-15h24L12-24Z"], placement, &mut points, &mut contours)
            .expect("a triangle flattens");
        assert_eq!(count, 1);
        let (start, end) = contours[0];
        for point in &points[start..end] {
            assert!(
                (10..=34).contains(&point.x) && (20..=44).contains(&point.y),
                "a 24-grid icon must land inside its box, but a vertex is at {point:?}"
            );
        }
        // The apex (design y = -24, the grid's top) must be the **smallest** device y, and it must
        // sit on the box's top edge — not 40 boxes below it, which is what the hard-coded 960 gave.
        let apex_y = points[start..end].iter().map(|point| point.y).min().expect("a vertex");
        let base_y = points[start..end].iter().map(|point| point.y).max().expect("a vertex");
        assert!(
            apex_y < base_y,
            "the apex must be above the base, or the icon is rotated 180 degrees \
             (apex y={apex_y} base y={base_y})"
        );
        assert_eq!(apex_y, 20, "design y = -grid is the grid's top, so it is the box's top edge");
        assert_eq!(base_y, 29, "design y = -15 scales to 9 px below the box's top");
    }

    // ── State, density and frames ───────────────────────────────────────────

    /// Paints `icon` into a transparent software surface and returns the pixels.
    fn render_icon_pixels(icon: &mut Icon, width: u32, height: u32) -> Vec<u8> {
        use crate::render::{PaintBackend, RenderContext, SoftwarePaintBackend};
        use crate::widget::draw::Draw;

        let mut backend = SoftwarePaintBackend::new(crate::core::Size::new(width, height), 1.0);
        backend.begin_frame(Color::TRANSPARENT);
        {
            let mut context = RenderContext::new(&mut backend);
            icon.draw(&mut context);
        }
        backend.end_frame();
        backend.frame_rgba().to_vec()
    }

    /// Both disabled paths produce the same grey for a known colour.
    ///
    /// The vector outline desaturated with a channel mean while the bitmap path used BT.601, so
    /// the same colour had two "disabled" greys depending on the icon's source. `disabled_luma` is
    /// now the one formula, and the vector path is pinned through a rendered pixel.
    #[test]
    fn both_disabled_paths_share_one_greyscale() {
        static BLOCK: IconData =
            IconData { name: "solid-block", grid: 24, paths: &["M2-2H22V-22H2Z"] };

        // BT.601: (200*299 + 100*587 + 50*114) / 1000 = 124.
        let expected = 124u8;
        assert_eq!(disabled_luma(200, 100, 50), expected, "the shared formula is BT.601 luma");

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon_source(IconSource::static_geometry(&BLOCK));
        icon.set_color(Color::rgb(200, 100, 50));
        icon.set_state(IconState::Disabled);
        let pixels = render_icon_pixels(&mut icon, 24, 24);
        let pixel = &pixels[(12 * 24 + 12) * 4..][..4];
        assert_eq!(
            &pixel[..3],
            &[expected, expected, expected],
            "the vector path uses the same grey the bitmap path does"
        );
    }

    /// A disabled icon is grey (all three channels equal) and its alpha is halved.
    ///
    /// Both spellings of "disabled" are checked: the explicit [`IconState::Disabled`] and the
    /// base widget's enabled flag. The two share one colour path, so they must produce the same
    /// pixels; the assertion is what keeps them from drifting apart.
    ///
    /// The grey itself is pinned separately by [`both_disabled_paths_share_one_greyscale`].
    #[test]
    fn disabled_state_greys_the_icon_and_halves_alpha() {
        static BLOCK: IconData =
            IconData { name: "solid-block", grid: 24, paths: &["M2-2H22V-22H2Z"] };

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon_source(IconSource::static_geometry(&BLOCK));
        icon.set_color(Color::rgb(200, 20, 20));

        let normal = render_icon_pixels(&mut icon, 24, 24);
        let normal_pixel = &normal[(12 * 24 + 12) * 4..][..4];
        assert_eq!(normal_pixel, &[200, 20, 20, 255], "the enabled icon is untouched");

        icon.set_state(IconState::Disabled);
        let disabled = render_icon_pixels(&mut icon, 24, 24);
        let disabled_pixel = &disabled[(12 * 24 + 12) * 4..][..4];
        assert_eq!(disabled_pixel[0], disabled_pixel[1], "disabled ink is desaturated");
        assert_eq!(disabled_pixel[1], disabled_pixel[2], "disabled ink is desaturated");
        assert!(
            disabled_pixel[3] < normal_pixel[3],
            "disabled ink must reduce the alpha (normal {} vs disabled {})",
            normal_pixel[3],
            disabled_pixel[3]
        );

        // The base flag is the same statement about availability, but enabling it also reapplies
        // the theme state, which may give the control a surface colour to compose against. The
        // shared invariant is therefore the muted appearance, not byte equality with the explicit
        // state: both paths must desaturate and reduce alpha.
        icon.set_state(IconState::Normal);
        icon.set_enabled(false);
        let by_flag = render_icon_pixels(&mut icon, 24, 24);
        let flag_pixel = &by_flag[(12 * 24 + 12) * 4..][..4];
        // The flag path composes the grey against the theme-provided surface, so the channels are
        // close to grey rather than exactly equal. What must hold is that the red ink is gone.
        let spread = flag_pixel[..3].iter().max().unwrap() - flag_pixel[..3].iter().min().unwrap();
        assert!(spread <= 8, "base-disabled ink is desaturated (spread {spread})");
        assert!(flag_pixel[0] < 160, "the original red channel must not survive");
        assert!(
            flag_pixel[3] < normal_pixel[3],
            "base-disabled ink must reduce the alpha (normal {} vs disabled {})",
            normal_pixel[3],
            flag_pixel[3]
        );
    }

    /// The state defaults to `Normal` and a selected icon is tinted away from its plain colour.
    #[test]
    fn state_defaults_to_normal_and_selection_tints_the_colour() {
        static BLOCK: IconData =
            IconData { name: "solid-block", grid: 24, paths: &["M2-2H22V-22H2Z"] };

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon_source(IconSource::static_geometry(&BLOCK));
        icon.set_color(Color::rgb(200, 20, 20));
        assert_eq!(icon.state(), IconState::Normal, "a new icon is in the normal state");

        let normal = render_icon_pixels(&mut icon, 24, 24);
        icon.set_state(IconState::Selected);
        assert_eq!(icon.state(), IconState::Selected);
        let selected = render_icon_pixels(&mut icon, 24, 24);
        assert_ne!(normal, selected, "the selected state must tint the resolved colour");

        icon.set_state(IconState::Normal);
        assert_eq!(render_icon_pixels(&mut icon, 24, 24), normal, "Normal stays byte-identical");
    }

    /// A density-2 registration is selected at scale factor 2 and not selected at scale 1.
    #[test]
    fn a_two_x_source_is_preferred_at_scale_factor_two() {
        use crate::widget::clear_registered_icons;
        use crate::widget::display_widgets::icon_data_set::{
            lookup_registered_scaled, register_icon_data_with_density,
        };
        use crate::widget::svg::render_to_svg;

        static BASE: [&str; 1] = ["M2-2H10V-10H2Z"];
        static RETINA: [&str; 1] = ["M14-14H22V-22H14Z"];
        let name = "icon_density_probe";

        clear_registered_icons();
        assert!(register_icon_data_with_density(name, &BASE, 24, 1));
        assert!(register_icon_data_with_density(name, &RETINA, 24, 2));
        assert_eq!(
            lookup_registered_scaled(name, 1.0).map(|data| data.paths[0]),
            Some(BASE[0]),
            "the ordinary density wins below 2x"
        );
        assert_eq!(
            lookup_registered_scaled(name, 2.0).map(|data| data.paths[0]),
            Some(RETINA[0]),
            "the 2x source wins at 2x"
        );

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon(name);
        assert_eq!(icon.scale_factor(), 1.0, "the default scale is the historical 1.0");
        let standard = render_to_svg(&mut icon);
        icon.set_scale_factor(2.0);
        assert_eq!(icon.scale_factor(), 2.0);
        let retina = render_to_svg(&mut icon);
        assert_ne!(standard, retina, "the widget must draw the density-2 source at 2x");

        clear_registered_icons();
    }

    /// Frames replace the outline, advance on `tick`, and loop.
    #[cfg(feature = "image")]
    #[test]
    fn frames_advance_when_ticked() {
        use crate::image::{Image, ImageData};

        let red = Image::from_raw(ImageData::Rgba8([255u8, 0, 0, 255].repeat(24 * 24)), 24, 24);
        let blue = Image::from_raw(ImageData::Rgba8([0u8, 0, 255, 255].repeat(24 * 24)), 24, 24);

        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_frames(vec![red, blue]);
        assert_eq!(icon.frames().len(), 2);
        assert!(Widget::is_animating(&icon), "two frames owe animation frames");

        let first = render_icon_pixels(&mut icon, 24, 24);
        let centre = (12 * 24 + 12) * 4;
        assert_eq!(&first[centre..centre + 4], &[255, 0, 0, 255], "the first frame is drawn");

        assert!(Widget::tick(&mut icon, ICON_FRAME_INTERVAL_MS));
        let second = render_icon_pixels(&mut icon, 24, 24);
        assert_eq!(&second[centre..centre + 4], &[0, 0, 255, 255], "the second frame is drawn");

        // A full interval more wraps the list back to the first frame.
        assert!(Widget::tick(&mut icon, ICON_FRAME_INTERVAL_MS));
        let third = render_icon_pixels(&mut icon, 24, 24);
        assert_eq!(&third[centre..centre + 4], &[255, 0, 0, 255], "the list loops");
    }

    /// A tinted frame is computed once per `(frame, state, generation)` key.
    #[cfg(feature = "image")]
    #[test]
    fn a_tinted_frame_is_cached_between_frames() {
        use crate::image::Image;

        let mut icon = Icon::new(crate::widget::census::CENSUS_RECT);
        let frame = Image::try_from_rgba(
            vec![255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255],
            2,
            2,
        )
        .expect("the fixture is valid");
        icon.set_frames(crate::compat::vec![frame]);
        icon.set_state(IconState::Disabled);

        let _ = render_icon_pixels(&mut icon, 24, 24);
        assert!(icon.frame_tint_key.is_some(), "the first draw computes the tint");
        let generation = icon.frames_generation;
        let ptr = icon.frame_tint.as_ptr();

        let _ = render_icon_pixels(&mut icon, 24, 24);
        assert_eq!(icon.frame_tint.as_ptr(), ptr, "a still, same-state frame reuses the buffer");
        assert_eq!(icon.frame_tint_key.unwrap().0, generation);

        // New frames invalidate the key.
        let other = Image::try_from_rgba(
            vec![0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255],
            2,
            2,
        )
        .expect("the fixture is valid");
        icon.set_frames(crate::compat::vec![other]);
        assert!(icon.frame_tint_key.is_none(), "a new movie invalidates the tint");
    }

    /// The transform defaults to identity and a rotation or mirror changes the drawn geometry.
    #[test]
    fn the_icon_transform_defaults_to_identity() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set_icon("check");
        assert_eq!(icon.icon_transform(), IconTransform::IDENTITY);
        let plain = crate::widget::svg::render_to_svg(&mut icon);

        icon.set_icon_rotation(90.0);
        assert!((icon.icon_rotation_degrees() - 90.0).abs() < 1e-4);
        let rotated = crate::widget::svg::render_to_svg(&mut icon);
        assert_ne!(plain, rotated, "a quarter turn must change the geometry");

        icon.set_icon_rotation(0.0);
        icon.set_icon_flip(true, false);
        assert!(icon.icon_transform().flip_horizontal);
        let mirrored = crate::widget::svg::render_to_svg(&mut icon);
        assert_ne!(plain, mirrored, "a mirror must change the geometry");

        icon.set_icon_flip(false, false);
        assert_eq!(crate::widget::svg::render_to_svg(&mut icon), plain, "identity restores it");
    }

    /// The transform is published through the property route.
    #[test]
    fn the_icon_transform_properties_round_trip() {
        let mut icon = Icon::new(Rect::new(0, 0, 24, 24));
        icon.set("icon_rotation", CapabilityValue::Float(45.0)).expect("writable");
        icon.set("icon_flip", CapabilityValue::String("both".into())).expect("writable");
        assert!((icon.icon_rotation_degrees() - 45.0).abs() < 1e-4);
        assert_eq!(icon.get("icon_flip"), Ok(CapabilityValue::String("both".to_string())));
        assert!(icon.set("icon_flip", CapabilityValue::String("sideways".into())).is_err());
    }
}
