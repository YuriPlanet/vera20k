//! State that `bomb` owns.

use crate::rules::ares_weapon::AresIvanBomb;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use std::hash::{Hash, Hasher};

// Keep the whole byte-indexed roster inline when cloning the display frame.
// Maps can register additional houses beyond the playable source slots.
type ExtraSight = SmallVec<[u64; 3]>;

fn read_extra_sight<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<ExtraSight, D::Error> {
    // Vec limits its initial allocation for an untrusted sequence length.
    Vec::<u64>::deserialize(reader).map(ExtraSight::from_vec)
}

/// One armed bomb (`BombClass`), held by its carrier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bomb {
    /// `+0x24`: the Infantry that planted it, until its pointer expires.
    planter: Option<u64>,
    /// `+0x28`: the planter's house at the attach.
    planter_house: InternedId,
    /// `+0x34`: the attach frame.
    start_frame: i32,
    /// `+0x38`: `start_frame + IvanTimedDelay`.
    end_frame: i32,
    /// `+0x50`: `BombClass`'s constructor (`0x0043860F`) and the inlined
    /// constructor in `BombListClass::Attach` (`0x00438EFD`) copy the current
    /// Rules `BombTickingSound`. `BombClass::Load @ 0x00438B40` retains it.
    #[serde(default)]
    ticking_sound: Option<String>,
    /// The houses whose player sees it, bit `n` for
    /// `Houses::order()[n]`: native's per-client BombVisible
    /// (the carrier's `+0x68`) for every house at once. Written only by
    /// `bomb_list_update`; saved like `+0x68`, but not hashed.
    #[serde(default)]
    seen_by: u64,
    /// Further words in house registration order, starting with house 64.
    /// Omit trailing zeros in saves.
    #[serde(default, deserialize_with = "read_extra_sight")]
    seen_by_extra: ExtraSight,
    /// Ares `WeaponTypeExt::BombExt`: the weapon whose `PlantBomb`
    /// (10055AE0) planted it, whose `IvanBomb.*` settings every bomb hook
    /// reads. Saved like the extension map; native's CRC omits it. `None`
    /// in a game not read the Ares way.
    #[serde(default)]
    weapon: Option<InternedId>,
    /// `+0x30`, the kind: a death bomb (1) has no fuse (`IsTimerExpired`)
    /// and shows the clock's last frame. Only Ares PlantBomb writes it;
    /// `BombClass::CRC` omits it.
    #[serde(default)]
    death_bomb: bool,
}

impl Hash for Bomb {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // `BombClass::CRC @ 0x00438A90` omits the retained sound. `seen_by`
        // is presentation on its own cadence, which a load restarts.
        self.planter.hash(state);
        self.planter_house.hash(state);
        self.start_frame.hash(state);
        self.end_frame.hash(state);
    }
}

impl Bomb {
    /// Attach438E70: `planter` of `planter_house` plants a bomb at
    /// `start_frame` that goes off at `end_frame`; no house has seen it yet.
    pub fn planted(
        planter: u64,
        planter_house: InternedId,
        start_frame: i32,
        end_frame: i32,
        ticking_sound: Option<String>,
        weapon: Option<InternedId>,
        death_bomb: bool,
    ) -> Self {
        Self {
            planter: Some(planter),
            planter_house,
            start_frame,
            end_frame,
            ticking_sound,
            seen_by: 0,
            seen_by_extra: ExtraSight::new(),
            weapon,
            death_bomb,
        }
    }

    /// `death_bomb`.
    pub fn death_bomb(&self) -> bool {
        self.death_bomb
    }

    /// `ticking_sound`.
    pub fn ticking_sound(&self) -> &Option<String> {
        &self.ticking_sound
    }

    /// `end_frame`.
    pub fn end_frame(&self) -> i32 {
        self.end_frame
    }

    /// `start_frame`.
    pub fn start_frame(&self) -> i32 {
        self.start_frame
    }

    /// `planter_house`.
    pub fn planter_house(&self) -> InternedId {
        self.planter_house
    }

    /// The original mask for the first 64 registered houses.
    pub fn seen_by(&self) -> u64 {
        self.seen_by
    }

    /// Set the original mask while preserving sight for later houses.
    pub fn note_seen_by(&mut self, seen_by: u64) {
        self.seen_by = seen_by;
    }

    /// The last sight refresh for a block of 64 registered houses.
    pub fn visibility_word(&self, word: usize) -> u64 {
        match word {
            0 => self.seen_by(),
            n => self.seen_by_extra.get(n - 1).copied().unwrap_or(0),
        }
    }

