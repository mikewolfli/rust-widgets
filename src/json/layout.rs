// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Layout manager parsing for JSON declarative layouts.
//!
//! Converts JSON `"layout"` objects into concrete [`Layout`] trait objects.

use serde_json::Value;

#[cfg(test)]
use crate::core::Rect;
use crate::core::{ObjectId, Orientation};
use crate::layout::absolute::Anchor;
use crate::layout::constraint::ConstraintType;
use crate::layout::{
    AspectRatioLayout, BorderLayout, BorderRegion, BoxLayout, CenterLayout, FormLayout, GridLayout,
    KeyboardAwareLayout, Layout, SplitterLayout, StackLayout,
};
use crate::style::EdgeOffsets;

// ── Layout kind enum ─────────────────────────────────────────

/// Kinds of layout managers understood by the declarative JSON engine.
#[derive(Debug, Clone, PartialEq)]
pub enum DeclarativeLayoutKind {
    /// Horizontal box layout.
    HBox {
        /// Gap in logical pixels between adjacent children.
        spacing: u32,
        /// Outer inset in logical pixels on all four sides.
        margin: u32,
    },
    /// Vertical box layout.
    VBox {
        /// Gap in logical pixels between adjacent children.
        spacing: u32,
        /// Outer inset in logical pixels on all four sides.
        margin: u32,
    },
    /// Grid layout.
    Grid {
        /// Number of columns; rows are created as needed.
        columns: u32,
        /// Gap in logical pixels between cells.
        spacing: u32,
        /// Outer inset in logical pixels on all four sides.
        margin: u32,
    },
    /// Stack layout (card stack): children overlap, one visible at a time.
    Stack {
        /// Spacing in logical pixels. The stored value is currently ignored: a
        /// stack is constructed with [`StackLayout::new`], which does not
        /// accept a spacing parameter.
        spacing: u32,
    },
    /// Splitter layout: children are separated by user-draggable handles.
    Splitter {
        /// Axis along which the panes are laid out.
        orientation: Orientation,
        /// Margin in logical pixels. The stored value is currently ignored:
        /// the splitter handle width is hard-coded to `0` at construction.
        margin: u32,
    },
    /// Form layout (label-field pairs).
    Form {
        /// Gap in logical pixels between rows.
        spacing: u32,
        /// Outer inset in logical pixels on all four sides.
        margin: u32,
    },
    /// Flow layout: children run along an axis and wrap when the line is full.
    Flow {
        /// Gap in logical pixels between adjacent children.
        spacing: i32,
        /// Padding in logical pixels around the content.
        padding: i32,
        /// Whether children run horizontally (the default) or vertically.
        orientation: Orientation,
    },
    /// Wrap layout: like flow, with an explicit cross-axis alignment.
    Wrap {
        /// Gap in logical pixels between adjacent children.
        spacing: i32,
        /// Padding in logical pixels around the content.
        padding: i32,
        /// Whether children run horizontally (the default) or vertically.
        orientation: Orientation,
    },
    /// Uniform grid: every cell is the same size, unlike [`Self::Grid`].
    UniformGrid {
        /// Number of rows.
        rows: u32,
        /// Number of columns.
        columns: u32,
        /// Gap in logical pixels between cells.
        spacing: u32,
        /// Outer inset in logical pixels on all four sides.
        margin: u32,
    },
    /// Flex layout: main/cross-axis distribution and alignment.
    Flex {
        /// Gap in logical pixels between adjacent children.
        gap: u32,
    },
    /// Border layout: fixed edge tracks around an elastic center.
    Border {
        /// Gap in logical pixels between tracks inside one region.
        spacing: u32,
        /// Outer inset in logical pixels on all four sides.
        margin: u32,
    },
    /// Center layout: one child, centred, optionally at a fraction of the parent.
    Center {
        /// Fraction of the parent's width the child uses (`0.0..=1.0`).
        width_factor: f32,
        /// Fraction of the parent's height the child uses (`0.0..=1.0`).
        height_factor: f32,
    },
    /// Aspect-ratio layout: one child whose width/height ratio is fixed.
    AspectRatio {
        /// `width / height`. Must be finite and positive; the parser rejects the rest.
        ratio: f32,
        /// Whether the child is also bounded by the parent on both axes.
        respect_parent: bool,
    },
    /// Dock-surface layout: children are docked to the edge named by `edge`.
    ///
    /// This is the declarative form of the dock family's **multi-dock** host. `DockArea` is a
    /// layout owner rather than a `Widget` (see `capability/constructors.rs`), so there is no
    /// dock *control* a document could put children into; the surface is reachable exactly as
    /// the border and splitter arrangements are — through the `"layout"` pseudo-node. All
    /// children share one edge, which is the granularity `Layout::add_widget` carries.
    DockArea {
        /// The edge [`crate::layout::Layout::add_widget`] docks to.
        edge: crate::widget::container_widgets::dockwidget::DockWidgetArea,
    },
    /// Keyboard-aware wrapper: a vertical box whose children slide up while the
    /// on-screen keyboard is visible.
    ///
    /// The inner layout is a vertical box built from `spacing`/`margin`, because a
    /// keyboard-aware container is what a form is; a document that wants another inner
    /// layout can nest it as the box's child.
    KeyboardAware {
        /// Gap in logical pixels between the inner box's children.
        spacing: u32,
        /// Outer inset in logical pixels on all four sides.
        margin: u32,
        /// Slide duration in milliseconds. `0` applies the offset immediately, which is
        /// what a host with no frame loop wants.
        animation_duration: u64,
    },
    /// Absolute positioning: each child carries its own `x`/`y`/`width`/`height`/`anchor`.
    ///
    /// The per-child data lives on the child's placement object, so the kind itself carries
    /// nothing. See [`ChildLayoutAttrs`] for the keys.
    Absolute,
    /// Constraint layout: each child carries a `constraints` list naming its relationships.
    ///
    /// As with [`Self::Absolute`], the per-child data lives on the child. A constraint's
    /// `target` names another node's document `id`.
    Constraint,
}

impl DeclarativeLayoutKind {
    /// The JSON type tokens that select this kind.
    ///
    /// Exposed so a diagnostic (and the tests) can enumerate what is supported
    /// without duplicating the list, which is how the previous error message drifted
    /// out of step with the parser.
    pub const SUPPORTED_TYPES: &'static [&'static str] = &[
        "hbox",
        "horizontal",
        "vbox",
        "vertical",
        "grid",
        "uniform_grid",
        "stack",
        "splitter",
        "form",
        "flow",
        "wrap",
        "flex",
        "border",
        "center",
        "aspect_ratio",
        "dock_area",
        "keyboard_aware",
        "absolute",
        "constraint",
    ];
}

// ── Thread-local layout storage ──────────────────────────────
//
// The registry and the geometry application now live in `crate::layout::declarative`,
// so the C ABI can reach them without depending on `serde_json`. These are forwards,
// not copies: two implementations of "store a layout and move the children" would
// eventually disagree about the spacer sentinel or the thread affinity, and the JSON
// loader and the ABI would then lay out the same tree differently.

pub use crate::layout::declarative::{
    add_spacer_to_layout, add_widget_to_layout, apply_constraints_to_layout, apply_layout,
    forget_layout, place_widget_in_absolute_layout, place_widget_in_layout,
    place_widget_in_region_layout, preview_layout, store_layout, ChildPlacement,
    LayoutConstraintSpec,
};

