//! One process-wide tray on the eframe event loop. Keep native objects on
//! the UI thread. Callbacks only wake the main viewport and signal intent.
use anyhow::Result;
use eframe::egui::{Context, ViewportCommand, ViewportId};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

pub struct Tray {
    _icon: TrayIcon,
    open: MenuItem,
    exit: MenuItem,
    ru: bool,
    exit_requested: Arc<AtomicBool>,
}

fn labels(ru: bool) -> (&'static str, &'static str) {
    if ru {
        ("Открыть", "Выйти")
    } else {
        ("Open", "Exit")
    }
}

fn restore(ctx: &Context) {
    for cmd in [
        ViewportCommand::Visible(true),
        ViewportCommand::Minimized(false),
        ViewportCommand::Focus,
    ] {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, cmd);
    }
    ctx.request_repaint_of(ViewportId::ROOT);
}

impl Tray {
    pub fn new(ctx: Context, ru: bool) -> Result<Self> {
        let pixels = image::load_from_memory_with_format(
            include_bytes!("../../../assets/app.ico"),
            image::ImageFormat::Ico,
        )?
        .into_rgba8();
        let (w, h) = pixels.dimensions();
        let icon = Icon::from_rgba(pixels.into_raw(), w, h)?;
        let menu = Menu::new();
        let (open_label, exit_label) = labels(ru);
        let open = MenuItem::new(open_label, true, None);
        let exit = MenuItem::new(exit_label, true, None);
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &exit])?;
        let tray = TrayIconBuilder::new()
            .with_tooltip("HotS Twitch Companion")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_icon(icon)
            .build()?;

        let exit_requested = Arc::new(AtomicBool::new(false));
        let request = exit_requested.clone();
        let open_id = open.id().clone();
        let exit_id = exit.id().clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == exit_id {
                request.store(true, Ordering::Release);
            } else if event.id != open_id {
                return;
            }
            // Ask the application to confirm exit in the restored window.
            restore(&menu_ctx);
        }));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                restore(&ctx);
            }
        }));
        Ok(Self {
            _icon: tray,
            open,
            exit,
            ru,
            exit_requested,
        })
    }

    pub fn poll(&mut self, ru: bool) -> bool {
        if self.ru != ru {
            self.ru = ru;
            let (open, exit) = labels(ru);
            self.open.set_text(open);
            self.exit.set_text(exit);
        }
        self.exit_requested.swap(false, Ordering::AcqRel)
    }
}
