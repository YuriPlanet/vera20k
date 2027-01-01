//! Tiberian Sun's dropship loadout, which Yuri's Revenge still reads but no
//! longer delivers.
//!
//! gamemd keeps the scenario half on `ScenarioClass`: `StartingDropships`
//! (+0x34D0), `AllowableUnits` (+0x34D4), `AllowableUnitMaximums` (+0x34F8)
//! and the running `AllowableUnitCounts` (+0x350C), all read by
//! `ScenarioClass::Read_INI_Basic @ 0x00689E90`. Each House holds three
//! `DropshipLoadoutClass` (five entries each) and `CurrentDropship`.
//! `Start_Scenario` opens `Dropship_Screen @ 0x004B6C30` when
//! `StartingDropships` is positive; the screen spends a local copy of the
//! player's money and, on Space, adds the picks to the player's loadouts
//! (`DropshipLoadoutClass::Add @ 0x004B69E0`). YR's reinforcement code
//! (`TeamTypeClass` reinforcement `0x0065D8E0`) never reads them: Tiberian
//! Sun's `Do_Reinforcements` filled a lone dropship from the loadout. VERA
//! ports that delivery ([`DropshipLoadouts::take_next`]) and fixes the
//! screen's known faults:
//!
//! - The read pads `AllowableUnitMaximums` with -1 in a loop that recounts
//!   the gap after each append (`0x0068A656..0x0068A6C8`), so only half the
//!   missing entries are added and later lookups read past the vector. VERA
//!   pads every missing entry ([`pad_maximums`]).
//! - A name no rules know drops out of `AllowableUnits` alone, so the later
//!   maximums would limit the wrong units. VERA drops its maximum too.
//! - The screen counts each pick against its maximum, then `Add` checks and
//!   counts it again on accept, so units bought up to their maximum are
//!   dropped from the dropship. VERA counts each pick once ([`LoadoutDraft`]).
//! - The screen never charges the money it shows. VERA spends it, from the
//!   House's wallet or from a separate `DropshipLoadout.Money` budget.
//! - `StartingDropships` above 3 indexes past the screen's shape table; VERA
//!   clamps it to `0..=3`.
//!
//! The loadout belongs to the scenario session, so saves, the world hash and
//! forks carry it. A match without `StartingDropships` holds the default
//! value and hashes as before.

use std::hash::{Hash, Hasher};

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::general::DropshipDeliveryMode;
use crate::rules::ruleset::{GeneralRules, RuleSet};
use crate::sim::credit_income;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};

/// `DropshipLoadoutClass DropshipLoadouts[3]` in each House.
pub const MAX_DROPSHIPS: usize = 3;
/// Frames between the engine's own dropships, so each has left the landing
/// before the next comes: 20 seconds at 30 frames a second.
const DEFAULT_DROPSHIP_INTERVAL: u64 = 600;
/// `DropshipLoadoutClass::MAX_ENTRIES`.
pub const SLOTS_PER_DROPSHIP: usize = 5;
/// `Dropship_Screen`'s `_minimum_cost`: without `AllowableUnits`, a type
/// must cost more than this to be offered.
const MINIMUM_COST: i32 = 10;
/// The types a loadout record can name: its higher values are the empty
/// slot, the fixed unit and the initial units ([`decode_slot_picks`]).
const MAX_CANDIDATES: usize = 200;

/// One unit type a loadout can carry: the registry and the type's ID.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LoadoutType {
    pub category: ObjectCategory,
    pub id: String,
}

impl LoadoutType {
    pub fn of(object: &ObjectType) -> Self {
        Self {
            category: object.category,
            id: object.id.clone(),
        }
    }

    pub fn object<'r>(&self, rules: &'r RuleSet) -> Option<&'r ObjectType> {
        rules.object_in_category(self.category, &self.id)
    }

    /// `TechnoTypeClass::Raw_Cost`, the price the screen charges.
    pub fn cost(&self, rules: &RuleSet) -> i32 {
        self.object(rules)
            .map_or(0, |object| rules.type_cost(object))
    }
}

/// VERA: a House whose players have said nothing for this long while they
/// choose has lost them all (`DropshipLoadouts::choosing`). Their games say so
/// every few seconds, and as long a silence ends the other waits of a match
/// for them (docs/en/Networking.md, "Missing players").
const DROPPED_OUT_MS: u32 = 30_000;

/// One House's three dropships and `CurrentDropship`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct HouseLoadout {
    house: InternedId,
    ships: [Vec<LoadoutType>; MAX_DROPSHIPS],
    current: u8,
    /// The start position it is delivered at, as found when it was accepted.
    #[serde(default)]
    start: Option<u32>,
}

/// VERA: the loadout phase. The screens are part of the match, offline too:
/// frames keep flowing so the players' loadout events travel, but no world
/// Logic runs until every player is ready (or the countdown ran out) and the
/// start countdown has passed. Then every timer that started with the
/// scenario is delayed by the phase's length, so the battle times its
/// triggers as if the phase had not been.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
struct LoadoutPhase {
    /// Frames the phase has run.
    frames: u32,
    /// How long they took. Each counts its own length, so the countdowns
    /// keep to real seconds when the match's speed changes.
    elapsed_ms: u32,
    /// `elapsed_ms` when every player was ready.
    ready_at_ms: Option<u32>,
}

/// Where the loadout phase's shared countdown stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadoutCountdown {
    /// The players choose: milliseconds left, `None` for a player who
    /// chooses alone with `DropshipWait=All`.
    Choosing(Option<u32>),
    /// Everyone is ready: milliseconds to the battle.
    Starting(u32),
}

impl LoadoutPhase {
    /// `limited`: whether `DropshipCountdown` limits the choosing
    /// ([`Simulation::dropship_choosing_limited`]).
    fn countdown(&self, general: &GeneralRules, limited: bool) -> LoadoutCountdown {
        let left = |seconds: i32, since: u32| {
            (seconds.max(0) as u32)
                .saturating_mul(1000)
                .saturating_sub(self.elapsed_ms.saturating_sub(since))
        };
        match self.ready_at_ms {
            Some(ready) => {
                LoadoutCountdown::Starting(left(general.dropship_start_countdown, ready))
            }
            None => {
                LoadoutCountdown::Choosing(limited.then(|| left(general.dropship_countdown, 0)))
            }
        }
    }
}

/// A House's pre-placed units, per dropship: fixed ones first, then the
/// initial ones (VERA `DropshipNFixedUnits` and `DropshipNInitialUnits`,
/// after PR 2270's `DropshipN.FixedUnits` and `.InitialUnits`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Preset {
    pub fixed: [Vec<LoadoutType>; MAX_DROPSHIPS],
    pub initial: [Vec<LoadoutType>; MAX_DROPSHIPS],
}

/// Where a slot's unit came from.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SlotOrigin {
    /// Bought on the screen (or nothing there).
    #[default]
    Bought,
    /// A fixed unit: free, never sold or moved.
    Fixed,
    /// The House's initial unit `n` (ship order): free until sold, then its
    /// price is refunded.
    Initial(u8),
}

/// One slot of a loadout record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotPick {
    Empty,
    Bought(LoadoutType),
    Fixed,
    Initial(u8),
}

/// A positional loadout record's entries: entry `k` is slot `k`. 255 is an
/// empty slot, 254 a fixed unit, 200..=253 the House's initial unit
/// n - 200; any other index names a candidate, and one naming none is empty.
pub fn decode_slot_picks(picks: &[u8], candidates: &[LoadoutType]) -> Vec<SlotPick> {
    picks
        .iter()
        .map(|&index| match index {
            255 => SlotPick::Empty,
            254 => SlotPick::Fixed,
            200..=253 => SlotPick::Initial(index - 200),
            index => candidates
                .get(usize::from(index))
                .cloned()
                .map_or(SlotPick::Empty, SlotPick::Bought),
        })
        .collect()
}

/// What one player's client has sent in the loadout phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct SenderRecords {
    sender: i8,
    /// The 0x38 and 0x39 records that have executed.
    count: u32,
    /// Its 0x38 confirmed its House's loadout.
    continued: bool,
}

/// The scenario's loadout keys and every House's loadouts.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DropshipLoadouts {
    /// Houses whose country sets its own `DropshipAllowableUnits`, with
    /// the resolved list and maximums.
    #[serde(default)]
    house_lists: Vec<(InternedId, Vec<LoadoutType>, Vec<i32>)>,
    /// Houses with pre-placed units (`DropshipNFixedUnits`,
    /// `DropshipNInitialUnits`), resolved per dropship.
    #[serde(default)]
    presets: Vec<(InternedId, Preset)>,
    /// Houses with their own carriers: per dropship the aircraft ID that
    /// brings it, and the largest `Size=` it carries (-1 no limit).
    #[serde(default)]
    carriers: Vec<(
        InternedId,
        [Option<String>; MAX_DROPSHIPS],
        [i32; MAX_DROPSHIPS],
    )>,
    /// The loadout phase while it runs.
    #[serde(default)]
    phase: Option<LoadoutPhase>,
    /// Each player's picks while the phase runs, in House order: the last
    /// 0x39 draft, then the accepted loadout. The countdown's end accepts
    /// the draft; observers, watchers and replays show it.
    #[serde(default)]
    drafts: Vec<(InternedId, LoadoutDraft)>,
    /// What each player has sent while the phase runs, in sender order. A
    /// player who shares a House sees by it that their own picks have
    /// arrived, and who confirmed the loadout.
    #[serde(default)]
    heard: Vec<SenderRecords>,
    /// When a player of each House last said that they still choose, in the
    /// phase's time and in House order. In relay-ordered play their games do
    /// so every few seconds, so the others need not wait out the countdown
    /// for a player who dropped out. Empty where no game says so: offline,
    /// in direct play, and in recordings from before games did.
    #[serde(default)]
    choosing: Vec<(InternedId, u32)>,
    /// The closed phase's length in frames; 0 without one.
    #[serde(default)]
    phase_length: u32,
    allowable: Vec<LoadoutType>,
    maximums: Vec<i32>,
    /// The scenario's settings: the native `StartingDropships` and, while
    /// Phobos plays, its `[Basic]` keys.
    scenario: LoadoutSettings,
    /// Houses whose country sets its own Phobos keys, with the result.
    house_settings: Vec<(InternedId, LoadoutSettings)>,
    houses: Vec<HouseLoadout>,
}

