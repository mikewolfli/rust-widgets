// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use crate::compat::{lock, HashMap, Mutex, OnceLock, String, Vec};
use crate::core::ObjectId;
use crate::widget::capability::types::CapabilityValue;
use crate::widget::WidgetKind;

// ─── Cross‑platform A11y role enumeration ───────────────────────────────

/// Comprehensive accessibility role enumeration covering all standard UI
/// element types. Maps to platform-specific roles (NSAccessibilityRole on
/// macOS, UIA control types on Windows, AT-SPI roles on Linux).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum A11yRole {
    /// Role could not be determined, or the widget has no meaningful
    /// accessibility role. This is the default and the fallback used by the
    /// [`WidgetKind`] conversions for unmapped kinds.
    #[default]
    Unknown,
    /// Push button.
    Button,
    /// Static text label.
    Label,
    /// Editable text field.
    TextField,
    /// Check box (binary or tri-state).
    CheckBox,
    /// Radio button.
    RadioButton,
    /// Range slider.
    Slider,
    /// Progress indicator (determinate or indeterminate).
    ProgressBar,
    /// List control.
    List,
    /// Table (grid of rows and columns).
    Table,
    /// Image / graphic.
    Image,
    /// Hyperlink.
    Link,
    /// Heading (h1–h6).
    Heading,
    /// Paragraph / block of text.
    Paragraph,
    /// Generic grouping container.
    Group,
    /// Top-level window.
    Window,
    /// Dialog / modal overlay.
    Dialog,
    /// Menu bar.
    Menu,
    /// Menu item.
    MenuItem,
    /// Tab control.
    Tab,
    /// On/off switch.
    Switch,
    /// Alert / notification.
    Alert,
    /// Combo box (dropdown selection).
    ComboBox,
    /// Spin button (numeric stepper).
    SpinButton,
    /// Status bar.
    StatusBar,
    /// Tooltip.
    ToolTip,
    /// Tree control.
    Tree,
}

impl A11yRole {
    /// The canonical, lower-case underscore-separated token for this role.
    ///
    /// These tokens are the spelling accepted by [`A11yRole::from_name`] and by the
    /// designer's `a11y_role` property. They are deliberately separate from the Rust
    /// variant names: a host reads and writes them over the property contract, where a
    /// `"radio_button"` spelling is the convention the rest of the crate uses.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Button => "button",
            Self::Label => "label",
            Self::TextField => "text_field",
            Self::CheckBox => "check_box",
            Self::RadioButton => "radio_button",
            Self::Slider => "slider",
            Self::ProgressBar => "progress_bar",
            Self::List => "list",
            Self::Table => "table",
            Self::Image => "image",
            Self::Link => "link",
            Self::Heading => "heading",
            Self::Paragraph => "paragraph",
            Self::Group => "group",
            Self::Window => "window",
            Self::Dialog => "dialog",
            Self::Menu => "menu",
            Self::MenuItem => "menu_item",
            Self::Tab => "tab",
            Self::Switch => "switch",
            Self::Alert => "alert",
            Self::ComboBox => "combo_box",
            Self::SpinButton => "spin_button",
            Self::StatusBar => "status_bar",
            Self::ToolTip => "tool_tip",
            Self::Tree => "tree",
        }
    }

    /// Parses a token produced by [`A11yRole::name`], or `None` when it is not one.
    ///
    /// Matching is exact and case-sensitive, mirroring [`crate::widget::IconName::from_name`]:
    /// `"Button"` and `"text field"` are rejected rather than guessed at. A caller that wants a
    /// tolerant parse should normalise its input first and keep the decision at that boundary
    /// rather than asking this function to accept several spellings.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "unknown" => Some(Self::Unknown),
            "button" => Some(Self::Button),
            "label" => Some(Self::Label),
            "text_field" => Some(Self::TextField),
            "check_box" => Some(Self::CheckBox),
            "radio_button" => Some(Self::RadioButton),
            "slider" => Some(Self::Slider),
            "progress_bar" => Some(Self::ProgressBar),
            "list" => Some(Self::List),
            "table" => Some(Self::Table),
            "image" => Some(Self::Image),
            "link" => Some(Self::Link),
            "heading" => Some(Self::Heading),
            "paragraph" => Some(Self::Paragraph),
            "group" => Some(Self::Group),
            "window" => Some(Self::Window),
            "dialog" => Some(Self::Dialog),
            "menu" => Some(Self::Menu),
            "menu_item" => Some(Self::MenuItem),
            "tab" => Some(Self::Tab),
            "switch" => Some(Self::Switch),
            "alert" => Some(Self::Alert),
            "combo_box" => Some(Self::ComboBox),
            "spin_button" => Some(Self::SpinButton),
            "status_bar" => Some(Self::StatusBar),
            "tool_tip" => Some(Self::ToolTip),
            "tree" => Some(Self::Tree),
            _ => None,
        }
    }

    /// Every role, in declaration order.
    ///
    /// The designer's role picker and any host-side match that used to be maintained by hand
    /// iterate this array instead. Like [`crate::widget::IconName::ALL`], it is the single list
    /// the round-trip test walks, so a role added to the enum cannot be forgotten here without
    /// failing that test.
    pub const ALL: [A11yRole; 27] = [
        Self::Unknown,
        Self::Button,
        Self::Label,
        Self::TextField,
        Self::CheckBox,
        Self::RadioButton,
        Self::Slider,
        Self::ProgressBar,
        Self::List,
        Self::Table,
        Self::Image,
        Self::Link,
        Self::Heading,
        Self::Paragraph,
        Self::Group,
        Self::Window,
        Self::Dialog,
        Self::Menu,
        Self::MenuItem,
        Self::Tab,
        Self::Switch,
        Self::Alert,
        Self::ComboBox,
        Self::SpinButton,
        Self::StatusBar,
        Self::ToolTip,
        Self::Tree,
    ];

    /// The canonical token of every role, in declaration order.
    pub fn all_names() -> [&'static str; 27] {
        let mut names = [""; 27];
        let mut index = 0;
        while index < Self::ALL.len() {
            names[index] = Self::ALL[index].name();
            index += 1;
        }
        names
    }
}

// ─── Per-widget role overrides ──────────────────────────────────────────

/// A process-wide map of widget id to an explicit accessibility role.
///
/// # Why a registry rather than a field on every control
///
/// The role is derived from [`WidgetKind`] in [`A11yState::from_widget`]. A designer-authored
/// control may need a role its kind cannot express — a `Button` whose author declared it a
/// `Switch`, for example — but the widget trait's object-safe surface is not the place to grow a
/// setter per a11y field, and editing every control to carry one unused slot would be the
/// parallel-storage shape this codebase avoids. The registry keys by the widget's stable
/// [`ObjectId`], which is already the identity the a11y tree uses, so the override reaches the
/// same node the tree registers.
///
/// The entry is deliberately *not* removed when a widget is dropped: nothing here observes widget
/// lifetimes. Callers that destroy controls must call [`clear_widget_a11y_role`] (or use
/// [`clear_all_widget_a11y_roles`] when tearing down a document); an id is never reused by the
/// runtime, so a stale entry can only be a leak, never a wrong answer for a different widget.
fn role_overrides() -> &'static Mutex<HashMap<ObjectId, A11yRole>> {
    static OVERRIDES: OnceLock<Mutex<HashMap<ObjectId, A11yRole>>> = OnceLock::new();
    OVERRIDES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Sets an explicit accessibility role for `id`, returning the value it replaced.
///
/// The override wins over the role derived from [`WidgetKind`]. This is the runtime half of the
/// designer's `a11y_role` property: the capability layer exposes the property name and the
/// coordinator writes it through, while this function is what [`A11yState::from_widget`] reads.
pub fn set_widget_a11y_role(id: ObjectId, role: A11yRole) -> Option<A11yRole> {
    lock(role_overrides()).insert(id, role)
}

/// The explicit role set for `id`, if any.
pub fn widget_a11y_role(id: ObjectId) -> Option<A11yRole> {
    lock(role_overrides()).get(&id).copied()
}

/// Removes the explicit role for `id`, returning the value that was stored.
pub fn clear_widget_a11y_role(id: ObjectId) -> Option<A11yRole> {
    lock(role_overrides()).remove(&id)
}

/// Removes every explicit role. Intended for a document/application teardown.
pub fn clear_all_widget_a11y_roles() {
    lock(role_overrides()).clear();
}

/// The role an accessibility node should report for `id`: the explicit override when one exists,
/// otherwise the role derived from `kind`.
pub fn resolved_a11y_role(id: ObjectId, kind: WidgetKind) -> A11yRole {
    widget_a11y_role(id).unwrap_or_else(|| A11yRole::from(kind))
}

