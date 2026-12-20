mod frame;

use crate::{fail, library::Studio, text};
use anyhow::{Context, Result, bail, ensure};
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, ImageFormat, ImageReader, RgbImage};
use lumen_engine::{self as engine, Rgb16Image as Frame};
/// Edited pixels as 0.0 to 1.0 floats, rounded only when a file is written.
type Graded = image::Rgb32FImage;
use rayon::prelude::*;
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};

#[derive(Default)]
pub struct RenderCache {
    // Only the current photo stays decoded. All other frames are released when
    // the next original is loaded. Never reuse a preview for full-size output.
    ai: Option<(String, Frame, Frame)>,
    developed: Option<(String, Frame)>,
}
fn dims(w: u32, h: u32, edge: u32) -> (u32, u32) {
    let n = w.max(h);
    if edge == 0 || n <= edge {
        return (w, h);
    }
    let scale = |v: u32| ((v as f64 * edge as f64 / n as f64).round() as u32).max(1);
    (scale(w), scale(h))
}
fn resized(img: &Frame, edge: u32) -> Result<Frame> {
    let (w, h) = dims(img.width(), img.height(), edge);
    if (w, h) == img.dimensions() {
        return Ok(img.clone());
    }
    let mut dest = Frame::new(w, h);
    Resizer::new().resize(img, &mut dest, None)?;
    Ok(dest)
}
fn as_rgb(img: &Frame, edge: u32) -> Result<RgbImage> {
    let (w, h) = dims(img.width(), img.height(), edge);
    let rgb = engine::dither8_from16(img);
    if (w, h) == rgb.dimensions() {
        return Ok(rgb);
    }
    resize8(&rgb, w, h)
}
fn resize8(img: &RgbImage, w: u32, h: u32) -> Result<RgbImage> {
    let mut out = RgbImage::new(w, h);
    Resizer::new().resize(
        img,
        &mut out,
        &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)),
    )?;
    Ok(out)
}
fn jpg(img: &RgbImage, quality: u8, exif: Option<&V>) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    write_jpg(&mut buf, img, quality, exif)?;
    Ok(buf)
}
fn write_jpg(out: impl Write, img: &RgbImage, quality: u8, exif: Option<&V>) -> Result<()> {
    let mut enc = jpeg_encoder::Encoder::new(out, quality);
    if let Some(p) = exif {
        enc.add_app_segment(1, exif_info(p))?;
    }
    enc.encode(
        img.as_raw(),
        img.width().try_into()?,
        img.height().try_into()?,
        jpeg_encoder::ColorType::Rgb,
    )?;
    Ok(())
}
// Construct a new EXIF IFD instead of copying GPS coordinates, device serials,
// embedded camera previews or MakerNotes into a shared JPEG.
fn exif_info(p: &V) -> Vec<u8> {
    let e = &p["exif"];
    let date = text(p, "date")
        .chars()
        .take(19)
        .collect::<String>()
        .replace('-', ":")
        .replace('T', " ");
    let mut fields = vec![
        (0x10eu16, text(e, "caption")),
        (0x10f, text(e, "make")),
        (0x110, e["camera"].as_str().unwrap_or(text(e, "model"))),
        (0x131, "Lumen"),
        (0x132, &date),
        (0x13b, text(e, "creator")),
        (0x8298, text(e, "copyright")),
    ];
    fields.retain(|(_, s)| !s.is_empty() && s.is_ascii() && s.len() < 4096);
    let mut prefix = b"Exif\0\0II*\0\x08\0\0\0".to_vec();
    let mut extra = Vec::new();
    let offset = 14 + fields.len() * 12;
    prefix.extend((fields.len() as u16).to_le_bytes());
    for (id, s) in fields {
        prefix.extend(id.to_le_bytes());
        prefix.extend([2, 0]);
        prefix.extend(((s.len() + 1) as u32).to_le_bytes());
        if s.len() < 4 {
            let mut inline = [0u8; 4];
            inline[..s.len()].copy_from_slice(s.as_bytes());
            prefix.extend(inline)
        } else {
            prefix.extend(((offset + extra.len()) as u32).to_le_bytes());
            extra.extend(s.bytes());
            extra.push(0u8);
            if extra.len() % 2 != 0 {
                extra.push(0)
            }
        }
    }
    prefix.extend([0; 4]);
    prefix.extend(extra);
    prefix
}
fn cached_frame(path: &Path, w: u32, h: u32) -> Option<Frame> {
    let mut file = fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() != w as u64 * h as u64 * 6 {
        return None;
    }
    let mut buf = vec![0u16; w as usize * h as usize * 3];
    file.read_exact(bytemuck::cast_slice_mut(&mut buf)).ok()?;
    Frame::from_raw(w, h, buf)
}
fn originals(
    app: &Studio,
    cache: &mut RenderCache,
    p: &V,
    path: &Path,
    s: &V,
    amount: f32,
    edge: u32,
) -> Result<Frame> {
    let uid = text(p, "id");
    let (lens, ca) = (s["lensProfile"] == true, s["removeCA"] == true);
    let name = format!("{}-{}{}.naf64.u16", text(p, "file"), lens as u8, ca as u8);
    if cache.ai.as_ref().is_none_or(|(k, _, _)| k != &name) {
        cache.ai = None;
        cache.developed = None;
        let raw = engine::render(path, &json!({"lensProfile":lens,"removeCA":ca}), 0)?;
        let file = app.cache.join(&name);
        let clean = if let Some(frame) = cached_frame(&file, raw.width(), raw.height()) {
            frame
        } else {
            app.progress.lock().insert(uid.to_owned(), 0);
            let output = lumen_ai::denoise(&raw, |f| {
                app.progress.lock().insert(uid.to_owned(), (f * 100.) as u8);
            });
            app.progress.lock().remove(uid);
            let frame = output?;
            ensure!(
                frame.dimensions() == raw.dimensions(),
                "AI 処理結果のサイズが不正です。"
            );
            let mut tmp = NamedTempFile::new_in(&app.cache)?;
            tmp.write_all(bytemuck::cast_slice(frame.as_raw()))?;
            tmp.persist(&file)?;
            frame
        };
        cache.ai = Some((name, raw, clean));
    }
    let (_, raw, clean) = cache
        .ai
        .as_ref()
        .context("AI キャッシュを作成できません。")?;
    let (a, b) = rayon::join(|| resized(raw, edge), || resized(clean, edge));
    let mut a = a?;
    let b = b?;
    let t = (amount * 0.01).clamp(0., 1.);
    a.par_iter_mut()
        .zip(b.as_raw().par_iter())
        .for_each(|(x, y)| *x = (*x as f32 + (*y as f32 - *x as f32) * t).round() as u16);
    Ok(a)
}
/// The settings LightCraft develops. Lumen applies geometry, curves, colour
/// grading, masks and effects itself afterwards.
fn lightcraft_settings(s: &V) -> Result<V> {
    let mut lc = s.clone();
    let obj = lc.as_object_mut().context("編集設定の形式が無効です。")?;
    for name in [
        "turn",
        "angle",
        "flipX",
        "flipY",
        "crop",
        "heal",
        "aiHeal",
        "curve",
        "redCurve",
        "greenCurve",
        "blueCurve",
        "gradeGraph",
        "pointColors",
        "masks",
        "layers",
        "glow",
        "glowStyle",
        "radius",
        "focus",
        "blur",
    ] {
        obj.remove(name);
    }
    Ok(lc)
}

