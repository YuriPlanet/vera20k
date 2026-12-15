//! Ares refinery storage (`docs/en/ares-tiberium.md`): `Refinery.UseStorage`
//! refineries put raw tiberium into their House's silos instead of cash,
//! restored from TS by Ares 3.0.
//!
//! - Deposit: `TechnoExt::DepositTiberium @ 10044230` replaces both
//!   refinery payments, the Unit unload's (`UnitClass_Mi_Unload_Storage`,
//!   `10024BC0`, hook `0x73E4A2` in `UnitClass::Mission_Unload @
//!   0x0073D630`) and the slave's (`InfantryClass_Slave_UnloadAt_Storage`,
//!   `10024B60`, hook `0x522D75` in `0x00522D50`, through
//!   `TechnoExt::RefineTiberium @ 100461B0`).
//! - `HouseClass::GiveTiberium @ 0x004F9610` is Ares'
//!   `HouseClass_GiveTiberium_Storage @ 10024290` (hook `0x4F9610`): it
//!   fills the House's `Storage=` buildings, or pays cash. Every caller
//!   takes [`Simulation::tiberium_gift`], which picks Ares' body or the
//!   stock one, most through [`Simulation::give_tiberium`].
//! - The stock storage arms Ares relies on, which run on Ares' stores only
//!   because nothing fills the stores in stock YR: Spend_Money's silo
//!   drain (`0x004F97DD..0x004F9925`), Available_Money's storage value
//!   (`0x004F6990`), the store's merge in Added_To_Game (`0x00502B83`) and
//!   its withdrawal in Removed_From_Game (`0x00502801..0x00502821`), and the
//!   sale's store payout (`0x0044A232..0x0044A285`).
//! - Death: `BuildingClass_Destroy_Refinery @ 10023DA0` (hook `0x441B30` in
//!   `BuildingClass::DestructionEffects @ 0x004415F0`) removes the store and
//!   spills it with `TiberiumSpill`.
//!
//! One switch decides whether these stores are live: the game's money takes
//! its Ares form ([`RuleSet::ares_form`]). The deposit, GiveTiberium
//! ([`Simulation::tiberium_gift`]), the sale's payout, the Added_To_Game
//! merge, the Removed_From_Game withdrawal, the death's spill and the silo
//! nag ask it; Spend_Money's drain, Available_Money's value and
//! Available_Storage run in every game, on stores that stay empty without it.
//!
//! The owner is [`AresTiberiumStorage`], kept in each House's wallet
//! ([`crate::sim::economy::Economy`]) because Spend_Money, which drains the
//! stores, is reached through the wallet alone. It holds the House store
//! (`+0x2FC`) and the store (`+0x33C`) of each of the House's in-game
//! buildings; a building outside the game (Limbo) keeps its own store in
//! its `BuildingStorage`, which the art reads through
//! [`Simulation::ares_ledger_store`] while the ledger holds it.
//!
//! `HouseClass::UpdateAllSilos @ 0x004F9970`, called by GiveTiberium and
//! Spend_Money, only marks `SiloDamage=` buildings for redraw; VERA draws
//! every frame and UpdateAnimation reads the store (`sim::building_art`).

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::ares_tiberium::ares_tiberium_batch_ready;
use crate::sim::ares_tiberium::finish_ares_tiberium_batch;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::economy::Economy;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_grid;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF32Bits};

/// `OwnedTiberiumStruct::Size`: a StorageClass holds four slots, one per
/// tiberium type index.
pub(crate) const STORAGE_SLOTS: usize = 4;

const ZERO: NativeF32Bits = NativeF32Bits::POSITIVE_ZERO;

/// `amount > 0.0` as the x87 compare tests it.
fn positive(amount: NativeF32Bits) -> bool {
    X87::compare(X87::load_f32(amount), X87::load_i32(0)) == MaskedX87Ordering::Greater
}

/// `lhs - rhs` stored to a float.
fn minus(lhs: NativeF32Bits, rhs: NativeF32Bits) -> NativeF32Bits {
    X87::store_f32_masked_chop(X87::sub(X87::load_f32(lhs), X87::load_f32(rhs)))
}

