//! Offline neural image processing with ONNX Runtime and per-model CPU fallback.
use anyhow::{bail, ensure, Context, Result};
use ort::{
    ep::{self, ExecutionProvider},
    session::Session,
    value::TensorRef,
};
use sha2::{Digest, Sha256};
use std::{
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fs::File,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

pub type Rgb16Image = image::ImageBuffer<image::Rgb<u16>, Vec<u16>>;
// ort's load-dynamic feature compiles both provider adapters. Keep this
// selection in one place so the status label matches the actual provider.
const PROVIDER: &str = if cfg!(target_os = "macos") {
    "CoreML"
} else {
    "DirectML"
};

fn accelerator() -> Option<ep::ExecutionProviderDispatch> {
    if cfg!(target_os = "macos") {
        let provider = ep::CoreML::default()
            .with_model_format(ep::coreml::ModelFormat::MLProgram)
            .with_compute_units(ep::coreml::ComputeUnits::All);
        provider
            .is_available()
            .unwrap_or(false)
            .then(|| provider.build())
    } else if cfg!(windows) {
        let provider = ep::DirectML::default().with_device_id(0);
        provider
            .is_available()
            .unwrap_or(false)
            .then(|| provider.build())
    } else {
        None
    }
}

struct Runtime {
    directory: PathBuf,
    accelerator: Option<ep::ExecutionProviderDispatch>,
}
static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

pub fn setup(root: &Path) {
    RUNTIME.get_or_init(|| {
        let library = root
            .join("native")
            .join(format!("{DLL_PREFIX}onnxruntime{DLL_SUFFIX}"));
        // Android builds ship without ONNX Runtime and leave AI to a paired PC.
        // Loading a missing library would block, so report it as unavailable.
        if !library.is_file() {
            return Err(if cfg!(target_os = "android") {
                "この端末には AI の実行環境がありません。PC と接続すると使えます。"
            } else {
                "AI の実行環境（ONNX Runtime）が見つかりません。Lumen を再インストールしてください。"
            }
            .into());
        }
        let options = ort::init_from(&library).map_err(|e| e.to_string())?;
        options.with_name("Lumen").with_telemetry(false).commit();
        Ok(Runtime {
            directory: root.join("models"),
            accelerator: accelerator(),
        })
    });
}
fn runtime() -> Result<&'static Runtime> {
    match RUNTIME.get() {
        Some(Ok(config)) => Ok(config),
        Some(Err(e)) => bail!("ONNX Runtime を読み込めません。{e}"),
        None => bail!("AI エンジンが初期化されていません。"),
    }
}

struct Model {
    file: &'static str,
    digest: &'static str,
    env: &'static str,
    runner: Mutex<Option<(Session, bool)>>,
}
static DENOISE: Model = Model::new(
    "NAFNet-SIDD-64.onnx",
    "52c7176f9df5a1f5843a8b8ed8701a19ac81ca03aa74a26c748a2b8a56c4cd80",
    "LUMEN_DENOISE_CPU",
);
static REMOVAL: Model = Model::new(
    "lama-512.onnx",
    "ae936e9860112cfee23c4a81b4326b31283550037e588e9dcee52244f1acc762",
    "LUMEN_REMOVAL_CPU",
);
static DEPTH: Model = Model::new(
    "depth-small.onnx",
    "345f249eda90f33e0548890f2fe1e89662c1dbb5a8b7c10a50492558f65e85a3",
    "LUMEN_MASK_CPU",
);
static SUBJECT: Model = Model::new(
    "u2netp.onnx",
    "309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8",
    "LUMEN_MASK_CPU",
);
static SEMANTIC: Model = Model::new(
    "upernet-tiny.onnx",
    "ef2ae3ae946fc1ae294dd2884a1d62f66d9729c27c6097359b725836b9fdb873",
    "LUMEN_MASK_CPU",
);

