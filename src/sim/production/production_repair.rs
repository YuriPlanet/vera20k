//! Building repair: a building's repair byte (`BuildingClass+0x6E8`), what
//! starts and stops it, and the repair step it pays for.
//!
//! - [`toggle_repair`] (`BuildingClass::ToggleRepair @ 0x00446FF0`, vt+0x19C)
//!   switches the byte: the player's REPAIR event toggles it
//!   (`EventClass::Execute 0x004C6EFD`), the computer's auto-repair start
//!   starts it (`0x00450708`) and each Selling visit stops it
//!   (`BuildingClass::Mission_Selling 0x00449C41`).
//! - [`update_repair_and_power`] (`BuildingClass::UpdateRepairAndPower @
//!   0x00450630`) runs in each building's LogicVector visit, from
//!   `BuildingClass::Update` (`0x004401B6`) after its Techno AI: a building a
//!   house may repair ([`can_repair_building`]) takes the computer's
//!   low-credit sale while the owner's money is below `[AI] CreditReserve=`,
//!   else the computer's auto-repair start; then the repair step.
//! - `HouseClass::Update` releases the auto-repair latch on its timer
//!   ([`HouseState::release_repair_latch`](crate::sim::house_state::HouseState::release_repair_latch)).
//!
//! Evidence: `tools/spatial_oracle/building_repair.json` (the step cost in
//! `cost` rows, ToggleRepair in `toggle` rows, UpdateRepairAndPower from its
//! entry in `update` rows, the latch release in `release` rows), replayed by
//! `building_repair_oracle_tests`; the low-credit sale in
//! `building_sale.json`'s `ai_sale` rows (`building_sale_oracle_tests`); the
//! damage-state and smoke tail in `building_art_transition.json`'s repair
//! rows.
//!
//! The repair byte's other reader is the wrench `TechnoClass::DrawExtras`
//! draws over a repairing building (`app::presentation::ui_overlays`).
//!
//! RESIDUALS:
//! - Repair phase `+6DE` is omitted: Building CRC4543EB reads it; the active
//!   multiplayer checksum64DAB0 does not consume that class CRC.
//! - Presentation: the repair step's redraw byte (`+0x80`, from
//!   `BuildingClass::GetCurrentFrame 0x0043EF90`).
//! - ToggleRepair's sounds and EVA play only for the owner's local player
//!   (the app's `audible_to` gate), which is `IsHumanPlayer` outside
//!   campaigns; in a campaign it reads `+0x1EC`/`+0x1ED` instead (dormant
//!   while campaigns do not launch).
//! - `UnitClass::Deploy` marks the deployed building AI-repairable when its
//!   owner is not the local player (`IsHumanPlayer`, `0x007397E4`); VERA asks
//!   whether a human controls the owner, the same in a skirmish. Another
//!   human's building differs, which only the Building CRC reads: the
//!   auto-repair start admits a human-controlled owner anyway.
//! - The IDIVs of the step period (`0x0045083F`) and the step cost
//!   (`0x007120EC`, `0x007120F7`) fault natively on a zero divisor; VERA
//!   panics there.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::credit_income::{available_money, spend_money};
use crate::sim::intern::InternedId;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

use super::production_sell::{SellOrder, leave_sell_back};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::building_art::refresh_building_damage_state;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::object_has_trigger_tag;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::lifecycle::ObjectPlacementScope;

/// Exact origin of a repair-byte 0<->1 switch, carried in `RepairToggled.other`
/// so automatic/engineer/capture/selling/debug switches can never be
/// mistaken for an explicit `ToggleRepair` command (`Command = 0`, the
/// original wire shape). SDK/Bot legacy command matching accepts only 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepairToggleSource {
    Command = 0,
    Automatic = 1,
    Engineer = 2,
    Capture = 3,
    Selling = 4,
    DebugTrainer = 5,
}

/// One building's repair byte changing, with the owner and type it had then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RepairToggle {
    pub(crate) building: u64,
    pub(crate) owner: InternedId,
    pub(crate) type_ref: InternedId,
    /// The byte's new value; it held the other one before.
    pub(crate) on: bool,
    pub(crate) source: RepairToggleSource,
}

/// VERA-only repair switches the low-level repair writers made, in order,
/// each waiting to be raised as one `RepairToggled` module event. The world
/// caller drains them right after the call that made them
/// (`Simulation::drain_repair_toggles`); never saved, hashed or compared.
#[derive(Debug, Clone, Default)]
pub(crate) struct RepairToggles {
    waiting: Vec<RepairToggle>,
}

impl RepairToggles {
    pub(crate) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Note a repair byte that has just changed.
    pub(crate) fn record(&mut self, toggle: RepairToggle) {
        self.waiting.push(toggle);
    }

    /// Take every waiting switch, oldest first.
    pub(crate) fn take(&mut self) -> Vec<RepairToggle> {
        std::mem::take(&mut self.waiting)
    }
}

/// ToggleRepair's control argument. No caller passes any other value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairControl {
    /// `-1`: the REPAIR event's toggle.
    Toggle,
    /// `0`: stop; a building not repairing stays silent.
    Stop,
    /// `1`: start; a building already repairing stays silent.
    Start,
}

