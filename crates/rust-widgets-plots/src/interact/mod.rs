// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Plot interaction family (feature `interact`).

pub mod axis_router;
pub mod axis_wheel;
pub mod canvas_tap;
pub mod data_picker;
pub mod direct_painter;
pub mod drag_tools;
pub mod event_pattern;
pub mod pan;
pub mod picker;
pub mod plot_interactions;
pub mod rescale;
pub mod selection;
pub mod zoom;

pub use axis_router::{AxisEventRouter, AxisRegion, RouteOutcome};
pub use axis_wheel::{AxisWheelMode, AxisWheelScroller, ScrollAxis};
pub use canvas_tap::{CanvasEvent, CanvasEventTap};
pub use data_picker::{DataPointHit, DataPointPicker, PickerGroup};
pub use direct_painter::DirectPainter;
pub use drag_tools::{
    DragLineTool, DragPointTool, DragPosition, DragRectTool, DragToolState, LineOrientation,
};
pub use event_pattern::{
    EventPattern, InputEvent, KeyAction, Modifiers, MouseAction, MouseButton, PatternKind,
};
pub use pan::{CachedPanner, DragPanner, PanCache};
pub use picker::{PickerShape, PickerStyle, PlotPicker};
pub use plot_interactions::PlotInteractions;
pub use rescale::{AxisRescaler, RescaleOutcome};
pub use selection::{
    ClickPattern, ClickPatternEvent, ClickPatternResult, ClickPatternState, PointSelect,
    PointSelectState, PolygonSelect, PolygonSelectState, RectSelect, RectSelectState,
    SelectionEvent, SelectionMachine, SelectionRect,
};
pub use zoom::{AxisZoomer, CanvasZoomer, WheelZoomer, ZoomStackTool};
