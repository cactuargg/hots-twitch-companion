//! Native, read-only replay inspection and local journal editing. All disk and
//! archive work belongs to the worker. A journal edit never settles a prediction.
use super::{Command, View};
use crate::Query;
use chrono::{DateTime, Local};
use eframe::egui::{self, Button, ComboBox, Grid, ProgressBar, TextEdit, Ui};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const MODES: [&str; 6] = ["all", "50091", "50001", "50101", "50051", "0"];
const PAGE: usize = 12;

#[derive(Clone, Copy)]
struct Lang(bool);

impl Lang {
    fn t(self, en: &'static str, ru: &'static str) -> &'static str {
        if self.0 {
            ru
        } else {
            en
        }
    }

    fn mode(self, code: &str) -> &'static str {
        match code {
            "all" => self.t("All modes", "Все режимы"),
            "50091" => "Storm League",
            "50001" => self.t("Quick Match", "Быстрая игра"),
            "50101" => "ARAM",
            "50051" => self.t("Unranked Draft", "Без рейтинга"),
            _ => self.t("Custom / unknown", "Своя игра / прочее"),
        }
    }

    fn result(self, result: &str) -> &'static str {
        match result {
            "win" => self.t("Win", "Победа"),
            "loss" => self.t("Loss", "Поражение"),
            _ => self.t("Unknown", "Неизвестно"),
        }
    }
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn number(v: &Value, key: &str) -> i64 {
    v[key].as_i64().unwrap_or_default()
}

fn date(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms)
        .filter(|_| ms > 0)
        .map(|at| {
            at.with_timezone(&Local)
                .format("%d.%m.%Y %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}

fn modes(ui: &mut Ui, l: Lang, mode: &mut usize) -> bool {
    let before = *mode;
    ComboBox::from_id_salt("records-mode")
        .selected_text(l.mode(MODES[*mode]))
        .show_ui(ui, |ui| {
            for (i, code) in MODES.iter().enumerate() {
                ui.selectable_value(mode, i, l.mode(code));
            }
        });
    before != *mode
}

fn pages(ui: &mut Ui, l: Lang, current: usize, total: usize) -> Option<usize> {
    if total < 2 {
        return None;
    }
    let mut target = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(current > 1, Button::new(l.t("Previous", "Назад")))
            .clicked()
        {
            target = Some(current.saturating_sub(1));
        }
        ui.label(format!("{current} / {total}"));
        if ui
            .add_enabled(current < total, Button::new(l.t("Next", "Далее")))
            .clicked()
        {
            target = Some(current + 1);
        }
    });
    target
}

fn import(ui: &mut Ui, view: &View, send: &mut Option<Command>, stats: bool) {
    let l = Lang(view.ru);
    let job = &view.journal["import"];
    let running = job["running"] == true;
    let done = number(job, "processed");
    let total = number(job, "total");
    ui.horizontal_wrapped(|ui| {
        if running {
            if ui
                .add_enabled(
                    !view.busy,
                    Button::new(l.t("Stop import", "Остановить импорт")),
                )
                .clicked()
            {
                *send = Some(Command::Post(
                    "sessions/import/stop",
                    json!({"id": job["id"]}),
                ));
            }
            ui.add(
                ProgressBar::new(done as f32 / total.max(1) as f32)
                    .desired_width(200.0)
                    .text(format!("{done} / {total}")),
            );
        } else {
            let ready = !view.busy && (stats || !s(&view.journal, "player").is_empty());
            if ui
                .add_enabled(ready, Button::new(l.t("Import replays", "Импорт реплеев")))
                .clicked()
            {
                let body = if stats {
                    json!({"source":"statistics"})
                } else {
                    json!({})
                };
                *send = Some(Command::Post("sessions/import", body));
            }
        }
        if !s(job, "status").is_empty() {
            let state = match s(job, "status") {
                "failed" => l.t("Failed", "Ошибка"),
                "stopped" => l.t("Stopped", "Остановлено"),
                "complete" if total == 0 => {
                    l.t("No replay files found", "Файлы реплеев не найдены")
                }
                "complete" => l.t("Complete", "Готово"),
                _ => l.t("Reading files", "Чтение файлов"),
            };
            ui.small(format!(
                "{} · {} {} · {} {} · {} {}",
                state,
                l.t("New replays", "Новых реплеев"),
                number(job, "indexed"),
                l.t("In journal", "В журнале"),
                number(job, "added"),
                l.t("Skipped", "Пропущено"),
                number(job, "errors")
            ));
        }
    });
    if !s(job, "error").is_empty() {
        ui.colored_label(ui.visuals().warn_fg_color, s(job, "error"));
    }
}

fn roster(ui: &mut Ui, l: Lang, row: &Value) {
    ui.small(s(row, "file"));
    for key in ["error", "selectionError"] {
        if !s(row, key).is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, s(row, key));
        }
    }
    if rows(&row["players"]).is_empty() {
        return;
    }
    egui::ScrollArea::horizontal()
        .id_salt("lineup")
        .show(ui, |ui| {
            Grid::new("roster").striped(true).show(ui, |ui| {
                for h in [
                    l.t("Team", "Команда"),
                    l.t("Player", "Игрок"),
                    l.t("Hero", "Герой"),
                    l.t("Result", "Исход"),
                    "ID",
                ] {
                    ui.strong(h);
                }
                ui.end_row();
                for p in rows(&row["players"]) {
                    ui.label((number(p, "team") + 1).to_string());
                    ui.label(s(p, "name"));
                    ui.label(s(p, "hero"));
                    ui.label(l.result(s(p, "result")));
                    ui.weak(s(p, "toonHandle"));
                    ui.end_row();
                }
            });
        });
}

