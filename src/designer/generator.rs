// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Mode 2: turn a designer's JSON project into Rust source (BLUE19 T-23).
//!
//! # Why a second output mode exists at all
//!
//! `src/json/` is **mode 1**: a project document is interpreted at run time, so editing it costs no
//! recompilation. That is the right shape for the design loop and the wrong shape for shipping,
//! for two measured reasons:
//!
//! 1. **Weight.** Mode 1 must link a JSON parser, the widget-name arms, the layout kinds and the
//!    property router. A generated program links none of it.
//! 2. **`mini`/`embedded` cannot run mode 1 at all.** `crate::json` and `crate::view` are both
//!    compiled out there (`tools/check_view_platform_gate.sh` asserts this in both directions).
//!    and the `alloc_frugal` budget does not admit either. So for those two profiles mode 2 is not
//!    an alternative — it is the only possible output. That is why this module exists even though
//!    mode 1 works.
//!
//! # The two templates, and why they are not one template with flags
//!
//! | Target | Emitted shape | Why |
//! |---|---|---|
//! | `desktop`/`tablet`/`mobile` | `Node` tree + `ViewEngine::mount` | Reuses the diff engine, so the generated program can rebuild and keep focus/scroll — the same capability mode 1 gets |
//! | `mini`/`embedded` | imperative construction + `add_child` | Both `crate::view` and `crate::json` are absent there, and `create_*` is mostly `cfg(not(alloc_frugal))`-gated |
//!
//! They differ in more than a flag: one builds a *value* and hands it to a diff, the other performs
//! *calls*. Sharing a template would mean every line carrying a conditional, which is how a
//! generator starts emitting `create_button` into a `mini` build (BLUE19 §5.2.4 measured 118
//! `not(alloc_frugal)` gates on `create_*`, so that mistake compiles on desktop and fails only on
//! the target).
//!
//! # The four generation-time constraints (BLUE19 §5.3.3)
//!
//! | # | Constraint | How this module honours it |
//! |---|---|---|
//! | d-1 | Availability must be asked per target, not kept in a list | [`availability`] asks the factory; an unavailable control is **reported**, never generated |
//! | d-2 | CSS is resolved at generation time, inlined as property assignments | [`is_style_only_property`] records CSS-only names; the generated file contains no `apply_css` |
//! | d-3 | Layout is solved at generation time | `plan_geometry` runs the real `crate::layout` engine; the stripped target writes the rects as literals and the default target reports that its product does not carry them (RW-111) |
//! | d-4 | Capacity is checked at generation time | [`GenerationReport::capacity_overflow`] against the target's child capacity |
//!
//! # What this module is *not*
//!
//! It is not an optimizer and it does not invent structure. A document it cannot express is
//! reported in [`GenerationReport::unsupported`] and the affected node is emitted as a comment —
//! the same "reported, not silently dropped" contract the JSON loader follows for a bad binding.
//! A generator that quietly omitted a control would produce a program that looks right and is not.

use crate::compat::{format, HashMap, RefCell, String, Vec};
use crate::json::project::ProjectNode;
use crate::json::JsonProject;
use crate::widget::capability::{WidgetFactory, WIRE_RULES};
use core::fmt::Write as _;
use serde_json::Value;

/// What a generated program is being built for.
///
/// Two values, `Default` and `Stripped`, rather than three profiles: `desktop`/`tablet`/`mobile`
/// emit **identical** code, because the difference between them is device capability discovered at
/// run time (screen size, touch), not a difference in the API surface. Collapsing them is what keeps
/// a designer from maintaining three copies of one template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetProfile {
    /// `desktop` / `tablet` / `mobile`: `crate::view` is available and `create_*` is available.
    Default,
    /// `mini` / `embedded`: no `crate::view`, no `crate::json`, and most `create_*` gated out.
    Stripped,
}

impl TargetProfile {
    /// The `--features` spelling this target is built with.
    ///
    /// The narrowest profile that has the capability, never a fifth alias: BLUE19 §0.3 forbids
    /// inventing a profile name, and a generated file that told its user to build with a made-up
    /// feature would be unusable.
    pub fn feature_hint(self) -> &'static str {
        match self {
            Self::Default => "desktop",
            Self::Stripped => "mini",
        }
    }

    /// How many children a container holds before the target's storage refuses more.
    ///
    /// # Why this is not one number
    ///
    /// `mini` uses `heapless` storage under `alloc_frugal`, and `BaseWidget::children` is a
    /// `MiniVec` with a fixed capacity. Exceeding it **silently drops** the extra children — a
    /// generated program that did so would look complete and be missing controls, so the generator
    /// has to refuse rather than emit. `Default` targets allocate, so their bound is a sanity limit
    /// rather than a storage fact, and [`DEFAULT_CHILD_CAPACITY`] states it as such.
    pub fn child_capacity(self) -> usize {
        match self {
            Self::Default => DEFAULT_CHILD_CAPACITY,
            Self::Stripped => MINI_CHILD_CAPACITY,
        }
    }

    /// The [`TargetSpec`] this generation target describes (BLUE26 B26.01/B26.06).
    ///
    /// # Why the triple is `"unknown"` here, honestly
    ///
    /// This type collapses `desktop`/`tablet`/`mobile` into one `Default`, because they emit
    /// identical code — so it genuinely cannot name *which* triple a `Default` target is for. A
    /// probe built from it therefore carries a `Describable` level rather than a built-verified one,
    /// which is the honest answer: the designer knows the API surface but not the device. Naming a
    /// triple here would be a guess, and a guessed triple is exactly the unattributed fact B26.06
    /// removes.
    ///
    /// [`TargetSpec`]: crate::widget::capability::TargetSpec
    pub fn target_spec(self) -> crate::widget::capability::TargetSpec {
        crate::widget::capability::TargetSpec { profile: self.feature_hint(), triple: "unknown" }
    }
}

/// The `MiniVec` capacity under `alloc_frugal`. Matches `BaseWidget`'s storage.
pub const MINI_CHILD_CAPACITY: usize = 64;

/// The bound a heap-allocating target is held to.
///
/// Not a storage limit — it exists so a runaway generator (a deeply nested tree from a malformed
/// document) is caught here rather than producing a file no compiler will accept.
pub const DEFAULT_CHILD_CAPACITY: usize = 4096;

/// Whether a widget type can be constructed for `target`.
///
/// # Why the answer is obtained by asking rather than by a list (d-1)
///
/// A hand-maintained "what `mini` has" list drifts from `Cargo.toml`'s gates the first time either
/// changes, and the symptom is a generated file that fails to compile on the target only. The
/// honest source is the factory's own registration for the profile being compiled, so this asks it.
///
/// The consequence is that generation is **only as conclusive as the profile it runs under**: a
/// desktop-hosted designer asking about `mini` gets `Local` for a control `mini` lacks. That is why
/// the answer has a third state rather than two — see [`Availability::CrossProfileCaveat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// The factory under the running profile can build this name, and the running profile **is**
    /// the target, so the answer is conclusive.
    Local,
    /// The name is known to the capability table but no constructor under the running profile can
    /// build it — for `mini` that is the normal case for most `create_*` functions.
    Unavailable,
    /// Nothing knows the name: a typo, or a control this version does not ship.
    Unknown,
    /// The name resolves here, but this build's profile differs from the target, so the answer is
    /// **not** conclusive for the target.
    CrossProfileCaveat,
}

impl Availability {
    /// Whether code may be emitted that constructs this name.
    ///
    /// A caveat permits generation because refusing would make cross-profile generation impossible
    /// — the designer necessarily runs on a desktop host. It carries a warning instead, and the
    /// generated file states which profile it was verified under.
    pub fn permits_generation(&self) -> bool {
        matches!(self, Self::Local | Self::CrossProfileCaveat)
    }

    /// Whether a reviewer should be warned about this name.
    pub fn needs_attention(&self) -> bool {
        !matches!(self, Self::Local)
    }
}

/// Why a [`GenerationGap`] was recorded.
///
/// # Why an enumerated reason exists
///
/// `GenerationGap::reason` is human-readable prose, and prose is the wrong thing to branch on.
/// The generator used to report every refusal as "unsupported", which made a wire whose event
/// name the runtime would reject indistinguishable from a control that cannot be constructed.
/// The token is written at the front of `reason`, so existing consumers keep their string while a
/// caller that needs the category can ask [`GenerationGap::reason_kind`] instead of matching text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationGapReason {
    /// The document asked for something this generator cannot express.
    Unsupported,
    /// A container holds more children than the target's storage accepts.
    CapacityOverflow,
    /// Availability could not be settled under the running profile.
    CrossProfile,
    /// A declared `events:` name is not one the control publishes, so no wire can resolve it.
    UnresolvableEvent,
    /// A declared wire carries a value into a channel the runtime's rule table says cannot take it.
    IncompatibleWire,
}

impl GenerationGapReason {
    /// The stable token written at the front of a gap's reason.
    pub const fn token(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::CapacityOverflow => "capacity-overflow",
            Self::CrossProfile => "cross-profile",
            Self::UnresolvableEvent => "unresolvable-event",
            Self::IncompatibleWire => "incompatible-wire",
        }
    }

    /// The reason this token names, if it is one this version knows.
    pub fn from_token(token: &str) -> Option<Self> {
        [
            Self::Unsupported,
            Self::CapacityOverflow,
            Self::CrossProfile,
            Self::UnresolvableEvent,
            Self::IncompatibleWire,
        ]
        .into_iter()
        .find(|reason| reason.token() == token)
    }
}

/// One thing the generator could not do, with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationGap {
    /// The tree path (`[]` = root), so the message identifies the node.
    pub path: Vec<usize>,
    /// The control name the document asked for.
    pub widget: String,
    /// Why it could not be generated.
    pub reason: String,
}

impl GenerationGap {
    /// The category this gap belongs to, when its reason carries a known token.
    ///
    /// A gap recorded before reasons were tokenised has no token and returns `None`; that is an
    /// honest "uncategorised" answer rather than a guess from its prose.
    pub fn reason_kind(&self) -> Option<GenerationGapReason> {
        let token = self.reason.split(':').next()?.trim();
        GenerationGapReason::from_token(token)
    }
}

/// Where one emitted node sits in the generated source (B26.04/RW-42).
///
/// # Why this is side-channel data rather than a comment in the output
///
/// The host used to recover this mapping by scanning the generated text for `.key("…")`
/// literals. That is a byte-level re-parse of this module's own output, and it breaks the
/// moment a key or a control name contains an escaped quote. The emitter already knows the
/// node it is writing, so it records the position while writing instead: no second parse,
/// no agreement to maintain, and the generated bytes stay exactly what they were.
///
/// # What the offsets mean
///
/// `offset`/`length` describe the node's **expression** in the final source (the whole
/// `Node::new(..).key(..)…` chain, children included). For the default template
/// `key_offset`/`key_length` describe the text inside the `.key("…")` literal, so a host can
/// jump straight at the identity it maps to. The stripped template emits no `.key(…)`
/// literal — its identity is the binding name — so there `key_offset == offset` and
/// `key_length == 0`, stated rather than guessed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeAnchor {
    /// The tree path this node occupies (`[]` = root).
    pub path: Vec<usize>,
    /// The key the generated node carries (the text of its `.key("…")` literal).
    ///
    /// This is the generator's path-shaped key (`n_0`, `n_1_0`, …), not the document's `id`: the
    /// committed generated sources are keyed this way so a document's `id` cannot change them.
    /// A host looking a control up by its design-time id reads [`Self::id`].
    pub key: String,
    /// The document's `"id"` attribute for this node, when it declared one.
    ///
    /// The design-time identity, and the value a host's node-to-source map is usually keyed on.
    ///
    /// # Stable interface
    ///
    /// Read from the document's own `"id"` attribute (see `json::project::collect_preorder`),
    /// **never** derived from the generated key: a host may key its source map on this value and
    /// expect the generated `.key(…)` spelling to be irrelevant. Empty attributes (an absent `id`,
    /// or `""`) are reported as `None`, so "no identity declared" is never confused with an empty
    /// one. Requested as a stable interface by upstream feedback `feedback-20261103.md` RW-108;
    /// the same fact is pinned by `generator::tests`, which maps `id = "go"` to key `n_1_0`.
    pub id: Option<String>,
    /// The control name as the document spelled it.
    pub widget: String,
    /// The canonical registry name of the control.
    pub kind: String,
    /// 1-based line of `offset`.
    pub line: usize,
    /// 1-based byte column of `offset`.
    pub column: usize,
    /// Byte offset of the node expression in the generated source.
    pub offset: usize,
    /// Byte length of the node expression.
    pub length: usize,
    /// Byte offset of the key text (inside the quotes) in the generated source.
    pub key_offset: usize,
    /// Byte length of the key text as written (escapes counted as written).
    pub key_length: usize,
}

/// One node's solved rectangle in generation-time coordinates (RW-116).
///
/// # Why this is published
///
/// `plan_geometry` solves with the real layout engine, but the result used to stay inside the
/// generator: a host that wanted to bind its canvas to the document had to re-implement the solve,
/// and the two would drift. This is that result, read-only and keyed on both the tree path and the
/// document's own `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRect {
    /// The tree path this node occupies (`[]` = root).
    pub path: Vec<usize>,
    /// The document's `"id"` attribute, when it declared one — the same value
    /// [`NodeAnchor::id`] carries, so the two side channels agree about identity.
    pub id: Option<String>,
    /// Left edge, in logical pixels, relative to the generated root.
    pub x: i32,
    /// Top edge, in logical pixels, relative to the generated root.
    pub y: i32,
    /// Solved width in logical pixels.
    pub width: u32,
    /// Solved height in logical pixels.
    pub height: u32,
}

/// What one generation run produced and what it could not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GenerationReport {
    /// Nodes emitted.
    pub nodes_emitted: usize,
    /// Properties emitted as assignments.
    pub properties_emitted: usize,
    /// Wires emitted (published `events` bindings plus `on_*` compatibility keys).
    ///
    /// Counted separately from [`Self::properties_emitted`] because a wire is not a property value:
    /// it names a handler the library will bind, and a report that folded the two together could not
    /// answer "did the generated program wire what the document declared?" — the question whose
    /// absence let the generator emit *no* wires at all while reporting a clean run.
    pub wires_emitted: usize,
    /// Things resolved at generation time rather than emitted as calls, with the reason.
    ///
    /// This list is for **benign** routing: a value that reached the generated program through a
    /// different carrier (a style role, the loader-owned geometry route, the root's own geometry).
    /// A declared value that is **not** carried anywhere belongs in [`Self::value_loss`] instead —
    /// the two used to share this list, which made a lost page look as harmless as a routed style.
    pub resolved_at_generation: Vec<String>,
    /// Declared values the generated program does not carry, each with a reason.
    ///
    /// Separate from [`Self::resolved_at_generation`] because this is real loss, not routing: the
    /// document asked for the value and the emitted program has nothing that represents it. It is
    /// part of [`Self::is_clean`] so a run that dropped a value cannot read as a clean result
    /// (principle #12).
    pub value_loss: Vec<GenerationGap>,
    /// Nodes or names the generator refused, each with a reason.
    pub unsupported: Vec<GenerationGap>,
    /// Containers whose child count exceeds the target's capacity.
    pub capacity_overflow: Vec<GenerationGap>,
    /// Names whose availability could not be settled under the running profile.
    pub cross_profile_caveats: Vec<GenerationGap>,
    /// Every built-in icon token the generated source names, in first-reference order, once each.
    ///
    /// # Why the generator reports this instead of leaving it to a reader of the output
    ///
    /// §19.10's pipeline has a step between "resolve the descriptor" and "construct the target API":
    /// report which content the output actually *reaches*, so the build can decide what to carry
    /// before anything is compiled. A caller holding only the source text would have to re-parse the
    /// program to answer the same question, and a trimming decision must not rest on a guess about
    /// what the emitter wrote. The list is deduplicated because it answers "which tokens are
    /// reachable", not "how many times is one written".
    ///
    /// # What it does not claim
    ///
    /// A token appearing here means the generated program *references* it — not that only that
    /// token's payload is linked. The crate compiles its icon payload as one table per build, so
    /// shrinking the table itself is a property of the `icons` feature rather than of a generated
    /// file; this list is the reachable set a build would trim against, which is the part the
    /// generator can answer truthfully.
    pub icon_tokens: Vec<&'static str>,
    /// One entry per emitted node, in emission (pre-order) order (RW-42).
    ///
    /// The list is the source map `designer/generator.rs` used to leave to the host: every
    /// `.key("…")` the output carries has an entry here saying which tree path, which control
    /// kind, and which bytes it belongs to. It is *side-channel* data — it is not written into
    /// the generated file, so the output stays byte-identical to what earlier versions emitted.
    pub node_anchors: Vec<NodeAnchor>,
    /// Diagnostics `json::layout_schema` produced for the document's layout declaration (RW-47).
    ///
    /// # Why they are advisory rather than refusals
    ///
    /// A layout problem does not stop a program from compiling: the parser is deliberately
    /// forgiving, so a dropped or misspelled parameter produces a layout that runs but is not
    /// what the author wrote. That is exactly what a designer has to show before the user
    /// compiles, so the issues are attached to the report rather than appended to
    /// [`Self::unsupported`] (which means "absent from the generated file").
    pub layout_issues: Vec<crate::json::LayoutIssue>,
    /// Targets that solved the document's layout but do not write the coordinates into the file
    /// (RW-111).
    ///
    /// The default product is a `view::Node` tree, and `view::Node` has no geometry field: the
    /// runtime layout places the controls. The solve still runs, because its diagnostics and the
    /// stripped target's constants come from it — but the generated file must not claim to carry
    /// coordinates it does not contain. One entry per such target, path-empty because the gap is
    /// the product's, not a node's.
    pub layout_geometry_gaps: Vec<GenerationGap>,
    /// Every node's solved rectangle, in pre-order (RW-116).
    ///
    /// The generation-time solve (`plan_geometry`) always ran; this is its result, so a host's canvas,
    /// hit test and design-time navigation can consume the same rectangles the generated source is
    /// built from instead of re-solving the document. Side-channel data, like
    /// [`Self::node_anchors`]: nothing here is written into the generated file.
    ///
    /// The list includes the root (path `[]`). A rect solved against the request's client size, so
    /// a host that changes the window width must re-run generation (or call the same solve) to see
    /// the coordinates change.
    pub node_rects: Vec<NodeRect>,
}

/// An anchor whose offset is relative to the body buffer it was recorded in.
///
/// [`assemble`] shifts these by the position the body lands at, so the emitter can record
/// offsets without knowing the header's length; the stripped template records them while it
/// builds its own body, which is a different buffer again.
#[derive(Debug, Clone)]
struct PendingAnchor {
    path: Vec<usize>,
    key: String,
    id: Option<String>,
    widget: String,
    kind: String,
    offset: usize,
    length: usize,
    key_offset: usize,
    key_length: usize,
}

/// Resolves pending offsets into final [`NodeAnchor`]s with line/column positions.
///
/// Line and column are computed here rather than while emitting because a line number depends
/// on the header and on every earlier emission, both of which are only final once
/// [`assemble`] has written the whole file.
fn finalize_anchors(source: &str, pending: Vec<PendingAnchor>) -> Vec<NodeAnchor> {
    // BD-02: one linear scan for every newline, then a binary search per anchor. Each anchor used
    // to rescan the whole prefix, so generation was O(anchors x source bytes).
    let newlines: Vec<usize> = source
        .bytes()
        .enumerate()
        .filter_map(|(index, byte)| (byte == b'\n').then_some(index))
        .collect();
    pending
        .into_iter()
        .map(|anchor| {
            let (line, column) = line_column_from_offsets(source, &newlines, anchor.offset);
            NodeAnchor {
                path: anchor.path,
                key: anchor.key,
                id: anchor.id,
                widget: anchor.widget,
                kind: anchor.kind,
                line,
                column,
                offset: anchor.offset,
                length: anchor.length,
                key_offset: anchor.key_offset,
                key_length: anchor.key_length,
            }
        })
        .collect()
}

/// The 1-based line and byte column of `offset`, given every newline offset in `source`.
///
/// `newlines` is ascending, so the line is a partition point rather than a count over the
/// prefix: O(log lines) per anchor instead of O(bytes before it).
fn line_column_from_offsets(source: &str, newlines: &[usize], offset: usize) -> (usize, usize) {
    let clamped = offset.min(source.len());
    let line_index = newlines.partition_point(|index| *index < clamped);
    let line_start = if line_index == 0 { 0 } else { newlines[line_index - 1] + 1 };
    (line_index + 1, clamped - line_start + 1)
}

/// Notes one built-in icon token as reachable, ignoring a repeat.
fn note_icon_reference(report: &mut GenerationReport, token: &'static str) {
    if !report.icon_tokens.contains(&token) {
        report.icon_tokens.push(token);
    }
}

impl GenerationReport {
    /// Whether anything needs a human's attention.
    pub fn is_clean(&self) -> bool {
        self.unsupported.is_empty()
            && self.value_loss.is_empty()
            && self.capacity_overflow.is_empty()
            && self.cross_profile_caveats.is_empty()
    }

    /// A one-line summary a designer can show without reading the whole report.
    pub fn summary(&self) -> String {
        format!(
            "{} nodes, {} properties, {} wires, {} resolved at generation time, {} values lost, \
             {} unsupported, {} over capacity, {} cross-profile caveats, {} icon tokens reachable, \
             {} node anchors, {} layout issues",
            self.nodes_emitted,
            self.properties_emitted,
            self.wires_emitted,
            self.resolved_at_generation.len(),
            self.value_loss.len(),
            self.unsupported.len(),
            self.capacity_overflow.len(),
            self.cross_profile_caveats.len(),
            self.icon_tokens.len(),
            self.node_anchors.len(),
            self.layout_issues.len()
        )
    }

    /// Whether the document's layout declaration has diagnostics (RW-47).
    ///
    /// Advisory and deliberately **not** part of [`Self::is_clean`]: a clean run means "the
    /// generated file carries everything the document asked for", while a layout diagnostic
    /// means "the layout engine will ignore the thing the document asked for". The second is
    /// actionable before compiling, which is why it has its own predicate instead of being
    /// folded into a refusal the document does not deserve.
    pub fn has_layout_issues(&self) -> bool {
        !self.layout_issues.is_empty()
    }

