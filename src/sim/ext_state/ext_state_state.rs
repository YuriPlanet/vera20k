//! State that `ext_state` owns.

use std::hash::Hash;
use vera20k_wasm_ext_abi::Limits;

/// Where a module came from (RFC section 2); mod modules run first, then
/// the map's, then the bots in seat order.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ModuleSource {
    Mod,
    Map,
    /// The bot module on computer seat `n` (the launch seat's
    /// `raw_slot_index`), RFC 0001 6j: it plays that seat's house only.
    Bot(u8),
}

impl ModuleSource {
    /// The sandbox limits of a module from this source.
    #[inline]
    pub const fn limits(self) -> Limits {
        match self {
            Self::Mod => Limits::MOD,
            Self::Map => Limits::MAP,
            Self::Bot(_) => Limits::BOT,
        }
    }

    /// Whether it is a seat's bot module.
    #[inline]
    pub const fn is_bot(self) -> bool {
        matches!(self, Self::Bot(_))
    }

    /// The source in random-stream seeds: mod 0 and map 1 as before bots
    /// existed, the bot on seat `n` 2 + `n`.
    #[inline]
    pub const fn tag(self) -> u64 {
        match self {
            Self::Mod => 0,
            Self::Map => 1,
            Self::Bot(seat) => 2 + seat as u64,
        }
    }

    /// The client modules' source (RFC 10); a bot has none.
    #[inline]
    pub const fn client_source(self) -> Option<vera20k_wasm_ext_abi::Source> {
        match self {
            Self::Mod => Some(vera20k_wasm_ext_abi::Source::Mod),
            Self::Map => Some(vera20k_wasm_ext_abi::Source::Map),
            Self::Bot(_) => None,
        }
    }
}