/// Set one building's repair byte and record an exact 0<->1 transition for
/// `RepairToggled` emission. Returns whether the byte changed. Used by
/// automatic stop sites (repair step) that do not go through `toggle_repair`.
pub(crate) fn set_repairing(
    substrate: &mut ObjectSubstrate,
    id: u64,
    on: bool,
    source: RepairToggleSource,
) -> bool {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    let previous = entity.building.repairing.is_on();
    if previous == on {
        return false;
    }
    if on {
        entity.building.repairing.start();
    } else {
        entity.building.repairing.stop();
    }
    let owner = entity.owner();
    let type_ref = entity.type_ref();
    substrate.repair_toggles.record(RepairToggle {
        building: id,
        owner,
        type_ref,
        on,
        source,
    });
    true
}
/// `BuildingClass::ToggleRepair @ 0x00446FF0`. After the control changes the
/// repair byte: a repair switched on at exactly Strength (`CMP/JNZ`,
/// `0x0044705B`) plays `[AudioVisual] ScoldSound=`; one switched on at any
/// other health flashes for the owner's player and announces `EVA_Repairing`
/// (`0x004470B7`) and, like a repair switched off,
/// plays `GenericClick=` — each at the building's Location (`VocClass::PlayAt
/// 0x007509E0`) and only for the owner's player (`HouseClass::IsHumanPlayer
/// @ 0x0050B6F0`; the app applies that gate). Returns whether the building
/// took the control.
pub(crate) fn toggle_repair(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
    control: RepairControl,
    source: RepairToggleSource,
) -> bool {
    let Some((strength, owner_is_player)) = substrate.entities.get(id).and_then(|entity| {
        interner
            .object_type(entity.type_ref(), rules)
            .map(|object| {
                (
                    object.strength,
                    house_is_human_player(session, houses, entity.owner()),
                )
            })
    }) else {
        return false;
    };
    let Some((entity, health)) = substrate.entities.get_mut_with_health(id) else {
        return false;
    };
    if !entity.category().is_structure() {
        return false;
    }
    let previous = entity.building.repairing.is_on();
    match control {
        RepairControl::Toggle => entity.building.repairing.toggle(),
        RepairControl::Stop if !previous => return true,
        RepairControl::Stop => entity.building.repairing.stop(),
        RepairControl::Start if previous => return true,
        RepairControl::Start => entity.building.repairing.start(),
    }
    let on = entity.building.repairing.is_on();
    let at_strength = health.current() == strength;
    let owner = entity.owner();
    // The building being repaired is already resolved here; carry its type
    // out so the EVA line can name it without a second lookup.
    let type_id = entity.type_ref();
    let position = entity.position;
    // Record every real 0<->1 switch with the owner/type at this write; the
    // command/world boundary drains it into one exact `RepairToggled` event.
    if on != previous {
        substrate.repair_toggles.record(RepairToggle {
            building: id,
            owner,
            type_ref: type_id,
            on,
            source,
        });
    }
    let sound = if on && at_strength {
        rules.general.scold_sound.as_deref()
    } else {
        if on {
            // ToggleRepair447082..447091: House50B6F0 admits Building
            // vt+148 Flash(7), before EVA/GenericClick. Reuse the shared
            // disguise/countdown owner, not a separate repair flash timer.
            // Original call arguments: building_repair.json toggle events.
            if owner_is_player {
                substrate.flash_building(id, 7, session.binary_frame());
            }
            sounds.emit(SimSoundEvent::Repairing { owner, type_id });
        }
        rules.general.generic_click_sound.as_deref()
    };
    if let Some(sound) = sound {
        sounds.emit(SimSoundEvent::voc_at_for(
            rules.sound_name(sound),
            Some([owner, owner]),
            &position,
        ));
    }
    true
}

/// `TechnoClass::EngineerRepair @ 0x00701410` (vt+40C). Restore actual+6C
/// and estimated+70 independently to live Strength. The Building-only tail
/// stops paid repair, transitions its owned art slots and plays the resolved
/// AudioVisual/BuildingRepairedSound at GetCoords(false), in that order.
///
/// This does not sample Building+544 or invalidate House power: original
/// 440042..440074 owns that later building-visit boundary. Mark(2) at70141A
/// requests presentation redraw; it does not write either health sample or
/// House dirty flag. Executable comparisons: engineer_repair_joined.
pub(crate) fn engineer_repair(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
    engineer_id: u64,
) -> bool {
    let Some((strength, building_amount, building_sound)) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| {
            (
                object.strength,
                object.engineer_repair_amount(),
                object
                    .building_repaired_sound()
                    .map(|sound| sound.map(str::to_owned)),
            )
        })
    else {
        return false;
    };
    let engineer_amount = substrate
        .entities
        .get(engineer_id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map_or(0, |object| object.engineer_repair_amount());
    let current = substrate
        .entities
        .get_with_core(id)
        .map_or(strength, |(_, core)| core.health().current());
    let repaired_health = if strength > 0 {
        let health_percentage = f64::from(current) / f64::from(strength);
        let repair = |amount: i32| -> i32 {
            if amount > 0 {
                current.saturating_add(amount).clamp(0, strength)
            } else if amount < 0 {
                let percentage = (health_percentage - f64::from(amount) / 100.0).clamp(0.0, 1.0);
                (f64::from(strength) * percentage).round() as i32
            } else {
                strength
            }
        };
        repair(building_amount).min(repair(engineer_amount))
    } else {
        current
    };
    let Some((entity, health)) = substrate.entities.get_mut_with_health(id) else {
        return false;
    };
    health.set(repaired_health);
    let is_structure = entity.category().is_structure();
    if let Some(est) = substrate.entities.estimated_health_mut(id) {
        est.reset(repaired_health);
    }
    if !is_structure {
        return true;
    }
    toggle_repair(
        &mut *substrate,
        &*interner,
        session,
        &mut *sounds,
        houses,
        rules,
        id,
        RepairControl::Stop,
        RepairToggleSource::Engineer,
    );
    refresh_building_damage_state(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
    let sound = match building_sound {
        Some(sound) => sound,
        None => rules.general.building_repaired_sound.clone(),
    };
    if let Some(sound) = sound.as_deref()
        && !sound.is_empty()
        && let Some((entity, status)) = substrate.entities.get_with_status(id)
    {
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            resolved_terrain.as_ref(),
        );
        let mut position = entity.position;
        position.put_world_xy([coord.x, coord.y]);
        position.put_z(coord.z);
        sounds.emit(SimSoundEvent::voc_at(rules.sound_name(sound), &position));
    }
    true
}

