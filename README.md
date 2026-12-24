# Lumen

Lumen は、Immich や手元の写真を非破壊で調整する RAW 現像アプリです。Windows と macOS のデスクトップアプリは GPUI で描いたネイティブ画面を持ち、Rust と GPU で現像します。Android は単体で Immich に接続して現像でき、PC とペアリングすると AI 機能も使えます。

1.8 では、ブラウザ版だけの機能をなくし、すべての機能をデスクトップアプリとブラウザ版の両方で使えるようにしました。新しく、レイヤーとレイヤーマスク（調整・塗りつぶし・画像レイヤー、描画モード 13 種類）、選択ツール（長方形・なげなわ・自動選択・クイック選択・オブジェクト選択、境界の調整）、ポイントカラー、ワークスペースの保存と切り替え、美術館のイメージカラーをもとにした画面の配色テーマを追加しました。スライダー操作中のプレビューも速くなりました。1.8.1 では、Immich 4.0 の JPEG XL プレビューを表示できるようにし、スライダーを動かしてから画面に出るまでの遅れを減らしました。1.9 では、アプリ版のカラー編集をブラウザ版と同じ DaVinci Resolve 風のページにし、画面の見た目を「標準・Glass・Dial・Spatial」の 4 種類から選べるようにしました（環境設定 → UI スタイル）。再読み込み時の画面の点滅と、Android 版でスライダーの反映が遅れる問題も直しました。1.10 では、Glass スタイルを作り直し（写真の光を背景にした浮かぶパネル）、グリッドのスクロール用スライダー、38 館の美術館配色、名前を付けて保存できる「マイカラー」を追加しました。1.11 では、AI モデルを使わない Lumen 独自の[ノイズ除去](rust/denoise/README.md)を「編集 → ディテール」に追加しました。写真ごとにノイズの強さを、細かい粒から大きな色むらまで分けて測って除去し、アプリ、ブラウザ版、Android 単体のすべてで使えます。AI ノイズ除去は、AI の結果を手がかりにこの方式で元の写真から細部を取り出す組み合わせに変わり、塗り絵のような仕上がりになりにくくなりました。Android 単体では、写真を開くとき、スライダーを離したとき、元に戻すときの待ち時間を 3 分の 1 ほどに減らしました。1.12 では、RAW の AI ノイズ除去に、Lumen 用に学習した[専用モデル](SEMANTIC.md#raw-専用のノイズ除去)を使うようにしました。色を組み立てる前のセンサーの値からノイズを取り除くので、葉や布の細かい模様が残り、処理の後も白とびの復元と色温度の調整がそのまま使えます。小さいモデルを入れた Android 単体でも動きます。白い壁や空が広く写った写真で、ノイズ除去がほとんど効かない問題も直しました。1.13 では、レイヤーに「フィルター・色調補正」を加え、レベル補正、トーンカーブ、2 階調化、各種のぼかし、変形、絵画調、スケッチ、映像風など 140 種類を、後から設定を変えられる形で重ねられるようにしました。レイヤーのグループとクリッピング、ドロップシャドウや境界線などのレイヤー効果、明るさで重なり方を決めるブレンド条件、描画モード 27 種類、選択ツール 5 種類（楕円形・多角形・マグネット・色域指定・焦点領域）も加わりました。「編集」には、パラメトリックカーブ、写真やヒストグラムを直接ドラッグする調整、カメラキャリブレーション、フリンジ除去、傾きと遠近の自動補正とガイド補正を追加し、アプリ版ではスライダーの数値を直接入力できます。1.14 では、レイヤーに「文字」「図形とペン」「描画と修復」「ゆがみと変形」「切り抜きのコピー」を加えました。文字は内容、書体、縦書き、ワープを後から変えられ、描画と修復ではブラシ、消しゴム、グラデーション、スポット修復、コピースタンプ、パッチ、内容に応じた塗りつぶし、赤目修正、覆い焼きと焼き込みなど 24 種類の道具を、元の写真を変えずに使えます。ゆがみ、顔の調整、パペットワープ、遠近法ワープ、自由変形、2 枚の写真の自動整列、遠近法の切り抜き、人や建物の形を保った拡大・縮小、余白を写真の模様で埋めるキャンバスサイズ、レイヤーカンプ、選択範囲の保存、注釈と計測も加わりました。

「編集」で露出、トーンカーブ、マスクを調整し、「カラー」で直列・並列・レイヤーのノードを組み合わせます。編集の各段階とノード間の色計算は 32 ビット浮動小数点で行い、8 ビットの表示と JPEG・WebP にはディザリングをかけます。書き出しは 8 ビット、16 ビット、32 ビット浮動小数点 TIFF から選べます。個別の設定を元に戻すには、項目名、数値、スライダーをダブルクリックまたはダブルタップします。

ここで配布するのはソースコードです。実行ファイル、インストーラー、写真、学習済みの重み、フォント本体、署名鍵、接続情報は含みません。ビルドと初回起動に必要なものを以下に示します。

## デスクトップ版の準備

[Rust stable](https://www.rust-lang.org/tools/install) の Cargo と rustup を使います（1.98 以降。古い場合は `rustup update stable`）。コマンドはリポジトリのルートで実行します。

1. LightCraft 0.22.0 の現像エンジンは、Cargo が [公式リポジトリのタグ v0.22.0](https://github.com/storytold/lightcraft/tree/v0.22.0) からソースを取得してライブラリとして組み込みます（`Cargo.lock` で固定）。別途 CLI を配置する必要はありません。

2. メーター用の WebAssembly を生成します。Windows の `build.ps1` は 2 行目も実行します。

   ```sh
   rustup target add wasm32-unknown-unknown
   rustc --edition=2024 --crate-type=cdylib -O -C strip=symbols --target wasm32-unknown-unknown rust/meters/lib.rs -o static/meters.wasm
   ```

3. サンプル写真なしでも起動できます。ローカルの写真を追加するか、アプリ内で Immich の接続先と API キーを設定してください。サンプル表示を試す場合は、使用する権利のある画像を `samples/00_example.jpg` などの名前で配置できます。リポジトリには登録しないでください。

### 任意の追加機能

- [AI の実行ライブラリとモデル](SEMANTIC.md) を用意すると、ノイズ除去、削除、被写体や深度のマスクを利用できます。変換用の Python スクリプトは任意です。
- レンズ補正用の [Lensfun XML](https://github.com/lensfun/lensfun/tree/43f9e001ab66c4fcdd4f400463f13b72f94b2288/data/db) は `native/lensfun/` に配置します。個別のデータの出典と [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/) の条件を確認してください。
- [BIZ UDPGothic](https://github.com/google/fonts/tree/main/ofl/bizudpgothic) を使う場合は `BIZUDPGothic-Regular.ttf` と `BIZUDPGothic-Bold.ttf` を `static/` に配置します。ファイルがない場合はフォールバックフォントを使用します。

## Windows x64

Visual Studio Build Tools の C++ ビルドツールと Windows SDK が必要です。Windows 版のアイコンは `static/logo.svg` から `packaging/Lumen.ico` を生成します。以下は [ImageMagick](https://imagemagick.org/) を使う例です。

```powershell
magick -background none -density 600 static/logo.svg -define icon:auto-resize=256,128,64,48,32,16 packaging/Lumen.ico
.\build.ps1
.\Lumen.exe
```

`packaging/windows.ps1` は、配布用に別途そろえたランタイム、AI ファイル、レンズデータ、ライセンス文書を検査して NSIS インストーラーを生成します。出力用フォルダに個人の写真や設定ファイルを置かないでください。配布前に `samples/`、`native/`、`models/`、`static/` とルートの文書を確認してください。

## macOS

Apple Silicon と Intel の両方に対応しています。[Mac でビルドしてアプリを作成する手順](MACOS.md) を参照してください。

### デスクトップの画面（GPUI）

デスクトップの画面は [GPUI](https://crates.io/crates/gpui) で描いています。ライブラリ、グリッド、現像・カラー（ノード）・レイヤーとマスク・削除・切り抜き、ヒストグラムとスコープ、詳細フィルター、選別と比較表示、書き出し、読み込み、設定、ショートカット（? で一覧）まで使えます。編集内容はブラウザ版と共通です。

## Android

JDK 21、Android SDK 36、Build Tools 36.0.0、Gradle 9.1.0 を使用します。事前に上記の WebAssembly を生成してください。スマホ単体で現像するには、[android/engine/README.md](android/engine/README.md) の手順で Lumen と LightCraft を Android 用にビルドし、`android/engine/<ABI>/` に置きます。置かない場合の APK は PC 接続専用になります。AI モデルは Android 側には入れません。

1. [ZXing Core 3.5.4](https://central.sonatype.com/artifact/com.google.zxing/core/3.5.4) の JAR を `android/app/libs/core-3.5.4.jar` に配置します。SHA-256 は `71de5d89341b5fcf5dd89da7f44e84d825d0e084cdf3ec77c9abe26b0f0ceb13` です。
2. `ANDROID_HOME` と `JAVA_HOME` を設定し、`gradle -p android :app:assembleDebug` を実行します。デバッグ APK は `android/app/build/outputs/apk/debug/` に作成されます。Windows でのリリース用ビルドは `.\android\build.ps1 -Online -Test` です。署名鍵やパスワードは共有せず、別の安全な場所に保管してください。
3. スマホだけで使う場合は、アプリの「このスマホだけで使う」から Immich に接続します。PC と使う場合は、起動したデスクトップアプリの「Android と接続」で LAN または Tailscale のアドレスを選択し、スマートフォンで招待 QR コードを読み取ります。接続先には信頼できる自分のマシンを指定してください。

## テスト

```sh
cargo test --release --locked --manifest-path rust/engine/Cargo.toml --test grading
node --test tests/tone_curve.cjs
```

上記の JavaScript テストには Node.js が必要です。`tests/` の画面操作テストには別途 Playwright とテスト用のサンプル写真を用意してください。`--check`、`--desktop-check`、`build.ps1 -Test` などの配布物向け検査には、コマンドごとにサンプル写真と実行ライブラリ、AI モデルが必要な場合があります。

## ライセンスと出典

Lumen の独自コードには [Apache License 2.0](LICENSE) が適用されます。[NOTICE](NOTICE) も参照してください。第三者のソフトウェア、素材、データには個別の利用条件が適用されます。

- [Lucide](https://lucide.dev/) の `lucide-static 0.562.0` の一部を [SVG スプライト](static/icons.svg) にまとめています。[Lucide と Feather の表記・許諾](static/LUCIDE-LICENSE.txt) を同梱しています。
- [BIZ UDPGothic の OFL](static/OFL-BIZ.txt)、[ZXing のライセンスと NOTICE](android/licenses/)、[Rust 依存ライブラリの表記](RUST-LICENSES.txt) も参照してください。個別のビルド補助ツールの依存バージョンは各 `Cargo.lock` に記載しています。
- LightCraft は ArtCraft Team と LightCraft contributors による独立したプロジェクトです。外部の CLI、レンズデータ、モデル、実行ライブラリを追加して再配布するときは、取得した配布物のライセンス、著作権表示、NOTICE、変更記録を確認し、必要な文書を同梱してください。
