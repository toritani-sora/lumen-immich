use super::*;

/// Repeatable, roughly normal noise.
fn noise(seed: u32) -> impl FnMut() -> f32 {
    let mut s = seed;
    let mut uniform = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as f32 / u32::MAX as f32
    };
    move || (0..12).map(|_| uniform()).sum::<f32>() - 6.
}

/// Smooth shading, an edge and fine stripes.
fn scene(w: usize, h: usize, c: usize) -> Planes {
    let mut d = Vec::new();
    for c in 0..c {
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let stripes = if v > 0.6 { 0.1 * (x as f32 * 0.9).sin() } else { 0. };
                let edge = if u + 0.3 * v > 0.6 { 0.25 } else { 0. };
                d.push(0.25 + 0.2 * u * (1. - 0.3 * c as f32) + stripes + edge);
            }
        }
    }
    Planes { w, h, c, d }
}

fn psnr(a: &Planes, b: &Planes) -> f32 {
    let e = a.d.iter().zip(&b.d).map(|(x, y)| f64::from(x - y).powi(2)).sum::<f64>();
    -10. * (e / a.d.len() as f64).log10() as f32
}

fn noisy(g: &Planes, sigma: f32) -> Planes {
    let mut n = noise(7);
    Planes { d: g.d.iter().map(|v| v + sigma * n()).collect(), ..*g }
}

#[test]
fn removes_white_noise_and_keeps_detail() {
    for c in [1, 3] {
        let clean = scene(160, 144, c);
        let z = noisy(&clean, 0.1);
        for source in [Source::White(0.1), Source::Finished] {
            let gain = psnr(&denoise(z.clone(), None, source, &|_| true).unwrap(), &clean) - psnr(&z, &clean);
            assert!(gain > 10., "{c} channels, {source:?}: {gain} dB");
        }
    }
}

#[test]
fn follows_noise_that_changes_with_brightness() {
    let clean = scene(256, 256, 3);
    let mut n = noise(3);
    let z = Planes { d: clean.d.iter().map(|v| v + 0.12 * v * n()).collect(), ..clean };
    let gain = psnr(&denoise(z.clone(), None, Source::Raw, &|_| true).unwrap(), &clean) - psnr(&z, &clean);
    assert!(gain > 8., "{gain} dB");
}

#[test]
fn leaves_a_clean_picture_alone() {
    let clean = scene(200, 130, 3);
    for source in [Source::Raw, Source::Finished] {
        let p = psnr(&denoise(clean.clone(), None, source, &|_| true).unwrap(), &clean);
        assert!(p > 33., "{source:?}: {p} dB");
    }
}

#[test]
fn tiles_leave_no_seams() {
    let (w, h) = (2 * TILE + 90, 40);
    let flat = Planes { w, h, c: 1, d: vec![0.5; w * h] };
    let x = denoise(noisy(&flat, 0.08), None, Source::White(0.08), &|_| true).unwrap();
    let step = |x0: usize| (0..h).map(|y| (x.d[y * w + x0] - x.d[y * w + x0 - 1]).abs()).sum::<f32>() / h as f32;
    let usual = (1..w).map(step).sum::<f32>() / (w - 1) as f32;
    let k = w.div_ceil(TILE);
    for i in 1..k {
        assert!(step(i * w / k) < 3. * usual + 1e-4);
    }
}

#[test]
fn accepts_any_size_and_reports_progress() {
    for (w, h) in [(0, 0), (1, 1), (5, 40), (12, 12), (13, 300), (129, 131)] {
        let rgb: Vec<u16> = (0..w * h * 3).map(|i| (i * 7919 % 65536) as u16).collect();
        let last = Mutex::new(0f32);
        for source in [Source::Raw, Source::Finished] {
            let report = |v: f32| {
                assert!((0. ..=1.001).contains(&v));
                *last.lock().unwrap() = v;
                true
            };
            assert_eq!(denoise_rgb16(w, h, &rgb, None, source, &report).unwrap().len(), rgb.len());
        }
        assert!(w.min(h) < 12 || *last.lock().unwrap() > 0.7);
    }
    // Constant pictures: no noise to measure.
    for v in [0u16, 30000, 65535] {
        let out = denoise_rgb16(64, 64, &vec![v; 64 * 64 * 3], None, Source::Raw, &|_| true).unwrap();
        assert!(out.iter().all(|o| o.abs_diff(v) < 200), "{v}");
    }
}