// ─── Accessibility state ────────────────────────────────────────────────

/// Full accessibility state for a single node in the accessibility tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct A11yState {
    /// Semantic role of this node.
    pub role: A11yRole,
    /// Accessible name (label) for screen readers.
    pub label: String,
    /// Longer description / help text.
    pub description: String,
    /// Whether the element is enabled for interaction.
    pub enabled: bool,
    /// Whether the element currently has keyboard focus.
    pub focused: bool,
    /// Whether the element is selected (list items, table rows, etc.).
    pub selected: bool,
    /// Whether the element is expanded (tree nodes, disclosure triangles).
    pub expanded: bool,
    /// Current value (slider position, progress percent, text content).
    ///
    /// Empty means "this element has no value", which is a different statement from "its value is
    /// zero": a screen reader must not announce a value for a plain button.
    pub value: String,
    /// Whether the element is checked, for roles that have a checked state.
    ///
    /// `None` means the role has no checked state at all (a button or a slider); `Some(false)` is a
    /// checkbox that is genuinely off. Collapsing those two into a bool is what makes a screen reader
    /// announce "unchecked" for controls that are not checkable.
    pub checked: Option<bool>,
    /// Whether a partially-checked element is in the mixed state.
    ///
    /// Only meaningful alongside `checked(Some(true))`; a tri-state parent whose children are partly
    /// selected is the canonical case, and it is neither on nor off.
    pub mixed: bool,
    /// Child node IDs in traversal order.
    pub children: Vec<ObjectId>,
}

/// A single node in the accessibility tree, combining an [`A11yState`] with
/// its stable [`ObjectId`].
#[derive(Debug, Clone)]
pub struct A11yNode {
    /// Stable object identifier.
    pub id: ObjectId,
    /// Accessibility state payload.
    pub state: A11yState,
}

impl A11yNode {
    /// Construct a new accessibility node.
    pub fn new(id: ObjectId, state: A11yState) -> Self {
        Self { id, state }
    }
}

impl A11yState {
    #[cfg(all(target_os = "macos", widgets_unstripped))]
    pub(crate) fn checked_from_widget<W: crate::widget::Widget + ?Sized>(
        widget: &W,
    ) -> Option<(bool, bool)> {
        let mut state = Self::default();
        state.fill_checked_from_contract(widget.properties_dyn());
        state.checked.map(|checked| (checked, state.mixed))
    }

    /// Derives a node's state from a control, filling every field the control can answer.
    ///
    /// # Why this is a constructor here and not a method on each control
    ///
    /// `A11yState` had eleven fields and, in production code, **no producer at all**: `grep
    /// "A11yState {"` found the tree, the provider and the tests, so the struct was
    /// constructible but nothing ever built one from a live control. That is why `checked` and
    /// `mixed` were always `None`/`false` even for a check box — not because a control declined to
    /// report its state, but because **no code ever asked it**.
    ///
    /// Putting the derivation next to the state it fills (rather than in the trait, or once per
    /// control) means the mapping from the property contract to the a11y fields exists exactly once,
    /// and a control added later is announced correctly without editing anything.
    ///
    /// # How checked is resolved
    ///
    /// Through the control's own **property contract**, the same source [`crate::widget::Widget::accessible_value`]
    /// reads, so the two cannot disagree about what the control is showing:
    ///
    /// * `checked` (`Bool`) — what a check box, radio button or switch publishes;
    /// * `state` (`String`, `unchecked`/`partiallychecked`/`checked`) — what the tri-state check box
    ///   publishes, and the only spelling that can express *mixed*;
    /// * `current_index`/`selection` — not consulted, because "selected" is a different a11y state
    ///   with its own field.
    ///
    /// A control that publishes none of them gets `checked: None`, which is the statement a screen
    /// reader needs: "this role has no checked state". Reporting `Some(false)` instead would make an
    /// unchecked box and a push button announce identically.
    pub fn from_widget<W: crate::widget::Widget + ?Sized>(widget: &W) -> Self {
        let kind = widget.kind();
        let mut state = Self {
            role: resolved_a11y_role(widget.id(), kind),
            label: widget.accessible_name(),
            description: widget.accessible_description(),
            enabled: widget.is_enabled(),
            focused: widget.base().focus_reason().is_some(),
            value: widget.accessible_value(),
            children: widget.children().to_vec(),
            ..Default::default()
        };
        state.fill_checked_from_contract(widget.properties_dyn());
        state
    }

    /// Fills `checked`/`mixed` from the control's published properties, if it publishes any.
    ///
    /// Split out because it is the one part of [`Self::from_widget`] with real branching, and because a
    /// test can drive it with a synthetic contract rather than having to build a control of every kind.
    fn fill_checked_from_contract(
        &mut self,
        properties: Option<&dyn crate::widget::capability::WidgetProperties>,
    ) {
        let Some(properties) = properties else {
            return;
        };
        if matches!(properties.get("checkable"), Ok(CapabilityValue::Bool(false))) {
            return;
        }
        // The tri-state spelling wins when present, because it is strictly more informative: a
        // `state`-carrying control also publishes `checked`, and `checked == true` cannot say "mixed".
        if let Ok(CapabilityValue::String(token)) = properties.get("state") {
            match crate::widget::capability::coercion::normalize_key(&token).as_str() {
                "checked" => {
                    self.checked = Some(true);
                    self.mixed = false;
                    return;
                }
                "partiallychecked" => {
                    self.checked = Some(true);
                    self.mixed = true;
                    return;
                }
                "unchecked" => {
                    self.checked = Some(false);
                    self.mixed = false;
                    return;
                }
                // Other controls use `state` for interaction, not the check-state vocabulary.
                _ => {}
            }
        }
        if let Ok(CapabilityValue::Bool(checked)) = properties.get("checked") {
            self.checked = Some(checked);
            // A binary control has no partial state; leaving `mixed` as it was would let a stale true
            // survive a write back to the binary form.
            self.mixed = false;
        }
    }
}

// ─── Accessibility tree ─────────────────────────────────────────────────

/// Manages a tree of [`A11yNode`]s for screen reader and assistive technology
/// navigation. Provides insertion, removal, update, query, and focus-tracking
/// operations.
#[derive(Debug, Clone)]
pub struct A11yTree {
    nodes: HashMap<ObjectId, A11yNode>,
    root_id: Option<ObjectId>,
    focus_order: Vec<ObjectId>,
    focus_index: usize,
}

crate::impl_default_via_new!(A11yTree);

impl A11yTree {
    /// Create an empty accessibility tree.
    pub fn new() -> Self {
        Self { nodes: HashMap::new(), root_id: None, focus_order: Vec::new(), focus_index: 0 }
    }

    /// Register a new node in the tree. If the node's `id` already exists,
    /// it is overwritten. If this is the first node added, it becomes the root.
    pub fn register_node(&mut self, node: A11yNode) {
        let is_first = self.nodes.is_empty();
        self.nodes.insert(node.id, node.clone());
        if is_first {
            self.root_id = Some(node.id);
        }
        // Rebuild focus order whenever the tree changes.
        self.rebuild_focus_order();
    }

    /// Remove a node and all its descendants from the tree.
    pub fn unregister_node(&mut self, id: ObjectId) -> bool {
        if self.nodes.contains_key(&id) {
            let mut removed = HashMap::new();
            removed.insert(id, ());
            for descendant in self.collect_descendants(id) {
                removed.insert(descendant, ());
            }

            for node in self.nodes.values_mut() {
                node.state.children.retain(|child| !removed.contains_key(child));
            }
            self.nodes.retain(|node_id, _| !removed.contains_key(node_id));
            if self.root_id.is_some_and(|root_id| removed.contains_key(&root_id)) {
                self.root_id = self.nodes.keys().next().copied();
            }
            self.rebuild_focus_order();
            true
        } else {
            false
        }
    }