/// All of it, but `choosing` only once a game has said so: until then the
/// checksum is the one older recordings hold.
impl Hash for DropshipLoadouts {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        let Self {
            house_lists,
            presets,
            carriers,
            phase,
            drafts,
            heard,
            choosing,
            phase_length,
            allowable,
            maximums,
            scenario,
            house_settings,
            houses,
        } = self;
        (house_lists, presets, carriers, phase, drafts, heard).hash(hasher);
        (phase_length, allowable, maximums).hash(hasher);
        (scenario, house_settings, houses).hash(hasher);
        if !choosing.is_empty() {
            choosing.hash(hasher);
        }
    }
}

/// What one House's loadout plays with.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct LoadoutSettings {
    /// 0 to 3.
    starting_dropships: u8,
    /// Phobos `DropshipLoadout.Money` when 0 or more: a separate budget.
    budget: Option<i32>,
    /// Phobos `DropshipLoadout.CostMultiplier` as `f64` bits; 0 stands for
    /// the default 1.0, so a default value hashes and saves as before.
    cost_multiplier_bits: u64,
    /// Phobos `DropshipLoadout.OpenAtStart` turned off.
    no_open_at_start: bool,
    /// Phobos `DropshipLoadout.AddUnusedMoneyToPlayer`.
    add_unused_money: bool,
}

/// The most a budget or a price may be, so that no sum of refunds and
/// purchases leaves `i32`.
const MAX_BUDGET: i32 = 1_000_000_000;
const MAX_PRICE: i32 = 10_000_000;

impl LoadoutSettings {
    fn of(
        native_starting_dropships: Option<i32>,
        phobos: Option<crate::rules::phobos_dropship_loadout::DropshipLoadoutLayer>,
    ) -> Self {
        let multiplier = phobos.map_or(1.0, |phobos| phobos.cost_multiplier());
        Self {
            starting_dropships: phobos
                .and_then(|phobos| phobos.starting_dropships())
                .or(native_starting_dropships)
                .unwrap_or(0)
                .clamp(0, MAX_DROPSHIPS as i32) as u8,
            budget: phobos
                .and_then(|phobos| phobos.budget())
                .map(|budget| budget.min(MAX_BUDGET)),
            cost_multiplier_bits: if multiplier == 1.0 {
                0
            } else if multiplier == 0.0 {
                // All-zero bits mean the default price in saves. Signed
                // zero keeps a free loadout distinct at the same field width.
                (-0.0_f64).to_bits()
            } else {
                multiplier.to_bits()
            },
            no_open_at_start: phobos.is_some_and(|phobos| !phobos.open_at_start()),
            add_unused_money: phobos.is_some_and(|phobos| phobos.add_unused_money_to_player()),
        }
    }

    pub const fn starting_dropships(&self) -> u8 {
        self.starting_dropships
    }

    fn cost_multiplier(&self) -> f64 {
        if self.cost_multiplier_bits == 0 {
            1.0
        } else {
            f64::from_bits(self.cost_multiplier_bits)
        }
    }

    /// What a pick costs on the screen: `Raw_Cost`, times Phobos's
    /// `DropshipLoadout.CostMultiplier` rounded and never below 0
    /// (`DropshipLoadoutClass::GetUnitCost` in PR 2270).
    pub fn price(&self, ty: &LoadoutType, rules: &RuleSet) -> i32 {
        let cost = ty.cost(rules);
        let multiplier = self.cost_multiplier();
        if multiplier == 1.0 {
            return cost.clamp(-MAX_PRICE, MAX_PRICE);
        }
        ((f64::from(cost) * multiplier).round() as i32).clamp(0, MAX_PRICE)
    }
}

/// What a lone dropship team gets from its House's loadout
/// (Tiberian Sun `Do_Reinforcements`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropshipDelivery {
    /// No loadout applies: an ordinary team.
    Ordinary,
    /// The next dropship is empty: no reinforcement. It stays the next one
    /// unless a later one holds units.
    Empty,
    /// The next dropship's cargo; the House moves on to its next dropship.
    Cargo(Vec<LoadoutType>),
}

/// The -1 padding `Read_INI_Basic` means to give every `AllowableUnits`
/// entry without a maximum. gamemd's loop (`0x0068A656..0x0068A6C8`)
/// recounts the gap after each append and stops halfway; this pads it all.
pub fn pad_maximums(maximums: &[i32], unit_count: usize) -> Vec<i32> {
    let mut padded = maximums.to_vec();
    if padded.len() < unit_count {
        padded.resize(unit_count, -1);
    }
    padded
}

impl DropshipLoadouts {
    /// The map's `[Basic]` keys, resolved against the match's rules.
    /// `Get_TechnoType_List @ 0x004764F0` keeps the first TechnoType whose ID
    /// matches each token without case and drops unknown names. VERA offers
    /// only infantry and vehicles (ModEnc's documented limit): a building or
    /// aircraft name drops out too.
    ///
    /// While Phobos plays, its `[Basic] DropshipLoadout.*` keys
    /// (`rules::phobos_dropship_loadout`) override the starting dropships and
    /// add the budget, cost multiplier and `OpenAtStart`.
    ///
    /// `house_types` names each House's country (`HouseClass+0x34`), whose
    /// own Phobos keys override `[Basic]`'s for that House.
    pub fn from_basic(
        basic: &crate::map::basic::BasicSection,
        rules: &RuleSet,
        house_types: &[(InternedId, &str)],
    ) -> Self {
        let keys = rules.dropship_loadout();
        let phobos = rules.phobos();
        let scenario = LoadoutSettings::of(basic.starting_dropships, Some(keys.scenario(phobos)));
        let house_settings = house_types
            .iter()
            .filter_map(|&(house, country)| {
                let settings = LoadoutSettings::of(
                    basic.starting_dropships,
                    Some(keys.country(country, phobos)),
                );
                (settings != scenario).then_some((house, settings))
            })
            .collect();
        let unit = |name: &String| {
            rules
                .object(name)
                .filter(|object| {
                    matches!(
                        object.category,
                        ObjectCategory::Infantry | ObjectCategory::Vehicle
                    )
                })
                .map(LoadoutType::of)
        };
        let units =
            |names: &[String]| -> Vec<LoadoutType> { names.iter().filter_map(unit).collect() };
        // Each maximum belongs to the name at its place in the list, so a
        // name that drops out takes its own along.
        let resolve =
            |names: &[String], maximums: Option<&[i32]>| -> (Vec<LoadoutType>, Vec<i32>) {
                names
                    .iter()
                    .zip(pad_maximums(maximums.unwrap_or(&[]), names.len()))
                    .filter_map(|(name, maximum)| Some((unit(name)?, maximum)))
                    .unzip()
            };
        // VERA `[General] DropshipAllowableUnits` replaces `[Basic]`'s list.
        let (allowable, maximums) = match keys.general_units() {
            Some(list) => resolve(&list.units, list.maximums.as_deref()),
            None => resolve(
                basic.allowable_units.as_deref().unwrap_or(&[]),
                basic.allowable_unit_maximums.as_deref(),
            ),
        };
        let presets = house_types
            .iter()
            .filter_map(|&(house, country)| {
                let names = keys.preset(country)?;
                let resolved = |names: &Option<Vec<String>>| {
                    names.as_ref().map(|names| units(names)).unwrap_or_default()
                };
                let preset = Preset {
                    fixed: std::array::from_fn(|ship| resolved(&names.fixed[ship])),
                    initial: std::array::from_fn(|ship| resolved(&names.initial[ship])),
                };
                Some((house, preset))
            })
            .collect();
        let carriers = house_types
            .iter()
            .filter_map(|&(house, country)| {
                let names = keys.carriers(country)?;
                let carrier: [Option<String>; MAX_DROPSHIPS] = std::array::from_fn(|ship| {
                    names
                        .carriers
                        .as_ref()?
                        .get(ship)
                        .and_then(|name| rules.object(name))
                        .filter(|object| object.category == ObjectCategory::Aircraft)
                        .map(|object| object.id.clone())
                });
                // PR 2270 GetCarrierSizeLimit: 0 takes the carrier's own
                // SizeLimit=, a missing entry is no limit.
                let sizes = names.limits.unwrap_or_default();
                let limits = std::array::from_fn(|ship| match sizes.get(ship) {
                    Some(0) => carrier[ship]
                        .as_deref()
                        .and_then(|id| rules.object(id))
                        .map_or(-1, |object| object.size_limit as i32),
                    Some(&limit) => limit,
                    None => -1,
                });
                Some((house, carrier, limits))
            })
            .collect();
        let house_lists = house_types
            .iter()
            .filter_map(|&(house, country)| {
                // The country's own list, else its side section's list.
                let list = keys.units(country)?;
                let (units, maximums) = resolve(&list.units, list.maximums.as_deref());
                Some((house, units, maximums))
            })
            .collect();
        Self {
            house_lists,
            presets,
            carriers,
            allowable,
            maximums,
            scenario,
            house_settings,
            houses: Vec::new(),
            phase: None,
            drafts: Vec::new(),
            choosing: Vec::new(),
            heard: Vec::new(),
            phase_length: 0,
        }
    }

