// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Tool bar widget.
//!
//! # The strip is assembled from its items
//!
//! BLUE22 §B.8 lists this control's defect as "item positions from a step literal". The first fix
//! handed every item to a [`FlexLayout`](crate::layout::FlexLayout) and created a temporary label
//! widget per item just to learn its box. That made every hit test and every paint O(n) widget
//! creations plus a layout pass — measured as the "ToolBar degrades to O(n²) per frame" item in
//! the 2026-10-21 scan. The items all share one fixed advance, so the same boxes are now computed
//! directly: `item_bands` is one pass of integer additions, and nothing is mounted to measure it.

use crate::compat::{lock, Arc, Mutex, Rc, RefCell, String, ToString, Vec};
use crate::core::{Color, HorizontalAlignment, ObjectId, Point, Rect};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::{ConnectionHandle, GenericSignal, Signal1};
use crate::widget::capability::access::tool_bar_orientation_to_str;
use crate::widget::capability::coercion::{expect_bool, expect_f32, expect_toolbar_orientation};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::companions::TooltipManager;
use crate::widget::menu_toolbar::action::Action;
use crate::widget::menu_toolbar::menu_button::{
    draw_menu_panel_range, menu_item_rect, menu_panel_rect, MenuItem,
};
use crate::widget::metrics::{dimensions, effective_font, ControlMetrics};
use crate::widget::{BaseWidget, Draw, IconSource, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

/// The width of the drag grip at the strip's trailing end: 12 px.
///
/// The grip is a hit target, not just ink: a press inside it starts a drag rather than
/// activating the item underneath, so it has to be wide enough to acquire on a touch screen
/// while still leaving nearly the whole strip for actions.
const TOOLBAR_DRAG_GRIP_WIDTH: u32 = 12;

/// How far the pointer must travel before an editable item press becomes a reorder.
const REORDER_THRESHOLD_PX: i32 = 4;

/// The open overflow popup: the source indices it lists and the box it occupies.
///
/// The indices point back into `ToolBar::items`, so activating a popup row runs
/// the same item path a press on the strip runs. Line breaks are filtered out here
/// and cannot become rows.
struct OverflowPopup {
    indices: Vec<usize>,
    rect: Rect,
    hovered: Option<usize>,
    /// The menu rows built once when the popup opened (T3-20).
    ///
    /// `draw` used to rebuild these and clone every `String` each frame. Every mutator that can
    /// change the items closes the popup (M-015), so the rows are stable for its lifetime.
    rows: Vec<MenuItem>,
    /// The typed icon for each row, built alongside `rows`.
    icons: Vec<(u64, IconSource)>,
}

/// One editable-mode item drag: the row being moved and whether it has traveled far
/// enough to be a reorder rather than a click.
struct ReorderState {
    source: usize,
    press: Point,
    moved: bool,
}

/// Orientation of a toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolBarOrientation {
    /// Items laid out left to right.
    Horizontal,
    /// Items laid out top to bottom.
    Vertical,
}

/// Where a toolbar may be docked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolBarArea {
    /// Along the top edge of the window.
    Top,
    /// Along the bottom edge.
    Bottom,
    /// Along the left edge.
    Left,
    /// Along the right edge.
    Right,
}

/// Every docking area, in the order a toolbar usually offers them.
pub const ALL_TOOL_BAR_AREAS: [ToolBarArea; 4] =
    [ToolBarArea::Top, ToolBarArea::Bottom, ToolBarArea::Left, ToolBarArea::Right];

/// Derives a stable tooltip source id for the `index`-th child of `owner`.
///
/// The children of a toolbar or menu are presentation records, not widgets, so they have no
/// `ObjectId` of their own. Mixing the owner id with the index gives the tooltip pipeline a
/// stable key for "the thing under the pointer" without inventing a global registry.
pub(crate) fn child_hover_id(owner: ObjectId, index: usize) -> ObjectId {
    owner.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (index as u64 + 1)
}

/// A hover source adapter over a toolbar item.
///
/// The tooltip pipeline takes its text from `WidgetProperties::tooltip`; a `ToolBarItem` is not a
/// widget, so this exposes the one property the pipeline reads and nothing else.
struct ItemTooltipSource<'a> {
    item: &'a ToolBarItem,
}

impl WidgetProperties for ItemTooltipSource<'_> {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "tooltip" => Ok(CapabilityValue::String(self.item.tooltip().to_string())),
            _ => Err(CapabilityAccessError::UnknownProperty),
        }
    }
    fn set(&mut self, _name: &str, _value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        Err(CapabilityAccessError::UnknownProperty)
    }
    fn property_names(&self) -> &'static [&'static str] {
        &["tooltip"]
    }
}

/// How an item's label and icon are arranged inside its button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolBarButtonStyle {
    /// The label only. This is the historical rendering and stays the default.
    #[default]
    TextOnly,
    /// The icon only; the label is not painted.
    IconOnly,
    /// The icon followed by the label on one line.
    TextBesideIcon,
    /// The icon above the label.
    TextUnderIcon,
}
/// A button entry in the toolbar.
#[derive(Debug, Clone)]
pub struct ToolBarItem {
    id: String,
    text: String,
    tooltip: String,
    checkable: bool,
    checked: bool,
    enabled: bool,
    separator: bool,
    /// Optional icon stand-in text, painted according to the bar's button style.
    icon: Option<String>,
    /// Typed icon source; when set it takes precedence over the text glyph (M-07).
    icon_source: Option<IconSource>,
    /// Per-item square size override, in logical pixels.
    icon_size: Option<u32>,
    /// Whether this item starts a new row (horizontal bar) or column (vertical bar).
    ///
    /// A break is a layout marker, not a visible button: it owns no pixels and no hit target.
    /// Keeping it as an item is what makes it addressable by index and by `save_state`.
    line_break: bool,
}
/// The declared shape of one toolbar row, as a record (BLUE26 B26.09).
///
/// This is the row shape of the `items` property, and the control owns both ends of it: the field
/// names are [`ToolBarItem`]'s own accessors. `id` is required because it is what
/// `action_triggered` carries; `text` is optional because a separator has none.
pub const TOOL_BAR_ITEM_SCHEMA: crate::widget::capability::RecordSchema =
    crate::widget::capability::RecordSchema {
        fields: &[
            crate::widget::capability::RecordField::required(
                "id",
                crate::widget::capability::PropertyValueKind::String,
            ),
            crate::widget::capability::RecordField::optional(
                "text",
                crate::widget::capability::PropertyValueKind::String,
            ),
            crate::widget::capability::RecordField::optional(
                "tooltip",
                crate::widget::capability::PropertyValueKind::String,
            ),
            crate::widget::capability::RecordField::optional(
                "checkable",
                crate::widget::capability::PropertyValueKind::Bool,
            ),
            crate::widget::capability::RecordField::optional(
                "checked",
                crate::widget::capability::PropertyValueKind::Bool,
            ),
            crate::widget::capability::RecordField::optional(
                "enabled",
                crate::widget::capability::PropertyValueKind::Bool,
            ),
            crate::widget::capability::RecordField::optional(
                "separator",
                crate::widget::capability::PropertyValueKind::Bool,
            ),
            crate::widget::capability::RecordField::optional(
                "icon",
                crate::widget::capability::PropertyValueKind::String,
            ),
            crate::widget::capability::RecordField::optional(
                "icon_source",
                crate::widget::capability::PropertyValueKind::IconSpec,
            ),
            crate::widget::capability::RecordField::optional(
                "icon_size",
                crate::widget::capability::PropertyValueKind::UInt,
            ),
            crate::widget::capability::RecordField::optional(
                "line_break",
                crate::widget::capability::PropertyValueKind::Bool,
            ),
        ],
        // A separator carries the empty id, so the id must be allowed to be empty; uniqueness is
        // still enforced for non-empty ids (two actions may not share one).
        id_field: "id",
        ids_unique: true,
        ids_required: false,
    };

/// One row of [`TOOL_BAR_ITEM_SCHEMA`]; refuses a source with no document form.
fn tool_bar_item_record(
    item: &ToolBarItem,
) -> Result<crate::widget::capability::RecordValue, CapabilityAccessError> {
    let mut record = crate::widget::capability::RecordValue::new()
        .with("id", CapabilityValue::String(item.id().to_string()))
        .with("text", CapabilityValue::String(item.text().to_string()))
        .with("tooltip", CapabilityValue::String(item.tooltip().to_string()))
        .with("checkable", CapabilityValue::Bool(item.is_checkable()))
        .with("checked", CapabilityValue::Bool(item.is_checked()))
        .with("enabled", CapabilityValue::Bool(item.is_enabled()))
        .with("separator", CapabilityValue::Bool(item.is_separator()))
        .with("line_break", CapabilityValue::Bool(item.is_line_break()));
    if let Some(icon) = item.icon.as_deref() {
        record = record.with("icon", CapabilityValue::String(icon.to_string()));
    }
    if let Some(size) = item.icon_size() {
        record = record.with("icon_size", CapabilityValue::UInt(u64::from(size)));
    }
    match item.icon_source() {
        None => {}
        Some(IconSource::Builtin(name)) => {
            record = record.with(
                "icon_source",
                CapabilityValue::IconSpec(crate::widget::icon_source::IconSpec::Builtin(name)),
            );
        }
        // A borrowed static geometry has no document form, so the read refuses rather than
        // reporting the row as icon-less.
        Some(IconSource::StaticGeometry(_)) => {
            return Err(CapabilityAccessError::IconSourceNotPersistable)
        }
    }
    Ok(record)
}

/// Rebuilds one [`ToolBarItem`] from a row of [`TOOL_BAR_ITEM_SCHEMA`].
fn tool_bar_item_from_record(
    record: &crate::widget::capability::RecordValue,
) -> Result<ToolBarItem, CapabilityAccessError> {
    let string_field = |name: &str| match record.get(name) {
        None | Some(CapabilityValue::Null) => Ok(String::new()),
        Some(CapabilityValue::String(value)) => Ok(value.clone()),
        Some(_) => Err(CapabilityAccessError::TypeMismatch),
    };
    let bool_field = |name: &str, default: bool| match record.get(name) {
        None | Some(CapabilityValue::Null) => Ok(default),
        Some(CapabilityValue::Bool(flag)) => Ok(*flag),
        Some(_) => Err(CapabilityAccessError::TypeMismatch),
    };
    let icon_size = match record.get("icon_size") {
        None | Some(CapabilityValue::Null) => None,
        Some(CapabilityValue::UInt(size)) => {
            Some(u32::try_from(*size).map_err(|_| CapabilityAccessError::TypeMismatch)?)
        }
        Some(_) => return Err(CapabilityAccessError::TypeMismatch),
    };
    let icon_source = match record.get("icon_source") {
        None | Some(CapabilityValue::Null) => None,
        Some(CapabilityValue::IconSpec(crate::widget::icon_source::IconSpec::Builtin(name))) => {
            Some(IconSource::Builtin(*name))
        }
        // A resource descriptor needs the host's resolver, which a property write does not have.
        Some(CapabilityValue::IconSpec(crate::widget::icon_source::IconSpec::Resource {
            ..
        })) => return Err(CapabilityAccessError::ResourceResolutionRequired),
        Some(_) => return Err(CapabilityAccessError::TypeMismatch),
    };

    let id = match record.get("id") {
        Some(CapabilityValue::String(id)) => id.clone(),
        _ => return Err(CapabilityAccessError::TypeMismatch),
    };
    let text = string_field("text")?;
    let mut item = ToolBarItem::new(id, text);
    item.set_tooltip(string_field("tooltip")?);
    item.set_checkable(bool_field("checkable", false)?);
    item.set_checked(bool_field("checked", false)?);
    item.set_enabled(bool_field("enabled", true)?);
    item.set_separator(bool_field("separator", false)?);
    // `line_break` and the text-icon slot have no setter of their own (the constructors
    // `line_break()` / `separator()` are the control's public spellings), so the row writes the
    // fields directly — this is the same module that owns them.
    item.line_break = bool_field("line_break", false)?;
    let icon = string_field("icon")?;
    if !icon.is_empty() {
        item.icon = Some(icon);
    }
    item.set_icon_size(icon_size);
    item.set_icon_source(icon_source);
    Ok(item)
}

impl ToolBarItem {
    /// Creates an enabled, unchecked, non-separator item.
    ///
    /// `id` identifies the item in the `action_triggered` signal; `text` is what
    /// is painted on the button. The tooltip starts empty.
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            tooltip: String::new(),
            checkable: false,
            checked: false,
            enabled: true,
            separator: false,
            icon: None,
            icon_source: None,
            icon_size: None,
            line_break: false,
        }
    }
    /// Creates a line-break marker.
    ///
    /// Subsequent items begin a new row on a horizontal bar, or a new column on a vertical
    /// one. The marker paints nothing and cannot be hit.
    pub fn line_break() -> Self {
        let mut item = Self::new("", "");
        item.line_break = true;
        item
    }
    /// Creates a separator: an item with an empty id and text and
    /// [`Self::is_separator`] true.
    ///
    /// Separators occupy a fixed gap, are never hit-testable as actions, and are
    /// skipped when a press is dispatched.
    pub fn separator() -> Self {
        let mut t = Self::new("", "");
        t.set_separator(true);
        t
    }

    // --- Accessors ---

    /// The item's identity, emitted through `action_triggered` when it is chosen.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Replaces the item's identity. Changing it changes what a later activation
    /// emits, so any handler matching on the old id stops firing.
    pub fn set_id(&mut self, id: impl Into<String>) {
        self.id = id.into();
    }

    /// The label painted on the item.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the label.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
    }

    /// The item's hover tooltip, or `""` when none was set.
    pub fn tooltip(&self) -> &str {
        &self.tooltip
    }

    /// Sets the hover tooltip.
    ///
    /// The text is stored on the item and presented by the tooltip pipeline while the pointer
    /// is over the item's band (RW-62): the strip registers the hint with its own manager, and
    /// [`ToolBar::entry_tooltip_at`] also exposes the hit test to a host-level manager.
    pub fn set_tooltip(&mut self, tooltip: impl Into<String>) {
        self.tooltip = tooltip.into();
    }

    /// Whether the item toggles its checked state when activated.
    pub fn is_checkable(&self) -> bool {
        self.checkable
    }

    /// Makes the item toggle on activation, or turns that off. Turning it off
    /// leaves `checked` as it is.
    pub fn set_checkable(&mut self, checkable: bool) {
        self.checkable = checkable;
    }

    /// Whether the item is currently checked. Only meaningful when
    /// [`Self::is_checkable`] is true — a non-checkable item keeps whatever
    /// value was set here but nothing will ever toggle it.
    pub fn is_checked(&self) -> bool {
        self.checked
    }

    /// Sets the checked state directly, regardless of [`Self::is_checkable`].
    /// Use `ToolBar::set_item_checked`, which respects checkability, if the
    /// caller is not sure which kind of item it holds.
    pub fn set_checked(&mut self, checked: bool) {
        self.checked = checked;
    }

    /// Whether the item can be activated. A disabled item still draws (in grey)
    /// but ignores presses.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enables or disables the item.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Whether this item is a visual divider rather than an action.
    pub fn is_separator(&self) -> bool {
        self.separator
    }

    /// Makes this item a separator (`true`) or an ordinary action (`false`).
    ///
    /// A separator is drawn as a rule and occupies a fixed gap, but setting this
    /// does not clear the id: a press can never reach a separator through
    /// `hit_item`, so nothing is emitted either way.
    pub fn set_separator(&mut self, separator: bool) {
        self.separator = separator;
    }

    /// The item's icon stand-in text, if any.
    pub fn icon(&self) -> Option<&str> {
        self.icon.as_deref()
    }

    /// Sets the icon stand-in text. Like a dropdown item's icon this is a short
    /// character run the painter draws, not image data.
    pub fn set_icon(&mut self, icon: Option<String>) {
        self.icon = icon;
    }

    /// The typed icon source painted in the item's icon slot, if one is set.
    pub fn icon_source(&self) -> Option<IconSource> {
        self.icon_source
    }

    /// Assigns a typed icon source. It takes precedence over [`Self::icon`]'s text glyph while
    /// set; passing `None` restores that glyph as the fallback (M-07).
    pub fn set_icon_source(&mut self, source: Option<IconSource>) {
        self.icon_source = source;
    }

    /// Sets the icon and returns `self`, for chaining onto [`ToolBarItem::new`].
    pub fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// This item's own square size, overriding the bar's `icon_size` when set.
    pub fn icon_size(&self) -> Option<u32> {
        self.icon_size
    }

    /// Sets this item's square size, or clears the override with `None`.
    pub fn set_icon_size(&mut self, size: Option<u32>) {
        self.icon_size = size;
    }

    /// Whether this item is a line-break marker rather than a button.
    pub fn is_line_break(&self) -> bool {
        self.line_break
    }
}

