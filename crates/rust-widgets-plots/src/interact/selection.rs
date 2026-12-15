// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Selection state machines: point, rectangle, polygon and multi-click patterns.
//!
//! Every machine is driven by an explicit `(state, event) -> state` transition
//! table documented beside its state enum. Events that are not listed are
//! ignored (state and data stay unchanged), and `Cancel` is always available
//! while the machine is collecting input so a mid-gesture abort discards the
//! partial selection.

/// Input events common to the pointer-driven selection machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionEvent {
    /// Pointer button pressed.
    Press,
    /// Pointer moved.
    Move,
    /// Pointer button released.
    Release,
    /// Double click.
    DoubleClick,
    /// Abort the current gesture and discard the partial result.
    Cancel,
    /// Clear all state and return to idle.
    Reset,
}

/// Common behaviour implemented by every selection machine.
pub trait SelectionMachine {
    /// Selection result produced on completion.
    type Output;
    /// Machine-specific state type.
    type State: Copy + PartialEq + Eq;

    /// Current state.
    fn state(&self) -> Self::State;

    /// Whether the machine is currently collecting input.
    fn is_active(&self) -> bool;

    /// Aborts an in-progress gesture and discards the partial result.
    fn cancel(&mut self);

    /// Clears state and result, returning to the idle state.
    fn reset(&mut self);

    /// The last completed selection, if any.
    fn result(&self) -> Option<Self::Output>;

    /// Takes the last completed selection, leaving `result()` as `None`.
    fn take_result(&mut self) -> Option<Self::Output>;
}

/// Normalized rectangle produced by [`RectSelect`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionRect {
    /// Left edge.
    pub min_x: f64,
    /// Top edge.
    pub min_y: f64,
    /// Right edge.
    pub max_x: f64,
    /// Bottom edge.
    pub max_y: f64,
}

impl SelectionRect {
    /// Builds a normalized rectangle from two opposite corners.
    pub fn from_points(a: (f64, f64), b: (f64, f64)) -> Self {
        Self { min_x: a.0.min(b.0), min_y: a.1.min(b.1), max_x: a.0.max(b.0), max_y: a.1.max(b.1) }
    }

    /// Width of the rectangle.
    pub fn width(&self) -> f64 {
        (self.max_x - self.min_x).max(0.0)
    }

    /// Height of the rectangle.
    pub fn height(&self) -> f64 {
        (self.max_y - self.min_y).max(0.0)
    }

    /// Whether the rectangle encloses positive area.
    pub fn is_valid(&self) -> bool {
        self.min_x.is_finite()
            && self.min_y.is_finite()
            && self.max_x.is_finite()
            && self.max_y.is_finite()
            && self.width() > 0.0
            && self.height() > 0.0
    }

    /// Whether `point` is inside (inclusive of the edges).
    pub fn contains(&self, point: (f64, f64)) -> bool {
        point.0 >= self.min_x
            && point.0 <= self.max_x
            && point.1 >= self.min_y
            && point.1 <= self.max_y
    }
}

/// State of [`PointSelect`].
///
/// Transition table:
///
/// | From | Event | To |
/// |------|-------|----|
/// | Idle | Press | Pressed |
/// | Idle | Cancel | Cancelled |
/// | Pressed | Move | Pressed |
/// | Pressed | Release | Completed |
/// | Pressed | Cancel | Cancelled |
/// | Pressed | Reset | Idle |
/// | Completed | Press | Pressed |
/// | Completed | Cancel | Cancelled |
/// | Completed | Reset | Idle |
/// | Cancelled | Press | Pressed |
/// | Cancelled | Reset | Idle |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointSelectState {
    /// No gesture in progress.
    Idle,
    /// Pointer pressed, waiting for release.
    Pressed,
    /// A point was selected.
    Completed,
    /// Gesture was cancelled or aborted.
    Cancelled,
}

/// Single-point selector: press starts, move updates the candidate, release commits.
#[derive(Debug, Clone, PartialEq)]
pub struct PointSelect {
    state: PointSelectState,
    current: (f64, f64),
    result: Option<(f64, f64)>,
}

