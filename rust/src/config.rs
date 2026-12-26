use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameProfile {
    id: String,
    name: String,
    player_name: String,
    player_toon_handle: String,
    replay_root: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    #[serde(default, deserialize_with = "profiles_or_empty")]
    pub game_profiles: Vec<GameProfile>,
    pub active_game_profile: String,
    pub disable_update_checks: bool,
    pub client_id: String,
    pub player_name: String,
    pub player_toon_handle: String,
    pub replay_root: String,
    pub real_mode: bool,
    pub lang: String,
    pub prediction_window_min: i64,
    pub wizard_done: bool,
    pub prediction_title: String,
    pub prediction_win: String,
    pub prediction_loss: String,
}

// Older Go profiles can omit a nil slice or encode it as JSON null.
fn profiles_or_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<GameProfile>, D::Error> {
    Ok(Option::<Vec<GameProfile>>::deserialize(d)?.unwrap_or_default())
}

impl Config {
    pub fn client(&self) -> &str {
        if self.client_id.is_empty() {
            option_env!("TWITCH_CLIENT_ID").unwrap_or("").trim()
        } else {
            &self.client_id
        }
    }

    pub fn player(&self) -> String {
        if !self.player_toon_handle.is_empty() {
            self.player_toon_handle.to_lowercase()
        } else if !self.player_name.is_empty() {
            format!("name:{}", self.player_name.to_lowercase())
        } else {
            String::new()
        }
    }

    pub fn same_player(&self, other: &Self) -> bool {
        self.active_game_profile == other.active_game_profile
            && self.player_name == other.player_name
            && self.player_toon_handle == other.player_toon_handle
            && self.replay_root == other.replay_root
    }

    pub fn text<'a>(&self, en: &'a str, ru: &'a str) -> &'a str {
        if self.lang == "ru" {
            ru
        } else {
            en
        }
    }

    pub fn titles(&self) -> (&str, &str, &str) {
        let title = if self.prediction_title.is_empty() {
            self.text("HotS win?", "Победа в HotS?")
        } else {
            &self.prediction_title
        };
        let win = if self.prediction_win.is_empty() {
            self.text("Win", "Победа")
        } else {
            &self.prediction_win
        };
        let loss = if self.prediction_loss.is_empty() {
            self.text("Loss", "Поражение")
        } else {
            &self.prediction_loss
        };
        (title, win, loss)
    }

    pub fn normalized(mut self) -> Result<Self> {
        self.real_mode = true;
        if self.lang.is_empty() {
            self.lang = "en".into();
        }
        ensure!(
            matches!(self.lang.as_str(), "en" | "ru"),
            "Unsupported language"
        );
        if self.prediction_window_min == 0 {
            self.prediction_window_min = 2;
        }
        ensure!(
            (1..=30).contains(&self.prediction_window_min),
            "Invalid prediction window"
        );
        for (field, limit) in [
            (&mut self.client_id, 160),
            (&mut self.player_name, 160),
            (&mut self.player_toon_handle, 240),
            (&mut self.replay_root, 1000),
        ] {
            *field = field.trim().into();
            ensure!(
                field.len() <= limit && !field.chars().any(char::is_control),
                "Invalid profile field"
            );
        }
        for (field, limit) in [
            (&mut self.prediction_title, 45),
            (&mut self.prediction_win, 25),
            (&mut self.prediction_loss, 25),
        ] {
            *field = field.trim().into();
            ensure!(field.chars().count() <= limit, "Prediction text too long");
        }
        let (_, win, loss) = self.titles();
        ensure!(
            win.to_lowercase() != loss.to_lowercase(),
            "Outcome names must differ"
        );
        if self.game_profiles.is_empty() {
            ensure!(self.active_game_profile.is_empty(), "Missing game profile");
            if self.player().is_empty() {
                return Ok(self);
            }
            self.active_game_profile = "default".into();
            self.game_profiles.push(GameProfile {
                id: self.active_game_profile.clone(),
                name: if self.player_name.is_empty() {
                    "HotS".into()
                } else {
                    self.player_name.clone()
                },
                ..Default::default()
            });
        }
        ensure!(self.game_profiles.len() <= 8, "Maximum 8 profiles");
        let (mut ids, mut names) = (HashSet::new(), HashSet::new());
        for p in &mut self.game_profiles {
            p.name = p.name.trim().into();
            ensure!(
                (1..=64).contains(&p.id.len())
                    && p.id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                    && ids.insert(p.id.clone())
                    && names.insert(p.name.to_lowercase())
                    && (1..=160).contains(&p.name.len())
                    && !p.name.chars().any(char::is_control),
                "Profile IDs and names must be unique and valid"
            );
            if p.id == self.active_game_profile {
                p.player_name = self.player_name.clone();
                p.player_toon_handle = self.player_toon_handle.clone();
                p.replay_root = self.replay_root.clone();
            }
            ensure!(
                p.player_name.len() <= 160
                    && p.player_toon_handle.len() <= 240
                    && p.replay_root.len() <= 1000,
                "Invalid profile length"
            );
        }
        ensure!(
            ids.contains(&self.active_game_profile),
            "Missing active profile"
        );
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_profile_and_defaults() {
        let c = Config {
            player_name: " Игрок  ".into(),
            lang: "ru".into(),
            ..Default::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(c.player(), "name:игрок");
        assert_eq!(c.game_profiles[0].player_name, "Игрок");
        assert_eq!(c.prediction_window_min, 2);
        assert!(c.real_mode);
        assert!(Config {
            prediction_loss: "ПОБЕДА".into(),
            ..c
        }
        .normalized()
        .is_err());
    }
    #[test]
    fn rejects_dangling_and_duplicate_profiles() {
        let mut c = Config {
            active_game_profile: "a".into(),
            ..Default::default()
        };
        assert!(c.clone().normalized().is_err());
        let p = GameProfile {
            id: "a".into(),
            name: "one".into(),
            ..Default::default()
        };
        c.game_profiles = vec![p.clone(), p];
        assert!(c.normalized().is_err());
    }
}