/// `Game::F2I(amount * Value * IncomeMult)`: Ares' price of an amount in
/// DepositTiberium and GiveTiberium's cash arm (x87, truncating).
fn worth(amount: NativeF32Bits, value: i32, income: NativeF32Bits) -> i32 {
    X87::ftol_i32_low_masked(X87::mul(
        X87::mul(X87::load_f32(amount), X87::load_i32(value)),
        X87::load_f32(income),
    ))
}

/// An integer stored to a float (`FILD`, `FSTP dword`).
fn as_float(value: i32) -> NativeF32Bits {
    X87::store_f32_masked_chop(X87::load_i32(value))
}

/// A StorageClass: one float amount per tiberium type (Techno `+0x33C`,
/// House `+0x2FC`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TiberiumStore([NativeF32Bits; STORAGE_SLOTS]);

impl Default for TiberiumStore {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl TiberiumStore {
    /// The constructor's store (`0x006C95E0`).
    pub(crate) const EMPTY: Self = Self([ZERO; STORAGE_SLOTS]);

    pub(crate) const fn from_amounts(amounts: [NativeF32Bits; STORAGE_SLOTS]) -> Self {
        Self(amounts)
    }

    pub(crate) const fn amounts(self) -> [NativeF32Bits; STORAGE_SLOTS] {
        self.0
    }

    fn is_empty(self) -> bool {
        self.0.iter().all(|amount| amount.is_zero())
    }

    /// `StorageClass::GetTotalAmount @ 0x006C9650`: each slot joins an
    /// integer total through `ftol`, so every slot truncates (Ares' own
    /// `OwnedTiberiumStruct::GetTotalAmount @ 10048830` truncates each slot
    /// before adding: the same for the non-negative amounts stored). The one
    /// port: the refinery and silo art read their store through it too
    /// (`sim::building_art_storage`).
    pub(crate) fn total_amount(self) -> i32 {
        self.0.iter().fold(0, |total, &amount| {
            X87::ftol_i32_low_masked(X87::add(X87::load_i32(total), X87::load_f32(amount)))
        })
    }

    fn amount(self, slot: usize) -> NativeF32Bits {
        self.0[slot]
    }

    /// `StorageClass::AddAmount @ 0x006C9690`.
    fn add_amount(&mut self, amount: NativeF32Bits, slot: usize) {
        self.0[slot] = X87::store_f32_masked_chop(X87::add(
            X87::load_f32(amount),
            X87::load_f32(self.0[slot]),
        ));
    }

    /// `StorageClass::RemoveAmount @ 0x006C96B0`: at most the slot's
    /// amount leaves; returns what left.
    fn remove_amount(&mut self, amount: NativeF32Bits, slot: usize) -> NativeF32Bits {
        let held = self.0[slot];
        let removed = if X87::compare(X87::load_f32(held), X87::load_f32(amount))
            == MaskedX87Ordering::Less
        {
            held
        } else {
            amount
        };
        self.0[slot] = minus(held, removed);
        removed
    }

    /// `StorageClass::FindFirstNonEmptySlot @ 0x006C9820`.
    fn first_non_empty(self) -> Option<usize> {
        (0..STORAGE_SLOTS).find(|&slot| positive(self.0[slot]))
    }

    /// `StorageClass::AddFrom @ 0x006C9740` (`operator+=`).
    fn add_from(&mut self, other: Self) {
        for slot in 0..STORAGE_SLOTS {
            self.add_amount(other.0[slot], slot);
        }
    }

    /// `StorageClass::SubtractFrom` (`operator-=`), Removed_From_Game's
    /// flag-0 arm.
    fn subtract_from(&mut self, other: Self) {
        for slot in 0..STORAGE_SLOTS {
            self.0[slot] = minus(self.0[slot], other.0[slot]);
        }
    }

    /// `StorageClass::GetTotalAsInt @ 0x006C9600`: each positive slot adds
    /// `ftol(Value * amount + total)`.
    fn total_value(self, values: &[i32; STORAGE_SLOTS]) -> i32 {
        (0..STORAGE_SLOTS).fold(0, |total, slot| {
            if !positive(self.0[slot]) {
                return total;
            }
            X87::ftol_i32_low_masked(X87::add(
                X87::mul(X87::load_i32(values[slot]), X87::load_f32(self.0[slot])),
                X87::load_i32(total),
            ))
        })
    }
}

/// What prices a store: each tiberium's `Value=` and the HouseType's
/// `IncomeMult` (`+0x148`). The wallet's Spend_Money and Available_Money
/// read them without the rules, so every entry into the House store
/// (GiveTiberium, the Added_To_Game merge) retains them first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct StoragePricing {
    values: [i32; STORAGE_SLOTS],
    income: NativeF32Bits,
}

