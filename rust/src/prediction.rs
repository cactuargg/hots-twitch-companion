//! Persistent state transitions. Persist the attempted operation before a
//! network write and compare both the prediction ID and timestamp on UI actions.
use crate::{
    config::Config,
    hots::{self, MatchBinding, Snapshot},
    now, save_json,
    twitch::Twitch,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Decision {
    pub outcome: String,
    source: String,
    failures: i64,
    retry_at: i64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prediction {
    pub id: String,
    pub broadcaster_id: String,
    pub win_id: String,
    pub loss_id: String,
    pub started_at: i64,
    pub window_seconds: i64,
    dry_run: bool,
    #[serde(rename = "match")]
    binding: Option<MatchBinding>,
    pub settlement: Option<Decision>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    #[serde(rename = "lobbySHA")]
    hash: String,
    pub broadcaster_id: String,
    attempted_at: i64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Event {
    key: String,
    snapshot: Snapshot,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    pub active: Option<Prediction>,
    pub unconfirmed_creation: Option<Attempt>,
    last_lobby: Option<Snapshot>,
    last_lobby_key: String,
    pub last_result: String,
    pub last_settlement_at: i64,
    pending_lobby: Option<Event>,
    pending_lobbies: Vec<Event>,
    #[serde(rename = "lastCreatedLobbySHA")]
    last_created: String,
    #[serde(rename = "recentLobbySHAs")]
    recent: Vec<String>,
}

fn eligible(s: &Snapshot, cfg: &Config) -> bool {
    if s.status != "roster_parsed" || s.sha256.is_empty() {
        return false;
    }
    let Some(lobby) = s.data.as_ref() else {
        return false;
    };
    let Ok(ids) = hots::participant_toons(lobby) else {
        return false;
    };
    // A nickname-only profile is explicitly manual. A selected handle must
    // be in the actual human roster, even if a different player has that name.
    if cfg.player_toon_handle.is_empty() {
        !cfg.player_name.is_empty()
    } else {
        ids.contains(cfg.player_toon_handle.as_str())
    }
}

impl State {
    // Older builds stored a local test prediction in the same profile.
    // Its queue must never be replayed as real work. Preserve all evidence
    // about completed and unconfirmed Twitch operations.
    pub(crate) fn migrate_legacy(&mut self) -> bool {
        if !self.active.as_ref().is_some_and(|p| p.dry_run) {
            return false;
        }
        self.active = None;
        self.clear_queue();
        true
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(p) = &self.active {
            ensure!(
                !p.dry_run
                    && self.unconfirmed_creation.is_none()
                    && !p.id.is_empty()
                    && !p.broadcaster_id.is_empty()
                    && p.started_at > 0
                    && !p.win_id.is_empty()
                    && !p.loss_id.is_empty()
                    && p.win_id != p.loss_id,
                "Invalid active prediction"
            );
            if let Some(d) = &p.settlement {
                ensure!(
                    matches!(d.outcome.as_str(), "win" | "loss" | "cancel"),
                    "Invalid pending decision"
                );
            }
        }
        if let Some(a) = &self.unconfirmed_creation {
            ensure!(
                !a.broadcaster_id.is_empty() && !a.hash.is_empty(),
                "Invalid creation marker"
            );
        }
        Ok(())
    }

    pub fn channel(&self) -> Option<&str> {
        self.active
            .as_ref()
            .map(|p| p.broadcaster_id.as_str())
            .or_else(|| {
                self.unconfirmed_creation
                    .as_ref()
                    .map(|a| a.broadcaster_id.as_str())
            })
    }

    pub fn clear_queue(&mut self) {
        self.pending_lobby = None;
        self.pending_lobbies.clear();
    }

    pub fn guard(&self, body: &Value) -> Result<()> {
        let p = self.active.as_ref().context("No active prediction")?;
        ensure!(
            body["id"] == p.id
                && body["startedAt"] == p.started_at
                && !p.id.is_empty()
                && p.started_at > 0,
            "Stale action. Check the current match."
        );
        Ok(())
    }

    fn dequeue(&mut self) -> Option<Event> {
        let head = self.pending_lobby.take();
        if !self.pending_lobbies.is_empty() {
            self.pending_lobby = Some(self.pending_lobbies.remove(0));
        }
        head
    }

    fn observe(&mut self, cfg: &Config, e: Event, start: i64, at: i64) -> Result<()> {
        let s = &e.snapshot;
        self.last_lobby_key = e.key.clone();
        self.last_lobby = Some(s.clone());
        if let Some(binding) = self.active.as_mut().and_then(|p| p.binding.as_mut()) {
            binding.observe(s, &e.key);
            if binding.lobby.as_ref().is_some_and(|l| l.sha256 == s.sha256) {
                return Ok(());
            }
        }
        if s.modified_at < start - 2000
            || !(2500..120000).contains(&(at - s.modified_at))
            || self.last_created == s.sha256
            || self.recent.contains(&s.sha256)
            || self
                .pending_lobby
                .iter()
                .chain(&self.pending_lobbies)
                .any(|p| p.snapshot.sha256 == s.sha256)
        {
            return Ok(());
        }
        ensure!(
            eligible(s, cfg),
            "Lobby skipped. Check the HotS account and supported match type."
        );
        if self.pending_lobby.is_none() {
            self.pending_lobby = Some(e);
        } else {
            ensure!(self.pending_lobbies.len() < 31, "Lobby queue full");
            self.pending_lobbies.push(e);
        }
        Ok(())
    }

    fn intent(&mut self, outcome: &str, source: &str) -> Result<()> {
        ensure!(
            matches!(outcome, "win" | "loss" | "cancel"),
            "Invalid outcome"
        );
        let p = self.active.as_mut().context("No active prediction")?;
        let d = p.settlement.get_or_insert_with(|| Decision {
            outcome: outcome.to_owned(),
            source: source.to_owned(),
            ..Default::default()
        });
        ensure!(
            d.outcome == outcome,
            "A different decision is already pending"
        );
        ensure!(d.retry_at <= now(), "Waiting for Twitch retry");
        Ok(())
    }
}

pub struct Monitor {
    pub state: State,
    pub scan: Value,
    pub started: Option<i64>,
    pub channel: String,
    dirty: bool,
}

impl Monitor {
    pub fn new(state: State) -> Self {
        Self {
            state,
            scan: json!({}),
            started: None,
            channel: String::new(),
            dirty: false,
        }
    }

    pub fn note(&mut self, code: &str, file: &str, detail: &str) {
        self.scan = json!({"code":code,"file":file,"detail":detail,"checkedAt":now()});
    }

    // Keep confirmed remote evidence in memory if a local write fails.
    // No further effects are allowed until flush succeeds.
    pub fn flush(&mut self, path: &Path) -> Result<()> {
        self.dirty = true;
        save_json(path, &self.state)?;
        self.dirty = false;
        Ok(())
    }

    pub fn ready(&mut self, path: &Path) -> Result<()> {
        if self.dirty {
            self.flush(path)?;
        }
        Ok(())
    }

    pub fn acknowledge(&mut self, path: &Path, api: &mut Twitch) -> Result<()> {
        self.ready(path)?;
        let a = self
            .state
            .unconfirmed_creation
            .as_ref()
            .context("No pending creation")?;
        ensure!(api.preflight()? == a.broadcaster_id, "Wrong Twitch channel");
        let mut next = self.state.clone();
        next.unconfirmed_creation = None;
        save_json(path, &next)?;
        self.state = next;
        self.note("checking", "", "");
        Ok(())
    }

    pub fn settle(
        &mut self,
        path: &Path,
        api: &mut Twitch,
        action: &str,
        source: &str,
    ) -> Result<()> {
        self.ready(path)?;
        let sync = action == "sync";
        if !sync {
            let mut next = self.state.clone();
            next.intent(action, source)?;
            save_json(path, &next)?;
            self.state = next;
        }
        loop {
            let p = self.state.active.as_ref().context("No active prediction")?;
            let decision = if sync {
                "sync"
            } else {
                &p.settlement.as_ref().unwrap().outcome
            };
            let result = api.finish(&p.broadcaster_id, &p.id, &p.win_id, &p.loss_id, decision);
            match result {
                Ok(actual) if actual == "zero_points" && matches!(decision, "win" | "loss") => {
                    // This signal is only emitted before a payout PATCH.
                    self.state
                        .active
                        .as_mut()
                        .unwrap()
                        .settlement
                        .as_mut()
                        .unwrap()
                        .outcome = "cancel".into();
                    self.flush(path)?;
                }
                Ok(actual) => {
                    ensure!(
                        matches!(actual.as_str(), "cancel" | "win" | "loss" | "external"),
                        "Unexpected Twitch status"
                    );
                    let origin = if actual == decision { source } else { "Twitch" };
                    self.state.last_result = format!("{actual} ({origin})");
                    self.state.last_settlement_at = now();
                    self.state.active = None;
                    self.note("settled", "", "");
                    return self.flush(path);
                }
                Err(error) => {
                    if !sync {
                        let d = self
                            .state
                            .active
                            .as_mut()
                            .unwrap()
                            .settlement
                            .as_mut()
                            .unwrap();
                        d.failures = d.failures.saturating_add(1);
                        d.retry_at = (now() + 10_000 * d.failures.clamp(1, 6)).max(api.retry_at());
                        self.flush(path)?;
                    }
                    self.note("settle_error", "", &error.to_string());
                    return Err(error);
                }
            }
        }
    }

    pub fn recheck(
        &mut self,
        path: &Path,
        cfg: &Config,
        api: &mut Twitch,
        automatic: bool,
    ) -> Result<()> {
        self.recheck_until(path, cfg, api, automatic, || false)
    }

    fn recheck_until(
        &mut self,
        path: &Path,
        cfg: &Config,
        api: &mut Twitch,
        automatic: bool,
        stopped: impl Fn() -> bool,
    ) -> Result<()> {
        self.ready(path)?;
        let p = self
            .state
            .active
            .as_ref()
            .context("No active prediction")?
            .clone();
        if let Some(d) = p.settlement {
            ensure!(
                automatic,
                "A decision is already pending. Retry that decision or sync with Twitch."
            );
            if d.retry_at > now() || stopped() {
                return Ok(());
            }
            return self.settle(path, api, &d.outcome, &d.source);
        }
        match hots::correlate(&cfg.replay_root, p.binding.as_ref(), p.started_at, now()) {
            Ok(m) => {
                if stopped() {
                    return Ok(());
                }
                let file = m.path.file_name().unwrap_or_default().to_string_lossy();
                self.settle(path, api, &m.player.result, &file)?;
                self.note("settled", &file, "");
            }
            Err(e) => {
                if e.code == "correlation_ambiguous" {
                    if let Some(b) = self.state.active.as_mut().and_then(|p| p.binding.as_mut()) {
                        if !b.ambiguous {
                            b.ambiguous = true;
                            self.flush(path)?;
                        }
                    }
                }
                self.note(&e.code, &e.file, &e.detail);
                // After a long pause, first look for a completed replay.
                // A failed or ambiguous scan is never proof the match timed out.
                if automatic && timeout_allowed(&p, &e.code, now()) && !stopped() {
                    self.settle(path, api, "cancel", "timeout")?;
                }
            }
        }
        Ok(())
    }

    pub fn tick(
        &mut self,
        path: &Path,
        cfg: &Config,
        api: &mut Twitch,
        stopped: impl Fn() -> bool,
    ) -> Result<()> {
        let Some(start) = self.started else {
            return Ok(());
        };
        self.ready(path)?;
        let mut skipped = None;
        if let Some((file, key, modified)) = hots::find_lobby() {
            if key != self.state.last_lobby_key && now().saturating_sub(modified) >= 2500 {
                let snapshot = hots::capture(&file);
                if snapshot.modified_at == modified && snapshot.status != "read_error" {
                    skipped = self
                        .state
                        .observe(cfg, Event { key, snapshot }, start, now())
                        .err();
                    self.flush(path)?;
                }
            }
        }
        if stopped() {
            return Ok(());
        }
        if self.state.active.is_some() {
            // A skipped next lobby must not postpone settlement of this game.
            self.recheck_until(path, cfg, api, true, &stopped)?;
        }
        if let Some(error) = skipped {
            if self.state.active.is_none() {
                self.note("correlation_unavailable", "", &error.to_string());
            }
            return Err(error);
        }
        if self.state.active.is_some() || self.state.unconfirmed_creation.is_some() || stopped() {
            return Ok(());
        }
        let Some(event) = self.state.pending_lobby.clone() else {
            return Ok(());
        };
        let fresh = || (0..120000).contains(&now().saturating_sub(event.snapshot.modified_at));
        if !fresh() || !eligible(&event.snapshot, cfg) {
            self.state.dequeue();
            return self.flush(path);
        }
        let channel = match api.preflight() {
            Ok(channel) if self.channel == channel => channel,
            Ok(_) => {
                self.started = None;
                let message =
                    "Channel changed. Monitoring stopped. Check the channel and start again.";
                self.note("create_error", "", message);
                anyhow::bail!("{message}");
            }
            Err(error) => {
                self.note("create_error", "", &error.to_string());
                return Err(error);
            }
        };
        if !fresh() || stopped() {
            return Ok(());
        }
        let mut next = self.state.clone();
        next.dequeue();
        next.last_created = event.snapshot.sha256.clone();
        next.recent.push(next.last_created.clone());
        if next.recent.len() > 64 {
            next.recent.remove(0);
        }
        next.unconfirmed_creation = Some(Attempt {
            hash: next.last_created.clone(),
            broadcaster_id: channel.clone(),
            attempted_at: now(),
        });
        save_json(path, &next)?;
        // Stop may arrive during the durable write. No POST was issued yet,
        // so restore the exact previous queue and consumed-hash history.
        if stopped() || !fresh() {
            return self.flush(path);
        }
        self.state = next;
        let (title, win, loss) = cfg.titles();
        let seconds = cfg.prediction_window_min * 60;
        let (id, win_id, loss_id) = match api.create(&channel, seconds, title, win, loss) {
            Ok(ids) => ids,
            Err(e) => {
                self.note("create_error", "", &e.to_string());
                return Err(e);
            }
        };
        self.state.active = Some(Prediction {
            id,
            broadcaster_id: channel,
            win_id,
            loss_id,
            started_at: now(),
            window_seconds: seconds,
            binding: Some(hots::bind(
                &event.snapshot,
                &event.key,
                &cfg.player_toon_handle,
            )),
            ..Default::default()
        });
        self.state.unconfirmed_creation = None;
        self.note("waiting_replay", "", "");
        self.flush(path)
    }
}

fn timeout_allowed(p: &Prediction, code: &str, at: i64) -> bool {
    let manual = p.binding.as_ref().is_none_or(|b| b.player_toon.is_empty());
    at.saturating_sub(p.started_at) > 6_000_000
        && (matches!(code, "waiting_replay" | "correlation_mismatch")
            || (manual && code == "correlation_unavailable"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn active() -> State {
        State {
            active: Some(Prediction {
                id: "x".into(),
                broadcaster_id: "a".into(),
                win_id: "1".into(),
                loss_id: "2".into(),
                started_at: 123,
                ..Default::default()
            }),
            ..Default::default()
        }
    }
    #[test]
    fn exact_identity_and_durable_outcome() {
        let mut s = active();
        s.guard(&json!({"id":"x","startedAt":123})).unwrap();
        assert!(s.guard(&json!({"id":"x","startedAt":122})).is_err());
        assert!(s.guard(&json!({"id":"old","startedAt":123})).is_err());
        s.intent("win", "manual").unwrap();
        let mut restored: State = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(restored.intent("loss", "manual").is_err());
        assert!(restored.intent("cancel", "timeout").is_err());
        restored.intent("win", "replay").unwrap();
        assert_eq!(
            restored.active.unwrap().settlement.unwrap().source,
            "manual"
        );
    }

    #[test]
    fn refuses_bad_lobby_and_corrupt_state() {
        let c = Config {
            player_name: "Viewer".into(),
            ..Default::default()
        };
        assert!(!eligible(
            &Snapshot {
                status: "parse_error".into(),
                sha256: "x".into(),
                ..Default::default()
            },
            &c
        ));
        let mut s = active();
        s.active.as_mut().unwrap().loss_id = "1".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn a_real_lobby_is_queued_only_for_a_participant_or_manual_profile() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("testdata/battlelobby/replay.server.StormLeague1_89566.battlelobby");
        let mut snapshot = hots::capture(&file);
        snapshot.modified_at = 10_000;
        let handle = snapshot.data.as_ref().unwrap().players[0]
            .toon_handle
            .clone();
        let event = Event {
            key: "league".into(),
            snapshot,
        };
        let mut cfg = Config {
            player_name: "Viewer".into(),
            player_toon_handle: "2-Hero-1-0".into(),
            ..Default::default()
        };
        let mut state = State::default();
        assert!(state.observe(&cfg, event.clone(), 9000, 15000).is_err());
        assert!(state.pending_lobby.is_none());
        cfg.player_toon_handle = handle;
        state.observe(&cfg, event.clone(), 9000, 15000).unwrap();
        state.observe(&cfg, event.clone(), 9000, 15000).unwrap();
        assert!(state.dequeue().is_some());
        assert!(state.dequeue().is_none());
        cfg.player_toon_handle.clear();
        state.observe(&cfg, event, 9000, 15000).unwrap();
        assert!(state.pending_lobby.is_some());
    }

    #[test]
    fn timeout_waits_for_a_complete_replay_scan() {
        let mut p = active().active.unwrap();
        let boundary = p.started_at + 6_000_000;
        assert!(!timeout_allowed(&p, "waiting_replay", boundary));
        for code in [
            "waiting_replay",
            "correlation_mismatch",
            "correlation_unavailable",
        ] {
            assert!(timeout_allowed(&p, code, boundary + 1));
        }
        p.binding = Some(MatchBinding {
            player_toon: "2-Hero-1-42".into(),
            ..Default::default()
        });
        for code in [
            "correlation_ambiguous",
            "writing",
            "correlation_incomplete",
            "correlation_unavailable",
        ] {
            assert!(!timeout_allowed(&p, code, boundary + 1));
        }
    }

    #[test]
    fn a_manual_recheck_cannot_retry_an_existing_decision() {
        let dir = tempfile::tempdir().unwrap();
        let mut api = Twitch::open(dir.path(), "app").unwrap();
        let mut state = active();
        state.intent("loss", "manual").unwrap();
        let mut monitor = Monitor::new(state);
        let path = dir.path().join("state.json");
        let result = monitor.recheck(&path, &Config::default(), &mut api, false);
        assert!(result.unwrap_err().to_string().contains("already pending"));
        assert!(!path.exists());
    }

    #[test]
    fn stopped_monitor_cannot_refund_after_a_long_scan() {
        let dir = tempfile::tempdir().unwrap();
        let mut api = Twitch::open(dir.path(), "app").unwrap();
        let mut monitor = Monitor::new(active());
        let path = dir.path().join("state.json");
        monitor
            .recheck_until(&path, &Config::default(), &mut api, true, || true)
            .unwrap();
        assert!(monitor.state.active.unwrap().settlement.is_none());
        assert!(!path.exists());
    }
}