    /// The settings `house` plays with.
    pub fn settings(&self, house: InternedId) -> LoadoutSettings {
        self.house_settings
            .iter()
            .find(|(owner, _)| *owner == house)
            .map_or(self.scenario, |(_, settings)| *settings)
    }

    /// Scenario `StartingDropships`, 0 to 3.
    pub const fn starting_dropships(&self) -> u8 {
        self.scenario.starting_dropships
    }

    /// Whether any House has dropships: the delivery is on.
    pub fn enabled(&self) -> bool {
        self.scenario.starting_dropships > 0
            || self
                .house_settings
                .iter()
                .any(|(_, settings)| settings.starting_dropships > 0)
    }

    /// Whether `house`'s screen opens before the first frame: it has
    /// dropships and Phobos's `OpenAtStart` does not say no.
    pub fn opens_at_start(&self, house: InternedId) -> bool {
        let settings = self.settings(house);
        settings.starting_dropships > 0 && !settings.no_open_at_start
    }

    /// What `ty` costs `house` ([`LoadoutSettings::price`]).
    pub fn price(&self, house: InternedId, ty: &LoadoutType, rules: &RuleSet) -> i32 {
        self.settings(house).price(ty, rules)
    }

    /// `DropshipLoadoutClass::Get_Allowable_Index @ 0x004B6BF0`: the
    /// `AllowableUnits` entry that limits `ty`, if its maximum is not -1.
    fn allowable_index(&self, house: InternedId, ty: &LoadoutType) -> Option<usize> {
        let (allowable, maximums) = self.lists(house);
        allowable
            .iter()
            .zip(maximums)
            .position(|(allowed, &maximum)| allowed == ty && maximum != -1)
    }

    /// `house`'s unit list and maximums: its country's own, its side
    /// section's, else the scenario's.
    fn lists(&self, house: InternedId) -> (&[LoadoutType], &[i32]) {
        self.house_lists
            .iter()
            .find(|(owner, _, _)| *owner == house)
            .map_or((&self.allowable, &self.maximums), |(_, units, maximums)| {
                (units, maximums)
            })
    }

    /// The types the screen offers `house`, in `Dropship_Screen`'s order
    /// (`0x004B6FB0..0x004B70D8` in the decompiled screen): the
    /// `AllowableUnits` entries the House's country owns with a maximum other
    /// than 0, else every infantry then vehicle type at or below the House's
    /// tech level, owned by its country, not civilian infantry, with a Level
    /// other than -1 and costing more than 10.
    pub fn candidates(
        &self,
        rules: &RuleSet,
        interner: &StringInterner,
        houses: &Houses,
        house: InternedId,
    ) -> Vec<LoadoutType> {
        let Some(state) = houses.get(&house) else {
            return Vec::new();
        };
        // `1 << HouseTypes.ID(PlayerPtr->Class)`: the House type's bit.
        let country_mask = rules
            .country_index(interner.resolve(state.house_type_id()))
            .map_or(0, |index| 1u32.checked_shl(u32::from(index.0)).unwrap_or(0));
        let owned = |object: &ObjectType| {
            object.owner_mask(rules) & country_mask != 0
                && house_requirements_met(object, rules, state, country_mask)
        };
        let (allowable, maximums) = self.lists(house);
        if !allowable.is_empty() {
            return allowable
                .iter()
                .zip(maximums)
                .filter(|(ty, maximum)| **maximum != 0 && ty.object(rules).is_some_and(owned))
                .map(|(ty, _)| ty.clone())
                .collect();
        }
        let tech_level = state.tech_level();
        rules
            .infantry_ids
            .iter()
            .map(|id| (ObjectCategory::Infantry, id))
            .chain(
                rules
                    .vehicle_ids
                    .iter()
                    .map(|id| (ObjectCategory::Vehicle, id)),
            )
            .filter_map(|(category, id)| rules.object_in_category(category, id))
            .filter(|object| {
                object.tech_level <= tech_level
                    && !(object.category == ObjectCategory::Infantry
                        && object.techno_category
                            == crate::rules::object_type::TechnoTypeCategory::Civilian)
                    && object.tech_level != -1
                    && rules.type_cost(object) > MINIMUM_COST
                    && owned(object)
            })
            .map(LoadoutType::of)
            .collect()
    }

    /// The money `house` spends on its loadout: the separate
    /// `DropshipLoadout.Money` budget, else the House's available money
    /// (`Dropship_Screen` reads `Available_Money`).
    pub fn spending_money(&self, houses: &Houses, house: InternedId) -> i32 {
        self.settings(house)
            .budget
            .unwrap_or_else(|| credit_income::available_money(houses, house))
            .min(MAX_BUDGET)
    }

    /// A fresh pick list for `house`'s screen.
    pub fn draft(&self, houses: &Houses, house: InternedId) -> LoadoutDraft {
        let settings = self.settings(house);
        let slots = usize::from(settings.starting_dropships) * SLOTS_PER_DROPSHIP;
        let limits = self
            .carriers
            .iter()
            .find(|(owner, _, _)| *owner == house)
            .map_or([-1; MAX_DROPSHIPS], |(_, _, limits)| *limits);
        let mut draft = LoadoutDraft {
            limits,
            slots: vec![None; slots],
            origins: vec![SlotOrigin::Bought; slots],
            settings,
            // VERA: each House counts its own picks against the maximums.
            // Tiberian Sun kept one count for the scenario's single player.
            counts: vec![0; self.lists(house).1.len()],
            house,
            money: self.spending_money(houses, house).max(0),
        };
        // Pre-placed units fill each dropship's first slots, fixed first;
        // they cost nothing. Initial ones count toward their maximums.
        if let Some((_, preset)) = self.presets.iter().find(|(owner, _)| *owner == house) {
            let mut initial = 0u8;
            for ship in 0..usize::from(settings.starting_dropships) {
                let fixed = preset.fixed[ship].iter().map(|ty| (ty, SlotOrigin::Fixed));
                let initials = preset.initial[ship].iter().map(|ty| {
                    initial = initial.saturating_add(1);
                    (ty, SlotOrigin::Initial(initial - 1))
                });
                // Only units that fit get an index in the shared record.
                let units = fixed.chain(initials).take(SLOTS_PER_DROPSHIP);
                for (offset, (ty, origin)) in units.enumerate() {
                    let slot = ship * SLOTS_PER_DROPSHIP + offset;
                    if origin != SlotOrigin::Fixed
                        && let Some(count) = draft.count_mut(self, ty)
                    {
                        *count += 1;
                    }
                    draft.slots[slot] = Some(ty.clone());
                    draft.origins[slot] = origin;
                }
            }
        }
        draft
    }

    /// Accept `slots` as `house`'s loadout, as Space does on the screen: slot
    /// `k` rides in dropship `k / 5`. Each pick is checked again: one that is
    /// not among `candidates`, or that the limits or the money refuse
    /// ([`LoadoutDraft::place`]), is left out. A House commits once. Returns
    /// the picks kept.
    pub fn commit(
        &mut self,
        house: InternedId,
        slots: &[SlotPick],
        candidates: &[LoadoutType],
        rules: &RuleSet,
        houses: &mut Houses,
    ) -> usize {
        let settings = self.settings(house);
        if settings.starting_dropships == 0 || self.has_committed(house) {
            return 0;
        }
        let draft = self.rebuild(houses, house, slots, candidates, rules);
        // What the draft's money moved by: purchases, less refunds of the
        // initial units sold. Pre-placed units cost nothing.
        let spent = self.draft(houses, house).money - draft.money;
        match settings.budget {
            None if spent > 0 => credit_income::spend_money(houses, house, spent),
            None if spent < 0 => credit_income::add_credits(houses, house, -spent),
            // Phobos `AddUnusedMoneyToPlayer`: the unspent budget is the
            // House's (`DropshipLoadoutClass` on accept in PR 2270).
            Some(_) if settings.add_unused_money && draft.money > 0 => {
                credit_income::add_credits(houses, house, draft.money);
            }
            _ => {}
        }
        let mut loadout = HouseLoadout {
            house,
            ..HouseLoadout::default()
        };
        for (index, pick) in draft.slots.iter().enumerate() {
            if let Some(pick) = pick {
                loadout.ships[index / SLOTS_PER_DROPSHIP].push(pick.clone());
            }
        }
        let kept = draft.picks().count();
        // The accepted slots stay on show, with the money left then.
        if self.phase.is_some() {
            self.set_draft(house, draft);
        }
        self.insert_house(loadout);
        kept
    }