    /// Update the state of an existing node. Returns `true` if the node was found.
    pub fn update_node(&mut self, id: ObjectId, state: A11yState) -> bool {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.state = state;
            self.rebuild_focus_order();
            true
        } else {
            false
        }
    }

    /// Find all nodes matching a given role.
    pub fn find_by_role(&self, role: A11yRole) -> Vec<&A11yNode> {
        self.nodes.values().filter(|n| n.state.role == role).collect()
    }

    /// Query nodes by a predicate on their state.
    pub fn query(&self, predicate: impl Fn(&A11yState) -> bool) -> Vec<&A11yNode> {
        self.nodes.values().filter(|n| predicate(&n.state)).collect()
    }

    /// Move focus to the next focusable node in traversal order.
    /// Returns the focused node's ID, or `None` if the tree is empty.
    pub fn focus_next(&mut self) -> Option<ObjectId> {
        if self.focus_order.is_empty() {
            return None;
        }
        self.focus_index = (self.focus_index + 1) % self.focus_order.len();
        let id = self.focus_order[self.focus_index];
        // Update the focused flag on the node.
        self.set_focused(id);
        Some(id)
    }

    /// Move focus to the previous focusable node in traversal order.
    /// Returns the focused node's ID, or `None` if the tree is empty.
    pub fn focus_previous(&mut self) -> Option<ObjectId> {
        if self.focus_order.is_empty() {
            return None;
        }
        if self.focus_index == 0 {
            self.focus_index = self.focus_order.len() - 1;
        } else {
            self.focus_index -= 1;
        }
        let id = self.focus_order[self.focus_index];
        self.set_focused(id);
        Some(id)
    }

    /// Get a reference to a node by its ID.
    pub fn get(&self, id: ObjectId) -> Option<&A11yNode> {
        self.nodes.get(&id)
    }

    /// Get a mutable reference to a node by its ID.
    pub fn get_mut(&mut self, id: ObjectId) -> Option<&mut A11yNode> {
        self.nodes.get_mut(&id)
    }

    /// Return the current root node ID, if any.
    pub fn root_id(&self) -> Option<ObjectId> {
        self.root_id
    }

    /// Return the number of nodes in the tree.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` if the tree is empty.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Iterate over all registered nodes.
    pub fn iter(&self) -> impl Iterator<Item = &A11yNode> {
        self.nodes.values()
    }

    // ── Internal helpers ──

    /// Collect all registered descendants for a node without revisiting cyclic or duplicate edges.
    fn collect_descendants(&self, parent_id: ObjectId) -> Vec<ObjectId> {
        let mut result = Vec::new();
        let mut visited = HashMap::new();
        visited.insert(parent_id, ());
        let mut pending = self
            .nodes
            .get(&parent_id)
            .map(|parent| parent.state.children.clone())
            .unwrap_or_default();

        while let Some(id) = pending.pop() {
            if visited.insert(id, ()).is_some() {
                continue;
            }
            if let Some(node) = self.nodes.get(&id) {
                result.push(id);
                pending.extend(node.state.children.iter().copied());
            }
        }
        result
    }

    /// Rebuild the flat focus-traversal order from the tree hierarchy (DFS).
    fn rebuild_focus_order(&mut self) {
        let mut order = Vec::new();
        if let Some(root_id) = self.root_id {
            let mut visited = HashMap::new();
            let mut pending = Vec::new();
            pending.push(root_id);
            while let Some(id) = pending.pop() {
                if visited.insert(id, ()).is_some() {
                    continue;
                }
                let Some(node) = self.nodes.get(&id) else {
                    continue;
                };
                order.push(id);
                pending.extend(node.state.children.iter().rev().copied());
            }
        }
        self.focus_order = order;
        // Clamp the focus index.
        if !self.focus_order.is_empty() {
            self.focus_index = self.focus_index.min(self.focus_order.len() - 1);
        } else {
            self.focus_index = 0;
        }
    }

    /// Set the focused flag on one node and clear it on all others.
    fn set_focused(&mut self, target_id: ObjectId) {
        for node in self.nodes.values_mut() {
            node.state.focused = node.id == target_id;
        }
    }
}

// ─── Cross‑platform A11y provider trait ─────────────────────────────────

/// High-level provider for screen reader integration.
///
/// Implementations manage an [`A11yTree`], announce events to the platform's
/// native accessibility API, and coordinate with the [`AccessibilityBridge`]
/// for widget-level property sync.
pub trait A11yProvider: Send + Sync {
    /// Register a widget as an accessibility node. Returns the node's ID.
    fn register_widget(&mut self, id: ObjectId, state: A11yState);
    /// Remove a widget from the accessibility tree.
    fn unregister_widget(&mut self, id: ObjectId) -> bool;
    /// Update the state for an already-registered widget.
    fn update_widget_state(&mut self, id: ObjectId, state: A11yState) -> bool;
    /// Announce a message to the screen reader (e.g., "login successful").
    fn announce(&self, message: &str);
    /// Returns the current focus order as a slice of node IDs.
    fn focus_order(&self) -> Vec<ObjectId>;
    /// Move focus to the next element. Returns the newly focused node ID.
    fn focus_next(&mut self) -> Option<ObjectId>;
    /// Move focus to the previous element. Returns the newly focused node ID.
    fn focus_previous(&mut self) -> Option<ObjectId>;
    /// Return a reference to the internal accessibility tree.
    fn tree(&self) -> &A11yTree;
    /// Return a mutable reference to the internal accessibility tree.
    fn tree_mut(&mut self) -> &mut A11yTree;
}

// ─── Legacy role type (kept for backward compatibility) ──────────────────

/// Accessibility role types corresponding to platform-specific roles.
///
/// This is the older role enum kept for backward compatibility. New code
/// should prefer [`A11yRole`] for a more comprehensive set of roles.
///
/// Because it is the coarser of the two, several [`A11yRole`] variants collapse
/// onto the same entry here; see the [`From<A11yRole>`](AccessibleRole::from)
/// implementation for the exact mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccessibleRole {
    /// Push button, including toggle-style buttons and switches.
    Button,
    /// Check box, binary or tri-state.
    CheckBox,
    /// Dropdown selection control.
    ComboBox,
    /// Dialog or modal overlay; also covers alerts.
    Dialog,
    /// Generic grouping container.
    Group,
    /// Image or graphic.
    Image,
    /// Static text label.
    Label,
    /// Hyperlink.
    Link,
    /// List control; its rows are [`AccessibleRole::ListItem`].
    ListItem,
    /// One row of a [`AccessibleRole::List`].
    List,
    /// Pop-up menu.
    MenuBar,
    /// Menu bar.
    Menu,
    /// One entry of a [`AccessibleRole::Menu`].
    MenuItem,
    /// Progress indicator, determinate or indeterminate.
    ProgressBar,
    /// Radio button.
    RadioButton,
    /// Scroll bar.
    ScrollBar,
    /// Range slider.
    Slider,
    /// Numeric stepper.
    SpinButton,
    /// Draggable splitter between panes.
    Splitter,
    /// Non-editable text; also covers headings and paragraphs.
    StaticText,
    /// Tab control; its pages are [`AccessibleRole::TabGroup`].
    TabGroup,
    /// Tab bar grouping a set of pages.
    Tab,
    /// Table, i.e. a grid of rows and columns.
    Table,
    /// Editable text field.
    TextField,
    /// Tool bar.
    ToolBar,
    /// Tree control; its nodes are [`AccessibleRole::TreeItem`].
    TreeItem,
    /// One node of a [`AccessibleRole::Tree`].
    Tree,
    /// Top-level window.
    Window,
    /// Role could not be determined.
    Unknown,
}

/// Collapses the richer [`A11yRole`] onto this legacy enum.
///
/// Several distinct roles share a target because this enum has no equivalent:
/// `Label`, `Heading`, and `Paragraph` all become
/// [`AccessibleRole::StaticText`]; `Alert` becomes [`AccessibleRole::Dialog`];
/// `Switch` becomes [`AccessibleRole::Button`]; and `StatusBar` and `ToolTip`
/// become [`AccessibleRole::Group`].
impl From<A11yRole> for AccessibleRole {
    fn from(role: A11yRole) -> Self {
        match role {
            A11yRole::Button => AccessibleRole::Button,
            A11yRole::Label | A11yRole::Heading | A11yRole::Paragraph => AccessibleRole::StaticText,
            A11yRole::TextField => AccessibleRole::TextField,
            A11yRole::CheckBox => AccessibleRole::CheckBox,
            A11yRole::RadioButton => AccessibleRole::RadioButton,
            A11yRole::Slider => AccessibleRole::Slider,
            A11yRole::ProgressBar => AccessibleRole::ProgressBar,
            A11yRole::List => AccessibleRole::List,
            A11yRole::Table => AccessibleRole::Table,
            A11yRole::Image => AccessibleRole::Image,
            A11yRole::Link => AccessibleRole::Link,
            A11yRole::Group => AccessibleRole::Group,
            A11yRole::Window => AccessibleRole::Window,
            A11yRole::Dialog | A11yRole::Alert => AccessibleRole::Dialog,
            A11yRole::Menu => AccessibleRole::Menu,
            A11yRole::MenuItem => AccessibleRole::MenuItem,
            A11yRole::Tab => AccessibleRole::Tab,
            A11yRole::Switch => AccessibleRole::Button,
            A11yRole::ComboBox => AccessibleRole::ComboBox,
            A11yRole::SpinButton => AccessibleRole::SpinButton,
            A11yRole::StatusBar => AccessibleRole::Group,
            A11yRole::ToolTip => AccessibleRole::Group,
            A11yRole::Tree => AccessibleRole::Tree,
            A11yRole::Unknown => AccessibleRole::Unknown,
        }
    }
}

