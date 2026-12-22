//! Quality check: `compare NOISY CLEAN [raw|finished|SIGMA] [OUT [GUIDE]]`.
//! Files are planar floats from 0 to 255 after three 32-bit integers
//! (channels, height, width). SIGMA is the level of white noise, 0 to 255.
use lumen_denoise::{Planes, Source, denoise};
use std::{env, error::Error, fs, time::Instant};

fn load(path: &str) -> Result<Planes, Box<dyn Error>> {
    let b = fs::read(path)?;
    let word = |i: usize| -> Result<[u8; 4], Box<dyn Error>> { Ok(b.get(i * 4..i * 4 + 4).ok_or("short file")?.try_into()?) };
    let size = |i| -> Result<usize, Box<dyn Error>> { Ok(i32::from_le_bytes(word(i)?).try_into()?) };
    let (c, h, w) = (size(0)?, size(1)?, size(2)?);
    let d = (3..3 + c * h * w).map(|i| Ok(f32::from_le_bytes(word(i)?) / 255.)).collect::<Result<_, Box<dyn Error>>>()?;
    Ok(Planes { w, h, c, d })
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [noisy, clean, rest @ ..] = &args[..] else {
        return Err("usage: compare NOISY CLEAN [raw|finished|SIGMA] [OUT]".into());
    };
    let source = match rest.first().map(String::as_str) {
        Some("raw") => Source::Raw,
        None | Some("finished") => Source::Finished,
        Some(s) => Source::White(s.parse::<f32>()? / 255.),
    };
    let (noisy, clean) = (load(noisy)?, load(clean)?);
    let started = Instant::now();
    let guide = rest.get(2).map(|p| load(p)).transpose()?;
    let out = denoise(noisy, guide, source, &|_| true).ok_or("stopped")?;
    let time = started.elapsed().as_secs_f32();
    let e = out.d.iter().zip(&clean.d).map(|(a, b)| f64::from(a - b).powi(2)).sum::<f64>() / out.d.len() as f64;
    println!("{:.3} dB {time:.2} s", -10. * e.log10());
    if let Some(path) = rest.get(1) {
        fs::write(path, out.d.iter().flat_map(|v| (v * 255.).to_le_bytes()).collect::<Vec<_>>())?;
    }
    Ok(())
}
