//! The node tree of the colour page, edited the way the browser's node
//! editor edits it: serial, parallel and layer nodes, rewiring inputs, the
//! output, swapping mixer inputs, renaming and deleting with mixers that
//! collapse. The browser draws a graph; here the selected node's inputs are
//! chosen from lists.

use super::tools::{Naming, icon};
use super::{ACCENT, DIM, Lumen, TEXT, button};
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px, rgb};
use serde_json::{Value as V, json};

const MAX_NODES: usize = 32;
pub(super) const BLENDS: [(&str, &str); 4] = [
    ("normal", "通常"),
    ("screen", "スクリーン"),
    ("multiply", "乗算"),
    ("softlight", "ソフトライト"),
];

fn id_of(n: &V) -> u64 {
    n["id"].as_u64().unwrap_or(0)
}

fn inputs(n: &V) -> Vec<u64> {
    n["inputs"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_u64()).collect())
        .unwrap_or_default()
}

fn head(n: &V) -> u64 {
    inputs(n).first().copied().unwrap_or(0)
}

pub(super) fn is_mixer(n: &V) -> bool {
    matches!(n["type"].as_str(), Some("parallel" | "layer"))
}

fn nodes(g: &V) -> Vec<V> {
    g["nodes"].as_array().cloned().unwrap_or_default()
}

/// Whether `id` reads, directly or not, from `look_for`.
pub(super) fn depends(g: &V, id: u64, look_for: u64) -> bool {
    let list = nodes(g);
    let mut todo = vec![id];
    let mut seen = std::collections::HashSet::new();
    while let Some(t) = todo.pop() {
        if t == look_for {
            return true;
        }
        if t == 0 || !seen.insert(t) {
            continue;
        }
        if let Some(n) = list.iter().find(|n| id_of(n) == t) {
            todo.extend(inputs(n));
        }
    }
    false
}

fn reroute(g: &mut V, from: u64, to: u64) {
    if let Some(list) = g["nodes"].as_array_mut() {
        for n in list {
            let ins: Vec<u64> = inputs(n)
                .into_iter()
                .map(|i| if i == from { to } else { i })
                .collect();
            n["inputs"] = json!(ins);
        }
    }
    if g["output"].as_u64() == Some(from) {
        g["output"] = json!(to);
    }
}

fn remove_node(g: &mut V, id: u64) {
    let Some(node) = nodes(g).into_iter().find(|n| id_of(n) == id) else {
        return;
    };
    let fallback = head(&node);
    if let Some(list) = g["nodes"].as_array_mut() {
        list.retain(|n| id_of(n) != id);
    }
    // A mixer drops the removed branch when the rest already leads to the
    // fallback, so it does not take the same source twice.
    let snapshot = g.clone();
    if let Some(list) = g["nodes"].as_array_mut() {
        for n in list.iter_mut() {
            let ins = inputs(n);
            if !is_mixer(n) || !ins.contains(&id) {
                continue;
            }
            let rest: Vec<u64> = ins.iter().copied().filter(|&i| i != id).collect();
            if rest.iter().any(|&r| depends(&snapshot, r, fallback)) {
                n["inputs"] = json!(rest);
            }
        }
    }
    reroute(g, id, fallback);
    // Mixers left with fewer than two distinct inputs disappear.
    loop {
        let empty = nodes(g).into_iter().find(|n| {
            let set: std::collections::HashSet<u64> = inputs(n).into_iter().collect();
            is_mixer(n) && set.len() < 2
        });
        let Some(e) = empty else { break };
        let eid = id_of(&e);
        if let Some(list) = g["nodes"].as_array_mut() {
            list.retain(|n| id_of(n) != eid);
        }
        reroute(g, eid, head(&e));
    }
}

fn new_id(g: &V, taken: &[u64]) -> u64 {
    let list = nodes(g);
    (1..)
        .find(|i| !taken.contains(i) && !list.iter().any(|n| id_of(n) == *i))
        .unwrap()
}

