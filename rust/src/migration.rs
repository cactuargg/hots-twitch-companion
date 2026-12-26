//! Optional, one-way copy. Never let a preview rotate the stable installation's
//! refresh token, resume its queue, or modify its live prediction.
use crate::{config::Config, journal::Journal, load_json, save_json, stats::Stats};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{fs, path::Path};

pub fn copy_profile(source: &Path, target: &Path) -> Result<()> {
    ensure!(
        !target.try_exists()?,
        "Rust profile already exists. Import will not overwrite it."
    );
    ensure!(
        source.join("config.json").is_file(),
        "No saved Companion profile to import"
    );
    ensure!(
        !source.join(".reset-profile").try_exists()?,
        "The old profile has a pending reset"
    );
    let state: Value = load_json(&source.join("state.json"))?;
    ensure!(
        (state["active"].is_null() || state["active"]["dryRun"] == true)
            && state["unconfirmedCreation"].is_null(),
        "Resolve pending predictions in the original Companion"
    );
    let mut cfg = load_json::<Config>(&source.join("config.json"))?.normalized()?;
    cfg.wizard_done = false;

    // Stage under the same parent. A validation or disk error leaves no
    // half-imported profile that could be mistaken for a successful migration.
    let staging = tempfile::tempdir_in(target.parent().context("Missing profile path")?)?;
    let dir = staging.path();
    save_json(&dir.join("config.json"), &cfg)?;
    for name in ["sessions.json", "replay-statistics.json"] {
        let path = source.join(name);
        if path.try_exists()? {
            ensure!(
                fs::symlink_metadata(&path)?.is_file(),
                "Unexpected profile file type"
            );
            fs::copy(&path, dir.join(name))?;
        }
    }
    let path = dir.join("sessions.json");
    let sessions = Journal::open(&path)?;
    save_json(&path, &sessions)?;
    Stats::open(dir)?;
    fs::rename(dir, target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn import_is_isolated_and_never_resumes_a_live_operation() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("stable");
        let preview = root.path().join("preview");
        fs::create_dir(&old).unwrap();
        save_json(
            &old.join("config.json"),
            &json!({"lang":"ru","playerName":"Test","wizardDone":true,"gameProfiles":null}),
        )
        .unwrap();
        let mut sessions = serde_json::to_value(Journal::default()).unwrap();
        sessions["matches"] = Value::Null;
        sessions["observations"] = Value::Null;
        sessions["tracking"] = Value::Null;
        sessions["sessions"] = Value::Null;
        save_json(&old.join("sessions.json"), &sessions).unwrap();
        fs::write(old.join("tokens.dpapi"), b"test").unwrap();
        save_json(&old.join("state.json"), &json!({"active":{"id":"a"}})).unwrap();
        assert!(copy_profile(&old, &preview).is_err());
        assert!(!preview.exists());
        save_json(&old.join("state.json"), &json!({"active":null})).unwrap();
        copy_profile(&old, &preview).unwrap();
        assert!(!preview.join("tokens.dpapi").exists());
        assert!(!preview.join("state.json").exists());
        assert_eq!(fs::read(old.join("tokens.dpapi")).unwrap(), b"test");
        let imported = load_json::<Config>(&preview.join("config.json")).unwrap();
        assert_eq!(imported.player_name, "Test");
        assert_eq!(imported.game_profiles.len(), 1);
        assert_eq!(imported.active_game_profile, "default");
        assert!(!imported.wizard_done);
        assert_eq!(
            sessions["token"],
            Journal::open(&preview.join("sessions.json")).unwrap().token
        );
        assert!(copy_profile(&old, &preview).is_err());
    }
}
