// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Interaction bundle attached to a [`Plot2D`](crate::engine::plot2d_widget::Plot2D) widget.
//!
//! The interaction family was implemented as independent machines with no host. This
//! module is the host: zoom, pan and rescale are enabled by default, while picker,
//! selection, data picking, axis routing/wheel scrolling, canvas taps, drag tools and
//! canvas-tap forwarding are opt-in. `handle_event` feeds the pointer and wheel input to
//! every enabled machine and mutates the plot's data ranges in place.

use rust_widgets::core::{Point, Rect};
use rust_widgets::event::{key_codes, Event};

use crate::base::Interval;
use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;
use crate::items::{DragLineAnnotation, DragPointAnnotation, DragRectAnnotation};

use super::axis_router::{AxisEventRouter, RouteOutcome};
use super::axis_wheel::{AxisWheelScroller, ScrollAxis};
use super::canvas_tap::{CanvasEvent, CanvasEventTap};
use super::data_picker::{DataPointHit, PickerGroup};
use super::drag_tools::{DragLineTool, DragPointTool, DragPosition, DragRectTool};
use super::event_pattern::{
    EventPattern, InputEvent, Modifiers, MouseAction, MouseButton, PatternKind,
};
use super::pan::DragPanner;
use super::picker::PlotPicker;
use super::rescale::AxisRescaler;
use super::selection::{PointSelect, PolygonSelect, RectSelect, SelectionRect};
use super::zoom::{WheelZoomer, ZoomStackTool};

fn modifiers_from_bits(bits: u32) -> Modifiers {
    Modifiers::from_bits_truncate(bits as u8)
}

fn mouse_button(button: u32) -> MouseButton {
    match button {
        1 => MouseButton::Left,
        2 => MouseButton::Middle,
        3 => MouseButton::Right,
        4 => MouseButton::Back,
        5 => MouseButton::Forward,
        other => MouseButton::Other(other.min(u8::MAX as u32) as u8),
    }
}

fn input_event(event: &Event) -> Option<InputEvent> {
    match event {
        Event::MousePress { button, modifiers, .. } => Some(InputEvent::Mouse {
            modifiers: modifiers_from_bits(*modifiers),
            button: mouse_button(*button),
            action: MouseAction::Press,
        }),
        Event::MouseRelease { button, modifiers, .. } => Some(InputEvent::Mouse {
            modifiers: modifiers_from_bits(*modifiers),
            button: mouse_button(*button),
            action: MouseAction::Release,
        }),
        // Stylus and pen hosts deliver the pointer pair instead of the mouse pair; the
        // interaction machines see the same press/release semantics either way.
        Event::PointerPress { button, .. } => Some(InputEvent::Mouse {
            modifiers: Modifiers::NONE,
            button: mouse_button(*button),
            action: MouseAction::Press,
        }),
        Event::PointerRelease { button, .. } => Some(InputEvent::Mouse {
            modifiers: Modifiers::NONE,
            button: mouse_button(*button),
            action: MouseAction::Release,
        }),
        Event::MouseDoubleClick { button, modifiers, .. } => Some(InputEvent::Mouse {
            modifiers: modifiers_from_bits(*modifiers),
            button: mouse_button(*button),
            action: MouseAction::DoubleClick,
        }),
        Event::MouseMove { .. } | Event::PointerMove { .. } => Some(InputEvent::Mouse {
            modifiers: Modifiers::NONE,
            button: MouseButton::Left,
            action: MouseAction::Move,
        }),
        #[cfg(feature = "touch")]
        Event::TouchBegin { .. } => Some(InputEvent::Mouse {
            modifiers: Modifiers::NONE,
            button: MouseButton::Left,
            action: MouseAction::Press,
        }),
        #[cfg(feature = "touch")]
        Event::TouchMove { .. } => Some(InputEvent::Mouse {
            modifiers: Modifiers::NONE,
            button: MouseButton::Left,
            action: MouseAction::Move,
        }),
        #[cfg(feature = "touch")]
        Event::TouchEnd { .. } => Some(InputEvent::Mouse {
            modifiers: Modifiers::NONE,
            button: MouseButton::Left,
            action: MouseAction::Release,
        }),
        Event::Wheel { delta, modifiers } => Some(InputEvent::Wheel {
            modifiers: modifiers_from_bits(*modifiers),
            delta: delta.y as f64,
        }),
        _ => None,
    }
}

