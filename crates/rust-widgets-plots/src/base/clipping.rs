// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polygon and segment clipping against a rectangular clip window.

/// Clips a line segment to an axis-aligned rectangle `(x, y, width, height)`.
///
/// Implements Liang–Barsky clipping. Degenerate (zero-length) segments are preserved when
/// their single point lies inside the window and dropped otherwise. Non-finite endpoints
/// are rejected.
pub fn segment_clip(
    start: (f64, f64),
    end: (f64, f64),
    clip: (f64, f64, f64, f64),
) -> Option<((f64, f64), (f64, f64))> {
    if !start.0.is_finite()
        || !start.1.is_finite()
        || !end.0.is_finite()
        || !end.1.is_finite()
        || clip.2 < 0.0
        || clip.3 < 0.0
    {
        return None;
    }
    let (x_min, y_min, width, height) = clip;
    let x_max = x_min + width;
    let y_max = y_min + height;
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let checks = [
        (-dx, start.0 - x_min),
        (dx, x_max - start.0),
        (-dy, start.1 - y_min),
        (dy, y_max - start.1),
    ];
    for (p, q) in checks {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    Some(((start.0 + t0 * dx, start.1 + t0 * dy), (start.0 + t1 * dx, start.1 + t1 * dy)))
}

/// Clips a polygon against an axis-aligned rectangle, returning the clipped vertex ring.
///
/// Uses Sutherland–Hodgman clipping. An empty result means the polygon lies entirely outside
/// or is degenerate. Non-finite vertices are dropped.
pub fn polygon_clip(polygon: &[(f64, f64)], clip: (f64, f64, f64, f64)) -> Vec<(f64, f64)> {
    if clip.2 < 0.0 || clip.3 < 0.0 {
        return Vec::new();
    }
    let mut current: Vec<(f64, f64)> =
        polygon.iter().copied().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
    if current.len() < 3 {
        return Vec::new();
    }
    let x_min = clip.0;
    let y_min = clip.1;
    let x_max = clip.0 + clip.2;
    let y_max = clip.1 + clip.3;

    for edge in 0..4 {
        if current.is_empty() {
            break;
        }
        let input = std::mem::take(&mut current);
        let inside = |p: &(f64, f64)| match edge {
            0 => p.0 >= x_min,
            1 => p.0 <= x_max,
            2 => p.1 >= y_min,
            _ => p.1 <= y_max,
        };
        let intersect = |a: &(f64, f64), b: &(f64, f64)| -> (f64, f64) {
            match edge {
                0 => {
                    let t = (x_min - a.0) / (b.0 - a.0);
                    (x_min, a.1 + t * (b.1 - a.1))
                }
                1 => {
                    let t = (x_max - a.0) / (b.0 - a.0);
                    (x_max, a.1 + t * (b.1 - a.1))
                }
                2 => {
                    let t = (y_min - a.1) / (b.1 - a.1);
                    (a.0 + t * (b.0 - a.0), y_min)
                }
                _ => {
                    let t = (y_max - a.1) / (b.1 - a.1);
                    (a.0 + t * (b.0 - a.0), y_max)
                }
            }
        };
        let last = input[input.len() - 1];
        let mut previous = last;
        let mut previous_inside = inside(&previous);
        for point in input {
            let point_inside = inside(&point);
            if point_inside {
                if !previous_inside {
                    current.push(intersect(&previous, &point));
                }
                current.push(point);
            } else if previous_inside {
                current.push(intersect(&previous, &point));
            }
            previous = point;
            previous_inside = point_inside;
        }
    }
    if current.len() < 3 {
        Vec::new()
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIP: (f64, f64, f64, f64) = (0.0, 0.0, 10.0, 10.0);

    #[test]
    fn segment_fully_inside_and_outside() {
        let inside = segment_clip((1.0, 1.0), (9.0, 9.0), CLIP).unwrap();
        assert_eq!(inside, ((1.0, 1.0), (9.0, 9.0)));
        assert!(segment_clip((-5.0, -5.0), (-1.0, -1.0), CLIP).is_none());
    }

    #[test]
    fn segment_crossing_is_clipped_to_boundary() {
        let clipped = segment_clip((-5.0, 5.0), (15.0, 5.0), CLIP).unwrap();
        assert!((clipped.0 .0 - 0.0).abs() < 1e-12);
        assert!((clipped.1 .0 - 10.0).abs() < 1e-12);
        assert_eq!(clipped.0 .1, 5.0);
    }

    #[test]
    fn degenerate_segment_preserved_when_inside() {
        let point = segment_clip((5.0, 5.0), (5.0, 5.0), CLIP).unwrap();
        assert_eq!(point.0, (5.0, 5.0));
        assert!(segment_clip((20.0, 20.0), (20.0, 20.0), CLIP).is_none());
    }

    #[test]
    fn polygon_inside_outside_and_crossing() {
        let inside = polygon_clip(&[(1.0, 1.0), (5.0, 1.0), (5.0, 5.0)], CLIP);
        assert_eq!(inside.len(), 3);
        let outside = polygon_clip(&[(-5.0, -5.0), (-1.0, -5.0), (-1.0, -1.0)], CLIP);
        assert!(outside.is_empty());
        let crossing = polygon_clip(&[(-5.0, 5.0), (5.0, -5.0), (15.0, 5.0), (5.0, 15.0)], CLIP);
        assert!(crossing.len() >= 3);
        for (x, y) in crossing {
            assert!((0.0..=10.0).contains(&x) && (0.0..=10.0).contains(&y));
        }
        assert!(polygon_clip(&[(1.0, 1.0), (2.0, 2.0)], CLIP).is_empty());
    }
}
