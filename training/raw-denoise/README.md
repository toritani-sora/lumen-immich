# RAW 専用のノイズ除去モデルの学習

現像する前のセンサーの値（ベイヤー配列）からノイズを取り除き、同時にデモザイクするネットワークを学習します。アプリは、書き出した 2 つのファイルを `models/`（Android 用は `models/phone/`）から読み込みます。

| ファイル | 役割 |
| --- | --- |
| `prepare.py` | RAW から学習に使う小片を切り出します。元の写真は読むだけです |
| `noise.py` | きれいな小片にセンサーのノイズ（光子、読み出し、行、ホットピクセル、量子化）を加えます。高感度の小片からは、学習用の 2 枚を作ります |
| `model.py` | ネットワークです。LightCraft の実行機能が扱える層だけを使います |
| `train.py` | 学習します。中断したところから再開できます |
| `export.py` | ONNX と `denoise-model.json` に書き出します。計算結果を変えずに、LightCraft が GPU でも動かせる形に直します |
| `pairs.py`、`score.py` | 低感度の RAW にノイズを加えた、正解つきの試験写真（DNG）を作り、Lumen で現像した結果を採点します |

```sh
python prepare.py data --name own --photos 写真のフォルダ --camera ILCE-7M4
python prepare.py data --noisy --name high --photos 写真のフォルダ --camera ILCE-7M4
python train.py data run
python export.py run/last.pt model
```

Android 用の小さいモデルは `--width 24` で学習します。

## 写真の使い方

- **低感度の写真**（ISO 400 以下）は、正解の画像として使います。計算で作ったノイズを加え、元に戻すことを学ばせます。
- **高感度の写真**（ISO 3200 以上、`--noisy`）には正解がありません。そこで、[Recorrupted-to-Recorrupted](https://openaccess.thecvf.com/content/CVPR2021/html/Pang_Recorrupted-to-Recorrupted_Unsupervised_Deep_Learning_for_Image_Denoising_CVPR_2021_paper.html) の方法で、1 枚の写真から、誤差が互いに無関係な 2 枚を作ります。1 枚目を入力し、結果を 2 枚目と比べます。ノイズは予測できないので、ネットワークは写っているものだけを残すように学びます。実際のカメラのノイズと、暗い場所の被写体を学べます。
- 2 枚を作るには、ノイズの強さを正しく知る必要があります。`prepare.py` は写真ごとに測り、同じカメラの全部の写真からまとめます。
- 3 秒を超える露光の写真は使いません。ソニーのカメラは長秒露光のときに隣の値と混ぜて点状のノイズを抑えるため、ノイズが画素ごとに独立でなくなります。
- まわりの値から大きく外れた孤立した点は、この方法では「写っているもの」と区別できません。学習では数えず、計算で作った点状のノイズから消し方を学ばせます。

`log.csv` の最後の列は、学習に使っていない高感度の写真に残ったノイズの割合です（1 で処理なし、0 で完全）。正解の画像がなくても測れます。

必要なものは PyTorch 2.4 以降（CUDA）、NumPy、Pillow、rawpy、onnx です。切り出した小片には元の写真の内容が含まれるため、公開しないでください。学習中に `run/pause` というファイルを作ると、消すまで GPU を使わずに待ちます。