impl PointSelect {
    /// Creates an idle point selector.
    pub fn new() -> Self {
        Self { state: PointSelectState::Idle, current: (0.0, 0.0), result: None }
    }

    /// Starts a selection at `point`. Non-finite points are ignored.
    pub fn begin(&mut self, point: (f64, f64)) -> PointSelectState {
        if is_finite_point(point) {
            self.state = PointSelectState::Pressed;
            self.current = point;
            self.result = None;
        }
        self.state
    }

    /// Updates the candidate point while pressed.
    pub fn update(&mut self, point: (f64, f64)) -> PointSelectState {
        if self.state == PointSelectState::Pressed && is_finite_point(point) {
            self.current = point;
        }
        self.state
    }

    /// Commits the selection at `point`.
    pub fn commit(&mut self, point: (f64, f64)) -> Option<(f64, f64)> {
        if self.state == PointSelectState::Pressed && is_finite_point(point) {
            self.current = point;
            self.result = Some(point);
            self.state = PointSelectState::Completed;
        }
        self.result
    }

    /// Applies a generic selection event at `point`.
    pub fn apply(&mut self, event: SelectionEvent, point: (f64, f64)) -> PointSelectState {
        match event {
            SelectionEvent::Press => self.begin(point),
            SelectionEvent::Move => self.update(point),
            SelectionEvent::Release => {
                let _ = self.commit(point);
                self.state
            }
            SelectionEvent::DoubleClick => {
                self.begin(point);
                let _ = self.commit(point);
                self.state
            }
            SelectionEvent::Cancel => {
                self.cancel();
                self.state
            }
            SelectionEvent::Reset => {
                self.reset();
                self.state
            }
        }
    }
}

impl Default for PointSelect {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectionMachine for PointSelect {
    type Output = (f64, f64);
    type State = PointSelectState;

    fn state(&self) -> Self::State {
        self.state
    }

    fn is_active(&self) -> bool {
        self.state == PointSelectState::Pressed
    }

    fn cancel(&mut self) {
        self.state = PointSelectState::Cancelled;
        self.result = None;
    }

    fn reset(&mut self) {
        self.state = PointSelectState::Idle;
        self.result = None;
    }

    fn result(&self) -> Option<Self::Output> {
        self.result
    }

    fn take_result(&mut self) -> Option<Self::Output> {
        self.result.take()
    }
}

/// State of [`RectSelect`].
///
/// Transition table:
///
/// | From | Event | To |
/// |------|-------|----|
/// | Idle | Press | Dragging |
/// | Idle | Cancel | Cancelled |
/// | Dragging | Move | Dragging |
/// | Dragging | Release | Completed |
/// | Dragging | Cancel | Cancelled |
/// | Dragging | Reset | Idle |
/// | Completed | Press | Dragging |
/// | Completed | Cancel | Cancelled |
/// | Completed | Reset | Idle |
/// | Cancelled | Press | Dragging |
/// | Cancelled | Reset | Idle |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RectSelectState {
    /// No gesture in progress.
    Idle,
    /// Rubber band is being dragged.
    Dragging,
    /// A rectangle was selected.
    Completed,
    /// Gesture was cancelled.
    Cancelled,
}

/// Rubber-band rectangle selector with normalized coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct RectSelect {
    state: RectSelectState,
    start: (f64, f64),
    current: (f64, f64),
    result: Option<SelectionRect>,
}

impl RectSelect {
    /// Creates an idle rectangle selector.
    pub fn new() -> Self {
        Self { state: RectSelectState::Idle, start: (0.0, 0.0), current: (0.0, 0.0), result: None }
    }

    /// Begins a drag at `point`.
    pub fn begin(&mut self, point: (f64, f64)) -> RectSelectState {
        if is_finite_point(point) {
            self.state = RectSelectState::Dragging;
            self.start = point;
            self.current = point;
            self.result = None;
        }
        self.state
    }

    /// Updates the drag corner.
    pub fn update(&mut self, point: (f64, f64)) -> RectSelectState {
        if self.state == RectSelectState::Dragging && is_finite_point(point) {
            self.current = point;
        }
        self.state
    }

