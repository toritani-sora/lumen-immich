//! Lightroom-style controls: a slider with a coloured track, the tone curve,
//! the colour wheel and the histogram.
use super::ACCENT;
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};
use lumen_engine::tone_curve;

#[derive(Default)]
pub(crate) struct Change {
    /// The value moved during this frame.
    pub moving: bool,
    /// A change is complete (release, typed value, reset).
    pub done: bool,
    pub started: bool,
}

pub(crate) struct SliderSpec<'a> {
    pub name: &'a str,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub def: f64,
    pub gradient: &'a [Color32],
}

fn decimals(step: f64) -> usize {
    if step >= 1. {
        0
    } else if step >= 0.1 {
        1
    } else {
        2
    }
}

/// A labelled slider. Double-click the label or track to reset.
pub(crate) fn slider(ui: &mut egui::Ui, spec: &SliderSpec, value: &mut f64) -> Change {
    let mut ch = Change::default();
    let width = ui.available_width();
    ui.horizontal(|ui| {
        let label = ui.add(
            egui::Label::new(egui::RichText::new(spec.name).color(Color32::from_gray(210)))
                .sense(Sense::click()),
        );
        if label.double_clicked() && *value != spec.def {
            *value = spec.def;
            ch.done = true;
            ch.started = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut v = *value;
            let d = egui::DragValue::new(&mut v)
                .range(spec.min..=spec.max)
                .speed(spec.step.max((spec.max - spec.min) / 400.))
                .fixed_decimals(decimals(spec.step));
            let r = ui.add_sized([52., 20.], d);
            if r.drag_started() || r.gained_focus() {
                ch.started = true;
            }
            if r.changed() && v != *value {
                *value = v;
                ch.started = true;
                if r.dragged() {
                    ch.moving = true
                } else {
                    ch.done = true
                }
            }
            if r.drag_stopped() || r.lost_focus() {
                ch.done = true;
            }
        });
    });
    let (rect, res) = ui.allocate_exact_size(vec2(width, 16.), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 12., 3.));
    let painter = ui.painter();
    let frac = |v: f64| ((v - spec.min) / (spec.max - spec.min)).clamp(0., 1.) as f32;
    if spec.gradient.len() >= 2 {
        let mut mesh = Mesh::default();
        let n = spec.gradient.len() - 1;
        for (i, c) in spec.gradient.iter().enumerate() {
            let x = track.left() + track.width() * i as f32 / n as f32;
            mesh.colored_vertex(pos2(x, track.top() - 0.5), *c);
            mesh.colored_vertex(pos2(x, track.bottom() + 0.5), *c);
            if i > 0 {
                let k = (i * 2) as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k, k + 1);
            }
        }
        painter.add(Shape::mesh(mesh));
    } else {
        painter.rect_filled(track, 2, Color32::from_gray(70));
        let a = track.left() + track.width() * frac(spec.def);
        let b = track.left() + track.width() * frac(*value);
        painter.rect_filled(
            Rect::from_min_max(pos2(a.min(b), track.top()), pos2(a.max(b), track.bottom())),
            2,
            ACCENT.linear_multiply(0.8),
        );
    }
    let x = track.left() + track.width() * frac(*value);
    let active = res.dragged() || res.hovered();
    painter.circle(
        pos2(x, track.center().y),
        if active { 7. } else { 6. },
        Color32::from_gray(if active { 250 } else { 225 }),
        Stroke::new(1., Color32::from_gray(40)),
    );
    if res.drag_started() || res.clicked() {
        ch.started = true;
    }
    if (res.dragged() || res.clicked())
        && let Some(pos) = res.interact_pointer_pos()
    {
        let fine = ui.input(|i| i.modifiers.shift);
        let mut v = if fine && res.dragged() {
            *value + res.drag_delta().x as f64 / track.width() as f64 * (spec.max - spec.min) * 0.1
        } else {
            spec.min
                + ((pos.x - track.left()) / track.width()).clamp(0., 1.) as f64
                    * (spec.max - spec.min)
        };
        v = (v / spec.step).round() * spec.step;
        v = v.clamp(spec.min, spec.max);
        if (v - *value).abs() > 1e-9 {
            *value = v;
            ch.moving = true;
        }
        if res.clicked() {
            ch.done = true;
        }
    }
    if res.drag_stopped() {
        ch.done = true;
    }
    if res.double_clicked() {
        *value = spec.def;
        ch.done = true;
        ch.started = true;
    }
    ch
}

