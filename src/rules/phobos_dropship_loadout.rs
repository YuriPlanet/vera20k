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
//! play only while Phobos does ([`DropshipLoadoutRules::country`]). The screen
//! and delivery are VERA's own Tiberian Sun port (`sim::dropship_loadout`).
//! Phobos's hook `Dropship_Loadout_Remake` at `0x00683D89` replaces
//! Start_Scenario's call of `Dropship_Screen` and resumes at `0x00683D9C`; its
//! `OpenAtStart` and `StartingDropships` decide whether the screen opens.
//!
//! VERA reads the same settings under plain names that leave Phobos off
//! (`DropshipCount`, `DropshipMoney`, `DropshipCostMultiplier`,
//! `DropshipOpenAtStart`, `DropshipAddUnusedMoney`) from `[General]` of the
//! rules, mode INI and map, from a side's section and from a country's. A VERA
//! name beats its Phobos alias at the same level; a country beats its side,
//! which beats `[General]` (docs/en/dropship-loadout.md, "VERA keys"). The unit
//! lists, pre-placed units, carriers, look and sounds have VERA names alone:
//! PR 2270's own names for them wait until it merges, as do its SuperWeapon
//! keys (docs/en/phobos-dropship-loadout.md).
//!
//! Game Options' Dropships box writes `[General] DropshipDefaultCount`
//! (`rules::personal_rules`), the count of a match whose `[General]` and
//! `[Basic]` set none.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::phobos_switch::phobos_read;

const STARTING_DROPSHIPS: &str = "DropshipLoadout.StartingDropships";
const MONEY: &str = "DropshipLoadout.Money";
const COST_MULTIPLIER: &str = "DropshipLoadout.CostMultiplier";
const OPEN_AT_START: &str = "DropshipLoadout.OpenAtStart";
const ADD_UNUSED_MONEY: &str = "DropshipLoadout.AddUnusedMoneyToPlayer";

/// The bytes read of a list, as `[Basic] AllowableUnits` has. A longer one
/// would never arrive: the INI reader keeps 511 bytes of a line.
const LIST_CAPACITY: usize = 0x200;

/// The VERA names of the same five keys, in that order.
const VERA_KEYS: [&str; 5] = [
    "DropshipCount",
    "DropshipMoney",
    "DropshipCostMultiplier",
    "DropshipOpenAtStart",
    "DropshipAddUnusedMoney",
];

/// The count Game Options' Dropships box gives, below every other.
const DEFAULT_COUNT: &str = "DropshipDefaultCount";
/// The original `[Basic]` key, which `map::basic` reads for the match.
const NATIVE_COUNT: &str = "StartingDropships";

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
}

impl Hash for DropshipLoadoutLayer {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.starting_dropships.hash(hasher);
        self.money.hash(hasher);
        self.cost_multiplier.map(f64::to_bits).hash(hasher);
        self.open_at_start.hash(hasher);
        self.add_unused_money_to_player.hash(hasher);
    }
}

/// VERA's `DropshipAllowableUnits` and `DropshipAllowableUnitMaximums`, as
/// `[Basic] AllowableUnits` and `AllowableUnitMaximums` read them (the TS
/// list reader; an integer list).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DropshipUnitList {
    pub units: Vec<String>,
    pub maximums: Option<Vec<i32>>,
}

impl DropshipUnitList {
    fn read(section: &IniSection) -> Option<Self> {
        let units = section.read_list("DropshipAllowableUnits", LIST_CAPACITY)?;
        Some(Self {
            units: units.into_iter().map(str::to_string).collect(),
            maximums: section.read_int_list("DropshipAllowableUnitMaximums"),
        })
    }
}

/// VERA's `Dropship1FixedUnits`..`Dropship3FixedUnits` and
/// `Dropship1InitialUnits`..: unit names per dropship.
/// `None` leaves a key to the layer below.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DropshipPresetNames {
    pub fixed: [Option<Vec<String>>; 3],
    pub initial: [Option<Vec<String>>; 3],
}

