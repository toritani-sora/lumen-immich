//! Batch edits only touch the current catalogue. No network requests or RAW decodes.
use super::{Studio, hash};
use crate::{fail, text};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::{Value as V, json};
use std::{collections::HashSet, fs};

const MAX_EDITS: usize = 8_000_000;
const MAX_BATCH: usize = 256 * 1024 * 1024;
const INVALID: &str = "コピーした編集設定の形式を確認してください。";

fn valid_points(v: &V) -> bool {
    v.as_array().is_some_and(|points| {
        points.iter().all(|pair| {
            pair.as_array()
                .is_some_and(|xy| xy.len() == 2 && xy.iter().all(V::is_number))
        })
    })
}
fn strokes(v: &V) -> bool {
    v.as_array().is_some_and(|list| {
        list.iter().all(|s| {
            valid_points(&s["p"])
                && s.as_object().is_some_and(|fields| {
                    fields.iter().all(|(k, x)| match k.as_str() {
                        "size" => x.is_number(),
                        "erase" => x.is_boolean(),
                        "p" => true,
                        _ => false,
                    })
                })
        })
    })
}
fn masks(v: &V) -> bool {
    v.as_array().is_some_and(|list| {
        list.len() <= 30
            && list.iter().all(|m| {
                matches!(
                    text(m, "kind"),
                    "subject"
                        | "background"
                        | "depth"
                        | "luma"
                        | "brush"
                        | "linear"
                        | "radial"
                        | "sky"
                        | "people"
                        | "vegetation"
                        | "water"
                        | "mountains"
                        | "buildings"
                        | "ground"
                        | "roads"
                        | "animals"
                        | "vehicles"
                        | "rect"
                        | "lasso"
                        | "wand"
                        | "quick"
                        | "object"
                ) && m.as_object().is_some_and(|fields| {
                    fields.iter().all(|(k, x)| match k.as_str() {
                        "kind" => true,
                        "hidden" | "invert" | "contiguous" => x.is_boolean(),
                        "points" => valid_points(x),
                        "box" | "seed" => x.as_array().is_some_and(|a| {
                            a.len() == if k == "box" { 4 } else { 2 } && a.iter().all(V::is_number)
                        }),
                        "tolerance" | "refine" => x.is_number(),
                        "strokes" => strokes(x),
                        "x" | "y" | "r" | "feather" | "amount" | "center" | "angle"
                        | "exposure" | "temp" | "contrast" | "saturation" | "glow" => x.is_number(),
                        _ => false,
                    })
                })
            })
    })
}
fn valid_setting(key: &str, value: Option<&V>) -> bool {
    // A selected key absent from the source resets that setting to its default.
    let numeric = |x: &V| x.is_number();
    match key {
        "gradeGraph" => value.is_none_or(|g| lumen_engine::validate_grade_graph(g).is_ok()),
        "curve" | "redCurve" | "greenCurve" | "blueCurve" => value.is_none_or(valid_points),
        "crop" => value.is_none_or(|x| {
            x.is_null()
                || x.as_array().is_some_and(|c| {
                    c.len() == 4
                        && c.iter()
                            .all(|n| n.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)))
                        && c[0].as_f64() < c[2].as_f64()
                        && c[1].as_f64() < c[3].as_f64()
                })
        }),
        "flipX" | "flipY" | "bw" | "removeCA" | "lensProfile" | "aiHeal" | "constrainCrop" => {
            value.is_none_or(V::is_boolean)
        }
        "profile" => value.is_none_or(|x| {
            x.as_str().is_some_and(|s| {
                s.len() <= 64
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            })
        }),
        "glowStyle" => {
            value.is_none_or(|x| matches!(x.as_str(), Some("bloom" | "halation" | "diffuse")))
        }
        "focusShape" => {
            value.is_none_or(|x| matches!(x.as_str(), Some("auto" | "round" | "wide" | "tall")))
        }
        "vignetteStyle" => value.is_none_or(|x| {
            matches!(
                x.as_str(),
                Some("highlightPriority" | "colorPriority" | "paintOverlay")
            )
        }),
        "upright" => value.is_none_or(|u| u.is_null() || lumen_engine::validate_upright(u).is_ok()),
        "masks" => value.is_none_or(masks),
        "pointColors" => value.is_none_or(|p| lumen_engine::validate_point_colors(p).is_ok()),
        "layers" => value.is_none_or(|l| lumen_engine::validate_layers(l).is_ok()),
        "selections" => value.is_none_or(|l| lumen_engine::validate_saved(l).is_ok()),
        "comps" => value.is_none_or(|l| lumen_engine::validate_comps(l).is_ok()),
        "notes" => value.is_none_or(|l| lumen_engine::validate_notes(l).is_ok()),
        "cropQuad" | "contentScale" | "canvas" => {
            value.is_none_or(|v| lumen_engine::validate_canvas(key, v).is_ok())
        }
        "heal" => value.is_none_or(strokes),
        "exposure" | "contrast" | "shadows" | "highlights" | "whites" | "blacks" | "temp"
        | "tint" | "tempKelvin" | "saturation" | "vibrance" | "blending" | "balance"
        | "texture" | "clarity" | "dehaze" | "vignette" | "vignetteRoundness"
        | "vignetteMidpoint" | "vignetteFeather" | "grain" | "grainSize" | "grainRoughness"
        | "glow" | "radius" | "ai" | "denoise" | "sharpen" | "sharpenRadius" | "sharpenDetail"
        | "sharpenMasking" | "noise" | "colorNoise" | "distortion" | "vignetting" | "caRed"
        | "caBlue" | "blur" | "focus" | "lensBlur" | "bokeh" | "blurTransition" | "vertical"
        | "horizontal" | "aspect" | "scale" | "offsetX" | "offsetY" | "turn" | "angle"
        | "profileAmount" => value.is_none_or(numeric),
        _ if lumen_engine::is_slider(key) => value.is_none_or(numeric),
        _ => key
            .split_at_checked(key.len().saturating_sub(1))
            .is_some_and(|(k, n)| {
                (matches!(k, "hue" | "sat" | "lum" | "bw") && matches!(n.as_bytes(), [b'0'..=b'7'])
                    || matches!(k, "gradeHue" | "gradeSat" | "gradeLum")
                        && matches!(n.as_bytes(), [b'0'..=b'3']))
                    && value.is_none_or(numeric)
            }),
    }
}

