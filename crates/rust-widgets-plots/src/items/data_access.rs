// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Uniform item introspection and data extraction.
//!
//! [`ItemDataAccess`] exposes a common view over the 2D plot items: what kind of
//! item it is, how many samples it carries and a unified sample enumeration
//! covering points, intervals, OHLC bars, sample sets, spectro points, vectors and
//! raster cells. Non-data items (grid, mirror axis, record display, text label)
//! report zero samples instead of inventing data.

use crate::base::{Interval, RasterData};

use super::*;

/// Discriminator for every implemented 2D plot item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemKind {
    /// [`CurveItem`].
    Curve,
    /// [`BarsItem`].
    Bars,
    /// [`HistogramItem`].
    Histogram,
    /// [`IntervalCurveItem`].
    IntervalCurve,
    /// [`SpectroCurveItem`].
    SpectroCurve,
    /// [`SpectrogramItem`].
    Spectrogram,
    /// [`BoxPlotItem`].
    BoxPlot,
    /// [`TradingItem`].
    Trading,
    /// [`VectorFieldItem`].
    VectorField,
    /// [`ShapeItem`].
    Shape,
    /// [`ZoneItem`].
    Zone,
    /// [`MarkerItem`].
    Marker,
    /// [`ArrowMarkerItem`].
    ArrowMarker,
    /// [`GridItem`].
    Grid,
    /// [`AxisScaleItem`].
    AxisScale,
    /// [`PaintRecordItem`].
    PaintRecord,
    /// [`SvgImageItem`].
    SvgImage,
    /// [`TextLabelItem`].
    TextLabel,
    /// [`AnnotationItem`].
    Annotation,
}

/// Unified sample enumeration across plot items.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemSample {
    /// A 2D point.
    Point {
        /// Horizontal coordinate.
        x: f64,
        /// Vertical coordinate.
        y: f64,
    },
    /// An interval sample with an associated scalar value.
    ///
    /// Histograms carry the bin span and bin height; interval curves carry the
    /// vertical bound span and the x position. Zones carry the configured interval
    /// with `value = 0.0`.
    Interval {
        /// Interval span.
        interval: Interval,
        /// Associated scalar value.
        value: f64,
    },
    /// One OHLC bar.
    Ohlc(OhlcSample),
    /// A set sample: a position/value plus the raw member values.
    Set {
        /// Position or category value.
        value: f64,
        /// Raw member values.
        values: Vec<f64>,
    },
    /// A value-coloured spectro point.
    Spectro {
        /// Horizontal coordinate.
        x: f64,
        /// Vertical coordinate.
        y: f64,
        /// Value mapped through the colour map.
        value: f64,
    },
    /// One vector field sample.
    Vector {
        /// Anchor x.
        x: f64,
        /// Anchor y.
        y: f64,
        /// Vector x component.
        dx: f64,
        /// Vector y component.
        dy: f64,
    },
    /// One raster cell sample.
    Raster {
        /// Cell centre x.
        x: f64,
        /// Cell centre y.
        y: f64,
        /// Cell value.
        value: f64,
    },
}

/// Common introspection and data extraction over plot items.
pub trait ItemDataAccess {
    /// The item family of this value.
    fn item_kind(&self) -> ItemKind;

    /// Number of extractable samples (zero for non-data items).
    fn sample_count(&self) -> usize;

    /// Samples in storage order.
    fn samples(&self) -> Vec<ItemSample>;
}

fn finite_point(x: f64, y: f64) -> bool {
    x.is_finite() && y.is_finite()
}

fn raster_samples(raster: &dyn RasterData) -> Vec<ItemSample> {
    let width = raster.width();
    let height = raster.height();
    let x_interval = raster.x_interval();
    let y_interval = raster.y_interval();
    if width == 0 || height == 0 || !x_interval.is_valid() || !y_interval.is_valid() {
        return Vec::new();
    }
    let mut samples = Vec::new();
    for row in 0..height {
        for column in 0..width {
            let Some(value) = raster.value(column, row) else { continue };
            if !value.is_finite() {
                continue;
            }
            let tx = if width > 1 { (column as f64 + 0.5) / width as f64 } else { 0.5 };
            let ty = if height > 1 { (row as f64 + 0.5) / height as f64 } else { 0.5 };
            let x = x_interval.min + x_interval.width() * tx;
            let y = y_interval.min + y_interval.width() * ty;
            samples.push(ItemSample::Raster { x, y, value });
        }
    }
    samples
}

