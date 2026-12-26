use crate::{
    config::Config,
    load_json, now,
    prediction::{Monitor, State},
    save_json,
    twitch::Twitch,
};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub struct Engine {
    dir: PathBuf,
    path: PathBuf,
    pub cfg: Config,
    pub monitor: Monitor,
    twitch: Twitch,
    logs: Vec<Value>,
    next_validation: i64,
    next_tick: i64,
    updates: Value,
}

impl Engine {
    pub fn open(dir: &Path) -> Result<Self> {
        let cfg = load_json::<Config>(&dir.join("config.json"))?.normalized()?;
        let path = dir.join("state.json");
        let mut state: State = load_json(&path)?;
        let migrated = state.migrate_legacy();
        state.validate()?;
        let twitch = Twitch::open(dir, cfg.client())?;
        if migrated {
            save_json(&path, &state)?;
        }
        let updates = Self::initial_updates(!cfg.disable_update_checks);
        let mut engine = Self {
            dir: dir.to_owned(),
            path,
            cfg,
            twitch,
            monitor: Monitor::new(state),
            logs: vec![],
            next_validation: 0,
            next_tick: 0,
            updates,
        };
        engine.log(
            "info",
            "startup",
            engine
                .cfg
                .text("Monitoring is off", "Отслеживание выключено"),
        );
        Ok(engine)
    }

    fn initial_updates(enabled: bool) -> Value {
        json!({"enabled":enabled,"phase":if enabled {"idle"} else {"disabled"},"downloadable":false})
    }

    pub fn log(&mut self, level: &str, code: &str, message: &str) {
        if self
            .logs
            .last()
            .is_some_and(|last| last["message"] == message && last["code"] == code)
        {
            return;
        }
        self.logs
            .push(json!({"level":level,"code":code,"message":message,
            "time":chrono::Local::now().format("%H:%M:%S").to_string()}));
        if self.logs.len() > 150 {
            self.logs.remove(0);
        }
    }

    pub fn status(&self) -> Value {
        let m = &self.monitor;
        let s = &m.state;
        let running = m.started.is_some();
        let p = s.active.as_ref();
        let active = p.is_some();
        let auth = self.twitch.auth_code();
        let connected = !self.twitch.login().is_empty() && self.twitch.has_token();
        let phase = if !auth.is_empty() {
            "authorizing"
        } else if connected {
            "connected"
        } else if self.twitch.has_token() {
            "unverified"
        } else {
            "disconnected"
        };
        let monitor = if !running {
            "off"
        } else if active {
            "tracking"
        } else {
            "watching"
        };
        let remaining = p.map_or(0, |p| {
            let sec = if p.window_seconds > 0 {
                p.window_seconds
            } else {
                self.cfg.prediction_window_min * 60
            };
            p.started_at
                .saturating_add(sec.saturating_mul(1000))
                .saturating_sub(now())
                .saturating_add(999)
                .max(0)
                / 1000
        });
        let prediction = if !active {
            "none"
        } else if remaining > 0 {
            "window_estimate"
        } else {
            "awaiting_result"
        };
        let pending = p
            .and_then(|p| p.settlement.as_ref())
            .map_or("", |d| d.outcome.as_str());
        json!({
            "version":concat!(env!("CARGO_PKG_VERSION")," Rust"), "running":running,
            "realMode":true,"connected":connected,"channel":self.twitch.login(),
            "twitchPhase":phase,"monitorPhase":monitor,"predictionPhase":prediction,
            "predictionWindowSecondsLeft":remaining, "playerName":self.cfg.player_name,
            "playerToonHandle":self.cfg.player_toon_handle,"lastResult":s.last_result,
            "lastSettlementAt":s.last_settlement_at,"active":active,"activeDryRun":false,
            "activePredictionId":p.map_or("",|p|p.id.as_str()),"activePredictionStartedAt":p.map_or(0,|p|p.started_at),
            "pendingOutcome":pending,"creationUnconfirmed":s.unconfirmed_creation.is_some(),"replayScan":m.scan,
            "hasTwitchApp":!self.cfg.client().is_empty(),"authCode":auth,"authPending":!auth.is_empty(),
            "authStatus":if auth.is_empty(){""}else{self.cfg.text("Enter the code on Twitch","Введи код на Twitch")},
            "logs":self.logs,"updates":self.updates,"updateVersion":self.updates["version"].as_str().unwrap_or_default(),
            "updateURL":self.updates["url"].as_str().unwrap_or_default(),"updateStartupPending":false
        })
    }

