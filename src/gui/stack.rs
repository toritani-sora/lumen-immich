//! RAW and JPEG pairs shown as one photo, as the browser's "RAW と JPEG の
//! 表示" does: a display-only grouping of the loaded photos by file name and
//! capture second, found with the shared `pair_indices` code.

use super::{Lumen, meters, text};
use serde_json::Value as V;
use std::collections::HashMap;

pub(super) const STACKS: [(i32, &str); 3] = [
    (0, "ペアを分けて表示"),
    (1, "RAW 優先で重ねる"),
    (2, "JPEG 優先で重ねる"),
];

/// Capture time in whole seconds, 0 when the date has no time of day.
fn capture_second(p: &V) -> i64 {
    let d = text(p, "date");
    let d = d.trim();
    // "2024:05:01 10:00:00" (EXIF) or "2024-05-01T10:00:00[.sss][zone]".
    let norm: String = if d.len() >= 19 && d.as_bytes()[4] == b':' {
        format!("{}-{}-{}T{}", &d[0..4], &d[5..7], &d[8..10], &d[11..19])
    } else if d.len() >= 19 {
        d[..19].replace(' ', "T")
    } else {
        return 0;
    };
    chrono::NaiveDateTime::parse_from_str(&norm, "%Y-%m-%dT%H:%M:%S")
        .map(|t| t.and_utc().timestamp())
        .unwrap_or(0)
}

/// For each loaded photo, the index of its RAW or JPEG partner.
pub(super) fn partners(items: &[V]) -> Vec<Option<usize>> {
    let mut rows = String::new();
    for p in items {
        let name = text(p, "name");
        let sec = capture_second(p);
        if sec <= 0 || name.contains(['\t', '\r', '\n']) {
            rows.push_str("-\n");
        } else {
            let kind = if p["raw"] == true { 'r' } else { 'j' };
            rows.push_str(&format!("{kind}\t{sec}\t{name}\n"));
        }
    }
    let bytes = rows.as_bytes();
    let ptr = meters::prepare(bytes.len());
    if ptr.is_null() {
        return vec![None; items.len()];
    }
    // SAFETY: `prepare` sized the buffer to exactly this many bytes.
    unsafe { std::slice::from_raw_parts_mut(ptr, bytes.len()) }.copy_from_slice(bytes);
    let out = meters::pair_indices();
    if out.is_null() {
        return vec![None; items.len()];
    }
    // SAFETY: one u32 per input row, and there is one row per photo.
    let found = unsafe { std::slice::from_raw_parts(out, items.len()) };
    found
        .iter()
        .map(|&n| (n > 0).then(|| n as usize - 1))
        .collect()
}

impl Lumen {
    /// Keeps one photo of each visible pair and notes its partner.
    pub(super) fn stack_pairs(&mut self, shown: Vec<usize>) -> Vec<usize> {
        self.stacked.clear();
        if self.stack == 0 || self.raw_only || shown.is_empty() {
            return shown;
        }
        let partner = partners(&self.items);
        let visible: std::collections::HashSet<usize> = shown.iter().copied().collect();
        let raw_first = self.stack == 1;
        let mut stacked = HashMap::new();
        let kept = shown
            .into_iter()
            .filter(|&i| {
                let Some(j) = partner.get(i).copied().flatten() else {
                    return true;
                };
                if !visible.contains(&j) {
                    return true;
                }
                let top = (self.items[i]["raw"] == true) == raw_first;
                if top {
                    stacked.insert(text(&self.items[i], "id"), text(&self.items[j], "id"));
                }
                top
            })
            .collect();
        self.stacked = stacked;
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn raw_and_jpeg_of_the_same_second_pair() {
        let items = vec![
            json!({"name": "IMG_1.NEF", "raw": true, "date": "2024:05:01 10:00:00"}),
            json!({"name": "IMG_1.JPG", "raw": false, "date": "2024-05-01T10:00:00.000Z"}),
            json!({"name": "IMG_2.JPG", "raw": false, "date": "2024-05-01T10:00:01"}),
            json!({"name": "IMG_3.NEF", "raw": true, "date": ""}),
        ];
        assert_eq!(partners(&items), vec![Some(1), Some(0), None, None]);
    }
}