    /// `slots` laid on `house`'s fresh draft as [`Self::commit`] accepts
    /// them: the pre-placed draft, emptied of all but its fixed units (an
    /// initial unit's price comes back), then rebuilt from the record: an
    /// initial unit kept costs nothing, one sold was refunded.
    pub fn rebuild(
        &self,
        houses: &Houses,
        house: InternedId,
        slots: &[SlotPick],
        candidates: &[LoadoutType],
        rules: &RuleSet,
    ) -> LoadoutDraft {
        let mut draft = self.draft(houses, house);
        let initials: Vec<(LoadoutType, u8, usize)> = (0..draft.slots.len())
            .filter_map(|slot| match draft.origins[slot] {
                SlotOrigin::Initial(n) => {
                    Some((draft.slots[slot].clone()?, n, slot / SLOTS_PER_DROPSHIP))
                }
                _ => None,
            })
            .collect();
        for slot in 0..draft.slots.len() {
            draft.clear(self, rules, slot);
        }
        // The initial units first, which no maximum refuses: the units
        // bought count against the maximums after them, in any slot order.
        let mut used = Vec::new();
        for (slot, pick) in slots.iter().enumerate() {
            if let SlotPick::Initial(n) = pick
                && !used.contains(n)
                && let Some((ty, _, home)) = initials.iter().find(|(_, index, _)| index == n)
                && draft.slots.get(slot).is_some_and(Option::is_none)
                && (slot / SLOTS_PER_DROPSHIP == *home || draft.can_hold(slot, ty, rules))
            {
                draft.fill(self, rules, slot, ty);
                draft.origins[slot] = SlotOrigin::Initial(*n);
                used.push(*n);
            }
        }
        for (slot, pick) in slots.iter().enumerate() {
            if let SlotPick::Bought(ty) = pick
                && candidates.contains(ty)
            {
                draft.place(self, rules, slot, ty);
            }
        }
        draft
    }

    /// `house`'s last draft or accepted loadout while the phase runs, if it
    /// has sent any.
    pub fn sent_draft(&self, house: InternedId) -> Option<&LoadoutDraft> {
        self.drafts
            .iter()
            .find(|(owner, _)| *owner == house)
            .map(|(_, draft)| draft)
    }

    /// `sender`'s 0x39, or its 0x38 (`continued`), has executed.
    pub(crate) fn hear(&mut self, sender: i8, continued: bool) {
        let index = self.heard.partition_point(|entry| entry.sender < sender);
        if self
            .heard
            .get(index)
            .is_none_or(|entry| entry.sender != sender)
        {
            let entry = SenderRecords {
                sender,
                count: 0,
                continued: false,
            };
            self.heard.insert(index, entry);
        }
        let entry = &mut self.heard[index];
        entry.count += 1;
        entry.continued |= continued;
    }

    /// A player of `house` says that they still choose.
    pub(crate) fn still_choosing(&mut self, house: InternedId) {
        let Some(phase) = self.phase else {
            return;
        };
        let index = self.choosing.partition_point(|(owner, _)| *owner < house);
        match self.choosing.get_mut(index) {
            Some(entry) if entry.0 == house => entry.1 = phase.elapsed_ms,
            _ => self.choosing.insert(index, (house, phase.elapsed_ms)),
        }
    }

    /// Whether `house`, whose players had not confirmed by `elapsed_ms` of
    /// the phase, has lost them all.
    fn dropped_out(&self, house: InternedId, elapsed_ms: u32) -> bool {
        let last_ms = self
            .choosing
            .iter()
            .find(|(owner, _)| *owner == house)
            .map_or(0, |(_, at_ms)| *at_ms);
        !self.choosing.is_empty() && elapsed_ms.saturating_sub(last_ms) >= DROPPED_OUT_MS
    }

    /// How many of `sender`'s loadout records have executed.
    pub fn records_heard(&self, sender: i8) -> u32 {
        self.heard
            .iter()
            .find(|entry| entry.sender == sender)
            .map_or(0, |entry| entry.count)
    }

    /// The players who confirmed a loadout themselves, by sender.
    pub fn continued_senders(&self) -> impl Iterator<Item = i8> + '_ {
        self.heard
            .iter()
            .filter(|entry| entry.continued)
            .map(|entry| entry.sender)
    }

    fn set_draft(&mut self, house: InternedId, draft: LoadoutDraft) {
        let index = self.drafts.partition_point(|(owner, _)| *owner < house);
        match self.drafts.get_mut(index) {
            Some(entry) if entry.0 == house => entry.1 = draft,
            _ => self.drafts.insert(index, (house, draft)),
        }
    }

    /// Keep the House loadouts in House order, so the saved and hashed state
    /// does not depend on which player's event arrived first.
    fn insert_house(&mut self, loadout: HouseLoadout) -> usize {
        let index = self
            .houses
            .partition_point(|entry| entry.house < loadout.house);
        self.houses.insert(index, loadout);
        index
    }

    /// How many frames the closed loadout phase ran; 0 without one. The
    /// battle's first frame is this tick.
    pub const fn phase_length(&self) -> u32 {
        self.phase_length
    }

    /// The aircraft that brings `house`'s dropship `ship`, when its rules
    /// name one (`DropshipCarriers`).
    pub fn carrier(&self, house: InternedId, ship: usize) -> Option<&str> {
        self.carriers
            .iter()
            .find(|(owner, _, _)| *owner == house)
            .and_then(|(_, carriers, _)| carriers.get(ship)?.as_deref())
    }

    /// The index of the dropship `take_next` handed out last for `house`.
    pub fn last_taken(&self, house: InternedId) -> Option<usize> {
        let entry = self.houses.iter().find(|entry| entry.house == house)?;
        usize::from(entry.current).checked_sub(1)
    }

    /// Whether `house` already accepted a loadout, so the screen does not
    /// open again and a second commit is refused.
    pub fn has_committed(&self, house: InternedId) -> bool {
        self.houses.iter().any(|entry| entry.house == house)
    }

    /// The start position `house`'s accepted loadout is delivered at.
    fn start_slot(&self, house: InternedId) -> Option<u32> {
        self.houses.iter().find(|entry| entry.house == house)?.start
    }

    /// `house`'s loadout of dropship `ship`, for the screen and tests.
    pub fn loadout(&self, house: InternedId, ship: usize) -> &[LoadoutType] {
        self.houses
            .iter()
            .find(|entry| entry.house == house)
            .and_then(|entry| entry.ships.get(ship))
            .map_or(&[], Vec::as_slice)
    }

    /// Phobos action 901's cargo: `house`'s loadout of dropship `ship`, if it
    /// holds anything, emptied unless `persistent` (`PersistentCargo`). It
    /// does not move `CurrentDropship`.
    pub fn take_ship(
        &mut self,
        house: InternedId,
        ship: usize,
        persistent: bool,
    ) -> Option<Vec<LoadoutType>> {
        if ship >= usize::from(self.settings(house).starting_dropships) {
            return None;
        }
        let entry = self.houses.iter_mut().find(|entry| entry.house == house)?;
        let cargo = entry.ships.get_mut(ship)?;
        if cargo.is_empty() {
            return None;
        }
        Some(if persistent {
            cargo.clone()
        } else {
            std::mem::take(cargo)
        })
    }

    /// Dropship `ship`'s cargo, taken with [`Self::take_ship`], back aboard:
    /// the aircraft that would bring it could not arrive.
    pub fn return_ship(&mut self, house: InternedId, ship: usize, cargo: Vec<LoadoutType>) {
        if let Some(aboard) = self
            .houses
            .iter_mut()
            .find(|entry| entry.house == house)
            .and_then(|entry| entry.ships.get_mut(ship))
        {
            *aboard = cargo;
        }
    }

    /// Tiberian Sun `Do_Reinforcements` for a team of one dropship class
    /// owned by `house`. Below its third dropship, an empty loadout refuses
    /// the reinforcement; a full one hands its cargo over and moves on.
    /// Tiberian Sun tested the human player's loadout for emptiness but
    /// delivered the team House's; VERA uses the team House's for both.
    /// Its screen filled the slots in order, so an empty dropship was the
    /// last one. Here a drag can leave one empty before a loaded one: it
    /// misses its own landing only, and the next one brings the units.
    /// Off while `StartingDropships` is 0, as YR never delivers a loadout.
    pub fn take_next(&mut self, house: InternedId) -> DropshipDelivery {
        if !self.enabled() {
            return DropshipDelivery::Ordinary;
        }
        // A House without a loadout has an empty dropship, which stays the
        // next one: its screen's commit is still open.
        let Some(entry) = self.houses.iter_mut().find(|entry| entry.house == house) else {
            return DropshipDelivery::Empty;
        };
        let current = usize::from(entry.current);
        let Some(ship) = entry.ships.get(current) else {
            return DropshipDelivery::Ordinary;
        };
        if ship.is_empty() {
            if entry.ships[current..].iter().any(|ship| !ship.is_empty()) {
                entry.current += 1;
            }
            return DropshipDelivery::Empty;
        }
        let cargo = ship.clone();
        entry.current += 1;
        DropshipDelivery::Cargo(cargo)
    }
}

/// Tiberian Sun's dropship is `DSHP`; VERA also takes any aircraft with
/// `IsDropship=yes`, as YR's rules have no `DSHP`.
pub fn is_dropship_type(id: &str, rules: &RuleSet) -> bool {
    rules
        .object_in_category(crate::rules::object_type::ObjectCategory::Aircraft, id)
        .is_some_and(|object| object.id.eq_ignore_ascii_case("DSHP") || object.is_dropship())
}

impl crate::sim::world::Simulation {
    /// The next dropship's delivery for `house`
    /// ([`DropshipLoadouts::take_next`]), for the team scripts' reinforcements.
    pub fn take_dropship_delivery(&mut self, house: InternedId) -> DropshipDelivery {
        self.session.dropship_loadouts_mut().take_next(house)
    }