fn canvas_event(event: &Event) -> Option<CanvasEvent> {
    match event {
        Event::MousePress { pos, button, modifiers } => Some(CanvasEvent::PointerPress {
            x: pos.x as f32,
            y: pos.y as f32,
            button: mouse_button(*button),
            modifiers: modifiers_from_bits(*modifiers),
        }),
        Event::MouseRelease { pos, button, modifiers } => Some(CanvasEvent::PointerRelease {
            x: pos.x as f32,
            y: pos.y as f32,
            button: mouse_button(*button),
            modifiers: modifiers_from_bits(*modifiers),
        }),
        Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
            Some(CanvasEvent::PointerMove {
                x: pos.x as f32,
                y: pos.y as f32,
                modifiers: Modifiers::NONE,
            })
        }
        #[cfg(feature = "touch")]
        Event::TouchBegin { pos, .. } => Some(CanvasEvent::PointerPress {
            x: pos.x as f32,
            y: pos.y as f32,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        }),
        #[cfg(feature = "touch")]
        Event::TouchMove { pos, .. } => Some(CanvasEvent::PointerMove {
            x: pos.x as f32,
            y: pos.y as f32,
            modifiers: Modifiers::NONE,
        }),
        #[cfg(feature = "touch")]
        Event::TouchEnd { pos, .. } => Some(CanvasEvent::PointerRelease {
            x: pos.x as f32,
            y: pos.y as f32,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        }),
        Event::Wheel { delta, modifiers } => {
            let (x, y) = (0.0, 0.0);
            Some(CanvasEvent::Wheel {
                x,
                y,
                delta: delta.y as f64,
                modifiers: modifiers_from_bits(*modifiers),
            })
        }
        _ => None,
    }
}

fn pointer_position(event: &Event) -> Option<Point> {
    match event {
        Event::MouseMove { pos }
        | Event::PointerMove { pos, .. }
        | Event::MousePress { pos, .. }
        | Event::PointerPress { pos, .. }
        | Event::MouseRelease { pos, .. }
        | Event::PointerRelease { pos, .. }
        | Event::MouseDoubleClick { pos, .. } => Some(*pos),
        #[cfg(feature = "touch")]
        Event::TouchBegin { pos, .. }
        | Event::TouchMove { pos, .. }
        | Event::TouchEnd { pos, .. } => Some(*pos),
        _ => None,
    }
}

/// The complete interaction state attached to one plot container.
///
/// Zoom, drag-pan and rescale are on by default. Every other machine is `None`
/// until the caller opts in through its builder or setter.
pub struct PlotInteractions {
    zoom: WheelZoomer,
    pan: DragPanner,
    rescale: Option<AxisRescaler>,
    pan_pattern: EventPattern,
    zoom_pattern: EventPattern,
    pan_origin: Option<(Point, PointMapper)>,
    last_pointer: Option<Point>,
    home: Option<(Interval, Interval)>,
    picker: Option<PlotPicker>,
    point_select: Option<PointSelect>,
    rect_select: Option<RectSelect>,
    polygon_select: Option<PolygonSelect>,
    data_picker: Option<PickerGroup>,
    data_hit: Option<DataPointHit>,
    axis_wheel: Option<AxisWheelScroller>,
    axis_router: Option<AxisEventRouter>,
    last_routed_axis: Option<usize>,
    zoom_stack: ZoomStackTool,
    drag_point: Option<DragPointTool>,
    drag_line: Option<DragLineTool>,
    drag_rect: Option<DragRectTool>,
    drag_point_annotation: Option<DragPointAnnotation>,
    drag_line_annotation: Option<DragLineAnnotation>,
    drag_rect_annotation: Option<DragRectAnnotation>,
    drag_position: Option<DragPosition>,
    canvas_tap: Option<CanvasEventTap>,
    last_selection_rect: Option<SelectionRect>,
    last_point_selection: Option<(f64, f64)>,
    last_polygon: Option<Vec<(f64, f64)>>,
}

impl Default for PlotInteractions {
    fn default() -> Self {
        Self::new()
    }
}

impl PlotInteractions {
    /// Creates the default bundle: wheel zoom, drag pan and rescale enabled.
    pub fn new() -> Self {
        Self {
            zoom: WheelZoomer::new(),
            pan: DragPanner::new(),
            rescale: Some(AxisRescaler::new(1e-9).with_max_span(1e12)),
            pan_pattern: EventPattern::new(PatternKind::Mouse {
                button: Some(MouseButton::Left),
                action: MouseAction::Press,
            }),
            zoom_pattern: EventPattern::new(PatternKind::Wheel),
            pan_origin: None,
            last_pointer: None,
            home: None,
            picker: None,
            point_select: None,
            rect_select: None,
            polygon_select: None,
            data_picker: None,
            data_hit: None,
            axis_wheel: None,
            axis_router: None,
            last_routed_axis: None,
            zoom_stack: ZoomStackTool::new(),
            drag_point: None,
            drag_line: None,
            drag_rect: None,
            drag_point_annotation: None,
            drag_line_annotation: None,
            drag_rect_annotation: None,
            drag_position: None,
            canvas_tap: None,
            last_selection_rect: None,
            last_point_selection: None,
            last_polygon: None,
        }
    }

    /// Replaces the wheel zoomer.
    pub fn with_zoom(mut self, zoom: WheelZoomer) -> Self {
        self.zoom = zoom;
        self
    }

    /// Replaces the wheel zoomer.
    pub fn set_zoom(&mut self, zoom: WheelZoomer) {
        self.zoom = zoom;
    }

