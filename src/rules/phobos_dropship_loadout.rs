//! Phobos dropship loadout keys (FS-21's unmerged Phobos PR 2270,
//! <https://github.com/Phobos-developers/Phobos/pull/2270>, at commit
//! `1f10a34`).
//!
//! `ScenarioExt::ExtData::LoadFromINIFile` (`src/Ext/Scenario/Body.cpp`) reads
//! the `[Basic]` keys from the map, which the Rules projection sees as a map
//! layer, and `HouseTypeExt::ExtData::LoadFromINIFile`
//! (`src/Ext/HouseType/Body.cpp`) reads the same names from each country's
//! section, overriding `[Basic]` for that country's player (the
//! `pHouseTypeExt->... .Get(ScenarioExt::Global()->...)` reads in
//! `src/Misc/Hooks.DropshipLoadout.cpp`). Each is a Phobos read, so a
//! `DropshipLoadout.*` key turns Phobos on (`rules::phobos_switch`), and they
//! play only while Phobos does
//! ([`crate::rules::ruleset::RuleSet::phobos_dropship_loadout`]). The screen and
//! delivery are VERA's own Tiberian Sun port (`sim::dropship_loadout`).
//! Phobos's hook `Dropship_Loadout_Remake` at `0x00683D89` replaces
//! Start_Scenario's call of `Dropship_Screen` and resumes at `0x00683D9C`; its
//! `OpenAtStart` and `StartingDropships` decide whether the screen opens.
//!
//! VERA reads the same settings under plain names that leave Phobos off
//! (`DropshipCount`, `DropshipMoney`, `DropshipCostMultiplier`,
//! `DropshipOpenAtStart`, `DropshipAddUnusedMoney`) from `[General]` of the
//! rules, mode INI and map, and from a country's section. A VERA name beats
//! its Phobos alias at the same level, and a country beats `[General]`
//! (docs/en/dropship-loadout.md, "VERA keys").
//!
//! Paused until PR 2270 merges: the SuperWeapon keys, the per-ship lists
//! (fixed and initial units, `AllowableUnitsN`), carriers, art, position,
//! palette, theme, EVA and sound keys (docs/en/phobos-dropship-loadout.md).

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::phobos_switch::phobos_read;

const STARTING_DROPSHIPS: &str = "DropshipLoadout.StartingDropships";
const MONEY: &str = "DropshipLoadout.Money";
const COST_MULTIPLIER: &str = "DropshipLoadout.CostMultiplier";
const OPEN_AT_START: &str = "DropshipLoadout.OpenAtStart";
const ADD_UNUSED_MONEY: &str = "DropshipLoadout.AddUnusedMoneyToPlayer";

/// The VERA names of the same five keys, in that order.
const VERA_KEYS: [&str; 5] = [
    "DropshipCount",
    "DropshipMoney",
    "DropshipCostMultiplier",
    "DropshipOpenAtStart",
    "DropshipAddUnusedMoney",
];

/// One layer's values: `[Basic]`, or a country's overrides. `None` is an
/// absent key, which leaves the layer below (Phobos's nullable reads).
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DropshipLoadoutLayer {
    /// `StartingDropships` (`ReadInteger`; `[Basic]` defaults to the native
    /// `StartingDropships`).
    pub starting_dropships: Option<i32>,
    /// `Money` (`ReadInteger`, constructor -1): 0 or more is a separate
    /// budget, negative spends the House's money.
    pub money: Option<i32>,
    /// `CostMultiplier` (`ReadDouble`, constructor 1.0; negative counts as 0
    /// when the window opens).
    pub cost_multiplier: Option<f64>,
    /// `OpenAtStart` (`ReadBool`, constructor true).
    pub open_at_start: Option<bool>,
    /// `AddUnusedMoneyToPlayer` (`ReadBool`, constructor false): the unspent
    /// separate budget goes to the House when the loadout is accepted.
    pub add_unused_money_to_player: Option<bool>,
}

