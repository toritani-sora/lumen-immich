"""Write RUST-LICENSES.txt: the licence texts of every Rust crate in Lumen.

Run from the checkout after `cargo fetch --locked`. For each release target,
`cargo metadata` resolves the crates that are built (normal and build
dependencies, no dev dependencies); every crate other than Lumen's own is
listed once with the licence files from its package.
"""
from __future__ import annotations

import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TARGETS = [
    "x86_64-pc-windows-msvc",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-linux-android",
    "x86_64-linux-android",
]
# Upstream licence texts for crates whose packages carry none (fetched from
# each repository; see packaging/licenses).
EXTRA = {"alloc-stdlib": "alloc-stdlib", "asn1-rs-impl": "asn1-rs-impl", "profiling": "profiling",
         "profiling-procmacros": "profiling", "spirv": "spirv", "zune-inflate": "zune-inflate",
         "accesskit": "accesskit", "accesskit_consumer": "accesskit", "accesskit_macos": "accesskit",
         "accesskit_windows": "accesskit", "clipboard-win": "clipboard-win", "dispatch": "dispatch",
         "gl_generator": "gl-rs", "khronos_api": "gl-rs", "epaint_default_fonts": "egui-fonts",
         **{n: "egui" for n in ("ecolor", "eframe", "egui", "egui-wgpu", "egui-winit", "egui_glow", "emath", "epaint")}}
LICENSE_FILE = re.compile(r"^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE|AUTHORS)([-_. ].*)?$", re.I)
RULE = "=" * 37


def built(target: str) -> tuple[dict[str, dict], set[str]]:
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    meta = json.loads(out)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen, todo = set(), [meta["resolve"]["root"]]
    while todo:
        node = nodes[todo.pop()]
        for dep in node["deps"]:
            kinds = {k["kind"] for k in dep["dep_kinds"]}
            if kinds - {"dev"} and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                todo.append(dep["pkg"])
    return packages, seen


def previous() -> dict[str, str]:
    """Blocks of the previous file, for crates whose texts were added by hand."""
    old, path = {}, ROOT / "RUST-LICENSES.txt"
    if path.is_file():
        for block in path.read_text(encoding="utf-8").split("\n" + RULE + "\n")[1:]:
            head, _, body = block.partition("\n")
            name, _, rest = head.partition(" ")
            version = rest.split(" ")[0]
            old[f"{name} {version}"] = body.rstrip()
            old.setdefault(name, body.rstrip())
    return old


OLD: dict[str, str] = {}


def main() -> None:
    OLD.update(previous())
    packages, used = {}, set()
    for target in TARGETS:
        found, ids = built(target)
        packages.update(found)
        used |= ids
    crates = sorted(
        (packages[i] for i in used if packages[i]["source"]),
        key=lambda p: (p["name"].lower(), p["version"]),
    )
    lines = ["Lumen | Rust dependency acknowledgements (Windows x86_64, macOS arm64 and x86_64, "
             "Android arm64-v8a and x86_64, including build dependencies)"]
    missing, shown = [], {}
    for p in crates:
        folder = Path(p["manifest_path"]).parent
        source = p["source"]
        start = len(lines)
        lines += [RULE, f"{p['name']} {p['version']}   {p.get('license') or p.get('license_file') or 'see repository'}"]
        if source.startswith("registry+"):
            lines.append(f"https://crates.io/crates/{p['name']}/{p['version']}")
        if p.get("repository"):
            lines.append(p["repository"])
        files = sorted(f for f in folder.iterdir() if f.is_file() and LICENSE_FILE.match(f.name))
        if not files and source.startswith("git+"):
            # Workspace crates keep their licence files at the repository root.
            for parent in folder.parents:
                files = sorted(f for f in parent.iterdir() if f.is_file() and LICENSE_FILE.match(f.name))
                if files or (parent / ".git").exists():
                    break
        extra = EXTRA.get(p["name"]) or ("objc2" if p["name"].startswith(("objc2", "objc-sys", "block2", "dispatch2")) else None)
        if not files and extra:
            lines += [f"Upstream licence texts ({p.get('repository') or 'repository'}):",
                      (ROOT / "packaging/licenses" / f"{extra}.txt").read_text(encoding="utf-8").rstrip(), ""]
            continue
        key = f"{p['name']} {p['version']}"
        if not files and (key in OLD or p["name"] in OLD):
            # The previous file's block already names the crate's links.
            del lines[start + 2:]
            lines += [OLD.get(key) or OLD[p["name"]], ""]
            continue
        if not files:
            missing.append(f"{p['name']} {p['version']}")
            lines.append("(The package includes no licence file; its licence is the SPDX expression above.)")
            if p["authors"]:
                lines.append("Copyright holders named by the package: " + ", ".join(p["authors"]))
        for f in files:
            text = f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").rstrip()
            # The same text (often the Apache License) is printed once and referred to after that.
            first = shown.setdefault(text, f"{p['name']} {p['version']} の {f.name}")
            if first.startswith(f"{p['name']} {p['version']} の {f.name}"):
                lines += [f.name, text, ""]
            else:
                lines += [f"{f.name}: {first} と同じ文書です。", ""]
    lines += ["", (ROOT / "packaging/licenses/bundled-libwebp.txt").read_text(encoding="utf-8").rstrip()]
    out = ROOT / "RUST-LICENSES.txt"
    out.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{out}: {len(crates)} crates; without a licence file: {len(missing)}")
    for name in missing:
        print("  " + name)


if __name__ == "__main__":
    main()
