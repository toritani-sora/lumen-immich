# セキュリティポリシー

## サポートしているバージョン

セキュリティ上の修正は、最新のリリースにだけ入れます。古いバージョンには修正を戻しません。最新のリリースは [Releases](https://github.com/toritani-sora/lumen-immich/releases/latest) で確認できます。

| バージョン | 修正の対象 |
|---|---|
| 1.6.x（最新） | はい |
| 1.5.x 以前 | いいえ |

## 脆弱性の報告方法

脆弱性らしきものを見つけたら、**公開の Issue には書かず**、GitHub の非公開の報告機能を使ってください。

1. このリポジトリの「Security」タブを開きます。
2. 「Report a vulnerability」を押します。
3. 影響、再現手順、対象のバージョンと OS を書いて送信します。

[ここから直接開くこともできます](https://github.com/toritani-sora/lumen-immich/security/advisories/new)。報告はメンテナーだけに届きます。

報告に書いてはいけないもの:

- Immich の API キー、パスワード、ペアリングの QR コードや招待コード
- 署名鍵、アクセストークン
- 自宅サーバーの IP アドレス、ホスト名、フォルダーのパス（診断ファイルには含まれることがあります。伏せてから貼ってください）
- 他人が写っている写真、位置情報つきの写真

再現に写真が必要な場合は、権利と許可のあるサンプル画像を使ってください。

### 対象になるもの

- Lumen 本体（デスクトップ版、Android 版）
- Immich への接続、API キーや接続情報の保存と扱い
- デスクトップ版と Android 版のペアリングと、その通信
- 配布物のビルド手順とインストーラー

次のものは、各プロジェクトに直接報告してください。

- Immich、LightCraft、GPUI、ONNX Runtime などの依存ライブラリや外部ソフトウェア自体の脆弱性
- GitHub、Android、Windows、macOS の脆弱性

Lumen がそれらを不適切に使っていて問題になる場合は、こちらに報告してください。

## 対応について

Lumen は個人で開発しています。報告には確認でき次第返信しますが、返信や修正の時期は約束できません。確認できた脆弱性は、修正版をリリースしたあとに、必要に応じて報告者の希望を聞いたうえで公開します。報告者の名前は、希望がなければ載せません。

## Reporting a vulnerability (English)

Please do not open a public issue for a security problem. Use **Security → Report a vulnerability** in this repository (<https://github.com/toritani-sora/lumen-immich/security/advisories/new>) and include the affected version, your OS, the impact and the steps to reproduce. Never include Immich API keys, passwords, pairing codes, signing keys, or server addresses and paths. Only the latest release (currently 1.6.x) receives security fixes. Lumen is maintained by one person, so replies are best-effort and no response time is guaranteed.
