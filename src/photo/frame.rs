//! Export-only fit, padding and file-size limits. The saved edit never changes.
use super::{Graded as Frame, dims, jpg, write_jpg};
use anyhow::{Context, Result, ensure};
use fast_image_resize::{Resizer, images::CroppedImageMut};
use image::{Rgb, RgbImage};
use serde_json::Value;

const MAX_EDGE: u32 = 32_000;
const MAX_PIXELS: u64 = 100_000_000;
const TOO_LARGE: &str =
    "余白を含めると画像が大きすぎます。長辺を短くするか、余白を減らしてください。";

pub(super) struct Options {
    edge: u32,
    border: Option<Border>,
    max_bytes: usize,
}

struct Border {
    ratio: Option<(u32, u32)>,
    padding: f64,
    color: Rgb<f32>,
}

impl Border {
    fn parse(v: &Value) -> Result<Self> {
        ensure!(v.is_object(), "余白の設定が無効です。");
        let ratio = match v.get("ratio").and_then(Value::as_str) {
            Some("original") => None,
            Some("1:1") => Some((1, 1)),
            Some("4:5") => Some((4, 5)),
            Some("5:4") => Some((5, 4)),
            Some("3:2") => Some((3, 2)),
            Some("2:3") => Some((2, 3)),
            Some("16:9") => Some((16, 9)),
            Some("9:16") => Some((9, 16)),
            _ => anyhow::bail!("余白を含めた縦横比を選んでください。"),
        };
        let padding = v["padding"]
            .as_f64()
            .filter(|p| (0.0..=25.0).contains(p))
            .context("余白を 0 〜 25% で指定してください。")?
            / 100.;
        let color = v["color"]
            .as_str()
            .and_then(|s| s.strip_prefix('#'))
            .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .context("余白の色を #RRGGBB で指定してください。")?;
        let [_, r, g, b] = color.to_be_bytes();
        Ok(Self {
            ratio,
            padding,
            color: Rgb([r, g, b].map(|v| f32::from(v) / 255.)),
        })
    }

    fn compose(&self, image: Frame, edge: u32) -> Result<Frame> {
        let (w, h) = image.dimensions();
        ensure!(w != 0 && h != 0, "画像の大きさが無効です。");
        let (rw, rh) = self.ratio.unwrap_or((w, h));
        let (rw, rh) = (f64::from(rw), f64::from(rh));
        let scale = if edge == 0 {
            // Keep every source pixel. Solve both fit constraints with the
            // padding measured as a fraction of the shorter canvas dimension.
            let margin = 2. * self.padding * rw.min(rh);
            (f64::from(w) / (rw - margin)).max(f64::from(h) / (rh - margin))
        } else {
            f64::from(edge) / rw.max(rh)
        };
        let pixels = |n: f64| (n.round() as u32).max(1);
        let (width, height) = (pixels(rw * scale), pixels(rh * scale));
        ensure!(
            width.max(height) <= MAX_EDGE && u64::from(width) * u64::from(height) <= MAX_PIXELS,
            TOO_LARGE
        );
        let (pw, ph) = if edge == 0 {
            (w, h)
        } else {
            let short = width.min(height);
            let pad = ((f64::from(short) * self.padding).round() as u32).min((short - 1) / 2);
            let fit = (f64::from(width - pad * 2) / f64::from(w))
                .min(f64::from(height - pad * 2) / f64::from(h));
            (pixels(f64::from(w) * fit), pixels(f64::from(h) * fit))
        };
        if (width, height) == (w, h) && (pw, ph) == (w, h) {
            return Ok(image);
        }
        let mut canvas = Frame::from_pixel(width, height, self.color);
        // Write into the final canvas directly, including for 16-bit output.
        let mut window =
            CroppedImageMut::new(&mut canvas, (width - pw) / 2, (height - ph) / 2, pw, ph)?;
        Resizer::new().resize(&image, &mut window, None)?;
        clip(&mut canvas);
        Ok(canvas)
    }
}

/// Lanczos resampling can ring slightly outside 0 to 1 at hard edges. Clip so
/// a float TIFF holds the same values the 8- and 16-bit files are made from.
// max/min map NaN to 0, where clamp would keep it.
#[allow(clippy::manual_clamp)]
fn clip(img: &mut Frame) {
    use rayon::prelude::*;
    img.par_iter_mut().for_each(|v| *v = v.max(0.).min(1.));
}

fn resized(img: &Frame, edge: u32) -> Result<Frame> {
    let (w, h) = dims(img.width(), img.height(), edge);
    if (w, h) == img.dimensions() {
        return Ok(img.clone());
    }
    let mut dest = Frame::new(w, h);
    Resizer::new().resize(img, &mut dest, None)?;
    clip(&mut dest);
    Ok(dest)
}

