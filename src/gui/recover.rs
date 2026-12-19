//! A photo that cannot be shown: the same panel as the browser's. When a
//! cloud photo's original is gone from Immich (404/410), the person can point
//! at a file with the same checksum, which is kept as a local copy, or open a
//! matching local RAW as a separate record. Immich itself is never changed.
use super::{ACCENT, DIM, LINE, Lumen, Msg, PANEL, TEXT, Want, button, text};
use anyhow::Result;
use gpui::{AnyElement, Context, PathPromptOptions, div, prelude::*, px, rgb};
use serde_json::Value as V;
use std::path::PathBuf;

pub(super) struct Issue {
    pub id: String,
    pub missing: bool,
    pub message: String,
    pub candidates: Vec<(String, String)>,
    pub retrying: bool,
    pub checking: bool,
}

/// 404 or 410 from Immich while fetching the original.
pub(super) fn missing_original(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<lumen_immich::ImmichError>()
            .is_some_and(|i| matches!(i.status_code, 404 | 410))
    })
}

impl Lumen {
    /// The open photo failed to develop.
    pub(super) fn photo_failed(&mut self, e: anyhow::Error, cx: &mut Context<Self>) {
        let Some(p) = &self.photo else { return };
        let missing = p.v["source"] == "cloud" && missing_original(&e);
        let id = p.id.clone();
        let message = if missing {
            "Immich から原本を取得できません（404）。写真の保存先とアクセス権を確認してください。"
                .to_owned()
        } else {
            e.to_string()
        };
        if let Some(old) = self.frame.take() {
            cx.drop_image(old, None);
        }
        self.issue = Some(Issue {
            id: id.clone(),
            missing,
            message,
            candidates: vec![],
            retrying: false,
            checking: false,
        });
        if missing {
            let (s, v) = (self.s.clone(), p.v.clone());
            self.job(move || Msg::Candidates {
                id,
                result: s.alternatives(&v),
            });
        }
    }

    pub(super) fn on_candidates(&mut self, id: String, result: Result<V>) {
        // Optional: a failed lookup keeps the original diagnostic.
        let Ok(rows) = result else { return };
        if let Some(issue) = self.issue.as_mut().filter(|i| i.id == id && !i.retrying) {
            issue.candidates = rows
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| (text(r, "id"), text(r, "name")))
                .filter(|(i, _)| !i.is_empty())
                .collect();
        }
    }

    pub(super) fn retry_photo(&mut self) {
        let Some(issue) = self.issue.as_mut() else {
            return;
        };
        if issue.retrying {
            return;
        }
        issue.retrying = true;
        self.send_render(Want::Exact);
    }

    fn request_original(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.photo else { return };
        if self.issue.as_ref().is_none_or(|i| !i.missing || i.checking) {
            return;
        }
        let (id, name) = (p.id.clone(), text(&p.v, "name"));
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(format!("{name} と同じファイルを指定").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |v, cx| {
                v.check_original(id, path);
                cx.notify();
            });
        })
        .detach();
    }

    /// Checksum check and the local copy run off the UI thread.
    fn check_original(&mut self, id: String, path: PathBuf) {
        let Some(issue) = self.issue.as_mut().filter(|i| i.id == id) else {
            return;
        };
        issue.checking = true;
        self.busy = Some("原本を照合しています".into());
        let s = self.s.clone();
        self.job(move || Msg::Recovered {
            id: id.clone(),
            result: (|| -> Result<V> {
                // Copied first: the kept file must not share the picked file.
                let dir = tempfile::TempDir::new_in(&s.home)?;
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("raw")
                    .to_lowercase();
                let copy = dir.path().join(format!("input.{ext}"));
                std::fs::copy(&path, &copy)?;
                s.recover_original(&id, &copy)
            })(),
        });
    }

    pub(super) fn on_recovered(&mut self, id: String, result: Result<V>) {
        self.busy = None;
        if let Some(issue) = self.issue.as_mut().filter(|i| i.id == id) {
            issue.checking = false;
        }
        match result {
            Ok(r) if r["recovered"] == true && r["id"].as_str() == Some(id.as_str()) => {
                if let Some(p) = self.photo.as_mut().filter(|p| p.id == id) {
                    p.v["recovered"] = true.into();
                    self.retry_photo();
                }
                self.toast(
                    "一致した原本を PC に保存しました。Immich のファイルは変更していません。",
                );
            }
            Ok(_) => self.toast("原本の復旧を確認できませんでした。"),
            Err(e) => self.toast(e.to_string()),
        }
    }

    pub(super) fn issue_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let issue = self.issue.as_ref()?;
        let p = self.photo.as_ref().filter(|p| p.id == issue.id)?;
        let can_recover = issue.missing
            && !text(&p.v, "checksum").is_empty()
            && self.status["originalRecovery"] != false;
        let title = if issue.missing {
            "原本を開けません"
        } else {
            "現像できません"
        };
        let mut actions = div().flex().flex_row().gap_2().justify_center().child(
            button("issue-back", "一覧へ", false).on_click(cx.listener(|v, _, _, cx| {
                v.grid = true;
                v.follow = true;
                cx.notify();
            })),
        );
        if can_recover {
            actions = actions.child(
                button(
                    "issue-recover",
                    if issue.checking {
                        "照合中…"
                    } else {
                        "原本を指定"
                    },
                    false,
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.request_original(cx);
                    cx.notify();
                })),
            );
        }
        actions = actions.child(
            button(
                "issue-retry",
                if issue.retrying {
                    "再試行中…"
                } else {
                    "再試行"
                },
                true,
            )
            .on_click(cx.listener(|v, _, _, cx| {
                v.retry_photo();
                cx.notify();
            })),
        );
        let mut panel = div()
            .w(px(420.))
            .p_4()
            .rounded_lg()
            .bg(rgb(PANEL()))
            .border_1()
            .border_color(rgb(LINE()))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_color(rgb(TEXT()))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(DIM()))
                    .child(issue.message.clone()),
            );
        if !issue.candidates.is_empty() && !issue.retrying {
            let mut rows = div().flex().flex_col().gap_1().child(
                div()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child("撮影時刻と設定が一致する PC の RAW 候補"),
            );
            for (i, (cid, name)) in issue.candidates.iter().enumerate() {
                let cid = cid.clone();
                rows = rows.child(
                    div()
                        .id(("issue-candidate", i))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .text_sm()
                        .cursor_pointer()
                        .text_color(rgb(super::theme::HIGHLIGHT()))
                        .hover(|s| s.bg(rgb(super::BTN())))
                        .child(format!("{name} を別の写真として開く"))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.selected = [cid.clone()].into();
                            v.open(&cid);
                            cx.notify();
                        })),
                );
            }
            panel = panel.child(rows);
        }
        if can_recover {
            panel = panel.child(div().text_xs().text_color(rgb(DIM())).child(
                "同じファイルを指定すると、Immich のチェックサムと一致した場合だけ復旧用のコピーをこの PC に保存します。Immich のデータは変更しません。",
            ));
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(panel.child(actions))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::missing_original;
    use anyhow::Context;

    #[test]
    fn missing_only_for_404_and_410() {
        let gone = |code| {
            Err::<(), _>(lumen_immich::ImmichError {
                status_code: code,
                message: "x".into(),
            })
            .context("原本を取得できません")
            .unwrap_err()
        };
        assert!(missing_original(&gone(404)));
        assert!(missing_original(&gone(410)));
        assert!(!missing_original(&gone(500)));
        assert!(!missing_original(&anyhow::anyhow!("other")));
    }
}
