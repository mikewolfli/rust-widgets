// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! GanttWidget for timeline task planning.

use rust_widgets::compat::HashMap;
use rust_widgets::core::{Color, Font, HorizontalAlignment, Point, Rect};
use rust_widgets::event::{key_codes, Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::coercion::expect_i64;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::metrics::{dimensions, effective_font};
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// How far past the predecessor's right edge a dependency elbow turns: a short stub, so a link is
/// visibly an elbow and not a straight diagonal when the two bars are close on the axis.
const LINK_STUB: i32 = 4;
/// The half-width of a dependency arrow head, in pixels.
const LINK_HEAD: i32 = 4;

/// The three points of a dependency arrow head whose apex enters the successor at `to`.
///
/// `from_right` says the connector arrives from the right: the base then sits to the right of the
/// apex, so the head points left into the bar. A right-pointing head on an edge whose successor
/// lies left of its predecessor (`StartToFinish`, or any hand-written edge) aimed back into its
/// own wire and stated the opposite of what the elbow is meant to say.
fn link_head_points(to_x: i32, to_y: i32, from_right: bool) -> [Point; 3] {
    let dir = if from_right { 1 } else { -1 };
    [
        Point::new(to_x, to_y),
        Point::new(to_x + dir * LINK_HEAD, to_y - LINK_HEAD / 2),
        Point::new(to_x + dir * LINK_HEAD, to_y + LINK_HEAD / 2),
    ]
}

/// The width of a bar's start/end resize handle, in pixels.
const RESIZE_HANDLE: i32 = 5;

/// The height of the strip along a bar's bottom edge that drags its progress.
const PROGRESS_STRIP: i32 = 7;

/// What a drag on a task row is editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GanttDragKind {
    /// The whole bar (or milestone) moves.
    Move,
    /// The start edge moves; the end is pinned.
    ResizeStart,
    /// The end edge moves; the start is pinned.
    ResizeEnd,
    /// The completion percentage follows the pointer.
    Progress,
}

/// A drag in progress.
struct GanttDrag {
    /// The task's index at press time.
    task: usize,
    /// The axis value the press landed on.
    ///
    /// Keeping the press **date** rather than the press pixel is what makes edge auto-scroll
    /// work: when the viewport moves, the pointer's date changes and the bar follows it, while a
    /// stored pixel would keep pointing at the old date.
    origin_value: i64,
    /// The task's start at press time.
    start: i64,
    /// The task's end at press time.
    end: i64,
    /// Which part of the bar is being edited.
    kind: GanttDragKind,
}

/// A timeline pan in progress: the press position and the viewport it started from.
///
/// The viewport is stored rather than the axis value under the pointer because a pan is a
/// translation by pixels; recomputing from the press viewport keeps the grab point under the
/// pointer no matter how many events a drag produces.
struct GanttPan {
    /// The pointer x at press time.
    origin_x: i32,
    /// The viewport start at press time.
    start: i64,
    /// The viewport end at press time.
    end: i64,
}

/// The cached hover read-out for one `(task, revision, font)` (VP-002).
struct GanttReadoutCache {
    /// The hovered task index.
    task: usize,
    /// [`GanttWidget::tasks_revision`] the text was formatted at.
    revision: u64,
    /// The complete effective font (family, size, weight, style, spacing), not just its size.
    font: Font,
    /// The formatted label and dates.
    text: String,
    /// The measured bubble width, padding included.
    width: i32,
    /// The measured bubble height, padding included.
    height: i32,
}

/// Reused traversal state for [`GanttWidget::task_rollup`].
///
/// A roll-up walks one task's subtree; the epoch marks stop a row being counted twice without
/// allocating a fresh visited buffer per call. The paint path asks for a roll-up of every visible
/// parent row on every frame, so the buffers live on the widget and are reused.
struct GanttRollupScratch {
    /// The epoch in which each task index was last visited; `0` means never.
    marks: Vec<u32>,
    /// The pending traversal stack.
    stack: Vec<usize>,
    /// The current epoch, bumped at the start of each walk.
    epoch: u32,
}

impl GanttRollupScratch {
    fn new() -> Self {
        Self { marks: Vec::new(), stack: Vec::new(), epoch: 0 }
    }
}

/// One gantt task bar.
///
/// Describes a single bar on the timeline. The widget treats `start` and `end`
/// as opaque integers on a linear axis — no calendar or timezone interpretation
/// is applied, so the unit (days since epoch, milliseconds, sprint numbers, ...)
/// is whatever the caller decides. Only their ordering and difference matter for
/// drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GanttTask {
    /// Stable identifier. Not shown to the user; it is how a caller correlates a
    /// selected task with its own data.
    pub id: String,
    /// Caption drawn on or beside the bar.
    pub label: String,
    /// Start position on the task axis.
    pub start: i64,
    /// End position on the task axis. Must be at least `start`; a reversed range
    /// yields a zero- or negative-width bar rather than an error.
    pub end: i64,
    /// Completion percentage, `0 ..= 100`. Values above 100 are not clamped by
    /// the type, so a caller is responsible for the range; drawing a value over
    /// 100 would overflow the bar.
    pub progress: u8,
    /// The tasks this one waits on, by [`id`](Self::id).
    ///
    /// A dependency is a **relationship between two bars**, and a gantt without it is a bar chart
    /// with a time axis. The widget resolves these against the whole task list and draws an elbow
    /// from each predecessor's right edge to this task's left edge; an id that names no task is
    /// skipped rather than reported, because a caller editing a schedule will transiently hold
    /// dangling ids and a chart is not the place to complain about it. Empty means "no
    /// predecessors", which is the common case and what every task built through
    /// [`GanttTask::new`] gets.
    pub depends_on: Vec<String>,
    /// Typed dependencies, carrying the relationship kind.
    ///
    /// `depends_on` is the finish-to-start spelling kept for callers that predate the typed
    /// form; both are resolved when the elbows are drawn.
    pub dependencies: Vec<GanttDependency>,
    /// Whether this row is a **milestone** rather than a bar.
    ///
    /// A milestone is a single instant, so it is drawn as a diamond at [`start`](Self::start) rather
    /// than a bar spanning a range — the one shape in a gantt that carries meaning no bar can, and
    /// the reason a zero-length task has to be expressible at all. [`GanttTask::new`] widens a
    /// reversed range to `start + 1` so an ordinary bar is never zero-length; a milestone opts out
    /// of that by asking for it explicitly.
    pub milestone: bool,
}

impl GanttTask {
    /// Creates task.
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        start: i64,
        end: i64,
        progress: u8,
    ) -> Self {
        let s = start;
        let e = end.max(s.saturating_add(1));
        Self {
            id: id.into(),
            label: label.into(),
            start: s,
            end: e,
            progress: progress.min(100),
            depends_on: Vec::new(),
            dependencies: Vec::new(),
            milestone: false,
        }
    }

    /// Creates a **milestone**: a single instant drawn as a diamond, not a bar.
    ///
    /// `end` is set equal to `start` rather than widened, because a milestone *is* an instant —
    /// that is the whole distinction from a bar, and widening it would erase it.
    pub fn milestone(id: impl Into<String>, label: impl Into<String>, at: i64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            start: at,
            end: at,
            progress: 0,
            depends_on: Vec::new(),
            dependencies: Vec::new(),
            milestone: true,
        }
    }

    /// Declares that this task waits on `predecessors`, by id.
    ///
    /// A builder rather than a constructor argument: most tasks have no dependencies, and a
    /// five-argument constructor that made every caller write `vec![]` for the common case would
    /// have been the wrong default.
    pub fn depends_on(mut self, predecessors: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.depends_on = predecessors.into_iter().map(Into::into).collect();
        self
    }

    /// Declares a typed dependency on `id`.
    pub fn with_dependency(mut self, id: impl Into<String>, kind: DependencyKind) -> Self {
        self.dependencies.push(GanttDependency { id: id.into(), kind });
        self
    }
}

/// How one task waits on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DependencyKind {
    /// The successor starts when the predecessor finishes; the default elbow.
    #[default]
    FinishToStart,
    /// Both start together, so the elbow leaves the predecessor's left edge.
    StartToStart,
    /// Both finish together, so the elbow enters the successor's right edge.
    FinishToFinish,
    /// The successor finishes when the predecessor starts, so the elbow leaves the
    /// predecessor's left edge and enters the successor's right edge.
    StartToFinish,
}

use core::cell::{Ref, RefCell};

/// The distance from an edge at which a drag starts advancing the viewport.
const DRAG_EDGE_BAND: i32 = 24;

/// One typed dependency edge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GanttDependency {
    /// The predecessor's task id.
    pub id: String,
    /// The relationship kind.
    pub kind: DependencyKind,
}

impl DependencyKind {
    /// The token this kind is published as in a `tasks` record (B26.09).
    pub const fn token(self) -> &'static str {
        match self {
            Self::FinishToStart => "fts",
            Self::StartToStart => "sts",
            Self::FinishToFinish => "ftf",
            Self::StartToFinish => "stf",
        }
    }

    /// Parses a published token; `None` for an unknown spelling.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "fts" => Some(Self::FinishToStart),
            "sts" => Some(Self::StartToStart),
            "ftf" => Some(Self::FinishToFinish),
            "stf" => Some(Self::StartToFinish),
            _ => None,
        }
    }
}

/// The row shape of the `tasks` property (`BLUE26 B26.09`).
///
/// A task is one flat record. `dependencies` is the typed edge list rendered as
/// `"<predecessor_id>:<fts|sts|ftf|stf>"` tokens: a record field cannot hold a nested structure
/// (a `Records` field value is refused, see `records.rs`), so the relationship kind travels in
/// the token instead. A token with **no** `:kind` suffix is a finish-to-start edge — the meaning a
/// plain [`GanttTask::depends_on`] id has. Because the split is on the last colon, a task id must
/// not itself end in `":fts"`, `":sts"`, `":ftf"` or `":stf"`.
pub const GANTT_TASK_SCHEMA: rust_widgets::widget::capability::RecordSchema =
    rust_widgets::widget::capability::RecordSchema {
        fields: &[
            rust_widgets::widget::capability::RecordField::required(
                "id",
                rust_widgets::widget::capability::PropertyValueKind::String,
            ),
            rust_widgets::widget::capability::RecordField::required(
                "label",
                rust_widgets::widget::capability::PropertyValueKind::String,
            ),
            rust_widgets::widget::capability::RecordField::required(
                "start",
                rust_widgets::widget::capability::PropertyValueKind::Int,
            ),
            rust_widgets::widget::capability::RecordField::required(
                "end",
                rust_widgets::widget::capability::PropertyValueKind::Int,
            ),
            rust_widgets::widget::capability::RecordField::optional(
                "progress",
                rust_widgets::widget::capability::PropertyValueKind::UInt,
            ),
            rust_widgets::widget::capability::RecordField::optional(
                "milestone",
                rust_widgets::widget::capability::PropertyValueKind::Bool,
            ),
            rust_widgets::widget::capability::RecordField::optional(
                "dependencies",
                rust_widgets::widget::capability::PropertyValueKind::StringList,
            ),
        ],
        id_field: "id",
        ids_unique: true,
        ids_required: true,
    };

/// One row of [`GANTT_TASK_SCHEMA`].
///
/// Both dependency spellings are written as tokens: a `depends_on` id is a finish-to-start edge,
/// which is exactly what `":fts"` says, so the round trip through the property does not depend on
/// which spelling the caller used.
fn gantt_task_record(task: &GanttTask) -> rust_widgets::widget::capability::RecordValue {
    let mut dependencies: Vec<String> = task
        .depends_on
        .iter()
        .map(|id| map_dependency_token(id, DependencyKind::FinishToStart))
        .collect();
    dependencies
        .extend(task.dependencies.iter().map(|edge| map_dependency_token(&edge.id, edge.kind)));
    let mut record = rust_widgets::widget::capability::RecordValue::new()
        .with("id", CapabilityValue::String(task.id.clone()))
        .with("label", CapabilityValue::String(task.label.clone()))
        .with("start", CapabilityValue::Int(task.start))
        .with("end", CapabilityValue::Int(task.end))
        .with("progress", CapabilityValue::UInt(u64::from(task.progress)))
        .with("milestone", CapabilityValue::Bool(task.milestone));
    if !dependencies.is_empty() {
        record = record.with(
            "dependencies",
            CapabilityValue::Tuple(dependencies.into_iter().map(CapabilityValue::String).collect()),
        );
    }
    record
}

/// Formats one dependency as the `<id>:<kind>` token [`GANTT_TASK_SCHEMA`] declares.
fn map_dependency_token(id: &str, kind: DependencyKind) -> String {
    rust_widgets::compat::format!("{id}:{}", kind.token())
}