// ── Parsing ─────────────────────────────────────────────────

/// Parse a `DeclarativeLayoutKind` from a serde_json `Value` object.
///
/// The expected format:
/// ```json
/// { "type": "hbox", "spacing": 4, "margin": 2 }
/// ```
pub fn parse_layout_kind(value: &Value) -> Result<DeclarativeLayoutKind, String> {
    let obj = value.as_object().ok_or_else(|| "layout must be a JSON object".to_string())?;

    let type_str = obj
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "layout must have a 'type' field (string)".to_string())?;

    // Both numeric fields are forgiving: a missing value, a non-numeric value,
    // or a negative value all fall back to 0. Out-of-range values are clamped to `u32`'s
    // bounds rather than truncated: a bare `as u32` turned `4294967296` into `0`, so a
    // document asking for an enormous spacing silently laid out with none. Clamping keeps
    // the magnitude the document stated (the layout can only use so many pixels anyway)
    // instead of wrapping it to the opposite extreme.
    let spacing = json_u32(obj.get("spacing"), 0);
    let margin = json_u32(obj.get("margin"), 0);

    match type_str {
        "hbox" | "HBox" | "horizontal" => Ok(DeclarativeLayoutKind::HBox { spacing, margin }),
        "vbox" | "VBox" | "vertical" => Ok(DeclarativeLayoutKind::VBox { spacing, margin }),
        "grid" | "Grid" => {
            let columns = json_u32(obj.get("columns"), 2);
            Ok(DeclarativeLayoutKind::Grid { columns, spacing, margin })
        }
        "uniform_grid" | "uniformGrid" | "uniform-grid" => {
            let rows = json_u32(obj.get("rows"), 0);
            let columns = json_u32(obj.get("columns"), 2);
            Ok(DeclarativeLayoutKind::UniformGrid { rows, columns, spacing, margin })
        }
        "stack" | "Stack" => Ok(DeclarativeLayoutKind::Stack { spacing }),
        "splitter" | "Splitter" => {
            // The same axis reader the `flow`/`wrap` arms use, so every token the schema accepts
            // ([`AXIS_TOKENS`]) parses to the orientation it names. This arm used to carry its own
            // narrower match (`"vertical" | "v" | "V"`), which read the schema's `"column"` as
            // Horizontal — a document that validated cleanly and laid out along the other axis.
            Ok(DeclarativeLayoutKind::Splitter {
                orientation: parse_axis(obj.get("orientation")),
                margin,
            })
        }
        "form" | "Form" => Ok(DeclarativeLayoutKind::Form { spacing, margin }),
        "flow" | "Flow" => {
            // `flow` and `wrap` take signed gaps: the layout accepts a negative
            // spacing (children overlap), so reading these as `u64` would reject a
            // value the layout can honour. Out-of-range values clamp to `i32`'s bounds
            // instead of wrapping, so `2147483648` becomes `i32::MAX` rather than a
            // sudden negative gap.
            let spacing = json_i32(obj.get("spacing"), 0);
            let padding = json_i32(obj.get("padding"), 0);
            Ok(DeclarativeLayoutKind::Flow {
                spacing,
                padding,
                orientation: parse_axis(obj.get("orientation")),
            })
        }
        "wrap" | "Wrap" => {
            let spacing = json_i32(obj.get("spacing"), 8);
            let padding = json_i32(obj.get("padding"), 8);
            Ok(DeclarativeLayoutKind::Wrap {
                spacing,
                padding,
                orientation: parse_axis(obj.get("orientation")),
            })
        }
        "flex" | "Flex" => {
            let gap = json_u32(obj.get("gap"), 0);
            Ok(DeclarativeLayoutKind::Flex { gap })
        }
        "border" | "Border" => Ok(DeclarativeLayoutKind::Border { spacing, margin }),
        "center" | "Center" => Ok(DeclarativeLayoutKind::Center {
            width_factor: json_f32(obj.get("width_factor"), 1.0),
            height_factor: json_f32(obj.get("height_factor"), 1.0),
        }),
        "aspect_ratio" | "aspectRatio" | "aspect-ratio" => {
            let ratio = json_f32(obj.get("ratio"), 1.0);
            // `AspectRatioLayout::new` panics on a non-positive or non-finite ratio, so a
            // document must not be able to reach it: report the bad value instead of
            // aborting the loader.
            if !(ratio.is_finite() && ratio > 0.0) {
                return Err(format!(
                    "layout 'aspect_ratio' needs a finite, positive 'ratio'; got {ratio}, so the ratio must be finite and greater than zero"
                ));
            }
            Ok(DeclarativeLayoutKind::AspectRatio {
                ratio,
                respect_parent: obj.get("respect_parent").and_then(Value::as_bool).unwrap_or(true),
            })
        }
        "dock_area" | "dockArea" | "dock-area" => {
            Ok(DeclarativeLayoutKind::DockArea { edge: parse_dock_edge(obj.get("edge")) })
        }
        "keyboard_aware" | "keyboardAware" | "keyboard-aware" => {
            Ok(DeclarativeLayoutKind::KeyboardAware {
                spacing,
                margin,
                animation_duration: obj
                    .get("animation_duration")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
            })
        }
        "absolute" | "Absolute" => Ok(DeclarativeLayoutKind::Absolute),
        "constraint" | "Constraint" => Ok(DeclarativeLayoutKind::Constraint),
        _ => Err(format!(
            "unknown layout type '{type_str}'; the type must be one of the supported types: {}",
            DeclarativeLayoutKind::SUPPORTED_TYPES.join(", ")
        )),
    }
}

/// Reads a JSON number as a `u32`, falling back to `default` when absent or non-numeric.
///
/// A JSON number is wider than `u32` (it can be any `u64`, and a float), so a direct
/// `as u32` is a truncation, not a conversion: `4294967296` wrapped to `0`. `try_from`
/// clamps the out-of-range cases to `u32::MAX`/`0` so the value the document stated is
/// preserved as closely as the field can hold.
fn json_u32(value: Option<&Value>, default: u32) -> u32 {
    value.and_then(Value::as_u64).map_or(default, |raw| u32::try_from(raw).unwrap_or(u32::MAX))
}

/// Reads a JSON number as an `i32`, falling back to `default` when absent or non-numeric.
///
/// Same reasoning as [`json_u32`] for the signed field: `as i32` wrapped `2147483648` to
/// `-2147483648`, so a large positive gap became a large negative one. Clamping keeps the
/// sign and the magnitude.
fn json_i32(value: Option<&Value>, default: i32) -> i32 {
    value.and_then(Value::as_i64).map_or(default, |raw| {
        // `try_from` on `i64` only fails when the value is outside `i32`; clamp toward the
        // bound it exceeded, preserving the direction of the overflow.
        let clamp = if raw > 0 { i32::MAX } else { i32::MIN };
        i32::try_from(raw).unwrap_or(clamp)
    })
}