/// The wrench's type permission. `BuildingClass::Can_Repair @ 0x00452630`
/// tests ClickRepairable (+0x157A) and the one-cell undeploy restriction
/// (0x00465D40); its TechnoClass base (0x00701140) tests Repairable (+0xCCC).
/// Phobos `ConsideredVehicle=` replaces the `0x00465D40` answer, so the
/// restriction reads [`ObjectType::is_1x1_with_undeploy`].
fn wrench_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    require_damage: bool,
) -> bool {
    let Some((entity, core)) = entities.get_with_core(id) else {
        return false;
    };
    if !entity.category().is_structure() || core.health().current() == 0 {
        return false;
    }
    let Some(object) = entity_object_type(interner, entity, rules) else {
        return false;
    };
    object.click_repairable
        && object.repairable
        && (!require_damage || core.health().current() != object.strength)
        && !object.is_1x1_with_undeploy()
}

/// VERA checks the wrench's static permission at the REPAIR receiver. The
/// native receiver (0x004C6ED2) accepts an alive full-health building too.
pub fn player_repair_type_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    wrench_admits(entities, interner, rules, id, false)
}

/// `BuildingClass::Can_Repair @ 0x00452630`: the wrench and the computer only
/// offer to repair a permitted building whose health differs from Strength.
pub fn can_repair_building(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    wrench_admits(entities, interner, rules, id, true)
}

/// VERA Auto Repair (`docs/en/auto-repair.md`): `owner`'s buildings a player
/// would click with the wrench now, in stored-id order. Each is one the house
/// may repair ([`can_repair_building`]), on neither Construction nor Selling
/// and not repairing already: what [`update_repair_and_power`] and the
/// computer's auto-repair start ask before starting one (`0x00450630`,
/// `0x004506B2`). The owner's available money also covers a repair step for
/// each, after the steps of the repairs already running, because the step
/// stops a repair it cannot pay for (`0x00450813`): more starts than that
/// would stop again at once. Read only: the player's own game sends each the
/// ordinary REPAIR event, and stock play never asks.
pub fn buildings_wanting_repair(
    entity_store: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> Vec<u64> {
    let entities = entity_store;
    let step_cost = |id: u64| {
        let entity = entities.get(id)?;
        let object = interner.object_type(entity.type_ref(), rules)?;
        Some(i64::from(repair_step_cost(rules, object)))
    };
    let owned = entities.owned_ids(owner, EntityCategory::Structure);
    let running: i64 = owned
        .iter()
        .filter(|&&id| {
            entities
                .get(id)
                .is_some_and(|entity| entity.building.repairing.is_on())
        })
        .filter_map(|&id| step_cost(id))
        .sum();
    let mut money = i64::from(available_money(houses, owner)) - running;
    owned
        .iter()
        .copied()
        .filter(|&id| {
            let Some((entity, hot)) = entities.get_with_hot(id) else {
                return false;
            };
            if entity.building.repairing.is_on()
                || hot.mission().is_constructing_or_selling()
                || !can_repair_building(entity_store, interner, rules, id)
            {
                return false;
            }
            match step_cost(id) {
                Some(cost) if money >= cost => {
                    money -= cost;
                    true
                }
                _ => false,
            }
        })
        .collect()
}

/// Shared TechnoType repair step cost, vt+0xB0 (`0x007120D0`):
/// its virtual GetCost (vt+0xAC, [`RuleSet::type_cost`]) over the
/// `Strength / RepairStep` steps (both IDIV), times `RepairPercent=` under the
/// ambient PC53/chop x87 word, through `ftol`, and at least 1. Retail 15% is
/// just below .15, so per-step shares of 20, 40 and 100 cost 2, 5 and 14.
///
/// Phobos `[General] FixRepairStepCost` replaces that step division with the
/// floating-point one its `0x007120DD` hook writes: the cost is shared over
/// `max(Strength / (double)RepairStep, 1.0)` steps, so a type whose Strength
/// is not a multiple of RepairStep stops paying for whole steps it never
/// repairs. The hook takes the body over even with the key off, and its
/// integer branch still multiplies `RepairPercent=` in Phobos's binary64
/// build, so a Phobos game without the key can differ from retail's x87 word
/// by one credit on a share that lands on a rounding boundary.
pub fn repair_step_cost(rules: &RuleSet, object: &ObjectType) -> i32 {
    let step = rules.general.repair_step;
    // gamemd traps at 0x007120EC on `RepairStep=0`; VERA carries on with the
    // floor of 1 below: no step count exists to share the cost over.
    if step == 0 {
        return 1;
    }
    let cost = rules.type_cost(object);
    if rules.fix_repair_step_cost() {
        let steps = (f64::from(object.strength) / f64::from(step)).max(1.0);
        let share = f64::from(cost) / steps;
        return ((share * rules.general.repair_percent) as i32).max(1);
    }
    if rules.phobos() {
        // The hook's off branch: the integer share, then the binary64 build's
        // `RepairPercent=` multiply, not retail's x87 word.
        let steps = object.strength.checked_div(step).unwrap_or(0).max(1);
        let share = cost.checked_div(steps).unwrap_or(cost);
        return ((f64::from(share) * rules.general.repair_percent) as i32).max(1);
    }
    let Some(steps) = object.strength.checked_div(step) else {
        return 1;
    };
    // gamemd traps at 0x007120F7 when Strength is below RepairStep (no whole
    // step); VERA carries on: the one step that repairs it bears the cost.
    let share = cost.checked_div(steps).unwrap_or(cost);
    X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(share),
        X87::load_f64(NativeF64Bits::from_bits(
            rules.general.repair_percent.to_bits(),
        )),
    ))
    .max(1)
}

