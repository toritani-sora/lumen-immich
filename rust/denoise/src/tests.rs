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
            let gain = psnr(&denoise(z.clone(), source, &|_| true).unwrap(), &clean) - psnr(&z, &clean);
            assert!(gain > 10., "{c} channels, {source:?}: {gain} dB");
        }
    }
}

#[test]
fn follows_noise_that_changes_with_brightness() {
    let clean = scene(256, 256, 3);
    let mut n = noise(3);
    let z = Planes { d: clean.d.iter().map(|v| v + 0.12 * v * n()).collect(), ..clean };
    let gain = psnr(&denoise(z.clone(), Source::Raw, &|_| true).unwrap(), &clean) - psnr(&z, &clean);
    assert!(gain > 8., "{gain} dB");
}

#[test]
fn leaves_a_clean_picture_alone() {
    let clean = scene(200, 130, 3);
    for source in [Source::Raw, Source::Finished] {
        let p = psnr(&denoise(clean.clone(), source, &|_| true).unwrap(), &clean);
        assert!(p > 33., "{source:?}: {p} dB");
    }
}

#[test]
fn tiles_leave_no_seams() {
    let (w, h) = (2 * TILE + 90, 40);
    let flat = Planes { w, h, c: 1, d: vec![0.5; w * h] };
    let x = denoise(noisy(&flat, 0.08), Source::White(0.08), &|_| true).unwrap();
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
            assert_eq!(denoise_rgb16(w, h, &rgb, source, &report).unwrap().len(), rgb.len());
        }
        assert!(w.min(h) < 12 || *last.lock().unwrap() > 0.7);
    }
    // Constant pictures: no noise to measure.
    for v in [0u16, 30000, 65535] {
        let out = denoise_rgb16(64, 64, &vec![v; 64 * 64 * 3], Source::Raw, &|_| true).unwrap();
        assert!(out.iter().all(|o| o.abs_diff(v) < 200), "{v}");
    }
}

#[test]
fn stops_when_told() {
    let z = noisy(&scene(3 * TILE, 40, 1), 0.1);
    let calls = Mutex::new(0);
    let x = denoise(z, Source::White(0.1), &|_| {
        *calls.lock().unwrap() += 1;
        false
    });
    assert!(x.is_none() && *calls.lock().unwrap() <= 3);
}