impl Options {
    pub(super) fn parse(data: &Value, fmt: &str) -> Result<Self> {
        let border = data
            .get("frame")
            .filter(|v| !v.is_null())
            .map(Border::parse)
            .transpose()?;
        let edge = if data["edge"].is_null() || border.is_none() {
            data["edge"].as_u64().unwrap_or(0)
        } else {
            data["edge"]
                .as_u64()
                .context("長辺をピクセル単位の整数で指定してください。")?
        };
        ensure!(border.is_none() || edge <= u64::from(MAX_EDGE), TOO_LARGE);
        let max_bytes = if fmt == "jpg" && !data["maxKB"].is_null() {
            let kb = data["maxKB"]
                .as_u64()
                .filter(|n| *n == 0 || (100..=50_000).contains(n))
                .context("JPEG の上限を 100 〜 50,000 KB の整数で指定してください。")?;
            kb as usize * 1024
        } else {
            0
        };
        Ok(Self {
            edge: edge.min(u64::from(MAX_EDGE)) as u32,
            border,
            max_bytes,
        })
    }

    pub(super) fn compose(&self, image: Frame) -> Result<Frame> {
        if let Some(border) = &self.border {
            border.compose(image, self.edge)
        } else if self.edge > 0 && self.edge < image.width().max(image.height()) {
            resized(&image, self.edge)
        } else {
            Ok(image)
        }
    }