/// VERA's Convenience Help: what the running repair of `entity` still
/// needs at `frame`, by [`repair_step`]'s own cadence: the frames until the
/// step that reaches Strength, and what those steps cost. `None` while it is
/// not repairing, is at Strength, or never finishes (a zero period or
/// `RepairStep=`). An estimate: a house that runs out of money stops (or,
/// under Ares, waits) sooner. Read only; the draw shows it.
pub fn repair_remaining(
    entity: &crate::sim::game_entity::GameEntity,
    health: crate::sim::combat::Health,
    object: &ObjectType,
    rules: &RuleSet,
    frame: u32,
) -> Option<(i32, i32)> {
    let step = rules.general.repair_step;
    let period =
        crate::sim::combat::veterancy::self_heal_interval_frames(rules.general.repair_rate_minutes);
    let missing = object.strength.saturating_sub(health.current());
    if !entity.building.repairing.is_on() || step <= 0 || period <= 0 || missing <= 0 {
        return None;
    }
    let steps = (missing - 1) / step + 1;
    // A step is due on each frame that is a multiple of the period.
    let first = (period - (frame as i32).rem_euclid(period)) % period;
    let frames = first.saturating_add((steps - 1).saturating_mul(period));
    Some((
        frames,
        steps.saturating_mul(repair_step_cost(rules, object)),
    ))
}

/// `BuildingClass::UpdateRepairAndPower @ 0x00450630`, in the building's
/// LogicVector visit. A building of an owner whose CurrentIQ (`+0x24C`)
/// reaches `[IQ] RepairSell=`, on neither Construction nor Selling
/// (`MissionCom::is_constructing_or_selling`), that the house can repair
/// ([`can_repair_building`]) takes the computer's low-credit sale while the
/// owner's available money is below `[AI] CreditReserve=` (`0x00450781`),
/// else the computer's auto-repair start (`0x004506B2`). Every building then
/// takes the repair step (`0x00450813`): a building the low-credit sale
/// sells takes it behind the sale, both left for the world caller
/// ([`crate::sim::world::CallFollowUp::SellBack`]).
pub(crate) fn update_repair_and_power(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    triggers: &TriggerRuntime,
    debug_tools: &crate::sim::world::gated::DebugTools,
    rules: &RuleSet,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
        return;
    };
    let owner = entity.owner();
    let admitted = houses
        .get(&owner)
        .is_some_and(|house| house.current_iq() >= rules.general.iq_repair_sell)
        && !hot.mission().is_constructing_or_selling()
        && can_repair_building(&substrate.entities, &*interner, rules, id);
    if admitted {
        if available_money(&*houses, owner) < rules.general.credit_reserve {
            // A sale it ordered carries the repair step behind it.
            if low_credit_sale(
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &*interner,
                session,
                rng,
                &*houses,
                triggers,
                rules,
                id,
                registry,
            ) {
                return;
            }
        } else if !crate::sim::cheats::debug_flags_for(session, debug_tools, houses, owner)
            .auto_repair
        {
            // Custom IQ rules can enable this paid start for a human house.
            // Keep the low-credit sale decision independent of the trainer.
            auto_repair_start(
                &mut *substrate,
                &*interner,
                session,
                &mut *rng,
                &mut *sounds,
                &mut *houses,
                rules,
                id,
            );
        }
    }
    repair_step(
        object_placement_scope.depth(),
        &mut *substrate,
        &mut *interner,
        building_upgrade_art_names,
        &mut *terrain_objects,
        ore_growth_config,
        &mut *ore_growth_state,
        session,
        &mut *rng,
        &mut *native_unique_ids_slot,
        &mut *fog,
        &mut *lifecycle_test_events,
        &mut *sounds,
        &mut *projectiles,
        &mut *waves,
        &mut *houses,
        &mut *expiry_listeners,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        &mut *dirty_cells,
        power_states,
        &mut *alpha_shapes,
        rules,
        id,
    );
}

