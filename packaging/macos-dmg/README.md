# Lumen の macOS インストールディスク

Windows 上でも作成できる Rust 製のビルド補助ツールです。展開済みの署名済みアプリを指定すると、読み取り専用の HFS+ ディスクイメージ（UDRO）を作成します。アプリの内容や署名は書き換えません。

## パッケージの作成

1. Lumen のプロジェクトルートで、先に `packaging/macos.py` のステージング、署名と整合性検査を完了します。
2. 以下の PowerShell で署名後のフォルダを指定します。作業用に出力ファイルの約2倍の空き容量が必要です。既存ファイルがある場合は異なる出力先を指定してください。

```powershell
. .\build-env.ps1
$env:CARGO_TARGET_DIR = Join-Path (Resolve-Path .build) 'dmg131'
cargo run --locked --release --manifest-path packaging\macos-dmg\Cargo.toml -- .build\mac131\signed\Lumen.app ..\Lumen-macOS-Universal.dmg
```

ディスクには `Lumen.app`、`/Applications` へのシンボリックリンク、利用者向けの日本語ガイドが入ります。作成したイメージを読み直し、全ファイルの SHA-256、各項目のアクセス権、リンク先を検査します。失敗した場合は出力先を変更しません。

## Mac で動作を確かめる

Finder で DMG を開き、Lumen を Applications にドラッグしてからディスクを取り出します。初めて起動する前に、必要に応じてターミナルで下記を実行できます。既存のアプリを残す場合は先に別の名前に変更してください。

```sh
hdiutil verify "$HOME/Downloads/Lumen-macOS-Universal.dmg"
codesign --verify --deep --strict /Applications/Lumen.app
```

アプリはアドホック署名です。ディスクには Developer ID 署名、Apple の公証を適用していません。システムの設定によっては、起動に制限が出ます。