/// The other photos that image layers place, each developed with its own
/// saved edits (without its own layers) at the size of this render. A photo
/// that cannot be read is left out, and the engine skips its layer.
fn layer_sources(app: &Studio, p: &V, s: &V, edge: u32) -> engine::Sources {
    let mut out = engine::Sources::new();
    for uid in engine::image_assets(s) {
        if uid == text(p, "id") {
            continue;
        }
        match layer_source(app, &uid, edge) {
            Ok(frame) => {
                out.insert(uid, frame);
            }
            Err(e) => eprintln!("image layer {uid}: {e:#}"),
        }
    }
    out
}
fn layer_source(app: &Studio, uid: &str, edge: u32) -> Result<Frame> {
    let p = app.photo(uid)?;
    let mut s = p["edits"].clone();
    if let Some(obj) = s.as_object_mut() {
        obj.remove("layers");
        if let Some(graph) = obj.get_mut("gradeGraph").and_then(V::as_object_mut) {
            graph.remove("inspect");
        }
    }
    let key = format!("{uid}/{edge}/{s}");
    if let Some((_, f)) = app.layer_sources.lock().iter().find(|(k, _)| *k == key) {
        return Ok(f.clone());
    }
    let path = app.original(&p)?;
    let lc = lightcraft_settings(&s)?;
    let frame = engine::render(&path, &lc, edge)?;
    let frame = engine::quantize16(&engine::apply_precise(frame, &s, -1)?);
    if edge != 0 {
        let mut cache = app.layer_sources.lock();
        cache.retain(|(k, _)| !k.starts_with(&format!("{uid}/{edge}/")));
        cache.push((key, frame.clone()));
        if cache.len() > 6 {
            cache.remove(0);
        }
    }
    Ok(frame)
}