impl StoragePricing {
    const UNSET: Self = Self {
        values: [0; STORAGE_SLOTS],
        income: ZERO,
    };

    fn value(&self, slot: usize) -> i32 {
        self.values[slot]
    }
}

impl Default for StoragePricing {
    fn default() -> Self {
        Self::UNSET
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct StoredBuilding {
    id: u64,
    store: TiberiumStore,
}

/// A House's tiberium storage when Ares fills it: its store (`+0x2FC`) and the
/// stores of its in-game buildings whose type has `Storage=` (or which
/// arrived holding tiberium), from Added_To_Game to Removed_From_Game. The
/// buildings keep House+68's order: both join at Unlimbo and ChangeOwner
/// and leave stably at Limbo, so GiveTiberium and Spend_Money walk them in
/// the native order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresTiberiumStorage {
    house: TiberiumStore,
    buildings: Vec<StoredBuilding>,
    pricing: StoragePricing,
}

impl Default for AresTiberiumStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl AresTiberiumStorage {
    pub(crate) const fn new() -> Self {
        Self {
            house: TiberiumStore::EMPTY,
            buildings: Vec::new(),
            pricing: StoragePricing::UNSET,
        }
    }

    /// House `+0x2FC`.
    pub(crate) fn house_store(&self) -> TiberiumStore {
        self.house
    }

    /// The `+0x33C` store of a building the House holds in game.
    pub(crate) fn building_store(&self, id: u64) -> Option<TiberiumStore> {
        self.buildings
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.store)
    }