    /// Replace all sight bits together, reporting whether any changed.
    pub fn refresh_visibility(&mut self, words: &[u64]) -> bool {
        let (&first, extra) = words.split_first().unwrap_or((&0, &[]));
        let used = extra
            .iter()
            .rposition(|&word| word != 0)
            .map_or(0, |i| i + 1);
        let extra = &extra[..used];
        if self.seen_by == first && self.seen_by_extra.as_slice() == extra {
            return false;
        }
        self.note_seen_by(first);
        self.seen_by_extra.clear();
        self.seen_by_extra.extend_from_slice(extra);
        true
    }

    /// The planter's pointer expired.
    pub fn forget_planter(&mut self) {
        self.planter = None;
    }

    /// A stock timed bomb with no Ares weapon, for snapshot fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        planter: Option<u64>,
        planter_house: InternedId,
        start_frame: i32,
        end_frame: i32,
    ) -> Self {
        Self {
            planter,
            planter_house,
            start_frame,
            end_frame,
            ticking_sound: None,
            seen_by: 0,
            seen_by_extra: ExtraSight::new(),
            weapon: None,
            death_bomb: false,
        }
    }

    /// `+0x24`: the planter, until its pointer expires.
    pub fn planter(&self) -> Option<u64> {
        self.planter
    }

    /// `+0x28`: the planter's house at the attach.
    pub fn house(&self) -> InternedId {
        self.planter_house
    }

    /// `BombClass::GetType @ 0x004389F0`, the kind `+0x30`: a death bomb (1).
    /// Only Ares PlantBomb sets it, so it is false in every other game
    /// without asking the Rules.
    pub fn is_death_bomb(&self) -> bool {
        self.death_bomb
    }

    /// `BombClass::IsTimerExpired @ 0x00438A70`: a timed bomb (kind 0)
    /// once `Frame > end`; a death bomb never.
    pub fn expired(&self, frame: i32) -> bool {
        // Only Ares PlantBomb sets `death_bomb`, so this runs in every game.
        if self.death_bomb {
            return false;
        }
        frame > self.end_frame
    }

    /// The planting weapon's Ares `IvanBomb.*` settings, or the
    /// constructor's for a bomb without one.
    pub fn ares_settings<'r>(
        &self,
        interner: &StringInterner,
        rules: &'r RuleSet,
    ) -> &'r AresIvanBomb {
        ivan_bomb_settings(interner, self.weapon, rules)
    }

    /// `BombClass::GetClockFrame @ 0x00438A00`: the clock art's frame, the
    /// hand (`2 * elapsed / (IvanTimedDelay / 6)`) plus the blink in its global
    /// phase, at most 11. `None` where native divides by zero.
    pub fn clock_frame(&self, frame: i32, delay: i32, flicker_rate: i32) -> Option<i32> {
        let hand = frame
            .wrapping_sub(self.start_frame)
            .checked_div(delay / 6)?
            .wrapping_mul(2);
        let blink = frame.checked_rem(flicker_rate.wrapping_mul(2))? >= flicker_rate;
        Some((hand + i32::from(blink)).min(11))
    }
}

/// The Ares `IvanBomb.*` settings of `weapon`, or the constructor's
/// (`WeaponTypeExt::BombExt` of a bomb no weapon planted).
pub fn ivan_bomb_settings<'r>(
    interner: &StringInterner,
    weapon: Option<InternedId>,
    rules: &'r RuleSet,
) -> &'r AresIvanBomb {
    static CONSTRUCTED: AresIvanBomb = AresIvanBomb::CONSTRUCTED;
    weapon
        .and_then(|weapon| interner.weapon_type(weapon, rules))
        .map_or(&CONSTRUCTED, |weapon| &weapon.ares_ivan_bomb)
}

#[cfg(any(test, feature = "test-support"))]
impl Bomb {
    /// Install a fixture's planter.
    pub fn set_planter_for_test(&mut self, planter: Option<u64>) {
        self.planter = planter;
    }

    /// Install a fixture's planting house.
    pub fn set_planter_house_for_test(&mut self, house: InternedId) {
        self.planter_house = house;
    }

    /// Install a fixture's ticking sound.
    pub fn set_ticking_sound_for_test(&mut self, sound: Option<String>) {
        self.ticking_sound = sound;
    }

    /// Install a fixture's death-bomb flag.
    pub fn set_death_bomb_for_test(&mut self, death_bomb: bool) {
        self.death_bomb = death_bomb;
    }
}
