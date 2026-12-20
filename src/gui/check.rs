//! `--desktop-check`: open a photo, change the exposure like a user would,
//! undo it, and confirm the library holds the original settings again.
//! Exits with status 2 when any step fails or takes over 90 seconds.

use super::*;

pub(super) struct Check {
    started: Instant,
    pub(super) state: u8,
    /// LUMEN_DRAG_CHECK: a simulated slider drag before the undo check.
    pub(super) drag: Option<Drag>,
    opened: bool,
}

/// One exposure change every 8 ms, like a mouse moving a slider at 120 Hz.
/// Each live frame shown records the time since the change it shows.
#[derive(Default)]
pub(super) struct Drag {
    round: u32,
    step: u32,
    pub(super) shown: Vec<(Duration, u32)>,
    released: Option<Instant>,
}

impl Lumen {
    pub(super) fn start_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check = Some(Check {
            started: Instant::now(),
            state: 0,
            drag: std::env::var_os("LUMEN_DRAG_CHECK").map(|_| Drag::default()),
            opened: false,
        });
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let fast = this
                    .update(cx, |v, _| v.check.as_ref().is_some_and(|c| c.state == 10))
                    .unwrap_or(false);
                cx.background_executor()
                    .timer(Duration::from_millis(if fast { 8 } else { 100 }))
                    .await;
                match this.update_in(cx, |v, window, cx| v.run_check(window, cx)) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// One step of the check; false once it has finished.
    fn run_check(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(c) = &self.check else { return false };
        if c.started.elapsed() > Duration::from_secs(90) {
            check_failed();
        }
        // An exact picture for the latest settings is on screen.
        let settled = self.photo.is_some()
            && self.frame.is_some()
            && self.shown_exact
            && self.shown_seq == self.render_seq;
        if !c.opened
            && let Some(id) = std::env::var("LUMEN_CHECK_PHOTO").ok().filter(|v| !v.is_empty())
        {
            if let Some(c) = &mut self.check {
                c.opened = true;
            }
            self.open(&id);
            return true;
        }
        let dragging = c.drag.is_some();
        let next = match c.state {
            0 if settled && dragging => 10,
            10 => {
                let Some(d) = self.check.as_mut().and_then(|c| c.drag.as_mut()) else {
                    return true;
                };
                d.step += 1;
                let step = d.step;
                if step <= 240 {
                    // Back and forth over -2..+2 EV, as a hand would.
                    let t = step as f64 / 60.;
                    let ev = ((t * std::f64::consts::PI).sin() * 2. * 100.).round() / 100.;
                    if let Some(p) = &mut self.photo {
                        let base = p.edits.clone();
                        self.gesture.get_or_insert(base);
                        if let Some(p) = &mut self.photo
                            && let Some(e) = p.edits.as_object_mut()
                        {
                            e.insert("exposure".into(), json!(ev));
                        }
                    }
                    self.send_render(Want::Live);
                    10
                } else {
                    d.released = Some(Instant::now());
                    self.commit("露光量");
                    11
                }
            }
            11 if settled => {
                let Some(d) = self.check.as_ref().and_then(|c| c.drag.as_ref()) else {
                    return true;
                };
                let mut ms: Vec<f64> = d.shown.iter().map(|(t, _)| t.as_secs_f64() * 1e3).collect();
                ms.sort_by(f64::total_cmp);
                let at = |q: f64| ms.get(((ms.len() as f64 - 1.) * q).round() as usize).copied().unwrap_or(0.);
                let edges: Vec<u32> = d.shown.iter().map(|(_, e)| *e).collect();
                let first = d.shown.first().map(|(t, _)| t.as_secs_f64() * 1e3).unwrap_or(0.);
                println!(
                    "drag {}: {} changes, {} live frames shown, latency ms median {:.1} p90 {:.1} max {:.1}, first {:.1}, edge {}..{}, release to exact {:?}",
                    d.round + 1,
                    240,
                    ms.len(),
                    at(0.5),
                    at(0.9),
                    at(1.),
                    first,
                    edges.iter().min().copied().unwrap_or(0),
                    edges.iter().max().copied().unwrap_or(0),
                    d.released.map(|t| t.elapsed()).unwrap_or_default(),
                );
                // A second drag after the full-size frame: its first frame
                // must not pay for the size change.
                if d.round == 0 {
                    if let Some(d) = self.check.as_mut().and_then(|c| c.drag.as_mut()) {
                        *d = Drag {
                            round: 1,
                            ..Drag::default()
                        };
                    }
                    return true_state(self, 10);
                }
                self.undo(false, window, cx);
                self.undo(false, window, cx);
                2
            }
            0 if settled => {
                self.patch("露光量", window, cx, |e| {
                    e.insert("exposure".into(), json!(1.5));
                });
                1
            }
            1 if settled => {
                self.undo(false, window, cx);
                2
            }
            2 if settled => {
                let id = self
                    .photo
                    .as_ref()
                    .map(|p| p.id.clone())
                    .unwrap_or_default();
                let stored = self.s.photo(&id).ok();
                let back = stored
                    .as_ref()
                    .is_some_and(|v| v["edits"]["exposure"].is_null());
                let shown = self
                    .photo
                    .as_ref()
                    .is_some_and(|p| p.edits["exposure"].is_null());
                if !shown {
                    check_failed();
                }
                if !back {
                    // The save may still be on its way.
                    return true;
                }
                println!("デスクトップ版の動作確認に成功しました。");
                cx.quit();
                3
            }
            s => s,
        };
        if let Some(c) = &mut self.check {
            c.state = next;
        }
        next != 3
    }
}

fn true_state(v: &mut Lumen, state: u8) -> bool {
    if let Some(c) = &mut v.check {
        c.state = state;
    }
    true
}

fn check_failed() -> ! {
    eprintln!("デスクトップ版の動作確認に失敗しました。");
    std::process::exit(2);
}