    /// [`DropshipLoadouts::return_ship`], for the team scripts' reinforcements.
    pub fn return_dropship_ship(
        &mut self,
        house: InternedId,
        ship: usize,
        cargo: Vec<LoadoutType>,
    ) {
        self.session
            .dropship_loadouts_mut()
            .return_ship(house, ship, cargo);
    }

    /// Phobos action 901's cargo of dropship `ship` for `house`
    /// ([`DropshipLoadouts::take_ship`]).
    pub fn take_dropship_ship(
        &mut self,
        house: InternedId,
        ship: usize,
        persistent: bool,
    ) -> Option<Vec<LoadoutType>> {
        self.session
            .dropship_loadouts_mut()
            .take_ship(house, ship, persistent)
    }

    /// `Read_INI_Basic`'s dropship keys for a freshly read scenario, with
    /// each House's country for Phobos's HouseType keys.
    pub fn read_map_dropship_loadouts(
        &mut self,
        basic: &crate::map::basic::BasicSection,
        rules: &RuleSet,
    ) {
        let house_types: Vec<_> = self
            .houses
            .order()
            .iter()
            .filter_map(|&house| {
                let state = self.houses.get(&house)?;
                Some((house, self.interner.resolve(state.house_type_id())))
            })
            .collect();
        self.session
            .read_map_dropship_loadouts(basic, rules, &house_types);
    }

