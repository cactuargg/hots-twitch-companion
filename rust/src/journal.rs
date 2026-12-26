//! Session boundaries refer to match starts, never to the time a replay
//! was discovered. Imported history is excluded until assigned explicitly.
use crate::{config::Config, hots, load_json, now, save_json, secret, stats::Record};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub enabled: bool,
    pub ranked_only: bool,
    pub style: String,
    pub scale: i64,
    pub backdrop: bool,
    pub labels: bool,
    pub win_color: String,
    pub loss_color: String,
    #[serde(rename = "customCSS")]
    pub css: String,
    #[serde(deserialize_with = "null_vec")]
    pub score_themes: Vec<Theme>,
    pub lobby_widget_enabled: bool,
    pub mask_enabled: bool,
    pub mask_mode: String,
    pub mask_ranked_only: bool,
    pub mask_image: String,
    pub chance_enabled: bool,
    pub chance_initial_seconds: i64,
    pub chance_interval_seconds: i64,
    pub chance_duration_seconds: i64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Theme {
    name: String,
    css: String,
}

pub fn decode_image(raw: &str) -> Result<(&'static str, Vec<u8>)> {
    let (kind, data) = raw.split_once(',').context("Missing mask image")?;
    ensure!(data.len() <= 2_796_204, "Mask image too large");
    let bytes = STANDARD.decode(data)?;
    ensure!(bytes.len() <= 2 << 20, "Mask image exceeds 2 MiB");
    let mime = match kind {
        "data:image/png;base64" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
        "data:image/jpeg;base64" if bytes.starts_with(&[255, 216, 255]) => "image/jpeg",
        _ => bail!("Use a PNG or JPEG mask"),
    };
    Ok((mime, bytes))
}

impl Preferences {
    pub fn timing(&self) -> (i64, i64, i64) {
        let default = |v, d| if v == 0 { d } else { v };
        (
            default(self.chance_initial_seconds, 15),
            default(self.chance_interval_seconds, 120),
            default(self.chance_duration_seconds, 10),
        )
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.mask_mode.as_str(), "auto" | "hide" | "show"),
            "Invalid mask mode"
        );
        ensure!(
            matches!(self.style.as_str(), "nexus" | "minimal") && (50..=200).contains(&self.scale),
            "Invalid score style"
        );
        for c in [&self.win_color, &self.loss_color] {
            ensure!(
                c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                "Invalid color"
            );
        }
        let (a, b, c) = self.timing();
        ensure!(
            (1..=60).contains(&a)
                && (30..=1800).contains(&b)
                && (1..=60).contains(&c)
                && b > a.max(c),
            "Invalid estimate timing"
        );
        ensure!(
            self.css.len() <= 65536 && self.score_themes.len() <= 20,
            "Theme limit exceeded"
        );
        let mut names = HashSet::new();
        let mut size = 0;
        for t in &self.score_themes {
            size += t.css.len();
            ensure!(
                t.css.len() <= 65536
                    && size <= 192 * 1024
                    && (1..=120).contains(&t.name.len())
                    && t.name.trim() == t.name
                    && !t.name.chars().any(char::is_control)
                    && names.insert(t.name.to_lowercase()),
                "Invalid or duplicate theme"
            );
        }
        if !self.mask_image.is_empty() {
            decode_image(&self.mask_image)?;
        }
        Ok(())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Session {
    id: String,
    player: String,
    started_at: i64,
    ended_at: i64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Match {
    id: String,
    player: String,
    session_id: String,
    map: String,
    hero: String,
    hero_source: String,
    mode: u32,
    result: String,
    original_result: String,
    recorded_at: i64,
    started_at: i64,
    discovered_at: i64,
    excluded: bool,
    manual: bool,
    needs_assignment: bool,
    historical: bool,
    file: String,
    #[serde(deserialize_with = "null_vec")]
    players: Vec<hots::Player>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Observation {
    hash: String,
    player: String,
    started_at: i64,
    mode: u32,
    ambiguous: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Period {
    from: i64,
    to: i64,
}

fn null_vec<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    version: u32,
    pub token: String,
    pub preferences: Preferences,
    #[serde(deserialize_with = "null_vec")]
    pub sessions: Vec<Session>,
    #[serde(deserialize_with = "null_vec")]
    pub matches: Vec<Match>,
    #[serde(deserialize_with = "null_vec")]
    observations: Vec<Observation>,
    #[serde(deserialize_with = "null_vec")]
    tracking: Vec<Period>,
    pub since: i64,
    pub revision: u64,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            version: 1,
            token: secret(),
            since: now(),
            revision: 1,
            preferences: Preferences {
                style: "nexus".into(),
                scale: 100,
                backdrop: true,
                labels: true,
                win_color: "#72dcff".into(),
                loss_color: "#ff91b2".into(),
                mask_mode: "auto".into(),
                mask_ranked_only: true,
                ..Default::default()
            },
            sessions: vec![],
            matches: vec![],
            observations: vec![],
            tracking: vec![],
        }
    }
}

