# AI 機能の追加

写真の AI 処理はデスクトップ側で実行します。ただし RAW 専用のノイズ除去だけは、Android 単体でも動きます。ソースには変換用コードと出典・ライセンス文書を収録しています。推論ランタイムおよび学習済みファイルはそれぞれの配布元から別途取得してください。個々の利用条件を確認した上で、信頼できる配布元のファイルだけを使ってください。

## 推論ランタイム

- Windows x64 では [ONNX Runtime DirectML 1.23.0](https://pypi.org/project/onnxruntime-directml/1.23.0/) の Windows x64 wheel から `onnxruntime.dll` と `onnxruntime_providers_shared.dll` を、[Microsoft DirectML 1.15.4](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4) から x64 用 `DirectML.dll` を取り出し、`native/` に置きます。
- macOS では [ONNX Runtime 1.23.2](https://github.com/microsoft/onnxruntime/releases/tag/v1.23.2) の OS X Universal 版にある `libonnxruntime.1.23.2.dylib` 本体を `native/libonnxruntime.dylib` に置きます。アプリをパッケージ化するときは [Mac 版の手順](MACOS.md) に従います。

## モデル

下表のファイル名で `models/` に置きます。[Rust 側の SHA-256](rust/ai/src/lib.rs) が一致するファイルを使用してください。モデルの形状やファイル内容が異なる場合、該当の AI 機能を使用できません。

| 機能 | 配置するファイル | 準備と出典 |
|---|---|---|
| ノイズ除去 | `NAFNet-SIDD-64.onnx` | [MEGVII NAFNet](https://github.com/megvii-research/NAFNet) の [LibreYOLO 配布版](https://huggingface.co/LibreYOLO/LibreNAFNetl-restore-sidd/tree/98351e18aeb71db815ce07dfd8e583c95f0135cc) を 384 × 384 固定入力の FP32 グラフに変換します。[ライセンス](models/NAFNet-LICENSE)・[権利表示](models/NAFNet-NOTICE) |
| オブジェクトの削除 | `lama-512.onnx` | [Samsung Research の LaMa](https://github.com/advimman/lama) の [Carve 配布版](https://huggingface.co/Carve/LaMa-ONNX/tree/c3c0c9e468934d62e79c329e35d82dd09ff8c444) に対し、バッチ数を 1 に固定し、DirectML 向けに一部の行列演算を置き換えます。[ライセンス](models/LaMa-LICENSE)・[変更記録](models/LaMa-NOTICE) |
| 人物・空などの選択 | `upernet-tiny.onnx` | [OpenMMLab と Meta のモデル](https://huggingface.co/openmmlab/upernet-convnext-tiny/tree/876ffc56b819a829448f7e81e9f8606deef6fb65) を [srom5 が ONNX に変換した版](https://huggingface.co/srom5/upernet-convnext-tiny-ade20k-onnx/tree/816f06ba45c465de97342e5e5832d62d82fc4f38) から、大きな重みを FP16 保存し推論時に FP32 に戻します。[ライセンス](models/LICENSE-upernet.txt) |
| 被写体・背景 | `u2netp.onnx` | [U²-Net](https://github.com/xuebinqin/U-2-Net) の [rembg 配布ファイル](https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx) をそのまま使用します。[U²-Net](models/U2Net-LICENSE.txt)・[rembg](models/rembg-LICENSE.txt) |
| 深度範囲・ぼかし | `depth-small.onnx` と `model.onnx_data` | [Depth Anything V2 Small の ONNX 変換版](https://huggingface.co/onnx-community/depth-anything-v2-small-ONNX/tree/c3b67641fd837b2368757101311e5d21e511441e/onnx) の `model.onnx` を `depth-small.onnx` に改名します。重みは同じディレクトリに置きます。[ライセンス](models/DepthAnythingV2-LICENSE.txt) |

### RAW 専用のノイズ除去

RAW の「AI ノイズ除去」には、Lumen 用に学習したモデルを使います。色を組み立てる（デモザイクする）前のセンサーの値からノイズを取り除き、その結果を普通の RAW と同じように現像します。LightCraft が GPU か CPU で動かすので、ONNX Runtime は要りません。

量を 100 にしても、元のノイズの一部（ISO 6400 までは 8 %、ISO 25600 では 4 %）を細かい粒として残します。布や肌が塗り絵のようにのっぺり見えるのを防ぐためです。

| 使う場所 | 配置するファイル |
|---|---|
| Windows、macOS | `models/lumen-raw.onnx`、`models/denoise-model.json` |
| Android 単体（小さいモデル） | `models/phone/lumen-raw.onnx`、`models/phone/denoise-model.json` |

2 つのモデルは、[リリース](https://github.com/toritani-sora/lumen-immich/releases)の `Lumen-RAW-models` という ZIP に入っています。展開して `models/` に重ねてください。ライセンスは Lumen と同じです。[学習用のプログラム](training/raw-denoise/README.md)で自分で作ることもできます。ファイルがないときと、ベイヤー配列でないセンサーの RAW では、NAFNet と Lumen 方式の組み合わせを使います。

学習に使っていない低感度の RAW 7 枚に、計算で作ったノイズを加え、Lumen で現像して元の写真と比べた PSNR の平均です。大きいほど元に近くなります。

| 条件 | 処理前 | 1.11 の AI | RAW 専用モデル（量 100） |
|---|---|---|---|
| ISO 3200 相当 | 32.25 | 42.44 | **42.74** |
| ISO 12800 相当 | 25.53 | 39.13 | **40.78** |
| ISO 51200 相当 | 19.14 | 33.69 | **37.69** |

- 処理は写真ごとに 1 回だけです。3,300 万画素の写真を開いてから表示するまで、RTX 4070 Ti の PC で約 20 秒でした（うちモデルの計算は約 8 秒）。CPU だけの PC では、モデルの計算だけで 4 分近くかかります。結果は保存され、量の変更やほかの調整はすぐ反映されます。
- ノイズの少ない低感度の写真では、かけないほうが元に近くなります。
- ISO 12800 を超えるような写真のほぼ真っ黒な場所を大きく明るくすると、薄い色むらが見えることがあります。

最初の3種の変換は独立した Python 環境で行います。スクリプトは固定バージョンの入力データを取得し、SHA-256 を検査します。生成時に同名の出力ファイルを更新するため、空の作業環境で実行してください。

```sh
python -m pip install numpy onnx==1.23.2 torch
python models/build_nafnet.py
python models/build_lama.py
python models/build_upernet.py
```

バイナリを再配布する場合、ONNX Runtime、DirectML、各モデルの配布元が指定する権利表示や第三者のライセンス文書も別途確認してください。
