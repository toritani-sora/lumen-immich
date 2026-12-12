//! Native desktop window. The Rust engine runs in this process on loopback.
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
    window::{Theme, WindowBuilder},
};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

enum Message {
    Close,
    Saved,
    Failed,
    Tested,
}

#[cfg(target_os = "macos")]
fn mac_menu() -> Result<()> {
    use objc2::{MainThreadMarker, sel};
    use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;
    let mtm = MainThreadMarker::new().context("メニューの初期化にはメインスレッドが必要です。")?;
    let bar = NSMenu::new(mtm);
    let menu = |title: &str| {
        let item = NSMenuItem::new(mtm);
        let sub = NSMenu::new(mtm);
        sub.setTitle(&NSString::from_str(title));
        item.setSubmenu(Some(&sub));
        bar.addItem(&item);
        sub
    };
    let app = menu("Lumen");
    let edit = menu("編集");
    let view = menu("ウィンドウ");
    for (parent, label, key, action) in [
        (&app, "Lumen を隠す", "h", sel!(hide:)),
        (&app, "Lumen を終了", "q", sel!(performClose:)),
        (&edit, "カット", "x", sel!(cut:)),
        (&edit, "コピー", "c", sel!(copy:)),
        (&edit, "ペースト", "v", sel!(paste:)),
        (&edit, "すべてを選択", "a", sel!(selectAll:)),
        (&view, "最小化", "m", sel!(performMiniaturize:)),
        (&view, "閉じる", "w", sel!(performClose:)),
    ] {
        // SAFETY: All actions are standard one-argument AppKit responder selectors.
        unsafe {
            parent.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(label),
                Some(action),
                &NSString::from_str(key),
            );
        }
    }
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&bar));
    Ok(())
}

pub fn run(url: &str, home: &Path, check: bool) -> Result<()> {
    let mut events = EventLoopBuilder::<Message>::with_user_event().build();
    let builder = WindowBuilder::new()
        .with_title("Lumen")
        .with_inner_size(LogicalSize::new(1260., 810.))
        .with_min_inner_size(LogicalSize::new(820., 550.))
        .with_theme(Some(Theme::Dark))
        .with_maximized(!check)
        .with_visible(!check);
    #[cfg(windows)]
    let builder = {
        use tao::{platform::windows::IconExtWindows, window::Icon};
        builder.with_window_icon(Icon::from_resource(1, None).ok())
    };
    let window = builder
        .build(&events)
        .context("ウィンドウを作成できません。")?;
    #[cfg(target_os = "macos")]
    mac_menu()?;
    let proxy = events.create_proxy();
    let finished = proxy.clone();
    let mut context = WebContext::new(Some(home.join("WebView")));
    let origin = url.split('#').next().unwrap_or(url).to_owned();
    let blobs = format!("blob:{origin}");
    let mut builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(url)
        .with_background_color((22, 22, 24, 255))
        .with_navigation_handler(move |to| to.starts_with(&origin))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(move |url, _| url.starts_with(&blobs))
        .with_download_completed_handler(move |_, _, ok| {
            let _ = finished.send_event(if ok { Message::Saved } else { Message::Failed });
        })
        .with_ipc_handler(move |request| {
            let msg = match request.body().as_str() {
                "close" if !check => Message::Close,
                "tested" if check => Message::Tested,
                _ => return,
            };
            let _ = proxy.send_event(msg);
        });
    if check {
        // Only the isolated test profile receives this script.
        builder=builder.with_initialization_script(r#"
        addEventListener('DOMContentLoaded',()=>{
          const interval=setInterval(()=>{
            if(!window.bindLumenReset || !document.querySelector('#editor [data-control="exposure"]') ||
               !document.querySelector('#preview')?.naturalWidth) return;
            clearInterval(interval);
            const input=document.querySelector('input[type=number][data-key=exposure]');
            input.value='1.5'; input.dispatchEvent(new Event('input',{bubbles:true}));
            input.dispatchEvent(new Event('change',{bubbles:true}));
            input.dispatchEvent(new MouseEvent('dblclick',{bubbles:true}));
            if(+document.querySelector('input[type=number][data-key=exposure]').value===0)
              syncBeforeNavigation().then(()=>window.ipc.postMessage('tested'));
          },150);
        })"#);
    }
    let view = builder
        .build(&window)
        .context("編集画面を初期化できません。")?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut passed = false;
    events.run_return(|event, _, flow| {
        *flow = if check {
            ControlFlow::WaitUntil(deadline)
        } else {
            ControlFlow::Wait
        };
        if check && Instant::now() >= deadline {
            *flow = ControlFlow::Exit;
            return;
        }
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if view
                    .evaluate_script(
                        r#"
                   document.activeElement?.blur();
                   if(typeof syncBeforeNavigation==='function')
                     syncBeforeNavigation().then(()=>window.ipc.postMessage('close')).catch(()=>{});
                   else window.ipc.postMessage('close');
                "#,
                    )
                    .is_err()
                {
                    *flow = ControlFlow::Exit
                }
            }
            Event::UserEvent(Message::Close) => *flow = ControlFlow::Exit,
            Event::UserEvent(Message::Tested) => {
                passed = true;
                *flow = ControlFlow::Exit
            }
            Event::UserEvent(Message::Saved) => {
                let _ = view.evaluate_script("toast('ダウンロードフォルダーに保存しました')");
            }
            Event::UserEvent(Message::Failed) => {
                let _ = view.evaluate_script("toast('ファイルを保存できませんでした')");
            }
            _ => {}
        }
    });
    ensure!(!check || passed, "デスクトップ版の動作確認に失敗しました。");
    Ok(())
}
