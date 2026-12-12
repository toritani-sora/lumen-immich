#![cfg_attr(
    all(windows, feature = "background", not(test)),
    windows_subsystem = "windows"
)]
use anyhow::{ensure, Context, Result};
use lumen_immich::{load_config, ImmichClient};
use std::{env, path::PathBuf};
use zeroize::Zeroizing;
fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = args
        .next()
        .context("choose list, backup, check, database, sidecars, status, incremental or daily")?;
    let root = PathBuf::from(args.next().context("choose a local backup directory")?);
    if mode == "export-db" {
        let target = PathBuf::from(args.next().context("Choose a new .sql.gz output file")?);
        ensure!(args.next().is_none());
        return lumen_immich::backup::export_database(&root, &target);
    }
    ensure!(args.next().is_none() && root.is_absolute() && root.is_dir() && !root.is_symlink());
    let mode = mode.to_str().context("invalid mode")?;
    let result = (|| -> Result<()> {
        let home =
            PathBuf::from(env::var_os("LOCALAPPDATA").context("Windows user profile required")?)
                .join("LumenStudio");
        let (url, key) =
            load_config(&home.join("connection.dat"))?.context("Set up Immich in Lumen")?;
        let client = ImmichClient::new(&url, &Zeroizing::new(key))?;
        client.backup_run(&root, mode)
    })();
    if matches!(mode, "daily" | "incremental") {
        let now = chrono::Local::now().format("%Y%m%d-%H%M%S-%f").to_string();
        let state = if result.is_ok() { "ok" } else { "error" };
        let _ = write_state(&root, &result);
        if let Ok(mut f) =
            std::fs::File::create_new(root.join("reports").join(format!("{now}.{state}.txt")))
        {
            use std::io::Write;
            let _ = writeln!(f, "{now} {state}");
            if let Err(e) = &result {
                let _ = writeln!(f, "{e}");
            }
        }
    }
    result
}

fn write_state(root: &std::path::Path, result: &Result<()>) -> Result<()> {
    use std::io::Write;
    const HEADER: &str = "Lumen / Immich バックアップ記録";
    let dest = root.join("最新の結果.txt");
    if dest.try_exists()? {
        ensure!(
            std::fs::symlink_metadata(&dest)?.is_file()
                && std::fs::read_to_string(&dest)?.starts_with(HEADER)
        );
    }
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    writeln!(
        tmp,
        "{HEADER}\r\n{}\r\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S %:z")
    )?;
    match result {
       Ok(())=>writeln!(tmp,"正常に完了しました。\r\n原本は「原本を探す.html」から検索できます。")?,
       Err(e)=>writeln!(tmp,"確認が必要です。\r\n{e}\r\n\r\nImmich の管理画面で整合性とデータベースのバックアップを確認してください。\r\n接続や認証のエラーは Lumen の接続設定も確認してください。")?
    }
    writeln!(tmp,"\r\n検査の詳細は reports、原本の一覧と実行結果は catalog にあります。\r\n次の実行予定を過ぎてもこの日付が古い場合は、タスク スケジューラの Lumen-Immich-Backup を確認してください。")?;
    tmp.as_file().sync_all()?;
    tmp.persist(dest)?;
    Ok(())
}