impl ItemDataAccess for CurveItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Curve
    }

    fn sample_count(&self) -> usize {
        self.points().iter().filter(|(x, y)| finite_point(*x, *y)).count()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.points()
            .iter()
            .filter(|(x, y)| finite_point(*x, *y))
            .map(|(x, y)| ItemSample::Point { x: *x, y: *y })
            .collect()
    }
}

impl ItemDataAccess for BarsItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Bars
    }

    fn sample_count(&self) -> usize {
        self.series()
            .iter()
            .flat_map(|series| series.points.iter())
            .filter(|(x, y)| finite_point(*x, *y))
            .count()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.series()
            .iter()
            .flat_map(|series| series.points.iter())
            .filter(|(x, y)| finite_point(*x, *y))
            .map(|(x, y)| ItemSample::Point { x: *x, y: *y })
            .collect()
    }
}

impl ItemDataAccess for HistogramItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Histogram
    }

    fn sample_count(&self) -> usize {
        self.samples().len()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.samples()
            .iter()
            .map(|sample| ItemSample::Interval { interval: sample.interval, value: sample.value })
            .collect()
    }
}

impl ItemDataAccess for IntervalCurveItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::IntervalCurve
    }

    fn sample_count(&self) -> usize {
        self.points().iter().filter(|point| point.is_finite()).count()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.points()
            .iter()
            .filter(|point| point.is_finite())
            .map(|point| ItemSample::Interval {
                interval: Interval::new(point.lower, point.upper),
                value: point.x,
            })
            .collect()
    }
}

impl ItemDataAccess for SpectroCurveItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::SpectroCurve
    }

    fn sample_count(&self) -> usize {
        self.points().iter().filter(|point| point.is_finite()).count()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.points()
            .iter()
            .filter(|point| point.is_finite())
            .map(|point| ItemSample::Spectro { x: point.x, y: point.y, value: point.value })
            .collect()
    }
}

impl ItemDataAccess for SpectrogramItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Spectrogram
    }

    fn sample_count(&self) -> usize {
        self.raster_ref().map(|raster| raster_samples(raster).len()).unwrap_or(0)
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.raster_ref().map(raster_samples).unwrap_or_default()
    }
}

impl ItemDataAccess for BoxPlotItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::BoxPlot
    }

    fn sample_count(&self) -> usize {
        self.samples().len()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.samples()
            .iter()
            .map(|sample| ItemSample::Set {
                value: sample.position,
                values: sample.samples.clone(),
            })
            .collect()
    }
}

impl ItemDataAccess for TradingItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Trading
    }

    fn sample_count(&self) -> usize {
        self.samples().iter().filter(|sample| sample.is_finite()).count()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.samples()
            .iter()
            .filter(|sample| sample.is_finite())
            .map(|sample| ItemSample::Ohlc(*sample))
            .collect()
    }
}

impl ItemDataAccess for VectorFieldItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::VectorField
    }

    fn sample_count(&self) -> usize {
        self.samples()
            .iter()
            .filter(|sample| {
                sample.x.is_finite()
                    && sample.y.is_finite()
                    && sample.vector_x.is_finite()
                    && sample.vector_y.is_finite()
            })
            .count()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.samples()
            .iter()
            .filter(|sample| {
                sample.x.is_finite()
                    && sample.y.is_finite()
                    && sample.vector_x.is_finite()
                    && sample.vector_y.is_finite()
            })
            .map(|sample| ItemSample::Vector {
                x: sample.x,
                y: sample.y,
                dx: sample.vector_x,
                dy: sample.vector_y,
            })
            .collect()
    }
}

impl ItemDataAccess for ShapeItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Shape
    }

    fn sample_count(&self) -> usize {
        self.samples().len()
    }

    fn samples(&self) -> Vec<ItemSample> {
        match self.shape() {
            ShapeKind::Polygon(points) | ShapeKind::Path(points) => points
                .iter()
                .filter(|(x, y)| finite_point(*x, *y))
                .map(|(x, y)| ItemSample::Point { x: *x, y: *y })
                .collect(),
            ShapeKind::Circle { center, .. } => {
                if finite_point(center.0, center.1) {
                    vec![ItemSample::Point { x: center.0, y: center.1 }]
                } else {
                    Vec::new()
                }
            }
            ShapeKind::Rect { x, y, .. } => {
                if finite_point(*x, *y) {
                    vec![ItemSample::Point { x: *x, y: *y }]
                } else {
                    Vec::new()
                }
            }
        }
    }
}

impl ItemDataAccess for ZoneItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Zone
    }

    fn sample_count(&self) -> usize {
        self.samples().len()
    }

    fn samples(&self) -> Vec<ItemSample> {
        let mut samples = Vec::new();
        if let Some(interval) = self.x_interval().filter(Interval::is_valid) {
            samples.push(ItemSample::Interval { interval, value: 0.0 });
        }
        if let Some(interval) = self.y_interval().filter(Interval::is_valid) {
            samples.push(ItemSample::Interval { interval, value: 0.0 });
        }
        samples
    }
}