impl DropshipLoadoutLayer {
    fn read(section: &IniSection) -> Self {
        let present = |key: &str| section.is_present(key);
        Self {
            starting_dropships: phobos_read(|| {
                present(STARTING_DROPSHIPS).then(|| section.read_int(STARTING_DROPSHIPS, 0))
            }),
            money: phobos_read(|| present(MONEY).then(|| section.read_int(MONEY, -1))),
            cost_multiplier: phobos_read(|| {
                present(COST_MULTIPLIER).then(|| section.read_double(COST_MULTIPLIER, 1.0))
            }),
            open_at_start: phobos_read(|| {
                present(OPEN_AT_START).then(|| section.read_bool(OPEN_AT_START, true))
            }),
            add_unused_money_to_player: phobos_read(|| {
                present(ADD_UNUSED_MONEY).then(|| section.read_bool(ADD_UNUSED_MONEY, false))
            }),
        }
    }

    /// The VERA names in `section`: plain reads, so Phobos stays off.
    fn read_vera(section: &IniSection) -> Self {
        let [count, money, multiplier, open, unused] = VERA_KEYS;
        let present = |key: &str| section.is_present(key);
        Self {
            starting_dropships: present(count).then(|| section.read_int(count, 0)),
            money: present(money).then(|| section.read_int(money, -1)),
            cost_multiplier: present(multiplier).then(|| section.read_double(multiplier, 1.0)),
            open_at_start: present(open).then(|| section.read_bool(open, true)),
            add_unused_money_to_player: present(unused).then(|| section.read_bool(unused, false)),
        }
    }

    /// This layer over `below`, key by key.
    fn over(self, below: Self) -> Self {
        Self {
            starting_dropships: self.starting_dropships.or(below.starting_dropships),
            money: self.money.or(below.money),
            cost_multiplier: self.cost_multiplier.or(below.cost_multiplier),
            open_at_start: self.open_at_start.or(below.open_at_start),
            add_unused_money_to_player: self
                .add_unused_money_to_player
                .or(below.add_unused_money_to_player),
        }
    }

    pub const fn starting_dropships(&self) -> Option<i32> {
        self.starting_dropships
    }

    /// The separate budget, when `Money` is 0 or more.
    pub fn budget(&self) -> Option<i32> {
        self.money.filter(|&money| money >= 0)
    }

    pub fn cost_multiplier(&self) -> f64 {
        self.cost_multiplier.unwrap_or(1.0).max(0.0)
    }

    pub fn open_at_start(&self) -> bool {
        self.open_at_start.unwrap_or(true)
    }

    pub fn add_unused_money_to_player(&self) -> bool {
        self.add_unused_money_to_player.unwrap_or(false)
    }

    fn hash_into<H: Hasher>(&self, hasher: &mut H) {
        self.starting_dropships.hash(hasher);
        self.money.hash(hasher);
        self.cost_multiplier.map(f64::to_bits).hash(hasher);
        self.open_at_start.hash(hasher);
        self.add_unused_money_to_player.hash(hasher);
    }
}

/// VERA's `DropshipAllowableUnits` and `DropshipAllowableUnitMaximums`, as
/// `[Basic] AllowableUnits` and `AllowableUnitMaximums` read them (the TS
/// list reader, 0x200 bytes; an integer list).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DropshipUnitList {
    pub units: Vec<String>,
    pub maximums: Option<Vec<i32>>,
}

impl DropshipUnitList {
    fn read(section: &IniSection) -> Option<Self> {
        let units = section.read_list("DropshipAllowableUnits", 0x200)?;
        Some(Self {
            units: units.into_iter().map(str::to_string).collect(),
            maximums: section.read_int_list("DropshipAllowableUnitMaximums"),
        })
    }
}