// ─── ARIA properties ────────────────────────────────────────────────────

/// ARIA property mapping for accessibility (BLUE11 R7.5).
#[derive(Debug, Clone, Default)]
pub struct AriaProperties {
    /// aria-label — overrides the accessible name.
    pub label: Option<String>,
    /// aria-describedby reference.
    pub described_by: Option<String>,
    /// aria-live region (polite, assertive, off).
    pub live_region: Option<String>,
    /// aria-atomic for live regions.
    pub atomic: bool,
    /// aria-busy state.
    pub busy: bool,
    /// Custom key-value ARIA attributes.
    pub custom: Vec<(String, String)>,
}

// ─── WidgetKind → AccessibleRole mapping ────────────────────────────────

#[cfg(all(not(alloc_frugal), not(embedded_surface)))]
impl From<WidgetKind> for AccessibleRole {
    fn from(kind: WidgetKind) -> Self {
        match kind {
            WidgetKind::Button | WidgetKind::ToggleButton | WidgetKind::ToolButton => {
                AccessibleRole::Button
            }
            WidgetKind::CheckBox | WidgetKind::CheckListBox => AccessibleRole::CheckBox,
            WidgetKind::ComboBox | WidgetKind::FontComboBox => AccessibleRole::ComboBox,
            WidgetKind::Dialog
            | WidgetKind::FileDialog
            | WidgetKind::ColorDialog
            | WidgetKind::FontDialog
            | WidgetKind::InputDialog
            | WidgetKind::ProgressDialog
            | WidgetKind::DirectoryDialog => AccessibleRole::Dialog,
            // `ColorPicker` is an inline control, so its role is the picker itself
            // rather than `Dialog` — which is the whole point of giving it its own
            // kind in BLUE16 phase E-6.
            WidgetKind::ColorPicker => AccessibleRole::Group,
            // A toast carries text a reader should announce; `StaticText` is the role
            // this enum has for that. It is deliberately not `Dialog`: a toast takes
            // no focus and is not modal.
            WidgetKind::Toast => AccessibleRole::StaticText,
            // A splash screen is a status surface that owns the whole window.
            WidgetKind::CandlestickChart => AccessibleRole::Image,
            WidgetKind::VolumeChart => AccessibleRole::Image,
            WidgetKind::DepthChart => AccessibleRole::Image,
            WidgetKind::OrderBook => AccessibleRole::Table,
            WidgetKind::QuoteBoard => AccessibleRole::Table,
            WidgetKind::IndicatorChart => AccessibleRole::Image,
            WidgetKind::SplashScreen => AccessibleRole::Group,
            WidgetKind::Label => AccessibleRole::StaticText,
            WidgetKind::LineEdit | WidgetKind::TextEdit | WidgetKind::RichEdit => {
                AccessibleRole::TextField
            }
            WidgetKind::ListBox | WidgetKind::ListView => AccessibleRole::List,
            WidgetKind::MenuBar => AccessibleRole::MenuBar,
            WidgetKind::Menu | WidgetKind::ContextMenu => AccessibleRole::Menu,
            WidgetKind::MenuItem => AccessibleRole::MenuItem,
            WidgetKind::ProgressBar | WidgetKind::ActivityIndicator => AccessibleRole::ProgressBar,
            WidgetKind::RadioButton => AccessibleRole::RadioButton,
            WidgetKind::ScrollBar => AccessibleRole::ScrollBar,
            WidgetKind::Slider
            | WidgetKind::ScaleSlider
            | WidgetKind::RotaryWheel
            | WidgetKind::Knob
            | WidgetKind::Thermometer
            | WidgetKind::Dial => AccessibleRole::Slider,
            WidgetKind::Counter => AccessibleRole::SpinButton,
            WidgetKind::Plot2D
            | WidgetKind::PolarChart
            | WidgetKind::Chart3D
            | WidgetKind::PlotFigure
            | WidgetKind::ParasitePlot => AccessibleRole::Image,
            WidgetKind::SpinBox | WidgetKind::DoubleSpinBox | WidgetKind::NumberPicker => {
                AccessibleRole::SpinButton
            }
            WidgetKind::TabWidget | WidgetKind::TabBar => AccessibleRole::TabGroup,
            WidgetKind::Table | WidgetKind::DataView => AccessibleRole::Table,
            WidgetKind::ToolBar => AccessibleRole::ToolBar,
            WidgetKind::TreeView => AccessibleRole::Tree,
            WidgetKind::Splitter => AccessibleRole::Splitter,
            WidgetKind::Window => AccessibleRole::Window,
            // BLUE11 new widgets
            WidgetKind::Switch => AccessibleRole::Button,
            WidgetKind::SearchBox => AccessibleRole::TextField,
            WidgetKind::Chip => AccessibleRole::Button,
            WidgetKind::Badge => AccessibleRole::Label,
            WidgetKind::SkeletonLoader => AccessibleRole::Label,
            WidgetKind::FAB => AccessibleRole::Button,
            WidgetKind::RefreshControl => AccessibleRole::Group,
            WidgetKind::BottomSheet => AccessibleRole::Group,
            WidgetKind::BottomNavigationBar => AccessibleRole::TabGroup,
            WidgetKind::NavigationDrawer => AccessibleRole::Group,
            WidgetKind::AppBar => AccessibleRole::Group,
            WidgetKind::MobileDatePicker => AccessibleRole::SpinButton,
            WidgetKind::Divider => AccessibleRole::Group,
            WidgetKind::Stepper => AccessibleRole::SpinButton,
            WidgetKind::Rating => AccessibleRole::Slider,
            WidgetKind::Avatar => AccessibleRole::Image,
            WidgetKind::EmptyState => AccessibleRole::Group,
            WidgetKind::Carousel => AccessibleRole::TabGroup,
            WidgetKind::Frame => AccessibleRole::Group,
            // Companion controls (COMP-01..COMP-20). Each is its own kind, so leaving them on
            // the `Unknown` fallback would have meant a registered, focusable control that
            // assistive technology cannot classify at all.
            WidgetKind::Swatch | WidgetKind::Legend | WidgetKind::DiffFileList => {
                AccessibleRole::List
            }
            WidgetKind::DependencyEditor | WidgetKind::MarkdownOutlinePanel => AccessibleRole::List,
            WidgetKind::ChartTooltip | WidgetKind::ScaleBar => AccessibleRole::StaticText,
            WidgetKind::ZoomControl | WidgetKind::RangePresetBar => AccessibleRole::ToolBar,
            WidgetKind::Compass => AccessibleRole::Button,
            // Containers and hosts: a name for a region rather than an actionable control.
            WidgetKind::FilterRow
            | WidgetKind::TooltipManager
            | WidgetKind::ZoomPanController
            | WidgetKind::ToastHost
            | WidgetKind::TileLoader
            | WidgetKind::TimelineAxis
            | WidgetKind::FindBar
            | WidgetKind::WebFindBar
            | WidgetKind::ShapeCanvas
            | WidgetKind::KanbanCardView
            | WidgetKind::KanbanColumnHeader
            | WidgetKind::GridViewHeader
            | WidgetKind::MenuPanel
            | WidgetKind::SpeedDial
            | WidgetKind::SwipeActions
            | WidgetKind::DrawerSectionHeader
            | WidgetKind::LayerPanel
            | WidgetKind::PlaylistPanel => AccessibleRole::Group,
            // Suite controls registered by `rust-widgets-suites`. A form groups its labelled
            // fields, and a form set pages several forms the way a tab widget pages views —
            // leaving them on the `Unknown` fallback would be the exact defect the COMP-01
            // comment above describes.
            WidgetKind::Form => AccessibleRole::Group,
            WidgetKind::FormSet => AccessibleRole::TabGroup,
            _ => AccessibleRole::Unknown,
        }
    }
}