impl ItemDataAccess for MarkerItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Marker
    }

    fn sample_count(&self) -> usize {
        self.markers().iter().filter(|marker| marker.is_finite()).count()
    }

    fn samples(&self) -> Vec<ItemSample> {
        self.markers()
            .iter()
            .filter(|marker| marker.is_finite())
            .map(|marker| ItemSample::Point { x: marker.x, y: marker.y })
            .collect()
    }
}

impl ItemDataAccess for ArrowMarkerItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::ArrowMarker
    }

    fn sample_count(&self) -> usize {
        self.samples().len()
    }

    fn samples(&self) -> Vec<ItemSample> {
        let Some((start, end)) = self.endpoints() else {
            return Vec::new();
        };
        if !finite_point(start.0, start.1) || !finite_point(end.0, end.1) {
            return Vec::new();
        }
        vec![ItemSample::Point { x: start.0, y: start.1 }, ItemSample::Point { x: end.0, y: end.1 }]
    }
}

impl ItemDataAccess for GridItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Grid
    }

    fn sample_count(&self) -> usize {
        0
    }

    fn samples(&self) -> Vec<ItemSample> {
        Vec::new()
    }
}

impl ItemDataAccess for AxisScaleItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::AxisScale
    }

    fn sample_count(&self) -> usize {
        0
    }

    fn samples(&self) -> Vec<ItemSample> {
        Vec::new()
    }
}

impl ItemDataAccess for PaintRecordItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::PaintRecord
    }

    fn sample_count(&self) -> usize {
        0
    }

    fn samples(&self) -> Vec<ItemSample> {
        Vec::new()
    }
}

impl ItemDataAccess for SvgImageItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::SvgImage
    }

    fn sample_count(&self) -> usize {
        0
    }

    fn samples(&self) -> Vec<ItemSample> {
        Vec::new()
    }
}

impl ItemDataAccess for TextLabelItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::TextLabel
    }

    fn sample_count(&self) -> usize {
        0
    }

    fn samples(&self) -> Vec<ItemSample> {
        Vec::new()
    }
}

impl ItemDataAccess for AnnotationItem {
    fn item_kind(&self) -> ItemKind {
        ItemKind::Annotation
    }

    fn sample_count(&self) -> usize {
        0
    }

    fn samples(&self) -> Vec<ItemSample> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{BoxSample, IntervalSample, MatrixRaster, VectorSample};

