"""Stage a universal Lumen.app from the two Rust binaries and verified runtime archives.

Build static/meters.wasm first. Run this helper with "stage DIR", sign the resulting
DIR/unsigned/Lumen.app as DIR/signed/Lumen.app, then run with "archive DIR".
Only the application, never a development profile or credential, enters the ZIP.
"""
from pathlib import Path
import hashlib
import plistlib
import shutil
import stat
import struct
import sys
import tarfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VERSION = "1.3.3"
CPU = {"x86_64": 0x01000007, "aarch64": 0x0100000C}
EXEC = {"MacOS/Lumen", "Resources/native/lightcraft-cli", "Resources/native/libonnxruntime.dylib"}


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for buf in iter(lambda: f.read(1 << 20), b""):
            h.update(buf)
    return h.hexdigest()


def check(path, expected):
    if digest(path) != expected:
        raise ValueError(f"Release digest mismatch: {path.name}")


def universal(staging):
    # Each independently linked Mach-O slice starts on a 16 KiB boundary.
    out = bytearray(struct.pack(">II", 0xCAFEBABE, len(CPU)) + bytes(20*len(CPU)))
    for i, (arch, cpu) in enumerate(CPU.items()):
        image = (staging / "target" / (arch+"-apple-darwin") / "release/Lumen").read_bytes()
        magic,kind,subtype,filetype = struct.unpack_from("<IIII", image)
        if (magic,kind,filetype) != (0xFEEDFACF,cpu,2):
            raise ValueError("Expected a macOS executable for "+arch)
        out += bytes(-len(out) % 16384)
        struct.pack_into(">IIIII",out,8+i*20,cpu,subtype,len(out),len(image),14)
        out += image
    return out


def stage(work):
    lc,ort = work/"lightcraft-cli.zip",work/"onnxruntime.tgz"
    check(lc,"ebe8f7f8f8e552d95cb46a5c698c4841e6028430882b5c30f2efed01ea4d6fb0")
    check(ort,"49ae8e3a66ccb18d98ad3fe7f5906b6d7887df8a5edd40f49eb2b14e20885809")
    app = work/"unsigned/Lumen.app/Contents"
    if app.parent.exists():
        raise FileExistsError(app.parent)
    res = app/"Resources"
    native = res/"native"
    for folder in (app/"MacOS",native,res/"models",res/"docs"):
        folder.mkdir(parents=True)
    (app/"Info.plist").write_bytes(plistlib.dumps(dict(
        CFBundlePackageType="APPL", CFBundleName="Lumen", CFBundleDisplayName="Lumen",
        CFBundleIdentifier="jp.lumenstudio.desktop", CFBundleExecutable="Lumen",
        CFBundleDevelopmentRegion="ja", CFBundleVersion=VERSION,
        CFBundleShortVersionString=VERSION, CFBundleIconFile="Lumen.icns",
        LSMinimumSystemVersion="13.4", LSApplicationCategoryType="public.app-category.photography",
        LSUIElement=False, NSHighResolutionCapable=True,
        NSLocalNetworkUsageDescription="Immich から写真を取得し、登録済みのスマートフォンと現像結果を共有します。",
    )))
    (app/"MacOS/Lumen").write_bytes(universal(work))
    shutil.copyfile(work/"Lumen.icns",res/"Lumen.icns")
    for folder in ("static","samples","native/lensfun"):
        shutil.copytree(ROOT/folder,res/folder)
    for f in (ROOT/"models").iterdir():
        if f.is_file() and f.name.endswith((".onnx",".onnx_data","-NOTICE","-LICENSE",".txt")):
            shutil.copyfile(f,res/"models"/f.name)
    for f in [*ROOT.glob("*.md"),ROOT/"RUST-LICENSES.txt",ROOT/"LICENSE",ROOT/"NOTICE"]:
        shutil.copyfile(f,res/"docs"/f.name)
    with zipfile.ZipFile(lc) as z:
        for entry in z.infolist():
            name=Path(entry.filename).name
            if not entry.is_dir() and (name=="lightcraft-cli" or name.startswith(("NOTICE","README","OFL-","LICENSE"))):
                with z.open(entry) as src,(native/name).open("xb") as dest:
                    shutil.copyfileobj(src,dest)
    check(native/"lightcraft-cli","e7bbba6f94fba0dd978a74b5665735451a84ce846d6169176123b3edcf456bfb")
    with tarfile.open(ort) as z:
        for f,target in (("lib/libonnxruntime.1.23.2.dylib","libonnxruntime.dylib"),
                         ("ThirdPartyNotices.txt","ORT-ThirdPartyNotices.txt"),("LICENSE","ORT-LICENSE")):
            with z.extractfile("./onnxruntime-osx-universal2-1.23.2/"+f) as src,(native/target).open("xb") as dest:
                shutil.copyfileobj(src,dest)
    check(native/"libonnxruntime.dylib","6fee21a0dbcaa98fe082cb4f7ed07ec5def439df36198f47b61dc205e7d2a1fa")
    for executable in EXEC:
        (app/executable).chmod(0o755)
    print(app.parent)