/// Reads a JSON number as an `f32`, falling back to `default` when absent or non-numeric.
///
/// `as f32` is a narrowing conversion, so an out-of-range `f64` becomes infinity. That is
/// acceptable here because every caller validates the result (an infinite aspect ratio is
/// rejected), and because the alternative — silently clamping to `f32::MAX` — would turn a
/// document's mistake into a plausible-looking ratio.
fn json_f32(value: Option<&Value>, default: f32) -> f32 {
    value.and_then(Value::as_f64).map(|raw| raw as f32).unwrap_or(default)
}

/// Every `orientation` token this crate understands, and the axis it names.
///
/// This is the **single** list. [`orientation_of`] reads it to parse, and the schema validator
/// ([`crate::json::layout_schema::is_axis_token`]) reads it to accept, so a token cannot be
/// accepted by one and understood differently — or not at all — by the other. Before this list
/// existed the splitter arm inlined `"vertical" | "v" | "V"`, so `"column"` passed the schema's
/// `Axis` check and came back Horizontal.
pub(crate) const AXIS_TOKENS: &[(&str, Orientation)] = &[
    ("horizontal", Orientation::Horizontal),
    ("h", Orientation::Horizontal),
    ("H", Orientation::Horizontal),
    ("vertical", Orientation::Vertical),
    ("v", Orientation::Vertical),
    ("V", Orientation::Vertical),
    ("column", Orientation::Vertical),
];

/// The axis an `orientation` token names, or `None` when it names none.
fn orientation_of(token: &str) -> Option<Orientation> {
    AXIS_TOKENS.iter().find(|(name, _)| *name == token).map(|(_, axis)| *axis)
}

/// Parse an `orientation` axis from a JSON field.
///
/// Horizontal is the default, and deliberately so: an omitted field, an unrecognised token and an
/// explicit `"horizontal"` all produce the same layout, which is what every axis-taking kind
/// (`splitter`, `flow`, `wrap`) documents. A caller that must distinguish "absent" from
/// "horizontal" has to look at the field itself — the parser does not invent a third answer.
fn parse_axis(value: Option<&Value>) -> Orientation {
    value.and_then(Value::as_str).and_then(orientation_of).unwrap_or(Orientation::Horizontal)
}

/// The dock edge a document token names, or the leading edge for anything else.
///
/// An unknown token falls back to the left edge rather than failing the document: the edge is a
/// placement preference, and a misspelling should not make a whole layout unloadable. The
/// fallback is the same one the arm uses when the key is absent, so there is one answer.
fn parse_dock_edge(
    value: Option<&Value>,
) -> crate::widget::container_widgets::dockwidget::DockWidgetArea {
    use crate::widget::container_widgets::dockwidget::DockWidgetArea;
    let token = value.and_then(Value::as_str).unwrap_or("");
    if token.eq_ignore_ascii_case("right") {
        DockWidgetArea::RightDockWidgetArea
    } else if token.eq_ignore_ascii_case("top") {
        DockWidgetArea::TopDockWidgetArea
    } else if token.eq_ignore_ascii_case("bottom") {
        DockWidgetArea::BottomDockWidgetArea
    } else {
        DockWidgetArea::LeftDockWidgetArea
    }
}

/// Build a concrete `Layout` trait object from a `DeclarativeLayoutKind`.
///
/// Not every field of the kind survives the conversion: [`StackLayout`] and
/// [`SplitterLayout`] have no spacing/margin constructor arguments here, so
/// those fields are dropped (see the variant documentation), and a
/// [`DeclarativeLayoutKind::Grid`] is always built with a single row — the row
/// count grows as children are added.
pub fn create_layout_from_kind(kind: &DeclarativeLayoutKind) -> Box<dyn Layout> {
    match *kind {
        DeclarativeLayoutKind::HBox { spacing, margin } => {
            Box::new(BoxLayout::new(Orientation::Horizontal, spacing, margin))
        }
        DeclarativeLayoutKind::VBox { spacing, margin } => {
            Box::new(BoxLayout::new(Orientation::Vertical, spacing, margin))
        }
        DeclarativeLayoutKind::Grid { columns, spacing, margin } => {
            Box::new(GridLayout::new(1, columns, spacing, margin))
        }
        DeclarativeLayoutKind::UniformGrid { rows, columns, spacing, margin } => {
            // Unlike `Grid`, a uniform grid fixes both dimensions: every cell is the
            // same size, which is the whole point of the kind.
            Box::new(crate::layout::UniformGridLayout::new(rows, columns, spacing, margin))
        }
        DeclarativeLayoutKind::Stack { .. } => Box::new(StackLayout::new()),
        DeclarativeLayoutKind::Splitter { orientation, .. } => {
            Box::new(SplitterLayout::new(orientation, 0))
        }
        DeclarativeLayoutKind::Form { spacing, margin } => {
            Box::new(FormLayout::new(spacing, margin))
        }
        DeclarativeLayoutKind::Flow { spacing, padding, orientation } => {
            // `flow` and `wrap` share one line-breaking implementation (`wrap::break_lines` /
            // `wrap::place_lines`), so there is no second algorithm here to drift (LAY-N08).
            //
            // The *type* stays `FlowLayout` because the declarative runtime calls
            // `Layout::update`, which has no hint channel: `WrapLayout` would have no size to
            // read (its `arrange` path needs `ChildInfo`, and `apply_layout` has only ids), and
            // every child would be placed at 0x0. `FlowLayout` keeps the `100x100` default for
            // children added by id, which is the size source the declarative path relies on
            // until `apply_layout` can hand the layouts their children's hints.
            let config = crate::layout::FlowLayoutConfig {
                direction: match orientation {
                    Orientation::Horizontal => crate::layout::FlowDirection::Horizontal,
                    Orientation::Vertical => crate::layout::FlowDirection::Vertical,
                },
                spacing,
                padding,
                // A flow layout that does not wrap would overflow a narrow parent
                // instead of reflowing, which is the whole reason to choose `flow`
                // over `wrap` in the first place. `wrap: false` behaviour is
                // reachable through the flex layout's no-wrap mode.
                wrap: true,
                ..Default::default()
            };
            Box::new(crate::layout::FlowLayout::with_config(config))
        }
        DeclarativeLayoutKind::Wrap { spacing, padding, orientation } => {
            let direction = match orientation {
                Orientation::Horizontal => crate::layout::WrapDirection::Horizontal,
                Orientation::Vertical => crate::layout::WrapDirection::Vertical,
            };
            Box::new(crate::layout::WrapLayout::new(
                direction,
                crate::layout::WrapAlignment::Start,
                spacing,
                padding,
            ))
        }
        DeclarativeLayoutKind::Flex { gap } => {
            // `with_params` is the constructor that takes a gap; the default
            // `new()` has no gap parameter. The alignment arguments are the enum
            // defaults restated, so a JSON `flex` with only a `gap` behaves like the
            // programmatic default.
            Box::new(crate::layout::FlexLayout::with_params(
                crate::layout::FlexDirection::Row,
                crate::layout::FlexWrap::NoWrap,
                crate::layout::JustifyContent::FlexStart,
                crate::layout::AlignItems::Stretch,
                gap as i32,
                0,
            ))
        }
        DeclarativeLayoutKind::Border { spacing, margin } => {
            Box::new(BorderLayout::new(spacing, margin))
        }
        DeclarativeLayoutKind::Center { width_factor, height_factor } => {
            Box::new(CenterLayout::with_factors(width_factor, height_factor))
        }
        DeclarativeLayoutKind::AspectRatio { ratio, respect_parent } => {
            Box::new(AspectRatioLayout::new(ratio, respect_parent))
        }
        DeclarativeLayoutKind::DockArea { edge } => {
            // `from_rect` rather than `new(DockArea::new(..))`: the rectangle is the one the
            // first `update` writes, and a zero rect states that this constructor knows no area.
            let mut surface = crate::widget::container_widgets::DockAreaLayout::from_rect(
                crate::core::Rect::new(0, 0, 0, 0),
            );
            surface.set_default_edge(edge);
            Box::new(surface)
        }
        DeclarativeLayoutKind::KeyboardAware { spacing, margin, animation_duration } => {
            Box::new(KeyboardAwareLayout::new(
                Box::new(BoxLayout::new(Orientation::Vertical, spacing, margin)),
                animation_duration,
            ))
        }
        DeclarativeLayoutKind::Absolute => Box::new(crate::layout::absolute::AbsoluteLayout::new()),
        DeclarativeLayoutKind::Constraint => {
            Box::new(crate::layout::constraint::ConstraintLayout::new())
        }
    }
}

