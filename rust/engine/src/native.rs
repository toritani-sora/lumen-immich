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
    io::{Read, Seek},
    path::{Path, PathBuf, absolute},
    process::{Command, Stdio},
    sync::{Condvar, Mutex},
    time::{Duration, SystemTime},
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
