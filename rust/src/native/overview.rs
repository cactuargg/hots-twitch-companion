//! Native status screen. Decisions carry the identity visible at click time.
//! The shell owns confirmation dialogs and dispatch, including immediate Stop.
use super::{Command, View};
use eframe::egui::{self, Button, Color32, RichText};
use serde_json::{json, Value};

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn time(v: &Value) -> String {
    v.as_i64()
        .filter(|n| *n > 0)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%d.%m %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

fn prediction_command(status: &Value, action: &str) -> Option<Command> {
    let id = text(&status["activePredictionId"]);
    let started = status["activePredictionStartedAt"].as_i64()?;
    let pending = text(&status["pendingOutcome"]);
    if status["active"] != true
        || id.is_empty()
        || started <= 0
        || (!pending.is_empty() && action != pending && action != "sync")
    {
        return None;
    }
    let mut body = json!({"id":id, "startedAt":started});
    let route = match action {
        "recheck" => "prediction/recheck",
        "win" | "loss" | "cancel" | "sync" => {
            body["outcome"] = json!(action);
            "prediction/manual"
        }
        _ => return None,
    };
    Some(Command::Post(route, body))
}

fn scanner(v: &Value, ru: bool) -> &'static str {
    let (en, russian) = match text(&v["code"]) {
        "waiting_replay" => ("Waiting for a replay", "Ожидаем реплей"),
        "writing" => ("Replay is being written", "Игра записывает реплей"),
        "correlation_incomplete" => (
            "Scan incomplete. Check the replay folder.",
            "Поиск не завершён. Проверьте папку реплеев.",
        ),
        "correlation_ambiguous" => (
            "Multiple matches. Check the result manually.",
            "Несколько совпадений. Проверьте результат вручную.",
        ),
        "correlation_mismatch" => ("No matching replay yet", "Подходящего реплея пока нет"),
        "correlation_unavailable" => (
            "Automatic result unavailable",
            "Автоматическое завершение недоступно",
        ),
        "settle_error" => (
            "Twitch result not confirmed",
            "Twitch не подтвердил результат",
        ),
        "create_error" => ("Check prediction creation", "Проверьте создание прогноза"),
        "settled" => ("Prediction closed", "Прогноз завершён"),
        "checking" => ("Checking replay", "Проверка реплея"),
        _ => ("No scan yet", "Проверок пока не было"),
    };
    if ru {
        russian
    } else {
        en
    }
}