    fn building_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.buildings.iter().map(|entry| entry.id)
    }

    fn entry_mut(&mut self, id: u64) -> Option<&mut StoredBuilding> {
        self.buildings.iter_mut().find(|entry| entry.id == id)
    }

    /// Hashes the retained stores once any holds tiberium, so Houses
    /// without storage hash as before.
    pub(crate) fn hash_retained(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.house.is_empty() && self.buildings.iter().all(|entry| entry.store.is_empty()) {
            return;
        }
        b"ares-tiberium-storage-v1".hash(hasher);
        self.house.hash(hasher);
        for entry in self
            .buildings
            .iter()
            .filter(|entry| !entry.store.is_empty())
        {
            entry.hash(hasher);
        }
        self.pricing.hash(hasher);
    }

    /// `HouseClass::Available_Money @ 0x004F6990`: `ftol(GetTotalAsInt(+0x2FC)
    /// * IncomeMult + balance)`. An empty store values 0, which leaves the
    /// balance itself for a finite IncomeMult.
    pub(crate) fn available_money(&self, credits: i32) -> i32 {
        if self.house.is_empty() {
            return credits;
        }
        let value = self.house.total_value(&self.pricing.values);
        X87::ftol_i32_low_masked(X87::add(
            X87::mul(X87::load_i32(value), X87::load_f32(self.pricing.income)),
            X87::load_i32(credits),
        ))
    }

    /// `HouseClass::Spend_Money @ 0x004F97DD..0x004F9925`, the silo drain of
    /// what the balance left `remaining`: while the House store holds any,
    /// each building in order gives single units (`RemoveAmount(1.0)`) from
    /// its first non-empty slot, each worth `ftol(Value * IncomeMult *
    /// unit)`, until the spend is met; the last unit's excess comes back as
    /// change. Returns `(taken, change)`: what joins the spending total and
    /// the new balance.
    pub(crate) fn drain_for_spend(&mut self, mut remaining: i32) -> (i32, i32) {
        let (mut taken, mut change) = (0_i32, 0_i32);
        if remaining <= 0 || self.house.total_amount() <= 0 {
            return (taken, change);
        }
        let Self {
            house,
            buildings,
            pricing,
        } = self;
        for entry in buildings.iter_mut() {
            let store = &mut entry.store;
            if store.total_amount() > 0 {
                loop {
                    if remaining < 1 {
                        break;
                    }
                    let Some(slot) = store.first_non_empty() else {
                        break;
                    };
                    while positive(store.amount(slot)) {
                        let unit = store.remove_amount(NativeF32Bits::ONE, slot);
                        house.remove_amount(unit, slot);
                        let value = X87::ftol_i32_low_masked(X87::mul(
                            X87::mul(
                                X87::load_i32(pricing.value(slot)),
                                X87::load_f32(pricing.income),
                            ),
                            X87::load_f32(unit),
                        ));
                        remaining = remaining.wrapping_sub(value);
                        taken = taken.wrapping_add(value);
                        if remaining < 0 {
                            taken = taken.wrapping_add(remaining);
                            change = change.wrapping_sub(remaining);
                            remaining = 0;
                            break;
                        }
                        if remaining <= 0 {
                            break;
                        }
                    }
                    if store.total_amount() <= 0 {
                        break;
                    }
                }
            }
            if remaining == 0 {
                break;
            }
        }
        (taken, change)
    }

    /// The storage arm of Ares `10024290`: `amount` is cut to the free
    /// capacity (`capacity` House `+0x310` minus the stored total), then
    /// fills each `silos` building (in order, on the map with its type's
    /// `Storage`) up to that Storage, in the building and the House store.
    /// What finds no room is lost.
    fn give(
        &mut self,
        amount: NativeF32Bits,
        slot: usize,
        silos: &[(u64, i32)],
        capacity: i32,
        pricing: StoragePricing,
    ) {
        self.pricing = pricing;
        let free = capacity.wrapping_sub(self.house.total_amount());
        let mut amount = amount;
        if X87::compare(X87::load_f32(amount), X87::load_i32(free)) == MaskedX87Ordering::Greater {
            amount = as_float(free);
        }
        for &(id, storage) in silos {
            if !positive(amount) {
                break;
            }
            let Some(entry) = self.entry_mut(id) else {
                continue;
            };
            let room = as_float(storage.wrapping_sub(entry.store.total_amount()));
            if !positive(room) {
                continue;
            }
            let room = if X87::compare(X87::load_f32(room), X87::load_f32(amount))
                == MaskedX87Ordering::Greater
            {
                amount
            } else {
                room
            };
            entry.store.add_amount(room, slot);
            self.house.add_amount(room, slot);
            amount = minus(amount, room);
        }
    }

    /// `HouseClass::Added_To_Game @ 0x00502B83`: a building's store joins
    /// the House store (`StorageClass::AddFrom`), and the House holds it.
    fn merge_building(&mut self, id: u64, store: TiberiumStore, pricing: StoragePricing) {
        self.pricing = pricing;
        self.house.add_from(store);
        self.buildings.push(StoredBuilding { id, store });
    }

    /// `HouseClass::Removed_From_Game @ 0x00502801..0x00502821` with
    /// `keepTiberium` false (every Limbo and ChangeOwner caller): the
    /// building's store leaves the House store and goes back with it.
    fn withdraw_building(&mut self, id: u64) -> Option<TiberiumStore> {
        let index = self.buildings.iter().position(|entry| entry.id == id)?;
        let store = self.buildings.remove(index).store;
        self.house.subtract_from(store);
        Some(store)
    }

    /// The removal of Ares `10023DA0`: a building whose store totals at
    /// least 1 loses `ceil(amount)` of each slot, from its store and from
    /// the House store (each clamped to what it holds). Returns the
    /// removed amounts, the bales the spill places.
    fn destroy_building_store(&mut self, id: u64) -> [i32; STORAGE_SLOTS] {
        let mut removed = [0; STORAGE_SLOTS];
        let Some(index) = self.buildings.iter().position(|entry| entry.id == id) else {
            return removed;
        };
        if self.buildings[index].store.total_amount() < 1 {
            return removed;
        }
        for (slot, bales) in removed.iter_mut().enumerate() {
            // std::ceil on the float's double (FUN_10083BC0); the ceiling
            // of a float is itself a float.
            let amount = f64::from(f32::from_bits(
                self.buildings[index].store.amount(slot).bits(),
            ))
            .ceil() as f32;
            if amount > 0.0 {
                let amount = NativeF32Bits::from_bits(amount.to_bits());
                self.buildings[index].store.remove_amount(amount, slot);
                self.house.remove_amount(amount, slot);
                *bales = X87::ftol_i32_low_masked(X87::load_f32(amount));
            }
        }
        removed
    }
}

