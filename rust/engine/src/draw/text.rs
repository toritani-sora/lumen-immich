//! Text layers. Letters are shaped by the font's own rules (kerning,
//! ligatures, vertical forms) and drawn as outlines, so they stay sharp at
//! any size and can be bent.
use super::{Ink, Line, Sheet, fill, mapped, valid_ink, valid_line, warp, warp::Place};
use crate::settings::{flag, number};
use fontdb::{Database, Family, ID, Language, Query, Style, Weight};
use serde_json::{Value, json};
use skrifa::{
    MetadataProvider,
    instance::Size,
    outline::{DrawSettings, OutlinePen},
};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};
use zeno::{Command, Fill, Vector};

pub const MAX_TEXT: usize = 5000;

struct Fonts {
    db: Database,
    /// The face that draws a letter the chosen font lacks.
    other: Mutex<HashMap<char, Option<ID>>>,
}
static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let mut db = Database::new();
    db.load_system_fonts();
    if cfg!(target_os = "android") {
        db.load_fonts_dir("/system/fonts");
    }
    // The fonts that come with Lumen.
    if let Some(root) = crate::ROOT.get() {
        db.load_fonts_dir(root.join("static"));
    }
    Fonts {
        db,
        other: Mutex::new(HashMap::new()),
    }
});
/// Fonts to look in first for letters that the chosen one lacks.
const FALLBACK: [&str; 16] = [
    "BIZ UDPGothic",
    "Yu Gothic UI",
    "Yu Gothic",
    "Meiryo",
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "Droid Sans Fallback",
    "IPAGothic",
    "Segoe UI",
    "Segoe UI Symbol",
    "Roboto",
    "Arial",
    "Helvetica",
    "DejaVu Sans",
];

impl Fonts {
    fn has(&self, id: ID, c: char) -> bool {
        self.db
            .with_face_data(id, |data, index| {
                skrifa::FontRef::from_index(data, index).is_ok_and(|f| f.charmap().map(c).is_some())
            })
            .unwrap_or(false)
    }
    fn find(&self, name: &str, weight: u16, italic: bool) -> Option<ID> {
        // The query knows the first name only; a font can also be asked for
        // by its Japanese name.
        let name = self
            .db
            .faces()
            .find(|f| f.families.iter().any(|n| n.0.eq_ignore_ascii_case(name)))
            .map(|f| f.families[0].0.as_str())?;
        self.db.query(&Query {
            families: &[Family::Name(name)],
            weight: Weight(weight),
            style: if italic { Style::Italic } else { Style::Normal },
            ..Query::default()
        })
    }
    fn chosen(&self, name: &str, weight: u16, italic: bool) -> Option<ID> {
        std::iter::once(name)
            .chain(FALLBACK)
            .filter(|n| !n.is_empty())
            .find_map(|n| self.find(n, weight, italic))
            .or_else(|| self.db.faces().next().map(|f| f.id))
    }
    fn fallback(&self, c: char, weight: u16) -> Option<ID> {
        if let Some(id) = self.other.lock().unwrap().get(&c) {
            return *id;
        }
        let id = FALLBACK
            .iter()
            .filter_map(|n| self.find(n, weight, false))
            .chain(self.db.faces().map(|f| f.id))
            .find(|id| self.has(*id, c));
        self.other.lock().unwrap().insert(c, id);
        id
    }
}

/// The installed font families: name, Japanese name, weights, and whether
/// they hold Japanese letters.
pub fn fonts() -> Vec<Value> {
    static LIST: LazyLock<Vec<Value>> = LazyLock::new(|| {
        let fonts = &*FONTS;
        let mut all: Vec<(String, String, Vec<u16>, bool, ID)> = Vec::new();
        for f in fonts.db.faces() {
            let Some(name) = f.families.first().map(|n| n.0.clone()) else {
                continue;
            };
            // Names starting with a full stop are parts of the system.
            if name.starts_with('.') {
                continue;
            }
            let at = all.iter().position(|a| a.0 == name).unwrap_or_else(|| {
                let shown = f
                    .families
                    .iter()
                    .find(|n| n.1 == Language::Japanese_Japan)
                    .map_or_else(|| name.clone(), |n| n.0.clone());
                all.push((name, shown, Vec::new(), false, f.id));
                all.len() - 1
            });
            if !all[at].2.contains(&f.weight.0) {
                all[at].2.push(f.weight.0);
            }
            all[at].3 |= f.style != Style::Normal;
        }
        all.sort_by_key(|a| a.1.to_lowercase());
        all.into_iter()
            .map(|(id, name, mut weights, italic, face)| {
                weights.sort_unstable();
                let varies = fonts.db.with_face_data(face, |data, index| {
                    skrifa::FontRef::from_index(data, index).is_ok_and(|f| {
                        f.axes()
                            .iter()
                            .any(|a| a.tag() == skrifa::Tag::new(b"wght"))
                    })
                });
                if varies == Some(true) {
                    weights = vec![100, 200, 300, 400, 500, 600, 700, 800, 900];
                }
                json!({"id": id, "name": name, "weights": weights, "italic": italic,
                    "ja": fonts.has(face, 'あ') && fonts.has(face, '漢')})
            })
            .collect()
    });
    LIST.clone()
}

