// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Zero-copy plot-item view over a [`CyclicPointSeries`].

use crate::base::CyclicPointSeries;
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

impl PlotItem for CyclicPointSeries {
    fn title(&self) -> &str {
        CyclicPointSeries::title(self)
    }

    fn is_visible(&self) -> bool {
        CyclicPointSeries::is_visible(self)
    }

    fn set_visible(&mut self, visible: bool) {
        CyclicPointSeries::set_visible(self, visible);
    }

    fn legend_label(&self) -> Option<&str> {
        let title = CyclicPointSeries::title(self);
        (!title.is_empty()).then_some(title)
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (x, y) in self.iter() {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        if min_x.is_finite() && min_y.is_finite() && max_x >= min_x && max_y >= min_y {
            Some((min_x, min_y, max_x - min_x, max_y - min_y))
        } else {
            None
        }
    }

    fn series_data(&self) -> Vec<(String, Vec<(f64, f64)>)> {
        let title = CyclicPointSeries::title(self);
        let name = if title.is_empty() { "realtime".to_string() } else { title.to_string() };
        vec![(name, self.iter().collect())]
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !CyclicPointSeries::is_visible(self) {
            return;
        }
        let mut previous: Option<(f64, f64)> = None;
        for point in self.iter() {
            if !point.0.is_finite() || !point.1.is_finite() {
                previous = None;
                continue;
            }
            if let Some(last) = previous {
                if let Some((start, end)) = mapper.clip_segment(last, point) {
                    ctx.draw_line(to_core_point(start), to_core_point(end), 1.5, self.color());
                }
            }
            previous = Some(point);
        }
    }
}