#[cfg(stripped_widgets)]
impl From<WidgetKind> for AccessibleRole {
    fn from(kind: WidgetKind) -> Self {
        // Mini exposes a core widget subset — map it properly instead of
        // returning Unknown for everything.
        match kind {
            WidgetKind::Button | WidgetKind::Switch => AccessibleRole::Button,
            WidgetKind::CheckBox => AccessibleRole::CheckBox,
            WidgetKind::Label => AccessibleRole::StaticText,
            WidgetKind::LineEdit | WidgetKind::TextArea | WidgetKind::Dropdown => {
                AccessibleRole::TextField
            }
            WidgetKind::ListBox => AccessibleRole::List,
            WidgetKind::ProgressBar => AccessibleRole::ProgressBar,
            WidgetKind::RadioButton => AccessibleRole::RadioButton,
            WidgetKind::ScrollBar => AccessibleRole::ScrollBar,
            WidgetKind::Slider | WidgetKind::Meter | WidgetKind::Arc => AccessibleRole::Slider,
            WidgetKind::SpinBox => AccessibleRole::SpinButton,
            WidgetKind::ComboBox => AccessibleRole::ComboBox,
            WidgetKind::Panel
            | WidgetKind::Frame
            | WidgetKind::GroupBox
            | WidgetKind::ScrollArea
            | WidgetKind::Keyboard => AccessibleRole::Group,
            WidgetKind::Window => AccessibleRole::Window,
            _ => AccessibleRole::Unknown,
        }
    }
}

/// Map [`WidgetKind`] to the newer [`A11yRole`] enum.
#[cfg(all(not(alloc_frugal), not(embedded_surface)))]
impl From<WidgetKind> for A11yRole {
    fn from(kind: WidgetKind) -> Self {
        match kind {
            WidgetKind::Button
            | WidgetKind::ToggleButton
            | WidgetKind::ToolButton
            | WidgetKind::MenuButton
            | WidgetKind::FAB => A11yRole::Button,
            WidgetKind::CheckBox | WidgetKind::CheckListBox => A11yRole::CheckBox,
            WidgetKind::ComboBox
            | WidgetKind::FontComboBox
            | WidgetKind::EditableComboBox
            | WidgetKind::MultiSelectComboBox
            // RW-65: the stripped table mapped `Dropdown` to a text field; a drop-down selector
            // is a combo box in both tables now.
            | WidgetKind::Dropdown => A11yRole::ComboBox,
            WidgetKind::Dialog
            | WidgetKind::FileDialog
            | WidgetKind::ColorDialog
            | WidgetKind::FontDialog
            | WidgetKind::InputDialog
            | WidgetKind::ProgressDialog
            | WidgetKind::DirectoryDialog
            | WidgetKind::FindReplaceDialog
            | WidgetKind::CupertinoAlertDialog
            | WidgetKind::ModalBottomSheet => A11yRole::Dialog,
            WidgetKind::ColorPicker => A11yRole::Group,
            WidgetKind::Toast => A11yRole::Label,
            WidgetKind::CandlestickChart => A11yRole::Image,
            WidgetKind::VolumeChart => A11yRole::Image,
            WidgetKind::DepthChart => A11yRole::Image,
            WidgetKind::OrderBook => A11yRole::Table,
            WidgetKind::QuoteBoard => A11yRole::Table,
            WidgetKind::IndicatorChart => A11yRole::Image,
            WidgetKind::SplashScreen => A11yRole::Group,
            WidgetKind::Label => A11yRole::Label,
            WidgetKind::LineEdit
            | WidgetKind::TextEdit
            | WidgetKind::RichEdit
            | WidgetKind::SearchBox
            | WidgetKind::SearchBar
            | WidgetKind::MaskedEdit
            | WidgetKind::AutoCompleteEdit
            | WidgetKind::FloatingLabel
            // RW-65: `TextArea` was mapped only in the stripped table, so the two tables
            // contradicted each other. A multi-line field has no dedicated A11y role; the
            // editable-text role is the honest one.
            | WidgetKind::TextArea => A11yRole::TextField,
            WidgetKind::ListBox | WidgetKind::ListView | WidgetKind::ImageGallery => A11yRole::List,
            // A scroll bar is a bounded continuous control; the slider role is the closest
            // semantic fit available in this enumeration.
            WidgetKind::ScrollBar => A11yRole::Slider,
            WidgetKind::MenuBar | WidgetKind::Menu => A11yRole::Menu,
            WidgetKind::MenuItem => A11yRole::MenuItem,
            WidgetKind::ProgressBar
            | WidgetKind::ActivityIndicator
            | WidgetKind::ProgressCircle => A11yRole::ProgressBar,
            WidgetKind::RadioButton => A11yRole::RadioButton,
            WidgetKind::Slider
            | WidgetKind::ScaleSlider
            | WidgetKind::RotaryWheel
            | WidgetKind::Knob
            | WidgetKind::Counter
            | WidgetKind::Thermometer
            | WidgetKind::Dial
            | WidgetKind::CupertinoSlider
            | WidgetKind::RangeSlider => A11yRole::Slider,
            WidgetKind::SpinBox
            | WidgetKind::DoubleSpinBox
            | WidgetKind::Stepper
            | WidgetKind::NumberPicker => {
                A11yRole::SpinButton
            }
            WidgetKind::TabWidget | WidgetKind::TabBar | WidgetKind::TabView => A11yRole::Tab,
            WidgetKind::Table
            | WidgetKind::DataView
            | WidgetKind::PropertyGrid
            | WidgetKind::GridTable
            | WidgetKind::TreeTable
            | WidgetKind::KanbanBoard => A11yRole::Table,
            WidgetKind::TreeView => A11yRole::Tree,
            // RW-65: surfaces and media views. A drawing surface and a rendered picture are
            // graphics to an assistive technology; a video/animation surface has no playback role
            // in this enum, so `Image` is the honest description of what it exposes.
            WidgetKind::Canvas
            | WidgetKind::MiniCanvas
            | WidgetKind::Plot2D
            | WidgetKind::PolarChart
            | WidgetKind::Chart3D
            | WidgetKind::PlotFigure
            | WidgetKind::ParasitePlot
            | WidgetKind::Chart
            | WidgetKind::Heatmap
            | WidgetKind::RadarChart
            | WidgetKind::CameraPreview
            | WidgetKind::AudioVisualizer
            | WidgetKind::AnimatedImage
            | WidgetKind::LottieWidget
            | WidgetKind::RiveWidget
            | WidgetKind::VideoPlayer
            | WidgetKind::HeroAnimation
            | WidgetKind::ImageView => A11yRole::Image,
            WidgetKind::Window => A11yRole::Window,
            WidgetKind::Switch | WidgetKind::CupertinoSwitch => A11yRole::Switch,
            WidgetKind::Avatar | WidgetKind::Icon | WidgetKind::QRCode | WidgetKind::ColorWell => {
                A11yRole::Image
            }

            WidgetKind::Tooltip => A11yRole::ToolTip,
            WidgetKind::StatusBar => A11yRole::StatusBar,
            WidgetKind::Splitter
            | WidgetKind::Panel
            | WidgetKind::GroupBox
            | WidgetKind::NavigationStack
            | WidgetKind::Popover
            | WidgetKind::Chip
            | WidgetKind::Badge
            | WidgetKind::SkeletonLoader
            | WidgetKind::RefreshControl
            | WidgetKind::BottomSheet
            | WidgetKind::NavigationDrawer
            | WidgetKind::AppBar
            | WidgetKind::Divider
            | WidgetKind::EmptyState
            | WidgetKind::SafeArea
            | WidgetKind::SwipeToDismiss
            | WidgetKind::PropertiesPanel
            | WidgetKind::DropdownMenu
            | WidgetKind::SegmentedButton
            | WidgetKind::DockPanel
            | WidgetKind::DockWidget
            | WidgetKind::MdiArea
            | WidgetKind::ScrollArea
            | WidgetKind::StackedWidget
            | WidgetKind::Grid
            | WidgetKind::Toolbox
            | WidgetKind::CollapsiblePane
            | WidgetKind::Frame => A11yRole::Group,
            WidgetKind::DatePicker
            | WidgetKind::TimePicker
            | WidgetKind::DateTimePicker
            | WidgetKind::CupertinoDatePicker
            | WidgetKind::DateRangePicker
            | WidgetKind::MobileDatePicker => A11yRole::SpinButton,
            WidgetKind::LineChart
            | WidgetKind::BarChart
            | WidgetKind::PieChart
            | WidgetKind::Sparkline => A11yRole::Image,
            WidgetKind::Rating => A11yRole::Slider,
            WidgetKind::Carousel => A11yRole::Tab,
            // Suite controls registered by `rust-widgets-suites`; `A11yRole` has no tab-group
            // variant, so a form set takes the tab role `TabWidget` takes here, and a form is a
            // grouping container like `GroupBox` above.
            WidgetKind::Form => A11yRole::Group,
            WidgetKind::FormSet => A11yRole::Tab,
            _ => A11yRole::Unknown,
        }
    }
}