#[derive(Clone, Default)]
struct Filter {
    players: bool,
    mode: usize,
    search: String,
    player: String,
    name: String,
    page: usize,
}

impl Filter {
    fn query(&self) -> Query {
        Query::from([
            (
                "kind".into(),
                (if self.players { "players" } else { "heroes" }).into(),
            ),
            ("mode".into(), MODES[self.mode].into()),
            ("player".into(), self.player.clone()),
            ("search".into(), self.search.trim().to_owned()),
            ("page".into(), self.page.max(1).to_string()),
        ])
    }
}

#[derive(Default)]
struct Edit {
    id: String,
    result: String,
    excluded: bool,
    session: String,
}

fn session_label(l: Lang, session: &Value) -> String {
    let start = date(number(session, "startedAt"));
    if number(session, "endedAt") == 0 {
        format!("{} · {start}", l.t("Current", "Текущая"))
    } else {
        start
    }
}

impl Edit {
    fn from_row(m: &Value) -> Self {
        Self {
            id: s(m, "id").into(),
            result: s(m, "result").into(),
            excluded: m["excluded"] == true,
            session: s(m, "sessionId").into(),
        }
    }

    fn changes(&self, m: &Value) -> Option<Value> {
        if self.id.is_empty() || self.id != s(m, "id") {
            return None;
        }
        let mut delta = json!({"matchId":self.id});
        if self.result != s(m, "result") {
            delta["result"] = json!(self.result);
        }
        if self.excluded != (m["excluded"] == true) {
            delta["excluded"] = json!(self.excluded);
        }
        if !self.session.is_empty() && self.session != s(m, "sessionId") {
            delta["sessionId"] = json!(self.session);
        }
        (delta.as_object()?.len() > 1).then_some(delta)
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        l: Lang,
        m: &Value,
        sessions: &[&Value],
        send: &mut Option<Command>,
    ) -> bool {
        ui.small(format!(
            "{} · {} {} · {}",
            l.mode(&number(m, "mode").to_string()),
            l.t("Replay result", "В реплее"),
            l.result(s(m, "originalResult")),
            l.t(
                "Local score edits only",
                "Правки влияют только на местный счёт"
            )
        ));
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            for value in ["win", "loss", "unknown"] {
                ui.selectable_value(&mut self.result, value.into(), l.result(value));
            }
            ui.checkbox(
                &mut self.excluded,
                l.t("Exclude from score", "Исключить из счёта"),
            );
            let selected = sessions
                .iter()
                .find(|row| s(row, "id") == self.session)
                .map(|row| session_label(l, row))
                .unwrap_or_else(|| l.t("Assign session", "Назначить сессию").into());
            ComboBox::from_id_salt("assign")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for row in sessions {
                        ui.selectable_value(
                            &mut self.session,
                            s(row, "id").into(),
                            session_label(l, row),
                        );
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            let delta = self.changes(m);
            if ui
                .add_enabled(
                    delta.is_some(),
                    Button::new(l.t("Save changes", "Сохранить правки")),
                )
                .clicked()
            {
                if let Some(body) = delta {
                    *send = Some(Command::Post("sessions/match", body));
                    close = true;
                }
            }
            if ui.button(l.t("Cancel", "Отмена")).clicked() {
                close = true;
            }
        });
        close
    }
}