    /// The wheel zoomer.
    pub fn zoom(&self) -> &WheelZoomer {
        &self.zoom
    }

    /// Replaces the drag panner.
    pub fn with_pan(mut self, pan: DragPanner) -> Self {
        self.pan = pan;
        self
    }

    /// Replaces the drag panner.
    pub fn set_pan(&mut self, pan: DragPanner) {
        self.pan = pan;
    }

    /// The drag panner.
    pub fn pan(&self) -> &DragPanner {
        &self.pan
    }

    /// Sets the fixed-span rescaler, or disables it with `None`.
    pub fn with_rescaler(mut self, rescale: Option<AxisRescaler>) -> Self {
        self.rescale = rescale;
        self
    }

    /// Sets the fixed-span rescaler, or disables it with `None`.
    pub fn set_rescaler(&mut self, rescale: Option<AxisRescaler>) {
        self.rescale = rescale;
    }

    /// The fixed-span rescaler, when enabled.
    pub fn rescaler(&self) -> Option<AxisRescaler> {
        self.rescale
    }

    /// Replaces the gesture pattern that starts a pan drag.
    pub fn with_pan_pattern(mut self, pattern: EventPattern) -> Self {
        self.pan_pattern = pattern;
        self
    }

    /// Replaces the gesture pattern that accepts wheel zoom.
    pub fn with_zoom_pattern(mut self, pattern: EventPattern) -> Self {
        self.zoom_pattern = pattern;
        self
    }

    /// Opts into the rubber-band picker.
    pub fn with_picker(mut self, picker: PlotPicker) -> Self {
        self.picker = Some(picker);
        self
    }

    /// The rubber-band picker, when enabled.
    pub fn picker(&self) -> Option<&PlotPicker> {
        self.picker.as_ref()
    }

    /// Opts into the point selector.
    pub fn with_point_select(mut self, select: PointSelect) -> Self {
        self.point_select = Some(select);
        self
    }

    /// Opts into the rectangle selector.
    pub fn with_rect_select(mut self, select: RectSelect) -> Self {
        self.rect_select = Some(select);
        self
    }

    /// Opts into the polygon selector.
    pub fn with_polygon_select(mut self, select: PolygonSelect) -> Self {
        self.polygon_select = Some(select);
        self
    }

    /// Opts into the data-point picker group.
    pub fn with_data_picker(mut self, pickers: PickerGroup) -> Self {
        self.data_picker = Some(pickers);
        self
    }

    /// Opts into single-axis wheel scrolling/zooming.
    pub fn with_axis_wheel(mut self, scroller: AxisWheelScroller) -> Self {
        self.axis_wheel = Some(scroller);
        self
    }

    /// Opts into axis-region routing.
    pub fn with_axis_router(mut self, router: AxisEventRouter) -> Self {
        self.axis_router = Some(router);
        self
    }

    /// Opts into the raw canvas event tap.
    pub fn with_canvas_tap(mut self, tap: CanvasEventTap) -> Self {
        self.canvas_tap = Some(tap);
        self
    }

    /// Replaces the zoom rollback stack.
    pub fn with_zoom_stack(mut self, stack: ZoomStackTool) -> Self {
        self.zoom_stack = stack;
        self
    }

    /// Replaces the zoom rollback stack.
    pub fn set_zoom_stack(&mut self, stack: ZoomStackTool) {
        self.zoom_stack = stack;
    }

    /// The zoom rollback stack.
    pub fn zoom_stack(&self) -> &ZoomStackTool {
        &self.zoom_stack
    }

    /// Mutable access to the zoom rollback stack.
    pub fn zoom_stack_mut(&mut self) -> &mut ZoomStackTool {
        &mut self.zoom_stack
    }

    /// Opts into the draggable point annotation tool.
    pub fn with_drag_point(mut self, tool: DragPointTool) -> Self {
        self.drag_point = Some(tool);
        self
    }

    /// Opts into the draggable line annotation tool.
    pub fn with_drag_line(mut self, tool: DragLineTool) -> Self {
        self.drag_line = Some(tool);
        self
    }

    /// Opts into the draggable rectangle annotation tool.
    pub fn with_drag_rect(mut self, tool: DragRectTool) -> Self {
        self.drag_rect = Some(tool);
        self
    }

    /// Opts into the drawable point annotation with its signal outlet.
    pub fn with_drag_point_annotation(mut self, annotation: DragPointAnnotation) -> Self {
        self.drag_point_annotation = Some(annotation);
        self
    }

    /// Opts into the drawable line annotation with its signal outlet.
    pub fn with_drag_line_annotation(mut self, annotation: DragLineAnnotation) -> Self {
        self.drag_line_annotation = Some(annotation);
        self
    }

    /// Opts into the drawable rectangle annotation with its signal outlet.
    pub fn with_drag_rect_annotation(mut self, annotation: DragRectAnnotation) -> Self {
        self.drag_rect_annotation = Some(annotation);
        self
    }

