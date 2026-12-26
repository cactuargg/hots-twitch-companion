use super::lobby::MAX_BYTES;
use super::mpq::MAX_REPLAY;
use super::{content_sha, parse_details, parse_lobby, read_mpq_member, BattleLobby, Replay};
use anyhow::{ensure, Context, Result};
use same_file::Handle;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::{DirEntry, WalkDir};

const GAME: &str = "Heroes of the Storm";
const MAX_VISITED: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sha256: String,
    pub file: String,
    pub modified_at: i64,
    pub size: i64,
    pub parser: String,
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<BattleLobby>,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct ReplayFile {
    pub path: PathBuf,
    pub modified: i64,
    pub size: u64,
    // Preserve native precision across the inventory/read boundary.
    timestamp: SystemTime,
}

fn ms(timestamp: SystemTime) -> Result<i64> {
    Ok(i64::try_from(
        timestamp.duration_since(UNIX_EPOCH)?.as_millis(),
    )?)
}

fn replay_file(entry: &DirEntry) -> Result<ReplayFile> {
    let info = entry.metadata()?;
    ensure!(info.is_file(), "not a regular replay file");
    let timestamp = info.modified()?;
    Ok(ReplayFile {
        path: entry.path().to_owned(),
        modified: ms(timestamp)?,
        timestamp,
        size: info.len(),
    })
}

fn default_roots(home: Option<PathBuf>, documents: Option<PathBuf>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut add = |dir: PathBuf| {
        let path = dir.join(GAME);
        if !roots.iter().any(|root: &PathBuf| {
            root == &path
                || (cfg!(windows)
                    && root
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&path.to_string_lossy()))
        }) {
            roots.push(path);
        }
    };
    if let Some(dir) = documents {
        add(dir);
    }
    if let Some(dir) = home {
        add(dir.join("Documents"));
        add(dir.join("OneDrive").join("Documents"));
    }
    roots
}

pub fn replay_roots(custom: &str) -> Vec<PathBuf> {
    if custom.is_empty() {
        default_roots(dirs::home_dir(), dirs::document_dir())
    } else {
        vec![PathBuf::from(custom)]
    }
}

fn is_replay(entry: &DirEntry) -> bool {
    !entry.file_type().is_dir()
        && entry
            .path()
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("StormReplay"))
}

/// History may show a bounded subset even when a nested folder is unreadable.
/// Never use that subset for automatic settlement.
pub fn replays_after(custom: &str, after: i64, max: usize) -> Vec<ReplayFile> {
    let mut files: Vec<_> = replay_roots(custom)
        .into_iter()
        .flat_map(|root| WalkDir::new(root).max_depth(10))
        .take(MAX_VISITED)
        .flatten()
        .filter(is_replay)
        .filter_map(|entry| replay_file(&entry).ok())
        .filter(|file| file.modified > after)
        .collect();
    files.sort_by_key(|file| Reverse(file.timestamp));
    files.truncate(max);
    files
}

/// An error, an unknown directory or an exceeded bound can hide a second
/// candidate. Never return a partial inventory to the payout gate.
pub fn inventory(custom: &str, after: i64) -> Result<Vec<ReplayFile>> {
    inventory_limit(custom, after, MAX_VISITED)
}

pub(super) fn candidates(custom: &str, after: i64) -> Result<Vec<ReplayFile>> {
    inventory_limit(custom, after, 128)
}

fn inventory_limit(custom: &str, after: i64, limit: usize) -> Result<Vec<ReplayFile>> {
    let mut files = Vec::new();
    let mut visited = 0;
    for root in replay_roots(custom) {
        match fs::metadata(&root) {
            Err(e) if custom.is_empty() && e.kind() == ErrorKind::NotFound => continue,
            info => ensure!(info?.is_dir(), "replay root is not a directory"),
        }
        for item in WalkDir::new(root) {
            visited += 1;
            ensure!(
                visited <= MAX_VISITED,
                "replay inventory exceeds 20000 entries"
            );
            let entry = item?;
            if !is_replay(&entry) {
                continue;
            }
            let file = replay_file(&entry)?;
            if file.modified >= after {
                ensure!(files.len() < limit, "more than {limit} candidate replays");
                files.push(file);
            }
        }
    }
    Ok(files)
}

