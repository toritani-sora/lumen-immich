//! レイヤーの自動整列: find how another photo has to be placed so that it lies
//! exactly over this one.
use crate::Rgb16Image;
use lightcraft_geom::Point;
use lightcraft_merge::{
    features::{detect, match_features},
    ransac::{Model, ransac},
};
use lightcraft_raster::Plane;
use rayon::prelude::*;

const EDGE: usize = 1200;

/// A small grey picture and its scale.
fn small(img: &Rgb16Image) -> (Plane, f64) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let step = w.max(h).div_ceil(EDGE).max(1);
    let (sw, sh) = (w / step, h / step);
    let raw = img.as_raw();
    let data = (0..sw * sh)
        .into_par_iter()
        .map(|i| {
            let (x0, y0) = (i % sw * step, i / sw * step);
            let mut sum = 0.;
            for y in y0..y0 + step {
                for x in x0..x0 + step {
                    let p = &raw[(y * w + x) * 3..];
                    sum += 0.25 * f32::from(p[0]) + 0.6 * f32::from(p[1]) + 0.15 * f32::from(p[2]);
                }
            }
            sum / (step * step) as f32 / 65535.
        })
        .collect();
    (
        Plane {
            width: sw,
            height: sh,
            data,
        },
        step as f64,
    )
}

/// The corners for the `warp` of an image layer (offsets of its box, which at
/// scale 1 covers the canvas) that lay `other` over `base`. None when the two
/// photos have too little in common.
pub fn align(base: &Rgb16Image, other: &Rgb16Image) -> Option<[[f64; 2]; 4]> {
    let ((a, ka), (b, kb)) = (small(base), small(other));
    let (fa, fb) = (detect(&a, 2500), detect(&b, 2500));
    let pairs = match_features(&fb, &fa, 0.8);
    let point = |f: &lightcraft_merge::features::Features, i: usize, k: f64| {
        Point::new(f64::from(f.points[i].x) * k, f64::from(f.points[i].y) * k)
    };
    let from: Vec<Point> = pairs.iter().map(|p| point(&fb, p.0, kb)).collect();
    let to: Vec<Point> = pairs.iter().map(|p| point(&fa, p.1, ka)).collect();
    // The simplest motion that explains nearly as much as the freest.
    let fits: Vec<_> = [
        (Model::Translation, 8),
        (Model::Similarity, 12),
        (Model::Homography, 20),
    ]
    .into_iter()
    .filter_map(|(m, n)| ransac(m, &from, &to, 1.5 * ka, n, 7))
    .collect();
    let most = fits.iter().map(|f| f.inliers.len()).max()?;
    let fit = fits
        .into_iter()
        .find(|f| f.inliers.len() as f64 >= most as f64 * 0.97)?;
    let (w, h) = (f64::from(base.width()), f64::from(base.height()));
    let (ow, oh) = (f64::from(other.width()), f64::from(other.height()));
    let cover = (w / ow).max(h / oh);
    let (bw, bh) = (ow * cover, oh * cover);
    let mut out = [[0.; 2]; 4];
    for (o, (u, v)) in out.iter_mut().zip([(0., 0.), (1., 0.), (1., 1.), (0., 1.)]) {
        let p = fit.h.apply(Point::new(u * ow, v * oh));
        *o = [(p.x - w / 2.) / bw + 0.5 - u, (p.y - h / 2.) / bh + 0.5 - v];
        if o.iter().any(|n| !n.is_finite() || n.abs() > 2.) {
            return None;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_photo_is_found_again() {
        let scene = |x: f32, y: f32| {
            let mut v = 0.4 + 0.2 * crate::fx::tools::clouds(x / 40., y / 40., 3, 4);
            for i in 0..60 {
                let h = |k| crate::fx::tools::hash(i, k, 9);
                let (cx, cy, r) = (h(1) * 640., h(2) * 440., 4. + h(3) * 14.);
                if (x - cx).abs().max((y - cy).abs()) < r {
                    v = h(4);
                }
            }
            v
        };
        let shot = |dx: f32, dy: f32| {
            Rgb16Image::from_fn(600, 400, |x, y| {
                let v = scene(x as f32 + 20. + dx, y as f32 + 20. + dy) * 65535.;
                image::Rgb([v as u16; 3])
            })
        };
        let c = align(&shot(0., 0.), &shot(12., -8.)).unwrap();
        for p in c {
            assert!(
                (p[0] - 0.02).abs() < 0.002 && (p[1] + 0.02).abs() < 0.003,
                "{p:?}"
            );
        }
    }
}