/// Rebuilds one [`GanttTask`] from a row of [`GANTT_TASK_SCHEMA`].
fn gantt_task_from_record(
    record: &rust_widgets::widget::capability::RecordValue,
) -> Result<GanttTask, CapabilityAccessError> {
    let text = |name: &str| match record.get(name) {
        Some(CapabilityValue::String(value)) => Ok(value.clone()),
        _ => Err(CapabilityAccessError::TypeMismatch),
    };
    let integer = |name: &str| match record.get(name) {
        Some(CapabilityValue::Int(value)) => Ok(*value),
        _ => Err(CapabilityAccessError::TypeMismatch),
    };
    let progress = match record.get("progress") {
        None | Some(CapabilityValue::Null) => 0,
        Some(CapabilityValue::UInt(value)) => {
            u8::try_from(*value).map_err(|_| CapabilityAccessError::TypeMismatch)?
        }
        Some(_) => return Err(CapabilityAccessError::TypeMismatch),
    };
    let milestone = match record.get("milestone") {
        None | Some(CapabilityValue::Null) => false,
        Some(CapabilityValue::Bool(value)) => *value,
        Some(_) => return Err(CapabilityAccessError::TypeMismatch),
    };
    let mut task = if milestone {
        GanttTask::milestone(text("id")?, text("label")?, integer("start")?)
    } else {
        GanttTask::new(text("id")?, text("label")?, integer("start")?, integer("end")?, progress)
    };
    match record.get("dependencies") {
        None | Some(CapabilityValue::Null) => {}
        Some(CapabilityValue::Tuple(values)) => {
            for value in values {
                let token = match value {
                    CapabilityValue::String(token) => token,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                let (id, kind) = match token.rsplit_once(':') {
                    Some((id, suffix)) => match DependencyKind::from_token(suffix) {
                        Some(kind) => (id, kind),
                        // Not a relationship suffix, so the whole token is the id.
                        None => (token.as_str(), DependencyKind::FinishToStart),
                    },
                    None => (token.as_str(), DependencyKind::FinishToStart),
                };
                task.dependencies.push(GanttDependency { id: id.to_string(), kind });
            }
        }
        Some(_) => return Err(CapabilityAccessError::TypeMismatch),
    }
    Ok(task)
}

/// Basic gantt widget with selectable task rows and zoomable viewport.
pub struct GanttWidget {
    base: BaseWidget,
    tasks: Vec<GanttTask>,
    selected_index: Option<usize>,
    viewport_start: i64,
    viewport_end: i64,
    row_height: u32,
    /// The axis position to mark as "now", if any.
    ///
    /// A gantt is read against the present: the whole question it answers is "where are we against
    /// the plan", and the answer is invisible without this line. `Option` because the axis unit is
    /// the caller's (days since epoch, sprint numbers, …) — the widget cannot invent "now" on an
    /// axis it cannot interpret, so it draws the line only when told where now is.
    today: Option<i64>,
    /// Rows scrolled out of view at the top.
    scroll_offset: usize,
    /// Whether the time axis header is drawn.
    show_time_axis: bool,
    /// The number of ticks on that axis.
    time_axis_ticks: u32,
    /// Whether the critical path is highlighted.
    show_critical_path: bool,
    /// Whether the caller-supplied "now" line is drawn.
    show_today: bool,
    /// Task id to index, so a dependency is resolved in constant time.
    id_index: HashMap<String, usize>,
    /// The critical-path indices for the current tasks and edges, or `None` when stale.
    ///
    /// The path is a topology walk; a still frame ran it again for the same schedule.
    critical_cache: RefCell<Option<Vec<usize>>>,
    /// The task row under the pointer, when no drag is in progress.
    hovered_task: Option<usize>,
    /// Bumped whenever a task's label, start or end changes; keys the hover read-out (VP-002).
    tasks_revision: u64,
    /// The cached hover read-out, so an unchanged hover pays no formatting or measurement.
    readout_cache: RefCell<Option<GanttReadoutCache>>,
    /// Direct children per parent id, rebuilt when the hierarchy changes.
    ///
    /// Roll-up used to scan every task and walk each candidate's parent chain for every painted
    /// row. The index makes a leaf an O(1) `None` and an aggregate cost only its own subtree.
    children_cache: RefCell<Option<HashMap<String, Vec<usize>>>>,
    /// Ancestor depth per task index, rebuilt whenever the hierarchy changes.
    task_depth_cache: RefCell<Option<Vec<usize>>>,
    /// Reused visited marks and stack for [`Self::task_rollup`].
    rollup_scratch: RefCell<GanttRollupScratch>,
    /// The pointer position that produced [`Self::hovered_task`], for the read-out anchor.
    hover_position: Point,
    /// Whether [`Self::hover_position`] names a real pointer position.
    ///
    /// A fresh control has no pointer, and anchoring a wheel zoom at the origin would move a
    /// chart the reader never pointed at.
    pointer_known: bool,
    /// A timeline pan in progress.
    pan: Option<GanttPan>,
    /// Child task id to parent task id, forming the task hierarchy.
    ///
    /// Empty is the flat schedule every caller had before the hierarchy existed: without a
    /// parent, a task is a root and is painted exactly as it always was.
    task_parents: HashMap<String, String>,
    /// Whether the hover read-out bubble is painted.
    show_hover_readout: bool,
    /// A drag in progress.
    drag: Option<GanttDrag>,
    /// The date axis painted in the header. Its range always mirrors the viewport.
    axis: TimelineAxis,
    /// The editable list of dependency edges.
    dependency_editor: DependencyEditor,
    /// Whether the dependency editor is painted over the right edge of the plot.
    show_dependency_editor: bool,
    /// Emitted when a task selected. Payload is task id.
    pub task_selected: Signal1<String>,
    /// Emitted when a task's dates change through a drag. Payload is task id.
    pub task_rescheduled: Signal1<String>,
    /// Emitted when a resize (or progress) drag starts. Payload is task id.
    pub task_resize_started: Signal1<String>,
    /// Emitted when a resize (or progress) drag ends. Payload is task id.
    pub task_resize_finished: Signal1<String>,
    /// Emitted when the visible axis range changes.
    pub viewport_changed: Signal1<(i64, i64)>,
    /// Emitted when a dependency edge is added through this widget.
    pub dependency_added: Signal1<Dependency>,
    /// Emitted when a dependency edge is removed through this widget.
    pub dependency_removed: Signal1<Dependency>,
    /// Emitted with the edge a press selected in the mounted editor.
    pub link_selected: Signal1<Dependency>,
    /// Emitted when the task under the pointer changes, with its index (or `None` on exit).
    pub task_hovered: Signal1<Option<usize>>,
    /// Emitted with the new row height whenever [`Self::set_row_height`] changes it.
    ///
    /// A task-list companion binds its rows to this chart, so it has to follow the lane
    /// height; without the report it would only learn the height once, at attach time.
    pub row_height_changed: Signal1<u32>,
    /// Emitted with the new absolute scroll offset whenever the visible rows shift.
    ///
    /// The offset is a row index, which is exactly what a companion list mirrors. Every
    /// scroll path (`scroll_by`, wheel, keyboard and drag autoscroll) goes through
    /// [`Self::set_scroll_offset`], so one emission point covers them all.
    pub scroll_changed: Signal1<usize>,
}

impl GanttWidget {
    /// Creates empty gantt.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Chart, geometry, "GanttWidget"),
            tasks: Vec::new(),
            selected_index: None,
            viewport_start: 0,
            viewport_end: 100,
            row_height: 24,
            // No "now" until the caller says where it is: the axis unit is theirs.
            today: None,
            scroll_offset: 0,
            show_time_axis: false,
            time_axis_ticks: 4,
            show_critical_path: false,
            show_today: true,
            id_index: HashMap::new(),
            critical_cache: RefCell::new(None),
            hovered_task: None,
            tasks_revision: 0,
            readout_cache: RefCell::new(None),
            children_cache: RefCell::new(None),
            task_depth_cache: RefCell::new(None),
            rollup_scratch: RefCell::new(GanttRollupScratch::new()),
            hover_position: Point::new(0, 0),
            pointer_known: false,
            pan: None,
            task_parents: HashMap::new(),
            show_hover_readout: true,
            drag: None,
            axis: TimelineAxis::new(Rect::new(0, 0, 0, 0)),
            dependency_editor: DependencyEditor::new(Rect::new(0, 0, 0, 0)),
            show_dependency_editor: false,
            task_selected: Signal1::new(),
            task_rescheduled: Signal1::new(),
            task_resize_started: Signal1::new(),
            task_resize_finished: Signal1::new(),
            viewport_changed: Signal1::new(),
            dependency_added: Signal1::new(),
            dependency_removed: Signal1::new(),
            link_selected: Signal1::new(),
            task_hovered: Signal1::new(),
            row_height_changed: Signal1::new(),
            scroll_changed: Signal1::new(),
        }
    }

    /// The date axis painted in the header.
    pub fn timeline_axis(&self) -> &TimelineAxis {
        &self.axis
    }

    /// The date axis, for a host that changes its format or tick density.
    ///
    /// The axis is mounted inside this chart, so its `range` mirrors [`Self::viewport`] and is
    /// re-applied on every layout and paint. A range or `zoom_level` written through this handle is
    /// therefore transient: it survives only until the next `Self::layout_companions`. Change the
    /// viewport through [`Self::set_viewport`] / [`Self::zoom`] instead of the axis itself.
    pub fn timeline_axis_mut(&mut self) -> &mut TimelineAxis {
        &mut self.axis
    }

    /// The editable dependency list.
    pub fn dependency_editor(&self) -> &DependencyEditor {
        &self.dependency_editor
    }

    /// The editable dependency list, for a host that wants its own selection policy.
    pub fn dependency_editor_mut(&mut self) -> &mut DependencyEditor {
        &mut self.dependency_editor
    }

    /// Whether the dependency editor is painted.
    pub fn show_dependency_editor(&self) -> bool {
        self.show_dependency_editor
    }

    /// Shows or hides the dependency editor.
    pub fn set_show_dependency_editor(&mut self, show: bool) {
        if self.show_dependency_editor == show {
            return;
        }
        self.show_dependency_editor = show;
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Adds an edge and re-emits `dependency_added`.
    ///
    /// Returns `false` for a self-edge or a duplicate, matching the editor's own rule: an edge that
    /// would be discarded must not leave the widget reporting an addition it did not make.
    pub fn add_dependency(
        &mut self,
        predecessor: impl Into<String>,
        successor: impl Into<String>,
    ) -> bool {
        let dependency = Dependency::new(predecessor, successor);
        if !self.dependency_editor.add_dependency(dependency.clone()) {
            return false;
        }
        // The task model is what the arrows and the critical path read; the editor alone was a
        // second schedule the chart never drew. A successor that is not on the chart yet leaves
        // the model untouched, so an editor-only edge is still accepted exactly as before.
        self.sync_tasks_from_dependencies();
        self.dependency_added.emit(dependency);
        true
    }

    /// Removes the first matching edge and re-emits `dependency_removed`.
    pub fn remove_dependency(
        &mut self,
        predecessor: impl Into<String>,
        successor: impl Into<String>,
    ) -> bool {
        let dependency = Dependency::new(predecessor, successor);
        if !self.dependency_editor.remove_dependency(&dependency) {
            return false;
        }
        self.sync_tasks_from_dependencies();
        self.dependency_removed.emit(dependency);
        true
    }

    /// Replaces the editable edge list without re-emitting additions.
    pub fn set_dependencies(&mut self, dependencies: Vec<Dependency>) {
        self.dependency_editor.set_dependencies(dependencies);
        self.sync_tasks_from_dependencies();
    }

    /// Rebuilds the editor's edges from the tasks' two dependency spellings.
    ///
    /// Both `depends_on` and `dependencies` contribute, matching the arrow paint and the critical
    /// path, so the editor lists the same schedule the chart draws.
    pub fn sync_dependencies_from_tasks(&mut self) {
        let mut edges: Vec<Dependency> = Vec::new();
        for task in &self.tasks {
            for predecessor in &task.depends_on {
                edges.push(Dependency::new(predecessor.clone(), task.id.clone()));
            }
            for dependency in &task.dependencies {
                // The typed edge's relationship kind travels with it: the editor used to receive
                // the ids only, so a start-to-start link was re-read as finish-to-start.
                edges.push(Dependency::with_kind(
                    dependency.id.clone(),
                    task.id.clone(),
                    dependency.kind,
                ));
            }
        }
        // An edge whose successor is not on the chart is editor-only: `add_dependency` accepts it
        // and reports it, so replacing the whole list from the tasks would make the edge the host
        // was just told about vanish as soon as any task was added.
        let known: Vec<String> = self.tasks.iter().map(|task| task.id.clone()).collect();
        let existing: Vec<Dependency> = self.dependency_editor.dependencies().to_vec();
        for edge in existing {
            if known.contains(&edge.successor) {
                continue;
            }
            let duplicate = edges.iter().any(|candidate| {
                candidate.predecessor == edge.predecessor
                    && candidate.successor == edge.successor
                    && candidate.kind == edge.kind
            });
            if !duplicate {
                edges.push(edge);
            }
        }
        self.dependency_editor.set_dependencies(edges);
        self.invalidate_critical_path();
        self.base.request_redraw();
    }

    /// Rebuilds each task's typed dependency list from the mounted editor.
    ///
    /// This is the other direction of [`Self::sync_dependencies_from_tasks`]. Together they make
    /// the editor's relationship kinds survive a round trip instead of being lost at one end.
    pub fn sync_tasks_from_dependencies(&mut self) {
        // Both spellings are rebuilt: an edge the editor dropped has to leave the task too, and a
        // finish-to-start edge keeps its untyped spelling so a reader of `depends_on` still sees it.
        // Leaving `depends_on` untouched used to resurrect every removed untyped edge in the arrow
        // paint and the critical path.
        for task in &mut self.tasks {
            task.depends_on.clear();
            task.dependencies.clear();
        }
        let edges = self.dependency_editor.dependencies().to_vec();
        for edge in edges {
            if let Some(index) = self.id_index.get(&edge.successor).copied() {
                if let Some(task) = self.tasks.get_mut(index) {
                    if edge.kind == DependencyKind::FinishToStart {
                        task.depends_on.push(edge.predecessor);
                    } else {
                        task.dependencies
                            .push(GanttDependency { id: edge.predecessor, kind: edge.kind });
                    }
                }
            }
        }
        self.invalidate_critical_path();
        self.base.request_redraw();
    }

    /// Marks the cached critical path stale.
    fn invalidate_critical_path(&mut self) {
        *self.critical_cache.borrow_mut() = None;
    }

    /// The dependency row under `pos`, when the mounted editor is showing.
    pub fn dependency_at(&self, pos: Point) -> Option<Dependency> {
        if !self.show_dependency_editor {
            return None;
        }
        let index = self.dependency_editor.hit_link(pos)?;
        self.dependency_editor.dependencies().get(index).cloned()
    }

    /// The rectangle the date axis occupies, widened so its own track matches the task track.
    ///
    /// `TimelineAxis` pads its track by its own constant; growing its box by the same amount on
    /// both sides makes `date_to_pixel` and `pixel_to_date` agree with the bars' `project_x`.
    fn axis_rect(&self) -> Rect {
        let rect = self.geometry();
        let (track_x, track_w) = self.track_geometry();
        const AXIS_PADDING: i32 = 8;
        Rect::new(
            track_x - AXIS_PADDING,
            rect.y,
            track_w + 2 * AXIS_PADDING as u32,
            self.axis_height().max(1) as u32,
        )
    }

    /// The rectangle the dependency editor occupies, when it is shown.
    fn dependency_editor_rect(&self) -> Rect {
        let rect = self.geometry();
        let width = 220.min(rect.width);
        Rect::new(
            rect.x + rect.width as i32 - width as i32,
            rect.y + self.axis_height(),
            width,
            rect.height.saturating_sub(self.axis_height().max(0) as u32),
        )
    }

    /// Places the axis and editor and keeps the axis range on the viewport.
    fn layout_companions(&mut self) {
        let axis_rect = self.axis_rect();
        if self.axis.base().geometry() != axis_rect {
            self.axis.base_mut().set_geometry(axis_rect);
        }
        self.axis.set_range(self.viewport_start, self.viewport_end);
        self.axis.set_tick_density(self.time_axis_ticks);
        if self.show_dependency_editor {
            let editor_rect = self.dependency_editor_rect();
            if self.dependency_editor.base().geometry() != editor_rect {
                self.dependency_editor.base_mut().set_geometry(editor_rect);
            }
        }
    }

    /// Shows or hides the time axis header.
    ///
    /// The header is opt-in because it shifts the lanes down by its own height; a schedule that
    /// sits in a fixed-height card keeps its previous pixel layout until it asks for the axis.
    pub fn set_show_time_axis(&mut self, show: bool) {
        if self.show_time_axis == show {
            return;
        }
        self.show_time_axis = show;
        // The header takes a band away from the lanes, so a scroll offset that no longer names a
        // visible row has to come back into range instead of leaving a blank plot.
        self.set_scroll_offset(self.scroll_offset);
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Returns whether the time axis header is shown.
    pub fn show_time_axis(&self) -> bool {
        self.show_time_axis
    }

    /// Sets the number of time-axis ticks.
    pub fn set_time_axis_ticks(&mut self, ticks: u32) {
        let ticks = ticks.clamp(2, 12);
        if self.time_axis_ticks == ticks {
            return;
        }
        self.time_axis_ticks = ticks;
        self.base.request_redraw();
    }

    /// Returns the number of time-axis ticks.
    pub fn time_axis_ticks(&self) -> u32 {
        self.time_axis_ticks
    }

    /// Sets the row height in pixels (floored at 8).
    pub fn set_row_height(&mut self, row_height: u32) {
        let row_height = row_height.max(8);
        if self.row_height == row_height {
            return;
        }
        self.row_height = row_height;
        self.set_scroll_offset(self.scroll_offset);
        // The offset may already have been at its maximum, so `set_scroll_offset` returns early; the
        // row under a stationary pointer still moved.
        self.refresh_hover_for_pointer();
        self.row_height_changed.emit(row_height);
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Returns the row height in pixels.
    pub fn row_height(&self) -> u32 {
        self.row_height
    }

    /// Whether the critical path is highlighted.
    pub fn show_critical_path(&self) -> bool {
        self.show_critical_path
    }

    /// Enables highlighting of the longest dependency chain.
    pub fn set_show_critical_path(&mut self, show: bool) {
        if self.show_critical_path == show {
            return;
        }
        self.show_critical_path = show;
        self.base.request_redraw();
    }

    /// Whether the "now" line is drawn when a position is set.
    pub fn show_today(&self) -> bool {
        self.show_today
    }

    /// Shows or hides the "now" line without discarding its position.
    pub fn set_show_today(&mut self, show: bool) {
        if self.show_today == show {
            return;
        }
        self.show_today = show;
        self.base.request_redraw();
    }

    /// The task ids on the longest dependency chain, in schedule order.
    ///
    /// A schedule's critical path is the chain of dependent tasks with the largest total duration:
    /// every day it slips, the whole project slips by one. The chain is computed over the typed and
    /// untyped dependency lists together, so both spellings contribute. Cyclic dependencies have no
    /// longest chain; the nodes reachable from a cycle are omitted rather than reported as critical,
    /// because a cycle is a caller error and inventing a path through it would hide that.
    pub fn critical_path(&self) -> Vec<String> {
        self.critical_path_indices()
            .into_iter()
            .filter_map(|index| self.tasks.get(index).map(|task| task.id.clone()))
            .collect()
    }

    /// The task indices on the critical path.
    ///
    /// The answer is a pure function of the tasks and their edges, so it is computed once and
    /// cached until one of those changes; a still frame used to re-run the topology walk.
    fn critical_path_indices(&self) -> Vec<usize> {
        // The owned copy is what the public contract returns; the paint path borrows instead.
        self.critical_path_indices_ref().to_vec()
    }

    /// The cached critical-path indices, computed on a miss.
    ///
    /// The paint path needs every index but owns none of them, so borrowing the cached
    /// vector keeps a still frame from cloning the list on each paint.
    fn critical_path_indices_ref(&self) -> Ref<'_, [usize]> {
        if self.critical_cache.borrow().is_none() {
            let computed = self.compute_critical_path();
            *self.critical_cache.borrow_mut() = Some(computed);
        }
        Ref::map(self.critical_cache.borrow(), |slot| {
            slot.as_ref().map_or(&[][..], |cached| cached.as_slice())
        })
    }

    /// Computes the critical path from scratch.
    fn compute_critical_path(&self) -> Vec<usize> {
        let count = self.tasks.len();
        if count == 0 {
            return Vec::new();
        }
        let duration = |index: usize| -> i64 {
            self.tasks.get(index).map_or(0, |task| task.end.saturating_sub(task.start).max(0))
        };
        // Kahn's topological order. `edges[pred]` lists the successors that wait on it.
        let mut edges: Vec<Vec<usize>> = vec![Vec::new(); count];
        let mut indegree = vec![0usize; count];
        for (successor, indegree_slot) in indegree.iter_mut().enumerate() {
            for predecessor in self.predecessor_indices(successor) {
                edges[predecessor].push(successor);
                *indegree_slot += 1;
            }
        }
        let mut queue: Vec<usize> = (0..count).filter(|index| indegree[*index] == 0).collect();
        let mut order = Vec::with_capacity(count);
        let mut cursor = 0usize;
        while cursor < queue.len() {
            let node = queue[cursor];
            cursor += 1;
            order.push(node);
            for successor in &edges[node] {
                indegree[*successor] -= 1;
                if indegree[*successor] == 0 {
                    queue.push(*successor);
                }
            }
        }
        // `finish[i]` is the longest chain that **ends** at `i`; `previous[i]` is the predecessor
        // that chain came through, which is what makes the answer a path rather than a number.
        let mut finish = vec![0i64; count];
        let mut previous: Vec<Option<usize>> = vec![None; count];
        let mut ordered = vec![false; count];
        for node in order {
            ordered[node] = true;
            let candidate = finish[node].saturating_add(duration(node));
            for successor in &edges[node] {
                if candidate > finish[*successor] {
                    finish[*successor] = candidate;
                    previous[*successor] = Some(node);
                } else if previous[*successor].is_none() && candidate == finish[*successor] {
                    // A milestone predecessor adds no duration, so its edge only ever ties. Without
                    // recording it a connected all-milestone chain reported no critical path, and
                    // a milestone gating a real task was dropped from the chain.
                    previous[*successor] = Some(node);
                }
            }
        }
        // Only nodes that reached a topological position can be on a chain. A node inside a cycle
        // never did, and reporting it as "critical" would invent a path through a schedule error.
        // Among equal-length chains prefer one that has a predecessor, so an isolated zero-length
        // node cannot hide a connected chain.
        let Some(end) = (0..count).filter(|index| ordered[*index]).max_by_key(|index| {
            (finish[*index].saturating_add(duration(*index)), previous[*index].is_some(), *index)
        }) else {
            return Vec::new();
        };
        if duration(end) == 0 && edges.iter().all(Vec::is_empty) {
            // Every task is a zero-length isolated node: there is no chain to mark, and naming an
            // arbitrary one would be a claim the data does not support.
            return Vec::new();
        }
        let mut path = Vec::new();
        let mut node = Some(end);
        while let Some(index) = node {
            path.push(index);
            node = previous[index];
        }
        path.reverse();
        path
    }

    /// The indices of `index`'s predecessors, from both dependency spellings.
    fn predecessor_indices(&self, index: usize) -> Vec<usize> {
        let Some(task) = self.tasks.get(index) else {
            return Vec::new();
        };
        let mut out: Vec<usize> = Vec::new();
        let ids =
            task.depends_on.iter().chain(task.dependencies.iter().map(|dependency| &dependency.id));
        for id in ids {
            if let Some(found) = self.id_index.get(id).copied() {
                if found != index && !out.contains(&found) {
                    out.push(found);
                }
            }
        }
        out
    }

    /// The header height the time axis reserves.
    fn axis_height(&self) -> i32 {
        if self.show_time_axis {
            18
        } else {
            0
        }
    }

    /// The lane rectangle for a task row.
    fn lane_rect(&self, visible_row: usize) -> Rect {
        let rect = self.geometry();
        Rect::new(
            rect.x,
            rect.y + self.axis_height() + visible_row as i32 * self.row_height as i32,
            rect.width,
            self.row_height,
        )
    }

    /// How many task lanes fit under the axis.
    fn visible_row_count(&self) -> usize {
        let height = self.geometry().height.saturating_sub(self.axis_height().max(0) as u32);
        (height / self.row_height.max(1)) as usize
    }

    /// Returns how many rows are scrolled out of view.
    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    /// Scrolls the task lanes by `delta`.
    pub fn scroll_by(&mut self, delta: isize) {
        let max = self.tasks.len().saturating_sub(self.visible_row_count());
        let next = (self.scroll_offset as isize + delta).clamp(0, max as isize) as usize;
        self.set_scroll_offset(next);
    }

    /// Scrolls so `offset` rows are hidden above the viewport, clamped to the task list.
    ///
    /// [`Self::scroll_by`] is relative; a companion that mirrors this chart's rows needs an
    /// absolute position to adopt at attach time and to follow after a jump. Both paths share
    /// this clamp and this one emission point, so they can never disagree about the offset.
    pub fn set_scroll_offset(&mut self, offset: usize) {
        let max = self.tasks.len().saturating_sub(self.visible_row_count());
        let next = offset.min(max);
        if self.scroll_offset == next {
            return;
        }
        self.scroll_offset = next;
        self.scroll_changed.emit(next);
        // The rows moved under a stationary pointer, so the hover is re-resolved instead of
        // continuing to name the row that used to be there.
        self.refresh_hover_for_pointer();
        self.base.request_redraw();
    }

    /// Re-resolves the hovered row against the current list, scroll offset and row height.
    ///
    /// Scrolling and row-height changes move the rows under a pointer that has not moved. The
    /// latch used to keep naming the previous row, so the read-out painted a task the pointer had
    /// left and `task_hovered` never reported the change.
    fn refresh_hover_for_pointer(&mut self) {
        if self.drag.is_some() || !self.pointer_known {
            return;
        }
        let hovered = self.row_at(self.hover_position);
        if hovered != self.hovered_task {
            self.hovered_task = hovered;
            self.task_hovered.emit(hovered);
            self.base.request_redraw();
        }
    }

    /// Whether the hover read-out bubble is painted.
    pub fn show_hover_readout(&self) -> bool {
        self.show_hover_readout
    }

    /// Shows or hides the hover read-out bubble.
    pub fn set_show_hover_readout(&mut self, show: bool) {
        if self.show_hover_readout == show {
            return;
        }
        self.show_hover_readout = show;
        self.base.request_redraw();
    }

    /// Advances the viewport while a dragged bar is held near an edge.
    ///
    /// The time axis moves by a twentieth of its own span per pointer move, which is slow enough
    /// to aim and fast enough to cross a long schedule; the row bands move one row. Both go
    /// through the same clamped entry points the wheel and the keyboard use.
    fn autoscroll_drag(&mut self, pos: Point) {
        if self.drag.is_none() {
            return;
        }
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let band = DRAG_EDGE_BAND;
        let span = self.viewport_end.saturating_sub(self.viewport_start).max(1);
        let step = (span / 20).max(1);
        if pos.x < rect.x + band {
            // Translate both endpoints. Clamping only the start while adding the span to the end
            // widened the window on every move once the viewport reached 0, so holding the pointer
            // at the left edge zoomed the schedule out instead of panning it.
            let start = self.viewport_start.saturating_sub(step);
            self.set_viewport(start, start.saturating_add(span));
        } else if pos.x > rect.x + rect.width as i32 - band {
            // Mirror the left branch: advancing both endpoints independently saturated the end at
            // `i64::MAX` while the start kept moving, shrinking the window on every move.
            let start = self.viewport_start.saturating_add(step);
            self.set_viewport(start, start.saturating_add(span));
        }
        if pos.y < rect.y + band {
            self.scroll_by(-1);
        } else if pos.y > rect.y + rect.height as i32 - band {
            self.scroll_by(1);
        }
    }

    /// Maps a pointer x to an axis position.
    ///
    /// The mounted [`TimelineAxis`] owns the mapping, so a drag cannot disagree with the labels
    /// above it; `Self::layout_companions` keeps the axis range on the viewport.
    fn axis_value_at(&self, x: i32) -> i64 {
        self.axis.pixel_to_date(x)
    }

    /// The time track's left edge and width.
    ///
    /// One derivation shared by the press hit test and the progress drag: the two used to respell
    /// `CHART_LABEL_GUTTER`/`CHART_TRACK_MARGIN` and could drift apart.
    fn track_geometry(&self) -> (i32, u32) {
        let rect = self.geometry();
        (
            rect.x + dimensions::CHART_LABEL_GUTTER,
            rect.width
                .saturating_sub(
                    dimensions::CHART_LABEL_GUTTER as u32 + dimensions::CHART_TRACK_MARGIN as u32,
                )
                .max(1),
        )
    }

    /// Starts a bar drag when `pos` lands on a task's bar or milestone.
    ///
    /// Returns whether a drag began. A press on the label column selects the row; a press on the
    /// **empty plot** of a lane neither selects nor drags, so the caller's timeline pan does not
    /// also fire `task_selected`. Only a press that actually reaches the bar or diamond selects and
    /// starts the gesture.
    fn begin_bar_drag(&mut self, pos: Point) -> bool {
        let Some(index) = self.row_at(pos) else {
            return false;
        };
        let Some(task) = self.tasks.get(index) else {
            return false;
        };
        let (start, end, milestone, id) = (task.start, task.end, task.milestone, task.id.clone());
        let (track_x, track_w) = self.track_geometry();
        // The label column is a selection target, not a drag or pan surface: it sits outside the
        // track, so no pan starts from it either.
        if pos.x < track_x {
            let _ = self.select_index(index);
            return false;
        }
        let x0 = self.project_x(start, track_x, track_w);
        let x1 = self.project_x(end, track_x, track_w).max(x0 + 2);
        let lane_y = self.lane_rect(index - self.scroll_offset).y;
        let bar_top = lane_y + 5;
        let bar_bottom = lane_y + self.row_height as i32 - 5;
        let kind = if milestone {
            // A milestone is a diamond, not a bar, so only the diamond itself is grabbable.
            // It used to be undraggable at all, which left the one point-shaped mark on the
            // chart as the only thing a user could not move.
            let half = (self.row_height.saturating_sub(10) / 2) as i32;
            // The diamond is painted from `cy - half` to `cy + half`; testing only x made the
            // lane's margins above and below it start a drag on the milestone.
            let cy = lane_y + 5 + half;
            if (pos.x - x0).abs() > half + 2 || pos.y < cy - half || pos.y > cy + half {
                return false;
            }
            GanttDragKind::Move
        } else {
            if pos.x < x0 || pos.x > x1 || pos.y < bar_top || pos.y > bar_bottom {
                return false;
            }
            // The edges resize, the bottom strip sets progress, and the rest moves the bar.
            // Before this the whole bar moved regardless of where it was grabbed, so a
            // schedule could not be adjusted without editing the task list.
            if pos.x <= x0 + RESIZE_HANDLE {
                GanttDragKind::ResizeStart
            } else if pos.x >= x1 - RESIZE_HANDLE {
                GanttDragKind::ResizeEnd
            } else if pos.y >= bar_bottom - PROGRESS_STRIP {
                GanttDragKind::Progress
            } else {
                GanttDragKind::Move
            }
        };
        // The gesture reached a mark, so the row is now the selected one.
        let _ = self.select_index(index);
        self.drag = Some(GanttDrag {
            task: index,
            origin_value: self.axis_value_at(pos.x),
            start,
            end,
            kind,
        });
        if kind == GanttDragKind::Progress {
            self.set_progress_from_pointer(index, start, end, pos.x);
        }
        if kind != GanttDragKind::Move {
            self.task_resize_started.emit(id);
        }
        true
    }

    /// Sets `index`'s progress from the pointer's x over the bar `start..end`.
    ///
    /// Shared by the press and the move so that a press inside the progress strip immediately
    /// applies the value the user pointed at, instead of waiting for a move that may never come (a
    /// click alone used to leave the old percentage in place).
    fn set_progress_from_pointer(&mut self, index: usize, start: i64, end: i64, x: i32) {
        let (track_x, track_w) = self.track_geometry();
        let x0 = self.project_x(start, track_x, track_w);
        let x1 = self.project_x(end, track_x, track_w).max(x0 + 2);
        let ratio = ((x as i64 - i64::from(x0)) as f32 / (x1 - x0) as f32).clamp(0.0, 1.0);
        if let Some(task) = self.tasks.get_mut(index) {
            let progress = (ratio * 100.0).round() as u8;
            if task.progress != progress {
                task.progress = progress;
                self.base.request_redraw();
            }
        }
    }

    /// Commits the drag in progress and reports what it changed.
    fn finish_drag(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let Some(task) = self.tasks.get(drag.task) else {
            self.base.request_redraw();
            return;
        };
        // The task's fields are read before the cache is invalidated: holding the borrow across a
        // `&mut self` call is what a cache write is.
        let (start, end, id) = (task.start, task.end, task.id.clone());
        self.tasks_revision = self.tasks_revision.wrapping_add(1);
        self.invalidate_critical_path();
        if start != drag.start || end != drag.end {
            self.task_rescheduled.emit(id.clone());
        }
        if drag.kind != GanttDragKind::Move {
            self.task_resize_finished.emit(id);
        }
        self.base.request_redraw();
    }

    /// Sets tasks.
    pub fn set_tasks(&mut self, tasks: Vec<GanttTask>) {
        // The old list's drag is closed before it is replaced: a resize/progress gesture reports
        // both ends, and a host that opened a group on the start would otherwise never see the
        // finish.
        let abandoned_resize = self.drag.take().and_then(|drag| {
            (drag.kind != GanttDragKind::Move)
                .then(|| self.tasks.get(drag.task).map(|task| task.id.clone()))
                .flatten()
        });
        self.tasks = tasks;
        self.tasks_revision = self.tasks_revision.wrapping_add(1);
        self.invalidate_critical_path();
        self.rebuild_task_index();
        self.selected_index = None;
        if let Some(id) = abandoned_resize {
            self.task_resize_finished.emit(id);
        }
        // The hover named a row of the old list; exiting it keeps the read-out and the published
        // hover event from reporting a task the pointer never entered.
        if self.hovered_task.take().is_some() {
            self.task_hovered.emit(None);
        }
        // The dependency editor shows the schedule the chart draws, not the one it replaced. This
        // used to live only in the `tasks` property write, so calling `set_tasks` directly left the
        // editor describing the previous list.
        self.sync_dependencies_from_tasks();
        // A whole-schedule assignment fits the view to the schedule. Incremental `add_task` /
        // `update_task` deliberately do not, so a reader's zoom and pan survive edits.
        self.recompute_viewport();
        self.set_scroll_offset(self.scroll_offset);
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Rebuilds the id lookup and drops hierarchy edges whose rows are gone.
    ///
    /// The map is rebuilt with the list rather than maintained per lookup: a dependency arrow
    /// resolves its predecessor through it, and `tasks.iter().position` per arrow made one paint
    /// O(tasks × links). A duplicate id keeps the first row, matching the first-match rule the
    /// arrow drawing had before the map existed.
    fn rebuild_task_index(&mut self) {
        self.id_index.clear();
        for (index, task) in self.tasks.iter().enumerate() {
            self.id_index.entry(task.id.clone()).or_insert(index);
        }
        // A hierarchy names rows by id, so an edge whose child or parent left the schedule has
        // nothing to describe any more.
        self.task_parents.retain(|child, parent| {
            self.id_index.contains_key(child) && self.id_index.contains_key(parent)
        });
        // Both the surviving edges and the row indices may have moved.
        self.invalidate_children_cache();
    }

    /// Marks the parent → children snapshot and the depth index stale.
    fn invalidate_children_cache(&mut self) {
        *self.children_cache.borrow_mut() = None;
        *self.task_depth_cache.borrow_mut() = None;
    }

    /// Rebuilds the ancestor depth of every task in row order.
    fn build_task_depths(&self) -> Vec<usize> {
        let mut depths = Vec::with_capacity(self.tasks.len());
        for task in &self.tasks {
            let mut depth = 0usize;
            let mut cursor = self.task_parents.get(&task.id);
            while let Some(parent_id) = cursor {
                depth += 1;
                if depth > self.tasks.len() {
                    // A malformed chain must not hang the paint path.
                    break;
                }
                cursor = self.task_parents.get(parent_id);
            }
            depths.push(depth);
        }
        depths
    }

    /// The ancestor depth of every task, built once per hierarchy revision.
    fn task_depths(&self) -> Ref<'_, Vec<usize>> {
        if self.task_depth_cache.borrow().is_none() {
            let depths = self.build_task_depths();
            *self.task_depth_cache.borrow_mut() = Some(depths);
        }
        Ref::map(self.task_depth_cache.borrow(), |slot| {
            slot.as_ref().expect("task_depths() populates the snapshot")
        })
    }

    /// The direct child indices per parent id, built on a miss.
    fn children_index(&self) -> Ref<'_, HashMap<String, Vec<usize>>> {
        if self.children_cache.borrow().is_none() {
            let mut map: HashMap<String, Vec<usize>> = HashMap::new();
            for (index, task) in self.tasks.iter().enumerate() {
                if let Some(parent) = self.task_parents.get(&task.id) {
                    map.entry(parent.clone()).or_default().push(index);
                }
            }
            *self.children_cache.borrow_mut() = Some(map);
        }
        Ref::map(self.children_cache.borrow(), |slot| {
            slot.as_ref().expect("children_index() populates the snapshot")
        })
    }

    /// Appends one task, returning its row index.
    ///
    /// The incremental counterpart of [`Self::set_tasks`]: the existing rows, their selection and
    /// the current viewport are left alone, which is what a schedule editor adding one row needs.
    /// The view is only fitted when this is the first task of an empty schedule.
    pub fn add_task(&mut self, task: GanttTask) -> usize {
        let was_empty = self.tasks.is_empty();
        self.tasks.push(task);
        self.tasks_revision = self.tasks_revision.wrapping_add(1);
        self.invalidate_critical_path();
        self.rebuild_task_index();
        if was_empty {
            self.recompute_viewport();
        }
        // The mounted editor lists the same schedule the chart draws; a new task's own edges have
        // to reach it, or a later reverse sync deletes them.
        self.sync_dependencies_from_tasks();
        self.base.request_layout();
        self.base.request_redraw();
        self.tasks.len() - 1
    }

    /// Replaces the task at `index`, returning whether the index named a row.
    ///
    /// Renaming a task's id rebuilds the dependency index, so an arrow that named the old id
    /// stops resolving exactly as it would after [`Self::set_tasks`] with the new list. The
    /// viewport is kept: changing one row's dates must not throw away the reader's zoom or pan.
    pub fn update_task(&mut self, index: usize, task: GanttTask) -> bool {
        let Some(slot) = self.tasks.get_mut(index) else {
            return false;
        };
        *slot = task;
        self.tasks_revision = self.tasks_revision.wrapping_add(1);
        self.invalidate_critical_path();
        self.rebuild_task_index();
        self.sync_dependencies_from_tasks();
        self.base.request_layout();
        self.base.request_redraw();
        true
    }

    /// Removes the task at `index`, returning it when the index named a row.
    ///
    /// Selection and hover follow the shift so they keep naming the same task rather than the
    /// row that slid into the removed slot.
    pub fn remove_task(&mut self, index: usize) -> Option<GanttTask> {
        if index >= self.tasks.len() {
            return None;
        }
        let task = self.tasks.remove(index);
        let removed_id = task.id.clone();
        // A gesture on the removed row ends here; a resize/progress reports its finish like any
        // other, or a host that opened a group on the start never sees it close.
        let abandoned_resize = self
            .drag
            .as_ref()
            .filter(|drag| drag.task == index && drag.kind != GanttDragKind::Move)
            .map(|_| removed_id.clone());
        self.tasks_revision = self.tasks_revision.wrapping_add(1);
        self.invalidate_critical_path();
        self.rebuild_task_index();
        self.selected_index = match self.selected_index {
            Some(selected) if selected == index => None,
            Some(selected) if selected > index => Some(selected - 1),
            other => other,
        };
        // A hover on the removed row is an exit; a hover below it re-resolves against the pointer,
        // because the row that slid up is a different task even when its index shifted down.
        let next_hover = match self.hovered_task {
            Some(hovered) if hovered == index => None,
            Some(hovered) if hovered > index => {
                if self.pointer_known {
                    self.row_at(self.hover_position).or(Some(hovered - 1))
                } else {
                    Some(hovered - 1)
                }
            }
            other => other,
        };
        if next_hover != self.hovered_task {
            self.hovered_task = next_hover;
            self.task_hovered.emit(next_hover);
        }
        // A drag holds a row index too: dropping the dragged row cancels the gesture and a row
        // below it shifts up, matching the selection and hover rules above.
        self.drag = match self.drag.take() {
            Some(drag) if drag.task == index => None,
            Some(mut drag) if drag.task > index => {
                drag.task -= 1;
                Some(drag)
            }
            other => other,
        };
        if let Some(id) = abandoned_resize {
            self.task_resize_finished.emit(id);
        }
        // Edges that name the removed task leave every surviving task and the editor. An arrow at a
        // row that is gone has nothing to point at, and the editor would hand it back through the
        // reverse sync for a successor that still exists.
        for remaining in &mut self.tasks {
            remaining.depends_on.retain(|id| id != &removed_id);
            remaining.dependencies.retain(|dependency| dependency.id != removed_id);
        }
        let kept: Vec<Dependency> = self
            .dependency_editor
            .dependencies()
            .iter()
            .filter(|edge| edge.predecessor != removed_id && edge.successor != removed_id)
            .cloned()
            .collect();
        self.dependency_editor.set_dependencies(kept);
        // An incremental edit must not discard the reader's zoom/pan; only an emptied schedule
        // has nothing left to frame.
        if self.tasks.is_empty() {
            self.recompute_viewport();
        }
        self.set_scroll_offset(self.scroll_offset);
        self.base.request_layout();
        self.base.request_redraw();
        Some(task)
    }

    /// Returns tasks.
    pub fn tasks(&self) -> &[GanttTask] {
        &self.tasks
    }

    /// Returns viewport range.
    pub fn viewport(&self) -> (i64, i64) {
        (self.viewport_start, self.viewport_end)
    }

    /// Sets viewport range.
    pub fn set_viewport(&mut self, start: i64, end: i64) {
        // Keep the span at least one unit without ever computing `i64::MAX + 1`.
        let start = start.min(i64::MAX - 1);
        let end = end.max(start.saturating_add(1));
        if self.viewport_start == start && self.viewport_end == end {
            return;
        }
        self.viewport_start = start;
        self.viewport_end = end;
        // The mounted axis is a view of the same range, so a zoom or a scroll has to reach it
        // without waiting for the next paint: the axis is readable state, not just a drawing.
        self.axis.set_range(start, end);
        // The range is what the axis header and every bar are projected through, so a zoom or a
        // scroll changes the picture. It used to change silently, which left a host unable to keep a
        // linked chart (the finance panes, a second gantt) in step.
        self.viewport_changed.emit((start, end));
        self.base.request_redraw();
    }

    /// Zooms around center.
    pub fn zoom(&mut self, factor: f32) {
        self.zoom_around(factor, None);
    }

    /// Zooms around the axis value under `x`.
    ///
    /// The place under the pointer stays under the pointer, which is what makes a wheel zoom
    /// readable: a centre-anchored zoom slides the date the reader is looking at away from it.
    /// [`Self::zoom`] is the centre-anchored spelling and keeps its previous behaviour.
    pub fn zoom_at(&mut self, factor: f32, x: i32) {
        self.zoom_around(factor, Some(x));
    }

    /// Shared zoom implementation; `anchor_x` is `None` for a centre-anchored zoom.
    fn zoom_around(&mut self, factor: f32, anchor_x: Option<i32>) {
        if factor <= 0.0 {
            return;
        }
        let span = self.viewport_end.saturating_sub(self.viewport_start).max(1) as f64;
        let factor = f64::from(factor);
        let half = (span / factor / 2.0).max(1.0);
        let new_span = half * 2.0;
        let ratio = match anchor_x {
            Some(x) => {
                let (track_x, track_w) = self.track_geometry();
                (f64::from(x - track_x) / f64::from(track_w.max(1))).clamp(0.0, 1.0)
            }
            None => 0.5,
        };
        // The axis value under the anchor is the fixed point: it keeps the same relative position
        // in the new window instead of being recomputed from the window's centre. `f64`: the unit
        // is `i64` (milliseconds since epoch), where an `f32` ulp is over two minutes.
        let anchor = self.viewport_start as f64 + span * ratio;
        let start = anchor - new_span * ratio;
        match anchor_x {
            // A pointer anchor rounds to the nearest endpoint: an integer axis cannot hold a
            // fraction, and rounding keeps the anchor within half a unit of where it was.
            Some(_) => self.set_viewport(start.round() as i64, (start + new_span).round() as i64),
            // The centre-anchored spelling keeps its historical floor/ceil endpoints.
            None => self.set_viewport(start.floor() as i64, (start + new_span).ceil() as i64),
        }
    }

    /// Whether a timeline pan is in progress.
    pub fn is_panning(&self) -> bool {
        self.pan.is_some()
    }

    /// The parent of `task_id`, when the hierarchy assigns one.
    pub fn task_parent(&self, task_id: &str) -> Option<&str> {
        self.task_parents.get(task_id).map(String::as_str)
    }

    /// Assigns `child_id` under `parent_id`, returning whether both resolved and the edge is acyclic.
    ///
    /// A task hierarchy is a relation between two rows that already exist, so an unknown id or a
    /// self-parent is refused rather than stored. A parent that is itself a descendant of the child
    /// would make the tree a cycle, which no flattening or roll-up can walk; that edge is refused
    /// too, leaving the schedule exactly as it was.
    pub fn set_task_parent(&mut self, child_id: &str, parent_id: &str) -> bool {
        if child_id == parent_id {
            return false;
        }
        let (Some(child), Some(parent)) =
            (self.id_index.get(child_id).copied(), self.id_index.get(parent_id).copied())
        else {
            return false;
        };
        // Walk the parent chain from the prospective parent: reaching the child closes a cycle.
        let mut cursor = Some(parent);
        let mut steps = 0usize;
        while let Some(index) = cursor {
            if index == child {
                return false;
            }
            let Some(task) = self.tasks.get(index) else {
                break;
            };
            cursor = self.task_parents.get(&task.id).and_then(|id| self.id_index.get(id).copied());
            steps += 1;
            if steps > self.tasks.len() {
                break;
            }
        }
        let changed = self.task_parents.insert(child_id.to_string(), parent_id.to_string())
            != Some(parent_id.to_string());
        if changed {
            self.invalidate_children_cache();
            self.base.request_redraw();
        }
        true
    }

    /// Removes `child_id`'s parent, returning whether it had one.
    pub fn clear_task_parent(&mut self, child_id: &str) -> bool {
        let removed = self.task_parents.remove(child_id).is_some();
        if removed {
            self.invalidate_children_cache();
            self.base.request_redraw();
        }
        removed
    }

    /// The direct children of `parent_id`, in task order.
    pub fn task_children(&self, parent_id: &str) -> Vec<&str> {
        self.tasks
            .iter()
            .filter(|task| self.task_parents.get(&task.id).is_some_and(|id| id == parent_id))
            .map(|task| task.id.as_str())
            .collect()
    }

    /// How many ancestors task `index` has; `0` for a root and for an unknown index.
    pub fn task_depth(&self, index: usize) -> usize {
        if index >= self.tasks.len() {
            return 0;
        }
        self.task_depths().get(index).copied().unwrap_or(0)
    }

    /// The rolled-up `(start, end, progress)` of task `index`'s descendants.
    ///
    /// The range is the span of every descendant, and the progress is their duration-weighted
    /// average, so a long child moves the summary more than a short one. `None` for a leaf: a
    /// summary row only exists where there is something to summarise.
    ///
    /// The walk starts from the cached direct-children index and descends through it, so a leaf
    /// answers `None` after one lookup instead of the path scanning every row of the schedule.
    pub fn task_rollup(&self, index: usize) -> Option<(i64, i64, u8)> {
        let task = self.tasks.get(index)?;
        let children = self.children_index();
        let roots = children.get(&task.id)?;
        // The marks are reused across calls. The epoch tells "visited during this walk" apart from
        // any earlier one, so clearing the buffer is not needed; the wrap guard is the only reset.
        let mut scratch = self.rollup_scratch.borrow_mut();
        let scratch = &mut *scratch;
        if scratch.marks.len() != self.tasks.len() {
            scratch.marks.resize(self.tasks.len(), 0);
        }
        let next_epoch = scratch.epoch.wrapping_add(1);
        scratch.epoch = if next_epoch == 0 {
            // Wrapping back to the "never visited" value would resurrect old marks.
            scratch.marks.fill(0);
            1
        } else {
            next_epoch
        };
        let epoch = scratch.epoch;
        scratch.stack.clear();
        scratch.stack.extend(roots.iter().copied());
        let mut start = i64::MAX;
        let mut end = i64::MIN;
        let mut weight = 0i64;
        let mut weighted_progress = 0i128;
        while let Some(descendant_index) = scratch.stack.pop() {
            let Some(mark) = scratch.marks.get_mut(descendant_index) else {
                continue;
            };
            if *mark == epoch {
                continue;
            }
            *mark = epoch;
            let Some(descendant) = self.tasks.get(descendant_index) else {
                continue;
            };
            start = start.min(descendant.start);
            end = end.max(descendant.end);
            let duration = descendant.end.saturating_sub(descendant.start).max(1);
            weight = weight.saturating_add(duration);
            weighted_progress += i128::from(descendant.progress) * i128::from(duration);
            if let Some(grandchildren) = children.get(&descendant.id) {
                scratch.stack.extend(grandchildren.iter().copied());
            }
        }
        if start == i64::MAX || end == i64::MIN {
            return None;
        }
        let progress = if weight > 0 {
            (weighted_progress / i128::from(weight)).clamp(0, 100) as u8
        } else {
            0
        };
        Some((start, end, progress))
    }

    /// Select task by index.
    pub fn select_index(&mut self, index: usize) -> bool {
        if index >= self.tasks.len() {
            return false;
        }
        self.selected_index = Some(index);
        if let Some(task) = self.tasks.get(index) {
            self.task_selected.emit(task.id.clone());
        }
        self.base.request_redraw();
        true
    }

    /// Returns selected task id.
    pub fn selected_id(&self) -> Option<&str> {
        let index = self.selected_index?;
        self.tasks.get(index).map(|task| task.id.as_str())
    }

    /// Returns the axis position marked as "now", if the caller set one.
    pub fn today(&self) -> Option<i64> {
        self.today
    }

    /// Marks `position` on the axis as "now".
    ///
    /// Pass `None` to remove the marker. The line is drawn over the bars at full plot height, which
    /// is what makes it readable against a busy schedule; before this it did not exist and the only
    /// way a reader could locate "now" was to compare today's date against the axis by eye.
    pub fn set_today(&mut self, position: Option<i64>) {
        if self.today == position {
            return;
        }
        self.today = position;
        self.base.request_redraw();
    }

    fn recompute_viewport(&mut self) {
        let previous = (self.viewport_start, self.viewport_end);
        let (start, end) = if self.tasks.is_empty() {
            (0, 100)
        } else {
            let mut min_start = i64::MAX;
            let mut max_end = i64::MIN;
            for task in &self.tasks {
                min_start = min_start.min(task.start);
                max_end = max_end.max(task.end);
            }
            let min_start = min_start.min(i64::MAX - 1);
            (min_start, max_end.max(min_start.saturating_add(1)))
        };
        self.viewport_start = start;
        self.viewport_end = end;
        self.axis.set_range(start, end);
        // `viewport_changed` reports a change; an identical fit (a repeated `set_tasks`, or an
        // empty schedule already at 0..100) is not one.
        if previous != (start, end) {
            self.viewport_changed.emit((start, end));
        }
    }

    fn row_at(&self, pos: Point) -> Option<usize> {
        let rect = self.geometry();
        if pos.x < rect.x
            || pos.x >= rect.x + rect.width as i32
            || pos.y < rect.y
            || pos.y >= rect.y + rect.height as i32
        {
            return None;
        }
        let idx = ((pos.y - rect.y - self.axis_height()) / self.row_height as i32) as usize
            + self.scroll_offset;
        (idx < self.tasks.len()
            && pos.y >= rect.y + self.axis_height()
            && ((pos.y - rect.y - self.axis_height()) / self.row_height as i32)
                < self.visible_row_count() as i32)
            .then_some(idx)
    }

    fn project_x(&self, value: i64, track_x: i32, track_w: u32) -> i32 {
        let start = self.viewport_start;
        let end = self.viewport_end.max(start.saturating_add(1));
        // Both endpoints are converted to `f64` separately: computing `value - start` in `i64`
        // overflows when a schedule spans the whole axis, and the ratio only needs float precision.
        let span = end.saturating_sub(start).max(1) as f64;
        let ratio = ((value as f64 - start as f64) / span).clamp(0.0, 1.0);
        track_x + (ratio * f64::from(track_w)) as i32
    }
}