/// One item's live link to the [`Action`] it was built from.
///
/// The stored command is a clone of the action's inner command; signal handles are shared by
/// clone, so triggering this copy emits the source command's `triggered`/`toggled` signals, and
/// the source action's own forwarding then emits its `toggled`/`changed` notification. The
/// connection keeps the action's `changed` notification wired to a repaint of this strip.
struct ActionLink {
    command: crate::action::Action,
    /// The source action's widget-level `triggered` signal, fired after the cloned command
    /// triggers so a listener on the action (rather than on its inner command) also hears it.
    triggered: Signal1<bool>,
    _changed: ConnectionHandle,
}

/// Builds the toolbar button that presents `action`.
fn tool_bar_item_from_action(action: &Action) -> ToolBarItem {
    let id = action.command_id().unwrap_or(action.text());
    let mut item = ToolBarItem::new(id.to_string(), action.text());
    item.set_checkable(action.is_checkable());
    item.set_checked(action.is_checked());
    item.set_enabled(action.cmd().is_enabled());
    item.set_tooltip(action.status_tip());
    if !action.icon_text().is_empty() {
        item.set_icon(Some(action.icon_text().to_string()));
    }
    item
}

/// Appends one length-prefixed UTF-8 field for [`ToolBar::save_state`].
fn write_state_string(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

/// Bounded reader for the [`ToolBar::restore_state`] byte format.
struct StateReader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> StateReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn u8(&mut self) -> Option<u8> {
        let value = *self.data.get(self.at)?;
        self.at += 1;
        Some(value)
    }

    fn u32(&mut self) -> Option<u32> {
        let end = self.at.checked_add(4)?;
        let bytes = self.data.get(self.at..end)?;
        self.at = end;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn string(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        let end = self.at.checked_add(len)?;
        let bytes = self.data.get(self.at..end)?;
        self.at = end;
        Some(String::from(core::str::from_utf8(bytes).ok()?))
    }

    fn is_empty(&self) -> bool {
        self.at == self.data.len()
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.at)
    }
}
/// One widget mounted as a toolbar item (MT-001).
///
/// The id is unique among the toolbar's hosted widgets and is what [`ToolBar::widget_band`] and
/// [`ToolBar::remove_widget`] address; it is deliberately separate from
/// [`ToolBarItem::id`]'s action namespace so one control cannot shadow an action.
pub struct ToolBarWidgetItem {
    id: String,
    widget: Box<dyn Widget>,
}

/// One already-mounted control hosted as a toolbar item by id (RW-2).
///
/// The control is not owned by the toolbar; it is addressed by its id and placed through
/// [`crate::set_widget_geometry`]. This is the counterpart of [`ToolBarWidgetItem`], which owns a
/// boxed control.
pub struct ToolBarIdItem {
    id: String,
    widget: ObjectId,
}

impl ToolBarIdItem {
    /// The item's stable id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The mounted control's id.
    pub fn widget_id(&self) -> ObjectId {
        self.widget
    }
}

impl ToolBarWidgetItem {
    /// The item's stable id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The hosted widget.
    pub fn widget(&self) -> &dyn Widget {
        self.widget.as_ref()
    }

    /// The hosted widget mutably.
    pub fn widget_mut(&mut self) -> &mut dyn Widget {
        self.widget.as_mut()
    }
}

