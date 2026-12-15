// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Real interval with explicit boundary openness.

/// Whether an endpoint belongs to the interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntervalBound {
    /// The endpoint is included.
    Closed,
    /// The endpoint is excluded.
    Open,
}

/// A real interval `min .. max` with independent boundary flags.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    /// Lower endpoint.
    pub min: f64,
    /// Upper endpoint.
    pub max: f64,
    /// Lower boundary openness.
    pub lower: IntervalBound,
    /// Upper boundary openness.
    pub upper: IntervalBound,
}

impl Interval {
    /// Creates a closed interval. Values are normalised so `min <= max`.
    pub fn new(min: f64, max: f64) -> Self {
        let (min, max) = if min <= max { (min, max) } else { (max, min) };
        Self { min, max, lower: IntervalBound::Closed, upper: IntervalBound::Closed }
    }

    /// Creates an interval with explicit boundary flags, normalising order.
    pub fn with_bounds(min: f64, max: f64, lower: IntervalBound, upper: IntervalBound) -> Self {
        if min <= max {
            Self { min, max, lower, upper }
        } else {
            Self { min: max, max: min, lower: upper, upper: lower }
        }
    }

    /// An empty closed interval at `0.0`.
    pub fn empty() -> Self {
        Self { min: 0.0, max: 0.0, lower: IntervalBound::Open, upper: IntervalBound::Open }
    }

    /// Returns the interval with endpoints ordered ascending, swapping bounds with them.
    pub fn normalized(self) -> Self {
        Self::with_bounds(self.min, self.max, self.lower, self.upper)
    }

    /// Whether the interval contains at least one real number and finite bounds.
    pub fn is_valid(&self) -> bool {
        if !self.min.is_finite() || !self.max.is_finite() || self.min > self.max {
            return false;
        }
        if self.min < self.max {
            return true;
        }
        // A singleton is non-empty only when both endpoints are closed.
        self.lower == IntervalBound::Closed && self.upper == IntervalBound::Closed
    }

    /// Whether the interval is empty or invalid.
    pub fn is_empty(&self) -> bool {
        !self.is_valid()
    }

    /// Length of the interval; invalid or empty intervals report `0.0`.
    pub fn width(&self) -> f64 {
        if self.is_valid() {
            self.max - self.min
        } else {
            0.0
        }
    }

    /// Whether `value` lies in the interval; NaN is never contained.
    pub fn contains(&self, value: f64) -> bool {
        if !self.is_valid() || !value.is_finite() {
            return false;
        }
        let above_lower = match self.lower {
            IntervalBound::Closed => value >= self.min,
            IntervalBound::Open => value > self.min,
        };
        let below_upper = match self.upper {
            IntervalBound::Closed => value <= self.max,
            IntervalBound::Open => value < self.max,
        };
        above_lower && below_upper
    }

    /// Whether two intervals share at least one point.
    pub fn intersects(&self, other: &Self) -> bool {
        self.intersection(other).is_some()
    }

    /// Intersection of two intervals, or `None` when they are disjoint.
    pub fn intersection(&self, other: &Self) -> Option<Self> {
        if !self.is_valid() || !other.is_valid() {
            return None;
        }
        let (min, lower) = if self.min > other.min {
            (self.min, self.lower)
        } else if self.min < other.min {
            (other.min, other.lower)
        } else {
            (self.min, closed_intersection(self.lower, other.lower))
        };
        let (max, upper) = if self.max < other.max {
            (self.max, self.upper)
        } else if self.max > other.max {
            (other.max, other.upper)
        } else {
            (self.max, closed_intersection(self.upper, other.upper))
        };
        let result = Self { min, max, lower, upper };
        if result.is_valid() {
            Some(result)
        } else {
            None
        }
    }