impl Journal {
    pub fn open(path: &Path) -> Result<Self> {
        let mut j: Self = load_json(path)?;
        if j.token.is_empty() {
            j.token = secret();
        }
        if j.since == 0 {
            j.since = now();
        }
        if j.preferences.enabled && j.tracking.is_empty() {
            j.tracking.push(Period {
                from: j.since,
                to: 0,
            });
        }
        ensure!(
            j.version == 1
                && j.token.len() >= 24
                && j.token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "Invalid session database"
        );
        j.preferences.validate()?;
        if !path.exists() {
            save_json(path, &j)?;
        }
        Ok(j)
    }

    pub fn change<T>(&mut self, path: &Path, op: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mut next = self.clone();
        let value = op(&mut next)?;
        next.revision += 1;
        save_json(path, &next)?;
        *self = next;
        Ok(value)
    }

    pub fn current(&self, player: &str) -> Option<&Session> {
        self.sessions
            .iter()
            .rev()
            .find(|s| s.player == player && s.ended_at == 0)
    }

    fn new_session(&mut self, player: &str, at: i64) -> Result<()> {
        ensure!(!player.is_empty(), "Select a player first");
        if let Some(s) = self
            .sessions
            .iter_mut()
            .rev()
            .find(|s| s.player == player && s.ended_at == 0)
        {
            ensure!(at > s.started_at, "Session boundary must move forward");
            s.ended_at = at;
        }
        self.sessions.push(Session {
            id: format!("{}-{}", at, self.sessions.len()),
            player: player.into(),
            started_at: at,
            ended_at: 0,
        });
        Ok(())
    }

    pub fn score(&self, player: &str) -> (usize, usize) {
        let Some(cur) = self.current(player) else {
            return (0, 0);
        };
        let mut score = (0, 0);
        for m in &self.matches {
            if m.session_id != cur.id
                || m.player != player
                || m.excluded
                || m.needs_assignment
                || (self.preferences.ranked_only && m.mode != 50091)
            {
                continue;
            }
            match m.result.as_str() {
                "win" => score.0 += 1,
                "loss" => score.1 += 1,
                _ => {}
            }
        }
        score
    }