/// Attributes for a child widget within a layout.
///
/// Every field is optional in the JSON sense; see
/// [`ChildLayoutAttrs::from_value`] for the defaults applied when a key is
/// absent.
#[derive(Debug, Clone, PartialEq)]
pub struct ChildLayoutAttrs {
    /// Stretch factor (0 = default).
    ///
    /// The JSON parser defaults this to `1`, not `0`, when the key is absent.
    pub stretch: u32,
    /// For grid layouts: column position.
    pub col: Option<u32>,
    /// For grid layouts: row position.
    pub row: Option<u32>,
    /// For grid layouts: column span.
    pub col_span: Option<u32>,
    /// For grid layouts: row span.
    pub row_span: Option<u32>,
    /// For border layouts: the region the child belongs to.
    pub region: Option<BorderRegion>,
    /// For border layouts: the fixed major-axis extent of an edge track.
    pub extent: Option<u32>,
    /// The child's minimum width, fed to the solve as `Hints.width.min` (RW-109).
    pub min_width: Option<u32>,
    /// The child's minimum height, fed to the solve as `Hints.height.min` (RW-109).
    pub min_height: Option<u32>,
    /// The child's preferred width, fed to the solve as `Hints.width.pref` (RW-109).
    pub pref_width: Option<u32>,
    /// The child's preferred height, fed to the solve as `Hints.height.pref` (RW-109).
    pub pref_height: Option<u32>,
    /// The child's maximum width, fed to the solve as `Hints.width.max` (RW-109).
    pub max_width: Option<u32>,
    /// The child's maximum height, fed to the solve as `Hints.height.max` (RW-109).
    pub max_height: Option<u32>,
    /// The child's own margins, consumed by the `flex` layout (RW-109).
    pub margin: Option<EdgeOffsets>,
    /// The child's overflow policy. Parsed so a document can state it and be diagnosed; this
    /// build has no per-node overflow carrier, so it is reported as a dropped field.
    pub overflow: Option<ChildOverflow>,
    /// For absolute layouts: the child's horizontal offset.
    pub x: Option<i32>,
    /// For absolute layouts: the child's vertical offset.
    pub y: Option<i32>,
    /// For absolute layouts: an explicit width, overriding the child's size hint.
    pub width: Option<u32>,
    /// For absolute layouts: an explicit height, overriding the child's size hint.
    pub height: Option<u32>,
    /// For absolute layouts: which part of the child `(x, y)` places.
    pub anchor: Option<Anchor>,
    /// For constraint layouts: the relationships this child declares.
    pub constraints: crate::compat::Vec<ConstraintSpec>,
}

/// One constraint declared on a child of a `"constraint"` layout.
///
/// `target` is the document `id` of the node the relationship refers to. It stays a name here
/// because the parser has no view of mounted controls; the loader resolves it through its name
/// map before the layout receives it.
#[derive(Debug, Clone, PartialEq)]
pub struct ConstraintSpec {
    /// The document `id` of the target node.
    pub target: crate::compat::String,
    /// The spatial relationship.
    pub kind: ConstraintType,
    /// Pixel offset applied after resolution.
    pub offset: i32,
    /// Scale multiplier; for `aspect_ratio` it is the ratio.
    pub multiplier: f32,
    /// Resolution strength; higher wins on a shared edge.
    pub priority: i32,
}

/// A child's declared overflow policy (RW-109).
///
/// Declared and parsed even though nothing consumes it: a document that names a policy this
/// build cannot apply must be diagnosed rather than ignored, and the reader needs a type to
/// report "you asked for clip".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildOverflow {
    /// Paint outside the child's box is clipped.
    Clip,
    /// Paint outside the child's box is visible.
    Visible,
    /// The child's content scrolls.
    Scroll,
}

impl ChildOverflow {
    /// The stable token this policy travels as.
    pub const fn token(self) -> &'static str {
        match self {
            Self::Clip => "clip",
            Self::Visible => "visible",
            Self::Scroll => "scroll",
        }
    }

    /// The inverse of [`Self::token`].
    pub const fn from_token(token: &str) -> Option<Self> {
        match token.as_bytes() {
            b"clip" => Some(Self::Clip),
            b"visible" => Some(Self::Visible),
            b"scroll" => Some(Self::Scroll),
            _ => None,
        }
    }
}

impl ChildLayoutAttrs {
    /// Parse layout child attributes from a JSON object.
    ///
    /// A non-object value, or an object without `stretch`, yields a stretch of
    /// `1`. `col`, `row`, `col_span`, and `row_span` stay `None` unless present
    /// as non-negative integers, so a caller must distinguish "unset" from
    /// "explicitly 0". `region` stays `None` unless it names a known
    /// [`BorderRegion`], and `extent` is a clamped non-negative integer.
    pub fn from_value(value: &serde_json::Value) -> Self {
        let obj = value.as_object();
        // Every integer field clamps through `u32::try_from(..).unwrap_or(u32::MAX)` rather than
        // `as u32`: `as` reinterprets an out-of-range value (a JSON `4294967296` became `0`, i.e.
        // a *different valid coordinate*), while the clamp is the same convention `extent` below
        // already used and `json_u32` documents for this module.
        Self {
            stretch: obj
                .and_then(|o| o.get("stretch"))
                .and_then(|v| v.as_u64())
                .unwrap_or(1)
                .min(u32::MAX as u64) as u32,
            col: obj
                .and_then(|o| o.get("col"))
                .and_then(|v| v.as_u64())
                .map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            row: obj
                .and_then(|o| o.get("row"))
                .and_then(|v| v.as_u64())
                .map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            col_span: obj
                .and_then(|o| o.get("col_span"))
                .and_then(|v| v.as_u64())
                .map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            row_span: obj
                .and_then(|o| o.get("row_span"))
                .and_then(|v| v.as_u64())
                .map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            region: obj
                .and_then(|o| o.get("region"))
                .and_then(|v| v.as_str())
                .and_then(BorderRegion::from_token),
            extent: obj
                .and_then(|o| o.get("extent"))
                .and_then(|v| v.as_u64())
                .map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
            min_width: json_optional_u32(obj, "min_width"),
            min_height: json_optional_u32(obj, "min_height"),
            pref_width: json_optional_u32(obj, "pref_width"),
            pref_height: json_optional_u32(obj, "pref_height"),
            max_width: json_optional_u32(obj, "max_width"),
            max_height: json_optional_u32(obj, "max_height"),
            margin: obj.and_then(|o| o.get("margin")).and_then(insets_from_value),
            overflow: obj
                .and_then(|o| o.get("overflow"))
                .and_then(|v| v.as_str())
                .and_then(ChildOverflow::from_token),
            x: obj.and_then(|o| o.get("x")).and_then(Value::as_i64).map(clamp_i64_to_i32),
            y: obj.and_then(|o| o.get("y")).and_then(Value::as_i64).map(clamp_i64_to_i32),
            width: json_optional_u32(obj, "width"),
            height: json_optional_u32(obj, "height"),
            anchor: obj
                .and_then(|o| o.get("anchor"))
                .and_then(|v| v.as_str())
                .and_then(Anchor::from_token),
            constraints: obj
                .and_then(|o| o.get("constraints"))
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(parse_constraint_spec).collect())
                .unwrap_or_default(),
        }
    }
}