impl Widget for GanttWidget {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("gantt_widget")
    }
    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// The widget has keyboard handling (arrow-key selection and page scrolling), so the router must
    /// be able to focus it. Its kind is `Chart`, which is not in `wants_keyboard_focus`.
    fn is_focusable(&self) -> bool {
        true
    }

    /// Paints itself, so it can be mounted into a native window.
    fn as_draw_mut(&mut self) -> Option<&mut dyn rust_widgets::widget::Draw> {
        Some(self)
    }

    fn size_hint(&self) -> rust_widgets::core::Size {
        rust_widgets::core::Size::new(
            dimensions::GANTT_DEFAULT_WIDTH,
            dimensions::GANTT_DEFAULT_HEIGHT,
        )
    }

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
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        #[allow(unused_imports)]
        use rust_widgets::widget::capability::CapabilityValue;
        match name {
            "row_height_changed" => Some(EventSignalRef::mapped(
                "row_height_changed",
                &self.row_height_changed,
                |height| CapabilityValue::UInt(u64::from(*height)),
            )),
            "scroll_changed" => {
                Some(EventSignalRef::mapped("scroll_changed", &self.scroll_changed, |offset| {
                    CapabilityValue::UInt(*offset as u64)
                }))
            }

            "task_selected" => {
                Some(EventSignalRef::mapped("task_selected", &self.task_selected, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "task_rescheduled" => {
                Some(EventSignalRef::mapped("task_rescheduled", &self.task_rescheduled, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String(v.clone())
                }))
            }
            "task_resize_started" => Some(EventSignalRef::mapped(
                "task_resize_started",
                &self.task_resize_started,
                |v| CapabilityValue::String(v.clone()),
            )),
            "task_resize_finished" => Some(EventSignalRef::mapped(
                "task_resize_finished",
                &self.task_resize_finished,
                |v| CapabilityValue::String(v.clone()),
            )),
            "viewport_changed" => {
                Some(EventSignalRef::mapped("viewport_changed", &self.viewport_changed, |v| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::Int(v.0),
                        CapabilityValue::Int(v.1),
                    ])
                }))
            }
            "dependency_added" => {
                Some(EventSignalRef::mapped("dependency_added", &self.dependency_added, |edge| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::String(edge.predecessor.clone()),
                        CapabilityValue::String(edge.successor.clone()),
                    ])
                }))
            }
            "dependency_removed" => Some(EventSignalRef::mapped(
                "dependency_removed",
                &self.dependency_removed,
                |edge| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::String(edge.predecessor.clone()),
                        CapabilityValue::String(edge.successor.clone()),
                    ])
                },
            )),
            "link_selected" => {
                Some(EventSignalRef::mapped("link_selected", &self.link_selected, |edge| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::String(edge.predecessor.clone()),
                        CapabilityValue::String(edge.successor.clone()),
                    ])
                }))
            }
            "task_hovered" => {
                Some(EventSignalRef::mapped("task_hovered", &self.task_hovered, |v| match v {
                    Some(index) => CapabilityValue::UInt(*index as u64),
                    None => CapabilityValue::Null,
                }))
            }
            _ => None,
        }
    }
}