#[derive(Default)]
pub struct Records {
    filter: Filter,
    back: Option<Filter>,
    request: Option<Instant>,
    recent: bool,
    owner: String,
    session: String,
    mode: usize,
    search: String,
    page: usize,
    edit: Edit,
    confirm: Option<(&'static str, Value, String)>,
}

impl Records {
    fn confirm_split(
        &mut self,
        ui: &mut Ui,
        l: Lang,
        current: &Value,
        busy: bool,
        send: &mut Option<Command>,
    ) {
        let Some((route, body, original)) = self.confirm.clone() else {
            return;
        };
        if s(current, "id") != original {
            self.confirm = None;
            return;
        }
        let question = match route {
            "sessions/undo" => l.t(
                "Merge the current session into the previous one?",
                "Объединить текущую сессию с предыдущей?",
            ),
            "sessions/boundary" => l.t(
                "Move this match and later matches into a new session?",
                "Перенести этот матч и последующие в новую сессию?",
            ),
            _ => l.t(
                "Start a new session with a score of zero?",
                "Начать новую сессию с нулевым счётом?",
            ),
        };
        egui::Window::new(l.t("Session score", "Счёт сессии"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                ui.set_max_width(360.0);
                ui.label(question);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy, Button::new(l.t("Confirm", "Подтвердить")))
                        .clicked()
                    {
                        *send = Some(Command::Post(route, body));
                        self.confirm = None;
                        self.session.clear();
                        self.edit = Edit::default();
                        self.page = 1;
                    }
                    if ui.button(l.t("Cancel", "Отмена")).clicked() {
                        self.confirm = None;
                    }
                });
            });
    }

    pub fn history(&mut self, ui: &mut egui::Ui, view: &View, send: &mut Option<Command>) {
        let l = Lang(view.ru);
        let j = &view.journal;
        let player = s(j, "player");
        if self.owner != player {
            self.owner = player.into();
            self.page = 1;
            self.session.clear();
            self.search.clear();
            self.edit = Edit::default();
            self.confirm = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading(l.t("Match history", "История матчей"));
            ui.selectable_value(&mut self.recent, false, l.t("Journal", "Журнал"));
            ui.selectable_value(
                &mut self.recent,
                true,
                l.t("Recent files", "Недавние файлы"),
            );
            if ui
                .add_enabled(!view.busy, Button::new(l.t("Refresh", "Обновить")))
                .clicked()
            {
                *send = Some(Command::History(Query::new()));
            }
        });
        if self.recent {
            ui.weak(l.t(
                "Up to 12 recent replays. Viewing a file does not change predictions.",
                "До 12 последних реплеев. Просмотр файла не влияет на прогнозы.",
            ));
            if rows(&view.replays).is_empty() {
                ui.label(l.t(
                    "No files yet. Check the replay folder in Settings.",
                    "Файлов пока нет. Проверьте папку реплеев в настройках.",
                ));
            }
            for f in rows(&view.replays) {
                let at = DateTime::parse_from_rfc3339(s(f, "modified"))
                    .map(|d| date(d.timestamp_millis()))
                    .unwrap_or_default();
                let title = if s(f, "map").is_empty() {
                    s(f, "file")
                } else {
                    s(f, "map")
                };
                ui.push_id(s(f, "key"), |ui| {
                    ui.collapsing(
                        format!("{at}   {title}   {}", l.result(s(f, "result"))),
                        |ui| roster(ui, l, f),
                    );
                });
            }
            return;
        }
        if j["player"].is_null() {
            ui.spinner();
            return;
        }
        if player.is_empty() {
            ui.label(l.t("Choose a player in Settings to use the journal. You can already inspect recent files.",
                "Выберите игрока в настройках для ведения журнала. Недавние файлы уже можно смотреть."));
            return;
        }
        let sessions: Vec<_> = rows(&j["sessions"])
            .iter()
            .rev()
            .filter(|v| s(v, "player") == player)
            .collect();
        let current = &j["current"];
        let started = number(current, "startedAt");
        let name = s(&view.cfg, "playerName");
        ui.horizontal_wrapped(|ui| {
            ui.strong(if name.is_empty() { player } else { name });
            if started > 0 {
                ui.label(format!("{} {}", l.t("Since", "Сессия с"), date(started)));
                ui.heading(format!("{} – {}", number(j, "wins"), number(j, "losses")));
                if j["preferences"]["rankedOnly"] == true {
                    ui.small(l.t("Ranked only", "Только рейтинг"));
                }
            }
        });
        ui.add_enabled_ui(!view.busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut enabled = j["preferences"]["enabled"] == true;
                if ui
                    .checkbox(
                        &mut enabled,
                        l.t("Track session score", "Вести счёт сессии"),
                    )
                    .changed()
                {
                    *send = Some(Command::Post(
                        "sessions/preferences",
                        json!({"controls":{"enabled":enabled}}),
                    ));
                }
                if ui.button(l.t("New session", "Новая сессия")).clicked() {
                    self.confirm = Some(("sessions/new", json!({}), s(current, "id").into()));
                }
                let can_undo =
                    started > 0 && sessions.iter().any(|v| number(v, "endedAt") == started);
                if ui
                    .add_enabled(
                        can_undo,
                        Button::new(l.t("Undo split", "Объединить с прошлой")),
                    )
                    .clicked()
                {
                    self.confirm = Some(("sessions/undo", json!({}), s(current, "id").into()));
                }
            });
        });
        import(ui, view, send, false);
        if !s(j, "scanError").is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, s(j, "scanError"));
        }
        ui.separator();
        let mut choices = vec![
            (String::new(), l.t("All matches", "Все матчи").to_owned()),
            (
                "unassigned".into(),
                l.t("Without a session", "Без сессии").into(),
            ),
            ("excluded".into(), l.t("Excluded", "Исключённые").into()),
        ];
        for session in &sessions {
            choices.push((s(session, "id").into(), session_label(l, session)));
        }
        if !choices.iter().any(|(id, _)| id == &self.session) {
            self.session.clear();
        }
        let selected = choices
            .iter()
            .find(|(id, _)| id == &self.session)
            .map(|(_, label)| label.clone())
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("records-session")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (id, label) in choices {
                        if ui.selectable_value(&mut self.session, id, label).changed() {
                            self.page = 1;
                        }
                    }
                });
            if modes(ui, l, &mut self.mode) {
                self.page = 1;
            }
            if ui
                .add(
                    TextEdit::singleline(&mut self.search)
                        .char_limit(160)
                        .desired_width(180.0)
                        .hint_text(l.t("Map, hero or file", "Карта, герой или файл")),
                )
                .changed()
            {
                self.page = 1;
            }
        });
        let term = self.search.trim().to_lowercase();
        let mut matches: Vec<_> = rows(&j["matches"])
            .iter()
            .filter(|m| {
                s(m, "player") == player
                    && (self.mode == 0 || MODES[self.mode] == number(m, "mode").to_string())
                    && (match self.session.as_str() {
                        "" => true,
                        "unassigned" => {
                            s(m, "sessionId").is_empty() || m["needsAssignment"] == true
                        }
                        "excluded" => m["excluded"] == true,
                        id => s(m, "sessionId") == id,
                    })
                    && (term.is_empty()
                        || ["hero", "map", "file"]
                            .iter()
                            .any(|key| s(m, key).to_lowercase().contains(&term)))
            })
            .collect();
        matches.sort_by_key(|m| std::cmp::Reverse(number(m, "recordedAt")));
        let count = matches.len().div_ceil(PAGE).max(1);
        self.page = self.page.clamp(1, count);
        if matches.is_empty() {
            ui.label(l.t(
                "No matching games. Check filters or import replays.",
                "Матчи не найдены. Проверьте фильтры или импортируйте реплеи.",
            ));
        } else {
            ui.small(format!(
                "{} {} · {}",
                l.t("Matches", "Матчей"),
                matches.len(),
                l.t(
                    "Select a match for details or edits",
                    "Выберите матч для просмотра и правки"
                )
            ));
        }
        for m in matches.into_iter().skip((self.page - 1) * PAGE).take(PAGE) {
            ui.push_id(s(m, "id"), |ui| {
                let selected = self.edit.id == s(m, "id");
                let flag = if m["excluded"] == true {
                    l.t("Excluded", "Исключён")
                } else if s(m, "sessionId").is_empty() {
                    l.t("No session", "Без сессии")
                } else if m["manual"] == true {
                    l.t("Edited", "Изменён")
                } else {
                    ""
                };
                let label = format!(
                    "{}   {}   {}   {}   {}",
                    date(number(m, "recordedAt")),
                    s(m, "map"),
                    s(m, "hero"),
                    l.result(s(m, "result")),
                    flag
                );
                if ui.selectable_label(selected, label).clicked() {
                    self.confirm = None;
                    self.edit = if selected {
                        Edit::default()
                    } else {
                        Edit::from_row(m)
                    };
                }
                if self.edit.id == s(m, "id") {
                    ui.group(|ui| {
                        roster(ui, l, m);
                        ui.add_enabled_ui(!view.busy, |ui| {
                            if self.edit.controls(ui, l, m, &sessions, send) {
                                self.edit = Edit::default();
                            }
                            if number(m, "startedAt") > started
                                && ui
                                    .button(
                                        l.t("Start a session here", "Начать сессию с этого матча"),
                                    )
                                    .clicked()
                            {
                                self.confirm = Some((
                                    "sessions/boundary",
                                    json!({"matchId":m["id"]}),
                                    s(current, "id").into(),
                                ));
                            }
                        });
                    });
                }
            });
        }
        if let Some(next) = pages(ui, l, self.page, count) {
            self.page = next;
        }
        self.confirm_split(ui, l, current, view.busy, send);
    }

    pub fn statistics(&mut self, ui: &mut egui::Ui, view: &View, send: &mut Option<Command>) {
        let l = Lang(view.ru);
        let data = &view.stats;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            ui.heading(l.t("Local replay statistics", "Статистика реплеев"));
            refresh = ui.button(l.t("Refresh", "Обновить")).clicked();
        });
        ui.weak(l.t(
            "All profiles. Journal edits leave replay results unchanged.",
            "Все профили. Правки журнала не меняют результаты в реплеях.",
        ));
        import(ui, view, send, true);
        ui.separator();
        if self.back.is_some() {
            ui.horizontal_wrapped(|ui| {
                if ui.button(l.t("Back to players", "К игрокам")).clicked() {
                    if let Some(old) = self.back.take() {
                        self.filter = old;
                    }
                    refresh = true;
                }
                ui.strong(self.filter.name.as_str());
                ui.weak(self.filter.player.as_str());
            });
        }
        ui.horizontal_wrapped(|ui| {
            let f = &mut self.filter;
            if self.back.is_none() {
                for (players, label) in [
                    (false, l.t("Heroes", "Герои")),
                    (true, l.t("Players", "Игроки")),
                ] {
                    if ui
                        .selectable_value(&mut f.players, players, label)
                        .changed()
                    {
                        f.search.clear();
                        f.page = 1;
                        refresh = true;
                    }
                }
            }
            if modes(ui, l, &mut f.mode) {
                f.page = 1;
                refresh = true;
            }
            let hint = if f.players {
                l.t("Player or ID", "Игрок или ID")
            } else {
                l.t("Hero", "Герой")
            };
            let input = ui.add(
                TextEdit::singleline(&mut f.search)
                    .desired_width(165.0)
                    .char_limit(160)
                    .hint_text(hint),
            );
            if input.changed() {
                f.page = 1;
                self.request = Some(Instant::now() + Duration::from_millis(250));
            }
            if input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                refresh = true;
            }
            if ui
                .button(l.t("Reset filters", "Сбросить фильтры"))
                .clicked()
            {
                f.mode = 0;
                f.search.clear();
                f.page = 1;
                refresh = true;
            }
        });
        if refresh {
            self.request = Some(Instant::now());
        }
        if let Some(when) = self.request {
            if Instant::now() >= when && !view.busy && send.is_none() {
                *send = Some(Command::Stats(self.filter.query()));
                self.request = None;
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(70));
            }
        }
        if data["rows"].is_null() || view.busy || send.is_some() || self.request.is_some() {
            ui.label(l.t("Loading statistics…", "Загрузка статистики…"));
            return;
        }
        let players = s(data, "kind") == "players";
        ui.horizontal_wrapped(|ui| {
            for (key, caption) in [
                ("matches", l.t("Replays", "Реплеев")),
                ("observations", l.t("Player results", "Результатов игроков")),
                ("skipped", l.t("Skipped", "Пропущено")),
                ("total", l.t("Rows", "Строк")),
            ] {
                ui.weak(caption);
                ui.strong(number(data, key).to_string());
            }
        });
        if number(data, "from") > 0 {
            ui.small(format!(
                "{} — {}",
                date(number(data, "from")),
                date(number(data, "to"))
            ));
        }
        if rows(&data["rows"]).is_empty() {
            ui.label(if number(data, "revision") == 0 {
                l.t(
                    "Import replays to see results here.",
                    "Импортируйте реплеи, чтобы увидеть статистику.",
                )
            } else {
                l.t(
                    "No results for these filters.",
                    "По этим фильтрам ничего не найдено.",
                )
            });
            return;
        }
        if players {
            ui.small(l.t(
                "Select a player to view their heroes.",
                "Выберите игрока, чтобы увидеть его героев.",
            ));
        }
        egui::ScrollArea::horizontal()
            .id_salt("stats-scroll")
            .show(ui, |ui| {
                Grid::new("stats-grid")
                    .striped(true)
                    .spacing([16.0, 7.0])
                    .show(ui, |ui| {
                        let first = if players {
                            l.t("Player", "Игрок")
                        } else {
                            l.t("Hero", "Герой")
                        };
                        for h in [
                            first,
                            l.t("Games", "Игр"),
                            l.t("Wins", "Побед"),
                            l.t("Losses", "Поражений"),
                            l.t("Win rate", "Винрейт"),
                            l.t("Last played", "Последняя игра"),
                        ] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for r in rows(&data["rows"]) {
                            if players {
                                ui.vertical(|ui| {
                                    if ui.button(s(r, "name")).clicked() {
                                        self.back = Some(self.filter.clone());
                                        self.filter = Filter {
                                            mode: self.filter.mode,
                                            player: s(r, "key").into(),
                                            name: s(r, "name").into(),
                                            ..Default::default()
                                        };
                                        *send = Some(Command::Stats(self.filter.query()));
                                    }
                                    ui.small(s(r, "key"));
                                });
                            } else {
                                ui.label(s(r, "name"));
                            }
                            for key in ["games", "wins", "losses"] {
                                ui.monospace(number(r, key).to_string());
                            }
                            let percent = r["winRate"].as_f64().unwrap_or_default();
                            let value = format!("{percent:.1}%");
                            if number(r, "games") < 5 {
                                ui.weak(format!("{value} *"))
                                    .on_hover_text(l.t("Under five games", "Меньше пяти игр"));
                            } else {
                                ui.strong(value);
                            }
                            ui.small(date(number(r, "lastSeen")));
                            ui.end_row();
                        }
                    });
            });
        let current = number(data, "page").max(1) as usize;
        if let Some(next) = pages(ui, l, current, number(data, "pages").max(1) as usize) {
            self.filter.page = next;
            *send = Some(Command::Stats(self.filter.query()));
        }
        ui.small(l.t(
            "* Under five games. Each player contributes one result per replay.",
            "* Меньше пяти игр. Каждый игрок даёт один результат за матч.",
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_keep_mode_page_and_exact_account() {
        let all = Filter::default().query();
        assert_eq!(all["kind"], "heroes");
        assert_eq!(all["page"], "1");
        assert_eq!(all["mode"], "all");
        let f = Filter {
            mode: 1,
            player: "2-hero-1-123".into(),
            page: 3,
            search: " Джайна ".into(),
            ..Default::default()
        };
        let q = f.query();
        assert_eq!(q["mode"], "50091");
        assert_eq!(q["search"], "Джайна");
        assert_eq!(q["player"], "2-hero-1-123");
        assert_eq!(q["page"], "3");
    }

    #[test]
    fn editing_only_sends_changed_fields_for_the_selected_match() {
        let m = json!({"id":"one","result":"win","sessionId":"a","excluded":false});
        let mut edit = Edit::from_row(&m);
        assert!(edit.changes(&m).is_none());
        edit.excluded = true;
        assert_eq!(
            edit.changes(&m).unwrap(),
            json!({"matchId":"one","excluded":true})
        );
        edit.result = "loss".into();
        edit.session = "b".into();
        assert_eq!(
            edit.changes(&m).unwrap(),
            json!({
                "matchId":"one","result":"loss","sessionId":"b","excluded":true
            })
        );
        assert!(edit.changes(&json!({"id":"two"})).is_none());
    }
}