/// A tiberium type's `Value=` (0 for a slot no type fills).
fn tiberium_value(rules: &RuleSet, slot: usize) -> i32 {
    u8::try_from(slot)
        .ok()
        .and_then(|slot| rules.tiberium_types.get(TiberiumTypeId(slot)))
        .map_or(0, |tiberium| tiberium.value)
}

/// One House's `HouseClass::GiveTiberium @ 0x004F9610` of one tiberium
/// type, its inputs read once ([`Simulation::tiberium_gift`]). A gift
/// changes none of them (the type's `Value=`, the game mode, the House's
/// `IncomeMult`, humanity, capacity and buildings), so a caller that gives
/// many times in a row (`[Basic] FillSilos=`) reads them once.
pub(crate) enum TiberiumGift {
    /// The stock body: score and cash at the type's `Value=` and the
    /// House's `IncomeMult` ([`Economy::add_tiberium_credits`]).
    Stock { value: i32, income: NativeF32Bits },
    /// Ares' body (`10024290`, hook `0x4F9610`) for a House paid in cash:
    /// the score gains `ftol(amount * 5)`, the balance
    /// `ftol(amount * Value * IncomeMult)`.
    AresCash { value: i32, income: NativeF32Bits },
    /// Ares' body for a campaign or human House: the score gains
    /// `ftol(amount * 5)` and the amount goes into its on-map `Storage=`
    /// buildings in House+68 order, up to the free capacity (`+0x310`
    /// minus the stored total).
    AresStore {
        slot: usize,
        silos: Vec<(u64, i32)>,
        capacity: i32,
        pricing: StoragePricing,
    },
}

impl TiberiumGift {
    /// Whether the gift can fill the House store (`+0x2FC`), which
    /// Available_Storage (`0x004F69D0`) subtracts.
    pub(crate) fn stores(&self) -> bool {
        matches!(self, Self::AresStore { .. })
    }

    /// Gives `amount` units to the House whose wallet `economy` is.
    pub(crate) fn give(&self, economy: &mut Economy, amount: NativeF32Bits) {
        let ares_score =
            || X87::ftol_i32_low_masked(X87::mul(X87::load_f32(amount), X87::load_i32(5)));
        match self {
            Self::Stock { value, income } => economy.add_tiberium_credits(*value, amount, *income),
            Self::AresCash { value, income } => {
                economy.add_score(ares_score());
                economy.add_credits(worth(amount, *value, *income));
            }
            Self::AresStore {
                slot,
                silos,
                capacity,
                pricing,
            } => {
                economy.add_score(ares_score());
                // A fifth type's slot lies past the four-slot store natively;
                // VERA stores none of it.
                if *slot < STORAGE_SLOTS {
                    economy
                        .ares_storage_mut()
                        .give(amount, *slot, silos, *capacity, *pricing);
                }
            }
        }
    }
}

