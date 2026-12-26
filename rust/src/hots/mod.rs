//! Read-only HotS files. Keep the game parser independent of HTTP, Twitch and
//! the persistent application state. All timestamps at this boundary are Unix ms.
mod correlation;
mod details;
mod discovery;
mod heroes;
mod lobby;
mod mpq;

pub use correlation::{bind, correlate, participant_toons, MatchBinding};
pub use details::{find_outcome, parse_details, Player, Replay};
pub use discovery::{
    capture, find_lobby, inventory, parse_stable, read_stable_archive,
    replay_roots, replays_after, ReplayFile, Snapshot,
};
pub use heroes::{hero_matches, hero_name};
pub(crate) use heroes::{hero_key, hero_search_names};
pub use lobby::{parse_lobby, BattleLobby, LobbyPlayer};
pub use mpq::read_mpq_member;

pub fn content_sha(raw: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(raw))
}

#[cfg(test)]
use discovery::parse_replay;
#[cfg(test)]
mod tests;
