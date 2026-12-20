//! Android と接続: the browser's pairing dialog in the native app. The
//! desktop runs a mobile server, shows a one-time invitation as a QR code
//! and lists registered phones. The invitation stays in this dialog only.
use super::dialogs::Dialog;
use super::render::bgra;
use super::{ACCENT, DIM, LINE, Lumen, Msg, TEXT, button, text};
use anyhow::Result;
use gpui::{
    AnyElement, ClipboardItem, Context, Entity, RenderImage, Window, div, img, prelude::*, px, rgb,
};
use gpui_component::Sizable as _;
use gpui_component::input::{Input, InputState};
use serde_json::{Value as V, json};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TAIL_GUIDE: &str = "この PC とスマートフォンで Tailscale をオンにし、両方を同じ Tailscale ネットワークに接続します。";
const TAIL_MISSING: &str = "Tailscale が見つかりません。外出先から使う場合は両端末の Tailscale を同じネットワークに接続し、「再検出」を押してください。";

pub(super) struct PhoneDialog {
    pub port: Entity<InputState>,
    pub host: String,
    /// Device whose removal waits for confirmation.
    pub remove: String,
    pub switching: bool,
    pub pending: bool,
    pub error: String,
    /// Name of the phone that just registered.
    pub completed: String,
    pub next_read: u64,
}

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn strings(v: &V) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect()
}

/// Only the server's interface detection says an address is Tailscale.
fn tails(m: &V) -> Vec<String> {
    let hosts = strings(&m["hosts"]);
    strings(&m["tailscaleHosts"])
        .into_iter()
        .filter(|h| hosts.contains(h))
        .collect()
}

fn network(m: &V, ip: &str) -> &'static str {
    if ip == "127.0.0.1" {
        "この PC のみ"
    } else if tails(m).iter().any(|t| t == ip) {
        "Tailscale"
    } else if strings(&m["hosts"]).iter().any(|h| h == ip) {
        "LAN"
    } else {
        "未接続"
    }
}

/// The invitation link as a QR code, black on white with a quiet zone.
pub(super) fn qr_image(url: &str) -> Option<Arc<RenderImage>> {
    let code = qrcode::QrCode::new(url.as_bytes()).ok()?;
    let w = code.width();
    let colors = code.to_colors();
    let (quiet, scale) = (4usize, 6usize);
    let edge = ((w + quiet * 2) * scale) as u32;
    let mut out = image::RgbImage::from_pixel(edge, edge, image::Rgb([255, 255, 255]));
    for (i, c) in colors.iter().enumerate() {
        if *c != qrcode::Color::Dark {
            continue;
        }
        let (x, y) = ((i % w + quiet) * scale, (i / w + quiet) * scale);
        for dy in 0..scale {
            for dx in 0..scale {
                out.put_pixel((x + dx) as u32, (y + dy) as u32, image::Rgb([0, 0, 0]));
            }
        }
    }
    Some(bgra(&out))
}