    /// The drawable point annotation, when mounted.
    pub fn drag_point_annotation(&self) -> Option<&DragPointAnnotation> {
        self.drag_point_annotation.as_ref()
    }

    /// Mutable access to the drawable point annotation, when mounted.
    pub fn drag_point_annotation_mut(&mut self) -> Option<&mut DragPointAnnotation> {
        self.drag_point_annotation.as_mut()
    }

    /// The drawable line annotation, when mounted.
    pub fn drag_line_annotation(&self) -> Option<&DragLineAnnotation> {
        self.drag_line_annotation.as_ref()
    }

    /// Mutable access to the drawable line annotation, when mounted.
    pub fn drag_line_annotation_mut(&mut self) -> Option<&mut DragLineAnnotation> {
        self.drag_line_annotation.as_mut()
    }

    /// The drawable rectangle annotation, when mounted.
    pub fn drag_rect_annotation(&self) -> Option<&DragRectAnnotation> {
        self.drag_rect_annotation.as_ref()
    }

    /// Mutable access to the drawable rectangle annotation, when mounted.
    pub fn drag_rect_annotation_mut(&mut self) -> Option<&mut DragRectAnnotation> {
        self.drag_rect_annotation.as_mut()
    }

    /// The most recent nearest-point pick, when a data picker is enabled.
    pub fn data_hit(&self) -> Option<&DataPointHit> {
        self.data_hit.as_ref()
    }

    /// The most recent axis routed by the axis router, when enabled.
    pub fn routed_axis(&self) -> Option<usize> {
        self.last_routed_axis
    }

    /// The last completed drag-tool position, when a drag tool is enabled.
    pub fn drag_position(&self) -> Option<DragPosition> {
        self.drag_position
    }

    /// The last rectangle selection, when the rectangle selector is enabled.
    pub fn last_selection_rect(&self) -> Option<SelectionRect> {
        self.last_selection_rect
    }

    /// The last point selection, when the point selector is enabled.
    pub fn last_point_selection(&self) -> Option<(f64, f64)> {
        self.last_point_selection
    }

    /// The last closed polygon, when the polygon selector is enabled.
    pub fn last_polygon(&self) -> Option<&[(f64, f64)]> {
        self.last_polygon.as_deref()
    }

    /// The raw canvas tap, when enabled.
    pub fn canvas_tap(&self) -> Option<&CanvasEventTap> {
        self.canvas_tap.as_ref()
    }

    /// Whether a drag pan is currently in progress.
    pub fn is_panning(&self) -> bool {
        self.pan_origin.is_some()
    }

    /// Resets zoom and pan to the ranges captured on the first handled event.
    pub fn reset(&mut self, x_range: &mut Interval, y_range: &mut Interval) -> bool {
        let Some((x_home, y_home)) = self.home else {
            return false;
        };
        let changed = *x_range != x_home || *y_range != y_home;
        *x_range = x_home;
        *y_range = y_home;
        self.pan_origin = None;
        changed
    }

