//! Native immediate-mode panels. Commands run off the UI thread, and a
//! background read never replaces a newer response to an explicit action.
mod overlays;
mod overview;
mod records;
mod settings;
#[cfg(windows)]
mod tray;

use crate::{obs, App, Query};
use anyhow::{ensure, Context, Result};
use eframe::egui::{self, Color32, RichText, ViewportCommand};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering::SeqCst, mpsc, Arc},
    thread,
    time::{Duration, Instant},
};

const TITLE: &str = "HotS Twitch Companion";
const ACCENT: Color32 = Color32::from_rgb(95, 222, 210);
const ALERT: Color32 = Color32::from_rgb(255, 176, 112);

#[derive(Default)]
pub struct View {
    pub cfg: Value,
    pub status: Value,
    pub replays: Value,
    pub journal: Value,
    pub stats: Value,
    pub widget: Value,
    pub ru: bool,
    pub busy: bool,
}

pub enum Command {
    Post(&'static str, Value),
    History(Query),
    Stats(Query),
    Open(String),
    OpenFolder,
    RefreshReplays,
    Exit,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Tab {
    Live,
    History,
    Stats,
    Obs,
    Settings,
}

fn tr(ru: bool, en: &'static str, localized: &'static str) -> &'static str {
    if ru {
        localized
    } else {
        en
    }
}

fn init_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(15, 21, 34);
    visuals.window_fill = Color32::from_rgb(23, 32, 49);
    visuals.extreme_bg_color = Color32::from_rgb(10, 15, 26);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(35, 47, 69);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(35, 47, 69);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(46, 68, 94);
    visuals.selection.bg_fill = Color32::from_rgb(28, 92, 102);
    visuals.hyperlink_color = ACCENT;
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(9., 9.);
        s.spacing.button_padding = egui::vec2(12., 7.);
        s.spacing.interact_size.y = 30.;
        s.text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.));
        s.text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(15.));
        s.text_styles
            .insert(egui::TextStyle::Heading, egui::FontId::proportional(22.));
    });
}

fn trusted(url: &str) -> bool {
    matches!(
        url,
        "https://www.twitch.tv/activate"
            | "https://dev.twitch.tv/console/apps"
            | "https://github.com/cactuargg/hots-twitch-companion/releases/latest"
    )
}

fn read_view(app: &App, stats: &Query, history: &Query, refresh: bool) -> Result<View> {
    let snapshot = app.get("bootstrap", &Query::new())?;
    let cfg = snapshot["config"].clone();
    let replays = if refresh {
        app.get("replays", &Query::from([("refresh".into(), "1".into())]))?["replays"].clone()
    } else {
        snapshot["replays"].clone()
    };
    Ok(View {
        ru: cfg["lang"] == "ru",
        cfg,
        status: snapshot["status"].clone(),
        replays,
        journal: app.get("sessions", history)?,
        stats: app.get("statistics", stats)?,
        widget: app.get("lobby-widget", &Query::new())?,
        busy: false,
    })
}

struct Reply {
    serial: u64,
    action: Option<(&'static str, Result<Value>, bool)>,
    view: Result<View>,
}

struct Window {
    app: Arc<App>,
    tab: Tab,
    view: View,
    profiles: settings::Settings,
    records: records::Records,
    overlays: overlays::Overlays,
    confirm: Option<(String, Command)>,
    notice: Option<(String, bool, Instant)>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
    serial: u64,
    polling: bool,
    refresh: Instant,
    history: Query,
    stats: Query,
    #[cfg(windows)]
    tray: Option<tray::Tray>,
}

impl Window {
    fn new(ctx: &egui::Context, app: Arc<App>) -> Self {
        init_style(ctx);
        let cfg = serde_json::to_value(app.config()).unwrap_or_default();
        let ru = cfg["lang"] == "ru";
        let tab = if cfg["wizardDone"] == true {
            Tab::Live
        } else {
            Tab::Settings
        };
        let profiles = settings::Settings::new(&cfg);
        let (tx, rx) = mpsc::channel();
        let view = View {
            cfg,
            ru,
            status: app.get("status", &Query::new()).unwrap_or_default(),
            ..Default::default()
        };
        #[cfg(windows)]
        let tray = if app.smoke {
            None
        } else {
            tray::Tray::new(ctx.clone(), ru).ok()
        };
        Self {
            app,
            tab,
            view,
            profiles,
            records: Default::default(),
            overlays: Default::default(),
            confirm: None,
            notice: None,
            tx,
            rx,
            serial: 0,
            polling: false,
            refresh: Instant::now(),
            history: Query::new(),
            stats: Query::new(),
            #[cfg(windows)]
            tray,
        }
    }

