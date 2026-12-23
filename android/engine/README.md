# スマホ単体モードの現像エンジン

Android 版は PC なしでも Immich に直接接続し、RAW 現像と書き出しをスマホで行えます。そのために、デスクトップ版と同じ Rust の Lumen を Android 用にビルドし、APK の `jniLibs` に実行ファイルとして入れます。LightCraft（MIT OR Apache-2.0）の現像エンジンは Lumen にライブラリとして組み込まれています。Android はアプリの展開済みライブラリフォルダーにあるファイルしか実行できないため、`liblumen.so` という名前にしています。

| ファイル | 中身 |
|---|---|
| `arm64-v8a/liblumen.so`、`x86_64/liblumen.so` | Lumen 本体（`cargo build --release --target …-linux-android`） |

ONNX Runtime は入れません。AI はペアリングした PC で実行します。例外は RAW 専用のノイズ除去で、`models/phone/` に [小さいモデル](../../SEMANTIC.md) を置いて APK をビルドすると、スマホだけで動きます。

## ビルド手順

Android NDK r27c と Rust の `aarch64-linux-android`、`x86_64-linux-android` ターゲットを使います。Linux の例です。

```sh
export TC=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin
for t in aarch64 x86_64; do
  T=$(echo $t | tr a-z A-Z)
  export CC_${t}_linux_android=$TC/${t}-linux-android26-clang
  export CXX_${t}_linux_android=$TC/${t}-linux-android26-clang++
  export AR_${t}_linux_android=$TC/llvm-ar
  export CARGO_TARGET_${T}_LINUX_ANDROID_LINKER=$TC/${t}-linux-android26-clang
done
# リポジトリのルートで実行
cargo build --release --locked --target aarch64-linux-android
cargo build --release --locked --target x86_64-linux-android
```

`llvm-strip` で不要な情報を削り、`android/engine/<ABI>/liblumen.so` に置いてから APK をビルドします。
