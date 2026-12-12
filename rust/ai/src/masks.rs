use crate::{
    pixels::{mean, planar, resize_plane, sample, Axis},
    Rgb16Image, DEPTH, SEMANTIC, SUBJECT,
};
use anyhow::{ensure, Result};
use rayon::prelude::*;
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
};

// Zero-based ADE20K IDs in the OpenMMLab UPerNet label space.
const CLASSES: [(&str, &[usize]); 10] = [
    ("sky", &[2]),
    ("vegetation", &[4, 9, 17, 29, 66, 72]),
    ("water", &[21, 26, 60, 109, 113, 128]),
    ("mountains", &[16, 68]),
    ("buildings", &[0, 1, 8, 14, 25, 42, 48, 79, 84, 86, 88]),
    ("people", &[12]),
    ("ground", &[13, 34, 46, 94]),
    ("roads", &[6, 11, 52, 54, 91]),
    ("animals", &[126]),
    ("vehicles", &[20, 76, 80, 83, 90, 102, 103, 116, 127]),
];
const GUIDE: usize = 512;
const N: usize = GUIDE * GUIDE;
const COARSE: usize = 128 * 128;

fn normalize(input: &mut [f32]) {
    let n = input.len() / 3;
    for (c, plane) in input.chunks_exact_mut(n).enumerate() {
        let mu = [0.485, 0.456, 0.406][c];
        let sd = [0.229, 0.224, 0.225][c];
        for x in plane {
            *x = (*x - mu) / sd;
        }
    }
}

struct Scores {
    guide: Vec<f32>,
    probabilities: Vec<Vec<f32>>,
}
static SCENES: OnceLock<Mutex<VecDeque<Scores>>> = OnceLock::new();
fn classify(guide: &[f32], index: usize) -> Result<Vec<f32>> {
    let mut cache = SCENES
        .get_or_init(|| Mutex::new(VecDeque::new()))
        .lock()
        .map_err(|_| anyhow::anyhow!("マスク用キャッシュを開けません。"))?;
    if let Some(saved) = cache.iter().find(|item| item.guide == guide) {
        return Ok(saved.probabilities[index].clone());
    }
    let mut input = guide.to_vec();
    normalize(&mut input);
    let mut logits = SEMANTIC.predict(&input, GUIDE, GUIDE, None)?;
    ensure!(
        logits.len() == 150 * COARSE,
        "風景マスクの推論結果が無効です。"
    );
    // Temperature-scaled softmax followed by summation over synonymous classes.
    let mut maxima = vec![f32::NEG_INFINITY; COARSE];
    for plane in logits.as_chunks::<COARSE>().0 {
        for (m, &x) in maxima.iter_mut().zip(plane) {
            *m = m.max(x);
        }
    }
    let mut total = vec![0.; COARSE];
    for plane in logits.as_chunks_mut::<COARSE>().0 {
        for ((v, m), sum) in plane.iter_mut().zip(&maxima).zip(&mut total) {
            *v = ((*v - m) / 0.72).exp();
            *sum += *v;
        }
    }
    let mut probabilities = vec![vec![0.; COARSE]; CLASSES.len()];
    for ((_, classes), group) in CLASSES.iter().zip(&mut probabilities) {
        for &id in *classes {
            for (val, &p) in group.iter_mut().zip(&logits[id * COARSE..]) {
                *val += p;
            }
        }
        for (val, &sum) in group.iter_mut().zip(&total) {
            *val /= sum;
        }
    }
    let selected = probabilities[index].clone();
    if cache.len() >= 4 {
        cache.pop_front();
    }
    cache.push_back(Scores {
        guide: guide.to_vec(),
        probabilities,
    });
    Ok(selected)
}

/// RGB-guided upsampling. Only the local linear coefficients are interpolated
/// back to full resolution, preserving colour boundaries in the source.
fn refine(img: &Rgb16Image, guide: &[f32], coarse: &[f32]) -> Vec<f32> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if coarse.iter().all(|&v| v < 0.15) {
        return vec![0.; w * h];
    }
    let avg = |p: &[f32]| mean(p, GUIDE, GUIDE, 7);
    let alpha = resize_plane(coarse, 128, 128, GUIDE, GUIDE);
    let mut offset = avg(&alpha);
    let mut variance = vec![0.0015; N];
    let mut means = Vec::new();
    for channel in guide.as_chunks::<N>().0 {
        let mu = avg(channel);
        let squares = avg(&channel.iter().map(|&x| x * x).collect::<Vec<_>>());
        for i in 0..N {
            variance[i] += squares[i] - mu[i] * mu[i];
        }
        means.push(mu);
    }
    let mut slopes = Vec::new();
    let base = offset.clone();
    for (channel, mu) in guide.as_chunks::<N>().0.iter().zip(&means) {
        let mut s = avg(&channel
            .iter()
            .zip(&alpha)
            .map(|(x, a)| x * a)
            .collect::<Vec<_>>());
        for i in 0..N {
            s[i] = (s[i] - mu[i] * base[i]) / variance[i];
            offset[i] -= mu[i] * s[i];
        }
        slopes.push(avg(&s));
    }
    let intercept = avg(&offset);
    let xs: Vec<_> = (0..w).map(|x| Axis::scaled(x, GUIDE, w)).collect();
    let mut output = vec![0.; w * h];
    output.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let iy = Axis::scaled(y, GUIDE, h);
        for (x, (&ix, matte)) in xs.iter().zip(row).enumerate() {
            let mut value = sample(&intercept, GUIDE, ix, iy);
            let index = (y * w + x) * 3;
            for (c, s) in slopes.iter().enumerate() {
                value += sample(s, GUIDE, ix, iy) * img.as_raw()[index + c] as f32 / 65535.;
            }
            *matte = ((value - 0.15) / 0.7).clamp(0., 1.);
        }
    });
    output
}

/// Return a row-major full-resolution mask, from transparent to selected.
pub fn mask(rgb: &Rgb16Image, kind: &str) -> Result<Vec<f32>> {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    ensure!(w > 0 && h > 0, "画像が空です。");
    if let Some(index) = CLASSES.iter().position(|&(key, _)| key == kind) {
        let guide = planar(rgb, GUIDE, GUIDE);
        let scores = classify(&guide, index)?;
        return Ok(refine(rgb, &guide, &scores));
    }
    let depth = kind == "depth";
    ensure!(
        matches!(kind, "depth" | "subject" | "background"),
        "マスクの種類が無効です。"
    );
    let side = |size: usize| {
        if depth {
            14 * (((37. * size as f64 / w.max(h) as f64).round() as usize).max(8))
        } else {
            320
        }
    };
    let (dw, dh) = (side(w), side(h));
    let mut input = planar(rgb, dw, dh);
    if !depth {
        let scale = input.iter().copied().fold(0.001f32, f32::max);
        for v in &mut input {
            *v /= scale;
        }
    }
    normalize(&mut input);
    let model = if depth { &DEPTH } else { &SUBJECT };
    let mut estimate = model.predict(&input, dw, dh, None)?;
    ensure!(estimate.len() == dw * dh, "マスクの寸法が無効です。");
    let min = estimate.iter().copied().fold(f32::INFINITY, f32::min);
    let max = estimate.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    for v in &mut estimate {
        *v = (*v - min) / (max - min).max(1e-8);
        if kind == "background" {
            *v = 1. - *v;
        }
    }
    let mut out = resize_plane(&estimate, dw, dh, w, h);
    for v in &mut out {
        *v = v.clamp(0., 1.);
    }
    Ok(out)
}