def check_adhoc(contents):
    """Verify the ad-hoc SHA-256 seals before transfer. Run codesign on Mac as well."""
    resources=(contents/"_CodeSignature/CodeResources").read_bytes()
    files=plistlib.loads(resources)["files2"]
    expected={f.relative_to(contents).as_posix() for f in (contents/"Resources").rglob("*") if f.is_file()}
    if expected!=set(files):
        raise ValueError("Resource seal list mismatch")
    for rel,entry in files.items():
        check(contents/rel,entry["hash2"].hex())
    binary=(contents/"MacOS/Lumen").read_bytes()
    if struct.unpack_from(">II",binary)!=(0xCAFEBABE,len(CPU)):
        raise ValueError("Expected a Universal application")
    for i,cpu in enumerate(CPU.values()):
        kind,_,offset,length,_=struct.unpack_from(">5I",binary,8+i*20)
        image=binary[offset:offset+length]
        if kind!=cpu or struct.unpack_from("<II",image)!=(0xFEEDFACF,cpu):
            raise ValueError("Invalid architecture in signed application")
        p=32
        for _ in range(struct.unpack_from("<I",image,16)[0]):
            command,size=struct.unpack_from("<II",image,p)
            if command==0x1D:
                start,n=struct.unpack_from("<II",image,p+8)
                break
            p+=size
        else:
            raise ValueError("Missing LC_CODE_SIGNATURE")
        sig=image[start:start+n]
        slots={}
        for j in range(struct.unpack_from(">I",sig,8)[0]):
            role,at=struct.unpack_from(">II",sig,12+j*8)
            slots[role]=sig[at:at+struct.unpack_from(">I",sig,at+4)[0]]
        cd=slots[0]
        magic,_,_,flags,base,_,special,pages,limit,width,algo,_,shift=struct.unpack_from(">9I4B",cd)
        step=1<<shift
        if (magic,flags & 2,limit,width,algo,pages)!=(0xFADE0C02,2,start,32,2,(start+step-1)//step) or special!=3:
            raise ValueError("Unexpected ad-hoc CodeDirectory")
        def seal(index,raw):
            at=base+index*width
            if hashlib.sha256(raw).digest()!=cd[at:at+width]:
                raise ValueError(f"CodeDirectory hash mismatch for {kind:X} slot {index}")
        seal(-1,(contents/"Info.plist").read_bytes())
        seal(-2,slots[2])
        seal(-3,resources)
        for page in range(pages):
            seal(page,image[page*step:min(start,(page+1)*step)])
        print(f"{kind:X}: verified {pages} pages, 3 special slots and {len(files)} resources")


def archive(work):
    app=work/"signed/Lumen.app"
    contents=app/"Contents"
    if not (contents/"_CodeSignature/CodeResources").is_file():
        raise ValueError("Sign the app before archiving.")
    check_adhoc(contents)
    for f in (work/"unsigned/Lumen.app/Contents").rglob("*"):
        if f.is_file():
            rel=f.relative_to(work/"unsigned/Lumen.app/Contents")
            if rel.as_posix()!="MacOS/Lumen":
                check(contents/rel,digest(f))
    output=work/"Lumen-macOS-Universal.zip"
    with zipfile.ZipFile(output,"x",compression=zipfile.ZIP_DEFLATED,compresslevel=1) as z:
        for f in sorted(app.rglob("*")):
            if not f.is_file():
                continue
            rel=f.relative_to(contents).as_posix()
            if f.is_symlink() or f.suffix in {".dat",".sqlite",".exe",".dll",".p12",".key"}:
                raise ValueError("Unexpected resource "+rel)
            info=zipfile.ZipInfo.from_file(f,f.relative_to(app.parent).as_posix())
            info.create_system=3
            info.external_attr=(stat.S_IFREG | (0o755 if rel in EXEC else 0o644))<<16
            info.compress_type=zipfile.ZIP_DEFLATED
            with f.open("rb") as src,z.open(info,"w") as dest:
                shutil.copyfileobj(src,dest,1<<20)
        test=ROOT/"packaging/NeoCheck.command"
        script=test.read_bytes().replace(b"\r\n",b"\n")
        info=zipfile.ZipInfo.from_file(test,test.name)
        info.create_system=3
        info.external_attr=(stat.S_IFREG | 0o755)<<16
        z.writestr(info,script)
        z.write(ROOT/"MACOS.md","Lumen-macOS.md")
    with zipfile.ZipFile(output) as z:
        if z.testzip() is not None:
            raise ValueError("ZIP check failed")
        for rel in ["NeoCheck.command",*("Lumen.app/Contents/"+name for name in EXEC)]:
            if (z.getinfo(rel).external_attr>>16)&0o111 != 0o111:
                raise ValueError("Missing executable mode")
    print(output,output.stat().st_size,digest(output))


if __name__=="__main__":
    {"stage":stage,"archive":archive}[sys.argv[1]](Path(sys.argv[2]).resolve())
