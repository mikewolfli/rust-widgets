// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Core primitives and library-wide contracts.
//!
//! # Coordinate System
//!
//! This framework uses a **screen coordinate system** with the origin at the **top-left corner**:
//!
//! - **X axis**: Increases from left to right (0 -> width)
//! - **Y axis**: Increases from top to bottom (0 -> height)
//!
//! ## Coordinate Conventions
//!
//! ```text
//! (0, 0) -------------> X
//!   |
//!   |    Screen Space (pixels)
//!   |    Origin: Top-Left
//!   |
//!   v Y
//! ```
//!
//! ## Coordinate Transformations
//!
//! When working with other coordinate systems, use the helper functions:
//!
//! - `to_screen_y()`: Convert from Cartesian (bottom-left origin) to screen (top-left origin)
//! - `to_cartesian_y()`: Convert from screen (top-left origin) to Cartesian (bottom-left origin)
//! - `to_pdf_y()`: Convert from screen (top-left origin) to PDF (bottom-left origin)
//!
//! ## Module-Specific Notes
//!
//! - **Charts**: Data coordinates use Cartesian system (y increases upward), automatically converted to screen coordinates
//! - **PDF**: PDF uses bottom-left origin, converted from screen coordinates when rendering
//! - **SVG**: Uses same top-left origin as screen coordinates, no conversion needed
//! - **Widgets**: All widget positioning uses screen coordinates
//!
//! # Reachability
//!
//! **State:** Production callers: `src/lib.rs:72` declares the module and 372 files reference it (every module imports `Rect`, `Color` or `ObjectId` from here; e.g. `src/widget/base.rs:7`).
mod alignment;
mod color;
/// Coordinate conversions and transforms between the screen, Cartesian, and
/// PDF conventions documented above.
pub mod coords;
mod font;
mod geometry;
/// Shared numeric helpers.
pub mod math;
mod media_clock;
mod mutex_ext;
pub mod rect_merge;
mod scroll_physics;
mod text_direction;
mod types;
pub use alignment::{Alignment, HorizontalAlignment, VerticalAlignment};
pub use color::Color;
pub use font::Font;
pub use geometry::{deg_to_rad, Orientation, Point, Rect, Size};
pub use math::nice_tick_step;
pub use media_clock::{FrameVerdict, MediaClock, PlaybackState};
pub use mutex_ext::MutexExt;
pub use scroll_physics::ScrollPhysics;
pub use text_direction::{default_text_direction, set_default_text_direction, TextDirection};
pub use types::{
    CoreConfig, CoreError, CoreObject, CoreResult, ObjectId, PlatformCapabilities, PlatformFamily,
    RuntimeProfile, Version,
};
