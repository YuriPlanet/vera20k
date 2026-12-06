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

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::credit_income;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};

/// `DropshipLoadoutClass DropshipLoadouts[3]` in each House.
pub const MAX_DROPSHIPS: usize = 3;
/// `DropshipLoadoutClass::MAX_ENTRIES`.
pub const SLOTS_PER_DROPSHIP: usize = 5;
/// `Dropship_Screen`'s `_minimum_cost`: without `AllowableUnits`, a type
/// must cost more than this to be offered.
const MINIMUM_COST: i32 = 10;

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

/// One House's three dropships and `CurrentDropship`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct HouseLoadout {
    house: InternedId,
    ships: [Vec<LoadoutType>; MAX_DROPSHIPS],
    current: u8,
}

/// The scenario's loadout keys, the running unit counts and every House's
/// loadouts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DropshipLoadouts {
    starting_dropships: u8,
    allowable: Vec<LoadoutType>,
    maximums: Vec<i32>,
    counts: Vec<i32>,
    budget: Option<i32>,
    /// Phobos `DropshipLoadout.CostMultiplier`, as `f64` bits; 1.0 without
    /// Phobos.
    cost_multiplier_bits: u64,
    /// Phobos `DropshipLoadout.OpenAtStart`; true without Phobos.
    open_at_start: bool,
    houses: Vec<HouseLoadout>,
}