#[cfg(stripped_widgets)]
impl From<WidgetKind> for A11yRole {
    fn from(kind: WidgetKind) -> Self {
        // Mini exposes a core widget subset — map it properly instead of
        // returning Unknown for everything.
        match kind {
            WidgetKind::Button | WidgetKind::Switch => A11yRole::Button,
            WidgetKind::CheckBox => A11yRole::CheckBox,
            WidgetKind::Label => A11yRole::Label,
            WidgetKind::LineEdit | WidgetKind::TextArea => A11yRole::TextField,
            WidgetKind::ListBox => A11yRole::List,
            WidgetKind::ProgressBar => A11yRole::ProgressBar,
            WidgetKind::RadioButton => A11yRole::RadioButton,
            WidgetKind::Slider | WidgetKind::Meter | WidgetKind::Arc => A11yRole::Slider,
            WidgetKind::SpinBox => A11yRole::SpinButton,
            WidgetKind::ComboBox | WidgetKind::Dropdown => A11yRole::ComboBox,
            WidgetKind::Panel
            | WidgetKind::Frame
            | WidgetKind::GroupBox
            | WidgetKind::ScrollArea
            | WidgetKind::Keyboard => A11yRole::Group,
            // Suite controls: a form groups its fields, and a form set pages them like tabs. The
            // stripped profile still sees these kinds because the suite crate registers them, so
            // leaving them Unknown would be a profile-dependent lie rather than a narrower subset.
            WidgetKind::Form => A11yRole::Group,
            WidgetKind::FormSet => A11yRole::Tab,
            WidgetKind::Window => A11yRole::Window,
            _ => A11yRole::Unknown,
        }
    }
}

// ─── Platform accessibility bridge trait ────────────────────────────────

/// Trait for platform-specific accessibility integration.
///
/// # The full-state contract (D09-A11Y-02)
///
/// The original trait could carry exactly one field of a node — the accessible *name* — plus
/// payload-less `notify_*` calls. That made the widget-derived [`A11yState`] (role, description,
/// enabled/focused/selected/expanded, value, checked/mixed, children) collapse to its label at the
/// bridge boundary, so a screen reader could learn a control's name but not what it *is*. The three
/// methods below are the missing half of that contract: [`Self::submit_node_state`] carries the
/// whole state, [`Self::node_state`] reads it back so the pump is observable end-to-end, and
/// [`Self::unregister_node`] removes it on unmount.
///
/// Every new method has a default body, so an implementor that has not adopted the full-state
/// contract still compiles and still behaves sensibly: the default `submit_node_state` forwards the
/// one field the old contract could carry, rather than silently dropping the node.
pub trait AccessibilityBridge: Send + Sync {
    /// Set the accessible name (label) for a widget.
    fn set_accessibility_name(&self, id: ObjectId, name: &str);
    /// Get the accessible name for a widget.
    fn accessibility_name(&self, id: ObjectId) -> Option<String>;
    /// Post a notification that a widget's accessible name changed.
    fn notify_name_changed(&self, id: ObjectId);
    /// Post a notification that a widget's value changed.
    fn notify_value_changed(&self, id: ObjectId);
    /// Post a notification that a widget's state changed (e.g., enabled/disabled).
    fn notify_state_changed(&self, id: ObjectId);
    /// Post a notification that focus moved to a widget.
    fn notify_focus_changed(&self, id: ObjectId);
    /// Set ARIA properties on a widget.
    /// The default implementation is a no-op. Platform-specific
    /// accessibility bridges should override this to expose ARIA
    /// properties to assistive technologies.
    fn set_aria_properties(&self, _id: ObjectId, _props: &AriaProperties) {}

    /// Submit a node's **complete** derived state, creating or replacing it (D09-A11Y-02).
    ///
    /// This is the full-state entry point [`crate::widget::a11y_submit::submit_mounted`] calls. A
    /// bridge that models the accessibility tree stores the whole [`A11yState`] — role, description,
    /// enabled/focused/selected/expanded, value, checked/mixed and child relations — rather than the
    /// label alone, so a screen reader can query what the control *is* and not only its name.
    ///
    /// The default keeps the one-field behaviour of the pre-D09-A11Y-02 contract for a backend
    /// that has not yet adopted the richer one: it forwards the label and drops nothing a caller
    /// could previously have expected to arrive.
    fn submit_node_state(&self, id: ObjectId, state: &A11yState) {
        self.set_accessibility_name(id, &state.label);
    }

    /// Read back the last state submitted for `id`, if this bridge models a tree (D09-A11Y-02).
    ///
    /// A pull accessor paired with [`Self::submit_node_state`], so a test can assert the pump
    /// carried the *whole* state rather than only proving the function was called. A bridge that
    /// stores no node state answers `None`, which is the honest "this backend does not model the
    /// tree" statement rather than a fabricated default.
    fn node_state(&self, _id: ObjectId) -> Option<A11yState> {
        None
    }

    /// Remove a node's recorded state and name on unmount (D09-A11Y-03).
    ///
    /// The counterpart of [`Self::submit_node_state`]. Without it, `submit_unmounted` could only
    /// blank the name, leaving one entry per historical widget id in the bridge's maps for the life
    /// of the process — unbounded growth across create/destroy cycles, because the runtime hands out
    /// a monotonically increasing id per mount.
    ///
    /// The default preserves the pre-D09-A11Y-03 behaviour for a bridge that keeps no removable
    /// entry: it clears the name to the empty string. A bridge that owns a node store removes the
    /// entry outright.
    fn unregister_node(&self, id: ObjectId) {
        self.set_accessibility_name(id, "");
    }

    /// Number of nodes this bridge currently records, for lifecycle accounting (D09-A11Y-03).
    ///
    /// A repeated mount/unmount must return this to its baseline; a bridge that keeps no node store
    /// answers `0`, which is honest rather than misleading because it models no nodes to count.
    fn node_count(&self) -> usize {
        0
    }
}

// ─── Default A11yProvider implementation ────────────────────────────────

/// Default in-memory [`A11yProvider`] that maintains an [`A11yTree`] and logs
/// announcements. Platform backends can extend or wrap this implementation.
#[derive(Debug)]
pub struct DefaultA11yProvider {
    tree: A11yTree,
}

impl DefaultA11yProvider {
    /// Create a new default accessibility provider with an empty tree.
    pub fn new() -> Self {
        Self { tree: A11yTree::new() }
    }
}

crate::impl_default_via_new!(DefaultA11yProvider);

impl A11yProvider for DefaultA11yProvider {
    fn register_widget(&mut self, id: ObjectId, state: A11yState) {
        self.tree.register_node(A11yNode::new(id, state));
    }

    fn unregister_widget(&mut self, id: ObjectId) -> bool {
        self.tree.unregister_node(id)
    }

    fn update_widget_state(&mut self, id: ObjectId, state: A11yState) -> bool {
        self.tree.update_node(id, state)
    }

    fn announce(&self, message: &str) {
        log::info!("[A11y] Announce: {message}");
    }

    fn focus_order(&self) -> Vec<ObjectId> {
        self.tree.focus_order.clone()
    }

    fn focus_next(&mut self) -> Option<ObjectId> {
        self.tree.focus_next()
    }

    fn focus_previous(&mut self) -> Option<ObjectId> {
        self.tree.focus_previous()
    }

    fn tree(&self) -> &A11yTree {
        &self.tree
    }

