// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! A parsed project document, addressable by tree path.
//!
//! # Where this lives, and why not in `crate::designer`
//!
//! It parses JSON, so it needs `serde_json`, which is compiled in only for an unstripped device
//! build (`full_widgets`). It therefore sits beside the loader that shares that dependency rather
//! than in `crate::designer`, which has to exist on `mini` as well. The generator reads this type,
//! so a `mini` build cannot *parse* a project — it can only be the *target* of one, which is the
//! honest division: a device with `alloc_frugal` storage is not where a designer runs.
//!
//! # Why this exists rather than reusing the loader's output
//!
//! `JsonLoader::load` **instantiates** — it creates controls, registers ids and applies properties.
//! A generator must not do any of that: it produces source text on a machine that has no window,
//! and it must be able to run twice over one document and get byte-identical output.
//!
//! So this type is the parse half on its own: the same node shape, the same "later key wins" rule,
//! the same widget-name resolution, but as **inert data**. The generator's two templates and the
//! consistency gate all read it, which is what keeps them from each growing their own reader.
//!
//! # Why paths rather than references
//!
//! A node's identity in a document is its position, and both output modes need to name a node in a
//! diagnostic (`path [0, 2]`) and to derive a binding name from it. Paths are also what a diff
//! between two documents would compare, which is what a regenerate-and-compare gate needs.

use crate::compat::{format, HashMap, String, Vec};
use serde_json::Value;

/// One node of a parsed project.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectNode {
    /// The widget type name, as the document spells it (lower-case key).
    pub widget: String,
    /// Where this node sits in the tree; `[]` is the root.
    pub path: Vec<usize>,
    /// The stable key the generator emits, or a path-derived default.
    ///
    /// This is **not** the document's `id` when one is declared: the generator emits
    /// `.key("n_0")` so a generated file is a function of the tree's shape alone. An
    /// incremental consumer that wants the document's identity reads [`Self::id`].
    pub key: String,
    /// The document's `"id"` attribute, when it declared one.
    ///
    /// # Why this is carried separately from [`Self::key`]
    ///
    /// The two answer different questions. `key` is the generator's path-shaped spelling (stable
    /// for one document shape, and used for the committed generated sources); `id` is the
    /// designer's identity, which survives a sibling insertion that would shift every later
    /// path. The incremental view path (`json::JsonViewSession`) keys its nodes on `id` when one
    /// exists, so editing a list does not renumber the controls after the insertion — the same
    /// identity the runtime loader records.
    pub id: Option<String>,
    /// Scalar properties, in the document's own key order.
    ///
    /// A `Vec` of pairs rather than a map: the generator's output has to be a function of the input
    /// alone, and map iteration order is not.
    pub properties: Vec<(String, Value)>,
    /// The `events` object, kept out of [`Self::properties`] because a wire is not a property value.
    pub wire_declaration: Option<Value>,
    /// The `on_*` compatibility keys, kept out of [`Self::properties`] for the same reason.
    pub marker_declarations: Vec<(String, Value)>,
    /// Child indices, in document order.
    pub children: Vec<usize>,
    /// How many of [`Self::children`] came from the node's direct `children` array.
    ///
    /// The rest came from `layout.children`, or from a declared container content table
    /// (`pages`/`sections`/`panes`), and are the members its layout or container places. The count
    /// is taken from **accepted** children, so an entry the parser rejected cannot shift a direct
    /// child into the layout (RW-117). A node with no `layout` and no content table has this equal
    /// to the child count.
    pub direct_children: usize,
    /// The registry command this node references, when it declares `action_id`.
    ///
    /// A menu/toolbar node uses this instead of repeating text and flags: the command lives in the
    /// project's `actions` section, and the node is a view of it.
    pub action_id: Option<String>,
}

impl ProjectNode {
    /// Scalar properties only, in document order.
    ///
    /// A non-scalar value (an array or an object) is not a property value: it is structure the node
    /// type does not model yet. Returning it here would make the generator emit a stringified form
    /// that the property setter would *accept*, producing a control nothing like the document.
    pub fn scalar_properties(&self) -> Vec<(String, Value)> {
        self.properties
            .iter()
            .filter(|(_, value)| !matches!(value, Value::Array(_) | Value::Object(_)))
            .cloned()
            .collect()
    }

    /// Record-list properties: values that are arrays of objects, in document order (BLUE26 B26.09).
    ///
    /// # Why these are not in [`Self::scalar_properties`]
    ///
    /// [`Self::scalar_properties`] deliberately excludes arrays and objects, because "a non-scalar
    /// value is not a property value" *was* true — and for a record list that made the value **silently
    /// absent**: a document's `"items": [{"id": "a", "label": "A"}]` was dropped on the floor rather
    /// than reported, so a generated program produced a chip group with no chips and no diagnostic.
    ///
    /// They are returned separately rather than folded into `scalar_properties` because a caller that
    /// wants scalars (the style and geometry routes) must not receive structure it would have to
    /// re-classify, and because a record list needs its *declared schema* to be read — which is the
    /// caller's business, not this method's.
    ///
    /// A shape test decides membership: an **array whose every element is an object**, including the
    /// empty array. An array of numbers (`"series": [1, 2, 3]`) is deliberately left out; it is not a
    /// record list, and treating it as one would invent fields for it.
    pub fn record_properties(&self) -> Vec<(String, Value)> {
        self.properties
            .iter()
            .filter(|(_, value)| {
                matches!(value, Value::Array(items) if items.iter().all(Value::is_object))
            })
            .cloned()
            .collect()
    }