/// VERA's `Dropship1FixedUnits`..`Dropship3FixedUnits` and
/// `Dropship1InitialUnits`..: unit names per dropship.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DropshipPresetNames {
    pub fixed: [Vec<String>; 3],
    pub initial: [Vec<String>; 3],
}

impl DropshipPresetNames {
    fn read(section: &IniSection) -> Option<Self> {
        let list = |key: String| -> Vec<String> {
            section
                .read_list(&key, 0x200)
                .map(|tokens| tokens.into_iter().map(str::to_string).collect())
                .unwrap_or_default()
        };
        let names = Self {
            fixed: std::array::from_fn(|ship| list(format!("Dropship{}FixedUnits", ship + 1))),
            initial: std::array::from_fn(|ship| list(format!("Dropship{}InitialUnits", ship + 1))),
        };
        (names != Self::default()).then_some(names)
    }
}

/// VERA's `DropshipCarriers` (aircraft per dropship) and
/// `DropshipCarrierSizeLimit` (the largest `Size=` each carries; 0 takes the
/// carrier's own `SizeLimit=`, -1 or none is no limit), after PR 2270's
/// `DropshipLoadout.Carriers` and `.Carriers.SizeLimit`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DropshipCarrierNames {
    pub carriers: Vec<String>,
    pub limits: Vec<i32>,
}

impl DropshipCarrierNames {
    fn read(section: &IniSection) -> Option<Self> {
        let carriers: Vec<String> = section
            .read_list("DropshipCarriers", 0x200)
            .map(|tokens| tokens.into_iter().map(str::to_string).collect())
            .unwrap_or_default();
        let limits = section
            .read_int_list("DropshipCarrierSizeLimit")
            .unwrap_or_default();
        (!carriers.is_empty() || !limits.is_empty()).then_some(Self { carriers, limits })
    }
}

/// VERA's look and sound keys for the loadout screen, after PR 2270's
/// `DropshipLoadout.Palette`, `.Background`, `.BackgroundPCX`, `.UpArrow`,
/// `.UpArrowLocation`, `.DownArrow`, `.DownArrowLocation`, `.Loadout`,
/// `.LoadoutLocation`, `.PilotLit`, `.PilotLitLocation`, `.DGreenList`,
/// `.DGreenLocationN`, `.SidebarCameoLocationN`, `.CameoLocationN`,
/// `.Theme`, `.StartEVA` and the click and drag sounds. Presentation only:
/// they stay out of the rules digest. `None` leaves the screen's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DropshipLook {
    /// Sidebar hangar scale cap; `None` means Auto.
    pub hangar_scale: Option<i32>,
    pub palette: Option<String>,
    pub background: Option<String>,
    pub background_pcx: Option<String>,
    pub up_arrow: Option<String>,
    pub up_arrow_location: Option<[i32; 2]>,
    pub down_arrow: Option<String>,
    pub down_arrow_location: Option<[i32; 2]>,
    pub title: Option<String>,
    pub title_location: Option<[i32; 2]>,
    /// VERA's position of the "Press SPACE" hint rectangle.
    pub continue_location: Option<[i32; 2]>,
    pub pilot_light: Option<String>,
    pub pilot_light_location: Option<[i32; 2]>,
    pub row_lights: Option<Vec<String>>,
    pub row_light_locations: [Option<[i32; 2]>; 4],
    pub list_cameo_locations: [Option<[i32; 2]>; 8],
    /// Slot `k` (dropship `k / 5`), from `DropshipSlotLocationM` (M = k+1)
    /// or `DropshipNSlotLocationM` (N the dropship, M its slot, from 1).
    pub slot_locations: [Option<[i32; 2]>; 15],
    pub theme: Option<String>,
    pub start_eva: Option<String>,
    pub buy_sound: Option<String>,
    pub sell_sound: Option<String>,
    pub arrow_sound: Option<String>,
    pub drag_sound: Option<String>,
    pub drop_sound: Option<String>,
}