/// One letter, or the letters a ligature joins, in ems.
struct Item {
    first: char,
    advance: f32,
    path: Vec<Command>,
}
/// Text laid out in ems: its outlines, and lines through or under it.
struct Laid {
    path: Vec<Command>,
    w: f32,
    h: f32,
    bold: f32,
}

struct Pen<'a> {
    out: &'a mut Vec<Command>,
    at: &'a dyn Fn(f32, f32) -> Vector,
}
impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.out.push(Command::MoveTo((self.at)(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.out.push(Command::LineTo((self.at)(x, y)));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.out
            .push(Command::QuadTo((self.at)(a, b), (self.at)(x, y)));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.out.push(Command::CurveTo(
            (self.at)(a, b),
            (self.at)(c, d),
            (self.at)(x, y),
        ));
    }
    fn close(&mut self) {
        self.out.push(Command::Close);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// Left to right.
    Across,
    /// One below the other.
    Down,
    /// Latin words inside vertical text, turned a quarter.
    Turned,
    /// A short number inside vertical text, side by side in one square.
    Packed,
}

/// What the letters of one run have in common.
struct Look {
    weight: u16,
    slant: bool,
    tight: bool,
}

/// Shape letters with one font. Vertical text hangs from the middle of its
/// top edge; everything else stands on its baseline, y running down.
fn shape(id: ID, text: &str, way: Way, look: &Look) -> Vec<Item> {
    FONTS
        .db
        .with_face_data(id, |data, index| {
            let (Ok(font), Ok(face)) = (
                harfrust::FontRef::from_index(data, index),
                skrifa::FontRef::from_index(data, index),
            ) else {
                return Vec::new();
            };
            let metrics = face.metrics(Size::unscaled(), skrifa::instance::LocationRef::default());
            let em = f32::from(metrics.units_per_em.max(1));
            let location = face.axes().location([("wght", f32::from(look.weight))]);
            let instance = harfrust::ShaperInstance::from_variations(
                &font,
                [("wght", f32::from(look.weight))],
            );
            let shaper_data = harfrust::ShaperData::new(&font);
            let shaper = shaper_data.shaper(&font).instance(Some(&instance)).build();
            let mut buffer = harfrust::UnicodeBuffer::new();
            buffer.push_str(text);
            buffer.guess_segment_properties();
            if way == Way::Down {
                buffer.set_direction(harfrust::Direction::TopToBottom);
            }
            let tag = |t: &[u8; 4]| harfrust::Feature::new(harfrust::Tag::new(t), 1, ..);
            let features = match (look.tight, way) {
                (false, _) => vec![],
                (true, Way::Down) => vec![tag(b"vpal"), tag(b"vkrn")],
                (true, _) => vec![tag(b"palt"), tag(b"kern")],
            };
            let glyphs = shaper.shape(buffer, harfrust::ShapeOptions::new().features(&features));
            let outlines = face.outline_glyphs();
            let slant = if look.slant { 0.21 } else { 0. };
            let middle = (metrics.ascent + metrics.descent) / 2.;
            let mut items: Vec<(u32, Item)> = Vec::new();
            for (info, pos) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
                let c = text
                    .get(info.cluster as usize..)
                    .and_then(|t| t.chars().next())
                    .unwrap_or(' ');
                if items.last().is_none_or(|(k, _)| *k != info.cluster) {
                    items.push((
                        info.cluster,
                        Item {
                            first: c,
                            advance: 0.,
                            path: Vec::new(),
                        },
                    ));
                }
                let Some((_, item)) = items.last_mut() else {
                    continue;
                };
                let (ox, oy) = (pos.x_offset as f32, pos.y_offset as f32);
                let from = item.advance * em;
                let place = |x: f32, y: f32| {
                    let (x, y) = (x + y * slant + ox, y + oy);
                    let (x, y) = match way {
                        Way::Across | Way::Packed => (x + from, -y),
                        Way::Down => (x, from - y),
                        Way::Turned => (y - middle, x + from),
                    };
                    Vector::new(x / em, y / em)
                };
                if let Some(glyph) = outlines.get(skrifa::GlyphId::new(info.glyph_id)) {
                    let mut pen = Pen {
                        out: &mut item.path,
                        at: &place,
                    };
                    // A glyph that cannot be read leaves its space empty.
                    let _ = glyph.draw(
                        DrawSettings::unhinted(Size::unscaled(), &location),
                        &mut pen,
                    );
                }
                item.advance += if way == Way::Down {
                    -pos.y_advance as f32
                } else {
                    pos.x_advance as f32
                } / em;
            }
            items.into_iter().map(|(_, i)| i).collect()
        })
        .unwrap_or_default()
}

/// Letters that stand upright in vertical text.
fn upright(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF | 0x2E80..=0xA4CF | 0xAC00..=0xD7FF | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFF | 0x2460..=0x24FF | 0x25A0..=0x27BF)
}

