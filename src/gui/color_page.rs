//! The colour page of the GPUI editor, laid out as the browser's
//! `static/grade-page.js`: the viewer beside the node graph, the clips, the
//! tool tabs, then the primary wheels, one secondary tool and the scopes.
use super::develop::spec;
use super::grade::WHEELS;
use super::render::bgra_rgba;
use super::scopes::SCOPES;
use super::tools::{Tool, icon};
use super::{BTN, BTN_HOVER, DIM, LINE, Lumen, TEXT, Want};
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, MouseButton, MouseDownEvent, ObjectFit, PathBuilder,
    Pixels, Point, RenderImage, SharedString, Window, canvas, div, img, point, prelude::*, px,
    relative, rgb, rgba,
};
use serde_json::{Value as V, json};
use std::sync::Arc;

/// A number field: key, label, and (min, max, step, default).
type Field = (&'static str, &'static str, (f64, f64, f64, f64));

/// The primaries' wheel axes on screen (y down), as `grade-tools.js`:
/// red up, green lower left, blue lower right.
const AXIS: [[f32; 2]; 3] = [[0., -1.], [-0.866_025_4, 0.5], [0.866_025_4, 0.5]];
/// Number colours: master, red, green, blue.
const TRIM: [u32; 4] = [0xe5e5e6, 0xfc746c, 0x78d184, 0x68a7ff];
/// The secondary tools, in the browser's order, with `grade_tab` numbers.
const SECOND: [(usize, &str, &str); 7] = [
    (1, "pen-tool", "カーブ"),
    (2, "palette", "色相別"),
    (6, "aperture", "ワーパー"),
    (4, "pipette", "クオリファイアー"),
    (5, "circle-dashed", "ウィンドウ"),
    (3, "sliders-vertical", "RGBミキサー"),
    (7, "grid-3x3", "LUT・ギャラリー"),
];
const DISK: f32 = 138.;
const BOTTOM_H: f32 = 352.;
const NODE_W: f32 = 104.;
const NODE_H: f32 = 72.;
const COL: f32 = 150.;
const ROW: f32 = 96.;

pub(super) struct WheelDrag {
    wheel: usize,
    from: [f32; 2],
    start: [f32; 2],
    near: bool,
}

pub(super) struct Scrub {
    key: String,
    name: &'static str,
    x0: f32,
    base: f64,
    step: f64,
    min: f64,
    max: f64,
    dirty: bool,
}

/// The colour wheel as the browser paints it: a conic hue ring under a grey
/// centre that thins outwards, with quarter rings and a cross.
fn wheel_image(size: u32) -> Arc<RenderImage> {
    const HUES: [u32; 7] = [
        0xff524b, 0xed48cb, 0x5145ff, 0x27def7, 0x48e665, 0xefe756, 0xff524b,
    ];
    const GREY: [(f32, f32); 5] = [
        (0., 1.),
        (0.24, 0.867),
        (0.66, 0.549),
        (0.94, 0.314),
        (0.95, 0.),
    ];
    let ch = |c: u32, s: u32| ((c >> s) & 255) as f32;
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let half = size as f32 / 2.;
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - half;
            let dy = y as f32 + 0.5 - half;
            let dist = dx.hypot(dy);
            let cover = (half - dist + 0.5).clamp(0., 1.);
            if cover <= 0. {
                continue;
            }
            let r = dist / half;
            let mut turn = dx.atan2(-dy).to_degrees();
            if turn < 0. {
                turn += 360.;
            }
            let seg = ((turn / 60.) as usize).min(5);
            let t = (turn - seg as f32 * 60.) / 60.;
            let mut c = [16, 8, 0].map(|s| lerp(ch(HUES[seg], s), ch(HUES[seg + 1], s), t));
            let grey = GREY.windows(2).find(|w| r <= w[1].0).map_or(0., |w| {
                lerp(w[0].1, w[1].1, (r - w[0].0) / (w[1].0 - w[0].0))
            });
            for (k, s) in [16, 8, 0].iter().enumerate() {
                c[k] = lerp(c[k], ch(0x383a3e, *s), grey);
            }
            let mut over = |col: u32, a: f32| {
                for (k, s) in [16, 8, 0].iter().enumerate() {
                    c[k] = lerp(c[k], ch(col, *s), a);
                }
            };
            let px1 = 1. / half;
            for ring in [0.25, 0.5, 0.75] {
                if (r - ring).abs() < px1 * 0.7 {
                    over(0xe9ecff, 0.12);
                }
            }
            if r < 0.96 && (dx.abs() < 0.6 || dy.abs() < 0.6) {
                over(0xe5e8ef, 0.33);
            }
            if (r - 0.944).abs() < px1 * 0.8 {
                over(0x121316, 0.52);
            }
            let i = ((y * size + x) * 4) as usize;
            out[i] = c[0] as u8;
            out[i + 1] = c[1] as u8;
            out[i + 2] = c[2] as u8;
            out[i + 3] = (cover * 255.) as u8;
        }
    }
    bgra_rgba(size, size, &out)
}

