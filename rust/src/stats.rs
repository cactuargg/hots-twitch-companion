//! Append-only replay statistics. Only the private dashboard sees account IDs.
use crate::hots::{
    hero_key, hero_matches, hero_name, hero_search_names, BattleLobby, LobbyPlayer, Player, Replay,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MODES: [Option<u32>; 6] = [
    None,
    Some(0),
    Some(50001),
    Some(50051),
    Some(50091),
    Some(50101),
];
const PAGE_SIZE: usize = 25;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub mode: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lobby_hash: String,
    pub replay: Replay,
}

#[derive(Serialize, Deserialize)]
struct Archive {
    version: u32,
    #[serde(deserialize_with = "records_or_empty")]
    matches: Vec<Record>,
}

// A Go nil slice in an existing empty archive is encoded as null.
fn records_or_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Record>, D::Error> {
    Ok(Option::<Vec<Record>>::deserialize(d)?.unwrap_or_default())
}

impl Default for Archive {
    fn default() -> Self {
        Self {
            version: 1,
            matches: vec![],
        }
    }
}

pub struct Stats {
    path: PathBuf,
    archive: Archive,
    by_id: HashMap<String, usize>,
    lobbies: HashSet<String>,
    summaries: [OnceLock<Summary>; MODES.len()],
    last_widget: Mutex<Option<(WidgetKey, Value)>>,
}

fn validate(record: &Record) -> Result<()> {
    ensure!(
        !record.id.is_empty() && record.replay.recorded_at > 0,
        "invalid replay statistics record"
    );
    Ok(())
}

impl Stats {
    pub fn open(dir: &Path) -> Result<Self> {
        let path = dir.join("replay-statistics.json");
        let archive: Archive = crate::load_json(&path)?;
        ensure!(
            archive.version == 1,
            "unsupported replay statistics version"
        );
        let mut stats = Self {
            path,
            archive,
            by_id: HashMap::new(),
            lobbies: HashSet::new(),
            summaries: Default::default(),
            last_widget: Mutex::new(None),
        };
        for record in &stats.archive.matches {
            validate(record)?;
        }
        stats.index_from(0);
        ensure!(
            stats.by_id.len() == stats.revision(),
            "duplicate replay in statistics database"
        );
        Ok(stats)
    }

