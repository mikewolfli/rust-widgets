// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Base primitives for plotting: intervals, samples, geometry, clipping, colour maps,
//! scales, series, rasters, splines and curve fitting.

pub mod bezier;
pub mod clipping;
pub mod color_map;
pub mod fitter;
pub mod geometry;
pub mod interval;
pub mod raster;
pub mod samples;
pub mod scale;
pub mod series;
pub mod spline;

pub use bezier::bezier_eval;
pub use clipping::{polygon_clip, segment_clip};
pub use color_map::{
    ColorCycle, ColorMap, ColorMapPreset, HsvColorMap, LinearColorMap, RgbColorMap,
};
pub use fitter::{CurveFitter, SplineCurveFitter, WeedingFitter};
pub use geometry::{Point3, PolarPoint};
pub use interval::{Interval, IntervalBound};
pub use raster::{GridRaster, MatrixRaster, RasterData};
pub use samples::{BoxSample, BoxStats, IntervalSample, SetSample, VectorSample};
pub use scale::{
    DateAxis, DateScaleEngine, LinearScaleEngine, LogScaleEngine, ScaleDivision, ScaleEngine,
    ScaleMapping, ScaleTransform,
};
pub use series::{IntervalSeries, PointSeries, SampleSeries, SeriesData, SetSeries};
pub use spline::{
    Spline, SplineBasis, SplineCubic, SplineLocal, SplineParametrization, SplinePolynomial,
};