    /// Feeds one input event to every enabled interaction machine.
    ///
    /// Returns whether any plot state (axis range, selection, pick, or routed axis)
    /// changed. The caller supplies the current canvas and mapper; ranges are mutated
    /// in place.
    pub fn handle_event(
        &mut self,
        event: &Event,
        canvas: Rect,
        mapper: &PointMapper,
        x_range: &mut Interval,
        y_range: &mut Interval,
    ) -> bool {
        if self.home.is_none() && x_range.is_valid() && y_range.is_valid() {
            self.home = Some((*x_range, *y_range));
        }
        if Self::is_zoom_rollback_event(event) {
            let Some((x, y)) = self.zoom_stack.pop() else {
                return false;
            };
            let changed = *x_range != x || *y_range != y;
            *x_range = x;
            *y_range = y;
            self.pan_origin = None;
            return changed;
        }
        let view_before = (*x_range, *y_range);
        let mut changed = false;
        let pointer = pointer_position(event);
        if let Some(pos) = pointer {
            self.last_pointer = Some(pos);
        }
        if let Some(tap) = self.canvas_tap.as_mut() {
            if let Some(mut canvas_event) = canvas_event(event) {
                if let Some(pos) = pointer {
                    match &mut canvas_event {
                        CanvasEvent::PointerMove { x, y, .. }
                        | CanvasEvent::PointerPress { x, y, .. }
                        | CanvasEvent::PointerRelease { x, y, .. }
                        | CanvasEvent::Wheel { x, y, .. } => {
                            *x = pos.x as f32;
                            *y = pos.y as f32;
                        }
                        CanvasEvent::Key { .. } => {}
                    }
                }
                if tap.dispatch(canvas_event).is_some() {
                    changed = true;
                }
            }
        }
        if let Some(pos) = pointer {
            if let Some(router) = self.axis_router.as_ref() {
                let outcome = router.route(pos.x as f32, pos.y as f32);
                let axis = match outcome {
                    RouteOutcome::Hit { axis_id, .. } => Some(axis_id),
                    RouteOutcome::Fallback { axis_id } => Some(axis_id),
                    RouteOutcome::Miss => None,
                };
                if axis != self.last_routed_axis {
                    self.last_routed_axis = axis;
                    changed = true;
                }
            }
        }
        changed |= self.handle_pan(event, canvas, mapper, x_range, y_range);
        changed |= self.handle_zoom(event, canvas, mapper, x_range, y_range);
        changed |= self.handle_picker(event, canvas, mapper);
        changed |= self.handle_selection(event, mapper);
        changed |= self.handle_drag_tools(event, canvas, mapper);
        if (*x_range != view_before.0 || *y_range != view_before.1)
            && view_before.0.is_valid()
            && view_before.1.is_valid()
        {
            self.zoom_stack.push(view_before);
        }
        if let Some(pickers) = self.data_picker.as_ref() {
            if let Some(pos) = pointer {
                let hit = if canvas.contains_point(pos) {
                    pickers.nearest_pixel(mapper, (pos.x as f32, pos.y as f32), 8.0)
                } else {
                    None
                };
                if hit != self.data_hit {
                    self.data_hit = hit;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Whether `event` requests one zoom-stack rollback step.
    fn is_zoom_rollback_event(event: &Event) -> bool {
        match event {
            Event::MousePress { button: 3, .. } => true,
            Event::KeyPress { key, .. } if *key == key_codes::BACKSPACE => true,
            _ => false,
        }
    }

    fn handle_pan(
        &mut self,
        event: &Event,
        canvas: Rect,
        mapper: &PointMapper,
        x_range: &mut Interval,
        y_range: &mut Interval,
    ) -> bool {
        let input = input_event(event);
        match event {
            Event::MousePress { .. } | Event::PointerPress { .. } => {
                self.begin_pan_press(event, canvas, mapper, input.as_ref());
                false
            }
            #[cfg(feature = "touch")]
            Event::TouchBegin { .. } => {
                self.begin_pan_press(event, canvas, mapper, input.as_ref());
                false
            }
            Event::MouseMove { .. } | Event::PointerMove { .. } => {
                self.pan_move(event, x_range, y_range)
            }
            #[cfg(feature = "touch")]
            Event::TouchMove { .. } => self.pan_move(event, x_range, y_range),
            Event::MouseRelease { .. } | Event::PointerRelease { .. } => {
                self.pan_origin.take().is_some()
            }
            #[cfg(feature = "touch")]
            Event::TouchEnd { .. } => self.pan_origin.take().is_some(),
            Event::MouseLeave { .. } => self.pan_origin.take().is_some(),
            _ => false,
        }
    }

    fn begin_pan_press(
        &mut self,
        event: &Event,
        canvas: Rect,
        mapper: &PointMapper,
        input: Option<&InputEvent>,
    ) {
        if input.is_some_and(|input| self.pan_pattern.matches(input)) {
            if let Some(pos) = pointer_position(event) {
                if canvas.contains_point(pos) {
                    self.pan_origin = Some((pos, mapper.clone()));
                }
            }
        }
    }

    fn pan_move(&mut self, event: &Event, x_range: &mut Interval, y_range: &mut Interval) -> bool {
        let Some(pos) = pointer_position(event) else {
            return false;
        };
        let Some((origin, start_mapper)) = self.pan_origin.as_ref() else {
            return false;
        };
        self.pan.apply(
            start_mapper,
            (origin.x as f32, origin.y as f32),
            (pos.x as f32, pos.y as f32),
            x_range,
            y_range,
        )
    }

    fn handle_zoom(
        &mut self,
        event: &Event,
        canvas: Rect,
        mapper: &PointMapper,
        x_range: &mut Interval,
        y_range: &mut Interval,
    ) -> bool {
        match event {
            Event::Wheel { delta, .. } => {
                let Some(input) = input_event(event) else {
                    return false;
                };
                if !self.zoom_pattern.matches(&input) {
                    return false;
                }
                let anchor = self
                    .last_pointer
                    .filter(|pos| canvas.contains_point(*pos))
                    .and_then(|pos| mapper.inv_map(pos.x as f32, pos.y as f32));
                let mut changed = false;
                if let Some(scroller) = self.axis_wheel.as_ref() {
                    let range = match scroller.axis {
                        ScrollAxis::X => &mut *x_range,
                        ScrollAxis::Y => &mut *y_range,
                    };
                    let anchor = match scroller.axis {
                        ScrollAxis::X => anchor.map(|point| point.0),
                        ScrollAxis::Y => anchor.map(|point| point.1),
                    };
                    changed |= scroller.apply(range, delta.y as f64, anchor);
                } else {
                    changed |= self.zoom.apply(x_range, y_range, delta.y as f64, anchor);
                }
                if changed {
                    if let Some(rescaler) = self.rescale {
                        let before_x = (x_range.min, x_range.max);
                        let before_y = (y_range.min, y_range.max);
                        if let Some(rescaler) = Some(rescaler) {
                            Self::apply_rescaler(&rescaler, x_range, anchor.map(|a| a.0));
                            Self::apply_rescaler(&rescaler, y_range, anchor.map(|a| a.1));
                        }
                        changed |= before_x != (x_range.min, x_range.max)
                            || before_y != (y_range.min, y_range.max);
                    }
                }
                changed
            }
            Event::MouseDoubleClick { .. } => self.reset(x_range, y_range),
            _ => false,
        }
    }

    fn apply_rescaler(rescaler: &AxisRescaler, range: &mut Interval, anchor: Option<f64>) {
        let width = range.width();
        if width <= 0.0 {
            return;
        }
        let anchor = anchor.filter(|value| value.is_finite()).unwrap_or(range.min + width * 0.5);
        let _ = rescaler.rescale(range, width, anchor);
    }

    fn handle_picker(&mut self, event: &Event, canvas: Rect, mapper: &PointMapper) -> bool {
        let Some(picker) = self.picker.as_mut() else {
            return false;
        };
        match event {
            Event::MousePress { pos, button: 1, .. } if canvas.contains_point(*pos) => {
                picker.begin((pos.x as f32, pos.y as f32))
            }
            Event::MouseMove { pos } if picker.is_active() => {
                picker.update((pos.x as f32, pos.y as f32))
            }
            Event::MouseRelease { button: 1, .. } if picker.is_active() => {
                let _ = picker.band_data(mapper);
                picker.finish().is_some()
            }
            _ => false,
        }
    }

    fn handle_selection(&mut self, event: &Event, mapper: &PointMapper) -> bool {
        let Some(pos) = pointer_position(event) else {
            return false;
        };
        let Some(data) = mapper.inv_map(pos.x as f32, pos.y as f32) else {
            return false;
        };
        let mut changed = false;
        if let Some(select) = self.point_select.as_mut() {
            match event {
                Event::MousePress { button: 1, .. } => {
                    let _ = select.begin(data);
                    changed = true;
                }
                Event::MouseMove { .. } => {
                    let _ = select.update(data);
                }
                Event::MouseRelease { button: 1, .. } => {
                    if let Some(result) = select.commit(data) {
                        self.last_point_selection = Some(result);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if let Some(select) = self.rect_select.as_mut() {
            match event {
                Event::MousePress { button: 1, .. } => {
                    let _ = select.begin(data);
                    changed = true;
                }
                Event::MouseMove { .. } => {
                    let _ = select.update(data);
                }
                Event::MouseRelease { button: 1, .. } => {
                    if let Some(result) = select.finish(data) {
                        self.last_selection_rect = Some(result);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if let Some(select) = self.polygon_select.as_mut() {
            match event {
                Event::MousePress { button: 1, .. } => {
                    let _ = select.add_vertex(data);
                    changed = true;
                }
                Event::MouseMove { .. } => {
                    let _ = select.update(data);
                }
                Event::MouseDoubleClick { .. } => {
                    if let Some(result) = select.close() {
                        self.last_polygon = Some(result);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        changed
    }

    fn handle_drag_tools(&mut self, event: &Event, canvas: Rect, mapper: &PointMapper) -> bool {
        let Some(pos) = pointer_position(event) else {
            return false;
        };
        if !canvas.contains_point(pos) && !matches!(event, Event::MouseRelease { .. }) {
            return false;
        }
        let Some(data) = mapper.inv_map(pos.x as f32, pos.y as f32) else {
            return false;
        };
        let tolerance =
            mapper.data_per_pixel().map(|(dx, dy)| dx.abs().max(dy.abs()) * 6.0).unwrap_or(0.05);
        let mut changed = false;
        if let Some(tool) = self.drag_point.as_mut() {
            changed |=
                Self::drive_point_tool(tool, event, data, tolerance, &mut self.drag_position);
        }
        if let Some(tool) = self.drag_line.as_mut() {
            changed |= Self::drive_line_tool(tool, event, data, tolerance, &mut self.drag_position);
        }
        if let Some(tool) = self.drag_rect.as_mut() {
            changed |= Self::drive_rect_tool(tool, event, data, tolerance, &mut self.drag_position);
        }
        if let Some(annotation) = self.drag_point_annotation.as_mut() {
            changed |= Self::drive_point_annotation(
                annotation,
                event,
                data,
                tolerance,
                &mut self.drag_position,
            );
        }
        if let Some(annotation) = self.drag_line_annotation.as_mut() {
            changed |= Self::drive_line_annotation(
                annotation,
                event,
                data,
                tolerance,
                &mut self.drag_position,
            );
        }
        if let Some(annotation) = self.drag_rect_annotation.as_mut() {
            changed |= Self::drive_rect_annotation(
                annotation,
                event,
                data,
                tolerance,
                &mut self.drag_position,
            );
        }
        changed
    }

    fn drive_point_tool(
        tool: &mut DragPointTool,
        event: &Event,
        data: (f64, f64),
        tolerance: f64,
        result: &mut Option<DragPosition>,
    ) -> bool {
        match event {
            Event::MousePress { button: 1, .. } => tool.press(data, tolerance),
            Event::MouseMove { .. } => {
                let _ = tool.hover(tool.hit_test(data, tolerance));
                if let Some(position) = tool.drag(data) {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            Event::MouseRelease { button: 1, .. } => {
                if let Some(position) = tool.release() {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn drive_line_tool(
        tool: &mut DragLineTool,
        event: &Event,
        data: (f64, f64),
        tolerance: f64,
        result: &mut Option<DragPosition>,
    ) -> bool {
        let projected = match tool.orientation() {
            super::drag_tools::LineOrientation::Horizontal => (data.0, data.1),
            super::drag_tools::LineOrientation::Vertical => (data.0, data.1),
        };
        match event {
            Event::MousePress { button: 1, .. } => tool.press(projected, tolerance),
            Event::MouseMove { .. } => {
                let _ = tool.hover(tool.hit_test(projected, tolerance));
                if let Some(position) = tool.drag(projected) {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            Event::MouseRelease { button: 1, .. } => {
                if let Some(position) = tool.release() {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn drive_rect_tool(
        tool: &mut DragRectTool,
        event: &Event,
        data: (f64, f64),
        tolerance: f64,
        result: &mut Option<DragPosition>,
    ) -> bool {
        match event {
            Event::MousePress { button: 1, .. } => tool.press(data, tolerance),
            Event::MouseMove { .. } => {
                let _ = tool.hover(tool.hit_test(data, tolerance));
                if let Some(position) = tool.drag(data) {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            Event::MouseRelease { button: 1, .. } => {
                if let Some(position) = tool.release() {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn drive_point_annotation(
        annotation: &mut DragPointAnnotation,
        event: &Event,
        data: (f64, f64),
        tolerance: f64,
        result: &mut Option<DragPosition>,
    ) -> bool {
        match event {
            Event::MousePress { button: 1, .. } => annotation.press(data, tolerance),
            Event::MouseMove { .. } => {
                let _ = annotation.hover(annotation.hit_test(data, tolerance));
                if let Some(position) = annotation.drag(data) {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            Event::MouseRelease { button: 1, .. } => {
                if let Some(position) = annotation.release() {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn drive_line_annotation(
        annotation: &mut DragLineAnnotation,
        event: &Event,
        data: (f64, f64),
        tolerance: f64,
        result: &mut Option<DragPosition>,
    ) -> bool {
        match event {
            Event::MousePress { button: 1, .. } => annotation.press(data, tolerance),
            Event::MouseMove { .. } => {
                let _ = annotation.hover(annotation.hit_test(data, tolerance));
                if let Some(position) = annotation.drag(data) {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            Event::MouseRelease { button: 1, .. } => {
                if let Some(position) = annotation.release() {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn drive_rect_annotation(
        annotation: &mut DragRectAnnotation,
        event: &Event,
        data: (f64, f64),
        tolerance: f64,
        result: &mut Option<DragPosition>,
    ) -> bool {
        match event {
            Event::MousePress { button: 1, .. } => annotation.press(data, tolerance),
            Event::MouseMove { .. } => {
                let _ = annotation.hover(annotation.hit_test(data, tolerance));
                if let Some(position) = annotation.drag(data) {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            Event::MouseRelease { button: 1, .. } => {
                if let Some(position) = annotation.release() {
                    *result = Some(position);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Draws the picker overlay and mounted drag annotations.
    pub fn draw_overlay(&self, ctx: &mut dyn ChartContext, mapper: &PointMapper) {
        if let Some(picker) = self.picker.as_ref() {
            if picker.is_active() {
                picker.draw_overlay(ctx, mapper);
            }
        }
        if let Some(annotation) = self.drag_point_annotation.as_ref() {
            PlotItem::draw(annotation, mapper, ctx);
        }
        if let Some(annotation) = self.drag_line_annotation.as_ref() {
            PlotItem::draw(annotation, mapper, ctx);
        }
        if let Some(annotation) = self.drag_rect_annotation.as_ref() {
            PlotItem::draw(annotation, mapper, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::{Point, Size};

    fn mapper(canvas: Rect, x: Interval, y: Interval) -> PointMapper {
        PointMapper::new(canvas, x, y)
    }

    #[test]
    fn zoom_pan_and_rescale_are_enabled_by_default() {
        let interactions = PlotInteractions::new();
        assert!(interactions.rescaler().is_some());
        assert!(interactions.pan().x_enabled && interactions.pan().y_enabled);
        assert!(interactions.zoom().x_enabled && interactions.zoom().y_enabled);
    }

    #[test]
    fn wheel_zoom_and_drag_pan_change_the_axis_ranges() {
        let canvas = Rect::new(0, 0, 200, 100);
        let mut x = Interval::new(0.0, 10.0);
        let mut y = Interval::new(0.0, 10.0);
        let map = mapper(canvas, x, y);
        let mut interactions = PlotInteractions::new();

        // Wheel zoom in around the centre.
        let wheel = Event::Wheel { delta: Point::new(0, 1), modifiers: 0 };
        assert!(interactions.handle_event(&wheel, canvas, &map, &mut x, &mut y));
        assert!(x.width() < 10.0 && y.width() < 10.0);

        // Drag pan shifts the range.
        let map = mapper(canvas, x, y);
        let press = Event::MousePress { pos: Point::new(100, 50), button: 1, modifiers: 0 };
        interactions.handle_event(&press, canvas, &map, &mut x, &mut y);
        assert!(interactions.is_panning());
        let before = x;
        let moved = Event::MouseMove { pos: Point::new(130, 50) };
        assert!(interactions.handle_event(&moved, canvas, &map, &mut x, &mut y));
        assert_ne!(x, before);
        let release = Event::MouseRelease { pos: Point::new(130, 50), button: 1, modifiers: 0 };
        interactions.handle_event(&release, canvas, &map, &mut x, &mut y);
        assert!(!interactions.is_panning());

        // Double click restores the home ranges.
        let double = Event::MouseDoubleClick { pos: Point::new(100, 50), button: 1, modifiers: 0 };
        assert!(interactions.handle_event(&double, canvas, &map, &mut x, &mut y));
        assert_eq!((x.min, x.max), (0.0, 10.0));
        assert_eq!((y.min, y.max), (0.0, 10.0));
    }

    #[test]
    fn pointer_press_move_release_pans_the_ranges() {
        let canvas = Rect::new(0, 0, 200, 100);
        let mut x = Interval::new(0.0, 10.0);
        let mut y = Interval::new(0.0, 10.0);
        let map = mapper(canvas, x, y);
        let mut interactions = PlotInteractions::new();

        let press = Event::PointerPress {
            pos: Point::new(100, 50),
            button: 1,
            pressure: 0.5,
            tilt_x: 0.0,
            tilt_y: 0.0,
        };
        interactions.handle_event(&press, canvas, &map, &mut x, &mut y);
        assert!(interactions.is_panning(), "a pen press starts a pan");
        let before = x;
        let moved = Event::PointerMove {
            pos: Point::new(130, 50),
            pressure: 0.5,
            tilt_x: 0.0,
            tilt_y: 0.0,
        };
        assert!(interactions.handle_event(&moved, canvas, &map, &mut x, &mut y));
        assert_ne!(x, before);
        let release = Event::PointerRelease { pos: Point::new(130, 50), button: 1, pressure: 0.0 };
        interactions.handle_event(&release, canvas, &map, &mut x, &mut y);
        assert!(!interactions.is_panning());
    }

    #[cfg(feature = "touch")]
    #[test]
    fn touch_begin_move_end_pans_the_ranges() {
        let canvas = Rect::new(0, 0, 200, 100);
        let mut x = Interval::new(0.0, 10.0);
        let mut y = Interval::new(0.0, 10.0);
        let map = mapper(canvas, x, y);
        let mut interactions = PlotInteractions::new();

        let begin = Event::TouchBegin { pos: Point::new(100, 50), touch_id: 1 };
        interactions.handle_event(&begin, canvas, &map, &mut x, &mut y);
        assert!(interactions.is_panning(), "a finger drag starts a pan");
        let before = x;
        let moved = Event::TouchMove { pos: Point::new(130, 50), touch_id: 1 };
        assert!(interactions.handle_event(&moved, canvas, &map, &mut x, &mut y));
        assert_ne!(x, before);
        let end = Event::TouchEnd { pos: Point::new(130, 50), touch_id: 1 };
        interactions.handle_event(&end, canvas, &map, &mut x, &mut y);
        assert!(!interactions.is_panning());
    }

    #[test]
    fn picker_overlay_draws_only_while_active() {
        let canvas = Rect::new(0, 0, 200, 100);
        let x = Interval::new(0.0, 10.0);
        let y = Interval::new(0.0, 10.0);
        let map = mapper(canvas, x, y);
        let mut interactions = PlotInteractions::new().with_picker(PlotPicker::new(canvas));
        let mut ctx = MemoryChartContext::default();
        interactions.draw_overlay(&mut ctx, &map);
        assert!(ctx.commands.is_empty());
        let press = Event::MousePress { pos: Point::new(20, 20), button: 1, modifiers: 0 };
        interactions.handle_event(&press, canvas, &map, &mut x.clone(), &mut y.clone());
        let moved = Event::MouseMove { pos: Point::new(80, 60) };
        interactions.handle_event(&moved, canvas, &map, &mut x.clone(), &mut y.clone());
        interactions.draw_overlay(&mut ctx, &map);
        assert!(!ctx.commands.is_empty());
        let _ = Size::new(1, 1);
    }
}