/// Split a line into runs of one font and one direction.
fn runs(line: &str, main: ID, look: &Look, vertical: bool) -> Vec<(ID, String, Way)> {
    let mut out: Vec<(ID, String, Way)> = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        // Marks stay with the letter before them.
        let mark = matches!(c as u32, 0x300..=0x36F | 0x200C..=0x200D | 0x3099..=0x309A | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF);
        if mark && let Some(last) = out.last_mut() {
            last.1.push(c);
            continue;
        }
        let id = if c.is_whitespace() || FONTS.has(main, c) {
            main
        } else {
            FONTS.fallback(c, look.weight).unwrap_or(main)
        };
        let way = if !vertical {
            Way::Across
        } else if upright(c) {
            Way::Down
        } else {
            let digit = |c: &char| c.is_ascii_digit() || matches!(c, '!' | '?');
            let from = chars[..i].iter().rev().take_while(|c| digit(c)).count();
            let to = chars[i..].iter().take_while(|c| digit(c)).count();
            let latin = |c: Option<&char>| c.is_some_and(|c| !upright(*c) && !c.is_whitespace());
            let alone = !latin(chars.get(i + to))
                && !latin((i - from).checked_sub(1).and_then(|j| chars.get(j)));
            if digit(&c) && from + to <= 2 && alone {
                Way::Packed
            } else {
                Way::Turned
            }
        };
        match out.last_mut() {
            Some(last) if last.0 == id && last.2 == way => last.1.push(c),
            _ => out.push((id, c.to_string(), way)),
        }
    }
    out
}

/// Whether a line may end between two letters.
fn may_break(a: char, b: char) -> bool {
    const NOT_FIRST: &str = "、。，．・：；？！゛゜ヽヾゝゞ々ー）］｝〕〉》」』】°′″ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ,.:;?!)]}%";
    const NOT_LAST: &str = "（［｛〔〈《「『【([{";
    if a.is_whitespace() {
        return !b.is_whitespace();
    }
    if b.is_whitespace() || NOT_FIRST.contains(b) || NOT_LAST.contains(a) {
        return false;
    }
    a == '-' || upright(a) || upright(b)
}

