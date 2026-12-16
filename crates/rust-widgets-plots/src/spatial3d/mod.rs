// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D plot family (feature `spatial3d`).
//!
//! # Layering and relationship to the parent crate
//!
//! The geometry pipeline follows the parent 3D contract
//! (`rust_widgets::render::mesh3d` / `rust_widgets::render::math3d`):
//! right-handed eye space, top-left pixel coordinates, depth in `0..=1`, and
//! `Mesh3D::new` index validation. Note that the parent's `render::mesh3d` and
//! `render::math3d` modules are compiled only under the parent's `3d` feature,
//! whereas this crate's `spatial3d` feature enables `rust_widgets/gpu` (not
//! `3d`). [`geom`] therefore mirrors that contract locally and documents the
//! substitution point: when the manifest enables `rust_widgets/3d`, its types
//! can be re-exported here with no behaviour change.
//!
//! `rust_widgets::render::projection` is the parent's presentation-mode module
//! (pages, scaling, indicators), not a 3D projection API; 3D projection lives in
//! `render::mesh3d` and is mirrored by [`geom`].
//!
//! # Rendering and GPU tier (decision D3)
//!
//! [`chart3d::Chart3D`] reads the parent GPU backend ladder and shared adapter
//! selection (`rust_widgets::gpu::{ladder_for_target, shared_selection}`).
//! [`chart3d::Chart3D::render_frame`] projects geometry and tracks the frame
//! loop; [`chart3d::Chart3D::rasterize_frame`] draws the combined mesh through
//! the parent crate's `wgpu_backend::WgpuRenderer` mesh pass (`3d` + `gpu`
//! features) and returns an RGBA bitmap. There is still **no CPU 3D
//! rasterizer**: when no GPU adapter can be initialized the call returns
//! [`chart3d::Chart3DRenderError::RasterizerUnavailable`] honestly.
//!
//! # Safety (decision D4)
//!
//! This module contains no `unsafe` code. All meshes are built through the
//! validated [`geom::Mesh3D::new`] constructor; GPU work delegates to the parent
//! crate's safe `WgpuRenderer` API.
//!
//! # Layer distinction (principle #49)
//!
//! * **Model/render-data layer** (`spatial3d`): [`chart3d::Chart3D`], surfaces, meshes,
//!   scenes, scales, themes, codecs, navigation and picking are resolution-independent
//!   geometry and state.
//! * **Control layer** (`spatial3d` + `device_profile`): the [`chart3d_widget`] `Chart3D`
//!   widget wraps the model, owns `WidgetKind`/events/properties, and re-exports as the
//!   default name; the model stays reachable through [`chart3d::Chart3D`].

pub mod bars;
pub mod chart3d;
#[cfg(device_profile)]
pub mod chart3d_widget;
pub mod codec;
pub mod coord;
pub mod enrichment;
pub mod functions;
pub mod geom;
mod gpu_raster;
pub mod image_item;
pub mod io;
pub mod lines;
pub mod mesh_item;
pub mod navigation;
pub mod picker;
pub mod scales;
pub mod scatter;
pub mod surface;
pub mod theme;
pub mod viewport;

pub use bars::{Bar3D, Bar3DError, Waterfall3D};
pub use chart3d::{
    backend_ladder_tiers, Chart3DFrame, Chart3DItem, Chart3DLabelItem, Chart3DLineItem,
    Chart3DRenderError, Chart3DScatterItem, GpuStatus3D, Lighting3D,
};
#[cfg(device_profile)]
pub use chart3d_widget::Chart3D;
pub use codec::{Data3DCodec, Data3DCodecError, DATA3D_MAGIC, DATA3D_VERSION};
pub use coord::{
    Axis3D, Axis3DKind, CoordSystem3D, CoordSystem3DError, Legend3D, LegendEntry3D,
    ProjectedLegend3D, ProjectedTick3D,
};
pub use enrichment::{Arrow3D, Box3D, Cone3D, CrossHair3D, Dot3D, Enrichment3D, Enrichment3DError};
pub use functions::{Function3D, Function3DError, ParametricSurface3D};
pub use geom::{
    project_mesh, project_point, viewport_matrix, Camera, Mat4, Mat4Axis, Mesh3D, Mesh3DError,
    ProjectedTriangle, ProjectedVertex, Vec3, Vertex3D, DEFAULT_FAR, DEFAULT_FOV_Y, DEFAULT_NEAR,
};
pub use image_item::{Image3D, ImageItem3D, ImageItem3DError};
pub use io::{BitmapError, BitmapWriter, MeshIO, MeshIOError};
pub use lines::{Label3D, LabelAnchor3D, Line3D, ProjectedLabel3D, ProjectedLineSegment3D};
pub use mesh_item::{MeshItem3D, MeshItem3DError};
pub use navigation::{normalize_angle, Navigation3D, NavigationAction};
pub use picker::{PickHit3D, Picker3D};
pub use scales::{
    AutoScaler3D, Bounds3D, GridMapping3D, LinearScale3D, LogScale3D, Scale3DError, Scale3DKind,
};
pub use scatter::{ProjectedScatterPoint, Scatter3D, Scatter3DError, ScatterPoint3D};
pub use surface::{Surface3D, Surface3DError};
pub use theme::{Color3D, ColorMap3DAdapter, Theme3D};
pub use viewport::{grid_viewports, partition, Viewport3D, Viewport3DError};