    /// List properties: arrays whose elements are all scalars, in document order.
    ///
    /// # Why these are a third bucket
    ///
    /// [`Self::scalar_properties`] excludes every array and [`Self::record_properties`] selects only
    /// arrays of objects, so a declared `StringList`/`NumberList`/`ColorList` (`"items": ["a"],
    /// "data": [1, 2], "colors": ["#ff0000"]`) fell into *neither* bucket and disappeared without a
    /// report. The generator emits these through the property's declared kind, so the carrier has to
    /// be available separately from both scalars and records.
    ///
    /// The empty array belongs here as well: it has no element to contradict a list shape, and the
    /// record path uses the same empty-array convention, so the caller's declared kind decides which
    /// of the two owns it.
    pub fn list_properties(&self) -> Vec<(String, Value)> {
        self.properties
            .iter()
            .filter(|(_, value)| {
                matches!(value, Value::Array(items) if items.iter().all(|item| !item.is_object()))
            })
            .cloned()
            .collect()
    }

    /// Object-valued properties that may declare a persisted icon source (BLUE27 U5).
    ///
    /// The generator still checks the target control's published kind before accepting these;
    /// object shape alone never turns arbitrary JSON into an icon descriptor.
    pub fn icon_spec_properties(&self) -> Vec<(String, Value)> {
        self.properties.iter().filter(|(_, value)| value.is_object()).cloned().collect()
    }

    /// A text or title argument, if the document declares one.    ///
    /// Both spellings because the document uses `title` for windows and `text` for label-like
    /// controls, and a stripped-target constructor takes whichever its control publishes first.
    pub fn text(&self) -> Option<String> {
        for name in ["text", "title"] {
            if let Some(value) = self.property(name) {
                if let Some(s) = value.as_str() {
                    if !s.is_empty() {
                        return Some(String::from(s));
                    }
                }
            }
        }
        None
    }

    /// One property's value, by name.
    pub fn property(&self, name: &str) -> Option<&Value> {
        self.properties.iter().find(|(key, _)| key == name).map(|(_, value)| value)
    }

