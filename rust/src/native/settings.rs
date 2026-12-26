//! Native settings. Edits stay local until the engine accepts a config command.
use super::{Command, View};
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Profile {
    id: String,
    name: String,
    player_name: String,
    player_toon_handle: String,
    replay_root: String,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn tr(ru: bool, en: &'static str, russian: &'static str) -> &'static str {
    if ru {
        russian
    } else {
        en
    }
}

#[derive(Clone, PartialEq)]
struct Draft {
    profiles: Vec<Profile>,
    active: usize,
    lang: String,
    client: String,
    minutes: i64,
    title: String,
    win: String,
    loss: String,
    done: bool,
}

impl Draft {
    fn new(cfg: &Value) -> Self {
        let mut profiles: Vec<Profile> =
            serde_json::from_value(cfg["gameProfiles"].clone()).unwrap_or_default();
        if profiles.is_empty() {
            profiles.push(Profile {
                id: "default".into(),
                name: "HotS".into(),
                ..Profile::default()
            });
        }
        let active = profiles
            .iter()
            .position(|p| p.id == text(&cfg["activeGameProfile"]))
            .unwrap_or(0);
        let profile = &mut profiles[active];
        profile.player_name = text(&cfg["playerName"]).into();
        profile.player_toon_handle = text(&cfg["playerToonHandle"]).into();
        profile.replay_root = text(&cfg["replayRoot"]).into();
        Self {
            profiles,
            active,
            lang: cfg["lang"].as_str().unwrap_or("en").into(),
            client: text(&cfg["clientId"]).into(),
            minutes: cfg["predictionWindowMin"]
                .as_i64()
                .unwrap_or(2)
                .clamp(1, 30),
            title: text(&cfg["predictionTitle"]).into(),
            win: text(&cfg["predictionWin"]).into(),
            loss: text(&cfg["predictionLoss"]).into(),
            done: cfg["wizardDone"] == true,
        }
    }

    fn add(&mut self, ru: bool) {
        if self.profiles.len() >= 8 {
            return;
        }
        let base = tr(ru, "Profile", "Профиль");
        let mut n = 1;
        loop {
            let id = format!("profile-{n}");
            let name = format!("{base} {n}");
            if !self
                .profiles
                .iter()
                .any(|p| p.id == id || p.name.trim().to_lowercase() == name.to_lowercase())
            {
                self.active = self.profiles.len();
                self.profiles.push(Profile {
                    id,
                    name,
                    ..Profile::default()
                });
                break;
            }
            n += 1;
        }
    }

    fn error(&self, ru: bool) -> Option<&'static str> {
        let mut names = HashSet::new();
        for p in &self.profiles {
            if p.name.trim().is_empty() || !names.insert(p.name.trim().to_lowercase()) {
                return Some(tr(
                    ru,
                    "Give each profile a unique name.",
                    "Задай каждому профилю уникальное название.",
                ));
            }
            if p.name.trim().len() > 160
                || p.player_name.trim().len() > 160
                || p.player_toon_handle.trim().len() > 240
                || p.replay_root.trim().len() > 1000
                || self.client.trim().len() > 160
            {
                return Some(tr(
                    ru,
                    "Shorten the profile fields or Client ID.",
                    "Сократи данные профиля или Client ID.",
                ));
            }
        }
        let win = if self.win.trim().is_empty() {
            tr(self.lang == "ru", "Win", "Победа")
        } else {
            self.win.trim()
        };
        let loss = if self.loss.trim().is_empty() {
            tr(self.lang == "ru", "Loss", "Поражение")
        } else {
            self.loss.trim()
        };
        if win.to_lowercase() == loss.to_lowercase() {
            return Some(tr(
                ru,
                "Use different outcome labels.",
                "Названия исходов должны различаться.",
            ));
        }
        None
    }

    fn payload(&self, base: &Value) -> Value {
        let mut cfg = base.clone();
        let mut profiles = self.profiles.clone();
        for p in &mut profiles {
            p.player_name = p.player_name.trim().into();
            p.player_toon_handle = p.player_toon_handle.trim().into();
            p.replay_root = p.replay_root.trim().into();
        }
        let p = &profiles[self.active];
        cfg["activeGameProfile"] = json!(p.id);
        cfg["playerName"] = json!(p.player_name);
        cfg["playerToonHandle"] = json!(p.player_toon_handle);
        cfg["replayRoot"] = json!(p.replay_root);
        cfg["gameProfiles"] = json!(profiles);
        cfg["clientId"] = json!(self.client.trim());
        cfg["lang"] = json!(self.lang);
        cfg["predictionWindowMin"] = json!(self.minutes);
        cfg["predictionTitle"] = json!(self.title.trim());
        cfg["predictionWin"] = json!(self.win.trim());
        cfg["predictionLoss"] = json!(self.loss.trim());
        cfg["wizardDone"] = json!(self.done);
        cfg
    }
}

