// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Multi-axis event routing across parasite/overlapping axis regions.

use rust_widgets::core::Rect;

/// One routable axis region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AxisRegion {
    /// Stable axis identifier.
    pub id: usize,
    /// Hit rectangle in pixels.
    pub rect: Rect,
    /// Stacking layer; higher layers sit on top.
    pub layer: i32,
}

/// Result of routing a pointer position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteOutcome {
    /// The topmost overlapping region received the event.
    Hit {
        /// Axis identifier.
        axis_id: usize,
        /// Layer of the hit region.
        layer: i32,
    },
    /// No region matched; the configured fallback axis received the event.
    Fallback {
        /// Fallback axis identifier.
        axis_id: usize,
    },
    /// No region matched and no fallback is configured.
    Miss,
}

/// Routes pointer events to overlapping axis regions with top-layer priority.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AxisEventRouter {
    regions: Vec<AxisRegion>,
    fallback: Option<usize>,
}

impl AxisEventRouter {
    /// Creates an empty router without a fallback.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a region on layer `0`.
    pub fn add_region(&mut self, id: usize, rect: Rect) -> bool {
        self.add_region_with_layer(id, rect, 0)
    }

    /// Registers a region on an explicit layer. Rejects zero-sized regions.
    pub fn add_region_with_layer(&mut self, id: usize, rect: Rect, layer: i32) -> bool {
        if rect.width == 0 || rect.height == 0 {
            return false;
        }
        self.regions.push(AxisRegion { id, rect, layer });
        true
    }

    /// Removes every region with `id`, returning how many were removed.
    pub fn remove(&mut self, id: usize) -> usize {
        let before = self.regions.len();
        self.regions.retain(|region| region.id != id);
        before - self.regions.len()
    }

    /// Removes all regions.
    pub fn clear(&mut self) {
        self.regions.clear();
    }

    /// Registered regions in insertion order.
    pub fn regions(&self) -> &[AxisRegion] {
        &self.regions
    }

    /// Sets the fallback axis used when no region matches.
    pub fn set_fallback(&mut self, axis_id: Option<usize>) {
        self.fallback = axis_id;
    }

    /// The configured fallback axis.
    pub fn fallback(&self) -> Option<usize> {
        self.fallback
    }

    /// Routes a pointer position to the topmost containing region.
    ///
    /// Higher `layer` wins; equal layers resolve to the later-inserted region.
    /// Non-finite positions or zero-sized regions are skipped.
    pub fn route(&self, x: f32, y: f32) -> RouteOutcome {
        if !x.is_finite() || !y.is_finite() {
            return match self.fallback {
                Some(axis_id) => RouteOutcome::Fallback { axis_id },
                None => RouteOutcome::Miss,
            };
        }
        let mut best: Option<&AxisRegion> = None;
        for region in &self.regions {
            let left = region.rect.x as f32;
            let top = region.rect.y as f32;
            let right = left + region.rect.width as f32;
            let bottom = top + region.rect.height as f32;
            let inside = x >= left && x <= right && y >= top && y <= bottom;
            if !inside {
                continue;
            }
            let replace = match best {
                None => true,
                Some(current) => {
                    region.layer > current.layer
                        || (region.layer == current.layer && self.is_later(region, current))
                }
            };
            if replace {
                best = Some(region);
            }
        }
        match best {
            Some(region) => RouteOutcome::Hit { axis_id: region.id, layer: region.layer },
            None => match self.fallback {
                Some(axis_id) => RouteOutcome::Fallback { axis_id },
                None => RouteOutcome::Miss,
            },
        }
    }

    fn is_later(&self, candidate: &AxisRegion, current: &AxisRegion) -> bool {
        let candidate_index = self.regions.iter().position(|region| region == candidate);
        let current_index = self.regions.iter().position(|region| region == current);
        match (candidate_index, current_index) {
            (Some(a), Some(b)) => a > b,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_regions_resolve_to_the_top_layer() {
        let mut router = AxisEventRouter::new();
        assert!(router.add_region_with_layer(1, Rect::new(0, 0, 100, 100), 0));
        assert!(router.add_region_with_layer(2, Rect::new(50, 0, 100, 100), 1));
        assert!(!router.add_region_with_layer(3, Rect::new(0, 0, 0, 10), 5));
        assert_eq!(
            router.route(75.0, 50.0),
            RouteOutcome::Hit { axis_id: 2, layer: 1 },
            "higher layer wins in the overlap"
        );
        assert_eq!(router.route(10.0, 50.0), RouteOutcome::Hit { axis_id: 1, layer: 0 });
        assert_eq!(router.route(300.0, 300.0), RouteOutcome::Miss);
        // Equal layers resolve to the later insertion.
        assert!(router.add_region_with_layer(4, Rect::new(0, 0, 100, 100), 0));
        assert_eq!(router.route(10.0, 50.0), RouteOutcome::Hit { axis_id: 4, layer: 0 });
    }

    #[test]
    fn fallback_and_degenerate_inputs() {
        let mut router = AxisEventRouter::new();
        assert_eq!(router.route(1.0, 1.0), RouteOutcome::Miss);
        router.set_fallback(Some(9));
        assert_eq!(router.fallback(), Some(9));
        assert_eq!(router.route(1.0, 1.0), RouteOutcome::Fallback { axis_id: 9 });
        assert_eq!(router.route(f32::NAN, 1.0), RouteOutcome::Fallback { axis_id: 9 });
        router.set_fallback(None);
        assert_eq!(router.route(f32::NAN, 1.0), RouteOutcome::Miss);

        assert!(!router.add_region_with_layer(1, Rect::new(0, 0, 0, 10), 0));
        assert!(router.regions().is_empty());
        assert!(router.add_region(1, Rect::new(0, 0, 10, 10)));
        assert_eq!(router.remove(1), 1);
        assert_eq!(router.remove(1), 0);
        router.add_region(2, Rect::new(0, 0, 10, 10));
        router.clear();
        assert!(router.regions().is_empty());
    }
}