impl DropshipLook {
    fn read(section: &IniSection) -> Self {
        let name = |key: &str| {
            section
                .is_present(key)
                .then(|| section.read_string(key, "", 0x80))
                .filter(|value| !value.is_empty())
        };
        let point = |key: &str| -> Option<[i32; 2]> {
            match section.read_int_list(key)?.as_slice() {
                [x, y, ..] => Some([*x, *y]),
                _ => None,
            }
        };
        let hangar_scale = section.read_int("DropshipHangarScale", 0);
        Self {
            hangar_scale: (1..=4).contains(&hangar_scale).then_some(hangar_scale),
            palette: name("DropshipPalette"),
            background: name("DropshipBackground"),
            background_pcx: name("DropshipBackgroundPCX"),
            up_arrow: name("DropshipUpArrow"),
            up_arrow_location: point("DropshipUpArrowLocation"),
            down_arrow: name("DropshipDownArrow"),
            down_arrow_location: point("DropshipDownArrowLocation"),
            title: name("DropshipTitle"),
            title_location: point("DropshipTitleLocation"),
            continue_location: point("DropshipContinueLocation"),
            pilot_light: name("DropshipPilotLight"),
            pilot_light_location: point("DropshipPilotLightLocation"),
            row_lights: section
                .read_list("DropshipRowLights", 0x200)
                .map(|tokens| tokens.into_iter().map(str::to_string).collect()),
            row_light_locations: std::array::from_fn(|row| {
                point(&format!("DropshipRowLightLocation{}", row + 1))
            }),
            list_cameo_locations: std::array::from_fn(|cell| {
                point(&format!("DropshipListCameoLocation{}", cell + 1))
            }),
            slot_locations: std::array::from_fn(|slot| {
                point(&format!(
                    "Dropship{}SlotLocation{}",
                    slot / 5 + 1,
                    slot % 5 + 1
                ))
                .or_else(|| point(&format!("DropshipSlotLocation{}", slot + 1)))
            }),
            theme: name("DropshipTheme"),
            start_eva: name("DropshipStartEVA"),
            buy_sound: name("DropshipBuySound"),
            sell_sound: name("DropshipSellSound"),
            arrow_sound: name("DropshipArrowSound"),
            drag_sound: name("DropshipDragSound"),
            drop_sound: name("DropshipDropSound"),
        }
    }

    /// This look over `below`, key by key.
    fn over(&self, below: &Self) -> Self {
        fn pick<T: Clone>(a: &Option<T>, b: &Option<T>) -> Option<T> {
            a.clone().or_else(|| b.clone())
        }
        fn points<const N: usize>(
            a: &[Option<[i32; 2]>; N],
            b: &[Option<[i32; 2]>; N],
        ) -> [Option<[i32; 2]>; N] {
            std::array::from_fn(|i| a[i].or(b[i]))
        }
        Self {
            hangar_scale: self.hangar_scale.or(below.hangar_scale),
            palette: pick(&self.palette, &below.palette),
            background: pick(&self.background, &below.background),
            background_pcx: pick(&self.background_pcx, &below.background_pcx),
            up_arrow: pick(&self.up_arrow, &below.up_arrow),
            up_arrow_location: self.up_arrow_location.or(below.up_arrow_location),
            down_arrow: pick(&self.down_arrow, &below.down_arrow),
            down_arrow_location: self.down_arrow_location.or(below.down_arrow_location),
            title: pick(&self.title, &below.title),
            title_location: self.title_location.or(below.title_location),
            continue_location: self.continue_location.or(below.continue_location),
            pilot_light: pick(&self.pilot_light, &below.pilot_light),
            pilot_light_location: self.pilot_light_location.or(below.pilot_light_location),
            row_lights: pick(&self.row_lights, &below.row_lights),
            row_light_locations: points(&self.row_light_locations, &below.row_light_locations),
            list_cameo_locations: points(&self.list_cameo_locations, &below.list_cameo_locations),
            slot_locations: points(&self.slot_locations, &below.slot_locations),
            theme: pick(&self.theme, &below.theme),
            start_eva: pick(&self.start_eva, &below.start_eva),
            buy_sound: pick(&self.buy_sound, &below.buy_sound),
            sell_sound: pick(&self.sell_sound, &below.sell_sound),
            arrow_sound: pick(&self.arrow_sound, &below.arrow_sound),
            drag_sound: pick(&self.drag_sound, &below.drag_sound),
            drop_sound: pick(&self.drop_sound, &below.drop_sound),
        }
    }
}