#[allow(clippy::too_many_arguments)]
fn render(
    app: &Studio,
    cache: &mut RenderCache,
    p: &V,
    s: &V,
    edge: u32,
    inspect: i32,
    node_thumbs: bool,
    live: bool,
) -> Result<(Graded, Option<RgbImage>)> {
    let path = app.original(p)?;
    let mut lc = lightcraft_settings(s)?;
    let key = format!("{}/{edge}/{live}/{lc}", text(p, "file"));
    let img = if let Some((_, last)) = cache.developed.as_ref().filter(|(k, _)| *k == key) {
        last.clone()
    } else {
        cache.developed = None;
        let amount = s["ai"].as_f64().unwrap_or_default() as f32;
        let frame = if amount > 0. {
            let base = originals(app, cache, p, &path, &lc, amount, edge)?;
            for k in ["ai", "lensProfile", "removeCA"] {
                lc.as_object_mut().unwrap().remove(k);
            }
            engine::develop(&base, &lc)?
        } else {
            if cache
                .ai
                .as_ref()
                .is_some_and(|(k, _, _)| !k.starts_with(text(p, "file")))
            {
                cache.ai = None;
            }
            let started = std::time::Instant::now();
            let frame = if live {
                engine::render_live(&path, &lc, edge)?
            } else {
                engine::render_edited(&path, &lc, edge)?
            };
            if std::env::var_os("LUMEN_TRACE").is_some() {
                eprintln!("develop edge={edge} live={live} {:?}", started.elapsed());
            }
            frame
        };
        if edge != 0 && frame.as_raw().len() <= 32_000_000 {
            cache.developed = Some((key, frame.clone()));
        }
        frame
    };
    let sources = layer_sources(app, p, s, edge);
    let started = std::time::Instant::now();
    let out = engine::apply_layered(img, s, inspect, node_thumbs, &sources);
    if std::env::var_os("LUMEN_TRACE").is_some() {
        eprintln!(
            "render edge={edge} live={live} effects={:?}",
            started.elapsed()
        );
    }
    out
}
pub struct Download {
    pub file: PathBuf,
    pub name: String,
    pub folder: TempDir,
}
pub enum Export {
    Cloud(V),
    Local(Download),
}
/// Decode a JPEG XL preview (Immich 4 can make them) to 8-bit sRGB. HDR
/// previews are tone mapped by the decoder; transparency is dropped.
pub(crate) fn jxl_rgb(bytes: &[u8]) -> Result<RgbImage> {
    use jxl_oxide::{EnumColourEncoding, JxlImage, RenderingIntent};
    let mut image = JxlImage::builder()
        .read(bytes)
        .map_err(|e| anyhow::anyhow!("JPEG XL のプレビューを読み込めません: {e}"))?;
    image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    let (w, h) = (image.width(), image.height());
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 64 << 20,
        "JPEG XL のプレビューの大きさが不正です。"
    );
    let render = image
        .render_frame(0)
        .map_err(|e| anyhow::anyhow!("JPEG XL のプレビューを展開できません: {e}"))?;
    let mut stream = render.stream_no_alpha();
    let (w, h) = (stream.width(), stream.height());
    let channels = stream.channels() as usize;
    let mut buf = vec![0u8; w as usize * h as usize * channels];
    stream.write_to_buffer(&mut buf);
    let rgb: Vec<u8> = match channels {
        3 => buf,
        1 => buf.iter().flat_map(|&v| [v, v, v]).collect(),
        n => bail!("JPEG XL のプレビューの色数（{n}）に対応していません。"),
    };
    RgbImage::from_raw(w, h, rgb).context("JPEG XL のプレビューを展開できません。")
}