    pub fn configure(&mut self, route: &str, body: &Value, player: &str) -> Result<()> {
        let at = now();
        let id = body["matchId"].as_str().unwrap_or_default();
        match route {
            "sessions/preferences" => {
                let old = &self.preferences;
                let p = match (body.get("preferences"), body.get("controls")) {
                    (Some(full), None) => {
                        let mut p: Preferences = serde_json::from_value(full.clone())?;
                        if body["preserveControls"] == true {
                            p.enabled = old.enabled;
                            p.mask_enabled = old.mask_enabled;
                            p.mask_mode = old.mask_mode.clone();
                        }
                        p
                    }
                    (None, Some(controls)) => {
                        let mut p = old.clone();
                        let fields = controls.as_object().context("Invalid controls")?;
                        ensure!(!fields.is_empty(), "Missing overlay action");
                        for (k, v) in fields {
                            match k.as_str() {
                                "enabled" => p.enabled = v.as_bool().context("Invalid switch")?,
                                "maskEnabled" => {
                                    p.mask_enabled = v.as_bool().context("Invalid switch")?
                                }
                                "maskMode" => {
                                    p.mask_mode = v.as_str().context("Invalid mode")?.into()
                                }
                                _ => bail!("Unknown control"),
                            }
                        }
                        p
                    }
                    _ => bail!("Select preferences or controls"),
                };
                p.validate()?;
                if p.enabled != old.enabled {
                    if p.enabled {
                        self.tracking.push(Period { from: at, to: 0 });
                    } else if let Some(period) = self.tracking.last_mut() {
                        period.to = at;
                    }
                }
                if p.enabled && self.current(player).is_none() {
                    self.new_session(player, at)?;
                }
                self.preferences = p;
            }
            "sessions/new" => self.new_session(player, at)?,
            "sessions/undo" => {
                let cur = self.current(player).context("No current session")?.clone();
                let previous = self
                    .sessions
                    .iter_mut()
                    .find(|s| s.player == player && s.ended_at == cur.started_at)
                    .context("No previous session")?;
                previous.ended_at = 0;
                for m in &mut self.matches {
                    if m.player == player && m.session_id == cur.id {
                        m.session_id = previous.id.clone();
                    }
                }
                self.sessions.retain(|s| s.id != cur.id);
            }
            "sessions/boundary" => {
                let start = self
                    .matches
                    .iter()
                    .find(|m| m.player == player && m.id == id)
                    .context("Unknown match")?
                    .started_at;
                ensure!(start > 0, "Start unknown. Assign the session manually.");
                self.new_session(player, start)?;
                for m in &mut self.matches {
                    if m.player == player && m.started_at >= start {
                        assign(&self.sessions, m);
                    }
                }
            }
            "sessions/match" => {
                let m = self
                    .matches
                    .iter_mut()
                    .find(|m| m.player == player && m.id == id)
                    .context("Unknown match")?;
                if let Some(result) = body["result"].as_str().filter(|v| !v.is_empty()) {
                    ensure!(
                        matches!(result, "win" | "loss" | "unknown"),
                        "Invalid result"
                    );
                    m.result = result.into();
                    m.manual = m.result != m.original_result;
                }
                if let Some(v) = body["excluded"].as_bool() {
                    m.excluded = v;
                }
                if let Some(sid) = body["sessionId"].as_str().filter(|v| !v.is_empty()) {
                    ensure!(
                        self.sessions
                            .iter()
                            .any(|s| s.player == player && s.id == sid),
                        "Unknown session"
                    );
                    m.session_id = sid.into();
                    m.needs_assignment = false;
                    m.historical = false;
                    m.manual = true;
                }
            }
            _ => bail!("Unknown journal action"),
        }
        Ok(())
    }

    pub fn observe(&mut self, path: &Path, player: &str, s: &hots::Snapshot) -> Result<bool> {
        if self.preferences.enabled && self.current(player).is_none() {
            self.change(path, |j| j.new_session(player, now()))?;
        }
        if let Some(index) = self
            .observations
            .iter()
            .position(|o| o.hash == s.sha256 && o.player == player)
        {
            let previous = &self.observations[index];
            if previous.ambiguous {
                return Ok(false);
            }
            if previous.started_at == s.modified_at {
                return Ok(true);
            }
            self.change(path, |j| {
                j.observations[index].ambiguous = true;
                Ok(false)
            })
        } else {
            self.change(path, |j| {
                j.observations.push(Observation {
                    hash: s.sha256.clone(),
                    player: player.into(),
                    started_at: s.modified_at,
                    mode: s.data.as_ref().map_or(0, |l| l.amm_id),
                    ambiguous: false,
                });
                Ok(true)
            })
        }
    }