/// The prices `owner`'s store is valued at ([`StoragePricing`]).
fn ares_storage_pricing(
    interner: &StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> StoragePricing {
    StoragePricing {
        values: std::array::from_fn(|slot| tiberium_value(rules, slot)),
        income: owner_income_mult(interner, houses, owner, rules),
    }
}

/// The owner's HouseType `IncomeMult` (`+0x148`).
fn owner_income_mult(
    interner: &StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> NativeF32Bits {
    crate::sim::house_state::income_mult_for_owner(houses, interner, rules, interner.resolve(owner))
}

/// The `+0x33C` store the owner's ledger holds for building `id`, which
/// the art reads instead of the building's own while it is in game.
pub(crate) fn ares_ledger_store(
    entities: &EntityStore,
    houses: &Houses,
    id: u64,
) -> Option<TiberiumStore> {
    let owner = entities.get(id)?.owner();
    houses
        .get(&owner)?
        .economy()
        .ares_storage()
        .building_store(id)
}

/// `TechnoExt::DepositTiberium @ 10044230` on the receiving `building`
/// (a refinery, or a slave's master): the purifier `bonus` always pays
/// cash; the raw `amount` pays cash too unless the building's type sets
/// `Refinery.UseStorage`, which gives it to the owner's House
/// ([`Self::give_tiberium`]). The cash, each part
/// `ftol(amount * Value * IncomeMult)`, goes in one Add_Credits when
/// positive; it adds no score. `TechnoExt::RefineTiberium @ 100461B0`
/// (the slave's) computes the same bonus first.
pub(crate) fn ares_deposit_tiberium(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    building: u64,
    slot: TiberiumTypeId,
    amount: NativeF32Bits,
    bonus: NativeF32Bits,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(building) else {
        return;
    };
    let owner = entity.owner();
    let use_storage = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.techno_combat().tiberium().refinery_use_storage());
    let slot = usize::from(slot.0);
    let (price, income) = (
        tiberium_value(rules, slot),
        owner_income_mult(interner, &*houses, owner, rules),
    );
    let mut value = 0_i32;
    if positive(bonus) {
        value = value.wrapping_add(worth(bonus, price, income));
    }
    if positive(amount) {
        if use_storage {
            give_tiberium(
                entities, interner, session, houses, owner, amount, slot, rules,
            );
        } else {
            value = value.wrapping_add(worth(amount, price, income));
        }
    }
    if value > 0 {
        crate::sim::credit_income::add_credits(&mut *houses, owner, value);
    }
}

/// Phobos `[General] Storage.TiberiumIndex=`: a unit's raw unload at a
/// `Refinery.UseStorage` refinery is stored as the configured tiberium type
/// instead of the harvested one (`RulesExt::Storage_TiberiumIndex`, hook
/// `0x0073E474`). Phobos converts the bales by value,
/// `amount * actual.Value / stored.Value`, stores the result with
/// `HouseClass::GiveTiberium` and zeroes the raw amount; the purifier bonus
/// still takes the ordinary cash path. Returns whether the raw amount was
/// redirected.
///
/// Outside values are refused: a target outside the four storage slots or
/// the loaded tiberium types, or a non-positive actual/stored value, keeps
/// the stock payment instead of dividing by zero or dropping the load.
pub(crate) fn phobos_store_tiberium(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    building: u64,
    actual_slot: TiberiumTypeId,
    amount: NativeF32Bits,
    rules: &RuleSet,
) -> bool {
    // The data master switch and the player's setting are stronger than the
    // key: rules keep the parsed value so the switch decision can see it, but
    // a game with Phobos off must keep the stock unload.
    if !rules.phobos() {
        return false;
    }
    let index = rules.general.phobos_storage_tiberium_index;
    let Ok(target) = usize::try_from(index) else {
        return false;
    };
    if target >= STORAGE_SLOTS || target >= rules.tiberium_types.types().len() {
        return false;
    }
    let Some(entity) = entities.get(building) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !object.techno_combat().tiberium().refinery_use_storage() {
        return false;
    }
    let (actual, stored) = (
        tiberium_value(rules, usize::from(actual_slot.0)),
        tiberium_value(rules, target),
    );
    if actual <= 0 || stored <= 0 {
        return false;
    }
    let amount = f32::from_bits(amount.bits());
    if !(amount > 0.0) {
        return false;
    }
    // Phobos builds with SSE2 and default `/fp:precise`: each float
    // operation rounds to binary32 before the next.
    let converted = amount * actual as f32 / stored as f32;
    if !converted.is_finite() {
        return false;
    }
    give_tiberium(
        entities,
        interner,
        session,
        houses,
        entity.owner(),
        NativeF32Bits::from_bits(converted.to_bits()),
        target,
        rules,
    );
    true
}

/// `HouseClass::GiveTiberium @ 0x004F9610` (stock Add_Tiberium_Credits)
/// for `owner`: `amount` units of tiberium type `slot`, as
/// [`Self::tiberium_gift`] picks it. Its callers come here: the
/// unload's two calls (`0x0073E4A9`, `0x0073E4C9`) and the slave's
/// (`0x00522D71..0x00522E36`), Ares' DepositTiberium (`10044230`) and the
/// sale's store payout (`0x0044A232..0x0044A285`); `[Basic] FillSilos=`
/// (`0x00684F58`) gives one gift many times instead.
pub(crate) fn give_tiberium(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    owner: InternedId,
    amount: NativeF32Bits,
    slot: usize,
    rules: &RuleSet,
) {
    let Some(gift) = tiberium_gift(entities, interner, session, &*houses, owner, slot, rules)
    else {
        return;
    };
    if let Some(house) = houses.get_mut(&owner) {
        gift.give(house.economy_mut(), amount);
    }
}

/// What GiveTiberium (`0x004F9610`) does for `owner` and tiberium type
/// `slot`. When the money takes its Ares form ([`RuleSet::ares_form`])
/// it is Ares 3.0 `HouseClass_GiveTiberium_Storage @ 10024290`: a
/// campaign House or a human one stores ([`AresTiberiumStorage`]), any
/// other is paid cash. Otherwise it is the stock body. A slot no type
/// fills is worth 0 (natively it reads past `TiberiumClass::Array`).
/// None for a House not in the game.
pub(crate) fn tiberium_gift(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    slot: usize,
    rules: &RuleSet,
) -> Option<TiberiumGift> {
    let house = houses.get(&owner)?;
    let (value, income) = (
        tiberium_value(rules, slot),
        owner_income_mult(interner, houses, owner, rules),
    );
    if !rules.ares_form() {
        return Some(TiberiumGift::Stock { value, income });
    }
    let policy = session.rule_policy();
    if policy.uses_ai_economy() && !house.is_human() && !house.computer_uses_player_economy(policy)
    {
        return Some(TiberiumGift::AresCash { value, income });
    }
    let silos = house
        .economy()
        .ares_storage()
        .building_ids()
        .filter_map(|id| {
            let (entity, status) = entities.get_with_status(id)?;
            if status.in_limbo() {
                return None;
            }
            let storage = interner.object_type(entity.type_ref(), rules)?.storage;
            (storage > 0).then_some((id, storage))
        })
        .collect();
    Some(TiberiumGift::AresStore {
        slot,
        silos,
        capacity: house.tracking().storage_capacity(),
        pricing: ares_storage_pricing(interner, houses, owner, rules),
    })
}

/// `HouseClass::Added_To_Game @ 0x00502B83` for a building: its store
/// (zero unless it left another House holding tiberium) joins its
/// owner's store, which then holds it.
pub(crate) fn ares_storage_added_to_game(
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.category() != EntityCategory::Structure {
        return;
    }
    let owner = entity.owner();
    let storage = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| object.storage);
    if !houses.contains_key(&owner) {
        return;
    }
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let store = TiberiumStore::from_amounts(entity.building_art.take_storage_amounts());
    if storage <= 0 && store.is_empty() {
        return;
    }
    let pricing = ares_storage_pricing(interner, &*houses, owner, rules);
    if let Some(house) = houses.get_mut(&owner) {
        house
            .economy_mut()
            .ares_storage_mut()
            .merge_building(id, store, pricing);
    }
}