/// Toolbar widget.
pub struct ToolBar {
    base: BaseWidget,
    orientation: ToolBarOrientation,
    icon_size: f32,
    movable: bool,
    floatable: bool,
    /// The pointer offset from the control's origin while a drag is in flight, or `None`
    /// when no drag is active. Storing the offset rather than the press point means every
    /// move can recompute the geometry from the live pointer without accumulating rounding
    /// error.
    drag_state: Option<Point>,
    /// The strip's band at the moment the drag started.
    ///
    /// A release outside this rectangle is what "dragged out of the dock band" means; the
    /// current band travels with the control and so cannot answer that question on its own.
    drag_dock_band: Option<Rect>,
    /// The areas this toolbar may be docked to.
    ///
    /// Defaults to every area, which is the pre-wiring behaviour: a host that never
    /// constrains the bar sees the same dock decisions.
    allowed_areas: Vec<ToolBarArea>,
    /// How each item's icon and label are arranged.
    button_style: ToolBarButtonStyle,
    /// The first item the strip paints when the items overflow its width.
    overflow_offset: usize,
    /// The open overflow popup, or `None` when the chevron is closed.
    overflow_popup: Option<OverflowPopup>,
    /// The editable-mode item drag in flight, if any.
    reorder_state: Option<ReorderState>,
    /// Whether the strip is collapsed to its chrome.
    ///
    /// A double-click on the drag grip toggles this. Collapsed means the item row is
    /// not painted or hit-tested; the grip and the customize handle stay reachable so
    /// the gesture that collapsed it can undo it (M-016).
    collapsed: bool,
    /// Whether the customize affordance is painted at the trailing edge.
    editable: bool,
    /// Emitted when the customize affordance is pressed.
    pub customize_requested: GenericSignal,
    /// Whether the toolbar currently lives in its own top-level window. See
    /// [`ToolBar::is_top_level`] for why this is not a `BaseWidget` flag.
    top_level: bool,
    items: Vec<ToolBarItem>,
    /// One action link per item, index-aligned with `items`.
    ///
    /// A parallel vector rather than a field on `ToolBarItem` because the item is a `Clone`
    /// presentation record while a link owns a signal connection, which is not cloneable.
    action_links: Vec<Option<ActionLink>>,
    hovered_index: Option<usize>,
    /// Emitted with the id of the item that was activated.
    ///
    /// Fires on primary-button press over an enabled, non-separator item. For a
    /// checkable item the checked flag has already been toggled by the time this
    /// is emitted.
    pub action_triggered: Signal1<String>,
    /// Emitted by [`ToolBar::set_orientation`] with `true` for horizontal and
    /// `false` for vertical. Not emitted when the orientation is unchanged.
    pub orientation_changed: Signal1<bool>,
    /// Emitted when the toolbar is docked or floated, by
    /// [`ToolBar::set_top_level`]. [`ToolBar::is_floatable`] separately records the
    /// permission to float.
    pub top_level_changed: Signal1<bool>,
    /// Emitted when the toolbar's visibility changes, by [`ToolBar::set_visible`].
    pub visibility_changed: Signal1<bool>,
    /// Emitted when the toolbar is docked or floated, in parallel with
    /// [`Self::top_level_changed`].
    ///
    /// A host that re-lays out its window around a floating toolbar subscribes here; the signal
    /// carries the new floating state so the re-layout does not have to read the control back.
    pub float_changed: Signal1<bool>,
    /// Live state cells for items built from [`crate::action::ActionManager`].
    ///
    /// The item id is the action id, so one lookup answers both "which item" and "which
    /// command". `action_links` carries the widget-level connection; this carries the registry
    /// state that a second host of the same command also observes.
    live_actions: Vec<(String, Arc<Mutex<crate::action::ActionLiveState>>)>,
    /// The host-side hover/delay/show pipeline for item tooltips.
    tooltips: TooltipManager,
    /// The derived id currently registered as hovered, if any.
    tooltip_source: Option<ObjectId>,
    /// Monotonic clock fed to the tooltip pipeline from [`Widget::tick`].
    tooltip_now_ms: u64,
    /// The cached item boxes, keyed by [`Self::layout_signature`].
    ///
    /// `item_bands` is read by the painter and by every hit test, and used to allocate and
    /// refill a `Vec` for each call. The signature is a cheap fold over the facts the layout
    /// reads, so a frame that changed none of them reuses the previous run (G-P03).
    bands_cache: RefCell<Option<(u64, Rc<Vec<Rect>>)>>,
    /// Arbitrary widgets mounted as toolbar items (MT-001).
    ///
    /// A `ToolBarItem` is a cloneable presentation record that is also a capability record, so a
    /// boxed widget cannot live in it. The mounted widgets therefore form a parallel list laid out
    /// after the action items; keeping them separate is what lets both representations keep their
    /// contract.
    widget_items: Vec<ToolBarWidgetItem>,
    /// Already-mounted controls hosted by id (RW-2).
    ///
    /// Kept apart from `widget_items` for the same reason the owned list is apart from the
    /// action items: one list owns its controls and the other only addresses them. Both share
    /// the `widget_bands` routing table, because a pointer cannot tell the difference.
    widget_id_items: Vec<ToolBarIdItem>,
    /// The box each hosted widget occupied on the last paint, for event routing.
    widget_bands: Vec<(String, Rect)>,
    /// The layout signature the resident `widget_bands` rectangles were computed for.
    ///
    /// `u64::MAX` means "never laid out". The paint used to rebuild the list and clone
    /// every id per frame; an unchanged signature keeps the resident bands instead.
    widget_bands_key: u64,
}
impl ToolBar {
    /// Creates a horizontal toolbar with a default icon size of 24 pixels, and
    /// with both movable and floatable permitted.
    ///
    /// Starts with no items; add them with [`ToolBar::add_action`],
    /// [`ToolBar::add_separator`] or by pushing to [`ToolBar::items`].
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::ToolBar, geometry, "ToolBar"),
            orientation: ToolBarOrientation::Horizontal,
            icon_size: 24.0,
            movable: true,
            floatable: true,
            drag_state: None,
            drag_dock_band: None,
            allowed_areas: ALL_TOOL_BAR_AREAS.to_vec(),
            button_style: ToolBarButtonStyle::TextOnly,
            overflow_offset: 0,
            overflow_popup: None,
            reorder_state: None,
            collapsed: false,
            editable: false,
            customize_requested: GenericSignal::new(),
            top_level: false,
            items: Vec::new(),
            action_links: Vec::new(),
            hovered_index: None,
            action_triggered: Signal1::new(),
            orientation_changed: Signal1::new(),
            top_level_changed: Signal1::new(),
            visibility_changed: Signal1::new(),
            float_changed: Signal1::new(),
            live_actions: Vec::new(),
            tooltips: TooltipManager::new(geometry),
            tooltip_source: None,
            tooltip_now_ms: 0,
            bands_cache: RefCell::new(None),
            widget_items: Vec::new(),
            widget_id_items: Vec::new(),
            widget_bands: Vec::new(),
            widget_bands_key: u64::MAX,
        }
    }
    /// The direction items are laid out in.
    pub fn orientation(&self) -> ToolBarOrientation {
        self.orientation
    }
    /// The icon size in **pixels**.
    ///
    /// It sets each item's square size; an item may override it through
    /// [`ToolBarItem::set_icon_size`]. Labels are painted with the resolved theme font.
    pub fn icon_size(&self) -> f32 {
        self.icon_size
    }
    /// Whether the toolbar is allowed to be dragged to another dock position.
    pub fn is_movable(&self) -> bool {
        self.movable
    }
    /// Whether the toolbar is allowed to be torn off into a floating window.
    ///
    /// This is the *permission*; the current docking state is
    /// [`ToolBar::is_top_level`], reached through [`ToolBar::set_top_level`].
    pub fn is_floatable(&self) -> bool {
        self.floatable
    }
    /// The current items, in draw order.
    pub fn items(&self) -> &[ToolBarItem] {
        &self.items
    }

    /// The widgets mounted as toolbar items, in draw order (MT-001).
    pub fn widget_items(&self) -> &[ToolBarWidgetItem] {
        &self.widget_items
    }

    /// The controls mounted by id, in draw order (RW-2).
    pub fn widget_id_items(&self) -> &[ToolBarIdItem] {
        &self.widget_id_items
    }

    /// Mounts `widget` as a toolbar item after the action items.
    ///
    /// The id must be unique among the mounted widgets; a duplicate is refused so
    /// [`Self::remove_widget`] cannot address two controls with one name. The item is laid out
    /// with its own `size_hint` along the bar's main axis and the strip's full cross axis, and
    /// pointer events inside its box are forwarded to it.
    pub fn add_widget(&mut self, id: impl Into<String>, widget: Box<dyn Widget>) -> bool {
        let id = id.into();
        if id.is_empty()
            || self.widget_items.iter().any(|item| item.id == id)
            || self.widget_id_items.iter().any(|item| item.id == id)
        {
            return false;
        }
        self.widget_items.push(ToolBarWidgetItem { id: id.clone(), widget });
        // The resident band list mirrors the hosted widgets, so a paint never clones an id.
        // The zero-sized placeholder cannot be hit until the next paint fills it.
        self.widget_bands.push((id, Rect::default()));
        self.widget_bands_key = u64::MAX;
        self.base.request_layout();
        self.base.request_redraw();
        true
    }

    /// Mounts an already-mounted control as a toolbar item (RW-2).
    ///
    /// The id must be unique across both hosted lists. The control is placed by its id through
    /// [`crate::set_widget_geometry`] and painted by the tree painter; the toolbar does not take
    /// ownership of it. Returns `false` for an empty or duplicate id, or for an id that is not
    /// mounted.
    pub fn add_widget_item(&mut self, id: impl Into<String>, widget: ObjectId) -> bool {
        let id = id.into();
        if id.is_empty()
            || self.widget_items.iter().any(|item| item.id == id)
            || self.widget_id_items.iter().any(|item| item.id == id)
            || !crate::widget::runtime::is_mounted(widget)
        {
            return false;
        }
        self.widget_id_items.push(ToolBarIdItem { id: id.clone(), widget });
        self.widget_bands.push((id, Rect::default()));
        self.widget_bands_key = u64::MAX;
        self.base.request_layout();
        self.base.request_redraw();
        true
    }

    /// Removes the hosted widget `id`, returning it to the caller.
    pub fn remove_widget(&mut self, id: &str) -> Option<Box<dyn Widget>> {
        let index = self.widget_items.iter().position(|item| item.id == id)?;
        let removed = self.widget_items.remove(index);
        self.widget_bands.retain(|(band_id, _)| band_id != id);
        self.base.request_layout();
        self.base.request_redraw();
        Some(removed.widget)
    }

    /// The hosted widget `id`.
    pub fn widget_item(&self, id: &str) -> Option<&dyn Widget> {
        self.widget_items.iter().find(|item| item.id == id).map(ToolBarWidgetItem::widget)
    }

    /// The id of the control mounted as item `id` through [`Self::add_widget_item`].
    pub fn widget_id(&self, id: &str) -> Option<ObjectId> {
        self.widget_id_items.iter().find(|item| item.id == id).map(ToolBarIdItem::widget_id)
    }

    /// Removes the id-backed item `id`, returning the control's id.
    pub fn remove_widget_item(&mut self, id: &str) -> Option<ObjectId> {
        let index = self.widget_id_items.iter().position(|item| item.id == id)?;
        let removed = self.widget_id_items.remove(index);
        self.widget_bands.retain(|(band_id, _)| band_id != id);
        self.widget_bands_key = u64::MAX;
        self.base.request_layout();
        self.base.request_redraw();
        Some(removed.widget)
    }

    /// The hosted widget `id` mutably.
    pub fn widget_item_mut(&mut self, id: &str) -> Option<&mut dyn Widget> {
        self.widget_items.iter_mut().find(|item| item.id == id).map(ToolBarWidgetItem::widget_mut)
    }

    /// The box the hosted widget `id` occupied on the last paint.
    pub fn widget_band(&self, id: &str) -> Option<Rect> {
        self.widget_bands.iter().find(|(band_id, _)| band_id == id).map(|(_, band)| *band)
    }

    /// Registers the item under the pointer with the tooltip pipeline.
    ///
    /// The text is read through [`WidgetProperties::get`] on an item adapter, which is the one
    /// text source the issue names; an item with an empty hint leaves the pipeline instead of
    /// registering an empty bubble.
    fn sync_hover_tooltip(&mut self) {
        let Some(index) = self.hovered_index else {
            if self.tooltip_source.take().is_some() {
                self.tooltips.note_leave();
            }
            return;
        };
        let Some(item) = self.items.get(index) else {
            if self.tooltip_source.take().is_some() {
                self.tooltips.note_leave();
            }
            return;
        };
        let text = ItemTooltipSource { item }.get("tooltip").ok().and_then(|value| match value {
            CapabilityValue::String(text) if !text.is_empty() => Some(text),
            _ => None,
        });
        match text {
            Some(text) => {
                let id = child_hover_id(self.base.id(), index);
                self.tooltips.register(id, text);
                self.tooltips.note_hover(id);
                self.tooltip_source = Some(id);
            }
            None => {
                if self.tooltip_source.take().is_some() {
                    self.tooltips.note_leave();
                }
            }
        }
    }

    /// Whether a tooltip is still waiting for its delay (or is visible).
    fn tooltip_owes_frames(&self) -> bool {
        self.tooltip_source.is_some() || self.tooltips.tooltip().is_some()
    }
    /// Sets the layout direction and repaints.
    ///
    /// Emits `orientation_changed` with `true` for horizontal, and only when the
    /// value actually changes.
    pub fn set_orientation(&mut self, o: ToolBarOrientation) {
        let changed = self.orientation != o;
        self.orientation = o;
        if changed {
            self.orientation_changed.emit(o == ToolBarOrientation::Horizontal);
        }
        self.base.request_redraw();
    }
    /// Assigns a typed icon source to the item at `index` and requests a redraw.
    ///
    /// A typed source paints through `paint_icon` and takes precedence over the item's legacy
    /// text glyph (M-07); an out-of-range index is ignored.
    pub fn set_item_icon_source(&mut self, index: usize, source: Option<IconSource>) {
        let Some(item) = self.items.get_mut(index) else {
            return;
        };
        item.set_icon_source(source);
        self.base.request_redraw();
    }

    /// Sets the icon size in **pixels** and repaints.
    ///
    /// Values below 8 are raised to 8, which is the smallest size at which an
    /// item remains clickable rather than collapsing to a sliver.
    pub fn set_icon_size(&mut self, size: f32) {
        let size = size.max(8.0);
        if self.icon_size == size {
            return;
        }
        self.icon_size = size;
        self.clamp_overflow();
        self.base.request_redraw();
    }
    /// Allows or forbids dragging the toolbar; repaints either way.
    pub fn set_movable(&mut self, v: bool) {
        if self.movable == v {
            return;
        }
        self.movable = v;
        if !v {
            // A drag that loses its permission must end rather than continue with the old
            // anchor: the next move would otherwise keep moving a toolbar the host has just
            // pinned in place.
            self.drag_state = None;
            self.drag_dock_band = None;
        }
        self.base.request_redraw();
    }
    /// Allows or forbids tearing the toolbar off; repaints either way.
    ///
    /// Forbidding it also docks a currently-floating toolbar, so the permission and
    /// the state cannot disagree.
    pub fn set_floatable(&mut self, v: bool) {
        if self.floatable == v {
            return;
        }
        self.floatable = v;
        if !v {
            // Docking through the setter keeps `top_level_changed` truthful: the
            // state really did change, and a host tracking it must hear about it.
            self.set_top_level(false);
        }
        self.base.request_redraw();
    }
    /// Whether the toolbar is currently shown.
    pub fn is_visible(&self) -> bool {
        self.base.is_visible()
    }
    /// Shows or hides the toolbar and repaints.
    ///
    /// Emits `visibility_changed`, and only on a real change: a caller using the
    /// signal to relayout a surrounding window must not do that work for a write
    /// that changed nothing.
    ///
    /// This is the wrapper that makes the signal reachable. `BaseWidget` owns the
    /// flag and knows nothing about toolbar signals, so without this method
    /// `visibility_changed` could only be emitted from inside `BaseWidget` — where
    /// the signal does not exist.
    pub fn set_visible(&mut self, visible: bool) {
        if self.base.is_visible() == visible {
            return;
        }
        if visible {
            self.base.show();
        } else {
            self.base.hide();
        }
        self.base.request_redraw();
        self.visibility_changed.emit(visible);
    }
    /// Whether the toolbar is currently docked into a window (`false`) or hosted in
    /// its own top-level window (`true`).
    ///
    /// This is the toolbar's own state, not a `BaseWidget` flag: whether a control
    /// has been torn off into a separate window is a toolbar concept, and inventing
    /// a base-level flag for it would put a toolbar-only idea in every control.
    pub fn is_top_level(&self) -> bool {
        self.top_level
    }
    /// Moves the toolbar between docked and floating, and repaints.
    ///
    /// Emits `top_level_changed`, and only on a real change. As with
    /// [`Self::set_visible`], this exists so the signal has an emitter at all:
    /// `is_floatable` records the *permission* to float, which is a different
    /// question from whether the toolbar *is* floating, and only the latter is what
    /// the signal reports.
    ///
    /// Returns `false` without emitting when the toolbar is not floatable, so a
    /// caller cannot float a toolbar the host forbade. The refusal is silent in the
    /// signal stream but visible in the return value, which is where a caller can
    /// act on it.
    pub fn set_top_level(&mut self, top_level: bool) -> bool {
        if top_level && !self.floatable {
            return false;
        }
        if self.top_level == top_level {
            return false;
        }
        self.top_level = top_level;
        self.base.request_redraw();
        self.top_level_changed.emit(top_level);
        // The float state is the fact a host needs to re-flow its window around this strip;
        // `top_level_changed` already reports it, and `float_changed` is the host-facing name
        // for the same change. Emitting both keeps a listener from having to know which one
        // this control happens to expose.
        self.float_changed.emit(top_level);
        true
    }
    /// Appends an action item and returns its index in [`ToolBar::items`].
    ///
    /// `id` is what a later `action_triggered` carries and `text` is the visible
    /// label. The item starts enabled and unchecked. The returned index is the
    /// item's position, so removing items later invalidates it.
    ///
    /// Repaints: the strip is painted from the item list this grows.
    pub fn add_action(&mut self, id: impl Into<String>, text: impl Into<String>) -> usize {
        let idx = self.items.len();
        self.items.push(ToolBarItem::new(id, text));
        self.action_links.push(None);
        self.clamp_overflow();
        self.base.request_redraw();
        idx
    }

    /// Appends a button that presents a live [`Action`] and returns its index.
    ///
    /// The item mirrors the action's label, id, enabled/checkable/checked state, tooltip and
    /// icon text. The link is live in both directions the two models can observe: the action's
    /// `changed` notification repaints this strip, and pressing the item triggers the action's
    /// command (so listeners on the source action hear it).
    pub fn add_action_ref(&mut self, action: &Action) -> usize {
        let index = self.items.len();
        let item = tool_bar_item_from_action(action);
        let link = self.action_link(action);
        self.items.push(item);
        self.action_links.push(Some(link));
        self.clamp_overflow();
        self.base.request_redraw();
        index
    }

    /// Inserts a button for `action` at `index` and returns where it landed.
    ///
    /// An index past the end appends. The link is the same one [`Self::add_action_ref`]
    /// installs.
    pub fn insert_action(&mut self, index: usize, action: &Action) -> usize {
        let index = index.min(self.items.len());
        let item = tool_bar_item_from_action(action);
        let link = self.action_link(action);
        self.items.insert(index, item);
        self.action_links.insert(index, Some(link));
        self.shift_hovered_after_insert(index);
        self.clamp_overflow();
        self.base.request_redraw();
        index
    }

    /// Removes the first item linked to `action_id` and returns whether one was removed.
    ///
    /// `action_id` is the item id a later `action_triggered` would carry — the action's
    /// command id when [`Self::add_action_ref`] built it. A separator or line break is never
    /// matched, even though both have an empty id.
    pub fn remove_action(&mut self, action_id: &str) -> bool {
        let position = self.items.iter().position(|item| {
            item.id() == action_id && !item.is_separator() && !item.is_line_break()
        });
        match position {
            Some(index) => self.remove_item(index).is_some(),
            None => false,
        }
    }

    /// Inserts a pre-built item at `index` and returns where it landed.
    ///
    /// A past-the-end index appends. The inserted item has no action link.
    pub fn insert_item(&mut self, index: usize, item: ToolBarItem) -> usize {
        let index = index.min(self.items.len());
        self.items.insert(index, item);
        self.action_links.insert(index, None);
        self.shift_hovered_after_insert(index);
        self.clamp_overflow();
        self.base.request_redraw();
        index
    }

    /// Removes the item at `index`, returning it when the index was in range.
    pub fn remove_item(&mut self, index: usize) -> Option<ToolBarItem> {
        if index >= self.items.len() {
            return None;
        }
        let removed = self.items.remove(index);
        if index < self.action_links.len() {
            self.action_links.remove(index);
        }
        self.hovered_index = match self.hovered_index {
            Some(at) if at == index => None,
            Some(at) if at > index => Some(at - 1),
            other => other,
        };
        if self.overflow_offset > index {
            self.overflow_offset -= 1;
        }
        self.clamp_overflow();
        self.base.request_redraw();
        Some(removed)
    }

    /// Appends a line-break marker.
    ///
    /// Items after the break start a new row on a horizontal strip (a new column on a
    /// vertical one). A toolbar with no break lays out exactly as before.
    pub fn add_tool_bar_break(&mut self) {
        self.items.push(ToolBarItem::line_break());
        self.action_links.push(None);
        self.clamp_overflow();
        self.base.request_redraw();
    }

    /// Serializes the toolbar's item and layout state to a stable byte sequence.
    ///
    /// The format is versioned (`RWTS`, version 1) and length-prefixed, so a restored state
    /// cannot read past its buffer. Action links are not serialized: they are live signal
    /// connections, and re-creating them is the host's decision when it re-registers actions.
    pub fn save_state(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RWTS");
        out.push(1);
        out.push(match self.orientation {
            ToolBarOrientation::Horizontal => 0,
            ToolBarOrientation::Vertical => 1,
        });
        out.extend_from_slice(&self.icon_size.to_bits().to_le_bytes());
        out.push(self.movable as u8);
        out.push(self.floatable as u8);
        out.push(self.top_level as u8);
        out.push(self.editable as u8);
        out.push(match self.button_style {
            ToolBarButtonStyle::TextOnly => 0,
            ToolBarButtonStyle::IconOnly => 1,
            ToolBarButtonStyle::TextBesideIcon => 2,
            ToolBarButtonStyle::TextUnderIcon => 3,
        });
        out.extend_from_slice(&(self.overflow_offset as u32).to_le_bytes());
        out.extend_from_slice(&(self.items.len() as u32).to_le_bytes());
        for item in &self.items {
            let mut flags = 0u8;
            if item.is_checkable() {
                flags |= 1;
            }
            if item.is_checked() {
                flags |= 2;
            }
            if item.is_enabled() {
                flags |= 4;
            }
            if item.is_separator() {
                flags |= 8;
            }
            if item.is_line_break() {
                flags |= 16;
            }
            out.push(flags);
            write_state_string(&mut out, item.id());
            write_state_string(&mut out, item.text());
            write_state_string(&mut out, item.tooltip());
            match item.icon() {
                Some(icon) => {
                    out.push(1);
                    write_state_string(&mut out, icon);
                }
                None => out.push(0),
            }
            match item.icon_size() {
                Some(size) => {
                    out.push(1);
                    out.extend_from_slice(&size.to_le_bytes());
                }
                None => out.push(0),
            }
        }
        out
    }

    /// Restores a state written by [`Self::save_state`].
    ///
    /// Returns `false`, leaving the toolbar untouched, when the buffer is not this format: a
    /// truncated or foreign blob must not half-apply. Action links are cleared because their
    /// signal connections cannot be rebuilt from bytes.
    pub fn restore_state(&mut self, state: &[u8]) -> bool {
        let Some(rest) = state.strip_prefix(b"RWTS") else {
            return false;
        };
        let mut reader = StateReader::new(rest);
        let Some(version) = reader.u8() else { return false };
        if version != 1 {
            return false;
        }
        let Some(orientation) = reader.u8() else { return false };
        let Some(icon_bits) = reader.u32() else { return false };
        let Some(movable) = reader.u8() else { return false };
        let Some(floatable) = reader.u8() else { return false };
        let Some(top_level) = reader.u8() else { return false };
        let Some(editable) = reader.u8() else { return false };
        let Some(style) = reader.u8() else { return false };
        let Some(overflow) = reader.u32() else { return false };
        let Some(count) = reader.u32() else { return false };

        let orientation = match orientation {
            0 => ToolBarOrientation::Horizontal,
            1 => ToolBarOrientation::Vertical,
            _ => return false,
        };
        let button_style = match style {
            0 => ToolBarButtonStyle::TextOnly,
            1 => ToolBarButtonStyle::IconOnly,
            2 => ToolBarButtonStyle::TextBesideIcon,
            3 => ToolBarButtonStyle::TextUnderIcon,
            _ => return false,
        };

        // Each item needs at least 15 bytes (flags, three empty length-prefixed strings and
        // the two presence bytes). Refusing an impossible count keeps a hostile blob from
        // requesting a multi-gigabyte allocation before the first truncation is noticed.
        if count as usize > reader.remaining() / 15 {
            return false;
        }
        let mut items = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let Some(flags) = reader.u8() else { return false };
            let Some(id) = reader.string() else { return false };
            let Some(text) = reader.string() else { return false };
            let Some(tooltip) = reader.string() else { return false };
            let Some(has_icon) = reader.u8() else { return false };
            let icon = if has_icon == 1 {
                let Some(icon) = reader.string() else { return false };
                Some(icon)
            } else if has_icon == 0 {
                None
            } else {
                return false;
            };
            let Some(has_size) = reader.u8() else { return false };
            let icon_size = if has_size == 1 {
                let Some(size) = reader.u32() else { return false };
                Some(size)
            } else if has_size == 0 {
                None
            } else {
                return false;
            };
            let mut item = ToolBarItem::new(id, text);
            item.set_tooltip(tooltip);
            item.set_icon(icon);
            item.set_icon_size(icon_size);
            item.set_checkable(flags & 1 != 0);
            item.set_checked(flags & 2 != 0);
            item.set_enabled(flags & 4 != 0);
            item.set_separator(flags & 8 != 0);
            item.line_break = flags & 16 != 0;
            items.push(item);
        }
        if !reader.is_empty() {
            return false;
        }

        self.orientation = orientation;
        self.icon_size = f32::from_bits(icon_bits).max(8.0);
        self.movable = movable != 0;
        self.floatable = floatable != 0;
        self.top_level = top_level != 0;
        self.editable = editable != 0;
        self.button_style = button_style;
        self.items = items;
        self.action_links = core::iter::repeat_with(|| None).take(self.items.len()).collect();
        self.overflow_offset = overflow as usize;
        self.hovered_index = None;
        self.drag_state = None;
        self.drag_dock_band = None;
        self.clamp_overflow();
        self.base.request_redraw();
        true
    }

    /// Builds the signal link for one action.
    fn action_link(&self, action: &Action) -> ActionLink {
        let redraw = self.base.redraw_requested_signal().clone();
        let changed = action.changed.connect(move || redraw.emit());
        ActionLink {
            command: action.cmd().clone(),
            triggered: action.triggered.clone(),
            _changed: changed,
        }
    }

    /// Keeps the highlight on the same item after an insertion before it.
    fn shift_hovered_after_insert(&mut self, index: usize) {
        if let Some(hovered) = self.hovered_index {
            if hovered >= index {
                self.hovered_index = Some(hovered + 1);
            }
        }
        if index < self.overflow_offset {
            self.overflow_offset += 1;
        }
    }

    /// Appends an item resolved from the action registry.
    ///
    /// The action id becomes the item id, so [`ToolBar::action_triggered`] carries the command
    /// id a host can pass straight to `ActionManager::trigger_action`. Label and state are read
    /// from the registry, which makes the toolbar a view of the commands rather than a second
    /// declaration of them. Returns `None` for an unknown id.
    ///
    /// The item is a request, not a second trigger: pressing it reports the id and does **not**
    /// run the command itself, so a host that forwards the reported id runs it exactly once.
    /// [`Self::add_action_ref`] is the other half of the same rule — an item built from a widget
    /// [`Action`] does fire that action, because there is no registry behind it to route to.
    pub fn add_action_from_manager(
        &mut self,
        manager: &mut crate::action::ActionManager,
        action_id: &str,
    ) -> Option<usize> {
        let definition = manager.action_definition(action_id)?;
        // A toolbar item that was not recorded as a host would leave `bindings_for_host`
        // disagreeing with what the strip shows, so resolution and binding happen together.
        if !manager.bind_action_to_toolbar(definition.id.clone(), self.base.id()) {
            return None;
        }
        let action_id = definition.id.clone();
        let index = self.add_action(definition.id, definition.text);
        if let Some(item) = self.items.get_mut(index) {
            item.set_enabled(definition.enabled);
            item.set_checkable(definition.checkable);
            if definition.checkable {
                item.set_checked(definition.checked);
            }
        }
        if let Some(state) = manager.watch_action(&action_id) {
            self.live_actions.push((action_id, state));
        }
        Some(index)
    }

    /// The live state cell for `action_id`, if this bar has an item linked to it.
    pub fn live_action_state(&self, action_id: &str) -> Option<crate::action::ActionLiveState> {
        self.live_actions
            .iter()
            .find(|(id, _)| id == action_id)
            .map(|(_, state)| lock(state).clone())
    }

    /// Applies registry state to every linked item.
    ///
    /// The label is read from the registry row and the flags from the live cell when present, so
    /// a state change observed through the action's signals is what the strip shows; the registry
    /// is the fallback for an item that has no cell (for example one restored from
    /// `restore_state`). A label has no change signal, so the cell can only hold the text it was
    /// subscribed with — reading it there would make a rename invisible.
    pub fn refresh_action_states(&mut self, manager: &crate::action::ActionManager) {
        let mut changed = false;
        for item in &mut self.items {
            let action_id = String::from(item.id());
            let Some(definition) = manager.action_definition(&action_id) else {
                continue;
            };
            let live = self
                .live_actions
                .iter()
                .find(|(id, _)| id == &action_id)
                .map(|(_, state)| lock(state).clone());
            let (enabled, checkable, checked) = match live {
                Some(state) => (state.enabled, state.checkable, state.checked),
                None => (definition.enabled, definition.checkable, definition.checked),
            };
            let text = definition.text;
            if item.text() != text {
                item.set_text(text);
                changed = true;
            }
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
                changed = true;
            }
            if item.is_checkable() != checkable {
                item.set_checkable(checkable);
                changed = true;
            }
            if checkable && item.is_checked() != checked {
                item.set_checked(checked);
                changed = true;
            }
        }
        if changed {
            self.base.request_redraw();
        }
    }
    /// Appends a visual divider.
    ///
    /// Unlike [`ToolBar::add_action`] this returns nothing, so a caller that
    /// needs the separator's index must read `items().len() - 1`.
    ///
    /// Repaints, for the same reason as [`ToolBar::add_action`].
    pub fn add_separator(&mut self) {
        self.items.push(ToolBarItem::separator());
        self.action_links.push(None);
        self.clamp_overflow();
        self.base.request_redraw();
    }
    /// Removes every item, including separators. Invalidates all previously
    /// returned indices.
    ///
    /// Repaints: an empty strip is a visible change.
    pub fn clear(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.items.clear();
        self.action_links.clear();
        self.overflow_offset = 0;
        self.close_overflow_popup();
        self.base.request_redraw();
    }
    /// Enables or disables the item at `index`, and repaints.
    ///
    /// An out-of-range index is ignored rather than treated as an error; read
    /// [`ToolBar::item_enabled`] afterwards to confirm the change took effect.
    pub fn set_item_enabled(&mut self, index: usize, enabled: bool) {
        if let Some(item) = self.items.get_mut(index) {
            item.set_enabled(enabled);
        }
        // M2-01: a disabled item must not keep the hover highlight it had when it was enabled —
        // the pointer does not have to move for the state to change, so waiting for the next
        // `MouseMove` left a "clickable" ring around a control that ignores presses.
        if !enabled && self.hovered_index == Some(index) {
            self.hovered_index = None;
        }
        self.base.request_redraw();
    }
    /// Returns enabled state for item at index.
    ///
    /// `None` when `index` is out of range — which is how a caller notices that
    /// [`ToolBar::set_item_enabled`] silently ignored its index.
    pub fn item_enabled(&self, index: usize) -> Option<bool> {
        self.items.get(index).map(|item| item.is_enabled())
    }
    /// Sets the checked state of the item at `index`, and repaints.
    ///
    /// Only takes effect on a checkable item; on any other item the call does
    /// nothing, silently. An out-of-range index is likewise ignored.
    pub fn set_item_checked(&mut self, index: usize, checked: bool) {
        if let Some(item) = self.items.get_mut(index) {
            if item.is_checkable() {
                item.set_checked(checked);
            }
        }
        self.base.request_redraw();
    }
    /// Returns checked state for item at index.
    ///
    /// `None` when `index` is out of range. For a non-checkable item this
    /// returns `Some(false)` (or whatever was set directly on the item) rather
    /// than `None`, so it does not tell the caller whether the item is togglable
    /// — check `items()[index].is_checkable()` for that.
    pub fn item_checked(&self, index: usize) -> Option<bool> {
        self.items.get(index).map(|item| item.is_checked())
    }

    /// Replaces the label of the item at `index`, returning whether the index existed.
    ///
    /// This is the targeted form of “relabel one item”, which used to require `clear` followed by
    /// re-inserting every item in order (feedback C-5). The action id, checked state, icon, link
    /// and hover/overflow bookkeeping are untouched, so an i18n reload changes only the text. The
    /// strip repaints because the label is part of what it paints.
    pub fn set_item_text(&mut self, index: usize, text: impl Into<String>) -> bool {
        let Some(item) = self.items.get_mut(index) else {
            return false;
        };
        item.set_text(text);
        self.base.request_redraw();
        true
    }

    /// The item at `index`, mutably, for a caller that needs a field no setter covers.
    ///
    /// The reference is deliberately raw: the borrow is still alive when this method returns, so
    /// the strip cannot request a repaint on the caller's behalf. A caller whose change is visible
    /// calls [`Widget::base_mut`] then `request_redraw`, or prefers [`ToolBar::set_item_text`],
    /// [`ToolBar::set_item_enabled`] or [`ToolBar::set_item_checked`] when one of them names the
    /// field.
    pub fn item_mut(&mut self, index: usize) -> Option<&mut ToolBarItem> {
        self.items.get_mut(index)
    }

    /// The docking areas this toolbar accepts.
    pub fn allowed_areas(&self) -> &[ToolBarArea] {
        &self.allowed_areas
    }

    /// Restricts the docking areas.
    ///
    /// An empty list means "no docking allowed", which is a legitimate configuration for
    /// a floating-only palette. The list keeps the order the caller gave it, so a dock
    /// menu can present the host's preference order rather than a fixed one.
    pub fn set_allowed_areas(&mut self, areas: impl IntoIterator<Item = ToolBarArea>) {
        let next: Vec<ToolBarArea> = areas.into_iter().collect();
        if self.allowed_areas == next {
            return;
        }
        self.allowed_areas = next;
        self.base.request_redraw();
    }

    /// Whether `area` is among the accepted docking areas.
    pub fn allows_area(&self, area: ToolBarArea) -> bool {
        self.allowed_areas.contains(&area)
    }

    /// How each item arranges its icon and label.
    pub fn button_style(&self) -> ToolBarButtonStyle {
        self.button_style
    }

    /// Changes the item presentation. [`ToolBarButtonStyle::TextOnly`] is the default and
    /// paints exactly what the toolbar painted before this option existed.
    pub fn set_button_style(&mut self, style: ToolBarButtonStyle) {
        if self.button_style == style {
            return;
        }
        self.button_style = style;
        self.base.request_redraw();
    }

    /// The first item painted when the items overflow the strip.
    pub fn overflow_offset(&self) -> usize {
        self.overflow_offset
    }

    /// Whether some items are outside the strip's width.
    pub fn is_overflowing(&self) -> bool {
        !self.collapsed && self.visible_capacity_with(0) < self.items.len()
    }

    /// Whether the strip is collapsed to its chrome.
    pub fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    /// Collapses or expands the item row.
    ///
    /// A double-click on the drag grip calls this; a host may also drive it. The
    /// default is expanded, so a toolbar that never asks paints and hit-tests
    /// exactly as it did before (M-016).
    pub fn set_collapsed(&mut self, collapsed: bool) {
        if self.collapsed == collapsed {
            return;
        }
        self.collapsed = collapsed;
        self.close_overflow_popup();
        self.reorder_state = None;
        self.hovered_index = None;
        self.base.request_redraw();
    }

    /// Whether the customize affordance is painted.
    pub fn is_editable(&self) -> bool {
        self.editable
    }

    /// Shows or hides the customize affordance. It is off by default, so the default
    /// strip has no extra target.
    pub fn set_editable(&mut self, editable: bool) {
        if self.editable == editable {
            return;
        }
        self.editable = editable;
        self.base.request_redraw();
    }

    /// How many leading items fit when `extra` more pixels are reserved at the end.
    fn visible_capacity_with(&self, extra: u32) -> usize {
        if self.items.is_empty() {
            return 0;
        }
        let band = self.band_rect();
        let horizontal = self.orientation == ToolBarOrientation::Horizontal;
        let main_len = if horizontal { band.width } else { band.height };
        let inset = dimensions::TOOLBAR_ITEM_INSET * 2;
        let mut available = main_len.saturating_sub(inset) as i32;
        let fixed = if self.movable { TOOLBAR_DRAG_GRIP_WIDTH } else { 0 }
            + if self.editable { 20 } else { 0 }
            + extra;
        available -= fixed as i32;
        let mut used = 0i32;
        let mut count = 0usize;
        for item in &self.items {
            let step = if item.is_line_break() {
                0
            } else if item.is_separator() {
                dimensions::TOOLBAR_SPACING
            } else {
                item.icon_size().unwrap_or(self.icon_size as u32) + dimensions::TOOLBAR_SPACING
            } as i32;
            if used + step > available && count > 0 {
                break;
            }
            used += step;
            count += 1;
        }
        count.max(1)
    }

    /// The capacity the strip paints at, accounting for its own overflow button.
    fn effective_capacity(&self) -> usize {
        let plain = self.visible_capacity_with(0);
        if plain < self.items.len() {
            self.visible_capacity_with(20)
        } else {
            plain
        }
    }

    /// Keeps the overflow offset inside the list after a mutation.
    ///
    /// Every caller is an item mutation (or a relayout), and an open popup stores source
    /// indices that such a mutation invalidates: row 0 that named item 8 would name a
    /// different command afterwards. Closing here is the one rule every mutation shares.
    fn clamp_overflow(&mut self) {
        let capacity = self.effective_capacity();
        let max_offset = self.items.len().saturating_sub(capacity);
        self.overflow_offset = self.overflow_offset.min(max_offset);
        self.close_overflow_popup();
    }

    /// The overflow button's box, or `None` when everything fits.
    fn overflow_button_rect(&self) -> Option<Rect> {
        if self.collapsed || !self.is_overflowing() {
            return None;
        }
        let band = self.band_rect();
        match self.orientation {
            ToolBarOrientation::Horizontal => {
                let grip = if self.movable { TOOLBAR_DRAG_GRIP_WIDTH } else { 0 };
                let right = band.x + band.width as i32 - grip as i32 - 20;
                Some(Rect::new(right, band.y, 20, band.height))
            }
            ToolBarOrientation::Vertical => {
                let grip = if self.movable { TOOLBAR_DRAG_GRIP_WIDTH } else { 0 };
                let bottom = band.y + band.height as i32 - grip as i32 - 20;
                Some(Rect::new(band.x, bottom, band.width, 20))
            }
        }
    }

    /// The item indices the chevron popup lists: every row the strip is not showing.
    ///
    /// This is the complement of the wheel's window, so an item hidden on either
    /// side of a scrolled strip is reachable from the popup rather than being
    /// stranded (M-015).
    fn overflow_menu_indices(&self) -> Vec<usize> {
        let len = self.items.len();
        if len == 0 {
            return Vec::new();
        }
        let capacity = self.effective_capacity();
        let start = self.overflow_offset.min(len);
        let end = start.saturating_add(capacity).min(len);
        (0..len)
            .filter(|index| {
                (*index < start || *index >= end) && !self.items[*index].is_line_break()
            })
            .collect()
    }

    /// Builds the menu rows and typed icon index for the overflow popup.
    ///
    /// Reusing [`MenuItem`] and [`draw_menu_panel`] means the popup is the same
    /// menu chain the other controls paint, not a fourth row painter (M-015).
    fn overflow_menu_rows(&self, indices: &[usize]) -> (Vec<MenuItem>, Vec<(u64, IconSource)>) {
        let mut rows = Vec::with_capacity(indices.len());
        let mut icons = Vec::new();
        for &index in indices {
            let Some(item) = self.items.get(index) else { continue };
            let id = index as u64;
            let mut row = MenuItem::new(id, item.text());
            row.enabled = item.is_enabled();
            row.checked = item.is_checked();
            row.separator = item.is_separator();
            if let Some(icon) = item.icon() {
                row.icon = Some(String::from(icon));
            }
            if let Some(source) = item.icon_source() {
                icons.push((id, source));
            }
            row.action_id = Some(String::from(item.id()));
            rows.push(row);
        }
        (rows, icons)
    }

    /// The box an overflow popup would occupy, clamped to the strip and the display.
    fn overflow_popup_rect(&self, count: usize) -> Option<Rect> {
        let anchor = self.overflow_button_rect()?;
        let mut rect = menu_panel_rect(anchor, count);
        let band = self.band_rect();
        let right = band.x + band.width as i32;
        if rect.x + rect.width as i32 > right {
            rect.x = (right - rect.width as i32).max(band.x);
        }
        // The panel drops below the strip. A display-aware bound keeps it on screen
        // when the source work area is taller than the old hardcoded limits; a host
        // with no display keeps the unbounded placement.
        if let Some(area) = Self::surface_work_area() {
            let bottom = area.y + area.height as i32;
            if rect.y + rect.height as i32 > bottom {
                rect.y = (bottom - rect.height as i32).max(area.y);
            }
        }
        Some(rect)
    }

    /// The primary display's work area, or `None` on a host that reports no display.
    fn surface_work_area() -> Option<Rect> {
        let displays = crate::platform::platform_facts().displays();
        displays
            .iter()
            .find(|display| display.is_primary)
            .or_else(|| displays.first())
            .map(|display| display.work_area)
            .filter(|area| area.width > 0 && area.height > 0)
    }

    /// Opens the overflow popup, replacing any popup already open.
    fn open_overflow_popup(&mut self) {
        let indices = self.overflow_menu_indices();
        let Some(rect) = self.overflow_popup_rect(indices.len()) else {
            return;
        };
        if indices.is_empty() {
            return;
        }
        let (rows, icons) = self.overflow_menu_rows(&indices);
        self.overflow_popup = Some(OverflowPopup { indices, rect, hovered: None, rows, icons });
        #[cfg(not(alloc_frugal))]
        crate::widget::runtime::set_popup_grab(self.id());
        self.base.request_redraw();
    }

    /// Closes the overflow popup, if one is open.
    fn close_overflow_popup(&mut self) -> bool {
        let open = self.overflow_popup.take().is_some();
        if open {
            #[cfg(not(alloc_frugal))]
            crate::widget::runtime::clear_popup_grab_for(self.id());
            self.base.request_redraw();
        }
        open
    }

    /// The source item index under `pos` in the open popup, if any.
    fn overflow_popup_item_at(&self, pos: Point) -> Option<usize> {
        let popup = self.overflow_popup.as_ref()?;
        if !popup.rect.contains_point(pos) {
            return None;
        }
        let row = ((pos.y - popup.rect.y) / menu_item_rect(popup.rect, 0).height as i32) as usize;
        popup.indices.get(row).copied()
    }

    /// The customize button's box, or `None` when the strip is not editable.
    fn customize_button_rect(&self) -> Option<Rect> {
        if !self.editable || self.collapsed {
            return None;
        }
        let band = self.band_rect();
        let overflow = self.is_overflowing() as u32 * 20;
        let grip = if self.movable { TOOLBAR_DRAG_GRIP_WIDTH } else { 0 };
        match self.orientation {
            ToolBarOrientation::Horizontal => {
                let right = band.x + band.width as i32 - grip as i32 - overflow as i32 - 20;
                Some(Rect::new(right, band.y, 20, band.height))
            }
            ToolBarOrientation::Vertical => {
                let bottom = band.y + band.height as i32 - grip as i32 - overflow as i32 - 20;
                Some(Rect::new(band.x, bottom, band.width, 20))
            }
        }
    }

    /// The strip the control actually paints: a full-width band
    /// [`dimensions::TOOLBAR_HEIGHT`] tall, centred in the area the control was given.
    ///
    /// # Why the strip is not the control's rectangle
    ///
    /// A toolbar is a **row of items of a fixed height**; it is not a panel. Painting
    /// `geometry()` made the 240x120 census cell a 120 px-tall strip — a slab four times the
    /// height of the control's own `size_hint`, which is a rectangle shaped like a toolbar
    /// rather than a toolbar. [`ControlMetrics::full_width_band`] keeps the full width (a
    /// toolbar *is* as wide as its window) and takes the strip's own height, so the ink and
    /// the reported size agree. This one band is what [`ToolBar::item_bands`] — and therefore
    /// the hit test — and `draw` both read.
    fn band_rect(&self) -> Rect {
        ControlMetrics::full_width_band(self.geometry(), dimensions::TOOLBAR_HEIGHT)
    }

    /// The drag grip: a [`TOOLBAR_DRAG_GRIP_WIDTH`]-wide strip at the band's trailing end.
    ///
    /// # Why the grip is derived from the band, not from the control's rectangle
    ///
    /// The band is what is painted and what every item box is measured against (see
    /// [`Self::band_rect`]). Deriving the grip from anything else would put the affordance in
    /// a place the strip does not cover on a short control, or leave it floating below a tall
    /// one. The trailing end follows the orientation: the right edge of a horizontal strip,
    /// the bottom edge of a vertical one.
    fn drag_band(&self) -> Rect {
        let band = self.band_rect();
        match self.orientation {
            ToolBarOrientation::Horizontal => {
                let width = TOOLBAR_DRAG_GRIP_WIDTH.min(band.width);
                Rect::new(band.x + band.width as i32 - width as i32, band.y, width, band.height)
            }
            ToolBarOrientation::Vertical => {
                let height = TOOLBAR_DRAG_GRIP_WIDTH.min(band.height);
                Rect::new(band.x, band.y + band.height as i32 - height as i32, band.width, height)
            }
        }
    }

    /// Ends an in-flight drag, floating the toolbar when it was released away from its dock.
    fn finish_drag(&mut self, pos: Point) {
        self.drag_state = None;
        let Some(dock_band) = self.drag_dock_band.take() else {
            return;
        };
        // "Out of the dock band" is the release point, not the moved rectangle: the control
        // follows the pointer, so its own band always sits under the release. The band captured
        // at press is the fixed reference that makes the phrase meaningful.
        if self.floatable && !dock_band.contains_point(pos) {
            let _ = self.set_top_level(true);
        }
    }

    /// Every item's box, placed by the one advance every item shares.
    ///
    /// # Why this is arithmetic rather than a layout pass
    ///
    /// A toolbar item has no intrinsic size to negotiate: a button is `icon_size + spacing` along
    /// the strip, a separator is `spacing`, and the cross axis is the band inset at both ends. The
    /// previous form built a `CompositeBuilder`, a `FlexLayout`, and a temporary `label` widget per
    /// item on **every** call — and this method is called by the hit test and by `draw`, so a
    /// 40-item toolbar created 40 widgets and ran a full layout pass per pointer event and per
    /// frame. The boxes are the same ones the layout produced (the tests below pin the relation),
    /// so computing them directly removes the work without changing a pixel.
    ///
    /// The callers read this list once per pass: `draw` and `hit_item` each walk it in place
    /// rather than asking a per-index helper, which used to rebuild the whole list per index and
    /// made both paths O(N²) in the item count (REND-01).
    /// Lays out and paints the hosted widgets, storing their bands for event routing (MT-001).
    ///
    /// Kept out of `Draw::draw`'s body because that body holds an immutable `self.style()`
    /// borrow for its whole length, while a hosted widget needs `&mut self` to be re-geometried.
    /// Painting here is still before the action items, and the layout starts after the last
    /// visible item, so the two groups never overlap.
    fn paint_widget_items(&mut self, context: &mut RenderContext) {
        let total = self.widget_items.len() + self.widget_id_items.len();
        if self.collapsed || total == 0 {
            self.widget_bands.clear();
            return;
        }
        let rect = self.band_rect();
        let horizontal = self.orientation == ToolBarOrientation::Horizontal;
        let inset = dimensions::TOOLBAR_ITEM_INSET as i32;
        let cross = if horizontal {
            rect.height.saturating_sub(dimensions::TOOLBAR_ITEM_INSET * 2)
        } else {
            rect.width.saturating_sub(dimensions::TOOLBAR_ITEM_INSET * 2)
        }
        .max(1);
        let bands = self.item_bands();
        let mut cursor =
            if let Some(last) = bands.iter().rev().find(|band| band.width > 0 || band.height > 0) {
                if horizontal {
                    last.x + last.width as i32
                } else {
                    last.y + last.height as i32
                }
            } else if horizontal {
                rect.x
            } else {
                rect.y
            } + inset;

        // A signature of everything the band arithmetic reads, including each widget's
        // hint. `size_hint` is still called every frame; it feeds this key, so an unchanged
        // frame reuses the resident bands instead of allocating a list and cloning ids.
        let mut key = self.layout_signature().rotate_left(13) ^ (total as u64);
        for item in &self.widget_items {
            let hint = item.widget.size_hint();
            key = key.rotate_left(7) ^ (u64::from(hint.width) << 32 | u64::from(hint.height));
        }
        for item in &self.widget_id_items {
            let hint = Self::registered_item_hint(item.widget);
            key = key.rotate_left(7) ^ (u64::from(hint.width) << 32 | u64::from(hint.height));
        }
        if key == self.widget_bands_key && self.widget_bands.len() == total {
            for (index, item) in self.widget_items.iter_mut().enumerate() {
                let band = self.widget_bands[index].1;
                // The strip did not move, so a widget already in its band pays nothing for
                // having the same rectangle reasserted.
                if item.widget.base().geometry() != band {
                    item.widget.base_mut().set_geometry(band);
                }
                if let Some(drawable) = item.widget.as_draw_mut() {
                    drawable.draw(context);
                }
            }
            for (offset, item) in self.widget_id_items.iter().enumerate() {
                let band = self.widget_bands[self.widget_items.len() + offset].1;
                Self::paint_registered_item(item.widget, band, context);
            }
            return;
        }

        // Refill the resident list in place: the add/remove entries keep its ids
        // aligned with both hosted lists, so a relayout writes only the rectangles.
        if self.widget_bands.len() != total {
            self.widget_bands.clear();
            for item in &self.widget_items {
                self.widget_bands.push((item.id.clone(), Rect::default()));
            }
            for item in &self.widget_id_items {
                self.widget_bands.push((item.id.clone(), Rect::default()));
            }
        }
        for (index, item) in self.widget_items.iter_mut().enumerate() {
            let hint = item.widget.size_hint();
            let extent = if horizontal { hint.width } else { hint.height }.max(1);
            let band = if horizontal {
                Rect::new(cursor, rect.y + inset, extent, cross)
            } else {
                Rect::new(rect.x + inset, cursor, cross, extent)
            };
            if self.widget_bands[index].0 != item.id {
                self.widget_bands[index].0.clone_from(&item.id);
            }
            self.widget_bands[index].1 = band;
            if item.widget.base().geometry() != band {
                item.widget.base_mut().set_geometry(band);
            }
            if let Some(drawable) = item.widget.as_draw_mut() {
                drawable.draw(context);
            }
            cursor += extent as i32 + dimensions::TOOLBAR_SPACING as i32;
        }
        for (offset, item) in self.widget_id_items.iter().enumerate() {
            let index = self.widget_items.len() + offset;
            let hint = Self::registered_item_hint(item.widget);
            let hinted = if horizontal { hint.width } else { hint.height };
            let extent = Self::registered_item_extent(item.widget, hinted, horizontal);
            let band = if horizontal {
                Rect::new(cursor, rect.y + inset, extent, cross)
            } else {
                Rect::new(rect.x + inset, cursor, cross, extent)
            };
            if self.widget_bands[index].0 != item.id {
                self.widget_bands[index].0.clone_from(&item.id);
            }
            self.widget_bands[index].1 = band;
            Self::paint_registered_item(item.widget, band, context);
            cursor += extent as i32 + dimensions::TOOLBAR_SPACING as i32;
        }
        self.widget_bands_key = key;
    }

    /// The size a hosted-by-id control asks for, or zero when it cannot be read.
    fn registered_item_hint(widget_id: ObjectId) -> crate::core::Size {
        crate::widget::runtime::read_widget(widget_id, |widget| widget.size_hint())
            .unwrap_or(crate::core::Size::new(0, 0))
    }

    /// The main-axis extent of a hosted-by-id control.
    ///
    /// A control with no hint falls back to its current geometry and then to the strip's
    /// default item width, so an unstyled child still gets a usable band.
    fn registered_item_extent(widget_id: ObjectId, hinted: u32, horizontal: bool) -> u32 {
        if hinted > 0 {
            return hinted;
        }
        crate::widget_geometry(widget_id)
            .map(|(_, _, width, height)| if horizontal { width } else { height })
            .unwrap_or(80)
            .max(1)
    }

    /// Places one id-backed control in its band.
    ///
    /// The control is mounted in the widget tree, so the tree painter draws it; this is the
    /// placement half only.
    fn paint_registered_item(widget_id: ObjectId, band: Rect, _context: &mut RenderContext) {
        crate::set_widget_geometry(widget_id, band.x, band.y, band.width, band.height);
    }

    /// The painted box of item `index`, or `None` when the index is not offered.
    ///
    /// This is the same box the hit test reads, exposed for a host that anchors its own
    /// affordance (a context menu, an entry-level tooltip) to the item the user is over.
    pub fn item_rect(&self, index: usize) -> Option<Rect> {
        self.item_bands().get(index).copied()
    }

    fn item_bands(&self) -> Rc<Vec<Rect>> {
        let key = self.layout_signature();
        if let Some((cached_key, bands)) = self.bands_cache.borrow().as_ref() {
            if *cached_key == key {
                return Rc::clone(bands);
            }
        }
        let bands = Rc::new(self.compute_item_bands());
        *self.bands_cache.borrow_mut() = Some((key, Rc::clone(&bands)));
        bands
    }

    /// A fold over every fact [`Self::compute_item_bands`] reads.
    ///
    /// The signature is O(n) integer arithmetic and allocates nothing, so it is cheaper than
    /// rebuilding the box list — which is what the old per-call `Vec` did for both the painter
    /// and every hit test.
    fn layout_signature(&self) -> u64 {
        let geometry = self.geometry();
        let mut signature = (geometry.x as u32 as u64).rotate_left(8)
            ^ (geometry.y as u32 as u64)
            ^ (geometry.width as u64).rotate_left(24)
            ^ (geometry.height as u64).rotate_left(40);
        signature = signature.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (self.orientation as u8 as u64)
            ^ (self.icon_size.to_bits() as u64).rotate_left(16)
            ^ (self.overflow_offset as u64).rotate_left(32)
            ^ (self.collapsed as u64).rotate_left(56)
            ^ (self.items.len() as u64 > 0) as u64;
        for item in &self.items {
            let step = item.icon_size().unwrap_or(0) as u64;
            let flags = (item.is_separator() as u64)
                | ((item.is_line_break() as u64) << 1)
                | ((item.icon_source().is_some() as u64) << 2);
            signature = signature.rotate_left(5) ^ step ^ (flags << 24);
        }
        signature
    }

    /// Rebuilds the item boxes; [`Self::item_bands`] is the cached entry point.
    fn compute_item_bands(&self) -> Vec<Rect> {
        let band = self.band_rect();
        if self.items.is_empty() {
            return Vec::new();
        }
        if self.collapsed {
            // A collapsed strip keeps the list's indices but offers no box, which is
            // the same representation a scrolled-out item uses.
            return std::iter::repeat_n(Rect::new(0, 0, 0, 0), self.items.len()).collect();
        }
        let horizontal = self.orientation == ToolBarOrientation::Horizontal;
        let inset = dimensions::TOOLBAR_ITEM_INSET as i32;
        // A break starts a new line, so the cross axis is divided by the number of lines. With
        // no break this is one line and every item keeps the historical band height.
        let lines = 1 + self.items.iter().filter(|item| item.is_line_break()).count();
        let cross_available = if horizontal {
            band.height.saturating_sub(dimensions::TOOLBAR_ITEM_INSET * 2)
        } else {
            band.width.saturating_sub(dimensions::TOOLBAR_ITEM_INSET * 2)
        };
        let cross = (cross_available / lines as u32).max(1);
        // Items scrolled off the leading edge keep a zero-size band, so the list's
        // indices still address the same item while no hit test can reach a hidden one.
        let start = self.overflow_offset.min(self.items.len());
        // The overflow boundary is the same one `overflow_menu_indices` uses: everything past
        // it is reachable from the chevron popup, not from the strip. Leaving those rows with
        // a real band painted the first hidden item under the chevron (and started hosted
        // widgets after the strip's own end).
        //
        // Vertical strips keep the historical unbounded run: `effective_capacity` measures
        // the *band*, whose height is capped at `TOOLBAR_HEIGHT`, so applying it here would
        // truncate a tall column that legitimately stacks past one band height.
        let end = if horizontal {
            start.saturating_add(self.effective_capacity()).min(self.items.len())
        } else {
            self.items.len()
        };
        let mut placed = Vec::with_capacity(self.items.len());
        // The offset runs along the strip's main axis; the cross-axis position is the band's origin
        // plus the same inset the layout used as padding, shifted by the current line.
        let mut offset = if horizontal { band.x } else { band.y } + inset;
        let mut line = 0i32;
        for (index, item) in self.items.iter().enumerate() {
            let cross_origin = if horizontal {
                band.y + inset + line * cross as i32
            } else {
                band.x + inset + line * cross as i32
            };
            if item.is_line_break() {
                // The marker occupies no pixels; it only moves the cursor to the next line.
                placed.push(Rect::new(0, 0, 0, 0));
                line += 1;
                offset = if horizontal { band.x } else { band.y } + inset;
                continue;
            }
            let step = if item.is_separator() {
                dimensions::TOOLBAR_SPACING
            } else {
                item.icon_size().unwrap_or(self.icon_size as u32) + dimensions::TOOLBAR_SPACING
            };
            if index < start || index >= end {
                placed.push(Rect::new(0, 0, 0, 0));
                offset += step as i32;
                continue;
            }
            let rect = if horizontal {
                let rect = Rect::new(offset, cross_origin, step, cross);
                offset += step as i32;
                rect
            } else {
                let rect = Rect::new(cross_origin, offset, cross, step);
                offset += step as i32;
                rect
            };
            placed.push(rect);
        }
        placed
    }

    /// The number of layout lines (rows when horizontal, columns when vertical).
    pub fn line_count(&self) -> usize {
        1 + self.items.iter().filter(|item| item.is_line_break()).count()
    }
    /// Activates the item at `index`, returning whether anything fired.
    ///
    /// The strip press and an overflow-popup row both come through here, so a
    /// hidden item behaves exactly like the visible copy (M-015).
    fn activate_item(&mut self, index: usize) -> bool {
        let mut triggered_id = None;
        {
            let item = self.items.get_mut(index);
            let link = self.action_links.get_mut(index).and_then(Option::as_mut);
            if let Some(item) = item {
                if item.is_enabled() && !item.is_separator() && !item.is_line_break() {
                    match link {
                        Some(link) => {
                            // The linked command is the authority for a checkable item;
                            // triggering it also notifies every listener of the source
                            // action, because a clone shares the signal handles.
                            if link.command.trigger() {
                                link.triggered.emit(link.command.is_checked());
                            }
                            item.set_checked(link.command.is_checked());
                        }
                        None => {
                            if item.is_checkable() {
                                item.set_checked(!item.is_checked());
                            }
                        }
                    }
                    triggered_id = Some(item.id().to_string());
                }
            }
        }
        if let Some(id) = triggered_id {
            self.action_triggered.emit(id);
            self.base.request_redraw();
            true
        } else {
            false
        }
    }

    /// Moves the item being dragged to `target`, keeping the action links index-aligned.
    fn reorder_to(&mut self, target: usize) {
        let Some(source) = self.reorder_state.as_ref().map(|state| state.source) else {
            return;
        };
        if target >= self.items.len() || target == source {
            return;
        }
        let item = self.items.remove(source);
        let link = self.action_links.remove(source);
        let destination = if target > source { target - 1 } else { target };
        self.items.insert(destination, item);
        self.action_links.insert(destination, link);
        if let Some(state) = self.reorder_state.as_mut() {
            state.source = destination;
            state.moved = true;
        }
        self.hovered_index = Some(destination);
        self.clamp_overflow();
        self.base.request_redraw();
    }

    fn hit_item(&self, pos: Point) -> Option<usize> {
        if self.collapsed {
            return None;
        }
        // `Rect::contains_point`, not a hand-written comparison: the crate's
        // convention is an inclusive origin with an **exclusive** far edge (see
        // `geometry.rs`), and `draw` paints these rects left to right so a later
        // sibling overpaints the boundary column. Including it in the hit-test made
        // that one pixel resolve to the *earlier* item — the opposite of what is drawn
        // there.
        //
        // One `item_bands` call for the whole probe: a per-index helper used to recompute every
        // box for every index, so a pointer move over an N-item strip was O(N²) (REND-01).
        self.item_bands().iter().position(|band| band.contains_point(pos))
    }
}
impl ToolBar {
    /// RW-62: the hint of the item under `pos`, or `None`.
    ///
    /// The hint is the [`ToolBarItem::tooltip`] value, the same text the item-level tooltip
    /// pipeline reads; this method exposes the hit test so a host-level
    /// [`TooltipManager`]] can resolve an entry hint
    /// without mirroring the item list.
    pub fn entry_tooltip_at(&self, pos: Point) -> Option<(usize, &str)> {
        let index = self.hit_item(pos)?;
        let item = self.items.get(index)?;
        let text = item.tooltip();
        (!text.is_empty()).then_some((index, text))
    }
}