/// Runs a node command on the node `sel`: returns the new graph, the node
/// to select and the undo label, or a message.
pub(super) fn command(g: &V, sel: u64, key: &str) -> Result<(V, u64, &'static str), String> {
    let mut graph = g.clone();
    let list = nodes(&graph);
    let Some(node) = list.iter().find(|n| id_of(n) == sel).cloned() else {
        return Err("ノードが見つかりません。".into());
    };
    let mut focus = sel;
    let label: &'static str;
    match key {
        "serial" | "before" | "duplicate" | "parallel" | "layer" => {
            let branch = key == "parallel" || key == "layer";
            let users: Vec<V> = list
                .iter()
                .filter(|o| inputs(o).contains(&sel))
                .cloned()
                .collect();
            let append = key == "parallel"
                && users.len() == 1
                && users[0]["type"] == "parallel"
                && graph["output"].as_u64() != Some(sel);
            let extra = if branch && !append { 2 } else { 1 };
            if list.len() + extra > MAX_NODES {
                return Err("ノードは32個まで追加できます。".into());
            }
            let fresh_id = new_id(&graph, &[]);
            let mut fresh = json!({"id": fresh_id, "type": "corrector", "enabled": true,
                "mix": 1, "params": {}, "name": "", "inputs": [head(&node)]});
            label = match key {
                "serial" => "シリアルノードを追加",
                "before" => "前にシリアルノードを追加",
                "duplicate" => "選択したノードを複製",
                "parallel" => "パラレルノードを追加",
                _ => "レイヤーノードを追加",
            };
            if key == "before" {
                let arr = graph["nodes"].as_array_mut().unwrap();
                if let Some(n) = arr.iter_mut().find(|n| id_of(n) == sel) {
                    let mut ins = inputs(n);
                    if ins.is_empty() {
                        ins.push(fresh_id);
                    } else {
                        ins[0] = fresh_id;
                    }
                    n["inputs"] = json!(ins);
                }
            } else if append {
                let uid = id_of(&users[0]);
                let arr = graph["nodes"].as_array_mut().unwrap();
                if let Some(u) = arr.iter_mut().find(|n| id_of(n) == uid) {
                    let mut ins = inputs(u);
                    ins.push(fresh_id);
                    u["inputs"] = json!(ins);
                }
            } else if branch {
                let join_id = new_id(&graph, &[fresh_id]);
                let join = json!({"id": join_id, "type": key, "enabled": true,
                    "mix": if key == "layer" { 0.5 } else { 1.0 }, "blend": "normal",
                    "name": "", "inputs": [sel, fresh_id], "params": {}});
                reroute(&mut graph, sel, join_id);
                let arr = graph["nodes"].as_array_mut().unwrap();
                arr.push(fresh);
                arr.push(join);
                return Ok((graph, fresh_id, label));
            } else {
                if key == "duplicate" {
                    fresh = node.clone();
                    fresh["id"] = json!(fresh_id);
                    if let Some(o) = fresh.as_object_mut() {
                        o.remove("x");
                        o.remove("y");
                    }
                }
                fresh["inputs"] = json!([sel]);
                reroute(&mut graph, sel, fresh_id);
            }
            graph["nodes"].as_array_mut().unwrap().push(fresh);
            focus = fresh_id;
        }
        "output" => {
            graph["output"] = json!(sel);
            label = "選択したノードを出力につなぐ";
        }
        "swap" => {
            if !is_mixer(&node) {
                return Err(String::new());
            }
            let arr = graph["nodes"].as_array_mut().unwrap();
            if let Some(n) = arr.iter_mut().find(|n| id_of(n) == sel) {
                let mut ins = inputs(n);
                ins.reverse();
                n["inputs"] = json!(ins);
            }
            label = "入力を入れ替え";
        }
        "toggle" => {
            let arr = graph["nodes"].as_array_mut().unwrap();
            let mut on = false;
            if let Some(n) = arr.iter_mut().find(|n| id_of(n) == sel) {
                on = n["enabled"] == false;
                n["enabled"] = json!(on);
            }
            label = if on {
                "ノードを有効化"
            } else {
                "ノードを無効化"
            };
        }
        "reset" => {
            let arr = graph["nodes"].as_array_mut().unwrap();
            if let Some(n) = arr.iter_mut().find(|n| id_of(n) == sel) {
                let layer = n["type"] == "layer";
                n["params"] = json!({});
                n["enabled"] = json!(true);
                n["mix"] = json!(if layer { 0.5 } else { 1.0 });
                if layer {
                    n["blend"] = json!("normal");
                }
            }
            label = "選択したノードを初期化";
        }
        "delete" => {
            if list.len() == 1 {
                return Err("最後のノードは「初期化」で補正を消せます。".into());
            }
            remove_node(&mut graph, sel);
            if nodes(&graph).is_empty() {
                graph = json!({"nodes": [{"id": 1, "type": "corrector", "inputs": [0],
                    "enabled": true, "mix": 1, "params": {}}], "output": 1});
            }
            let h = head(&node);
            let after = nodes(&graph);
            focus = if after.iter().any(|n| id_of(n) == h) {
                h
            } else {
                graph["output"]
                    .as_u64()
                    .filter(|&o| o > 0)
                    .or_else(|| after.first().map(id_of))
                    .unwrap_or(1)
            };
            label = "ノードを削除";
        }
        _ => return Err(String::new()),
    }
    Ok((graph, focus, label))
}