/// [`update_repair_and_power`] as its world caller makes it, with the sale
/// and repair step it left applied right after.
#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    pub fn update_repair_and_power(
        &mut self,
        rules: &RuleSet,
        id: u64,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        update_repair_and_power(
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.houses,
            &mut self.expiry_listeners,
            &mut self.map,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            &self.trigger_runtime,
            &self.debug_tools,
            rules,
            id,
            registry,
        );
        self.apply_call_follow_ups(rules, effects);
        self.drain_repair_toggles(rules, effects);
    }
}

/// The computer's low-credit sale (`0x00450781..0x0045080D`): a campaign
/// building carries its AI sale byte (`+0x6DC`); an enemy has hit it
/// (`+0x3D1`); the owner's authored IQ (`+0x1D0`, unsigned) reaches
/// `[IQ] SellBack=`. A skirmish house's authored IQ is zero, so under the
/// retail `SellBack=2` no skirmish building gets this far and none draws.
/// Then `RandomRanged(0, 0x32)` on the Scenario stream (`0x004507C4`) must
/// fall below the owner's TechLevel (unsigned), and a tagged building
/// (`Object+0x34`, `0x004507D7..0x004507DC`), a construction yard
/// (`Factory=BuildingType`, `Type+0xEB8 == 7`, `0x004507DE`) and one at or
/// above ConditionRed (`0x004507ED`) stay. The rest take [`sell_back`]'s
/// computer order (`0x0045080D`), which this leaves for the world caller
/// with the repair step that follows it (`0x00450813`,
/// [`crate::sim::world::CallFollowUp::SellBack`]): true when it left them.
fn low_credit_sale(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    let Some((entity, core)) = entities.get_with_core(id) else {
        return false;
    };
    let Some(house) = houses.get(&entity.owner()) else {
        return false;
    };
    if !((session.rule_policy().uses_ai_economy() || entity.seldom.ai_sell_repair.ai_sellable())
        && entity.seldom.ai_sell_repair.was_attacked_by_enemy()
        && house.authored_iq() as u32 >= rules.general.iq_sell_back as u32)
    {
        return false;
    }
    let tech_level = house.tech_level();
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let yard = object.factory_type() == Some(FactoryType::BuildingType);
    // 4507F7..450805 tests x87 C0: less and unordered both sell.
    let below_red = matches!(
        core.health()
            .compare_ratio(object.strength, rules.general.condition_red),
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
    );
    let roll = rng.next_range_u32_inclusive(0, 0x32);
    // UpdateRepairAndPower4507D7..4507DC checks raw Object+34 after
    // the roll: even a disabled Trigger's attached Tag vetoes this order.
    if roll >= tech_level as u32 || object_has_trigger_tag(triggers, id) || yard || !below_red {
        return false;
    }
    leave_sell_back(
        entities,
        &mut *call_follow_ups,
        interner,
        rules,
        id,
        SellOrder::Computer,
        registry.is_some(),
        true,
    )
    .is_some()
}

/// The computer's auto-repair start (`0x004506B2..0x0045077C`). The owner's
/// latch (`+0x245`) holds it, a building already repairing skips it, and only
/// a captured building (`+0x6E3`), an AI-repairable one (`+0x6CB`) or one
/// whose owner a human controls (`HouseClass::IsControlledByHuman @
/// 0x0050B730`) starts: the latch set, [`toggle_repair`]`(Start)`, and for an
/// owner no human controls the latch timer armed at this frame for
/// `RandomRanged(ftol(RepairDelay * 225), ftol(RepairDelay * 1800))` frames on
/// the Scenario stream (`0x00450759`). Retail `RepairDelay=.02` as ReadDouble
/// stores it draws from 4..35 frames; `.05` from 11..90.
fn auto_repair_start(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    id: u64,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let owner = entity.owner();
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.repair_start_latch() || entity.building.repairing.is_on() {
        return;
    }
    let controlled = house.is_controlled_by_human(session.rule_policy());
    if !(entity.building.has_been_captured.is_set()
        || entity.seldom.ai_sell_repair.ai_repairable()
        || controlled)
    {
        return;
    }
    let delay = house.repair_delay();
    houses
        .get_mut(&owner)
        .expect("the owner was just read")
        .latch_repair_start();
    toggle_repair(
        substrate,
        interner,
        session,
        sounds,
        &*houses,
        rules,
        id,
        RepairControl::Start,
        RepairToggleSource::Automatic,
    );
    if controlled {
        return;
    }
    let scaled = |factor: i32| {
        X87::ftol_i32_low_masked(X87::mul(
            X87::load_f64(NativeF64Bits::from_bits(delay.to_bits())),
            X87::load_i32(factor),
        ))
    };
    let (longest, shortest) = (scaled(1800), scaled(225));
    let time_left = rng.next_range_i32_inclusive(shortest, longest);
    let now = session.binary_frame() as i32;
    if let Some(house) = houses.get_mut(&owner) {
        house.arm_repair_latch(now, time_left);
    }
}