pub(crate) fn histogram(ui: &mut egui::Ui, bins: &[[u32; 256]; 3]) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 90.), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6, Color32::from_rgb(20, 20, 22));
    let max = bins
        .iter()
        .flat_map(|b| b[2..253].iter())
        .copied()
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let colors = [
        Color32::from_rgba_unmultiplied(220, 60, 64, 110),
        Color32::from_rgba_unmultiplied(70, 200, 80, 110),
        Color32::from_rgba_unmultiplied(70, 110, 240, 110),
    ];
    for (c, bin) in colors.iter().zip(bins) {
        let mut mesh = Mesh::default();
        for j in 0..256 {
            let avg = (bin[j] + bin[j.saturating_sub(1)] + bin[(j + 1).min(255)]) as f32 / 3.;
            let h = rect.height() * (avg / max).powf(0.57).min(1.) * 0.96;
            let x = rect.left() + rect.width() * j as f32 / 255.;
            mesh.colored_vertex(pos2(x, rect.bottom()), *c);
            mesh.colored_vertex(pos2(x, rect.bottom() - h), *c);
            if j > 0 {
                let k = (j * 2) as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k, k + 1);
            }
        }
        painter.add(Shape::mesh(mesh));
    }
}

fn curve_knots(points: &[[f64; 2]]) -> Vec<tone_curve::Knot> {
    let mut knots: Vec<tone_curve::Knot> = if points.len() >= 2 {
        points.iter().map(|p| [p[0], p[1], 0.]).collect()
    } else {
        vec![[0., 0., 0.], [1., 1., 0.]]
    };
    let n = tone_curve::fit(&mut knots).len();
    knots.truncate(n);
    knots
}

fn curve_at(k: &[tone_curve::Knot], x: f64) -> f64 {
    if k.is_empty() {
        return x;
    }
    if x <= k[0][0] {
        return k[0][1];
    }
    for w in k.windows(2) {
        let ([x0, y0, m0], [x1, y1, m1]) = (w[0], w[1]);
        if x <= x1 {
            let h = x1 - x0;
            let t = (x - x0) / h;
            let (t2, t3) = (t * t, t * t * t);
            return (2. * t3 - 3. * t2 + 1.) * y0
                + (t3 - 2. * t2 + t) * h * m0
                + (-2. * t3 + 3. * t2) * y1
                + (t3 - t2) * h * m1;
        }
    }
    k[k.len() - 1][1]
}

/// Edits a curve in place. Click adds a point, drag moves it, right-click removes.
pub(crate) fn curve(ui: &mut egui::Ui, points: &mut Vec<[f64; 2]>, color: Color32) -> Change {
    let mut ch = Change::default();
    let size = ui.available_width().min(300.);
    let (rect, res) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4, Color32::from_rgb(22, 22, 24));
    for i in 1..4 {
        let t = i as f32 / 4.;
        let g = Stroke::new(1., Color32::from_gray(55));
        painter.line_segment(
            [
                pos2(rect.left() + rect.width() * t, rect.top()),
                pos2(rect.left() + rect.width() * t, rect.bottom()),
            ],
            g,
        );
        painter.line_segment(
            [
                pos2(rect.left(), rect.top() + rect.height() * t),
                pos2(rect.right(), rect.top() + rect.height() * t),
            ],
            g,
        );
    }
    painter.line_segment(
        [rect.left_bottom(), rect.right_top()],
        Stroke::new(1., Color32::from_gray(45)),
    );
    if points.len() < 2 {
        *points = vec![[0., 0.], [1., 1.]];
    }
    let to_screen = |x: f64, y: f64| {
        pos2(
            rect.left() + x as f32 * rect.width(),
            rect.bottom() - y as f32 * rect.height(),
        )
    };
    let to_norm = |p: Pos2| {
        (
            ((p.x - rect.left()) / rect.width()).clamp(0., 1.) as f64,
            ((rect.bottom() - p.y) / rect.height()).clamp(0., 1.) as f64,
        )
    };
    let drag_id = res.id.with("knot");
    if res.drag_started()
        && let Some(pos) = res.interact_pointer_pos()
    {
        let (x, y) = to_norm(pos);
        let near = points
            .iter()
            .enumerate()
            .map(|(i, p)| (i, ((p[0] - x).powi(2) + (p[1] - y).powi(2)).sqrt()))
            .filter(|(_, d)| *d < 0.05)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        let index = match near {
            Some(i) => i,
            None if points.len() < tone_curve::MAX_KNOTS => {
                points.push([x, y]);
                points.sort_by(|a, b| a[0].total_cmp(&b[0]));
                points.iter().position(|p| p[0] == x).unwrap_or(0)
            }
            None => usize::MAX,
        };
        ui.ctx().data_mut(|d| d.insert_temp(drag_id, index));
        ch.started = true;
    }
    if res.dragged()
        && let Some(pos) = res.interact_pointer_pos()
    {
        let index: usize = ui.ctx().data(|d| d.get_temp(drag_id)).unwrap_or(usize::MAX);
        if index < points.len() {
            let (mut x, y) = to_norm(pos);
            let lo = if index > 0 {
                points[index - 1][0] + 0.01
            } else {
                0.
            };
            let hi = if index + 1 < points.len() {
                points[index + 1][0] - 0.01
            } else {
                1.
            };
            x = x.clamp(lo, hi.max(lo));
            points[index] = [x, y];
            ch.moving = true;
        }
    }
    if res.drag_stopped() {
        ch.done = true;
    }
    if res.clicked()
        && let Some(pos) = res.interact_pointer_pos()
    {
        let (x, y) = to_norm(pos);
        if points.len() < tone_curve::MAX_KNOTS && !points.iter().any(|p| (p[0] - x).abs() < 0.02) {
            ch.started = true;
            points.push([x, y]);
            points.sort_by(|a, b| a[0].total_cmp(&b[0]));
            ch.done = true;
        }
    }
    if res.secondary_clicked()
        && let Some(pos) = res.interact_pointer_pos()
        && points.len() > 2
    {
        let (x, y) = to_norm(pos);
        if let Some(i) = points
            .iter()
            .position(|p| ((p[0] - x).powi(2) + (p[1] - y).powi(2)).sqrt() < 0.05)
        {
            ch.started = true;
            points.remove(i);
            ch.done = true;
        }
    }
    let knots = curve_knots(points);
    let line: Vec<Pos2> = (0..=128)
        .map(|i| {
            let x = i as f64 / 128.;
            to_screen(x, curve_at(&knots, x).clamp(0., 1.))
        })
        .collect();
    painter.add(Shape::line(line, Stroke::new(2., color)));
    for p in points.iter() {
        painter.circle(
            to_screen(p[0], p[1]),
            4.5,
            Color32::from_gray(40),
            Stroke::new(2., color),
        );
    }
    painter.rect_stroke(
        rect,
        4,
        Stroke::new(1., Color32::from_gray(60)),
        StrokeKind::Inside,
    );
    ch
}

fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    let c = egui::ecolor::Hsva::new(h, s, v, 1.);
    Color32::from(c)
}

/// The colour grading wheel: angle is hue (0..360), radius is saturation (0..100).
pub(crate) fn wheel(ui: &mut egui::Ui, hue: &mut f64, sat: &mut f64) -> Change {
    let mut ch = Change::default();
    let size = ui.available_width().min(220.);
    let (rect, res) =
        ui.allocate_exact_size(vec2(ui.available_width(), size), Sense::click_and_drag());
    let center = rect.center();
    let r = size / 2. - 6.;
    let painter = ui.painter_at(rect);
    let mut mesh = Mesh::default();
    let segments = 72;
    mesh.colored_vertex(center, Color32::from_gray(185));
    for i in 0..=segments {
        let a = i as f32 / segments as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(
            center + vec2(a.cos(), a.sin()) * r,
            hsv(a / std::f32::consts::TAU, 0.82, 0.9),
        );
        if i > 0 {
            mesh.add_triangle(0, i as u32, i as u32 + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
    if res.drag_started() || res.clicked() {
        ch.started = true;
    }
    if (res.dragged() || res.clicked())
        && let Some(pos) = res.interact_pointer_pos()
    {
        let d = pos - center;
        let mut a = d.y.atan2(d.x).to_degrees() as f64;
        if a < 0. {
            a += 360.;
        }
        *hue = a.round();
        *sat = ((d.length() / r) as f64 * 100.).clamp(0., 100.).round();
        ch.moving = true;
        if res.clicked() {
            ch.done = true;
        }
    }
    if res.drag_stopped() {
        ch.done = true;
    }
    if res.double_clicked() {
        *hue = 0.;
        *sat = 0.;
        ch.done = true;
    }
    let a = (*hue as f32).to_radians();
    let t = (*sat as f32 / 100.) * r;
    let knob = center + vec2(a.cos(), a.sin()) * t;
    painter.circle_stroke(knob, 8., Stroke::new(5., Color32::from_gray(40)));
    painter.circle_stroke(knob, 8., Stroke::new(2.5, Color32::WHITE));
    ch
}

pub(crate) fn hex(s: &str) -> Color32 {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).unwrap_or(0x888888);
    if s.len() == 3 {
        let (r, g, b) = ((v >> 8) & 15, (v >> 4) & 15, v & 15);
        Color32::from_rgb((r * 17) as u8, (g * 17) as u8, (b * 17) as u8)
    } else {
        Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
}