    /// The anchor for the node with `key`, when exactly one emitted node carries it (RW-42).
    ///
    /// `key` is the generated `.key(..)` text (path-shaped, e.g. `n_1_0`), not the document's
    /// `id`. Because a path is unique within one tree, a first match is the whole answer; a list
    /// built from several documents answers with the first one rather than hiding the overlap.
    /// For the design-time identity use [`Self::anchor_for_id`].
    pub fn anchor_for_key(&self, key: &str) -> Option<&NodeAnchor> {
        self.node_anchors.iter().find(|anchor| anchor.key == key)
    }

    /// The anchor for the node whose document `id` is `id` (RW-42).
    ///
    /// This is the lookup a host's node-to-source map usually needs: the panel addresses a
    /// control by its `id`, while the generated file carries a path-shaped `.key(..)` (see
    /// [`NodeAnchor::key`]). A node without an `id` is not found here; use
    /// [`Self::anchor_for_path`] for it.
    pub fn anchor_for_id(&self, id: &str) -> Option<&NodeAnchor> {
        self.node_anchors.iter().find(|anchor| anchor.id.as_deref() == Some(id))
    }

    /// The anchor for the node at `path` (RW-42).
    pub fn anchor_for_path(&self, path: &[usize]) -> Option<&NodeAnchor> {
        self.node_anchors.iter().find(|anchor| anchor.path.as_slice() == path)
    }
}

/// The result of a generation run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedSource {
    /// The Rust source, ready to write to a file.
    pub source: String,
    /// What happened, including everything refused.
    pub report: GenerationReport,
}

impl GeneratedSource {
    /// The anchor for the node with `key` (RW-42), or `None` when no emitted node carries it.
    pub fn anchor_for_key(&self, key: &str) -> Option<&NodeAnchor> {
        self.report.anchor_for_key(key)
    }

    /// The anchor for the node whose document `id` is `id` (RW-42).
    pub fn anchor_for_id(&self, id: &str) -> Option<&NodeAnchor> {
        self.report.anchor_for_id(id)
    }

    /// The anchor for the node at `path` (RW-42), or `None` when that node was not emitted.
    pub fn anchor_for_path(&self, path: &[usize]) -> Option<&NodeAnchor> {
        self.report.anchor_for_path(path)
    }
}

/// Property names that exist only to carry appearance, and are therefore resolved at generation
/// time rather than emitted (d-2).
///
/// # Why these are dropped rather than assigned
///
/// A generated file must not link the style engine: `crate::style`'s CSS half is gated behind
/// `widgets_unstripped`, so on `mini` there is no `apply_css` to call. The appearance a project
/// declares arrives instead through the setters the control already has, so dropping the *name* is
/// not dropping the *effect* — the effect is carried by the surviving property of the same meaning.
///
/// The list below is names with **no** setter counterpart. Each is recorded in
/// [`GenerationReport::resolved_at_generation`], so a designer can show the user what did not
/// travel rather than leaving them to diff two programs.
pub fn is_style_only_property(name: &str) -> bool {
    matches!(
        name,
        // CSS selector / animation concepts with no per-control storage.
        "css_class"
            | "selector"
            | "transition"
            | "animation"
            | "hover_style"
            | "active_style"
            | "focus_style"
    )
}

/// What a generated program is asked to produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationRequest {
    /// The project document, exactly as the designer saves it.
    pub json: String,
    /// The profile the output is compiled for.
    pub target: TargetProfile,
    /// The client size the layout is solved against (d-3).
    ///
    /// Required rather than defaulted: a layout solved against a guessed size produces coordinates
    /// that are wrong for the real window — and wrong in a way that looks fine in a screenshot.
    pub width: u32,
    /// See [`GenerationRequest::width`].
    pub height: u32,
    /// The name of the generated function.
    pub function_name: String,
}

/// Generates Rust source from a project document.
///
/// # Errors
///
/// Returns the loader's own error when the document does not parse. A generation run over a
/// malformed document could only produce a file that does not compile, and reporting the parse
/// error is more useful than reporting the first symptom of it.
///
/// A document that parses but contains something this generator cannot express **succeeds**, with
/// the refusal recorded in [`GeneratedSource::report`]. That split is deliberate: a project the
/// designer accepts should generate something the user can inspect, with the gaps listed; failing
/// the whole run would leave them with nothing.
pub fn generate(request: &GenerationRequest) -> Result<GeneratedSource, String> {
    // The function name is interpolated verbatim into the emitted `pub fn <name>()`,
    // so it must be a valid Rust identifier before anything is generated. Without
    // this the generator returned `Ok` for a name like `123name` and produced
    // source that does not compile (D08-J-01) — the same refusal every other
    // unsupported input gets, applied at the entry point so all three emit paths
    // (default, stripped and the empty/unsupported source) are covered at once.
    validate_function_name(&request.function_name)?;

    // Mode 1 is the parse half. Reusing it is what makes the two modes agree about what a document
    // *means*; a second parser would be the duplication rule #101 forbids.
    let project = JsonProject::parse(&request.json)?;
    let factory = WidgetFactory::shared();

    let mut report = GenerationReport::default();

    let availability = availability_with(factory, &project.root_widget, request.target);
    match availability {
        Availability::Unavailable | Availability::Unknown => {
            report.unsupported.push(GenerationGap {
                path: Vec::new(),
                widget: project.root_widget.clone(),
                reason: availability_reason(availability),
            });
            return Ok(GeneratedSource { source: empty_source(request), report });
        }
        Availability::CrossProfileCaveat => {
            report.cross_profile_caveats.push(GenerationGap {
                path: Vec::new(),
                widget: project.root_widget.clone(),
                reason: availability_reason(availability),
            });
        }
        Availability::Local => {}
    }

    // d-4: capacity is a property of the tree, so it is checked for every container before any
    // code is emitted. A file that emitted an over-capacity tree would be accepted by the compiler
    // and lose children on the target.
    check_capacity(&project, request.target, &mut report);

    // B26.05/RW-47: the layout schema's diagnostics are part of the generation report. They are
    // collected before emission so a designer can show them next to the gaps, and they never
    // change the emitted bytes (see `collect_layout_diagnostics`).
    collect_layout_diagnostics(&project, &mut report);

    let geometry = plan_geometry(request, &project, &mut report);
    // RW-116: publish the solve. The root is included, so a host can place every node from one list.
    report.node_rects = project
        .walk()
        .map(|node| {
            let (x, y, width, height) = geometry.rect_for(&node.path, node.path.len());
            NodeRect { path: node.path.clone(), id: node.id.clone(), x, y, width, height }
        })
        .collect();
    let mut anchors: Vec<PendingAnchor> = Vec::new();
    let body = match request.target {
        TargetProfile::Default => {
            emit_default_mode(&project, request, &geometry, factory, &mut report, &mut anchors)
        }
        TargetProfile::Stripped => {
            emit_stripped_mode(&project, request, &geometry, factory, &mut report, &mut anchors)
        }
    };

    let source = assemble(request, &project, &body, &report, factory, &mut anchors);
    // RW-42: the anchors are in the report, not in the file. `assemble` has shifted them to
    // absolute offsets by now, so the only work left is line/column resolution.
    report.node_anchors = finalize_anchors(&source, anchors);
    Ok(GeneratedSource { source, report })
}

/// Rejects a `function_name` that could not be emitted as a Rust function name.
///
/// A generated function is written as `pub fn <name>()`, so `name` must be a
/// valid Rust identifier and must not be a reserved keyword. This is checked at
/// the single entry point ([`generate`]) so the default template, the stripped
/// template and the empty "nothing was emitted" source all share one rule
/// (D08-J-01) rather than each growing its own ad-hoc check.
pub fn validate_function_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("generated function name must not be empty".to_string());
    }
    let mut chars = name.chars();
    let first = chars.next().expect("non-empty checked above");
    if !(first == '_' || first.is_alphabetic()) {
        return Err(format!(
            "generated function name {name:?} is not a valid Rust identifier: it must start with a
             letter or underscore, not {first:?}"
        ));
    }
    if let Some(bad) = chars.find(|c| !(*c == '_' || c.is_alphanumeric())) {
        return Err(format!(
            "generated function name {name:?} is not a valid Rust identifier: it contains {bad:?},
             which is not permitted in an identifier"
        ));
    }
    if is_rust_keyword(name) {
        return Err(format!(
            "generated function name {name:?} is a reserved Rust keyword and cannot be a function name"
        ));
    }
    Ok(())
}

/// Whether `name` is a Rust reserved keyword (strict or 2018+ reserved).
///
/// The list is the one `rustc` refuses to accept as an identifier passed to the
/// Rust 2021 edition this crate builds under; a generated `pub fn match(...)`
/// would fail exactly like `pub fn 123name(...)` does.
fn is_rust_keyword(name: &str) -> bool {
    matches!(
        name,
        // Strict keywords.
        "as" | "break" | "const" | "continue" | "crate" | "else" | "enum" | "extern"
            | "false" | "fn" | "for" | "if" | "impl" | "in" | "let" | "loop" | "match"
            | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "self" | "Self" | "static"
            | "struct" | "super" | "trait" | "true" | "type" | "unsafe" | "use" | "where"
            | "while" | "async" | "await" | "dyn"
            // Reserved for future use.
            | "abstract" | "become" | "box" | "do" | "final" | "macro" | "override" | "priv"
            | "typeof" | "unsized" | "virtual" | "yield" | "try"
    )
}

/// Whether `name` can be constructed, and how conclusive the answer is.
///
/// Builds a default [`WidgetFactory`] to answer. A caller that already holds one (the emitter does,
/// for every node in the tree) should call [`availability_with`] instead of rebuilding the registry
/// per node.
pub fn availability(name: &str, target: TargetProfile) -> Availability {
    availability_with(WidgetFactory::shared(), name, target)
}

/// [`availability`], using a caller-supplied factory.
///
/// # Why the factory is a parameter
///
/// The generator builds one `WidgetFactory` for the whole document. Probing availability through it
/// (rather than constructing a fresh registry for every node) is both cheaper and the reason the
/// emitter's `factory` parameter is live rather than threaded through and discarded.
///
/// The probe reads the constructor table (`constructor_for`) rather than building a throwaway
/// control, so a per-node availability answer costs one map lookup instead of a full construction
/// (G-500).
pub fn availability_with(
    factory: &WidgetFactory,
    name: &str,
    target: TargetProfile,
) -> Availability {
    // The constructor **table** is the availability probe: `constructor_for` answers with the
    // registered `WidgetCtor` through the same normalised-name lookup `create` performs, and
    // returns `None` exactly when no constructor is registered for the name under this profile —
    // without paying a control construction to learn that the answer was "no". Asking the table
    // rather than instantiating a 1×1 control is what makes d-1 a measurement rather than a
    // hand-maintained list of what `mini` has, and stops a per-node metadata query from paying a
    // full construction cost (G-500).
    if factory.constructor_for(name).is_some() {
        if host_profile_matches(target) {
            Availability::Local
        } else {
            Availability::CrossProfileCaveat
        }
    } else if factory.capability(name).is_some() {
        // The capability table knows the name but no constructor does: either the target profile
        // gates it out (`mini` gates most `create_*`) or the name is an alias that is not
        // constructible. Both mean "do not generate this".
        Availability::Unavailable
    } else {
        Availability::Unknown
    }
}

/// Whether the profile this code is *compiled under* is the profile being generated for.
fn host_profile_matches(target: TargetProfile) -> bool {
    let host_is_stripped = cfg!(all(not(full_widgets), not(widgets_unstripped)));
    host_is_stripped == (target == TargetProfile::Stripped)
}

/// A [`TargetProbe`] for `name`, carrying the target and the verification level (BLUE26 B26.06).
///
/// # Why this exists beside [`availability`]
///
/// [`availability`] answers "may I emit this?" with a four-state verdict tuned to generation. This
/// answers "what is true about the target?" with a [`TargetProbe`] that names the target and states
/// *how* the answer was reached — which is what a caller that must report a support claim (rather
/// than decide whether to emit) needs. The two share the same underlying probe
/// (`factory.constructor_for`), so they cannot disagree about whether a control is buildable.
///
/// # Why the level is never `BuiltVerified` here
///
/// A generation run happens on a host whose profile need not be the target's, and this type does
/// not carry the target's triple — so a probe from it is at best `Describable`. Claiming
/// `BuiltVerified` would require a target build to have actually run, which this call cannot know.
///
/// [`TargetProbe`]: crate::widget::capability::TargetProbe
#[cfg(full_widgets)]
pub fn target_probe(
    factory: &WidgetFactory,
    name: &str,
    target: TargetProfile,
) -> crate::widget::capability::TargetProbe {
    use crate::widget::capability::CurrentBuildVerdict;
    // The same constructor-table probe `availability_with` reads (G-500): the registered
    // `WidgetCtor` answers whether the name is buildable under this profile without
    // constructing a control to find out.
    let verdict = if factory.constructor_for(name).is_some() {
        CurrentBuildVerdict::Usable
    } else if factory.capability(name).is_some() {
        CurrentBuildVerdict::Unbuildable
    } else {
        CurrentBuildVerdict::Unknown
    };
    crate::widget::capability::probe_capability(name, target.target_spec(), verdict)
}

/// A human-readable reason for a non-`Local` availability answer.
fn availability_reason(availability: Availability) -> String {
    match availability {
        Availability::Unavailable => String::from(
            "the running profile cannot construct this control, so it is gated out of the target \
             too (this is how `mini` gates most `create_*` functions)",
        ),
        Availability::Unknown => String::from(
            "no capability and no constructor is registered for this name: it is a typo or a \
             control this version does not ship",
        ),
        Availability::CrossProfileCaveat => String::from(
            "resolved under the running profile, which differs from the target; regenerate under \
             the target's features to make this conclusive",
        ),
        Availability::Local => String::new(),
    }
}

fn empty_source(request: &GenerationRequest) -> String {
    format!(
        "// generated for `{}` — nothing was emitted; see the generation report.\n\
         pub fn {}() {{}}\n",
        request.target.feature_hint(),
        request.function_name
    )
}

/// Renders a JSON scalar as the document text the layout schema validator reads.
///
/// The schema validator takes `String` values because it is also reachable from the ABI, where
/// the document arrives as text rather than as `serde_json::Value`. A nested object or array has
/// no honest scalar spelling, so it answers `None` and the caller reports the mismatch instead
/// of stringifying structure into a value the validator would then judge as a typo.
fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

/// Attaches `json::layout_schema`'s diagnostics to the generation report (B26.05/RW-47).
///
/// # Why this reads the declaration rather than the parsed layout kind
///
/// The parser is deliberately forgiving: a misspelled parameter or a value of the wrong type
/// falls back to a default so a slightly wrong document still renders. A designer needs the
/// opposite answer — *what did the document ask for that this build will not honour?* — and
/// that strict answer already exists in [`crate::json::validate_layout_object`] and
/// [`crate::json::validate_child_attrs`]. Calling them here is what connects the schema to the
/// generation pipeline instead of leaving it reachable only from a panel.
///
/// The root is the only node with a layout declaration in a project document, and the child
/// attributes the schema can judge are the ones a child may carry (`stretch`, `col`, `region`, …).
/// An arbitrary property on a child is **not** passed to the validator: the child body is a
/// control description, not an attribute bag, and treating every key as a layout attribute would
/// report every `text` as an unknown field.
fn collect_layout_diagnostics(project: &JsonProject, report: &mut GenerationReport) {
    let Some(root) = project.root() else { return };
    let Some(layout) = root.property("layout") else { return };
    let Some(obj) = layout.as_object() else { return };

    let schema =
        obj.get("type").and_then(Value::as_str).and_then(crate::json::layout_schema_for_type);
    let mut declared: HashMap<String, String> = HashMap::new();
    for (key, value) in obj {
        // The child list is structure, not a layout parameter.
        if key == "children" {
            continue;
        }
        match scalar_text(value) {
            Some(text) => {
                declared.insert(key.clone(), text);
            }
            None => {
                // A non-scalar parameter is reported against the kind its schema declares. An
                // unknown type is already reported by `validate_layout_object`, so only a known
                // kind supplies an expectation here.
                if let Some(param) = schema.and_then(|schema| schema.param(key)) {
                    report.layout_issues.push(crate::json::LayoutIssue {
                        path: Vec::new(),
                        diagnostic: crate::json::LayoutDiagnostic::WrongKind {
                            key: key.clone(),
                            expected: param.kind,
                        },
                    });
                }
            }
        }
    }
    report.layout_issues.extend(crate::json::validate_layout_object(&declared, &[]));

    let Some(type_token) = obj.get("type").and_then(Value::as_str) else { return };
    for index in 0..root.children.len() {
        let Some(child) = project.child_of(root, index) else { continue };
        let mut attrs: HashMap<String, String> = HashMap::new();
        for attr in crate::json::CHILD_ATTR_SCHEMA {
            let Some(text) = child.property(attr.key).and_then(scalar_text) else { continue };
            attrs.insert(String::from(attr.key), text);
        }
        if attrs.is_empty() {
            continue;
        }
        report.layout_issues.extend(crate::json::validate_child_attrs(
            &attrs,
            type_token,
            &child.path,
        ));
    }
}