    #[test]
    fn every_item_kind_reports_its_scale_and_samples() {
        let curve = CurveItem::new("c", vec![(0.0, 1.0), (f64::NAN, 2.0), (3.0, 4.0)]);
        assert_eq!(curve.item_kind(), ItemKind::Curve);
        assert_eq!(curve.sample_count(), 2);
        assert_eq!(
            curve.samples(),
            vec![ItemSample::Point { x: 0.0, y: 1.0 }, ItemSample::Point { x: 3.0, y: 4.0 }]
        );

        let bars = BarsItem::from_points("b", vec![(1.0, 2.0), (2.0, 3.0)]);
        assert_eq!(bars.item_kind(), ItemKind::Bars);
        assert_eq!(bars.samples().len(), 2);
        assert_eq!(bars.sample_count(), bars.samples().len());

        let histogram = HistogramItem::from_values("h", &[1.0, 2.0, 2.5, 3.0], 3);
        assert_eq!(histogram.item_kind(), ItemKind::Histogram);
        let histogram_samples = ItemDataAccess::samples(&histogram);
        assert_eq!(histogram.sample_count(), histogram_samples.len());
        assert!(histogram_samples
            .iter()
            .all(|sample| matches!(sample, ItemSample::Interval { .. })));

        let interval = IntervalCurveItem::new("i", vec![IntervalPoint::new(1.0, 2.0, 4.0)]);
        assert_eq!(interval.item_kind(), ItemKind::IntervalCurve);
        assert_eq!(interval.samples().len(), 1);

        let spectro = SpectroCurveItem::new("s", vec![SpectroPoint::new(1.0, 2.0, 3.0)]);
        assert_eq!(spectro.item_kind(), ItemKind::SpectroCurve);
        assert_eq!(spectro.sample_count(), 1);
        assert!(matches!(spectro.samples()[0], ItemSample::Spectro { .. }));

        let raster = MatrixRaster::new(
            2,
            2,
            vec![1.0, 2.0, 3.0, 4.0],
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
        .expect("raster");
        let spectrogram = SpectrogramItem::new("g", Box::new(raster));
        assert_eq!(spectrogram.item_kind(), ItemKind::Spectrogram);
        assert_eq!(spectrogram.sample_count(), 4);
        assert_eq!(spectrogram.samples().len(), 4);
        assert!(spectrogram
            .samples()
            .iter()
            .all(|sample| matches!(sample, ItemSample::Raster { .. })));

        let box_plot = BoxPlotItem::new("x", vec![BoxSample::new(1.0, vec![1.0, 2.0, 3.0])]);
        assert_eq!(box_plot.item_kind(), ItemKind::BoxPlot);
        assert_eq!(box_plot.sample_count(), 1);
        assert!(matches!(ItemDataAccess::samples(&box_plot)[0], ItemSample::Set { .. }));

        let trading = TradingItem::new("t", vec![OhlcSample::new(1.0, 1.0, 2.0, 0.5, 1.5)]);
        assert_eq!(trading.item_kind(), ItemKind::Trading);
        assert!(matches!(ItemDataAccess::samples(&trading)[0], ItemSample::Ohlc(_)));

        let vector = VectorFieldItem::new("v", vec![VectorSample::new(1.0, 2.0, 0.5, -0.5)]);
        assert_eq!(vector.item_kind(), ItemKind::VectorField);
        assert!(matches!(ItemDataAccess::samples(&vector)[0], ItemSample::Vector { .. }));

        let shape = ShapeItem::polygon("sh", vec![(0.0, 0.0), (1.0, 0.0), (0.5, 1.0)]);
        assert_eq!(shape.item_kind(), ItemKind::Shape);
        assert_eq!(shape.sample_count(), 3);

        let zone = ZoneItem::vertical("z", Interval::new(1.0, 2.0));
        assert_eq!(zone.item_kind(), ItemKind::Zone);
        assert_eq!(zone.samples().len(), 1);

        let marker =
            MarkerItem::from_markers("m", vec![Marker::new(1.0, 2.0), Marker::new(f64::NAN, 0.0)]);
        assert_eq!(marker.item_kind(), ItemKind::Marker);
        assert_eq!(marker.sample_count(), 1);

        let arrow = ArrowMarkerItem::new("a", (0.0, 0.0), (2.0, 2.0));
        assert_eq!(arrow.item_kind(), ItemKind::ArrowMarker);
        assert_eq!(arrow.samples().len(), 2);
    }

    #[test]
    fn non_data_items_and_empty_inputs_report_zero_samples() {
        let grid = GridItem::new("g");
        assert_eq!(grid.item_kind(), ItemKind::Grid);
        assert_eq!(grid.sample_count(), 0);
        assert!(grid.samples().is_empty());

        let axis = AxisScaleItem::auto("a", AxisOrientation::Horizontal);
        assert_eq!(axis.item_kind(), ItemKind::AxisScale);
        assert!(axis.samples().is_empty());

        let record = PaintRecordItem::empty("r");
        assert_eq!(record.item_kind(), ItemKind::PaintRecord);
        assert_eq!(record.sample_count(), 0);

        let label = TextLabelItem::new("l", "text");
        assert_eq!(label.item_kind(), ItemKind::TextLabel);
        let annotation = AnnotationItem::new("a", "note", 1.0, 2.0);
        assert_eq!(annotation.item_kind(), ItemKind::Annotation);
        assert_eq!(annotation.sample_count(), 0);
        assert!(annotation.samples().is_empty());
        assert_eq!(label.sample_count(), 0);

        let empty_curve = CurveItem::new("c", Vec::new());
        assert_eq!(empty_curve.sample_count(), 0);
        assert!(empty_curve.samples().is_empty());

        let empty_histogram = HistogramItem::new("h", Vec::new());
        assert_eq!(empty_histogram.sample_count(), 0);

        let empty_spectrogram = SpectrogramItem::empty("s");
        assert_eq!(empty_spectrogram.sample_count(), 0);
        assert!(empty_spectrogram.samples().is_empty());

        let empty_box = BoxPlotItem::new("b", Vec::new());
        assert_eq!(empty_box.sample_count(), 0);

        let empty_arrow = ArrowMarkerItem::empty("a");
        assert_eq!(empty_arrow.sample_count(), 0);

        let empty_zone = ZoneItem::new("z", None, None);
        assert_eq!(empty_zone.sample_count(), 0);

        let interval_sample = IntervalSample::new(Interval::new(0.0, 1.0), 2.0);
        let single_histogram = HistogramItem::new("h", vec![interval_sample]);
        assert_eq!(single_histogram.sample_count(), 1);
    }
}