pub fn ui(ui: &mut egui::Ui, view: &View, send: &mut Option<Command>, dirty: bool) {
    let t = |en: &'static str, ru: &'static str| if view.ru { ru } else { en };
    let st = &view.status;
    let running = st["running"] == true;
    let active = st["active"] == true;
    let uncertain = st["creationUnconfirmed"] == true;
    let connected = st["connected"] == true && st["authPending"] != true;
    let name = text(&st["playerName"]);
    let handle = text(&st["playerToonHandle"]);
    let selected = !name.is_empty() || !handle.is_empty();
    let warning = ui.visuals().warn_fg_color;
    let accent = if ui.visuals().dark_mode {
        Color32::from_rgb(99, 222, 187)
    } else {
        Color32::from_rgb(0, 111, 94)
    };
    let quiet = ui.visuals().weak_text_color();
    let ready = connected && selected && !dirty && !uncertain && !view.busy;
    let scan = &st["replayScan"];
    let journal = &view.journal;

    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let phase = if !running { t("Monitoring off", "Отслеживание выключено") }
                else if uncertain { t("Check Twitch", "Требуется проверка Twitch") }
                else if active { t("Tracking match", "Матч отслеживается") }
                else { t("Waiting for a match", "Ожидание матча") };
            ui.label(RichText::new(phase).size(22.0).strong()
                .color(if uncertain { warning } else if running { accent } else { ui.visuals().text_color() }));
            let action = if running { t("Stop", "Остановить") }
                else if active { t("Resume", "Продолжить") } else { t("Start monitoring", "Запустить") };
            // Stopping is intentionally independent of busy, auth and dirty state.
            if ui.add_enabled(running || ready, Button::new(RichText::new(action).strong())
                .min_size(egui::vec2(134.0, 36.0))).clicked() {
                *send = Some(if running { Command::Post("automation/stop", json!({})) }
                    else { Command::Post("automation/start", json!({"confirmedRealMode":true})) });
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak("Twitch");
            let channel = match text(&st["twitchPhase"]) {
                "connected" => text(&st["channel"]),
                "authorizing" => t("Signing in…", "Вход…"),
                "unverified" => t("Not verified", "Не подтверждён"),
                _ => t("Disconnected", "Нет подключения"),
            };
            ui.colored_label(if connected { accent } else { warning }, channel);
            ui.separator();
            ui.weak("HotS");
            ui.strong(if !name.is_empty() { name } else if selected { handle } else { t("No player", "Игрок не выбран") });
            if !name.is_empty() && !handle.is_empty() { ui.small(handle); }
        });
        if dirty {
            ui.colored_label(warning, t("Save or discard changes in Settings before starting.",
                "Перед запуском сохраните или отмените правки в настройках."));
        }
        if !selected || !connected {
            ui.label(t("Choose a HotS player and connect your Twitch channel in Settings.",
                "Выберите игрока HotS и подключите канал Twitch в настройках."));
        } else if handle.is_empty() {
            ui.colored_label(warning, t("Nickname only. Finish predictions manually or select an account from a replay.",
                "Указан только ник. Завершайте прогнозы вручную или выберите аккаунт из реплея."));
        }
        if running && active {
            ui.small(t("Stopping leaves the prediction open on Twitch.", "При остановке прогноз на Twitch останется открытым."));
        }
    });

    ui.add_space(6.0);
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.heading(t("Prediction", "Прогноз"));
            if active {
                let seconds = st["predictionWindowSecondsLeft"].as_i64().unwrap_or(0);
                if seconds > 0 {
                    ui.colored_label(accent, format!("{}  ≈ {:02}:{:02}",
                        t("Time to bet", "Приём ставок"), seconds / 60, seconds % 60));
                } else { ui.strong(t("Waiting for result", "Ожидание результата")); }
                ui.weak(time(&st["activePredictionStartedAt"]));
            } else if !uncertain { ui.weak(t("No active prediction", "Активного прогноза нет")); }
        });
        if uncertain {
            ui.colored_label(warning, t("Creation was not confirmed. Check Twitch and close any open prediction before continuing.",
                "Создание не подтверждено. Проверьте Twitch и закройте открытый прогноз перед продолжением."));
            if ui.add_enabled(connected && !view.busy, Button::new(t("Verify channel", "Проверить канал"))).clicked() {
                *send = Some(Command::Post("prediction/acknowledge-unconfirmed", json!({"confirmed":true})));
            }
        } else if active {
            let pending = text(&st["pendingOutcome"]);
            if !pending.is_empty() {
                ui.colored_label(warning, t("A decision is saved. Retry it or check the result on Twitch.",
                    "Решение сохранено. Повторите отправку или сверьте результат с Twitch."));
            }
            ui.horizontal_wrapped(|ui| {
                for (key, label) in [
                    ("win", t("Win", "Победа")), ("loss", t("Loss", "Поражение")),
                    ("cancel", t("Refund points", "Вернуть баллы")),
                    ("recheck", t("Resolve from replay", "Завершить по реплею")),
                    ("sync", t("Sync with Twitch", "Сверить с Twitch")),
                ] {
                    let Some(command) = prediction_command(st, key) else { continue };
                    let caption = if pending == key { format!("{} · {label}", t("Retry", "Повторить")) }
                        else { label.to_owned() };
                    if ui.add_enabled(!view.busy && connected, Button::new(caption)).clicked() {
                        *send = Some(command);
                    }
                }
            });
            ui.small(t("Sync reads Twitch. Resolving from a matching replay can pay points.",
                "Сверка только читает Twitch. Завершение по совпавшему реплею может выплатить баллы."));
        }
        if !text(&st["lastResult"]).is_empty() {
            let raw = text(&st["lastResult"]);
            let result = match raw.split_whitespace().next().unwrap_or("") {
                "win" => t("Win", "Победа"), "loss" => t("Loss", "Поражение"),
                "cancel" => t("Refund", "Возврат"), "external" => t("Closed externally", "Закрыт на Twitch"),
                _ => raw,
            };
            ui.weak(format!("{}   {}   {}", t("Last result", "Последний итог"), result, time(&st["lastSettlementAt"])))
                .on_hover_text(raw);
        }
        if active || !text(&scan["detail"]).is_empty() {
            ui.label(scanner(scan, view.ru));
            if !text(&scan["detail"]).is_empty() { ui.colored_label(warning, text(&scan["detail"])); }
        }
    });

    ui.add_space(6.0);
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.heading(t("Session", "Сессия"));
            let wins = journal["wins"].as_u64().unwrap_or_default();
            let losses = journal["losses"].as_u64().unwrap_or_default();
            ui.label(
                RichText::new(format!("{wins} – {losses}"))
                    .size(24.0)
                    .strong()
                    .color(accent),
            );
            ui.small(t("Wins / losses", "Победы / поражения"));
            let mut enabled = journal["preferences"]["enabled"] == true;
            if ui
                .add_enabled(
                    !view.busy && !journal["preferences"].is_null() && (selected || enabled),
                    egui::Checkbox::new(&mut enabled, t("Track score", "Вести счёт")),
                )
                .changed()
            {
                *send = Some(Command::Post(
                    "sessions/preferences",
                    json!({"controls":{"enabled":enabled}}),
                ));
            }
        });
        if !journal["current"].is_null() {
            let since = time(&journal["current"]["startedAt"]);
            let scope = if journal["preferences"]["rankedOnly"] == true {
                "Storm League"
            } else {
                t("All modes", "Все режимы")
            };
            ui.small(format!("{} {since}   ·   {scope}", t("Since", "Начало")));
        }
        if view.widget["phase"] == "live" {
            let player = &view.widget["streamer"];
            ui.horizontal_wrapped(|ui| {
                ui.strong(t("Lobby", "Лобби"));
                ui.label(text(&player["name"]));
                ui.label(text(&player["hero"]));
                if let Some(percent) = view.widget["estimate"]["percent"].as_u64() {
                    ui.weak(format!(
                        "{} {percent}%",
                        t("Local win estimate", "Оценка победы по истории")
                    ));
                }
                if let Some(familiar) = view.widget["familiar"].as_array() {
                    ui.weak(format!(
                        "{} {}",
                        t("Known players", "Знакомых игроков"),
                        familiar.len()
                    ));
                }
            });
        }
        if !text(&journal["scanError"]).is_empty() {
            ui.colored_label(warning, text(&journal["scanError"]));
        }
    });

    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                !view.busy && !dirty,
                Button::new(t("Inspect latest replay", "Проверить последний реплей")),
            )
            .clicked()
        {
            *send = Some(Command::Post("replay/check", json!({})));
        }
        ui.small(t(
            "Read only. No Twitch actions.",
            "Только просмотр, без действий на Twitch.",
        ));
    });
    ui.collapsing(
        t("Diagnostics and log", "Диагностика и журнал событий"),
        |ui| {
            ui.label(format!(
                "{}   {}",
                scanner(scan, view.ru),
                time(&scan["checkedAt"])
            ));
            if !text(&scan["file"]).is_empty() {
                ui.weak(text(&scan["file"]));
            }
            if active {
                ui.monospace(format!("Twitch ID   {}", text(&st["activePredictionId"])));
            }
            ui.separator();
            let logs = st["logs"].as_array().map(Vec::as_slice).unwrap_or_default();
            if logs.is_empty() {
                ui.weak(t("No events yet", "Событий пока нет"));
            }
            egui::ScrollArea::vertical()
                .id_salt("activity")
                .max_height(240.0)
                .show(ui, |ui| {
                    for entry in logs.iter().rev() {
                        let color = match text(&entry["level"]) {
                            "error" => ui.visuals().error_fg_color,
                            "warning" => warning,
                            _ => quiet,
                        };
                        ui.colored_label(
                            color,
                            format!("{}   {}", text(&entry["time"]), text(&entry["message"])),
                        )
                        .on_hover_text(text(&entry["code"]));
                    }
                });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_refund_can_only_be_retried_or_synced() {
        let mut status = json!({"active":true, "activePredictionId":"p", "activePredictionStartedAt":123,
            "pendingOutcome":"cancel"});
        for action in ["win", "loss", "recheck"] {
            assert!(prediction_command(&status, action).is_none());
        }
        for action in ["cancel", "sync"] {
            let Some(Command::Post(route, body)) = prediction_command(&status, action) else {
                panic!()
            };
            assert_eq!(route, "prediction/manual");
            assert_eq!(body, json!({"id":"p","startedAt":123,"outcome":action}));
        }
        status["pendingOutcome"] = json!("");
        let Some(Command::Post(route, body)) = prediction_command(&status, "recheck") else {
            panic!()
        };
        assert_eq!(route, "prediction/recheck");
        assert_eq!(body, json!({"id":"p","startedAt":123}));
        status["activePredictionStartedAt"] = Value::Null;
        assert!(prediction_command(&status, "win").is_none());
    }
}