/// Checks every container against the target's capacity (d-4).
fn check_capacity(project: &JsonProject, target: TargetProfile, report: &mut GenerationReport) {
    let capacity = target.child_capacity();
    for node in project.walk() {
        if node.children.len() <= capacity {
            continue;
        }
        report.capacity_overflow.push(GenerationGap {
            path: node.path.clone(),
            widget: node.widget.clone(),
            reason: format!(
                "{} children exceeds the target's capacity of {capacity}; the fixed-capacity storage \
                 drops the excess silently, so this must be split rather than generated",
                node.children.len()
            ),
        });
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// mode 2 / default template: build a `Node` tree and hand it to `ViewEngine`
// ─────────────────────────────────────────────────────────────────────────────

fn emit_default_mode(
    project: &JsonProject,
    request: &GenerationRequest,
    geometry: &GeometryPlan,
    factory: &WidgetFactory,
    report: &mut GenerationReport,
    anchors: &mut Vec<PendingAnchor>,
) -> String {
    let mut node_code = String::new();
    emit_node(project, request, &[], 1, geometry, factory, &mut node_code, report, anchors);

    // The tree value is emitted into its own buffer, so its anchors are relative to that buffer.
    // The body adds a statement prefix in front of it; shift every anchor once so the offsets
    // name the generated text rather than the buffer it was built in (RW-42).
    const TREE_PREFIX: &str = "    let tree = ";
    for anchor in anchors.iter_mut() {
        anchor.offset += TREE_PREFIX.len();
        anchor.key_offset += TREE_PREFIX.len();
    }

    let mut body = String::new();
    body.push_str(TREE_PREFIX);
    body.push_str(&node_code);
    body.push_str(";\n\n");

    // `ViewEngine::mount` needs a `View` and a `create` callback. Both are generated, so the
    // program contains no JSON loader and no widget-name table: `build` returns the value just
    // constructed, and the generated `create_for` matches on the type names this file was
    // generated from.
    body.push_str(
        "    // The `View` value is the generated tree, and `create_for` is generated too, so this\n\
         \x20   // program links no JSON parser and no widget-name table (mode 1's weight).\n\
         \x20   let mut engine = rust_widgets::view::ViewEngine::new();\n\
         \x20   let report = engine.mount(&GeneratedTree { tree }, &create_for);\n\
         \x20   let _ = report;\n",
    );
    body
}

/// The declared schema of `property` on the control `widget_name` names, when the registry has one.
///
/// Used by the emitter's schema pre-check. Returns `None` for a control or property the registry
/// does not describe — the honest answer, because an absent schema means "nothing was declared",
/// not "anything is accepted", and only a declared constraint can refuse a value.
fn declared_property_schema(
    factory: &WidgetFactory,
    widget_name: &str,
    property: &str,
) -> Option<crate::widget::capability::PropertySchema> {
    let capability = factory.capability(widget_name)?;
    capability
        .properties
        .iter()
        .find(|schema| crate::widget::capability::same_key(schema.name, property))
        .copied()
}

/// Appends formatted text to `out` without the intermediate `String` that
/// `push_str(&format!(..))` allocates.
///
/// This file builds source text a fragment at a time — per node, per property, per statement — and
/// every `push_str(&format!(..))` used to allocate a temporary `String`, copy the formatted bytes
/// into it, copy them again into `out`, and free it. `fmt::Arguments` writes straight into the
/// buffer instead: one copy, no allocation.
///
/// Writing into a `String` cannot fail; the `Result` exists only because `fmt::Write` is shared
/// with fallible sinks, which is why it is dropped here rather than at every call site.
fn push_fmt(out: &mut String, args: core::fmt::Arguments<'_>) {
    let _ = core::fmt::Write::write_fmt(out, args);
}

/// Whether `event` is a name `widget`'s capability publishes.
///
/// The capability table is derived from the published-name census and is exactly the list
/// `connect_event` validates against, so this answers "can a wire to this name ever resolve?"
/// rather than the weaker "is the control constructible?".
fn event_is_published(widget: &str, event: &str) -> bool {
    WidgetFactory::shared()
        .capability(widget)
        .and_then(|capability| crate::widget::capability::find_event_schema(capability, event))
        .is_some()
}

/// The payload kind `widget`'s `event` declares, or `None` when it is payload-free or unknown.
///
/// The kind comes from the same capability schema the runtime validates names against, so the
/// generator's wire check reads the declaration a designer would display rather than guessing from
/// the event's spelling.
fn event_payload_kind(
    widget: &str,
    event: &str,
) -> Option<crate::widget::capability::PropertyValueKind> {
    WidgetFactory::shared()
        .capability(widget)
        .and_then(|capability| crate::widget::capability::find_event_schema(capability, event))
        .and_then(|schema| schema.payload)
}

/// Whether the control itself resolves `event` through `event_signal_dyn`.
///
/// # Why the capability check alone was the wrong half
///
/// The capability table says a name is **published**; it does not say the control has an arm for
/// it. The two are different facts, and W-01..W-07 were exactly the gap between them: the name was
/// in the table, the generator reported a clean document, and the emitted program failed at
/// `connect_event` or wired a name that never fired. The reverse check asks the control the same
/// question the runtime will ask it, so the report names both failures — an unpublished name and a
/// published one with no arm — before the program is compiled.
///
/// A control the factory cannot construct is reported by the availability check above, so `None`
/// here means "could not ask", which is not evidence of a missing arm. Treating it as resolved
/// keeps the two gaps separate rather than reporting the same unsupported control twice.
///
/// # Why this is the one probe that still constructs (G-500)
///
/// The arm state is the one fact the capability/property schema cannot express: `event_signal_dyn`
/// is a method on the live control, resolution is opt-in per control (an unconverted control
/// answers `None` for every name while its capability table may still publish events), and which
/// controls have converted is recorded only in `tools/check_event_signal_dyn.py`'s `CONVERTED`
/// list — no metadata surface in the crate carries that fact. Construction is therefore kept for
/// exactly this question. What it no longer pays is construction **per declared wire**: the probe
/// instance is memoized per canonical name, so a document with ten wires on one button asks one
/// constructed button ten times instead of building ten throwaway buttons. The instance is never
/// mounted — construction alone registers nothing; `JsonLoader` routes mounting through the
/// backend creation funnel — so keeping it alive changes no run-time state, and the signal
/// reference an arm hands out is consumed before the call returns.
fn event_resolves_dynamically(widget: &str, event: &str) -> Option<bool> {
    let factory = WidgetFactory::shared();
    let canonical = factory.canonical_name(widget);
    PROBE_CONTROLS.with(|probes| {
        let mut probes = probes.borrow_mut();
        let probe = match probes.get(&canonical) {
            Some(probe) => probe,
            None => {
                let probe = factory.create(&canonical, crate::core::Rect::new(0, 0, 1, 1), "")?;
                probes.insert(canonical.clone(), probe);
                // The entry was inserted above, so the lookup cannot miss.
                probes.get(&canonical).expect("probe was just inserted")
            }
        };
        Some(probe.event_signal_dyn(event).is_some())
    })
}

thread_local! {
    /// One constructed probe per canonical control name, shared by every wire the generator
    /// checks against that control. See `event_resolves_dynamically` for why construction is
    /// kept at all and why the instances are never mounted.
    static PROBE_CONTROLS: RefCell<HashMap<crate::compat::String, Box<dyn crate::widget::Widget>>> =
        RefCell::new(HashMap::new());
}

/// Emits one `Node::new(..)` expression, recursing into children.
#[allow(clippy::too_many_arguments)]
fn emit_node(
    project: &JsonProject,
    request: &GenerationRequest,
    path: &[usize],
    depth: usize,
    geometry: &GeometryPlan,
    factory: &WidgetFactory,
    out: &mut String,
    report: &mut GenerationReport,
    anchors: &mut Vec<PendingAnchor>,
) {
    let Some(node) = project.node(path) else {
        report.unsupported.push(GenerationGap {
            path: path.to_vec(),
            widget: String::from("?"),
            reason: String::from(
                "the parsed project has no node at this path; the parser and the generator \
                 disagree about the document's shape",
            ),
        });
        out.push_str("Node::new(\"__missing__\")");
        return;
    };

    let availability = availability_with(factory, &node.widget, request.target);
    if !availability.permits_generation() {
        report.unsupported.push(GenerationGap {
            path: path.to_vec(),
            widget: node.widget.clone(),
            reason: availability_reason(availability),
        });
        // A comment-carrying placeholder rather than nothing: an omitted link in a builder chain
        // would not compile, and a silently shorter chain would be a tree with an unstated hole.
        out.push_str("Node::new(\"__unsupported__\")");
        return;
    }
    if availability == Availability::CrossProfileCaveat {
        report.cross_profile_caveats.push(GenerationGap {
            path: path.to_vec(),
            widget: node.widget.clone(),
            reason: availability_reason(availability),
        });
    }

    // A node that references a command the project does not declare would be generated with an
    // id that no registry can resolve. Report the dangling reference rather than writing a wire
    // that looks valid and silently does nothing.
    if let Some(action_id) = node.action_id.as_deref() {
        if project.action(action_id).is_none() {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "{}: `action_id` `{action_id}` on {} references no command in the project's \
                     `actions` section",
                    GenerationGapReason::Unsupported.token(),
                    node_label(path, &node.widget)
                ),
            });
        }
    }

    report.nodes_emitted += 1;

    // RW-117: the interpreted path selects this node by `breakpoints`; the generated tree has no
    // per-node tier carrier, so the node is emitted in every tier. Report the difference rather
    // than let the generated program silently disagree with the preview (principle #12/#13).
    if node.property("breakpoints").is_some() {
        report.unsupported.push(GenerationGap {
            path: path.to_vec(),
            widget: node.widget.clone(),
            reason: format!(
                "`breakpoints` on {} is not emitted: the generated tree has no per-node tier \
                 selection, so this node appears in every breakpoint tier",
                node_label(path, &node.widget)
            ),
        });
    }

    let mut line = format!("Node::new({})", quote(&node.widget));
    push_fmt(&mut line, format_args!(".key({})", quote(&node.key)));

    // The diff engine re-runs layout when the window resizes, so this template does **not** freeze
    // coordinates (d-3 applies to the stripped target, where nothing would re-run them). The root's
    // size is emitted so the first frame has a real client area to solve against.
    //
    // # Why the size is no longer emitted as a property
    //
    // It used to be `.prop("width", UInt(..)).prop("height", UInt(..))`, and both writes were
    // refused. `WINDOW_PROPERTIES` (`properties_other.in.rs`) publishes `title`,
    // `title_bar_height`, `close_button_size`, `button_spacing`, `enabled`, `visible`, `tooltip`
    // and `geometry` — **no `width` and no `height`**. And `geometry`, the one name that does
    // describe a rectangle, is explicitly **read-only** through this contract
    // (`properties_trait.rs`: "a control's rectangle is owned by the layout that placed it").
    //
    // So the generated program reported `PropertyRefused` for its own root while mode 1 set the
    // same size successfully through the loader's `apply_geometry_shorthand` — two front ends, one
    // document, two different results (rule #101).
    //
    // The honest expression is the one the *root control's own storage* uses:
    // `BaseWidget::geometry`, which the layout reads and which no property contract owns. The
    // emitter records it in the report so its absence from the property list is a stated decision
    // rather than a silent omission (rule #12).
    if depth == 1 {
        report.resolved_at_generation.push(format!(
            "the root `{}` is sized {}x{} through its own geometry (a window publishes neither \
             `width` nor `height`, and `geometry` is read-only through the property contract)",
            node.widget, geometry.root.2, geometry.root.3
        ));
    }

    for (name, value) in node.scalar_properties() {
        if is_style_only_property(&name) {
            report.resolved_at_generation.push(format!(
                "`{name}` on {} is resolved into the style",
                node_label(path, &node.widget)
            ));
            continue;
        }
        if is_wire_key(&name) {
            // Handled below: a wire is not a property assignment in either mode.
            continue;
        }
        // # Which loader-owned keys are still emitted, and why
        //
        // Most loader-led keys are consumed by the loader's own dedicated paths
        // (`apply_geometry_shorthand`, `apply_style_padding`, `apply_hex_color`,
        // `apply_child_placement`), and no control publishes them as property names. Emitting
        // `.prop("background", ..)` therefore produced a write the router refused with
        // `UnknownProperty` — a generated `ApplyReport` full of errors for a document mode 1 applies
        // cleanly.
        //
        // `text` and `title` are the exception, and dropping them would be the *opposite* error: the
        // generated `create_for` reads them from the node to supply the constructor's own `text`
        // argument (`Label::new(text, geometry)`), so suppressing them produced a program whose
        // labels were empty. They must travel; what must not travel is a key nothing can accept.
        //
        // # Why the predicate is the loader's own
        //
        // `crate::json::is_loader_owned_key` is the *loader's* list, not a second copy here: the two
        // front ends have to answer "is this key a property?" identically or they will drift (rule
        // #101). Before this the generator consulted `is_style_only_property`, which lists only
        // CSS-internal words (`css_class`, `selector`, `transition`, …) and not one real JSON key.
        if crate::json::is_loader_owned_key(&name) && !carries_constructor_text(&name) {
            // Reported rather than silently dropped (rule #12): the value *is* carried, but by the
            // control's own geometry/style storage rather than by a property write.
            report.resolved_at_generation.push(format!(
                "`{name}` on {} is applied through the loader-owned route, not a property write",
                node_label(path, &node.widget)
            ));
            continue;
        }
        // # The schema pre-check: the same validator the runtime write and the loader use
        //
        // A declared value the property's own schema refuses is reported here rather than emitted,
        // for the reason the root's `width`/`height` are: a generated program whose own
        // `ApplyReport` is full of refusals for a document the loader rejects too is telling the
        // author nothing they cannot learn earlier. The check calls
        // `capability::validate_property_value` — the *same* function `write_property` and the
        // JSON loader call — so the three paths cannot disagree about what a property accepts
        // (BLUE26 B26.02). An unknown control or property is not this check's business; those are
        // reported by the availability probe and by the runtime contract respectively.
        if let Some(schema) = declared_property_schema(factory, &node.widget, &name) {
            // The JSON value is read through the loader's own conversion, so the pre-check judges
            // the value the loader would have written rather than a second reading of it.
            let declared_value = crate::json::to_capability_value(&value, Some(schema.value_kind));
            if let Some(declared_value) = declared_value {
                if let Err(violation) = crate::widget::capability::validate_property_value(
                    &name,
                    &schema,
                    &declared_value,
                ) {
                    report.unsupported.push(GenerationGap {
                        path: path.to_vec(),
                        widget: node.widget.clone(),
                        reason: format!(
                            "`{name}` on {} is not emitted: {violation}",
                            node_label(path, &node.widget)
                        ),
                    });
                    continue;
                }
            }
        }
        push_fmt(
            &mut line,
            format_args!(".prop({}, {})", quote(&name), capability_value_expr(&value)),
        );
        report.properties_emitted += 1;
    }

    // Record-list properties, which `scalar_properties` cannot carry (BLUE26 B26.09).
    //
    // # Why this is a second loop rather than one over every property
    //
    // A record list is emitted only when the **control declares the property as `Records`**. A
    // document may hold an array of objects for a key no control declares that way (a JSON blob a
    // host reads itself), and emitting it as a record write would be an emitted write the router
    // refuses — the same defect the loader-owned-key rule above exists to prevent. So the declared
    // schema decides, and a shape the control cannot take is *reported* rather than dropped.
    for (name, value) in node.record_properties() {
        let Some(schema) = declared_property_schema(factory, &node.widget, &name) else {
            // An array of objects under a key no control declares is structurally lost by this
            // emitter: unlike the scalar loader-owned keys there is no generated-tree route that
            // carries it (`menus` and a tool box's `items` are the live cases). File it as loss.
            report.value_loss.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is not a property of the control, so its value is not emitted",
                    node_label(path, &node.widget)
                ),
            });
            continue;
        };
        // An empty array is claimed by both shape tests. When the declaration is a list kind, the
        // list loop is the one that can emit it, so the record loop leaves it alone rather than
        // mis-reporting it as "not a record list".
        if is_list_kind(schema.value_kind) && value.as_array().is_some_and(|items| items.is_empty())
        {
            continue;
        }
        if schema.value_kind != crate::widget::capability::PropertyValueKind::Records {
            report.value_loss.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is declared `{}`, not a record list, so its array value is not \
                     emitted",
                    node_label(path, &node.widget),
                    crate::widget::capability::value_kind_token(schema.value_kind)
                ),
            });
            continue;
        }
        let row_schema =
            schema.record_schema.expect("a `Records` schema declares its record shape");
        let Some(expr) = record_list_expr(&value, row_schema, &mut report.icon_tokens) else {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is not emitted: the array does not hold objects with scalar \
                     fields, so it is not a record list",
                    node_label(path, &node.widget)
                ),
            });
            continue;
        };
        // The same pre-check the scalar loop runs, through the same function, so a record list the
        // control would refuse is reported at generation time rather than emitted into a program whose
        // own `ApplyReport` would then be full of refusals for a document the loader rejects too.
        let declared_value = crate::json::to_capability_value_with_record_schema(
            &value,
            Some(schema.value_kind),
            Some(row_schema),
        )
        .and_then(|decoded| match decoded {
            crate::widget::capability::CapabilityValue::Records(list) => Some(list.with_schema(
                schema.record_schema.expect("a `Records` schema declares its record shape"),
            )),
            _ => None,
        });
        match declared_value {
            Some(list) => {
                let value = crate::widget::capability::CapabilityValue::Records(list);
                if let Err(violation) =
                    crate::widget::capability::validate_property_value(&name, &schema, &value)
                {
                    report.unsupported.push(GenerationGap {
                        path: path.to_vec(),
                        widget: node.widget.clone(),
                        reason: format!(
                            "`{name}` on {} is not emitted: {violation}",
                            node_label(path, &node.widget)
                        ),
                    });
                    continue;
                }
            }
            None => {
                report.unsupported.push(GenerationGap {
                    path: path.to_vec(),
                    widget: node.widget.clone(),
                    reason: format!(
                        "`{name}` on {} is not emitted: the value is not a record list",
                        node_label(path, &node.widget)
                    ),
                });
                continue;
            }
        }
        push_fmt(&mut line, format_args!(".prop({}, {expr})", quote(&name)));
        report.properties_emitted += 1;
    }

    // List properties (`StringList`/`NumberList`/`ColorList`), which neither the scalar loop nor
    // the record loop can carry.
    //
    // # Why the declared kind decides
    //
    // The JSON shape alone cannot tell a list from a record list, and it says nothing at all about
    // whether the control publishes the key. The declared kind is what makes `"items": ["a"]` a
    // `Tuple` of strings for a combo box, while an array under a key no control declares is reported
    // rather than turned into a write the router would refuse. A list kind the document cannot
    // satisfy is refused with its reason, never silently dropped.
    for (name, value) in node.list_properties() {
        let Some(schema) = declared_property_schema(factory, &node.widget, &name) else {
            if crate::json::is_loader_owned_key(&name) {
                // The loader's own path carries it (a combo box's `items` is also construction-time
                // data), so this is routing rather than loss.
                report.resolved_at_generation.push(format!(
                    "`{name}` on {} is applied through the loader-owned route, not a property write",
                    node_label(path, &node.widget)
                ));
            } else {
                report.value_loss.push(GenerationGap {
                    path: path.to_vec(),
                    widget: node.widget.clone(),
                    reason: format!(
                        "`{name}` on {} is not a property of the control, so its list value is not \
                         emitted",
                        node_label(path, &node.widget)
                    ),
                });
            }
            continue;
        };
        if !is_list_kind(schema.value_kind) {
            // An empty array is also the record list's empty value; the record loop owns that case.
            // Any other array under a non-list kind is a value this emitter cannot express.
            if schema.value_kind != crate::widget::capability::PropertyValueKind::Records {
                report.value_loss.push(GenerationGap {
                    path: path.to_vec(),
                    widget: node.widget.clone(),
                    reason: format!(
                        "`{name}` on {} is declared `{}`, not a list, so its array value is not \
                         emitted",
                        node_label(path, &node.widget),
                        crate::widget::capability::value_kind_token(schema.value_kind)
                    ),
                });
            }
            continue;
        }
        let Some(decoded) = crate::json::to_capability_value(&value, Some(schema.value_kind))
        else {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is not emitted: the array does not hold elements the declared \
                     `{}` accepts",
                    node_label(path, &node.widget),
                    crate::widget::capability::value_kind_token(schema.value_kind)
                ),
            });
            continue;
        };
        let Some(expr) = capability_value_tuple_expr(&decoded) else {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is not emitted: its declared `{}` has no generated list spelling",
                    node_label(path, &node.widget),
                    crate::widget::capability::value_kind_token(schema.value_kind)
                ),
            });
            continue;
        };
        // The same pre-check the scalar and record loops run, through the same validator.
        if let Err(violation) =
            crate::widget::capability::validate_property_value(&name, &schema, &decoded)
        {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is not emitted: {violation}",
                    node_label(path, &node.widget)
                ),
            });
            continue;
        }
        push_fmt(&mut line, format_args!(".prop({}, {expr})", quote(&name)));
        report.properties_emitted += 1;
    }

    // Object-valued `icon_source` properties are emitted only when their declared schema says
    // IconSpec. Built-ins are directly constructible; resource IDs require an apply context and
    // must not be mistaken for filesystem paths by generated Rust.
    for (name, value) in node.icon_spec_properties() {
        let Some(schema) = declared_property_schema(factory, &node.widget, &name) else {
            if crate::json::is_loader_owned_key(&name) {
                // `layout` and the other loader-owned objects are consumed by a dedicated path, so
                // they are routing, not loss. Only a key nothing carries is value loss.
                report.resolved_at_generation.push(format!(
                    "`{name}` on {} is applied through the loader-owned route, not a property write",
                    node_label(path, &node.widget)
                ));
            } else {
                report.value_loss.push(GenerationGap {
                    path: path.to_vec(),
                    widget: node.widget.clone(),
                    reason: format!(
                        "`{name}` on {} is not a property of the control, so its object value is not \
                         emitted",
                        node_label(path, &node.widget)
                    ),
                });
            }
            continue;
        };
        if schema.value_kind != crate::widget::capability::PropertyValueKind::IconSpec {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is declared `{}`, not an icon descriptor",
                    node_label(path, &node.widget),
                    crate::widget::capability::value_kind_token(schema.value_kind)
                ),
            });
            continue;
        }
        let Some(crate::widget::capability::CapabilityValue::IconSpec(
            crate::widget::icon_source::IconSpec::Builtin(icon),
        )) = crate::json::to_capability_value(&value, Some(schema.value_kind))
        else {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is not emitted: resource icons need an explicit apply context, \
                     and malformed icon descriptors are refused",
                    node_label(path, &node.widget)
                ),
            });
            continue;
        };
        if let Err(violation) = crate::widget::capability::validate_property_value(
            &name,
            &schema,
            &crate::widget::capability::CapabilityValue::IconSpec(
                crate::widget::icon_source::IconSpec::Builtin(icon),
            ),
        ) {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` on {} is not emitted: {violation}",
                    node_label(path, &node.widget)
                ),
            });
            continue;
        }
        let _ = write!(line,
            ".prop({}, CapabilityValue::IconSpec(rust_widgets::widget::icon_source::IconSpec::Builtin(\
             rust_widgets::widget::IconName::from_name({}).expect(\"validated icon token\"))))",
            quote(&name),
            quote(icon.as_str())
        );
        note_icon_reference(report, icon.as_str());
        report.properties_emitted += 1;
    }

    out.push_str(&line);

    // RW-42: the node expression starts here, and the key literal starts after the constructor
    // head plus `.key("`. `key_length` is the *written* length (escapes counted as written), so a
    // host slicing `source[key_offset..key_offset + key_length]` gets the key text it must map.
    let node_start = out.len() - line.len();
    // The constructor head is `Node::new("<widget>")`; measuring it directly is exact even if a
    // path-derived key happened to contain the `.key(` spelling.
    let head_len = "Node::new(".len() + quote(&node.widget).len() + ")".len();
    let key_offset = node_start + head_len + ".key(\"".len();
    let key_length = quote(&node.key).len().saturating_sub(2);
    // Recorded before the children so the list is in pre-order; `length` is filled in once the
    // whole expression (children and wire props included) has been written.
    let anchor_index = anchors.len();
    anchors.push(PendingAnchor {
        path: path.to_vec(),
        key: node.key.clone(),
        id: node.id.clone(),
        widget: node.widget.clone(),
        kind: factory.canonical_name(&node.widget),
        offset: node_start,
        length: 0,
        key_offset,
        key_length,
    });

    // Children, then the wires. A wire references the node it leaves from and by name, so it is
    // emitted after the whole tree value exists.
    //
    // # How a wire is carried
    //
    // A wire is emitted as a **prop** whose name is the key the document used (`events` for a
    // published binding, `on_click` / `on_change` / … for a compatibility one) and whose value is
    // the handler name. `create_for` reads them back and hands each to
    // [`crate::json::bind_published_event`] / [`crate::json::bind_marker_event`] — the library's
    // own binding, which is what rule #98 requires: the generated program chooses *what* to wire,
    // never *how*.
    //
    // # The defect this replaces
    //
    // The comment above used to say "then the wires" and the code emitted none: `is_wire_key`
    // skipped them in the property loop, and nothing else ever looked at
    // `declared_handlers`. A document declaring `events: { clicked: "on_save" }` produced a
    // program with no reference to `on_save` at all, so the handler could never run — silently,
    // because the name had been validated at generation time and therefore looked fine.
    // `examples/probe_generated_wires.rs` measured it: two declared wires, zero emitted.
    for (key, handler) in node.declared_handlers() {
        // A wire is only useful if `event_signal_dyn` can resolve the name. Mode 1 already asks
        // this question (`JsonLoader::control_publishes`) and refuses the binding; the generator
        // used to emit the prop regardless, so a document bound to an unconverted event produced
        // a program that reported a clean run and failed at `connect_event`. The capability table
        // is the same published-name source the loader consults, so this check cannot drift from
        // what the runtime accepts.
        let published = event_is_published(&node.widget, &key);
        let resolves = event_resolves_dynamically(&node.widget, &key);
        if !published || resolves == Some(false) {
            let detail = if !published {
                "is not a published event, so `event_signal_dyn` cannot resolve it"
            } else {
                "is published but the control has no `event_signal_dyn` arm for it, so the wire \
                 would be accepted and never fire"
            };
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "{}: `events.{key}` on {} {detail} and the generated wire `{handler}` would \
                     be refused at run time",
                    GenerationGapReason::UnresolvableEvent.token(),
                    node_label(path, &node.widget)
                ),
            });
            continue;
        }
        // The published signal delivers the event's payload to the handler unchanged, so the
        // runtime's rule table asks only whether that payload kind is one the wire model can
        // carry. Consulting it here keeps the generator's answer and the table's from drifting:
        // a kind added to `PropertyValueKind` without a same-kind rule is refused rather than
        // emitted as a wire whose destination has no declared type.
        let source = event_payload_kind(&node.widget, &key);
        let target = source.map_or(
            crate::widget::capability::WireTarget::PayloadFreeCommand,
            crate::widget::capability::WireTarget::Property,
        );
        if !wire_verdict_for(source, target).is_offered() {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "{}: `events.{key}` on {} carries a payload the wire model cannot target, so \
                     the generated wire `{handler}` is not emitted",
                    GenerationGapReason::IncompatibleWire.token(),
                    node_label(path, &node.widget)
                ),
            });
            continue;
        }
        // `events` is an *object* in the document (`{ event: handler }`), so each published name
        // becomes one prop rather than the whole map being stored under one key. The name is
        // kept verbatim: the library validates it against the control's capability and reports a
        // miss, which is the same treatment mode 1 gives it.
        let prop =
            format!("{WIRE_PROP_PREFIX}{EVENTS_KEY}.{key}", EVENTS_KEY = crate::json::EVENTS_KEY);
        let _ = write!(
            out,
            ".prop({}, CapabilityValue::String({}.to_string()))",
            quote(&prop),
            quote(&handler),
        );
        report.wires_emitted += 1;
    }
    for (key, handler) in node.declared_marker_handlers() {
        // A marker whose intent no widget callback can carry — `on_double_click` — is wired at run
        // time through the published event its capability counterpart names. The generated program
        // binds through the library, which refuses a control that does not publish that name, so the
        // report has to say the same thing before the program is built: a document whose control
        // cannot carry the intent must not read as a clean run (rule #100).
        //
        // The old loop emitted every marker prop unconditionally, so `on_double_click` on a button
        // produced a program that looked wired and warned at run time.
        if let Some(marker) = crate::json::marker_for_key(&key) {
            if marker.unroutable_reason().is_some() {
                let counterpart = marker.published_counterpart();
                let carried = counterpart.is_some_and(|name| {
                    event_is_published(&node.widget, name)
                        && event_resolves_dynamically(&node.widget, name) != Some(false)
                });
                if !carried {
                    let detail = counterpart.map_or_else(
                        || String::from("and it has no published event to carry it"),
                        |name| {
                            format!(
                                "and `{name}` is the published event that carries it, which this \
                                 control does not publish or cannot resolve"
                            )
                        },
                    );
                    report.unsupported.push(GenerationGap {
                        path: path.to_vec(),
                        widget: node.widget.clone(),
                        reason: format!(
                            "{}: `{key}` on {} cannot be carried by a widget callback {detail}; \
                             the generated wire `{handler}` would be refused at run time",
                            GenerationGapReason::UnresolvableEvent.token(),
                            node_label(path, &node.widget)
                        ),
                    });
                    continue;
                }
            }
            // The rule table also decides whether the marker's channel can receive the payload its
            // intent event declares. A value-bearing channel (the value callback, or the published
            // event that carries an unroutable intent) delivers the payload unchanged; every other
            // marker travels a payload-free base signal (`clicked` / `closed` / focus), so a
            // value-carrying event cannot reach it. A rejected pair is reported rather than
            // emitted as a wire that silently drops the value.
            let source = marker
                .published_counterpart()
                .and_then(|name| event_payload_kind(&node.widget, name));
            let carries_value =
                marker.uses_value_callback() || marker.unroutable_reason().is_some();
            let target = match (carries_value, source) {
                (true, Some(kind)) => crate::widget::capability::WireTarget::Property(kind),
                _ => crate::widget::capability::WireTarget::PayloadFreeCommand,
            };
            if !wire_verdict_for(source, target).is_offered() {
                report.unsupported.push(GenerationGap {
                    path: path.to_vec(),
                    widget: node.widget.clone(),
                    reason: format!(
                        "{}: `{key}` on {} carries a value into a channel that cannot receive it, \
                         so the generated wire `{handler}` is not emitted",
                        GenerationGapReason::IncompatibleWire.token(),
                        node_label(path, &node.widget)
                    ),
                });
                continue;
            }
        }
        let prop = format!("{WIRE_PROP_PREFIX}{key}");
        let _ = write!(
            out,
            ".prop({}, CapabilityValue::String({}.to_string()))",
            quote(&prop),
            quote(&handler),
        );
        report.wires_emitted += 1;
    }
    let next_depth = depth + 1;
    for (child_index, child) in node.children.iter().enumerate() {
        let Some(child_path) = project_child_path(project, node, child_index) else {
            // Reported, not skipped: a `.child(..)` link that silently vanished would produce a tree
            // with a hole and no record of it.
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "child entry {child} does not resolve to a node, so this subtree is incomplete"
                ),
            });
            continue;
        };
        // The child is emitted into its own buffer so the parent's chain stays one expression.
        // Its anchors are recorded relative to that buffer, so they are shifted to the parent's
        // coordinates when the buffer is appended (RW-42).
        let anchor_mark = anchors.len();
        out.push_str(".child(");
        let child_base = out.len();
        let mut child_code = String::new();
        emit_node(
            project,
            request,
            &child_path,
            next_depth,
            geometry,
            factory,
            &mut child_code,
            report,
            anchors,
        );
        out.push_str(&child_code);
        out.push(')');
        for anchor in anchors[anchor_mark..].iter_mut() {
            anchor.offset += child_base;
            anchor.key_offset += child_base;
        }
    }

    // The expression is complete now, so the span recorded before the children can be closed.
    anchors[anchor_index].length = out.len() - node_start;
}

