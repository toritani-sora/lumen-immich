//! My colours: UI colour sets the user names and saves. Like workspaces they
//! are kept by the server (`palettes.json`), so the browser and the native
//! app offer the same ones.
use super::*;

const MAX_SAVED: usize = 40;
/// The colour fields of `static/themes.json`.
const FIELDS: [&str; 8] = [
    "panel", "strip", "edge", "line", "ink", "dim", "accent", "primary",
];

/// Exactly the eight fields, each as `#rrggbb`.
pub(crate) fn valid_colors(v: &V) -> bool {
    v.as_object().is_some_and(|o| {
        o.len() == FIELDS.len()
            && FIELDS.iter().all(|f| {
                o.get(*f).and_then(V::as_str).is_some_and(|c| {
                    c.len() == 7
                        && c.starts_with('#')
                        && c[1..].chars().all(|h| h.is_ascii_hexdigit())
                })
            })
    })
}

impl Studio {
    fn saved_palettes(&self) -> Vec<V> {
        fs::read(self.home.join("palettes.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<V>(&b).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| !text(p, "name").is_empty() && valid_colors(&p["colors"]))
            .take(MAX_SAVED)
            .collect()
    }

    /// Lists my colours; with a body, first saves (or replaces) or deletes one
    /// by name.
    pub fn palettes(&self, data: Option<&V>) -> Result<V> {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock();
        let mut saved = self.saved_palettes();
        if let Some(d) = data {
            let name = text(d, "name").trim();
            ensure!(
                !name.is_empty() && name.chars().count() <= 40,
                "名前を 1〜40 文字で入力してください。"
            );
            let at = saved.iter().position(|p| text(p, "name") == name);
            if d["delete"] == true {
                if let Some(i) = at {
                    saved.remove(i);
                }
            } else {
                ensure!(valid_colors(&d["colors"]), "色の形式が正しくありません。");
                let colors: serde_json::Map<String, V> = FIELDS
                    .iter()
                    .map(|f| (f.to_string(), json!(text(&d["colors"], f).to_lowercase())))
                    .collect();
                let entry = json!({"name": name, "colors": colors});
                match at {
                    Some(i) => saved[i] = entry,
                    None => {
                        ensure!(
                            saved.len() < MAX_SAVED,
                            "マイカラーは {MAX_SAVED} 件まで保存できます。"
                        );
                        saved.push(entry)
                    }
                }
            }
            let mut tmp = tempfile::NamedTempFile::new_in(&self.home)?;
            std::io::Write::write_all(&mut tmp, &serde_json::to_vec(&saved)?)?;
            tmp.persist(self.home.join("palettes.json"))?;
        }
        Ok(V::Array(saved))
    }
}

#[cfg(test)]
mod tests {
    use super::valid_colors;
    use serde_json::json;

    #[test]
    fn colors_are_checked() {
        let ok = json!({"panel":"#282828","strip":"#222222","edge":"#121212","line":"#414141",
            "ink":"#eeeeee","dim":"#adadad","accent":"#75BDFF","primary":"#1678df"});
        assert!(valid_colors(&ok));
        let mut short = ok.clone();
        short.as_object_mut().unwrap().remove("dim");
        assert!(!valid_colors(&short));
        let mut extra = ok.clone();
        extra["x"] = json!("#000000");
        assert!(!valid_colors(&extra));
        let mut bad = ok.clone();
        bad["ink"] = json!("red");
        assert!(!valid_colors(&bad));
        bad["ink"] = json!("#12345g");
        assert!(!valid_colors(&bad));
    }
}
