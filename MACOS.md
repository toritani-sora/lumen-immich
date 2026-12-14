# macOS でのビルド

macOS 13.4 以降向けです。Rust stable、Xcode Command Line Tools、macOS SDK をインストールします。専用ウィンドウは egui（OpenGL）で描画し、LightCraft は Metal で GPU 現像します。1.7 からは、この画面でもマスク、削除、カラーのノードなどブラウザ版の主な編集機能を使えます。

## 開発用に実行する

まず [共通手順](README.md) の `static/meters.wasm` を用意してください。LightCraft は Cargo がソースを取得してビルドします。次のコマンドはプロジェクトのルートで実行します。

```sh
export MACOSX_DEPLOYMENT_TARGET=13.4
cargo run --release --locked
```

編集内容は `~/Library/Application Support/LumenStudio` に保存されます。テストでは `LUMEN_HOME` に別の空フォルダを指定できます。

## Universal アプリを作る

パッケージ用に Python 3.10 以降を使用します。新しい作業フォルダ `.build/mac-release/` に次の3ファイルを用意します。

| ファイル名 | 内容 |
|---|---|
| `lightcraft-cli.zip` | 同梱する LightCraft の権利表示（NOTICE、README、ライセンス）の取得元。実行ファイルは使いません。[LightCraft CLI 0.22.0 Universal](https://github.com/storytold/lightcraft/releases/download/v0.22.0/lightcraft-cli-0.22.0-macos-universal.zip) |
| `onnxruntime.tgz` | [ONNX Runtime 1.23.2 Universal](https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/onnxruntime-osx-universal2-1.23.2.tgz) |
| `Lumen.icns` | `static/logo.svg` から作成した macOS 用アイコン |

アイコンは、たとえば ImageMagick と macOS の `iconutil` で生成できます。

```sh
work=.build/mac-release
mkdir -p "$work/Lumen.iconset"
for size in 16 32 128 256 512; do
  magick -background none -density 2500 static/logo.svg -resize "$size"x"$size" "$work/Lumen.iconset/icon_${size}x${size}.png"
  magick -background none -density 2500 static/logo.svg -resize "$((size * 2))"x"$((size * 2))" "$work/Lumen.iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$work/Lumen.iconset" -o "$work/Lumen.icns"
```

配布用のフォルダに個人の写真を含めないでください。サンプルやレンズプロファイルを同梱しない場合も、パッケージ作成時には `samples/` と `native/lensfun/` を空のディレクトリとして用意します。ビルド補助スクリプトは、これらのフォルダの内容をすべてコピーします。

```sh
set -e
work=.build/mac-release
mkdir -p samples native/lensfun
rustup target add aarch64-apple-darwin x86_64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=13.4
cargo build --locked --release --target-dir "$work/target" --target aarch64-apple-darwin --target x86_64-apple-darwin
python3 packaging/macos.py stage "$work"
app="$work/unsigned/Lumen.app"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
cargo run --locked --release --manifest-path packaging/macos-dmg/Cargo.toml -- "$app" "$work/Lumen.dmg"
hdiutil verify "$work/Lumen.dmg"
```

`Lumen.dmg` を開き、Lumen を Applications にドラッグしてからディスクを取り出します。ここで作成するのはローカル動作用のアドホック署名版です。第三者への配布では [Apple の署名と公証に関する案内](https://developer.apple.com/documentation/xcode/packaging-mac-software-for-distribution) を確認してください。