/// `HouseClass::Removed_From_Game @ 0x00502801..0x00502821` for a
/// building: its store leaves the receiving House's (`owner`, pinned by
/// the caller) and stays with the building.
pub(crate) fn ares_storage_removed_from_game(
    entities: &mut EntityStore,
    houses: &mut Houses,
    id: u64,
    owner: InternedId,
) {
    let Some(store) = houses
        .get_mut(&owner)
        .and_then(|house| house.economy_mut().ares_storage_mut().withdraw_building(id))
    else {
        return;
    };
    if let Some(entity) = entities.get_mut(id) {
        entity.building_art.restore_storage_amounts(store.amounts());
    }
}

/// Ares 3.0 `BuildingClass_Destroy_Refinery @ 10023DA0` (hook
/// `0x441B30`, after the Explodes= fires of `DestructionEffects`): the
/// destroyed building's store leaves it and its House a whole unit up
/// per slot ([`AresTiberiumStorage`]); with its type's `TiberiumSpill`
/// each unit becomes one tiberium of its slot in the cell of a point
/// `RandomRanged(256, 768)` leptons from its Location in a random
/// direction (`MapClass::GetRandomCoordsNear @ 0x0049F420`, cell
/// centred: one more draw), through `CellClass::IncreaseTiberium`.
pub(crate) fn ares_destroy_refinery_storage(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let owner = entity.owner();
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let spill = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.techno_combat().tiberium().tiberium_spill());
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    let removed = house
        .economy_mut()
        .ares_storage_mut()
        .destroy_building_store(id);
    if !spill || removed.iter().all(|&bales| bales <= 0) {
        return;
    }
    let grid = cell_grid(
        playfield_bounds,
        playfield_size_height,
        map.resolved_terrain.as_ref(),
    );
    if !ares_tiberium_batch_ready(map.resolved_terrain.as_ref(), map.overlay_grid.as_ref()) {
        return;
    }
    let mut placed = Vec::new();
    let result = ares_refinery_spill_cells(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        debug_tools,
        rng,
        native_unique_ids_slot,
        load_objects,
        lifecycle_test_events,
        sounds,
        lighting_sources,
        projectiles,
        waves,
        &*houses,
        map,
        dirty_cells,
        alpha_shapes,
        removed,
        grid,
        location,
        rules,
        &mut placed,
    );
    finish_ares_tiberium_batch(
        playfield_bounds,
        object_placement_scope_depth,
        &substrate.entities,
        &*interner,
        &mut map.zone_grid,
        &mut map.path_grid,
        &mut map.structure_navigation_cells,
        &mut map.resolved_terrain,
        map.bridge_state.as_ref(),
        &mut map.overlay_grid,
        &mut *dirty_cells,
        rules,
        &placed,
        result,
    );
}

