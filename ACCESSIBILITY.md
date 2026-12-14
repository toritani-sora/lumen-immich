# アクセシビリティ

Lumen は写真の現像アプリで、画像を見ながらスライダーやカーブ、マスクを操作する画面が中心です。誰もが使えるようにすることを目標にしていますが、現時点で十分に対応できていない部分があります。このページには、確認できていることと、できていないことを分けて書きます。確認していないことは「対応している」とは書きません。

## 対象

- Windows と macOS のデスクトップ版（ネイティブ画面）
- Android 版
- ブラウザで開く画面（デスクトップ版を起動したときに使える予備の画面）

どの画面についても、特定の基準（WCAG など）への適合を評価した結果はありません。

## 現在できること

- **キーボード操作**（デスクトップ版）: 主な操作にショートカットがあります。
  - 画像の移動: 矢印キー
  - 表示の切り替え: `G`（一覧）、`D` または `Enter`（現像）、`P`（ライブラリの表示・非表示）、`Space`（拡大）、`F11`（全画面）
  - 評価とフラグ: `0`〜`9`、`Z` `X` `U`
  - 編集前後の比較: `\` または `Y`
  - 元に戻す・やり直し: `Ctrl+Z`、`Ctrl+Y`（macOS は `Cmd`）
  - 設定のコピー・貼り付け: `Ctrl+Shift+C`、`Ctrl+Shift+V`
  - 書き出し: `Ctrl+Shift+E`
- **スライダー**: 数値を直接入力できます。`Shift` を押しながらドラッグすると細かく調整できます。ダブルクリックで元の値に戻ります。
- **フォント**: 日本語の表示に、ユニバーサルデザインのフォント（BIZ UDPGothic）を使っています。フォントがない環境では代わりのフォントで表示します。
- **ズーム**: 画像は表示全体と 100% を切り替えられます。

## 既知の制限

- **スクリーンリーダー**: デスクトップ版のネイティブ画面は、OS のアクセシビリティ機能（Windows のナレーター、NVDA、macOS の VoiceOver など）に画面の内容を伝えていません。現時点では使えないものとして扱ってください。Android 版とブラウザの画面については、スクリーンリーダーでの動作を確認していません。
- **マウスやタッチでしか操作しにくい部分**: トーンカーブ、色相環、切り抜きの枠、マスクの描画は、ポインターの操作が前提です。キーボードだけで同じ操作をする方法は用意していません。
- **配色**: 暗い配色だけで、明るい配色や高コントラストの設定はありません。OS の設定に合わせた切り替えもできません。
- **色による表示**: ヒストグラム、カラーラベル、フラグなど、色に頼る表示があります。色覚の特性がある方や、見えにくい方が判別できるかどうかは、十分に確認していません。
- **文字の大きさ**: 画面全体の拡大率を変える設定はありません。
- **言語**: 画面は日本語です。

## 今後

優先して取り組みたいのは、デスクトップ版のスクリーンリーダー対応、キーボードだけでのスライダー操作、明るい配色と高コントラストの配色です。時期は約束できません。

## 困ったとき、ご意見

使いにくい点や、操作できなかった点は、[Issue](https://github.com/toritani-sora/lumen-immich/issues/new/choose) に、題名の先頭に「[アクセシビリティ]」と付けて書いてください。使っている OS、支援技術（ある場合）、操作しようとしたことを書いていただけると、再現しやすくなります。

---

# Accessibility (English summary)

Lumen is a photo development app whose main screens are visual and pointer-driven. This page lists what has been checked and what has not, and does not claim conformance to WCAG or any other standard.

**Works today:** many keyboard shortcuts on the desktop app (navigation, view switching, ratings and flags, undo/redo, copy/paste of settings, export), numeric entry and fine adjustment (Shift) for sliders, double-click to reset a value, and a Universal Design Japanese font (BIZ UDPGothic).

**Known limitations:** the native desktop UI does not currently expose its contents to operating-system screen readers (Narrator, NVDA, VoiceOver); behaviour of the Android app and the browser view with screen readers has not been verified; the tone curve, color wheel, crop frame and mask drawing need a pointer; there is only a dark color scheme, with no light or high-contrast mode; some information is conveyed by color alone; the interface is in Japanese only.

To report a barrier, open an [issue](https://github.com/toritani-sora/lumen-immich/issues/new/choose) and start the title with "[Accessibility]".