    /// Ends the drag at `point`, producing the normalized rectangle.
    pub fn finish(&mut self, point: (f64, f64)) -> Option<SelectionRect> {
        if self.state == RectSelectState::Dragging && is_finite_point(point) {
            self.current = point;
            let rect = SelectionRect::from_points(self.start, self.current);
            self.result = if rect.is_valid() { Some(rect) } else { None };
            self.state = RectSelectState::Completed;
        }
        self.result
    }

    /// Live preview rectangle while dragging.
    pub fn preview(&self) -> Option<SelectionRect> {
        if self.state == RectSelectState::Dragging {
            Some(SelectionRect::from_points(self.start, self.current))
        } else {
            None
        }
    }

    /// Applies a generic selection event at `point`.
    pub fn apply(&mut self, event: SelectionEvent, point: (f64, f64)) -> RectSelectState {
        match event {
            SelectionEvent::Press => self.begin(point),
            SelectionEvent::Move => self.update(point),
            SelectionEvent::Release => {
                let _ = self.finish(point);
                self.state
            }
            SelectionEvent::DoubleClick => {
                self.begin(point);
                let _ = self.finish(point);
                self.state
            }
            SelectionEvent::Cancel => {
                self.cancel();
                self.state
            }
            SelectionEvent::Reset => {
                self.reset();
                self.state
            }
        }
    }
}

impl Default for RectSelect {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectionMachine for RectSelect {
    type Output = SelectionRect;
    type State = RectSelectState;

    fn state(&self) -> Self::State {
        self.state
    }

    fn is_active(&self) -> bool {
        self.state == RectSelectState::Dragging
    }

    fn cancel(&mut self) {
        self.state = RectSelectState::Cancelled;
        self.result = None;
    }

    fn reset(&mut self) {
        self.state = RectSelectState::Idle;
        self.result = None;
    }

    fn result(&self) -> Option<Self::Output> {
        self.result
    }

    fn take_result(&mut self) -> Option<Self::Output> {
        self.result.take()
    }
}

/// State of [`PolygonSelect`].
///
/// Transition table:
///
/// | From | Event | To |
/// |------|-------|----|
/// | Idle | Press | Collecting |
/// | Idle | Cancel | Cancelled |
/// | Collecting | Press | Collecting |
/// | Collecting | Move | Collecting |
/// | Collecting | DoubleClick | Completed if at least 3 vertices, else Collecting |
/// | Collecting | Cancel | Cancelled |
/// | Collecting | Reset | Idle |
/// | Completed | Press | Collecting |
/// | Completed | Cancel | Cancelled |
/// | Completed | Reset | Idle |
/// | Cancelled | Press | Collecting |
/// | Cancelled | Reset | Idle |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolygonSelectState {
    /// No polygon in progress.
    Idle,
    /// Vertices are being collected.
    Collecting,
    /// A polygon was completed.
    Completed,
    /// Gesture was cancelled.
    Cancelled,
}

/// Multi-vertex polygon selector; press adds vertices, double click closes.
#[derive(Debug, Clone, PartialEq)]
pub struct PolygonSelect {
    state: PolygonSelectState,
    vertices: Vec<(f64, f64)>,
    cursor: (f64, f64),
    result: Option<Vec<(f64, f64)>>,
}

impl PolygonSelect {
    /// Creates an idle polygon selector.
    pub fn new() -> Self {
        Self {
            state: PolygonSelectState::Idle,
            vertices: Vec::new(),
            cursor: (0.0, 0.0),
            result: None,
        }
    }

    /// Starts a new polygon with the first vertex.
    pub fn begin(&mut self, point: (f64, f64)) -> PolygonSelectState {
        if is_finite_point(point) {
            self.vertices.clear();
            self.vertices.push(point);
            self.cursor = point;
            self.result = None;
            self.state = PolygonSelectState::Collecting;
        }
        self.state
    }