pub struct Settings {
    original: Draft,
    draft: Draft,
    confirm_delete: bool,
}

impl Settings {
    pub fn new(cfg: &Value) -> Self {
        let draft = Draft::new(cfg);
        Self {
            original: draft.clone(),
            draft,
            confirm_delete: false,
        }
    }

    pub fn dirty(&self) -> bool {
        self.original != self.draft
    }

    pub fn applied(&mut self, cfg: &Value) {
        *self = Self::new(cfg);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, view: &View, send: &mut Option<Command>) {
        let ru = view.ru;
        let st = &view.status;
        let locked = ["running", "stopping", "active", "creationUnconfirmed"]
            .iter()
            .any(|k| st[*k] == true);
        let pending = st["authPending"] == true;
        let setup = !self.original.done;
        let selected = !text(&view.cfg["playerName"]).is_empty()
            || !text(&view.cfg["playerToonHandle"]).is_empty();
        let connected = st["connected"] == true;
        if setup {
            ui.heading(tr(ru, "First launch", "Первый запуск"));
            ui.label(tr(ru, "1. Choose your player and save.  2. Connect Twitch.  3. Start monitoring from the overview.",
                "1. Выбери игрока и сохрани настройки.  2. Подключи Twitch.  3. Запусти мониторинг в обзоре."));
            ui.small(tr(
                ru,
                "You can use local statistics without Twitch.",
                "Для локальной статистики Twitch не нужен.",
            ));
        }
        ui.add_enabled_ui(!view.busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(ru, "Language", "Язык"));
                ui.selectable_value(&mut self.draft.lang, "ru".into(), "Русский");
                ui.selectable_value(&mut self.draft.lang, "en".into(), "English");
            });
            if pending {
                ui.label(tr(ru, "Finish signing in to save changes.", "Для сохранения заверши вход в Twitch."));
            } else if locked {
                ui.label(tr(ru, "Stop monitoring and resolve the current prediction before changing profiles or Client ID.",
                    "Для смены профиля или Client ID останови мониторинг и заверши текущий прогноз."));
            }
            ui.group(|ui| {
                ui.heading(tr(ru, "Game profile", "Игровой профиль"));
                ui.add_enabled_ui(!locked && !pending, |ui| self.players(ui, view, send));
            });
            ui.group(|ui| self.twitch(ui, view, locked, send));
            ui.group(|ui| {
                ui.heading(tr(ru, "Predictions", "Прогнозы"));
                ui.small(tr(ru, "Applies to the next prediction. Leave fields blank for defaults.",
                    "Настройки применятся к следующему прогнозу. Пустые поля используют стандартный текст."));
                ui.add(egui::Slider::new(&mut self.draft.minutes, 1..=30).text(tr(ru, "Minutes", "Минуты")));
                let russian = self.draft.lang == "ru";
                entry(ui, tr(ru, "Title", "Заголовок"), &mut self.draft.title, tr(russian, "HotS win?", "Победа в HotS?"), 45);
                entry(ui, tr(ru, "Win", "Победа"), &mut self.draft.win, tr(russian, "Win", "Победа"), 25);
                entry(ui, tr(ru, "Loss", "Поражение"), &mut self.draft.loss, tr(russian, "Loss", "Поражение"), 25);
            });
            let error = self.draft.error(ru);
            if let Some(message) = error { ui.colored_label(ui.visuals().error_fg_color, message); }
            let dirty = self.dirty();
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(dirty && error.is_none() && !pending, egui::Button::new(tr(ru, "Save changes", "Сохранить изменения"))).clicked() {
                    *send = Some(Command::Post("config", self.draft.payload(&view.cfg)));
                }
                if ui.add_enabled(dirty, egui::Button::new(tr(ru, "Discard edits", "Отменить правки"))).clicked() {
                    self.applied(&view.cfg);
                }
                if dirty { ui.strong(tr(ru, "Unsaved changes", "Есть несохранённые изменения")); }
            });
            if setup && selected && !dirty && !pending {
                if ui.button(if connected { tr(ru, "Finish setup", "Завершить настройку") }
                    else { tr(ru, "Finish without Twitch", "Завершить без Twitch") }).clicked() {
                    let mut cfg = self.draft.payload(&view.cfg);
                    cfg["wizardDone"] = json!(true);
                    *send = Some(Command::Post("config", cfg));
                }
            }
            ui.collapsing(tr(ru, "Reset application", "Сброс приложения"), |ui| {
                ui.label(tr(ru, "This clears all local settings and data. Save a backup first.",
                    "Будут удалены все локальные настройки и данные. Сначала сделай резервную копию."));
                if ui.add_enabled(!locked && !pending && !dirty, egui::Button::new(tr(ru, "Reset…", "Сбросить…"))).clicked() {
                    *send = Some(Command::Post("profile/reset", json!({"confirmed":true})));
                }
            });
        });
    }

    fn players(&mut self, ui: &mut egui::Ui, view: &View, send: &mut Option<Command>) {
        let ru = view.ru;
        let d = &mut self.draft;
        ui.horizontal_wrapped(|ui| {
            for (i, p) in d.profiles.iter().enumerate() {
                let name = if p.name.is_empty() {
                    "…"
                } else {
                    p.name.as_str()
                };
                if ui.selectable_value(&mut d.active, i, name).changed() {
                    self.confirm_delete = false;
                }
            }
            if ui
                .add_enabled(
                    d.profiles.len() < 8,
                    egui::Button::new(tr(ru, "+ Add", "+ Добавить")),
                )
                .clicked()
            {
                d.add(ru);
                self.confirm_delete = false;
            }
            if ui
                .add_enabled(
                    d.profiles.len() > 1,
                    egui::Button::new(tr(ru, "Remove…", "Удалить…")),
                )
                .clicked()
            {
                self.confirm_delete = true;
            }
        });
        if self.confirm_delete {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(
                    ru,
                    "Remove the selected profile? Match history stays.",
                    "Удалить выбранный профиль? История матчей останется.",
                ));
                if ui.button(tr(ru, "Remove", "Удалить")).clicked() {
                    d.profiles.remove(d.active);
                    d.active = d.active.min(d.profiles.len() - 1);
                    self.confirm_delete = false;
                }
                if ui.button(tr(ru, "Cancel", "Отмена")).clicked() {
                    self.confirm_delete = false;
                }
            });
        }
        let p = &mut d.profiles[d.active];
        ui.push_id(p.id.clone(), |ui| {
            entry(
                ui,
                tr(ru, "Profile name", "Название профиля"),
                &mut p.name,
                "HotS",
                160,
            );
            ui.label(tr(ru, "Player nickname", "Ник игрока"));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut p.player_name)
                        .char_limit(160)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                p.player_toon_handle.clear();
            }
            if !p.player_toon_handle.is_empty() {
                ui.small(format!("HotS ID · {}", p.player_toon_handle));
            } else {
                ui.small(tr(
                    ru,
                    "Choose from a replay to distinguish players with the same name.",
                    "Выбери игрока из повтора, чтобы различать одинаковые ники.",
                ));
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(tr(ru, "Refresh players", "Обновить список игроков"))
                    .clicked()
                {
                    *send = Some(Command::RefreshReplays);
                }
                ui.small(tr(
                    ru,
                    "From recent replays in the saved folder",
                    "Из недавних повторов в сохранённой папке",
                ));
            });
            let mut seen = HashSet::new();
            egui::ScrollArea::vertical()
                .max_height(136.0)
                .id_salt("participants")
                .show(ui, |ui| {
                    for replay in view.replays.as_array().into_iter().flatten() {
                        for player in replay["players"].as_array().into_iter().flatten() {
                            let name = text(&player["name"]);
                            let id = text(&player["toonHandle"]);
                            if name.is_empty() || id.is_empty() || !seen.insert(id) {
                                continue;
                            }
                            if ui
                                .selectable_label(
                                    p.player_toon_handle == id,
                                    format!("{name}  ·  {id}"),
                                )
                                .clicked()
                            {
                                p.player_name = name.into();
                                p.player_toon_handle = id.into();
                            }
                        }
                    }
                    if seen.is_empty() {
                        ui.small(tr(
                            ru,
                            "No players found. Check the replay folder or type a nickname.",
                            "Игроки не найдены. Проверь папку повторов или введи ник.",
                        ));
                    }
                });
            entry(
                ui,
                tr(ru, "Replay folder", "Папка повторов"),
                &mut p.replay_root,
                tr(ru, "Automatic discovery", "Автоматический поиск"),
                1000,
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(tr(ru, "Check folder", "Проверить папку"))
                    .clicked()
                {
                    *send = Some(Command::Post(
                        "replayroot/check",
                        json!({"path":p.replay_root.trim()}),
                    ));
                }
                if ui
                    .button(tr(ru, "Use automatic discovery", "Искать автоматически"))
                    .clicked()
                {
                    p.replay_root.clear();
                }
            });
        });
    }

    fn twitch(&mut self, ui: &mut egui::Ui, view: &View, locked: bool, send: &mut Option<Command>) {
        let ru = view.ru;
        let st = &view.status;
        let pending = st["authPending"] == true;
        ui.heading("Twitch");
        if pending {
            let code = text(&st["authCode"]);
            ui.label(tr(
                ru,
                "Enter this code on Twitch. Keep it off stream.",
                "Введи этот код на Twitch. Не показывай его в эфире.",
            ));
            ui.horizontal_wrapped(|ui| {
                ui.monospace(code);
                if ui.button(tr(ru, "Copy code", "Скопировать код")).clicked() {
                    ui.ctx().copy_text(code.into());
                }
                if ui.button(tr(ru, "Open Twitch", "Открыть Twitch")).clicked() {
                    *send = Some(Command::Open("https://www.twitch.tv/activate".into()));
                }
            });
            return;
        }
        let connected = st["connected"] == true;
        if connected {
            ui.strong(format!("@{}", text(&st["channel"])));
        } else if st["twitchPhase"] == "unverified" {
            ui.label(tr(
                ru,
                "Checking Twitch connection…",
                "Проверяем подключение Twitch…",
            ));
        } else {
            ui.label(tr(ru, "Not connected", "Нет подключения"));
        }
        ui.add_enabled_ui(!locked, |ui| {
            entry(
                ui,
                "Client ID",
                &mut self.draft.client,
                tr(
                    ru,
                    "Public application ID",
                    "Публичный идентификатор приложения",
                ),
                160,
            );
            ui.small(tr(
                ru,
                "Use a public Twitch app. Never enter a Client Secret or token.",
                "Нужно публичное приложение Twitch. Не вводи Client Secret или токен.",
            ));
            if ui
                .link(tr(
                    ru,
                    "Twitch developer console",
                    "Консоль разработчика Twitch",
                ))
                .clicked()
            {
                *send = Some(Command::Open("https://dev.twitch.tv/console/apps".into()));
            }
        });
        let changed = self.draft.client.trim() != self.original.client;
        if changed || st["hasTwitchApp"] != true {
            ui.label(tr(
                ru,
                "Save a Client ID before connecting.",
                "Перед подключением сохрани Client ID.",
            ));
        }
        ui.label(tr(
            ru,
            "Sign in as the broadcaster to allow management of real channel predictions.",
            "Войди как владелец канала, чтобы разрешить управление реальными прогнозами.",
        ));
        let button = if connected {
            tr(ru, "Reconnect", "Переподключить")
        } else {
            tr(ru, "Connect Twitch", "Подключить Twitch")
        };
        if ui
            .add_enabled(
                !changed && st["hasTwitchApp"] == true,
                egui::Button::new(button),
            )
            .clicked()
        {
            *send = Some(Command::Post("auth", json!({})));
        }
    }
}

