//! Workspaces: named window layouts shared by the browser and the native
//! app. The built-in ones are defined here so both show the same choices;
//! saved ones are kept in `workspaces.json`.
use super::*;

const MAX_SAVED: usize = 20;
const TOOLS: [&str; 8] = [
    "edit", "presets", "crop", "heal", "mask", "grade", "history", "info",
];
const SECTIONS: [&str; 11] = [
    "light", "color", "mixer", "point", "grading", "effects", "glow", "detail", "optics", "blur",
    "geometry",
];
const WIDTHS: [u64; 4] = [0, 270, 305, 355];

fn builtin() -> V {
    json!([
        {"name":"標準","builtin":true,"layout":{"library":true,"strip":true,"grid":false,"tool":"edit","sections":["light","color"],"width":0,"scope":false}},
        {"name":"選別","builtin":true,"layout":{"library":true,"strip":false,"grid":true,"tool":"edit","sections":["light"],"width":0,"scope":false}},
        {"name":"現像に集中","builtin":true,"layout":{"library":false,"strip":true,"grid":false,"tool":"edit","sections":["light","color","mixer","point"],"width":355,"scope":false}},
        {"name":"カラー","builtin":true,"layout":{"library":false,"strip":true,"grid":false,"tool":"grade","sections":["light"],"width":0,"scope":true}},
    ])
}

/// Only known fields of the right kind; anything else is refused.
pub(crate) fn valid_layout(v: &V) -> bool {
    v.as_object().is_some_and(|o| {
        o.iter().all(|(k, x)| match k.as_str() {
            "library" | "strip" | "grid" | "scope" => x.is_boolean(),
            "tool" => x.as_str().is_some_and(|t| TOOLS.contains(&t)),
            "width" => x.as_u64().is_some_and(|w| WIDTHS.contains(&w)),
            "sections" => x.as_array().is_some_and(|a| {
                a.len() <= SECTIONS.len()
                    && a.iter()
                        .all(|s| s.as_str().is_some_and(|s| SECTIONS.contains(&s)))
            }),
            _ => false,
        })
    })
}

impl Studio {
    fn saved_workspaces(&self) -> Vec<V> {
        fs::read(self.home.join("workspaces.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<V>(&b).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|w| !text(w, "name").is_empty() && valid_layout(&w["layout"]))
            .take(MAX_SAVED)
            .collect()
    }

    /// Lists the workspaces; with a body, first saves or deletes one by name.
    pub fn workspaces(&self, data: Option<&V>) -> Result<V> {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock();
        let mut saved = self.saved_workspaces();
        if let Some(d) = data {
            let name = text(d, "name").trim();
            ensure!(
                !name.is_empty() && name.chars().count() <= 40,
                "ワークスペース名を確認してください。"
            );
            ensure!(
                !builtin()
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|b| text(b, "name") == name),
                "標準のワークスペースは変更できません。別の名前で保存してください。"
            );
            saved.retain(|w| text(w, "name") != name);
            if d["delete"] != true {
                ensure!(valid_layout(&d["layout"]), "無効な形式です。");
                ensure!(
                    saved.len() < MAX_SAVED,
                    "ワークスペースは {MAX_SAVED} 件まで保存できます。"
                );
                saved.push(json!({"name": name, "layout": d["layout"]}));
            }
            let mut tmp = tempfile::NamedTempFile::new_in(&self.home)?;
            std::io::Write::write_all(&mut tmp, &serde_json::to_vec(&saved)?)?;
            tmp.persist(self.home.join("workspaces.json"))?;
        }
        let mut all = builtin().as_array().cloned().unwrap_or_default();
        all.extend(saved);
        Ok(V::Array(all))
    }
}

#[cfg(test)]
mod tests {
    use super::valid_layout;
    use serde_json::json;

    #[test]
    fn layouts_are_checked() {
        assert!(valid_layout(&json!({"library":true,"tool":"grade","sections":["point"],"width":355})));
        assert!(!valid_layout(&json!({"tool":"paint"})));
        assert!(!valid_layout(&json!({"width":300})));
        assert!(!valid_layout(&json!({"sections":["x"]})));
        assert!(!valid_layout(&json!({"other":1})));
        assert!(!valid_layout(&json!([])));
    }
}