    /// Handler names declared for published events (the `events` object).
    ///
    /// Sorted by event name so a generated file is a function of its input.
    ///
    /// # Where this reads from
    ///
    /// `collect_properties` removes the wire keys, because they are not property values — so the
    /// handlers are captured **separately** at parse time rather than recovered from the property
    /// list. The first version of this method read the property list and could therefore never
    /// return anything; its test caught that immediately.
    pub fn declared_handlers(&self) -> Vec<(String, String)> {
        let Some(value) = self.wire_declaration.as_ref() else {
            return Vec::new();
        };
        let Some(map) = value.as_object() else {
            return Vec::new();
        };
        let mut out: Vec<(String, String)> = map
            .iter()
            .filter_map(|(event, handler)| {
                handler.as_str().map(|h| (String::from(event.as_str()), String::from(h)))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// The `on_*` compatibility keys this node declares, sorted by key.
    pub fn declared_marker_handlers(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .marker_declarations
            .iter()
            .filter_map(|(key, value)| value.as_str().map(|h| (key.clone(), String::from(h))))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

/// A parsed project document.
#[derive(Debug, Clone, PartialEq)]
pub struct JsonProject {
    /// The root control's name.
    pub root_widget: String,
    /// Every node, in parent-before-child (pre-order) order. The root is first.
    nodes: Vec<ProjectNode>,
    /// Path → index into `nodes`.
    ///
    /// Built once at parse time so [`JsonProject::node`] is a hash lookup instead of a linear
    /// scan of the whole document (G-501). The project is immutable after parsing, so the index
    /// cannot drift.
    path_index: HashMap<Vec<usize>, usize>,
    /// The project's commands, in document order.
    ///
    /// # Why the section lives on the project rather than on a node
    ///
    /// A command is referenced by id from whichever menu/toolbar node presents it; storing the
    /// definition on the node would duplicate it once per reference. The `actions` section is read
    /// from the root widget's body (the same place `layout` lives), so the document's one-widget-key
    /// contract — which the runtime loader also enforces — is unchanged.
    pub actions: Vec<crate::action::ActionDefinition>,
}

impl JsonProject {
    /// Parses a document.
    ///
    /// # Errors
    ///
    /// The document must be one JSON object with exactly one key at the root — the same shape the
    /// loader requires. Depth is bounded by [`MAX_DEPTH`], matching the loader, so a malformed
    /// document cannot make the generator recurse without limit.
    pub fn parse(json: &str) -> Result<Self, String> {
        let value: Value = crate::json::parse_json_value(json, "layout")?;
        let root = value.as_object().ok_or_else(|| {
            String::from("JSON root must be an object of the form { \"<widget>\": { .. } }")
        })?;
        if root.len() != 1 {
            return Err(format!(
                "JSON root must have exactly one widget key, found {}: {}",
                root.len(),
                root.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        let (widget, body) = root
            .iter()
            .next()
            .expect("the JSON root must have exactly one widget key; root.iter().next() is Some after the length check");
        let root_widget = widget.to_lowercase();

        let mut nodes = Vec::new();
        collect_preorder(&root_widget, body, &mut Vec::new(), 0, &mut nodes)?;
        let actions = parse_action_definitions(body.get("actions"))?;
        let path_index =
            nodes.iter().enumerate().map(|(index, node)| (node.path.clone(), index)).collect();
        Ok(Self { root_widget, nodes, path_index, actions })
    }

    /// The command with `id`, if the project declares one.
    pub fn action(&self, id: &str) -> Option<&crate::action::ActionDefinition> {
        self.actions.iter().find(|action| action.id == id)
    }

    /// The node at `index` among `node`'s children.
    ///
    /// # Why this needs the project
    ///
    /// `ProjectNode::children` holds **positions in the flattened node list**, not child indices.
    /// That encoding is what lets a pre-order walk visit a node before its children without a second
    /// pass. Resolving it here means every consumer reads one interpretation instead of each
    /// reconstructing it.
    pub fn child_of(&self, node: &ProjectNode, index: usize) -> Option<&ProjectNode> {
        self.nodes.get(*node.children.get(index)?)
    }

    /// The root node.
    pub fn root(&self) -> Option<&ProjectNode> {
        self.nodes.first()
    }

    /// The root window's declared client size, when the document states one.
    ///
    /// The designer saves the window's size as the root node's `width`/`height` properties, and
    /// the generator solves the layout against a client size. Reading the size from the document
    /// is what makes the committed artifact (solved against exactly that size) reproducible
    /// without a CLI flag — upstream feedback `feedback-20261029.md` §4: the example's artifacts
    /// are solved against 640×480 while the tool's defaults were 1280×800, so a flag-free
    /// `--check` reported a false failure.
    ///
    /// A missing or non-positive axis answers `None`: half a rectangle is not a client size, and
    /// inventing the other half would solve the layout against a size the document does not
    /// describe.
    pub fn window_size(&self) -> Option<(u32, u32)> {
        let root = self.root()?;
        let axis = |name: &str| {
            root.properties
                .iter()
                .find(|(key, _)| key == name)
                .and_then(|(_, value)| value.as_u64())
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| *value > 0)
        };
        Some((axis("width")?, axis("height")?))
    }

    /// The node at `path`, or `None`.
    pub fn node(&self, path: &[usize]) -> Option<&ProjectNode> {
        self.path_index.get(path).and_then(|index| self.nodes.get(*index))
    }

    /// Every node, in pre-order.
    pub fn walk(&self) -> impl Iterator<Item = &ProjectNode> {
        self.nodes.iter()
    }

    /// How many nodes the document has.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the document has no nodes (only possible if the root was rejected).
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The paths of every descendant of `path`, in pre-order.
    pub fn descendants(&self, path: &[usize]) -> Vec<Vec<usize>> {
        self.nodes
            .iter()
            .filter(|node| node.path.len() > path.len() && node.path.starts_with(path))
            .map(|node| node.path.clone())
            .collect()
    }

    /// The document's `layout` declaration, as a kind and the child paths it places.
    ///
    /// # Why the kind is resolved here
    ///
    /// The name in the document (`"vbox"`) is not the engine's kind; `crate::json::parse_layout_kind`
    /// owns that mapping, and a second mapping here would let the generator solve a layout the
    /// runtime would not. Only the names that function already knows are reported, so an unknown
    /// name means "no layout", which the caller treats as "nothing placed" rather than a guess.
    pub fn layout_declaration(
        &self,
    ) -> Option<(crate::json::DeclarativeLayoutKind, Vec<Vec<usize>>)> {
        let root = self.root()?;
        let layout = root.property("layout")?;
        // Delegated to the loader's own parser: a second `"vbox" -> VBox` mapping here would let
        // the generator solve a layout the runtime would not.
        let kind = crate::json::parse_layout_kind(layout).ok()?;

        // The layout places the container's own children, in document order.
        let placed: Vec<Vec<usize>> = root
            .children
            .iter()
            .filter_map(|index| self.nodes.get(*index))
            .map(|n| n.path.clone())
            .collect();
        Some((kind, placed))
    }

    /// The `actions` section as a standalone JSON array.
    ///
    /// The same bytes [`actions_to_json`] writes for the slice, so a project's commands can be
    /// saved to a file and read back without inventing a second document shape.
    pub fn actions_json(&self) -> String {
        actions_to_json(&self.actions)
    }

    /// Writes this project's `actions` section to `path`.
    pub fn save_actions_to(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        save_actions_to_file(path, &self.actions)
    }

    /// Reads a command list written by [`save_actions_to_file`].
    pub fn load_actions_from(
        path: impl AsRef<std::path::Path>,
    ) -> Result<Vec<crate::action::ActionDefinition>, String> {
        load_actions_from_file(path)
    }
}

/// Serializes commands as a standalone JSON array.
///
/// # Why the action section has a file form of its own
///
/// A designer document is one widget plus its tree; commands are project-wide, and a host that
/// only persists the command registry (a keymap file, a preferences file) should not have to
/// invent a dummy widget tree to carry them. The array is the same shape `JsonProject` reads from
/// a root's `actions` key, written by the same [`crate::action::ActionDefinition`] spelling.
pub fn actions_to_json(actions: &[crate::action::ActionDefinition]) -> String {
    let mut out = String::from("[");
    for (index, action) in actions.iter().enumerate() {
        if index != 0 {
            out.push(',');
        }
        out.push_str(&action.to_json());
    }
    out.push(']');
    out
}

/// Reads the array written by [`actions_to_json`].
///
/// Each entry is read through [`crate::action::ActionDefinition::from_json`], so the file spelling
/// and the runtime type cannot drift. A non-array value is an error rather than an empty list:
/// a typo that silently dropped every command is the failure a designer must see.
pub fn actions_from_json(text: &str) -> Result<Vec<crate::action::ActionDefinition>, String> {
    let value: Value = crate::json::parse_json_value(text, "actions")?;
    let items = value
        .as_array()
        .ok_or_else(|| String::from("actions JSON must be an array of command objects"))?;
    let mut actions = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        if !item.is_object() {
            return Err(format!("`actions[{index}]` must be an object"));
        }
        actions.push(
            crate::action::ActionDefinition::from_json(&item.to_string())
                .map_err(|reason| format!("`actions[{index}]` is invalid: {reason}"))?,
        );
    }
    Ok(actions)
}

/// Writes `actions` to `path`, creating no parent directories.
///
/// The caller owns the directory policy (principle #44 keeps OS config locations in `dirs`), so
/// this helper writes exactly the file it is given and leaves directory creation explicit.
pub fn save_actions_to_file(
    path: impl AsRef<std::path::Path>,
    actions: &[crate::action::ActionDefinition],
) -> std::io::Result<()> {
    std::fs::write(path, actions_to_json(actions))
}

/// Reads a command list from `path`, reporting both I/O and document failures as text.
pub fn load_actions_from_file(
    path: impl AsRef<std::path::Path>,
) -> Result<Vec<crate::action::ActionDefinition>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        format!("could not read actions file: {error}; check that the path exists and is readable")
    })?;
    actions_from_json(&text)
}

/// The depth bound, re-exported from the JSON module's single definition.
///
/// Keeping the public name here preserves the existing API while removing the second numeric
/// definition: [`crate::json::MAX_DEPTH`] is the one value both readers consult (JSON-010).
pub use crate::json::MAX_DEPTH;

/// Appends `widget`/`body` and its whole subtree to `nodes`, in pre-order.
///
/// # Why recursion is bounded rather than avoided
///
/// A depth-first walk is the natural shape here and the depth check makes it safe: `depth > MAX_DEPTH`
/// returns before the next frame is entered, so the maximum stack is bounded by a constant this
/// module states. The loader guards its own recursion with the same bound and the same `MAX_DEPTH`
/// value, so a document one of them accepts is not rejected by the other for depth reasons.
fn collect_preorder(
    widget: &str,
    body: &Value,
    path: &mut Vec<usize>,
    depth: u32,
    nodes: &mut Vec<ProjectNode>,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "widget tree is nested {depth} levels deep, which exceeds the maximum of {MAX_DEPTH}; the tree must be flattened to generate it"
        ));
    }

