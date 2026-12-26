use crate::{
    config::Config,
    hots::{self, ReplayFile, Snapshot},
    journal::Journal,
    now,
    stats::{Record, Stats},
    Query,
};
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
};

fn file_name(f: &ReplayFile) -> String {
    f.path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn key(f: &ReplayFile) -> String {
    hots::content_sha(format!("{}\0{}\0{}", f.path.display(), f.modified, f.size).as_bytes())
}

fn summary(f: &ReplayFile, cfg: &Config, replay: &hots::Replay, inspect: bool) -> Value {
    let modified = chrono::DateTime::from_timestamp_millis(f.modified).map(|d| d.to_rfc3339());
    let mut row = json!({"file":file_name(f),"key":key(f),"map":replay.map,"players":replay.players,
        "modified":modified,"result":"unknown"});
    match hots::find_outcome(replay, &cfg.player_name, &cfg.player_toon_handle) {
        Ok(p) if inspect => row["selected"] = json!(p),
        Ok(p) => {
            row["result"] = json!(p.result);
            row["selected"] = json!(p.name);
            row["selectedToonHandle"] = json!(p.toon_handle);
        }
        Err(e) if inspect => row["playerError"] = json!(e.to_string()),
        Err(e) => row["selectionError"] = json!(e.to_string()),
    }
    row
}

#[derive(Default)]
pub struct Recent {
    root: String,
    files: Vec<ReplayFile>,
    cache: HashMap<ReplayFile, hots::Replay>,
    checked: i64,
}

impl Recent {
    pub fn list(&mut self, cfg: &Config, force: bool) -> Vec<Value> {
        if force || self.root != cfg.replay_root || now() - self.checked >= 25_000 {
            self.root = cfg.replay_root.clone();
            self.files = hots::replays_after(&cfg.replay_root, 0, 12);
            self.cache.retain(|f, _| self.files.contains(f));
            self.checked = now();
        }
        self.files.iter().map(|f| {
            if let Some(r)=self.cache.get(f) {return summary(f,cfg,r,false);}
            match hots::parse_stable(f) {
                Ok(r) => {
                    let row=summary(f,cfg,&r,false);
                    self.cache.insert(f.clone(),r);
                    row
                }
                Err(e) => json!({"file":file_name(f),"key":key(f),"error":e.to_string(),"result":"unknown"}),
            }
        }).collect()
    }
}

pub fn inspect(cfg: &Config) -> Result<Value> {
    let f = hots::replays_after(&cfg.replay_root, 0, 1)
        .pop()
        .context(cfg.text("No replay found", "Повторы не найдены"))?;
    Ok(summary(&f, cfg, &hots::parse_stable(&f)?, true))
}

pub fn roots(body: &Value) -> Result<Value> {
    let path = body["path"].as_str().unwrap_or_default().trim();
    ensure!(path.len() <= 1000, "Invalid path");
    // Validate the same complete inventory used by the scanner. Reporting a
    // successful partial count would hide read errors and the 20k entry limit.
    let roots = hots::replay_roots(path);
    let files = if !path.is_empty() && !Path::new(path).try_exists()? {
        Vec::new()
    } else {
        hots::inventory(path, 0)?
    };
    let entries: Vec<_> = roots
        .into_iter()
        .map(|root| {
            let count = files
                .iter()
                .filter(|file| file.path.starts_with(&root))
                .count();
            json!({"path":root, "custom":!path.is_empty(), "exists":root.is_dir(), "replays":count})
        })
        .collect();
    Ok(json!({"custom":!path.is_empty(),"entries":entries}))
}

fn read_record(f: &ReplayFile, stats: &Stats) -> Result<Record> {
    let raw = hots::read_stable_archive(f)?;
    let id = hots::content_sha(&raw);
    if let Some(record) = stats.get(&id) {
        return Ok(record.clone());
    }
    let replay = hots::parse_details(&hots::read_mpq_member(&raw, "replay.details")?)?;
    ensure!(
        replay.recorded_at > 0 && replay.recorded_at <= now() + 120_000,
        "Invalid replay time"
    );
    let lobby = hots::read_mpq_member(&raw, "replay.server.battlelobby").ok();
    let mode = lobby
        .as_ref()
        .and_then(|b| hots::parse_lobby(b).ok())
        .map_or(0, |l| l.amm_id);
    let lobby_hash = lobby
        .as_ref()
        .map(|b| hots::content_sha(b))
        .unwrap_or_default();
    Ok(Record {
        id,
        mode,
        lobby_hash,
        replay,
    })
}

#[derive(Default, Serialize)]
struct Import {
    id: u64,
    running: bool,
    status: String,
    player: String,
    total: usize,
    processed: usize,
    errors: usize,
    error: String,
    added: usize,
    indexed: usize,
    #[serde(skip)]
    cfg: Config,
    #[serde(skip)]
    files: VecDeque<ReplayFile>,
}

// Keep unresolved paths independent of the per-version retry cache. A file
// disappearing before a successful read does not prove a game is still live.
#[derive(Default)]
struct MaskChecks {
    hash: String,
    observed_at: i64,
    pending: HashMap<PathBuf, String>,
}

impl MaskChecks {
    fn watch(&mut self, s: &Snapshot, files: &[ReplayFile], scanned: &HashMap<ReplayFile, i64>) {
        if self.hash != s.sha256 || self.observed_at != s.modified_at {
            self.hash.clone_from(&s.sha256);
            self.observed_at = s.modified_at;
            self.pending.clear();
        }
        for file in files {
            if file.modified >= s.modified_at.saturating_sub(2_000) && scanned.get(file) != Some(&0)
            {
                self.pending.entry(file.path.clone()).or_default();
            }
        }
    }

    fn reason(&self, cfg: &Config) -> &str {
        self.pending
            .values()
            .find(|reason| !reason.is_empty())
            .map(String::as_str)
            .unwrap_or_else(|| {
                cfg.text(
                    "Waiting for a complete replay check",
                    "Маска включена до завершения проверки повтора",
                )
            })
    }
}

pub struct History {
    path: PathBuf,
    pub journal: Journal,
    pub stats: Stats,
    pub problem: String,
    phase: &'static str,
    player: String,
    checked: i64,
    scan_error: String,
    observed: Option<Snapshot>,
    import: Import,
    scanned: HashMap<ReplayFile, i64>,
    mask_checks: MaskChecks,
    scope: (String, String, bool),
    next_scan: i64,
}

impl History {
    pub fn open(dir: &Path) -> Result<Self> {
        let path = dir.join("sessions.json");
        let journal = Journal::open(&path)?;
        Ok(Self {
            path,
            journal,
            stats: Stats::open(dir)?,
            problem: String::new(),
            phase: "unknown",
            player: String::new(),
            checked: 0,
            scan_error: String::new(),
            observed: None,
            import: Import::default(),
            scanned: HashMap::new(),
            mask_checks: MaskChecks::default(),
            scope: Default::default(),
            next_scan: 0,
        })
    }

    pub fn action(&mut self, route: &str, body: &Value, cfg: &Config) -> Result<()> {
        match route {
            "sessions/import" => {
                ensure!(!self.import.running, "Import already running");
                let source = match &body["source"] {
                    Value::Null => "",
                    value => value.as_str().context("Invalid import source")?,
                };
                ensure!(matches!(source, "" | "statistics"), "Invalid import source");
                ensure!(
                    source == "statistics" || !cfg.player().is_empty(),
                    "Select a player first"
                );
                let files = hots::inventory(&cfg.replay_root, 0)?;
                let player = if cfg.player_name.is_empty() {
                    &cfg.player_toon_handle
                } else {
                    &cfg.player_name
                };
                self.import = Import {
                    id: self.import.id + 1,
                    running: true,
                    status: "running".into(),
                    player: player.to_owned(),
                    cfg: cfg.clone(),
                    total: files.len(),
                    files: files.into(),
                    ..Default::default()
                };
            }
            "sessions/import/stop" => {
                ensure!(
                    self.import.id != 0 && body["id"] == self.import.id,
                    "Stale import request"
                );
                ensure!(
                    self.import.running || self.import.status == "stopped",
                    "Import not running"
                );
                self.import.running = false;
                self.import.status = "stopped".into();
                self.import.files.clear();
            }
            _ => self
                .journal
                .change(&self.path, |j| j.configure(route, body, &cfg.player()))?,
        }
        Ok(())
    }

    pub fn importing(&self) -> bool {
        self.import.running
    }

    // Commit each bounded batch. A stop request never discards a completed batch.
    fn import_batch(&mut self) -> Result<()> {
        let mut records = vec![];
        let mut matches = vec![];
        for _ in 0..32 {
            let Some(f) = self.import.files.pop_front() else {
                break;
            };
            self.import.processed += 1;
            let result = if now() - f.modified < 8000 {
                Err(anyhow::anyhow!("File still changing"))
            } else {
                read_record(&f, &self.stats)
            };
            match result {
                Ok(r) => {
                    if let Some(m) =
                        self.journal
                            .make_match(&self.import.cfg, &r, file_name(&f), true)
                    {
                        matches.push(m);
                    }
                    records.push(r);
                }
                Err(e) => {
                    self.import.errors += 1;
                    self.import.error = format!("{}: {e}", file_name(&f));
                }
            }
        }
        self.import.indexed += self.stats.add(records)?;
        self.import.added += self.journal.add(&self.path, matches)?;
        if self.import.files.is_empty() {
            self.import.status = "complete".into();
            self.import.running = false;
        }
        Ok(())
    }

    pub fn tick(&mut self, cfg: &Config) {
        let at = now();
        if at >= self.next_scan {
            self.next_scan = at + 3_000;
            self.refresh(cfg, at, hots::find_lobby());
        }
        if self.import.running {
            if let Err(e) = self.import_batch() {
                self.import.running = false;
                self.import.status = "failed".into();
                self.import.error = e.to_string();
            }
        }
    }

    fn refresh(&mut self, cfg: &Config, at: i64, latest: Option<(PathBuf, String, i64)>) {
        self.checked = 0;
        self.scan_error.clear();
        match self.scan(cfg, at, latest) {
            // A slow scan must not start a fresh 15-second lease when it ends.
            Ok(()) => self.checked = at,
            Err(error) => {
                self.scan_error = error.to_string();
                self.phase = "unknown";
            }
        }
    }

    fn scan(
        &mut self,
        cfg: &Config,
        at: i64,
        latest: Option<(PathBuf, String, i64)>,
    ) -> Result<()> {
        let player = cfg.player();
        let scope = (
            player.clone(),
            cfg.replay_root.clone(),
            self.journal.preferences.enabled,
        );
        if self.scope != scope {
            if self.scope.0 != scope.0 || self.scope.1 != scope.1 {
                self.mask_checks = MaskChecks::default();
                self.observed = None;
                self.phase = "unknown";
            }
            self.scope = scope;
            self.scanned.clear();
            self.player = player.clone();
        }
        if player.is_empty() {
            return Ok(());
        }
        if self.journal.preferences.enabled && self.journal.current(&player).is_none() {
            self.journal.change(&self.path, |j| {
                j.configure("sessions/new", &json!({}), &player)
            })?;
        }
        self.phase = "unknown";
        if let Some((path, _, modified)) = latest {
            let age = at.saturating_sub(modified);
            if (2500..120_000).contains(&age) {
                let s = hots::capture(&path);
                let participant = s.data.as_ref().is_some_and(|l| {
                    l.players
                        .iter()
                        .filter(|p| {
                            p.role == "Part"
                                && p.slot_type == "Humn"
                                && !p.toon_handle.is_empty()
                                && p.toon_handle.eq_ignore_ascii_case(&cfg.player_toon_handle)
                        })
                        .count()
                        == 1
                });
                if s.status == "roster_parsed"
                    && participant
                    && s.modified_at == modified
                    && self.journal.observe(&self.path, &player, &s)?
                {
                    self.observed = Some(s);
                } else {
                    self.observed = None;
                }
            }
            if self
                .observed
                .as_ref()
                .is_some_and(|s| s.modified_at != modified || !(2500..6_000_000).contains(&age))
            {
                self.observed = None;
            }
        } else {
            self.observed = None;
        }
        let after = if self.journal.since > 0 {
            self.journal.since.saturating_sub(120_000)
        } else {
            at.saturating_sub(7_200_000)
        };
        let mut files = hots::inventory(&cfg.replay_root, after)?;
        files.sort_by_key(|f| Reverse(f.modified));
        let inventory: HashSet<_> = files.iter().collect();
        self.scanned.retain(|f, _| inventory.contains(f));
        if let Some(s) = &self.observed {
            // Include writing files and candidates outside this read batch.
            self.mask_checks.watch(s, &files, &self.scanned);
        }
        let mut records = vec![];
        let mut matches = vec![];
        let mut done = vec![];
        let mut count = 0;
        for f in &files {
            if count >= 4 {
                break;
            }
            if at - f.modified < 8000
                || self
                    .scanned
                    .get(f)
                    .is_some_and(|deadline| *deadline == 0 || at < *deadline)
            {
                continue;
            }
            count += 1;
            match read_record(f, &self.stats) {
                Ok(r) => {
                    if let Some(m) = self.journal.make_match(cfg, &r, file_name(f), false) {
                        matches.push(m);
                    }
                    if r.lobby_hash.is_empty() && self.mask_checks.pending.contains_key(&f.path) {
                        let reason = cfg.text("Missing replay lobby", "В повторе нет данных лобби");
                        self.mask_checks
                            .pending
                            .insert(f.path.clone(), format!("{}: {reason}", file_name(f)));
                        self.scanned.insert(f.clone(), at + 60_000);
                    } else {
                        done.push(f.clone());
                    }
                    records.push(r);
                }
                Err(e) => {
                    self.scan_error = format!("{}: {e}", file_name(f));
                    if let Some(reason) = self.mask_checks.pending.get_mut(&f.path) {
                        reason.clone_from(&self.scan_error);
                    }
                    self.scanned.insert(f.clone(), at + 60_000);
                }
            }
        }
        self.stats.add(records)?;
        self.journal.add(&self.path, matches)?;
        for f in done {
            self.mask_checks.pending.remove(&f.path);
            self.scanned.insert(f, 0);
        }
        if let Some(s) = &self.observed {
            if self.stats.completed(&s.sha256) {
                self.phase = "between_games";
            } else if !self.mask_checks.pending.is_empty() {
                bail!("{}", self.mask_checks.reason(cfg));
            } else if self.journal.preferences.mask_ranked_only
                && s.data.as_ref().is_some_and(|l| l.amm_id != 50091)
            {
                self.phase = "excluded_mode";
            } else {
                self.phase = "loading_or_game";
            }
        }
        Ok(())
    }

    fn live(&self, cfg: &Config) -> bool {
        matches!(self.phase, "loading_or_game" | "excluded_mode")
            && self.player == cfg.player()
            && self.scope.1 == cfg.replay_root
            && (0..15_000).contains(&(now() - self.checked))
            && self.observed.as_ref().is_some_and(|s| {
                (0..6_000_000).contains(&(now() - s.modified_at))
                    && !self.stats.completed(&s.sha256)
            })
    }

    fn visible(&self, cfg: &Config) -> bool {
        let p = &self.journal.preferences;
        p.mask_enabled
            && match p.mask_mode.as_str() {
                "show" => true,
                "hide" => false,
                _ => !self.live(cfg),
            }
    }

    pub fn widget(&self, cfg: &Config, private: bool) -> Value {
        let enabled = self.journal.preferences.lobby_widget_enabled;
        if !private && !enabled {
            return json!({"enabled":false,"phase":"disabled"});
        }
        if self.live(cfg) {
            if let Some(s) = &self.observed {
                if let Some(lobby) = &s.data {
                    return self.stats.widget(
                        lobby,
                        &cfg.player_toon_handle,
                        &cfg.player_name,
                        &cfg.lang,
                        enabled,
                        s.modified_at,
                    );
                }
            }
        }
        json!({"enabled":enabled,"phase":"waiting","language":cfg.lang,"familiar":[]})
    }

    fn chance(&self, cfg: &Config) -> Option<Value> {
        let p = &self.journal.preferences;
        if !p.enabled || !p.chance_enabled || !self.live(cfg) {
            return None;
        }
        let (a, b, c) = p.timing();
        let t = now() - self.observed.as_ref()?.modified_at;
        let remaining = if t < a * 1000 {
            a * 1000 - t
        } else if t >= b * 1000 {
            c * 1000 - t % (b * 1000)
        } else {
            0
        };
        if remaining <= 0 {
            return None;
        }
        let percent = self.widget(cfg, true)["estimate"]["percent"].as_f64()?;
        Some(
            json!({"percent":percent,"visibleForMS":remaining.min(5000),"label":cfg.text("Win estimate","Шанс победы")}),
        )
    }

    pub fn dashboard(&self, cfg: &Config, q: &Query) -> Value {
        let j = &self.journal;
        let player = cfg.player();
        let (wins, losses) = j.score(&player);
        let mut data = json!({"current":j.current(&player),"player":player,"phase":self.phase,
            "wins":wins,"losses":losses,"checkedAt":self.checked,"maskVisible":self.visible(cfg),
            "overlayError":self.problem,"scanError":self.scan_error,"import":self.import,
            "statisticsRevision":self.stats.revision(),"journalRevision":j.revision,"archiveRevision":j.revision.to_string()});
        if q.get("journalRevision").and_then(|v| v.parse::<u64>().ok()) != Some(j.revision) {
            data["preferences"] = json!(j.preferences);
            data["sessions"] = json!(j.sessions);
            data["matches"] = json!(j.matches);
        }
        data
    }

    pub fn display(&self, cfg: &Config, q: &Query) -> Value {
        let source = q.get("source").map(String::as_str).unwrap_or_default();
        let j = &self.journal;
        let mut result = json!({});
        if source != "score" {
            result["maskVisible"] = json!(self.visible(cfg));
        }
        if source != "mask" {
            let (wins, losses) = j.score(&cfg.player());
            result["wins"] = json!(wins);
            result["losses"] = json!(losses);
            result["preferences"] = j.public_prefs();
            result["chance"] = json!(self.chance(cfg));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, UNIX_EPOCH},
    };

    fn fixture(name: &str) -> Vec<u8> {
        fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("testdata/battlelobby")
                .join(name),
        )
        .unwrap()
    }

    fn write(path: &Path, data: &[u8], at: i64) {
        fs::write(path, data).unwrap();
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_millis(at as u64))
            .unwrap();
    }

    struct Game {
        _dir: tempfile::TempDir,
        cfg: Config,
        lobby: PathBuf,
        at: i64,
    }

    impl Game {
        fn start(name: &str) -> (Self, History) {
            let dir = tempfile::tempdir().unwrap();
            let replay_root = dir.path().join("Replays");
            fs::create_dir(&replay_root).unwrap();
            let lobby = dir.path().join("replay.server.battlelobby");
            let at = now() / 1_000 * 1_000 - 30_000;
            write(&lobby, &fixture(name), at);
            let roster = hots::capture(&lobby).data.unwrap();
            let cfg = Config {
                replay_root: replay_root.to_str().unwrap().to_owned(),
                player_toon_handle: roster.players[0].toon_handle.clone(),
                ..Default::default()
            };
            let mut history = History::open(dir.path()).unwrap();
            let mut state = serde_json::to_value(&history.journal).unwrap();
            state["since"] = json!(at - 120_000);
            state["sessions"] = json!([{"id":"live","player":cfg.player(),"startedAt":at-120_000}]);
            state["tracking"] = json!([{"from":at-120_000}]);
            state["preferences"]["enabled"] = json!(true);
            state["preferences"]["maskEnabled"] = json!(true);
            state["preferences"]["maskRankedOnly"] = json!(false);
            history.journal = serde_json::from_value(state).unwrap();
            let game = Self {
                _dir: dir,
                cfg,
                lobby,
                at,
            };
            assert!(!game.refresh(&mut history));
            (game, history)
        }

        fn refresh(&self, history: &mut History) -> bool {
            history.refresh(
                &self.cfg,
                now(),
                Some((self.lobby.clone(), "key".into(), self.at)),
            );
            let request = Query::from([("source".into(), "mask".into())]);
            let view = history.display(&self.cfg, &request);
            assert!(view.get("scanError").is_none());
            assert!(view.get("matches").is_none());
            view["maskVisible"].as_bool().unwrap()
        }

        fn replay(&self, name: &str) -> PathBuf {
            Path::new(&self.cfg.replay_root).join(name)
        }
    }

    #[test]
    fn statistics_import_uses_the_profile_selected_at_start() {
        let (game, mut history) = Game::start("replay.server.StormLeague1_89566.battlelobby");
        let archive = fixture("HanamuraSL1_89566.StormReplay");
        write(&game.replay("history.StormReplay"), &archive, game.at);
        let mut cfg = game.cfg.clone();
        cfg.player_toon_handle.clear();
        let stats = json!({"source":"statistics"});
        assert!(history.action("sessions/import", &json!({}), &cfg).is_err());
        assert!(history
            .action("sessions/import", &json!({"source":true}), &cfg)
            .is_err());
        history.action("sessions/import", &stats, &cfg).unwrap();
        cfg.player_toon_handle = game.cfg.player_toon_handle.clone();
        history.import_batch().unwrap();
        assert_eq!((history.import.indexed, history.import.added), (1, 0));
        history.action("sessions/import", &stats, &cfg).unwrap();
        cfg.player_toon_handle.clear();
        history.import_batch().unwrap();
        assert_eq!((history.import.indexed, history.import.added), (0, 1));
        assert_eq!(history.import.player, game.cfg.player_toon_handle);
        history
            .action("sessions/import", &stats, &game.cfg)
            .unwrap();
        history.import_batch().unwrap();
        assert_eq!((history.import.indexed, history.import.added), (0, 0));
    }

    #[test]
    fn failed_replay_stays_masked_through_backoff_until_verified() {
        let (game, mut history) = Game::start("replay.server.ARAM1_89754.battlelobby");
        write(&game.replay("old.StormReplay"), b"broken", game.at - 60_000);
        assert!(!game.refresh(&mut history));
        let path = game.replay("new.StormReplay");
        write(&path, b"writing", now());
        assert!(game.refresh(&mut history));
        let modified = game.at + 15_000;
        write(&path, &[0; 128], modified);
        assert!(game.refresh(&mut history));
        let reason = history.scan_error.clone();
        assert!(reason.contains("new.StormReplay"));
        assert!(game.refresh(&mut history));
        assert_eq!(history.scan_error, reason);
        assert_eq!(history.checked, 0);
        for mode in ["hide", "show", "auto"] {
            history
                .action(
                    "sessions/preferences",
                    &json!({"controls":{"maskMode":mode}}),
                    &game.cfg,
                )
                .unwrap();
            assert_eq!(game.refresh(&mut history), mode != "hide");
        }
        fs::remove_file(&path).unwrap();
        assert!(game.refresh(&mut history));
        // The rewritten file is valid but belongs to another match.
        write(&path, &fixture("HanamuraSL1_89566.StormReplay"), modified);
        assert!(!game.refresh(&mut history));
        assert!(history.scan_error.is_empty());
        assert_eq!(history.stats.revision(), 1);
    }

    #[test]
    fn unread_fifth_candidate_blocks_unmasking_even_when_first_four_are_valid() {
        let (game, mut history) = Game::start("replay.server.ARAM1_89754.battlelobby");
        let archive = fixture("HanamuraSL1_89566.StormReplay");
        for i in 0..5 {
            write(
                &game.replay(&format!("{i}.StormReplay")),
                &archive,
                game.at + 10_000,
            );
        }
        assert!(game.refresh(&mut history));
        assert_eq!(history.mask_checks.pending.len(), 1);
        assert!(!game.refresh(&mut history));
        assert_eq!(history.stats.revision(), 1);
    }

    #[test]
    fn copied_old_match_cannot_change_current_score_or_unmask_a_finished_lobby() {
        let (game, mut history) = Game::start("replay.server.StormLeague1_89566.battlelobby");
        let archive = fixture("HanamuraSL1_89566.StormReplay");
        write(&game.replay("copy.StormReplay"), &archive, game.at + 10_000);
        assert!(game.refresh(&mut history));
        assert_eq!(history.phase, "between_games");
        assert!(history.journal.matches.is_empty());
        assert_eq!(history.journal.score(&game.cfg.player()), (0, 0));
        assert_eq!(history.stats.revision(), 1);

        // Keep the accepted clock tolerance and verify the positive path too.
        let mut current = history
            .stats
            .get(&hots::content_sha(&archive))
            .unwrap()
            .clone();
        current.replay.recorded_at = game.at + 5_000;
        let row = history
            .journal
            .make_match(&game.cfg, &current, "current".into(), false)
            .unwrap();
        history.journal.add(&history.path, vec![row]).unwrap();
        assert_eq!(history.journal.score(&game.cfg.player()), (0, 1));
    }
}