/// The repair step (`0x00450813..0x004509BB`): a repairing building, on a
/// frame the period `ftol(RepairRate * 900)` divides (the self-heal period,
/// signed IDIV), pays [`repair_step_cost`] if the owner's available money
/// covers it — otherwise the repair stops — through `HouseClass::Spend_Money
/// 0x004F9790`, and adds `RepairStep=` to Health and its estimate (`+0x70`,
/// both wrapping `ADD`s). At or past Strength (signed) both become Strength
/// and the repair stops. Then the damage state follows the new health
/// (`0x004508D7`) and a building back above ConditionYellow retires its
/// damage smoke (`0x0045096C`).
pub(crate) fn repair_step(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if !entity.building.repairing.is_on() {
        return;
    }
    let period =
        crate::sim::combat::veterancy::self_heal_interval_frames(rules.general.repair_rate_minutes);
    let frame = session.binary_frame() as i32;
    // gamemd traps at 0x0045083F on a zero period (`RepairRate` below 1/900
    // minute); VERA carries on: such a repair is never due.
    if frame.checked_rem(period) != Some(0) {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    // `RepairStep=0` heals nothing (gamemd traps on it in the cost at
    // 0x007120EC): the repair is switched off, where paying each period for
    // no health would drain the house.
    if rules.general.repair_step == 0 {
        set_repairing(substrate, id, false, RepairToggleSource::Automatic);
        return;
    }
    let (strength, cost) = (object.strength, repair_step_cost(rules, object));
    let owner = entity.owner();
    if available_money(&*houses, owner) < cost {
        // Ares 3.0 10014630 (hook 0x4509B4): with [General]
        // RepairStopOnInsufficientFunds=no a human-controlled house's repair
        // stays on (0x4509BB) and retries on a later period.
        let keeps_repairing = rules.ares_form()
            && !rules.ares_repair_stop_on_insufficient_funds()
            && houses.get(&owner).is_some_and(|house| {
                house.uses_player_economy_or_combat_rules(session.rule_policy())
            });
        if !keeps_repairing {
            set_repairing(substrate, id, false, RepairToggleSource::Automatic);
        }
        return;
    }
    spend_money(&mut *houses, owner, cost);
    let step = rules.general.repair_step;
    let full = if let Some((_, health)) = substrate.entities.get_mut_with_health(id) {
        health.heal(step);
        let full = health.current() >= strength;
        if full {
            health.set(strength);
        }
        full
    } else {
        return;
    };
    if full {
        set_repairing(substrate, id, false, RepairToggleSource::Automatic);
    }
    if let Some(est) = substrate.entities.estimated_health_mut(id) {
        est.add_repair(step);
        if full {
            est.reset(strength);
        }
    }
    refresh_building_damage_state(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
    Simulation::retire_damage_smoke_after_heal(&*interner, &mut *substrate, id, rules);
}

#[cfg(all(test, tests_sim_production))]
mod invalid_rule_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn cost(general: &str) -> i32 {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nRepairPercent=15%\n{general}[BuildingTypes]\n0=B\n[B]\nStrength=5\nCost=100\n"
        )))
        .unwrap();
        repair_step_cost(&rules, rules.object("B").unwrap())
    }

    /// gamemd traps at 0x007120EC (`RepairStep=0`) and 0x007120F7
    /// (`Strength < RepairStep`); VERA charges the floor and the whole share.
    #[test]
    fn repair_step_cost_survives_zero_divisors() {
        assert_eq!(cost("RepairStep=0\n"), 1);
        assert_eq!(cost("RepairStep=8\n"), 14);
    }

    fn cost_for(general: &str, strength: i32, cost: i32) -> i32 {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nRepairPercent=15%\n{general}[BuildingTypes]\n0=B\n[B]\nStrength={strength}\nCost={cost}\n"
        )))
        .unwrap();
        repair_step_cost(&rules, rules.object("B").unwrap())
    }

    /// Phobos 0x007120DD divides Strength by RepairStep in floating point, so
    /// 29 health over 10-health steps bears 2.9 steps of the cost, not 2:
    /// retail 100/2 = 50 -> 7, fixed 100/2.9 -> 5. The key alone turns Phobos
    /// on; `[General] Phobos=no` keeps the retail IDIV.
    #[test]
    fn fix_repair_step_cost_shares_the_cost_over_the_fractional_step_count() {
        let base = "RepairStep=10\n";
        assert_eq!(cost_for(base, 29, 100), 7);
        assert_eq!(
            cost_for(&format!("FixRepairStepCost=yes\n{base}"), 29, 100),
            5
        );
        assert_eq!(
            cost_for(
                &format!("Phobos=yes\nFixRepairStepCost=yes\n{base}"),
                29,
                100
            ),
            5
        );
        assert_eq!(
            cost_for(
                &format!("Phobos=no\nFixRepairStepCost=yes\n{base}"),
                29,
                100
            ),
            7
        );
    }

    /// The hook's `max(..., 1.0)` keeps the one-step floor when Strength is
    /// below RepairStep, and `RepairStep=0` still charges the floor of 1.
    /// The fixed branch's binary64 multiply rounds 100 x 15% to 15.0 (the
    /// retail x87 word chops the same share to 14), so this sub-step case
    /// charges the exact 15% share Phobos computes.
    #[test]
    fn fix_repair_step_cost_keeps_the_one_step_floor() {
        assert_eq!(
            cost_for("Phobos=yes\nFixRepairStepCost=yes\nRepairStep=8\n", 5, 100),
            15
        );
        assert_eq!(
            cost_for("Phobos=yes\nFixRepairStepCost=yes\nRepairStep=0\n", 5, 100),
            1
        );
    }

    /// The hook replaces the body even with the key off, and its SSE2 build
    /// multiplies `RepairPercent=` in binary64: 20 x 15% is 3 there but 2 in
    /// retail's x87 word. `Phobos=no` keeps retail.
    #[test]
    fn phobos_without_the_fix_uses_the_hooks_integer_share() {
        let base = "RepairStep=8\n";
        assert_eq!(cost_for(base, 40, 100), 2);
        assert_eq!(cost_for(&format!("Phobos=yes\n{base}"), 40, 100), 3);
        assert_eq!(
            cost_for(&format!("Phobos=no\n{base}"), 40, 100),
            2,
            "Phobos=no keeps retail"
        );
    }

    /// `RepairRate` below 1/900 minute is a zero period: gamemd traps at
    /// 0x0045083F, VERA's repair is never due.
    #[test]
    fn a_zero_repair_period_is_never_due() {
        let (mut sim, mut rules, id) = crate::sim::building_art::slot_test_fixture_with("");
        rules.general.repair_rate_minutes = 0.001;
        let (entity, health) = sim.substrate.entities.get_mut_with_health(id).unwrap();
        health.set_for_test(50);
        entity.building.repairing.set_for_test(true);
        repair_step(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            &rules,
            id,
        );
        let (entity, core) = sim.substrate.entities.get_with_core(id).unwrap();
        assert_eq!(core.health().current(), 50);
        assert!(entity.building.repairing.is_on());
    }

    /// The estimate counts whole steps from the next due frame: 25 missing
    /// health at `RepairStep=10` takes three steps, the first one frame on.
    #[test]
    fn repair_remaining_counts_whole_steps_from_the_next_due_frame() {
        let (mut sim, mut rules, id) = crate::sim::building_art::slot_test_fixture_with("");
        rules.general.repair_step = 10;
        let period = crate::sim::combat::veterancy::self_heal_interval_frames(
            rules.general.repair_rate_minutes,
        );
        let (entity, health) = sim.substrate.entities.get_mut_with_health(id).unwrap();
        let object = sim.interner.object_type(entity.type_ref(), &rules).unwrap();
        health.set_for_test(object.strength - 25);
        let estimate =
            |entity: &crate::sim::game_entity::GameEntity,
             health: crate::sim::combat::Health,
             frame| repair_remaining(entity, health, object, &rules, frame);
        assert_eq!(estimate(entity, *health, 0), None, "not repairing");
        entity.building.repairing.set_for_test(true);
        let cost = repair_step_cost(&rules, object);
        assert_eq!(
            estimate(entity, *health, period as u32 - 1),
            Some((1 + 2 * period, 3 * cost))
        );
        health.set_for_test(object.strength);
        assert_eq!(estimate(entity, *health, 0), None, "at Strength");
    }

    /// `RepairStep=0` can never finish a repair, so the step switches it off
    /// without charging.
    #[test]
    fn a_zero_repair_step_switches_the_repair_off_unpaid() {
        let (mut sim, mut rules, id) = crate::sim::building_art::slot_test_fixture_with("");
        rules.general.repair_step = 0;
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let money = available_money(&sim.houses, owner);
        let (entity, health) = sim.substrate.entities.get_mut_with_health(id).unwrap();
        health.set_for_test(50);
        entity.building.repairing.set_for_test(true);
        repair_step(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            &rules,
            id,
        );
        let (entity, core) = sim.substrate.entities.get_with_core(id).unwrap();
        assert_eq!(core.health().current(), 50);
        assert!(!entity.building.repairing.is_on());
        assert_eq!(available_money(&sim.houses, owner), money);
    }
}