fn entry(ui: &mut egui::Ui, title: &str, value: &mut String, hint: &str, limit: usize) {
    ui.label(title);
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .char_limit(limit)
            .desired_width(f32::INFINITY),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_edits_are_staged_and_preserve_unrelated_preferences() {
        let base = json!({"lang":"ru","disableUpdateChecks":true,"playerName":"One","playerToonHandle":"p"});
        let mut settings = Settings::new(&base);
        assert!(!settings.dirty());
        settings.draft.add(true);
        settings.draft.profiles[1].player_name = " Two ".into();
        let saved = settings.draft.payload(&base);
        assert!(settings.dirty());
        assert_eq!(saved["playerName"], "Two");
        assert_eq!(saved["playerToonHandle"], "");
        assert_eq!(saved["gameProfiles"][0]["playerToonHandle"], "p");
        assert_eq!(saved["disableUpdateChecks"], true);
        settings.applied(&saved);
        assert!(!settings.dirty());
        assert_eq!(settings.draft.active, 1);
    }

    #[test]
    fn checks_outcome_defaults_and_profile_limits() {
        let mut d = Draft::new(&json!({"lang":"ru","predictionLoss":" ПОБЕДА "}));
        assert!(d.error(true).is_some());
        d.loss.clear();
        for _ in 0..12 {
            d.add(true);
        }
        assert_eq!(d.profiles.len(), 8);
        assert!(d.error(true).is_none());
        d.profiles[1].name = " hots ".into();
        assert!(d.error(true).is_some());
    }
}
