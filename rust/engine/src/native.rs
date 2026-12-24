//! LightCraft, built into Lumen.
//!
//! Lumen develops with the LightCraft engine (MIT OR Apache-2.0) as a Rust
//! library. Earlier versions ran the `lightcraft-cli` program for every
//! render; the same commands now run in this process. A one-shot render opens
//! a fresh LightCraft session, imports the original, merges Lumen's translated
//! settings and exports a 16-bit TIFF in memory, exactly as `lightcraft-cli
//! render` did. While a photo is being edited, one session keeps it decoded so
//! a slider change only develops again.

use crate::{
    ROOT, Rgb16Image,
    settings::{flag, number, translate},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use image::{DynamicImage, ImageReader};
use lightcraft_engine::{
    RenderJob, Session, SourceLevel,
    catalog::PhotoId,
    export,
    media::SourceRef,
    pipeline::{Downscale, OutputDepth, OutputSpace, native_output_size, output::DeepSamples},
};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    io::{Cursor, Read},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf, absolute},
    sync::{Condvar, Mutex, Once},
    thread,
    time::SystemTime,
};
use tempfile::{Builder, tempdir};

const RAW_EXTENSIONS: &str = "3fr ari arw bay bmq cap cine cr2 cr3 crw cs1 dc2 dcr dcs dng drf eip erf fff gpr iiq k25 kc2 kdc mdc mef mos mrw nef nrw orf pef ptx pxn r3d raf raw rw2 rwl rwz sr2 srf srw x3f";
static ACTIVE: Mutex<u8> = Mutex::new(0);
static AVAILABLE: Condvar = Condvar::new();

// Keep parallel thumbnail requests from each creating a full RAW pipeline.
struct Slot;
impl Slot {
    fn acquire() -> Self {
        let count = ACTIVE.lock().unwrap_or_else(|p| p.into_inner());
        let mut count = AVAILABLE
            .wait_while(count, |v| *v >= 2)
            .unwrap_or_else(|p| p.into_inner());
        *count += 1;
        Self
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap_or_else(|p| p.into_inner()) -= 1;
        AVAILABLE.notify_one();
    }
}

/// The lens profiles that ship with Lumen. Its presence marks a runtime folder.
pub fn lensfun_path(root: &Path) -> PathBuf {
    root.join("native").join("lensfun")
}

pub(crate) const UNREADABLE: &str =
    "LightCraft でこの画像を開けません。形式やファイルの状態を確認してください。";

/// A LightCraft session like `lightcraft-cli`'s, with Lumen's lens profiles.
pub(crate) fn session() -> Session {
    static LENSES: Once = Once::new();
    LENSES.call_once(|| {
        if let Some(root) = ROOT.get() {
            lightcraft_engine::lens_profiles::use_dir(Some(lensfun_path(root)));
        }
    });
    Session::new()
        .with_fs()
        .with_default_denoise_models()
        .with_system_clock()
}

/// Run LightCraft code without letting a decoder failure take Lumen down.
pub(crate) fn guarded<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(anyhow!(UNREADABLE)))
}

pub(crate) fn execute(s: &mut Session, command: &str, params: Value) -> Result<Value> {
    s.execute(command, &params).map_err(|_| anyhow!(UNREADABLE))
}

/// A new session with `path` imported and selected.
fn open(path: &Path) -> Result<(Session, PhotoId)> {
    let mut s = session();
    let id = open_with(&mut s, path)?;
    Ok((s, id))
}

/// A session and what has to stay as long as it does.
pub(crate) struct Opened {
    pub session: Session,
    /// The clean RAW pictures it may use. It goes after the session.
    pub library: Option<tempfile::TempDir>,
}

impl Opened {
    pub fn new(mut session: Session, clean: bool) -> Result<Self> {
        let library = clean
            .then(|| crate::raw_clean::attach(&mut session))
            .transpose()?;
        Ok(Self { session, library })
    }

    /// `path` imported and selected, to be developed with `edits`.
    fn photo(path: &Path, edits: &Value) -> Result<(Self, PhotoId)> {
        let mut o = Self::new(session(), wants_clean(edits))?;
        let id = open_with(&mut o.session, path)?;
        if o.library.is_some() {
            // Have LightCraft look for the clean picture, but not make one.
            execute(
                &mut o.session,
                "develop.merge",
                json!({"settings": {"enhance": {"denoise": 100}}}),
            )?;
            execute(&mut o.session, "denoise.pump", json!({"pace": "pause"}))?;
        }
        Ok((o, id))
    }
}