fn laid(v: &Value, room: Option<f32>) -> Option<Laid> {
    let text = v["text"].as_str().unwrap_or_default();
    let vertical = flag(v, "vertical");
    let weight = number(v, "weight", 100., 900., 400.) as u16;
    let italic = flag(v, "italic");
    let main = FONTS.chosen(v["font"].as_str().unwrap_or_default(), weight, italic)?;
    let face = FONTS.db.face(main)?;
    let varies = FONTS
        .db
        .with_face_data(main, |data, index| {
            skrifa::FontRef::from_index(data, index).is_ok_and(|f| {
                f.axes()
                    .iter()
                    .any(|a| a.tag() == skrifa::Tag::new(b"wght"))
            })
        })
        .unwrap_or(false);
    let look = Look {
        weight,
        slant: italic && face.style == Style::Normal,
        tight: flag(v, "tight"),
    };
    // A font without a bold face gets a line around its letters.
    let bold = if weight >= 600 && face.weight.0 < 600 && !varies {
        0.035
    } else {
        0.
    };
    let tracking = number(v, "tracking", -500., 2000., 0.) as f32 / 1000.;
    let leading = number(v, "leading", 30., 500., 140.) as f32 / 100.;
    let (ascent, _) = FONTS
        .db
        .with_face_data(main, |data, index| {
            skrifa::FontRef::from_index(data, index).ok().map(|f| {
                let m = f.metrics(Size::unscaled(), skrifa::instance::LocationRef::default());
                let all = (m.ascent - m.descent).max(1.);
                (m.ascent / all, all)
            })
        })
        .flatten()
        .unwrap_or((0.88, 1.));

    // Lines of letters, each with the direction it was shaped in.
    let mut lines: Vec<(Vec<(Item, Way)>, bool)> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r').replace('\t', "    ");
        let mut items: Vec<(Item, Way)> = Vec::new();
        for (id, run, way) in runs(&line, main, &look, vertical) {
            let mut shaped = shape(id, &run, way, &look);
            if way == Way::Packed {
                // Side by side in one square, narrowed when they need it.
                let wide: f32 = shaped.iter().map(|i| i.advance).sum();
                let k = (1. / wide.max(0.01)).min(1.);
                let mut path = Vec::new();
                let mut x = -wide * k / 2.;
                for i in &shaped {
                    path.extend(mapped(&i.path, false, |px, py| (x + px * k, py + ascent)));
                    x += i.advance * k;
                }
                shaped = vec![Item {
                    first: '0',
                    advance: 1.,
                    path,
                }];
            }
            items.extend(shaped.into_iter().map(|i| (i, way)));
        }
        let Some(room) = room else {
            lines.push((items, true));
            continue;
        };
        // Break where the box ends, at the last place that allows it.
        let mut now: Vec<(Item, Way)> = Vec::new();
        for item in items {
            let len: f32 = now.iter().map(|i| i.0.advance + tracking).sum();
            now.push(item);
            let last = &now[now.len() - 1].0;
            if len + last.advance > room + 1e-3 && now.len() > 1 && !last.first.is_whitespace() {
                let at = (1..now.len())
                    .rev()
                    .find(|&j| may_break(now[j - 1].0.first, now[j].0.first))
                    .unwrap_or(now.len() - 1);
                let rest = now.split_off(at);
                lines.push((std::mem::replace(&mut now, rest), false));
            }
        }
        lines.push((now, true));
    }

    let length = |line: &[(Item, Way)]| -> f32 {
        // Spaces at the end of a line take no room.
        let used = line
            .iter()
            .rposition(|i| !i.0.first.is_whitespace())
            .map_or(0, |p| p + 1);
        let sum: f32 = line[..used].iter().map(|i| i.0.advance + tracking).sum();
        (sum - tracking * f32::from(u8::from(used > 0))).max(0.)
    };
    let widest = lines.iter().map(|l| length(&l.0)).fold(0., f32::max);
    let along = room.unwrap_or(widest).max(0.05);
    let across = (lines.len() - 1) as f32 * leading + 1.;
    let align = v["align"].as_str().unwrap_or("start");
    let mut path = Vec::new();
    for (row, (line, ends)) in lines.iter().enumerate() {
        let len = length(line);
        let spare = along - len;
        let mut extra = 0.;
        let mut at = match align {
            "center" => spare / 2.,
            "end" => spare,
            "justify" if !ends && line.len() > 1 => {
                let gaps = line
                    .iter()
                    .rposition(|i| !i.0.first.is_whitespace())
                    .unwrap_or(1);
                extra = spare / gaps.max(1) as f32;
                0.
            }
            _ => 0.,
        };
        let begin = at;
        for (item, way) in line {
            let base = row as f32 * leading;
            let (dx, dy) = if vertical {
                (across - 0.5 - base, at)
            } else {
                (at, base + ascent)
            };
            let _ = way;
            path.extend(mapped(&item.path, false, |x, y| (x + dx, y + dy)));
            at += item.advance + tracking + extra;
        }
        let end = begin + if extra > 0. { along } else { len };
        if end <= begin {
            continue;
        }
        let mut bar = |from: f32, thick: f32| {
            let base = row as f32 * leading;
            let (a, b, c, d) = if vertical {
                let x = across - base - 1. + from;
                (x, begin, x + thick, end)
            } else {
                (begin, base + from, end, base + from + thick)
            };
            path.extend([
                Command::MoveTo(Vector::new(a, b)),
                Command::LineTo(Vector::new(c, b)),
                Command::LineTo(Vector::new(c, d)),
                Command::LineTo(Vector::new(a, d)),
                Command::Close,
            ]);
        };
        if flag(v, "underline") {
            bar(if vertical { 1.02 } else { ascent + 0.1 }, 0.055);
        }
        if flag(v, "strike") {
            bar(if vertical { 0.47 } else { ascent - 0.33 }, 0.055);
        }
    }
    let (w, h) = if vertical {
        (across, along)
    } else {
        (along, across)
    };
    Some(Laid { path, w, h, bold })
}