    /// Adds a vertex while collecting.
    pub fn add_vertex(&mut self, point: (f64, f64)) -> PolygonSelectState {
        if self.state == PolygonSelectState::Collecting && is_finite_point(point) {
            if self.vertices.last().is_none_or(|last| *last != point) {
                self.vertices.push(point);
            }
            self.cursor = point;
        }
        self.state
    }

    /// Updates the preview cursor without adding a vertex.
    pub fn update(&mut self, point: (f64, f64)) -> PolygonSelectState {
        if self.state == PolygonSelectState::Collecting && is_finite_point(point) {
            self.cursor = point;
        }
        self.state
    }

    /// Closes the polygon. Requires at least three vertices; otherwise the machine stays
    /// collecting and returns `None` so the caller can keep adding points.
    pub fn close(&mut self) -> Option<Vec<(f64, f64)>> {
        if self.state != PolygonSelectState::Collecting {
            return self.result.clone();
        }
        if self.vertices.len() >= 3 {
            self.result = Some(self.vertices.clone());
            self.state = PolygonSelectState::Completed;
        }
        self.result.clone()
    }

    /// Vertices collected so far.
    pub fn vertices(&self) -> &[(f64, f64)] {
        &self.vertices
    }

    /// Preview vertices including the current cursor while collecting.
    pub fn preview(&self) -> Vec<(f64, f64)> {
        if self.state != PolygonSelectState::Collecting {
            return Vec::new();
        }
        let mut points = self.vertices.clone();
        if self.vertices.last() != Some(&self.cursor) {
            points.push(self.cursor);
        }
        points
    }

    /// Applies a generic selection event at `point`.
    pub fn apply(&mut self, event: SelectionEvent, point: (f64, f64)) -> PolygonSelectState {
        match event {
            SelectionEvent::Press => {
                if self.state == PolygonSelectState::Idle
                    || self.state == PolygonSelectState::Completed
                    || self.state == PolygonSelectState::Cancelled
                {
                    self.begin(point)
                } else {
                    self.add_vertex(point)
                }
            }
            SelectionEvent::Move => self.update(point),
            SelectionEvent::Release => {
                // Release does not close a polygon; double click is the closing gesture.
                self.state
            }
            SelectionEvent::DoubleClick => {
                if self.state == PolygonSelectState::Collecting {
                    if self.vertices.last().is_none_or(|last| *last != point) {
                        self.add_vertex(point);
                    }
                    let _ = self.close();
                } else if is_finite_point(point) {
                    self.begin(point);
                    self.update(point);
                }
                self.state
            }
            SelectionEvent::Cancel => {
                self.cancel();
                self.state
            }
            SelectionEvent::Reset => {
                self.reset();
                self.state
            }
        }
    }
}

impl Default for PolygonSelect {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectionMachine for PolygonSelect {
    type Output = Vec<(f64, f64)>;
    type State = PolygonSelectState;

    fn state(&self) -> Self::State {
        self.state
    }

    fn is_active(&self) -> bool {
        self.state == PolygonSelectState::Collecting
    }

    fn cancel(&mut self) {
        self.state = PolygonSelectState::Cancelled;
        self.vertices.clear();
        self.result = None;
    }

    fn reset(&mut self) {
        self.state = PolygonSelectState::Idle;
        self.vertices.clear();
        self.result = None;
    }

    fn result(&self) -> Option<Self::Output> {
        self.result.clone()
    }

    fn take_result(&mut self) -> Option<Self::Output> {
        self.result.take()
    }
}

/// Events driving [`ClickPattern`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickPatternEvent {
    /// A click at the current point.
    Click,
    /// Deadline elapsed with no next click.
    Timeout,
    /// Abort the pattern.
    Cancel,
    /// Return to idle and clear the result.
    Reset,
}

