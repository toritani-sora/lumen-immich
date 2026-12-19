//! `--desktop-check`: open a photo, change the exposure like a user would,
//! undo it, and confirm the library holds the original settings again.
//! Exits with status 2 when any step fails or takes over 90 seconds.

use super::*;

pub(super) struct Check {
    started: Instant,
    state: u8,
}

impl Lumen {
    pub(super) fn start_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check = Some(Check {
            started: Instant::now(),
            state: 0,
        });
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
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
        let next = match c.state {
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
        next < 3
    }
}

fn check_failed() -> ! {
    eprintln!("デスクトップ版の動作確認に失敗しました。");
    std::process::exit(2);
}