enum Action<'a> {
    Replace(&'a V),
    Keys(&'a V, Vec<&'a str>),
    Adjust(f64),
    Undo,
}

impl<'a> Action<'a> {
    fn parse(data: &'a V) -> Result<Self> {
        if let Some(d) = data.get("exposureDelta") {
            let amount = d.as_f64().context("露光量に数値を指定してください。")?;
            ensure!(
                amount != 0.
                    && amount.abs() <= 5.
                    && data.get("edits").is_none()
                    && data.get("keys").is_none(),
                "露光量の差分には 0 を除く ±5 EV 以内の値を指定してください。"
            );
            return Ok(Self::Adjust(amount));
        }
        let edits = &data["edits"];
        let fields = edits.as_object().context(INVALID)?;
        ensure!(
            edits.to_string().len() <= MAX_EDITS
                && fields.iter().all(|(k, v)| valid_setting(k, Some(v))),
            "{INVALID}"
        );
        if data["keys"].is_null() {
            return Ok(Self::Replace(edits));
        }
        let keys = data["keys"].as_array().context(INVALID)?;
        ensure!(
            (1..=160).contains(&keys.len()),
            "貼り付ける項目を選んでください。"
        );
        let mut out = Vec::new();
        for key in keys {
            let name = key.as_str().context(INVALID)?;
            ensure!(valid_setting(name, None), "{INVALID}");
            out.push(name);
        }
        Ok(Self::Keys(edits, out))
    }
    fn apply(&self, current: &mut V) -> Result<()> {
        match self {
            Self::Replace(edits) => *current = (*edits).clone(),
            Self::Keys(edits, keys) => {
                let map = current.as_object_mut().context(INVALID)?;
                for &key in keys {
                    if let Some(v) = edits.get(key) {
                        map.insert(key.to_owned(), v.clone());
                    } else {
                        map.remove(key);
                    }
                }
            }
            Self::Adjust(delta) => {
                let previous = current
                    .get("exposure")
                    .map_or(Some(0.0), V::as_f64)
                    .context(INVALID)?;
                let next = (previous + delta).clamp(-5., 5.);
                if previous != next {
                    current["exposure"] = json!(next);
                }
            }
            Self::Undo => unreachable!(),
        }
        Ok(())
    }
}