fn decimals(step: f64) -> usize {
    if step >= 1. {
        0
    } else if step >= 0.1 {
        1
    } else if step >= 0.01 {
        2
    } else {
        3
    }
}

fn ids(v: &V) -> Vec<u64> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_u64()).collect())
        .unwrap_or_default()
}

/// Each node's column (1 = reads the photo) and row, then the deepest column
/// and the tallest column's height.
fn layout(g: &V) -> (Vec<(usize, usize)>, usize, usize) {
    let nodes = g["nodes"].as_array().cloned().unwrap_or_default();
    let id_at = |id: u64| nodes.iter().position(|n| n["id"].as_u64() == Some(id));
    let mut depth: Vec<Option<usize>> = vec![None; nodes.len()];
    fn walk(
        i: usize,
        nodes: &[V],
        depth: &mut Vec<Option<usize>>,
        id_at: &dyn Fn(u64) -> Option<usize>,
        guard: usize,
    ) -> usize {
        if let Some(d) = depth[i] {
            return d;
        }
        let mut d = 1;
        if guard < 64 {
            for id in ids(&nodes[i]["inputs"]) {
                if let Some(j) = id_at(id).filter(|&j| j != i) {
                    d = d.max(walk(j, nodes, depth, id_at, guard + 1) + 1);
                }
            }
        }
        depth[i] = Some(d);
        d
    }
    for i in 0..nodes.len() {
        walk(i, &nodes, &mut depth, &id_at, 0);
    }
    let mut rows = std::collections::HashMap::<usize, usize>::new();
    let mut out = Vec::new();
    for d in depth.iter().map(|d| d.unwrap_or(1)) {
        let r = rows.entry(d).or_default();
        out.push((d, *r));
        *r += 1;
    }
    let deepest = out.iter().map(|p| p.0).max().unwrap_or(1);
    let tallest = rows.values().copied().max().unwrap_or(1);
    (out, deepest, tallest)
}

impl Lumen {
    /// Whether the colour page takes the window in place of the editor.
    pub(super) fn color_page_on(&self) -> bool {
        self.tool == Tool::Grade && !self.grid && !self.clean && !self.cull && self.photo.is_some()
    }

    fn node_panel_width(&self, width: f32) -> f32 {
        (width * 0.4).clamp(360., 760.)
    }

    /// What sits right of the viewer on the colour page.
    pub(super) fn page_side_width(&self, width: f32) -> f32 {
        44. + if self.cp_nodes {
            self.node_panel_width(width)
        } else {
            0.
        }
    }