type Kept = Vec<(String, Arc<Laid>)>;
static LAID: Mutex<Kept> = Mutex::new(Vec::new());

/// The layout of a text, kept while only its place or colour changes.
fn layout(v: &Value, room: Option<f32>) -> Option<Arc<Laid>> {
    let mut key = format!("{room:?}");
    for k in [
        "text",
        "font",
        "weight",
        "italic",
        "vertical",
        "tight",
        "tracking",
        "leading",
        "align",
        "underline",
        "strike",
    ] {
        key.push('\u{1}');
        key.push_str(&v[k].to_string());
    }
    if let Some((_, l)) = LAID.lock().unwrap().iter().find(|(k, _)| *k == key) {
        return Some(l.clone());
    }
    let out = Arc::new(laid(v, room)?);
    let mut kept = LAID.lock().unwrap();
    kept.push((key, out.clone()));
    if kept.len() > 24 {
        kept.remove(0);
    }
    Some(out)
}

/// The layout, one em in pixels in both directions, and the box it fills.
fn placed(v: &Value, w: usize, h: usize) -> Option<(Arc<Laid>, (f32, f32), Place)> {
    let em = number(v, "size", 0.1, 400., 8.) as f32 / 100. * w.min(h) as f32;
    let k = |key: &str| number(v, key, 10., 500., 100.) as f32 / 100.;
    let scale = (em * k("wide"), em * k("tall"));
    let vertical = flag(v, "vertical");
    let room = number(v, "room", 0., 8., 0.) as f32;
    let room = (room > 0.).then(|| {
        if vertical {
            room * h as f32 / scale.1
        } else {
            room * w as f32 / scale.0
        }
    });
    let laid = layout(v, room)?;
    let mut place = Place::new(v, w, h);
    (place.w, place.h) = ((laid.w * scale.0).max(0.5), (laid.h * scale.1).max(0.5));
    // x and y hold the edge that stays when the text grows.
    let side = match v["align"].as_str() {
        Some("center") => 0.,
        Some("end") => -0.5,
        _ => 0.5,
    };
    let (dx, dy) = if vertical {
        (-place.w / 2., side * place.h)
    } else {
        (side * place.w, place.h / 2.)
    };
    let (sn, cs) = place.turn;
    place.cx += dx * cs - dy * sn;
    place.cy += dx * sn + dy * cs;
    Some((laid, scale, place))
}

pub(crate) fn layout_box(v: &Value, w: usize, h: usize) -> Option<[f64; 5]> {
    let (_, _, p) = placed(v, w, h)?;
    Some([
        f64::from(p.cx / w as f32),
        f64::from(p.cy / h as f32),
        f64::from(p.w / w as f32),
        f64::from(p.h / h as f32),
        number(v, "angle", -180., 180., 0.),
    ])
}

fn on_canvas(v: &Value, w: usize, h: usize) -> Option<(Vec<Command>, f32, Place)> {
    let (laid, scale, place) = placed(v, w, h)?;
    let path = mapped(&laid.path, place.warp.is_some(), |x, y| {
        place.point(x * scale.0 - place.w / 2., y * scale.1 - place.h / 2.)
    });
    Some((path, laid.bold * scale.1, place))
}

/// The letters as a mask.
pub(crate) fn cover(v: &Value, w: usize, h: usize) -> Vec<f32> {
    let mut v = v.clone();
    v["fill"] = json!({"color": "#ffffff"});
    v["line"] = Value::Null;
    draw(&v, w, h).a
}