/// Clamps a JSON integer into `i32`, preserving the direction of an overflow.
fn clamp_i64_to_i32(raw: i64) -> i32 {
    let clamp = if raw > 0 { i32::MAX } else { i32::MIN };
    i32::try_from(raw).unwrap_or(clamp)
}

/// Parses one entry of a child's `constraints` array.
///
/// A missing `target` or `kind`, or a `kind` this build does not name, drops the entry rather
/// than inventing a relationship: the schema validator reports the malformed entry separately.
fn parse_constraint_spec(value: &Value) -> Option<ConstraintSpec> {
    let obj = value.as_object()?;
    let target = obj.get("target")?.as_str()?;
    let token = obj.get("kind")?.as_str()?;
    let multiplier = json_f32(obj.get("multiplier"), 1.0);
    Some(ConstraintSpec {
        target: crate::compat::String::from(target),
        kind: ConstraintType::from_token(token, multiplier)?,
        offset: json_i32(obj.get("offset"), 0),
        multiplier,
        priority: json_i32(obj.get("priority"), 0),
    })
}

/// Places `child_id` in the cell or region its declared attributes name.
///
/// This is the one implementation of "a child's `col`/`row`/`region` means a placement": the
/// interpreted JSON loader and the incremental view session both call it, so a document cannot be
/// previewed with one placement rule and generated with another (principle #101).
///
/// A layout that does not understand the declared placement is reported and the child is left to
/// the parent's own rule, which is what the loader has always done.
pub(crate) fn apply_child_layout_placement(
    child_id: ObjectId,
    attrs: &ChildLayoutAttrs,
    child_type: &str,
    parent_id: ObjectId,
    resolve_target: &dyn Fn(&str) -> Option<ObjectId>,
) {
    // Absolute layouts take one position per child. A document may omit `x`/`y` and rely on the
    // anchor, so any of the five keys is enough to route here.
    let has_absolute = attrs.x.is_some()
        || attrs.y.is_some()
        || attrs.width.is_some()
        || attrs.height.is_some()
        || attrs.anchor.is_some();
    if has_absolute {
        if place_widget_in_absolute_layout(
            child_id,
            attrs.x.unwrap_or(0),
            attrs.y.unwrap_or(0),
            attrs.width,
            attrs.height,
            attrs.anchor,
            parent_id,
        ) {
            return;
        }
        log::warn!(
            "JSON layout: '{child_type}' declares x/y/width/height/anchor but its parent has no \
             absolute layout; the child was placed by the parent's own rule instead"
        );
        return;
    }

    // Constraint layouts take a list per child, with each target resolved from the document id
    // the child named to the control that id mounts.
    if !attrs.constraints.is_empty() {
        let mut resolved = crate::compat::Vec::with_capacity(attrs.constraints.len());
        for spec in &attrs.constraints {
            match resolve_target(spec.target.as_str()) {
                Some(target) => resolved.push(LayoutConstraintSpec {
                    target,
                    kind: spec.kind,
                    offset: spec.offset,
                    multiplier: spec.multiplier,
                    priority: spec.priority,
                }),
                None => log::warn!(
                    "JSON layout: '{child_type}' constrains to '{}' but no mounted node has that \
                     id; the constraint was dropped",
                    spec.target
                ),
            }
        }
        if apply_constraints_to_layout(child_id, &resolved, parent_id) {
            return;
        }
        log::warn!(
            "JSON layout: '{child_type}' declares constraints but its parent has no constraint \
             layout; the child was placed by the parent's own rule instead"
        );
        return;
    }

    if let Some(region) = attrs.region {
        if !place_widget_in_region_layout(child_id, region, attrs.extent.unwrap_or(0), parent_id) {
            log::warn!(
                "JSON layout: '{child_type}' declares region '{}' but its parent has no \
                 border layout; the child was placed by the parent's own rule instead",
                region.token()
            );
        }
        return;
    }
    if attrs.col.is_none() && attrs.row.is_none() {
        return;
    }
    let placement = ChildPlacement {
        col: attrs.col.unwrap_or(0),
        row: attrs.row.unwrap_or(0),
        col_span: attrs.col_span.unwrap_or(1),
        row_span: attrs.row_span.unwrap_or(1),
    };
    if !place_widget_in_layout(child_id, placement, parent_id) {
        log::warn!(
            "JSON layout: '{child_type}' declares col/row placement but its parent has no \
             cell-based layout (only 'grid' and 'uniform_grid' have cells); the child was \
             placed by the parent's own rule instead"
        );
    }
}

/// One optional non-negative integer child attribute, clamped like the other counts.
fn json_optional_u32(obj: Option<&serde_json::Map<String, Value>>, key: &str) -> Option<u32> {
    obj.and_then(|o| o.get(key))
        .and_then(|v| v.as_u64())
        .map(|v| u32::try_from(v).unwrap_or(u32::MAX))
}