fn device_time(stamp: i64) -> String {
    chrono::DateTime::from_timestamp(stamp, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y/%-m/%-d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

impl Lumen {
    /// Reads the server state for the top-bar badge.
    pub(super) fn phone_status(&self) {
        self.phone_command("status", json!({"action":"status"}));
    }

    fn phone_command(&self, action: &str, body: V) {
        let Some(pairing) = self.pairing.clone() else {
            return;
        };
        let action = action.to_owned();
        self.job(move || {
            let result = if action == "switch" {
                // The destination must still be offered before the current
                // connection ends. Never fall back to a LAN address.
                (|| -> Result<V> {
                    let before = pairing.control(&json!({"action":"status"}))?;
                    let host = text(&body, "host");
                    anyhow::ensure!(
                        before["enabled"] == true
                            && before["host"] == body["from"]
                            && tails(&before).contains(&host),
                        "接続先が変わりました。現在の状態をご確認ください。"
                    );
                    pairing.control(&json!({"action":"stop"}))?;
                    pairing.control(&json!({"action":"start","host":host,"port":before["port"]}))
                })()
            } else {
                pairing.control(&body)
            };
            Msg::Phone { action, result }
        });
    }

    pub(super) fn open_phone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pairing.is_none() {
            self.toast("この画面からは Android と接続できません。");
            return;
        }
        let port = self.phone["port"].as_u64().unwrap_or(47640);
        let port = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(port.to_string(), window, cx);
            s
        });
        self.dialog = Some(Dialog::Phone(PhoneDialog {
            port,
            host: String::new(),
            remove: String::new(),
            switching: false,
            pending: true,
            error: String::new(),
            completed: String::new(),
            next_read: 0,
        }));
        self.phone_status();
        // Countdown every second; the state every 2 s with an invitation, else 5 s.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let open = this
                    .update(cx, |v, cx| {
                        let Some(Dialog::Phone(d)) = &mut v.dialog else {
                            return false;
                        };
                        if !d.pending && clock() >= d.next_read {
                            d.next_read = u64::MAX;
                            v.phone_status();
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !open {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn on_phone(&mut self, action: String, result: Result<V>) {
        let dialog = match &mut self.dialog {
            Some(Dialog::Phone(d)) => Some(d),
            _ => None,
        };
        match result {
            Ok(m) => {
                if let Some(d) = dialog {
                    let before = &self.phone;
                    let added = strings_ids(&m)
                        .into_iter()
                        .zip(m["devices"].as_array().cloned().unwrap_or_default())
                        .find(|(id, _)| before.is_object() && !strings_ids(before).contains(id))
                        .map(|(_, dev)| text(&dev, "name"));
                    if m["invite"].is_object() || m["enabled"] != true || action == "revoke" {
                        d.completed.clear();
                    } else if let Some(name) = added {
                        d.completed = name;
                    }
                    if action != "status" {
                        d.remove.clear();
                        d.switching = false;
                    }
                    d.pending = false;
                    d.error.clear();
                    let hosts = strings(&m["hosts"]);
                    if !hosts.contains(&d.host) {
                        let host = text(&m, "host");
                        d.host = if hosts.contains(&host) {
                            host
                        } else {
                            hosts.first().cloned().unwrap_or_default()
                        };
                    }
                    d.next_read = clock() + if m["invite"].is_object() { 2 } else { 5 };
                }
                let url = text(&m["invite"], "url");
                if self.phone_qr.as_ref().is_none_or(|(u, _)| *u != url) {
                    self.phone_qr = if url.is_empty() {
                        None
                    } else {
                        qr_image(&url).map(|i| (url, i))
                    };
                }
                self.phone = m;
            }
            Err(e) => {
                if let Some(d) = dialog {
                    d.pending = false;
                    d.error = if action == "status" && self.phone.is_object() {
                        "サーバーの状態を更新できません。接続を確認しています。".into()
                    } else {
                        e.to_string()
                    };
                    d.next_read = clock() + 5;
                }
                if action == "switch" {
                    self.phone_status();
                }
            }
        }
    }

    fn phone_do(&mut self, action: &str, body: V) {
        if let Some(Dialog::Phone(d)) = &mut self.dialog {
            if d.pending {
                return;
            }
            d.pending = true;
            d.error.clear();
        }
        self.phone_command(action, body);
    }

    pub(super) fn phone_body(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(Dialog::Phone(d)) = &self.dialog else {
            return vec![];
        };
        let m = self.phone.clone();
        let mut rows: Vec<AnyElement> = vec![];
        if !m.is_object() {
            rows.push(note(if d.error.is_empty() {
                "サーバーの状態を確認しています"
            } else {
                &d.error
            }));
            rows.push(self.phone_footer(false, cx));
            return rows;
        }
        let enabled = m["enabled"] == true;
        let host = text(&m, "host");
        let port = m["port"].as_u64().unwrap_or(0);
        let address = format!("{host}:{port}");
        let hosts = strings(&m["hosts"]);
        let ai = &self.status["ai"];
        let provider = if ai["available"] != true {
            "利用不可".to_owned()
        } else if ai["device"] == "DirectML" {
            "GPU 優先 · DirectML".to_owned()
        } else {
            ai["device"].as_str().unwrap_or("CPU").to_owned()
        };
        // Heading: server state and its main action.
        rows.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(
                                    div()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .child("モバイルサーバー"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .px_2()
                                        .rounded_md()
                                        .bg(rgb(if enabled { 0x1f6f43 } else { super::BTN() }))
                                        .child(if enabled { "稼働中" } else { "停止中" }),
                                ),
                        )
                        .child(
                            div().text_xs().text_color(rgb(DIM())).child(format!(
                                "この PC で RAW 現像　·　AI ノイズ除去　{provider}"
                            )),
                        ),
                )
                .child(if enabled {
                    button("ph-stop", "サーバーを停止", false)
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.phone_do("stop", json!({"action":"stop"}));
                            cx.notify();
                        }))
                        .into_any_element()
                } else {
                    button("ph-status", "再検出", false)
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.phone_do("status", json!({"action":"status"}));
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .into_any_element(),
        );
        if enabled {
            rows.push(
                div()
                    .text_sm()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(format!("HTTPS {address}　{}", network(&m, &host)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(DIM()))
                            .child(format!("証明書 SHA-256　{}", text(&m, "fingerprint"))),
                    )
                    .into_any_element(),
            );
            rows.push(self.switch_panel(&m, cx));
            if m["devices"].as_array().is_some_and(|d| !d.is_empty())
                && host != "127.0.0.1"
                && hosts.contains(&host)
            {
                rows.push(note(&format!(
                    "登録済みの Android では「接続先の IP・ポートを変更」に {address} を入力し、「確認して保存」を押すと再登録せずに接続先を変更できます。"
                )));
            }
            rows.push(self.invitation(&m, cx));
        } else {
            rows.push(self.connection(&m, cx));
        }
        rows.push(self.devices(&m, cx));
        if enabled {
            rows.push(note(
                "ウィンドウを閉じてもサーバーは動作します。停止しても端末の登録は残ります。",
            ));
        }
        rows.push(self.phone_footer(true, cx));
        rows
    }

    fn phone_footer(&self, _ready: bool, cx: &mut Context<Self>) -> AnyElement {
        let error = match &self.dialog {
            Some(Dialog::Phone(d)) => d.error.clone(),
            _ => String::new(),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .mt_2()
            .when(!error.is_empty(), |d| {
                d.child(div().text_sm().text_color(rgb(0xff8a80)).child(error))
            })
            .child(div().flex().flex_row().child(div().flex_1()).child(
                button("dialog-close", "閉じる", false).on_click(cx.listener(|v, _, _, cx| {
                    if matches!(&v.dialog, Some(Dialog::Phone(d)) if d.pending) {
                        return;
                    }
                    v.dialog = None;
                    cx.notify();
                })),
            ))
            .into_any_element()
    }

    fn connection(&self, m: &V, cx: &mut Context<Self>) -> AnyElement {
        let Some(Dialog::Phone(d)) = &self.dialog else {
            return div().into_any_element();
        };
        let hosts = strings(&m["hosts"]);
        let mut chips = div().flex().flex_row().flex_wrap().gap_1();
        for (i, h) in hosts.iter().enumerate() {
            let on = *h == d.host;
            let h2 = h.clone();
            chips = chips.child(
                div()
                    .id(("ph-host", i))
                    .px_2()
                    .py(px(3.))
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .bg(super::theme::control_colors(on).0)
                    .hover(move |s| s.bg(super::theme::control_colors(on).1))
                    .when(super::theme::STYLE_NOW() == super::theme::GLASS, |d| {
                        d.rounded_full()
                            .text_color(rgb(super::theme::control_colors(on).2))
                    })
                    .child(format!("{}　{h}", network(m, h)))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(Dialog::Phone(d)) = &mut v.dialog {
                            d.host = h2.clone();
                        }
                        cx.notify();
                    })),
            );
        }
        let guide = if tails(m).contains(&d.host) {
            format!("{TAIL_GUIDE} 外出先でも PC の電源を入れたままにしてください。")
        } else {
            "LAN ではスマートフォンと同じネットワークのアドレスを選びます。信頼できるネットワークでのみ開始してください。".to_owned()
        };
        let port = d.port.clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xs().text_color(rgb(DIM())).child("この PC の IP アドレス"))
            .child(chips)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(rgb(DIM())).child("ポート"))
                            .child(div().w(px(120.)).child(Input::new(&port).small())),
                    )
                    .child(
                        button("ph-start", "サーバーを開始", true).on_click(cx.listener(
                            move |v, _, _, cx| {
                                let Some(Dialog::Phone(d)) = &mut v.dialog else {
                                    return;
                                };
                                let typed = d.port.read(cx).value().trim().to_owned();
                                match typed.parse::<u16>() {
                                    Ok(p) if p >= 1024 && !d.host.is_empty() => {
                                        let host = d.host.clone();
                                        v.phone_do(
                                            "start",
                                            json!({"action":"start","host":host,"port":p}),
                                        );
                                    }
                                    _ => {
                                        d.error = "ポートは 1024 ～ 65535 で指定してください。".into();
                                    }
                                }
                                cx.notify();
                            },
                        )),
                    ),
            )
            .when(d.host == "127.0.0.1", |e| {
                e.child(div().text_xs().text_color(rgb(0xffb74d)).child(
                    "このアドレスではスマートフォンから接続できません。LAN または Tailscale のアドレスを選んでください。",
                ))
            })
            .child(note(&guide))
            .when(tails(m).is_empty(), |e| e.child(note(TAIL_MISSING)))
            .child(note(
                "登録した端末から、Lumen に追加した写真や接続中の Immich の写真を閲覧・編集・書き出しできます。",
            ))
            .into_any_element()
    }

    fn switch_panel(&self, m: &V, cx: &mut Context<Self>) -> AnyElement {
        let Some(Dialog::Phone(d)) = &self.dialog else {
            return div().into_any_element();
        };
        let hosts = tails(m);
        let host = text(m, "host");
        if hosts.contains(&host) {
            return div().into_any_element();
        }
        if hosts.is_empty() {
            return note(TAIL_MISSING);
        }
        if !d.switching {
            return div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(rgb(DIM()))
                        .child("外出先からは Tailscale で接続できます。"),
                )
                .child(
                    button("ph-ask", "Tailscale に切り替え", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            if let Some(Dialog::Phone(d)) = &mut v.dialog {
                                d.switching = true;
                            }
                            cx.notify();
                        },
                    )),
                )
                .into_any_element();
        }
        let to = hosts[0].clone();
        let port = m["port"].as_u64().unwrap_or(0);
        div()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(LINE()))
            .flex()
            .flex_col()
            .gap_1()
            .text_xs()
            .child(div().text_sm().font_weight(gpui::FontWeight::BOLD).child("Tailscale に切り替えますか？"))
            .child(TAIL_GUIDE)
            .child(format!("切り替え先　{to}:{port}"))
            .child("現在の接続と招待が終了します。登録済みの端末では接続先の IP アドレスを変更してください。")
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(div().flex_1())
                    .child(button("ph-cancel-switch", "キャンセル", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            if let Some(Dialog::Phone(d)) = &mut v.dialog {
                                d.switching = false;
                            }
                            cx.notify();
                        },
                    )))
                    .child(button("ph-switch", "切り替える", true).on_click(cx.listener(
                        move |v, _, _, cx| {
                            let from = v.phone["host"].clone();
                            v.phone_do("switch", json!({"host":to,"from":from}));
                            cx.notify();
                        },
                    ))),
            )
            .into_any_element()
    }

    fn invitation(&self, m: &V, cx: &mut Context<Self>) -> AnyElement {
        let Some(Dialog::Phone(d)) = &self.dialog else {
            return div().into_any_element();
        };
        let host = text(m, "host");
        if !strings(&m["hosts"]).contains(&host) {
            return note(
                "稼働中のアドレスが見つかりません。接続を確認するか、停止して別のアドレスを選んでください。",
            );
        }
        let expires = m["invite"]["expiresAt"].as_u64().unwrap_or(0);
        let now = clock();
        let qr = self.phone_qr.as_ref().map(|(_, i)| i.clone());
        if expires <= now || qr.is_none() {
            let (title, body) = if d.completed.is_empty() {
                (
                    "新しい端末を登録".to_owned(),
                    "有効な招待はありません。次の端末には新しい招待が必要です。",
                )
            } else {
                (
                    format!("{} を登録しました", d.completed),
                    "Android 版 Lumen で写真を開けます。",
                )
            };
            return div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(gpui::FontWeight::BOLD).child(title))
                        .child(note(body)),
                )
                .child(
                    button("ph-invite", "招待を作成", true).on_click(cx.listener(|v, _, _, cx| {
                        v.phone_do("invite", json!({"action":"invite"}));
                        cx.notify();
                    })),
                )
                .into_any_element();
        }
        let left = expires - now;
        let place = if tails(m).contains(&host) {
            TAIL_GUIDE
        } else if host == "127.0.0.1" {
            "このアドレスは PC 内でのテスト用です。実機で使う場合は LAN または Tailscale を選んでください。"
        } else {
            "スマートフォンをこの PC と同じ LAN に接続します。"
        };
        let url = text(&m["invite"], "url");
        div()
            .flex()
            .flex_row()
            .gap_3()
            .children(qr.map(|q| img(q).size(px(168.)).flex_none()))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_xs()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .child(div().flex_1().text_sm().font_weight(gpui::FontWeight::BOLD).child("スマートフォンを登録"))
                            .child(
                                div()
                                    .text_color(rgb(if left < 60 { 0xffb74d } else { DIM() }))
                                    .child(format!("残り {}分 {:02}秒", left / 60, left % 60)),
                            ),
                    )
                    .child(div().text_color(rgb(TEXT())).child(place))
                    .child(div().text_color(rgb(TEXT())).child(
                        "Android 版 Lumen の「QR コードを読み取る」を使うか、「招待リンク」にリンクを貼り付けて「接続」を押します。",
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(button("ph-copy", "招待リンクをコピー", false).on_click(
                                cx.listener(move |v, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                                    v.toast("招待リンクをコピーしました。ほかの人には共有しないでください。");
                                    cx.notify();
                                }),
                            ))
                            .child(button("ph-reissue", "再発行", false).on_click(cx.listener(
                                |v, _, _, cx| {
                                    v.phone_do("invite", json!({"action":"invite"}));
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(div().text_color(rgb(DIM())).child(
                        "招待は 1 回限りです。コードやリンクを他の人に見せないでください。",
                    )),
            )
            .into_any_element()
    }

    fn devices(&self, m: &V, cx: &mut Context<Self>) -> AnyElement {
        let Some(Dialog::Phone(d)) = &self.dialog else {
            return div().into_any_element();
        };
        let list = m["devices"].as_array().cloned().unwrap_or_default();
        let mut col = div().flex().flex_col().gap_1().mt_2().child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::BOLD)
                .child(format!("登録済みの端末　{}", list.len())),
        );
        if list.is_empty() {
            return col
                .child(note("登録された端末はありません。"))
                .into_any_element();
        }
        for (i, dev) in list.iter().enumerate() {
            let id = text(dev, "id");
            let confirming = d.remove == id && !id.is_empty();
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .py_1()
                .border_t_1()
                .border_color(rgb(LINE()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().text_sm().child(text(dev, "name")))
                        .child(div().text_xs().text_color(rgb(DIM())).child(format!(
                            "{} に登録",
                            device_time(dev["createdAt"].as_i64().unwrap_or(0))
                        ))),
                );
            if confirming {
                let id2 = id.clone();
                row = row
                    .child(div().text_xs().child("登録を解除しますか？"))
                    .child(
                        button(format!("ph-keep-{i}"), "キャンセル", false).on_click(cx.listener(
                            |v, _, _, cx| {
                                if let Some(Dialog::Phone(d)) = &mut v.dialog {
                                    d.remove.clear();
                                }
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        button(format!("ph-revoke-{i}"), "解除する", false)
                            .bg(rgb(0x8a2b2b))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.phone_do("revoke", json!({"action":"revoke","id":id2}));
                                cx.notify();
                            })),
                    );
            } else {
                row = row.child(
                    button(format!("ph-remove-{i}"), "登録を解除", false).on_click(cx.listener(
                        move |v, _, _, cx| {
                            if let Some(Dialog::Phone(d)) = &mut v.dialog {
                                d.remove = id.clone();
                            }
                            cx.notify();
                        },
                    )),
                );
            }
            col = col.child(row);
        }
        col.into_any_element()
    }
}