/// `[Basic]` and every country section that sets one of the keys, under
/// their Phobos names, and `[General]` and the countries under VERA's.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DropshipLoadoutRules {
    basic: DropshipLoadoutLayer,
    /// Upper-cased country ID to its own keys; only countries that set one.
    countries: BTreeMap<String, DropshipLoadoutLayer>,
    /// The VERA names in `[General]`.
    #[serde(default)]
    general: DropshipLoadoutLayer,
    /// The VERA names in country sections; only countries that set one.
    #[serde(default)]
    vera_countries: BTreeMap<String, DropshipLoadoutLayer>,
    /// `[General] DropshipAllowableUnits`, over `[Basic] AllowableUnits`.
    #[serde(default)]
    general_units: Option<DropshipUnitList>,
    /// A country's own `DropshipAllowableUnits`.
    #[serde(default)]
    country_units: BTreeMap<String, DropshipUnitList>,
    /// `[General]`'s pre-placed units.
    #[serde(default)]
    general_preset: Option<DropshipPresetNames>,
    /// A country's own pre-placed units.
    #[serde(default)]
    country_presets: BTreeMap<String, DropshipPresetNames>,
    /// `[General]`'s look and sound keys.
    #[serde(default)]
    general_look: DropshipLook,
    /// A country's own look and sound keys.
    #[serde(default)]
    country_looks: BTreeMap<String, DropshipLook>,
    /// `[General]`'s carriers and size limits.
    #[serde(default)]
    general_carriers: Option<DropshipCarrierNames>,
    /// A country's own carriers and size limits.
    #[serde(default)]
    country_carriers: BTreeMap<String, DropshipCarrierNames>,
}

impl DropshipLoadoutRules {
    pub fn from_ini(ini: &IniFile) -> Self {
        let basic = ini
            .section("Basic")
            .map(DropshipLoadoutLayer::read)
            .unwrap_or_default();
        let country_names: Vec<String> = ini
            .section("Countries")
            .into_iter()
            .flat_map(|registry| {
                registry
                    .keys()
                    .map(|key| registry.read_string(key, "", 0x80))
            })
            .collect();
        let by_country = |read: fn(&IniSection) -> DropshipLoadoutLayer| {
            country_names
                .iter()
                .filter_map(|name| {
                    let layer = read(ini.section(name)?);
                    (layer != DropshipLoadoutLayer::default())
                        .then(|| (name.to_ascii_uppercase(), layer))
                })
                .collect()
        };
        Self {
            basic,
            countries: by_country(DropshipLoadoutLayer::read),
            general: ini
                .section("General")
                .map(DropshipLoadoutLayer::read_vera)
                .unwrap_or_default(),
            vera_countries: by_country(DropshipLoadoutLayer::read_vera),
            general_units: ini.section("General").and_then(DropshipUnitList::read),
            country_units: country_names
                .iter()
                .filter_map(|name| {
                    Some((
                        name.to_ascii_uppercase(),
                        DropshipUnitList::read(ini.section(name)?)?,
                    ))
                })
                .collect(),
            general_look: ini
                .section("General")
                .map(DropshipLook::read)
                .unwrap_or_default(),
            country_looks: country_names
                .iter()
                .filter_map(|name| {
                    let look = DropshipLook::read(ini.section(name)?);
                    (look != DropshipLook::default()).then(|| (name.to_ascii_uppercase(), look))
                })
                .collect(),
            general_carriers: ini.section("General").and_then(DropshipCarrierNames::read),
            country_carriers: country_names
                .iter()
                .filter_map(|name| {
                    Some((
                        name.to_ascii_uppercase(),
                        DropshipCarrierNames::read(ini.section(name)?)?,
                    ))
                })
                .collect(),
            general_preset: ini.section("General").and_then(DropshipPresetNames::read),
            country_presets: country_names
                .iter()
                .filter_map(|name| {
                    Some((
                        name.to_ascii_uppercase(),
                        DropshipPresetNames::read(ini.section(name)?)?,
                    ))
                })
                .collect(),
        }
    }

