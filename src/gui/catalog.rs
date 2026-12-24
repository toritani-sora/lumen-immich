//! `static/effects.json` and `static/draw.json` for the panels: the effects,
//! blend modes and layer styles, and the text, shapes, tools and shapes of
//! bends, all with their controls. The same files that the engine and the
//! browser read. Parsed once and kept, so names and keys live as long as the
//! app.
use serde_json::{Value as V, json};
use std::sync::LazyLock;

pub(super) type Pair = (&'static str, &'static str);
/// Something to choose: its id, icon and name.
pub(super) type Tile = (&'static str, &'static str, &'static str);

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
    /// Shown while another choice of the same list has one of these values.
    When {
        key: &'static str,
        def: V,
        is: &'static [V],
        param: Box<Param>,
    },
}

impl Param {
    /// The control itself, with or without a condition.
    pub fn inner(&self) -> &Self {
        match self {
            Self::When { param, .. } => param.inner(),
            p => p,
        }
    }
    pub fn key(&self) -> &'static str {
        match self.inner() {
            Self::Slider { key, .. }
            | Self::Choice { key, .. }
            | Self::Color { key, .. }
            | Self::Flag { key, .. } => key,
            _ => "",
        }
    }
    /// What counts while nothing is stored.
    pub fn default(&self) -> V {
        match self.inner() {
            Self::Slider { def, .. } => {
                json!((f64::from(def.first().copied().unwrap_or(0.)) * 1e4).round() / 1e4)
            }
            Self::Choice { def, .. } | Self::Color { def, .. } => json!(def),
            Self::Flag { def, .. } => json!(def),
            _ => V::Null,
        }
    }
    /// Whether the control means anything with the values of `at`.
    pub fn shown(&self, at: &V) -> bool {
        let Self::When { key, def, is, .. } = self else {
            return true;
        };
        match &at[*key] {
            // An older fill with a second colour is a gradient.
            V::Null if *key == "type" && at["color2"].is_string() => is.contains(&json!("linear")),
            V::Null => is.contains(def),
            now => is.contains(now),
        }
    }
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

fn tiles(v: &'static V) -> Vec<Tile> {
    let one = |t: &'static V| (word(&t[0]), word(&t[1]), word(&t[2]));
    list(v).iter().map(one).collect()
}

/// A list of controls, some of which depend on another one.
fn params(v: &'static V) -> Vec<Param> {
    let all = list(v);
    all.iter()
        .map(|p| {
            let Some(when) = p["when"].as_array() else {
                return param(p);
            };
            let key = word(&when[0]);
            let other = all.iter().find(|q| q["key"] == key);
            Param::When {
                key,
                def: other.map_or(V::Null, |q| param(q).default()),
                is: &when[1..],
                param: Box::new(param(p)),
            }
        })
        .collect()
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
    if v["range"].is_array() {
        let r = &v["range"];
        Param::Slider {
            key,
            name,
            range: (n(&r[0]), n(&r[1]), n(&r[2])),
            def: vec![n(&v["def"])],
        }
    } else if v["choices"].is_array() || v["choices"] == "blends" {
        Param::Choice {
            key,
            name,
            items: if v["choices"].is_array() {
                pairs(&v["choices"])
            } else {
                CATALOG.blends.clone()
            },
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
        params: params(&v["params"]),
        common: params(&v["common"]),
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

/// A painting or repair tool.
pub(super) struct Brush {
    pub id: &'static str,
    pub icon: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    /// How it is used on the photo: stroke, line, area, patch, point, source.
    pub way: &'static str,
    pub note: &'static str,
    pub params: Vec<Param>,
    pub more: Vec<Param>,
    pub ink: Vec<Param>,
}

pub(super) struct Drawing {
    pub kinds: Vec<Tile>,
    pub ink: Vec<Param>,
    pub line: Vec<Param>,
    pub warp: Vec<Param>,
    pub text: Vec<Param>,
    pub shapes: Vec<Tile>,
    pub shape: Vec<Param>,
    pub radii: Vec<Param>,
    pub groups: Vec<Pair>,
    pub tools: Vec<Brush>,
    pub reshapes: Vec<Tile>,
    pub push: Vec<Tile>,
    pub push_params: Vec<Param>,
    pub face: Vec<(&'static str, Vec<Pair>)>,
    pub free: Vec<Param>,
    pub image: Vec<Param>,
    pub channels: Vec<Pair>,
    pub channel: Vec<Param>,
    pub scale: Vec<Param>,
    pub canvas: Vec<Param>,
    pub parts: Vec<Tile>,
    /// Colours to mark layers with, and their names.
    pub labels: Vec<Pair>,
    pub notes: Vec<Tile>,
}

pub(super) static DRAW: LazyLock<Drawing> = LazyLock::new(|| {
    let v: &'static V = Box::leak(Box::new(
        serde_json::from_str(lumen_engine::DRAW_CATALOG).unwrap_or_default(),
    ));
    Drawing {
        kinds: tiles(&v["kinds"]),
        ink: params(&v["ink"]),
        line: params(&v["line"]),
        warp: params(&v["warp"]),
        text: params(&v["text"]),
        shapes: tiles(&v["shapes"]),
        shape: params(&v["shape"]),
        radii: params(&v["radii"]),
        groups: pairs(&v["toolGroups"]),
        tools: list(&v["tools"])
            .iter()
            .map(|t| Brush {
                id: word(&t["id"]),
                icon: word(&t["icon"]),
                name: word(&t["name"]),
                group: word(&t["group"]),
                way: word(&t["way"]),
                note: word(&t["note"]),
                params: params(&t["params"]),
                more: params(&t["more"]),
                ink: params(&t["ink"]),
            })
            .collect(),
        reshapes: tiles(&v["reshapes"]),
        push: tiles(&v["liquify"]["tools"]),
        push_params: params(&v["liquify"]["params"]),
        face: list(&v["face"])
            .iter()
            .map(|g| (word(&g[0]), pairs(&g[1])))
            .collect(),
        free: params(&v["free"]),
        image: params(&v["image"]),
        channels: pairs(&v["channels"]),
        channel: params(&v["channel"]),
        scale: params(&v["scale"]),
        canvas: params(&v["canvas"]),
        parts: tiles(&v["parts"]),
        labels: pairs(&v["labels"]),
        notes: tiles(&v["notes"]),
    }
});

pub(super) fn brush(id: &str) -> &'static Brush {
    DRAW.tools
        .iter()
        .find(|t| t.id == id)
        .unwrap_or(&DRAW.tools[0])
}

pub(super) fn effect(id: &str) -> Option<&'static Entry> {
    CATALOG.effects.iter().find(|e| e.id == id)
}