/// `GanttWidget`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before. `GanttWidget` reports
/// `WidgetKind::Chart`, shared with `ChartWidget` and `TimelineWidget`;
/// dispatching on the concrete type here is what keeps the three contracts
/// separate.
impl WidgetProperties for GanttWidget {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            // The whole schedule as records (B26.09): `set_tasks` takes a list the bare command
            // channel cannot carry, so the list is the property and `set_tasks` is its published
            // command form.
            "tasks" => Ok(CapabilityValue::Records(
                rust_widgets::widget::capability::RecordList::from_items(
                    &GANTT_TASK_SCHEMA,
                    self.tasks().iter().map(gantt_task_record).collect(),
                ),
            )),
            "task_count" => Ok(CapabilityValue::UInt(self.tasks().len() as u64)),
            "selected_id" => match self.selected_id() {
                Some(id) => Ok(CapabilityValue::String(id.to_string())),
                None => Ok(CapabilityValue::Null),
            },
            "viewport_start" => Ok(CapabilityValue::Int(self.viewport().0)),
            "viewport_end" => Ok(CapabilityValue::Int(self.viewport().1)),
            "row_height" => Ok(CapabilityValue::UInt(self.row_height() as u64)),
            "show_critical_path" => Ok(CapabilityValue::Bool(self.show_critical_path())),
            "show_today" => Ok(CapabilityValue::Bool(self.show_today())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            // A whole-schedule replacement through the control's own `set_tasks`, which re-syncs
            // the dependency editor so the edge list it shows is the schedule the chart now draws.
            "tasks" => {
                let CapabilityValue::Records(list) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                list.validate_against(&GANTT_TASK_SCHEMA).map_err(|violation| {
                    log::warn!("gantt_widget.tasks refused: {violation}");
                    CapabilityAccessError::ConstraintViolation {
                        property: rust_widgets::compat::String::from("tasks"),
                        reason: rust_widgets::compat::format!("{violation}"),
                    }
                })?;
                let tasks = list
                    .items()
                    .iter()
                    .map(gantt_task_from_record)
                    .collect::<Result<Vec<_>, CapabilityAccessError>>()?;
                self.set_tasks(tasks);
                Ok(())
            }
            "viewport_start" => {
                let start = expect_i64(value)?;
                let (_, end) = self.viewport();
                self.set_viewport(start, end);
                Ok(())
            }
            "viewport_end" => {
                let end = expect_i64(value)?;
                let (start, _) = self.viewport();
                self.set_viewport(start, end);
                Ok(())
            }
            "row_height" => {
                let height = match value {
                    CapabilityValue::UInt(height) => {
                        u32::try_from(height).map_err(|_| CapabilityAccessError::TypeMismatch)?
                    }
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_row_height(height);
                Ok(())
            }
            "show_critical_path" => {
                self.set_show_critical_path(
                    rust_widgets::widget::capability::coercion::expect_bool(value)?,
                );
                Ok(())
            }
            "show_today" => {
                self.set_show_today(rust_widgets::widget::capability::coercion::expect_bool(
                    value,
                )?);
                Ok(())
            }
            // Derived counts and the selection identity are computed from the task
            // list, so they are refused as read-only rather than reported as names
            // this control does not know.
            "task_count" | "selected_id" => Err(CapabilityAccessError::ReadOnlyProperty),
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "tasks",
            "task_count",
            "selected_id",
            "viewport_start",
            "viewport_end",
            "row_height",
            "show_critical_path",
            "show_today",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `gantt_widget` publishes.
    ///
    /// `zoom` is payload-free here: a bare invocation zooms in around the
    /// centre, which is the direction the affordance always offers, so the
    /// widget's real `zoom` receives a fixed factor. `set_tasks` names its payload
    /// through the `tasks` records property (B26.03), so a bare invocation reports
    /// the missing value through the same route every `set_*` command uses.
    /// `set_viewport` and `select_task` are not published: the viewport is the
    /// writable `viewport_start`/`viewport_end` pair and `selected_id` is read-only.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "zoom" => {
                self.zoom(1.25);
                Ok(())
            }
            "set_tasks" => self.default_command(name),
            "set_viewport" | "select_task" => Err(CapabilityAccessError::OutOfRange),
            _ => Err(CapabilityAccessError::UnknownCommand),
        }
    }
}

impl GanttWidget {
    /// Resolves a primary press at `pos` against the dependency editor, task bars and the
    /// empty timeline surface.
    fn press_at(&mut self, pos: Point) {
        if self.show_dependency_editor && self.dependency_editor_rect().contains_point(pos) {
            // The editor owns its rows: a press selects the edge under the pointer and the
            // widget re-emits it, so a host connects to the chart rather than to a child it
            // never mounted itself.
            let press = Event::mouse_press(pos.x, pos.y, 1);
            self.dependency_editor.handle_event(&press);
            // A read-only editor selects nothing, so the chart must not report a selection it
            // did not make. The editor's own `editable` switch is the one rule both paths obey.
            if self.dependency_editor.editable() {
                if let Some(dependency) = self.dependency_at(pos) {
                    self.link_selected.emit(dependency);
                }
            }
            self.base.request_redraw();
            return;
        }
        if self.begin_bar_drag(pos) {
            return;
        }
        // An empty plot is the timeline's own surface: holding it and moving pans the
        // axis, which is the gesture every map and gantt timeline offers.
        let (track_x, track_w) = self.track_geometry();
        let top = self.geometry().y + self.axis_height();
        if pos.y >= top && pos.x >= track_x && pos.x <= track_x + track_w as i32 {
            self.pan = Some(GanttPan {
                origin_x: pos.x,
                start: self.viewport_start,
                end: self.viewport_end,
            });
        }
    }

    /// Moves the pointer through the shared hover, pan and bar-drag logic.
    fn move_to(&mut self, pos: Point) {
        self.pointer_known = true;
        self.hover_position = pos;
        if let Some(pan) = self.pan.as_ref() {
            // The pan is a pixel translation, so the grabbed date stays under the pointer
            // whatever the viewport does between events.
            let (_, track_w) = self.track_geometry();
            // Saturating: the viewport can legitimately span the whole `i64` range (a task
            // at `i64::MIN` and one at `i64::MAX`), and the subtraction used to panic there.
            let span = pan.end.saturating_sub(pan.start).max(1);
            let shift =
                i64::from(pos.x - pan.origin_x).saturating_mul(span) / i64::from(track_w.max(1));
            self.set_viewport(pan.start.saturating_sub(shift), pan.end.saturating_sub(shift));
            return;
        }
        if self.drag.is_none() {
            // Hover is tracked only while nothing is being dragged: during a drag the
            // pointer belongs to the bar, not to a read-out target.
            let hovered = self.row_at(pos);
            if hovered != self.hovered_task {
                self.hovered_task = hovered;
                self.task_hovered.emit(hovered);
                self.base.request_redraw();
            }
            return;
        }
        // Edge auto-scroll runs first, so the drag's target date is computed against the
        // viewport the scroll just produced. Without it a bar could only be dropped into
        // the slice of time already on screen.
        self.autoscroll_drag(pos);
        self.layout_companions();
        let Some(drag) = self.drag.as_ref() else {
            return;
        };
        let (index, origin_value, start, end, kind) =
            (drag.task, drag.origin_value, drag.start, drag.end, drag.kind);
        if index >= self.tasks.len() {
            return;
        }
        // The delta is converted through the axis rather than a pixels-per-unit
        // constant, so the bar tracks the pointer at any zoom level. Both endpoints are
        // recomputed from the **press** value, so a drag that reverses direction across the
        // origin lands where the pointer is rather than drifting by the distance travelled.
        let shift = self.axis_value_at(pos.x).saturating_sub(origin_value);
        if kind == GanttDragKind::Progress {
            self.set_progress_from_pointer(index, start, end, pos.x);
            return;
        }
        if shift == 0 {
            return;
        }
        let Some(task) = self.tasks.get_mut(index) else {
            return;
        };
        match kind {
            GanttDragKind::Move => {
                // No zero floor: the axis unit is the caller's (a pre-epoch date schedule is
                // negative), `saturating_add` already prevents overflow, and the other
                // resize arm already produces negative positions.
                task.start = start.saturating_add(shift);
                task.end = end.saturating_add(shift);
            }
            // A resize keeps the opposite edge pinned and never crosses it: a reversed
            // range would paint a negative-width bar, which reads as a rendering fault.
            // `min` rather than `clamp`: a task whose end is at or before the axis origin
            // gives `end - 1 < 0`, which `clamp(0, …)` rejects by panicking.
            GanttDragKind::ResizeStart => {
                task.start = start.saturating_add(shift).min(end.saturating_sub(1));
                task.end = end;
            }
            GanttDragKind::ResizeEnd => {
                task.start = start;
                task.end = end.saturating_add(shift).max(start.saturating_add(1));
            }
            GanttDragKind::Progress => unreachable!("progress returned above"),
        }
        self.invalidate_critical_path();
        self.tasks_revision = self.tasks_revision.wrapping_add(1);
        self.base.request_redraw();
    }

    /// Ends a pan or bar drag.
    fn release_pointer(&mut self) {
        self.pan = None;
        self.finish_drag();
    }
}