/// State of [`ClickPattern`].
///
/// Transition table:
///
/// | From | Event | To |
/// |------|-------|----|
/// | Idle | Click | Completed if target == 1, else Waiting |
/// | Idle | Cancel | Cancelled |
/// | Waiting | Click (in time and distance) | Completed if count == target, else Waiting |
/// | Waiting | Click (out of time or distance) | Waiting, restarted at the new point |
/// | Waiting | Timeout | Idle |
/// | Waiting | Cancel | Cancelled |
/// | Waiting | Reset | Idle |
/// | Completed | Click | Completed if target == 1, else Waiting |
/// | Completed | Cancel | Cancelled |
/// | Completed | Reset | Idle |
/// | Cancelled | Click | Completed if target == 1, else Waiting |
/// | Cancelled | Reset | Idle |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickPatternState {
    /// No multi-click sequence in progress.
    Idle,
    /// One or more clicks recorded, waiting for the next.
    Waiting,
    /// The configured click count was reached.
    Completed,
    /// Sequence was cancelled.
    Cancelled,
}

/// Result of a completed click pattern.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClickPatternResult {
    /// Number of clicks that matched the pattern.
    pub clicks: usize,
    /// Position of the last matching click.
    pub point: (f64, f64),
}

/// Multi-click detector: counts clicks that arrive within `max_interval` seconds and
/// `max_distance` data units of the previous click.
#[derive(Debug, Clone, PartialEq)]
pub struct ClickPattern {
    state: ClickPatternState,
    target_clicks: usize,
    max_interval: f64,
    max_distance: f64,
    count: usize,
    elapsed: f64,
    last_point: (f64, f64),
    result: Option<ClickPatternResult>,
}

impl ClickPattern {
    /// Creates a click pattern for `target_clicks` (minimum 1) with the given limits.
    pub fn new(target_clicks: usize, max_interval: f64, max_distance: f64) -> Self {
        Self {
            state: ClickPatternState::Idle,
            target_clicks: target_clicks.max(1),
            max_interval: if max_interval.is_finite() && max_interval > 0.0 {
                max_interval
            } else {
                f64::INFINITY
            },
            max_distance: if max_distance.is_finite() && max_distance >= 0.0 {
                max_distance
            } else {
                0.0
            },
            count: 0,
            elapsed: 0.0,
            last_point: (0.0, 0.0),
            result: None,
        }
    }

    /// Registers a click at `point`.
    pub fn click(&mut self, point: (f64, f64)) -> ClickPatternState {
        if !is_finite_point(point) {
            return self.state;
        }
        let target = self.target_clicks;
        let continuing = self.state == ClickPatternState::Waiting
            && self.elapsed <= self.max_interval
            && distance(self.last_point, point) <= self.max_distance;
        if continuing {
            self.count += 1;
            self.elapsed = 0.0;
            self.last_point = point;
        } else {
            self.count = 1;
            self.elapsed = 0.0;
            self.last_point = point;
            self.result = None;
        }
        if self.count >= target {
            self.result = Some(ClickPatternResult { clicks: self.count, point });
            self.state = ClickPatternState::Completed;
        } else {
            self.state = ClickPatternState::Waiting;
        }
        self.state
    }

    /// Advances the internal timer; a timeout resets a waiting sequence to idle.
    pub fn tick(&mut self, dt: f64) -> ClickPatternState {
        if self.state == ClickPatternState::Waiting {
            if dt.is_finite() && dt > 0.0 {
                self.elapsed += dt;
            }
            if self.elapsed > self.max_interval {
                self.count = 0;
                self.elapsed = 0.0;
                self.result = None;
                self.state = ClickPatternState::Idle;
            }
        }
        self.state
    }

    /// Applies a click-pattern event at `point`.
    pub fn apply(&mut self, event: ClickPatternEvent, point: (f64, f64)) -> ClickPatternState {
        match event {
            ClickPatternEvent::Click => self.click(point),
            ClickPatternEvent::Timeout => self.tick(self.max_interval + 1.0),
            ClickPatternEvent::Cancel => {
                self.cancel();
                self.state
            }
            ClickPatternEvent::Reset => {
                self.reset();
                self.state
            }
        }
    }

    /// Number of clicks accumulated in the current sequence.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Configured click target.
    pub fn target_clicks(&self) -> usize {
        self.target_clicks
    }

    /// Elapsed time since the last click.
    pub fn elapsed(&self) -> f64 {
        self.elapsed
    }
}

