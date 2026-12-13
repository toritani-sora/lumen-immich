//! The file-only bridge to the bundled Rust LightCraft CLI.

use crate::{
    ROOT, Rgb16Image,
    settings::{flag, number, translate},
};
use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, ImageReader};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    env, fs,
    io::{BufRead, BufReader, Read, Seek, Write},
    path::{Path, PathBuf, absolute},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Condvar, Mutex, mpsc},
    thread,
    time::{Duration, Instant, SystemTime},
};
use tempfile::{Builder, tempdir, tempfile};
use wait_timeout::ChildExt;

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

/// The CLI lives beside the bundled lens profiles, never on the system PATH.
pub fn lightcraft_path(root: &Path) -> PathBuf {
    root.join("native")
        .join(format!("lightcraft-cli{}", env::consts::EXE_SUFFIX))
}

fn command(action: &str) -> Result<Command> {
    let root = ROOT.get().context("現像用フォルダーが未設定です。")?;
    let mut cmd = Command::new(lightcraft_path(root));
    cmd.arg(action).stdin(Stdio::null()).stderr(Stdio::null());
    // Disable inherited desktop, automation and remote worker configuration.
    for (key, _) in env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("LIGHTCRAFT_")
        {
            cmd.env_remove(key);
        }
    }
    let profiles = env::var_os("LIGHTCRAFT_LENSFUN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("native/lensfun"));
    cmd.env("LIGHTCRAFT_CONFIG_DIR", "")
        .env("LIGHTCRAFT_LENSFUN_DIR", profiles);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    Ok(cmd)
}