    /// The screen's look and sounds for a player of `country`: the
    /// country's own keys over `[General]`'s.
    pub fn look(&self, country: &str) -> DropshipLook {
        self.country_looks
            .get(&country.to_ascii_uppercase())
            .map_or_else(
                || self.general_look.clone(),
                |own| own.over(&self.general_look),
            )
    }

    /// The carriers a player of `country` uses: the country's own, else
    /// `[General]`'s.
    pub fn carriers(&self, country: &str) -> Option<&DropshipCarrierNames> {
        self.country_carriers
            .get(&country.to_ascii_uppercase())
            .or(self.general_carriers.as_ref())
    }

    /// The pre-placed units a player of `country` gets: the country's own,
    /// else `[General]`'s.
    pub fn preset(&self, country: &str) -> Option<&DropshipPresetNames> {
        self.country_presets
            .get(&country.to_ascii_uppercase())
            .or(self.general_preset.as_ref())
    }

    /// The unit list `[General]` sets for every player, if any.
    pub fn general_units(&self) -> Option<&DropshipUnitList> {
        self.general_units.as_ref()
    }

    /// The unit list `country`'s own section sets, if any.
    pub fn country_units(&self, country: &str) -> Option<&DropshipUnitList> {
        self.country_units.get(&country.to_ascii_uppercase())
    }

    /// The scenario's settings: VERA's `[General]` names over the Phobos
    /// `[Basic]` ones, which count only while Phobos plays.
    pub fn scenario(&self, phobos: bool) -> DropshipLoadoutLayer {
        let basic = if phobos {
            self.basic
        } else {
            DropshipLoadoutLayer::default()
        };
        self.general.over(basic)
    }

    /// A player of `country`'s settings: its VERA names, its Phobos names
    /// (while Phobos plays), then [`Self::scenario`].
    pub fn country(&self, country: &str, phobos: bool) -> DropshipLoadoutLayer {
        let key = country.to_ascii_uppercase();
        let own = self.vera_countries.get(&key).copied().unwrap_or_default();
        let alias = phobos
            .then(|| self.countries.get(&key).copied())
            .flatten()
            .unwrap_or_default();
        own.over(alias).over(self.scenario(phobos))
    }

    /// The `[Basic]` keys.
    pub const fn basic(&self) -> &DropshipLoadoutLayer {
        &self.basic
    }

    /// The keys a player of `country` plays with: the country's own, then
    /// `[Basic]`'s.
    pub fn for_country(&self, country: &str) -> DropshipLoadoutLayer {
        self.countries
            .get(&country.to_ascii_uppercase())
            .map_or(self.basic, |layer| layer.over(self.basic))
    }