/// Whether `edits` (LightCraft settings) need the RAW without its noise.
fn wants_clean(edits: &Value) -> bool {
    edits["enhance"]["denoise"].as_f64().is_some_and(|v| v > 0.)
}

/// Import and select `path` in a session of its own.
pub(crate) fn open_with(s: &mut Session, path: &Path) -> Result<PhotoId> {
    let reply = execute(s, "library.import", json!({"paths":[absolute(path)?]}))?;
    let id = reply["imported"][0].as_u64().context(UNREADABLE)?;
    execute(s, "library.select", json!({"ids":[id],"active":id}))?;
    Ok(PhotoId(id))
}

fn query(path: &Path, action: &str) -> Result<Value> {
    let _slot = Slot::acquire();
    guarded(|| {
        let (mut s, _) = open(path)?;
        execute(&mut s, action, json!({}))
    })
}

fn decode_tiff(bytes: &[u8]) -> Result<Rgb16Image> {
    // Only LightCraft's own TIFF reaches this decoder. Panoramas may exceed
    // image's default allocation limit.
    let mut reader = ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Tiff);
    reader.no_limits();
    match reader.decode().context("16 ビット TIFF を開けません。")? {
        DynamicImage::ImageRgb16(rgb) => Ok(rgb),
        _ => bail!("16 ビットの RGB データを取得できません。"),
    }
}

/// The 16-bit TIFF of a photo as it is developed now.
fn export_options(edge: u32) -> Result<export::ExportOptions> {
    export::ExportOptions::from_params(&json!({
        "quality": 92, "longEdge": edge, "format": "tif", "bitDepth": 16,
        "metadata": "none", "tiffCompression": "none"
    }))
    .map_err(|e| anyhow!(e.to_string()))
}

fn export_tiff(s: &mut Session, id: PhotoId, edge: u32) -> Result<Vec<u8>> {
    let exported =
        export::export_photo(s, id, &export_options(edge)?, 1).map_err(|_| anyhow!(UNREADABLE))?;
    Ok(exported.bytes)
}

/// `lightcraft-cli render IN -o OUT.tif --settings edits --size edge` with
/// `bitDepth=16`, `metadata=none` and `tiffCompression=none`, in memory.
fn process(path: &Path, edits: &Value, edge: u32) -> Result<Rgb16Image> {
    let _slot = Slot::acquire();
    let tiff = guarded(|| {
        let (mut o, id) = Opened::photo(path, edits)?;
        if edits.as_object().is_some_and(|o| !o.is_empty()) {
            execute(&mut o.session, "develop.merge", json!({"settings": edits}))?;
        }
        export_tiff(&mut o.session, id, edge)
    })?;
    decode_tiff(&tiff)
}

fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

// Some cloud exports keep a camera suffix on a full JPEG. A JPEG buried
// inside a camera RAW must never qualify as the standalone image.
fn starts_with_jpeg(path: &Path) -> bool {
    let mut header = [0u8; 3];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && header == [0xff, 0xd8, 0xff]
}

fn raw(path: &Path) -> bool {
    let ext = extension(path);
    RAW_EXTENSIONS.split_ascii_whitespace().any(|v| v == ext) && !starts_with_jpeg(path)
}

struct Info {
    path: PathBuf,
    timestamp: SystemTime,
    length: u64,
    result: Value,
}
static CACHE: Mutex<VecDeque<Info>> = Mutex::new(VecDeque::new());