fn strings_ids(m: &V) -> Vec<String> {
    m["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| text(d, "id"))
        .collect()
}

fn note(t: &str) -> AnyElement {
    div()
        .text_xs()
        .text_color(rgb(DIM()))
        .child(t.to_owned())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{network, tails};
    use serde_json::json;

    #[test]
    fn tailscale_only_from_detected_interfaces() {
        let m = json!({"hosts":["192.168.1.5","100.64.0.2","127.0.0.1"],"tailscaleHosts":["100.64.0.2","100.64.0.9"]});
        assert_eq!(tails(&m), vec!["100.64.0.2"]);
        assert_eq!(network(&m, "100.64.0.2"), "Tailscale");
        assert_eq!(network(&m, "192.168.1.5"), "LAN");
        assert_eq!(network(&m, "127.0.0.1"), "この PC のみ");
        assert_eq!(network(&m, "100.64.0.9"), "未接続");
    }

    #[test]
    fn invitation_qr_has_quiet_zone() {
        let code = qrcode::QrCode::new(b"lumen://pair#v1~1.2.3.4~47640~pin~code").unwrap();
        let w = code.width();
        assert!(super::qr_image("lumen://pair#v1~1.2.3.4~47640~pin~code").is_some());
        assert_eq!(code.to_colors()[0], qrcode::Color::Dark, "finder corner");
        assert!(w >= 21);
    }
}
