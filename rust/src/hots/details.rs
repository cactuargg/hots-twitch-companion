//! Blizzard versioned replay.details. Byte strings borrow the bounded member,
//! keeping pictures and other unneeded fields out of the replay model.
use super::mpq::MAX_REPLAY;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Player {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hero: String,
    pub toon_handle: String,
    pub result: String,
    pub result_code: i64,
    pub team: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Replay {
    pub map: String,
    pub players: Vec<Player>,
    pub recorded_at: i64,
}

enum Value<'a> {
    Array(Vec<Value<'a>>),
    Object(BTreeMap<i64, Value<'a>>),
    Bytes(&'a [u8]),
    Integer(i64),
    Empty,
}

impl<'a> Value<'a> {
    fn field(&self, key: i64) -> &Self {
        if let Self::Object(object) = self {
            if let Some(value) = object.get(&key) {
                return value;
            }
        }
        &Self::Empty
    }

    fn number(&self) -> Option<i64> {
        match self {
            Self::Integer(n) => Some(*n),
            _ => None,
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
            _ => String::new(),
        }
    }
}

struct Reader<'a> {
    raw: &'a [u8],
    count: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        ensure!(n <= self.raw.len(), "truncated replay.details");
        let (head, tail) = self.raw.split_at(n);
        self.raw = tail;
        Ok(head)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    fn vint(&mut self) -> Result<i64> {
        let mut b = self.byte()?;
        let negative = b & 1 != 0;
        let mut v = i64::from((b >> 1) & 0x3f);
        let mut shift = 6;
        while b & 0x80 != 0 {
            ensure!(shift <= 60, "versioned integer overflow");
            b = self.byte()?;
            v |= i64::from(b & 0x7f) << shift;
            shift += 7;
        }
        Ok(if negative { -v } else { v })
    }

    fn length(&mut self, max: usize) -> Result<usize> {
        let n = usize::try_from(self.vint()?)?;
        ensure!(n <= max, "versioned length exceeds limit");
        Ok(n)
    }

    fn read(&mut self, depth: usize) -> Result<Value<'a>> {
        self.count += 1;
        ensure!(
            depth <= 48 && self.count <= 50_000,
            "versioned structure too large"
        );
        Ok(match self.byte()? {
            0 => {
                let mut values = Vec::new();
                for _ in 0..self.length(10_000)? {
                    values.push(self.read(depth + 1)?);
                }
                Value::Array(values)
            }
            1 => {
                let n = self.length(MAX_REPLAY * 8)?;
                Value::Bytes(self.bytes(n.div_ceil(8))?)
            }
            2 => {
                let n = self.length(MAX_REPLAY)?;
                Value::Bytes(self.bytes(n)?)
            }
            3 => {
                // Consume an unknown choice, never infer a player's identity from it.
                self.vint()?;
                self.read(depth + 1)?;
                Value::Empty
            }
            4 => {
                if self.byte()? == 0 {
                    Value::Empty
                } else {
                    self.read(depth + 1)?
                }
            }
            5 => {
                let mut fields = BTreeMap::new();
                for _ in 0..self.length(10_000)? {
                    let tag = self.vint()?;
                    ensure!((0..=100_000).contains(&tag), "invalid versioned tag");
                    let value = self.read(depth + 1)?;
                    ensure!(
                        fields.insert(tag, value).is_none(),
                        "duplicate versioned tag"
                    );
                }
                Value::Object(fields)
            }
            6 => {
                self.byte()?;
                Value::Empty
            }
            7 => Value::Bytes(self.bytes(4)?),
            8 => Value::Bytes(self.bytes(8)?),
            9 => Value::Integer(self.vint()?),
            kind => bail!("unknown replay.details type {kind}"),
        })
    }
}

pub fn parse_details(raw: &[u8]) -> Result<Replay> {
    ensure!(raw.len() <= MAX_REPLAY, "replay.details too large");
    let root = Reader { raw, count: 0 }.read(0)?;
    let Value::Array(rows) = root.field(0) else {
        bail!("missing replay player list");
    };
    ensure!(
        !rows.is_empty() && rows.len() <= 16,
        "invalid replay player count"
    );
    // Blizzard m_timeUTC is Windows FILETIME in 100 ns units.
    const EPOCH: i64 = 116_444_736_000_000_000;
    let recorded_at = root
        .field(5)
        .number()
        .filter(|n| *n > EPOCH)
        .map_or(0, |ticks| (ticks - EPOCH) / 10_000);
    let mut players = Vec::with_capacity(rows.len());
    for row in rows {
        ensure!(matches!(row, Value::Object(_)), "malformed replay player");
        let toon = row.field(1);
        let toon_handle = if matches!(toon, Value::Object(fields) if !fields.is_empty()) {
            format!(
                "{}-{}-{}-{}",
                toon.field(0).number().unwrap_or_default(),
                toon.field(1).text(),
                toon.field(2).number().unwrap_or_default(),
                toon.field(4).number().unwrap_or_default()
            )
        } else {
            String::new()
        };
        let result_code = row.field(8).number().unwrap_or_default();
        let result = match result_code {
            1 => "win",
            2 => "loss",
            _ => "unknown",
        };
        players.push(Player {
            name: row.field(0).text(),
            // In ARAM the pre-match attribute may differ from the played hero.
            hero: row.field(10).text(),
            toon_handle,
            result: result.to_owned(),
            result_code,
            // A missing team must never silently become team zero.
            team: row.field(5).number().unwrap_or(-1),
        });
    }
    Ok(Replay {
        map: root.field(1).text(),
        players,
        recorded_at,
    })
}

/// Nicknames are permitted only for read-only inspection. The automatic
/// correlation gate separately requires the frozen numeric ToonHandle.
pub fn find_outcome(replay: &Replay, name: &str, toon: &str) -> Result<Player> {
    let name = name.trim().to_lowercase();
    let mut matches = replay.players.iter().filter(|p| {
        if toon.is_empty() {
            !name.is_empty() && p.name.to_lowercase() == name
        } else {
            p.toon_handle.eq_ignore_ascii_case(toon)
        }
    });
    let selected = matches.next().context("player missing from this replay")?;
    ensure!(matches.next().is_none(), "multiple replay players match");
    ensure!(
        matches!(selected.result.as_str(), "win" | "loss"),
        "unknown outcome"
    );
    Ok(selected.clone())
}