/// Probe the original, never an embedded camera JPEG. LightCraft reports a
/// successful import for some cameras even if only a JPEG can be decoded.
pub fn metadata(path: &Path) -> Result<Value> {
    let path = absolute(path)?;
    let stat = fs::metadata(&path).context("元の画像が見つかりません。")?;
    ensure!(stat.is_file(), "画像ファイルを選択してください。");
    let timestamp = stat.modified()?;
    let length = stat.len();
    let cache = || CACHE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(info) = cache()
        .iter()
        .rev()
        .find(|i| i.path == path && i.timestamp == timestamp && i.length == length)
    {
        return Ok(info.result.clone());
    }
    let info = query(&path, "photo.inspect")?;
    let sensor = info["kind"] == "raw";
    ensure!(
        info["preview_only"].is_null() && (sensor || !raw(&path)),
        "この RAW 形式は埋め込みプレビューしか読み取れないため現像できません。"
    );
    ensure!(
        info["width"].as_u64().unwrap_or(0) > 0 && info["height"].as_u64().unwrap_or(0) > 0,
        "画像の寸法を確認できませんでした。"
    );
    let format = if !sensor && starts_with_jpeg(&path) {
        json!("JPEG")
    } else {
        info["format"].clone()
    };
    let result = json!({
        "width":info["width"],"height":info["height"],"date":info["captured"],
        "raw":sensor,"format":format,"exif":info["meta"],"wb":info["develop"]["wb"],
        "previewOnly":false,"hasLensProfile":!info["embedded_lens"].is_null(),"decoder":"LightCraft"
    });
    let mut cache = cache();
    if cache.len() >= 96 {
        cache.pop_front();
    }
    cache.push_back(Info {
        path,
        timestamp,
        length,
        result: result.clone(),
    });
    Ok(result)
}

pub fn auto(path: &Path) -> Result<Value> {
    metadata(path)?;
    let reply = query(path, "develop.auto")?;
    let mut values = json!({});
    for key in [
        "exposure",
        "contrast",
        "highlights",
        "shadows",
        "whites",
        "blacks",
        "vibrance",
        "saturation",
    ] {
        ensure!(reply[key].is_number(), "自動補正の値を取得できません。");
        values[key] = reply[key].clone();
    }
    Ok(values)
}

/// Find the correction that makes the photo's lines level or upright: `mode` is
/// auto, level, vertical or full. The answer goes into the edits as `upright`.
pub fn upright(path: &Path, settings: &Value, mode: &str) -> Result<Value> {
    ensure!(
        matches!(mode, "auto" | "level" | "vertical" | "full"),
        "補正の種類が無効です。"
    );
    let mut settings = settings.clone();
    if let Some(s) = settings.as_object_mut() {
        s.remove("upright");
    }
    let (path, edits) = live_edits(path, &settings)?;
    let reply = with_live(&path, &edits, 1024, |l| {
        l.frames += 1;
        let s = &mut l.session;
        guarded(|| {
            execute(s, "develop.reset", json!({}))?;
            execute(s, "develop.merge", json!({"settings": edits}))?;
            execute(s, "geometry.upright", json!({"mode": mode}))
        })
    })?;
    ensure!(
        reply["transform"].is_array(),
        "写真から直線を見つけられませんでした。"
    );
    Ok(
        json!({"upright": {"mode": mode, "transform": reply["transform"]}, "weak": !reply["note"].is_null()}),
    )
}

/// Render directly from the original, using the camera white balance as
/// the anchor for adjustments. Zero long edge means full resolution.
pub fn render(path: &Path, settings: &Value, edge: u32) -> Result<Rgb16Image> {
    ensure!(path.is_file(), "元の画像が見つかりません。");
    let info = if raw(path) {
        Some(metadata(path)?)
    } else {
        None
    };
    let edits = translate(settings, info.as_ref().map(|v| &v["wb"]))?;
    process(path, &edits, edge)
}

/// [`render`] for the photo being edited: the exact 16-bit render at a preview
/// size, reusing the decoded original between calls. Full size reads afresh.
pub fn render_edited(path: &Path, settings: &Value, edge: u32) -> Result<Rgb16Image> {
    if edge == 0 {
        return render(path, settings, edge);
    }
    let (path, edits) = live_edits(path, settings)?;
    let image = if !on_phone() {
        develop_exact(&path, &edits, edge)
    } else if edge <= SCREEN {
        develop_screen(&path, &edits, edge)
    } else {
        return process(&path, &edits, edge);
    };
    match image {
        Ok(image) => Ok(image),
        Err(_) => process(&path, &edits, edge),
    }
}

/// The largest picture that a phone makes from the reduced original that the
/// editing session keeps (2560 pixels, about 50 MB). A larger one, for a close
/// look, is developed from the full original.
const SCREEN: u32 = 2200;

