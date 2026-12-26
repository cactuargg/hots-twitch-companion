//! Automatic payout gate. A matching name, seed or roster alone does not
//! identify a match. Keep scanning after a hit to detect competing evidence.
use super::discovery::candidates;
use super::{
    content_sha, parse_details, parse_lobby, read_mpq_member, read_stable_archive, BattleLobby,
    Player, Replay, ReplayFile, Snapshot,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MatchBinding {
    pub version: i64,
    pub lobby: Option<Snapshot>,
    pub lobby_key: String,
    pub player_toon: String,
    pub ambiguous: bool,
}

pub fn bind(snapshot: &Snapshot, key: &str, toon: &str) -> MatchBinding {
    MatchBinding {
        version: 1,
        lobby: Some(snapshot.clone()),
        lobby_key: key.to_owned(),
        player_toon: toon.trim().to_owned(),
        ambiguous: false,
    }
}

impl MatchBinding {
    pub fn observe(&mut self, snapshot: &Snapshot, key: &str) {
        if self.lobby_key != key
            && !snapshot.sha256.is_empty()
            && self
                .lobby
                .as_ref()
                .is_some_and(|s| s.sha256 == snapshot.sha256)
        {
            // We cannot distinguish a rewrite from a second match sharing
            // these bytes. A later observation may never clear uncertainty.
            self.ambiguous = true;
        }
    }
}

#[derive(Clone, Debug)]
pub struct CorrelatedReplay {
    pub path: PathBuf,
    pub player: Player,
    #[cfg(test)]
    pub replay: Replay,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Blocked {
    pub code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

impl Blocked {
    fn new(code: &str, file: &str, detail: impl ToString) -> Self {
        Self {
            code: code.to_owned(),
            file: file.to_owned(),
            detail: detail.to_string(),
        }
    }
}

pub fn participant_toons(lobby: &BattleLobby) -> Result<HashSet<&str>> {
    ensure!(
        lobby.team_size == "5v5",
        "automatic correlation requires a 5v5 lobby"
    );
    ensure!(
        lobby.custom || matches!(lobby.amm_id, 50001 | 50051 | 50091 | 50101),
        "unsupported matchmaking mode"
    );
    let mut ids = HashSet::new();
    for player in &lobby.players {
        if player.role == "Watc" {
            continue;
        }
        ensure!(player.role == "Part", "unexpected lobby role");
        if player.slot_type == "Comp" {
            ensure!(
                lobby.custom && player.toon_handle.is_empty(),
                "unexpected AI slot"
            );
            continue;
        }
        ensure!(
            player.slot_type == "Humn"
                && player.toon_handle.contains("-Hero-")
                && ids.insert(player.toon_handle.as_str()),
            "incomplete or duplicate lobby participant"
        );
    }
    ensure!(!ids.is_empty(), "no human participants");
    ensure!(
        lobby.custom || ids.len() == 10,
        "expected ten human participants"
    );
    Ok(ids)
}

pub(super) fn correlated_outcome(
    replay: &Replay,
    lobby: &BattleLobby,
    toon: &str,
) -> Result<Player> {
    let ids = participant_toons(lobby)?;
    ensure!(ids.contains(toon), "tracked account is not a participant");

    // For custom matches with AI, require every occupied participant slot and
    // verify the team split where the lobby provides explicit T1/T2 attributes.
    let participants: Vec<_> = lobby.players.iter().filter(|p| p.role == "Part").collect();
    ensure!(
        participants.len() == replay.players.len(),
        "roster size mismatch"
    );
    let mut seen = HashSet::new();
    let mut counts = [0usize; 2];
    let mut results = [0; 2];
    let mut selected = None;
    for player in &replay.players {
        ensure!(matches!(player.team, 0 | 1), "invalid replay team");
        let team = player.team as usize;
        let team_name = if team == 0 { "T1" } else { "T2" };
        if ids.contains(player.toon_handle.as_str()) {
            ensure!(
                seen.insert(player.toon_handle.as_str()),
                "duplicate replay participant"
            );
            let slot = participants
                .iter()
                .find(|p| p.toon_handle == player.toon_handle)
                .context("missing lobby participant")?;
            ensure!(
                slot.team.is_empty() || slot.team == team_name,
                "player team mismatch"
            );
            if player.toon_handle == toon {
                selected = Some(player.clone());
            }
        } else {
            // HotS supplies no verifiable account identity for computers.
            ensure!(
                lobby.custom && matches!(player.toon_handle.as_str(), "" | "0-\0\0\0\0-0-0"),
                "unaccounted replay player"
            );
        }
        ensure!(
            matches!(
                (player.result_code, player.result.as_str()),
                (1, "win") | (2, "loss")
            ),
            "unknown replay outcome"
        );
        ensure!(
            results[team] == 0 || results[team] == player.result_code,
            "inconsistent team result"
        );
        results[team] = player.result_code;
        counts[team] += 1;
    }
    ensure!(seen.len() == ids.len(), "missing human participant");
    ensure!(
        counts.iter().all(|n| (1..=5).contains(n)),
        "invalid team size"
    );
    ensure!(results[0] != results[1], "teams have the same outcome");
    for (team, label) in ["T1", "T2"].iter().enumerate() {
        let known = participants.iter().filter(|p| p.team == *label).count();
        ensure!(counts[team] >= known, "team size differs from lobby");
    }
    selected.context("tracked account missing from replay")
}

fn candidate(
    file: &ReplayFile,
    snapshot: &Snapshot,
    toon: &str,
    now: i64,
) -> Result<Option<(String, CorrelatedReplay)>> {
    let raw = read_stable_archive(file)?;
    let member = read_mpq_member(&raw, "replay.server.battlelobby")?;
    if content_sha(&member) != snapshot.sha256 {
        return Ok(None);
    }
    let lobby = parse_lobby(&member)?;
    ensure!(
        snapshot.data.as_ref() == Some(&lobby),
        "embedded lobby differs from bound data"
    );
    let replay = parse_details(&read_mpq_member(&raw, "replay.details")?)?;
    ensure!(
        replay.recorded_at > 0
            && replay.recorded_at >= snapshot.modified_at.saturating_sub(120_000)
            && replay.recorded_at <= now.saturating_add(120_000),
        "game clock outside observation window"
    );
    let player = correlated_outcome(&replay, &lobby, toon)?;
    let found = CorrelatedReplay {
        path: file.path.clone(),
        player,
        #[cfg(test)]
        replay,
    };
    Ok(Some((content_sha(&raw), found)))
}

pub fn correlate(
    custom: &str,
    binding: Option<&MatchBinding>,
    started_at: i64,
    now: i64,
) -> Result<CorrelatedReplay, Blocked> {
    let unavailable = || Blocked::new("correlation_unavailable", "", "missing match evidence");
    let binding = binding.filter(|m| m.version == 1).ok_or_else(unavailable)?;
    if binding.ambiguous {
        return Err(Blocked::new("correlation_ambiguous", "", ""));
    }
    let snapshot = binding
        .lobby
        .as_ref()
        .filter(|s| s.status == "roster_parsed" && s.sha256.len() == 64 && s.modified_at > 0)
        .ok_or_else(unavailable)?;
    let lobby = snapshot.data.as_ref().ok_or_else(unavailable)?;
    let ids = participant_toons(lobby)
        .map_err(|error| Blocked::new("correlation_unavailable", "", error))?;
    if !ids.contains(binding.player_toon.as_str()) {
        return Err(Blocked::new(
            "correlation_unavailable",
            "",
            "tracked account missing",
        ));
    }
    if started_at <= 0
        || !(-2_000..=120_000).contains(&started_at.saturating_sub(snapshot.modified_at))
    {
        return Err(Blocked::new(
            "correlation_unavailable",
            "",
            "lobby outside prediction window",
        ));
    }

    let files = candidates(custom, snapshot.modified_at.saturating_sub(2_000))
        .map_err(|error| Blocked::new("correlation_incomplete", "", error))?;
    if files.is_empty() {
        return Err(Blocked::new("waiting_replay", "", ""));
    }
    let mut pending = None;
    let mut found: Option<(String, CorrelatedReplay)> = None;
    for file in files {
        let name = file.path.file_name().unwrap_or_default().to_string_lossy();
        if now.saturating_sub(file.modified) < 8_000 {
            pending.get_or_insert_with(|| Blocked::new("writing", &name, ""));
            continue;
        }
        match candidate(&file, snapshot, &binding.player_toon, now) {
            Ok(Some((id, matched))) => {
                if found.as_ref().is_some_and(|(previous, _)| *previous != id) {
                    return Err(Blocked::new(
                        "correlation_ambiguous",
                        "",
                        "multiple matching archives",
                    ));
                }
                found = Some((id, matched));
            }
            Ok(None) => {}
            Err(error) => pending = Some(Blocked::new("correlation_incomplete", &name, error)),
        }
    }
    if let Some(reason) = pending {
        return Err(reason);
    }
    found
        .map(|(_, matched)| matched)
        .ok_or_else(|| Blocked::new("correlation_mismatch", "", ""))
}