impl Entry {
    pub fn wants_photo(&self) -> bool {
        self.params
            .iter()
            .any(|p| matches!(p.inner(), Param::Photo { .. }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_tool_is_read() {
        let v: V = serde_json::from_str(lumen_engine::DRAW_CATALOG).unwrap();
        assert_eq!(DRAW.kinds.len(), v["kinds"].as_array().unwrap().len());
        assert_eq!(DRAW.tools.len(), v["tools"].as_array().unwrap().len());
        let tools = DRAW.tools.iter().flat_map(|t| [&t.params, &t.more, &t.ink]);
        let d = &*DRAW;
        for list in tools.chain([
            &d.ink,
            &d.line,
            &d.warp,
            &d.text,
            &d.shape,
            &d.radii,
            &d.push_params,
            &d.free,
            &d.image,
            &d.channel,
            &d.scale,
            &d.canvas,
        ]) {
            for p in list {
                assert!(!p.key().is_empty());
                if let Param::Choice { items, def, .. } = p.inner() {
                    assert!(items.iter().any(|i| i.0 == *def), "{}", p.key());
                }
                if let Param::When { key, is, .. } = p {
                    // Its condition names a choice of this list, or the type
                    // chosen by the tiles above it.
                    let other = list.iter().find(|q| q.key() == *key);
                    assert!(other.is_some() || *key == "type", "{} {key}", p.key());
                    assert!(!is.is_empty());
                }
            }
        }
        for (_, icon, name) in d
            .kinds
            .iter()
            .chain(&d.shapes)
            .chain(&d.reshapes)
            .chain(&d.push)
            .chain(&d.parts)
            .chain(&d.notes)
        {
            assert!(super::super::icon_svg(icon).is_some(), "{icon}");
            assert!(!name.is_empty());
        }
        for t in &d.tools {
            assert!(super::super::icon_svg(t.icon).is_some(), "{}", t.icon);
            assert!(d.groups.iter().any(|g| g.0 == t.group), "{}", t.id);
        }
    }

    #[test]
    fn controls_follow_the_choice_they_depend_on() {
        let color2 = DRAW.ink.iter().find(|p| p.key() == "color2").unwrap();
        assert!(!color2.shown(&json!({})));
        assert!(color2.shown(&json!({"type": "radial"})));
        assert!(color2.shown(&json!({"color2": "#000000"})));
        assert_eq!(color2.default(), "#ffffff");
    }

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