/// Whether this engine runs on a phone. It has no memory to keep a full
/// original, so slider frames and settled previews share one session.
/// LUMEN_PHONE=1 tries the same on a computer.
fn on_phone() -> bool {
    cfg!(target_os = "android") || std::env::var_os("LUMEN_PHONE").is_some()
}

/// The exact 16-bit render of the photo being edited, from a session that keeps
/// the original decoded, so a settled slider is not followed by a full re-read.
static EXACT: Mutex<Option<Live>> = Mutex::new(None);

fn develop_exact(path: &Path, edits: &Value, edge: u32) -> Result<Rgb16Image> {
    let mut exact = EXACT.lock().unwrap_or_else(|p| p.into_inner());
    let now = stamp(path)?;
    let reuse = exact.as_ref().is_some_and(|l| {
        l.path == path && l.stamp == now && l.frames < LIVE_FRAMES && l.serves(edits)
    });
    if !reuse {
        *exact = None;
        *exact = Some(Live::start(path, edits)?);
    }
    let Some(session) = exact.as_mut() else {
        bail!(UNREADABLE)
    };
    let image = session.exact(edits, edge);
    if image.is_err() {
        *exact = None;
    }
    image
}

/// Start the GPU device and compile LightCraft's kernels in the background, so
/// the first live frame does not wait for them. Without a GPU, nothing happens.
pub fn gpu_warm_up() {
    lightcraft_engine::gpu::warm_up();
}

/// The adapter LightCraft renders on, once known, e.g. "NVIDIA GeForce … (Dx12)".
pub fn gpu_name() -> Option<String> {
    if lightcraft_engine::gpu::ready() {
        lightcraft_engine::gpu::adapter_name()
    } else {
        None
    }
}

/// Let renders still inside the graphics driver finish before the process exits.
pub fn gpu_shutdown() {
    *LIVE.lock().unwrap_or_else(|p| p.into_inner()) = None;
    *LIVE_BIG.lock().unwrap_or_else(|p| p.into_inner()) = None;
    *EXACT.lock().unwrap_or_else(|p| p.into_inner()) = None;
    lightcraft_engine::gpu::begin_shutdown();
    lightcraft_engine::gpu::wait_idle(std::time::Duration::from_secs(2));
}

/// The photo being edited, kept decoded between frames.
struct Live {
    session: Session,
    /// The clean RAW pictures this session may use. It goes after the session.
    library: Option<tempfile::TempDir>,
    id: PhotoId,
    path: PathBuf,
    stamp: (SystemTime, u64),
    frames: u32,
}
static LIVE: Mutex<Option<Live>> = Mutex::new(None);
/// Full-size frames (shown when a control is let go) keep their own session:
/// LightCraft holds the source scaled for the last size asked for, and one
/// shared session would scale back and forth at the start of every drag.
static LIVE_BIG: Mutex<Option<Live>> = Mutex::new(None);
const BIG: u32 = 2048;
// The undo history of a session grows with every frame; start a new one now and then.
const LIVE_FRAMES: u32 = 2000;

pub(crate) fn stamp(path: &Path) -> Result<(SystemTime, u64)> {
    let m = fs::metadata(path)?;
    Ok((m.modified()?, m.len()))
}

impl Live {
    fn start(path: &Path, edits: &Value) -> Result<Self> {
        let (Opened { session, library }, id) = guarded(|| Opened::photo(path, edits))?;
        Ok(Live {
            session,
            library,
            id,
            path: path.to_path_buf(),
            stamp: stamp(path)?,
            frames: 0,
        })
    }

    /// Whether this session can develop with `edits`.
    fn serves(&self, edits: &Value) -> bool {
        self.library.is_some() || !wants_clean(edits)
    }

    /// The photo developed with `edits` (LightCraft settings), fitted in `size`
    /// pixels, from the source LightCraft keeps decoded, as its own editor does.
    fn preview(&mut self, edits: &Value, size: u32) -> Result<Rgb16Image> {
        let (w, h, rgb) = self.preview_rgb8(edits, size)?;
        let wide = rgb.into_iter().map(|v| u16::from(v) * 257).collect();
        Rgb16Image::from_raw(w, h, wide).context("現像結果を読み取れません。")
    }