    // The Rust preview is not a release channel. Never install a Go EXE over it.
    fn check_updates(&mut self) -> Result<()> {
        ensure!(!self.cfg.disable_update_checks, "Update checks disabled");
        ensure!(
            self.updates["checkAfterAt"].as_i64().unwrap_or_default() <= now(),
            "Wait before checking again"
        );
        let check = || -> Result<Value> {
            let client = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(12))
                .user_agent("HotS-Twitch-Companion-Rust")
                .build()?;
            let release: Value = client
                .get("https://api.github.com/repos/cactuargg/hots-twitch-companion/releases/latest")
                .send()?
                .error_for_status()?
                .json()?;
            let tag = release["tag_name"].as_str().context("Missing version")?;
            let version = semver::Version::parse(tag.trim_start_matches('v'))?;
            let current = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
            let mut u = json!({"enabled":true,"downloadable":false,"phase":"current","checkedAt":now(),
                "checkAfterAt":now()+60_000,"nextCheckAt":now()+86_400_000});
            if version > current {
                u["phase"] = json!("available");
                u["version"] = json!(tag);
                u["url"] =
                    json!("https://github.com/cactuargg/hots-twitch-companion/releases/latest");
            }
            Ok(u)
        };
        self.updates = check().unwrap_or_else(|e| {
            json!({"enabled":true,"phase":"error","error":e.to_string(),
            "checkedAt":now(),"nextCheckAt":now()+3_600_000,"checkAfterAt":now()+60_000})
        });
        Ok(())
    }

    fn configure(&mut self, body: &Value) -> Result<()> {
        ensure!(
            self.twitch.auth_code().is_empty(),
            "Finish Twitch authorization first"
        );
        let mut next: Config = serde_json::from_value(body.clone())?;
        if body.get("gameProfiles").is_none() {
            next.game_profiles = self.cfg.game_profiles.clone();
            next.active_game_profile = self.cfg.active_game_profile.clone();
        }
        next.disable_update_checks = self.cfg.disable_update_checks;
        next = next.normalized()?;
        let client = next.client() != self.cfg.client();
        let player = !next.same_player(&self.cfg);
        if client || player {
            ensure!(
                self.monitor.started.is_none() && self.monitor.state.channel().is_none(),
                "Stop monitoring and finish the active prediction first"
            );
        }
        let replacement = if client {
            Some(Twitch::open(&self.dir, next.client())?)
        } else {
            None
        };
        let preserve_window = self.cfg.prediction_window_min != next.prediction_window_min
            && self
                .monitor
                .state
                .active
                .as_ref()
                .is_some_and(|p| p.window_seconds <= 0);
        if player || client || preserve_window {
            let mut state = self.monitor.state.clone();
            if player || client {
                state.clear_queue();
            }
            if preserve_window {
                if let Some(active) = &mut state.active {
                    active.window_seconds = self.cfg.prediction_window_min * 60;
                }
            }
            // A failed state write must not change the active countdown.
            save_json(&self.path, &state)?;
            self.monitor.state = state;
        }
        save_json(&self.dir.join("config.json"), &next)?;
        self.cfg = next;
        if let Some(api) = replacement {
            self.twitch = api;
            self.next_validation = 0;
        }
        Ok(())
    }

    pub fn post(&mut self, route: &str, body: &Value) -> Result<Value> {
        // Stopping must remain available even if a pending state write failed.
        // All operations capable of issuing a new effect still require recovery.
        if route != "automation/stop" {
            self.monitor.ready(&self.path)?;
        }
        match route {
            "config" => {
                self.configure(body)?;
                return Ok(json!({"config":self.cfg}));
            }
            "updates/preferences" => {
                let enabled = body["enabled"].as_bool().context("Missing preference")?;
                let mut next = self.cfg.clone();
                next.disable_update_checks = !enabled;
                save_json(&self.dir.join("config.json"), &next)?;
                self.cfg = next;
                self.updates = Self::initial_updates(enabled);
                return Ok(json!({"config":self.cfg,"updates":self.updates}));
            }
            "updates/check" => {
                self.check_updates()?;
                return Ok(self.updates.clone());
            }
            "auth" => return self.twitch.start_auth(),
            "automation/start" => {
                ensure!(
                    body["confirmedRealMode"] == true,
                    "Confirm live predictions first"
                );
                ensure!(
                    self.monitor.started.is_none()
                        && self.monitor.state.unconfirmed_creation.is_none(),
                    "Already running or an earlier prediction needs verification"
                );
                ensure!(
                    !self.cfg.player().is_empty() && !self.cfg.client().is_empty(),
                    "Select a player and connect Twitch"
                );
                ensure!(
                    self.twitch.auth_code().is_empty() && !self.twitch.login().is_empty(),
                    "Connect Twitch first"
                );
                // A game can load while Twitch validates the saved login.
                let started = now();
                let previous = self.twitch.broadcaster_id().to_owned();
                let channel = self.twitch.validate()?;
                ensure!(
                    channel == previous
                        && self.monitor.state.channel().is_none_or(|id| id == channel),
                    "Twitch channel changed. Check the current channel."
                );
                self.monitor.channel = channel;
                self.monitor.started = Some(started);
                self.next_tick = 0;
                self.log(
                    "info",
                    "monitor",
                    self.cfg.text("Monitoring started", "Отслеживание включено"),
                );
            }
            "automation/stop" => {
                self.monitor.started = None;
                self.log(
                    "info",
                    "monitor",
                    self.cfg
                        .text("Monitoring stopped", "Отслеживание выключено"),
                );
            }
            "prediction/acknowledge-unconfirmed" => {
                ensure!(body["confirmed"] == true, "Confirm verification");
                self.monitor.acknowledge(&self.path, &mut self.twitch)?;
            }
            "prediction/manual" => {
                self.monitor.state.guard(body)?;
                self.monitor.settle(
                    &self.path,
                    &mut self.twitch,
                    body["outcome"].as_str().context("Missing outcome")?,
                    "manual",
                )?;
            }
            "prediction/recheck" => {
                self.monitor.state.guard(body)?;
                self.monitor
                    .recheck(&self.path, &self.cfg, &mut self.twitch, false)?;
                return Ok(json!({"ok":true,"scan":self.monitor.scan}));
            }
            "profile/reset" => {
                ensure!(
                    body["confirmed"] == true
                        && self.monitor.started.is_none()
                        && self.monitor.state.channel().is_none()
                        && self.twitch.auth_code().is_empty(),
                    "Stop monitoring and resolve the current prediction before resetting"
                );
                crate::save_bytes(&self.dir.join(".reset-profile"), b"reset")?;
            }
            _ => bail!("Unknown operation"),
        }
        Ok(json!({"ok":true}))
    }

    pub fn background(&mut self, stopped: impl Fn() -> bool) {
        if !self.twitch.auth_code().is_empty() {
            let required = self
                .monitor
                .state
                .channel()
                .or_else(|| self.monitor.started.map(|_| self.monitor.channel.as_str()));
            if let Err(e) = self.twitch.poll_auth(required) {
                self.log("error", "twitch_auth", &e.to_string());
            }
        } else if self.twitch.has_token() && now() >= self.next_validation {
            self.next_validation = now() + 60_000;
            if let Err(e) = self.twitch.validate() {
                self.log("warning", "twitch_auth", &e.to_string());
            }
        }
        if self.monitor.started.is_some() && now() >= self.next_tick && !stopped() {
            self.next_tick = now() + 4000;
            if let Err(e) = self
                .monitor
                .tick(&self.path, &self.cfg, &mut self.twitch, stopped)
            {
                self.log("error", "monitor", &e.to_string());
            }
        }
        if !self.cfg.disable_update_checks
            && self.updates["nextCheckAt"].as_i64().unwrap_or(0) <= now()
            && self.monitor.started.is_none()
            && self.monitor.state.channel().is_none()
        {
            let _ = self.check_updates();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_prediction_keeps_its_window_across_config_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        save_json(
            &path,
            &json!({"active":{
                "id":"p","broadcasterId":"a","winId":"w","lossId":"l","startedAt":now()
            }}),
        )
        .unwrap();
        let mut engine = Engine::open(dir.path()).unwrap();
        let mut cfg = serde_json::to_value(&engine.cfg).unwrap();
        cfg["predictionWindowMin"] = json!(7);
        engine.post("config", &cfg).unwrap();
        let restored = Engine::open(dir.path()).unwrap();
        assert_eq!(restored.cfg.prediction_window_min, 7);
        assert_eq!(restored.monitor.state.active.unwrap().window_seconds, 120);
    }

    #[test]
    fn legacy_simulation_cannot_leave_live_queue_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        save_json(
            &path,
            &json!({
                "active":{"id":"SIMULATION", "dryRun":true},
                "pendingLobby":{"key":"1","snapshot":{}},
                "pendingLobbies":[{"key":"2","snapshot":{}}],
                "lastCreatedLobbySHA":"handled"
            }),
        )
        .unwrap();
        let engine = Engine::open(dir.path()).unwrap();
        assert!(engine.monitor.state.active.is_none());
        let saved: Value = load_json(&path).unwrap();
        assert!(saved["active"].is_null());
        assert!(saved["pendingLobby"].is_null());
        assert_eq!(saved["pendingLobbies"], json!([]));
        assert_eq!(saved["lastCreatedLobbySHA"], "handled");
    }

    #[test]
    fn stopping_is_available_during_storage_failure() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::open(dir.path()).unwrap();
        engine.monitor.started = Some(now());
        engine.path = dir.path().join("unavailable").join("state.json");
        assert!(engine.monitor.flush(&engine.path).is_err());
        engine.post("automation/stop", &json!({})).unwrap();
        assert!(engine.monitor.started.is_none());
        assert!(engine.monitor.ready(&engine.path).is_err());
    }
}