impl Studio {
    pub fn thumbnail(&self, p: &V, preview: bool) -> Result<(Vec<u8>, String)> {
        let mime = "image/jpeg".to_owned();
        if !preview && p["edits"] != json!({}) {
            let id = text(p, "id");
            let stored = self.cache.join(format!("{id}.preview.jpg"));
            if let Ok(bytes) = fs::read(&stored) {
                return Ok((bytes, mime));
            }
            // Edited, but the thumbnail is gone (a batch paste, or the cache was
            // cleared): develop one rather than show the photo unedited. Cloud
            // photos are left out, since that could fetch the original.
            if p["source"] != "cloud"
                && let Ok((rgb, _)) = self.preview_rgb(
                    id,
                    &json!({"edits": p["edits"], "edge": 600, "thumbnail": true}),
                )
            {
                if let Ok(bytes) = fs::read(&stored) {
                    return Ok((bytes, mime));
                }
                let (w, h) = dims(rgb.width(), rgb.height(), 380);
                return Ok((jpg(&resize8(&rgb, w, h)?, 91, None)?, mime));
            }
        }
        let path = if p["source"] == "cloud" {
            let client = self.matching(p)?;
            let recovery = self.recovery_path(p)?;
            if recovery.is_file() {
                recovery
            } else {
                // Never fetch the cloud original for a gallery request. A previously
                // verified local copy can provide a missing thumbnail or preview.
                match client.thumbnail(text(p, "remote"), preview) {
                    Ok((bytes, mime)) if mime == "image/jxl" => {
                        return Ok((jpg(&jxl_rgb(&bytes)?, 90, None)?, "image/jpeg".into()));
                    }
                    Ok(image) => return Ok(image),
                    Err(e)
                        if e.downcast_ref::<lumen_immich::ImmichError>()
                            .is_some_and(|err| err.status_code == 404) =>
                    {
                        let file = text(p, "file");
                        let cached = self.cache.join(file);
                        if file.starts_with('.')
                            || !file
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                            || !cached.is_file()
                        {
                            return Err(e);
                        }
                        cached
                    }
                    Err(e) => return Err(e),
                }
            }
        } else {
            self.original(p)?
        };
        let edge = if preview { 1200 } else { 380 };
        let rgb = if p["raw"] != true
            && matches!(
                path.extension().and_then(|v| v.to_str()),
                Some("jpg" | "jpeg" | "png" | "webp")
            ) {
            use image::ImageDecoder;
            let mut dec = ImageReader::open(&path)?.into_decoder()?;
            let orient = dec.orientation()?;
            let mut dyn_img = DynamicImage::from_decoder(dec)?;
            dyn_img.apply_orientation(orient);
            let (w, h) = dims(dyn_img.width(), dyn_img.height(), edge);
            resize8(&dyn_img.into_rgb8(), w, h)?
        } else {
            as_rgb(&engine::render(&path, &json!({}), edge)?, edge)?
        };
        Ok((jpg(&rgb, 90, None)?, mime))
    }
    /// POST /api/render returns a single JPEG by default. With nodeThumbs:true
    /// and a nonempty graph the binary body is [u32 LE main JPEG length][main
    /// JPEG][sheet JPEG to EOF]. Each equal-height tile is one node in JSON
    /// array order, top to bottom, no gaps, with a maximum long edge of 128.
    pub fn preview(&self, uid: &str, data: &V) -> Result<(Vec<u8>, &'static str)> {
        let (rgb, sheet) = self.preview_rgb(uid, data)?;
        if let Some(sheet) = sheet {
            let mut bytes = vec![0; 4];
            write_jpg(&mut bytes, &rgb, 95, None)?;
            let size = u32::try_from(bytes.len() - 4)?;
            bytes[..4].copy_from_slice(&size.to_le_bytes());
            write_jpg(&mut bytes, &sheet, 91, None)?;
            Ok((bytes, "application/octet-stream"))
        } else {
            Ok((jpg(&rgb, 95, None)?, "image/jpeg"))
        }
    }
    /// The same developed preview as [`Self::preview`], as 8-bit pixels. The
    /// native editor shows these directly without a JPEG round trip.
    pub fn preview_rgb(&self, uid: &str, data: &V) -> Result<(RgbImage, Option<RgbImage>)> {
        let p = self.photo(uid)?;
        let s = data.get("edits").cloned().unwrap_or_else(|| json!({}));
        let inspect = data["inspect"].as_i64().unwrap_or(-1) as i32;
        let edge = data["edge"].as_u64().unwrap_or(1600).min(4800) as u32;
        let live = data["live"] == true;
        // While a slider moves, most edits are LightCraft's alone: the frame
        // then goes to the screen as LightCraft draws it, without the 16-bit and
        // float round trip that would give back the same 8-bit pixels.
        if live
            && data["nodeThumbs"] != true
            && s["ai"].as_f64().unwrap_or_default() <= 0.
            && engine::only_geometry(&s, inspect)
        {
            let path = self.original(&p)?;
            let lc = lightcraft_settings(&s)?;
            let started = std::time::Instant::now();
            let frame = engine::render_live8(&path, &lc, edge)?;
            if std::env::var_os("LUMEN_TRACE").is_some() {
                eprintln!("develop8 edge={edge} {:?}", started.elapsed());
            }
            return Ok((engine::apply_geometry8(frame, &s)?, None));
        }
        // Open the editing session in the background while the photo is
        // developed, so a slider dragged right away develops at once.
        let warm = data["liveEdge"].as_u64().unwrap_or(0).min(4800) as u32;
        if !live
            && warm > 0
            && s["ai"].as_f64().unwrap_or_default() <= 0.
            && let (Ok(path), Ok(lc)) = (self.original(&p), lightcraft_settings(&s))
        {
            engine::warm_live(&path, &lc, warm);
        }
        let (img, sheet) = render(
            self,
            &mut if live {
                &self.live_render
            } else {
                &self.render
            }
            .lock(),
            &p,
            &s,
            edge,
            inspect,
            data["nodeThumbs"] == true,
            live,
        )?;
        let rgb = engine::dither8(&img);
        drop(img);
        if inspect < 0
            && s["gradeGraph"]["inspect"].as_u64().unwrap_or(0) == 0
            && edge >= 600
            && s != json!({})
            && data["thumbnail"] == true
        {
            let (w, h) = dims(rgb.width(), rgb.height(), 380);
            let bytes = jpg(&resize8(&rgb, w, h)?, 91, None)?;
            let mut tmp = NamedTempFile::new_in(&self.cache)?;
            tmp.write_all(&bytes)?;
            self.commit_preview(uid, &s, tmp)?;
        }
        Ok((rgb, sheet))
    }
    pub fn merge(&self, data: &V) -> Result<V> {
        let ids = ids(data)?;
        ensure!(
            (2..=30).contains(&ids.len()),
            "写真を 2 〜 30 枚選択してください。"
        );
        let _guard = self.render.lock();
        let paths: Vec<_> = ids
            .iter()
            .map(|id| self.original(&self.photo(id)?))
            .collect::<Result<_>>()?;
        let folder = TempDir::new_in(&self.home)?;
        let out = folder.path().join("merge.dng");
        engine::merge(&paths, &out, data)?;
        self.retain(
            &out,
            &format!("Lumen-{}.dng", chrono::Local::now().format("%Y%m%d-%H%M%S")),
        )
    }
    fn produce(
        &self,
        cache: &mut RenderCache,
        p: &V,
        data: &V,
        dir: &Path,
        index: usize,
    ) -> Result<(PathBuf, String)> {
        let fmt = data["format"].as_str().unwrap_or("jpg");
        let src = text(p, "name");
        if fmt == "original" {
            return Ok((self.original(p)?, filename(src)));
        }
        let options = frame::Options::parse(data, fmt)?;
        // A qualifier/window matte belongs only to the editor, never to a file.
        let edits = data.get("edits").unwrap_or(&p["edits"]);
        let mut clean;
        let edits = if edits["gradeGraph"].get("inspect").is_some() {
            clean = edits.clone();
            if let Some(graph) = clean["gradeGraph"].as_object_mut() {
                graph.remove("inspect");
            }
            &clean
        } else {
            edits
        };
        let (image, _) = render(self, cache, p, edits, 0, -1, false, false)?;
        let frame = options.compose(image)?;
        // "tif32" is a TIFF file; only the sample format differs.
        let ext = if fmt == "tif32" { "tif" } else { fmt };
        let out = dir.join(format!("output{index}.{ext}"));
        let quality = data["quality"].as_u64().unwrap_or(94).clamp(1, 100) as u8;
        match fmt {
            "jpg" => {
                let rgb = engine::dither8(&frame);
                drop(frame);
                let exif = (data["metadata"] == true).then_some(p);
                fs::write(&out, options.jpeg(&rgb, quality, exif)?)?;
            }
            "png" | "tif" => {
                let rgb16 = engine::quantize16(&frame);
                drop(frame);
                DynamicImage::ImageRgb16(rgb16).save_with_format(
                    &out,
                    if fmt == "png" {
                        ImageFormat::Png
                    } else {
                        ImageFormat::Tiff
                    },
                )?
            }
            "tif32" => {
                DynamicImage::ImageRgb32F(frame).save_with_format(&out, ImageFormat::Tiff)?
            }
            "webp" => {
                let rgb = engine::dither8(&frame);
                drop(frame);
                let bytes = webp::Encoder::from_rgb(rgb.as_raw(), rgb.width(), rgb.height())
                    .encode_simple(false, quality as f32)
                    .map_err(|_| fail(422, "WebP の書き出しに失敗しました。"))?;
                fs::write(&out, &*bytes)?;
            }
            _ => bail!("未対応の書き出し形式です。"),
        }
        let stem = Path::new(src)
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or("photo");
        Ok((out, format!("{}-Lumen.{ext}", filename(stem))))
    }
    pub fn export(&self, data: &V) -> Result<Export> {
        let ids = ids(data)?;
        let cloud = data["upload"] == true;
        ensure!(
            (1..=80).contains(&ids.len())
                && (!cloud || ids.len() == 1 && data["format"] != "original"),
            "書き出しは 1 〜 80 枚、Immich への保存は現像後の画像を 1 枚ずつ選んでください。"
        );
        let folder = TempDir::new_in(&self.home)?;
        let mut cache = self.render.lock();
        if ids.len() == 1 {
            let p = self.photo(ids[0])?;
            let (file, name) = self.produce(&mut cache, &p, data, folder.path(), 0)?;
            if cloud {
                let c = if p["source"] == "cloud" {
                    self.matching(&p)?
                } else {
                    self.cloud()?
                };
                let date = p["date"]
                    .as_str()
                    .filter(|s| p["source"] == "cloud" && !s.is_empty());
                return Ok(Export::Cloud(c.upload(
                    &file,
                    text(data, "album"),
                    Some(&name),
                    date,
                )?));
            }
            return Ok(Export::Local(Download { file, name, folder }));
        }
        let file = folder.path().join("Lumen.zip");
        let mut z = zip::ZipWriter::new(BufWriter::new(fs::File::create(&file)?));
        for (i, id) in ids.iter().enumerate() {
            let p = self.photo(id)?;
            let (path, n) = self.produce(&mut cache, &p, data, folder.path(), i)?;
            z.start_file(
                format!("{:03}_{n}", i + 1),
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored)
                    .large_file(true),
            )?;
            std::io::copy(&mut BufReader::new(fs::File::open(&path)?), &mut z)?;
            if path.parent() == Some(folder.path()) {
                fs::remove_file(path)?;
            }
        }
        z.finish()?.flush()?;
        Ok(Export::Local(Download {
            file,
            name: "Lumen.zip".into(),
            folder,
        }))
    }
    pub fn cached_bytes(&self, clear: bool) -> Result<V> {
        let mut bytes = 0u64;
        let mut r = clear.then(|| self.render.lock());
        let _dl = clear.then(|| self.downloads.lock());
        if let Some(cache) = r.as_mut() {
            engine::close_live();
            **cache = RenderCache::default();
            *self.live_render.lock() = RenderCache::default();
        }
        for f in fs::read_dir(&self.cache)? {
            let file = f?;
            let name = file.file_name();
            let s = name.to_string_lossy();
            if !file.file_type()?.is_file() {
                continue;
            }
            let original = s.len() > 78
                && s.starts_with('i')
                && s.as_bytes()[1..65].iter().all(u8::is_ascii_hexdigit)
                && s.as_bytes()[65] == b'-';
            if clear
                && (original
                    || s.ends_with(".naf64.u16")
                    || s.ends_with(".naf64.npy")
                    || s.ends_with(".preview.jpg"))
            {
                fs::remove_file(file.path())?;
            } else {
                bytes += file.metadata()?.len();
            }
        }
        Ok(json!({"size":bytes}))
    }
}
fn ids(data: &V) -> Result<Vec<&str>> {
    let mut out = Vec::new();
    for id in data["ids"].as_array().context("写真を選択してください。")? {
        let id = id.as_str().context("写真が不正です。")?;
        if !out.contains(&id) {
            out.push(id)
        }
        ensure!(out.len() <= 80, "一度に 80 枚まで書き出せます。");
    }
    Ok(out)
}
pub fn filename(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod jxl_tests {
    #[test]
    fn jxl_previews_become_rgb() {
        // 16x8 solid (200,40,10), lossless JPEG XL codestream.
        let hex = "ff0ac14124080001005c004b188b1500d48831c68c197302290b00f2ff2031972102";
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let rgb = super::jxl_rgb(&bytes).unwrap();
        assert_eq!(rgb.dimensions(), (16, 8));
        let px = rgb.get_pixel(5, 3).0;
        assert!(
            px[0].abs_diff(200) <= 2 && px[1].abs_diff(40) <= 2 && px[2].abs_diff(10) <= 2,
            "{px:?}"
        );
        assert!(super::jxl_rgb(b"\xff\x0a\x01").is_err());
    }
}
