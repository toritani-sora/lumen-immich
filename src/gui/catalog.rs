//! `static/effects.json` for the panels: the effects, blend modes and layer
//! styles with their controls, the same file that the engine and the browser
//! read. Parsed once and kept, so names and keys live as long as the app.
use serde_json::Value as V;
use std::sync::LazyLock;

type Pair = (&'static str, &'static str);

pub(super) enum Param {
    Slider {
        key: &'static str,
        name: &'static str,
        range: (f32, f32, f32),
        /// One default per page, or a single one.
        def: Vec<f32>,
    },
    Choice {
        key: &'static str,
        name: &'static str,
        items: Vec<Pair>,
        def: &'static str,
    },
    Color {
        key: &'static str,
        name: &'static str,
        def: &'static str,
    },
    Flag {
        key: &'static str,
        name: &'static str,
        def: bool,
    },
    /// Another photo of the library, stored under `asset`.
    Photo { name: &'static str },
}

pub(super) struct Entry {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// Pages of the same controls, each with its own key prefix.
    pub pages: Vec<Pair>,
    pub params: Vec<Param>,
    pub common: Vec<Param>,
    /// Its centre (`x`, `y`) can be placed on the photo.
    pub point: bool,
}

pub(super) struct Group {
    pub id: &'static str,
    pub name: &'static str,
    /// The key that remembers whether the group is open.
    pub fold: &'static str,
}

pub(super) struct Catalog {
    pub blends: Vec<Pair>,
    pub groups: Vec<Group>,
    pub effects: Vec<Entry>,
    pub styles: Vec<Entry>,
}

fn list(v: &'static V) -> &'static [V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn word(v: &'static V) -> &'static str {
    v.as_str().unwrap_or_default()
}
fn pairs(v: &'static V) -> Vec<Pair> {
    list(v).iter().map(|p| (word(&p[0]), word(&p[1]))).collect()
}

fn param(v: &'static V) -> Param {
    let n = |v: &V| v.as_f64().unwrap_or(0.) as f32;
    if v.is_array() {
        return Param::Slider {
            key: word(&v[0]),
            name: word(&v[1]),
            range: (n(&v[2]), n(&v[3]), n(&v[4])),
            def: match &v[5] {
                V::Array(a) => a.iter().map(n).collect(),
                one => vec![n(one)],
            },
        };
    }
    let (key, name) = (word(&v["key"]), word(&v["name"]));
    if v["choices"].is_array() {
        Param::Choice {
            key,
            name,
            items: pairs(&v["choices"]),
            def: word(&v["def"]),
        }
    } else if v["color"].is_string() {
        Param::Color {
            key,
            name,
            def: word(&v["color"]),
        }
    } else if v["photo"] == true {
        Param::Photo { name }
    } else {
        Param::Flag {
            key,
            name,
            def: v["flag"] == true,
        }
    }
}

fn entry(v: &'static V) -> Entry {
    Entry {
        id: word(&v["id"]),
        name: word(&v["name"]),
        group: word(&v["group"]),
        pages: pairs(&v["pages"]),
        params: list(&v["params"]).iter().map(param).collect(),
        common: list(&v["common"]).iter().map(param).collect(),
        point: v["point"] == true,
    }
}

pub(super) static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let v: &'static V = Box::leak(Box::new(
        serde_json::from_str(lumen_engine::EFFECT_CATALOG).unwrap_or_default(),
    ));
    Catalog {
        blends: pairs(&v["blends"]),
        groups: list(&v["groups"])
            .iter()
            .map(|g| Group {
                id: word(&g[0]),
                name: word(&g[1]),
                fold: Box::leak(format!("fx-{}", word(&g[0])).into_boxed_str()),
            })
            .collect(),
        effects: list(&v["effects"]).iter().map(entry).collect(),
        styles: list(&v["styles"]).iter().map(entry).collect(),
    }
});

pub(super) fn effect(id: &str) -> Option<&'static Entry> {
    CATALOG.effects.iter().find(|e| e.id == id)
}

impl Entry {
    pub fn wants_photo(&self) -> bool {
        self.params.iter().any(|p| matches!(p, Param::Photo { .. }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_file_is_read() {
        let v: V = serde_json::from_str(lumen_engine::EFFECT_CATALOG).unwrap();
        let count = |k: &str| v[k].as_array().unwrap().len();
        assert_eq!(CATALOG.effects.len(), count("effects"));
        assert_eq!(CATALOG.styles.len(), count("styles"));
        assert_eq!(CATALOG.blends.len(), lumen_engine::blends().len());
        for e in CATALOG.effects.iter().chain(&CATALOG.styles) {
            assert!(!e.name.is_empty(), "{}", e.id);
            for p in e.params.iter().chain(&e.common) {
                match p {
                    Param::Slider {
                        key, range, def, ..
                    } => {
                        assert!(range.0 < range.1 && range.2 > 0., "{} {key}", e.id);
                        assert!(
                            def.len() == 1 || def.len() == e.pages.len(),
                            "{} {key}",
                            e.id
                        );
                    }
                    Param::Choice {
                        items, def, key, ..
                    } => {
                        assert!(items.iter().any(|i| i.0 == *def), "{} {key}", e.id)
                    }
                    Param::Color { def, key, .. } => {
                        assert!(
                            super::super::theme::parse_hex(def).is_some(),
                            "{} {key}",
                            e.id
                        )
                    }
                    _ => {}
                }
            }
        }
        for e in &CATALOG.effects {
            assert!(CATALOG.groups.iter().any(|g| g.id == e.group), "{}", e.id);
        }
    }
}
