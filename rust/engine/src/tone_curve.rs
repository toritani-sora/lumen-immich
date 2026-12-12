//! Shape-preserving piecewise cubic Hermite interpolation (PCHIP). This module
//! is also compiled into the editor's WebAssembly so both use the same slopes.
pub const MAX_KNOTS: usize = 32;
pub type Knot = [f64; 3]; // input, output, derivative in normalized coordinates

fn endpoint(h0: f64, h1: f64, d0: f64, d1: f64) -> f64 {
    let slope = ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1);
    if d0 == 0.0 || slope.signum() != d0.signum() {
        0.0
    } else if d0.signum() != d1.signum() && slope.abs() > 3.0 * d0.abs() {
        3.0 * d0
    } else {
        slope
    }
}

/// Sort and fit in place. Repeated input levels use the last supplied value.
/// The returned prefix is strictly increasing in x, even for imported recipes.
pub fn fit(points: &mut [Knot]) -> &mut [Knot] {
    let n = points.len().min(MAX_KNOTS);
    let points = &mut points[..n];
    for p in points.iter_mut() {
        p[0] = p[0].clamp(0.0, 1.0);
        p[1] = p[1].clamp(0.0, 1.0);
        p[2] = 0.0;
    }
    points.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut count = 0;
    for i in 0..n {
        if !points[i][0].is_finite() || !points[i][1].is_finite() {
            continue;
        }
        if count > 0 && points[i][0] - points[count - 1][0] <= f64::EPSILON {
            count -= 1;
        }
        points[count] = points[i];
        count += 1;
    }
    let points = &mut points[..count];
    if count < 2 {
        return points;
    }
    let mut h = [0.0; MAX_KNOTS - 1];
    let mut d = [0.0; MAX_KNOTS - 1];
    for (i, pair) in points.windows(2).enumerate() {
        h[i] = pair[1][0] - pair[0][0];
        d[i] = (pair[1][1] - pair[0][1]) / h[i];
    }
    if count == 2 {
        points[0][2] = d[0];
        points[1][2] = d[0];
        return points;
    }
    let last = count - 1;
    points[0][2] = endpoint(h[0], h[1], d[0], d[1]);
    points[last][2] = endpoint(h[last - 1], h[last - 2], d[last - 1], d[last - 2]);
    for i in 1..last {
        // A shared tangent at each knot avoids corners. Flat spans and local
        // extrema need zero slope so the curve cannot overshoot either end.
        let (left, right) = (d[i - 1], d[i]);
        if (left > 0.0 && right > 0.0) || (left < 0.0 && right < 0.0) {
            let w1 = 2.0 * h[i] + h[i - 1];
            let w2 = h[i] + 2.0 * h[i - 1];
            points[i][2] = (w1 + w2) / (w1 / left + w2 / right);
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_clips_and_coalesces_before_fitting() {
        let mut p = [
            [1.1, 2., 0.],
            [0.4, 0.9, 0.],
            [-0.1, -0.1, 0.],
            [0.4, 0.4, 0.],
        ];
        let q = fit(&mut p);
        assert_eq!(q.len(), 3);
        assert_eq!([q[0][0], q[1][0], q[2][0]], [0., 0.4, 1.]);
        assert!(q.iter().all(|p| p[0] == p[1] && (p[2] - 1.).abs() < 1e-12));
        assert_eq!(
            fit(&mut [[0.2, 0.3, 0.], [0.2, 0.5, 1.]]),
            &[[0.2, 0.5, 0.]]
        );
    }
    #[test]
    fn smooth_arcs_and_flat_turning_points() {
        let mut p = [[0., 0., 0.], [0.5, 1., 0.], [1., 0., 0.]];
        assert_eq!(fit(&mut p), &[[0., 0., 4.], [0.5, 1., 0.], [1., 0., -4.]]);
        let mut p = [[0., 0., 0.], [0.25, 0.5, 0.], [1., 1., 0.]];
        let q = fit(&mut p);
        assert!((q[1][2] - 1.090909090909091).abs() < 1e-12);
        assert_eq!(q[2][2], 0.);
    }
}
