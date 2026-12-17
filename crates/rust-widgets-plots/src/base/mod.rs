// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Base primitives for plotting: intervals, samples, geometry, clipping, colour maps,
//! scales, series, rasters, splines and curve fitting.

pub mod argminmax;
pub mod bezier;
pub mod bins;
pub mod clipping;
pub mod color_map;
pub mod downsample;
pub mod fitter;
pub mod geometry;
pub mod interval;
pub mod raster;
pub mod realtime;
pub mod samples;
pub mod scale;
pub mod series;
pub mod spline;
pub mod waveform;

pub use argminmax::{arg_min_max, arg_min_max_y, ArgMinMax};
pub use bezier::bezier_eval;
pub use bins::Bin2D;
pub use clipping::{polygon_clip, segment_clip};
pub use color_map::{
    ColorCycle, ColorMap, ColorMapPreset, HsvColorMap, LinearColorMap, RgbColorMap,
};
pub use downsample::{
    AdaptiveDownsampler, DownsamplePolicy, LttbFitter, MinMaxLttbFitter, DOWNSAMPLE_TARGET_POINTS,
    DOWNSAMPLE_TRIGGER_POINTS,
};
pub use fitter::{CurveFitter, CurveSmoothingFitter, SplineCurveFitter, WeedingFitter};
pub use geometry::{Point3, PolarPoint};
pub use interval::{Interval, IntervalBound};
pub use raster::{GridField, GridRaster, MatrixRaster, RasterData};
pub use realtime::{SamplingState, SamplingThread};
pub use samples::{BoxSample, BoxStats, IntervalSample, SetSample, VectorSample};
pub use scale::{
    format_date_tick, DateAxis, DateInterval, DateScaleEngine, DateTickUnit, LinearScaleEngine,
    LogScaleEngine, ScaleDivision, ScaleEngine, ScaleMapping, ScaleTransform,
};
pub use series::{
    CyclicPointSeries, IntervalSeries, PointSeries, SampleSeries, SeriesData, SetSeries,
};
pub use spline::{
    Spline, SplineBasis, SplineCubic, SplineHeuristic, SplineLocal, SplineParametrization,
    SplinePolynomial,
};
pub use waveform::{WaveformGenerator, WaveformShape};