// ─────────────────────────────────────────────────────────────────────────────
// mode 2 / stripped template: imperative construction + `add_child`
// ─────────────────────────────────────────────────────────────────────────────

/// Emits imperative construction with constant coordinates and no `crate::view` (d-2/d-3).
///
/// # What this template may not use
///
/// `crate::view`, `crate::json`, `WidgetFactory`, and the `create_*` family — the last because
/// `mini` gates most of those functions behind `cfg(not(alloc_frugal))`. Construction therefore goes
/// through each control's **inherent** constructor (`Button::new(..)`), which is not gated: it is
/// what `create_button` itself calls.
///
/// # Why the coordinates are literals
///
/// A stripped target has no caller that re-evaluates a tree per frame (BLUE19 §5.2.3 reason 2), so a
/// layout run at run time would compute coordinates nobody would recompute after a resize. Solving
/// it here makes the generated program's geometry a compile-time constant, which is both what the
/// target can afford and what it actually wants.
fn emit_stripped_mode(
    project: &JsonProject,
    request: &GenerationRequest,
    geometry: &GeometryPlan,
    factory: &WidgetFactory,
    report: &mut GenerationReport,
    anchors: &mut Vec<PendingAnchor>,
) -> String {
    let mut nodes: Vec<StrippedNode> = Vec::new();
    collect_stripped_nodes(project, request, &[], 1, geometry, factory, &mut nodes, report);

    if nodes.is_empty() {
        return String::from("    // nothing could be emitted; see the generation report\n");
    }

    let mut body = String::new();

    // The root is built first: it owns the tree, and every other control is added to it or to a
    // descendant.
    let root = &nodes[0];
    debug_assert!(root.path.is_empty(), "the root must be collected first");
    // The root **always** needs `mut`: `try_add_child` goes through `base_mut()`.
    let root_prefix = "    let mut root = ";
    push_fmt(&mut body, format_args!("{root_prefix}{};\n", root.expr));
    // RW-42: the stripped template carries identity in the binding name rather than a
    // `.key(..)` literal, so its anchor is the constructor expression and `key_offset` is the
    // same byte. `key_length` is zero on purpose -- there is no key text in the file to slice.
    anchors.push(stripped_anchor(root, body.len() - root.expr.len() - 1));

    // # Why no outer binding carries `mut`
    //
    // A child's setters run **inside** its own block expression, which ends by evaluating to the
    // local — so the binding the parent sees is the block's value, read once by `add_child`. Nothing
    // mutates it afterwards. The first version emitted `mut` here unconditionally, and the
    // committed-artifact probe reported `warning: variable does not need to be mutable` on every
    // child. (It reported the opposite for the root at the same time: `cannot borrow root as mutable`,
    // because `base_mut()` *does* need it. Both halves are pinned by
    // `tests/generated_artifacts_are_lint_clean_test.rs`.)
    for node in nodes.iter().skip(1) {
        let prefix = format!("    let {} = ", binding_name(&node.path));
        let offset = body.len() + prefix.len();
        push_fmt(&mut body, format_args!("{prefix}{};\n", node.expr));
        anchors.push(stripped_anchor(node, offset));
    }
    body.push('\n');

    // # Why the child id comes from the control itself
    //
    // `BaseWidget::add_child` takes an `ObjectId`, and on a stripped target there is **no registry
    // to allocate one from**: `widget::runtime` is `cfg(not(alloc_frugal))`, and `mini` links no OS
    // runtime at all. The id a control already owns — `Widget::base().id()` — is therefore the one
    // to hand to its parent. That is the path the embedded host example uses, and it is the only
    // one available here; the first version of this template reached for `runtime::register` and
    // failed to compile on `mini`, which is what the compile test caught.
    //
    // Parent-before-child order: a control can only be added to a parent that already exists.
    for node in nodes.iter().skip(1) {
        let path = &node.path;
        let parent = if path.len() == 1 {
            String::from("root")
        } else {
            binding_name(&path[..path.len() - 1])
        };
        let child = binding_name(path);
        let _ = write!(body,
            "    // A refused add must be *observable*: `try_add_child` records it in\n\
             \x20   // `child_overflow_count`, and the assertion below turns a silent drop into a loud\n\
             \x20   // failure. On `alloc_frugal` storage the extra child would otherwise vanish.\n\
             \x20   let before = {parent}.base().child_overflow_count();\n\
             \x20   {parent}.base_mut().try_add_child({child}.base().id());\n\
             \x20   debug_assert_eq!(\n\
             \x20       {parent}.base().child_overflow_count(),\n\
             \x20       before,\n\
             \x20       \"child capacity exceeded while adding a child; split this container\"\n\
             \x20   );\n"
        );
    }

    body.push_str("\n    let _ = &root;\n");
    body
}

/// One control the stripped template will construct.
struct StrippedNode {
    path: Vec<usize>,
    expr: String,
    key: String,
    id: Option<String>,
    widget: String,
    kind: String,
}

/// The pending anchor for a stripped-template node whose expression starts at `offset`.
fn stripped_anchor(node: &StrippedNode, offset: usize) -> PendingAnchor {
    PendingAnchor {
        path: node.path.clone(),
        key: node.key.clone(),
        id: node.id.clone(),
        widget: node.widget.clone(),
        kind: node.kind.clone(),
        offset,
        length: node.expr.len(),
        // No `.key(..)` literal in this template; see `emit_stripped_mode`.
        key_offset: offset,
        key_length: 0,
    }
}

/// Walks the project and collects construction expressions in parent-before-child order.
#[allow(clippy::too_many_arguments)]
fn collect_stripped_nodes(
    project: &JsonProject,
    request: &GenerationRequest,
    path: &[usize],
    depth: usize,
    geometry: &GeometryPlan,
    factory: &WidgetFactory,
    out: &mut Vec<StrippedNode>,
    report: &mut GenerationReport,
) {
    let Some(node) = project.node(path) else {
        return;
    };

    let availability = availability_with(factory, &node.widget, request.target);
    if !availability.permits_generation() {
        report.unsupported.push(GenerationGap {
            path: path.to_vec(),
            widget: node.widget.clone(),
            reason: availability_reason(availability),
        });
        // The subtree goes with it: a child of an omitted control has no parent to be added to.
        for descendant in project.descendants(path) {
            report.unsupported.push(GenerationGap {
                path: descendant,
                widget: String::from("(under an unsupported parent)"),
                reason: String::from(
                    "this node's parent could not be generated, so it has no control to be added to",
                ),
            });
        }
        return;
    }

    report.nodes_emitted += 1;

    let rect = geometry.rect_for(path, depth);
    let type_name = constructor_path(&node.widget);
    // # Why the text argument is `String::from(..)`
    //
    // The text-bearing constructors take `String`, not `&str` (`Button::new(text: String, ..)`), and
    // the stripped target has `alloc` but not the standard prelude, so a bare `"Go"` does not coerce.
    // `String::from` is the one spelling that works in every profile.
    //
    // Both predicates are keyed on the **canonical** name, for the same reason `constructor_path`
    // resolves through the registry: a document that spelled the control `"btn"` would otherwise get
    // `Button::new(geometry)` — which does not compile — from a spelling that is perfectly valid.
    let canonical = WidgetFactory::shared().canonical_name(&node.widget);
    let mut expr = if let Some(text) = node.text().filter(|_| constructor_takes_text(&canonical)) {
        format!(
            "{type_name}::new(String::from({}), Rect::new({}, {}, {}, {}))",
            quote(&text),
            rect.0,
            rect.1,
            rect.2,
            rect.3
        )
    } else {
        format!("{type_name}::new(Rect::new({}, {}, {}, {}))", rect.0, rect.1, rect.2, rect.3)
    };

    // Scalar properties are applied as setters, not through the capability layer: the property
    // router lives behind `full_widgets`, which this target does not have.
    let binding = binding_name(path);
    let mut setters = String::new();
    for (name, value) in node.scalar_properties() {
        if is_style_only_property(&name) {
            report.resolved_at_generation.push(format!(
                "`{name}` on {} is resolved into the style",
                node_label(path, &node.widget)
            ));
            continue;
        }
        if is_wire_key(&name) {
            continue;
        }
        if let Some(call) = setter_call(&binding, &name, &value) {
            push_fmt(&mut setters, format_args!("\n        // {name}\n        {call}"));
            report.properties_emitted += 1;
        } else if is_known_setter_name(&name) && value.is_number() {
            // A recognised numeric setter whose value does not fit the generated setter's
            // `i32` parameter is reported rather than written out: emitting it produced a
            // literal the compiler rejects (N-J-07), so silence would be worse than the
            // explicit "unsupported" entry below.
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "`{name}` is {value} which does not fit the generated setter's `i32` parameter"
                ),
            });
        }
    }

    // The wires are **recorded as refused**, not silently dropped.
    //
    // # Why a stripped target cannot wire an event
    //
    // The library's binding needs an `ObjectId` that a registry knows
    // ([`crate::json::bind_published_event`]), and `widget::runtime` is `cfg(not(alloc_frugal))`:
    // a `mini`/`embedded` program has no registry and no per-widget event dispatch, which is why
    // `add_child` takes `base().id()` rather than a registered id (see the template's own note).
    // There is therefore no `id` to hand the binder, and inventing one would produce a wire that
    // reports success and never fires.
    //
    // So the honest output is a refusal a reader can act on: the shape and the reason, in the
    // report and in the generated file's comment header. Emitting nothing *and saying nothing* is
    // what the default target used to do, and it cost a silently dead handler.
    for (key, handler) in node.declared_handlers() {
        report.unsupported.push(GenerationGap {
            path: path.to_vec(),
            widget: node.widget.clone(),
            reason: format!(
                "`{EVENTS_KEY}.{key}` -> `{handler}`: a stripped target has no widget registry, so \
                 there is no control id to bind a handler to; the wire is refused rather than \
                 generated as a subscription that could never fire",
                EVENTS_KEY = crate::json::EVENTS_KEY
            ),
        });
    }
    for (key, handler) in node.declared_marker_handlers() {
        report.unsupported.push(GenerationGap {
            path: path.to_vec(),
            widget: node.widget.clone(),
            reason: format!(
                "`{key}` -> `{handler}`: a stripped target has no widget registry, so there is \
                 no control id to bind a handler to; the wire is refused rather than generated as \
                 a subscription that could never fire"
            ),
        });
    }

    if !setters.is_empty() {
        // The control is constructed into a named local so a setter can refer to it, then the
        // block evaluates to that local. A block expression keeps the collection a single
        // expression, so the parent's `add_child` still reads as one call.
        //
        // `mut` appears **only** when a setter follows. Emitting it unconditionally produced
        // `warning: variable does not need to be mutable` on every control without one — which the
        // committed-artifact probe surfaced, and which would have made `-D warnings` builds of a
        // generated file fail for a reason that has nothing to do with the project document.
        expr =
            format!("{{\n        let mut {binding} = {expr};{setters}\n        {binding}\n    }}");
    }

    out.push(StrippedNode {
        path: path.to_vec(),
        expr,
        key: node.key.clone(),
        id: node.id.clone(),
        widget: node.widget.clone(),
        kind: factory.canonical_name(&node.widget),
    });

    let next_depth = depth + 1;
    for (child_index, child) in node.children.iter().enumerate() {
        let Some(child_path) = project_child_path(project, node, child_index) else {
            report.unsupported.push(GenerationGap {
                path: path.to_vec(),
                widget: node.widget.clone(),
                reason: format!(
                    "child entry {child} does not resolve to a node, so this subtree is incomplete"
                ),
            });
            continue;
        };
        collect_stripped_nodes(
            project,
            request,
            &child_path,
            next_depth,
            geometry,
            factory,
            out,
            report,
        );
    }
}

/// A stable placeholder `ObjectId` for the generation-time layout solve.
///
/// The solver only needs *identity* to report one rect per slot, and the caller pairs placements with
/// children by position. Using a real id would require creating a control, which is what generating
/// at all is meant to avoid.
fn placeholder_id(node: &ProjectNode) -> crate::core::ObjectId {
    // Derived from the path so two runs over one document produce the same solve.
    let mut id: crate::core::ObjectId = 1;
    for index in &node.path {
        id = id.wrapping_mul(31).wrapping_add(*index as crate::core::ObjectId + 1);
    }
    id
}

/// The size constraints a node declares, as the solve's [`Hints`](crate::layout::Hints) (RW-109).
///
/// An absent bound is the unconstrained end of the range (`0` for min/pref, `u32::MAX` for max),
/// which is exactly what `Hints::default()` means — so a node with no `min_*`/`pref_*`/`max_*`
/// attributes contributes the same hint the previous `update`-based solve used.
fn child_hints(node: &ProjectNode) -> crate::layout::Hints {
    let axis = |min: &str, pref: &str, max: &str| {
        let read = |key: &str| {
            node.property(key)
                .and_then(|value| value.as_u64())
                .map(|raw| u32::try_from(raw).unwrap_or(u32::MAX))
        };
        crate::layout::AxisHints::new(
            read(min).unwrap_or(0),
            read(pref).unwrap_or(0),
            read(max).unwrap_or(u32::MAX),
        )
    };
    crate::layout::Hints {
        width: axis("min_width", "pref_width", "max_width"),
        height: axis("min_height", "pref_height", "max_height"),
    }
}

/// The per-child margins a node declares (RW-109); zero when absent.
///
/// Read through the same helper the runtime loader uses, so a document's `margin` cannot mean one
/// thing in the generated source and another when the same document is interpreted.
fn child_margin(node: &ProjectNode) -> crate::style::EdgeOffsets {
    node.property("margin").and_then(crate::json::insets_from_value).unwrap_or_default()
}

/// One child's entry on the layout's hint channel (RW-109).
fn child_info(node: &ProjectNode, id: crate::core::ObjectId) -> crate::layout::ChildInfo {
    crate::layout::ChildInfo::new(id, child_hints(node))
        .with_params(crate::layout::LayoutParams::new().with_margins(child_margin(node)))
}

/// The layout attributes a node declares, for the generation-time solve.
///
/// # What is carried and why
///
/// `Layout::add_widget` takes `(id, stretch)` — the generic contract. The JSON layer's
/// `ChildLayoutAttrs` additionally carries grid cells and border regions, which have no
/// place in that signature. [`child_region`]/[`child_extent`] and [`child_cell`] read those
/// attributes here so the generation solve can call the same concrete entry points the
/// runtime loader calls; the alternative was a generated program whose grid ignored every
/// declared cell and auto-filled instead.
fn child_stretch(node: &ProjectNode) -> u32 {
    // `as u32` on a `u64` wrapped an over-large stretch to a small one (`2^32` became `0`),
    // which silently collapsed a flexible child to zero weight. Clamping keeps the weight the
    // document stated; the layout solve can only use so much. A negative value (`as_u64`
    // rejects it) falls back to the default weight of `1`.
    node.property("stretch")
        .and_then(|v| v.as_u64())
        .map(|raw| u32::try_from(raw).unwrap_or(u32::MAX))
        .unwrap_or(1)
}

/// The border region a node declares, defaulting to the elastic center.
///
/// The runtime reads the same token through `ChildLayoutAttrs`, so the generated coordinates and
/// the interpreted ones stay the same fact rather than two spellings of it.
fn child_region(node: &ProjectNode) -> crate::layout::BorderRegion {
    node.property("region")
        .and_then(|v| v.as_str())
        .and_then(crate::layout::BorderRegion::from_token)
        .unwrap_or(crate::layout::BorderRegion::Center)
}

/// The fixed extent a node declares for an edge track (0 when absent).
fn child_extent(node: &ProjectNode) -> u32 {
    node.property("extent")
        .and_then(|v| v.as_u64())
        .map(|raw| u32::try_from(raw).unwrap_or(u32::MAX))
        .unwrap_or(0)
}

/// The cell a node declares, or `None` when it declares no cell key.
///
/// `None` is deliberately distinct from "cell (0, 0), span 1×1": the first means
/// "auto-place me", the second means "the document named this exact cell". Folding them
/// together would turn every unannotated child into an explicit placement at the origin.
fn child_cell(node: &ProjectNode) -> Option<crate::json::ChildPlacement> {
    let col = node.property("col").and_then(|v| v.as_u64());
    let row = node.property("row").and_then(|v| v.as_u64());
    let col_span = node.property("col_span").and_then(|v| v.as_u64());
    let row_span = node.property("row_span").and_then(|v| v.as_u64());
    if col.is_none() && row.is_none() && col_span.is_none() && row_span.is_none() {
        return None;
    }
    let clamp = |value: Option<u64>| value.map(|raw| u32::try_from(raw).unwrap_or(u32::MAX));
    Some(crate::json::ChildPlacement {
        col: clamp(col).unwrap_or(0),
        row: clamp(row).unwrap_or(0),
        col_span: clamp(col_span).unwrap_or(1),
        row_span: clamp(row_span).unwrap_or(1),
    })
}

/// The Rust **type** name a document's widget name maps to, or `"UnsupportedControl"`.
///
/// # Why the answer is resolved through the registry
///
/// The document's spelling may be an alias (`"btn"`, `"main_window"`), and the type name is a
/// property of the **control** rather than of the spelling. Resolving through
/// [`WidgetFactory::canonical_name`](crate::widget::capability::WidgetFactory::canonical_name)
/// first is what makes `"btn"` answer `"Button"` instead of `"UnsupportedControl"` — the defect
/// that made a generated program emit no constructor arm while reporting a clean document.
///
/// Exposed so a consumer that needs to compare a document against generated code can do it without
/// re-deriving the mapping — `tests/mode_consistency_test.rs` reads the stripped template's `Type`
/// names out of the source and compares them against mode 1's document names, and a second copy of
/// this table in the test would be free to disagree with the generator it is checking.
pub fn constructor_type_name(widget: &str) -> &'static str {
    constructor_type_for(WidgetFactory::shared(), widget)
        .and_then(|path| path.rsplit("::").next())
        .unwrap_or("UnsupportedControl")
}