impl EventHandler for GanttWidget {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }

        // The axis and editor live inside this widget's rectangle, so their geometry and the
        // axis range are refreshed before any press is resolved against them.
        self.layout_companions();

        match event {
            Event::MousePress { pos, button: 1, .. } => self.press_at(*pos),
            Event::MouseMove { pos } => self.move_to(*pos),
            Event::MouseRelease { button: 1, .. } => self.release_pointer(),
            // A drag that loses the pointer must not leave a bar following a pointer that is no
            // longer there; the gesture is committed at its last position.
            Event::MouseLeave { .. } => {
                self.pointer_known = false;
                self.pan = None;
                if self.hovered_task.take().is_some() {
                    self.task_hovered.emit(None);
                }
                self.finish_drag();
            }
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => self.press_at(*pos),
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => self.move_to(*pos),
            #[cfg(feature = "touch")]
            Event::TouchEnd { pos, .. } => {
                if self.pan.is_some() || self.drag.is_some() {
                    self.move_to(*pos);
                }
                self.release_pointer();
            }
            // A withdrawn contact drops the pan/drag latch without committing further moves.
            #[cfg(feature = "touch")]
            event if rust_widgets::event::translator::is_touch_cancel(event) => {
                self.pointer_known = false;
                self.pan = None;
                self.finish_drag();
            }
            Event::Wheel { delta, modifiers } => {
                let modifiers = rust_widgets::shortcut::Modifiers::from_event_bits(*modifiers);
                if modifiers.contains(rust_widgets::shortcut::Modifiers::SHIFT) {
                    if delta.y != 0 {
                        // Positive delta is the wheel turning toward the user, which moves the
                        // content down, so the visible row window moves back one row.
                        self.scroll_by(if delta.y > 0 { -1 } else { 1 });
                    }
                } else if delta.y != 0 {
                    // The date under the pointer is the fixed point of the zoom; with no pointer
                    // yet, the centre is (which is the behaviour the wheel always had).
                    let anchor = (self.pointer_known
                        && self.geometry().contains_point(self.hover_position))
                    .then_some(self.hover_position.x);
                    let factor = if delta.y < 0 { 1.2 } else { 0.8 };
                    match anchor {
                        Some(x) => self.zoom_at(factor, x),
                        None => self.zoom(factor),
                    }
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                // The mounted editor owns the Delete key while it is shown; forward it so a
                // selected edge can be removed from the chart's own keyboard path and re-emit
                // the removal the host already listens for.
                if self.show_dependency_editor
                    && matches!(*key, key_codes::DELETE | key_codes::DELETE_ASCII)
                {
                    let before = self.dependency_editor.dependencies().to_vec();
                    self.dependency_editor.handle_event(event);
                    for edge in before {
                        let still_present =
                            self.dependency_editor.dependencies().iter().any(|current| {
                                current.predecessor == edge.predecessor
                                    && current.successor == edge.successor
                            });
                        if !still_present {
                            self.sync_tasks_from_dependencies();
                            self.dependency_removed.emit(edge);
                            self.base.request_redraw();
                        }
                    }
                    return;
                }
                match *key {
                    key_codes::UP => {
                        let index = self.selected_index.map_or(0, |index| index.saturating_sub(1));
                        let _ = self.select_index(index);
                    }
                    key_codes::DOWN => {
                        if !self.tasks.is_empty() {
                            let index = self
                                .selected_index
                                .map_or(0, |index| (index + 1).min(self.tasks.len() - 1));
                            let _ = self.select_index(index);
                        }
                    }
                    key_codes::PAGE_UP => {
                        self.scroll_by(-(self.visible_row_count().max(1) as isize))
                    }
                    key_codes::PAGE_DOWN => {
                        self.scroll_by(self.visible_row_count().max(1) as isize)
                    }
                    _ => {}
                }
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}

impl Draw for GanttWidget {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        // The axis and editor are children of this widget: their geometry and the axis' range are
        // resolved before any colour borrow is taken.
        self.layout_companions();

        // Chrome colours resolve explicit style first, then the theme's resolved
        // style for this control, and only then a literal. The theme step is what
        // makes an appearance switch visible; previously every colour below was a
        // hardcoded literal, so light and dark rendered identically.
        //
        // `resolved_theme_style` takes and releases the global manager's lock
        // internally, so no guard is held across the draw (the mutex is not
        // re-entrant).
        let style = self.base.style();
        let theme = rust_widgets::style::resolved_theme_style_shared("gantt_widget");
        // `gantt_widget` is not a control kind in the role table, so it classifies as
        // `Surface`, whose background is `theme.colors.background` — byte-identical
        // to the window behind it. The chart's own fill is therefore a step toward
        // the foreground, so it reads as a surface of its own.
        let resolved = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::rgb(251, 252, 254));
        let border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .unwrap_or_else(|| rust_widgets::core::Color::border_of(resolved));
        let text_color = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::rgb(0, 0, 0));
        let background = resolved.blend(&text_color, 0.08);
        // A selected lane is a chrome state of the chart, so it is derived from the
        // resolved pair rather than a literal tint.
        let selected_lane = background.blend(&text_color, 0.14);
        // Task bars are data marks drawn in the accent colour, which is what makes
        // them a chart rather than chrome.
        let bar_color = rust_widgets::style::resolved_theme_style_shared("slider")
            .and_then(|accent| accent.background_color)
            .unwrap_or_else(|| background.blend(&text_color, 0.55));
        let progress_color = bar_color.blend(&text_color, 0.18);
        // The row separator is secondary chrome, derived from the same pair.
        let separator = background.blend(&text_color, 0.12);
        // The "now" line is a **semantic** mark, not chrome: it answers the question the chart exists
        // to answer, so it takes the theme's error role -- the one colour in the palette that is
        // universally read as "pay attention to this instant". It read the `badge` style's text
        // colour instead, and `badge` is not a role, so the mark was painted in ordinary ink.
        let today_color =
            rust_widgets::style::semantic_color(rust_widgets::style::SemanticColor::Error)
                .unwrap_or_else(|| background.blend(&text_color, 0.85));
        // Dependencies are structure, not data: a line that connected bars in the accent colour would
        // compete with the bars themselves.
        let link_color = background.blend(&text_color, 0.45);
        // The critical path is a *state* of the schedule ("this chain decides the finish date"), so
        // it takes a semantic role rather than a fourth literal.
        let critical_color =
            rust_widgets::style::semantic_color(rust_widgets::style::SemanticColor::Warning)
                .map(|token| token.blend(&background, 0.25))
                .unwrap_or_else(|| bar_color.blend(&progress_color, 0.5));
        let critical_flags: Option<Vec<bool>> = if self.show_critical_path {
            // Built only when the highlight is on: a schedule that never shows a critical
            // path used to allocate a flag per task on every paint.
            let mut flags = vec![false; self.tasks.len()];
            for &index in self.critical_path_indices_ref().iter() {
                if let Some(flag) = flags.get_mut(index) {
                    *flag = true;
                }
            }
            Some(flags)
        } else {
            None
        };

        context.face_with_gradient_corners(
            rect,
            background,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        rust_widgets::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            border,
            1,
        );

        // The label column and the track share one derivation: `CHART_LABEL_GUTTER` is the room
        // reserved for task names, and the track begins at its trailing edge and ends a
        // `CHART_TRACK_MARGIN` short of the control's right edge. The pair this replaces —
        // `rect.x + 150` for the track and `rect.width - 160` for its length — encoded the same
        // fact twice with two different numbers, so the track began 10 px past the gutter its
        // labels were measured against.
        let track_x = rect.x + dimensions::CHART_LABEL_GUTTER;
        let track_w = rect.width.saturating_sub(
            dimensions::CHART_LABEL_GUTTER as u32 + dimensions::CHART_TRACK_MARGIN as u32,
        );

        // ── Time axis header ──
        //
        // Opt-in because it shifts the lanes down. The mounted [`TimelineAxis`] paints the ticks
        // and formats the labels; its range is synced to the viewport by `layout_companions`.
        if self.show_time_axis {
            self.axis.draw(context);
        }

        let first_visible = self.scroll_offset;
        let visible_rows = self.visible_row_count();
        let task_depths = self.task_depths();
        for visible_row in 0..visible_rows {
            let index = first_visible + visible_row;
            let Some(task) = self.tasks.get(index) else {
                break;
            };
            let y = self.lane_rect(visible_row).y;
            if y + self.row_height as i32 > rect.y + rect.height as i32 {
                break;
            }
            if self.selected_index == Some(index) {
                context.fill_rect(Rect::new(rect.x, y, rect.width, self.row_height), selected_lane);
            }

            // The lane label is centred in its lane. The raw midpoint put the glyph box's
            // *top* edge on the lane's middle line, half a line low; the fix is the shared
            // *line-box* primitive, not a wider band — `draw_text_fitted` centres only the
            // horizontal axis and leaves `y` at the band's top edge, so handing it a
            // `row_height`-tall band pinned every task name to the top of its lane again.
            // `draw_text_line` is the entry point that centres on both axes.
            // A task with a parent is indented one step per level, so the schedule reads as the
            // tree the hierarchy describes; a flat schedule has depth 0 and is unchanged.
            let indent = (task_depths.get(index).copied().unwrap_or(0) as i32) * 12;
            let label_band = Rect::new(
                rect.x + indent,
                y,
                track_x.saturating_sub(rect.x + indent) as u32,
                self.row_height,
            );
            context.draw_text_line_ellipsis(
                label_band,
                &task.label,
                effective_font(style),
                text_color,
                HorizontalAlignment::Left,
            );

            let x0 = self.project_x(task.start, track_x, track_w);

            // ── A milestone is a diamond, not a bar ──
            //
            // It marks an instant, and an instant has no width, so drawing it as a bar would state
            // something false about the schedule. The half-size is half the lane's bar height, which
            // is what makes it read as the same weight as its neighbours' bars.
            if task.milestone {
                let bar_h = self.row_height.saturating_sub(10);
                let half = (bar_h / 2) as i32;
                let cy = y + 5 + half;
                // A fixed-size array on the stack: the diamond always has four corners, so the
                // per-milestone `vec!` allocated a list whose length could never vary.
                let points = [
                    Point::new(x0, cy - half),
                    Point::new(x0 + half, cy),
                    Point::new(x0, cy + half),
                    Point::new(x0 - half, cy),
                ];
                let fill = if critical_flags
                    .as_ref()
                    .and_then(|flags| flags.get(index).copied())
                    .unwrap_or(false)
                {
                    critical_color
                } else {
                    bar_color
                };
                context.execute_command(rust_widgets::render::RenderCommand::DrawPath {
                    points: points.into(),
                    closed: true,
                    color: fill,
                    filled: true,
                    width: 1,
                });
                context.draw_line(
                    Point::new(rect.x, y + self.row_height as i32),
                    Point::new(rect.x + rect.width as i32, y + self.row_height as i32),
                    separator,
                );
                continue;
            }

            let x1 = self.project_x(task.end, track_x, track_w).max(x0 + 2);
            let bar_h = self.row_height.saturating_sub(10);
            let bar_rect = Rect::new(x0, y + 5, (x1 - x0) as u32, bar_h);
            let fill = if critical_flags
                .as_ref()
                .and_then(|flags| flags.get(index).copied())
                .unwrap_or(false)
            {
                critical_color
            } else {
                bar_color
            };
            let progress_fill = fill.blend(&text_color, 0.18);
            context.fill_rect(bar_rect, fill);

            let progress_w =
                ((bar_rect.width as f32) * (task.progress as f32 / 100.0)).round() as u32;
            if progress_w > 0 {
                context.fill_rect(
                    Rect::new(bar_rect.x, bar_rect.y, progress_w, bar_rect.height),
                    progress_fill,
                );
            }

            // A parent row carries its children's aggregate as a bracket under its own bar, so a
            // collapsed-looking summary row still states the span and progress of what it groups.
            // A leaf computes no roll-up and pays nothing.
            if let Some((rollup_start, rollup_end, rollup_progress)) = self.task_rollup(index) {
                let from_x = self.project_x(rollup_start, track_x, track_w);
                let to_x = self.project_x(rollup_end, track_x, track_w).max(from_x + 2);
                let bracket_y = y + self.row_height as i32 - 3;
                context.draw_line(
                    Point::new(from_x, bracket_y),
                    Point::new(to_x, bracket_y),
                    link_color,
                );
                let filled =
                    ((to_x - from_x) as f32 * (rollup_progress as f32 / 100.0)).round() as i32;
                if filled > 0 {
                    context.draw_line(
                        Point::new(from_x, bracket_y),
                        Point::new(from_x + filled, bracket_y),
                        critical_color,
                    );
                }
            }

            context.draw_line(
                Point::new(rect.x, y + self.row_height as i32),
                Point::new(rect.x + rect.width as i32, y + self.row_height as i32),
                separator,
            );
        }
        drop(task_depths);

        // ── Dependency arrows ──
        //
        // Drawn **after** every bar, so a successor's bar cannot cover the elbow that explains it.
        // The shape is the conventional one: out of the predecessor's right edge, a half-gap to the
        // right or left, then into the successor's left edge -- two segments and an arrow head, which
        // is the minimum that still says "this one waits for that one" rather than "these two happen
        // to be near each other".
        for visible_row in 0..visible_rows {
            let index = first_visible + visible_row;
            let Some(task) = self.tasks.get(index) else {
                break;
            };
            let y = self.lane_rect(visible_row).y;
            if y + self.row_height as i32 > rect.y + rect.height as i32 {
                break;
            }
            let predecessors = task
                .depends_on
                .iter()
                .map(|id| (id.as_str(), DependencyKind::FinishToStart))
                .chain(
                    task.dependencies
                        .iter()
                        .map(|dependency| (dependency.id.as_str(), dependency.kind)),
                );
            for (predecessor_id, kind) in predecessors {
                // Constant-time id resolution. The per-arrow `tasks.iter().position` made one paint
                // quadratic in the schedule's size; the map is built and maintained by `set_tasks`.
                let Some(pred_index) = self.id_index.get(predecessor_id).copied() else {
                    // A dangling id is skipped rather than reported: a caller editing a schedule
                    // transiently holds them, and a chart is not the place to complain.
                    continue;
                };
                let Some(pred) = self.tasks.get(pred_index) else {
                    continue;
                };
                // A self-link is not an edge the critical path or the editor recognises; painting
                // it drew an elbow and arrowhead across the task's own bar.
                if pred_index == index {
                    continue;
                }
                // A predecessor scrolled out of view still has a known **axis** position — only its
                // lane is off screen. The elbow is clipped to the visible band instead of dropped,
                // which is what keeps a dependency visible when the task it comes from is above or
                // below the viewport. Dropping it made the link silently disappear on scroll.
                let pred_visible_row = pred_index as i64 - first_visible as i64;
                let pred_offset = pred_visible_row
                    .clamp(-(self.tasks.len() as i64), self.tasks.len() as i64)
                    as i32;
                let pred_y = rect.y
                    + self.axis_height()
                    + pred_offset.saturating_mul(self.row_height as i32);
                // The three relationship kinds differ in which edges the elbow joins: a
                // finish-to-start link leaves the predecessor's end and enters the successor's
                // start, start-to-start joins the two left edges, finish-to-finish the two right
                // edges. Routing each with its own pair of edges is what makes the arrow state the
                // relationship instead of only the dependency.
                let (from_x, to_x) = match kind {
                    DependencyKind::FinishToStart => (
                        self.project_x(pred.end.max(pred.start + 1), track_x, track_w),
                        self.project_x(task.start, track_x, track_w),
                    ),
                    DependencyKind::StartToStart => (
                        self.project_x(pred.start, track_x, track_w),
                        self.project_x(task.start, track_x, track_w),
                    ),
                    DependencyKind::FinishToFinish => (
                        self.project_x(pred.end.max(pred.start + 1), track_x, track_w),
                        self.project_x(task.end.max(task.start + 1), track_x, track_w),
                    ),
                    DependencyKind::StartToFinish => (
                        self.project_x(pred.start, track_x, track_w),
                        self.project_x(task.end.max(task.start + 1), track_x, track_w),
                    ),
                };
                let from_y = (pred_y + self.row_height as i32 / 2)
                    .clamp(rect.y, rect.y + rect.height as i32 - 1);
                let to_y = y + self.row_height as i32 / 2;
                // The elbow's vertical segment sits a short step past the predecessor's right edge,
                // so a forward link and a backward one both read as an elbow rather than as a
                // straight diagonal. One expression, not a branch on the direction: the step is the
                // same either way, and the branch would have been two spellings of one value.
                let mid_x = from_x + LINK_STUB;
                context.draw_line(
                    Point::new(from_x, from_y),
                    Point::new(mid_x, from_y),
                    link_color,
                );
                context.draw_line(Point::new(mid_x, from_y), Point::new(mid_x, to_y), link_color);
                context.draw_line(Point::new(mid_x, to_y), Point::new(to_x, to_y), link_color);
                // The head: a small solid triangle at the successor's entry edge, aimed along the
                // connector it arrives on.
                let arrow_head = link_head_points(to_x, to_y, mid_x > to_x);
                context.execute_command(rust_widgets::render::RenderCommand::DrawPath {
                    points: arrow_head.into(),
                    closed: true,
                    color: link_color,
                    filled: true,
                    width: 1,
                });
            }
        }

        // ── The "now" line ──
        //
        // Last, so nothing hides it: it is the one mark on the chart that is *about* the reader.
        // Painted only when it falls inside the viewport, because `project_x` extrapolates linearly
        // and would otherwise draw a confident line at a position off the plot.
        if let Some(today) = self.today {
            if self.show_today && (self.viewport_start..=self.viewport_end).contains(&today) {
                let x = self.project_x(today, track_x, track_w);
                let top = rect.y;
                let bottom = rect.y + rect.height as i32;
                context.draw_line(Point::new(x, top), Point::new(x, bottom), today_color);
                // A one-pixel line at the bottom edge is how a "now" mark is told apart from a
                // separator at a glance when the two coincide.
                context.draw_line(
                    Point::new(x.saturating_sub(2), bottom),
                    Point::new(x + 2, bottom),
                    today_color,
                );
            }
        }

        // The dependency editor is an editing surface, so it is painted over the schedule rather
        // than beside it: hiding the bars would make the relationship it edits unverifiable.
        if self.show_dependency_editor {
            self.dependency_editor.draw(context);
        }

        // ── Hover read-out ──
        //
        // The label is what the clip at the row's left edge hides when a name is long, and the
        // dates are what a bar's width only approximates; the bubble states both. It is painted
        // last so an editor next to it cannot cover it.
        if self.show_hover_readout {
            if let Some(index) = self.hovered_task {
                let font = effective_font(style);
                let revision = self.tasks_revision;
                let mut cache = self.readout_cache.borrow_mut();
                let stale = cache.as_ref().is_none_or(|cached| {
                    cached.task != index || cached.revision != revision || cached.font != *font
                });
                if stale {
                    // The text and its measurement move only with the hovered task, the task data or
                    // the font, so a still pointer pays neither a `format!` nor a `measure_text`
                    // (VP-002).
                    *cache = self.tasks.get(index).map(|task| {
                        let text = format!("{}  {} \u{2192} {}", task.label, task.start, task.end);
                        let metrics = context.measure_text(&text, font);
                        GanttReadoutCache {
                            task: index,
                            revision,
                            font: font.clone(),
                            text,
                            width: metrics.width as i32 + 10,
                            height: metrics.height.max(1) as i32 + 8,
                        }
                    });
                }
                if let Some(cached) = cache.as_ref() {
                    let width = cached.width;
                    let height = cached.height;
                    let x = (self.hover_position.x + 12)
                        .min(rect.x + rect.width as i32 - width)
                        .max(rect.x);
                    let y = (self.hover_position.y + 12)
                        .min(rect.y + rect.height as i32 - height)
                        .max(rect.y);
                    let bubble = Rect::new(x, y, width.max(1) as u32, height.max(1) as u32);
                    context.fill_rect(bubble, background);
                    context.draw_rect(bubble, border);
                    context.draw_text_line_ellipsis(
                        bubble,
                        &cached.text,
                        font,
                        text_color,
                        HorizontalAlignment::Left,
                    );
                }
            }
        }
        // Tab focus must be visible on the chart as on every other control (W5-38).
        let radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, rect, radius);
        crate::veil_if_disabled(&self.base, context);
    }
}