    /// [`Self::preview`] as LightCraft's 8-bit samples, without widening them.
    fn preview8(&mut self, edits: &Value, size: u32) -> Result<image::RgbImage> {
        let (w, h, rgb) = self.preview_rgb8(edits, size)?;
        image::RgbImage::from_raw(w, h, rgb).context("現像結果を読み取れません。")
    }

    fn preview_rgb8(&mut self, edits: &Value, size: u32) -> Result<(u32, u32, Vec<u8>)> {
        self.frames += 1;
        let settings = if edits.as_object().is_some_and(|o| !o.is_empty()) {
            edits.clone()
        } else {
            json!({})
        };
        let size = if size == 0 {
            16384
        } else {
            size.clamp(16, 16384)
        } as usize;
        let (s, id) = (&mut self.session, self.id);
        let image = guarded(|| {
            execute(s, "develop.reset", json!({}))?;
            execute(s, "develop.merge", json!({"settings": settings}))?;
            s.render_now(id, size, size)
                .map_err(|_| anyhow!(UNREADABLE))
        })?
        .image;
        let mut rgb = Vec::with_capacity(image.data.len() * 3);
        for p in &image.data {
            rgb.extend_from_slice(&[p[0], p[1], p[2]]);
        }
        Ok((image.width as u32, image.height as u32, rgb))
    }
}

impl Live {
    /// The 16-bit export of the photo with `edits`, at most `edge` pixels long.
    fn exact(&mut self, edits: &Value, edge: u32) -> Result<Rgb16Image> {
        self.frames += 1;
        let settings = if edits.as_object().is_some_and(|o| !o.is_empty()) {
            edits.clone()
        } else {
            json!({})
        };
        let (s, id) = (&mut self.session, self.id);
        guarded(|| {
            execute(s, "develop.reset", json!({}))?;
            execute(s, "develop.merge", json!({"settings": settings}))?;
            // An export does not keep the original it decodes. Load it into the
            // session first, so that only the first render of a photo reads it.
            let size = edge as usize;
            let job = s.export_job(id, size, size, OutputSpace::Srgb, OutputDepth::U16);
            if let Ok(level) = job.map(|j| j.level)
                && !s.media.has_source(id, level)
            {
                s.media.set_on_screen(Some(id));
                let _ = s.source_now(id, level);
            }
            if wants_clean(edits)
                && let Some(image) = export_kept(s, id, edge)?
            {
                return Ok(image);
            }
            decode_tiff(&export_tiff(s, id, edge)?)
        })
    }

    /// The settled 16-bit preview on a phone, from the reduced original that
    /// the slider frames use too. It is made as an export is, but the original
    /// need not be twice as large as the picture. The job runs without this
    /// session, so a slider moved meanwhile does not wait for it.
    fn screen(&mut self, edits: &Value, edge: u32) -> Result<RenderJob> {
        self.frames += 1;
        let settings = if edits.as_object().is_some_and(|o| !o.is_empty()) {
            edits.clone()
        } else {
            json!({})
        };
        let (s, id) = (&mut self.session, self.id);
        guarded(|| {
            execute(s, "develop.reset", json!({}))?;
            execute(s, "develop.merge", json!({"settings": settings}))?;
            // Like an export, never larger than the photo's own pixels.
            let p = s.catalog.photo(id).context(UNREADABLE)?;
            let (w, h) = native_output_size(
                p.width.max(1) as usize,
                p.height.max(1) as usize,
                &p.develop,
            );
            let size = (edge.min(SCREEN) as usize)
                .min(w.max(h).round() as usize)
                .max(16);
            // Read the original once, at the size that also serves every slider
            // frame. A tight crop needs the full one, which is not kept.
            if !s.media.has_source(id, SourceLevel::Preview) {
                s.source_now(id, SourceLevel::Preview)
                    .map_err(|_| anyhow!(UNREADABLE))?;
            }
            let mut job = s
                .render_job(id, size, size, false, true)
                .context(UNREADABLE)?;
            job.request.depth = OutputDepth::U16;
            job.request.downscale = Downscale::Sharp;
            Ok(job)
        })
    }
}

