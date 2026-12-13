# スマホ単体モードの現像エンジン

Android 版は PC なしでも Immich に直接接続し、RAW 現像と書き出しをスマホで行えます。そのために、デスクトップ版と同じ Rust の Lumen と LightCraft を Android 用にビルドし、APK の `jniLibs` に実行ファイルとして入れます。Android はアプリの展開済みライブラリフォルダーにあるファイルしか実行できないため、`lib*.so` という名前にしています。

| ファイル | 中身 |
|---|---|
| `arm64-v8a/liblumen.so`、`x86_64/liblumen.so` | Lumen 本体（`cargo build --release --target …-linux-android`） |
| `arm64-v8a/liblightcraft.so`、`x86_64/liblightcraft.so` | LightCraft 0.22.0 の CLI（下記の変更を適用） |

ONNX Runtime と AI モデルは入れません。AI はペアリングした PC で実行します。

## ビルド手順

Android NDK r27c と Rust の `aarch64-linux-android`、`x86_64-linux-android` ターゲットを使います。Linux の例です。

```sh
export TC=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin
for t in aarch64 x86_64; do
  T=$(echo $t | tr a-z A-Z)
  export CC_${t}_linux_android=$TC/${t}-linux-android26-clang
  export AR_${t}_linux_android=$TC/llvm-ar
  export CARGO_TARGET_${T}_LINUX_ANDROID_LINKER=$TC/${t}-linux-android26-clang
done
# Lumen（リポジトリのルートで実行）
cargo build --release --locked --target aarch64-linux-android
cargo build --release --locked --target x86_64-linux-android
# LightCraft 0.22.0 のソースに lightcraft-cli-android.patch を適用してから
cargo build --release --locked -p lightcraft-cli --no-default-features --target aarch64-linux-android
cargo build --release --locked -p lightcraft-cli --no-default-features --target x86_64-linux-android
```

`llvm-strip` で不要な情報を削り、上の表の名前で `android/engine/<ABI>/` に置いてから APK をビルドします。

`lightcraft-cli-android.patch` は、画面撮影用の `snapshot` コマンドとその GUI 依存を機能 `ui` に分け、Android 向けには含めないようにする変更です。現像処理（`render`、`run`、`merge`）は変更していません。
