// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Plot interaction family (feature `interact`).

pub mod data_picker;
pub mod direct_painter;
pub mod event_pattern;
pub mod pan;
pub mod picker;
pub mod rescale;
pub mod selection;
pub mod zoom;

pub use data_picker::{DataPointHit, DataPointPicker, PickerGroup};
pub use direct_painter::DirectPainter;
pub use event_pattern::{
    EventPattern, InputEvent, KeyAction, Modifiers, MouseAction, MouseButton, PatternKind,
};
pub use pan::{CachedPanner, DragPanner, PanCache};
pub use picker::{PickerStyle, PlotPicker};
pub use rescale::{AxisRescaler, RescaleOutcome};
pub use selection::{
    ClickPattern, ClickPatternEvent, ClickPatternResult, ClickPatternState, PointSelect,
    PointSelectState, PolygonSelect, PolygonSelectState, RectSelect, RectSelectState,
    SelectionEvent, SelectionMachine, SelectionRect,
};
pub use zoom::{AxisZoomer, CanvasZoomer, WheelZoomer};