    fn index_from(&mut self, first: usize) {
        for (i, record) in self.archive.matches.iter().enumerate().skip(first) {
            self.by_id.insert(record.id.clone(), i);
            if !record.lobby_hash.is_empty() {
                self.lobbies.insert(record.lobby_hash.clone());
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<&Record> {
        self.by_id.get(id).map(|&i| &self.archive.matches[i])
    }

    pub fn completed(&self, hash: &str) -> bool {
        self.lobbies.contains(hash)
    }

    pub fn revision(&self) -> usize {
        self.archive.matches.len()
    }

    pub fn add(&mut self, mut records: Vec<Record>) -> Result<usize> {
        let mut seen = HashSet::new();
        records.retain(|r| !self.by_id.contains_key(&r.id) && seen.insert(r.id.clone()));
        if records.is_empty() {
            return Ok(0);
        }
        for record in &records {
            validate(record)?;
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // &mut self excludes readers until the file and indexes agree. On an
        // I/O error roll back the added suffix, retaining the previous caches.
        let first = self.revision();
        self.archive.matches.append(&mut records);
        if let Err(error) = crate::save_json(&self.path, &self.archive) {
            self.archive.matches.truncate(first);
            return Err(error);
        }
        self.index_from(first);
        self.summaries = Default::default();
        self.last_widget = Mutex::new(None);
        Ok(self.revision() - first)
    }

    pub fn query(&self, q: &HashMap<String, String>) -> Result<Value> {
        let param = |name: &str| q.get(name).map(String::as_str).unwrap_or_default();
        let mode = match param("mode") {
            "" | "all" => None,
            key => {
                ensure!(
                    key.bytes().all(|c| c.is_ascii_digit()),
                    "invalid statistics mode"
                );
                Some(key.parse::<u32>().context("invalid statistics mode")?)
            }
        };
        let index = MODES
            .iter()
            .position(|&m| m == mode)
            .context("unsupported statistics mode")?;
        let kind = match param("kind") {
            "" => "heroes",
            k => k,
        };
        ensure!(
            matches!(kind, "heroes" | "players"),
            "invalid statistics kind"
        );
        let player = param("player").trim().to_lowercase();
        let search = param("search").trim().to_lowercase();
        let page = param("page").parse::<usize>().unwrap_or(1).max(1);
        let stats = self.summaries[index].get_or_init(|| summarize(&self.archive.matches, mode));
        let source: &[Row] = if kind == "players" {
            &stats.players
        } else if player.is_empty() {
            &stats.heroes
        } else {
            stats
                .personal
                .get(&player)
                .map(Vec::as_slice)
                .unwrap_or_default()
        };
        // Retain at most one page even for a broad search in a large archive.
        let mut rows: Vec<&Row> = Vec::with_capacity(PAGE_SIZE);
        let mut total = 0usize;
        if search.is_empty() {
            total = source.len();
            let first = (page.min(total.div_ceil(PAGE_SIZE).max(1)) - 1) * PAGE_SIZE;
            rows.extend(source[first..].iter().take(PAGE_SIZE));
        } else {
            for row in source {
                if !row.key.contains(&search)
                    && !row.search_name.contains(&search)
                    && (kind == "players" || !hero_search_names(&row.key).contains(&search))
                {
                    continue;
                }
                if total / PAGE_SIZE < page {
                    if total % PAGE_SIZE == 0 {
                        rows.clear();
                    }
                    rows.push(row);
                }
                total += 1;
            }
        }
        let pages = total.div_ceil(PAGE_SIZE).max(1);
        Ok(json!({
            "revision": self.revision(), "mode": mode.map_or_else(|| "all".to_owned(), |n| n.to_string()),
            "kind": kind, "player": player, "matches": stats.matches,
            "observations": stats.observations, "skipped": stats.skipped,
            "from": stats.from, "to": stats.to, "total": total,
            "page": page.min(pages), "pages": pages, "rows": rows,
        }))
    }

    pub fn widget(
        &self,
        lobby: &BattleLobby,
        toon: &str,
        name: &str,
        lang: &str,
        enabled: bool,
        observed: i64,
    ) -> Value {
        let key = WidgetKey {
            lobby: lobby.clone(),
            toon: toon.trim().to_ascii_lowercase(),
            name: name.into(),
            lang: lang.into(),
            enabled,
            observed,
        };
        let mut cache = self.last_widget.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((previous, value)) = cache.as_ref() {
            if previous == &key {
                return value.clone();
            }
        }
        let value = build_widget(&self.archive.matches, &key).unwrap_or_else(|| {
            json!({
                "phase":"waiting", "enabled":enabled, "language":lang, "mode":0,
                "heroPending":false, "estimate":null, "streamer":{}, "familiar":[],
            })
        });
        *cache = Some((key, value.clone()));
        value
    }
}

fn human(id: &str) -> bool {
    fn number(part: Option<&str>) -> bool {
        part.is_some_and(|s| {
            !s.is_empty() && !s.starts_with('0') && s.bytes().all(|c| c.is_ascii_digit())
        })
    }
    let mut parts = id.split('-');
    number(parts.next())
        && parts.next() == Some("hero")
        && number(parts.next())
        && number(parts.next())
        && parts.next().is_none()
}

// Duplicate IDs invalidate every occurrence, even if only one has a known result.
fn observations(replay: &Replay) -> HashMap<String, &Player> {
    let mut unique = HashMap::new();
    let mut repeated = HashSet::new();
    for p in &replay.players {
        let id = p.toon_handle.trim().to_ascii_lowercase();
        if human(&id) && unique.insert(id.clone(), p).is_some() {
            repeated.insert(id);
        }
    }
    unique.retain(|id, p| !repeated.contains(id) && matches!(p.result.as_str(), "win" | "loss"));
    unique
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    key: String,
    name: String,
    #[serde(skip)]
    search_name: String,
    last_seen: i64,
    games: usize,
    wins: usize,
    losses: usize,
    win_rate: f64,
}

type Groups = HashMap<String, Row>;

fn count(rows: &mut Groups, key: &str, name: &str, won: bool, at: i64) {
    let row = rows.entry(key.to_owned()).or_default();
    row.wins += usize::from(won);
    row.losses += usize::from(!won);
    if at >= row.last_seen {
        row.last_seen = at;
        name.clone_into(&mut row.name);
    }
}

fn ranked_rows(groups: Groups) -> Vec<Row> {
    let mut rows: Vec<_> = groups
        .into_iter()
        .map(|(key, mut row)| {
            row.key = key;
            row.search_name = row.name.to_lowercase();
            row.games = row.wins + row.losses;
            row.win_rate = 100.0 * row.wins as f64 / row.games as f64;
            row
        })
        .collect();
    rows.sort_unstable_by(|a, b| b.games.cmp(&a.games).then_with(|| a.key.cmp(&b.key)));
    rows
}

#[derive(Default)]
struct Summary {
    matches: usize,
    observations: usize,
    skipped: usize,
    from: i64,
    to: i64,
    players: Vec<Row>,
    heroes: Vec<Row>,
    personal: HashMap<String, Vec<Row>>,
}

fn summarize(records: &[Record], mode: Option<u32>) -> Summary {
    let mut result = Summary::default();
    let (mut players, mut heroes) = (Groups::new(), Groups::new());
    let mut personal: HashMap<String, Groups> = HashMap::new();
    for record in records {
        if mode.is_some_and(|m| m != record.mode) {
            continue;
        }
        let at = record.replay.recorded_at;
        result.matches += 1;
        if result.from == 0 || result.from > at {
            result.from = at;
        }
        result.to = result.to.max(at);
        let people = observations(&record.replay);
        result.observations += people.len();
        result.skipped += record.replay.players.len() - people.len();
        for (id, p) in people {
            let name = if p.name.is_empty() {
                &p.toon_handle
            } else {
                &p.name
            };
            let won = p.result == "win";
            count(&mut players, &id, name, won, at);
            let hero = p.hero.trim();
            if !hero.is_empty() {
                let key = hero_key(hero);
                count(&mut heroes, &key, hero, won, at);
                count(personal.entry(id).or_default(), &key, hero, won, at);
            }
        }
    }
    result.players = ranked_rows(players);
    result.heroes = ranked_rows(heroes);
    result.personal = personal
        .into_iter()
        .map(|(id, rows)| (id, ranked_rows(rows)))
        .collect();
    result
}

#[derive(PartialEq, Eq)]
struct WidgetKey {
    lobby: BattleLobby,
    toon: String,
    name: String,
    lang: String,
    enabled: bool,
    observed: i64,
}

#[derive(Copy, Clone, Default)]
struct Tally {
    games: usize,
    wins: usize,
}

impl Tally {
    fn add(&mut self, p: &Player) {
        self.games += 1;
        self.wins += usize::from(p.result == "win");
    }

    fn odds(self) -> f64 {
        ((self.wins + 10) as f64 / (self.games - self.wins + 10) as f64).ln()
    }

    fn counts(self) -> Value {
        let rate = (self.games > 0).then(|| 100.0 * self.wins as f64 / self.games as f64);
        json!({"games": self.games, "wins": self.wins, "losses": self.games - self.wins, "winRate": rate})
    }
}

#[derive(Default)]
struct Person {
    name: String,
    last_seen: i64,
    meetings: usize,
    overall: Tally,
    on_hero: Tally,
}

fn build_widget(records: &[Record], key: &WidgetKey) -> Option<Value> {
    let lobby = &key.lobby;
    let mut roster = vec![];
    let mut people = HashMap::new();
    for slot in &lobby.players {
        if slot.slot_type != "Humn" || slot.role != "Part" || slot.toon_handle.is_empty() {
            continue;
        }
        let id = slot.toon_handle.to_ascii_lowercase();
        if people.insert(id.clone(), Person::default()).is_some() {
            return None;
        }
        roster.push((id, slot));
    }
    if !people.contains_key(&key.toon) {
        return None;
    }
    let aram = lobby.amm_id == 50101;
    for record in records.iter().filter(|r| r.mode == lobby.amm_id) {
        let unique = observations(&record.replay);
        for (id, slot) in &roster {
            let Some(p) = unique.get(id) else { continue };
            let person = people.get_mut(id)?;
            let at = record.replay.recorded_at;
            if person.last_seen <= at {
                person.last_seen = at;
                person.name.clone_from(&p.name);
            }
            person.overall.add(p);
            if !aram && hero_matches(&slot.hero, &p.hero) {
                person.on_hero.add(p);
            }
            if id != &key.toon && unique.contains_key(&key.toon) {
                person.meetings += 1;
            }
        }
    }
    let mut familiar = vec![];
    let mut streamer = None;
    let mut hero_pending = aram;
    for (id, slot) in roster {
        let person = people.remove(&id)?;
        let selected = id == key.toon;
        if !selected && person.overall.games == 0 {
            continue;
        }
        let hero = if aram {
            String::new()
        } else {
            hero_name(&slot.hero, &key.lang)
        };
        let mut name = if selected && !key.name.is_empty() {
            &key.name[..]
        } else {
            &person.name[..]
        };
        // Never substitute account handles, paths or hashes in a public OBS response.
        if human(&name.trim().to_ascii_lowercase()) || name.eq_ignore_ascii_case(&id) {
            name = "";
        }
        let on_hero = (!hero.is_empty()).then(|| person.on_hero.counts());
        let mut public = json!({
            "name": name, "hero": hero, "overall": person.overall.counts(),
            "onHero": on_hero, "meetings": person.meetings,
        });
        if !slot.team.is_empty() {
            public["team"] = json!(slot.team);
        }
        if selected {
            hero_pending |= hero.is_empty();
            streamer = Some(public);
        } else {
            familiar.push(public);
        }
    }
    let streamer = streamer?;
    Some(json!({
        "enabled": key.enabled, "phase": "live", "language": key.lang, "mode": lobby.amm_id,
        "streamer": streamer, "heroPending": hero_pending, "familiar": familiar,
        "estimate": estimate(records, lobby, &key.toon, key.observed),
    }))
}

fn team_index(slot: &LobbyPlayer) -> Option<usize> {
    match slot.team.as_str() {
        "T1" => Some(0),
        "T2" => Some(1),
        _ => None,
    }
}

fn consistent_game(players: &HashMap<String, &Player>) -> bool {
    if players.len() != 10 {
        return false;
    }
    let mut teams = [Tally::default(); 2];
    for player in players.values() {
        if !matches!(player.team, 0 | 1) {
            return false;
        }
        teams[player.team as usize].add(player);
    }
    teams
        .iter()
        .all(|t| t.games == 5 && matches!(t.wins, 0 | 5))
        && teams[0].wins != teams[1].wins
}

// Local uncalibrated estimate. Only complete earlier 5v5 games in the same
// mode are eligible. Lobby slot order never determines a player's side.
fn estimate(records: &[Record], lobby: &BattleLobby, toon: &str, before: i64) -> Option<Value> {
    if lobby.custom
        || lobby.team_size != "5v5"
        || !matches!(lobby.amm_id, 50001 | 50051 | 50091 | 50101)
    {
        return None;
    }
    let mut roster = vec![];
    let mut ids = HashSet::new();
    let mut sizes = [0; 2];
    let mut side = None;
    let mut codes = Vec::new();
    for p in lobby.players.iter().filter(|p| p.role == "Part") {
        let id = p.toon_handle.to_ascii_lowercase();
        if p.slot_type != "Humn" || !human(&id) || !ids.insert(id.clone()) {
            return None;
        }
        let team = team_index(p)?;
        sizes[team] += 1;
        if id == toon {
            side = Some(team);
        }
        // Draft slots are not confirmed heroes in ARAM.
        let code = if lobby.amm_id != 50101 && !hero_name(&p.hero, "en").is_empty() {
            if !codes.contains(&p.hero.as_str()) {
                codes.push(p.hero.as_str());
            }
            p.hero.as_str()
        } else {
            ""
        };
        roster.push((id, team, code));
    }
    let side = side?;
    if sizes != [5, 5] {
        return None;
    }
    let mut matches = 0;
    let mut players: HashMap<String, Tally> = HashMap::new();
    let mut heroes: HashMap<&str, Tally> = HashMap::new();
    let mut personal: HashMap<(String, &str), Tally> = HashMap::new();
    let mut aliases = HashMap::new();
    for record in records {
        if record.mode != lobby.amm_id
            || record.replay.recorded_at >= before
            || record.replay.players.len() != 10
        {
            continue;
        }
        let unique = observations(&record.replay);
        if !consistent_game(&unique) {
            continue;
        }
        matches += 1;
        for (id, p) in unique {
            let code = *aliases.entry(p.hero.as_str()).or_insert_with(|| {
                codes
                    .iter()
                    .copied()
                    .find(|code| hero_matches(code, &p.hero))
            });
            if let Some(code) = code {
                heroes.entry(code).or_default().add(p);
                if ids.contains(&id) {
                    personal.entry((id.clone(), code)).or_default().add(p);
                }
            }
            if ids.contains(&id) {
                players.entry(id).or_default().add(p);
            }
        }
    }
    if matches < 20 {
        return None;
    }
    let mut scores = [0.0; 2];
    let mut covered = [0; 2];
    for (id, team, code) in roster {
        let base = players.get(&id).copied().unwrap_or_default();
        let hero = heroes.get(code).copied().unwrap_or_default();
        let on_hero = personal.get(&(id, code)).copied().unwrap_or_default();
        let mut value = if base.games >= 5 { base.odds() } else { 0.0 };
        if hero.games >= 20 {
            value += 0.25 * hero.odds();
        }
        if base.games >= 5 && on_hero.games >= 5 {
            value += 0.25 * (on_hero.odds() - base.odds());
        }
        if base.games >= 5 || hero.games >= 20 {
            covered[team] += 1;
        }
        scores[team] += value / 5.0;
    }
    let coverage = covered[0] + covered[1];
    if coverage < 6 || covered.iter().any(|&count| count < 2) {
        return None;
    }
    let percent = 100.0 / (1.0 + (scores[1 - side] - scores[side]).exp());
    Some(
        json!({"percent": percent.clamp(20.0, 80.0).round() as u32, "matches": matches, "coverage": coverage}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(at: i64) -> Record {
        let players = (0..10)
            .map(|i| Player {
                name: format!("Игрок {i}"),
                toon_handle: format!("2-Hero-1-{}", i + 1),
                hero: "Jaina".into(),
                result: if i < 5 { "win".into() } else { "loss".into() },
                team: i / 5,
                ..Default::default()
            })
            .collect();
        Record {
            id: format!("replay-{at}"),
            mode: 50091,
            lobby_hash: format!("lobby-{at}"),
            replay: Replay {
                recorded_at: at,
                players,
                ..Default::default()
            },
        }
    }

    fn lobby() -> BattleLobby {
        let players = game(1)
            .replay
            .players
            .into_iter()
            .map(|p| LobbyPlayer {
                toon_handle: p.toon_handle,
                role: "Part".into(),
                slot_type: "Humn".into(),
                hero: "Jain".into(),
                team: format!("T{}", p.team + 1),
                ..Default::default()
            })
            .collect();
        BattleLobby {
            amm_id: 50091,
            team_size: "5v5".into(),
            players,
            ..Default::default()
        }
    }

    #[test]
    fn imports_deduplicate_and_publish_only_complete_revisions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut stats = Stats::open(dir.path())?;
        assert_eq!(stats.add(vec![game(1), game(1)])?, 1);
        assert_eq!(stats.add(vec![game(1)])?, 0);
        assert!(stats.completed("lobby-1"));
        assert!(stats.get("replay-1").is_some());
        let empty = HashMap::new();
        assert_eq!(stats.query(&empty)?["observations"], 10);
        assert!(stats.add(vec![game(2), game(0)]).is_err());
        assert_eq!(stats.revision(), 1);
        assert!(!stats.completed("lobby-2"));
        stats.add(vec![game(2)])?;
        assert_eq!(stats.query(&empty)?["observations"], 20);
        let reopened = Stats::open(dir.path())?;
        assert_eq!(reopened.query(&empty)?, stats.query(&empty)?);
        // Simulate a write failure without touching the actual archive.
        stats.path = dir.path().to_path_buf();
        assert!(stats.add(vec![game(3)]).is_err());
        assert_eq!(stats.revision(), 2);
        assert!(!stats.completed("lobby-3"));
        assert_eq!(stats.query(&empty)?, reopened.query(&empty)?);
        Ok(())
    }

    #[test]
    fn multilingual_hero_groups_preserve_source_and_widget_totals() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut stats = Stats::open(dir.path())?;
        let mut ru = game(2);
        for player in &mut ru.replay.players {
            player.hero = "Джайна".into();
        }
        ru.replay.players[0].name = "Jaina".into();
        stats.add(vec![ru, game(1)])?;
        let stats = Stats::open(dir.path())?;
        assert_eq!(
            stats.get("replay-1").unwrap().replay.players[0].hero,
            "Jaina"
        );
        let toon = "2-Hero-1-1";
        for (player, games, wins) in [("", 20, 10), (toon, 2, 2)] {
            for search in ["", " JAIn ", "ДЖАЙ", "айна"] {
                let q = HashMap::from([
                    ("mode".into(), "50091".into()),
                    ("player".into(), player.into()),
                    ("search".into(), search.into()),
                ]);
                let page = stats.query(&q)?;
                assert_eq!(page["total"], 1);
                let row = &page["rows"][0];
                assert_eq!(row["key"], "jaina");
                assert_eq!(row["name"], "Джайна");
                assert_eq!(row["games"], games);
                assert_eq!(row["wins"], wins);
            }
        }
        let q = HashMap::from([
            ("kind".into(), "players".into()),
            ("search".into(), "Джайна".into()),
        ]);
        assert_eq!(stats.query(&q)?["total"], 0);
        let widget = stats.widget(&lobby(), toon, "Streamer", "ru", true, 100);
        assert_eq!(widget["streamer"]["onHero"]["games"], 2);
        Ok(())
    }

    #[test]
    fn search_clamps_to_final_page_and_skips_ambiguous_accounts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut stats = Stats::open(dir.path())?;
        let mut sample = game(1);
        for i in 11..=31 {
            sample.replay.players.push(Player {
                name: format!("Игрок {i}"),
                toon_handle: format!("2-Hero-1-{i}"),
                result: "win".into(),
                ..Default::default()
            });
        }
        sample.replay.players.push(Player {
            toon_handle: " 2-HERO-1-1 ".into(),
            ..Default::default()
        });
        sample.replay.players.push(Player {
            toon_handle: "0--0-0".into(),
            result: "win".into(),
            ..Default::default()
        });
        stats.add(vec![sample])?;
        let mut q = HashMap::from([
            ("kind".into(), "players".into()),
            ("search".into(), " ИГРОК ".into()),
            ("page".into(), "9999".into()),
            ("mode".into(), "050091".into()),
        ]);
        let page = stats.query(&q)?;
        assert_eq!(page["total"], 30);
        assert_eq!(page["skipped"], 3);
        assert_eq!(page["page"], 2);
        assert_eq!(page["rows"].as_array().unwrap().len(), 5);
        q.insert("search".into(), "missing".into());
        assert_eq!(stats.query(&q)?["rows"], json!([]));
        q.insert("mode".into(), "99999".into());
        assert!(stats.query(&q).is_err());
        let q = HashMap::from([("player".into(), "2-Hero-1-2".into())]);
        assert_eq!(stats.query(&q)?["rows"][0]["wins"], 1);
        Ok(())
    }

    #[test]
    fn lobby_privacy_teams_unknown_history_and_aram() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut stats = Stats::open(dir.path())?;
        let mut battle = lobby();
        let toon = "2-hero-1-1";
        let empty = stats.widget(&battle, toon, "Streamer", "ru", true, 100);
        assert!(empty["streamer"]["onHero"]["winRate"].is_null());
        assert!(empty["estimate"].is_null());
        stats.add((1..=30).map(game).collect())?;
        let live = stats.widget(&battle, toon, "Streamer", "ru", true, 100);
        assert_eq!(live["streamer"]["hero"], "Джайна");
        assert_eq!(live["streamer"]["onHero"]["games"], 30);
        assert_eq!(live["familiar"][0]["meetings"], 30);
        assert_eq!(live["estimate"]["coverage"], 10);
        assert_eq!(live["estimate"]["percent"], 80);
        for private in ["2-hero-", "replay-", "lobby-", "toonhandle"] {
            assert!(!live.to_string().to_lowercase().contains(private));
        }
        let old = stats.widget(&battle, toon, "Other", "en", false, 20);
        assert!(old["estimate"].is_null());
        assert_eq!(old["streamer"]["name"], "Other");
        battle.players.swap(0, 9);
        let opposite = stats.widget(&battle, "2-hero-1-10", "", "en", true, 100);
        assert_eq!(opposite["estimate"]["percent"], 20);
        battle.amm_id = 50101;
        let aram = stats.widget(&battle, toon, "", "ru", true, 100);
        assert!(aram["streamer"]["onHero"].is_null());
        assert_eq!(aram["heroPending"], true);
        battle.players[1].toon_handle = toon.into();
        assert_eq!(
            stats.widget(&battle, toon, "", "ru", true, 100)["phase"],
            "waiting"
        );
        Ok(())
    }

    #[test]
    fn rejects_inconsistent_teams_and_custom_matches() {
        let battle = lobby();
        let mut records: Vec<_> = (1..=20).map(game).collect();
        let id = "2-hero-1-1";
        assert!(estimate(&records, &battle, id, 100).is_some());
        assert!(estimate(
            &records,
            &BattleLobby {
                custom: true,
                ..battle.clone()
            },
            id,
            100
        )
        .is_none());
        records[0].replay.players[0].result = "loss".into();
        assert!(estimate(&records, &battle, id, 100).is_none());
    }
}