    fn tree_mut(&mut self) -> &mut A11yTree {
        &mut self.tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RW-65: the common containers and surfaces no longer fall through to `Unknown`.
    #[test]
    #[cfg(all(not(alloc_frugal), not(embedded_surface)))]
    fn common_widget_kinds_have_a_role() {
        for (kind, role) in [
            (WidgetKind::Panel, A11yRole::Group),
            (WidgetKind::GroupBox, A11yRole::Group),
            (WidgetKind::ScrollArea, A11yRole::Group),
            (WidgetKind::StackedWidget, A11yRole::Group),
            (WidgetKind::Grid, A11yRole::Group),
            (WidgetKind::Canvas, A11yRole::Image),
            (WidgetKind::PropertyGrid, A11yRole::Table),
            (WidgetKind::Heatmap, A11yRole::Image),
            (WidgetKind::RadarChart, A11yRole::Image),
            (WidgetKind::TextArea, A11yRole::TextField),
            (WidgetKind::Dropdown, A11yRole::ComboBox),
            (WidgetKind::ScrollBar, A11yRole::Slider),
        ] {
            assert_eq!(A11yRole::from(kind), role, "{kind:?} must not fall through to Unknown");
        }
    }

    /// BLUE33 M9-02: every accepted plot-container and meter kind maps to a concrete role
    /// in both the `AccessibleRole` and `A11yRole` tables.
    #[test]
    #[cfg(all(not(alloc_frugal), not(embedded_surface)))]
    fn plot_and_meter_kinds_map_to_accessible_roles() {
        for (kind, role) in [
            (WidgetKind::Plot2D, AccessibleRole::Image),
            (WidgetKind::PolarChart, AccessibleRole::Image),
            (WidgetKind::Chart3D, AccessibleRole::Image),
            (WidgetKind::PlotFigure, AccessibleRole::Image),
            (WidgetKind::ParasitePlot, AccessibleRole::Image),
            (WidgetKind::ScaleSlider, AccessibleRole::Slider),
            (WidgetKind::RotaryWheel, AccessibleRole::Slider),
            (WidgetKind::Knob, AccessibleRole::Slider),
            (WidgetKind::Counter, AccessibleRole::SpinButton),
            (WidgetKind::Thermometer, AccessibleRole::Slider),
        ] {
            assert_eq!(AccessibleRole::from(kind), role, "{kind:?}");
        }
        for (kind, role) in [
            (WidgetKind::Plot2D, A11yRole::Image),
            (WidgetKind::PolarChart, A11yRole::Image),
            (WidgetKind::Chart3D, A11yRole::Image),
            (WidgetKind::PlotFigure, A11yRole::Image),
            (WidgetKind::ParasitePlot, A11yRole::Image),
            (WidgetKind::ScaleSlider, A11yRole::Slider),
            (WidgetKind::RotaryWheel, A11yRole::Slider),
            (WidgetKind::Knob, A11yRole::Slider),
            (WidgetKind::Counter, A11yRole::Slider),
            (WidgetKind::Thermometer, A11yRole::Slider),
        ] {
            assert_eq!(A11yRole::from(kind), role, "{kind:?}");
        }
    }

    #[test]
    fn test_register_and_get_node() {
        let mut tree = A11yTree::new();
        let id = 1u64;
        let state = A11yState {
            role: A11yRole::Button,
            label: "Submit".into(),
            enabled: true,
            ..Default::default()
        };
        tree.register_node(A11yNode::new(id, state.clone()));

        let node = tree.get(id).expect("node should exist");
        assert_eq!(node.state.role, A11yRole::Button);
        assert_eq!(node.state.label, "Submit");
        assert!(node.state.enabled);
    }

    #[test]
    fn test_unregister_node() {
        let mut tree = A11yTree::new();
        tree.register_node(A11yNode::new(1, A11yState::default()));
        assert!(tree.unregister_node(1));
        assert!(tree.get(1).is_none());
    }

    #[test]
    fn test_unregister_nonexistent_node() {
        let mut tree = A11yTree::new();
        assert!(!tree.unregister_node(42));
    }

    #[test]
    fn test_update_node() {
        let mut tree = A11yTree::new();
        let id = 1u64;
        tree.register_node(A11yNode::new(id, A11yState::default()));

        let updated = A11yState {
            label: "Updated".into(),
            role: A11yRole::TextField,
            enabled: false,
            ..Default::default()
        };
        assert!(tree.update_node(id, updated.clone()));
        let node = tree.get(id).expect("node should exist");
        assert_eq!(node.state.label, "Updated");
        assert!(!node.state.enabled);
    }

    #[test]
    fn test_find_by_role() {
        let mut tree = A11yTree::new();
        tree.register_node(A11yNode::new(
            1,
            A11yState { role: A11yRole::Button, ..Default::default() },
        ));
        tree.register_node(A11yNode::new(
            2,
            A11yState { role: A11yRole::Label, ..Default::default() },
        ));
        tree.register_node(A11yNode::new(
            3,
            A11yState { role: A11yRole::Button, ..Default::default() },
        ));

        let buttons = tree.find_by_role(A11yRole::Button);
        assert_eq!(buttons.len(), 2);
        let ids: std::collections::HashSet<ObjectId> = buttons.iter().map(|n| n.id).collect();
        assert!(ids.contains(&1));
        assert!(ids.contains(&3));
    }

    #[test]
    fn test_query() {
        let mut tree = A11yTree::new();
        tree.register_node(A11yNode::new(
            1,
            A11yState { label: "Alpha".into(), role: A11yRole::Button, ..Default::default() },
        ));
        tree.register_node(A11yNode::new(
            2,
            A11yState { label: "Beta".into(), role: A11yRole::Label, ..Default::default() },
        ));

        let enabled = tree.query(|s| s.label.starts_with('A'));
        assert_eq!(enabled.len(), 1);
        assert_eq!(enabled[0].id, 1);
    }

    #[test]
    fn test_focus_next_and_previous() {
        let mut tree = A11yTree::new();
        // Register a proper tree with root 10 containing children 20, 30
        tree.register_node(A11yNode::new(
            10,
            A11yState { role: A11yRole::Group, children: vec![20, 30], ..Default::default() },
        ));
        tree.register_node(A11yNode::new(
            20,
            A11yState { role: A11yRole::Button, ..Default::default() },
        ));
        tree.register_node(A11yNode::new(
            30,
            A11yState { role: A11yRole::CheckBox, ..Default::default() },
        ));

        // focus_order should be [10, 20, 30] via DFS
        // Initial focus_index = 0, so focus_next -> index 1 -> 20
        assert_eq!(tree.focus_next(), Some(20));
        // Next -> index 2 -> 30
        assert_eq!(tree.focus_next(), Some(30));
        // Next wraps -> index 0 -> 10
        assert_eq!(tree.focus_next(), Some(10));

        // Previous wraps -> index 2 -> 30
        assert_eq!(tree.focus_previous(), Some(30));
        // Previous -> index 1 -> 20
        assert_eq!(tree.focus_previous(), Some(20));
    }

    #[test]
    fn test_focus_on_empty_tree() {
        let mut tree = A11yTree::new();
        assert!(tree.focus_next().is_none());
        assert!(tree.focus_previous().is_none());
    }

    #[test]
    fn test_focused_flag_set_correctly() {
        let mut tree = A11yTree::new();
        // Build a proper tree: root 1 with child 2
        tree.register_node(A11yNode::new(
            1,
            A11yState { role: A11yRole::Group, children: vec![2], ..Default::default() },
        ));
        tree.register_node(A11yNode::new(
            2,
            A11yState { role: A11yRole::Button, ..Default::default() },
        ));

        // focus_order = [1, 2]; focus_next moves to index 1 = 2
        tree.focus_next();
        assert!(tree.get(2).unwrap().state.focused);
        assert!(!tree.get(1).unwrap().state.focused);
    }

    #[test]
    fn focus_traversal_skips_missing_duplicate_and_cyclic_child_ids() {
        let mut tree = A11yTree::new();
        tree.register_node(A11yNode::new(
            1,
            A11yState { role: A11yRole::Group, children: vec![2, 2, 99], ..Default::default() },
        ));
        tree.register_node(A11yNode::new(
            2,
            A11yState { role: A11yRole::Button, children: vec![1], ..Default::default() },
        ));

        assert_eq!(tree.focus_order, vec![1, 2]);
        assert_eq!(tree.focus_next(), Some(2));
        assert_eq!(tree.focus_next(), Some(1));
        assert!(tree.unregister_node(2));
        assert!(tree.is_empty());
        assert_eq!(tree.root_id(), None);
    }

    #[test]
    fn unregister_removes_descendants_and_detaches_them_from_surviving_nodes() {
        let mut tree = A11yTree::new();
        tree.register_node(A11yNode::new(
            1,
            A11yState { role: A11yRole::Group, children: vec![2, 4], ..Default::default() },
        ));
        tree.register_node(A11yNode::new(
            2,
            A11yState { role: A11yRole::Group, children: vec![3], ..Default::default() },
        ));
        tree.register_node(A11yNode::new(3, A11yState::default()));
        tree.register_node(A11yNode::new(4, A11yState::default()));

        assert!(tree.unregister_node(2));
        assert!(tree.get(2).is_none());
        assert!(tree.get(3).is_none());
        assert_eq!(tree.get(1).unwrap().state.children, vec![4]);
        assert_eq!(tree.focus_order, vec![1, 4]);
        assert_eq!(tree.root_id(), Some(1));

        assert!(tree.unregister_node(1));
        assert!(tree.is_empty());
        assert_eq!(tree.root_id(), None);
    }

    #[test]
    fn test_role_conversion_widgetkind_to_a11yrole() {
        use A11yRole as R;
        use WidgetKind as K;

        assert_eq!(A11yRole::from(K::Button), R::Button);
        assert_eq!(A11yRole::from(K::CheckBox), R::CheckBox);
        assert_eq!(A11yRole::from(K::Label), R::Label);
        assert_eq!(A11yRole::from(K::LineEdit), R::TextField);
        assert_eq!(A11yRole::from(K::Slider), R::Slider);
        assert_eq!(A11yRole::from(K::Window), R::Window);
        // Suite controls: a form is a grouping container, and a form set pages like a tab
        // control (the role a `TabWidget` takes here).
        assert_eq!(A11yRole::from(K::Form), R::Group);
        assert_eq!(A11yRole::from(K::FormSet), R::Tab);
    }

    #[test]
    fn test_default_provider() {
        let mut provider = DefaultA11yProvider::new();
        let id = 42u64;
        provider.register_widget(
            id,
            A11yState {
                role: A11yRole::Button,
                label: "OK".into(),
                enabled: true,
                ..Default::default()
            },
        );

        assert_eq!(provider.tree().len(), 1);
        assert_eq!(provider.focus_next(), Some(id));
    }

    #[test]
    fn test_provider_announce() {
        let provider = DefaultA11yProvider::new();
        // Should not panic
        provider.announce("Hello, screen reader!");
    }

    // ─── `A11yState::from_widget` — the three-state bridge ───

    /// A binary check box reports `checked`, and reports it as `Some(_)` rather than `None`.
    ///
    /// # The defect this pins
    ///
    /// `checked` and `mixed` were declared on `A11yState` and consumed by the tree, the provider and
    /// the platform bridges, but **nothing in production code ever filled them**: there was no
    /// constructor from a live control. Every check box announced `checked: None`, which is the
    /// statement "this role has no checked state" — indistinguishable from a push button.
    #[test]
    fn a_check_box_without_tristate_reports_a_binary_checked_state() {
        use crate::widget::base_widgets::checkbox::CheckBox;

        let mut box_ = CheckBox::new(crate::core::Rect::new(0, 0, 120, 24));
        box_.set_text("Agree");
        let off = A11yState::from_widget(&box_);
        assert_eq!(off.checked, Some(false), "an unchecked box must say so, not stay silent");
        assert!(!off.mixed, "a binary box has no partial state");

        box_.set_checked(true);
        let on = A11yState::from_widget(&box_);
        assert_eq!(on.checked, Some(true));
        assert!(!on.mixed);
        // And the role and label came along, so the node is announceable as a whole.
        assert_eq!(on.role, A11yRole::CheckBox);
        assert_eq!(on.label, "Agree");
    }

    /// A tri-state check box reports *mixed* distinctly from checked.
    ///
    /// This is the case the `mixed` field exists for: a parent whose children are partly selected is
    /// neither on nor off, and a screen reader must be able to say so. Collapsing it to `true` would
    /// make "all children selected" and "some selected" announce identically.
    #[test]
    fn a_tristate_check_box_reports_mixed_separately_from_checked() {
        use crate::widget::base_widgets::checkbox::{CheckBox, CheckState};

        let mut box_ = CheckBox::new(crate::core::Rect::new(0, 0, 120, 24));
        box_.set_text("All");
        box_.set_tristate_enabled(true);

        box_.set_state(CheckState::Checked);
        let checked = A11yState::from_widget(&box_);
        assert_eq!(checked.checked, Some(true));
        assert!(!checked.mixed, "fully checked is not mixed");

        box_.set_state(CheckState::PartiallyChecked);
        let partial = A11yState::from_widget(&box_);
        assert_eq!(partial.checked, Some(true));
        assert!(partial.mixed, "a partly-checked box must announce mixed");

        box_.set_state(CheckState::Unchecked);
        let off = A11yState::from_widget(&box_);
        assert_eq!(off.checked, Some(false));
        assert!(!off.mixed);
    }

    /// A radio button and a switch report the same way, and a control with no checked concept stays
    /// silent rather than claiming `false`.
    ///
    /// The negative half is the important one: reporting `Some(false)` for a button would make "off"
    /// and "not checkable" the same announcement, which is exactly what `Option<bool>` is for.
    #[test]
    fn checkable_roles_report_and_uncheckable_roles_stay_silent() {
        use crate::widget::base_widgets::button::Button;
        use crate::widget::base_widgets::radiobutton::RadioButton;
        use crate::widget::display_widgets::switch::Switch;

        let mut radio = RadioButton::new(crate::core::Rect::new(0, 0, 120, 24));
        assert_eq!(A11yState::from_widget(&radio).checked, Some(false));
        radio.set_checked(true);
        assert_eq!(A11yState::from_widget(&radio).checked, Some(true));

        let mut switch = Switch::new(crate::core::Rect::new(0, 0, 52, 32));
        assert_eq!(A11yState::from_widget(&switch).checked, Some(false));
        switch.set_checked(true);
        assert_eq!(A11yState::from_widget(&switch).checked, Some(true));

        // `String::from` rather than `"OK".to_string()`: `ToString` is only in scope where the crate
        // imports it, and the stripped profiles build this test without it — the literal conversion is the
        // one spelling that works in every profile.
        let button = Button::new(String::from("OK"), crate::core::Rect::new(0, 0, 80, 32));
        let state = A11yState::from_widget(&button);
        assert_eq!(
            state.checked, None,
            "a push button must not claim to be unchecked — it is not checkable at all"
        );
        assert!(!state.mixed);
    }

    /// The state a node reports is the state the control is **showing**, read after it changes.
    ///
    /// A one-shot derivation would freeze the first frame's answer, so a check box that is toggled
    /// would keep announcing its old value — the failure mode a screen reader user experiences as "the
    /// control lies about itself".
    #[test]
    fn a_node_rebuilt_after_a_change_reports_the_new_state() {
        let mut box_ = crate::widget::base_widgets::checkbox::CheckBox::new(
            crate::core::Rect::new(0, 0, 120, 24),
        );
        box_.set_text("Agree");
        assert_eq!(A11yState::from_widget(&box_).checked, Some(false));
        box_.set_checked(true);
        assert_eq!(A11yState::from_widget(&box_).checked, Some(true));
        box_.set_checked(false);
        assert_eq!(A11yState::from_widget(&box_).checked, Some(false));
    }

    /// Every role round-trips through `name` -> `from_name`, and the tokens are unique.
    ///
    /// Walking `ALL` rather than a hand-written list is what keeps the test honest when a role is
    /// added: the new variant is covered by construction, and a missing `name` arm is a compile
    /// error rather than a runtime surprise.
    #[test]
    fn every_a11y_role_round_trips_through_its_token() {
        assert!(A11yRole::ALL.len() > 1, "an empty ALL would make this pass vacuously");
        let mut tokens = std::collections::HashSet::new();
        for role in A11yRole::ALL {
            let token = role.name();
            assert!(tokens.insert(token), "two roles share the token {token:?}");
            assert_eq!(A11yRole::from_name(token), Some(role), "{token} did not round-trip");
        }
        assert_eq!(A11yRole::all_names().len(), A11yRole::ALL.len());
        assert_eq!(A11yRole::all_names()[0], "unknown");
        assert_eq!(A11yRole::from_name("Button"), None, "matching is case-sensitive");
    }

    /// An explicit role wins over the kind-derived role, and clearing it restores the derivation.
    ///
    /// The override is the runtime half of the `a11y_role` property: a host can declare that a
    /// control of one kind should be announced as another role without the control type knowing.
    #[test]
    fn a_widget_role_override_wins_and_can_be_cleared() {
        use crate::widget::base_widgets::button::Button;
        use crate::widget::Widget;

        let button = Button::new(String::from("OK"), crate::core::Rect::new(0, 0, 80, 32));
        let id = button.id();
        assert_eq!(A11yState::from_widget(&button).role, A11yRole::Button);

        assert_eq!(set_widget_a11y_role(id, A11yRole::Switch), None);
        assert_eq!(widget_a11y_role(id), Some(A11yRole::Switch));
        assert_eq!(
            A11yState::from_widget(&button).role,
            A11yRole::Switch,
            "the override must reach the state the tree registers"
        );
        assert_eq!(resolved_a11y_role(id, button.kind()), A11yRole::Switch);

        assert_eq!(clear_widget_a11y_role(id), Some(A11yRole::Switch));
        assert_eq!(A11yState::from_widget(&button).role, A11yRole::Button);
        assert_eq!(clear_widget_a11y_role(id), None);
    }
}