    fn dirty(&self) -> bool {
        self.profiles.dirty() || self.overlays.dirty()
    }

    fn notice(&mut self, message: impl Into<String>, error: bool) {
        self.notice = Some((message.into(), error, Instant::now()));
    }

    fn receive(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            if reply.serial != self.serial {
                continue;
            }
            self.polling = false;
            self.view.busy = false;
            match reply.view {
                Ok(mut view) => {
                    if view.journal.get("matches").is_none() {
                        for k in ["matches", "sessions", "preferences"] {
                            view.journal[k] = self.view.journal[k].take();
                        }
                    }
                    self.view = view;
                }
                Err(e) => self.notice(e.to_string(), true),
            }
            if let Some((route, result, full)) = reply.action {
                let ru = self.view.ru;
                match result {
                    Err(e) => self.notice(e.to_string(), true),
                    Ok(value) => {
                        let message = match route {
                            "config" => {
                                self.profiles.applied(&value["config"]);
                                tr(ru, "Profile saved", "Профиль сохранён").into()
                            }
                            "sessions/preferences" => {
                                if full || !self.overlays.dirty() {
                                    self.overlays.applied();
                                }
                                tr(ru, "OBS settings saved", "Настройки OBS сохранены").into()
                            }
                            "replay/check" => format!(
                                "{} · {} · {}",
                                value["map"].as_str().unwrap_or("—"),
                                value["selected"]["name"].as_str().unwrap_or_default(),
                                value["playerError"]
                                    .as_str()
                                    .or(value["selected"]["result"].as_str())
                                    .unwrap_or("—")
                            ),
                            "replayroot/check" => value["entries"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|e| {
                                    format!(
                                        "{} · {}",
                                        e["path"].as_str().unwrap_or_default(),
                                        if e["exists"] == true {
                                            e["replays"].to_string()
                                        } else {
                                            tr(ru, "Missing", "Не найдена").into()
                                        }
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                            "auth" => {
                                tr(ru, "Enter the code on Twitch", "Введи код на Twitch").into()
                            }
                            "updates/check" if value["phase"] == "error" => {
                                value["error"].as_str().unwrap_or("GitHub").into()
                            }
                            _ => tr(ru, "Done", "Готово").into(),
                        };
                        self.notice(message, false);
                    }
                }
            }
        }
        // Never allow a delayed history read to roll back the monitoring state.
        if let Ok(status) = self.app.get("status", &Query::new()) {
            self.view.status = status;
        }
    }

    fn fetch(&mut self, post: Option<(&'static str, Value)>, force: bool) {
        self.serial += 1;
        let serial = self.serial;
        self.polling = true;
        self.view.busy = post.is_some();
        let (app, tx, stats) = (self.app.clone(), self.tx.clone(), self.stats.clone());
        let mut history = self.history.clone();
        if post.is_none() && !force {
            if let Some(rev) = self.view.journal["journalRevision"].as_u64() {
                history.insert("journalRevision".into(), rev.to_string());
            }
        }
        thread::spawn(move || {
            let action = post.map(|(route, body)| {
                let full = body.get("preferences").is_some();
                (route, app.post(route, &history, &body), full)
            });
            let view = read_view(&app, &stats, &history, force);
            let _ = tx.send(Reply {
                serial,
                action,
                view,
            });
        });
        self.refresh = Instant::now() + Duration::from_secs(2);
    }

    fn request(&mut self, cmd: Command) {
        let ru = self.view.ru;
        let warning=match &cmd {
            Command::Exit if self.dirty() || self.app.busy() || self.view.busy=>Some(tr(ru,
                "Exit Companion? Monitoring will stop and unsaved changes will be lost. An open prediction stays on Twitch.",
                "Закрыть Companion? Мониторинг остановится, несохранённые правки пропадут. Открытый прогноз останется в Twitch.").into()),
            Command::Post("automation/start",_) if self.dirty()=>{
                self.notice(tr(ru,"Save or discard changes first","Сначала сохрани или отмени изменения"),true);
                return;
            }
            Command::Post("sessions/preferences",body) if body.get("controls").is_some() && self.overlays.dirty()=>{
                self.notice(tr(ru,"Save or discard the OBS draft first","Сначала сохрани или отмени изменения на вкладке OBS"),true);
                return;
            }
            Command::Post("automation/start",_)=>Some(format!("{}\n{}  ·  {}",tr(ru,
                "Enable real predictions with viewer points?","Включить реальные прогнозы с баллами зрителей?"),
                self.view.status["channel"].as_str().unwrap_or("—"),self.view.cfg["playerName"].as_str().unwrap_or("—"))),
            Command::Post("prediction/manual",body) if body["outcome"]!="sync"=>{
                let outcome=match body["outcome"].as_str() {
                    Some("win")=>tr(ru,"Win","Победа"),Some("loss")=>tr(ru,"Loss","Поражение"),
                    _=>tr(ru,"Refund","Возврат баллов"),
                };
                Some(format!("{} · {}\n{}",self.view.status["channel"].as_str().unwrap_or("—"),outcome,
                    tr(ru,"This decision cannot be undone. Continue?","Это решение нельзя отменить. Продолжить?")))
            }
            Command::Post("prediction/recheck",_)=>Some(tr(ru,"A matching replay may settle the prediction. Continue?",
                "Если повтор совпадёт, прогноз может завершиться автоматически. Продолжить?").into()),
            Command::Post("prediction/acknowledge-unconfirmed",_)=>Some(tr(ru,
                "Have you checked the channel and settled any outstanding prediction in Twitch?",
                "Ты проверил канал и завершил все открытые прогнозы в Twitch?").into()),
            Command::Post("profile/reset",_)=>Some(tr(ru,
                "Remove this Rust profile, history, local statistics and sign-in? The app will close.",
                "Удалить профиль Rust, историю, статистику и данные входа? Приложение закроется.").into()),
            _=>None,
        };
        if let Some(msg) = warning {
            self.confirm = Some((msg, cmd));
        } else {
            self.execute(cmd);
        }
    }

    fn execute(&mut self, cmd: Command) {
        match cmd {
            Command::Exit => self.app.close(),
            Command::Open(url) if trusted(&url) => {
                if let Err(e) = open::that(url) {
                    self.notice(e.to_string(), true);
                }
            }
            Command::Open(_) => self.notice("URL blocked", true),
            Command::OpenFolder => {
                if let Err(e) = open::that(self.app.dir.join("obs")) {
                    self.notice(e.to_string(), true);
                }
            }
            Command::Post("automation/stop", body) => {
                if let Err(e) = self.app.post("automation/stop", &Query::new(), &body) {
                    self.notice(e.to_string(), true);
                }
                self.refresh = Instant::now();
            }
            _ if self.view.busy => {}
            Command::Post(route, body) => self.fetch(Some((route, body)), route == "config"),
            Command::History(q) => {
                self.history = q;
                self.fetch(None, true);
            }
            Command::Stats(q) => {
                self.stats = q;
                self.fetch(None, false);
            }
            Command::RefreshReplays => self.fetch(None, true),
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui, send: &mut Option<Command>) {
        let ru = self.view.ru;
        let t = |a, b| tr(ru, a, b);
        let update = &self.view.status["updates"];
        ui.separator();
        ui.heading(t("Updates", "Обновления"));
        ui.horizontal_wrapped(|ui| {
            let mut enabled = update["enabled"] == true;
            if ui
                .checkbox(
                    &mut enabled,
                    t("Check for new releases", "Проверять новые версии"),
                )
                .changed()
            {
                *send = Some(Command::Post(
                    "updates/preferences",
                    json!({"enabled":enabled}),
                ));
            }
            if ui
                .add_enabled(
                    enabled && !self.view.busy,
                    egui::Button::new(t("Check now", "Проверить сейчас")),
                )
                .clicked()
            {
                *send = Some(Command::Post("updates/check", json!({})));
            }
            if update["phase"] == "available"
                && ui.button(t("Open release", "Открыть выпуск")).clicked()
            {
                *send = Some(Command::Open(
                    "https://github.com/cactuargg/hots-twitch-companion/releases/latest".into(),
                ));
            }
            if update["phase"] == "current" {
                ui.label(t("Up to date", "Версия актуальна"));
            }
            if update["phase"] == "error" {
                ui.colored_label(ALERT, update["error"].as_str().unwrap_or("GitHub"));
            }
        });
    }

    fn draw(&mut self, ctx: &egui::Context) {
        let ru = self.view.ru;
        let t = |a, b| tr(ru, a, b);
        let mut send = None;
        let blocked = self.confirm.is_some();
        egui::TopBottomPanel::top("navigation").show(ctx, |ui| {
            ui.add_enabled_ui(!blocked, |ui| {
                ui.add_space(6.);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("HotS").color(ACCENT).size(20.).strong());
                    ui.label(RichText::new("Twitch Companion").size(18.).strong());
                    ui.small(env!("CARGO_PKG_VERSION"));
                    if self.view.busy {
                        ui.spinner();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t("Exit", "Выход")).clicked() {
                            send = Some(Command::Exit);
                        }
                        #[cfg(windows)]
                        if self.tray.is_some() && ui.button(t("Hide to tray", "В трей")).clicked()
                        {
                            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    for (tab, name) in [
                        (Tab::Live, t("Overview", "Обзор")),
                        (Tab::History, t("History", "История")),
                        (Tab::Stats, t("Statistics", "Статистика")),
                        (Tab::Obs, "OBS"),
                        (Tab::Settings, t("Settings", "Настройки")),
                    ] {
                        let draft = (tab == Tab::Settings && self.profiles.dirty())
                            || (tab == Tab::Obs && self.overlays.dirty());
                        let label = if draft {
                            format!("{name}  •")
                        } else {
                            name.into()
                        };
                        if ui.selectable_label(tab == self.tab, label).clicked() {
                            self.tab = tab;
                            self.refresh = Instant::now();
                        }
                    }
                });
            });
        });
        if let Some((text, error, at)) = &self.notice {
            let mut dismiss = at.elapsed() > Duration::from_secs(if *error { 30 } else { 10 });
            egui::TopBottomPanel::bottom("notice").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button(t("Dismiss", "Закрыть")).clicked() {
                        dismiss = true;
                    }
                    ui.colored_label(if *error { ALERT } else { ACCENT }, text);
                });
            });
            if dismiss {
                self.notice = None;
            }
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_enabled_ui(!blocked, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(self.tab as u8)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add_space(8.);
                        match self.tab {
                            Tab::Live => overview::ui(ui, &self.view, &mut send, self.dirty()),
                            Tab::History => self.records.history(ui, &self.view, &mut send),
                            Tab::Stats => self.records.statistics(ui, &self.view, &mut send),
                            Tab::Settings => {
                                self.profiles.ui(ui, &self.view, &mut send);
                                self.controls(ui, &mut send);
                            }
                            Tab::Obs => self.overlays.ui(
                                ui,
                                &self.view,
                                &mut send,
                                &self.app.dir.join("obs"),
                            ),
                        }
                        ui.add_space(18.);
                    });
            });
        });
        if let Some(command) = send {
            self.request(command);
        }
        if let Some((message, _)) = &self.confirm {
            let mut ok = false;
            let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            egui::Window::new(t("Confirm action", "Подтверждение"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0., 0.])
                .default_width(370.)
                .show(ctx, |ui| {
                    ui.label(message);
                    ui.horizontal(|ui| {
                        cancel |= ui.button(t("Cancel", "Отмена")).clicked();
                        ok = ui.button(t("Confirm", "Подтвердить")).clicked();
                    });
                });
            if cancel {
                self.confirm = None;
            } else if ok {
                if let Some((_, cmd)) = self.confirm.take() {
                    self.execute(cmd);
                }
            }
        }
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.app.quit.load(SeqCst) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.request(Command::Exit);
        }
        #[cfg(windows)]
        if self.tray.as_mut().is_some_and(|t| t.poll(self.view.ru)) {
            self.request(Command::Exit);
        }
        self.receive();
        if !self.polling && Instant::now() >= self.refresh {
            self.fetch(None, false);
        }
        self.draw(ctx);
        ctx.request_repaint_after(Duration::from_millis(if self.polling { 100 } else { 350 }));
    }
}