    let obj = body.as_object().ok_or_else(|| format!("`{widget}` value must be a JSON object"))?;

    // The node's own slot is reserved **before** its children are walked, which is what makes the
    // list pre-order and lets `children` hold final positions rather than being renumbered later.
    let own_index = nodes.len();
    nodes.push(ProjectNode {
        widget: String::from(widget),
        path: path.clone(),
        key: key_from_path(path),
        id: obj.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(String::from),
        properties: collect_properties(obj),
        wire_declaration: obj.get(crate::json::EVENTS_KEY).cloned(),
        marker_declarations: crate::json::MARKER_KEYS
            .iter()
            .filter_map(|(key, _)| obj.get(*key).map(|v| (String::from(*key), v.clone())))
            .collect(),
        children: Vec::new(),
        direct_children: 0,
        action_id: obj.get("action_id").and_then(Value::as_str).map(String::from),
    });

    let mut children: Vec<usize> = Vec::new();
    // # Where a node's children live
    //
    // Two shapes appear in this project's documents, and both must be read:
    //
    //   * `{"vbox": {"children": [..]}}` — children directly on the container;
    //   * `{"window": {"layout": {"type": "vbox", "children": [..]}}}` — children under a
    //     `layout` declaration, which is how a window states its arrangement.
    //
    // The loader reads both, so a generator that read only one would generate a different tree from
    // the one the running program shows — the disagreement T-24 exists to detect.
    //
    // A container may also keep its content in a **side table**: a wizard's `pages`, an accordion's
    // `sections`, a splitter's `panes`. The loader routes those through the control's own methods
    // (`route_container_content`), which a generator cannot call; carrying the same entries as child
    // nodes is what keeps mode 2's tree from being the empty container the document did not ask for.
    // The entries use the same `{ "<type>": { .. } }` shape as `children`; a carousel or adaptive
    // scaffold page additionally names an `index`, which is slot metadata rather than a node.
    let mut child_arrays: Vec<(&Value, bool, bool)> = Vec::new();
    if let Some(direct) = obj.get("children") {
        child_arrays.push((direct, true, false));
    }
    if let Some(layout_children) =
        obj.get("layout").and_then(|l| l.as_object()).and_then(|l| l.get("children"))
    {
        child_arrays.push((layout_children, false, false));
    }
    for key in CONTENT_CHILD_KEYS {
        if let Some(content) = obj.get(*key) {
            child_arrays.push((content, false, true));
        }
    }