fn run(cmd: &mut Command, merging: bool) -> Result<Vec<u8>> {
    let _slot = Slot::acquire();
    // A large metadata reply must not block on a full stdout pipe while we
    // wait. The anonymous temporary file is closed and deleted on return.
    let mut output = tempfile()?;
    let mut child = cmd
        .stdout(output.try_clone()?)
        .spawn()
        .context("LightCraft CLI を起動できません。")?;
    let limit = Duration::from_secs(if merging { 900 } else { 300 });
    let result = match child.wait_timeout(limit) {
        Ok(Some(status)) => status,
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            bail!("現像処理がタイムアウトしました。")
        }
    };
    if !result.success() {
        if merging {
            bail!("写真を結合できません。構図の重なりや露出の違いを確認してください。");
        }
        bail!("LightCraft でこの画像を開けません。形式やファイルの状態を確認してください。");
    }
    output.rewind()?;
    let mut bytes = Vec::new();
    output.take(16 << 20).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn query(path: &Path, action: &str) -> Result<Value> {
    let out = run(
        command("run")?
            .arg("--import")
            .arg(absolute(path)?)
            .arg(action),
        false,
    )?;
    let mut reply: Value =
        serde_json::from_slice(&out).context("現像エンジンの応答を読み取れません。")?;
    ensure!(
        reply["ok"] == true && reply["result"].is_object(),
        "現像エンジンが処理を完了できませんでした。"
    );
    Ok(reply["result"].take())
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

fn process(path: &Path, edits: Value, edge: u32, work: &Path) -> Result<Rgb16Image> {
    let output = work.join("developed.tif");
    let mut cmd = command("render")?;
    cmd.arg(absolute(path)?)
        .arg("-o")
        .arg(&output)
        .args([
            "--opt",
            "bitDepth=16",
            "--opt",
            "metadata=none",
            "--opt",
            "tiffCompression=none",
            "--size",
        ])
        .arg(edge.to_string());
    if edits.as_object().is_some_and(|o| !o.is_empty()) {
        let file = work.join("edits.json");
        fs::write(&file, serde_json::to_vec(&edits)?)?;
        cmd.arg("--settings").arg(file);
    }
    run(&mut cmd, false)?;
    // Only our own TIFF can reach this decoder. Panoramas may exceed image's
    // default allocation limit, so use the dimensions LightCraft wrote.
    let mut reader = ImageReader::open(&output)?;
    reader.no_limits();
    match reader.decode().context("16 ビット TIFF を開けません。")? {
        DynamicImage::ImageRgb16(rgb) => Ok(rgb),
        _ => bail!("16 ビットの RGB データを取得できません。"),
    }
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
    let work = tempdir()?;
    process(path, edits, edge, work.path())
}

/// One LightCraft process that stays open while a photo is being edited.
///
/// A one-shot `render` reads and demosaics the original every time. This
/// session imports the photo once and keeps LightCraft's decoded source in
/// memory, so a slider change only develops again. Each frame resets the photo
/// to its import defaults, merges the same translated settings and exports the
/// same 16-bit TIFF as `render`, so the pixels match the one-shot path.
struct Live {
    child: Child,
    input: ChildStdin,
    lines: mpsc::Receiver<String>,
    path: PathBuf,
    stamp: (SystemTime, u64),
    next: u64,
    frames: u32,
}
static LIVE: Mutex<Option<Live>> = Mutex::new(None);
// The undo history of a session grows with every frame; start a new one now and then.
const LIVE_FRAMES: u32 = 400;

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn stamp(path: &Path) -> Result<(SystemTime, u64)> {
    let m = fs::metadata(path)?;
    Ok((m.modified()?, m.len()))
}

impl Live {
    fn start(path: &Path) -> Result<Self> {
        let mut cmd = command("mcp")?;
        cmd.arg("--compact").stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = cmd.spawn().context("LightCraft CLI を起動できません。")?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            bail!("LightCraft CLI を起動できません。");
        };
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut live = Live {
            child,
            input,
            lines,
            path: path.to_path_buf(),
            stamp: stamp(path)?,
            next: 0,
            frames: 0,
        };
        live.request(
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},
                   "clientInfo":{"name":"Lumen","version":env!("CARGO_PKG_VERSION")}}),
            Duration::from_secs(60),
        )?;
        writeln!(live.input, "{}", json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        let reply = live.batch(json!([{"id":"library.import","params":{"paths":[absolute(path)?]}}]))?;
        let id = reply["results"][0]["result"]["imported"][0]
            .as_u64()
            .context("LightCraft でこの画像を開けません。形式やファイルの状態を確認してください。")?;
        live.batch(json!([{"id":"library.select","params":{"ids":[id],"active":id}}]))?;
        Ok(live)
    }

    fn request(&mut self, method: &str, params: Value, limit: Duration) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        writeln!(
            self.input,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        )?;
        self.input.flush()?;
        let deadline = Instant::now() + limit;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self
                .lines
                .recv_timeout(left)
                .map_err(|_| anyhow::anyhow!("現像処理がタイムアウトしました。"))?;
            let Ok(mut reply) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if reply["id"] != id {
                continue;
            }
            ensure!(reply.get("error").is_none(), "現像エンジンが処理を完了できませんでした。");
            return Ok(reply["result"].take());
        }
    }

    fn batch(&mut self, steps: Value) -> Result<Value> {
        let reply = self.request(
            "tools/call",
            json!({"name":"command_batch","arguments":{"steps":steps}}),
            Duration::from_secs(300),
        )?;
        let text = reply["content"][0]["text"].as_str().unwrap_or_default();
        let result: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        ensure!(
            reply["isError"] != true && result["failed"] == 0,
            "LightCraft でこの画像を開けません。形式やファイルの状態を確認してください。"
        );
        Ok(result)
    }

    /// The photo developed with `edits` (LightCraft settings), fitted in
    /// `size` pixels. LightCraft renders it from the decoded source it keeps,
    /// as its own editor does, and returns an 8-bit sRGB PNG.
    fn preview(&mut self, edits: &Value, size: u32) -> Result<Rgb16Image> {
        self.frames += 1;
        let settings = if edits.as_object().is_some_and(|o| !o.is_empty()) {
            edits.clone()
        } else {
            json!({})
        };
        self.batch(json!([
            {"id":"develop.reset"},
            {"id":"develop.merge","params":{"settings":settings}}
        ]))?;
        let size = if size == 0 { 16384 } else { size.clamp(16, 16384) };
        let reply = self.request(
            "tools/call",
            json!({"name":"render_preview","arguments":{"max_side":size,"format":"png"}}),
            Duration::from_secs(300),
        )?;
        let data = reply["content"]
            .as_array()
            .and_then(|c| c.iter().find(|v| v["type"] == "image"))
            .and_then(|v| v["data"].as_str())
            .filter(|_| reply["isError"] != true)
            .context("現像エンジンが処理を完了できませんでした。")?;
        let png = base64(data).context("現像エンジンの応答を読み取れません。")?;
        let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .context("現像結果を読み取れません。")?
            .into_rgb8();
        let (w, h) = image.dimensions();
        let wide = image.into_raw().into_iter().map(|v| u16::from(v) * 257).collect();
        Rgb16Image::from_raw(w, h, wide).context("現像結果を読み取れません。")
    }
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let bytes = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for &c in bytes {
        acc = (acc << 6) | u32::from(value(c)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn develop_live(path: &Path, edits: &Value, size: u32) -> Result<Rgb16Image> {
    let mut live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
    let now = stamp(path)?;
    let reuse = live.as_mut().is_some_and(|l| {
        l.path == path
            && l.stamp == now
            && l.frames < LIVE_FRAMES
            && matches!(l.child.try_wait(), Ok(None))
    });
    if !reuse {
        *live = None;
        *live = Some(Live::start(path)?);
    }
    let Some(session) = live.as_mut() else {
        bail!("LightCraft CLI を起動できません。")
    };
    let image = session.preview(edits, size);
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
    Ok((absolute(path)?, translate(settings, info.as_ref().map(|v| &v["wb"]))?))
}

/// A preview frame while a control is being dragged. The first frame of a
/// photo reads the original; later ones reuse the decoded source. Falls back to
/// the one-shot render if the session cannot be used.
pub fn render_live(path: &Path, settings: &Value, size: u32) -> Result<Rgb16Image> {
    let (path, edits) = live_edits(path, settings)?;
    match develop_live(&path, &edits, size) {
        Ok(image) => Ok(image),
        Err(_) => {
            let work = tempdir()?;
            process(&path, edits, size, work.path())
        }
    }
}

/// Open the editing session for `path` in the background, so the first drag of
/// a slider does not wait for the original to be read.
pub fn warm_live(path: &Path, settings: &Value, size: u32) {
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

/// Close the editing session, e.g. before the app quits.
pub fn close_live() {
    *LIVE.lock().unwrap_or_else(|p| p.into_inner()) = None;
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
    process(&input, edits, 0, work.path())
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
    let mut cmd = command("merge")?;
    cmd.arg(mode);
    if mode != "panorama" {
        cmd.args(["--deghost", deghost]);
        if options["align"] == false {
            cmd.arg("--no-align");
        }
    }
    if mode != "hdr" {
        cmd.args(["--projection", projection, "--boundary-warp"])
            .arg(number(options, "boundaryWarp", 0., 100., 0.).to_string());
        if options["autoCrop"] != false && options["autocrop"] != false {
            cmd.arg("--auto-crop");
        }
        if flag(options, "fillEdges") {
            cmd.arg("--fill-edges");
        }
    }
    if mode == "hdr-panorama" {
        let n = options["bracket"].as_u64().unwrap_or(3) as usize;
        ensure!(
            (2..=paths.len() / 2).contains(&n) && paths.len().is_multiple_of(n),
            "同じ枚数の露出セットを 2 組以上選択してください。"
        );
        cmd.arg("--bracket").arg(n.to_string());
    }
    let target = absolute(target)?;
    let parent = target.parent().context("保存先が無効です。")?;
    fs::create_dir_all(parent)?;
    let staging = Builder::new().prefix("lumen-merge-").tempdir_in(parent)?;
    let mut inputs = HashSet::new();
    for (i, p) in paths.iter().enumerate() {
        metadata(p)?;
        let dst = staging
            .path()
            .join(format!("frame-{i:04}.{}", extension(p)));
        fs::copy(p, &dst)?;
        inputs.insert(dst.canonicalize()?);
        cmd.arg(dst);
    }
    let result: Value = serde_json::from_slice(&run(&mut cmd, true)?)?;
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
mod live_tests {
    use super::base64;

    #[test]
    fn decodes_standard_base64() {
        assert_eq!(base64("TWFu").unwrap(), b"Man");
        assert_eq!(base64("TWE=").unwrap(), b"Ma");
        assert_eq!(base64("TQ==").unwrap(), b"M");
        assert_eq!(base64("").unwrap(), b"");
        assert!(base64("T$Q=").is_none());
    }
}
