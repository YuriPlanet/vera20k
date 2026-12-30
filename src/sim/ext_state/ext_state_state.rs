//! State that `ext_state` owns.

use std::hash::Hash;
use vera20k_wasm_ext_abi::Limits;

/// Where a module came from (RFC section 2); mod modules run first (base
/// [`Self::Mod`], then stacked [`Self::ModLayer`] layers), then the map's,
/// then the bots in seat order.
///
/// [`Self::ModLayer`] sits last in declaration order so existing binary save
/// discriminants (`Mod = 0`, `Map = 1`, `Bot = 2`) never shift; [`Ord`] orders
/// it strictly between [`Self::Mod`] and [`Self::Map`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ModuleSource {
    Mod,
    Map,
    /// The bot module on computer seat `n` (the launch seat's
    /// `raw_slot_index`), RFC 0001 6j: it plays that seat's house only.
    Bot(u8),
    /// Additional mod `rules.wasm` layer when mods are mixed (`1..32`), ordered
    /// strictly between [`Self::Mod`] (layer 0) and [`Self::Map`].
    ModLayer(u8),
}

impl ModuleSource {
    #[inline]
    const fn ord_key(self) -> (u8, u8) {
        match self {
            Self::Mod => (0, 0),
            Self::ModLayer(layer) => (1, layer),
            Self::Map => (2, 0),
            Self::Bot(seat) => (3, seat),
        }
    }
}

impl PartialOrd for ModuleSource {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ModuleSource {
    #[inline]
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.ord_key().cmp(&other.ord_key())
    }
}

impl ModuleSource {
    /// Whether this source is the base mod module or a stacked Multi-Mod layer.
    #[inline]
    pub const fn is_mod(self) -> bool {
        matches!(self, Self::Mod | Self::ModLayer(_))
    }

    /// The sandbox limits of a module from this source.
    #[inline]
    pub const fn limits(self) -> Limits {
        match self {
            Self::Mod | Self::ModLayer(_) => Limits::MOD,
            Self::Map => Limits::MAP,
            Self::Bot(_) => Limits::BOT,
        }
    }

    /// Whether it is a seat's bot module.
    #[inline]
    pub const fn is_bot(self) -> bool {
        matches!(self, Self::Bot(_))
    }

    /// The source in random-stream seeds and checksum tags: mod 0 and map 1 as
    /// before bots existed, the bot on seat `n` 2 + `n`, and stacked mod layers
    /// `0x1080 + k` (non-overlapping both as `u64` past `Bot(255) = 257` and
    /// when truncated `as u8` into `0x80..0x9F`, disjoint from `0`, `1`, and
    /// `Bot(0..=120)`).
    #[inline]
    pub const fn tag(self) -> u64 {
        match self {
            Self::Mod => 0,
            Self::ModLayer(layer) => 0x1080 + layer as u64,
            Self::Map => 1,
            Self::Bot(seat) => 2 + seat as u64,
        }
    }

    /// The client modules' source (RFC 10); a bot has none.
    #[inline]
    pub const fn client_source(self) -> Option<vera20k_wasm_ext_abi::Source> {
        match self {
            Self::Mod | Self::ModLayer(_) => Some(vera20k_wasm_ext_abi::Source::Mod),
            Self::Map => Some(vera20k_wasm_ext_abi::Source::Map),
            Self::Bot(_) => None,
        }
    }
}