    // A single running index across both child sources. `children` and `layout.children` are two
    // spellings for the *same* relation (a node's children), so each group must not restart at 0:
    // doing so gave a direct child and a layout child the same `path` (`[0]`) and key (`n_0`), and
    // `node(path)` then resolved to the first of them — the generator emitted the direct child in
    // place of the layout child. Enumerating the accepted children in one pass keeps every child's
    // path globally unique and stable for a given document.
    let mut child_index = 0usize;
    let mut direct_children = 0usize;
    for (child_array, direct, is_content) in child_arrays {
        let Some(child_values) = child_array.as_array() else {
            continue;
        };
        for child in child_values {
            let Some(child_obj) = child.as_object() else {
                continue;
            };
            let Some((child_widget, child_body)) = node_entry(child_obj, is_content) else {
                continue;
            };
            path.push(child_index);
            let before = nodes.len();
            collect_preorder(&child_widget.to_lowercase(), child_body, path, depth + 1, nodes)?;
            path.pop();
            children.push(before);
            if direct {
                direct_children += 1;
            }
            child_index += 1;
        }
    }
    nodes[own_index].children = children;
    nodes[own_index].direct_children = direct_children;
    Ok(())
}

/// Container content keys whose array entries are widget nodes.
///
/// These are the loader's `route_container_content` side tables whose entries use the node wrapper
/// shape (`{ "label": { .. } }`): a wizard's pages, an accordion's sections and a splitter's panes.
/// `menus` is deliberately absent — its entries are menu descriptors with `title`/`items`, not widget
/// wrappers — and `slot` is a scalar selector on a child rather than an array, so neither can become
/// a child node without inventing a control the document never named.
const CONTENT_CHILD_KEYS: &[&str] = &["pages", "sections", "panes"];

/// The single widget wrapper inside a node entry.
///
/// `children` and `layout.children` entries are exactly one key. A carousel or adaptive-scaffold
/// page entry adds a scalar `index` beside the wrapper, so a content entry is allowed that one
/// metadata key and must still hold exactly one widget.
fn node_entry(
    obj: &serde_json::Map<String, Value>,
    allow_index: bool,
) -> Option<(&String, &Value)> {
    let mut entries = obj.iter().filter(|(key, _)| !(allow_index && key.as_str() == "index"));
    let (widget, body) = entries.next()?;
    entries.next().is_none().then_some((widget, body))
}

/// Parses the project's `actions` section.
///
/// The section is optional; an absent one is an empty command list. Each entry is read through
/// [`crate::action::ActionDefinition::from_json`], so the document's spelling and the command
/// type's spelling cannot drift. A non-array section is an error rather than an empty list: a
/// typo that silently dropped every command is exactly the failure a designer must see.
fn parse_action_definitions(
    section: Option<&Value>,
) -> Result<Vec<crate::action::ActionDefinition>, String> {
    let Some(section) = section else {
        return Ok(Vec::new());
    };
    let Some(items) = section.as_array() else {
        return Err(String::from("`actions` must be a JSON array of command objects"));
    };
    let mut actions = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        if !item.is_object() {
            return Err(format!("`actions[{index}]` must be an object"));
        }
        let definition = crate::action::ActionDefinition::from_json(&item.to_string())
            .map_err(|reason| format!("`actions[{index}]` is invalid: {reason}"))?;
        actions.push(definition);
    }
    Ok(actions)
}

/// A stable key for a path, used when the document declares none.
fn key_from_path(path: &[usize]) -> String {
    if path.is_empty() {
        return String::from("root");
    }
    let mut key = String::from("n");
    use core::fmt::Write as _;
    for index in path {
        // Push the digits straight into `key`: a temporary `String` per segment was
        // allocated and dropped once per node for no benefit.
        let _ = write!(key, "_{index}");
    }
    key
}