/// Whether a control's constructor takes `(text, geometry)` or just `(geometry)`.
///
/// # Why this is a per-control fact and not a guess
///
/// `Button::new(text: String, geometry: Rect)` and `Label::new(text: String, geometry: Rect)` take
/// text first; `Slider::new(geometry: Rect)` takes none. Emitting text for every control failed to
/// compile (`Slider::new(text, geometry)` — "unexpected argument"), and emitting none for a text
/// control would produce a control with no caption. Neither is inferable from the name, so this
/// states it.
///
/// A control absent from the list emits the geometry-only form: a **compile error** is the honest
/// outcome for a control whose constructor signature nobody stated, and it points here rather than
/// at the user's document.
///
/// # Why the argument is a canonical name
///
/// Same reason as [`canonical_constructor_path`]: the answer is a property of the *control*, and a
/// caller that passed a document spelling would get `false` for `"btn"` and emit
/// `Button::new(geometry)` — which does not compile. Callers resolve through the registry first.
fn constructor_takes_text(canonical: &str) -> bool {
    matches!(
        canonical,
        "window"
            | "button"
            | "label"
            | "check_box"
            | "radio_button"
            | "group_box"
            | "line_edit"
            | "text_edit"
    )
}

/// The fully-qualified Rust **type** a control's constructor path names.
///
/// # Why this table exists at all
///
/// The generator emits `Type::new(..)` rather than calling a `create_*` wrapper, because the
/// wrappers are profile-gated while the inherent constructors are not — that is what lets the same
/// template compile for `desktop` and for `mini`.
///
/// The problem this table has to solve is that **the type is not derivable from the name**:
/// `line_edit` is `widget::LineEdit` (not `Lineedit`), `tab_widget` is `widget::TabWidget`, and
/// `progress_bar` is `widget::ProgressBar`. A textual camel-case transform would emit
/// `Lineedit::new(..)` and fail to compile.
///
/// # Why the *keys* are keyed on the canonical name, and why that is now enforced
///
/// Every key here is a **canonical** registry name (the same strings
/// [`WidgetFactory::constructible_names`](crate::widget::capability::WidgetFactory::constructible_names)
/// returns). Aliases are resolved *before* this lookup by [`constructor_type_for`], so there is
/// exactly one entry per control instead of one per spelling.
///
/// That split is the fix for a real defect: this function used to be consulted with the
/// **document's raw spelling**, so `"btn"` matched no arm, was rendered as `UnsupportedControl`,
/// and was then silently skipped by the emitter — producing a generated program with no
/// constructor arms at all while the report claimed the document was clean. Keying on the canonical
/// name makes the answer a function of *which control*, not *how it was spelled*.
fn canonical_constructor_path(canonical: &str) -> &'static str {
    match canonical {
        "window" => "rust_widgets::widget::Window",
        "button" => "rust_widgets::widget::Button",
        "label" => "rust_widgets::widget::Label",
        "check_box" => "rust_widgets::widget::CheckBox",
        "radio_button" => "rust_widgets::widget::RadioButton",
        "slider" => "rust_widgets::widget::Slider",
        "progress_bar" => "rust_widgets::widget::ProgressBar",
        "line_edit" => "rust_widgets::widget::LineEdit",
        "text_edit" => "rust_widgets::widget::TextEdit",
        "combo_box" => "rust_widgets::widget::ComboBox",
        "spin_box" => "rust_widgets::widget::SpinBox",
        "list_box" => "rust_widgets::widget::ListBox",
        "group_box" => "rust_widgets::widget::GroupBox",
        "frame" => "rust_widgets::widget::Frame",
        "arc" => "rust_widgets::widget::Arc",
        "meter" => "rust_widgets::widget::Meter",
        "stacked_widget" => "rust_widgets::widget::StackedWidget",
        "splitter" => "rust_widgets::widget::Splitter",
        "scroll_area" => "rust_widgets::widget::ScrollArea",
        "tab_widget" => "rust_widgets::widget::TabWidget",
        // A canonical name nothing here can construct. Returning a type that does not exist makes a
        // compile error point at this generator rather than surfacing as a mysteriously missing
        // control. [`constructor_type_for`] is what decides whether this is reachable at all, and
        // the emitter reports rather than silently skipping when it is.
        _ => "rust_widgets::designer::UnsupportedControl",
    }
}

/// The Rust type name each control's **inherent** (ungated) constructor belongs to, or
/// `None` when this generator has no arm for the control.
///
/// # Why the answer is keyed on the canonical name
///
/// See [`canonical_constructor_path`]: the document's spelling is resolved through the registry
/// first, so `"btn"`, `"pushbutton"` and `"button"` all reach the `"button"` arm. Resolving before
/// matching is what makes "the registry can build this" and "the generator can emit this" the same
/// question.
fn constructor_type_for(factory: &WidgetFactory, widget: &str) -> Option<&'static str> {
    let canonical = factory.canonical_name(widget);
    let path = canonical_constructor_path(&canonical);
    (!path.ends_with("UnsupportedControl")).then_some(path)
}

/// `constructor_type_for` against a freshly built registry, for the public spelling.
pub fn constructor_path(widget: &str) -> &'static str {
    constructor_type_for(WidgetFactory::shared(), widget)
        .unwrap_or("rust_widgets::designer::UnsupportedControl")
}

/// A setter call for a scalar property, or `None` when the target has no setter for it.
///
/// # Why an unrecognised name is skipped rather than guessed
///
/// Emitting a setter that does not exist is a compile error attributed to the **generated file**
/// rather than to the property, which sends the reader to the wrong place. Skipping it keeps the
/// file compiling and leaves the omission visible in [`GenerationReport`].
///
/// # Why this is deliberately small
///
/// Only per-control *state* setters are emitted. Routing (layout placement) is solved at generation
/// time (d-3) and appearance is a constructor/setter concern the control already owns (d-2), so the
/// names below are the ones whose effect is a stored value a stripped target can hold.
///
/// `binding` is the local variable the control was constructed into, so the call can name it.
fn setter_call(binding: &str, name: &str, value: &Value) -> Option<String> {
    if let Some(flag) = value.as_bool() {
        return match name {
            "visible" => Some(format!("{binding}.set_visible({flag});")),
            "enabled" => Some(format!("{binding}.set_enabled({flag});")),
            "checked" => Some(format!("{binding}.set_checked({flag});")),
            _ => None,
        };
    }
    if let Some(number) = value.as_i64() {
        // The generated setters take `i32`. A document value outside that range
        // (`2147483648`) used to be written into the source verbatim, producing a literal that
        // does not fit the parameter — the generated file then failed to compile, which a
        // designer sees as "my project broke generation" rather than "this value is too large".
        // Refusing it (`None`) makes the caller record it as unsupported, which is the honest
        // report. A value that *does* fit is emitted unchanged.
        let fits = i32::try_from(number).ok()?;
        return match name {
            "value" => Some(format!("{binding}.set_value({fits});")),
            "minimum" | "min" => Some(format!("{binding}.set_minimum({fits});")),
            "maximum" | "max" => Some(format!("{binding}.set_maximum({fits});")),
            _ => None,
        };
    }
    if let Some(text) = value.as_str() {
        return match name {
            // `text` reaches the constructor already (`ProjectNode::text`), so re-setting it here
            // would be a second, redundant call that could disagree with the first.
            "text" | "title" => None,
            _ => {
                let _ = text;
                None
            }
        };
    }
    None
}

/// Whether `name` is one of the numeric setters [`setter_call`] recognises.
///
/// Used by the caller to distinguish "this property is not a generation-time setter at all"
/// (ignored silently, as before) from "this is a setter, but its value did not fit" (reported).
fn is_known_setter_name(name: &str) -> bool {
    matches!(name, "value" | "minimum" | "min" | "maximum" | "max")
}

/// Receives the geometry solved at generation time (d-3).
struct GeometryPlan {
    /// Keyed view of every node path's solved rect (BD-01). `rect_for` was a linear search over
    /// every path and the generation loop calls it per node, so generation was O(n²) in tree size.
    index: HashMap<Vec<usize>, (i32, i32, u32, u32)>,
    /// The root client rect, used for the root and as the fallback for an unplaced node.
    root: (i32, i32, u32, u32),
}

impl GeometryPlan {
    /// Builds the plan and its path index in one pass.
    fn new(rects: Vec<(Vec<usize>, (i32, i32, u32, u32))>, root: (i32, i32, u32, u32)) -> Self {
        let index = rects.iter().map(|(path, rect)| (path.clone(), *rect)).collect();
        Self { index, root }
    }

    fn rect_for(&self, path: &[usize], depth: usize) -> (i32, i32, u32, u32) {
        if let Some(rect) = self.index.get(path) {
            return *rect;
        }
        if depth == 1 {
            return self.root;
        }
        // A node the layout engine did not place still needs a size: a zero-area child is invisible,
        // and "invisible" is indistinguishable from "generation dropped it".
        (0, 0, self.root.2.max(1), self.root.3.max(1))
    }
}

/// Solves coordinates with the runtime layout engine, before any control exists (d-3).
///
/// # Why `Layout::update` and not a re-derived placement
///
/// `Layout::update` takes `&mut dyn FnMut(ObjectId, Rect)` and reads nothing else — no mounted
/// control, no platform call (BLUE19 §5.3.2 measured zero platform references under `src/layout/`).
/// That signature is what makes solving a layout at generation time possible at all; re-deriving
/// placement here would be a second layout engine that drifts from the one the runtime uses.
fn plan_geometry(
    request: &GenerationRequest,
    project: &JsonProject,
    report: &mut GenerationReport,
) -> GeometryPlan {
    let root = (0i32, 0i32, request.width, request.height);
    let mut rects: Vec<(Vec<usize>, (i32, i32, u32, u32))> = vec![(Vec::new(), root)];

    // The container's own children are what layout solves. `JsonProject::walk` is in
    // parent-before-child order, which is the order the solver reports placements in.
    let Some((kind, container_children)) = project.layout_declaration() else {
        // No `layout` key: nothing places the children. Rather than invent a placement, a child
        // keeps the container's rect, and the caller sees that from the identical rects.
        for node in project.walk() {
            if !node.path.is_empty() {
                rects.push((node.path.clone(), root));
            }
        }
        return GeometryPlan::new(rects, root);
    };

    let mut engine = crate::json::create_layout_from_kind(&kind);
    let mut solved: Vec<(crate::core::ObjectId, crate::core::Rect)> = Vec::new();
    let border_layout = matches!(kind, crate::json::DeclarativeLayoutKind::Border { .. });

    // # The layout engine needs the children before it can place them
    //
    // `Layout::update` reports a rect **per widget it holds**, so an engine with nothing added
    // reports nothing. The first version called `update` on a fresh engine and got zero placements,
    // which is why this loop exists: each child is added at the container's full rect and then the
    // whole arrangement is solved once. Adding them with a zero rect would place every child at
    // zero size — the failure mode `apply_panel_layout` documents for a panel created as 0x0.
    let container_rect = crate::core::Rect::new(root.0, root.1, root.2, root.3);
    // RW-109: the per-node constraints and margins travel on the hint channel, so the solve that
    // produced these rectangles is the same one a mounted layout runs — not a second, constraint-
    // less pass. A node that declares nothing contributes `Hints::default()` (unconstrained) and
    // zero margins, which is byte-identical to the previous `update` call.
    let mut infos: Vec<crate::layout::ChildInfo> = Vec::with_capacity(container_children.len());
    for child in &container_children {
        if let Some(node) = project.node(child) {
            // The id is a placeholder: the solver only needs identity to report a rect per slot, and
            // the caller pairs placements with children by position.
            let placeholder = placeholder_id(node);
            if border_layout {
                if let Some(border) =
                    engine.as_any_mut().downcast_mut::<crate::layout::BorderLayout>()
                {
                    border.add_with_stretch(
                        child_region(node),
                        placeholder,
                        child_extent(node),
                        child_stretch(node),
                    );
                    infos.push(child_info(node, placeholder));
                    continue;
                }
            }
            engine.add_widget(placeholder, child_stretch(node));
            // A declared cell is a **move** from the auto-placement above. Both grid
            // implementations clear the widget's previous cells, so the generated solve
            // matches the loader's `add_widget_to_layout` + `place_widget_in_layout` pair.
            if let Some(cell) = child_cell(node) {
                if let Some(grid) = engine.as_any_mut().downcast_mut::<crate::layout::GridLayout>()
                {
                    grid.set_widget_spanning(
                        cell.row,
                        cell.col,
                        cell.col_span,
                        cell.row_span,
                        placeholder,
                    );
                } else if let Some(grid) =
                    engine.as_any_mut().downcast_mut::<crate::layout::UniformGridLayout>()
                {
                    let _ = grid.set_widget_spanning(
                        cell.row,
                        cell.col,
                        cell.col_span,
                        cell.row_span,
                        placeholder,
                    );
                }
            }
            infos.push(child_info(node, placeholder));
        }
    }
    engine.arrange(container_rect, &infos, &mut |id, rect| solved.push((id, rect)));

    // RW-111: the solve runs for both targets, but only the stripped product writes the rects as
    // constants. Saying "solved into constant coordinates" for the default product made the file
    // header claim something the file does not contain.
    if matches!(request.target, TargetProfile::Default) {
        report.layout_geometry_gaps.push(GenerationGap {
            path: Vec::new(),
            widget: project.root_widget.clone(),
            reason: format!(
                "this product does not carry the solved coordinates: `view::Node` has no geometry \
                 field, so the runtime layout places the controls (the solve against {}x{} is used \
                 for diagnostics; the stripped target writes the rects as constants)",
                request.width, request.height
            ),
        });
        report.resolved_at_generation.push(format!(
            "the document's layout was solved for diagnosis against {}x{}; the coordinates are not \
             written into this target's file",
            request.width, request.height
        ));
    } else {
        report.resolved_at_generation.push(format!(
            "the document's layout was solved into constant coordinates against {}x{}",
            request.width, request.height
        ));
    }

    for node in &container_children {
        // Paired by id rather than by report order: a border layout reports its regions in its
        // own order, so a positional pair would silently attach one child's rect to another.
        let solved_rect = project
            .node(node)
            .map(placeholder_id)
            .and_then(|id| solved.iter().find(|(solved_id, _)| *solved_id == id))
            .map(|(_, rect)| *rect);
        match solved_rect {
            Some(rect) => rects.push((node.clone(), (rect.x, rect.y, rect.width, rect.height))),
            None => report.unsupported.push(GenerationGap {
                path: node.clone(),
                widget: String::from("?"),
                reason: format!(
                    "the layout engine reported no rect for this node ({} placements for {} \
                     children), so its coordinates are not known",
                    solved.len(),
                    container_children.len()
                ),
            }),
        }
    }

    GeometryPlan::new(rects, root)
}

// ─────────────────────────────────────────────────────────────────────────────
// shared helpers
// ─────────────────────────────────────────────────────────────────────────────

/// The binding name a stripped-mode node is assigned to.
fn binding_name(path: &[usize]) -> String {
    if path.is_empty() {
        return String::from("root");
    }
    let mut name = String::from("n");
    for index in path {
        name.push('_');
        let _ = write!(name, "{index}");
    }
    name
}

/// A human-readable name for a node's position, for the generation report.
///
/// # Why this exists rather than `{:?}` on the raw path
///
/// The report lines that name a node used the `path` slice directly, and the root's
/// path is **empty**, so every message about the root printed the bare `[]`:
///
/// ```text
/// - `height` on [] is applied through the loader-owned route, not a property write
/// ```
///
/// That is the one node a reader most needs identified — it is the window, and the
/// surrounding lines discuss its geometry — and the placeholder names neither the node
/// nor its widget. Naming it `<root>` and appending the widget makes every line in the
/// report readable without the reader reconstructing an index path.
fn node_label(path: &[usize], widget: &str) -> String {
    if path.is_empty() {
        return format!("<root> (a `{widget}`)");
    }
    format!("{} (a `{widget}`)", binding_name(path))
}

/// A Rust string literal for `value`.
///
/// # Why every C0 control character is escaped, not just the common five
///
/// A raw control byte (e.g. `\u{7}` in a document string) written verbatim into generated source
/// is an invalid Rust literal, so the generated file would not compile. The four escapes a person
/// thinks of (`\n`, `\r`, `\t`, `\\`) do not cover the rest of the C0 range, so the fallback
/// emits `\u{..}` for anything below `0x20` (and DEL). `designer_manifest.rs` already writes the
/// full range; this now matches it.
fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Any other control character (C0 range plus DEL) cannot appear literally in a Rust
            // string; escape it as `\u{..}`.
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// A `CapabilityValue` expression for a JSON value.
///
/// # Why the mapping is written out rather than derived from `serde`
///
/// The value has to become **source text**, not a runtime value. A `Serialize`/`Deserialize` pair
/// would round-trip through a document and then need a second step to become Rust syntax — more
/// machinery for the same answer, and one more place for `Color`/`Rect` to disagree with the
/// spelling the property API actually uses (the defect the T-2 round caught by round-tripping).
fn capability_value_expr(value: &Value) -> String {
    if let Some(v) = value.as_bool() {
        return format!("CapabilityValue::Bool({v})");
    }
    if let Some(v) = value.as_i64() {
        return format!("CapabilityValue::Int({v})");
    }
    if let Some(v) = value.as_u64() {
        return format!("CapabilityValue::UInt({v})");
    }
    if let Some(v) = value.as_f64() {
        return format!("CapabilityValue::Float({v})");
    }
    if let Some(s) = value.as_str() {
        return format!("CapabilityValue::String(String::from({}))", quote(s));
    }
    // A null returns `Null`, which is its own honest carrier. Arrays and objects no longer reach
    // this function: the record, list and icon-spec loops emit their declared carriers before the
    // scalar spelling is asked for, so stringifying one here would be a silent second answer.
    String::from("CapabilityValue::Null")
}

/// Whether `kind` is one of the positional list kinds carried as a `Tuple`.
fn is_list_kind(kind: crate::widget::capability::PropertyValueKind) -> bool {
    use crate::widget::capability::PropertyValueKind;
    matches!(
        kind,
        PropertyValueKind::StringList
            | PropertyValueKind::NumberList
            | PropertyValueKind::ColorList
    )
}

/// The Rust expression for a `Tuple` of scalar values, or `None` when the value is not one.
///
/// The list loop obtains the `CapabilityValue` through the loader's own JSON conversion (the same
/// one mode 1 uses), so the two modes cannot disagree about what a declared list contains. This
/// function only turns that value into source text; it deliberately refuses a non-scalar element
/// rather than stringifying it.
fn capability_value_tuple_expr(
    value: &crate::widget::capability::CapabilityValue,
) -> Option<String> {
    use crate::widget::capability::CapabilityValue;
    let CapabilityValue::Tuple(items) = value else {
        return None;
    };
    let mut out = String::from("CapabilityValue::Tuple(vec![");
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&capability_scalar_expr(item)?);
    }
    out.push_str("])");
    Some(out)
}

/// The Rust expression for one scalar [`CapabilityValue`], or `None` for a compound value.
fn capability_scalar_expr(value: &crate::widget::capability::CapabilityValue) -> Option<String> {
    use crate::widget::capability::CapabilityValue;
    match value {
        CapabilityValue::Null => Some(String::from("CapabilityValue::Null")),
        CapabilityValue::Bool(inner) => Some(format!("CapabilityValue::Bool({inner})")),
        CapabilityValue::Int(inner) => Some(format!("CapabilityValue::Int({inner})")),
        CapabilityValue::UInt(inner) => Some(format!("CapabilityValue::UInt({inner})")),
        CapabilityValue::Float(inner) => Some(format!("CapabilityValue::Float({inner:?})")),
        CapabilityValue::String(inner) => {
            Some(format!("CapabilityValue::String(String::from({}))", quote(inner)))
        }
        CapabilityValue::Color(color) => Some(format!(
            "CapabilityValue::Color(rust_widgets::core::Color::rgba({}, {}, {}, {}))",
            color.r, color.g, color.b, color.a
        )),
        CapabilityValue::Rect(_)
        | CapabilityValue::IconSpec(_)
        | CapabilityValue::Records(_)
        | CapabilityValue::Tuple(_) => None,
    }
}

/// The Rust expression for a JSON array of objects as a record list, or `None` for any other shape.
///
/// # Why every path is written out in full
///
/// The generated program is a **separate crate** that depends on this one, so `crate::…` in its source
/// means *that* crate, not this one — the first version of this function emitted `crate::widget::…`
/// and the compile gate produced `could not find widget in the crate root` four times. Spelling the
/// path from `rust_widgets::` makes the expression depend on nothing the generated template happens to
/// import.
///
/// # Why the emitted list carries no schema
///
/// The property the value is written to supplies the schema — that is where its record shape, its
/// identity field and its uniqueness rule are declared and checked — so the generated program does not
/// need to name one, and *cannot* name an arbitrary control's schema generically. Emitting
/// [`EMPTY_RECORD_SCHEMA`](crate::widget::capability::EMPTY_RECORD_SCHEMA) is what makes one emitter
/// serve every control that declares a record list, and it is the same value the JSON loader and the C
/// ABI produce for the same input.
///
/// Field values are restricted to scalars: a nested array or object is refused rather than stringified,
/// because a record field is one value of a declared kind and a nested structure is not one of them —
/// and `record_properties` only selects arrays whose elements are objects, so the top-level shape is
/// already known to be right.
fn record_list_expr(
    value: &Value,
    schema: &crate::widget::capability::RecordSchema,
    // The icon tokens this list's rows reference, appended as they are emitted. Collected here
    // rather than by a second pass over the document so the report cannot name a token the emitter
    // did not write (see `GenerationReport::icon_tokens`).
    referenced: &mut Vec<&'static str>,
) -> Option<String> {
    let Value::Array(items) = value else {
        return None;
    };
    let mut out = String::from(
        "CapabilityValue::Records(rust_widgets::widget::capability::RecordList::from_items(\
         &rust_widgets::widget::capability::EMPTY_RECORD_SCHEMA, vec![",
    );
    for (index, item) in items.iter().enumerate() {
        let Value::Object(fields) = item else {
            return None;
        };
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str("rust_widgets::widget::capability::RecordValue::new()");
        for (name, field) in fields {
            let _ = write!(
                out,
                ".with({}, {})",
                quote(name),
                record_field_expr(field, name, schema, referenced)?
            );
        }
    }
    out.push_str("]))");
    Some(out)
}