    /// Smallest interval containing both; `None` if either is invalid.
    pub fn union(&self, other: &Self) -> Option<Self> {
        if !self.is_valid() || !other.is_valid() {
            return None;
        }
        let (min, lower) = if self.min < other.min {
            (self.min, self.lower)
        } else if self.min > other.min {
            (other.min, other.lower)
        } else {
            (self.min, open_union(self.lower, other.lower))
        };
        let (max, upper) = if self.max > other.max {
            (self.max, self.upper)
        } else if self.max < other.max {
            (other.max, other.upper)
        } else {
            (self.max, open_union(self.upper, other.upper))
        };
        Some(Self { min, max, lower, upper })
    }

    /// Grows the interval to also contain `value`.
    pub fn extend_point(&mut self, value: f64) {
        if !value.is_finite() {
            return;
        }
        if self.is_empty() {
            *self = Self::new(value, value);
            return;
        }
        if value < self.min {
            self.min = value;
            self.lower = IntervalBound::Closed;
        }
        if value > self.max {
            self.max = value;
            self.upper = IntervalBound::Closed;
        }
    }

    /// Grows the interval to cover `other`.
    pub fn extend_interval(&mut self, other: &Self) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = *other;
            return;
        }
        let merged = self.union(other);
        if let Some(merged) = merged {
            *self = merged;
        }
    }
}

fn closed_intersection(a: IntervalBound, b: IntervalBound) -> IntervalBound {
    if a == IntervalBound::Closed && b == IntervalBound::Closed {
        IntervalBound::Closed
    } else {
        IntervalBound::Open
    }
}

fn open_union(a: IntervalBound, b: IntervalBound) -> IntervalBound {
    if a == IntervalBound::Open || b == IntervalBound::Open {
        IntervalBound::Open
    } else {
        IntervalBound::Closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_and_singleton_validity() {
        let i = Interval::new(5.0, 1.0);
        assert_eq!((i.min, i.max), (1.0, 5.0));
        assert!(i.is_valid());
        let open_singleton =
            Interval::with_bounds(2.0, 2.0, IntervalBound::Open, IntervalBound::Closed);
        assert!(!open_singleton.is_valid());
        assert!(open_singleton.is_empty());
        let closed_singleton = Interval::new(2.0, 2.0);
        assert!(closed_singleton.contains(2.0));
    }

    #[test]
    fn open_bounds_exclude_endpoints() {
        let i = Interval::with_bounds(0.0, 1.0, IntervalBound::Open, IntervalBound::Open);
        assert!(!i.contains(0.0));
        assert!(i.contains(0.5));
        assert!(!i.contains(1.0));
        assert!(!i.contains(f64::NAN));
        assert_eq!(i.width(), 1.0);
    }

    #[test]
    fn intersection_respects_touching_bounds() {
        let a = Interval::new(0.0, 1.0);
        let b = Interval::new(1.0, 2.0);
        let hit = a.intersection(&b).expect("closed intervals meet at 1.0");
        assert!(hit.contains(1.0));

        let open = Interval::with_bounds(0.0, 1.0, IntervalBound::Closed, IntervalBound::Open);
        assert!(open.intersection(&b).is_none());
    }

    #[test]
    fn union_and_extend() {
        let a = Interval::new(0.0, 2.0);
        let b = Interval::new(3.0, 4.0);
        let u = a.union(&b).unwrap();
        assert_eq!((u.min, u.max), (0.0, 4.0));

        let mut e = Interval::empty();
        e.extend_point(4.0);
        e.extend_point(-1.0);
        assert_eq!((e.min, e.max), (-1.0, 4.0));
        e.extend_interval(&Interval::new(5.0, 6.0));
        assert_eq!((e.min, e.max), (-1.0, 6.0));
    }

    #[test]
    fn invalid_intervals_are_empty() {
        let nan = Interval::new(f64::NAN, 1.0);
        assert!(!nan.is_valid());
        assert_eq!(nan.width(), 0.0);
        assert!(nan.intersection(&Interval::new(0.0, 1.0)).is_none());
    }
}