#[cfg(all(test, tests_sim_production))]
mod considered_vehicle_repair_tests {
    use super::player_repair_type_admits;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::world::Simulation;

    fn rules() -> RuleSet {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [BuildingTypes]\n0=YESBLD\n1=NOBLD\n\
             [VehicleTypes]\n0=TANK\n\
             [YESBLD]\nStrength=750\nClickRepairable=yes\nRepairable=yes\n\
             ConsideredVehicle=yes\n\
             [NOBLD]\nStrength=750\nClickRepairable=yes\nRepairable=yes\n\
             UndeploysInto=TANK\nConsideredVehicle=no\n\
             [TANK]\nStrength=100\n",
        );
        let art = IniFile::from_str("[YESBLD]\nFoundation=2x2\n[NOBLD]\nFoundation=1x1\n");
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules read")
    }

    fn insert(sim: &mut Simulation, id: u64, type_id: &str) {
        let owner = sim.intern("me");
        let mut entity = GameEntity::test_default_of_category(
            id,
            type_id,
            "me",
            10,
            10,
            EntityCategory::Structure,
        );
        entity.set_owner_for_test(owner);
        entity.set_type_ref_for_test(sim.intern(type_id));
        sim.substrate.entities.insert(entity);
    }

    /// `BuildingClass::Can_Repair @ 0x00452630` asks `0x00465D40`; Phobos'
    /// `ConsideredVehicle=` must decide both directions through that one query.
    #[test]
    fn considered_vehicle_controls_the_wrench() {
        let rules = rules();
        let mut sim = Simulation::new();
        insert(&mut sim, 1, "YESBLD");
        insert(&mut sim, 2, "NOBLD");

        assert!(
            !player_repair_type_admits(&sim.substrate.entities, &sim.interner, &rules, 1),
            "a 2x2 ConsideredVehicle=yes building is a vehicle for the wrench"
        );
        assert!(
            player_repair_type_admits(&sim.substrate.entities, &sim.interner, &rules, 2),
            "ConsideredVehicle=no restores the stock 1x1 UndeploysInto answer"
        );
    }
}