    /// The types the loadout screen offers `house`
    /// ([`DropshipLoadouts::candidates`]), less ships when the loadout lands
    /// at the player's start: they cannot leave a dropship, a parachute or a
    /// warp there.
    pub fn dropship_candidates(&self, rules: &RuleSet, house: InternedId) -> Vec<LoadoutType> {
        let mut types =
            self.session
                .dropship_loadouts()
                .candidates(rules, &self.interner, &self.houses, house);
        let lands_at_start = match rules.general.dropship_delivery {
            DropshipDeliveryMode::Default => self.uses_default_dropship(rules),
            DropshipDeliveryMode::Trigger => false,
            DropshipDeliveryMode::Paradrop | DropshipDeliveryMode::Chrono => true,
        };
        if lands_at_start {
            types.retain(|ty| ty.object(rules).is_none_or(|object| !object.naval));
        }
        if types.len() > MAX_CANDIDATES {
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| {
                log::warn!(
                    "Dropship loadout: {} units, and only the first {MAX_CANDIDATES} are \
                     offered; name the units with DropshipAllowableUnits",
                    types.len()
                );
            });
            types.truncate(MAX_CANDIDATES);
        }
        types
    }

    /// Whether the engine's own dropship ([`crate::map::default_dropship`])
    /// brings the loadouts: `DropshipDelivery=Default`, and no team of the
    /// map's own is one lone dropship. The AI file's teams do not count: no
    /// trigger of the map sends them.
    pub fn uses_default_dropship(&self, rules: &RuleSet) -> bool {
        use crate::map::default_dropship::is_team_type;
        use crate::rules::object_type::ObjectCategory;
        use crate::rules::team_ai_ini::TeamAiDefinitionSource;

        let definitions = self.team_script_vm.definitions();
        rules.general.dropship_delivery == DropshipDeliveryMode::Default
            && !definitions.team_types().any(|team| {
                !is_team_type(self.interner.resolve(team.id))
                    && definitions
                        .team_type_ini(team.id)
                        .is_none_or(|ini| ini.source == TeamAiDefinitionSource::Scenario)
                    && definitions
                        .task_force(team.task_force_id)
                        .is_some_and(|force| match force.entries.as_slice() {
                            [entry] if entry.member_type.category == ObjectCategory::Aircraft => {
                                is_dropship_type(self.interner.resolve(entry.member_type.id), rules)
                            }
                            _ => false,
                        })
            })
    }

    /// A fresh pick list for `house`'s loadout screen.
    pub fn dropship_draft(&self, house: InternedId) -> LoadoutDraft {
        self.session.dropship_loadouts().draft(&self.houses, house)
    }

    /// The players with a loadout: human Houses whose screen opens and that
    /// are not defeated, one who left the match included. Observer
    /// (spectator) Houses never choose a loadout.
    pub fn dropship_owners(&self) -> Vec<InternedId> {
        let loadouts = self.session.dropship_loadouts();
        self.houses
            .order()
            .iter()
            .copied()
            .filter(|&house| {
                self.houses
                    .get(&house)
                    .is_some_and(|state| state.is_player_seat() && !state.is_defeated())
                    && !self.session.is_observer_house(house)
                    && loadouts.opens_at_start(house)
            })
            .collect()
    }

    /// The players a loadout phase waits for: the owners still in the match.
    pub fn dropship_players(&self) -> Vec<InternedId> {
        let mut players = self.dropship_owners();
        players.retain(|house| {
            self.houses.get(house).is_some_and(|state| {
                // A lost connection only marks its House to die, and the
                // House update that ends it waits for the battle.
                !state.left_game() && !state.is_to_die()
            })
        });
        players
    }

    /// The owners a delivery serves: a player who left keeps the loadout
    /// confirmed for them, a House marked to die gets nothing.
    fn dropship_receivers(&self) -> Vec<InternedId> {
        let mut owners = self.dropship_owners();
        owners.retain(|house| {
            self.houses
                .get(house)
                .is_some_and(|state| !state.is_to_die())
        });
        owners
    }

    /// Opens the loadout phase before a match's first frame when a player has
    /// a screen to fill: online, LAN and offline alike, so a skirmish's
    /// replay records the choosing as an online one does.
    pub(crate) fn begin_dropship_phase(&mut self) {
        let loadouts = self.session.dropship_loadouts();
        if self.session.tick() != 0
            || loadouts.phase.is_some()
            || loadouts.phase_length != 0
            || !loadouts.enabled()
        {
            return;
        }
        let waiting = self
            .dropship_players()
            .into_iter()
            .any(|house| !self.session.dropship_loadouts().has_committed(house));
        if waiting {
            self.session.dropship_loadouts_mut().phase = Some(LoadoutPhase::default());
        }
    }

    /// Keep `house`'s picks so far (positional 0x39 entries, as 0x38 carries
    /// them). They move no money until [`Self::commit_dropship_slots`].
    pub(crate) fn draft_dropship_slots(
        &mut self,
        house: InternedId,
        picks: &[u8],
        rules: &RuleSet,
    ) {
        let candidates = self.dropship_candidates(rules, house);
        let slots = decode_slot_picks(picks, &candidates);
        let loadouts = self.session.dropship_loadouts();
        let draft = loadouts.rebuild(&self.houses, house, &slots, &candidates, rules);
        self.session.dropship_loadouts_mut().set_draft(house, draft);
    }

    /// A player changed `house`'s picks from `base` to `picks` (a 0x38 or
    /// 0x39 record). What a teammate changed meanwhile stays
    /// ([`LoadoutDraft::apply_change`]).
    pub(crate) fn change_dropship_slots(
        &mut self,
        house: InternedId,
        base: &[u8],
        picks: &[u8],
        rules: &RuleSet,
    ) {
        let candidates = self.dropship_candidates(rules, house);
        let now = self.dropship_picks(house).slot_picks();
        let mut base = decode_slot_picks(base, &candidates);
        base.resize(now.len(), SlotPick::Empty);
        if base == now {
            return self.draft_dropship_slots(house, picks, rules);
        }
        let picks = decode_slot_picks(picks, &candidates);
        let mut draft = self.dropship_picks(house);
        let loadouts = self.session.dropship_loadouts();
        draft.apply_change(loadouts, rules, &candidates, &base, &picks);
        self.session.dropship_loadouts_mut().set_draft(house, draft);
    }

    /// `house`'s picks as the match knows them while the phase runs: its
    /// last draft or accepted loadout, else its fresh draft.
    pub fn dropship_picks(&self, house: InternedId) -> LoadoutDraft {
        self.session
            .dropship_loadouts()
            .sent_draft(house)
            .cloned()
            .unwrap_or_else(|| self.dropship_draft(house))
    }

    /// Whether `DropshipCountdown` limits the choosing: always when several
    /// players choose, so that nobody away from the keyboard holds the others
    /// up. `DropshipWait=All` lifts the limit for a player alone.
    fn dropship_choosing_limited(&self, general: &GeneralRules) -> bool {
        !general.dropship_wait_all
            || self.session.shares_houses()
            || self.dropship_players().len() > 1
    }

    /// Where the shared countdown stands; `None` outside the loadout phase.
    pub fn dropship_countdown(&self, general: &GeneralRules) -> Option<LoadoutCountdown> {
        let phase = self.session.dropship_loadouts().phase?;
        Some(phase.countdown(general, self.dropship_choosing_limited(general)))
    }

    /// Whether the loadout phase holds the world this frame.
    pub fn dropship_phase_active(&self) -> bool {
        self.session.dropship_loadouts().phase.is_some()
    }

    /// Whether the loadout phase runs now or opens on the next frame: the
    /// loadout screen then holds no world of its own.
    pub fn dropship_phase_pending_or_active(&self) -> bool {
        let loadouts = self.session.dropship_loadouts();
        loadouts.phase.is_some()
            || (self.session.tick() == 0 && loadouts.phase_length == 0 && loadouts.enabled())
    }

    /// The match rate the loadout phase runs at, and a player's signs are
    /// counted in ([`crate::sim::stand_in`]). Network TIMING overrides the
    /// stored game speed; an invalid zero rate falls back to that speed.
    pub fn match_frames_per_second(&self) -> u32 {
        self.session
            .network_command_timing()
            .map(|timing| u32::from(timing.frames_per_second()))
            .filter(|&rate| rate > 0)
            .unwrap_or_else(|| {
                u32::from(crate::sim::game_options::frame_rate_for_game_speed(
                    self.session.game_options().game_speed,
                ))
            })
    }

    /// One completed phase frame: the players are ready once all committed,
    /// or when `DropshipCountdown` runs out ([`Self::dropship_choosing_limited`]),
    /// which accepts the picks each of the others had made; the phase closes
    /// `DropshipStartCountdown` seconds later. The picks of a player who left
    /// or lost the connection are accepted at once, and once the others are
    /// ready those of players who dropped out ([`DROPPED_OUT_MS`]).
    pub(crate) fn step_dropship_phase(&mut self, rules: &RuleSet) {
        let Some(mut phase) = self.session.dropship_loadouts().phase else {
            return;
        };
        phase.frames += 1;
        // A frame's length as the pacer keeps it, in whole milliseconds.
        phase.elapsed_ms += (1000 / self.match_frames_per_second()).max(1);
        let limited = self.dropship_choosing_limited(&rules.general);
        if let LoadoutCountdown::Choosing(left) = phase.countdown(&rules.general, limited) {
            let players = self.dropship_players();
            let (pending, gone): (Vec<_>, Vec<_>) = self
                .dropship_owners()
                .into_iter()
                .filter(|&house| !self.session.dropship_loadouts().has_committed(house))
                .partition(|house| players.contains(house));
            let loadouts = self.session.dropship_loadouts();
            let nobody_chooses = players.len() > pending.len()
                && pending
                    .iter()
                    .all(|&house| loadouts.dropped_out(house, phase.elapsed_ms));
            let ready = pending.is_empty() || left == Some(0) || nobody_chooses;
            let accepted = gone
                .into_iter()
                .chain(pending.into_iter().filter(|_| ready));
            for house in accepted {
                let picks = self.dropship_picks(house).slot_picks();
                self.commit_dropship_slots(house, &picks, rules);
            }
            if ready {
                phase.ready_at_ms = Some(phase.elapsed_ms);
            }
        }
        let closes = phase.countdown(&rules.general, limited) == LoadoutCountdown::Starting(0);
        let loadouts = self.session.dropship_loadouts_mut();
        if !closes {
            loadouts.phase = Some(phase);
            return;
        }
        loadouts.phase = None;
        loadouts.phase_length = phase.frames;
        loadouts.drafts.clear();
        loadouts.heard.clear();
        loadouts.choosing.clear();
        // The world starts now: every timer the scenario started counts from
        // here, and [`ScenarioSession::battle_frame`] leaves the phase out.
        // RESIDUAL: ore/ice growth, fog regrowth and Wasm module timers
        // count the phase.
        //
        // [`ScenarioSession::battle_frame`]: crate::sim::scenario_session::ScenarioSession::battle_frame
        let frames = phase.frames as i32;
        self.trigger_runtime.delay_timers(frames);
        for house in self.houses.values_mut() {
            house.delay_timers(frames);
        }
        self.map.crate_authority.delay_timers(frames);
        self.super_weapons.delay_charges(frames);
        crate::sim::credit_income::delay_cash_timers(&mut self.substrate, frames);
    }

    /// `DropshipDelivery=Paradrop` and `Chrono`: on the battle's first frame,
    /// the one after the closed loadout phase, every loadout arrives at its
    /// player's start. `Trigger` leaves it to the map; `Default` does too
    /// when the map has a dropship ([`Self::bring_default_dropships`]).
    /// Whether anything arrived.
    pub(crate) fn deliver_dropship_loadouts(
        &mut self,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> bool {
        let mode = rules.general.dropship_delivery;
        if mode == DropshipDeliveryMode::Default {
            return self.bring_default_dropships(rules, registry, effects);
        }
        let loadouts = self.session.dropship_loadouts();
        if !matches!(
            mode,
            DropshipDeliveryMode::Paradrop | DropshipDeliveryMode::Chrono
        ) || loadouts.phase.is_some()
            || loadouts.phase_length == 0
            || self.session.tick() != u64::from(loadouts.phase_length)
        {
            return false;
        }
        let mut delivered = false;
        for house in self.dropship_receivers() {
            let Some(cell) = self.dropship_start_cell(house) else {
                log::warn!(
                    "Dropship delivery: {} has no start to deliver to",
                    self.interner.resolve(house)
                );
                continue;
            };
            for ship in 0..MAX_DROPSHIPS {
                let cargo = self
                    .session
                    .dropship_loadouts()
                    .loadout(house, ship)
                    .to_vec();
                if cargo.is_empty() {
                    continue;
                }
                let arrived = if mode == DropshipDeliveryMode::Paradrop {
                    crate::sim::superweapon::paradrop::drop_loadout(
                        self, rules, house, &cargo, cell, effects,
                    )
                } else {
                    let cell = (cell.0 as i16, cell.1 as i16);
                    self.chrono_loadout_arrival(house, &cargo, cell, rules, registry, effects)
                };
                if arrived {
                    self.session
                        .dropship_loadouts_mut()
                        .take_ship(house, ship, false);
                    delivered = true;
                } else {
                    log::warn!(
                        "Dropship delivery: {}'s dropship {} could not arrive",
                        self.interner.resolve(house),
                        ship + 1
                    );
                }
            }
        }
        delivered
    }

    /// `DropshipDelivery=Default` on a map without a dropship team: the
    /// engine's own dropship ([`crate::map::default_dropship`]) brings each
    /// player's first loadout as the battle starts and the next ones
    /// [`DEFAULT_DROPSHIP_INTERVAL`] frames apart. Whether anything arrived.
    fn bring_default_dropships(
        &mut self,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> bool {
        let loadouts = self.session.dropship_loadouts();
        if loadouts.phase.is_some() || loadouts.phase_length == 0 {
            return false;
        }
        let Some(frame) = self
            .session
            .tick()
            .checked_sub(u64::from(loadouts.phase_length))
        else {
            return false;
        };
        let ship = (frame / DEFAULT_DROPSHIP_INTERVAL) as usize;
        if frame % DEFAULT_DROPSHIP_INTERVAL != 0
            || ship >= MAX_DROPSHIPS
            || !self.uses_default_dropship(rules)
        {
            return false;
        }
        let mut delivered = false;
        for house in self.dropship_receivers() {
            let loaded = |sim: &Self| {
                !sim.session
                    .dropship_loadouts()
                    .loadout(house, ship)
                    .is_empty()
            };
            if !loaded(self) {
                continue;
            }
            let slot = self.dropship_start_slot(house);
            let team = crate::map::default_dropship::team_type(slot);
            let team = self
                .interner
                .get(&team)
                .filter(|&id| self.team_script_vm.definitions().team_type(id).is_some());
            if let Some(team) = team {
                self.dropship_transport(team, ship as i32, false, None, rules, registry, effects);
            }
            if loaded(self)
                && let Some(cell) = self.dropship_start_cell(house)
            {
                // No team landed here: a campaign without a home waypoint, a
                // module's rules turned the loadout on, or the dropship found
                // no way in. Planes drop it.
                let cargo = self
                    .session
                    .dropship_loadouts()
                    .loadout(house, ship)
                    .to_vec();
                if crate::sim::superweapon::paradrop::drop_loadout(
                    self, rules, house, &cargo, cell, effects,
                ) {
                    self.session
                        .dropship_loadouts_mut()
                        .take_ship(house, ship, false);
                }
            }
            if loaded(self) {
                log::warn!(
                    "Dropship delivery: {}'s dropship {} could not arrive",
                    self.interner.resolve(house),
                    ship + 1
                );
            } else {
                delivered = true;
            }
        }
        delivered
    }

    /// The start position `house` plays from. Cooperative partners who share
    /// a House also hold the start they left free, so the one its base centre
    /// stands on counts first.
    fn dropship_start_slot(&self, house: InternedId) -> Option<u32> {
        // The base centre moves once the battle runs, and dropships land
        // until later: the start found as the loadout was accepted counts.
        let accepted = self.session.dropship_loadouts().start_slot(house);
        if accepted.is_some() {
            return accepted;
        }
        let centre = self.houses.get(&house)?.base_center();
        let on_centre = |slot: u32| {
            let cell = i32::try_from(slot)
                .ok()
                .and_then(|slot| self.session.waypoint_cell(slot));
            centre.is_some_and(|(x, y)| {
                cell.is_some_and(|(cx, cy)| {
                    i32::from(cx) == i32::from(x) && i32::from(cy) == i32::from(y)
                })
            })
        };
        let own = || {
            self.session
                .start_slot_houses()
                .iter()
                .filter(|&(_, &owner)| owner == house)
                .map(|(&slot, _)| slot)
        };
        own().find(|&slot| on_centre(slot)).or_else(|| own().next())
    }

    /// Where `house`'s loadout is delivered: its start position; without one
    /// (a campaign) its base centre, else the map's home waypoint.
    fn dropship_start_cell(&self, house: InternedId) -> Option<(u16, u16)> {
        const HOME: i32 = crate::map::default_dropship::HOME_WAYPOINT as i32;
        let waypoint = |index: i32| {
            let (x, y) = self
                .session
                .waypoint_is_valid(index)
                .then(|| self.session.waypoint_cell(index))
                .flatten()?;
            Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
        };
        self.dropship_start_slot(house)
            .and_then(|slot| waypoint(i32::try_from(slot).ok()?))
            .or_else(|| self.houses.get(&house)?.base_center())
            .or_else(|| waypoint(HOME))
    }

    /// Accept `house`'s picks, filling the slots in order
    /// ([`Self::commit_dropship_slots`]).
    pub fn commit_dropship_loadout(
        &mut self,
        house: InternedId,
        picks: &[LoadoutType],
        rules: &RuleSet,
    ) -> usize {
        let slots: Vec<_> = picks.iter().cloned().map(SlotPick::Bought).collect();
        self.commit_dropship_slots(house, &slots, rules)
    }

    /// Accept `house`'s slots ([`DropshipLoadouts::commit`]).
    pub fn commit_dropship_slots(
        &mut self,
        house: InternedId,
        picks: &[SlotPick],
        rules: &RuleSet,
    ) -> usize {
        let candidates = self.dropship_candidates(rules, house);
        let start = self.dropship_start_slot(house);
        let houses = &mut self.houses;
        let loadouts = self.session.dropship_loadouts_mut();
        let kept = loadouts.commit(house, picks, &candidates, rules, houses);
        if let Some(entry) = loadouts
            .houses
            .iter_mut()
            .find(|entry| entry.house == house)
        {
            entry.start = start;
        }
        kept
    }
}

/// VERA: the screen offers only what the House could build, so
/// `RequiredHouses=`, `ForbiddenHouses=` and `RequiresStolen*Tech=` apply on
/// top of `Owner=`, with the tests `CanBuild` makes (`0x004F7976..0x004F79E2`
/// stolen tech, `0x004F7A7D` the House masks, -1 skipping either mask).
/// gamemd's `Dropship_Screen` tests `Owner=` alone and offers the rest too;
/// this is a deliberate change from retail.
fn house_requirements_met(
    object: &ObjectType,
    rules: &RuleSet,
    house: &crate::sim::house_state::HouseState,
    house_bit: u32,
) -> bool {
    let required = object.required_houses_mask(rules);
    let forbidden = object.forbidden_houses_mask(rules);
    house.has_stolen_tech_for(object)
        && (required == u32::MAX || required & house_bit != 0)
        && (forbidden == u32::MAX || forbidden & house_bit == 0)
}

/// The screen's pick list: the local `selections`, `AllowableUnitCounts`
/// and `money` of `Dropship_Screen`. Slot `k` belongs to dropship `k / 5`;
/// a slot may stay empty between picks, as Phobos PR 2270's drag and drop
/// leaves them (`dropshipBayChosenUnitsLists`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LoadoutDraft {
    /// The House the draft is for: its unit list counts the maximums.
    house: InternedId,
    settings: LoadoutSettings,
    /// Per dropship, the largest `Size=` its carrier takes (-1 any).
    limits: [i32; MAX_DROPSHIPS],
    slots: Vec<Option<LoadoutType>>,
    /// Each slot's [`SlotOrigin`].
    origins: Vec<SlotOrigin>,
    counts: Vec<i32>,
    money: i32,
}