/// The Rust expression for one record field's value, or `None` when it is not a scalar.
///
/// A JSON `null` becomes [`CapabilityValue::Null`] rather than being omitted: a document that wrote
/// the key has said something about it, and the property's schema check is what decides whether an
/// empty value is acceptable for that field.
fn record_field_expr(
    value: &Value,
    name: &str,
    schema: &crate::widget::capability::RecordSchema,
    referenced: &mut Vec<&'static str>,
) -> Option<String> {
    if value.is_null() {
        return Some(String::from("CapabilityValue::Null"));
    }
    if value.as_bool().is_some()
        || value.as_i64().is_some()
        || value.as_u64().is_some()
        || value.as_f64().is_some()
        || value.as_str().is_some()
    {
        return Some(capability_value_expr(value));
    }
    // A compound row value is emittable only where the row's own schema declares a structured kind
    // for that field -- today exactly the icon descriptor. The declared kind decides, so an object
    // in a field that promises text is still refused rather than turned into a value the control
    // would then reject at apply time.
    let declared = schema.fields.iter().find(|field| field.name == name)?;
    match declared.kind {
        crate::widget::capability::PropertyValueKind::IconSpec => {
            match crate::json::to_capability_value(
                value,
                Some(crate::widget::capability::PropertyValueKind::IconSpec),
            )? {
                crate::widget::capability::CapabilityValue::IconSpec(
                    crate::widget::icon_source::IconSpec::Builtin(icon),
                ) => {
                    if !referenced.contains(&icon.as_str()) {
                        referenced.push(icon.as_str());
                    }
                    Some(format!(
                        "CapabilityValue::IconSpec(rust_widgets::widget::icon_source::IconSpec::Builtin(\
                         rust_widgets::widget::IconName::from_name({}).expect(\"validated icon token\")))",
                        quote(icon.as_str())
                    ))
                }
                // A resource descriptor needs the host's resolver, so it is not emitted; `None`
                // makes the caller report a generation gap rather than write a program that cannot
                // honour it.
                _ => None,
            }
        }
        _ => None,
    }
}

/// The loader-owned keys the generated `create_for` reads as a constructor's text argument.
///
/// See the property loop in [`emit_node`]: these must be emitted even though they are
/// loader-owned, because the generated code needs them on the node to build the control.
fn carries_constructor_text(name: &str) -> bool {
    matches!(name, "text" | "title")
}

/// The tree path of a node's `index`-th child.
///
/// # Why this is a lookup and not `node.path + [index]`
///
/// `ProjectNode::children` holds **positions in the flattened node list**, not child indices, because
/// the pre-order renumbering has to point at where a node actually landed. Reconstructing the path
/// here keeps that encoding in one place instead of every emitter assuming it.
/// The tree path of a node's `child_index`-th child, or `None` when the index does not resolve.
///
/// # Why this returns `Option` and not a fallback
///
/// The first version returned `Vec::default()` — the empty path — when the lookup failed. The empty
/// path is the **root**, so a failed lookup made the emitter recurse into the root and never
/// terminate: a stack overflow instead of a diagnostic. A fallback that happens to be a *valid*
/// value for the wrong node is worse than no fallback, because it turns a bookkeeping error into an
/// infinite loop.
fn project_child_path(
    project: &JsonProject,
    node: &ProjectNode,
    child_index: usize,
) -> Option<Vec<usize>> {
    project.child_of(node, child_index).map(|child| child.path.clone())
}

/// The word a designer uses for a key that carries a wire rather than a value.
/// Shared with the loader rather than re-spelled, so the two cannot disagree about what is not a
/// property (rule #101).
pub fn is_wire_key(name: &str) -> bool {
    crate::json::is_marker_key(name) || name == crate::json::EVENTS_KEY
}

/// The prefix a generated file uses to carry a wire on a `Node` prop.
///
/// # Why a wire needs a carrier, and why a prefixed prop rather than a bare key
///
/// A `Node` carries properties, and a wire is not one — but `create_for` is handed the `Node` and
/// nothing else, so the wire has to travel with it. Emitting it under the document's own key
/// (`on_click`, or `events`) would be indistinguishable from a *property* of that name, and a
/// control that ever published such a property would silently receive a handler name as its value.
/// The prefix keeps the two namespaces apart, so the read-back is unambiguous.
///
/// The prefix is not a public vocabulary: nothing outside this module and the generated
/// `create_for` reads it, and a prop with this prefix is stripped before the node is used as a
/// control description.
///
/// # One source, not two
///
/// The literal lives in [`crate::view::GENERATED_WIRE_PROP_PREFIX`], where the layer that strips
/// the carrier can see it on every profile; the generator aliases that constant rather than
/// spelling `"__wire_"` a second time (W7-27).
///
/// # Why there is a fallback
///
/// The alias is only available when **this** build has the declarative layer. A device build can
/// pair the designer with `no-declarative-view` (`desktop` turns `designer` on, and the opt-out
/// removes `crate::view`); the generator still compiles there, because it can emit source for a
/// *target* application that does have the layer. That build spells the same literal directly. The
/// agreement test in `designer::mod` compares the two spellings whenever both exist, so a drift
/// cannot survive a build that has the layer.
#[cfg(declarative_view)]
pub const WIRE_PROP_PREFIX: &str = crate::view::GENERATED_WIRE_PROP_PREFIX;

/// The same literal, for a build that opted the declarative layer away (see the
/// `declarative_view` form above). No `crate::view` exists there to alias.
#[cfg(not(declarative_view))]
pub const WIRE_PROP_PREFIX: &str = "__wire_";

/// How many wire rules the generator shares with the runtime (T-3's "reuse, not rewrite").
///
/// A function rather than a constant because it is a *check*: the gate fails if the generator stops
/// consulting [`WIRE_RULES`], and a constant would keep answering whatever it was initialised with.
pub fn shared_wire_rule_count() -> usize {
    WIRE_RULES.len()
}

/// Whether a declared wire's source can reach its target, using the **runtime's** rule table.
///
/// # What this is for
///
/// A project declares `events` handlers and, in a full designer, the property each one drives. The
/// generator has to know at *generation* time whether that wire is one the runtime would also
/// accept — because a generated program that carries a wire the runtime would refuse is a program
/// that behaves differently from its preview.
///
/// # Why it delegates
//
/// It returns [`compatibility`]'s verdict unchanged. A generator that answered this question itself
/// would hold the second rule set the T-23 DoD forbids, and the two would agree only until a
/// `PropertyValueKind` variant was added.
///
/// [`compatibility`]: crate::widget::capability::compatibility
pub fn wire_verdict_for(
    source: Option<crate::widget::capability::PropertyValueKind>,
    target: crate::widget::capability::WireTarget,
) -> crate::widget::capability::WireCompatibility {
    crate::widget::capability::compatibility(source, target)
}