#[test]
fn stops_when_told() {
    let z = noisy(&scene(3 * TILE, 40, 1), 0.1);
    let calls = Mutex::new(0);
    let x = denoise(z, None, Source::White(0.1), &|_| {
        *calls.lock().unwrap() += 1;
        false
    });
    assert!(x.is_none() && *calls.lock().unwrap() <= 3);
}

/// White noise at the pixels of a Bayer sensor, filled in between them: strong
/// in coarse waves and weak in fine ones, as in a developed RAW.
fn demosaiced(g: &Planes, sigma: f32) -> Planes {
    let (w, h, mut n) = (g.w, g.h, noise(11));
    let raw: Vec<f32> = (0..w * h).map(|_| sigma * n()).collect();
    let mut d = Vec::new();
    for c in 0..3 {
        for y in 0..h {
            for x in 0..w {
                let (mut sum, mut weight) = (0., 0.);
                for v in y.saturating_sub(1)..(y + 2).min(h) {
                    for u in x.saturating_sub(1)..(x + 2).min(w) {
                        if [0, 1, 1, 2][(v & 1) * 2 + (u & 1)] == c {
                            let f = [4., 2., 1.][u.abs_diff(x) + v.abs_diff(y)];
                            sum += f * raw[v * w + u];
                            weight += f;
                        }
                    }
                }
                d.push(g.d[c * w * h + y * w + x] + sum / weight);
            }
        }
    }
    Planes { d, ..*g }
}

/// Energy of the finest waves of the brightness.
fn sharpness(g: &Planes, rows: std::ops::Range<usize>) -> f32 {
    rows.flat_map(|y| (1..g.w - 1).map(move |x| y * g.w + x))
        .map(|i| (g.d[i] - 0.5 * (g.d[i - 1] + g.d[i + 1])).powi(2))
        .sum()
}

#[test]
fn keeps_fine_detail_under_coarse_noise() {
    let clean = scene(256, 256, 3);
    let z = demosaiced(&clean, 0.08);
    let x = denoise(z.clone(), None, Source::Raw, &|_| true).unwrap();
    let gain = psnr(&x, &clean) - psnr(&z, &clean);
    assert!(gain > 9., "{gain} dB");
    let kept = sharpness(&x, 170..250) / sharpness(&clean, 170..250);
    assert!(kept > 0.8, "{kept} of the stripes are left");
}

#[test]
fn a_guide_helps_and_does_no_harm() {
    let clean = scene(256, 256, 3);
    let z = demosaiced(&clean, 0.12);
    let run = |guide| psnr(&denoise(z.clone(), guide, Source::Raw, &|_| true).unwrap(), &clean);
    let alone = run(None);
    // The right answer in another tint: the photo's own brightness stays.
    let tinted = Planes { d: clean.d.iter().map(|v| v + 0.03).collect(), ..clean };
    let helped = run(Some(tinted));
    assert!(helped > alone + 0.1, "{alone} -> {helped}");
    // A network that wiped the stripes out, or whose picture is broken.
    let stripeless = Planes { d: scene_without_stripes(&clean), ..clean };
    let wiped = denoise(z.clone(), Some(stripeless), Source::Raw, &|_| true).unwrap();
    let kept = sharpness(&wiped, 170..250) / sharpness(&clean, 170..250);
    assert!(kept > 0.7, "{kept} of the stripes are left");
    let broken = run(Some(Planes { d: vec![0.; clean.d.len()], ..clean }));
    assert!(broken > alone - 0.3, "{alone} -> {broken}");
}

/// The photo's averages, which a guide is adjusted to, are noisy themselves.
#[test]
fn a_clean_guide_gets_no_blotches() {
    let clean = Planes { w: 256, h: 256, c: 3, d: vec![0.4; 3 * 256 * 256] };
    let z = demosaiced(&clean, 0.12);
    // How much the colour (red against green) of 16x16 areas differs.
    let blotches = |g: &Planes| {
        let (red, green) = g.d.split_at(g.w * g.h);
        let colour = Planes { c: 1, d: red.iter().zip(green).map(|(a, b)| a - b).collect(), ..*g };
        let areas = (0..4).fold(colour, |g, _| half(&g));
        (areas.d.iter().map(|v| v * v).sum::<f32>() / areas.d.len() as f32).sqrt()
    };
    let x = denoise(z.clone(), Some(clean), Source::Raw, &|_| true).unwrap();
    assert!(blotches(&x) < 0.17 * blotches(&z), "{} -> {}", blotches(&z), blotches(&x));
}