impl Studio {
    pub fn paste(&self, data: &V, undo: bool) -> Result<V> {
        let action = if undo {
            Action::Undo
        } else {
            Action::parse(data)?
        };
        // Keep this account checked out for the entire transaction. Reading the
        // connection before the DB also preserves Studio::status's lock order.
        let connection = self.connection.read();
        let mut db = self.db.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let ids = if undo {
            let mut q =
                tx.prepare("SELECT id FROM temp.paste_history WHERE token=? ORDER BY rowid")?;
            let saved = q
                .query_map([text(data, "token")], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if saved.is_empty() {
                return Err(fail(
                    409,
                    "直前の一括変更を復元できません。ほかの一括変更または再起動後は元に戻せません。",
                ));
            }
            saved
        } else {
            let selected = data["ids"].as_array().context("写真を選択してください。")?;
            ensure!(
                (2..=2000).contains(&selected.len()),
                "一度に 2 ～ 2,000 枚を選んでください。"
            );
            let mut unique = HashSet::new();
            let mut ids = Vec::new();
            for key in selected {
                let id = key.as_str().context("写真の識別子が無効です。")?;
                ensure!(
                    (1..=80).contains(&id.len())
                        && id.bytes().all(|c| c.is_ascii_alphanumeric())
                        && unique.insert(id),
                    "重複または無効な写真が含まれます。"
                );
                ids.push(id.to_owned());
            }
            ids
        };
        let mut token = None::<String>;
        let mut items = Vec::new();
        let mut changed = Vec::new();
        let mut active = V::Null;
        let mut scope = None;
        let mut bytes = 0usize;
        for id in &ids {
            let (album, original): (String, String) = tx
                .prepare_cached("SELECT scope,edits FROM photos WHERE id=?")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?
                .ok_or_else(|| fail(404, "対象の写真が見つかりません。"))?;
            if (!matches!(album.as_str(), "sample" | "local")
                && connection.0.as_ref().map(|c| &c.scope) != Some(&album))
                || scope.get_or_insert_with(|| album.clone()) != &album
            {
                return Err(fail(
                    409,
                    "接続先またはライブラリが異なります。写真を選択し直してください。",
                ));
            }
            let mut edits: V = serde_json::from_str(&original)?;
            ensure!(edits.is_object(), "{INVALID}");
            let (next, modified) = if undo {
                let (previous, digest):(String,String) = tx.prepare_cached("SELECT original,applied_hash FROM temp.paste_history WHERE id=? AND scope=?")?
                    .query_row(params![id,album],|r|Ok((r.get(0)?, r.get(1)?))).optional()?
                    .ok_or_else(||fail(409,"元の接続先に戻してください。"))?;
                if digest != hash(&original) {
                    return Err(fail(
                        409,
                        "一括変更の後に編集された写真があります。すべての写真を現在のまま残しました。",
                    ));
                }
                edits = serde_json::from_str(&previous)?;
                (previous, true)
            } else {
                let before = edits.to_string();
                action.apply(&mut edits)?;
                let next = edits.to_string();
                ensure!(next.len() <= MAX_EDITS, "貼り付け後の設定が大きすぎます。");
                let modified = next != before;
                (next, modified)
            };
            bytes += original.len() + next.len();
            ensure!(
                bytes <= MAX_BATCH,
                "一括変更の設定が大きすぎます。写真を分けて実行してください。"
            );
            if modified {
                if !undo {
                    if token.is_none() {
                        tx.execute("DELETE FROM temp.paste_history", [])?;
                        token =
                            Some(tx.query_row("SELECT lower(hex(randomblob(16)))", [], |r| {
                                r.get(0)
                            })?);
                    }
                    tx.prepare_cached("INSERT INTO temp.paste_history(id,scope,token,original,applied_hash) VALUES(?,?,?,?,?)")?
                      .execute(params![id,album,token,original,hash(&next)])?;
                }
                tx.prepare_cached(
                    "UPDATE photos SET edits=?,updated=unixepoch('subsec') WHERE id=?",
                )?
                .execute(params![next, id])?;
                changed.push(id);
            }
            items.push(json!({"id":id,"edited":edits.as_object().is_some_and(|o| !o.is_empty())}));
            if text(data, "active") == id {
                active = edits;
            }
        }
        if undo {
            tx.execute("DELETE FROM temp.paste_history", [])?;
        }
        let revision = (!active.is_null())
            .then(|| super::current_revision(&tx, text(data, "active")))
            .transpose()?;
        tx.commit()?;
        for id in &changed {
            let _ = fs::remove_file(self.cache.join(format!("{id}.preview.jpg")));
        }
        Ok(
            json!({"changed":changed.len(),"token":token,"items":items,"edits":active,"revision":revision}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::App;
    use tempfile::{NamedTempFile, TempDir};

    fn catalogue() -> Result<(TempDir, App)> {
        let dir = TempDir::new()?;
        fs::create_dir(dir.path().join("samples"))?;
        let app = Studio::init(dir.path().into(), dir.path().join("profile"))?;
        for (id, scope) in [
            ("a", "sample"),
            ("b", "sample"),
            ("c", "local"),
            ("d", "otheraccount"),
        ] {
            app.db.lock().execute(
                "INSERT INTO photos(id,scope,info) VALUES(?,?,?)",
                params![id, scope, json!({"id":id})],
            )?;
        }
        Ok((dir, app))
    }

    #[test]
    fn stale_device_save_cannot_overwrite_newer_edits() -> Result<()> {
        let (_dir, app) = catalogue()?;
        let first = app.photo("a")?;
        let saved = app.save(
            "a",
            &json!({"ifRevision":first["revision"],"marks":{"rating":3}}),
        )?;
        assert_ne!(first["revision"], saved["revision"]);
        assert_eq!(app.photo("a")?["revision"], saved["revision"]);
        let stale = app
            .save(
                "a",
                &json!({"ifRevision":first["revision"],"edits":{"ai":50}}),
            )
            .unwrap_err();
        assert_eq!(
            stale
                .downcast_ref::<lumen_immich::ImmichError>()
                .unwrap()
                .status_code,
            409
        );
        assert_eq!(app.photo("a")?["edits"], json!({}));
        let batch = app.paste(
            &json!({"active":"a","ids":["a","b"],"exposureDelta":0.3}),
            false,
        )?;
        assert_eq!(app.photo("a")?["revision"], batch["revision"]);
        let restore = app.paste(&json!({"active":"a","token":batch["token"]}), true)?;
        assert_eq!(saved["revision"], restore["revision"]);
        Ok(())
    }

    #[test]
    fn partial_paste_and_undo_preserve_other_edits_and_ratings() -> Result<()> {
        let (_dir, app) = catalogue()?;
        app.save(
            "a",
            &json!({"edits":{"exposure":0.5,"tempKelvin":4800,"sat1":12},"marks":{"rating":5}}),
        )?;
        app.save(
            "b",
            &json!({"edits":{"exposure":-1.0,"crop":[0.1,0.2,0.8,0.9]}}),
        )?;
        let preview = app.cache.join("a.preview.jpg");
        fs::write(&preview, b"old preview")?;
        let before = app.photo("a")?;
        let batch = app.paste(
            &json!({"ids":["a","b"],"active":"a",
            "edits":{"exposure":2,"temp":8,"gradeSat3":16,"ai":60},
            "keys":["temp","tempKelvin","gradeSat3","ai"]}),
            false,
        )?;
        assert_eq!(batch["changed"], 2);
        assert_eq!(
            batch["edits"],
            json!({"exposure":0.5,"sat1":12,"temp":8,"gradeSat3":16,"ai":60})
        );
        assert_eq!(
            app.photo("b")?["edits"],
            json!({"exposure":-1.0,"crop":[0.1,0.2,0.8,0.9],"temp":8,"gradeSat3":16,"ai":60})
        );
        assert!(!preview.exists());
        app.commit_preview("a", &before["edits"], NamedTempFile::new_in(&app.cache)?)?;
        assert!(!preview.exists());
        app.commit_preview("a", &batch["edits"], NamedTempFile::new_in(&app.cache)?)?;
        assert!(preview.exists());
        app.save("b", &json!({"marks":{"flag":1}}))?;
        let undo = json!({"token":batch["token"],"active":"a"});
        let restored = app.paste(&undo, true)?;
        assert_eq!(restored["changed"], 2);
        assert!(restored["token"].is_null());
        assert_eq!(restored["edits"], before["edits"]);
        assert_eq!(app.photo("a")?, before);
        assert_eq!(app.photo("b")?["marks"]["flag"], 1);
        assert!(!preview.exists());
        assert!(app.paste(&undo, true).is_err());
        Ok(())
    }

    #[test]
    fn missing_or_mixed_targets_rollback_and_keep_last_undo() -> Result<()> {
        let (_dir, app) = catalogue()?;
        let request = json!({"ids":["a","b"],"edits":{"contrast":40}});
        let first = app.paste(&request, false)?;
        assert_eq!(app.paste(&request, false)?["changed"], 0);
        for second in ["c", "d", "missing"] {
            assert!(
                app.paste(&json!({"ids":["a",second],"edits":{}}), false)
                    .is_err()
            );
            assert_eq!(app.photo("a")?["edits"], request["edits"]);
        }
        let undone = app.paste(&json!({"token":first["token"]}), true)?;
        assert_eq!(
            undone["items"],
            json!([{"id":"a","edited":false},{"id":"b","edited":false}])
        );
        Ok(())
    }

    #[test]
    fn reject_stale_undo_without_reverting_unchanged_photos() -> Result<()> {
        let (_dir, app) = catalogue()?;
        let previous = app.paste(&json!({"ids":["a","b"],"edits":{"contrast":50}}), false)?;
        let current = app.paste(&json!({"ids":["a","b"],"edits":{"shadows":15}}), false)?;
        assert!(app.paste(&previous, true).is_err());
        app.save("b", &json!({"edits":{"ai":20}}))?;
        let conflict = app.paste(&current, true).unwrap_err();
        assert_eq!(
            conflict
                .downcast_ref::<lumen_immich::ImmichError>()
                .unwrap()
                .status_code,
            409
        );
        assert_eq!(app.photo("a")?["edits"], json!({"shadows":15}));
        assert_eq!(app.photo("b")?["edits"], json!({"ai":20}));
        Ok(())
    }

    #[test]
    fn relative_exposure_preserves_each_baseline_and_clamps() -> Result<()> {
        let (_dir, app) = catalogue()?;
        app.save("a", &json!({"edits":{"exposure":4.9,"ai":60}}))?;
        let result = app.paste(
            &json!({"ids":["a","b"],"active":"a","exposureDelta":0.4}),
            false,
        )?;
        assert_eq!(result["edits"], json!({"exposure":5.0,"ai":60}));
        assert_eq!(app.photo("b")?["edits"], json!({"exposure":0.4}));
        let more = app.paste(&json!({"ids":["a","b"],"exposureDelta":0.1}), false)?;
        assert_eq!(more["changed"], 1);
        app.paste(&more, true)?;
        assert_eq!(app.photo("b")?["edits"], json!({"exposure":0.4}));
        app.save("a", &json!({"edits":{"exposure":-4.9}}))?;
        let lower = app.paste(
            &json!({"ids":["a","b"],"active":"a","exposureDelta":-0.5}),
            false,
        )?;
        assert_eq!(lower["edits"]["exposure"], -5.0);
        Ok(())
    }

    #[test]
    fn malformed_recipes_do_not_change_photos() -> Result<()> {
        let (_dir, app) = catalogue()?;
        for mut invalid in [
            json!({"edits":{"__proto__":{}}}),
            json!({"edits":{"masks":[{"kind":"sky","constructor":{}}]}}),
            json!({"edits":{"masks":[{"kind":"invalid"}]}}),
            json!({"edits":{"crop":[0.9,0.1,0.1,0.9]}}),
            json!({"edits":{"heal":[{"p":[["x",0]]}]}}),
            json!({"edits":{"exposure":"text"}}),
            json!({"edits":{},"keys":[]}),
            json!({"edits":{},"keys":["exposure","constructor"]}),
            json!({"edits":{},"exposureDelta":1}),
            json!({"exposureDelta":-6}),
            json!({"exposureDelta":0}),
        ] {
            invalid["ids"] = json!(["a", "b"]);
            assert!(app.paste(&invalid, false).is_err());
        }
        assert!(
            app.paste(&json!({"ids":["a","a"],"exposureDelta":1}), false)
                .is_err()
        );
        assert_eq!(app.photo("a")?["edits"], json!({}));
        assert_eq!(app.photo("b")?["edits"], json!({}));
        Ok(())
    }
}