/// The export of a RAW without its noise from the originals in memory, if they are
/// there. LightCraft's own export always reads the file again for the clean one.
fn export_kept(s: &mut Session, id: PhotoId, edge: u32) -> Result<Option<Rgb16Image>> {
    let p = s.catalog.photo(id).context(UNREADABLE)?.clone();
    let (w, h) = export::output_size(&p, &export_options(edge)?);
    let mut job = s
        .export_job(id, w, h, OutputSpace::Srgb, OutputDepth::U16)
        .map_err(|_| anyhow!(UNREADABLE))?;
    let kept = s.media.source_ref(&p, job.level);
    if !matches!(&kept, SourceRef::Loaded(source) if source.denoised.is_some()) {
        return Ok(None);
    }
    job.source = kept;
    job.request.exact_size = true;
    deep(job).map(Some)
}

/// Run `job`, which has to ask for 16 bits.
fn deep(job: RenderJob) -> Result<Rgb16Image> {
    let image = job
        .run()
        .rendered
        .map_err(|_| anyhow!(UNREADABLE))?
        .deep
        .context(UNREADABLE)?;
    let DeepSamples::U16(samples) = image.samples else {
        bail!(UNREADABLE)
    };
    Rgb16Image::from_raw(image.width as u32, image.height as u32, samples).context(UNREADABLE)
}

fn develop_screen(path: &Path, edits: &Value, edge: u32) -> Result<Rgb16Image> {
    let job = with_live(path, edits, edge.min(BIG), |l| l.screen(edits, edge))?;
    guarded(|| deep(job))
}

fn develop_live(path: &Path, edits: &Value, size: u32) -> Result<Rgb16Image> {
    with_live(path, edits, size, |l| l.preview(edits, size))
}

fn with_live<T>(
    path: &Path,
    edits: &Value,
    size: u32,
    frame: impl FnOnce(&mut Live) -> Result<T>,
) -> Result<T> {
    let slot = if size == 0 || size > BIG {
        &LIVE_BIG
    } else {
        &LIVE
    };
    let mut live = slot.lock().unwrap_or_else(|p| p.into_inner());
    let now = stamp(path)?;
    let reuse = live.as_ref().is_some_and(|l| {
        l.path == path && l.stamp == now && l.frames < LIVE_FRAMES && l.serves(edits)
    });
    if !reuse {
        *live = None;
        // Another photo: the other slot's session is of no use any more.
        let other = if std::ptr::eq(slot, &LIVE) {
            &LIVE_BIG
        } else {
            &LIVE
        };
        if let Ok(mut o) = other.try_lock()
            && o.as_ref().is_some_and(|l| l.path != path)
        {
            *o = None;
        }
        *live = Some(Live::start(path, edits)?);
    }
    let Some(session) = live.as_mut() else {
        bail!(UNREADABLE)
    };
    let image = frame(session);
    if image.is_err() {
        *live = None;
    }
    image
}

fn live_edits(path: &Path, settings: &Value) -> Result<(PathBuf, Value)> {
    ensure!(path.is_file(), "元の画像が見つかりません。");
    let info = if raw(path) {
        Some(metadata(path)?)
    } else {
        None
    };
    Ok((
        absolute(path)?,
        translate(settings, info.as_ref().map(|v| &v["wb"]))?,
    ))
}

/// A preview frame while a control is being dragged. The first frame of a
/// photo reads the original; later ones reuse the decoded source.
pub fn render_live(path: &Path, settings: &Value, size: u32) -> Result<Rgb16Image> {
    let (path, edits) = live_edits(path, settings)?;
    match develop_live(&path, &edits, size) {
        Ok(image) => Ok(image),
        Err(_) => process(&path, &edits, size),
    }
}

/// [`render_live`] as 8-bit pixels, straight from LightCraft's live frame.
/// For frames whose later effects copy pixels exactly ([`crate::only_geometry`]),
/// this skips widening to 16 bits and the float stages that only round back.
pub fn render_live8(path: &Path, settings: &Value, size: u32) -> Result<image::RgbImage> {
    let (path, edits) = live_edits(path, settings)?;
    match with_live(&path, &edits, size, |l| l.preview8(&edits, size)) {
        Ok(image) => Ok(image),
        Err(_) => Ok(crate::dither8_from16(&process(&path, &edits, size)?)),
    }
}

