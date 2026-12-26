use super::*;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

const REPLAY: &str = "HanamuraSL1_89566.StormReplay";
const RECORDED: i64 = 1_674_204_080_951;
const NOW: i64 = RECORDED + 1_200_000;
const LEAGUE: &str = "StormLeague1_89566";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("testdata/battlelobby")
        .join(name)
}

fn observation(name: &str) -> Snapshot {
    let mut snapshot = capture(&fixture(&format!("replay.server.{name}.battlelobby")));
    assert_eq!(snapshot.status, "roster_parsed", "{}", snapshot.error);
    snapshot.modified_at = RECORDED;
    snapshot
}

fn binding() -> MatchBinding {
    let lobby = observation(LEAGUE);
    let toon = &lobby.data.as_ref().unwrap().players[0].toon_handle;
    bind(&lobby, "initial", toon)
}

#[test]
fn roster_json_matches_go_fixtures() {
    // SHA-256 of encoding/json.Marshal(lobby.Parse(raw)) in the existing Go
    // implementation. Covers all slots, roles, teams, heroes and ToonHandles.
    for (name, expected) in [
        (
            "ARAM1_89754",
            "0544542f239ff851c2e7351a885540a9e8f9544c61ba66a20a5ec29dfa29cd3e",
        ),
        (
            "ARAM2_93640",
            "32a7b5142a4a66ec7ff2dfcd4bf4fb99d748e75af53bdb84230bc3dacdaab976",
        ),
        (
            "Custom1_90670",
            "b304f88d1d7d47b40eabc13b605d0197469f47ba7549b260228618c8459a919e",
        ),
        (
            "IndustrialDistrict1_98348",
            "578a0aa0c1ab7c7325daad53b06a1ff59bc3ab91c94c235a52278bb9f19b7e15",
        ),
        (
            LEAGUE,
            "6852e3247a2c667885c620e70ad660185aa9d24460d9218c53cdcbb55e152978",
        ),
    ] {
        let snapshot = observation(name);
        let lobby = snapshot.data.unwrap();
        let bytes = serde_json::to_vec(&lobby).unwrap();
        assert_eq!(content_sha(&bytes), expected, "{name}");
        assert_eq!(
            serde_json::from_slice::<BattleLobby>(&bytes).unwrap(),
            lobby
        );
    }
}

#[test]
fn paired_archive_details_and_localization() {
    let raw = fs::read(fixture(REPLAY)).unwrap();
    let member = read_mpq_member(&raw, "replay.server.battlelobby").unwrap();
    assert_eq!(
        member,
        fs::read(fixture("replay.server.StormLeague1_89566.battlelobby")).unwrap()
    );
    let replay = parse_replay(&fixture(REPLAY)).unwrap();
    assert_eq!(replay.map, "Hanamura Temple");
    assert_eq!(replay.recorded_at, RECORDED);
    assert_eq!(replay.players.len(), 10);
    assert_eq!(replay.players[4].hero, "Muradin");
    assert_eq!(
        content_sha(&serde_json::to_vec(&replay).unwrap()),
        "349ee59632eeaba0f1a70d12cbe744ecb23feb66330da3a0e084c0c1d0a5c3ec"
    );
    assert_eq!(
        find_outcome(&replay, "ignored", &binding().player_toon)
            .unwrap()
            .result,
        "loss"
    );
    assert!(find_outcome(&replay, &replay.players[0].name, "missing").is_err());
    assert_eq!(hero_name("Mura", "ru"), "Мурадин");
    assert!(hero_matches("Mura", "Muradin"));
    assert!(hero_matches("Amaz", "Amazon"));
    assert!(hero_matches("L90E", "E.T.C."));
    assert!(!hero_matches("????", "Muradin"));
}

fn put(folder: &str, name: &str, raw: &[u8], at: i64) {
    let path = PathBuf::from(folder).join(name);
    fs::write(&path, raw).unwrap();
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_millis(at as u64))
        .unwrap();
}

#[test]
fn full_inventory_detects_conflicts_and_unreadable_files() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_str().unwrap();
    let binding = binding();
    let scan = || correlate(root, Some(&binding), RECORDED + 5_000, NOW);
    assert_eq!(scan().unwrap_err().code, "waiting_replay");
    let mut raw = fs::read(fixture(REPLAY)).unwrap();
    put(root, "first.stormreplay", &raw, NOW - 10_000);
    assert_eq!(scan().unwrap().player.result, "loss");
    put(root, "other.StormReplay", &raw, NOW);
    assert_eq!(scan().unwrap_err().code, "writing");
    put(root, "other.StormReplay", b"broken", NOW - 10_000);
    assert_eq!(scan().unwrap_err().code, "correlation_incomplete");
    put(root, "other.StormReplay", &raw, NOW - 10_000);
    assert_eq!(scan().unwrap().replay.recorded_at, RECORDED);
    raw.push(0);
    put(root, "other.StormReplay", &raw, NOW - 10_000);
    assert_eq!(scan().unwrap_err().code, "correlation_ambiguous");
}