    pub fn make_match(
        &self,
        cfg: &Config,
        r: &Record,
        file: String,
        historical: bool,
    ) -> Option<Match> {
        let player = cfg.player();
        if player.is_empty() {
            return None;
        }
        let mut candidates = r.replay.players.iter().filter(|p| {
            if cfg.player_toon_handle.is_empty() {
                p.name.to_lowercase() == cfg.player_name.to_lowercase()
            } else {
                p.toon_handle.eq_ignore_ascii_case(&cfg.player_toon_handle)
            }
        });
        let p = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        // A recently copied archive can predate a new observation of the same lobby.
        let start = self
            .observations
            .iter()
            .find(|o| {
                !o.ambiguous
                    && o.hash == r.lobby_hash
                    && o.player == player
                    && r.replay.recorded_at >= o.started_at.saturating_sub(120_000)
            })
            .map_or(0, |o| o.started_at);
        let at = if start > 0 {
            start
        } else {
            r.replay.recorded_at
        };
        if !historical
            && (!self.preferences.enabled
                || !self
                    .tracking
                    .iter()
                    .any(|v| at >= v.from && (v.to == 0 || at < v.to))
                || !self
                    .sessions
                    .iter()
                    .any(|v| v.player == player && v.started_at <= at))
        {
            return None;
        }
        let mut m = Match {
            id: r.id.clone(),
            player,
            map: r.replay.map.clone(),
            hero: p.hero.clone(),
            hero_source: "replay.details".into(),
            mode: r.mode,
            result: p.result.clone(),
            original_result: p.result.clone(),
            recorded_at: r.replay.recorded_at,
            started_at: if historical { 0 } else { start },
            discovered_at: now(),
            historical,
            file,
            players: r.replay.players.clone(),
            ..Default::default()
        };
        if !historical {
            assign(&self.sessions, &mut m);
        }
        Some(m)
    }

    pub fn add(&mut self, path: &Path, matches: Vec<Match>) -> Result<usize> {
        if matches.is_empty() {
            return Ok(0);
        }
        self.change(path, |next| {
            let mut keys: HashMap<_, _> = next
                .matches
                .iter()
                .enumerate()
                .map(|(i, m)| ((m.id.clone(), m.player.clone()), i))
                .collect();
            let mut count = 0;
            for mut m in matches {
                let key = (m.id.clone(), m.player.clone());
                if let Some(&i) = keys.get(&key) {
                    let old = &mut next.matches[i];
                    if old.historical && !m.historical && m.started_at > 0 && !old.manual {
                        m.excluded = old.excluded;
                        *old = m;
                        count += 1;
                    } else {
                        old.hero = m.hero;
                        old.players = m.players;
                        old.hero_source = m.hero_source;
                    }
                } else {
                    keys.insert(key, next.matches.len());
                    next.matches.push(m);
                    count += 1;
                }
            }
            Ok(count)
        })
    }

    pub fn public_prefs(&self) -> Value {
        let p = &self.preferences;
        json!({"enabled":p.enabled,"style":p.style,"scale":p.scale,"backdrop":p.backdrop,
            "labels":p.labels,"winColor":p.win_color,"lossColor":p.loss_color})
    }
}

fn assign(sessions: &[Session], m: &mut Match) {
    m.session_id = sessions
        .iter()
        .rev()
        .find(|s| {
            s.player == m.player
                && m.started_at >= s.started_at
                && (s.ended_at == 0 || m.started_at < s.ended_at)
        })
        .map(|s| s.id.clone())
        .unwrap_or_default();
    m.needs_assignment = m.session_id.is_empty();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn score_boundary_and_undo_are_per_player() {
        let mut j = Journal::default();
        j.new_session("a", 1).unwrap();
        j.new_session("b", 2).unwrap();
        let mut m = Match {
            id: "x".into(),
            player: "a".into(),
            result: "win".into(),
            started_at: 3,
            ..Default::default()
        };
        assign(&j.sessions, &mut m);
        j.matches.push(m);
        j.configure("sessions/boundary", &json!({"matchId":"x"}), "a")
            .unwrap();
        assert_eq!(j.score("a"), (1, 0));
        assert_eq!(j.score("b"), (0, 0));
        j.configure("sessions/undo", &json!({}), "a").unwrap();
        assert_eq!(j.score("a"), (1, 0));
        assert!(j
            .configure(
                "sessions/match",
                &json!({"matchId":"x","excluded":true}),
                "b"
            )
            .is_err());
    }
    #[test]
    fn draft_cannot_override_new_mask_controls() {
        let mut j = Journal::default();
        let draft = json!({"preferences":j.preferences,"preserveControls":true});
        j.configure(
            "sessions/preferences",
            &json!({"controls":{"maskEnabled":true}}),
            "a",
        )
        .unwrap();
        j.configure("sessions/preferences", &draft, "a").unwrap();
        assert!(j.preferences.mask_enabled);
        assert!(decode_image("data:image/png;base64,SGVsbG8=").is_err());
    }
}