/// Open the editing session for `path` in the background, so the first drag of
/// a slider does not wait for the original to be read.
pub fn warm_live(path: &Path, settings: &Value, size: u32) {
    // On a phone the settled preview opens the same session.
    if on_phone() {
        return;
    }
    let Ok((path, edits)) = live_edits(path, settings) else {
        return;
    };
    if LIVE
        .try_lock()
        .is_ok_and(|l| l.as_ref().is_some_and(|l| l.path == path))
    {
        return;
    }
    thread::spawn(move || {
        let _ = develop_live(&path, &edits, size);
    });
}

/// Release the editing session, e.g. when the cache is cleared.
pub fn close_live() {
    *LIVE.lock().unwrap_or_else(|p| p.into_inner()) = None;
    *LIVE_BIG.lock().unwrap_or_else(|p| p.into_inner()) = None;
    *EXACT.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// Continue a 16-bit RGB pipeline, e.g. after AI denoising.
pub fn develop(rgb: &Rgb16Image, settings: &Value) -> Result<Rgb16Image> {
    ensure!(!rgb.is_empty(), "有効な画像が必要です。");
    let edits = translate(settings, None)?;
    if edits.as_object().is_some_and(|obj| obj.is_empty()) {
        return Ok(rgb.clone());
    }
    let work = tempdir()?;
    let input = work.path().join("source.tif");
    rgb.save(&input)
        .context("16 ビットの中間画像を作成できません。")?;
    process(&input, &edits, 0)
}

/// Keep source order and originals intact. LightCraft writes beside the
/// first input, so all source files are staged in a private directory.
pub fn merge(paths: &[PathBuf], target: &Path, options: &Value) -> Result<()> {
    ensure!(
        extension(target) == "dng" && !target.exists(),
        "結合先には新しい DNG ファイルを指定してください。"
    );
    let unique: HashSet<PathBuf> = paths
        .iter()
        .map(fs::canonicalize)
        .collect::<std::io::Result<_>>()?;
    ensure!(
        paths.len() >= 2 && unique.len() == paths.len(),
        "異なる写真を 2 枚以上選んでください。"
    );
    let mode = options["mode"].as_str().unwrap_or("hdr");
    let deghost = options["deghost"].as_str().unwrap_or("none");
    let projection = options["projection"].as_str().unwrap_or("spherical");
    ensure!(
        matches!(mode, "hdr" | "panorama" | "hdr-panorama"),
        "写真の結合方法が無効です。"
    );
    ensure!(
        matches!(deghost, "none" | "low" | "medium" | "high"),
        "ゴースト除去の指定が無効です。"
    );
    ensure!(
        matches!(
            projection,
            "auto" | "spherical" | "cylindrical" | "perspective"
        ),
        "投影法の指定が無効です。"
    );
    let mut params = json!({});
    if mode != "panorama" {
        params["deghost"] = json!(deghost);
        if options["align"] == false {
            params["align"] = json!(false);
        }
    }
    if mode != "hdr" {
        params["projection"] = json!(projection);
        params["boundaryWarp"] = json!(number(options, "boundaryWarp", 0., 100., 0.));
        if options["autoCrop"] != false && options["autocrop"] != false {
            params["autoCrop"] = json!(true);
        }
        if flag(options, "fillEdges") {
            params["fillEdges"] = json!(true);
        }
    }
    if mode == "hdr-panorama" {
        let n = options["bracket"].as_u64().unwrap_or(3) as usize;
        ensure!(
            (2..=paths.len() / 2).contains(&n) && paths.len().is_multiple_of(n),
            "同じ枚数の露出セットを 2 組以上選択してください。"
        );
        params["bracket"] = json!(n);
    }
    let command = match mode {
        "hdr" => "merge.hdr",
        "panorama" => "merge.panorama",
        _ => "merge.hdrPanorama",
    };
    let target = absolute(target)?;
    let parent = target.parent().context("保存先が無効です。")?;
    fs::create_dir_all(parent)?;
    let staging = Builder::new().prefix("lumen-merge-").tempdir_in(parent)?;
    let mut inputs = HashSet::new();
    let mut staged = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        metadata(p)?;
        let dst = staging
            .path()
            .join(format!("frame-{i:04}.{}", extension(p)));
        fs::copy(p, &dst)?;
        let dst = dst.canonicalize()?;
        inputs.insert(dst.clone());
        staged.push(dst);
    }
    let _slot = Slot::acquire();
    let result = guarded(|| {
        let mut s = session();
        let reply = execute(&mut s, "library.import", json!({"paths": staged}))?;
        let mut ids: Vec<u64> = reply["imported"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        ensure!(ids.len() == staged.len(), UNREADABLE);
        // Keep the selection order.
        ids.sort_by_key(|id| {
            staged.iter().position(|f| {
                s.catalog.photo(PhotoId(*id)).is_some_and(|ph| {
                    matches!(&ph.source, lightcraft_engine::catalog::Source::File { path }
                        if Path::new(path) == f.as_path())
                })
            })
        });
        params["ids"] = json!(ids);
        s.execute(command, &params).map_err(|_| {
            anyhow!("写真を結合できません。構図の重なりや露出の違いを確認してください。")
        })
    })?;
    let output = Path::new(
        result["path"]
            .as_str()
            .context("結合した DNG がありません。")?,
    )
    .canonicalize()?;
    ensure!(
        extension(&output) == "dng"
            && output.parent() == Some(&staging.path().canonicalize()?)
            && !inputs.contains(&output),
        "合成結果を確認できません。"
    );
    // Publish atomically without overwriting an existing output, including
    // when another request chose the same name during a long merge.
    tempfile::TempPath::try_from_path(output)?
        .persist_noclobber(&target)
        .context("合成した DNG の保存に失敗しました。")?;
    Ok(())
}

#[cfg(test)]
mod signature_tests {
    use super::*;

    #[test]
    fn distinguish_cloud_jpeg_from_embedded_raw_preview() {
        let dir = tempdir().unwrap();
        for ext in ["ARW", "dng", "ORF", "NEF"] {
            let p = dir.path().join(format!("export.{ext}"));
            fs::write(&p, b"\xff\xd8\xff\xe1\x00\x0aExif\0\0").unwrap();
            assert!(!raw(&p));
            fs::write(&p, b"II*\0\x08\0\0\0\xff\xd8\xff\xe1").unwrap();
            assert!(raw(&p));
            fs::write(&p, b"\xff\xd8").unwrap();
            assert!(raw(&p));
        }
    }
}

#[cfg(test)]
mod screen_tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn picture(dir: &Path, w: u32, h: u32) -> PathBuf {
        let file = dir.join(format!("{w}.png"));
        RgbImage::from_fn(w, h, |x, y| {
            let wave = 40. * (x as f32 / 23.).sin() * (y as f32 / 31.).cos();
            let base = 60. + 130. * x as f32 / w as f32;
            Rgb([(base + wave) as u8, base as u8, (base - wave / 2.) as u8])
        })
        .save(&file)
        .unwrap();
        file
    }

    /// The preview on a phone comes from a reduced original. It must have the
    /// size and the look of the exact render, and follow every edit.
    #[test]
    fn the_phone_preview_matches_the_exact_render() {
        let dir = tempdir().unwrap();
        let file = picture(dir.path(), 3200, 2100);
        for edits in [
            json!({}),
            json!({"exposure": 0.8, "contrast": 20}),
            json!({"crop": [0.1, 0.1, 0.8, 0.7]}),
        ] {
            let exact = render(&file, &edits, 1600).unwrap();
            let (path, edits) = live_edits(&file, &edits).unwrap();
            let screen = develop_screen(&path, &edits, 1600).unwrap();
            assert_eq!(screen.dimensions(), exact.dimensions(), "{edits}");
            let off = screen
                .iter()
                .zip(exact.iter())
                .map(|(a, b)| f64::from(a.abs_diff(*b)))
                .sum::<f64>();
            let off = off / screen.len() as f64 / 65535.;
            assert!(off < 0.004, "{edits}: {off}");
        }
        // Not enlarged past the photo's own pixels.
        let small = picture(dir.path(), 700, 460);
        assert_eq!(
            develop_screen(&small, &json!({}), 1600)
                .unwrap()
                .dimensions(),
            (700, 460)
        );
        close_live();
    }
}
