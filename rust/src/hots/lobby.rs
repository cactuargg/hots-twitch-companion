//! BattleLobby roster prefix adapted from HeroesToolChest/Heroes.StormReplayParser
//! (MIT). See testdata/battlelobby/README.md for fixture provenance and limits.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub(super) const MAX_BYTES: usize = 8 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LobbyPlayer {
    pub slot: i64,
    pub slot_type: String,
    pub role: String,
    pub hero: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub team: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub toon_handle: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BattleLobby {
    pub build: i64,
    pub random_seed: u32,
    pub amm_id: u32,
    pub custom: bool,
    pub team_size: String,
    pub players: Vec<LobbyPlayer>,
}

// Within each byte the low bits come first. Successive chunks are combined
// most-significant first, including unaligned integers and FourCC values.
struct Reader<'a> {
    raw: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn skip(&mut self, n: usize) -> Result<()> {
        ensure!(n <= self.raw.len() * 8 - self.pos, "truncated data");
        self.pos += n;
        Ok(())
    }

    fn bits(&mut self, mut n: usize) -> Result<u64> {
        ensure!(
            n <= 64 && n <= self.raw.len() * 8 - self.pos,
            "truncated field"
        );
        let mut value = 0;
        while n > 0 {
            let shift = self.pos % 8;
            let take = n.min(8 - shift);
            let chunk = u64::from(self.raw[self.pos / 8] >> shift);
            value = (value << take) | (chunk & ((1 << take) - 1));
            self.pos += take;
            n -= take;
        }
        Ok(value)
    }

    fn aligned(&mut self, n: usize) -> Result<&'a [u8]> {
        self.skip((8 - self.pos % 8) % 8)?;
        let start = self.pos / 8;
        self.skip(n * 8)?;
        Ok(&self.raw[start..start + n])
    }

    fn blob(&mut self, width: usize, extra: usize) -> Result<&'a [u8]> {
        let n = self.bits(width)? as usize;
        self.aligned(n + extra)
    }

    fn four_cc(&mut self) -> Result<[u8; 4]> {
        Ok((self.bits(32)? as u32).to_be_bytes())
    }

    fn flag(&mut self) -> Result<bool> {
        Ok(self.bits(1)? != 0)
    }

    fn optional(&mut self, n: usize) -> Result<()> {
        if self.flag()? {
            self.skip(n)?;
        }
        Ok(())
    }

    fn skip_items(&mut self, width: usize, stride: usize) -> Result<()> {
        let count = self.bits(width)? as usize;
        self.skip(count * stride)
    }

    fn handles(&mut self) -> Result<()> {
        for _ in 0..self.bits(6)? {
            self.aligned(40)?;
        }
        Ok(())
    }

    fn attributes(&mut self, lobby: &mut BattleLobby, slots: &mut [LobbyPlayer]) -> Result<()> {
        // Key by namespace and ID. Consume each definition exactly once.
        let mut attributes = HashMap::new();
        for _ in 0..self.bits(9)? {
            let key = (self.bits(32)?, self.bits(32)?);
            let mut values = Vec::new();
            for _ in 0..self.bits(12)? {
                values.push(self.four_cc()?);
                for _ in 0..2 {
                    if self.flag()? {
                        self.optional(32)?;
                        self.skip(6 + 16)?;
                    }
                }
                self.optional(6 + 32 + 16 + 16)?;
                self.skip(3)?;
            }
            ensure!(
                attributes.insert(key, values).is_none(),
                "duplicate attribute"
            );
            if self.flag()? {
                self.skip(25)?;
                for _ in 0..self.bits(5)? {
                    self.skip(5 + 32 + 32)?;
                    self.skip_items(12, 32)?;
                }
            }
            self.skip(15 + 32)?;
            self.skip_items(8, 5 + 165 + 15)?;
            self.skip(11 + 1 + 9)?;
        }
        self.skip(30 + 16 + 81)?;
        let count = self.bits(9)? as usize;
        ensure!(count == attributes.len(), "attribute counts differ");
        for _ in 0..count {
            let key = (self.bits(32)?, self.bits(32)?);
            let values = attributes
                .remove(&key)
                .context("unknown or repeated attribute")?;
            let choice = self.bits(8)?;
            let n = match choice {
                0 => 1,
                1 => self.bits(5)? as usize,
                _ => bail!("unsupported attribute choice"),
            };
            ensure!(n <= slots.len(), "too many slots");
            for slot in &mut slots[..n] {
                let index = self.bits(11)? as usize;
                self.skip(1)?;
                let raw = values.get(index).context("invalid attribute index")?;
                let text = String::from_utf8_lossy(raw);
                let value = text.trim_matches('\0');
                match (choice, key.1) {
                    (0, 2001) => lobby.team_size = value.to_owned(),
                    (0, 3009) => lobby.custom = value == "Priv",
                    (1, 500) => slot.slot_type = value.to_owned(),
                    (1, 3007) => slot.role = value.to_owned(),
                    (1, 4002) => slot.hero = value.to_owned(),
                    // Slots are not team positions, especially in custom matches.
                    (1, 2007) => slot.team = value.to_owned(),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn mods_and_collection(&mut self) -> Result<()> {
        self.handles()?;
        for _ in 0..self.bits(5)? {
            self.skip(32)?;
            self.handles()?;
        }
        self.skip(128)?;
        self.skip_items(5, 32 + 32 + 4)?;
        for _ in 0..self.bits(7)? {
            self.skip(64 + 16 + 16 + 24 + 7 + 15 + 2 + 74)?;
            self.handles()?;
            self.skip(1 + 8 + 32 + 32)?;
            self.blob(7, 2)?;
            self.skip(8 + 32 + 32 + 64)?;
            self.optional(32)?;
            self.optional(23)?;
            self.skip(1)?;
            self.optional(32)?;
            self.skip(3 + 30 + 3 + 16 + 8 + 8 + 34)?;
            self.optional(54)?;
            self.skip(1 + 5 + 5 + 5)?;
            self.skip(64 + 32 + 1 + 21 + 32 + 28 + 36)?;
            if self.flag()? {
                self.skip(11)?;
                self.skip_items(4, 6 + 32 + 16 + 16 + 23)?;
                self.skip(4)?;
                match self.bits(4)? {
                    0..=4 => {}
                    5 => self.skip(40 + 16 + 79 + 160 + 105)?,
                    _ => bail!("unsupported mod choice"),
                }
                self.skip_items(7, 23)?;
                self.skip(11)?;
                self.optional(38 + 16 + 16)?;
                self.skip(1)?;
                self.skip_items(5, 32)?;
                self.skip(23)?;
            }
            self.skip_items(6, 64)?;
            self.skip(32)?;
        }
        self.handles()?;
        let n = self.bits(16)? as usize;
        if n > 0 {
            self.aligned(n * 8)?;
        }
        ensure!(self.bits(32)? as usize == n, "collection counts differ");
        self.aligned(n * 32)?;
        self.skip_items(8, 32) // disabled heroes
    }

    fn shortcut(&mut self) -> Result<()> {
        ensure!(self.four_cc()? == *b"Hero", "invalid shortcut program");
        self.skip(32)?;
        self.blob(7, 2)?;
        Ok(())
    }

    fn clients(&mut self, lobby: &mut BattleLobby, slots: &mut [LobbyPlayer]) -> Result<()> {
        let n = self.bits(5)?;
        ensure!((1..=16).contains(&n), "invalid client count");
        let mut handles = HashSet::new();
        for _ in 0..n {
            self.skip(32)?;
            let slot = slots
                .get_mut(self.bits(5)? as usize)
                .context("invalid client slot")?;
            ensure!(slot.toon_handle.is_empty(), "repeated client slot");
            let region = self.bits(8)?;
            ensure!(self.four_cc()? == *b"Hero", "unsupported toon program");
            let realm = self.bits(32)?;
            let id = self.bits(64)?;
            ensure!(handles.insert((region, realm, id)), "duplicate toon");
            slot.toon_handle = format!("{region}-Hero-{realm}-{id}");
            self.skip(8)?;
            self.shortcut()?;
            self.skip(1 + 2)?;
            if self.flag()? {
                self.skip(2 + 8)?;
                self.shortcut()?;
                self.skip(1)?;
            }
            self.skip(198)?;
            self.optional(64)?;
            self.skip(4)?;
            let build = self.bits(32)? as i64;
            ensure!(
                matches!(build, 89566 | 89754 | 90670 | 93640 | 98348)
                    && (lobby.build == 0 || lobby.build == build),
                "unsupported or inconsistent build {build}"
            );
            lobby.build = build;
            if !self.flag()? {
                self.skip_items(12, 1)?;
                self.skip(1)?;
            }
            self.skip(4)?;
            self.optional(64)?;
            if self.flag()? {
                let tag = self.blob(7, 0)?;
                ensure!(tag.is_empty() || tag.contains(&b'#'), "invalid battletag");
            }
            self.skip(32 + 1)?;
        }
        Ok(())
    }

    fn roster(&mut self) -> Result<BattleLobby> {
        let mut lobby = BattleLobby::default();
        let mut slots: [LobbyPlayer; 16] = std::array::from_fn(|i| LobbyPlayer {
            slot: i as i64,
            ..Default::default()
        });
        for _ in 0..self.bits(6)? {
            self.blob(10, 0)?;
        }
        self.handles()?;
        self.attributes(&mut lobby, &mut slots)?;
        self.mods_and_collection()?;
        lobby.random_seed = self.bits(32)? as u32;
        self.skip(32)?;
        self.clients(&mut lobby, &mut slots)?;
        self.skip(64)?;
        if self.flag()? {
            self.skip(8 + 32 + 32)?;
            lobby.amm_id = self.bits(32)? as u32;
            self.skip(32)?;
        } else {
            self.skip(16)?;
        }

        for player in slots {
            if player.slot_type == "Humn" {
                ensure!(!player.toon_handle.is_empty(), "human slot has no identity");
            }
            if matches!(player.slot_type.as_str(), "Humn" | "Comp") {
                lobby.players.push(player);
            }
        }
        ensure!(!lobby.players.is_empty(), "no occupied slots");
        Ok(lobby)
    }
}

/// Ignore opaque cosmetics after the roster. A successful parse does not
/// certify any later sections or imply the file has finished being written.
pub fn parse_lobby(raw: &[u8]) -> Result<BattleLobby> {
    ensure!(
        (1..=MAX_BYTES).contains(&raw.len()),
        "invalid BattleLobby size"
    );
    let mut reader = Reader { raw, pos: 0 };
    reader
        .roster()
        .map_err(|error| anyhow::anyhow!("BattleLobby at bit {}: {error}", reader.pos))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_order() {
        let mut r = Reader {
            raw: b"\x08\x02abHero",
            pos: 0,
        };
        assert_eq!(r.bits(6).unwrap(), 8);
        assert_eq!(r.blob(10, 0).unwrap(), b"ab");
        assert_eq!(r.four_cc().unwrap(), *b"Hero");
        assert!(r.bits(1).is_err());
    }
}