impl DropshipPresetNames {
    fn read(section: &IniSection) -> Self {
        let list = |key: String| read_names(section, &key);
        Self {
            fixed: std::array::from_fn(|ship| list(format!("Dropship{}FixedUnits", ship + 1))),
            initial: std::array::from_fn(|ship| list(format!("Dropship{}InitialUnits", ship + 1))),
        }
    }

    /// These units over `below`, key by key.
    fn over(&self, below: &Self) -> Self {
        let pick = |own: &[Option<Vec<String>>; 3], below: &[Option<Vec<String>>; 3]| {
            std::array::from_fn(|ship| own[ship].clone().or_else(|| below[ship].clone()))
        };
        Self {
            fixed: pick(&self.fixed, &below.fixed),
            initial: pick(&self.initial, &below.initial),
        }
    }
}

/// The names `key` lists in `section`, when it has the key.
fn read_names(section: &IniSection, key: &str) -> Option<Vec<String>> {
    section
        .read_list(key, LIST_CAPACITY)
        .map(|tokens| tokens.into_iter().map(str::to_string).collect())
}

/// The country's layer over its side's over `[General]`'s; `None` when none
/// sets a key.
fn layered<T: Clone + Default + PartialEq>(
    country: Option<&T>,
    side: Option<&T>,
    general: &T,
    over: fn(&T, &T) -> T,
) -> Option<T> {
    let mut all = general.clone();
    for layer in [side, country].into_iter().flatten() {
        all = over(layer, &all);
    }
    (all != T::default()).then_some(all)
}

/// VERA's `DropshipCarriers` (aircraft per dropship) and
/// `DropshipCarrierSizeLimit` (the largest `Size=` each carries; 0 takes the
/// carrier's own `SizeLimit=`, -1 or none is no limit), after PR 2270's
/// `DropshipLoadout.Carriers` and `.Carriers.SizeLimit`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DropshipCarrierNames {
    pub carriers: Option<Vec<String>>,
    pub limits: Option<Vec<i32>>,
}

impl DropshipCarrierNames {
    fn read(section: &IniSection) -> Self {
        Self {
            carriers: read_names(section, "DropshipCarriers"),
            limits: section
                .read_int_list("DropshipCarrierSizeLimit")
                .filter(|limits| !limits.is_empty()),
        }
    }

    /// These carriers over `below`, key by key.
    fn over(&self, below: &Self) -> Self {
        Self {
            carriers: self.carriers.clone().or_else(|| below.carriers.clone()),
            limits: self.limits.clone().or_else(|| below.limits.clone()),
        }
    }
}

/// VERA's look and sound keys for the loadout screen, after PR 2270's
/// `DropshipLoadout.Palette`, `.Background`, `.BackgroundPCX`, `.UpArrow`,
/// `.UpArrowLocation`, `.DownArrow`, `.DownArrowLocation`, `.Loadout`,
/// `.LoadoutLocation`, `.PilotLit`, `.PilotLitLocation`, `.DGreenList`,
/// `.DGreenLocationN`, `.SidebarCameoLocationN`, `.CameoLocationN`,
/// `.Theme`, `.StartEVA` and the click and drag sounds. Presentation only:
/// they stay out of the rules digest. `None` leaves the screen's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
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
                .read_list("DropshipRowLights", LIST_CAPACITY)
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
#[derive(Debug, Clone, Default, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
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
    general_preset: DropshipPresetNames,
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
    general_carriers: DropshipCarrierNames,
    /// A country's own carriers and size limits.
    #[serde(default)]
    country_carriers: BTreeMap<String, DropshipCarrierNames>,
    /// Upper-case country ID to the upper-case key of its registered side.
    /// Only filled when at least one side section sets a loadout key.
    #[serde(default)]
    country_sides: BTreeMap<String, String>,
    /// The VERA names in side sections (`[GDI]`, `[Nod]`, `[ThirdSide]` or a
    /// mod's own `[Sides]` keys, plus `[Allied]`/`[Soviet]`/`[Yuri]`).
    #[serde(default)]
    side_layers: BTreeMap<String, DropshipLoadoutLayer>,
    /// The Phobos names in side sections; only while Phobos plays.
    #[serde(default)]
    side_alias_layers: BTreeMap<String, DropshipLoadoutLayer>,
    /// A side's own `DropshipAllowableUnits` and maximums.
    #[serde(default)]
    side_units: BTreeMap<String, DropshipUnitList>,
    /// A side's own pre-placed units.
    #[serde(default)]
    side_presets: BTreeMap<String, DropshipPresetNames>,
    /// A side's own look and sound keys.
    #[serde(default)]
    side_looks: BTreeMap<String, DropshipLook>,
    /// A side's own carriers and size limits.
    #[serde(default)]
    side_carriers: BTreeMap<String, DropshipCarrierNames>,
}