impl Widget for ToolBar {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    /// An overflowing strip walks its hidden items under the wheel (C2-D0).
    fn accepts_wheel(&self) -> bool {
        true
    }
    /// Mounted item widgets belong to the strip the toolbar paints, not to the control's whole
    /// rectangle. A toolbar is a band (see `band_rect`), so clipping to the band keeps widget
    /// content out of the slab below it on a tall census cell.
    fn children_clip(&self) -> Option<Rect> {
        Some(self.band_rect())
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(400, dimensions::TOOLBAR_HEIGHT)
    }

    /// The strip and its open overflow popup accept the pointer.
    ///
    /// The popup hangs below the band, outside the control's rectangle; without
    /// this override the runtime would reject every press on a hidden item before
    /// `overflow_popup_item_at` could see it (M-015).
    fn contains_point(&self, point: Point) -> bool {
        self.base().contains_point_with_touch_expansion(point)
            || self.overflow_popup.as_ref().is_some_and(|popup| popup.rect.contains_point(point))
    }

    fn has_open_popup(&self) -> bool {
        self.overflow_popup.is_some()
    }

    /// Advances the tooltip delay/duration clocks.
    fn tick(&mut self, delta_ms: u32) -> bool {
        self.tooltip_now_ms = self.tooltip_now_ms.saturating_add(u64::from(delta_ms));
        let changed = self.tooltips.tick(u64::from(delta_ms), self.tooltip_now_ms);
        changed || self.tooltip_owes_frames()
    }