/// Networks soften edges under heavy noise. The photo's own edge must win.
#[test]
fn a_soft_guide_does_not_soften_edges() {
    let (w, h) = (200, 150);
    let step = |soft: f32| {
        let at = move |i: usize| 0.27 + 0.45 * (((i % w) as f32 - 114.5) / soft + 0.5).clamp(0., 1.);
        Planes { w, h, c: 3, d: (0..3 * w * h).map(at).collect() }
    };
    let clean = step(1.);
    let x = denoise(noisy(&clean, 0.08), Some(step(5.)), Source::Finished, &|_| true).unwrap();
    let column = |i: usize| (20..h - 20).map(|y| x.d[y * w + i]).sum::<f32>() / (h - 40) as f32;
    let edge = column(115) - column(114);
    assert!(edge > 0.4, "{edge} of 0.45");
}

fn scene_without_stripes(g: &Planes) -> Vec<f32> {
    (0..g.d.len())
        .map(|i| {
            let (x, y) = (i % g.w, i / g.w % g.h);
            let stripes = if y as f32 / g.h as f32 > 0.6 { 0.1 * (x as f32 * 0.9).sin() } else { 0. };
            g.d[i] - stripes
        })
        .collect()
}

/// A bright room: walls that are blown or near white, where the tone curve
/// hides the noise, and below them something darker whose noise is plain to see.
fn room(w: usize, h: usize, wall: f32, share: f32) -> (Planes, Planes) {
    let light = |x: usize, y: usize| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let boxes = if (x / 40 + y / 40) % 3 == 0 { 0.1 } else { 0. };
        if v < share { wall * (0.8 + 0.5 * u) } else { 0.05 + 0.25 * u + boxes }
    };
    let clean = Planes { w, h, c: 3, d: (0..3 * w * h).map(|i| light(i % w, i / w % h)).collect() };
    // The noise of light, the sensor's white, then the tone curve.
    let one = demosaiced(&Planes { d: vec![0.; 3 * w * h], ..clean }, 1.);
    let tone = |v: f32| 1. - (1. - v.clamp(0., 1.).powf(0.45)).powf(1.6);
    let noisy = clean.d.iter().zip(&one.d).map(|(v, n)| tone(v.min(1.) + 0.12 * (v + 0.02).sqrt() * n)).collect();
    (Planes { d: clean.d.iter().map(|v| tone(*v)).collect(), ..clean }, Planes { d: noisy, ..clean })
}

#[test]
fn bright_walls_do_not_hide_the_noise() {
    for (source, wall, share) in [(Source::Raw, 0.9, 0.3), (Source::Raw, 1.2, 0.8), (Source::Finished, 1.2, 0.93)] {
        let (clean, z) = room(300, 300, wall, share);
        let below = |g: &Planes| {
            let there = |i: &usize| (i / g.w % g.h) as f32 > (share + 0.01) * g.h as f32;
            Planes { d: (0..g.d.len()).filter(there).map(|i| g.d[i]).collect(), ..*g }
        };
        let x = denoise(z.clone(), None, source, &|_| true).unwrap();
        let gain = psnr(&below(&x), &below(&clean)) - psnr(&below(&z), &below(&clean));
        assert!(gain > 7., "{source:?}, {wall}, {share}: {gain} dB");
    }
}

/// A dark sky over a few lit windows: the noise to remove is that of the sky.
#[test]
fn a_few_lights_do_not_decide_for_the_night() {
    let (w, h) = (300, 300);
    let light = |x: usize, y: usize| if y > 240 && x < 100 { 0.55 } else { 0.012 };
    let clean = Planes { w, h, c: 3, d: (0..3 * w * h).map(|i| light(i % w, i / w % h)).collect() };
    let one = demosaiced(&Planes { d: vec![0.; 3 * w * h], ..clean }, 1.);
    // The lights are clean and the sky is noisy, as after a tone curve.
    let noisy = clean.d.iter().zip(&one.d).map(|(v, n)| (v + if *v < 0.1 { 0.03 } else { 0.012 } * n).max(0.)).collect();
    let z = Planes { d: noisy, ..clean };
    let x = denoise(z.clone(), None, Source::Raw, &|_| true).unwrap();
    let gain = psnr(&x, &clean) - psnr(&z, &clean);
    assert!(gain > 5.5, "{gain} dB");
}