impl SelectionMachine for ClickPattern {
    type Output = ClickPatternResult;
    type State = ClickPatternState;

    fn state(&self) -> Self::State {
        self.state
    }

    fn is_active(&self) -> bool {
        self.state == ClickPatternState::Waiting
    }

    fn cancel(&mut self) {
        self.state = ClickPatternState::Cancelled;
        self.count = 0;
        self.elapsed = 0.0;
        self.result = None;
    }

    fn reset(&mut self) {
        self.state = ClickPatternState::Idle;
        self.count = 0;
        self.elapsed = 0.0;
        self.result = None;
    }

    fn result(&self) -> Option<Self::Output> {
        self.result
    }

    fn take_result(&mut self) -> Option<Self::Output> {
        self.result.take()
    }
}

fn is_finite_point(point: (f64, f64)) -> bool {
    point.0.is_finite() && point.1.is_finite()
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    (dx * dx + dy * dy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_select_transitions_and_cancel() {
        let mut machine = PointSelect::new();
        assert_eq!(machine.state(), PointSelectState::Idle);
        assert_eq!(machine.apply(SelectionEvent::Move, (1.0, 1.0)), PointSelectState::Idle);

        assert_eq!(machine.begin((1.0, 2.0)), PointSelectState::Pressed);
        assert!(machine.is_active());
        assert_eq!(machine.update((3.0, 4.0)), PointSelectState::Pressed);
        assert_eq!(machine.commit((5.0, 6.0)), Some((5.0, 6.0)));
        assert_eq!(machine.state(), PointSelectState::Completed);
        assert_eq!(machine.result(), Some((5.0, 6.0)));

        // Cancel mid-way discards the partial selection.
        machine.begin((10.0, 20.0));
        machine.cancel();
        assert_eq!(machine.state(), PointSelectState::Cancelled);
        assert_eq!(machine.result(), None);
        assert!(!machine.is_active());

        // A cancelled machine can start again.
        machine.apply(SelectionEvent::Press, (7.0, 8.0));
        assert_eq!(machine.state(), PointSelectState::Pressed);
        machine.apply(SelectionEvent::Release, (9.0, 10.0));
        assert_eq!(machine.take_result(), Some((9.0, 10.0)));
        assert_eq!(machine.result(), None);

        // Reset returns to idle; non-finite input is ignored.
        machine.reset();
        assert_eq!(machine.state(), PointSelectState::Idle);
        machine.begin((f64::NAN, 0.0));
        assert_eq!(machine.state(), PointSelectState::Idle);
    }

    #[test]
    fn rect_select_transitions_clamps_and_cancel() {
        let mut machine = RectSelect::new();
        assert_eq!(machine.state(), RectSelectState::Idle);
        assert_eq!(machine.begin((10.0, 20.0)), RectSelectState::Dragging);
        assert_eq!(machine.preview(), Some(SelectionRect::from_points((10.0, 20.0), (10.0, 20.0))));
        machine.update((30.0, 5.0));
        assert_eq!(machine.preview(), Some(SelectionRect::from_points((10.0, 20.0), (30.0, 5.0))));
        let rect = machine.finish((30.0, 5.0)).expect("valid drag");
        assert_eq!(rect.min_x, 10.0);
        assert_eq!(rect.max_x, 30.0);
        assert_eq!(rect.min_y, 5.0);
        assert_eq!(rect.max_y, 20.0);
        assert_eq!(machine.state(), RectSelectState::Completed);
        assert!(rect.is_valid());
        assert_eq!(rect.width(), 20.0);
        assert_eq!(rect.height(), 15.0);
        assert!(rect.contains((15.0, 15.0)));
        assert!(!rect.contains((35.0, 15.0)));

        // Cancel mid-drag leaves no result and no preview.
        machine.begin((1.0, 1.0));
        machine.update((50.0, 50.0));
        assert!(machine.preview().is_some());
        machine.cancel();
        assert_eq!(machine.state(), RectSelectState::Cancelled);
        assert_eq!(machine.result(), None);
        assert_eq!(machine.preview(), None);

        // Degenerate drag completes without producing a rectangle.
        machine.reset();
        machine.begin((5.0, 5.0));
        assert_eq!(machine.finish((5.0, 5.0)), None);
        assert_eq!(machine.state(), RectSelectState::Completed);
        assert_eq!(machine.take_result(), None);
    }

    #[test]
    fn polygon_select_collects_closes_and_cancels() {
        let mut machine = PolygonSelect::new();
        assert_eq!(machine.begin((0.0, 0.0)), PolygonSelectState::Collecting);
        machine.add_vertex((10.0, 0.0));
        machine.add_vertex((10.0, 10.0));
        machine.update((0.0, 10.0));
        assert_eq!(machine.preview(), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        assert_eq!(machine.close().map(|v| v.len()), Some(3));
        assert_eq!(machine.state(), PolygonSelectState::Completed);
        assert_eq!(machine.result().map(|v| v.len()), Some(3));
        machine.reset();

        // Fewer than three vertices cannot close while collecting.
        machine.begin((0.0, 0.0));
        assert_eq!(
            machine.apply(SelectionEvent::DoubleClick, (1.0, 0.0)),
            PolygonSelectState::Collecting
        );
        assert_eq!(machine.vertices().len(), 2);
        assert_eq!(
            machine.apply(SelectionEvent::DoubleClick, (1.0, 1.0)),
            PolygonSelectState::Completed
        );
        assert_eq!(machine.vertices().len(), 3);
        assert_eq!(machine.take_result().map(|v| v.len()), Some(3));

        // Cancel mid-polygon discards all vertices.
        machine.reset();
        machine.begin((0.0, 0.0));
        machine.add_vertex((5.0, 5.0));
        machine.cancel();
        assert_eq!(machine.state(), PolygonSelectState::Cancelled);
        assert!(machine.vertices().is_empty());
        assert_eq!(machine.result(), None);
        assert_eq!(
            machine.apply(SelectionEvent::Press, (2.0, 2.0)),
            PolygonSelectState::Collecting
        );
    }

    #[test]
    fn click_pattern_counts_and_times_out() {
        let mut pattern = ClickPattern::new(3, 0.5, 4.0);
        assert_eq!(pattern.state(), ClickPatternState::Idle);
        assert_eq!(pattern.click((0.0, 0.0)), ClickPatternState::Waiting);
        assert_eq!(pattern.count(), 1);
        assert_eq!(pattern.click((1.0, 1.0)), ClickPatternState::Waiting);
        assert_eq!(pattern.count(), 2);
        pattern.tick(0.25);
        assert_eq!(pattern.click((2.0, 1.0)), ClickPatternState::Completed);
        assert_eq!(pattern.result(), Some(ClickPatternResult { clicks: 3, point: (2.0, 1.0) }));
        pattern.reset();

        // Timeout resets the sequence.
        pattern.click((0.0, 0.0));
        pattern.tick(1.0);
        assert_eq!(pattern.state(), ClickPatternState::Idle);
        assert_eq!(pattern.count(), 0);

        // A distant click restarts the sequence at the new position.
        pattern.click((0.0, 0.0));
        pattern.click((50.0, 0.0));
        assert_eq!(pattern.state(), ClickPatternState::Waiting);
        assert_eq!(pattern.count(), 1);

        // Cancel mid-way clears progress and result.
        pattern.cancel();
        assert_eq!(pattern.state(), ClickPatternState::Cancelled);
        assert_eq!(pattern.result(), None);
        assert_eq!(pattern.count(), 0);

        // Single-click target completes on the first click.
        let mut single = ClickPattern::new(1, 0.5, 1.0);
        assert_eq!(single.click((1.0, 1.0)), ClickPatternState::Completed);
        assert_eq!(single.result().map(|r| r.clicks), Some(1));

        // Timeout event through the generic API.
        let mut other = ClickPattern::new(2, 0.5, 1.0);
        other.apply(ClickPatternEvent::Click, (0.0, 0.0));
        assert_eq!(other.apply(ClickPatternEvent::Timeout, (0.0, 0.0)), ClickPatternState::Idle);
    }
}
