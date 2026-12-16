// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Figure-level axis range and tick alignment constraints.

use crate::base::Interval;

/// Which axis the constraint aligns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignAxis {
    /// Horizontal axis.
    X,
    /// Vertical axis.
    Y,
}

/// How ranges are combined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignMode {
    /// Expand every range to the union of all ranges.
    Union,
    /// Shrink every range to the common intersection (no-op when empty).
    Intersection,
}

/// One subplot's axis ranges and tick counts.
#[derive(Debug, Clone, PartialEq)]
pub struct SubplotAxes {
    /// Subplot/cell identifier.
    pub cell: usize,
    /// Horizontal range.
    pub x: Interval,
    /// Vertical range.
    pub y: Interval,
    /// Horizontal tick interval count.
    pub x_ticks: usize,
    /// Vertical tick interval count.
    pub y_ticks: usize,
}

/// An alignment constraint applied to a set of subplots.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisAlignment {
    /// Aligned axis.
    pub axis: AlignAxis,
    /// Combination mode.
    pub mode: AlignMode,
    /// Optional uniform tick count applied to every subplot.
    pub ticks: Option<usize>,
}

/// Result of applying an alignment constraint.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisAlignmentReport {
    /// The shared range applied to each subplot.
    pub aligned: Interval,
    /// Cell identifiers whose range or tick count changed.
    pub changed: Vec<usize>,
}

impl AxisAlignment {
    /// Creates an alignment constraint for `axis` with `mode`.
    pub fn new(axis: AlignAxis, mode: AlignMode) -> Self {
        Self { axis, mode, ticks: None }
    }

    /// Sets a uniform tick interval count for all participating subplots.
    pub fn with_ticks(mut self, ticks: usize) -> Self {
        self.ticks = Some(ticks.max(1));
        self
    }

    /// Applies the constraint to `subplots`.
    ///
    /// Returns `None` when no valid range exists or an intersection is empty;
    /// in that case no subplot is modified.
    pub fn apply(&self, subplots: &mut [SubplotAxes]) -> Option<AxisAlignmentReport> {
        if subplots.is_empty() {
            return None;
        }
        let mut shared: Option<Interval> = None;
        for subplot in subplots.iter() {
            let range = match self.axis {
                AlignAxis::X => subplot.x,
                AlignAxis::Y => subplot.y,
            };
            if !range.is_valid() {
                continue;
            }
            shared = Some(match (shared, self.mode) {
                (None, _) => range,
                (Some(current), AlignMode::Union) => {
                    Interval::new(current.min.min(range.min), current.max.max(range.max))
                }
                (Some(current), AlignMode::Intersection) => {
                    let low = current.min.max(range.min);
                    let high = current.max.min(range.max);
                    if low >= high {
                        return None;
                    }
                    Interval::new(low, high)
                }
            });
        }
        let aligned = shared?;
        if self.mode == AlignMode::Intersection && aligned.width() <= 0.0 {
            return None;
        }
        let mut changed = Vec::new();
        for subplot in subplots.iter_mut() {
            let mut was_changed = false;
            match self.axis {
                AlignAxis::X => {
                    if subplot.x != aligned {
                        subplot.x = aligned;
                        was_changed = true;
                    }
                    if let Some(ticks) = self.ticks {
                        if subplot.x_ticks != ticks {
                            subplot.x_ticks = ticks;
                            was_changed = true;
                        }
                    }
                }
                AlignAxis::Y => {
                    if subplot.y != aligned {
                        subplot.y = aligned;
                        was_changed = true;
                    }
                    if let Some(ticks) = self.ticks {
                        if subplot.y_ticks != ticks {
                            subplot.y_ticks = ticks;
                            was_changed = true;
                        }
                    }
                }
            }
            if was_changed {
                changed.push(subplot.cell);
            }
        }
        Some(AxisAlignmentReport { aligned, changed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subplots() -> Vec<SubplotAxes> {
        vec![
            SubplotAxes {
                cell: 0,
                x: Interval::new(0.0, 10.0),
                y: Interval::new(-1.0, 1.0),
                x_ticks: 4,
                y_ticks: 3,
            },
            SubplotAxes {
                cell: 1,
                x: Interval::new(5.0, 20.0),
                y: Interval::new(0.0, 4.0),
                x_ticks: 6,
                y_ticks: 5,
            },
        ]
    }

    #[test]
    fn union_alignment_expands_ranges_and_ticks() {
        let mut axes = subplots();
        let before_x: Vec<Interval> = axes.iter().map(|a| a.x).collect();
        assert_eq!(before_x[0], Interval::new(0.0, 10.0));
        assert_eq!(before_x[1], Interval::new(5.0, 20.0));
        let alignment = AxisAlignment::new(AlignAxis::X, AlignMode::Union).with_ticks(5);
        let report = alignment.apply(&mut axes).expect("union");
        assert_eq!(report.aligned, Interval::new(0.0, 20.0));
        assert_eq!(report.changed, vec![0, 1]);
        assert!(axes.iter().all(|a| a.x == Interval::new(0.0, 20.0)));
        assert!(axes.iter().all(|a| a.x_ticks == 5));
        assert_eq!(axes[0].y, Interval::new(-1.0, 1.0), "other axis untouched");

        let mut y_axes = subplots();
        let y_alignment = AxisAlignment::new(AlignAxis::Y, AlignMode::Union);
        let report = y_alignment.apply(&mut y_axes).expect("union y");
        assert_eq!(report.aligned, Interval::new(-1.0, 4.0));
        assert!(y_axes.iter().all(|a| a.y == Interval::new(-1.0, 4.0)));
    }

    #[test]
    fn intersection_alignment_and_empty_cases() {
        let mut axes = subplots();
        let alignment = AxisAlignment::new(AlignAxis::X, AlignMode::Intersection);
        let report = alignment.apply(&mut axes).expect("overlap");
        assert_eq!(report.aligned, Interval::new(5.0, 10.0));
        assert!(axes.iter().all(|a| a.x == Interval::new(5.0, 10.0)));

        let mut disjoint = vec![
            SubplotAxes {
                cell: 0,
                x: Interval::new(0.0, 1.0),
                y: Interval::new(0.0, 1.0),
                x_ticks: 2,
                y_ticks: 2,
            },
            SubplotAxes {
                cell: 1,
                x: Interval::new(2.0, 3.0),
                y: Interval::new(0.0, 1.0),
                x_ticks: 2,
                y_ticks: 2,
            },
        ];
        let result = alignment.apply(&mut disjoint);
        assert!(result.is_none());
        assert_eq!(disjoint[0].x, Interval::new(0.0, 1.0));
        assert_eq!(disjoint[1].x, Interval::new(2.0, 3.0));

        assert!(alignment.apply(&mut []).is_none());
        let mut all_invalid = vec![SubplotAxes {
            cell: 0,
            x: Interval::empty(),
            y: Interval::empty(),
            x_ticks: 2,
            y_ticks: 2,
        }];
        assert!(alignment.apply(&mut all_invalid).is_none());
    }
}