#[test]
fn stale_clock_legacy_identity_and_repeated_lobby_never_pay() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_str().unwrap();
    put(
        root,
        REPLAY,
        &fs::read(fixture(REPLAY)).unwrap(),
        NOW - 10_000,
    );
    assert_eq!(
        correlate(root, None, RECORDED, NOW).unwrap_err().code,
        "correlation_unavailable"
    );
    let mut bound = binding();
    bound.lobby.as_mut().unwrap().modified_at = NOW - 30_000;
    assert_eq!(
        correlate(root, Some(&bound), NOW - 30_000, NOW)
            .unwrap_err()
            .code,
        "correlation_incomplete"
    );
    bound.observe(&observation(LEAGUE), "initial");
    assert!(!bound.ambiguous);
    bound.observe(&observation(LEAGUE), "rewritten");
    let restored = serde_json::from_slice(&serde_json::to_vec(&bound).unwrap()).unwrap();
    assert_eq!(
        correlate(root, Some(&restored), NOW - 30_000, NOW)
            .unwrap_err()
            .code,
        "correlation_ambiguous"
    );
}

#[test]
fn custom_ai_requires_verified_humans_and_consistent_teams() {
    let observer = observation("Custom1_90670").data.unwrap();
    assert!(participant_toons(&observer).is_err());
    let custom = observation("IndustrialDistrict1_98348").data.unwrap();
    let toon = &custom.players[0].toon_handle;
    let mut replay = Replay::default();
    for slot in &custom.players {
        let won = slot.team == "T1";
        replay.players.push(Player {
            toon_handle: if slot.slot_type == "Comp" {
                "0-\0\0\0\0-0-0".into()
            } else {
                slot.toon_handle.clone()
            },
            result: if won { "win" } else { "loss" }.into(),
            result_code: if won { 1 } else { 2 },
            team: if won { 0 } else { 1 },
            ..Default::default()
        });
    }
    let outcome = |replay: &Replay| correlation::correlated_outcome(replay, &custom, toon);
    assert_eq!(outcome(&replay).unwrap().result, "win");
    replay.players[0].team = 1;
    assert!(outcome(&replay).is_err());
    replay.players[0].team = 0;
    replay.players[1].toon_handle = "1-Hero-1-42".into();
    assert!(outcome(&replay).is_err());
}

#[test]
fn discovery_distinguishes_history_and_payout_limits() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_str().unwrap();
    put(
        root,
        REPLAY,
        &fs::read(fixture(REPLAY)).unwrap(),
        NOW - 10_000,
    );
    let selected = replays_after(root, 0, 12).pop().unwrap();
    assert!(parse_stable(&selected).is_ok());
    put(root, REPLAY, &[0; 128], NOW - 9_000);
    assert!(read_stable_archive(&selected).is_err());
    put(root, "ignored.txt", &[0; 32], NOW);
    for n in 0..128 {
        put(root, &format!("{n}.StormReplay"), &[0; 32], NOW - 15_000);
    }
    assert_eq!(inventory(root, 0).unwrap().len(), 129);
    assert_eq!(inventory(root, RECORDED).unwrap().len(), 129);
    assert_eq!(replays_after(root, 0, 12).len(), 12);
    assert_eq!(
        correlate(root, Some(&binding()), RECORDED, NOW)
            .unwrap_err()
            .code,
        "correlation_incomplete"
    );
    assert!(inventory(folder.path().join("missing").to_str().unwrap(), 0).is_err());
}

#[test]
fn malformed_binary_inputs_return_errors() {
    let raw = fs::read(fixture("replay.server.ARAM1_89754.battlelobby")).unwrap();
    for cut in (0..raw.len() / 2).step_by(4096) {
        assert!(parse_lobby(&raw[..cut]).is_err());
    }
    for raw in [&[][..], &[99], &[5, 0xff], &[5, 0], &[0; 100], &[255; 128]] {
        assert!(parse_details(raw).is_err());
        assert!(read_mpq_member(raw, "replay.details").is_err());
    }
    assert!(parse_details(&[4, 1].repeat(60)).is_err());
}