/// Connects `from` (0 is the photo) to input `slot` of node `to`.
pub(super) fn connect(g: &V, from: u64, to: u64, slot: usize) -> Result<V, String> {
    let mut graph = g.clone();
    if depends(&graph, from, to) {
        return Err("接続がループするため、つなげません。".into());
    }
    let arr = graph["nodes"].as_array_mut().unwrap();
    let Some(n) = arr.iter_mut().find(|n| id_of(n) == to) else {
        return Err(String::new());
    };
    let mut ins = inputs(n);
    if ins.get(slot) == Some(&from) {
        return Err(String::new());
    }
    if ins.contains(&from) {
        return Err("この入力は接続済みです。".into());
    }
    if slot < ins.len() {
        ins[slot] = from;
    }
    n["inputs"] = json!(ins);
    Ok(graph)
}

pub(super) fn node_label(i: usize, n: &V) -> String {
    let name = n["name"].as_str().filter(|s| !s.is_empty());
    let kind = match n["type"].as_str() {
        Some("parallel") => "パラレルミキサー",
        Some("layer") => "レイヤーミキサー",
        _ => "カラー補正",
    };
    format!("{:02}  {}", i + 1, name.unwrap_or(kind))
}

impl Lumen {
    fn node_index_of(&self, g: &V, id: u64) -> usize {
        nodes(g).iter().position(|n| id_of(n) == id).unwrap_or(0)
    }

    pub(super) fn node_command(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let g = self.graph();
        let i = self.node_index(&g);
        let sel = id_of(&g["nodes"][i]);
        match command(&g, sel, key) {
            Ok((graph, focus, label)) => {
                let idx = self.node_index_of(&graph, focus);
                self.grade_change(label, window, cx, |v| {
                    v.graph_edit(|g| *g = graph);
                    v.grade_node = idx;
                });
            }
            Err(e) if !e.is_empty() => self.toast(e),
            Err(_) => {}
        }
        cx.notify();
    }

    fn node_connect(
        &mut self,
        from: u64,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let g = self.graph();
        let i = self.node_index(&g);
        let to = id_of(&g["nodes"][i]);
        match connect(&g, from, to, slot) {
            Ok(graph) => self.grade_change("ノードの接続を変更", window, cx, |v| {
                v.graph_edit(|g| *g = graph);
            }),
            Err(e) if !e.is_empty() => self.toast(e),
            Err(_) => {}
        }
        cx.notify();
    }

    pub(super) fn rename_node(&mut self, name: String) {
        let g = self.graph();
        let i = self.node_index(&g);
        let name: String = name.chars().take(40).collect();
        if g["nodes"][i]["name"].as_str().unwrap_or("") == name {
            return;
        }
        self.begin();
        self.graph_edit(|g| g["nodes"][i]["name"] = json!(name));
        self.commit("ノード名を変更");
    }