    /// The rules digest part: nothing for a game that sets no key.
    pub(crate) fn hash_into<H: Hasher>(&self, hasher: &mut H) {
        // The look and sound keys are presentation: no part of the digest.
        let gameplay = Self {
            general_look: DropshipLook::default(),
            country_looks: BTreeMap::new(),
            ..self.clone()
        };
        if gameplay == Self::default() {
            return;
        }
        b"phobos-dropship-loadout-v2".hash(hasher);
        self.basic.hash_into(hasher);
        for (name, layer) in &self.countries {
            name.hash(hasher);
            layer.hash_into(hasher);
        }
        // VERA's names; absent, the digest stays as before.
        if self.general != DropshipLoadoutLayer::default() || !self.vera_countries.is_empty() {
            b"vera-dropship-loadout-v1".hash(hasher);
            self.general.hash_into(hasher);
            for (name, layer) in &self.vera_countries {
                name.hash(hasher);
                layer.hash_into(hasher);
            }
        }
        if self.general_units.is_some() || !self.country_units.is_empty() {
            b"vera-dropship-units-v1".hash(hasher);
            self.general_units.hash(hasher);
            self.country_units.hash(hasher);
        }
        if self.general_carriers.is_some() || !self.country_carriers.is_empty() {
            b"vera-dropship-carriers-v1".hash(hasher);
            self.general_carriers.hash(hasher);
            self.country_carriers.hash(hasher);
        }
        if self.general_preset.is_some() || !self.country_presets.is_empty() {
            b"vera-dropship-presets-v1".hash(hasher);
            self.general_preset.hash(hasher);
            self.country_presets.hash(hasher);
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn stock_rules_add_nothing_to_the_digest_and_countries_override_basic() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let stock = DropshipLoadoutRules::from_ini(&retail);
        assert_eq!(stock, DropshipLoadoutRules::default());
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let empty = hasher.clone().finish();
        stock.hash_into(&mut hasher);
        assert_eq!(hasher.finish(), empty, "a stock game's digest is unchanged");

        let rules = DropshipLoadoutRules::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n1=Russians\n[Americans]\nDropshipLoadout.Money=500\n\
             [Russians]\nSide=Nod\n[Basic]\nDropshipLoadout.Money=1000\n\
             DropshipLoadout.CostMultiplier=2\n",
        ));
        let american = rules.for_country("americans");
        assert_eq!(american.budget(), Some(500));
        assert_eq!(american.cost_multiplier(), 2.0);
        assert_eq!(rules.for_country("Russians").budget(), Some(1000));
    }

    #[test]
    fn look_keys_layer_by_country_and_stay_out_of_the_digest() {
        let rules = DropshipLoadoutRules::from_ini(&IniFile::from_str(
            "[Countries]
0=Americans
[Americans]
DropshipTitle=MYTITLE.SHP
             [General]
DropshipTitle=TITLE.SHP
DropshipTitleLocation=10,20
             Dropship2SlotLocation1=5,6
DropshipBuySound=BuyIt
",
        ));
        let look = rules.look("Americans");
        assert_eq!(look.title.as_deref(), Some("MYTITLE.SHP"));
        assert_eq!(look.title_location, Some([10, 20]));
        assert_eq!(look.slot_locations[5], Some([5, 6]));
        assert_eq!(rules.look("Russians").buy_sound.as_deref(), Some("BuyIt"));
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let empty = hasher.clone().finish();
        rules.hash_into(&mut hasher);
        assert_eq!(
            hasher.finish(),
            empty,
            "presentation keys leave the digest alone"
        );
    }

    #[test]
    fn vera_names_beat_their_phobos_aliases_and_count_without_phobos() {
        let rules = DropshipLoadoutRules::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n1=Russians\n[Americans]\nDropshipMoney=500\n\
             DropshipLoadout.Money=9\n[Russians]\nSide=Nod\n[Basic]\nDropshipLoadout.Money=1000\n\
             [General]\nDropshipMoney=700\nDropshipCostMultiplier=2\n",
        ));
        // Phobos off: only the VERA names count.
        assert_eq!(rules.country("Americans", false).budget(), Some(500));
        assert_eq!(rules.country("Russians", false).budget(), Some(700));
        assert_eq!(rules.scenario(false).cost_multiplier(), 2.0);
        // Phobos on: the aliases fill what the VERA names leave.
        assert_eq!(rules.country("Americans", true).budget(), Some(500));
        assert_eq!(rules.scenario(true).budget(), Some(700));
    }
}
