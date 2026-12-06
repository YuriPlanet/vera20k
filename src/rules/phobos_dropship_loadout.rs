//! Phobos dropship loadout scenario keys (FS-21's unmerged Phobos PR 2270,
//! <https://github.com/Phobos-developers/Phobos/pull/2270>, at commit
//! `1f10a34`).
//!
//! `ScenarioExt::ExtData::LoadFromINIFile` (`src/Ext/Scenario/Body.cpp`) reads
//! these from the map's `[Basic]`, which the Rules projection sees as a map
//! layer, so a `DropshipLoadout.*` key turns Phobos on
//! (`rules::phobos_switch`). They play only while Phobos does
//! ([`crate::rules::ruleset::RuleSet::phobos`]); the screen and delivery are
//! VERA's own Tiberian Sun port (`sim::dropship_loadout`). Phobos's hook
//! `Dropship_Loadout_Remake` at `0x00683D89` replaces Start_Scenario's call of
//! `Dropship_Screen` and resumes at `0x00683D9C`; its `OpenAtStart` and
//! `StartingDropships` decide whether the screen opens there.
//!
//! The HouseType and SuperWeapon keys, the art, position and sound keys,
//! carriers, fixed and initial units, unused money, remembered cargo, action
//! 900 and drag and drop are not ported yet (docs/en/phobos-dropship-loadout.md).

use crate::rules::ini_parser::IniFile;
use crate::rules::phobos_switch::phobos_read;

/// The `[Basic]` `DropshipLoadout.*` keys this port reads.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DropshipLoadoutRules {
    /// `DropshipLoadout.StartingDropships` (`ReadInteger`, default the
    /// native `StartingDropships`): `None` when absent.
    starting_dropships: Option<i32>,
    /// `DropshipLoadout.Money` (`ReadInteger`, constructor -1): 0 or more is a
    /// separate budget, negative spends the House's money.
    money: i32,
    /// `DropshipLoadout.CostMultiplier` (`ReadDouble`, constructor 1.0,
    /// negative clamped to 0 when the window opens).
    cost_multiplier: f64,
    /// `DropshipLoadout.OpenAtStart` (`ReadBool`, constructor true).
    open_at_start: bool,
}

impl Default for DropshipLoadoutRules {
    fn default() -> Self {
        Self {
            starting_dropships: None,
            money: -1,
            cost_multiplier: 1.0,
            open_at_start: true,
        }
    }
}

impl DropshipLoadoutRules {
    pub fn from_ini(ini: &IniFile) -> Self {
        let defaults = Self::default();
        let Some(basic) = ini.section("Basic") else {
            return defaults;
        };
        Self {
            starting_dropships: phobos_read(|| {
                basic
                    .is_present("DropshipLoadout.StartingDropships")
                    .then(|| basic.read_int("DropshipLoadout.StartingDropships", 0))
            }),
            money: phobos_read(|| basic.read_int("DropshipLoadout.Money", defaults.money)),
            cost_multiplier: phobos_read(|| {
                basic.read_double("DropshipLoadout.CostMultiplier", defaults.cost_multiplier)
            })
            .max(0.0),
            open_at_start: phobos_read(|| {
                basic.read_bool("DropshipLoadout.OpenAtStart", defaults.open_at_start)
            }),
        }
    }

    pub const fn starting_dropships(&self) -> Option<i32> {
        self.starting_dropships
    }

    /// The separate budget, when `DropshipLoadout.Money` is 0 or more.
    pub fn budget(&self) -> Option<i32> {
        (self.money >= 0).then_some(self.money)
    }

    pub const fn cost_multiplier(&self) -> f64 {
        self.cost_multiplier
    }

    pub const fn open_at_start(&self) -> bool {
        self.open_at_start
    }

    pub(crate) fn hash_into<H: std::hash::Hasher>(&self, hasher: &mut H) {
        use std::hash::Hash;
        if *self == Self::default() {
            return;
        }
        b"phobos-dropship-loadout-v1".hash(hasher);
        self.starting_dropships.hash(hasher);
        self.money.hash(hasher);
        self.cost_multiplier.to_bits().hash(hasher);
        self.open_at_start.hash(hasher);
    }
}
