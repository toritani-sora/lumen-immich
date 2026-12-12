use super::*;
const MARK: &str = "<!-- Lumen local backup browser, generated locally v1 -->";
const SEED: &str = r#"<script id="seed" type="application/json">[]</script>"#;

/// Render only the compact fields used offline. The page contains no server addresses or keys.
fn render(rows: &[Value]) -> Result<String> {
    let mut data = Vec::with_capacity(rows.len());
    for v in rows {
        let name = original_name(v)?;
        ensure!(v["local"] == format!("originals/{}/{name}", &name[..2]));
        data.push(
            json!({"originalFileName":v["originalFileName"],"fileCreatedAt":v["fileCreatedAt"],
     "type":v["type"],"id":v["id"],"bytes":v["bytes"],"local":v["local"]}),
        );
    }
    let template = include_str!("index.html");
    ensure!(
        template.matches(SEED).count() == 1,
        "Invalid backup viewer template"
    );
    let json = serde_json::to_string(&data)?
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    let html = template.replacen(SEED, &SEED.replace("[]", &json), 1);
    Ok(format!("{html}\n{MARK}\n"))
}
pub(super) fn refresh(root: &Path, rows: &[Value]) -> Result<()> {
    let dest = root.join("原本を探す.html");
    let bytes = render(rows)?;
    if dest.try_exists()? {
        let meta = fs::symlink_metadata(&dest)?;
        ensure!(meta.is_file() && daily::regular(&meta));
        let old = fs::read_to_string(&dest)?;
        ensure!(
            old.trim_end().ends_with(MARK),
            "Refusing to replace another file"
        );
        if old == bytes {
            return Ok(());
        }
        let mut tmp = NamedTempFile::new_in(root)?;
        tmp.write_all(bytes.as_bytes())?;
        tmp.as_file().sync_all()?;
        tmp.persist(dest)?;
        return Ok(());
    }
    save_new(&dest, bytes.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escapes_metadata_and_restricts_links() -> Result<()> {
        let checksum = STANDARD.encode([0u8; 20]);
        let mut row = json!({"checksum":checksum,"originalFileName":"</script><b>bad</b>.nef","local":format!("originals/00/{}.nef","0".repeat(40))});
        let page = render(&[row.clone()])?;
        ensure!(!page.contains("</script><b>bad") && page.contains("\\u003c/script\\u003e"));
        row["local"] = json!("file:///C:/invalid.nef");
        ensure!(render(&[row]).is_err());
        Ok(())
    }
}