fn verify(path: &Path, expected: &str) -> Result<()> {
    let mut hasher = Sha256::new();
    std::io::copy(&mut File::open(path)?, &mut hasher)?;
    ensure!(
        format!("{:x}", hasher.finalize()) == expected,
        "AI モデルの検証に失敗しました。"
    );
    Ok(())
}
fn load(path: &Path, provider: Option<&ep::ExecutionProviderDispatch>) -> ort::Result<Session> {
    let mut builder = Session::builder()?
        .with_intra_threads(6)?
        .with_parallel_execution(false)?
        .with_memory_pattern(false)?;
    if let Some(provider) = provider {
        builder = builder.with_execution_providers([provider.clone().error_on_failure()])?;
    }
    builder.commit_from_file(path)
}
impl Model {
    const fn new(file: &'static str, digest: &'static str, env: &'static str) -> Self {
        Self {
            file,
            digest,
            env,
            runner: Mutex::new(None),
        }
    }
    fn provider<'a>(&self, rt: &'a Runtime) -> Option<&'a ep::ExecutionProviderDispatch> {
        rt.accelerator
            .as_ref()
            .filter(|_| std::env::var(self.env).as_deref() != Ok("1"))
    }
    fn predict(&self, chw: &[f32], w: usize, h: usize, mask: Option<&[f32]>) -> Result<Vec<f32>> {
        let rt = runtime()?;
        let path = rt.directory.join(self.file);
        // DirectML permits only one Run per session at once.
        let mut runner = self
            .runner
            .lock()
            .map_err(|_| anyhow::anyhow!("AI セッションエラー"))?;
        if runner.is_none() {
            verify(&path, self.digest)
                .with_context(|| format!("{} を確認できません。", self.file))?;
            if self.file == DEPTH.file {
                verify(
                    &rt.directory.join("model.onnx_data"),
                    "c4fba31e921953367d8c5348b92296b2bf41f9cef9745ffaca01e2b1653e6d08",
                )?;
            }
            let provider = self.provider(rt);
            *runner = Some(match load(&path, provider) {
                Ok(session) => (session, provider.is_some()),
                Err(_) if provider.is_some() => (load(&path, None)?, false),
                Err(e) => return Err(e.into()),
            });
        }
        let (session, accelerated) = runner.as_mut().context("AI を開始できません。")?;
        let run = |s: &mut Session| -> Result<Vec<f32>> {
            let input = TensorRef::from_array_view(([1, 3, h, w], chw))?;
            let outputs = if let Some(mask) = mask {
                let selection = TensorRef::from_array_view(([1, 1, h, w], mask))?;
                s.run(ort::inputs![input, selection])?
            } else {
                s.run(ort::inputs![input])?
            };
            let (_, pixels) = outputs[0].try_extract_tensor::<f32>()?;
            ensure!(
                pixels.iter().all(|x| x.is_finite()),
                "AI の推論結果が無効です。"
            );
            Ok(pixels.to_vec())
        };
        match run(session) {
            Err(_) if *accelerated => {
                *session = load(&path, None)?;
                *accelerated = false;
                run(session)
            }
            other => other,
        }
    }
}
pub fn status() -> serde_json::Value {
    let model = "NAFNet SIDD 64";
    match runtime() {
        Ok(rt) => {
            let accelerated = DENOISE
                .runner
                .try_lock()
                .ok()
                .and_then(|g| g.as_ref().map(|r| r.1))
                .unwrap_or_else(|| DENOISE.provider(rt).is_some());
            serde_json::json!({"model":model,"device":if accelerated{PROVIDER}else{"CPU"},"available":rt.directory.join(DENOISE.file).is_file()})
        }
        Err(e) => {
            serde_json::json!({"model":model,"device":"","available":false,"error":e.to_string()})
        }
    }
}
mod noise;
mod pixels;
pub use noise::denoise;
mod masks;
pub use masks::mask;
mod removal;
pub use removal::remove;