pub fn run(app: Arc<App>) -> Result<()> {
    let icon = image::load_from_memory_with_format(
        include_bytes!("../../../assets/app.ico"),
        image::ImageFormat::Ico,
    )?
    .into_rgba8();
    let (width, height) = icon.dimensions();
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1080., 800.])
        .with_min_inner_size([520., 510.])
        .with_icon(egui::IconData {
            rgba: icon.into_raw(),
            width,
            height,
        });
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(Window::new(&cc.egui_ctx, app)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

pub fn smoke(app: &Arc<App>) -> Result<()> {
    let check = || -> Result<()> {
        let q = Query::new();
        let mut cfg = app.get(
            "bootstrap",
            &Query::from([("includeReplays".into(), "0".into())]),
        )?["config"]
            .clone();
        ensure!(cfg["predictionWindowMin"] == 2, "Unexpected default window");
        cfg["replayRoot"] = json!(PathBuf::from("testdata/battlelobby").canonicalize()?);
        cfg["lang"] = json!("ru");
        app.post("config", &q, &cfg)?;
        let rows = app.get("replays", &q)?;
        let players = rows["replays"][0]["players"]
            .as_array()
            .context("Failed to parse replay")?;
        ensure!(players.len() == 10, "Missing players");
        cfg["playerName"] = players[0]["name"].clone();
        cfg["playerToonHandle"] = players[0]["toonHandle"].clone();
        app.post("config", &q, &cfg)?;
        ensure!(
            app.post("replay/check", &q, &json!({}))?["selected"]["toonHandle"]
                == players[0]["toonHandle"],
            "Wrong player"
        );
        app.post(
            "sessions/preferences",
            &q,
            &json!({"controls":{"enabled":true,"maskEnabled":true}}),
        )?;
        let ctx = egui::Context::default();
        let mut window = Window::new(&ctx, app.clone());
        window.view = read_view(app, &q, &q, true)?;
        for width in [520., 1080.] {
            for tab in [Tab::Live, Tab::Settings, Tab::Obs, Tab::History, Tab::Stats] {
                window.tab = tab;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 800.),
                    )),
                    ..Default::default()
                };
                let frame = ctx.run(input, |ctx| window.draw(ctx));
                ensure!(!frame.shapes.is_empty(), "Native panel produced no output");
            }
        }
        obs::smoke(app)?;
        crate::save_bytes(&app.dir.join("ok.txt"), b"ok")
    };
    let result = check();
    if let Err(error) = &result {
        let _ = crate::save_bytes(&app.dir.join("error.txt"), format!("{error:#}").as_bytes());
    }
    result
}