/// A four-value inset: one uniform integer, `[vertical, horizontal]`, or
/// `[top, right, bottom, left]`.
///
/// Any other length is `None` rather than silently reinterpreted: a three-value list is a typo,
/// and reading it as "top, right, bottom with zero left" would hide it.
pub fn insets_from_value(value: &Value) -> Option<EdgeOffsets> {
    let none = |v: u32| EdgeOffsets { top: v, right: v, bottom: v, left: v };
    if let Some(uniform) = value.as_u64() {
        return Some(none(u32::try_from(uniform).unwrap_or(u32::MAX)));
    }
    let parts: Option<crate::compat::Vec<u32>> = value.as_array().map(|items| {
        items
            .iter()
            .map(|item| {
                item.as_u64().map(|raw| u32::try_from(raw).unwrap_or(u32::MAX)).unwrap_or(0)
            })
            .collect()
    });
    match parts.as_deref() {
        Some([uniform]) => Some(none(*uniform)),
        Some([vertical, horizontal]) => Some(EdgeOffsets {
            top: *vertical,
            right: *horizontal,
            bottom: *vertical,
            left: *horizontal,
        }),
        Some([top, right, bottom, left]) => {
            Some(EdgeOffsets { top: *top, right: *right, bottom: *bottom, left: *left })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hbox_layout() {
        let json: Value =
            serde_json::from_str(r#"{"type": "hbox", "spacing": 4, "margin": 2}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::HBox { spacing: 4, margin: 2 });
    }

    #[test]
    fn parse_vbox_layout() {
        let json: Value = serde_json::from_str(r#"{"type": "vbox", "spacing": 2}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::VBox { spacing: 2, margin: 0 });
    }

    #[test]
    fn parse_grid_layout() {
        let json: Value =
            serde_json::from_str(r#"{"type": "grid", "columns": 3, "spacing": 2}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Grid { columns: 3, spacing: 2, margin: 0 });
    }

    #[test]
    fn parse_unknown_layout_returns_error() {
        let json: Value = serde_json::from_str(r#"{"type": "bogus"}"#).unwrap();
        assert!(parse_layout_kind(&json).is_err());
    }

    /// N-J-01: an out-of-range `spacing` clamps instead of wrapping to zero.
    ///
    /// `as u32` on the JSON `u64` turned `4294967296` (`2^32`) into `0`, so a document asking
    /// for a huge gap silently laid the children out with none. The clamped answer keeps the
    /// magnitude at `u32::MAX`.
    #[test]
    fn an_out_of_range_spacing_clamps_rather_than_wrapping() {
        let json: Value =
            serde_json::from_str(r#"{"type": "hbox", "spacing": 4294967296}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::HBox { spacing: u32::MAX, margin: 0 });
    }

    /// N-J-02: an out-of-range signed `padding` clamps instead of flipping sign.
    ///
    /// `as i32` on `2147483648` (`2^31`) produced `-2147483648`, so a large positive gap
    /// arrived as a large negative one.
    #[test]
    fn an_out_of_range_flow_padding_clamps_rather_than_flipping_sign() {
        let json: Value =
            serde_json::from_str(r#"{"type": "flow", "padding": 2147483648}"#).unwrap();
        match parse_layout_kind(&json).unwrap() {
            DeclarativeLayoutKind::Flow { padding, .. } => assert_eq!(padding, i32::MAX),
            other => panic!("expected a Flow layout, got {other:?}"),
        }
    }

    #[test]
    fn create_hbox_from_kind() {
        let kind = DeclarativeLayoutKind::HBox { spacing: 4, margin: 2 };
        let _layout = create_layout_from_kind(&kind);
        // Verify it creates without error
    }

    #[test]
    fn child_layout_attrs_parses_stretch() {
        let json: Value = serde_json::from_str(r#"{"stretch": 3}"#).unwrap();
        let attrs = ChildLayoutAttrs::from_value(&json);
        assert_eq!(attrs.stretch, 3);
    }

    #[test]
    fn child_layout_attrs_defaults() {
        let json: Value = serde_json::from_str(r#"{}"#).unwrap();
        let attrs = ChildLayoutAttrs::from_value(&json);
        assert_eq!(attrs.stretch, 1);
        assert!(attrs.col.is_none());
    }

    #[test]
    fn parse_layout_not_an_object_error() {
        let json: Value = serde_json::from_str(r#""not an object""#).unwrap();
        let result = parse_layout_kind(&json);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("must be a JSON object"));
    }

    #[test]
    fn parse_layout_missing_type_error() {
        let json: Value = serde_json::from_str(r#"{"spacing": 4}"#).unwrap();
        let result = parse_layout_kind(&json);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("'type' field"));
    }

    #[test]
    fn parse_layout_type_not_string_error() {
        let json: Value = serde_json::from_str(r#"{"type": 123}"#).unwrap();
        let result = parse_layout_kind(&json);
        assert!(result.is_err());
    }

    #[test]
    fn parse_hbox_aliases() {
        let hbox_json: Value = serde_json::from_str(r#"{"type": "HBox", "spacing": 6}"#).unwrap();
        let kind = parse_layout_kind(&hbox_json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::HBox { spacing: 6, margin: 0 });

        let horiz_json: Value =
            serde_json::from_str(r#"{"type": "horizontal", "spacing": 2, "margin": 1}"#).unwrap();
        let kind2 = parse_layout_kind(&horiz_json).unwrap();
        assert_eq!(kind2, DeclarativeLayoutKind::HBox { spacing: 2, margin: 1 });
    }

    #[test]
    fn parse_vbox_aliases() {
        let vbox_json: Value = serde_json::from_str(r#"{"type": "VBox", "margin": 3}"#).unwrap();
        let kind = parse_layout_kind(&vbox_json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::VBox { spacing: 0, margin: 3 });

        let vert_json: Value = serde_json::from_str(r#"{"type": "vertical"}"#).unwrap();
        let kind2 = parse_layout_kind(&vert_json).unwrap();
        assert_eq!(kind2, DeclarativeLayoutKind::VBox { spacing: 0, margin: 0 });
    }

    #[test]
    fn parse_grid_default_columns() {
        let json: Value = serde_json::from_str(r#"{"type": "grid"}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Grid { columns: 2, spacing: 0, margin: 0 });
    }

    #[test]
    fn parse_stack_layout() {
        let json: Value = serde_json::from_str(r#"{"type": "stack", "spacing": 8}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Stack { spacing: 8 });
    }

    #[test]
    fn parse_splitter_layout_default_horizontal() {
        let json: Value = serde_json::from_str(r#"{"type": "splitter", "margin": 2}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(
            kind,
            DeclarativeLayoutKind::Splitter { orientation: Orientation::Horizontal, margin: 2 }
        );
    }

    #[test]
    fn parse_splitter_layout_vertical() {
        let json: Value =
            serde_json::from_str(r#"{"type": "splitter", "orientation": "vertical", "margin": 4}"#)
                .unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(
            kind,
            DeclarativeLayoutKind::Splitter { orientation: Orientation::Vertical, margin: 4 }
        );
    }

    /// A dock surface is a **layout**, not a control, so its declarative form is the `"layout"`
    /// pseudo-node rather than a widget kind (issue-20261104 DM-11 ⑨).
    ///
    /// `DockArea` has no `WidgetKind` of its own — the capability row for `dock_area` constructs a
    /// `DockWidget`, a single panel — so before this arm a document could place one dock panel and
    /// never a multi-dock surface. This asserts the parse, the edge token, and that the built layout
    /// really arranges a child.
    #[test]
    fn parse_dock_area_layout_docks_onto_the_named_edge() {
        use crate::widget::container_widgets::dockwidget::DockWidgetArea;
        let json: Value =
            serde_json::from_str(r#"{"type": "dock_area", "edge": "right"}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(
            kind,
            DeclarativeLayoutKind::DockArea { edge: DockWidgetArea::RightDockWidgetArea }
        );

        let layout = create_layout_from_kind(&kind);
        let mut layout = layout;
        crate::layout::Layout::add_widget(&mut *layout, 101, 1);
        let mut placed: Vec<(ObjectId, Rect)> = Vec::new();
        crate::layout::Layout::update(&*layout, Rect::new(0, 0, 400, 200), &mut |id, rect| {
            placed.push((id, rect))
        });
        assert_eq!(placed.len(), 1, "the dock surface arranges the child it was given");
        assert_eq!(placed[0].0, 101);
        assert!(placed[0].1.width > 0 && placed[0].1.height > 0, "with a real rectangle");

        // An edge the parser does not know keeps the document loadable: it falls back to the
        // leading edge, the same answer an absent key gives.
        let fallback = parse_layout_kind(&serde_json::json!({ "type": "dock_area" })).unwrap();
        assert_eq!(
            fallback,
            DeclarativeLayoutKind::DockArea { edge: DockWidgetArea::LeftDockWidgetArea }
        );
    }

    #[test]
    fn parse_form_layout() {
        let json: Value =
            serde_json::from_str(r#"{"type": "form", "spacing": 6, "margin": 2}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Form { spacing: 6, margin: 2 });
    }

    #[test]
    fn create_all_layout_kinds() {
        let kinds = vec![
            DeclarativeLayoutKind::HBox { spacing: 4, margin: 2 },
            DeclarativeLayoutKind::VBox { spacing: 4, margin: 2 },
            DeclarativeLayoutKind::Grid { columns: 3, spacing: 2, margin: 1 },
            DeclarativeLayoutKind::Stack { spacing: 8 },
            DeclarativeLayoutKind::Splitter { orientation: Orientation::Horizontal, margin: 3 },
            DeclarativeLayoutKind::Form { spacing: 6, margin: 2 },
        ];
        for kind in &kinds {
            let _layout = create_layout_from_kind(kind);
            // Verify each creates without error
        }
    }

    #[test]
    fn child_layout_attrs_parses_grid_position() {
        let json: Value = serde_json::from_str(
            r#"{"stretch": 2, "col": 1, "row": 3, "col_span": 2, "row_span": 1}"#,
        )
        .unwrap();
        let attrs = ChildLayoutAttrs::from_value(&json);
        assert_eq!(attrs.stretch, 2);
        assert_eq!(attrs.col, Some(1));
        assert_eq!(attrs.row, Some(3));
        assert_eq!(attrs.col_span, Some(2));
        assert_eq!(attrs.row_span, Some(1));
    }

    #[test]
    fn child_layout_attrs_non_object_value() {
        let json: Value = serde_json::from_str(r#""string value""#).unwrap();
        let attrs = ChildLayoutAttrs::from_value(&json);
        assert_eq!(attrs.stretch, 1);
        assert!(attrs.col.is_none());
        assert!(attrs.row.is_none());
    }

    #[test]
    fn parse_splitter_layout_with_orientation_v_alias() {
        let json: Value =
            serde_json::from_str(r#"{"type": "splitter", "orientation": "v"}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(
            kind,
            DeclarativeLayoutKind::Splitter { orientation: Orientation::Vertical, margin: 0 }
        );
    }

    #[test]
    fn parse_splitter_layout_with_orientation_capital_v() {
        let json: Value =
            serde_json::from_str(r#"{"type": "splitter", "orientation": "V"}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(
            kind,
            DeclarativeLayoutKind::Splitter { orientation: Orientation::Vertical, margin: 0 }
        );
    }

    /// Every token the schema accepts must parse to the axis it names, for every kind that takes
    /// one.
    ///
    /// The splitter arm used to inline its own narrower match, so `"column"` passed the schema's
    /// `Axis` check and came back Horizontal. This test is what makes that class of drift
    /// impossible to reintroduce silently: it reads the same list the schema reads.
    #[test]
    fn every_axis_token_parses_to_the_orientation_it_names() {
        for (token, expected) in AXIS_TOKENS {
            for ty in ["splitter", "flow", "wrap"] {
                let json: Value = serde_json::from_str(&format!(
                    r#"{{"type": "{ty}", "orientation": "{token}"}}"#
                ))
                .unwrap();
                let got = match parse_layout_kind(&json).unwrap() {
                    DeclarativeLayoutKind::Splitter { orientation, .. }
                    | DeclarativeLayoutKind::Flow { orientation, .. }
                    | DeclarativeLayoutKind::Wrap { orientation, .. } => orientation,
                    other => panic!("`{ty}` parsed as {other:?}, which takes no orientation"),
                };
                assert_eq!(got, *expected, "`{ty}` with orientation `{token}`");
            }
        }
    }

    /// The schema and the parser must accept the same axis tokens — in both directions.
    ///
    /// A token the schema accepts and the parser ignores is a document that validates and then
    /// lays out along the default axis; a token the parser understands but the schema rejects is a
    /// document the crate can load and the designer refuses to write.
    #[test]
    fn the_schema_accepts_exactly_the_tokens_the_parser_understands() {
        for (token, _) in AXIS_TOKENS {
            assert!(
                crate::json::layout_schema::is_axis_token(token),
                "the parser understands `{token}` but the schema rejects it"
            );
        }
        for rejected in ["columns", "vert", "Horizontal", "", "row"] {
            assert!(
                !crate::json::layout_schema::is_axis_token(rejected),
                "the schema accepts `{rejected:?}`, which the parser reads as Horizontal"
            );
        }
    }

    #[test]
    #[allow(non_snake_case)]
    fn parse_grid_with_Grid_alias() {
        let json: Value =
            serde_json::from_str(r#"{"type": "Grid", "columns": 5, "spacing": 3}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Grid { columns: 5, spacing: 3, margin: 0 });
    }

    #[test]
    fn parse_stack_with_alias() {
        let json: Value = serde_json::from_str(r#"{"type": "Stack"}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Stack { spacing: 0 });
    }

    #[test]
    fn parse_form_with_alias() {
        let json: Value = serde_json::from_str(r#"{"type": "Form"}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Form { spacing: 0, margin: 0 });
    }

    // ── Layout kinds added after the initial six ────────────────────────────
    //
    // The library ships 14 layout managers; the parser used to accept six, so a
    // layout the engine could perform was not expressible in a declaration.

    #[test]
    fn parse_flow_layout() {
        let json: Value =
            serde_json::from_str(r#"{"type": "flow", "spacing": 6, "padding": 3}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(
            kind,
            DeclarativeLayoutKind::Flow {
                spacing: 6,
                padding: 3,
                orientation: Orientation::Horizontal
            }
        );
    }

    /// Flow and wrap take **signed** gaps: those layouts honour a negative spacing by
    /// overlapping children, so reading the field as unsigned would reject a value the
    /// layout supports.
    #[test]
    fn flow_layout_accepts_a_negative_spacing() {
        let json: Value = serde_json::from_str(r#"{"type": "flow", "spacing": -4}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        match kind {
            DeclarativeLayoutKind::Flow { spacing, .. } => assert_eq!(spacing, -4),
            other => panic!("expected a flow layout, got {other:?}"),
        }
    }

    #[test]
    fn parse_flow_layout_vertical() {
        let json: Value =
            serde_json::from_str(r#"{"type": "flow", "orientation": "vertical"}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        match kind {
            DeclarativeLayoutKind::Flow { orientation, .. } => {
                assert_eq!(orientation, Orientation::Vertical)
            }
            other => panic!("expected a flow layout, got {other:?}"),
        }
    }

    #[test]
    fn parse_wrap_layout_defaults_to_an_8px_gap() {
        let json: Value = serde_json::from_str(r#"{"type": "wrap"}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(
            kind,
            DeclarativeLayoutKind::Wrap {
                spacing: 8,
                padding: 8,
                orientation: Orientation::Horizontal
            }
        );
    }

    #[test]
    fn parse_uniform_grid_layout() {
        let json: Value = serde_json::from_str(
            r#"{"type": "uniform_grid", "rows": 3, "columns": 4, "spacing": 2, "margin": 1}"#,
        )
        .unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(
            kind,
            DeclarativeLayoutKind::UniformGrid { rows: 3, columns: 4, spacing: 2, margin: 1 }
        );
    }

    #[test]
    fn parse_flex_layout() {
        let json: Value = serde_json::from_str(r#"{"type": "flex", "gap": 5}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Flex { gap: 5 });
    }

    #[test]
    fn parse_border_layout() {
        let json: Value =
            serde_json::from_str(r#"{"type": "border", "spacing": 4, "margin": 2}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        assert_eq!(kind, DeclarativeLayoutKind::Border { spacing: 4, margin: 2 });
    }

    #[test]
    fn child_layout_attrs_parses_border_region_and_extent() {
        let json: Value = serde_json::from_str(r#"{"region": "north", "extent": 48}"#).unwrap();
        let attrs = ChildLayoutAttrs::from_value(&json);
        assert_eq!(attrs.region, Some(BorderRegion::North));
        assert_eq!(attrs.extent, Some(48));

        // An unknown token is `None`, not a silent centre placement: the loader reports
        // the mismatch instead of guessing that the document meant "center".
        let unknown: Value = serde_json::from_str(r#"{"region": "middle"}"#).unwrap();
        assert_eq!(ChildLayoutAttrs::from_value(&unknown).region, None);
    }

    /// Every newly accepted kind also builds a real layout object.
    #[test]
    fn the_added_kinds_build_a_layout() {
        for type_str in ["flow", "wrap", "flex", "uniform_grid", "border"] {
            let json: Value =
                serde_json::from_str(&format!(r#"{{"type": "{type_str}"}}"#)).unwrap();
            let kind = parse_layout_kind(&json)
                .unwrap_or_else(|error| panic!("{type_str} must parse: {error}"));
            // Building must not panic and must produce a usable layout: laying out a
            // rect exercises the implementation rather than only the constructor.
            let layout = create_layout_from_kind(&kind);
            layout.update(Rect::new(0, 0, 100, 100), &mut |_id, _rect| {});
        }
    }

    /// The error message lists exactly the supported types, so it cannot drift out of
    /// step with the parser (it used to name a subset).
    #[test]
    fn the_unknown_type_error_lists_every_supported_type() {
        let json: Value = serde_json::from_str(r#"{"type": "bogus"}"#).unwrap();
        let error = parse_layout_kind(&json).expect_err("an unknown type must be rejected");
        for supported in DeclarativeLayoutKind::SUPPORTED_TYPES {
            assert!(error.contains(supported), "the error must name {supported:?}: {error}");
        }
    }

    /// Every required type in the list is actually accepted, checked by parsing it.
    #[test]
    fn every_listed_supported_type_parses() {
        for type_str in DeclarativeLayoutKind::SUPPORTED_TYPES {
            let json: Value =
                serde_json::from_str(&format!(r#"{{"type": "{type_str}"}}"#)).unwrap();
            assert!(
                parse_layout_kind(&json).is_ok(),
                "{type_str} is listed as supported but does not parse"
            );
        }
    }

    /// The added kinds perform a real layout, not merely construct.
    ///
    /// Asserting only that `update` does not panic would pass for a layout that
    /// assigned every child the whole rectangle. This checks the geometry the flow
    /// layout actually produces: with three children in a box narrower than two of
    /// them, wrapping must put them on distinct rows.
    #[test]
    fn flow_layout_really_wraps() {
        let json: Value =
            serde_json::from_str(r#"{"type": "flow", "spacing": 0, "padding": 0}"#).unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        let mut layout = create_layout_from_kind(&kind);
        for id in 1..=3u64 {
            layout.add_widget(id, 0);
        }

        let mut rects: Vec<(u64, Rect)> = Vec::new();
        layout.update(Rect::new(0, 0, 90, 200), &mut |id, rect| rects.push((id, rect)));

        assert_eq!(rects.len(), 3, "every child must be placed");
        let rows: std::collections::HashSet<i32> = rects.iter().map(|(_, rect)| rect.y).collect();
        assert!(
            rows.len() >= 2,
            "flow must wrap in a box narrower than its children; got rows {rows:?} from {rects:?}"
        );
    }

    /// A uniform grid fixes both dimensions, unlike the plain grid which grows rows.
    #[test]
    fn uniform_grid_places_children_in_a_fixed_grid() {
        let json: Value = serde_json::from_str(
            r#"{"type": "uniform_grid", "rows": 2, "columns": 2, "spacing": 0, "margin": 0}"#,
        )
        .unwrap();
        let kind = parse_layout_kind(&json).unwrap();
        let mut layout = create_layout_from_kind(&kind);
        for id in 1..=4u64 {
            layout.add_widget(id, 0);
        }

        let mut rects: Vec<(u64, Rect)> = Vec::new();
        layout.update(Rect::new(0, 0, 100, 100), &mut |id, rect| rects.push((id, rect)));

        assert_eq!(rects.len(), 4, "all four cells must be filled");
        // Four cells in a 2x2 grid over 100x100: two distinct x and two distinct y.
        let xs: std::collections::HashSet<i32> = rects.iter().map(|(_, rect)| rect.x).collect();
        let ys: std::collections::HashSet<i32> = rects.iter().map(|(_, rect)| rect.y).collect();
        assert_eq!(xs.len(), 2, "two columns: {rects:?}");
        assert_eq!(ys.len(), 2, "two rows: {rects:?}");
    }

    /// B26.05: every layout type token the parser accepts must have a discoverable schema.
    ///
    /// `SUPPORTED_TYPES` is the parser's own list; `layout_schema` is the description a designer
    /// reads. If the two drift, a designer offers a kind the parser rejects, or omits one it
    /// accepts. This ties them together.
    #[test]
    fn every_parsed_kind_has_a_schema() {
        for token in DeclarativeLayoutKind::SUPPORTED_TYPES {
            assert!(
                crate::json::layout_schema_for_type(token).is_some(),
                "the parser accepts `{token}` but no schema describes it"
            );
        }
    }

    /// B26.05: every kind the schema describes must be parseable — the other direction.
    #[test]
    fn every_described_kind_is_parseable() {
        for token in crate::json::supported_layout_types() {
            let value = serde_json::json!({ "type": token });
            assert!(
                parse_layout_kind(&value).is_ok(),
                "the schema describes `{token}` but the parser rejects it"
            );
        }
    }

    /// B26.05: a schema's parameters must name the keys the parser actually reads.
    ///
    /// A schema that invented a key would tell a designer to emit a field the parser ignores. This
    /// checks the converse of the diagnostic test: a key the schema calls unknown really is unknown.
    #[test]
    fn a_schema_parameter_is_a_key_the_parser_reads() {
        // `hbox` reads `spacing` and `margin`; both must be in its schema.
        let hbox = crate::json::layout_schema_for_type("hbox").expect("hbox schema");
        assert!(hbox.param("spacing").is_some());
        assert!(hbox.param("margin").is_some());
        // And a key neither the parser nor the schema knows must be absent from the schema.
        assert!(hbox.param("nonsense").is_none());
    }
}