pub(crate) fn draw(v: &Value, w: usize, h: usize) -> Sheet {
    let mut sheet = Sheet::new(w, h);
    let Some((path, bold, place)) = on_canvas(v, w, h) else {
        return sheet;
    };
    let short = w.min(h) as f32;
    let mut body = fill(&path, Fill::NonZero, w, h);
    if bold > 0. {
        let mut stroke = zeno::Stroke::new(bold);
        stroke.join(zeno::Join::Round);
        let mut all = vec![0u8; w * h];
        for (mask, at) in [&body, &fill(&path, stroke, w, h)] {
            let from = at.top.max(0) as usize * w;
            for (o, m) in all[from..].iter_mut().zip(mask) {
                *o = (*o).max(*m);
            }
        }
        body = (
            all,
            zeno::Placement {
                left: 0,
                top: 0,
                width: w as u32,
                height: h as u32,
            },
        );
    }
    let line = Line::new(&v["line"], short);
    if let Some(line) = &line {
        line.draw(&mut sheet, &path, Some(&body));
    }
    if v["fill"].is_object() || line.is_none() {
        let ink = Ink::new(
            &v["fill"],
            (place.cx, place.cy),
            (place.w, place.h),
            place.turn,
            short,
        );
        sheet.ink(&body.0, body.1, &ink, 1.);
    }
    sheet
}

pub(crate) fn valid(v: &Value) -> bool {
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    v.as_object().is_some_and(|o| {
        o.iter().all(|(k, x)| match k.as_str() {
            "text" => x.as_str().is_some_and(|s| s.chars().count() <= MAX_TEXT),
            "font" => x.as_str().is_some_and(|s| s.chars().count() <= 200),
            "weight" => num(x, 100., 900.),
            "size" => num(x, 0.1, 400.),
            "tracking" => num(x, -500., 2000.),
            "leading" => num(x, 30., 500.),
            "wide" | "tall" => num(x, 10., 500.),
            "x" | "y" => num(x, -3., 4.),
            "room" => num(x, 0., 8.),
            "angle" => num(x, -180., 180.),
            "italic" | "vertical" | "tight" | "underline" | "strike" | "flip" | "flipY" => {
                x.is_boolean()
            }
            "align" => matches!(x.as_str(), Some("start" | "center" | "end" | "justify")),
            "fill" => x.is_null() || valid_ink(x),
            "line" => x.is_null() || valid_line(x),
            "warp" => x.is_null() || warp::valid(x),
            _ => false,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_kept_together_at_the_end_of_a_line() {
        assert!(!may_break('写', '。'));
        assert!(!may_break('「', '写'));
        assert!(may_break('写', '真'));
        assert!(!may_break('a', 'b'));
        assert!(may_break(' ', 'b'));
    }

    #[test]
    fn short_numbers_stand_upright_in_vertical_text() {
        let Some(id) = FONTS.db.faces().next().map(|f| f.id) else {
            return;
        };
        let look = Look {
            weight: 400,
            slant: false,
            tight: false,
        };
        let ways =
            |t: &str| -> Vec<Way> { runs(t, id, &look, true).into_iter().map(|r| r.2).collect() };
        assert_eq!(ways("月12日"), [Way::Down, Way::Packed, Way::Down]);
        assert_eq!(ways("年2026月")[1], Way::Turned);
        assert!(ways("Rust2").iter().all(|w| *w == Way::Turned));
    }

    #[test]
    fn text_is_drawn_and_wrapped() {
        if FONTS.db.is_empty() {
            return;
        }
        let v = json!({"text": "Lumen photo", "size": 20, "x": 0.1, "y": 0.1});
        let sheet = draw(&v, 300, 200);
        assert!(sheet.a.iter().sum::<f32>() > 300.);
        let one = layout_box(&v, 300, 200).unwrap();
        let mut narrow = v.clone();
        narrow["room"] = json!(0.5);
        let two = layout_box(&narrow, 300, 200).unwrap();
        assert!(two[3] > one[3] * 1.5, "{one:?} {two:?}");
        // The box stays at its anchor.
        assert!((one[0] - one[2] / 2. - 0.1).abs() < 1e-3);
        assert!((two[1] - two[3] / 2. - 0.1).abs() < 1e-3);
    }
}