/// The scalar-and-structure properties of a node, in the document's key order.
///
/// # Why `id` and `children` and the wire keys are excluded
///
/// `id` becomes the node key, `children` is structure, and the wire keys (`events`, `on_*`) are
/// handled by the event route. Leaving any of them in the property list would make the generator
/// emit them as property assignments, which the property router would reject at run time.
fn collect_properties(obj: &serde_json::Map<String, Value>) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = Vec::new();
    for (key, value) in obj {
        if matches!(key.as_str(), "id" | "children" | "action_id" | "actions")
            || CONTENT_CHILD_KEYS.contains(&key.as_str())
        {
            continue;
        }
        if crate::json::is_marker_key(key) || key == crate::json::EVENTS_KEY {
            continue;
        }
        out.push((String::from(key.as_str()), value.clone()));
    }
    // Sorted by name: the generator's output must be a function of the document alone, and a
    // `serde_json::Map`'s order is not guaranteed to be the document's.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple() -> &'static str {
        r#"{"window":{"id":"w","title":"T","layout":{"type":"vbox","children":[
            {"button":{"id":"b","text":"Go"}},
            {"label":{"text":"Hi"}}
        ]}}}"#
    }

    #[test]
    fn a_document_parses_into_a_pre_order_tree() {
        let project = JsonProject::parse(simple()).expect("valid document");
        assert_eq!(project.root_widget, "window");
        assert_eq!(project.len(), 3, "window + button + label");
        assert_eq!(project.root().unwrap().path, Vec::<usize>::new());
        // Pre-order: the root is first, its children follow.
        let paths: Vec<Vec<usize>> = project.walk().map(|n| n.path.clone()).collect();
        assert_eq!(paths, vec![vec![], vec![0], vec![1]]);
    }

    /// The document's window size is the source of truth for the layout solve
    /// (`feedback-20261029.md` §4): a document that states both axes answers them, and the
    /// example's own document is the case that made this necessary.
    #[test]
    fn the_root_window_size_is_read_from_the_document() {
        let json = r#"{"window":{"id":"w","width":640,"height":480,"layout":{"type":"vbox","children":[]}}}"#;
        let project = JsonProject::parse(json).expect("valid document");
        assert_eq!(project.window_size(), Some((640, 480)));
    }

    /// A document that states neither axis (or only one) has no client size to solve against;
    /// the caller falls back to its own default rather than to half a rectangle.
    #[test]
    fn a_partial_or_absent_window_size_is_none() {
        let no_size = r#"{"window":{"id":"w","layout":{"type":"vbox","children":[]}}}"#;
        assert_eq!(JsonProject::parse(no_size).unwrap().window_size(), None);
        let one_axis =
            r#"{"window":{"id":"w","width":640,"layout":{"type":"vbox","children":[]}}}"#;
        assert_eq!(JsonProject::parse(one_axis).unwrap().window_size(), None);
        let zero =
            r#"{"window":{"id":"w","width":0,"height":0,"layout":{"type":"vbox","children":[]}}}"#;
        assert_eq!(JsonProject::parse(zero).unwrap().window_size(), None);
    }

    #[test]
    fn children_are_renumbered_to_point_at_the_reordered_nodes() {
        let project = JsonProject::parse(simple()).expect("valid document");
        let root = project.root().unwrap();
        assert_eq!(root.children.len(), 2);
        assert_eq!(project.nodes[root.children[0]].widget, "button");
        assert_eq!(project.nodes[root.children[1]].widget, "label");
    }

    /// Direct `children` and `layout.children` are the *same* relation under two spellings, so a
    /// child from each group must not share a path or a key. The defect gave both groups their own
    /// zero-based index, so `node([0])` returned the direct child for the layout child too.
    #[test]
    fn mixed_direct_and_layout_children_get_distinct_paths_and_keys() {
        let json = r#"{"window":{
            "children":[{"label":{"text":"direct"}}],
            "layout":{"type":"vbox","children":[{"button":{"text":"layout"}}]}
        }}"#;
        let project = JsonProject::parse(json).expect("valid document");

        // Both accepted children, in document order: the direct child first, the layout child next.
        let paths: Vec<(String, Vec<usize>)> = project
            .walk()
            .filter(|n| !n.path.is_empty())
            .map(|n| (n.widget.clone(), n.path.clone()))
            .collect();
        assert_eq!(
            paths,
            vec![(String::from("label"), vec![0]), (String::from("button"), vec![1])],
            "each accepted child must have a globally unique, order-stable path"
        );

        let direct = project.node(&[0]).expect("the direct child must resolve");
        let layout = project.node(&[1]).expect("the layout child must resolve");
        assert_eq!(direct.widget, "label");
        assert_eq!(layout.widget, "button");
        assert_eq!(direct.key, "n_0");
        assert_eq!(layout.key, "n_1");
        assert_ne!(direct.path, layout.path, "the two children must not share a path");
        assert_ne!(direct.key, layout.key, "the two children must not share a key");
        assert_eq!(direct.text(), Some(String::from("direct")));
        assert_eq!(layout.text(), Some(String::from("layout")));
    }

    #[test]
    fn the_id_key_is_the_node_key_and_not_a_property() {
        let project = JsonProject::parse(simple()).expect("valid document");
        let button = project.node(&[0]).unwrap();
        assert_eq!(button.key, "n_0", "the key is path-derived so two runs agree");
        assert!(button.property("id").is_none(), "`id` is structure, not a property");
    }

    #[test]
    fn the_documented_id_is_carried_separately_from_the_generator_key() {
        let project = JsonProject::parse(simple()).expect("valid document");
        assert_eq!(project.root().unwrap().id.as_deref(), Some("w"));
        assert_eq!(project.node(&[0]).unwrap().id.as_deref(), Some("b"));
        assert_eq!(project.node(&[1]).unwrap().id, None, "a node without an id has none");
        // The generator's key stays path-shaped, so generated output is unchanged.
        assert_eq!(project.node(&[0]).unwrap().key, "n_0");
    }

    #[test]
    fn wire_keys_are_not_properties() {
        let json =
            r#"{"button":{"id":"b","text":"Go","events":{"clicked":"on_go"},"on_close":"on_x"}}"#;
        let project = JsonProject::parse(json).expect("valid document");
        let button = project.root().unwrap();
        assert!(button.property("events").is_none());
        assert!(button.property("on_close").is_none());
        assert_eq!(button.property("text").and_then(|v| v.as_str()), Some("Go"));
    }

    #[test]
    fn declared_handlers_are_sorted_by_published_name() {
        let json = r#"{"button":{"events":{"pressed":"on_p","clicked":"on_c"}}}"#;
        let project = JsonProject::parse(json).expect("valid document");
        assert_eq!(
            project.root().unwrap().declared_handlers(),
            vec![
                (String::from("clicked"), String::from("on_c")),
                (String::from("pressed"), String::from("on_p")),
            ],
            "sorted so the generated file is a function of the document"
        );
    }

    #[test]
    fn text_reads_text_then_title() {
        let project = JsonProject::parse(r#"{"window":{"title":"Win"}}"#).expect("valid");
        assert_eq!(project.root().unwrap().text(), Some(String::from("Win")));
    }

    #[test]
    fn an_empty_text_does_not_become_a_constructor_argument() {
        let project = JsonProject::parse(r#"{"button":{"text":""}}"#).expect("valid");
        assert_eq!(project.root().unwrap().text(), None);
    }

    #[test]
    fn a_non_scalar_property_is_not_a_scalar_property() {
        let json = r#"{"window":{"items":[1,2],"layout":{"type":"vbox"}}}"#;
        let project = JsonProject::parse(json).expect("valid");
        let scalars = project.root().unwrap().scalar_properties();
        assert!(
            !scalars.iter().any(|(name, _)| name == "items"),
            "an array is structure, not a property value"
        );
    }

    /// B26.09: an array **of objects** is a record list, and it is reported rather than dropped.
    ///
    /// The gap this closes is the *silence*: `scalar_properties` correctly refuses to treat an array
    /// as a scalar, but nothing else looked at the key, so a document's `"items": [{"id": "a", …}]`
    /// produced a control with no items and no diagnostic.
    #[test]
    fn an_array_of_objects_is_a_record_list_property() {
        let json = r#"{"chip":{"items":[{"id":"a","label":"A"}],"layout":{"type":"vbox"}}}"#;
        let project = JsonProject::parse(json).expect("valid");
        let root = project.root().expect("a root");
        let recorded = root.record_properties();
        assert_eq!(recorded.len(), 1, "the one array-of-objects key is reported: {recorded:?}");
        assert_eq!(recorded[0].0, "items");
        assert!(recorded[0].1.is_array());
        // It is still *not* a scalar property: the two lists stay disjoint so a scalar consumer
        // cannot receive structure it would have to re-classify.
        assert!(!root.scalar_properties().iter().any(|(name, _)| name == "items"));
    }

    /// An array of **scalars** is not a record list, and is deliberately left where it was.
    ///
    /// `items` on a combo box is `["One", "Two"]`: a value shape this crate does not model as records,
    /// so treating it as one would invent fields for it.
    #[test]
    fn an_array_of_scalars_is_not_a_record_list_property() {
        let json = r#"{"combobox":{"items":["One","Two"],"layout":{"type":"vbox"}}}"#;
        let project = JsonProject::parse(json).expect("valid");
        let root = project.root().expect("a root");
        assert!(root.record_properties().is_empty(), "a string list is not a record list");
        assert!(!root.scalar_properties().iter().any(|(name, _)| name == "items"));
        // An empty array is a record list: it has no elements and therefore no element to contradict
        // the shape.
        let empty = r#"{"chip":{"items":[],"layout":{"type":"vbox"}}}"#;
        let project = JsonProject::parse(empty).expect("valid");
        assert_eq!(project.root().expect("a root").record_properties().len(), 1);
    }

    /// A scalar array is a list property, so the generator can emit it through its declared kind.
    #[test]
    fn an_array_of_scalars_is_a_list_property() {
        let json = r#"{"combobox":{"items":["One","Two"]}}"#;
        let project = JsonProject::parse(json).expect("valid");
        let root = project.root().expect("a root");
        let lists = root.list_properties();
        assert_eq!(lists.len(), 1, "the string array is reported: {lists:?}");
        assert_eq!(lists[0].0, "items");
        // The three buckets stay disjoint for a non-empty array.
        assert!(!root.scalar_properties().iter().any(|(name, _)| name == "items"));
        assert!(root.record_properties().is_empty());

        let numbers = r#"{"sparkline":{"data":[1,2.5]}}"#;
        let project = JsonProject::parse(numbers).expect("valid");
        let lists = project.root().expect("a root").list_properties();
        assert_eq!(lists.len(), 1, "the number array is reported: {lists:?}");
        assert_eq!(lists[0].0, "data");
    }

    /// A container content table contributes its entries as child nodes.
    ///
    /// The loader routes `pages`/`sections`/`panes` through the container's own methods; a generator
    /// that ignored them emitted the empty container, which is the cross-mode disagreement T-24
    /// exists to catch.
    #[test]
    fn container_content_tables_contribute_child_nodes() {
        let json = r#"{"wizard_dialog":{"pages":[
            {"label":{"id":"p1","text":"One"}},
            {"button":{"id":"p2","text":"Two"}}
        ],"sections":[{"label":{"id":"s1","title":"One"}}],
        "panes":[{"slider":{"id":"pane1","value":5}}]}}"#;
        let project = JsonProject::parse(json).expect("valid document");
        let widgets: Vec<&str> = project.walk().map(|node| node.widget.as_str()).collect();
        assert_eq!(
            widgets,
            vec!["wizard_dialog", "label", "button", "label", "slider"],
            "every content entry must become a node"
        );
        assert_eq!(project.root().unwrap().children.len(), 4);
        assert_eq!(
            project.root().unwrap().direct_children,
            0,
            "content entries are not direct `children`"
        );
    }

    /// A content entry may name its slot with an `index`, which is metadata rather than a node type.
    #[test]
    fn an_indexed_content_page_still_yields_its_widget_node() {
        let json = r#"{"carousel":{"pages":[
            {"index":2,"label":{"id":"page-two","text":"Two"}}
        ]}}"#;
        let project = JsonProject::parse(json).expect("valid document");
        let widgets: Vec<&str> = project.walk().map(|node| node.widget.as_str()).collect();
        assert_eq!(widgets, vec!["carousel", "label"]);
    }

    #[test]
    fn the_layout_declaration_names_the_kind_and_its_children() {
        let project = JsonProject::parse(simple()).expect("valid document");
        let (kind, children) = project.layout_declaration().expect("`vbox` must resolve");
        assert!(
            matches!(kind, crate::json::DeclarativeLayoutKind::VBox { .. }),
            "`vbox` must resolve to the VBox kind, got {kind:?}"
        );
        assert_eq!(children, vec![vec![0], vec![1]]);
    }

    #[test]
    fn an_unknown_layout_kind_is_not_reported_as_placed() {
        let json = r#"{"window":{"layout":{"type":"nonsense"}}}"#;
        let project = JsonProject::parse(json).expect("valid");
        assert!(
            project.layout_declaration().is_none(),
            "an unknown kind must mean `not placed`, never a guess"
        );
    }

    #[test]
    fn a_document_without_a_layout_reports_none() {
        let project = JsonProject::parse(r#"{"window":{"title":"T"}}"#).expect("valid");
        assert!(project.layout_declaration().is_none());
    }

    #[test]
    fn descendants_are_the_nested_paths() {
        let project = JsonProject::parse(simple()).expect("valid document");
        assert_eq!(project.descendants(&[]), vec![vec![0], vec![1]]);
        assert!(project.descendants(&[0]).is_empty());
    }

    #[test]
    fn a_root_with_two_widget_keys_is_refused() {
        let error = JsonProject::parse(r#"{"button":{},"label":{}}"#).unwrap_err();
        assert!(error.contains("exactly one widget key"), "got: {error}");
    }

    #[test]
    fn malformed_json_reports_the_parse_error_and_the_size() {
        let error = JsonProject::parse("not json").unwrap_err();
        assert!(error.contains("could not be parsed"), "got: {error}");
    }

    #[test]
    fn a_non_object_node_body_is_refused() {
        let error = JsonProject::parse(r#"{"button": 42}"#).unwrap_err();
        assert!(error.contains("must be a JSON object"), "got: {error}");
    }

    #[test]
    fn a_deeply_nested_document_is_refused_rather_than_recursed() {
        // Build `{"window":{"children":[{"window":{"children":[...]}}]}}` past the bound.
        let mut json = String::from(r#"{"window":{}}"#);
        for _ in 0..(MAX_DEPTH + 2) {
            json = format!(r#"{{"window":{{"children":[{json}]}}}}"#);
        }
        let error = JsonProject::parse(&json).unwrap_err();
        // # Which refusal wins, measured rather than assumed
        //
        // `serde_json` has its own nesting limit and reaches it first at this depth: the error is
        // the reader's nesting refusal, not this module's message. Both are refusals, and the test
        // asserts the property that matters — the document does not parse — rather than the wording
        // of whichever layer refused. Asserting this module's message would have made the test
        // depend on an unreachable branch. Since B32-S4-03 the reader's failure is translated by
        // `parse_json_value` into "… nests objects/arrays deeper than the JSON reader accepts;
        // flatten the structure so it can be read", so the raw serde wording is a second accepted
        // spelling for an older dependency.
        assert!(
            error.contains("deeper than the JSON reader accepts")
                || error.contains("recursion limit"),
            "a too-deep document must be refused, got: {error}"
        );
    }

    #[test]
    fn a_document_just_under_the_bound_is_accepted() {
        // The other direction: the bound must not be so tight that a legal document is refused.
        let mut json = String::from(r#"{"label":{}}"#);
        for _ in 0..8 {
            json = format!(r#"{{"window":{{"children":[{json}]}}}}"#);
        }
        let project = JsonProject::parse(&json).expect("eight levels is well inside the bound");
        assert_eq!(project.len(), 9, "each nesting level contributes one node");
    }
}
