# RAW 専用のノイズ除去モデルの学習

現像する前のセンサーの値（ベイヤー配列）からノイズを取り除き、同時にデモザイクするネットワークを学習します。まだアプリには組み込んでいません。

| ファイル | 役割 |
| --- | --- |
| `prepare.py` | 低感度の RAW から、学習に使う小片を切り出します。元の写真は読むだけです |
| `noise.py` | きれいな小片に、センサーのノイズ（光子、読み出し、行、ホットピクセル、量子化）を加えます |
| `model.py` | ネットワークです。LightCraft の実行機能が扱える層だけを使います |
| `train.py` | 学習します。中断したところから再開できます |
| `export.py` | ONNX と `denoise-model.json` に書き出します |

```sh
python prepare.py data --name own --photos 写真のフォルダ --camera ILCE-7M4
python train.py data run
python export.py run/last.pt model
```

必要なものは PyTorch 2.4 以降（CUDA）、NumPy、Pillow、rawpy、onnx です。切り出した小片には元の写真の内容が含まれるため、公開しないでください。学習中に `run/pause` というファイルを作ると、消すまで GPU を使わずに待ちます。
