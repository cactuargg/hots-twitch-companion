//! Windows WebView2 host. The server owns monitoring and the guarded HTTP API.
//! Keep the native message bridge limited to window controls and trusted links.
use crate::App;
use anyhow::{Context, Result};
use std::io::Cursor;
use std::sync::{atomic::Ordering, mpsc, Arc};
use std::time::{Duration, Instant};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    platform::{run_return::EventLoopExtRunReturn, windows::WindowExtWindows},
    window::{Icon, Window, WindowBuilder},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use url::Url;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO,
};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

const TITLE: &str = "HotS Twitch Companion";
const ICON: &[u8] = include_bytes!("../../assets/app.ico");

// Keep native title-bar dragging, resizing, maximize and system shortcuts.
// The dashboard supplies the extra "hide to tray" action through window/hide.
const BRIDGE: &str = r#"
(() => {
  if (window !== window.top) return;
  const send = message => window.ipc.postMessage(message);
  window.runtime = Object.freeze({
    WindowMinimise: () => send('minimize'),
    Quit: () => send('close'),
    BrowserOpenURL: url => send('open:' + url)
  });
  window.addEventListener('DOMContentLoaded', () => {
    for (const button of document.querySelectorAll('#window-controls [data-window]:not([data-window=tray])')) {
      button.hidden = true;
    }
    const bar = document.querySelector('.settings-savebar');
    if (!bar) return;
    const changed = () => send(bar.classList.contains('has-draft') ? 'draft' : 'saved');
    new MutationObserver(changed).observe(bar, {attributes:true, attributeFilter:['class']});
    changed();
  });
})();
"#;

enum Command {
    Minimize,
    Close,
    Open(Url),
    Draft(bool),
}

fn external(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https" || url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let allowed = match url.host_str()? {
        "www.twitch.tv" | "twitch.tv" | "dev.twitch.tv" => true,
        "github.com" => url.path().starts_with("/cactuargg/hots-twitch-companion/releases/"),
        _ => false,
    };
    allowed.then_some(url)
}

fn icons() -> Result<(Icon, tray_icon::Icon)> {
    let source = ico::IconDir::read(Cursor::new(ICON))?;
    let image = source.entries().iter().min_by_key(|e| e.width().abs_diff(32))
        .context("Missing application icon")?.decode()?;
    let (width, height) = (image.width(), image.height());
    let pixels = image.rgba_data().to_vec();
    Ok((
        Icon::from_rgba(pixels.clone(), width, height)?,
        tray_icon::Icon::from_rgba(pixels, width, height)?,
    ))
}