// The three companion controls live in the sibling `gantt_companions` module folder so this
// file
// stays under the 2000-line production limit (principle #9). Aliasing the sibling
// keeps both their historical module path (`gantt_widget::companions`) and their
// re-exported names (`gantt_widget::TimelineAxis` and friends) unchanged.
pub(crate) use super::gantt_companions as companions;
pub use companions::{
    DateFormat, Dependency, DependencyEditor, GanttTaskGrid, TaskColumn, TimelineAxis,
    AXIS_MAX_ZOOM, AXIS_MIN_ZOOM,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn sample_tasks() -> Vec<GanttTask> {
        vec![
            GanttTask::new("t1", "Design", 0, 10, 100),
            GanttTask::new("t2", "Build", 8, 22, 60),
            GanttTask::new("t3", "Verify", 20, 30, 20),
        ]
    }

    #[test]
    fn set_tasks_recomputes_viewport() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());

        assert_eq!(gantt.viewport(), (0, 30));
        assert_eq!(gantt.tasks().len(), 3);
    }

    #[test]
    fn selecting_task_emits_signal() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());

        let selected = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = selected.clone();
        gantt.task_selected.connect(move |id| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(id.as_ref().clone());
            }
        });

        assert!(gantt.select_index(1));
        assert_eq!(gantt.selected_id(), Some("t2"));

        let got = selected.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(got, vec!["t2".to_string()]);
    }

    #[test]
    fn wheel_zoom_changes_viewport_span() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());

        let before = gantt.viewport();
        gantt.handle_event(&Event::wheel(0, -120, 0));
        let after_in = gantt.viewport();
        assert!((after_in.1 - after_in.0) < (before.1 - before.0));

        gantt.handle_event(&Event::wheel(0, 120, 0));
        let after_out = gantt.viewport();
        assert!((after_out.1 - after_out.0) >= (after_in.1 - after_in.0));
    }

    #[test]
    fn new_creates_default_state() {
        let gantt = GanttWidget::new(Rect::new(0, 0, 800, 600));
        assert!(gantt.tasks().is_empty());
        assert_eq!(gantt.selected_id(), None);
        assert_eq!(gantt.viewport(), (0, 100));
    }

    #[test]
    fn task_creation_validates_end_gt_start() {
        let task = GanttTask::new("t1", "Task", 10, 5, 50);
        assert!(task.end > task.start);
        assert_eq!(task.start, 10);
        assert_eq!(task.end, 11); // end clamped to start + 1
    }

    #[test]
    fn progress_clamp_upper_bound() {
        let task = GanttTask::new("t1", "Task", 0, 10, 200);
        assert_eq!(task.progress, 100);
    }

    #[test]
    fn progress_clamp_lower_bound() {
        // Progress is u8, so 0 is the minimum. Just check behavior.
        let task = GanttTask::new("t1", "Task", 0, 10, 0);
        assert_eq!(task.progress, 0);
    }

    #[test]
    fn select_index_out_of_bounds_returns_false() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 800, 600));
        gantt.set_tasks(sample_tasks());
        assert!(!gantt.select_index(10));
        assert_eq!(gantt.selected_id(), None);
    }

    #[test]
    fn select_index_duplicate_guard() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 800, 600));
        gantt.set_tasks(sample_tasks());
        assert!(gantt.select_index(0));
        assert_eq!(gantt.selected_id(), Some("t1"));

        let emitted = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = emitted.clone();
        gantt.task_selected.connect(move |id| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(id.as_ref().clone());
            }
        });
        gantt.select_index(0);
        let got = emitted.lock().ok().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(got.len(), 1); // note: select_index always emits even if same
                                  // This is the existing behavior - select_index does not guard
    }

    #[test]
    fn set_viewport_updates_range() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 800, 600));
        gantt.set_viewport(50, 150);
        assert_eq!(gantt.viewport(), (50, 150));
    }

    #[test]
    fn set_viewport_maintains_min_span() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 800, 600));
        gantt.set_viewport(10, 10);
        assert_eq!(gantt.viewport(), (10, 11));
    }

    #[test]
    fn empty_tasks_returns_default_viewport() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 800, 600));
        gantt.set_tasks(vec![]);
        assert!(gantt.tasks().is_empty());
        assert_eq!(gantt.selected_id(), None);
        assert_eq!(gantt.viewport(), (0, 100));
    }

    #[test]
    fn zoom_with_zero_factor_does_nothing() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 800, 600));
        gantt.set_tasks(sample_tasks());
        let before = gantt.viewport();
        gantt.zoom(0.0);
        assert_eq!(gantt.viewport(), before);
    }

    /// A milestone is an instant, so it is a diamond and not a bar.
    ///
    /// # The defect this pins
    ///
    /// The widget could only express a **range**: every `GanttTask` was a bar and
    /// [`GanttTask::new`] widened a reversed range to `start + 1`. A schedule's milestones -- the
    /// sign-off, the release, the review -- are single instants, so the only way to draw one was a
    /// one-unit-wide bar, which states that the milestone took a unit of time. The assertion is on
    /// the **pixels**: a diamond and a bar of the same centre must not produce the same document,
    /// and the milestone's ink must be *narrower* than a bar spanning the same row would be.
    #[test]
    fn a_milestone_is_a_diamond_rather_than_a_bar() {
        use rust_widgets::widget::svg::render_to_svg;
        let _theme_guard = rust_widgets::style::theme_test_guard();

        let milestone = GanttTask::milestone("m1", "Sign-off", 10);
        assert!(milestone.milestone, "the constructor marks it");
        assert_eq!(
            milestone.start, milestone.end,
            "a milestone is an instant, so its range has no width"
        );

        // The same instant drawn as an ordinary bar, for comparison.
        let as_bar = GanttTask::new("b1", "Sign-off", 10, 10, 0);
        assert!(as_bar.end > as_bar.start, "a bar always spans something");

        let mut diamond = GanttWidget::new(Rect::new(0, 0, 400, 60));
        diamond.set_tasks(vec![milestone]);
        let diamond_svg = render_to_svg(&mut diamond);

        let mut bar = GanttWidget::new(Rect::new(0, 0, 400, 60));
        bar.set_tasks(vec![as_bar]);
        let bar_svg = render_to_svg(&mut bar);

        assert_ne!(diamond_svg, bar_svg, "a milestone must not be drawn as a bar");
        // The diamond is a `<path>` and a bar is a `<rect>`. That difference is asserted directly,
        // because `assert_ne!` alone is satisfied by *anything* differing -- including a milestone
        // that paints no shape at all. It was checked: knocking out the `DrawPath` above left this
        // test green until these two lines existed.
        assert!(
            diamond_svg.contains("<path"),
            "the milestone is drawn as a closed diamond: {diamond_svg}"
        );
        assert!(
            rust_widgets::widget::svg::first_shape_bounds(&bar_svg).is_none(),
            "an ordinary bar is a rectangle, not a path: {bar_svg}"
        );
        // And the diamond is centred on the milestone's instant rather than on the bar's left edge.
        // Both shapes are compared through the **same** projection, so the assertion is about the
        // shape's placement and not about two independently-scraped coordinates: a bar and a diamond
        // for the same instant must share a centre.
        let (diamond_left, _, diamond_right, _) =
            rust_widgets::widget::svg::first_shape_bounds(&diamond_svg)
                .expect("the diamond's bounds");
        let diamond_centre = (diamond_left + diamond_right) / 2;
        let (bar_left, bar_right) = bar_horizontal_span(&bar_svg);
        // The diamond is centred on the instant, and the bar *starts* at it: `project_x` maps the
        // instant to one x, the diamond straddles it and the bar begins there and runs right. So the
        // two are compared as centre-vs-left-edge -- asserting centre-vs-centre would have been
        // asserting that a bar is symmetric about its start, which it is not.
        assert!(
            (diamond_centre - bar_left).abs() <= 2,
            "the diamond is centred on the instant and the bar starts at it: \
             diamond={diamond_left}..{diamond_right} centre={diamond_centre} bar starts {bar_left}"
        );
        assert!(
            bar_right > bar_left,
            "the bar spans forward from the instant: bar={bar_left}..{bar_right}"
        );
    }

    /// The horizontal span of the task **bar**: the shortest plain rectangle in the document.
    ///
    /// The control fills its whole box with a background first, so "the first plain rect" is the
    /// control, not the bar -- which is why this picks the narrowest one instead. That is a property
    /// of a gantt with one row and one short task, and the assertion above reports both spans so a
    /// future geometry change is diagnosable rather than mysterious.
    fn bar_horizontal_span(svg: &str) -> (i32, i32) {
        svg.split("<rect ")
            .filter(|chunk| !chunk.contains("rx=\"") && chunk.contains("width=\""))
            .filter_map(|chunk| {
                let x = chunk.split("x=\"").nth(1)?.split('"').next()?.parse::<i32>().ok()?;
                let w = chunk.split("width=\"").nth(1)?.split('"').next()?.parse::<i32>().ok()?;
                Some((x, x + w, w))
            })
            .min_by_key(|(_, _, w)| *w)
            .map(|(x, x2, _)| (x, x2))
            .unwrap_or((0, 0))
    }

    /// The "now" line appears only when the caller says where now is, and only inside the viewport.
    ///
    /// # The defect this pins
    ///
    /// There was no "now" mark at all. A gantt is read against the present -- the question it
    /// answers is where the plan stands against today -- so without this the reader has to compare
    /// the axis against the wall clock by eye. The assertion is on the painted document, and it
    /// checks all three states, because "drawn" and "not drawn" are the whole feature: off the
    /// viewport must be silent, on the viewport must lay ink, and the ink must differ from the
    /// no-marker case.
    #[test]
    fn the_now_line_is_drawn_only_where_it_belongs() {
        use rust_widgets::widget::svg::render_to_svg;
        let _theme_guard = rust_widgets::style::theme_test_guard();

        let tasks = || vec![GanttTask::new("t1", "Design", 0, 10, 100)];

        let mut unset = GanttWidget::new(Rect::new(0, 0, 400, 60));
        unset.set_tasks(tasks());
        assert_eq!(unset.today(), None, "nothing is marked until the caller says so");
        let unset_svg = render_to_svg(&mut unset);

        let mut marked = GanttWidget::new(Rect::new(0, 0, 400, 60));
        marked.set_tasks(tasks());
        marked.set_today(Some(5));
        assert_eq!(marked.today(), Some(5), "and it reports what was set");
        let marked_svg = render_to_svg(&mut marked);
        assert_ne!(
            marked_svg, unset_svg,
            "a marked \"now\" must lay ink, or the marker is not drawn at all"
        );

        // Outside the viewport it must be silent: `project_x` extrapolates, so an unguarded line
        // would be drawn confidently at a position the axis does not span.
        let mut outside = GanttWidget::new(Rect::new(0, 0, 400, 60));
        outside.set_tasks(tasks());
        outside.set_today(Some(9_999));
        let outside_svg = render_to_svg(&mut outside);
        assert_eq!(
            outside_svg, unset_svg,
            "a \"now\" outside the viewport must paint nothing extra"
        );
    }

    /// A dependency is a link between two bars, resolved by id and drawn as an elbow.
    ///
    /// # The defect this pins
    ///
    /// `GanttTask` had four fields and none of them related two tasks, so the widget drew a set of
    /// bars with no structure between them -- a bar chart with a time axis. The assertion is that the
    /// elbowing ink is *added* by the declaration (a dependency-free schedule paints less) and that a
    /// **dangling id is skipped rather than drawn**: a caller editing a schedule transiently holds
    /// ids that name nothing, and a link to nowhere would be a line with no bar at either end.
    #[test]
    fn a_dependency_draws_an_elbow_and_a_dangling_one_is_skipped() {
        use rust_widgets::widget::svg::render_to_svg;
        let _theme_guard = rust_widgets::style::theme_test_guard();

        let linked = || {
            vec![
                GanttTask::new("a", "Design", 0, 10, 100),
                GanttTask::new("b", "Build", 14, 24, 0).depends_on(["a"]),
            ]
        };
        let unlinked = || {
            vec![GanttTask::new("a", "Design", 0, 10, 100), GanttTask::new("b", "Build", 14, 24, 0)]
        };

        let mut with = GanttWidget::new(Rect::new(0, 0, 400, 80));
        with.set_tasks(linked());
        let with_svg = render_to_svg(&mut with);

        let mut without = GanttWidget::new(Rect::new(0, 0, 400, 80));
        without.set_tasks(unlinked());
        let without_svg = render_to_svg(&mut without);
        assert_ne!(
            with_svg, without_svg,
            "declaring a dependency must change the picture, or it is stored and never read"
        );

        // A dependency naming a task that does not exist is skipped: a transient edit state must not
        // paint a line to nowhere, and it must not panic.
        let mut dangling = GanttWidget::new(Rect::new(0, 0, 400, 80));
        dangling.set_tasks(vec![GanttTask::new("b", "Build", 14, 24, 0).depends_on(["missing"])]);
        let dangling_svg = render_to_svg(&mut dangling);
        let mut bare = GanttWidget::new(Rect::new(0, 0, 400, 80));
        bare.set_tasks(vec![GanttTask::new("b", "Build", 14, 24, 0)]);
        let bare_svg = render_to_svg(&mut bare);
        assert_eq!(
            dangling_svg, bare_svg,
            "a dependency that names no task must paint nothing rather than a line to nowhere"
        );
    }

    #[test]
    fn critical_path_is_the_longest_duration_chain() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            // 0..10 (10 units) → 10..40 (30) → 40..45 (5): total 45.
            GanttTask::new("a", "Design", 0, 10, 100),
            GanttTask::new("b", "Build", 10, 40, 0).depends_on(["a"]),
            GanttTask::new("c", "Ship", 40, 45, 0).depends_on(["b"]),
            // A short side branch: 2 units, not critical.
            GanttTask::new("x", "Side", 0, 2, 0),
        ]);

        assert_eq!(gantt.critical_path(), vec!["a".to_string(), "b".to_string(), "c".to_string()]);

        // The property is what turns the highlight on; reading it is the switch's own state.
        gantt.set("show_critical_path", CapabilityValue::Bool(true)).expect("bool accepted");
        assert!(gantt.show_critical_path());
    }

    #[test]
    fn critical_path_names_nothing_when_every_task_is_zero_length_and_isolated() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![GanttTask::milestone("m", "Start", 5)]);
        assert!(
            gantt.critical_path().is_empty(),
            "one instant is not a chain, and naming it would be an invented claim"
        );
    }

    #[test]
    fn a_dependency_cycle_has_no_critical_path() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("a", "A", 0, 10, 0).depends_on(["b"]),
            GanttTask::new("b", "B", 10, 20, 0).depends_on(["a"]),
        ]);
        assert!(
            gantt.critical_path().is_empty(),
            "a cycle has no longest chain; reporting one would hide the caller's error"
        );
    }

    #[test]
    fn viewport_changed_fires_on_zoom_and_on_task_replacement() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let ranges = Arc::new(Mutex::new(Vec::<(i64, i64)>::new()));
        let sink = ranges.clone();
        gantt.viewport_changed.connect(move |range| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*range);
            }
        });

        gantt.handle_event(&Event::wheel(0, -120, 0));
        gantt.set_tasks(sample_tasks());

        let got = ranges.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert!(got.len() >= 2, "both changes must be reported, got {got:?}");
        assert!(got[0].1 - got[0].0 < 30, "the zoom must shrink the range: {:?}", got[0]);
    }

    #[test]
    fn dragging_a_bars_right_edge_resizes_and_reports_start_and_finish() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let started = Arc::new(Mutex::new(Vec::<String>::new()));
        let finished = Arc::new(Mutex::new(Vec::<String>::new()));
        let start_sink = started.clone();
        let finish_sink = finished.clone();
        gantt.task_resize_started.connect(move |id| {
            if let Ok(mut guard) = start_sink.lock() {
                guard.push(id.as_ref().clone());
            }
        });
        gantt.task_resize_finished.connect(move |id| {
            if let Ok(mut guard) = finish_sink.lock() {
                guard.push(id.as_ref().clone());
            }
        });

        let (track_x, track_w) = gantt.track_geometry();
        let task = &gantt.tasks()[0];
        let x1 = gantt.project_x(task.end, track_x, track_w);
        let y = gantt.lane_rect(0).y + 10;
        gantt.handle_event(&Event::mouse_press(x1 - 1, y, 1));
        gantt.handle_event(&Event::mouse_move(x1 + 20, y));
        gantt.handle_event(&Event::mouse_release(x1 + 20, y, 1, 0));

        assert!(
            gantt.tasks()[0].end > 10,
            "the end edge must move: end is {}",
            gantt.tasks()[0].end
        );
        assert_eq!(gantt.tasks()[0].start, 0, "resizing the end pins the start");
        assert_eq!(
            started.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec!["t1".to_string()]
        );
        assert_eq!(
            finished.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec!["t1".to_string()]
        );
    }

    /// A single-finger touch drag resizes a bar just like the mouse drag.
    #[cfg(feature = "touch")]
    #[test]
    fn touch_drag_resizes_a_bar_and_reports_finish() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let finished = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = finished.clone();
        gantt.task_resize_finished.connect(move |id| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(id.as_ref().clone());
            }
        });
        let (track_x, track_w) = gantt.track_geometry();
        let task = &gantt.tasks()[0];
        let x1 = gantt.project_x(task.end, track_x, track_w);
        let y = gantt.lane_rect(0).y + 10;
        gantt.handle_event(&Event::TouchBegin { pos: Point::new(x1 - 1, y), touch_id: 1 });
        gantt.handle_event(&Event::TouchMove { pos: Point::new(x1 + 20, y), touch_id: 1 });
        gantt.handle_event(&Event::TouchEnd { pos: Point::new(x1 + 20, y), touch_id: 1 });
        assert!(gantt.tasks()[0].end > 10, "the end edge moved under touch");
        assert_eq!(gantt.tasks()[0].start, 0, "resizing the end pins the start");
        assert_eq!(
            finished.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec!["t1".to_string()]
        );
    }

    #[test]
    fn dragging_the_progress_strip_changes_progress_without_moving_the_bar() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let (track_x, track_w) = gantt.track_geometry();
        let (start, end) = {
            let task = &gantt.tasks()[0];
            (task.start, task.end)
        };
        let x0 = gantt.project_x(start, track_x, track_w);
        let x1 = gantt.project_x(end, track_x, track_w);
        let lane_y = gantt.lane_rect(0).y;
        let bar_bottom = lane_y + gantt.row_height() as i32 - 6;
        // Halfway across the bottom strip: the bar's 100 % becomes 50 %.
        let mid = x0 + (x1 - x0) / 2;
        gantt.handle_event(&Event::mouse_press(mid, bar_bottom, 1));
        gantt.handle_event(&Event::mouse_release(mid, bar_bottom, 1, 0));

        let task = &gantt.tasks()[0];
        assert_eq!((task.start, task.end), (start, end), "progress must not move the bar");
        assert!((task.progress as i32 - 50).abs() <= 1, "progress was {}", task.progress);
    }

    #[test]
    fn dependency_lookup_is_indexed_and_survives_task_replacement() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        assert_eq!(gantt.id_index.get("t3").copied(), Some(2));
        gantt.set_tasks(vec![GanttTask::new("only", "Only", 0, 5, 0)]);
        assert_eq!(gantt.id_index.get("t3"), None);
        assert_eq!(gantt.id_index.get("only").copied(), Some(0));
    }

    // ── COMP-14: gantt companions ──────────────────────────────────────────

    #[test]
    fn axis_pixel_and_date_round_trip() {
        let axis = TimelineAxis::new(Rect::new(0, 0, 320, 24));
        for date in [0, 25, 50, 75, 100] {
            let x = axis.date_to_pixel(date);
            assert_eq!(axis.pixel_to_date(x), date, "date {date} round-trips through x={x}");
        }
        // A pixel round-trip is limited by the axis resolution: one pixel can stand
        // for more than one unit, so the value may move by at most one pixel.
        for x in [8, 84, 160, 236, 312] {
            let date = axis.pixel_to_date(x);
            assert!((axis.date_to_pixel(date) - x).abs() <= 1, "x={x} drifted");
        }
        // Outside the track clamps to the ends.
        assert_eq!(axis.pixel_to_date(-100), 0);
        assert_eq!(axis.pixel_to_date(10_000), 100);
    }

    #[test]
    fn axis_zoom_changes_the_range_and_reports_it() {
        let mut axis = TimelineAxis::new(Rect::new(0, 0, 320, 24));
        let ranges = Arc::new(Mutex::new(Vec::<(i64, i64)>::new()));
        let sink = ranges.clone();
        axis.scale_changed.connect(move |range| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*range);
            }
        });

        assert!(axis.set_zoom_level(2.0));
        assert_eq!(axis.range(), (25, 75));
        assert!((axis.zoom_level() - 2.0).abs() < f32::EPSILON);
        assert!(!axis.set_zoom_level(2.0), "an unchanged level is a no-op");
        assert!(!axis.set_zoom_level(f32::NAN), "non-finite levels are refused");

        assert!(axis.set_zoom_level(0.0));
        assert!((axis.zoom_level() - AXIS_MIN_ZOOM).abs() < f32::EPSILON);
        assert_eq!(axis.range(), (-150, 250));

        assert!(axis.set_zoom_level(1000.0));
        assert!((axis.zoom_level() - AXIS_MAX_ZOOM).abs() < f32::EPSILON);

        // `set_range` is the explicit path and returns to 1:1.
        axis.set_range(10, 20);
        assert_eq!(axis.range(), (10, 20));
        assert!((axis.zoom_level() - 1.0).abs() < f32::EPSILON);

        let got = ranges.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(
            got,
            vec![(25, 75), (-150, 250), (49, 51), (10, 20)],
            "each committed change reports its range once"
        );
    }

    #[test]
    fn axis_formats_numeric_and_iso_labels() {
        let mut axis = TimelineAxis::new(Rect::new(0, 0, 320, 24));
        assert_eq!(axis.format_tick(42), "42");
        assert_eq!(axis.date_format(), DateFormat::Numeric);

        axis.set_date_format(DateFormat::IsoDate);
        assert_eq!(axis.format_tick(0), "1970-01-01");
        assert_eq!(axis.format_tick(31), "1970-02-01");
        assert_eq!(axis.format_tick(-1), "1969-12-31");

        axis.set("date_format", CapabilityValue::String("numeric".into()))
            .expect("numeric is a published token");
        assert_eq!(axis.date_format(), DateFormat::Numeric);
        assert!(axis.set("date_format", CapabilityValue::String("strftime".into())).is_err());
    }

    #[test]
    fn axis_ticks_cover_the_range_with_the_requested_density() {
        let mut axis = TimelineAxis::new(Rect::new(0, 0, 320, 24));
        axis.set_tick_density(4);
        let ticks = axis.ticks();
        assert_eq!(ticks.len(), 5);
        assert_eq!(ticks.first().map(|(value, _)| *value), Some(0));
        assert_eq!(ticks.last().map(|(value, _)| *value), Some(100));
        assert!(ticks.windows(2).all(|pair| pair[0].1 < pair[1].1), "left to right");

        // A span smaller than the density collapses duplicate ticks instead of
        // painting several labels on one pixel.
        axis.set_range(0, 2);
        axis.set_tick_density(8);
        assert!(axis.ticks().len() <= 3);
    }

    #[test]
    fn axis_properties_round_trip() {
        let mut axis = TimelineAxis::new(Rect::new(0, 0, 320, 24));
        axis.set("tick_density", CapabilityValue::UInt(3)).expect("density");
        axis.set("range_end", CapabilityValue::Int(60)).expect("range end");
        assert_eq!(axis.range(), (0, 60));
        assert_eq!(axis.get("tick_density").unwrap(), CapabilityValue::UInt(3));
        assert_eq!(axis.get("range_end").unwrap(), CapabilityValue::Int(60));
        assert!(axis.set("range", CapabilityValue::Int(1)).is_err());

        axis.set("zoom_level", CapabilityValue::Float(2.0)).expect("zoom");
        assert_eq!(axis.range(), (15, 45));
        assert!((axis.zoom_level() - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn dependency_editor_adds_rejects_and_removes() {
        let mut editor = DependencyEditor::new(Rect::new(0, 0, 260, 160));
        let added = Arc::new(Mutex::new(Vec::<Dependency>::new()));
        let sink = added.clone();
        editor.dependency_added.connect(move |dependency| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(dependency.as_ref().clone());
            }
        });
        let removed = Arc::new(Mutex::new(Vec::<Dependency>::new()));
        let sink = removed.clone();
        editor.dependency_removed.connect(move |dependency| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(dependency.as_ref().clone());
            }
        });

        assert!(editor.add_dependency(Dependency::new("a", "b")));
        assert!(editor.add_dependency(Dependency::new("b", "c")));
        assert!(!editor.add_dependency(Dependency::new("b", "c")), "duplicates are refused");
        assert!(!editor.add_dependency(Dependency::new("a", "a")), "self-edges are refused");
        assert_eq!(editor.dependencies().len(), 2);

        assert!(editor.remove_dependency(&Dependency::new("a", "b")));
        assert!(!editor.remove_dependency(&Dependency::new("a", "b")));
        assert_eq!(editor.dependencies().to_vec(), vec![Dependency::new("b", "c")]);

        let added = added.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(added, vec![Dependency::new("a", "b"), Dependency::new("b", "c")]);
        let removed = removed.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(removed, vec![Dependency::new("a", "b")]);
    }

    #[test]
    fn dependency_editor_set_dependencies_sanitises_the_list() {
        let mut editor = DependencyEditor::new(Rect::new(0, 0, 260, 160));
        editor.set_dependencies(vec![
            Dependency::new("a", "b"),
            Dependency::new("a", "b"),
            Dependency::new("c", "c"),
            Dependency::new("b", "c"),
        ]);
        assert_eq!(
            editor.dependencies().to_vec(),
            vec![Dependency::new("a", "b"), Dependency::new("b", "c")]
        );
    }

    #[test]
    fn dependency_editor_hit_tests_rows_and_reports_selection() {
        let mut editor = DependencyEditor::new(Rect::new(0, 0, 260, 160));
        assert!(editor.add_dependency(Dependency::new("a", "b")));
        assert!(editor.add_dependency(Dependency::new("b", "c")));

        let (start, end) = editor.link_geometry(0).expect("row 0 is visible");
        let midpoint = Point::new((start.x + end.x) / 2, start.y);
        assert_eq!(editor.hit_link(midpoint), Some(0));
        let second = editor.link_geometry(1).expect("row 1 is visible");
        assert_eq!(editor.hit_link(Point::new(second.0.x, second.0.y)), Some(1));
        assert_eq!(editor.hit_link(Point::new(5, 5)), None);
        assert_eq!(editor.link_geometry(2), None);

        let selected = Arc::new(Mutex::new(Vec::<Dependency>::new()));
        let sink = selected.clone();
        editor.link_selected.connect(move |dependency| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(dependency.as_ref().clone());
            }
        });

        editor.handle_event(&Event::mouse_press(midpoint.x, midpoint.y, 1));
        assert_eq!(
            selected.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![Dependency::new("a", "b")]
        );

        editor.set_editable(false);
        editor.handle_event(&Event::mouse_press(midpoint.x, midpoint.y, 1));
        assert_eq!(
            selected.lock().ok().map(|guard| guard.clone()).unwrap_or_default().len(),
            1,
            "a read-only editor does not select"
        );
    }

    #[test]
    fn dependency_editor_properties_round_trip() {
        let mut editor = DependencyEditor::new(Rect::new(0, 0, 260, 160));
        assert_eq!(editor.get("editable").unwrap(), CapabilityValue::Bool(true));
        editor.set("editable", CapabilityValue::Bool(false)).expect("editable");
        assert!(!editor.editable());
        assert!(editor.set("dependencies", CapabilityValue::UInt(0)).is_err());
        assert_eq!(editor.get("dependencies").unwrap(), CapabilityValue::UInt(0));
    }

    /// The mounted axis is a view of the viewport: painting it leaves both on the same range.
    #[test]
    fn the_mounted_axis_follows_the_viewport() {
        use rust_widgets::render::{PaintBackend, SoftwarePaintBackend};
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_show_time_axis(true);
        gantt.set_tasks(sample_tasks());
        let mut backend = SoftwarePaintBackend::new(rust_widgets::core::Size::new(700, 180), 1.0);
        backend.begin_frame(Color::WHITE);
        {
            let mut context = RenderContext::new(&mut backend);
            gantt.draw(&mut context);
        }
        backend.end_frame();
        assert_eq!(gantt.timeline_axis().range(), gantt.viewport());
        gantt.set_viewport(5, 25);
        assert_eq!(gantt.timeline_axis().range(), gantt.viewport(), "a zoom is reflected");
    }

    /// Dependency editing lives on the chart: additions/removals and a press are re-emitted by the
    /// widget, not only by the child editor a caller never mounted itself.
    #[test]
    fn dependency_edits_and_selection_reach_the_chart() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        let added = Arc::new(Mutex::new(Vec::<Dependency>::new()));
        let removed = Arc::new(Mutex::new(Vec::<Dependency>::new()));
        let selected = Arc::new(Mutex::new(Vec::<Dependency>::new()));

        let sink = added.clone();
        gantt.dependency_added.connect(move |edge| {
            if let Ok(mut guard) = sink.lock() {
                guard.push((*edge).clone());
            }
        });
        let sink = removed.clone();
        gantt.dependency_removed.connect(move |edge| {
            if let Ok(mut guard) = sink.lock() {
                guard.push((*edge).clone());
            }
        });
        let sink = selected.clone();
        gantt.link_selected.connect(move |edge| {
            if let Ok(mut guard) = sink.lock() {
                guard.push((*edge).clone());
            }
        });

        assert!(gantt.add_dependency("a", "b"));
        assert!(!gantt.add_dependency("a", "b"), "a duplicate is refused by the editor");
        assert_eq!(
            added.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![Dependency::new("a", "b")]
        );

        gantt.set_show_dependency_editor(true);
        // The editor is 220 px wide on the right; row 0 begins below its caption.
        gantt.handle_event(&Event::mouse_press(520, 30, 1));
        assert_eq!(
            selected.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![Dependency::new("a", "b")]
        );

        assert!(gantt.remove_dependency("a", "b"));
        assert!(!gantt.remove_dependency("a", "b"));
        assert_eq!(
            removed.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![Dependency::new("a", "b")]
        );
    }

    /// Delete on a focused chart forwards to the mounted editor and re-emits the removal.
    #[test]
    fn delete_key_removes_the_selected_dependency_on_the_chart() {
        use rust_widgets::event::FocusReason;
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        assert!(gantt.add_dependency("a", "b"));
        gantt.set_show_dependency_editor(true);
        let removed = Arc::new(Mutex::new(Vec::<Dependency>::new()));
        let sink = removed.clone();
        gantt.dependency_removed.connect(move |edge| {
            if let Ok(mut guard) = sink.lock() {
                guard.push((*edge).clone());
            }
        });

        gantt.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        gantt.handle_event(&Event::mouse_press(520, 30, 1));
        gantt.handle_event(&Event::key_press(key_codes::DELETE, 0));

        assert!(gantt.dependency_editor().dependencies().is_empty());
        assert_eq!(
            removed.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![Dependency::new("a", "b")]
        );
    }

    /// The editor's edge list can be rebuilt from the tasks' two dependency spellings.
    #[test]
    fn dependencies_sync_from_tasks() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("t1", "Design", 0, 5, 0),
            GanttTask::new("t2", "Build", 5, 10, 0).depends_on(["t1"]),
        ]);
        gantt.sync_dependencies_from_tasks();
        assert_eq!(gantt.dependency_editor().dependencies(), &[Dependency::new("t1", "t2")]);
    }

    /// The schedule round-trips through the `tasks` records property, including every typed
    /// dependency kind (the `dependencies` field is the `<id>:<fts|sts|ftf>` token list).
    #[test]
    fn tasks_round_trip_through_records_with_every_dependency_kind() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        let mut build = GanttTask::new("b", "Build", 5, 10, 50);
        build
            .dependencies
            .push(GanttDependency { id: "a".into(), kind: DependencyKind::StartToStart });
        build
            .dependencies
            .push(GanttDependency { id: "c".into(), kind: DependencyKind::FinishToFinish });
        let mut ship = GanttTask::new("c", "Ship", 10, 14, 0);
        ship.depends_on.push("a".into());
        gantt.set_tasks(vec![
            GanttTask::new("a", "Design", 0, 5, 100),
            build,
            ship,
            GanttTask::milestone("m", "Release", 14),
        ]);

        let records = gantt.get("tasks").unwrap();
        let CapabilityValue::Records(list) = &records else {
            panic!("tasks must be records");
        };
        let tokens = |id: &str| -> Vec<String> {
            list.items()
                .iter()
                .find(|row| row.get("id") == Some(&CapabilityValue::String(id.to_string())))
                .and_then(|row| row.get("dependencies"))
                .map(|value| match value {
                    CapabilityValue::Tuple(items) => items
                        .iter()
                        .filter_map(|item| match item {
                            CapabilityValue::String(token) => Some(token.clone()),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                })
                .unwrap_or_default()
        };
        assert_eq!(tokens("b"), ["a:sts", "c:ftf"]);
        assert_eq!(tokens("c"), ["a:fts"]);

        let mut target = GanttWidget::new(Rect::new(0, 0, 700, 180));
        target.set("tasks", records.clone()).expect("tasks writable");
        assert_eq!(target.get("tasks").unwrap(), records);
        assert_eq!(target.tasks().len(), 4);
        // The milestone kept its single instant rather than being widened to a bar.
        let milestone = target.tasks().iter().find(|task| task.id == "m").expect("milestone");
        assert!(milestone.milestone);
        assert_eq!(milestone.start, milestone.end);
        // The write re-syncs the editor, so it lists the edges the schedule now declares.
        assert_eq!(target.dependency_editor().dependencies().len(), 3);
    }

    /// A token whose suffix is not a relationship kind is an id that happens to contain a colon.
    #[test]
    fn an_unknown_dependency_suffix_stays_part_of_the_id() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        let row = rust_widgets::widget::capability::RecordValue::new()
            .with("id", CapabilityValue::String("b".into()))
            .with("label", CapabilityValue::String("Build".into()))
            .with("start", CapabilityValue::Int(5))
            .with("end", CapabilityValue::Int(9))
            .with(
                "dependencies",
                CapabilityValue::Tuple(vec![CapabilityValue::String("a:weird".into())]),
            );
        let list =
            rust_widgets::widget::capability::RecordList::from_items(&GANTT_TASK_SCHEMA, vec![row]);
        gantt.set("tasks", CapabilityValue::Records(list)).expect("writable");
        assert_eq!(
            gantt.tasks()[0].dependencies,
            vec![GanttDependency { id: "a:weird".into(), kind: DependencyKind::FinishToStart }]
        );
    }

    /// The list-valued command is the payload-free spelling of the property write.
    #[test]
    fn set_tasks_command_reports_a_missing_payload() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        assert_eq!(gantt.command("set_tasks"), Err(CapabilityAccessError::OutOfRange));
    }

    /// SP-019: the start-to-finish relationship round-trips through its token.
    #[test]
    fn start_to_finish_dependency_round_trips() {
        assert_eq!(DependencyKind::StartToFinish.token(), "stf");
        assert_eq!(DependencyKind::from_token("stf"), Some(DependencyKind::StartToFinish));
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        let mut follower = GanttTask::new("b", "Build", 5, 9, 0);
        follower
            .dependencies
            .push(GanttDependency { id: "a".into(), kind: DependencyKind::StartToFinish });
        gantt.set_tasks(vec![GanttTask::new("a", "Design", 0, 4, 100), follower]);
        let tokens = match gantt.get("tasks").expect("readable") {
            CapabilityValue::Records(records) => records
                .items()
                .iter()
                .map(|record| match record.get("dependencies") {
                    Some(CapabilityValue::Tuple(items)) => items
                        .iter()
                        .filter_map(|item| match item {
                            CapabilityValue::String(token) => Some(token.clone()),
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                    _ => Vec::new(),
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        assert_eq!(tokens[1], ["a:stf"]);
    }

    /// SP-017: a press on empty plot pans the axis and release ends the pan.
    #[test]
    fn dragging_empty_plot_pans_the_timeline() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let before = gantt.viewport();
        // The first lane's bar spans x for 0..=10; the lane near the track's right edge is
        // empty plot.
        let lane = gantt.lane_rect(0);
        let (track_x, track_w) = gantt.track_geometry();
        let start = Point::new(track_x + track_w as i32 - 8, lane.y + 4);
        gantt.handle_event(&Event::mouse_press(start.x, start.y, 1));
        assert!(gantt.is_panning());
        gantt.handle_event(&Event::mouse_move(start.x - 100, start.y));
        let after = gantt.viewport();
        assert!(after.0 > before.0, "dragging left advances the window");
        assert_eq!(after.1 - after.0, before.1 - before.0, "the span is unchanged");
        gantt.handle_event(&Event::mouse_release(start.x - 100, start.y, 1, 0));
        assert!(!gantt.is_panning());
    }

    /// SP-018: a pointer-anchored zoom keeps the date under the pointer fixed.
    #[test]
    fn zoom_at_keeps_the_anchor_date_in_place() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let (track_x, track_w) = gantt.track_geometry();
        let x = track_x + track_w as i32 / 4;
        let (start, end) = gantt.viewport();
        let ratio = (x - track_x) as f64 / track_w as f64;
        let anchor = start as f64 + ratio * (end - start) as f64;

        gantt.zoom_at(2.0, x);

        let (start, end) = gantt.viewport();
        let anchor_after = start as f64 + ratio * (end - start) as f64;
        assert!(
            (anchor_after - anchor).abs() <= 1.0,
            "the anchored date stays within one axis unit: {anchor} vs {anchor_after}"
        );
        assert!(end - start < 30, "the window narrowed");
    }

    /// SP-020: the hierarchy is validated and its roll-up aggregates the descendants.
    #[test]
    fn task_hierarchy_indents_and_rolls_up() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("root", "Root", 0, 10, 100),
            GanttTask::new("child", "Child", 2, 6, 50),
            GanttTask::new("grand", "Grand", 7, 12, 0),
        ]);
        assert_eq!(gantt.task_depth(0), 0);
        assert!(gantt.set_task_parent("child", "root"));
        assert!(gantt.set_task_parent("grand", "child"));
        assert_eq!(gantt.task_depth(1), 1);
        assert_eq!(gantt.task_depth(2), 2);
        assert_eq!(gantt.task_children("root"), vec!["child"]);
        assert_eq!(gantt.task_parent("grand"), Some("child"));
        assert_eq!(gantt.task_rollup(0), Some((2, 12, 22)));
        assert_eq!(gantt.task_rollup(2), None, "a leaf has no summary");

        assert!(!gantt.set_task_parent("root", "grand"), "a cycle is refused");
        assert!(!gantt.set_task_parent("missing", "root"));
        assert!(gantt.clear_task_parent("grand"));
        assert_eq!(gantt.task_depth(2), 0);
    }

    /// The depth index is reused between draws and dropped whenever the hierarchy changes.
    #[test]
    fn task_depth_cache_is_reused_and_follows_hierarchy_edits() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("root", "Root", 0, 10, 100),
            GanttTask::new("child", "Child", 2, 6, 50),
            GanttTask::new("grand", "Grand", 7, 12, 0),
        ]);
        assert!(gantt.set_task_parent("child", "root"));
        assert!(gantt.set_task_parent("grand", "child"));
        assert_eq!((gantt.task_depth(0), gantt.task_depth(1), gantt.task_depth(2)), (0, 1, 2));
        let cached = {
            let cache = gantt.task_depth_cache.borrow();
            cache.as_ref().expect("the depth index was built").as_ptr()
        };
        assert_eq!(gantt.task_depth(2), 2);
        let reused = {
            let cache = gantt.task_depth_cache.borrow();
            cache.as_ref().expect("the depth index stays cached").as_ptr()
        };
        assert_eq!(cached, reused, "repeated reads reuse the depth index");

        assert!(gantt.set_task_parent("grand", "root"));
        assert_eq!(gantt.task_depth(2), 1, "a hierarchy edit invalidates the depth index");
        assert_eq!(gantt.add_task(GanttTask::new("leaf", "Leaf", 20, 24, 0)), 3);
        assert!(gantt.set_task_parent("leaf", "grand"));
        assert_eq!(gantt.task_depth(3), 2, "an added row joins the rebuilt index");
        assert!(gantt.clear_task_parent("child"));
        assert_eq!((gantt.task_depth(1), gantt.task_depth(2)), (0, 1));
    }

    /// A positive wheel delta moves the content down, so the visible rows move back.
    #[test]
    fn shift_wheel_scrolls_in_the_event_delta_direction() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 60));
        gantt.set_tasks(sample_tasks());
        assert_eq!(gantt.scroll_offset(), 0);

        // A negative delta scrolls forward through the list.
        gantt.handle_event(&Event::wheel(0, -120, 0x0001));
        assert_eq!(gantt.scroll_offset(), 1);
        // The opposite delta comes back.
        gantt.handle_event(&Event::wheel(0, 120, 0x0001));
        assert_eq!(gantt.scroll_offset(), 0);
    }

    /// A shrinking schedule must pull the scroll offset back into range, or the plot goes blank.
    #[test]
    fn removing_tasks_clamps_the_scroll_offset() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 60));
        gantt.set_tasks(sample_tasks());
        gantt.set_scroll_offset(1);
        assert_eq!(gantt.scroll_offset(), 1);

        gantt.remove_task(2);
        // Two rows fit in 60 px, so two tasks leave room for no offset at all.
        assert_eq!(gantt.scroll_offset(), 0);
        assert!(gantt.row_at(Point::new(80, 10)).is_some(), "the first row is still visible");
    }

    /// Removing the dragged row abandons the gesture, and removing a row above it shifts it up.
    #[test]
    fn removing_a_task_keeps_the_drag_index_honest() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let (track_x, track_w) = gantt.track_geometry();
        let x = gantt.project_x(15, track_x, track_w);
        let y = gantt.lane_rect(1).y + 10;
        gantt.handle_event(&Event::mouse_press(x, y, 1));
        assert_eq!(gantt.drag.as_ref().map(|drag| drag.task), Some(1));

        gantt.remove_task(0);
        assert_eq!(gantt.drag.as_ref().map(|drag| drag.task), Some(0), "the drag follows the row");

        gantt.handle_event(&Event::mouse_release(x, y, 1, 0));
        assert!(gantt.drag.is_none());

        // A fresh drag whose own row disappears is cancelled, not committed elsewhere.
        let x = gantt.project_x(15, track_x, track_w);
        let y = gantt.lane_rect(0).y + 10;
        gantt.handle_event(&Event::mouse_press(x, y, 1));
        assert!(gantt.drag.is_some());
        gantt.remove_task(0);
        assert!(gantt.drag.is_none(), "the dragged row is gone, so the drag is abandoned");
    }

    /// Replacing the schedule mid-gesture cancels it rather than naming a row of the new list.
    #[test]
    fn replacing_tasks_cancels_an_in_progress_drag() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let (track_x, track_w) = gantt.track_geometry();
        let x = gantt.project_x(5, track_x, track_w);
        let y = gantt.lane_rect(0).y + 10;
        gantt.handle_event(&Event::mouse_press(x, y, 1));
        assert!(gantt.drag.is_some());

        gantt.set_tasks(vec![GanttTask::new("other", "Other", 0, 5, 0)]);
        assert!(gantt.drag.is_none());
    }

    /// The editor is the whole edge list, so syncing back must delete an edge it no longer holds.
    #[test]
    fn syncing_tasks_from_the_editor_drops_a_removed_untyped_edge() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("a", "Design", 0, 5, 0),
            GanttTask::new("b", "Build", 5, 9, 0).depends_on(["a"]),
        ]);
        gantt.sync_dependencies_from_tasks();
        assert!(gantt.dependency_editor_mut().remove_dependency(&Dependency::new("a", "b")));
        gantt.sync_tasks_from_dependencies();

        assert!(gantt.tasks()[1].depends_on.is_empty(), "the removed untyped edge is gone");
        assert!(gantt.tasks()[1].dependencies.is_empty());

        // A finish-to-start edge added back keeps the untyped spelling; a typed one does not.
        assert!(gantt.dependency_editor_mut().add_dependency(Dependency::new("a", "b")));
        gantt.sync_tasks_from_dependencies();
        assert_eq!(gantt.tasks()[1].depends_on, [String::from("a")]);
        assert!(gantt.tasks()[1].dependencies.is_empty());
    }

    /// A read-only mounted editor selects nothing, and the chart must not report otherwise.
    #[test]
    fn a_read_only_editor_does_not_report_a_selection_through_the_chart() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        gantt.set_tasks(sample_tasks());
        assert!(gantt.add_dependency("t1", "t2"));
        gantt.set_show_dependency_editor(true);

        let selected = Arc::new(Mutex::new(Vec::<Dependency>::new()));
        let sink = selected.clone();
        gantt.link_selected.connect(move |edge| {
            if let Ok(mut guard) = sink.lock() {
                guard.push((*edge).clone());
            }
        });

        gantt.dependency_editor_mut().set_editable(false);
        gantt.handle_event(&Event::mouse_press(520, 30, 1));
        assert!(
            selected.lock().ok().map(|guard| guard.clone()).unwrap_or_default().is_empty(),
            "a read-only editor must not select"
        );

        gantt.dependency_editor_mut().set_editable(true);
        gantt.handle_event(&Event::mouse_press(520, 30, 1));
        assert_eq!(
            selected.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![Dependency::new("t1", "t2")]
        );
    }

    /// Extreme axis values are clamped rather than overflowing a debug-mode subtraction.
    #[test]
    fn extreme_viewport_and_task_values_do_not_panic() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_viewport(i64::MAX, i64::MAX);
        let (start, end) = gantt.viewport();
        assert!(end > start, "the viewport keeps its one-unit span");
        gantt.zoom(2.0);
        gantt.set_tasks(vec![GanttTask::new("edge", "Edge", i64::MAX, i64::MAX, 0)]);
        let (start, end) = gantt.viewport();
        assert!(end > start);
        assert_eq!(gantt.tasks()[0].start, i64::MAX);
        let _ = gantt.critical_path();

        // A schedule spanning the whole integer axis projects both ends without subtracting one
        // extreme from another in `i64`.
        gantt.set_tasks(vec![
            GanttTask::new("low", "Low", i64::MIN, i64::MIN, 0),
            GanttTask::new("high", "High", i64::MAX, i64::MAX, 0),
        ]);
        let (track_x, track_w) = gantt.track_geometry();
        let left = gantt.project_x(i64::MIN, track_x, track_w);
        let right = gantt.project_x(i64::MAX, track_x, track_w);
        assert!(left <= right);
    }

    /// Removing the hovered row reports the pointer as having left it.
    #[test]
    fn removing_the_hovered_task_reports_the_exit() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let seen = Arc::new(Mutex::new(Vec::<Option<usize>>::new()));
        let sink = seen.clone();
        gantt.task_hovered.connect(move |value| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*value);
            }
        });

        gantt.handle_event(&Event::mouse_move(80, 10));
        gantt.remove_task(0);

        let seen = seen.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(seen, vec![Some(0), None], "the removed row cannot stay hovered");
    }

    /// An empty-plot press pans without selecting; the label column selects without panning.
    #[test]
    fn empty_plot_press_pans_without_selecting() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = seen.clone();
        gantt.task_selected.connect(move |id| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(id.as_ref().clone());
            }
        });

        let (track_x, track_w) = gantt.track_geometry();
        let lane = gantt.lane_rect(0);
        let empty = Point::new(track_x + track_w as i32 - 8, lane.y + 10);
        gantt.handle_event(&Event::mouse_press(empty.x, empty.y, 1));
        assert!(gantt.is_panning(), "the empty plot starts a pan");
        assert!(gantt.drag.is_none());
        assert_eq!(gantt.selected_id(), None, "a pan is not a selection");
        assert!(seen.lock().ok().map(|guard| guard.clone()).unwrap_or_default().is_empty());
        gantt.handle_event(&Event::mouse_release(empty.x, empty.y, 1, 0));

        // The label gutter is a selection target and lies outside the pan surface.
        gantt.handle_event(&Event::mouse_press(10, lane.y + 10, 1));
        assert!(!gantt.is_panning());
        assert_eq!(gantt.selected_id(), Some("t1"));
        let seen = seen.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(seen, vec![String::from("t1")], "only the label press selects");
    }

    /// Incremental edits keep the reader's view; only a whole-schedule assignment re-fits it.
    #[test]
    fn incremental_task_edits_keep_the_current_view() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        gantt.set_viewport(5, 25);

        gantt.add_task(GanttTask::new("t4", "Ship", 100, 140, 0));
        assert_eq!(gantt.viewport(), (5, 25), "adding a row must not re-fit the view");

        assert!(gantt.update_task(3, GanttTask::new("t4", "Ship", 200, 240, 0)));
        assert_eq!(gantt.viewport(), (5, 25), "editing a row must not re-fit the view");
    }

    /// The first task added to an empty schedule is fitted, because there is no view to keep.
    #[test]
    fn adding_the_first_task_fits_the_view() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        assert_eq!(gantt.viewport(), (0, 100));
        gantt.add_task(GanttTask::new("a", "A", 10, 30, 0));
        assert_eq!(gantt.viewport(), (10, 30));
    }

    /// The roll-up cache follows hierarchy edits and still aggregates every descendant.
    #[test]
    fn rollup_follows_hierarchy_edits() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("root", "Root", 0, 10, 100),
            GanttTask::new("child", "Child", 2, 6, 50),
            GanttTask::new("grand", "Grand", 7, 12, 0),
            GanttTask::new("late", "Late", 20, 30, 0),
        ]);
        assert!(gantt.set_task_parent("child", "root"));
        assert!(gantt.set_task_parent("grand", "child"));
        assert_eq!(gantt.task_rollup(0), Some((2, 12, 22)));

        // The cached child index sees a later assignment.
        assert!(gantt.set_task_parent("late", "root"));
        assert_eq!(gantt.task_rollup(0), Some((2, 30, 10)));

        // Clearing a parent removes that whole subtree from the aggregate.
        assert!(gantt.clear_task_parent("child"));
        assert_eq!(gantt.task_rollup(0), Some((20, 30, 0)));
        assert_eq!(gantt.task_rollup(1), Some((7, 12, 0)), "child now summarises grand");
    }

    /// A wide hierarchy aggregates correctly through the child index.
    #[test]
    fn rollup_aggregates_a_wide_hierarchy() {
        let mut tasks = vec![GanttTask::new("root", "Root", 0, 1, 0)];
        tasks.extend(
            (0..200)
                .map(|index| GanttTask::new(format!("c{index}"), "Child", index, index + 10, 50)),
        );
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(tasks);
        for index in 0..200 {
            assert!(gantt.set_task_parent(&format!("c{index}"), "root"));
        }

        assert_eq!(gantt.task_rollup(0), Some((0, 209, 50)));
    }

    /// The reused scratch marks must not leak a visit from an earlier aggregation.
    #[test]
    fn rollup_scratch_is_reused_across_calls() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("root", "Root", 0, 1, 0),
            GanttTask::new("child", "Child", 4, 6, 50),
            GanttTask::new("grand", "Grand", 7, 12, 0),
            GanttTask::new("leaf", "Leaf", 20, 30, 0),
        ]);
        assert!(gantt.set_task_parent("child", "root"));
        assert!(gantt.set_task_parent("grand", "child"));

        for _ in 0..5 {
            assert_eq!(gantt.task_rollup(0), Some((4, 12, 14)));
            assert_eq!(gantt.task_rollup(3), None, "a leaf stays a leaf");
            assert_eq!(gantt.task_rollup(1), Some((7, 12, 0)));
        }

        // A later row resizes the marks and participates in the next walk.
        gantt.add_task(GanttTask::new("later", "Later", 40, 50, 0));
        assert!(gantt.set_task_parent("later", "root"));
        assert_eq!(gantt.task_rollup(0), Some((4, 50, 5)));
    }

    /// Two rows sharing an id are each counted once, exactly as the row scan did.
    #[test]
    fn rollup_dedups_repeated_row_ids() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("root", "Root", 0, 1, 0),
            GanttTask::new("dup", "First", 2, 4, 100),
            GanttTask::new("dup", "Second", 6, 8, 0),
            GanttTask::new("g1", "Grand one", 10, 12, 100),
            GanttTask::new("g2", "Grand two", 14, 16, 0),
        ]);
        assert!(gantt.set_task_parent("dup", "root"));
        assert!(gantt.set_task_parent("g1", "dup"));
        assert!(gantt.set_task_parent("g2", "dup"));

        // Four unique 2-unit descendants, weighted progress (2×100 + 2×100) / 8 = 50.
        assert_eq!(gantt.task_rollup(0), Some((2, 16, 50)));
    }

    /// The mounted axis is a view of the viewport: a host-set range/zoom is overwritten.
    #[test]
    fn the_mounted_axis_discards_a_host_set_range() {
        use rust_widgets::render::{PaintBackend, SoftwarePaintBackend};
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_show_time_axis(true);
        gantt.set_tasks(sample_tasks());
        gantt.timeline_axis_mut().set_range(0, 10);
        assert!(gantt.timeline_axis_mut().set_zoom_level(2.0));

        let mut backend = SoftwarePaintBackend::new(rust_widgets::core::Size::new(700, 180), 1.0);
        backend.begin_frame(Color::WHITE);
        {
            let mut context = RenderContext::new(&mut backend);
            gantt.draw(&mut context);
        }
        backend.end_frame();

        assert_eq!(gantt.timeline_axis().range(), gantt.viewport());
        assert!((gantt.timeline_axis().zoom_level() - 1.0).abs() < f32::EPSILON);
    }
}