    /// The node toolbar: add and remove nodes, as the browser's node menu.
    pub(super) fn node_toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let g = self.graph();
        let n = nodes(&g).len();
        let tool = |id: &'static str, glyph: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py(px(3.))
                .rounded_md()
                .text_xs()
                .bg(rgb(super::BTN()))
                .text_color(rgb(if on { TEXT() } else { 0x5a5a5e }))
                .when(on, |d| {
                    d.cursor_pointer().hover(|s| s.bg(rgb(super::BTN_HOVER())))
                })
                .child(icon(glyph, 13.).text_color(rgb(if on { TEXT() } else { 0x5a5a5e })))
                .child(label)
        };
        let room = n < MAX_NODES;
        let room2 = n + 1 < MAX_NODES;
        let mut bar = div().flex().flex_row().flex_wrap().gap_1();
        for (key, glyph, label, on) in [
            ("serial", "plus", "シリアル", room),
            ("before", "arrow-left", "前に追加", room),
            ("parallel", "split-square-horizontal", "パラレル", room2),
            ("layer", "layers", "レイヤー", room2),
            ("duplicate", "copy", "複製", room),
            ("reset", "rotate-ccw", "初期化", true),
            ("delete", "trash-2", "削除", n > 1),
        ] {
            bar = bar.child(
                tool(
                    match key {
                        "serial" => "nd-serial",
                        "before" => "nd-before",
                        "parallel" => "nd-parallel",
                        "layer" => "nd-layer",
                        "duplicate" => "nd-dup",
                        "reset" => "nd-reset",
                        _ => "nd-delete",
                    },
                    glyph,
                    label,
                    on,
                )
                .when(on, |d| {
                    d.on_click(cx.listener(move |v, _, window, cx| v.node_command(key, window, cx)))
                }),
            );
        }
        bar.into_any_element()
    }

    /// The selected node's name, output, inputs and, for a layer, its blend.
    pub(super) fn node_detail(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let g = self.graph();
        let list = nodes(&g);
        let i = self.node_index(&g);
        let node = list[i].clone();
        let sel = id_of(&node);
        let is_output = g["output"].as_u64() == Some(sel);
        let small = |t: String| div().text_xs().text_color(rgb(DIM())).child(t);
        let chip = |id: String, name: String, on: bool| {
            div()
                .id(SharedString::from(id))
                .px_2()
                .py(px(2.))
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .bg(super::theme::control_colors(on).0)
                .hover(move |s| s.bg(super::theme::control_colors(on).1))
                .when(super::theme::STYLE_NOW() == super::theme::GLASS, |d| {
                    d.rounded_full()
                        .text_color(rgb(super::theme::control_colors(on).2))
                })
                .child(name)
        };
        let mut rows =
            vec![
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(button("nd-rename", "名前を変更", false).text_xs().on_click(
                        cx.listener(|v, _, window, cx| {
                            let g = v.graph();
                            let name = g["nodes"][v.node_index(&g)]["name"]
                                .as_str()
                                .unwrap_or("")
                                .to_owned();
                            v.start_naming(Naming::Node, name, window, cx);
                        }),
                    ))
                    .child(
                        button("nd-output", "出力につなぐ", is_output)
                            .text_xs()
                            .when(!is_output, |d| {
                                d.on_click(cx.listener(|v, _, window, cx| {
                                    v.node_command("output", window, cx)
                                }))
                            }),
                    )
                    .when(is_mixer(&node), |d| {
                        d.child(
                            button("nd-swap", "入力を入れ替え", false)
                                .text_xs()
                                .on_click(cx.listener(|v, _, window, cx| {
                                    v.node_command("swap", window, cx)
                                })),
                        )
                    })
                    .into_any_element(),
            ];
        rows.extend(self.name_row(Naming::Node, cx));
        // Each input chooses its source: the photo or a node that does not
        // read from this one.
        for (slot, current) in inputs(&node).into_iter().enumerate() {
            rows.push(
                small(if is_mixer(&node) {
                    format!("入力 {}", slot + 1)
                } else {
                    "入力".to_owned()
                })
                .mt_1()
                .into_any_element(),
            );
            let mut choices = div().flex().flex_row().flex_wrap().gap_1().child(
                chip(format!("nd-in-{slot}-0"), "入力画像".into(), current == 0).on_click(
                    cx.listener(move |v, _, window, cx| v.node_connect(0, slot, window, cx)),
                ),
            );
            for (k, other) in list.iter().enumerate() {
                let oid = id_of(other);
                if oid == sel || depends(&g, oid, sel) {
                    continue;
                }
                choices = choices.child(
                    chip(
                        format!("nd-in-{slot}-{oid}"),
                        format!("{:02}", k + 1),
                        current == oid,
                    )
                    .on_click(
                        cx.listener(move |v, _, window, cx| v.node_connect(oid, slot, window, cx)),
                    ),
                );
            }
            rows.push(choices.into_any_element());
        }
        if node["type"] == "layer" {
            let blend = node["blend"].as_str().unwrap_or("normal").to_owned();
            let mut row = div().flex().flex_row().flex_wrap().gap_1();
            for (k, name) in BLENDS {
                row = row.child(
                    chip(format!("nd-blend-{k}"), name.into(), blend == k).on_click(cx.listener(
                        move |v, _, window, cx| {
                            let i = v.node_index(&v.graph());
                            v.grade_change("レイヤーの合成方法", window, cx, |v| {
                                v.graph_edit(|g| g["nodes"][i]["blend"] = json!(k));
                            });
                        },
                    )),
                );
            }
            rows.push(small("合成方法".into()).mt_1().into_any_element());
            rows.push(row.into_any_element());
        }
        if !depends(&g, g["output"].as_u64().unwrap_or(0), sel) {
            rows.push(
                small("このノードは出力につながっていません。".into())
                    .mt_1()
                    .into_any_element(),
            );
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> V {
        json!({"nodes": [{"id": 1, "type": "corrector", "inputs": [0], "enabled": true,
            "mix": 1, "params": {}}], "output": 1})
    }

    #[test]
    fn serial_parallel_layer_and_delete_match_the_browser() {
        let (g, f, _) = command(&one(), 1, "serial").unwrap();
        assert_eq!(f, 2);
        assert_eq!(g["output"], 2);
        assert_eq!(g["nodes"][1]["inputs"], json!([1]));
        // A parallel branch: 1 and a fresh node from 1's source join in a mixer.
        let (g, f, _) = command(&one(), 1, "parallel").unwrap();
        assert_eq!(f, 2);
        assert_eq!(g["nodes"][1]["inputs"], json!([0]));
        assert_eq!(g["nodes"][2]["type"], "parallel");
        assert_eq!(g["nodes"][2]["inputs"], json!([1, 2]));
        assert_eq!(g["output"], 3);
        // A second parallel from the branch adds to the same mixer.
        let (g2, _, _) = command(&g, 2, "parallel").unwrap();
        assert_eq!(g2["nodes"][2]["inputs"], json!([1, 2, 4]));
        // Deleting one branch collapses the mixer.
        let (g3, _, _) = command(&g, 2, "delete").unwrap();
        assert_eq!(g3["nodes"].as_array().unwrap().len(), 1);
        assert_eq!(g3["output"], 1);
        // Layers start half mixed and swap their inputs.
        let (g, _, _) = command(&one(), 1, "layer").unwrap();
        assert_eq!(g["nodes"][2]["mix"], 0.5);
        let (g, _, _) = command(&g, 3, "swap").unwrap();
        assert_eq!(g["nodes"][2]["inputs"], json!([2, 1]));
        // Loops are refused.
        let (s, _, _) = command(&one(), 1, "serial").unwrap();
        assert!(connect(&s, 2, 1, 0).is_err());
        assert!(command(&one(), 1, "delete").is_err());
    }
}