    pub(super) fn color_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.cp_scopes && self.page_scope_image.is_none() && self.last_rgb.is_some() {
            self.refresh_overlay(cx);
        }
        if self.wheel_img.is_none() {
            self.wheel_img = Some(wheel_image(280));
        }
        let width = f32::from(window.viewport_size().width);
        let gap = super::theme::floating();
        let card = super::theme::card::<gpui::Div>;
        let upper = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .when(gap, |d| d.gap_2())
            .child(card(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.view_bar(cx))
                    .child(self.viewer(cx)),
            ))
            .when(self.cp_nodes, |d| {
                d.child(card(
                    div()
                        .h_full()
                        .flex()
                        .child(self.node_panel(self.node_panel_width(width), cx)),
                ))
            })
            .child(card(div().h_full().flex().child(self.rail(cx))));
        let corrector = {
            let g = self.graph();
            g["nodes"][self.node_index(&g)]["type"] == "corrector"
        };
        let bottom: AnyElement =
            if corrector {
                div()
                    .h(px(BOTTOM_H))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .border_t_1()
                    .border_color(rgb(LINE()))
                    .child(self.primary_panel(cx))
                    .child(self.secondary_panel(cx))
                    .when(self.cp_scopes, |d| d.child(self.scope_panel(cx)))
                    .into_any_element()
            } else {
                div()
                    .h(px(BOTTOM_H))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .border_t_1()
                    .border_color(rgb(LINE()))
                    .child(
                        div().flex_1().p_4().text_sm().text_color(rgb(DIM())).child(
                            "ミキサーノードに補正はありません。補正ノードを選んでください。",
                        ),
                    )
                    .when(self.cp_scopes, |d| d.child(self.scope_panel(cx)))
                    .into_any_element()
            };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(gap, |d| d.gap_2())
            .child(upper)
            .when(self.cp_clips && self.strip, |d| {
                d.child(card(div().flex_none().child(self.strip_view(cx))))
            })
            .child(card(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(self.tab_row(corrector, cx))
                    .child(bottom),
            ))
            .into_any_element()
    }

    fn bar_button(
        &self,
        id: impl Into<SharedString>,
        glyph: &'static str,
        label: &'static str,
        on: bool,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id.into())
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .py(px(3.))
            .rounded_md()
            .text_xs()
            .cursor_pointer()
            .text_color(rgb(if on { TEXT() } else { DIM() }))
            .when(on, |d| d.bg(rgb(BTN())))
            .hover(|s| s.bg(rgb(BTN_HOVER())).text_color(rgb(TEXT())))
            .child(icon(glyph, 14.).text_color(rgb(if on { TEXT() } else { DIM() })))
            .when(!label.is_empty(), |d| d.child(label))
    }

    /// The bar over the viewer: view toggles left, panel toggles right.
    fn view_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h(px(32.))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .bg(super::theme::SURFACE())
            .border_b_1()
            .border_color(super::theme::PANEL_EDGE())
            .child(
                self.bar_button("cp-bypass", "eye-off", "全ノード オフ", self.grade_bypass)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.toggle_grade_view(false);
                        cx.notify();
                    })),
            )
            .child(
                self.bar_button("cp-matte", "contrast", "キー表示", self.grade_matte)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.toggle_grade_view(true);
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                self.bar_button("cp-prev", "chevron-left", "", false)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.step(-1);
                        cx.notify();
                    })),
            )
            .child(
                self.bar_button("cp-next", "chevron-right", "", false)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.step(1);
                        cx.notify();
                    })),
            )
            .child(div().w(px(1.)).h(px(18.)).mx_1().bg(rgb(LINE())))
            .child(
                self.bar_button("cp-nodes", "share-2", "ノード", self.cp_nodes)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.cp_nodes = !v.cp_nodes;
                        cx.notify();
                    })),
            )
            .child(
                self.bar_button("cp-clips", "film", "クリップ", self.cp_clips && self.strip)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.cp_clips = !(v.cp_clips && v.strip);
                        v.strip = true;
                        cx.notify();
                    })),
            )
            .child(
                self.bar_button("cp-scopes", "gauge", "スコープ", self.cp_scopes)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.cp_scopes = !v.cp_scopes;
                        v.refresh_overlay(cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    // ----- node graph -----------------------------------------------------

    fn node_panel(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let g = self.graph();
        let nodes = g["nodes"].as_array().cloned().unwrap_or_default();
        let sel = self.node_index(&g);
        let (places, deepest, tallest) = layout(&g);
        let w = 60. + (deepest + 1) as f32 * COL;
        let h = tallest as f32 * ROW + 40.;
        let mid = h / 2.;
        let mut per_col = std::collections::HashMap::<usize, usize>::new();
        for p in &places {
            *per_col.entry(p.0).or_default() += 1;
        }
        let centre = |i: usize| -> (f32, f32) {
            let (d, r) = places[i];
            let n = per_col[&d] as f32;
            (30. + d as f32 * COL, mid + (r as f32 - (n - 1.) / 2.) * ROW)
        };
        let id_at = |id: u64| nodes.iter().position(|n| n["id"].as_u64() == Some(id));
        // Connectors: (from, to) in the graph's own pixels.
        let mut edges: Vec<([f32; 2], [f32; 2])> = Vec::new();
        for (i, n) in nodes.iter().enumerate() {
            let (x, y) = centre(i);
            let ins = ids(&n["inputs"]);
            let count = ins.len().max(1) as f32;
            for (slot, id) in ins.iter().enumerate() {
                let to_y = y + (slot as f32 - (count - 1.) / 2.) * 22.;
                let from = match id_at(*id).filter(|_| *id != 0) {
                    Some(j) => {
                        let (fx, fy) = centre(j);
                        [fx + NODE_W / 2., fy]
                    }
                    None => [38., mid],
                };
                edges.push((from, [x - NODE_W / 2., to_y]));
            }
        }
        let out_x = 30. + (deepest + 1) as f32 * COL;
        if let Some(o) = g["output"].as_u64().and_then(id_at) {
            let (x, y) = centre(o);
            edges.push(([x + NODE_W / 2., y], [out_x - 8., mid]));
        }
        let wires = canvas(
            |_, _, _| (),
            move |b: Bounds<Pixels>, _, window, _| {
                for (a, z) in &edges {
                    let p = |q: [f32; 2]| point(b.origin.x + px(q[0]), b.origin.y + px(q[1]));
                    let bend = ((z[0] - a[0]) / 2.).max(20.);
                    let mut path = PathBuilder::stroke(px(1.5));
                    path.move_to(p(*a));
                    path.cubic_bezier_to(p(*z), p([a[0] + bend, a[1]]), p([z[0] - bend, z[1]]));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgba(0xb4b8c0b0));
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        let dot = |x: f32, label: &'static str| {
            div()
                .absolute()
                .left(px(x - 22.))
                .top(px(mid - 9.))
                .w(px(44.))
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .size(px(18.))
                        .rounded_full()
                        .border_2()
                        .border_color(rgb(0xc8ccd2))
                        .bg(rgb(0x3d5a45)),
                )
                .child(div().text_xs().text_color(rgb(DIM())).child(label))
        };
        let frame = self.frame.clone();
        let mut graph = div()
            .relative()
            .w(px(w))
            .h(px(h))
            .flex_none()
            .child(wires)
            .child(dot(30., "入力"))
            .child(dot(out_x, "出力"));
        for (i, n) in nodes.iter().enumerate() {
            let (x, y) = centre(i);
            let on = n["enabled"] != false;
            let mixer = n["type"] != "corrector";
            let picked = i == sel;
            let marked = n["params"].as_object().is_some_and(|m| !m.is_empty());
            let label = n["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| format!("{:02} {s}", i + 1))
                .unwrap_or_else(|| format!("{:02}", i + 1));
            let body: AnyElement = if mixer {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(rgb(DIM()))
                    .child(if n["type"] == "layer" {
                        "レイヤー"
                    } else {
                        "パラレル"
                    })
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(rgb(0x101012))
                    .overflow_hidden()
                    .children(frame.clone().map(|f| {
                        img(f)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .when(!on, |d| d.opacity(0.35))
                    }))
                    .into_any_element()
            };
            graph = graph.child(
                div()
                    .id(SharedString::from(format!("cp-node-{i}")))
                    .absolute()
                    .left(px(x - NODE_W / 2.))
                    .top(px(y - NODE_H / 2.))
                    .w(px(NODE_W))
                    .h(px(if mixer { 44. } else { NODE_H }))
                    .flex()
                    .flex_col()
                    .rounded_md()
                    .overflow_hidden()
                    .border_2()
                    .border_color(rgb(if picked { 0xf2553c } else { 0x4a4b50 }))
                    .bg(rgb(0x2a2b2f))
                    .cursor_pointer()
                    .child(body)
                    .child(
                        div()
                            .h(px(18.))
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .px_1()
                            .gap_1()
                            .text_xs()
                            .bg(rgb(0x1d1e21))
                            .text_color(rgb(if on { TEXT() } else { 0x6e6e6e }))
                            .child(div().flex_1().overflow_hidden().child(label))
                            .when(marked, |d| d.child("●"))
                            .when(!on, |d| d.child(icon("eye-off", 11.))),
                    )
                    .on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| {
                        v.grade_node = i;
                        if ev.click_count() >= 2 {
                            v.grade_change("ノードの有効化", window, cx, |v| {
                                v.graph_edit(|g| g["nodes"][i]["enabled"] = json!(!on));
                            });
                        }
                        v.sync_sliders(window, cx);
                        cx.notify();
                    })),
            );
        }
        let number = format!("No. {:02}", sel + 1);
        div()
            .w(px(width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(super::theme::SURFACE())
            .border_l_1()
            .border_color(super::theme::PANEL_EDGE())
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(rgb(LINE()))
                    .child(div().text_xs().text_color(rgb(DIM())).child("ノード"))
                    .child(div().flex_1().child(self.node_toolbar(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id("cp-graph")
                            .flex_1()
                            .min_w_0()
                            .overflow_scroll()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(graph),
                    )
                    .child(
                        div()
                            .id("cp-node-detail")
                            .w(px(190.))
                            .flex_none()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .border_l_1()
                            .border_color(rgb(LINE()))
                            .overflow_y_scroll()
                            .children(self.node_detail(cx)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(rgb(LINE()))
                    .text_xs()
                    .child(div().text_color(rgb(TEXT())).child(number))
                    .child(div().flex_1())
                    .child(div().text_color(rgb(DIM())).child("キー出力"))
                    .child(div().w(px(150.)).child(
                        self.bare_slider(spec("grade.@mix", "キー出力", 0., 100., 1., 100.), cx),
                    ))
                    .child(
                        div()
                            .w(px(38.))
                            .text_color(rgb(DIM()))
                            .child(format!("{:.0}%", self.node_mix())),
                    ),
            )
            .into_any_element()
    }

    // ----- tabs and panels ------------------------------------------------

    fn tab_row(&mut self, corrector: bool, cx: &mut Context<Self>) -> AnyElement {
        let second = self.second_tab();
        let mut row = div()
            .h(px(34.))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .bg(super::theme::SURFACE())
            .border_t_1()
            .border_color(super::theme::PANEL_EDGE())
            .child(self.bar_button("cp-tab-primary", "aperture", "プライマリー", corrector));
        for (tab, glyph, name) in SECOND {
            row = row.child(
                self.bar_button(
                    SharedString::from(format!("cp-tab-{tab}")),
                    glyph,
                    name,
                    corrector && tab == second,
                )
                .on_click(cx.listener(move |v, _, window, cx| {
                    v.grade_tab = tab;
                    v.sync_sliders(window, cx);
                    cx.notify();
                })),
            );
        }
        row.into_any_element()
    }

    /// The secondary tool: the side panel's tab, with the primaries (tab 0)
    /// shown as curves since the wheels are always on the page.
    fn second_tab(&self) -> usize {
        if self.grade_tab == 0 {
            1
        } else {
            self.grade_tab
        }
    }

    fn panel_head(&self, title: String, extra: Option<AnyElement>) -> gpui::Div {
        div()
            .h(px(28.))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .px_3()
            .border_b_1()
            .border_color(rgb(LINE()))
            .text_sm()
            .child(div().flex_1().text_color(rgb(TEXT())).child(title))
            .children(extra)
    }

    /// A number the pointer drags sideways, as the browser's number fields.
    fn num(
        &mut self,
        key: String,
        name: &'static str,
        range: (f64, f64, f64, f64),
        color: u32,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (min, max, step, def) = range;
        let v = self.grade_value(&key) as f64;
        let shown = format!("{v:.*}", decimals(step));
        let active = self.scrub.as_ref().is_some_and(|s| s.key == key);
        let down_key = key.clone();
        let reset_key = key.clone();
        div()
            .id(SharedString::from(format!("cp-num-{key}")))
            .w(px(width))
            .h(px(20.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .text_xs()
            .bg(rgb(if active { 0x3a3b40 } else { 0x1e1f22 }))
            .border_b_1()
            .border_color(rgb(color))
            .text_color(rgb(color))
            .cursor_ew_resize()
            .hover(|s| s.bg(rgb(0x2c2d31)))
            .child(shown)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
                    let base = v.grade_value(&down_key) as f64;
                    v.scrub = Some(Scrub {
                        key: down_key.clone(),
                        name,
                        x0: f32::from(ev.position.x),
                        base,
                        step,
                        min,
                        max,
                        dirty: false,
                    });
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| {
                if ev.click_count() < 2 {
                    return;
                }
                v.grade_change(name, window, cx, |v| v.grade_put(&reset_key, def));
            }))
            .into_any_element()
    }

    pub(super) fn scrub_move(&mut self, at: Point<Pixels>, fine: bool, cx: &mut Context<Self>) {
        let Some(s) = &mut self.scrub else { return };
        let distance = f32::from(at.x) - s.x0;
        if !s.dirty && distance.abs() < 2. {
            return;
        }
        s.dirty = true;
        let pace = if fine {
            s.step
        } else {
            s.step.max((s.max - s.min) / 360.)
        };
        let v = (s.base + distance as f64 * pace).clamp(s.min, s.max);
        let v = (v / s.step).round() * s.step;
        let key = s.key.clone();
        self.begin();
        self.grade_put(&key, v);
        self.send_render(Want::Live);
        cx.notify();
    }

    pub(super) fn scrub_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.scrub.take() else { return };
        if s.dirty {
            self.sync_sliders(window, cx);
            self.commit(s.name);
        }
        cx.notify();
    }

    /// A row of named number fields.
    fn fields(
        &mut self,
        list: &[Field],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div()
            .flex_none()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_1();
        for (key, name, range) in list {
            row = row.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(div().text_xs().text_color(rgb(DIM())).child(*name))
                    .child(self.num(format!("grade.{key}"), name, *range, 0xe5e5e6, 52., cx)),
            );
        }
        row.into_any_element()
    }

    fn primary_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let top = self.fields(
            &[
                ("temp", "色温度", (-100., 100., 0.1, 0.)),
                ("tint", "ティント", (-100., 100., 0.1, 0.)),
                ("contrast", "コントラスト", (0., 2., 0.001, 1.)),
                ("pivot", "ピボット", (0., 1., 0.001, 0.435)),
                ("exposure", "露光量", (-5., 5., 0.01, 0.)),
            ],
            cx,
        );
        let mut wheels = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .justify_around()
            .px_1()
            .border_t_1()
            .border_b_1()
            .border_color(rgb(LINE()));
        for (w, (k, name)) in WHEELS.iter().enumerate() {
            wheels = wheels.child(self.wheel_unit(w, k, name, cx));
        }
        let bottom = self.fields(
            &[
                ("vibrance", "カラーブースト", (-100., 100., 0.1, 0.)),
                ("shadows", "シャドウ", (-100., 100., 0.1, 0.)),
                ("highlights", "ハイライト", (-100., 100., 0.1, 0.)),
                ("saturation", "彩度", (0., 100., 0.1, 50.)),
                ("hue", "色相", (-180., 180., 0.1, 0.)),
            ],
            cx,
        );
        let reset = div()
            .id("cp-primary-reset")
            .cursor_pointer()
            .text_color(rgb(DIM()))
            .hover(|s| s.text_color(rgb(TEXT())))
            .child(icon("rotate-ccw", 14.))
            .on_click(cx.listener(|v, _, window, cx| {
                v.grade_change("プライマリーのリセット", window, cx, |v| {
                    for k in [
                        "lift",
                        "gamma",
                        "gain",
                        "offset",
                        "temp",
                        "tint",
                        "exposure",
                        "contrast",
                        "pivot",
                        "saturation",
                        "hue",
                        "vibrance",
                        "shadows",
                        "highlights",
                    ] {
                        v.grade_param_set(k, None);
                    }
                });
            }))
            .into_any_element();
        div()
            .w(relative(0.44))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(super::theme::SURFACE())
            .child(self.panel_head("プライマリー ・ カラーホイール".into(), Some(reset)))
            .child(top)
            .child(wheels)
            .child(bottom)
            .into_any_element()
    }

    fn wheel_xy(&self, k: &str) -> [f32; 2] {
        let p = self.grade_param(k);
        let mut xy = [0f32; 2];
        for (c, a) in AXIS.iter().enumerate() {
            let v = p[c].as_f64().unwrap_or(0.) as f32;
            xy[0] += a[0] * v * 4. / 3.;
            xy[1] += a[1] * v * 4. / 3.;
        }
        xy
    }

    fn wheel_unit(
        &mut self,
        w: usize,
        k: &'static str,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let [x, y] = self.wheel_xy(k);
        let len = x.hypot(y).max(1.);
        let (px_, py_) = (
            DISK / 2. + 0.47 * DISK * x / len,
            DISK / 2. + 0.47 * DISK * y / len,
        );
        let dragging = self.wheel_drag.as_ref().is_some_and(|d| d.wheel == w);
        let puck = if dragging { 14. } else { 10. };
        let cell = self.wheel_bounds[w].clone();
        let disk = div()
            .id(SharedString::from(format!("cp-wheel-{k}")))
            .size(px(DISK))
            .flex_none()
            .relative()
            .cursor_crosshair()
            .children(self.wheel_img.clone().map(|i| img(i).size_full()))
            .child(
                canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .left(px(px_ - puck / 2.))
                    .top(px(py_ - puck / 2.))
                    .size(px(puck))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(0xffffff))
                    .bg(rgba(0x191a1d80)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, ev: &MouseDownEvent, _, cx| v.wheel_down(w, ev.position, cx)),
            )
            .on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| {
                if ev.click_count() < 2 {
                    return;
                }
                v.grade_change(name, window, cx, |v| v.wheel_set(k, [0.; 3]));
            }));
        let range = match k {
            "gain" => (0., 2., 0.01, 1.),
            "offset" => (-75., 125., 0.01, 25.),
            _ => (-1., 1., 0.01, 0.),
        };
        let mut trims = div().flex().flex_row().gap(px(2.));
        for i in [3usize, 0, 1, 2] {
            trims = trims.child(self.num(
                format!("grade.{k}.{i}"),
                name,
                range,
                TRIM[(i + 1) % 4],
                34.,
                cx,
            ));
        }
        let (min, max, step, def) = range;
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .pt_1()
            .child(
                div()
                    .w(px(DISK))
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_center()
                            .text_color(rgb(TEXT()))
                            .child(name),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("cp-wheel-reset-{k}")))
                            .cursor_pointer()
                            .text_color(rgb(DIM()))
                            .hover(|s| s.text_color(rgb(TEXT())))
                            .child(icon("rotate-ccw", 12.))
                            .on_click(cx.listener(move |v, _, window, cx| {
                                v.grade_change(name, window, cx, |v| v.grade_param_set(k, None));
                            })),
                    ),
            )
            .child(disk)
            .child(trims)
            .child(div().w(px(DISK)).child(self.bare_slider(
                spec(
                    format!("grade.{k}.3"),
                    name,
                    min as f32,
                    max as f32,
                    step as f32,
                    def as f32,
                ),
                cx,
            )))
            .into_any_element()
    }

    /// Writes a wheel's red, green and blue, keeping its master.
    fn wheel_set(&mut self, k: &str, rgb3: [f64; 3]) {
        let mut a: Vec<f64> = self
            .grade_param(k)
            .as_array()
            .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.)).collect())
            .filter(|a: &Vec<f64>| a.len() == 4)
            .unwrap_or_else(|| vec![0.; 4]);
        a[..3].copy_from_slice(&rgb3);
        self.grade_param_set(k, a.iter().any(|v| *v != 0.).then(|| json!(a)));
    }

    /// The pointer in wheel units: 1 = the ring.
    fn wheel_uv(&self, w: usize, at: Point<Pixels>) -> [f32; 2] {
        let b = self.wheel_bounds[w].get();
        let size = f32::from(b.size.width).max(1.);
        let c = b.center();
        [
            f32::from(at.x - c.x) / (0.47 * size),
            f32::from(at.y - c.y) / (0.47 * size),
        ]
    }

    fn wheel_down(&mut self, w: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        let k = WHEELS[w].0;
        let from = self.wheel_uv(w, at);
        let start = self.wheel_xy(k);
        let size = f32::from(self.wheel_bounds[w].get().size.width);
        let near = (from[0] - start[0]).hypot(from[1] - start[1]) * size < 26.;
        self.begin();
        self.wheel_drag = Some(WheelDrag {
            wheel: w,
            from,
            start,
            near,
        });
        if !near {
            self.wheel_to(k, from);
        }
        cx.notify();
    }

    fn wheel_to(&mut self, k: &str, [x, y]: [f32; 2]) {
        let d = x.hypot(y).max(1.);
        let v = AXIS.map(|[u, w]| (((x * u + y * w) * 0.5 / d) as f64 * 1e6).round() / 1e6);
        self.wheel_set(k, v);
        self.send_render(Want::Live);
    }

    pub(super) fn wheel_move(&mut self, at: Point<Pixels>, fine: bool, cx: &mut Context<Self>) {
        let Some(d) = &self.wheel_drag else { return };
        let (w, from, start, near) = (d.wheel, d.from, d.start, d.near);
        let now = self.wheel_uv(w, at);
        let pace = if fine { 0.2 } else { 1. };
        let to = if near {
            [
                start[0] + (now[0] - from[0]) * pace,
                start[1] + (now[1] - from[1]) * pace,
            ]
        } else {
            now
        };
        self.wheel_to(WHEELS[w].0, to);
        cx.notify();
    }

    pub(super) fn wheel_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.wheel_drag.take() else {
            return;
        };
        self.sync_sliders(window, cx);
        self.commit(WHEELS[d.wheel].1);
        cx.notify();
    }

    fn secondary_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.second_tab();
        let name = SECOND.iter().find(|s| s.0 == tab).map_or("", |s| s.2);
        let mut rows = Vec::new();
        self.curve_edge = Some(250.);
        match tab {
            1 => self.grade_curves(&mut rows, cx),
            2 => self.hue_curves(&mut rows, cx),
            3 => self.rgb_mixer(&mut rows, cx),
            4 => self.qualifier(&mut rows, cx),
            5 => self.window_tab(&mut rows, cx),
            6 => self.warper(&mut rows, cx),
            _ => rows.extend(self.grade_library_rows(cx)),
        }
        self.curve_edge = None;
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(super::theme::SURFACE())
            .border_l_1()
            .border_color(super::theme::PANEL_EDGE())
            .child(self.panel_head(format!("{name} ・ カスタム"), None))
            .child(
                div()
                    .id("cp-second")
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .into_any_element()
    }

    fn scope_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut modes = div().flex().flex_row().gap_1();
        for (i, (name, _)) in SCOPES.iter().enumerate().skip(1) {
            let on = self.page_scope == i;
            modes = modes.child(
                div()
                    .id(SharedString::from(format!("cp-scope-{i}")))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .cursor_pointer()
                    .text_color(rgb(if on { TEXT() } else { DIM() }))
                    .when(on, |d| d.bg(rgb(BTN())))
                    .hover(|s| s.text_color(rgb(TEXT())))
                    .child(*name)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.page_scope = i;
                        v.refresh_overlay(cx);
                        cx.notify();
                    })),
            );
        }
        let vector = SCOPES[self.page_scope].1 == Some(2);
        let scale = div()
            .w(px(36.))
            .whitespace_nowrap()
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .pr_1()
            .text_xs()
            .text_color(rgb(DIM()))
            .children(
                ["1023", "768", "512", "256", "0"]
                    .into_iter()
                    .map(|t| div().child(t)),
            );
        let pic = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .rounded_sm()
            .bg(rgb(0x101012))
            .overflow_hidden()
            .children(self.page_scope_image.clone().map(|i| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(if vector {
                        img(i).size(px(BOTTOM_H - 60.))
                    } else {
                        img(i).size_full().object_fit(ObjectFit::Fill)
                    })
            }))
            .when(!vector, |d| {
                d.children((1..8).map(|k| {
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(relative(k as f32 / 8.))
                        .h(px(1.))
                        .bg(rgba(0xc5c9ce22))
                }))
            })
            .when(self.page_scope_image.is_none(), |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(rgb(DIM()))
                        .child("現像が終わると表示されます"),
                )
            });
        div()
            .w(relative(0.27))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(super::theme::SURFACE())
            .border_l_1()
            .border_color(super::theme::PANEL_EDGE())
            .child(self.panel_head("スコープ".into(), Some(modes.into_any_element())))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .p_2()
                    .when(!vector, |d| d.child(scale))
                    .child(pic),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_drag_round_trips_through_the_stored_values() {
        // A point inside the ring is stored and read back as the same place.
        let (x, y) = (0.3f32, -0.4f32);
        let d = x.hypot(y).max(1.);
        let v = AXIS.map(|[u, w]| (x * u + y * w) * 0.5 / d);
        let mut back = [0f32; 2];
        for (c, a) in AXIS.iter().enumerate() {
            back[0] += a[0] * v[c] * 4. / 3.;
            back[1] += a[1] * v[c] * 4. / 3.;
        }
        assert!((back[0] - x).abs() < 1e-5 && (back[1] - y).abs() < 1e-5);
        // Pushing towards red raises red and lowers the others.
        let red = AXIS.map(|[u, w]| 0. * u + -1. * w);
        assert!(red[0] > 0. && red[1] < 0. && red[2] < 0.);
    }

    #[test]
    fn nodes_are_laid_out_by_depth() {
        let g = json!({"nodes": [
            {"id": 1, "type": "corrector", "inputs": [0]},
            {"id": 2, "type": "corrector", "inputs": [1]},
            {"id": 3, "type": "corrector", "inputs": [1]},
            {"id": 4, "type": "parallel", "inputs": [2, 3]}
        ], "output": 4});
        let (places, deepest, tallest) = layout(&g);
        assert_eq!(places, vec![(1, 0), (2, 0), (2, 1), (3, 0)]);
        assert_eq!((deepest, tallest), (3, 2));
    }
}