pub fn find_lobby() -> Option<(PathBuf, String, i64)> {
    let latest = WalkDir::new(std::env::temp_dir().join(GAME))
        .max_depth(4)
        .into_iter()
        .take(MAX_VISITED)
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case("replay.server.battlelobby"))
        })
        .filter_map(|entry| replay_file(&entry).ok())
        .filter(|file| file.size > 0)
        .max_by_key(|file| file.timestamp)?;
    let ns = latest.timestamp.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    let key = format!("{}|{}|{}", latest.path.display(), ns, latest.size);
    Some((latest.path, key, latest.modified))
}

fn read_version(
    path: &Path,
    expected: Option<&ReplayFile>,
    min: usize,
    max: usize,
) -> Result<(Vec<u8>, Metadata)> {
    ensure!(fs::symlink_metadata(path)?.is_file(), "not a regular file");
    let file = File::open(path)?;
    let before = file.metadata()?;
    ensure!(
        before.is_file() && (min as u64..=max as u64).contains(&before.len()),
        "invalid file size or type"
    );
    let timestamp = before.modified()?;
    if let Some(version) = expected {
        ensure!(
            before.len() == version.size && timestamp == version.timestamp,
            "replay changed since discovery"
        );
    }
    // Compare the open handle with the current path as well as size and time.
    // The extra byte detects growth without ever reading an unbounded stream.
    let original = Handle::from_file(file.try_clone()?)?;
    let mut bytes = Vec::with_capacity(before.len() as usize + 1);
    file.take(before.len() + 1).read_to_end(&mut bytes)?;
    let after = fs::symlink_metadata(path)?;
    ensure!(
        after.is_file()
            && bytes.len() as u64 == before.len()
            && after.len() == before.len()
            && after.modified()? == timestamp
            && Handle::from_path(path)? == original,
        "file changed during capture"
    );
    Ok((bytes, before))
}

pub fn capture(path: &Path) -> Snapshot {
    let mut snapshot = Snapshot {
        file: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        parser: "battlelobby-roster-v1".to_owned(),
        status: "read_error".to_owned(),
        ..Default::default()
    };
    let read = read_version(path, None, 1, MAX_BYTES).and_then(|(raw, info)| {
        snapshot.modified_at = ms(info.modified()?)?;
        snapshot.size = info.len() as i64;
        snapshot.sha256 = content_sha(&raw);
        snapshot.status = "parse_error".to_owned();
        parse_lobby(&raw)
    });
    match read {
        Ok(data) => {
            snapshot.status = "roster_parsed".to_owned();
            snapshot.data = Some(data);
        }
        Err(error) => snapshot.error = error.to_string(),
    }
    snapshot
}

pub fn read_stable_archive(file: &ReplayFile) -> Result<Vec<u8>> {
    Ok(read_version(&file.path, Some(file), 32, MAX_REPLAY)?.0)
}

#[cfg(test)]
pub fn parse_replay(path: &Path) -> Result<Replay> {
    let (raw, _) = read_version(path, None, 32, MAX_REPLAY)?;
    parse_details(&read_mpq_member(&raw, "replay.details")?)
}

pub fn parse_stable(file: &ReplayFile) -> Result<Replay> {
    let raw = read_stable_archive(file).context("could not read selected replay version")?;
    parse_details(&read_mpq_member(&raw, "replay.details")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirected_documents_and_no_cwd_fallback() {
        let home = PathBuf::from("Me");
        let documents = home.join("Documents");
        let cloud = home.join("OneDrive").join("Documents");
        let redirected = PathBuf::from("Elsewhere");
        assert_eq!(
            default_roots(Some(home.clone()), Some(redirected.clone())),
            [
                redirected.join(GAME),
                documents.join(GAME),
                cloud.join(GAME)
            ]
        );
        assert_eq!(
            default_roots(Some(home), Some(cloud.clone())),
            [cloud.join(GAME), documents.join(GAME)]
        );
        assert!(default_roots(None, None).is_empty());
    }
}