    /// Only a pending or visible tooltip owes frames.
    fn is_animating(&self) -> bool {
        self.tooltip_owes_frames()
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
            "action_triggered" => {
                Some(EventSignalRef::mapped("action_triggered", &self.action_triggered, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "orientation_changed" => Some(EventSignalRef::mapped(
                "orientation_changed",
                &self.orientation_changed,
                |v| CapabilityValue::Bool(*v),
            )),
            "top_level_changed" => {
                Some(EventSignalRef::mapped("top_level_changed", &self.top_level_changed, |v| {
                    CapabilityValue::Bool(*v)
                }))
            }
            "visibility_changed" => {
                Some(EventSignalRef::mapped("visibility_changed", &self.visibility_changed, |v| {
                    CapabilityValue::Bool(*v)
                }))
            }
            "float_changed" => {
                Some(EventSignalRef::mapped("float_changed", &self.float_changed, |v| {
                    CapabilityValue::Bool(*v)
                }))
            }
            "customize_requested" => {
                Some(EventSignalRef::unit("customize_requested", &self.customize_requested))
            }
            _ => None,
        }
    }
}

/// `ToolBar`'s property contract.
///
/// `orientation` is published as its token spelling and parsed back through
/// `expect_toolbar_orientation`; `icon_size` crosses the boundary as `Float`,
/// narrowed to `f32` by `expect_f32`.
impl WidgetProperties for ToolBar {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            // The whole strip as records (BLUE26 B26.09): `add_action`/`add_separator` take
            // arguments the bare command channel cannot carry, so the list is the property and
            // `set_items` is its published command form.
            "items" => {
                Ok(CapabilityValue::Records(crate::widget::capability::RecordList::from_items(
                    &TOOL_BAR_ITEM_SCHEMA,
                    self.items
                        .iter()
                        .map(tool_bar_item_record)
                        .collect::<Result<Vec<_>, CapabilityAccessError>>()?,
                )))
            }
            "orientation" => Ok(CapabilityValue::String(
                tool_bar_orientation_to_str(self.orientation()).to_string(),
            )),
            "icon_size" => Ok(CapabilityValue::Float(self.icon_size() as f64)),
            "floatable" => Ok(CapabilityValue::Bool(self.is_floatable())),
            "movable" => Ok(CapabilityValue::Bool(self.is_movable())),
            "item_count" => Ok(CapabilityValue::UInt(self.items().len() as u64)),
            "collapsed" => Ok(CapabilityValue::Bool(self.is_collapsed())),
            "editable" => Ok(CapabilityValue::Bool(self.is_editable())),
            "top_level" => Ok(CapabilityValue::Bool(self.is_top_level())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "movable" => {
                self.set_movable(expect_bool(value)?);
                Ok(())
            }
            "floatable" => {
                self.set_floatable(expect_bool(value)?);
                Ok(())
            }
            "icon_size" => {
                self.set_icon_size(expect_f32(value)?);
                Ok(())
            }
            "orientation" => {
                self.set_orientation(expect_toolbar_orientation(value)?);
                Ok(())
            }
            // Derived from the item list, which is mutated through `add_action` /
            // `add_separator` rather than by assigning a count.
            "item_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            // A whole-strip replacement. Checked in full before anything is replaced, then rebuilt
            // through the control's own `clear` + `add_action`, so the overflow clamp and the
            // action-link bookkeeping stay in one place.
            "items" => {
                let CapabilityValue::Records(list) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                list.validate_against(&TOOL_BAR_ITEM_SCHEMA).map_err(|violation| {
                    log::warn!("tool_bar.items refused: {violation}; the items value must match the tool bar item schema");
                    CapabilityAccessError::ConstraintViolation {
                        property: crate::compat::String::from("items"),
                        reason: crate::compat::format!("{violation}"),
                    }
                })?;
                let mut items = Vec::with_capacity(list.len());
                for record in list.items() {
                    items.push(tool_bar_item_from_record(record)?);
                }
                self.clear();
                for item in items {
                    let index = self.add_action(item.id().to_string(), item.text().to_string());
                    if let Some(target) = self.items.get_mut(index) {
                        *target = item;
                    }
                }
                Ok(())
            }
            "collapsed" => {
                self.set_collapsed(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "editable" => {
                self.set_editable(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "top_level" => {
                self.set_top_level(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "items",
            "orientation",
            "icon_size",
            "movable",
            "floatable",
            "item_count",
            "collapsed",
            "editable",
            "top_level",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `tool_bar` publishes.
    ///
    /// `clear` is the one genuine zero-argument action here: it drops every item,
    /// which is exactly what [`ToolBar::clear`] does. `add_action` takes an id and a
    /// label and `add_separator` appends a divider whose position the caller may
    /// care about, so a payload-less invocation of either is refused as
    /// [`CapabilityAccessError::OutOfRange`] — the names are right and the argument
    /// is what is missing, which is not `UnknownCommand`.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear" => {
                self.clear();
                Ok(())
            }
            "set_items" => Err(CapabilityAccessError::OutOfRange),
            // `add_separator` takes no argument, so the command appends one through the
            // control's own builder instead of refusing a call it can honor.
            "add_separator" => {
                self.add_separator();
                Ok(())
            }
            // Any other `set_foo` name carries its value through the property route,
            // so the shared default reports that a payload is needed rather than
            // claiming the control has never heard of it.
            _ => self.default_command(name),
        }
    }
}

impl EventHandler for ToolBar {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // A hosted widget owns the pointer inside its box (MT-001). Forwarding before the
        // toolbar's own hit path is what keeps a press on a hosted button from also activating
        // an action item underneath it.
        if let Some(pos) = match event {
            Event::MouseMove { pos }
            | Event::MousePress { pos, .. }
            | Event::MouseRelease { pos, .. }
            | Event::MouseDoubleClick { pos, .. } => Some(*pos),
            _ => None,
        } {
            if let Some(id) = self
                .widget_bands
                .iter()
                .find(|(_, band)| band.contains_point(pos))
                .map(|(id, _)| id.clone())
            {
                if let Some(item) = self.widget_items.iter_mut().find(|item| item.id == id) {
                    item.widget.handle_event(event);
                    return;
                }
            }
        }
        match event {
            Event::MouseMove { pos } => {
                // The grip is not an item: hovering it must not light up the action underneath
                // the affordance the pointer is actually over.
                let over_grip = self.movable && self.drag_band().contains_point(*pos);
                // M2-01: `hit_item` stays a pure geometry question (the tooltip lookup and the
                // M-016 reorder path also use it); the disabled filter belongs at the assignment,
                // the same shape the menu's hover uses.
                self.hovered_index = if over_grip {
                    None
                } else {
                    self.hit_item(*pos).filter(|&index| {
                        self.items.get(index).map(|item| item.is_enabled()).unwrap_or(false)
                    })
                };
                self.tooltips.note_pointer(*pos);
                self.sync_hover_tooltip();
                // An editable strip reorders the item under a held press. The move is
                // applied to the item list immediately, so the row visibly travels
                // instead of waiting for a release (M-016).
                let reorder_gesture =
                    self.reorder_state.as_ref().map(|state| (state.moved, state.press));
                if let Some((moved, press)) = reorder_gesture {
                    // A legal `i32` pointer can be `i32::MIN`; subtracting it from a positive
                    // press coordinate overflows before the distance is taken.
                    let dx = pos.x.saturating_sub(press.x).unsigned_abs();
                    let dy = pos.y.saturating_sub(press.y).unsigned_abs();
                    let threshold = REORDER_THRESHOLD_PX.unsigned_abs();
                    if moved || dx >= threshold || dy >= threshold {
                        if let Some(state) = self.reorder_state.as_mut() {
                            state.moved = true;
                        }
                        if let Some(target) = self.hit_item(*pos) {
                            self.reorder_to(target);
                        }
                    }
                    return;
                }
                // Keep the popup's hover row in step so the row under the pointer reads
                // as active in the same paint the strip uses.
                let popup_rect = self.overflow_popup.as_ref().map(|popup| popup.rect);
                if let Some(rect) = popup_rect {
                    let hovered = self.overflow_popup.as_ref().and_then(|popup| {
                        popup.indices.iter().enumerate().find_map(|(row, index)| {
                            let row_rect = menu_item_rect(rect, row);
                            (row_rect.contains_point(*pos)
                                && self
                                    .items
                                    .get(*index)
                                    .is_some_and(|item| item.is_enabled() && !item.is_separator()))
                            .then_some(row)
                        })
                    });
                    if let Some(popup) = self.overflow_popup.as_mut() {
                        if popup.hovered != hovered {
                            popup.hovered = hovered;
                            self.base.request_redraw();
                        }
                    }
                }
                if !self.movable {
                    return;
                }
                if let Some(offset) = self.drag_state {
                    let current = self.geometry();
                    let next = Rect::new(
                        pos.x - offset.x,
                        pos.y - offset.y,
                        current.width,
                        current.height,
                    );
                    if next != current {
                        // `set_geometry` stores the rectangle but does not repaint — the drag is
                        // only visible because the next frame is requested here.
                        self.base.set_geometry(next);
                        self.base.request_redraw();
                    }
                }
            }
            Event::MousePress { pos, button: 1, .. } => {
                // The grip wins over the item it overlaps, and only when dragging is permitted.
                // A non-movable toolbar draws no grip, so a press there stays an ordinary press.
                if self.movable && self.drag_band().contains_point(*pos) {
                    let origin = self.geometry();
                    self.drag_state = Some(Point::new(pos.x - origin.x, pos.y - origin.y));
                    self.drag_dock_band = Some(self.band_rect());
                    return;
                }
                if self.customize_button_rect().is_some_and(|rect| rect.contains_point(*pos)) {
                    self.close_overflow_popup();
                    self.customize_requested.emit();
                    return;
                }
                if self.overflow_button_rect().is_some_and(|rect| rect.contains_point(*pos)) {
                    // The chevron collapses the hidden rows into a popup menu. The wheel
                    // below still walks the window, so scrolling stays optional (M-015).
                    if self.overflow_popup.is_some() {
                        self.close_overflow_popup();
                    } else {
                        self.open_overflow_popup();
                    }
                    return;
                }
                // A press on the open overflow popup activates the hidden item through the
                // same path a visible press uses; a press elsewhere inside the popup does
                // nothing and a press outside it closes it (M-015).
                if self.overflow_popup.is_some() {
                    if let Some(index) = self.overflow_popup_item_at(*pos) {
                        self.close_overflow_popup();
                        self.activate_item(index);
                        return;
                    }
                    if self.overflow_popup.as_ref().is_some_and(|p| p.rect.contains_point(*pos)) {
                        return;
                    }
                    self.close_overflow_popup();
                }
                if let Some(idx) = self.hit_item(*pos) {
                    if self.editable {
                        // Customization mode: a press starts a drag, and a release without
                        // travel falls back to the ordinary activation below (M-016).
                        self.reorder_state =
                            Some(ReorderState { source: idx, press: *pos, moved: false });
                        return;
                    }
                    self.activate_item(idx);
                }
            }
            Event::MouseDoubleClick { pos, .. } => {
                // A double-click on the drag grip collapses the item row; the same
                // gesture expands it again (M-016).
                if self.movable && self.drag_band().contains_point(*pos) {
                    self.set_collapsed(!self.collapsed);
                }
            }
            Event::MouseRelease { pos, button: 1, .. } => {
                if let Some(state) = self.reorder_state.take() {
                    if !state.moved {
                        // A press that never traveled is still a click.
                        self.activate_item(state.source);
                    }
                    return;
                }
                self.finish_drag(*pos);
            }
            Event::MouseLeave { .. } => {
                self.hovered_index = None;
                self.tooltip_source = None;
                self.reorder_state = None;
                self.tooltips.note_leave();
                self.base.request_redraw();
            }
            Event::Wheel { delta, .. } if self.is_overflowing() => {
                // The wheel walks the overflow window rather than doing nothing: once a
                // strip overflows, the hidden items have no other pointer path.
                let max = self.items.len().saturating_sub(self.effective_capacity());
                let before = self.overflow_offset;
                if delta.y > 0 {
                    self.overflow_offset = self.overflow_offset.saturating_sub(1);
                } else if delta.y < 0 {
                    self.overflow_offset = (self.overflow_offset + 1).min(max);
                }
                self.base.request_redraw();
                // C2-D0: an overflow window at its end lets an outer container scroll.
                crate::widget::claim_wheel_if_moved(&before, &self.overflow_offset);
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}
impl Draw for ToolBar {
    fn draw(&mut self, context: &mut RenderContext) {
        // Hosted widgets first: their geometry update needs `&mut self`, while the rest of the
        // paint holds an immutable `self.style()` borrow for the whole body (MT-001).
        self.paint_widget_items(context);
        // The **strip**, not the control's rectangle: see `band_rect`. Every measurement below
        // — the fill, the rule, the separators and the item squares — is taken from this one
        // band, and the item bands (and therefore the hit test) read the same one.
        let rect = self.band_rect();
        let style = self.style();
        // Background
        //
        // From the style, not a literal. This painted `Color::rgb(245, 245, 245)` and so
        // stayed light in a dark theme: the theme resolved a toolbar's colour, handed it
        // to the widget, and the widget ignored it — a light band across the top of a
        // dark window with no way for the caller to change it.
        // The toolbar's own surface, resolved once, is the **base every item state is
        // derived from**. The comment above records the first half of this fix (the strip's
        // background was a literal); these six literals are the other half — with the
        // background themed and the items not, a dark toolbar kept a row of pale blue buttons
        // whose checked and hover states were inverted against their own strip (checked
        // `rgb(180,210,255)` was *lighter* than hover `rgb(210,230,255)`'s neighbours and both
        // were lighter than the surface they sat on, so a checked item read as a hole).
        let surface = style.background_color.unwrap_or(Color::rgb(245, 245, 245));
        let border = style.border_color.unwrap_or_else(|| surface.contrast_color().with_alpha(60));
        context.face_with_gradient_corners(
            Rect::new(rect.x, rect.y, rect.width, rect.height),
            surface,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        // Draw bottom border line
        let y = rect.y + rect.height as f32 as i32 - 1;
        context.draw_line(Point::new(rect.x, y), Point::new(rect.x + rect.width as i32, y), border);
        // A selection indicator is a step from the item's own rest fill, so it stays a
        // selection in either appearance. `primary` is the palette's active/selected slot.
        let accent = crate::style::palette_shared()
            .map(|colors| colors.primary)
            .unwrap_or(Color::rgb(0, 120, 215));
        let resting = surface.blend(&surface.contrast_color(), 0.04);
        let hovered_fill = resting.blend(&accent, 0.18);
        let checked_fill = resting.blend(&accent, 0.34);

        // One pass over the item boxes for the whole paint. A per-index helper derives its answer
        // from the same `item_bands`, which walks every item; calling it inside this loop made
        // painting an N-item toolbar O(N²) (REND-01). The boxes are a pure function of the band,
        // the item count and `icon_size`, so computing them once is the same picture at one pass.
        let bands = self.item_bands();
        // The **effective font** is resolved once for the whole strip, not rebuilt per item
        // (G-P03).
        let font = effective_font(style);
        for (i, &item_r) in bands.iter().enumerate() {
            let item = &self.items[i];
            if item_r.width == 0 || item_r.height == 0 {
                // An item scrolled out of the overflow window keeps its index but has no box.
                continue;
            }
            if item.is_separator() {
                // Both separators read the same resolved border colour. The horizontal one
                // already did; the vertical one was a literal `rgb(200,200,200)`, so the same
                // toolbar drew its two dividers in two different colours.
                match self.orientation {
                    ToolBarOrientation::Horizontal => {
                        let mid_x = item_r.x + (item_r.width as i32) / 2;
                        context.draw_line(
                            Point::new(mid_x, rect.y + 4),
                            Point::new(mid_x, rect.y + rect.height as i32 - 4),
                            border,
                        );
                    }
                    ToolBarOrientation::Vertical => {
                        let mid_y = item_r.y + item_r.height as i32 / 2;
                        context.draw_line(
                            Point::new(rect.x + 4, mid_y),
                            Point::new(rect.x + rect.width as i32 - 4, mid_y),
                            border,
                        );
                    }
                }
                continue;
            }
            let is_hovered = self.hovered_index == Some(i);
            let bg = if item.is_checked() {
                checked_fill
            } else if is_hovered {
                hovered_fill
            } else {
                resting
            };
            let item_band = Rect::new(item_r.x, item_r.y, item_r.width, item_r.height);
            context.fill_rect(item_band, bg);
            if is_hovered || item.is_checked() {
                context.draw_rect(item_band, accent);
            }
            // The ink is chosen from the fill it lands on. The old rule was "black, or grey
            // when disabled", which on a dark strip was black text on a near-black button.
            let ink = surface.contrast_color();
            let fg = if item.is_enabled() { bg.contrast_color() } else { ink.with_alpha(130) };
            // The **effective font** — the resolved theme/caller font — so toolbar item labels
            // honour the theme body font and the user's text scale (D09-STYLE-01).
            let line = context.text_line(item_band, font);
            let icon = item.icon();
            match self.button_style {
                // The historical path: one centred label, no icon, no second layout.
                ToolBarButtonStyle::TextOnly => {
                    context.draw_text_fitted_ellipsis(
                        line,
                        item.text(),
                        font,
                        fg,
                        HorizontalAlignment::Center,
                    );
                }
                ToolBarButtonStyle::IconOnly => {
                    if let Some(source) = item.icon_source() {
                        // A typed source paints the icon outline; the text glyph is the
                        // fallback for items that only carry one (M-07).
                        let side = line.height.max(1).min(item_band.width).min(item_band.height);
                        let icon_rect = Rect::new(
                            item_band.x + (item_band.width as i32 - side as i32) / 2,
                            line.y + (line.height as i32 - side as i32) / 2,
                            side,
                            side,
                        );
                        if let Err(error) =
                            crate::widget::paint_icon(context, source.into(), icon_rect, fg)
                        {
                            log::warn!("toolbar item icon could not be painted: {error:?}");
                        }
                    } else if let Some(icon) = icon {
                        context.draw_text(
                            Point::new(item_band.x, line.y),
                            icon,
                            font,
                            fg,
                            HorizontalAlignment::Center,
                        );
                    }
                }
                ToolBarButtonStyle::TextBesideIcon => {
                    let icon_width =
                        item.icon_size().unwrap_or(self.icon_size as u32).min(item_band.width);
                    let icon_box = Rect::new(item_band.x, line.y, icon_width, line.height.max(1));
                    if let Some(source) = item.icon_source() {
                        let side = line.height.max(1).min(icon_width);
                        let icon_rect = Rect::new(
                            icon_box.x + (icon_box.width as i32 - side as i32) / 2,
                            line.y + (line.height as i32 - side as i32) / 2,
                            side,
                            side,
                        );
                        if let Err(error) =
                            crate::widget::paint_icon(context, source.into(), icon_rect, fg)
                        {
                            log::warn!("toolbar item icon could not be painted: {error:?}");
                        }
                    } else if let Some(icon) = icon {
                        context.draw_text_fitted_ellipsis(
                            icon_box,
                            icon,
                            font,
                            fg,
                            HorizontalAlignment::Center,
                        );
                    }
                    let label_x = item_band.x + icon_width as i32;
                    let label_width =
                        (item_band.x + item_band.width as i32 - label_x).max(0) as u32;
                    context.draw_text_fitted_ellipsis(
                        Rect::new(label_x, line.y, label_width, line.height.max(1)),
                        item.text(),
                        font,
                        fg,
                        HorizontalAlignment::Left,
                    );
                }
                ToolBarButtonStyle::TextUnderIcon => {
                    let icon_side = item
                        .icon_size()
                        .unwrap_or(self.icon_size as u32)
                        .min(item_band.height / 2)
                        .min(item_band.width);
                    let icon_box =
                        Rect::new(item_band.x, item_band.y, item_band.width, icon_side.max(1));
                    if let Some(source) = item.icon_source() {
                        let side = icon_side.max(1).min(item_band.width);
                        let icon_rect = Rect::new(
                            icon_box.x + (icon_box.width as i32 - side as i32) / 2,
                            icon_box.y,
                            side,
                            side,
                        );
                        if let Err(error) =
                            crate::widget::paint_icon(context, source.into(), icon_rect, fg)
                        {
                            log::warn!("toolbar item icon could not be painted: {error:?}");
                        }
                    } else if let Some(icon) = icon {
                        context.draw_text_fitted_ellipsis(
                            icon_box,
                            icon,
                            font,
                            fg,
                            HorizontalAlignment::Center,
                        );
                    }
                    let label_y = item_band.y + icon_side as i32;
                    context.draw_text_fitted_ellipsis(
                        Rect::new(
                            item_band.x,
                            label_y,
                            item_band.width,
                            (item_band.y + item_band.height as i32 - label_y).max(0) as u32,
                        ),
                        item.text(),
                        font,
                        fg,
                        HorizontalAlignment::Center,
                    );
                }
            }
        }

        // ── Hosted widgets (MT-001) are laid out and painted before the strip's own paint ──
        // `draw` holds an immutable `self.style()` borrow for the whole body, so a hosted
        // widget's geometry update cannot happen later in this function. The helper owns that
        // mutable pass; the bands it stores are what the event router reads.

        // ── Trailing affordances ──
        let affordance_ink = surface.contrast_color().with_alpha(150);
        if let Some(rect) = self.customize_button_rect() {
            // Three rules read as a "customize" handle without needing a font glyph.
            let step = (rect.height / 5).max(1) as i32;
            for row in 0..3 {
                let y = rect.y + step * (row + 1);
                context.draw_line(
                    Point::new(rect.x + 5, y),
                    Point::new(rect.x + rect.width as i32 - 5, y),
                    affordance_ink,
                );
            }
        }
        if let Some(rect) = self.overflow_button_rect() {
            // A chevron pointing along the strip: overflowing items are further along it.
            let mid = rect.y + rect.height as i32 / 2;
            let cx = rect.x + rect.width as i32 / 2;
            let points = match self.orientation {
                ToolBarOrientation::Horizontal => [
                    Point::new(cx - 2, mid - 4),
                    Point::new(cx + 3, mid),
                    Point::new(cx - 2, mid + 4),
                ],
                ToolBarOrientation::Vertical => [
                    Point::new(cx - 4, mid - 2),
                    Point::new(cx, mid + 3),
                    Point::new(cx + 4, mid - 2),
                ],
            };
            // A three-point array on the stack: the owning `DrawPath` command would allocate an
            // `Arc<[Point]>` per frame, which is the one arrow in this file that did (T3-42).
            context.draw_path(&points, false, affordance_ink, false, 1);
        }

        // ── The drag affordance ──
        //
        // Only a movable toolbar can be dragged, so only a movable toolbar advertises it. The
        // six dots are a 2x3 grid on a horizontal strip and a 3x2 grid on a vertical one, placed
        // inside the same trailing band the press reads — the ink and the hit target are one
        // derivation.
        if self.movable {
            let grip = self.drag_band();
            let grip_ink = surface.contrast_color().with_alpha(110);
            let dot: u32 = 2;
            let gap: i32 = 3;
            let (columns, rows) = match self.orientation {
                ToolBarOrientation::Horizontal => (2i32, 3i32),
                ToolBarOrientation::Vertical => (3i32, 2i32),
            };
            let total_width = columns * dot as i32 + (columns - 1) * gap;
            let total_height = rows * dot as i32 + (rows - 1) * gap;
            let start_x = grip.x + (grip.width as i32 - total_width) / 2;
            let start_y = grip.y + (grip.height as i32 - total_height) / 2;
            for row in 0..rows {
                for column in 0..columns {
                    let x = start_x + column * (dot as i32 + gap);
                    let y = start_y + row * (dot as i32 + gap);
                    context.fill_rect(Rect::new(x, y, dot, dot), grip_ink);
                }
            }
        }

        // The overflow popup is painted after the strip's own ink, so it reads as a
        // layer above the band. Its rows are the hidden items through the shared menu
        // painter, which is what keeps a collapsed row identical to a visible one.
        if let Some(popup) = self.overflow_popup.as_ref() {
            draw_menu_panel_range(
                context,
                popup.rect,
                &popup.rows,
                0,
                popup.rows.len(),
                &popup.icons,
                style,
                accent,
                true,
                popup.hovered,
            );
        }

        // The tooltip pipeline owns the bubble; keeping it in the same control means a host does
        // not need a second mounted widget to get hover hints from a toolbar.
        let geometry = self.geometry();
        self.tooltips.set_geometry(geometry);
        self.tooltips.draw(context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl ToolBar {
        /// The visible item indices in draw order.
        ///
        /// Test-only: neither the draw path nor the hit-test path consults it today,
        /// so it lives with its only consumers rather than being a dead
        /// `#[allow(dead_code)]` method on the type. If a production path ever needs
        /// the window, move it back and call it from there.
        fn visible_range(&self) -> core::ops::Range<usize> {
            let capacity = self.effective_capacity();
            let start = self.overflow_offset.min(self.items.len());
            start..start.saturating_add(capacity).min(self.items.len())
        }
    }

    #[test]
    fn toolbar_item_state_accessors_handle_valid_and_oob_indices() {
        let mut tool_bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        let idx = tool_bar.add_action("save", "Save");

        assert_eq!(tool_bar.item_enabled(idx), Some(true));
        tool_bar.set_item_enabled(idx, false);
        assert_eq!(tool_bar.item_enabled(idx), Some(false));
        assert_eq!(tool_bar.item_enabled(99), None);

        tool_bar.items[idx].set_checkable(true);
        assert_eq!(tool_bar.item_checked(idx), Some(false));
        tool_bar.set_item_checked(idx, true);
        assert_eq!(tool_bar.item_checked(idx), Some(true));
        assert_eq!(tool_bar.item_checked(99), None);
    }

    /// The items tile the strip in sequence, each with the width its icon size implies.
    ///
    /// # What this pins
    ///
    /// BLUE22 §F.2.2 describes this control as "item positions from a step literal", and the
    /// property that replaces it is that an item's box is what the *layout* reports. The test
    /// asserts the sequence directly: each item's leading edge is the previous one's trailing edge
    /// plus the toolbar's own spacing, so an item that grew (a wider icon) moves every later one
    /// rather than overlapping it.
    #[test]
    fn the_add_separator_command_appends_through_the_command_channel() {
        let mut tool_bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        tool_bar.add_action("save", "Save");
        assert!(tool_bar.command("add_separator").is_ok());
        assert!(
            tool_bar.items().last().expect("an item was appended").is_separator(),
            "the command appends the control's own separator"
        );
        // The payload-bearing sibling still needs its action list.
        // `add_action` is not a published command (a whole-list write goes through
        // `set_items`), so the bare name is unknown rather than payload-needing.
        assert_eq!(tool_bar.command("add_action"), Err(CapabilityAccessError::UnknownCommand));
    }

    #[test]
    fn the_items_tile_the_strip_in_sequence() {
        // The band is the strip's own height, clamped to whatever the control was given: a census
        // cell is 240x120, and a form usually gives the strip exactly its height. Use a rectangle
        // tall enough to hold the strip, so the assertion is about the item boxes rather than about
        // the clamping.
        let strip_height = dimensions::TOOLBAR_HEIGHT + dimensions::TOOLBAR_ITEM_INSET * 2;
        let mut tool_bar = ToolBar::new(Rect::new(0, 0, 240, strip_height));
        tool_bar.set_icon_size(24.0);
        tool_bar.add_action("save", "Save");
        tool_bar.add_separator();
        tool_bar.add_action("open", "Open");
        let bands = tool_bar.item_bands();
        assert_eq!(bands.len(), 3, "one band per item, separators included");
        assert_eq!(bands[0].x, dimensions::TOOLBAR_ITEM_INSET as i32);
        for pair in bands.windows(2) {
            assert_eq!(
                pair[1].x,
                pair[0].x + pair[0].width as i32,
                "each item follows the previous one's own box — the run is contiguous: {bands:?}"
            );
        }
        // A button is one icon square *plus the spacing*, which is the control's own historic step:
        // `icon_size + TOOLBAR_SPACING` is an item's advance. A separator is one spacing wide. Both
        // read the same constant, so an item's advance and the separator's own box cannot drift.
        let button = 24u32 + dimensions::TOOLBAR_SPACING;
        assert_eq!(bands[0].width, button);
        assert_eq!(bands[1].width, dimensions::TOOLBAR_SPACING);
        assert_eq!(bands[2].width, button);
        // Every item is inset vertically from the **strip**, so the hover fill is a row, not the
        // cell. The item's own declared height is the strip minus the inset at both ends, and the
        // layout's padding is that same inset — two readings of one constant, so the assertion is
        // stated against the constant rather than against the layout's arithmetic.
        let strip = tool_bar.band_rect();
        let expected_height =
            dimensions::TOOLBAR_HEIGHT.saturating_sub(dimensions::TOOLBAR_ITEM_INSET * 2);
        for band in bands.iter() {
            assert_eq!(band.y, strip.y + dimensions::TOOLBAR_ITEM_INSET as i32);
            assert_eq!(band.height, expected_height);
        }
    }

    /// A wider icon size moves every later item rather than only the one it belongs to.
    ///
    /// This is §B.9's rule in its mechanical form — "the position of a sibling is derived from the
    /// size of the one before it" — which a running accumulator of constants can also satisfy, and
    /// which the previous step-per-item form did. The difference is that the *layout* now owns it:
    /// the same assertion holds for a vertical toolbar without a second code path.
    #[test]
    fn a_wider_icon_moves_every_later_item() {
        let mut tool_bar = ToolBar::new(Rect::new(0, 0, 240, dimensions::TOOLBAR_HEIGHT));
        tool_bar.set_icon_size(24.0);
        tool_bar.add_action("a", "A");
        tool_bar.add_action("b", "B");
        let before = tool_bar.item_bands()[1].x;

        tool_bar.set_icon_size(40.0);
        let after = tool_bar.item_bands()[1].x;
        assert_eq!(after - before, 16, "the second item moves by exactly the growth of the first");
    }

    /// A vertical toolbar stacks its items down the strip with the same relation.
    #[test]
    fn a_vertical_toolbar_stacks_its_items_down_the_strip() {
        let mut tool_bar = ToolBar::new(Rect::new(0, 0, 40, 240));
        tool_bar.set_orientation(ToolBarOrientation::Vertical);
        tool_bar.add_action("a", "A");
        tool_bar.add_action("b", "B");
        let bands = tool_bar.item_bands();
        assert_eq!(bands[0].x, bands[1].x, "both items occupy the one column");
        assert_eq!(
            bands[1].y,
            bands[0].y + bands[0].height as i32,
            "the second item follows the first one's own box down the strip: {bands:?}"
        );
    }

    /// A press on the grip followed by a move translates the control in real time.
    ///
    /// `movable` used to be a stored permission with no gesture behind it: the flag could be
    /// read, set and even published through the property contract, and the toolbar still could
    /// not be dragged. The grip band at the strip's trailing end is the missing entry point;
    /// this pins that a move while it is held writes the new rectangle to the base.
    #[test]
    fn dragging_the_grip_moves_the_toolbar() {
        let mut tool_bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        // Docking is a separate behaviour; keep this test about the translation itself.
        tool_bar.set_floatable(false);
        let grip = tool_bar.drag_band();
        let press = Point::new(grip.x + 2, grip.y + 2);

        tool_bar.handle_event(&Event::MousePress { pos: press, button: 1, modifiers: 0 });
        tool_bar.handle_event(&Event::MouseMove { pos: Point::new(press.x + 40, press.y + 10) });

        assert_eq!(tool_bar.geometry().x, 40, "the strip follows the pointer horizontally");
        assert_eq!(tool_bar.geometry().y, 10, "and vertically");
        assert_eq!(
            tool_bar.geometry().width,
            240,
            "a drag moves the control, it does not resize it"
        );
        assert_eq!(tool_bar.geometry().height, 36);
    }

    /// `movable = false` is a real refusal, not a drawn decoration.
    #[test]
    fn a_non_movable_toolbar_ignores_the_drag_gesture() {
        let mut tool_bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        tool_bar.set_movable(false);
        let grip = tool_bar.drag_band();
        let press = Point::new(grip.x + 2, grip.y + 2);
        let before = tool_bar.geometry();

        tool_bar.handle_event(&Event::MousePress { pos: press, button: 1, modifiers: 0 });
        tool_bar.handle_event(&Event::MouseMove { pos: Point::new(press.x + 40, press.y + 10) });

        assert_eq!(tool_bar.geometry(), before, "a toolbar that is not movable must stay put");
    }

    /// Releasing away from the strip's dock band floats a floatable toolbar and says so.
    ///
    /// The host can only re-lay out around a torn-off toolbar if the control tells it that the
    /// docking state changed; `float_changed` is that notification, emitted alongside the
    /// pre-existing `top_level_changed`.
    #[test]
    fn releasing_outside_the_dock_band_floats_and_emits_float_changed() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut tool_bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        let floated = Arc::new(AtomicBool::new(false));
        let count = Arc::new(AtomicUsize::new(0));
        {
            let floated = Arc::clone(&floated);
            let count = Arc::clone(&count);
            tool_bar.float_changed.connect(move |value| {
                floated.store(*value, Ordering::SeqCst);
                count.fetch_add(1, Ordering::SeqCst);
            });
        }

        let grip = tool_bar.drag_band();
        let press = Point::new(grip.x + 2, grip.y + 2);
        tool_bar.handle_event(&Event::MousePress { pos: press, button: 1, modifiers: 0 });
        let away = Point::new(press.x + 400, press.y + 200);
        tool_bar.handle_event(&Event::MouseMove { pos: away });
        tool_bar.handle_event(&Event::MouseRelease { pos: away, button: 1, modifiers: 0 });

        assert!(tool_bar.is_top_level(), "a release away from the dock must float the strip");
        assert_eq!(count.load(Ordering::SeqCst), 1, "the host is told exactly once");
        assert!(floated.load(Ordering::SeqCst), "and told the new floating state");
    }

    /// The dock areas default to every edge and can be restricted.
    #[test]
    fn allowed_areas_default_to_every_edge_and_can_be_restricted() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        assert_eq!(bar.allowed_areas(), &ALL_TOOL_BAR_AREAS);
        assert!(bar.allows_area(ToolBarArea::Left));

        bar.set_allowed_areas([ToolBarArea::Top, ToolBarArea::Bottom]);
        assert!(bar.allows_area(ToolBarArea::Top));
        assert!(!bar.allows_area(ToolBarArea::Left));

        let before = bar.allowed_areas().len();
        bar.set_allowed_areas([ToolBarArea::Top, ToolBarArea::Bottom]);
        assert_eq!(bar.allowed_areas().len(), before, "an unchanged list is a no-op");

        bar.set_allowed_areas([]);
        assert!(bar.allowed_areas().is_empty(), "empty means floating-only");
    }

    /// A per-item icon size widens that item and everything after it.
    #[test]
    fn a_per_item_icon_size_widens_only_that_item() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 400, 36));
        bar.add_action("a", "A");
        bar.add_action("b", "B");
        let before = bar.item_bands();
        let step = before[0].width;
        assert_eq!(before[1].width, step);

        bar.items[1].set_icon_size(Some(48));
        let after = bar.item_bands();
        assert_eq!(after[0].width, step, "the first item keeps the bar's size");
        assert!(after[1].width > step, "the override widens only its own item");
        assert_eq!(after[1].x, after[0].x + after[0].width as i32);
    }

    /// Overflowing items get a chevron that opens the hidden rows as a popup menu.
    #[test]
    fn the_overflow_chevron_opens_a_popup_with_the_hidden_items() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut bar = ToolBar::new(Rect::new(0, 0, 70, 36));
        for index in 0..8 {
            bar.add_action(format!("id{index}"), format!("T{index}"));
        }
        assert!(bar.is_overflowing());
        let chevron = bar.overflow_button_rect().expect("overflow has an affordance");

        bar.handle_event(&Event::mouse_press(chevron.x + 2, chevron.y + 2, 1));
        let popup = bar.overflow_popup.as_ref().expect("the chevron opens the popup");
        let first = bar.effective_capacity();
        assert_eq!(popup.indices.first(), Some(&first), "the popup lists the hidden rows");
        let visible = bar.visible_range();
        assert!(
            popup.indices.iter().all(|index| !visible.contains(index)),
            "the popup is the complement of the strip's visible window"
        );
        assert!(popup.rect.height > 0);

        let fired = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&fired);
        let expected = format!("id{first}");
        bar.action_triggered.connect(move |id| {
            if id.as_str() == expected.as_str() {
                sink.fetch_add(1, Ordering::SeqCst);
            }
        });
        let row = menu_item_rect(popup.rect, 0);
        bar.handle_event(&Event::mouse_press(row.x + 2, row.y + 2, 1));
        assert_eq!(fired.load(Ordering::SeqCst), 1, "the hidden item is reachable");
        assert!(bar.overflow_popup.is_none(), "choosing a row closes the popup");

        // Scrolling remains available as an opt-in pointer path.
        bar.handle_event(&Event::Wheel { delta: Point::new(0, -1), modifiers: 0 });
        assert_eq!(bar.overflow_offset(), 1);
    }

    /// M-016: an editable strip reorders items by dragging them.
    #[test]
    fn an_editable_strip_reorders_items_by_dragging() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 300, 36));
        bar.set_editable(true);
        bar.add_action("a", "A");
        bar.add_action("b", "B");
        bar.add_action("c", "C");
        let bands = bar.item_bands();

        bar.handle_event(&Event::mouse_press(bands[0].x + 2, bands[0].y + 2, 1));
        bar.handle_event(&Event::mouse_move(bands[2].x + 2, bands[2].y + 2));
        bar.handle_event(&Event::mouse_release(bands[2].x + 2, bands[2].y + 2, 1, 0));

        let order: Vec<&str> = bar.items().iter().map(ToolBarItem::text).collect();
        assert_eq!(order, ["B", "A", "C"], "the dragged item lands at the target row");
        assert!(bar.reorder_state.is_none(), "the gesture ends on release");
    }

    /// M-016: double-clicking the grip collapses and expands the item row.
    #[test]
    fn double_clicking_the_grip_toggles_the_collapsed_row() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        bar.add_action("a", "A");
        let grip = bar.drag_band();

        bar.handle_event(&Event::mouse_double_click(grip.x + 2, grip.y + 2, 1, 0));
        assert!(bar.is_collapsed());
        assert_eq!(bar.item_bands()[0], Rect::new(0, 0, 0, 0), "no item box while collapsed");
        assert!(bar.hit_item(Point::new(10, 10)).is_none());

        bar.handle_event(&Event::mouse_double_click(grip.x + 2, grip.y + 2, 1, 0));
        assert!(!bar.is_collapsed(), "the same gesture expands it again");
    }