/// Assembles the final file.
///
/// `report` is `&mut` because assembly is where a name the emitter could not construct a
/// constructor arm for is recorded: the loop that writes those arms is the only place that knows
/// which names a document used, and silently emitting nothing for one (the previous behaviour) is
/// how a generated program came to mount no controls while its report said the document was clean.
fn assemble(
    request: &GenerationRequest,
    project: &JsonProject,
    body: &str,
    report: &GenerationReport,
    _factory: &WidgetFactory,
    anchors: &mut [PendingAnchor],
) -> String {
    let mut source = String::new();
    let _ = write!(
        source,
        "// Generated by the rust_widgets designer. Do not edit by hand.\n\
         //\n\
         // target profile : {} (build with `cargo build --no-default-features --features {}`)\n\
         // root control   : {}\n\
         // nodes          : {}\n\
         // properties     : {}\n",
        request.target.feature_hint(),
        request.target.feature_hint(),
        project.root_widget,
        report.nodes_emitted,
        report.properties_emitted
    );

    if !report.resolved_at_generation.is_empty() {
        source.push_str("//\n// resolved at generation time (not calls in this file):\n");
        for item in &report.resolved_at_generation {
            let _ = writeln!(source, "//   - {item}");
        }
    }
    if !report.value_loss.is_empty() {
        source
            .push_str("//\n// VALUE LOST — declared in the document, not carried by this file:\n");
        for gap in &report.value_loss {
            let _ = writeln!(source, "//   - path {:?} `{}`: {}", gap.path, gap.widget, gap.reason);
        }
    }
    if !report.unsupported.is_empty() {
        source.push_str("//\n// REFUSED — present in the document, absent from this file:\n");
        for gap in &report.unsupported {
            let _ = writeln!(source, "//   - path {:?} `{}`: {}", gap.path, gap.widget, gap.reason);
        }
    }
    if !report.capacity_overflow.is_empty() {
        source.push_str("//\n// OVER CAPACITY — the target would drop these children silently:\n");
        for gap in &report.capacity_overflow {
            let _ = writeln!(source, "//   - path {:?} `{}`: {}", gap.path, gap.widget, gap.reason);
        }
    }
    // RW-111: the header must state what the product does *not* carry. A reader who saw only the
    // "resolved at generation time" list would look for coordinates that this target never writes.
    if !report.layout_geometry_gaps.is_empty() {
        source.push_str("//\n// NOT CARRIED — solved but absent from this file:\n");
        for gap in &report.layout_geometry_gaps {
            let _ = writeln!(source, "//   - `{}`: {}", gap.widget, gap.reason);
        }
    }

    match request.target {
        TargetProfile::Default => {
            source.push_str("\nuse rust_widgets::view::Node;\n");
            // The tree value needs the scalar vocabulary, and the generated `create` compares type
            // names, so both imports are load-bearing rather than decorative.
            source.push_str("use rust_widgets::widget::capability::CapabilityValue;\n");
            // `Rect` is **not** imported here: every use in this template is spelled
            // `rust_widgets::core::Rect::new(..)` in full, and importing the name as well made it an
            // unused import — which fails a downstream `-D warnings` build for a reason that has
            // nothing to do with the project document. `tools/check_generated_sources.sh` caught it.
        }
        TargetProfile::Stripped => {
            // This template names `Rect` bare, so the import is load-bearing here.
            source.push_str("\nuse rust_widgets::core::Rect;\n");
            // Deliberately no `crate::view` / `crate::json` / factory import: their absence is the
            // point of this template, and an unused import would be a warning on the target, which
            // is how this template is verified (the DoD requires a real build).
            source.push_str("use rust_widgets::widget::Widget;\n");
        }
    }

    source.push('\n');
    let _ = writeln!(source, "pub fn {}() {{", request.function_name);
    // RW-42: the body is written at this offset, so every pending anchor (relative to the body)
    // becomes absolute here -- the one place that knows where the body landed.
    let body_start = source.len();
    for anchor in anchors.iter_mut() {
        anchor.offset += body_start;
        anchor.key_offset += body_start;
    }
    source.push_str(body);
    source.push_str("}\n");

    if request.target == TargetProfile::Default {
        // The `View` implementation, so the program needs no name table: the tree it builds is the
        // value this file just constructed.
        source.push_str(
            "\n/// The generated tree, as a `View`.\n\
             struct GeneratedTree {\n\
             \x20   tree: Node,\n\
             }\n\n\
             impl rust_widgets::view::View for GeneratedTree {\n\
             \x20   fn build(&self) -> Node {\n\
             \x20       self.tree.clone()\n\
             \x20   }\n\
             }\n",
        );

        // The `create` callback. It builds the control through the **registry**, so every control the
        // factory can construct is constructible here without this file naming one of them.
        //
        // # Why the registry rather than a hand-emitted arm per type
        //
        // This used to emit `"name" => Some(Box::new(Type::new(..)))` for the types `constructor_path`
        // knew, and `assemble` silently `continue`d for any name it did not. That table covered
        // **20 of the 188 registered controls**: a document placing a `table`, `tree_view`,
        // `code_editor`, `gantt`, … generated a `create_for` with no arm for it, `ViewEngine::mount`
        // reported `UnknownWidgetType`, and the report still called the document clean. The gap was
        // invisible because the arms that did exist worked and the mode-consistency test only checks
        // that a name *appears* in the source.
        //
        // Asking the factory fixes the whole class rather than the 168 instances: a control added to
        // the registration table is constructible here the day it is registered, with no second
        // table to update (rule #101). It also removes the per-type knowledge this file used to
        // carry — `constructor_path`, `constructor_takes_text` and their tables exist only for the
        // **stripped** template now, which cannot use the factory (`full_widgets` is absent there).
        source.push_str(
            "\n/// Builds one control for the generated tree, and wires the events it declares.\n\
             ///\n\
             /// The control is built by the **widget registry**, so this file holds no per-type\n\
             /// constructor table: every control the factory registers is constructible here. That\n\
             /// is what lets a document place any control without the generator maintaining a\n\
             /// parallel list that drifts behind the registry (BLUE19 rule #101).\n\
             ///\n\
             /// # Why the wires are bound here rather than by the caller\n\
             ///\n\
             /// `node` is the description the tree was built from, and it carries the handler names\n\
             /// the document declared (see `WIRE_PROP_PREFIX`). Binding them at creation is what\n\
             /// makes `events: { clicked: \"on_save\" }` mean something: before this the wires were\n\
             /// parsed and dropped, so the generated program contained no reference to the handler\n\
             /// and it could never run.\n\
             ///\n\
             /// The *decision* of which callback an event needs is the library's, not this file's:\n\
             /// each wire is handed to `bind_published_event` / `bind_marker_event`, which consult\n\
             /// the control's own capability. A generated file that reimplemented that would be a\n\
             /// second rule set (rule #98).\n\
             fn create_for(node: &rust_widgets::view::Node) -> Option<rust_widgets::core::ObjectId> {\n\
             \x20   let geometry = rust_widgets::core::Rect::new(0, 0, 0, 0);\n\
             \x20   let text = node\n\
             \x20       .prop_value(\"text\")\n\
             \x20       .or_else(|| node.prop_value(\"title\"))\n\
             \x20       .and_then(|v| v.as_str())\n\
             \x20       .unwrap_or(\"\");\n\
             \x20   // A fresh registry per call is what the factory's own docs recommend for a\n\
             \x20   // one-shot build; a generated program has exactly one tree, so the cost is paid\n\
             \x20   // once at mount.\n\
             \x20   let factory = rust_widgets::widget::capability::WidgetFactory::new_with_defaults();\n\
             \x20   let control = factory.create(node.widget.as_str(), geometry, text)?;\n\
             \x20   // The text a text-bearing control takes at construction is already applied by\n\
             \x20   // `create`; the remaining declared properties are written by `ViewEngine` through\n\
             \x20   // the same property contract every other front end uses.\n\
             \x20   let id = rust_widgets::widget::runtime::register(control)?;\n\
             \x20   // Bind every wire the document declared. A refused name is reported at `warn!` by\n\
             \x20   // the library and counted, so a wire that cannot fire is visible rather than silent.\n\
             \x20   let prefix = \"",
        );
        // The prefix comes from the module constant, not a second spelling of it: a rename used to
        // leave this literal behind, after which every generated `create_for` stripped nothing and
        // bound no event at all while every gate stayed green (W6-13).
        source.push_str(WIRE_PROP_PREFIX);
        source.push_str(
            "\";\n\
             \x20   for (name, value) in node.props.iter() {\n\
             \x20       let Some(suffix) = name.strip_prefix(prefix) else { continue };\n\
             \x20       let Some(handler) = value.as_str() else { continue };\n\
             \x20       if let Some(event) = suffix.strip_prefix(\"",
        );
        // The events key is spelled from the runtime's constant for the same reason.
        source.push_str(crate::json::EVENTS_KEY);
        source.push_str(
            ".\") {\n\
             \x20           rust_widgets::json::bind_published_event(id, node.widget.as_str(), event, handler);\n\
             \x20       } else if let Some(marker) = rust_widgets::json::marker_for_key(suffix) {\n\
             \x20           rust_widgets::json::bind_marker_event(id, suffix, marker, handler);\n\
             \x20       }\n\
             \x20       // An unrecognised suffix is impossible: the generator emits only keys from\n\
             \x20       // `is_wire_key`, and `node.props` is built by this file.\n\
             \x20   }\n\
             \x20   Some(id)\n\
             }\n",
        );
    }

    source
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_only_names_are_the_css_concepts_with_no_storage() {
        assert!(is_style_only_property("css_class"));
        assert!(is_style_only_property("transition"));
        // A real property is not style-only: dropping it would lose a value the user set.
        assert!(!is_style_only_property("width"));
        assert!(!is_style_only_property("text"));
    }

    #[test]
    fn wire_keys_are_not_properties() {
        assert!(is_wire_key("events"));
        assert!(is_wire_key("on_click"));
        assert!(!is_wire_key("text"));
    }

    /// N-J-07: an `i32`-overflowing value is refused, not written as an uncompilable literal.
    ///
    /// `2147483648` (`2^31`) does not fit the generated setter's `i32` parameter, so emitting it
    /// produced source that failed to compile. `setter_call` now answers `None` for it (and the
    /// caller records it as unsupported), while a fitting value keeps its setter.
    #[test]
    fn an_out_of_i32_range_number_is_not_emitted_as_a_setter() {
        let overflowing = serde_json::json!(2147483648i64);
        assert_eq!(setter_call("w", "value", &overflowing), None);
        assert_eq!(setter_call("w", "minimum", &overflowing), None);
        // The name is still recognised as a setter, which is what lets the caller report it.
        assert!(is_known_setter_name("value"));

        // In-range values are emitted unchanged.
        let fits = serde_json::json!(7i64);
        assert_eq!(setter_call("w", "value", &fits).as_deref(), Some("w.set_value(7);"));
        // The extremes of the `i32` domain are exactly representable and must be accepted.
        assert!(setter_call("w", "value", &serde_json::json!(i32::MIN as i64)).is_some());
        assert!(setter_call("w", "value", &serde_json::json!(i32::MAX as i64)).is_some());
    }

    /// N-J-06: an out-of-range `stretch` clamps to `u32::MAX` rather than wrapping to `0`.
    #[test]
    fn an_out_of_range_stretch_clamps_rather_than_wrapping() {
        let make = |props: Vec<(String, Value)>| ProjectNode {
            widget: String::from("button"),
            path: crate::compat::vec![],
            key: String::from("button"),
            id: None,
            properties: props,
            wire_declaration: None,
            marker_declarations: crate::compat::vec![],
            children: crate::compat::vec![],
            direct_children: 0,
            action_id: None,
        };

        let huge =
            make(crate::compat::vec![(String::from("stretch"), serde_json::json!(4294967296u64),)]);
        assert_eq!(child_stretch(&huge), u32::MAX);

        let default = make(crate::compat::vec![]);
        assert_eq!(child_stretch(&default), 1);

        let small = make(crate::compat::vec![(String::from("stretch"), serde_json::json!(3u64))]);
        assert_eq!(child_stretch(&small), 3);
    }

    /// A wire the rule table rejects must be reported, not silently emitted.
    ///
    /// `tag` publishes `closed` carrying a `String`, while `on_close` travels the payload-free base
    /// close signal. The runtime's table rejects a value into a payload-free target, so the
    /// generator now records `IncompatibleWire` and leaves the handler out of the source instead
    /// of producing a wire that would drop the value.
    #[test]
    fn an_incompatible_wire_is_recorded_at_generation() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "title": "Gap",
            "children": [
              { "tag": { "id": "t", "text": "x", "on_close": "on_closed" } }
            ]
          }
        }"#;
        let request = GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_gap"),
        };
        let generated = generate(&request).expect("the document must generate");
        let gap = generated
            .report
            .unsupported
            .iter()
            .find(|gap| gap.reason.contains("on_close"))
            .unwrap_or_else(|| panic!("no gap names the wire: {:?}", generated.report));
        assert_eq!(gap.reason_kind(), Some(GenerationGapReason::IncompatibleWire));
        assert!(
            !generated.source.contains("__wire_on_close"),
            "a wire the table rejects must not be carried into the generated source"
        );
    }

    /// The generator's verdict must be the runtime's, not a look-alike.
    #[test]
    fn a_wire_verdict_comes_from_the_shared_table() {
        use crate::widget::capability::types::PropertyValueKind;
        use crate::widget::capability::{WireCompatibility, WireTarget as Target};

        // Text into a number is the rejection the rules single out, so it is the arm that would
        // differ first if the generator grew its own rules.
        assert!(matches!(
            wire_verdict_for(
                Some(PropertyValueKind::String),
                Target::Property(PropertyValueKind::Int)
            ),
            WireCompatibility::Rejected(_)
        ));
        // And a same-kind wire stays direct.
        assert_eq!(
            wire_verdict_for(
                Some(PropertyValueKind::Bool),
                Target::Property(PropertyValueKind::Bool)
            ),
            WireCompatibility::Direct
        );
    }

    #[test]
    fn the_two_targets_report_different_capacities() {
        assert_eq!(TargetProfile::Stripped.child_capacity(), MINI_CHILD_CAPACITY);
        assert!(TargetProfile::Default.child_capacity() > MINI_CHILD_CAPACITY);
    }

    #[test]
    fn availability_distinguishes_unknown_from_unavailable() {
        assert!(matches!(
            availability("definitely_not_a_control", TargetProfile::Default),
            Availability::Unknown
        ));
    }

    /// B26.05: the geometry the **generator** solves for a document must be the geometry the
    /// **runtime** solves for it — one project, one size, two paths.
    ///
    /// # Why this is the acceptance test the plan asks for
    ///
    /// "用同一工程输入比对 JSON 运行和静态生成几何" is the criterion that separates "the generator
    /// uses a layout engine" from "the generator uses *the* layout engine". The two paths here are
    /// genuinely different code: mode 1 goes through the declarative registry
    /// (`store_layout` / `add_widget_to_layout` / `preview_layout`, which is what the JSON loader
    /// drives), while mode 2 solves locally in `plan_geometry`. They must agree on the child→rect
    /// pairing and on every coordinate.
    ///
    /// All children are left at their default `stretch`, so the comparison isolates the solver and
    /// the pairing rather than the attribute reader (`an_out_of_range_stretch_clamps_rather_than_wrapping`
    /// covers the reader on the generation side, and the loader's own tests cover it on the run
    /// side).
    #[test]
    fn the_generated_geometry_matches_the_runtime_geometry_for_one_document() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "width": 320,
            "height": 240,
            "layout": {
              "type": "vbox",
              "spacing": 6,
              "margin": 4,
              "children": [
                { "label": { "id": "a", "text": "A" } },
                { "label": { "id": "b", "text": "B" } },
                { "button": { "id": "c", "text": "C", "height": 40 } }
              ]
            }
          }
        }"#;

        let request = GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Stripped,
            width: 320,
            height: 240,
            function_name: String::from("build_geometry"),
        };
        let project = JsonProject::parse(&request.json).expect("the document parses");
        let (kind, children) =
            project.layout_declaration().expect("the document declares a layout");

        // Mode 2 — what the generated program will contain.
        let mut report = GenerationReport::default();
        let planned = plan_geometry(&request, &project, &mut report);

        // Mode 1 — the same document through the loader's own registry path, solved against the
        // same root rect.
        const PARENT: crate::core::ObjectId = 0x5EED_0001;
        crate::json::store_layout(PARENT, crate::json::create_layout_from_kind(&kind));
        for (index, child) in children.iter().enumerate() {
            // Every declared child path must resolve, or the two sides are not describing the same
            // document and the comparison below would be vacuous.
            project.node(child).expect("every declared child resolves");
            // The runtime reads the child's placement attributes from the document; with no
            // `stretch` key that is the documented default of 1.
            let attrs = crate::json::ChildLayoutAttrs::from_value(&serde_json::json!({}));
            assert!(
                crate::json::add_widget_to_layout(index as u64 + 1, attrs.stretch, PARENT),
                "child {index} must reach the layout"
            );
        }
        let ui = crate::json::preview_layout(
            PARENT,
            crate::core::Rect::new(0, 0, request.width, request.height),
        );
        crate::json::forget_layout(PARENT);

        assert_eq!(ui.len(), children.len(), "one rect per child: {ui:?}");
        assert_eq!(planned.index.len(), children.len() + 1, "the root plus every child");
        for (index, child) in children.iter().enumerate() {
            let node = project.node(child).expect("the child resolves");
            let planned_rect = *planned
                .index
                .get(child.as_slice())
                .unwrap_or_else(|| panic!("no planned rect for {child:?}"));
            let ui_rect = ui[index].1;
            assert_eq!(
                planned_rect,
                (ui_rect.x, ui_rect.y, ui_rect.width, ui_rect.height),
                "`{}` ({}): the generated geometry must be the runtime geometry",
                node.widget,
                node.key
            );
        }
    }

    /// RW-109: a child's size constraints reach the generation-time solve.
    ///
    /// The document states a `max_width` and a `min_width`; the solved rectangles must respect
    /// them. The document's constraints are **not** the runtime loader's input (that path reads the
    /// mounted widget's own hint), so this is deliberately a generation-side assertion — the
    /// reason the report records `resolved_at_generation` in the first place.
    #[test]
    fn per_node_size_constraints_reach_the_generation_solve() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "width": 300,
            "height": 120,
            "layout": {
              "type": "hbox",
              "children": [
                { "label": { "id": "a", "text": "A", "max_width": 20 } },
                { "label": { "id": "b", "text": "B", "min_width": 150 } },
                { "label": { "id": "c", "text": "C" } }
              ]
            }
          }
        }"#;

        let request = GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Stripped,
            width: 300,
            height: 120,
            function_name: String::from("build_constrained"),
        };
        let project = JsonProject::parse(&request.json).expect("the document parses");
        let mut report = GenerationReport::default();
        collect_layout_diagnostics(&project, &mut report);
        let planned = plan_geometry(&request, &project, &mut report);

        let width_of = |path: &[usize]| planned.rect_for(path, path.len()).2;
        assert!(width_of(&[0]) <= 20, "max_width caps the box, got {}", width_of(&[0]));
        assert!(width_of(&[1]) >= 150, "min_width floors the box, got {}", width_of(&[1]));
        assert!(
            report.layout_issues.is_empty(),
            "the constraints are honoured, so there is nothing to report: {:?}",
            report.layout_issues
        );
        assert!(
            report.resolved_at_generation.iter().any(|line| line.contains("solved")),
            "the solve must be recorded"
        );
    }

    /// RW-111: only the stripped product writes the solved coordinates; the default product's
    /// header must say it does not carry them instead of claiming it does.
    #[test]
    fn only_the_stripped_product_claims_solved_coordinates() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "width": 320,
            "height": 240,
            "layout": {
              "type": "vbox",
              "spacing": 8,
              "margin": 4,
              "children": [ { "label": { "id": "hello", "text": "Hello" } } ]
            }
          }
        }"#;
        let request = |target| GenerationRequest {
            json: String::from(DOCUMENT),
            target,
            width: 320,
            height: 240,
            function_name: String::from("build_document"),
        };

        let stripped = generate(&request(TargetProfile::Stripped)).expect("stripped generates");
        assert!(
            stripped.source.contains("Rect::new(4, 4, 312,"),
            "the stripped product carries the solved rect: {}",
            stripped.report.summary()
        );
        assert!(stripped.report.layout_geometry_gaps.is_empty());
        assert!(stripped.source.contains("solved into constant coordinates"));

        let default = generate(&request(TargetProfile::Default)).expect("default generates");
        assert_eq!(default.report.layout_geometry_gaps.len(), 1, "one product-level gap");
        assert!(
            default.source.contains("NOT CARRIED"),
            "the header must state what this product does not carry"
        );
        assert!(
            !default.source.contains("solved into constant coordinates"),
            "the default product does not carry the rects"
        );
    }

    /// RW-116: the report publishes the solved rect per node, keyed on the document's id, and the
    /// stripped product writes the same numbers as constants.
    #[test]
    fn the_report_publishes_the_solved_node_rects() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "width": 320,
            "height": 240,
            "layout": {
              "type": "vbox",
              "spacing": 8,
              "margin": 4,
              "children": [ { "label": { "id": "hello", "text": "Hello" } } ]
            }
          }
        }"#;
        let generated = generate(&GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Stripped,
            width: 320,
            height: 240,
            function_name: String::from("build_rects"),
        })
        .expect("the document generates");

        assert_eq!(generated.report.node_rects.len(), 2, "the root and its child");
        let root = &generated.report.node_rects[0];
        assert!(root.path.is_empty(), "the first entry is the root");
        assert_eq!((root.x, root.y, root.width, root.height), (0, 0, 320, 240));

        let hello = generated
            .report
            .node_rects
            .iter()
            .find(|rect| rect.id.as_deref() == Some("hello"))
            .expect("the child is keyed on its document id");
        assert!(hello.width > 0 && hello.height > 0, "a placed node is never zero-sized");
        assert!(
            generated.source.contains(&format!(
                "Rect::new({}, {}, {}, {})",
                hello.x, hello.y, hello.width, hello.height
            )),
            "the stripped product writes the same rect the report publishes"
        );
    }

    /// The same agreement, for the fixed-track `border` layout.
    ///
    /// A border layout gives a child's `region`/`extent` a meaning that `Layout::add_widget`
    /// cannot express, so the generation path and the loader path each have to take the
    /// border-specific entry point. This test is what keeps those two entry points from
    /// drifting: both solve the same document and must produce the same rectangles.
    #[test]
    fn the_generated_border_geometry_matches_the_runtime_geometry() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "width": 400,
            "height": 300,
            "layout": {
              "type": "border",
              "spacing": 0,
              "margin": 0,
              "children": [
                { "label": { "id": "top", "text": "T", "region": "north", "extent": 40 } },
                { "label": { "id": "left", "text": "L", "region": "west", "extent": 80 } },
                { "label": { "id": "body", "text": "B", "region": "center" } }
              ]
            }
          }
        }"#;

        let request = GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Stripped,
            width: 400,
            height: 300,
            function_name: String::from("build_border_geometry"),
        };
        let project = JsonProject::parse(&request.json).expect("the document parses");
        let (kind, children) =
            project.layout_declaration().expect("the document declares a layout");

        let mut report = GenerationReport::default();
        let planned = plan_geometry(&request, &project, &mut report);

        const PARENT: crate::core::ObjectId = 0x5EED_0006;
        crate::json::store_layout(PARENT, crate::json::create_layout_from_kind(&kind));
        for (index, child) in children.iter().enumerate() {
            let node = project.node(child).expect("every declared child resolves");
            let attrs = crate::json::ChildLayoutAttrs::from_value(&serde_json::json!({
                "stretch": node.property("stretch").cloned().unwrap_or_else(|| serde_json::json!(1)),
                "region": node.property("region").cloned(),
                "extent": node.property("extent").cloned(),
            }));
            assert!(
                crate::json::add_widget_to_layout(index as u64 + 1, attrs.stretch, PARENT),
                "child {index} must reach the layout"
            );
            if let Some(region) = attrs.region {
                assert!(
                    crate::json::place_widget_in_region_layout(
                        index as u64 + 1,
                        region,
                        attrs.extent.unwrap_or(0),
                        PARENT
                    ),
                    "the runtime must place child {index} in its declared region"
                );
            }
        }
        let ui = crate::json::preview_layout(
            PARENT,
            crate::core::Rect::new(0, 0, request.width, request.height),
        );
        crate::json::forget_layout(PARENT);

        assert_eq!(ui.len(), children.len(), "one rect per child: {ui:?}");
        for (index, child) in children.iter().enumerate() {
            let planned_rect = *planned
                .index
                .get(child.as_slice())
                .unwrap_or_else(|| panic!("no planned rect for {child:?}"));
            let ui_rect = ui[index].1;
            assert_eq!(
                planned_rect,
                (ui_rect.x, ui_rect.y, ui_rect.width, ui_rect.height),
                "child {index}: the generated geometry must be the runtime geometry"
            );
        }
    }

    /// The generation solve must honour a grid document's declared cells.
    ///
    /// # The defect this pins
    ///
    /// `plan_geometry` added every child with `add_widget`, which auto-fills cells in
    /// declaration order. A document that declared `col`/`row` therefore generated
    /// coordinates for an arrangement nobody asked for, while the interpreter placed the
    /// declared cells. The two children are declared **out of cell order** on purpose: that
    /// is the case where an explicit placement has to replace the auto-placement instead of
    /// leaving the widget in two cells.
    #[test]
    fn the_generated_grid_geometry_matches_the_runtime_geometry() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "width": 200,
            "height": 200,
            "layout": {
              "type": "grid",
              "columns": 2,
              "spacing": 0,
              "margin": 0,
              "children": [
                { "label": { "id": "late", "text": "L", "col": 1, "row": 1 } },
                { "label": { "id": "origin", "text": "O", "col": 0, "row": 0 } }
              ]
            }
          }
        }"#;

        let request = GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Stripped,
            width: 200,
            height: 200,
            function_name: String::from("build_grid_geometry"),
        };
        let project = JsonProject::parse(&request.json).expect("the document parses");
        let (kind, children) =
            project.layout_declaration().expect("the document declares a layout");

        let mut report = GenerationReport::default();
        let planned = plan_geometry(&request, &project, &mut report);

        const PARENT: crate::core::ObjectId = 0x5EED_0007;
        crate::json::store_layout(PARENT, crate::json::create_layout_from_kind(&kind));
        for (index, child) in children.iter().enumerate() {
            let node = project.node(child).expect("every declared child resolves");
            let attrs = crate::json::ChildLayoutAttrs::from_value(&serde_json::json!({
                "stretch": node.property("stretch").cloned().unwrap_or_else(|| serde_json::json!(1)),
                "col": node.property("col").cloned(),
                "row": node.property("row").cloned(),
                "col_span": node.property("col_span").cloned(),
                "row_span": node.property("row_span").cloned(),
            }));
            let id = index as u64 + 1;
            assert!(
                crate::json::add_widget_to_layout(id, attrs.stretch, PARENT),
                "child {index} must reach the layout"
            );
            let placement = crate::json::ChildPlacement {
                col: attrs.col.unwrap_or(0),
                row: attrs.row.unwrap_or(0),
                col_span: attrs.col_span.unwrap_or(1),
                row_span: attrs.row_span.unwrap_or(1),
            };
            assert!(
                crate::json::place_widget_in_layout(id, placement, PARENT),
                "the runtime must place child {index} at its declared cell"
            );
        }
        let ui = crate::json::preview_layout(
            PARENT,
            crate::core::Rect::new(0, 0, request.width, request.height),
        );
        crate::json::forget_layout(PARENT);

        assert_eq!(ui.len(), children.len(), "one rect per child: {ui:?}");
        for (index, child) in children.iter().enumerate() {
            let planned_rect = *planned
                .index
                .get(child.as_slice())
                .unwrap_or_else(|| panic!("no planned rect for {child:?}"));
            // Paired by the runtime id, not by list position: a grid reports its cells in cell
            // order, which is not declaration order for a document that declares cells out of
            // sequence.
            let runtime_id = index as u64 + 1;
            let ui_rect = ui
                .iter()
                .find(|(id, _)| *id == runtime_id)
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("the runtime reported no rect for child {index}"));
            assert_eq!(
                planned_rect,
                (ui_rect.x, ui_rect.y, ui_rect.width, ui_rect.height),
                "child {index}: the generated geometry must be the runtime geometry"
            );
        }

        // The declared cells are distinct quadrants, not declaration-order cells: this is
        // what separates "the solver read the document" from "the solver auto-filled".
        let late = ui.iter().find(|(id, _)| *id == 1).expect("late child").1;
        let origin = ui.iter().find(|(id, _)| *id == 2).expect("origin child").1;
        assert_eq!(origin, crate::core::Rect::new(0, 0, 100, 100));
        assert_eq!(late, crate::core::Rect::new(100, 100, 100, 100));
    }

    /// B26.06: a probe must name its target and never claim `BuiltVerified` from a collapsed
    /// `TargetProfile`, whose triple is genuinely unknown.
    #[test]
    fn a_target_probe_names_its_target_and_is_never_speculatively_verified() {
        let factory = WidgetFactory::new_with_defaults();
        let probe = target_probe(&factory, "button", TargetProfile::Default);
        assert_eq!(probe.target.profile, "desktop");
        assert_eq!(probe.target.triple, "unknown", "a collapsed profile cannot name a triple");
        assert!(
            !probe.is_conclusive(),
            "a probe from a host whose profile may differ from the target must not be built-verified"
        );
        assert!(probe.describe().contains("desktop"), "the line must name the target");

        // An unknown name is unverified, not unsupported — the same discipline as `availability`.
        let unknown = target_probe(&factory, "definitely_not_a_control", TargetProfile::Default);
        assert!(!unknown.availability.is_unsupported());
        assert!(!unknown.availability.is_usable());
    }

    /// W-06: a marker that only a published event can carry is reported when the control cannot
    /// publish it, and emitted when it can.
    ///
    /// `on_double_click` names an intent no widget callback can carry, so the generated program
    /// binds it through `double_clicked`. The generator used to emit every marker prop
    /// unconditionally: a `button` document produced a program that looked wired and warned at run
    /// time, while a `canvas` — which publishes `double_clicked` — produced the same thing and
    /// worked. The report now tells the two apart before the program is compiled (rule #100).
    #[test]
    fn a_double_click_marker_is_reported_only_when_the_control_cannot_carry_it() {
        const BUTTON: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "button": { "id": "b", "text": "B", "on_double_click": "on_twice" } }
          ] } }
        }"#;
        let request = GenerationRequest {
            json: String::from(BUTTON),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_button"),
        };
        let generated = generate(&request).expect("the document still generates, with the gap");
        assert!(!generated.report.is_clean(), "a button cannot carry `on_double_click`");
        let gap = generated
            .report
            .unsupported
            .iter()
            .find(|gap| gap.reason.contains("on_double_click"))
            .unwrap_or_else(|| panic!("no gap names the marker: {:?}", generated.report));
        assert_eq!(gap.reason_kind(), Some(GenerationGapReason::UnresolvableEvent));
        assert!(
            gap.reason.contains("double_clicked"),
            "the gap must name the published event that would carry it: {}",
            gap.reason
        );
        assert!(
            !generated.source.contains("__wire_on_double_click"),
            "a wire that cannot fire must not be emitted; only the `REFUSED` comment may name it"
        );

        const CANVAS: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "canvas": { "id": "c", "on_double_click": "on_twice" } }
          ] } }
        }"#;
        let request = GenerationRequest {
            json: String::from(CANVAS),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_canvas"),
        };
        let generated = generate(&request).expect("a canvas document generates");
        assert!(
            generated.source.contains("__wire_on_double_click"),
            "the canvas publishes `double_clicked`, so the marker must be emitted as a wire"
        );
        assert!(
            !generated.report.unsupported.iter().any(|gap| gap.reason.contains("on_double_click")),
            "a wire the control can carry must not be reported as a gap: {:?}",
            generated.report
        );
    }

    /// B26.02: a property literal the declared schema refuses must be reported at generation time
    /// through the same validator the runtime write and the loader use — and not emitted as a write
    /// the generated program would refuse on itself.
    ///
    /// `progress_circle.value` declares `[0.0, 1.0]`; `1.5` is outside it. Before the pre-check the
    /// generator emitted `.prop("value", Float(1.5))` and the generated program's own `ApplyReport`
    /// carried the refusal, so the author learned about a document error only after compiling and
    /// running the target.
    #[test]
    fn a_value_the_schema_refuses_is_reported_rather_than_emitted() {
        const REFUSED: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "progress_circle": { "id": "p", "value": 1.5 } }
          ] } }
        }"#;

        let request = GenerationRequest {
            json: String::from(REFUSED),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_refused"),
        };
        let generated =
            generate(&request).expect("the document still generates, with the gap listed");

        assert!(!generated.report.is_clean(), "a refused property is not a clean run");
        let gap = generated
            .report
            .unsupported
            .iter()
            .find(|gap| gap.reason.contains("`value`"))
            .unwrap_or_else(|| panic!("no gap names the refused property: {:?}", generated.report));
        assert!(
            gap.reason.contains("1.5"),
            "the reason must name the offending value: {}",
            gap.reason
        );
        assert!(
            !generated.source.contains("Float(1.5)"),
            "the doomed write must not be emitted:\n{}",
            generated.source
        );

        // The boundary value is inside the declared range, so it is emitted and the run is clean.
        const ACCEPTED: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "progress_circle": { "id": "p", "value": 1.0 } }
          ] } }
        }"#;
        let ok = generate(&GenerationRequest {
            json: String::from(ACCEPTED),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_accepted"),
        })
        .expect("the document generates");
        // The boundary value travels (Rust spells `1.0f64` as `1`), and nothing was refused.
        assert!(
            ok.source.contains(".prop(\"value\""),
            "the in-range value must be emitted:\n{}",
            ok.source
        );
        assert!(ok.report.unsupported.is_empty(), "{:?}", ok.report);
    }

    /// B26.09: a record list declared by the control travels into the generated program, and one the
    /// schema refuses is reported instead of emitted.
    ///
    /// The generated expression is checked structurally rather than by running the program: it must
    /// build the *records*, carrying each field name and value, and hand them to the property the
    /// control declares. A stringified list would satisfy "something was emitted" while producing a
    /// control nothing like the document, so the presence of the field names is what is asserted.
    #[test]
    fn a_record_list_property_is_emitted_with_its_fields() {
        const WITH_ITEMS: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "chip": { "id": "c", "items": [
                { "id": "a", "label": "Alpha", "selected": true },
                { "id": "b", "label": "Beta" }
            ] } }
          ] } }
        }"#;
        let generated = generate(&GenerationRequest {
            json: String::from(WITH_ITEMS),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_records"),
        })
        .expect("the document generates");

        assert!(
            generated.source.contains(".prop(\"items\""),
            "the item list must be emitted:\n{}",
            generated.source
        );
        for needle in [
            "CapabilityValue::Records",
            "RecordList::from_items",
            "RecordValue::new()",
            ".with(\"id\", CapabilityValue::String(String::from(\"a\")))",
            ".with(\"label\", CapabilityValue::String(String::from(\"Beta\")))",
            ".with(\"selected\", CapabilityValue::Bool(true))",
        ] {
            assert!(
                generated.source.contains(needle),
                "the emitted record list must contain `{needle}`:\n{}",
                generated.source
            );
        }
        // It carries no schema of its own: the property supplies one, which is what lets one emitter
        // serve every control that declares a record list.
        assert!(
            generated.source.contains("EMPTY_RECORD_SCHEMA"),
            "the emitted list must be schema-free:\n{}",
            generated.source
        );
        assert!(generated.report.unsupported.is_empty(), "{:?}", generated.report);

        // A list the control's own schema refuses is reported, not emitted.
        const REFUSED: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "chip": { "id": "c", "items": [ { "id": "a" } ] } }
          ] } }
        }"#;
        let refused = generate(&GenerationRequest {
            json: String::from(REFUSED),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_records_refused"),
        })
        .expect("the document still generates, with the gap listed");
        assert!(!refused.report.is_clean(), "a refused record list is not a clean run");
        let gap = refused
            .report
            .unsupported
            .iter()
            .find(|gap| gap.reason.contains("`items`"))
            .unwrap_or_else(|| panic!("no gap names the refused property: {:?}", refused.report));
        assert!(
            gap.reason.contains("label"),
            "the reason must name the missing field: {}",
            gap.reason
        );
        assert!(
            !refused.source.contains(".prop(\"items\""),
            "the doomed write must not be emitted:\n{}",
            refused.source
        );

        // An array of objects under a key the control does not declare as a record list is not emitted
        // as one — it is reported, because the write would be refused by the router.
        const NOT_A_RECORD_PROPERTY: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "chip": { "id": "c", "blobs": [ { "id": "a" } ] } }
          ] } }
        }"#;
        let other = generate(&GenerationRequest {
            json: String::from(NOT_A_RECORD_PROPERTY),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_records_other"),
        })
        .expect("the document generates");
        assert!(
            !other.source.contains(".prop(\"blobs\""),
            "an undeclared record list must not be emitted:\n{}",
            other.source
        );
    }

    #[test]
    fn builtin_icon_descriptors_are_emitted_but_resources_are_reported() {
        let builtin = generate(&GenerationRequest {
            json: String::from(
                r#"{"window":{"id":"root","layout":{"type":"vbox","children":[{"button":{"id":"b","icon_source":{"kind":"builtin","name":"info"}}}]}}}"#,
            ),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_builtin_icon"),
        })
        .expect("the built-in icon descriptor generates");
        assert!(builtin.source.contains(".prop(\"icon_source\""));
        assert!(builtin.source.contains("IconName::from_name(\"info\")"));
        assert!(builtin.report.unsupported.is_empty(), "{:?}", builtin.report);

        let resource = generate(&GenerationRequest {
            json: String::from(
                r#"{"window":{"id":"root","layout":{"type":"vbox","children":[{"button":{"id":"b","icon_source":{"kind":"resource","id":"project/icons/save","color_mode":"monochrome"}}}]}}}"#,
            ),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_resource_icon"),
        })
        .expect("the document generates with an explicit resource-context gap");
        assert!(
            !resource.source.contains(".prop(\"icon_source\""),
            "a resource must not be emitted without a resolver:\n{}",
            resource.source
        );
        assert!(
            resource.report.unsupported.iter().any(|gap| {
                gap.reason.contains("resource icons need an explicit apply context")
            }),
            "the unsupported report must name the missing resolver: {:?}",
            resource.report
        );
    }

    /// §19.10's reachability step: the report names the icon tokens the output reaches, once each.
    #[test]
    fn the_report_names_exactly_the_icon_tokens_the_output_references() {
        let generated = generate(&GenerationRequest {
            json: String::from(
                r#"{"window":{"id":"root","layout":{"type":"vbox","children":[
                    {"button":{"id":"b1","icon_source":{"kind":"builtin","name":"info"}}},
                    {"button":{"id":"b2","icon_source":{"kind":"builtin","name":"info"}}},
                    {"chip":{"id":"c","items":[{"id":"a","label":"A","icon_source":{"kind":"builtin","name":"save"}}]}}
                ]}}}"#,
            ),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_icon_reachability"),
        })
        .expect("the document generates");

        assert_eq!(
            generated.report.icon_tokens,
            vec!["info", "save"],
            "the report lists each reachable token once, in first-reference order: {:?}",
            generated.report
        );
        assert_eq!(
            generated.source.matches("IconName::from_name(\"info\")").count(),
            2,
            "both property writes must be emitted:\n{}",
            generated.source
        );
        assert_eq!(
            generated.source.matches("IconName::from_name(\"save\")").count(),
            1,
            "the row icon must be emitted once:\n{}",
            generated.source
        );
    }

    /// The trimming property the generator can actually answer: a project with no icon references
    /// emits no icon reference at all, so nothing reaches an icon payload it did not ask for.
    #[test]
    fn a_document_without_icons_reaches_no_icon_payload() {
        let generated = generate(&GenerationRequest {
            json: String::from(
                r#"{"window":{"id":"root","layout":{"type":"vbox","children":[{"button":{"id":"b","text":"OK"}}]}}}"#,
            ),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_no_icons"),
        })
        .expect("the document generates");

        assert!(
            generated.report.icon_tokens.is_empty(),
            "nothing was referenced, so nothing is reachable: {:?}",
            generated.report
        );
        assert!(
            !generated.source.contains("IconName::"),
            "an icon-free project must not name an icon token:\n{}",
            generated.source
        );
    }

    /// I14's "block it before generating": a descriptor whose kind has no document form is refused
    /// at generation time, exactly as a resource is, rather than emitted as a setter that cannot be
    /// honoured.
    #[test]
    fn an_icon_descriptor_with_no_document_form_is_refused_before_generation() {
        let generated = generate(&GenerationRequest {
            json: String::from(
                r#"{"window":{"id":"root","layout":{"type":"vbox","children":[{"button":{"id":"b","icon_source":{"kind":"geometry","name":"ring"}}}]}}}"#,
            ),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_unknown_icon_kind"),
        })
        .expect("the document generates with an explicit refusal");

        assert!(
            !generated.source.contains(".prop(\"icon_source\""),
            "an unimplementable descriptor must not become a property write:\n{}",
            generated.source
        );
        assert!(
            generated.report.unsupported.iter().any(|gap| gap.reason.contains("icon_source")),
            "the refusal must name the property it refused: {:?}",
            generated.report
        );
        assert!(
            generated.report.icon_tokens.is_empty(),
            "a refused descriptor reaches no token: {:?}",
            generated.report
        );
    }

    #[test]
    fn only_permitting_answers_allow_generation() {
        assert!(Availability::Local.permits_generation());
        assert!(Availability::CrossProfileCaveat.permits_generation());
        assert!(!Availability::Unavailable.permits_generation());
        assert!(!Availability::Unknown.permits_generation());
        assert!(Availability::CrossProfileCaveat.needs_attention());
        assert!(!Availability::Local.needs_attention());
    }

    #[test]
    fn a_report_is_clean_only_when_nothing_needs_attention() {
        let mut report = GenerationReport::default();
        assert!(report.is_clean());
        report.value_loss.push(GenerationGap {
            path: Vec::new(),
            widget: String::from("x"),
            reason: String::from("value not carried"),
        });
        assert!(!report.is_clean(), "a lost value is not a clean run");
        let mut report = GenerationReport::default();
        report.unsupported.push(GenerationGap {
            path: Vec::new(),
            widget: String::from("x"),
            reason: String::from("nope"),
        });
        assert!(!report.is_clean());
    }

    /// W4-07: a declared `StringList`/`NumberList`/`ColorList` reaches the generated program.
    ///
    /// The value is obtained through the loader's own JSON conversion, so the emitted tuple carries
    /// the same elements mode 1 writes. Leaving the loop out dropped all three kinds silently.
    #[test]
    fn list_properties_are_emitted_with_their_declared_kind() {
        const DOCUMENT: &str = r##"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "combo_box": { "id": "c", "items": ["One", "Two"] } },
            { "cascader": { "id": "s", "selected_path": [1, 2.5] } },
            { "swatch": { "id": "w", "colors": ["#ff0000", "#00ff00"] } }
          ] } }
        }"##;
        let generated = generate(&GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_lists"),
        })
        .expect("the document generates");

        for needle in [
            ".prop(\"items\", CapabilityValue::Tuple(vec![",
            ".prop(\"selected_path\", CapabilityValue::Tuple(vec![",
            ".prop(\"colors\", CapabilityValue::Tuple(vec![",
            "CapabilityValue::String(String::from(\"One\"))",
            "CapabilityValue::Float(2.5)",
            "CapabilityValue::Color(rust_widgets::core::Color::rgba(255, 0, 0, 255))",
        ] {
            assert!(
                generated.source.contains(needle),
                "the emitted list must contain `{needle}`:\n{}",
                generated.source
            );
        }
        assert!(generated.report.unsupported.is_empty(), "{:?}", generated.report);
        assert!(generated.report.value_loss.is_empty(), "{:?}", generated.report.value_loss);

        // A declared list whose elements the kind cannot accept is refused, not dropped.
        const REFUSED: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "combo_box": { "id": "c", "items": [1, 2] } }
          ] } }
        }"#;
        let refused = generate(&GenerationRequest {
            json: String::from(REFUSED),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_refused_list"),
        })
        .expect("the document still generates with the gap listed");
        assert!(
            refused.report.unsupported.iter().any(|gap| gap.reason.contains("`items`")),
            "the refused list must be named: {:?}",
            refused.report.unsupported
        );
        assert!(
            !refused.source.contains(".prop(\"items\""),
            "a list the declared kind refuses must not be emitted:\n{}",
            refused.source
        );
    }

    /// W4-23: a declared value the emitter cannot carry is *loss*, not benign routing.
    #[test]
    fn an_unemittable_declared_value_is_reported_as_value_loss() {
        const DOCUMENT: &str = r#"{
          "window": { "id": "root", "layout": { "type": "vbox", "children": [
            { "button": { "id": "b", "text": "B", "blobs": [1, 2] } }
          ] } }
        }"#;
        let generated = generate(&GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_loss"),
        })
        .expect("the document still generates");

        assert!(
            generated.report.value_loss.iter().any(|gap| gap.reason.contains("`blobs`")),
            "the lost list must be named in the value-loss bucket: {:?}",
            generated.report
        );
        assert!(
            !generated.report.resolved_at_generation.iter().any(|line| line.contains("`blobs`")),
            "real loss must not be filed as benign routing: {:?}",
            generated.report.resolved_at_generation
        );
        assert!(!generated.report.is_clean(), "a lost value is not a clean run");
        assert!(generated.source.contains("VALUE LOST"), "the header must state the loss");
    }

    #[test]
    fn quoting_escapes_what_would_break_the_literal() {
        assert_eq!(quote("plain"), "\"plain\"");
        assert_eq!(quote("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote("a\\b"), "\"a\\\\b\"");
        assert_eq!(quote("a\nb"), "\"a\\nb\"");
    }

    /// Every C0 control character must become a valid Rust escape.
    ///
    /// Pins the defect: only `" \\ \n \r \t` were escaped, so a control byte (e.g. `\u{7}`,
    /// the bell) in a document string was emitted raw into generated source, producing an invalid
    /// literal that would not compile. The fallback now writes `\u{..}` for the rest of C0 and DEL.
    #[test]
    fn quoting_escapes_the_whole_control_range() {
        assert_eq!(quote("\u{7}"), "\"\\u{7}\"");
        assert_eq!(quote("\u{1b}"), "\"\\u{1b}\"");
        assert_eq!(quote("\u{0}"), "\"\\u{0}\"");
        assert_eq!(quote("\u{7f}"), "\"\\u{7f}\"");
        // A printable non-ASCII character is left alone.
        assert_eq!(quote("中"), "\"中\"");
    }

    #[test]
    fn scalar_values_become_capability_values() {
        assert_eq!(capability_value_expr(&Value::Bool(true)), "CapabilityValue::Bool(true)");
        assert_eq!(
            capability_value_expr(&Value::String(String::from("hi"))),
            "CapabilityValue::String(String::from(\"hi\"))"
        );
        assert_eq!(capability_value_expr(&Value::Null), "CapabilityValue::Null");
    }

    #[test]
    fn a_non_scalar_does_not_become_a_misleading_string() {
        assert_eq!(capability_value_expr(&Value::Array(Vec::new())), "CapabilityValue::Null");
    }

    #[test]
    fn binding_names_are_derived_from_the_path() {
        assert_eq!(binding_name(&[]), "root");
        assert_eq!(binding_name(&[3]), "n_3");
        assert_eq!(binding_name(&[1, 2]), "n_1_2");
    }

    /// A declared wire must reach the generated **source**, on both templates.
    ///
    /// # The defect this pins
    ///
    /// `emit_node` carried a comment saying "Children, then the wires" and emitted none: the
    /// property loop skipped wire keys via `is_wire_key`, and nothing else ever consulted
    /// `declared_handlers`. A document declaring `events: { clicked: "on_save" }` therefore
    /// produced a program containing no reference to `on_save`, so the handler could never run —
    /// silently, because the name had been validated at generation time and looked fine.
    ///
    /// The existing mode-consistency test did not catch it either: it asserted the name was
    /// *publishable* (that `event_is_subscribable` accepts it), never that the generated file used
    /// it. This test asserts the generated source names the handler, which is the property that was
    /// actually broken.
    #[test]
    fn declared_wires_reach_the_generated_source() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "title": "Wires",
            "children": [
              {
                "button": {
                  "id": "save",
                  "text": "Save",
                  "events": { "clicked": "on_save" },
                  "on_change": "on_save_marker"
                }
              }
            ]
          }
        }"#;

        for target in [TargetProfile::Default, TargetProfile::Stripped] {
            let request = GenerationRequest {
                json: DOCUMENT.to_string(),
                target,
                width: 320,
                height: 240,
                function_name: String::from("build_wires"),
            };
            let generated = generate(&request).expect("the document must generate");
            for handler in ["on_save", "on_save_marker"] {
                assert!(
                    generated.source.contains(handler),
                    "{target:?}: the declared handler `{handler}` is absent from the generated \
                     source, so it could never run"
                );
            }
        }
    }

    /// On the default target the wire is **carried** as a prop and read back by `create_for`.
    ///
    /// Asserting the mechanism and not just the name: a future edit could keep the handler string
    /// in a comment and pass the test above while wiring nothing.
    #[test]
    fn the_default_target_carries_wires_as_prefixed_props() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "title": "Wires",
            "children": [
              { "button": { "id": "save", "text": "S", "events": { "clicked": "on_save" } } }
            ]
          }
        }"#;
        let request = GenerationRequest {
            json: DOCUMENT.to_string(),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_wires"),
        };
        let generated = generate(&request).expect("the document must generate");

        assert!(
            generated
                .source
                .contains(&format!("{WIRE_PROP_PREFIX}{}.clicked", crate::json::EVENTS_KEY)),
            "the wire must travel as a prefixed prop, not under its document key"
        );
        // The generated `create_for` must look for the same two constants the emit side used:
        // a literal here would let a rename bind nothing while every gate stayed green (W6-13).
        assert!(
            generated.source.contains(&format!("let prefix = {WIRE_PROP_PREFIX:?}")),
            "the template must spell the wire prefix from the constant"
        );
        assert!(
            generated
                .source
                .contains(&format!("strip_prefix({:?})", format!("{}.", crate::json::EVENTS_KEY))),
            "the template must spell the events key from the constant"
        );
        assert!(
            generated.source.contains("bind_published_event"),
            "the generated file must hand the wire to the library's own binder (rule #98)"
        );
        assert_eq!(generated.report.wires_emitted, 1, "one declared wire, one emitted");
    }

    /// A stripped target **refuses** a wire with a reason, because it has no widget registry to
    /// bind against.
    ///
    /// Refusing rather than dropping: the target cannot produce a working subscription, and a
    /// generated file that silently omitted the handler is the failure mode this whole fix is
    /// about.
    #[test]
    fn a_stripped_target_refuses_a_wire_rather_than_dropping_it() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "title": "Wires",
            "children": [
              { "button": { "id": "save", "text": "S", "events": { "clicked": "on_save" } } }
            ]
          }
        }"#;
        let request = GenerationRequest {
            json: DOCUMENT.to_string(),
            target: TargetProfile::Stripped,
            width: 320,
            height: 240,
            function_name: String::from("build_wires"),
        };
        let generated = generate(&request).expect("the document must generate");

        assert!(
            generated.report.unsupported.iter().any(|gap| gap.reason.contains("on_save")),
            "the refusal must name the handler so the reader can act on it: {:?}",
            generated.report.unsupported
        );
        assert!(!generated.report.is_clean(), "a refused wire is not a clean run");
    }

    /// A document whose window carries a direct child *and* a layout child must generate both, not
    /// the direct child twice.
    ///
    /// # The defect this pins
    ///
    /// The parser enumerated each child source (`children`, then `layout.children`) from 0, so the
    /// two children shared path `[0]` and key `n_0`. `emit_node` re-resolves a child by its path
    /// through `project.node`, which returns the first flattened match — the direct child — so the
    /// layout child was silently replaced by the direct child and the generated source contained
    /// `"direct"` twice and no `"layout"`.
    #[test]
    fn mixed_direct_and_layout_children_both_reach_the_generated_source() {
        const DOCUMENT: &str = r#"{
          "window": {
            "title": "Mixed",
            "children": [ { "label": { "text": "direct" } } ],
            "layout": { "type": "vbox", "children": [ { "button": { "text": "layout" } } ] }
          }
        }"#;

        for target in [TargetProfile::Default, TargetProfile::Stripped] {
            let request = GenerationRequest {
                json: DOCUMENT.to_string(),
                target,
                width: 320,
                height: 240,
                function_name: String::from("build_mixed"),
            };
            let generated = generate(&request).expect("the document must generate");
            assert!(
                generated.source.contains("String::from(\"direct\")"),
                "{target:?}: the direct child's text must reach the generated source"
            );
            assert!(
                generated.source.contains("String::from(\"layout\")"),
                "{target:?}: the layout child's text must reach the generated source, not be \
                 replaced by the direct child"
            );
            assert_eq!(
                generated.source.matches("direct").count(),
                1,
                "{target:?}: the direct child must be emitted exactly once, not in place of the \
                 layout child"
            );
        }
    }

    /// D08-J-01: an invalid function name must be refused with an error, not
    /// emitted as source that does not compile. The check runs at the entry point
    /// so every target and the empty source are covered.
    #[test]
    fn an_invalid_function_name_is_refused() {
        const DOCUMENT: &str = r#"{ "label": { "text": "hi" } }"#;
        for name in ["123name", "has space", "has-dash", "", "a.b", "match", "fn"] {
            for target in [TargetProfile::Default, TargetProfile::Stripped] {
                let request = GenerationRequest {
                    json: DOCUMENT.to_string(),
                    target,
                    width: 320,
                    height: 240,
                    function_name: name.to_string(),
                };
                let result = generate(&request);
                assert!(
                    result.is_err(),
                    "{target:?}: generating with function_name {name:?} must fail, not emit
                     uncompilable source"
                );
            }
        }
        // A legal name still generates, so the guard did not reject valid input.
        let request = GenerationRequest {
            json: DOCUMENT.to_string(),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_ui"),
        };
        let generated = generate(&request).expect("a legal name must generate");
        assert!(generated.source.contains("pub fn build_ui()"));
    }

    /// D08-J-01: the entry-point check rejects non-identifiers and keywords and
    /// accepts every legal name, including raw-identifier-compatible ones.
    #[test]
    fn function_name_validation_accepts_identifiers_only() {
        for good in ["build", "build_ui", "_private", "a1", "_", "Build"] {
            assert!(validate_function_name(good).is_ok(), "{good:?} must be accepted");
        }
        for bad in ["", "1name", "na me", "a-b", "a.b", "match", "fn", "self", "crate"] {
            assert!(validate_function_name(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    /// RW-42: every emitted node carries a structured anchor into the generated source.
    ///
    /// The anchor is checked against the bytes it describes rather than against a second
    /// count: the slice at `offset` must begin with the node's constructor and the slice at
    /// `key_offset` must be the key the document wrote. That is the assertion the host's
    /// byte-scanning workaround could not make about the generator's own output.
    #[test]
    fn every_emitted_node_has_an_anchor_into_the_source() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "title": "Anchors",
            "width": 400,
            "height": 300,
            "layout": {
              "type": "hbox",
              "spacing": 6,
              "children": [
                { "label": { "id": "title", "text": "Hello" } },
                { "frame": { "id": "card", "children": [
                  { "button": { "id": "go", "text": "Go" } }
                ] } }
              ]
            }
          }
        }"#;
        for target in [TargetProfile::Default, TargetProfile::Stripped] {
            let request = GenerationRequest {
                json: String::from(DOCUMENT),
                target,
                width: 400,
                height: 300,
                function_name: String::from("build_ui"),
            };
            let generated = generate(&request).expect("the document must generate");
            assert_eq!(
                generated.report.node_anchors.len(),
                generated.report.nodes_emitted,
                "{target:?}: one anchor per emitted node"
            );
            for anchor in &generated.report.node_anchors {
                let expression = generated
                    .source
                    .get(anchor.offset..anchor.offset + anchor.length)
                    .unwrap_or_else(|| panic!("{target:?}: anchor escapes the source: {anchor:?}"));
                assert!(
                    expression.contains("::new("),
                    "{target:?}: the anchor must point at a constructor: {expression:?}"
                );
                let line = generated.source.lines().nth(anchor.line - 1).unwrap_or_default();
                assert!(line.contains("::new("), "{target:?}: line {} is {line:?}", anchor.line);
            }
            // The key slices exist only in the `Node` template; the stripped template carries
            // identity in its binding names and says so with a zero-length key span.
            if target == TargetProfile::Default {
                for anchor in &generated.report.node_anchors {
                    let key_text = generated
                        .source
                        .get(anchor.key_offset..anchor.key_offset + anchor.key_length)
                        .unwrap_or_default();
                    assert_eq!(key_text, anchor.key, "{target:?}: key slice names another node");
                }
                let root = generated.anchor_for_path(&[]).expect("the root is emitted");
                assert_eq!(root.key, "root", "the emitted key is path-shaped");
                assert_eq!(root.id.as_deref(), Some("root"));
                // RW-108: the document's `id` maps to the node even though the emitted key is
                // path-shaped, which is the contract a host's source map relies on.
                let button = generated.anchor_for_id("go").expect("the button has an anchor");
                assert_eq!(button.key, "n_1_0");
                assert_eq!(button.kind, "button");
                assert_eq!(button.path, vec![1, 0]);
            } else {
                for anchor in &generated.report.node_anchors {
                    assert_eq!(anchor.key_offset, anchor.offset, "{target:?}: no key literal");
                    assert_eq!(anchor.key_length, 0);
                }
                let button = generated.anchor_for_id("go").expect("the button has an anchor");
                assert_eq!(button.kind, "button");
                assert_eq!(button.path, vec![1, 0]);
            }
        }
    }

    /// RW-42: the anchors are side-channel data, so two runs over one document are byte-identical
    /// and no anchor text leaks into the output.
    #[test]
    fn anchors_do_not_change_the_generated_bytes() {
        const DOCUMENT: &str = r#"{ "window": { "id": "root", "title": "A", "children": [
                { "label": { "id": "title", "text": "Hi" } } ] } }"#;
        let request = GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_ui"),
        };
        let first = generate(&request).expect("first run");
        let second = generate(&request).expect("second run");
        assert_eq!(first.source, second.source, "generation must stay deterministic");
        assert!(
            !first.source.contains("node_anchors"),
            "the anchor list must not be written into the generated program"
        );
    }

    /// RW-47: layout schema diagnostics reach the generation report.
    #[test]
    fn layout_schema_diagnostics_reach_the_generation_report() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "title": "Diagnostics",
            "width": 320,
            "height": 200,
            "layout": {
              "type": "hbox",
              "spacing": 4,
              "spacng": 8,
              "children": [ { "button": { "id": "go", "text": "Go", "col": 1 } } ]
            }
          }
        }"#;
        let request = GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Default,
            width: 320,
            height: 200,
            function_name: String::from("build_ui"),
        };
        let generated = generate(&request).expect("the document still generates");
        assert!(generated.report.has_layout_issues(), "{:?}", generated.report.layout_issues);
        assert!(
            generated.report.layout_issues.iter().any(|issue| matches!(
                &issue.diagnostic,
                crate::json::LayoutDiagnostic::UnknownField { key } if key == "spacng"
            )),
            "the misspelled spacing must be named: {:?}",
            generated.report.layout_issues
        );
        assert!(
            generated.report.layout_issues.iter().any(|issue| matches!(
                &issue.diagnostic,
                crate::json::LayoutDiagnostic::DroppedField { key, .. } if key == "col"
            )),
            "a grid cell on an hbox must be reported as dropped: {:?}",
            generated.report.layout_issues
        );
        assert!(
            !generated.report.layout_issues.iter().any(|issue| matches!(
                &issue.diagnostic,
                crate::json::LayoutDiagnostic::UnknownField { key } if key == "children"
            )),
            "the child list is structure, not a layout parameter"
        );
    }

    /// RW-47: a layout value whose JSON shape is not a scalar is reported against the kind its
    /// schema declares, rather than being stringified into a value the validator would misjudge.
    #[test]
    fn a_non_scalar_layout_parameter_reports_its_declared_kind() {
        const DOCUMENT: &str = r#"{
          "window": {
            "id": "root",
            "title": "Kinds",
            "layout": { "type": "hbox", "margin": { "left": 1 } }
          }
        }"#;
        let generated = generate(&GenerationRequest {
            json: String::from(DOCUMENT),
            target: TargetProfile::Default,
            width: 320,
            height: 240,
            function_name: String::from("build_ui"),
        })
        .expect("the document still generates");
        assert!(
            generated.report.layout_issues.iter().any(|issue| matches!(
                &issue.diagnostic,
                crate::json::LayoutDiagnostic::WrongKind { key, expected }
                    if key == "margin" && *expected == crate::json::ParamKind::UInt
            )),
            "{:?}",
            generated.report.layout_issues
        );
    }
}