    pub(super) fn jpeg(
        &self,
        img: &RgbImage,
        quality: u8,
        exif: Option<&Value>,
    ) -> Result<Vec<u8>> {
        if self.max_bytes == 0 {
            return jpg(img, quality, exif);
        }
        // A fixed-size writer aborts oversize encodes early. Each trial includes
        // the final metadata, so no post-encode append can take us over budget.
        let mut scratch = vec![0; self.max_bytes];
        let mut best = None;
        let (mut low, mut high, mut q) = (1, quality, quality);
        while low <= high {
            let mut remaining = &mut scratch[..];
            match write_jpg(&mut remaining, img, q, exif) {
                Ok(()) => {
                    let used = self.max_bytes - remaining.len();
                    if q == quality {
                        scratch.truncate(used);
                        return Ok(scratch);
                    }
                    best = Some(scratch[..used].to_vec());
                    low = q + 1;
                }
                Err(e) => match e.downcast_ref::<jpeg_encoder::EncodingError>() {
                    Some(jpeg_encoder::EncodingError::IoError(io))
                        if io.kind() == std::io::ErrorKind::WriteZero =>
                    {
                        high = q - 1
                    }
                    _ => return Err(e),
                },
            }
            q = low.midpoint(high);
        }
        best.with_context(|| {
            format!(
                "JPEG を {} KB 以内にできません。長辺を短くするか、容量上限を増やしてください。",
                self.max_bytes / 1024
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(ratio: &str, padding: f64, edge: u32) -> Value {
        json!({"frame":{"ratio":ratio,"padding":padding,"color":"#AB45ef"},"edge":edge})
    }

    #[test]
    fn original_size_keeps_every_sixteen_bit_pixel() -> Result<()> {
        let image = Frame::from_fn(400, 200, |x, y| {
            Rgb([x as f32 / 65535., y as f32 / 65535., 12345. / 65535.])
        });
        let framed = Options::parse(&settings("4:5", 10., 0), "tif")?.compose(image.clone())?;
        assert_eq!(framed.dimensions(), (500, 625));
        assert_eq!(
            lumen_engine::quantize16(&framed).get_pixel(0, 0).0,
            [0xabab, 0x4545, 0xefef]
        );
        assert_eq!(
            image::imageops::crop_imm(&framed, 50, 212, 400, 200).to_image(),
            image
        );
        let plain = Options::parse(&json!({"edge":1200}), "png")?.compose(image.clone())?;
        assert_eq!(plain, image);
        Ok(())
    }

    #[test]
    fn requested_edge_includes_padding_and_upscales() -> Result<()> {
        let image = Frame::from_pixel(360, 180, Rgb([8. / 65535., 64. / 65535., 8192. / 65535.]));
        let out = Options::parse(&settings("4:5", 5., 1350), "png")?.compose(image.clone())?;
        assert_eq!(out.dimensions(), (1080, 1350));
        let border = Rgb([0xab, 0x45, 0xef].map(|v: u8| f32::from(v) / 255.));
        // 54 px left and right. The 2:1 source fits centrally in 972 x 486.
        for (x, y) in [(53, 675), (1026, 675), (540, 431), (540, 918)] {
            assert_eq!(*out.get_pixel(x, y), border);
        }
        for (x, y) in [(54, 432), (1025, 917)] {
            assert_ne!(*out.get_pixel(x, y), border);
        }
        let out = Options::parse(&settings("original", 25., 180), "png")?.compose(image)?;
        assert_eq!(out.dimensions(), (180, 90));
        Ok(())
    }

    #[test]
    fn validation_precedes_canvas_allocation() -> Result<()> {
        for bad in [
            settings("bad", 0., 0),
            settings("4:5", 26., 0),
            settings("4:5", -1., 0),
            settings("4:5", 1., 32001),
            json!({"frame":{"ratio":"3:2","padding":2,"color":"#ZZZZZZ"}}),
            json!({"maxKB":99}),
            json!({"maxKB":50001}),
            json!({"maxKB":105.5}),
        ] {
            assert!(Options::parse(&bad, "jpg").is_err());
        }
        for data in [settings("1:1", 0., 32000), settings("9:16", 25., 0)] {
            let opts = Options::parse(&data, "jpg")?;
            assert!(opts.compose(Frame::new(19000, 2)).is_err());
        }
        Ok(())
    }

    fn noise(w: u32, h: u32) -> RgbImage {
        let mut state = 123u32;
        RgbImage::from_fn(w, h, |_, _| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [r, g, b, _] = state.to_be_bytes();
            Rgb([r, g, b])
        })
    }

    #[test]
    fn dng_exports_share_a_canvas_across_codecs_and_zip() -> Result<()> {
        use crate::{library::Studio, photo::Export};
        use std::{fs::File, io::Read, path::PathBuf};

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        lumen_engine::setup(&root);
        let temp = tempfile::TempDir::new()?;
        let studio = Studio::init(root, temp.path().into())?;
        let mut data = settings("9:16", 7., 640);
        data["ids"] = json!(["s20"]);
        for format in ["png", "tif", "tif32", "webp"] {
            data["format"] = json!(format);
            let Export::Local(result) = studio.export(&data)? else {
                panic!("local export expected")
            };
            let image = image::open(&result.file)?;
            assert_eq!((image.width(), image.height()), (360, 640));
            if format == "tif32" {
                assert_eq!(image.color(), image::ColorType::Rgb32F);
                let px = image.as_rgb32f().unwrap().get_pixel(0, 0).0;
                assert_eq!(px, [0xab, 0x45, 0xef].map(|v: u8| f32::from(v) / 255.));
            } else if format != "webp" {
                assert_eq!(image.color(), image::ColorType::Rgb16);
                assert_eq!(
                    image.as_rgb16().unwrap().get_pixel(0, 0).0,
                    [0xabab, 0x4545, 0xefef]
                );
            }
        }
        data["format"] = json!("jpg");
        data["ids"] = json!(["s20", "s00"]);
        data["maxKB"] = json!(100);
        let Export::Local(result) = studio.export(&data)? else {
            panic!("ZIP expected")
        };
        let mut zip = zip::ZipArchive::new(File::open(result.file)?)?;
        assert_eq!(zip.len(), 2);
        for i in 0..2 {
            let mut jpeg = Vec::new();
            zip.by_index(i)?.read_to_end(&mut jpeg)?;
            assert!(jpeg.len() <= 100 * 1024);
            let image = image::load_from_memory(&jpeg)?;
            assert_eq!((image.width(), image.height()), (360, 640));
        }
        assert_eq!(studio.photo("s20")?["edits"], json!({}));
        Ok(())
    }

    #[test]
    fn jpeg_limit_counts_metadata_and_preserves_size() -> Result<()> {
        let rgb = noise(512, 512);
        let meta = json!({"exif":{"caption":"x".repeat(3900)}});
        let budget = Options::parse(&json!({"maxKB":100}), "jpg")?;
        let unbounded = Options::parse(&json!({"maxKB":0}), "jpg")?;
        let high = unbounded.jpeg(&rgb, 95, Some(&meta))?;
        assert!(high.len() > 100 * 1024);
        let limited = budget.jpeg(&rgb, 95, Some(&meta))?;
        assert!(limited.len() <= 100 * 1024);
        assert!(limited.windows(4).any(|v| v == b"Exif"));
        let decoded = image::load_from_memory(&limited)?;
        assert_eq!((decoded.width(), decoded.height()), rgb.dimensions());
        assert_eq!(budget.jpeg(&rgb, 15, None)?, jpg(&rgb, 15, None)?);
        assert!(
            budget
                .jpeg(&noise(2048, 2048), 95, None)
                .unwrap_err()
                .to_string()
                .contains("100 KB")
        );
        Ok(())
    }
}