fn confirm_close(window: &Window, app: &App, draft: bool) -> bool {
    let busy = app.busy();
    if !busy && !draft {
        return true;
    }
    let russian = app.russian();
    let mut message = String::from(if russian { "Закрыть Companion?" } else { "Close Companion?" });
    if busy {
        message.push_str(if russian {
            "\n\nМониторинг остановится. Открытый прогноз останется в Twitch. Чтобы продолжить работу в фоне, выбери «Нет» и сверни приложение в трей."
        } else {
            "\n\nMonitoring will stop. An open Prediction will stay on Twitch. Choose No and hide Companion in the tray to keep monitoring."
        });
    }
    if draft {
        message.push_str(if russian {
            "\n\nНесохранённые настройки будут потеряны."
        } else {
            "\n\nUnsaved settings will be lost."
        });
    }
    let title: Vec<_> = TITLE.encode_utf16().chain([0]).collect();
    let body: Vec<_> = message.encode_utf16().chain([0]).collect();
    // Both UTF-16 buffers and the parent window live through this synchronous call.
    unsafe {
        MessageBoxW(window.hwnd() as _, body.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES
    }
}

pub fn run(url: String, app: Arc<App>) -> Result<()> {
    let mut events = EventLoop::new();
    let (icon, tray_icon) = icons()?;
    let window = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(1100.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 540.0))
        .with_window_icon(Some(icon))
        .with_visible(false)
        .build(&events)?;

    let profile = app.dir.join("webview2");
    std::fs::create_dir_all(&profile)?;
    let mut context = WebContext::new(Some(profile));
    let (sender, receiver) = mpsc::sync_channel(32);
    let dashboard = url.clone();
    let preview = Url::parse(&url)?.join("assets/lobby-widget.html?preview=1")?;
    let ipc_page = url.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(url)
        .with_background_color((12, 16, 29, 255))
        .with_initialization_script_for_main_only(BRIDGE, true)
        .with_navigation_handler(move |target| {
            target == dashboard || target == preview.as_str() || matches!(target.as_str(), "about:blank" | "about:srcdoc")
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_ipc_handler(move |request| {
            if request.uri().to_string() != ipc_page {
                return;
            }
            let cmd = match request.body().as_str() {
                "minimize" => Command::Minimize,
                "close" => Command::Close,
                "draft" => Command::Draft(true),
                "saved" => Command::Draft(false),
                text => {
                    let Some(link) = text.strip_prefix("open:").and_then(external) else { return };
                    Command::Open(link)
                }
            };
            let _ = sender.try_send(cmd);
        })
        .build(&window)?;

    let mut russian = app.russian();
    let show = MenuItem::new(if russian { "Открыть" } else { "Open" }, true, None);
    let exit = MenuItem::new(if russian { "Выход" } else { "Quit" }, true, None);
    let menu = Menu::with_items(&[&show, &exit])?;
    let _tray = TrayIconBuilder::new()
        .with_icon(tray_icon)
        .with_tooltip(TITLE)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;
    let restore = || {
        window.set_visible(true);
        window.set_minimized(false);
        window.set_focus();
        let _ = webview.focus();
    };
    restore();
    let mut draft = false;
    events.run_return(|event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(150));
        if app.quit.load(Ordering::SeqCst) {
            *flow = ControlFlow::Exit;
            return;
        }
        let mut close = match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => true,
            Event::MainEventsCleared => false,
            _ => return,
        };
        if app.hide.swap(false, Ordering::SeqCst) {
            window.set_visible(false);
        }
        while let Ok(cmd) = receiver.try_recv() {
            match cmd {
                Command::Draft(dirty) => draft = dirty,
                Command::Minimize => window.set_minimized(true),
                Command::Close => close = true,
                Command::Open(link) => {
                    if open::that(link.as_str()).is_err() {
                        let _ = webview.evaluate_script("toast(t('toast.request_error'),true)");
                    }
                }
            }
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if matches!(event, TrayIconEvent::Click {
                button: MouseButton::Left, button_state: MouseButtonState::Up, ..
            }) {
                restore();
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id() == show.id() {
                restore();
            } else if event.id() == exit.id() {
                close = true;
            }
        }
        if close {
            restore();
            if confirm_close(&window, &app, draft) {
                app.close();
                *flow = ControlFlow::Exit;
            }
        } else if app.russian() != russian {
            russian = !russian;
            show.set_text(if russian { "Открыть" } else { "Open" });
            exit.set_text(if russian { "Выход" } else { "Quit" });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_approved_https_targets_leave_the_webview() {
        for link in [
            "https://www.twitch.tv/activate",
            "https://dev.twitch.tv/console/apps",
            "https://github.com/cactuargg/hots-twitch-companion/releases/tag/v1",
        ] {
            assert!(external(link).is_some());
        }
        for link in [
            "http://twitch.tv", "https://twitch.tv:444/", "https://twitch.tv.example/",
            "https://user@twitch.tv/", "file:///C:/", "https://github.com/other/releases/tag/v1",
            "https://github.com/cactuargg/hots-twitch-companion/releases/../issues",
        ] {
            assert!(external(link).is_none());
        }
    }

    #[test]
    fn embedded_icon_decodes() {
        assert!(icons().is_ok());
    }
}