/// Familiar section aliases for the three stock sides: side 0 (GDI) reads
/// `[Allied]`, side 1 (Nod) reads `[Soviet]`, side 2 (ThirdSide) reads
/// `[Yuri]`. A side's own `[Sides]` key always wins key by key; custom sides
/// use their `[Sides]` key directly and have no extra alias.
fn side_section_alias(index: usize, side: &str) -> Option<&'static str> {
    match side.to_ascii_uppercase().as_str() {
        "GDI" => Some("Allied"),
        "NOD" => Some("Soviet"),
        "THIRDSIDE" => Some("Yuri"),
        _ => match index {
            0 => Some("Allied"),
            1 => Some("Soviet"),
            2 => Some("Yuri"),
            _ => None,
        },
    }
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
        // Sides in `[Sides]` order, then any extra side a country's `Side=`
        // names. A country without `Side=` takes the side whose `[Sides]`
        // list contains its name.
        let sides_section = ini.section("Sides");
        let mut side_names: Vec<String> = sides_section
            .map(|section| section.keys().map(str::to_string).collect())
            .unwrap_or_default();
        let mut side_members: Vec<(String, Vec<String>)> = side_names
            .iter()
            .map(|name| {
                let members = sides_section
                    .and_then(|section| section.read_list(name, 0x200))
                    .map(|list| list.into_iter().map(str::to_ascii_uppercase).collect())
                    .unwrap_or_default();
                (name.to_ascii_uppercase(), members)
            })
            .collect();
        for name in &country_names {
            let side = ini
                .section(name)
                .map(|section| section.read_string("Side", "", 0x40))
                .unwrap_or_default();
            if !side.is_empty()
                && !side_names
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(&side))
            {
                side_names.push(side.clone());
                side_members.push((side.to_ascii_uppercase(), Vec::new()));
            }
        }
        let mut country_side_keys: BTreeMap<String, String> = BTreeMap::new();
        for name in &country_names {
            let country_key = name.to_ascii_uppercase();
            let own_side = ini
                .section(name)
                .map(|section| section.read_string("Side", "", 0x40))
                .unwrap_or_default();
            let resolved = if own_side.is_empty() {
                side_members
                    .iter()
                    .find(|(_, members)| members.contains(&country_key))
                    .map(|(side, _)| side.clone())
            } else {
                side_names
                    .iter()
                    .find(|side| side.eq_ignore_ascii_case(&own_side))
                    .map(|side| side.to_ascii_uppercase())
            };
            if let Some(side) = resolved {
                country_side_keys.insert(country_key, side);
            }
        }
        let mut side_units: BTreeMap<String, DropshipUnitList> = BTreeMap::new();
        let mut side_presets: BTreeMap<String, DropshipPresetNames> = BTreeMap::new();
        let mut side_carriers: BTreeMap<String, DropshipCarrierNames> = BTreeMap::new();
        let mut side_looks: BTreeMap<String, DropshipLook> = BTreeMap::new();
        for (index, name) in side_names.iter().enumerate() {
            let key = name.to_ascii_uppercase();
            let canonical = ini.section(name);
            let alias = side_section_alias(index, name)
                .filter(|alias| !alias.eq_ignore_ascii_case(name))
                .and_then(|alias| ini.section(alias));
            if let Some(units) = canonical
                .and_then(DropshipUnitList::read)
                .or_else(|| alias.and_then(DropshipUnitList::read))
            {
                side_units.insert(key.clone(), units);
            }
            let preset = canonical.map(DropshipPresetNames::read).unwrap_or_default();
            let preset = preset.over(&alias.map(DropshipPresetNames::read).unwrap_or_default());
            if preset != DropshipPresetNames::default() {
                side_presets.insert(key.clone(), preset);
            }
            let carriers = canonical
                .map(DropshipCarrierNames::read)
                .unwrap_or_default();
            let carriers =
                carriers.over(&alias.map(DropshipCarrierNames::read).unwrap_or_default());
            if carriers != DropshipCarrierNames::default() {
                side_carriers.insert(key.clone(), carriers);
            }
            let look = canonical.map(DropshipLook::read).unwrap_or_default();
            let alias_look = alias.map(DropshipLook::read).unwrap_or_default();
            let look = look.over(&alias_look);
            if look != DropshipLook::default() {
                side_looks.insert(key, look);
            }
        }
        let read_side_layer =
            |read: fn(&IniSection) -> DropshipLoadoutLayer| -> BTreeMap<String, DropshipLoadoutLayer> {
                side_names
                    .iter()
                    .enumerate()
                    .filter_map(|(index, name)| {
                        let key = name.to_ascii_uppercase();
                        let canonical = ini.section(name).map(read).unwrap_or_default();
                        let alias = side_section_alias(index, name)
                            .filter(|alias| !alias.eq_ignore_ascii_case(name))
                            .and_then(|alias| ini.section(alias))
                            .map(read)
                            .unwrap_or_default();
                        let layer = canonical.over(alias);
                        (layer != DropshipLoadoutLayer::default()).then_some((key, layer))
                    })
                    .collect()
            };
        let side_layers = read_side_layer(DropshipLoadoutLayer::read_vera);
        let side_alias_layers = read_side_layer(DropshipLoadoutLayer::read);
        // Keep a stock game byte-for-byte equal to `Default`: no side key
        // means no country-to-side map stored either.
        let has_side_keys = !side_layers.is_empty()
            || !side_alias_layers.is_empty()
            || !side_units.is_empty()
            || !side_presets.is_empty()
            || !side_carriers.is_empty()
            || !side_looks.is_empty();
        let country_sides = if has_side_keys {
            country_side_keys
        } else {
            BTreeMap::new()
        };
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
        let mut general = ini
            .section("General")
            .map(DropshipLoadoutLayer::read_vera)
            .unwrap_or_default();
        // The Phobos name counts by the layer already read: asking for it out
        // of `phobos_read` here would leave Phobos off.
        let basic_counts = basic.starting_dropships.is_some()
            || ini
                .section("Basic")
                .is_some_and(|section| section.is_present(NATIVE_COUNT));
        if general.starting_dropships.is_none() && !basic_counts {
            general.starting_dropships = ini
                .section("General")
                .filter(|section| section.is_present(DEFAULT_COUNT))
                .map(|section| section.read_int(DEFAULT_COUNT, 0));
        }
        Self {
            basic,
            countries: by_country(DropshipLoadoutLayer::read),
            general,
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
            general_carriers: ini
                .section("General")
                .map(DropshipCarrierNames::read)
                .unwrap_or_default(),
            country_carriers: country_names
                .iter()
                .filter_map(|name| {
                    let own = DropshipCarrierNames::read(ini.section(name)?);
                    (own != DropshipCarrierNames::default())
                        .then(|| (name.to_ascii_uppercase(), own))
                })
                .collect(),
            general_preset: ini
                .section("General")
                .map(DropshipPresetNames::read)
                .unwrap_or_default(),
            country_presets: country_names
                .iter()
                .filter_map(|name| {
                    let own = DropshipPresetNames::read(ini.section(name)?);
                    (own != DropshipPresetNames::default())
                        .then(|| (name.to_ascii_uppercase(), own))
                })
                .collect(),
            country_sides,
            side_layers,
            side_alias_layers,
            side_units,
            side_presets,
            side_looks,
            side_carriers,
        }
    }

    /// Puts each country on the side the finished rules have it on
    /// (`(country, side)`), in place of [`Self::from_ini`]'s reading of the
    /// text: a side listed twice, or moved by a later layer, then has the
    /// sidebar and the loadout of one side.
    pub fn bind_country_sides(&mut self, sides: impl IntoIterator<Item = (String, String)>) {
        // Empty without side keys, and then nothing reads it.
        if self.side_layers.is_empty()
            && self.side_alias_layers.is_empty()
            && self.side_units.is_empty()
            && self.side_presets.is_empty()
            && self.side_carriers.is_empty()
            && self.side_looks.is_empty()
        {
            return;
        }
        for (country, side) in sides {
            self.country_sides
                .insert(country.to_ascii_uppercase(), side.to_ascii_uppercase());
        }
    }

    /// The upper-case side key a player of `country` belongs to, if its
    /// country resolves to a side that sets loadout keys.
    fn side_key(&self, country: &str) -> Option<&str> {
        self.country_sides
            .get(&country.to_ascii_uppercase())
            .map(String::as_str)
    }

    /// The screen's look and sounds for a player of `country`: the
    /// country's own keys over its side's over `[General]`'s.
    pub fn look(&self, country: &str) -> DropshipLook {
        let key = country.to_ascii_uppercase();
        let below = match self
            .side_key(&key)
            .and_then(|side| self.side_looks.get(side))
        {
            Some(side) => side.over(&self.general_look),
            None => self.general_look.clone(),
        };
        match self.country_looks.get(&key) {
            Some(own) => own.over(&below),
            None => below,
        }
    }

    /// The carriers a player of `country` uses, if any key is set: the
    /// country's own keys over its side's over `[General]`'s.
    pub fn carriers(&self, country: &str) -> Option<DropshipCarrierNames> {
        let key = country.to_ascii_uppercase();
        let side = self.side_key(&key);
        layered(
            self.country_carriers.get(&key),
            side.and_then(|side| self.side_carriers.get(side)),
            &self.general_carriers,
            DropshipCarrierNames::over,
        )
    }

    /// The pre-placed units a player of `country` gets, layered as
    /// [`Self::carriers`].
    pub fn preset(&self, country: &str) -> Option<DropshipPresetNames> {
        let key = country.to_ascii_uppercase();
        let side = self.side_key(&key);
        layered(
            self.country_presets.get(&key),
            side.and_then(|side| self.side_presets.get(side)),
            &self.general_preset,
            DropshipPresetNames::over,
        )
    }

    /// The unit list `[General]` sets for every player, if any.
    pub fn general_units(&self) -> Option<&DropshipUnitList> {
        self.general_units.as_ref()
    }

    /// The unit list that applies to `country`: its own section's, else its
    /// side section's. `None` leaves `[General]`'s or `[Basic]`'s list.
    pub fn units(&self, country: &str) -> Option<&DropshipUnitList> {
        let key = country.to_ascii_uppercase();
        self.country_units.get(&key).or_else(|| {
            self.side_key(&key)
                .and_then(|side| self.side_units.get(side))
        })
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
    /// (while Phobos plays), its side's names (the same way), then
    /// [`Self::scenario`].
    pub fn country(&self, country: &str, phobos: bool) -> DropshipLoadoutLayer {
        let key = country.to_ascii_uppercase();
        let own = self.vera_countries.get(&key).copied().unwrap_or_default();
        let alias = phobos
            .then(|| self.countries.get(&key).copied())
            .flatten()
            .unwrap_or_default();
        let side_key = self.side_key(&key).map(str::to_owned);
        let side_own = side_key
            .as_deref()
            .and_then(|side| self.side_layers.get(side))
            .copied()
            .unwrap_or_default();
        let side_alias = phobos
            .then(|| {
                side_key
                    .as_deref()
                    .and_then(|side| self.side_alias_layers.get(side))
                    .copied()
            })
            .flatten()
            .unwrap_or_default();
        own.over(alias)
            .over(side_own)
            .over(side_alias)
            .over(self.scenario(phobos))
    }

    /// Folds what a match plays into the rules digest: nothing when no key is
    /// set, and never the look and sound keys. The Phobos names count only
    /// while Phobos plays.
    pub(crate) fn hash_into<H: Hasher>(&self, phobos: bool, hasher: &mut H) {
        let mut played = Self {
            general_look: DropshipLook::default(),
            country_looks: BTreeMap::new(),
            side_looks: BTreeMap::new(),
            ..self.clone()
        };
        if !phobos {
            played.basic = DropshipLoadoutLayer::default();
            played.countries.clear();
            played.side_alias_layers.clear();
        }
        if played.side_layers.is_empty()
            && played.side_alias_layers.is_empty()
            && played.side_units.is_empty()
            && played.side_presets.is_empty()
            && played.side_carriers.is_empty()
        {
            played.country_sides.clear();
        }
        if played != Self::default() {
            played.hash(hasher);
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    fn empty_digest() -> u64 {
        std::collections::hash_map::DefaultHasher::new().finish()
    }

    fn digest(rules: &DropshipLoadoutRules, phobos: bool) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        rules.hash_into(phobos, &mut hasher);
        hasher.finish()
    }

    #[test]
    fn stock_rules_add_nothing_to_the_digest_and_countries_override_basic() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let stock = DropshipLoadoutRules::from_ini(&retail);
        assert_eq!(stock, DropshipLoadoutRules::default());
        assert_eq!(digest(&stock, true), digest(&stock, false));
        assert_eq!(digest(&stock, true), empty_digest());

        let rules = DropshipLoadoutRules::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n1=Russians\n[Americans]\nDropshipLoadout.Money=500\n\
             [Russians]\nSide=Nod\n[Basic]\nDropshipLoadout.Money=1000\n\
             DropshipLoadout.CostMultiplier=2\n",
        ));
        let american = rules.country("americans", true);
        assert_eq!(american.budget(), Some(500));
        assert_eq!(american.cost_multiplier(), 2.0);
        assert_eq!(rules.country("Russians", true).budget(), Some(1000));
        // The Phobos names change a match only while Phobos plays.
        assert_eq!(digest(&rules, false), empty_digest());
        assert_ne!(digest(&rules, true), empty_digest());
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
        assert_eq!(
            digest(&rules, true),
            empty_digest(),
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
        // The VERA names join the digest without Phobos.
        assert_ne!(digest(&rules, false), empty_digest());
    }

    #[test]
    fn side_sections_layer_loadouts_between_country_and_general() {
        let rules = DropshipLoadoutRules::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=YuriCountry\n\
             [Sides]\nGDI=Americans,Alliance\nNod=Russians\nThirdSide=YuriCountry\n\
             [General]\nDropshipMoney=900\nDropshipAllowableUnits=HTNK\n\
             [GDI]\nDropshipAllowableUnits=MTNK\nDropshipAllowableUnitMaximums=1\n\
             DropshipMoney=1500\nDropship1FixedUnits=MTNK\nDropshipCarriers=ORCA\n\
             DropshipCarrierSizeLimit=2\nDropshipTitle=GDI.SHP\nDropshipBuySound=GdiBuy\n\
             [Allied]\nDropshipMoney=999\nDropshipCostMultiplier=2\nDropshipTitle=ALLIED.SHP\n\
             DropshipSellSound=AlliedSell\n\
             [Americans]\nDropshipAllowableUnits=E1\nDropshipAllowableUnitMaximums=1\n\
             DropshipMoney=500\nDropshipTitle=US.SHP\n\
             [Soviet]\nDropshipAllowableUnits=HTNK\nDropshipAllowableUnitMaximums=2\n\
             DropshipLoadout.Money=42\n\
             [Yuri]\nDropshipAllowableUnits=E1,MTNK\nDropshipAllowableUnitMaximums=0,3\n",
        ));
        // Country section beats the side section beats [General].
        let american = rules.units("Americans").expect("country list");
        assert_eq!(american.units, ["E1"]);
        assert_eq!(american.maximums.as_deref(), Some(&[1][..]));
        let allied = rules.units("Alliance").expect("side list");
        assert_eq!(allied.units, ["MTNK"]);
        assert_eq!(allied.maximums.as_deref(), Some(&[1][..]));
        // The side's own section wins key by key over its friendly alias.
        assert_eq!(rules.country("Alliance", false).budget(), Some(1500));
        assert_eq!(rules.country("Alliance", false).cost_multiplier(), 2.0);
        assert_eq!(rules.country("Americans", false).budget(), Some(500));
        // Nod and ThirdSide have no own section here: [Soviet] and [Yuri] fill in.
        let soviet = rules.units("Russians").expect("Soviet alias list");
        assert_eq!(soviet.units, ["HTNK"]);
        assert_eq!(soviet.maximums.as_deref(), Some(&[2][..]));
        let yuri = rules.units("YuriCountry").expect("Yuri alias list");
        assert_eq!(yuri.units, ["E1", "MTNK"]);
        assert_eq!(yuri.maximums.as_deref(), Some(&[0, 3][..]));
        assert!(
            rules.units("Neutral").is_none(),
            "unknown country has no side"
        );
        // Presets and carriers follow the same side fallback.
        let preset = rules.preset("Alliance").expect("side preset");
        let mtnk = Some(vec!["MTNK".to_string()]);
        assert_eq!(preset.fixed[0], mtnk);
        assert_eq!(rules.preset("Americans").unwrap().fixed[0], mtnk);
        let carriers = rules.carriers("Alliance").expect("side carriers");
        assert_eq!(carriers.carriers, Some(vec!["ORCA".to_string()]));
        assert_eq!(carriers.limits, Some(vec![2]));
        // Look and sound keys: country over side over General, key by key.
        let alliance_look = rules.look("Alliance");
        assert_eq!(alliance_look.title.as_deref(), Some("GDI.SHP"));
        assert_eq!(alliance_look.buy_sound.as_deref(), Some("GdiBuy"));
        assert_eq!(alliance_look.sell_sound.as_deref(), Some("AlliedSell"));
        let american_look = rules.look("Americans");
        assert_eq!(american_look.title.as_deref(), Some("US.SHP"));
        assert_eq!(american_look.sell_sound.as_deref(), Some("AlliedSell"));
        assert!(rules.look("Russians").title.is_none());
        // Phobos alias keys in a side section count only while Phobos plays.
        assert_eq!(rules.country("Russians", false).budget(), Some(900));
        assert_eq!(rules.country("Russians", true).budget(), Some(42));
    }

    #[test]
    fn preplaced_units_and_carriers_layer_key_by_key() {
        let rules = DropshipLoadoutRules::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n1=French\n[Sides]\nGDI=Americans,French\n\
             [General]\nDropship1FixedUnits=MTNK\nDropshipCarriers=VDROP\n\
             [GDI]\nDropship2FixedUnits=HTNK\n[Allied]\nDropship3FixedUnits=E2\n\
             [Americans]\nDropship2InitialUnits=E1\nDropshipCarrierSizeLimit=3\n",
        ));
        let names = |name: &str| Some(vec![name.to_string()]);
        let preset = rules.preset("Americans").unwrap();
        assert_eq!(preset.fixed, [names("MTNK"), names("HTNK"), names("E2")]);
        assert_eq!(preset.initial, [None, names("E1"), None]);
        let carriers = rules.carriers("Americans").unwrap();
        assert_eq!(carriers.carriers, names("VDROP"));
        assert_eq!(carriers.limits, Some(vec![3]));
        assert_eq!(rules.preset("French").unwrap().initial, [None, None, None]);
        assert!(DropshipLoadoutRules::default().preset("French").is_none());
    }

    #[test]
    fn side_override_and_membership_pick_the_side_section() {
        let rules = DropshipLoadoutRules::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n1=French\n2=Alliance\n3=Custom\n\
             [Sides]\nGDI=Americans,French\nNod=Alliance\nFourth=Custom\n\
             [Americans]\nSide=Nod\n[Custom]\nSide=Fourth\n\
             [GDI]\nDropshipAllowableUnits=E1\n[Allied]\nDropshipAllowableUnits=MTNK\n\
             [Nod]\nDropshipAllowableUnits=HTNK\n[Fourth]\nDropshipAllowableUnits=TNK2\n",
        ));
        // An explicit Side= override beats [Sides] membership.
        assert_eq!(rules.units("Americans").unwrap().units, ["HTNK"]);
        // No Side= on French: [Sides] membership finds GDI, whose own
        // section beats the [Allied] alias.
        assert_eq!(rules.units("French").unwrap().units, ["E1"]);
        assert_eq!(rules.units("Alliance").unwrap().units, ["HTNK"]);
        // A custom side uses its own [Sides] section name.
        assert_eq!(rules.units("Custom").unwrap().units, ["TNK2"]);
        // The friendly alias applies when the side's own section is absent.
        let alias_only = DropshipLoadoutRules::from_ini(&IniFile::from_str(
            "[Countries]\n0=French\n[Sides]\nGDI=French\n[Allied]\nDropshipAllowableUnits=MTNK\n",
        ));
        assert_eq!(alias_only.units("French").unwrap().units, ["MTNK"]);
    }

    /// The sidebar, the Modern look and the side's loadout keys all follow
    /// the finished registry, where the last `[Sides]` list has a country.
    #[test]
    fn side_keys_follow_the_side_the_rules_put_a_country_on() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n1=Alliance\n\
             [Sides]\nGDI=Americans,Alliance\nNewSide=Alliance\n\
             [GDI]\nDropshipMoney=100\nDropshipAllowableUnits=E1\n\
             [NewSide]\nDropshipAllowableUnits=E2\n",
        ))
        .unwrap();
        for country in ["Americans", "Alliance"] {
            let side = rules.country_side_index(country).unwrap();
            assert_eq!(
                rules.dropship_loadout().side_key(country).unwrap(),
                rules.side_name(side).unwrap().to_ascii_uppercase(),
                "{country}"
            );
        }
        let loadout = rules.dropship_loadout();
        assert_eq!(loadout.units("Alliance").unwrap().units, ["E2"]);
        assert_eq!(loadout.units("Americans").unwrap().units, ["E1"]);
    }

    #[test]
    fn side_gameplay_keys_join_the_digest_and_side_looks_do_not() {
        let stock = "[Countries]\n0=Americans\n1=Alliance\n[Sides]\nGDI=Americans,Alliance\n";
        let base = format!("{stock}[General]\nDropshipMoney=700\n");
        let digest = |rules: &DropshipLoadoutRules| digest(rules, false);
        // Unrelated keys in side sections change nothing.
        let unrelated = DropshipLoadoutRules::from_ini(&IniFile::from_str(&format!(
            "{stock}[GDI]\nSidebar.GDIPositions=yes\n[Allied]\nSomeOtherModKey=1\n"
        )));
        assert_eq!(unrelated, DropshipLoadoutRules::default());
        let plain = DropshipLoadoutRules::from_ini(&IniFile::from_str(&base));
        let units = DropshipLoadoutRules::from_ini(&IniFile::from_str(&format!(
            "{base}[Allied]\nDropshipAllowableUnits=E1\n"
        )));
        assert_ne!(
            digest(&units),
            digest(&plain),
            "a side unit list is gameplay"
        );
        let money = DropshipLoadoutRules::from_ini(&IniFile::from_str(&format!(
            "{base}[Allied]\nDropshipMoney=1234\n"
        )));
        assert_ne!(digest(&money), digest(&plain), "a side layer is gameplay");
        assert_eq!(money.country("Alliance", false).budget(), Some(1234));
        // Look and sound keys in side sections stay out of the digest.
        let looks = DropshipLoadoutRules::from_ini(&IniFile::from_str(&format!(
            "{base}[Allied]\nDropshipTitle=ALLY.SHP\nDropshipBuySound=AllyBuy\n"
        )));
        assert_ne!(looks, DropshipLoadoutRules::default());
        assert_eq!(looks.look("Alliance").title.as_deref(), Some("ALLY.SHP"));
        assert_eq!(
            digest(&looks),
            digest(&plain),
            "side look keys leave the digest alone"
        );
    }
}