impl LoadoutDraft {
    /// Every slot, empty ones included.
    pub fn slots(&self) -> &[Option<LoadoutType>] {
        &self.slots
    }

    /// The picks in slot order.
    pub fn picks(&self) -> impl Iterator<Item = &LoadoutType> {
        self.slots.iter().flatten()
    }

    /// The record's slots: each unit as what it is.
    pub fn slot_picks(&self) -> Vec<SlotPick> {
        self.slots
            .iter()
            .zip(&self.origins)
            .map(|(slot, origin)| match (slot, origin) {
                (None, _) => SlotPick::Empty,
                (Some(_), SlotOrigin::Fixed) => SlotPick::Fixed,
                (Some(_), SlotOrigin::Initial(n)) => SlotPick::Initial(*n),
                (Some(ty), SlotOrigin::Bought) => SlotPick::Bought(ty.clone()),
            })
            .collect()
    }

    /// Whether `slot`'s dropship can carry `ty` (PR 2270
    /// `CanCarrierHoldUnit`: the unit's `Size=` within the carrier's limit).
    pub fn can_hold(&self, slot: usize, ty: &LoadoutType, rules: &RuleSet) -> bool {
        let limit = self
            .limits
            .get(slot / SLOTS_PER_DROPSHIP)
            .copied()
            .unwrap_or(-1);
        limit == -1
            || ty
                .object(rules)
                .is_none_or(|object| object.size as i32 <= limit)
    }

    /// Where `slot`'s unit came from.
    pub fn origin(&self, slot: usize) -> SlotOrigin {
        self.origins.get(slot).copied().unwrap_or_default()
    }

    /// The money left to spend.
    pub const fn money(&self) -> i32 {
        self.money
    }

    /// Every slot the dropships offer is taken.
    pub fn is_full(&self) -> bool {
        self.slots.iter().all(Option::is_some)
    }

    /// How many of `ty` the draft holds, against its maximum.
    pub fn count(&self, keys: &DropshipLoadouts, ty: &LoadoutType) -> i32 {
        keys.allowable_index(self.house, ty)
            .and_then(|index| self.counts.get(index).copied())
            .unwrap_or(0)
    }

    /// `ty`'s `AllowableUnitMaximums` entry; -1 is no limit.
    pub fn maximum(&self, keys: &DropshipLoadouts, ty: &LoadoutType) -> i32 {
        keys.allowable_index(self.house, ty)
            .and_then(|index| keys.lists(self.house).1.get(index).copied())
            .unwrap_or(-1)
    }

    /// Whether `ty` is still below its `AllowableUnitMaximums` limit.
    pub fn below_maximum(&self, keys: &DropshipLoadouts, ty: &LoadoutType) -> bool {
        keys.allowable_index(self.house, ty).is_none_or(|index| {
            self.counts.get(index).copied().unwrap_or(0)
                < keys.lists(self.house).1.get(index).copied().unwrap_or(0)
        })
    }

    /// Whether a click on `ty` would buy it: a free slot, money for its
    /// `Raw_Cost` and room below its maximum (the screen's guard).
    pub fn can_add(&self, keys: &DropshipLoadouts, rules: &RuleSet, ty: &LoadoutType) -> bool {
        !self.is_full() && self.affordable(keys, rules, ty)
    }

    fn affordable(&self, keys: &DropshipLoadouts, rules: &RuleSet, ty: &LoadoutType) -> bool {
        ty.object(rules).is_some()
            && self.money - self.price(ty, rules) >= 0
            && self.below_maximum(keys, ty)
    }

    fn count_mut(&mut self, keys: &DropshipLoadouts, ty: &LoadoutType) -> Option<&mut i32> {
        keys.allowable_index(self.house, ty)
            .and_then(|index| self.counts.get_mut(index))
    }

    /// Fill empty `slot` with `ty`, paid and counted; no checks.
    fn fill(&mut self, keys: &DropshipLoadouts, rules: &RuleSet, slot: usize, ty: &LoadoutType) {
        if let Some(count) = self.count_mut(keys, ty) {
            *count += 1;
        }
        self.money -= self.price(ty, rules);
        self.slots[slot] = Some(ty.clone());
        self.origins[slot] = SlotOrigin::Bought;
    }

    /// Empty `slot`, refunding and uncounting its pick.
    fn clear(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        slot: usize,
    ) -> Option<LoadoutType> {
        if self.origin(slot) == SlotOrigin::Fixed {
            return None;
        }
        let ty = self.slots.get_mut(slot)?.take()?;
        if let Some(count) = self.count_mut(keys, &ty) {
            *count -= 1;
        }
        self.money += self.price(&ty, rules);
        Some(ty)
    }

    /// Buy `ty` into the first free slot (a click on its picture).
    pub fn add(&mut self, keys: &DropshipLoadouts, rules: &RuleSet, ty: &LoadoutType) -> bool {
        let free = (0..self.slots.len())
            .find(|&slot| self.slots[slot].is_none() && self.can_hold(slot, ty, rules));
        match free {
            Some(slot) if self.affordable(keys, rules, ty) => {
                self.fill(keys, rules, slot, ty);
                true
            }
            _ => false,
        }
    }

    /// Buy `ty` into empty `slot`, with the screen's guard.
    pub fn place(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        slot: usize,
        ty: &LoadoutType,
    ) -> bool {
        if self.slots.get(slot).is_none_or(Option::is_some)
            || !self.can_hold(slot, ty, rules)
            || !self.affordable(keys, rules, ty)
        {
            return false;
        }
        self.fill(keys, rules, slot, ty);
        true
    }

    /// Sell the pick in `slot` back; the later picks of its dropship move up
    /// a slot (PR 2270's right click: erase, then an empty slot at the end).
    pub fn remove(&mut self, keys: &DropshipLoadouts, rules: &RuleSet, slot: usize) -> bool {
        if self.clear(keys, rules, slot).is_none() {
            return false;
        }
        let ship = slot / SLOTS_PER_DROPSHIP;
        let end = ((ship + 1) * SLOTS_PER_DROPSHIP).min(self.slots.len());
        // Later units move up, past no fixed one.
        let end = (slot + 1..end)
            .find(|&k| self.origins[k] == SlotOrigin::Fixed)
            .unwrap_or(end);
        self.slots[slot..end].rotate_left(1);
        self.origins[slot..end].rotate_left(1);
        true
    }