#[cfg(all(test, tests_sim_production))]
mod phobos_engineer_repair_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;
    use crate::sim::power_system::PowerState;
    use crate::sim::world::entry_test_fixture;

    const RULES: &str = "[General]\nPhobos=yes\n\
        [AudioVisual]\nBuildingRepairedSound=DefaultRepair\n\
        [Countries]\n0=Americans\n\
        [InfantryTypes]\n0=ENGINEER\n1=ENGINEER_HALF\n2=ENGINEER_CUSTOM\n\
        [BuildingTypes]\n0=FULL\n1=PLUS200\n2=MINUS50\n3=QUIET_SOUND\n4=CUSTOM_SOUND\n\
        [Clear]\nBuildable=yes\n\
        [ENGINEER]\nStrength=100\n\
        [ENGINEER_HALF]\nStrength=100\nEngineerRepairAmount=-25\n\
        [ENGINEER_CUSTOM]\nStrength=100\nEngineerRepairAmount=150\n\
        [FULL]\nStrength=1000\nOwner=Americans\n\
        [PLUS200]\nStrength=1000\nOwner=Americans\nEngineerRepairAmount=200\n\
        [MINUS50]\nStrength=1000\nOwner=Americans\nEngineerRepairAmount=-50\n\
        [QUIET_SOUND]\nStrength=1000\nOwner=Americans\nBuildingRepairedSound=<none>\n\
        [CUSTOM_SOUND]\nStrength=1000\nOwner=Americans\nBuildingRepairedSound=CustomRepair\n";

    fn world() -> (Simulation, RuleSet) {
        let (mut sim, mut rules, _registry) = entry_test_fixture::fixture_with_rules(RULES);
        let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=DefaultRepair\n1=CustomRepair\n",
        ));
        rules.bind_type_sound_references(&IniFile::from_str(RULES), &sounds);
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.power_states
            .map_mut_for_test()
            .insert(owner, PowerState::settled_for_test());
        sim.session.set_binary_frame_for_test(400);
        (sim, rules)
    }

    fn run(sim: &mut Simulation, rules: &RuleSet, id: u64, engineer_id: u64) -> bool {
        let depth = sim.object_placement_scope_depth();
        engineer_repair(
            depth,
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            rules,
            id,
            engineer_id,
        )
    }

    fn repair(building_type: &str, engineer_type: &str, health: i32) -> (i32, Vec<String>) {
        let (mut sim, rules) = world();
        let building = sim
            .spawn_object(building_type, "Americans", 15, 15, 0, &rules)
            .expect("building");
        let engineer = sim
            .spawn_object(engineer_type, "Americans", 13, 15, 0, &rules)
            .expect("engineer");
        sim.substrate
            .entities
            .get_mut_with_health(building)
            .expect("building health")
            .1
            .set(health);
        sim.take_sound_events_for_test();
        assert!(run(&mut sim, &rules, building, engineer));
        let current = sim
            .substrate
            .entities
            .get_with_core(building)
            .expect("building core")
            .1
            .health()
            .current();
        let sounds = sim
            .take_sound_events_for_test()
            .into_iter()
            .filter_map(|event| match event {
                SimSoundEvent::VocAt { sound_id, .. } => Some(sound_id.name_in(&rules).to_owned()),
                _ => None,
            })
            .collect();
        (current, sounds)
    }

    #[test]
    fn engineer_repair_amounts_use_hit_points_percentages_and_minimum() {
        let cases = [
            ("FULL", "ENGINEER", 100, 1000),
            ("PLUS200", "ENGINEER", 100, 300),
            ("FULL", "ENGINEER_CUSTOM", 100, 250),
            ("PLUS200", "ENGINEER_CUSTOM", 100, 250),
            ("MINUS50", "ENGINEER", 100, 600),
            ("FULL", "ENGINEER_HALF", 100, 350),
            ("MINUS50", "ENGINEER_HALF", 100, 350),
            ("PLUS200", "ENGINEER", 950, 1000),
            ("MINUS50", "ENGINEER", 900, 1000),
        ];
        for (building_type, engineer_type, health, expected) in cases {
            let (actual, _) = repair(building_type, engineer_type, health);
            assert_eq!(
                actual, expected,
                "{building_type} repaired by {engineer_type} from {health}"
            );
        }
    }

    #[test]
    fn building_repaired_sound_override_silence_and_global_fallback() {
        let (_, custom) = repair("CUSTOM_SOUND", "ENGINEER", 100);
        assert_eq!(custom, vec!["CustomRepair".to_owned()]);

        let (_, quiet) = repair("QUIET_SOUND", "ENGINEER", 100);
        assert!(quiet.is_empty(), "BuildingRepairedSound=<none> is silent");

        let (_, fallback) = repair("FULL", "ENGINEER", 100);
        assert_eq!(fallback, vec!["DefaultRepair".to_owned()]);
    }
}