#[cfg(test)]
mod issue_2_8_tests {
    use super::*;

    fn two_tasks() -> Vec<GanttTask> {
        let mut second = GanttTask::new("b", "Build", 5, 9, 0);
        second
            .dependencies
            .push(GanttDependency { id: "a".to_string(), kind: DependencyKind::StartToStart });
        vec![GanttTask::new("a", "Design", 0, 5, 0), second]
    }

    /// SP-15: the typed relationship survives a trip through the editor and back.
    #[test]
    fn dependency_kinds_survive_both_sync_directions() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 600, 300));
        gantt.set_tasks(two_tasks());
        gantt.sync_dependencies_from_tasks();
        assert_eq!(gantt.dependency_editor().dependencies()[0].kind, DependencyKind::StartToStart);

        gantt.dependency_editor_mut().set_dependencies(vec![Dependency::with_kind(
            "a",
            "b",
            DependencyKind::FinishToFinish,
        )]);
        gantt.sync_tasks_from_dependencies();
        assert_eq!(gantt.tasks()[1].dependencies[0].kind, DependencyKind::FinishToFinish);
    }

    /// SP-P21: the critical path is cached but follows a task replacement.
    #[test]
    fn the_critical_path_cache_follows_task_replacement() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 600, 300));
        gantt.set_tasks(two_tasks());
        assert_eq!(gantt.critical_path(), vec!["a".to_string(), "b".to_string()]);
        gantt.set_tasks(vec![
            GanttTask::new("a", "Design", 0, 2, 0),
            GanttTask::new("b", "Build", 2, 20, 0),
        ]);
        // Without the edge, `b` is the longest single chain.
        assert_eq!(gantt.critical_path(), vec!["b".to_string()]);
        gantt.set_tasks(vec![GanttTask::new("solo", "Solo", 0, 1, 0)]);
        assert_eq!(gantt.critical_path(), vec!["solo".to_string()]);
    }

    /// The incremental task CRUD keeps the id index, viewport and selection in step.
    #[test]
    fn tasks_can_be_added_updated_and_removed_incrementally() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("t1", "Design", 0, 10, 100),
            GanttTask::new("t2", "Build", 8, 22, 60),
            GanttTask::new("t3", "Verify", 20, 30, 20),
        ]);

        let index = gantt.add_task(GanttTask::new("t4", "Ship", 30, 40, 0));
        assert_eq!(index, 3);
        assert_eq!(gantt.tasks().len(), 4);
        assert_eq!(gantt.id_index.get("t4").copied(), Some(3));

        assert!(gantt.update_task(3, GanttTask::new("t4", "Release", 31, 41, 50)));
        assert_eq!(gantt.tasks()[3].label, "Release");
        assert_eq!(gantt.tasks()[3].progress, 50);
        assert!(!gantt.update_task(9, GanttTask::new("x", "X", 0, 1, 0)));

        assert!(gantt.select_index(3));
        let removed = gantt.remove_task(3).expect("the row exists");
        assert_eq!(removed.id, "t4");
        assert_eq!(gantt.tasks().len(), 3);
        assert_eq!(gantt.id_index.get("t4"), None);
        assert_eq!(gantt.selected_index, None, "the selection follows the removal");
        assert!(gantt.remove_task(9).is_none());
    }

    use std::sync::{Arc, Mutex};

    fn sample_tasks() -> Vec<GanttTask> {
        vec![
            GanttTask::new("t1", "Design", 0, 10, 100),
            GanttTask::new("t2", "Build", 8, 22, 60),
            GanttTask::new("t3", "Verify", 20, 30, 20),
        ]
    }

    /// Resizing the start of a task whose end is at or before the axis origin does not panic.
    ///
    /// The arm used `clamp(0, end - 1)`, and `Ord::clamp` panics when `min > max` — which a task
    /// with a negative `end` (legal: the axis unit is the caller's) produces.
    #[test]
    fn dragging_the_start_of_a_task_that_ends_before_zero_does_not_panic() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![GanttTask::new("a", "A", -10, -5, 0)]);
        let (track_x, track_w) = gantt.track_geometry();
        let x0 = gantt.project_x(-10, track_x, track_w);
        let y = gantt.lane_rect(0).y + 10;

        gantt.handle_event(&Event::mouse_press(x0 + 1, y, 1));
        gantt.handle_event(&Event::mouse_move(x0 + 80, y));

        let task = &gantt.tasks()[0];
        assert_eq!(task.end, -5, "the opposite edge stays pinned");
        assert!(task.start < task.end, "the range never reverses");
    }

    /// Edge autoscroll pans; it does not widen the viewport.
    ///
    /// Only the start was clamped while the end gained the span, so once the viewport reached 0
    /// every pointer move at the left edge zoomed the schedule out.
    #[test]
    fn autoscroll_at_the_left_edge_keeps_the_span() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        gantt.set_viewport(0, 30);
        let (track_x, track_w) = gantt.track_geometry();
        let x = gantt.project_x(5, track_x, track_w);
        let y = gantt.lane_rect(0).y + 10;
        gantt.handle_event(&Event::mouse_press(x, y, 1));
        let before = gantt.viewport();

        gantt.handle_event(&Event::mouse_move(10, y));

        let after = gantt.viewport();
        assert_eq!(
            after.1 - after.0,
            before.1 - before.0,
            "the span must survive an edge autoscroll"
        );
        assert!(after.0 <= before.0, "the window moved left, not right");
    }

    /// Panning a viewport that spans the whole `i64` range does not overflow.
    #[test]
    fn panning_a_whole_axis_span_does_not_overflow() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![
            GanttTask::new("lo", "Lo", i64::MIN, i64::MIN.saturating_add(1), 0),
            GanttTask::new("hi", "Hi", i64::MAX - 1, i64::MAX, 0),
        ]);
        let before = gantt.viewport();
        let (track_x, track_w) = gantt.track_geometry();
        let empty_y = gantt.axis_height() + 2 * gantt.row_height() as i32 + 5;
        let x = track_x + track_w as i32 / 2;
        gantt.handle_event(&Event::mouse_press(x, empty_y, 1));
        assert!(gantt.pan.is_some(), "an empty plot starts a pan");

        gantt.handle_event(&Event::mouse_move(x - 10, empty_y));

        let after = gantt.viewport();
        assert_eq!(
            after.1.saturating_sub(after.0),
            before.1.saturating_sub(before.0),
            "a pan translates the window"
        );
    }

    /// A whole-schedule replacement re-syncs the dependency editor.
    #[test]
    fn replacing_the_schedule_re_syncs_the_dependency_editor() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        let mut dependent = GanttTask::new("b", "B", 10, 20, 0);
        dependent.depends_on.push("a".to_string());
        gantt.set_tasks(vec![GanttTask::new("a", "A", 0, 10, 0), dependent]);
        assert_eq!(
            gantt.dependency_editor().dependencies().len(),
            1,
            "the editor describes the schedule"
        );

        gantt.set_tasks(vec![
            GanttTask::new("a", "A", 0, 10, 0),
            GanttTask::new("b", "B", 10, 20, 0),
        ]);
        assert!(
            gantt.dependency_editor().dependencies().is_empty(),
            "the edge belonged to the replaced list"
        );
        gantt.sync_tasks_from_dependencies();
        assert!(gantt.tasks()[1].depends_on.is_empty(), "the editor cannot resurrect it");
    }

    /// Removing a task drops the edges that named it.
    #[test]
    fn removing_a_task_drops_the_edges_that_named_it() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        let mut dependent = GanttTask::new("b", "B", 10, 20, 0);
        dependent.depends_on.push("a".to_string());
        gantt.set_tasks(vec![GanttTask::new("a", "A", 0, 10, 0), dependent]);

        gantt.remove_task(0);

        assert!(gantt.dependency_editor().dependencies().is_empty());
        assert!(gantt.tasks()[0].depends_on.is_empty(), "the edge lost its predecessor");
    }

    /// A bar can be dragged past the axis origin.
    ///
    /// Nothing restricts the axis unit to non-negative values (a pre-epoch date schedule is
    /// negative), and the resize arm already produced negative positions; only `Move` refused.
    #[test]
    fn a_bar_can_be_dragged_past_the_axis_origin() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(vec![GanttTask::new("a", "A", 5, 15, 0)]);
        gantt.set_viewport(-20, 20);
        let (track_x, track_w) = gantt.track_geometry();
        let x = gantt.project_x(10, track_x, track_w);
        let y = gantt.lane_rect(0).y + 10;

        gantt.handle_event(&Event::mouse_press(x, y, 1));
        gantt.handle_event(&Event::mouse_move(track_x + 1, y));

        let task = &gantt.tasks()[0];
        assert!(task.start < 0, "the bar moved left of the origin: {}", task.start);
        assert_eq!(task.end - task.start, 10, "the width is preserved");
    }

    /// A started resize whose list is replaced still reports its finish.
    #[test]
    fn abandoning_a_resize_reports_its_finish() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 180));
        gantt.set_tasks(sample_tasks());
        let finished = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = finished.clone();
        gantt.task_resize_finished.connect(move |id| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(id.as_ref().clone());
            }
        });
        let (track_x, track_w) = gantt.track_geometry();
        let end = gantt.tasks()[0].end;
        let x1 = gantt.project_x(end, track_x, track_w);
        let y = gantt.lane_rect(0).y + 10;
        gantt.handle_event(&Event::mouse_press(x1 - 1, y, 1));
        assert!(gantt.drag.is_some(), "the press started a resize");

        gantt.set_tasks(sample_tasks());

        assert!(gantt.drag.is_none(), "the gesture is abandoned");
        assert_eq!(
            finished.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec!["t1".to_string()],
            "the finish half is still reported"
        );
    }

    /// Scrolling re-resolves the row under a stationary pointer.
    #[test]
    fn scrolling_re_resolves_the_row_under_a_still_pointer() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 60));
        gantt.set_tasks(sample_tasks());
        let seen = Arc::new(Mutex::new(Vec::<Option<usize>>::new()));
        let sink = seen.clone();
        gantt.task_hovered.connect(move |index: Arc<Option<usize>>| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*index);
            }
        });
        let y = gantt.axis_height() + 5;
        gantt.handle_event(&Event::mouse_move(80, y));
        assert_eq!(gantt.hovered_task, Some(0));

        gantt.scroll_by(1);

        assert_eq!(gantt.hovered_task, Some(1), "the row under the pointer changed");
        assert_eq!(
            seen.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![Some(0), Some(1)]
        );
    }

    /// A backward link's arrow head points along its connector, not away from its bar.
    #[test]
    fn a_backward_links_arrowhead_points_along_its_connector() {
        let forward = link_head_points(100, 10, false);
        assert!(
            forward[1].x < 100 && forward[2].x < 100,
            "a left-to-right connector has its base on the left"
        );
        let backward = link_head_points(100, 10, true);
        assert!(
            backward[1].x > 100 && backward[2].x > 100,
            "a right-to-left connector has its base on the right"
        );
        assert_eq!(backward[0], Point::new(100, 10), "the apex enters the bar");
    }

    /// A chain of zero-duration milestones is a real critical path.
    #[test]
    fn a_milestone_chain_has_a_critical_path() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        let mut first = GanttTask::new("a", "A", 10, 10, 0);
        first.milestone = true;
        let mut second = GanttTask::new("b", "B", 20, 20, 0);
        second.milestone = true;
        second.depends_on.push(String::from("a"));
        gantt.set_tasks(vec![first, second]);

        assert_eq!(gantt.critical_path(), vec![String::from("a"), String::from("b")]);
    }

    /// An editor edge reaches the task model the arrows are painted from.
    #[test]
    fn an_added_dependency_reaches_the_task_model() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        gantt.set_tasks(vec![
            GanttTask::new("a", "A", 0, 10, 0),
            GanttTask::new("b", "B", 20, 30, 0),
        ]);
        assert!(gantt.add_dependency("a", "b"));
        assert_eq!(gantt.tasks()[1].depends_on, vec![String::from("a")]);
        assert!(gantt.remove_dependency("a", "b"));
        assert!(gantt.tasks()[1].depends_on.is_empty());
    }

    /// An incremental `add_task` with its own edges also updates the editor.
    #[test]
    fn adding_a_task_with_edges_updates_the_editor() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        gantt.add_task(GanttTask::new("a", "A", 0, 10, 0));
        let mut second = GanttTask::new("b", "B", 20, 30, 0);
        second.depends_on.push(String::from("a"));
        gantt.add_task(second);

        assert!(
            gantt
                .dependency_editor()
                .dependencies()
                .iter()
                .any(|edge| edge.predecessor == "a" && edge.successor == "b"),
            "the editor lists the schedule the chart draws"
        );
    }

    /// Only the diamond itself starts a milestone drag, not the lane margins around it.
    #[test]
    fn a_milestone_is_grabbed_only_inside_its_diamond() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        let mut task = GanttTask::new("m", "M", 100, 100, 0);
        task.milestone = true;
        gantt.set_tasks(vec![task]);

        let (track_x, track_w) = gantt.track_geometry();
        let x = gantt.project_x(100, track_x, track_w);
        let lane_y = gantt.lane_rect(0).y;
        let half = (gantt.row_height().saturating_sub(10) / 2) as i32;
        let cy = lane_y + 5 + half;

        assert!(!gantt.begin_bar_drag(Point::new(x, cy - half - 2)), "the margin above is empty");
        assert!(gantt.begin_bar_drag(Point::new(x, cy)), "the diamond is grabbable");
    }

    /// An identical fit reports no viewport change the second time.
    #[test]
    fn refitting_the_same_tasks_does_not_republish_the_viewport() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        let tasks = vec![GanttTask::new("a", "A", 0, 10, 0), GanttTask::new("b", "B", 20, 30, 0)];
        let emitted = Arc::new(Mutex::new(Vec::<(i64, i64)>::new()));
        let sink = Arc::clone(&emitted);
        gantt.viewport_changed.connect(move |range| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*range);
            }
        });

        gantt.set_tasks(tasks.clone());
        gantt.set_tasks(tasks);
        assert_eq!(
            emitted.lock().map(|guard| guard.len()).unwrap_or(0),
            1,
            "an identical refit is not a change"
        );
    }

    /// Removing a row keeps the reader's zoom/pan; only an emptied schedule re-fits.
    #[test]
    fn removing_a_task_keeps_the_viewport() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        gantt.set_tasks(vec![
            GanttTask::new("a", "A", 0, 10, 0),
            GanttTask::new("b", "B", 20, 30, 0),
        ]);
        gantt.set_viewport(5, 25);
        assert!(gantt.remove_task(0).is_some());
        assert_eq!(gantt.viewport(), (5, 25), "an edit must not discard the view");

        assert!(gantt.remove_task(0).is_some());
        assert_eq!(gantt.viewport(), (0, 100), "an empty schedule re-fits");
    }

    /// Zoom anchoring keeps the axis value under the pointer to within rounding at epoch scale.
    #[test]
    fn zoom_keeps_the_anchor_at_epoch_scale() {
        let mut gantt = GanttWidget::new(Rect::new(0, 0, 700, 240));
        let base = 1_700_000_000_000i64;
        gantt.set_tasks(vec![GanttTask::new("a", "A", base, base + 1_000_000, 0)]);
        gantt.set_viewport(base, base + 1_000_000);

        let (track_x, track_w) = gantt.track_geometry();
        gantt.zoom_at(2.0, track_x + track_w as i32 / 2);
        let (start, end) = gantt.viewport();
        let anchor = start + (end - start) / 2;
        assert!(
            (anchor - (base + 500_000)).abs() <= 1024,
            "the axis value under the pointer must stay put, got {anchor}"
        );
    }
}