/// What a lone dropship team gets from its House's loadout
/// (Tiberian Sun `Do_Reinforcements`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropshipDelivery {
    /// No loadout applies: an ordinary team.
    Ordinary,
    /// The next dropship is empty: no reinforcement, and the same dropship
    /// stays next.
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
    pub fn from_basic(basic: &crate::map::basic::BasicSection, rules: &RuleSet) -> Self {
        let phobos = rules.phobos_dropship_loadout();
        let starting_dropships = phobos
            .and_then(|phobos| phobos.starting_dropships())
            .or(basic.starting_dropships)
            .unwrap_or(0)
            .clamp(0, MAX_DROPSHIPS as i32) as u8;
        let allowable: Vec<LoadoutType> = basic
            .allowable_units
            .iter()
            .flatten()
            .filter_map(|name| rules.object(name))
            .filter(|object| {
                matches!(
                    object.category,
                    ObjectCategory::Infantry | ObjectCategory::Vehicle
                )
            })
            .map(LoadoutType::of)
            .collect();
        let maximums = pad_maximums(
            basic.allowable_unit_maximums.as_deref().unwrap_or(&[]),
            allowable.len(),
        );
        Self {
            starting_dropships,
            counts: vec![0; maximums.len()],
            allowable,
            maximums,
            budget: phobos.and_then(|phobos| phobos.budget()),
            cost_multiplier_bits: phobos
                .map_or(1.0, |phobos| phobos.cost_multiplier())
                .to_bits(),
            open_at_start: phobos.is_none_or(|phobos| phobos.open_at_start()),
            houses: Vec::new(),
        }
    }

    /// Scenario `StartingDropships`, 0 to 3. Positive turns on the delivery
    /// and, unless Phobos's `OpenAtStart` says no, opens the screen.
    pub const fn starting_dropships(&self) -> u8 {
        self.starting_dropships
    }

    /// Whether the screen opens before the first frame.
    pub const fn opens_at_start(&self) -> bool {
        self.starting_dropships > 0 && self.open_at_start
    }

    /// What a pick costs on the screen: `Raw_Cost`, times Phobos's
    /// `DropshipLoadout.CostMultiplier` rounded and never below 0
    /// (`DropshipLoadoutClass::GetUnitCost` in PR 2270).
    pub fn price(&self, ty: &LoadoutType, rules: &RuleSet) -> i32 {
        let cost = ty.cost(rules);
        let multiplier = f64::from_bits(self.cost_multiplier_bits);
        if multiplier == 1.0 {
            return cost;
        }
        ((f64::from(cost) * multiplier).round() as i32).max(0)
    }

    /// `DropshipLoadoutClass::Get_Allowable_Index @ 0x004B6BF0`: the
    /// `AllowableUnits` entry that limits `ty`, if its maximum is not -1.
    fn allowable_index(&self, ty: &LoadoutType) -> Option<usize> {
        self.allowable
            .iter()
            .zip(&self.maximums)
            .position(|(allowed, &maximum)| allowed == ty && maximum != -1)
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
        if !self.allowable.is_empty() {
            return self
                .allowable
                .iter()
                .zip(&self.maximums)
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
        self.budget
            .unwrap_or_else(|| credit_income::available_money(houses, house))
    }

    /// A fresh pick list for `house`'s screen.
    pub fn draft(&self, houses: &Houses, house: InternedId) -> LoadoutDraft {
        LoadoutDraft {
            dropships: self.starting_dropships,
            picks: Vec::new(),
            counts: self.counts.clone(),
            money: self.spending_money(houses, house).max(0),
        }
    }

    /// Accept `picks` as `house`'s loadout, as Space does on the screen. Each
    /// pick is checked again: one that is not among `candidates`, or that the
    /// limits or the money refuse ([`LoadoutDraft::add`]), is left out. A
    /// House commits once. Returns the picks kept.
    pub fn commit(
        &mut self,
        house: InternedId,
        picks: &[LoadoutType],
        candidates: &[LoadoutType],
        rules: &RuleSet,
        houses: &mut Houses,
    ) -> usize {
        if self.starting_dropships == 0 || self.houses.iter().any(|entry| entry.house == house) {
            return 0;
        }
        let mut draft = self.draft(houses, house);
        for pick in picks.iter().filter(|pick| candidates.contains(pick)) {
            draft.add(self, rules, pick);
        }
        let spent = draft.spent(self, rules);
        if self.budget.is_none() && spent > 0 {
            credit_income::spend_money(houses, house, spent);
        }
        let mut loadout = HouseLoadout {
            house,
            ..HouseLoadout::default()
        };
        for (index, pick) in draft.picks.iter().enumerate() {
            loadout.ships[index / SLOTS_PER_DROPSHIP].push(pick.clone());
        }
        let kept = draft.picks.len();
        self.counts = draft.counts;
        self.houses.push(loadout);
        kept
    }

    /// Whether `house` already accepted a loadout (or its dropships began to
    /// arrive), so the screen does not open again.
    pub fn has_committed(&self, house: InternedId) -> bool {
        self.houses.iter().any(|entry| entry.house == house)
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
        if ship >= usize::from(self.starting_dropships) {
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

    /// Tiberian Sun `Do_Reinforcements` for a team of one dropship class
    /// owned by `house`. Below its third dropship, an empty loadout refuses
    /// the reinforcement; a full one hands its cargo over and moves on.
    /// Tiberian Sun tested the human player's loadout for emptiness but
    /// delivered the team House's; VERA uses the team House's for both.
    /// Off while `StartingDropships` is 0, as YR never delivers a loadout.
    pub fn take_next(&mut self, house: InternedId) -> DropshipDelivery {
        if self.starting_dropships == 0 {
            return DropshipDelivery::Ordinary;
        }
        let index = match self.houses.iter().position(|entry| entry.house == house) {
            Some(index) => index,
            None => {
                self.houses.push(HouseLoadout {
                    house,
                    ..HouseLoadout::default()
                });
                self.houses.len() - 1
            }
        };
        let Some(entry) = self.houses.get_mut(index) else {
            return DropshipDelivery::Ordinary;
        };
        let Some(ship) = entry.ships.get(usize::from(entry.current)) else {
            return DropshipDelivery::Ordinary;
        };
        if ship.is_empty() {
            return DropshipDelivery::Empty;
        }
        let cargo = ship.clone();
        entry.current += 1;
        DropshipDelivery::Cargo(cargo)
    }
}

impl crate::sim::world::Simulation {
    /// The types the loadout screen offers `house`
    /// ([`DropshipLoadouts::candidates`]).
    pub fn dropship_candidates(&self, rules: &RuleSet, house: InternedId) -> Vec<LoadoutType> {
        self.session
            .dropship_loadouts()
            .candidates(rules, &self.interner, &self.houses, house)
    }

    /// A fresh pick list for `house`'s loadout screen.
    pub fn dropship_draft(&self, house: InternedId) -> LoadoutDraft {
        self.session.dropship_loadouts().draft(&self.houses, house)
    }

    /// Accept `house`'s picks ([`DropshipLoadouts::commit`]).
    pub fn commit_dropship_loadout(
        &mut self,
        house: InternedId,
        picks: &[LoadoutType],
        rules: &RuleSet,
    ) -> usize {
        let candidates = self.dropship_candidates(rules, house);
        let houses = &mut *self.houses;
        self.session
            .dropship_loadouts_mut()
            .commit(house, picks, &candidates, rules, houses)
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
/// and `money` of `Dropship_Screen`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadoutDraft {
    dropships: u8,
    picks: Vec<LoadoutType>,
    counts: Vec<i32>,
    money: i32,
}

impl LoadoutDraft {
    pub fn picks(&self) -> &[LoadoutType] {
        &self.picks
    }

    /// The money left to spend.
    pub const fn money(&self) -> i32 {
        self.money
    }

    /// Every slot the dropships offer is taken.
    pub fn is_full(&self) -> bool {
        self.picks.len() >= usize::from(self.dropships) * SLOTS_PER_DROPSHIP
    }

    /// Whether `ty` is still below its `AllowableUnitMaximums` limit.
    pub fn below_maximum(&self, keys: &DropshipLoadouts, ty: &LoadoutType) -> bool {
        keys.allowable_index(ty).is_none_or(|index| {
            self.counts.get(index).copied().unwrap_or(0)
                < keys.maximums.get(index).copied().unwrap_or(0)
        })
    }

    /// Whether a click on `ty` would buy it: a free slot, money for its
    /// `Raw_Cost` and room below its maximum (the screen's guard).
    pub fn can_add(&self, keys: &DropshipLoadouts, rules: &RuleSet, ty: &LoadoutType) -> bool {
        !self.is_full()
            && ty.object(rules).is_some()
            && self.money - keys.price(ty, rules) >= 0
            && self.below_maximum(keys, ty)
    }

    /// Buy `ty` into the next slot: count it once and take its cost.
    pub fn add(&mut self, keys: &DropshipLoadouts, rules: &RuleSet, ty: &LoadoutType) -> bool {
        if !self.can_add(keys, rules, ty) {
            return false;
        }
        if let Some(count) = keys
            .allowable_index(ty)
            .and_then(|index| self.counts.get_mut(index))
        {
            *count += 1;
        }
        self.money -= keys.price(ty, rules);
        self.picks.push(ty.clone());
        true
    }

    /// Sell the pick in slot `index` back; later picks move up a slot.
    pub fn remove(&mut self, keys: &DropshipLoadouts, rules: &RuleSet, index: usize) -> bool {
        if index >= self.picks.len() {
            return false;
        }
        let ty = self.picks.remove(index);
        if let Some(count) = keys
            .allowable_index(&ty)
            .and_then(|index| self.counts.get_mut(index))
        {
            *count -= 1;
        }
        self.money += keys.price(&ty, rules);
        true
    }

    fn spent(&self, keys: &DropshipLoadouts, rules: &RuleSet) -> i32 {
        self.picks.iter().map(|pick| keys.price(pick, rules)).sum()
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "dropship_loadout_tests.rs"]
mod tests;