    /// Sell the last `ty` in the dropships (a right click on its picture).
    pub fn sell_last(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        ty: &LoadoutType,
    ) -> bool {
        self.slots
            .iter()
            .enumerate()
            .rposition(|(k, slot)| {
                slot.as_ref() == Some(ty) && self.origins[k] != SlotOrigin::Fixed
            })
            .is_some_and(|slot| self.remove(keys, rules, slot))
    }

    /// Pick up `slot`'s unit for a drag: it is refunded until it lands.
    pub fn lift(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        slot: usize,
    ) -> Option<(LoadoutType, SlotOrigin)> {
        let origin = self.origin(slot);
        let ty = self.clear(keys, rules, slot)?;
        self.origins[slot] = SlotOrigin::Bought;
        Some((ty, origin))
    }

    /// A dragged unit goes back where it came from, paid again.
    pub fn restore(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        slot: usize,
        ty: &LoadoutType,
        origin: SlotOrigin,
    ) {
        if self.slots.get(slot).is_some_and(Option::is_none) {
            self.fill(keys, rules, slot, ty);
            self.origins[slot] = origin;
        }
    }

    /// Drop `ty`, dragged from the unit list, on `slot` (PR 2270's drop
    /// logic): an empty slot buys it there; on a taken slot it shifts the
    /// dropship's units down to make room when the dropship has a free slot
    /// and the money allows, else it replaces the unit there when the
    /// refund covers it. Returns whether it landed.
    pub fn drop_from_list(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        slot: usize,
        ty: &LoadoutType,
    ) -> bool {
        let Some(target) = self.slots.get(slot).cloned() else {
            return false;
        };
        let Some(target) = target else {
            return self.place(keys, rules, slot, ty);
        };
        if self.origin(slot) == SlotOrigin::Fixed || !self.can_hold(slot, ty, rules) {
            return false;
        }
        let ship = slot / SLOTS_PER_DROPSHIP;
        let range =
            ship * SLOTS_PER_DROPSHIP..((ship + 1) * SLOTS_PER_DROPSHIP).min(self.slots.len());
        let free = self.slots[range.clone()].iter().position(Option::is_none);
        if let Some(free) = free.map(|free| range.start + free)
            && self.affordable(keys, rules, ty)
            && !(slot.min(free)..=slot.max(free)).any(|k| self.origins[k] == SlotOrigin::Fixed)
        {
            // Erase the free slot, insert at `slot`: the units between move.
            if free > slot {
                self.slots[slot..=free].rotate_right(1);
                self.origins[slot..=free].rotate_right(1);
            } else {
                self.slots[free..=slot].rotate_left(1);
                self.origins[free..=slot].rotate_left(1);
            }
            self.fill(keys, rules, slot, ty);
            return true;
        }
        // Replace: the refund of the unit there pays toward the new one.
        let net = self.price(ty, rules) - self.price(&target, rules);
        if ty.object(rules).is_none()
            || (ty != &target && !self.below_maximum(keys, ty))
            || net > self.money
        {
            return false;
        }
        self.clear(keys, rules, slot);
        self.fill(keys, rules, slot, ty);
        true
    }

    /// Drop `ty`, lifted from slot `from`, on `slot`: an empty slot takes it,
    /// a taken one swaps with it. Returns whether it landed; otherwise the
    /// caller restores it to `from`.
    pub fn drop_from_slot(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        from: usize,
        slot: usize,
        ty: &LoadoutType,
        origin: SlotOrigin,
    ) -> bool {
        let landed = match self.slots.get(slot).cloned() {
            Some(None) => self.place(keys, rules, slot, ty),
            Some(Some(target))
                if &target != ty
                    && self.origin(slot) != SlotOrigin::Fixed
                    && self.can_hold(slot, ty, rules)
                    && self.can_hold(from, &target, rules)
                    && self.slots.get(from).is_some_and(Option::is_none) =>
            {
                // Swap: the target moves to the source slot, still paid.
                self.slots[from] = self.slots[slot].take();
                self.origins[from] = self.origins[slot];
                self.fill(keys, rules, slot, ty);
                true
            }
            _ => false,
        };
        if landed {
            self.origins[slot] = origin;
        }
        landed
    }

    /// Apply what a player changed from `base` to `picks`, positional lists.
    /// Players who share a House choose at once, so this draft may hold a
    /// teammate's changes that `base` has not: those stay, and no unit is
    /// lost that nobody sold.
    fn apply_change(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        candidates: &[LoadoutType],
        base: &[SlotPick],
        picks: &[SlotPick],
    ) {
        let now = self.slot_picks();
        let at =
            |list: &[SlotPick], slot: usize| list.get(slot).cloned().unwrap_or(SlotPick::Empty);
        let ship = |slot: usize| slot / SLOTS_PER_DROPSHIP;
        let changed: Vec<usize> = (0..now.len())
            .filter(|&slot| at(base, slot) != at(picks, slot))
            .collect();
        // Each changed slot's unit leaves it, unless a teammate had already
        // moved or sold that one.
        let (mut lifted, mut missing) = (Vec::new(), Vec::new());
        for &slot in &changed {
            let unit = at(base, slot);
            if unit == SlotPick::Empty {
                continue;
            }
            match self.lift_if(keys, rules, slot, &unit) {
                Some((ty, origin)) => lifted.push((slot, slot, unit, ty, origin)),
                None => missing.push((slot, unit)),
            }
        }
        let (mut moved, mut bought) = (Vec::new(), Vec::new());
        for &slot in &changed {
            let unit = at(picks, slot);
            if let Some(index) = missing.iter().position(|(_, other)| *other == unit) {
                // One this player only moved stays where the teammate put it.
                missing.swap_remove(index);
            } else if let Some(index) = lifted.iter().position(|(_, _, other, ..)| *other == unit) {
                let (from, _, _, ty, origin) = lifted.swap_remove(index);
                moved.push((slot, from, ty, origin));
            } else if let SlotPick::Bought(ty) = unit
                && candidates.contains(&ty)
            {
                bought.push((slot, ty));
            }
        }
        // One this player sold is sold where it stands now, unless a teammate
        // sold it too: then its dropship has fewer of them than `base` had.
        let count = |list: &[SlotPick], slot: usize, unit: &SlotPick| {
            (0..now.len())
                .filter(|&k| ship(k) == ship(slot) && at(list, k) == *unit)
                .count()
        };
        let mut sold: Vec<(usize, SlotPick)> = Vec::new();
        for (slot, unit) in missing {
            let here = |(k, other): &&(usize, SlotPick)| ship(*k) == ship(slot) && *other == unit;
            let gone = count(base, slot, &unit).saturating_sub(count(&now, slot, &unit));
            let again = sold.iter().filter(here).count() < gone;
            sold.push((slot, unit.clone()));
            if again {
                continue;
            }
            let there = (0..now.len()).find(|&other| {
                ship(other) == ship(slot) && self.slot_picks().get(other) == Some(&unit)
            });
            if let Some(there) = there
                && let Some((ty, origin)) = self.lift(keys, rules, there)
            {
                lifted.push((slot, there, unit, ty, origin));
            }
        }
        // The units the House has come before new ones. Each goes to its
        // slot, or where a teammate filled that, to a free one that can hold
        // it: in the same dropship first, then in the one it came from. One
        // that only that dropship can hold goes before the others.
        moved.sort_by_key(|&(slot, from, ref ty, _)| {
            let elsewhere = (0..self.slots.len()).any(|k| {
                ship(k) != ship(from) && self.slots[k].is_none() && self.can_hold(k, ty, rules)
            });
            (elsewhere, self.slots[slot].is_some())
        });
        for (slot, from, ty, origin) in moved {
            let free = (0..self.slots.len())
                .filter(|&k| self.slots[k].is_none())
                .filter(|&k| ship(k) == ship(from) || self.can_hold(k, &ty, rules))
                .min_by_key(|&k| (k != slot, ship(k) != ship(slot), ship(k) != ship(from), k));
            if let Some(free) = free {
                self.restore(keys, rules, free, &ty, origin);
            }
        }
        for (slot, ty) in bought {
            let free = (0..self.slots.len())
                .filter(|&k| self.slots[k].is_none() && self.can_hold(k, &ty, rules))
                .min_by_key(|&k| (k != slot, ship(k) != ship(slot), k));
            if free.is_some_and(|free| self.place(keys, rules, free, &ty)) {
                continue;
            }
            // The money or the maximum is used up: the unit it would have
            // replaced stays.
            if let Some((_, there, _, ty, origin)) = lifted.iter().find(|(from, ..)| *from == slot)
                && self.price(ty, rules) <= self.money
            {
                self.restore(keys, rules, *there, ty, *origin);
            }
        }
    }

    /// [`Self::lift`], when `slot` holds `unit`.
    fn lift_if(
        &mut self,
        keys: &DropshipLoadouts,
        rules: &RuleSet,
        slot: usize,
        unit: &SlotPick,
    ) -> Option<(LoadoutType, SlotOrigin)> {
        (self.slot_picks().get(slot) == Some(unit))
            .then(|| self.lift(keys, rules, slot))
            .flatten()
    }

    /// What `ty` costs this House ([`LoadoutSettings::price`]).
    pub fn price(&self, ty: &LoadoutType, rules: &RuleSet) -> i32 {
        self.settings.price(ty, rules)
    }

    /// How many dropships this House fills.
    pub const fn dropships(&self) -> u8 {
        self.settings.starting_dropships
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "dropship_loadout_tests.rs"]
mod tests;