/// [`Self::ares_destroy_refinery_storage`]'s placements: one tiberium of
/// its slot per `removed` unit.
fn ares_refinery_spill_cells(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    world_map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    removed: [i32; STORAGE_SLOTS],
    grid: crate::map::cell_index::CellGrid,
    location: crate::sim::components::DriveCoord,
    rules: &RuleSet,
    placed: &mut Vec<(u16, u16)>,
) -> Result<(), crate::sim::crates::RuntimeOverlayError> {
    for (slot, bales) in removed.into_iter().enumerate() {
        for _ in 0..bales.max(0) {
            let distance = rng.next_range_i32_inclusive(256, 768);
            let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
                grid,
                &mut *rng,
                location.x,
                location.y,
                distance,
                crate::sim::combat::inviso_scatter::RandomDirectionSnap::CellCenter,
            );
            let cell = (
                crate::util::lepton::lepton_to_cell(x)
                    .try_into()
                    .unwrap_or(u16::MAX),
                crate::util::lepton::lepton_to_cell(y)
                    .try_into()
                    .unwrap_or(u16::MAX),
            );
            placed.extend(
                crate::sim::tiberium::place_tiberium(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    terrain_objects,
                    ore_growth_config,
                    ore_growth_state,
                    session,
                    debug_tools,
                    rng,
                    native_unique_ids_slot,
                    load_objects,
                    lifecycle_test_events,
                    sounds,
                    lighting_sources,
                    projectiles,
                    waves,
                    houses,
                    world_map,
                    dirty_cells,
                    alpha_shapes,
                    rules,
                    rules.overlay_registry(),
                    cell,
                    TiberiumTypeId(slot as u8),
                    1,
                )?
                .map(|placement| placement.cell()),
            );
        }
    }
    Ok(())
}

/// The sale's store payout (`BuildingClass::Mission_Selling
/// 0x0044A232..0x0044A285`, after its Limbo): each non-empty slot of
/// the sold building's store empties into GiveTiberium as
/// `(float)ftol(amount)` ([`Self::give_tiberium`], Ares' body here): a
/// storing House moves it into its other silos, as room allows.
pub(crate) fn ares_sale_storage_payout(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let owner = entity.owner();
    let mut store = TiberiumStore::from_amounts(entity.building_art.take_storage_amounts());
    while let Some(slot) = store.first_non_empty() {
        let removed = store.remove_amount(store.amount(slot), slot);
        let amount = as_float(X87::ftol_i32_low_masked(X87::load_f32(removed)));
        give_tiberium(
            &*entities, interner, session, houses, owner, amount, slot, rules,
        );
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_tiberium_storage_tests.rs"]
mod tests;
