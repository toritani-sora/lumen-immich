//! Build a read-only, drag-to-Applications macOS disk image on any host.
use anyhow::{Context, Result, ensure};
use fstool::{
    block::{
        DmgBackend, FileBackend,
        dmg::{UdifFormat, UdifWriteOptions, write_udif},
    },
    fs::{
        Filesystem,
        hfs_plus::{FormatOpts, HfsPlus, hfs_date_from_unix},
    },
};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const EXECUTABLES: &[&str] = &[
    "/Lumen.app/Contents/MacOS/Lumen",
    "/Lumen.app/Contents/Resources/native/lightcraft-cli",
    "/Lumen.app/Contents/Resources/native/libonnxruntime.dylib",
];
const LINK: &str = "/Applications";
const GUIDE: &str = "/インストール方法.txt";
const TEXT: &[u8] = include_bytes!("../install-ja.txt");
const MIB: u64 = 1024 * 1024;

struct Entry {
    source: PathBuf,
    name: String,
    dir: bool,
    len: u64,
    mode: u16,
}

fn collect(source: PathBuf, name: String, out: &mut Vec<Entry>) -> Result<()> {
    let meta = source.symlink_metadata()?;
    ensure!(
        meta.is_file() || meta.is_dir(),
        "Unexpected link or special file {name}"
    );
    let dir = meta.is_dir();
    let mode = if dir || EXECUTABLES.contains(&name.as_str()) {
        0o755
    } else {
        0o644
    };
    out.push(Entry {
        source: source.clone(),
        name: name.clone(),
        dir,
        len: if dir { 0 } else { meta.len() },
        mode,
    });
    if dir {
        let mut children = fs::read_dir(source)?.collect::<io::Result<Vec<_>>>()?;
        children.sort_by_key(|e| e.file_name());
        for child in children {
            let leaf = child
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Invalid path"))?;
            ensure!(!leaf.contains([':', '\\', '/']), "Invalid HFS+ name");
            collect(child.path(), format!("{name}/{leaf}"), out)?;
        }
    }
    Ok(())
}

fn sha256(mut src: impl Read) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    io::copy(&mut src, &mut hash)?;
    Ok(hash.finalize().into())
}

fn check(image: &Path, entries: &[Entry]) -> Result<()> {
    let mut dev = DmgBackend::open(image)?;
    let mut fs = HfsPlus::open(&mut dev)?;
    ensure!(
        fs.read_symlink_target_path(&mut dev, LINK)? == LINK,
        "Invalid Applications link"
    );
    ensure!(
        sha256(fs.open_file_reader(&mut dev, GUIDE)?)? == sha256(TEXT)?,
        "Invalid guide"
    );
    for item in entries {
        let attr = fs.getattr(&mut dev, Path::new(&item.name))?;
        ensure!(
            attr.mode & 0o777 == item.mode,
            "Mode mismatch for {}",
            item.name
        );
        if !item.dir {
            let actual = sha256(fs.open_file_reader(&mut dev, &item.name)?)?;
            let expected = sha256(File::open(&item.source)?)?;
            ensure!(actual == expected, "SHA-256 mismatch for {}", item.name);
        }
    }
    println!(
        "Read back {} app entries, /Applications link and Japanese guide",
        entries.len()
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    ensure!(
        args.len() == 2,
        "Usage: lumen-dmg path/to/signed/Lumen.app output.dmg"
    );
    let app = PathBuf::from(&args[0]);
    let out = Path::new(&args[1]);
    ensure!(
        app.file_name().and_then(|s| s.to_str()) == Some("Lumen.app"),
        "Expected Lumen.app"
    );
    ensure!(
        out.extension().is_some_and(|ext| ext == "dmg") && !out.try_exists()?,
        "Choose an unused .dmg path"
    );
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut entries = Vec::new();
    collect(app.clone(), "/Lumen.app".into(), &mut entries)?;
    for path in EXECUTABLES.iter().copied().chain([
        "/Lumen.app/Contents/Info.plist",
        "/Lumen.app/Contents/_CodeSignature/CodeResources",
    ]) {
        ensure!(
            entries.iter().any(|e| e.name == path && e.len > 0),
            "Missing {path}"
        );
    }
    let size = entries
        .iter()
        .map(|e| e.len.next_multiple_of(4096))
        .sum::<u64>()
        .next_multiple_of(MIB)
        + 32 * MIB;
    let stamp: u32 = app
        .join("Contents/Info.plist")
        .metadata()?
        .modified()?
        .duration_since(UNIX_EPOCH)?
        .as_secs()
        .try_into()?;
    let scratch = tempfile::tempdir_in(parent)?;
    let mut dev = FileBackend::create(scratch.path().join("Lumen.hfs"), size)?;
    let mut format = FormatOpts::default();
    format.volume_name = "Lumen".into();
    format.catalog_nodes = 256;
    format.create_date = hfs_date_from_unix(stamp.into());
    let mut fs = HfsPlus::format(&mut dev, &format)?;
    for item in &entries {
        if item.dir {
            fs.create_dir(&mut dev, &item.name, item.mode, 0, 0, stamp)?;
        } else {
            let mut file = File::open(&item.source)?;
            fs.create_file(
                &mut dev, &item.name, &mut file, item.len, item.mode, 0, 0, stamp,
            )
            .with_context(|| item.name.clone())?;
        }
    }
    fs.create_symlink(&mut dev, LINK, LINK, 0o777, 0, 0, stamp)?;
    fs.create_file(
        &mut dev,
        GUIDE,
        &mut &TEXT[..],
        TEXT.len() as u64,
        0o644,
        0,
        0,
        stamp,
    )?;
    fs.flush(&mut dev)?;
    let mut opts = UdifWriteOptions::default();
    opts.format = UdifFormat::Udro;
    let mut image = tempfile::Builder::new()
        .suffix(".dmg")
        .tempfile_in(parent)?;
    write_udif(&mut dev, image.as_file_mut(), &opts)?;
    image.as_file().sync_all()?;
    drop(dev);
    scratch.close()?;
    check(image.path(), &entries)?;
    image.persist_noclobber(out)?;
    println!(
        "Created {} ({} bytes)",
        out.display(),
        out.metadata()?.len()
    );
    Ok(())
}