#[cfg(test)]
mod tests {
    use super::*;
    fn start() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        setup(&root);
        eprintln!("{}", status());
        assert_eq!(status()["available"], true);
    }
    #[test]
    fn runtime_supports_accelerator_or_cpu() -> Result<()> {
        start();
        let out = SUBJECT.predict(&vec![0.1; 320 * 320 * 3], 320, 320, None)?;
        eprintln!(
            "Subject {PROVIDER}: {}",
            SUBJECT.runner.lock().unwrap().as_ref().unwrap().1
        );
        assert_eq!(out.len(), 320 * 320);
        Ok(())
    }
    #[test]
    fn neural_denoise_preserves_edges_and_reduces_variance() -> Result<()> {
        start();
        let mut seed = 556u32;
        let source = Rgb16Image::from_fn(377, 150, |x, _| {
            image::Rgb(std::array::from_fn(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 18) as i32 - 8192;
                ((if x < 115 { 17500 } else { 47000 }) + noise) as u16
            }))
        });
        let progress = std::cell::Cell::new(0.);
        let report = |f| {
            progress.set(f);
            true
        };
        let result = denoise(&source, report)?.context("stopped")?;
        eprintln!("Denoise {}", status());
        assert_eq!(progress.get(), 1.);
        assert_eq!(result.dimensions(), source.dimensions());
        let error = |img: &Rgb16Image| {
            img.enumerate_pixels()
                .map(|(x, _, p)| (p[0] as f64 - if x < 115 { 17500. } else { 47000. }).powi(2))
                .sum::<f64>()
        };
        assert!(error(&result) < error(&source) * 0.25);
        // The bare network softens the edge, which lumen_denoise makes up for.
        let column = |x| (0..150).map(|y| result.get_pixel(x, y)[0] as f64).sum::<f64>() / 150.;
        let (near, wide) = (column(115) - column(114), column(117) - column(112));
        assert!(near > 8000. && wide > 25000., "{near} of {wide}");
        assert!(denoise(&source, |_| false)?.is_none());
        Ok(())
    }
    #[test]
    fn photo_masks_include_sky_mountains_and_depth() -> Result<()> {
        start();
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../samples/00_1506905925346-21bda4d32df4.jpg");
        let photo = image::open(src)?
            .resize(960, 640, image::imageops::FilterType::Triangle)
            .into_rgb16();
        let subject = mask(&photo, "subject")?;
        let background = mask(&photo, "background")?;
        assert!(subject
            .iter()
            .zip(&background)
            .all(|(a, b)| (a + b - 1.).abs() < 1e-5));
        for key in ["depth", "mountains", "sky"] {
            let scores = mask(&photo, key)?;
            assert_eq!(scores.len(), photo.as_raw().len() / 3);
            assert!(scores.iter().all(|v| (0.0..=1.).contains(v)));
            assert!(scores.iter().any(|&v| v > 0.5), "{key}");
            assert!(scores.iter().any(|&v| v < 0.2), "{key}");
        }
        for model in [&SUBJECT, &DEPTH, &SEMANTIC] {
            eprintln!(
                "{} {PROVIDER}: {}",
                model.file,
                model.runner.lock().unwrap().as_ref().unwrap().1
            );
        }
        assert!(mask(&photo, "invalid").is_err());
        Ok(())
    }
    #[test]
    fn removal_restores_distant_marks_and_keeps_unselected_pixels() -> Result<()> {
        start();
        let base = image::Rgb([12000, 25000, 47000]);
        let mut src = Rgb16Image::from_pixel(660, 380, base);
        let mut mask = vec![0; 660 * 380];
        for (x, y, p) in src.enumerate_pixels_mut() {
            let d = [(0, 0), (330, 190), (659, 379)]
                .into_iter()
                .map(|(u, v)| x.abs_diff(u).pow(2) + y.abs_diff(v).pow(2))
                .min()
                .unwrap();
            if d <= 144 {
                mask[(y * 660 + x) as usize] = 255;
            }
            if d <= 100 {
                *p = image::Rgb([65535, 0, 0]);
            }
        }
        let output = remove(&src, &mask)?;
        eprintln!(
            "Removal {PROVIDER}: {}",
            REMOVAL.runner.lock().unwrap().as_ref().unwrap().1
        );
        for ((p, q), m) in src.pixels().zip(output.pixels()).zip(&mask) {
            if *m == 0 {
                assert_eq!(p, q)
            } else {
                for c in 0..3 {
                    assert!(q[c].abs_diff(base[c]) < 5000);
                }
            }
        }
        mask.fill(255);
        assert!(remove(&src, &mask).is_err());
        mask.fill(0);
        assert_eq!(remove(&src, &mask)?, src);
        Ok(())
    }
}