    /// The customize affordance is opt-in and reports its press.
    #[test]
    fn the_customize_affordance_is_opt_in_and_reports_a_press() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        bar.add_action("a", "A");
        assert!(bar.customize_button_rect().is_none(), "off by default");
        bar.set_editable(true);
        let rect = bar.customize_button_rect().expect("editable strips show the handle");

        let presses = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&presses);
        bar.customize_requested.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        bar.handle_event(&Event::mouse_press(rect.x + 2, rect.y + 2, 1));
        assert_eq!(presses.load(Ordering::SeqCst), 1);
    }

    /// Icon-only presentation paints the icon instead of the label.
    #[test]
    fn icon_only_presentation_hides_the_label() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        let index = bar.add_action("a", "Open");
        bar.items[index].set_icon(Some("O".to_string()));
        assert_eq!(bar.button_style(), ToolBarButtonStyle::TextOnly, "text is the default");
        let text_only = crate::widget::svg::render_to_svg(&mut bar);

        bar.set_button_style(ToolBarButtonStyle::IconOnly);
        let icon_only = crate::widget::svg::render_to_svg(&mut bar);
        assert_ne!(text_only, icon_only, "the style must reach the painter");

        bar.set_button_style(ToolBarButtonStyle::TextBesideIcon);
        let beside = crate::widget::svg::render_to_svg(&mut bar);
        assert_ne!(beside, icon_only);
    }

    /// Adding an action creates a button that both reflects and triggers it.
    #[test]
    fn a_linked_action_mirrors_the_button_and_is_triggered_by_it() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut action = Action::new("Save", Rect::new(0, 0, 80, 24));
        action.set_command_id("save");
        action.set_checkable(true);
        action.set_checked(true);
        let fired = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&fired);
        action.triggered.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        let mut bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        let index = bar.add_action_ref(&action);
        assert_eq!(bar.items()[index].id(), "save");
        assert_eq!(bar.items()[index].text(), "Save");
        assert!(bar.items()[index].is_checkable() && bar.items()[index].is_checked());

        let band = bar.item_bands()[index];
        bar.handle_event(&Event::mouse_press(band.x + 2, band.y + 2, 1));
        assert_eq!(fired.load(Ordering::SeqCst), 1, "pressing the item triggers the action");
        assert!(!bar.items()[index].is_checked(), "and the action's toggle drives the button");
    }

    /// The action's own change notification repaints the strip.
    #[test]
    fn an_action_change_requests_a_repaint_of_the_toolbar() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut action = Action::new("Open", Rect::new(0, 0, 80, 24));
        let mut bar = ToolBar::new(Rect::new(0, 0, 240, 36));
        let redraws = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&redraws);
        bar.base.redraw_requested_signal().connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        bar.add_action_ref(&action);
        redraws.store(0, Ordering::SeqCst);

        action.set_text("Open Recent");
        assert!(redraws.load(Ordering::SeqCst) >= 1, "Action::changed must repaint the strip");
    }

    /// Positional insertion, removal and id lookup keep the item list consistent.
    #[test]
    fn items_can_be_inserted_and_removed_by_position_and_action() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 300, 36));
        bar.add_action("a", "A");
        bar.add_action("c", "C");
        let at = bar.insert_item(1, ToolBarItem::new("b", "B"));
        assert_eq!(at, 1);
        assert_eq!(bar.items().iter().map(ToolBarItem::text).collect::<Vec<_>>(), ["A", "B", "C"]);

        let removed = bar.remove_item(1).expect("an in-range index returns the item");
        assert_eq!(removed.text(), "B");
        assert!(bar.remove_item(99).is_none());

        let action = Action::new("Save", Rect::new(0, 0, 80, 24));
        let index = bar.add_action_ref(&action);
        let id = bar.items()[index].id().to_string();
        assert!(bar.remove_action(&id), "the linked item is removed by its id");
        assert!(!bar.remove_action(&id));
    }

    /// A break starts a new line, and a restored state reproduces the item set.
    #[test]
    fn a_tool_bar_break_wraps_and_the_state_round_trips() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 300, dimensions::TOOLBAR_HEIGHT));
        bar.add_action("a", "A");
        bar.add_tool_bar_break();
        bar.add_action("b", "B");
        bar.add_separator();
        bar.set_orientation(ToolBarOrientation::Vertical);
        bar.set_icon_size(32.0);
        bar.set_editable(true);

        assert_eq!(bar.line_count(), 2);
        let bands = bar.item_bands();
        // Vertical: the break starts a new column, so B is right of A, not below it.
        assert_eq!(bands[2].x, bands[0].x + bands[0].width as i32);
        assert_eq!(bands[2].y, bands[0].y);
        assert_eq!(bands[1].width, 0, "the break itself owns no pixels");

        let saved = bar.save_state();
        let mut restored = ToolBar::new(Rect::new(0, 0, 300, dimensions::TOOLBAR_HEIGHT));
        assert!(restored.restore_state(&saved));
        assert_eq!(restored.items().len(), bar.items().len());
        assert_eq!(restored.orientation(), ToolBarOrientation::Vertical);
        assert_eq!(restored.icon_size(), 32.0);
        assert!(restored.is_editable());
        assert!(restored.items()[1].is_line_break());
        assert_eq!(restored.items()[2].text(), "B");
        assert!(restored.items()[3].is_separator());

        assert!(!restored.restore_state(b"nope"), "a foreign blob is refused");
        assert!(!restored.restore_state(&saved[..8]), "so is a truncated one");
        assert_eq!(restored.items().len(), 4, "a refused restore leaves the state intact");
    }

    /// MT-001: a hosted widget is laid out after the action items and owns the pointer inside
    /// its own box, so a press there is the widget's press rather than the toolbar's.
    #[test]
    fn a_hosted_widget_gets_a_band_and_receives_its_own_press() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut bar = ToolBar::new(Rect::new(0, 0, 300, dimensions::TOOLBAR_HEIGHT));
        bar.add_action("open", "Open");
        let button =
            crate::widget::base_widgets::button::Button::new("Go".to_string(), Rect::default());
        let pressed = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&pressed);
        button.pressed_signal.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        assert!(bar.add_widget("hosted", Box::new(button)));
        assert!(
            !bar.add_widget(
                "hosted",
                Box::new(crate::widget::base_widgets::button::Button::new(
                    "X".to_string(),
                    Rect::default(),
                ))
            ),
            "a duplicate hosted id is refused"
        );

        let _ = crate::widget::svg::render_to_svg(&mut bar);
        let band = bar.widget_band("hosted").expect("the hosted widget is laid out");
        assert!(
            band.x >= bar.item_bands()[0].x + bar.item_bands()[0].width as i32,
            "the hosted widget follows the action items"
        );

        bar.handle_event(&crate::event::Event::MousePress {
            pos: crate::core::Point::new(band.x + 2, band.y + 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(pressed.load(Ordering::SeqCst), 1, "the hosted button received the press");

        assert!(bar.remove_widget("hosted").is_some());
        assert!(bar.widget_band("hosted").is_none(), "a removed widget has no band");
    }

    /// RW-2: an id-backed item is laid out in the strip and released on removal, while the
    /// mounted control keeps its own paint path through the widget tree.
    #[test]
    fn an_id_backed_item_is_laid_out_and_removed() {
        let widget = crate::widget::runtime::register(Box::new(
            crate::widget::base_widgets::button::Button::new(
                "Go".to_string(),
                Rect::new(0, 0, 40, 20),
            ),
        ))
        .expect("the control mounts");

        let mut bar = ToolBar::new(Rect::new(0, 0, 300, dimensions::TOOLBAR_HEIGHT));
        bar.add_action("open", "Open");
        assert!(bar.add_widget_item("hosted-id", widget));
        assert_eq!(bar.widget_id("hosted-id"), Some(widget));
        assert!(!bar.add_widget_item("hosted-id", widget), "a duplicate id is refused");

        let _ = crate::widget::svg::render_to_svg(&mut bar);
        let band = bar.widget_band("hosted-id").expect("the id-backed item is laid out");
        assert_eq!(
            crate::widget_geometry(widget),
            Some((band.x, band.y, band.width, band.height)),
            "the control is placed in its band"
        );

        assert_eq!(bar.remove_widget_item("hosted-id"), Some(widget));
        assert!(bar.widget_band("hosted-id").is_none());
        crate::widget::runtime::unregister(widget);
    }
}
#[cfg(test)]
mod label_tests {
    use super::*;

    /// A single item can be relabelled without rebuilding the strip (feedback C-5).
    ///
    /// The host used to have to `clear` and re-insert every item in order to change one label on
    /// an i18n reload. The setters leave the action id, enabled/checked state and link untouched.
    #[test]
    fn one_item_label_can_be_replaced_in_place() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 300, dimensions::TOOLBAR_HEIGHT));
        bar.add_action("open", "Open");
        bar.add_action("save", "Save");
        bar.set_item_enabled(1, false);

        assert!(bar.set_item_text(0, "Ouvrir"));
        assert_eq!(bar.items()[0].text(), "Ouvrir");
        assert_eq!(bar.items()[0].id(), "open", "the action id is what a click carries");
        assert!(!bar.set_item_text(9, "missing"), "an out-of-range index is refused");
        assert_eq!(bar.items()[1].id(), "save");
        assert_eq!(bar.item_enabled(1), Some(false), "other item state is untouched");

        bar.item_mut(1).expect("item 1 exists").set_text("Enregistrer");
        assert_eq!(bar.items()[1].text(), "Enregistrer");
        assert!(bar.item_mut(9).is_none());
    }

    /// Items past the overflow boundary have no strip band.
    ///
    /// # The defect this pins
    ///
    /// `compute_item_bands` stopped at the leading edge but gave every remaining item a
    /// full rect. The first hidden row then painted under the chevron while also appearing
    /// in its popup, and hosted widgets started after the strip's own end.
    #[test]
    fn hidden_tail_items_have_no_band_and_widgets_start_inside_the_strip() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 300, dimensions::TOOLBAR_HEIGHT));
        for index in 0..16 {
            bar.add_action(format!("id{index}"), format!("T{index}"));
        }
        bar.add_widget(
            "hosted",
            Box::new(crate::widget::Label::new("widget".to_string(), Rect::new(0, 0, 10, 10))),
        );
        assert!(bar.is_overflowing());

        let capacity = bar.effective_capacity();
        let bands = bar.item_bands();
        assert!(capacity < bar.items().len(), "the fixture must overflow");
        for (index, band) in bands.iter().enumerate().skip(capacity) {
            assert_eq!(
                *band,
                Rect::new(0, 0, 0, 0),
                "item {index} is hidden and must have no strip band"
            );
        }

        let chevron = bar.overflow_button_rect().expect("overflow has an affordance");
        let last = bands[capacity - 1];
        assert!(
            last.x + last.width as i32 <= chevron.x,
            "the last visible item must end before the chevron: {last:?} vs {chevron:?}"
        );

        let _ = crate::widget::svg::render_to_svg(&mut bar);
        let hosted = bar.widget_bands[0].1;
        let strip = bar.band_rect();
        assert!(
            hosted.x >= strip.x && hosted.x < strip.x + strip.width as i32,
            "a hosted widget must start inside the strip, not past its end: {hosted:?} vs {strip:?}"
        );
    }

    /// Mutating the items closes an open overflow popup instead of leaving stale indices.
    #[test]
    fn mutating_items_closes_the_overflow_popup() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 300, dimensions::TOOLBAR_HEIGHT));
        for index in 0..16 {
            bar.add_action(format!("id{index}"), format!("T{index}"));
        }
        let chevron = bar.overflow_button_rect().expect("overflow has an affordance");
        bar.handle_event(&Event::mouse_press(chevron.x + 2, chevron.y + 2, 1));
        assert!(bar.overflow_popup.is_some(), "the chevron opens the popup");

        bar.remove_item(0);
        assert!(
            bar.overflow_popup.is_none(),
            "a removal invalidates the popup's source indices and must close it"
        );
    }

    /// A pointer at `i32::MIN` measures a reorder distance instead of panicking.
    #[test]
    fn a_reorder_move_at_a_minimum_coordinate_does_not_panic() {
        let mut bar = ToolBar::new(Rect::new(0, 0, 300, dimensions::TOOLBAR_HEIGHT));
        bar.set_editable(true);
        bar.add_action("a", "A");
        bar.add_action("b", "B");
        bar.add_action("c", "C");
        let band = bar.item_bands()[0];
        let press = Point::new(band.x + 2, band.y + 2);
        bar.handle_event(&Event::MousePress { pos: press, button: 1, modifiers: 0 });
        assert!(bar.reorder_state.is_some(), "an editable press starts a reorder");

        bar.handle_event(&Event::MouseMove { pos: Point::new(i32::MIN, press.y) });
        assert!(bar.reorder_state.is_some(), "the gesture survives the extreme pointer");
    }
}
