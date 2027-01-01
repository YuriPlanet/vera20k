//! A vehicle's own parts of `UnitClass::ReceiveDamage @ 0x00737C90`: the
//! war-factory return at its head and the computer-owner response at its
//! tail, after the `Harvester=` ping (`combat::world_receiver`).
//!
//! - `0x00737CB6..0x00737D2E`: a unit still inside the war factory it is in
//!   radio contact with takes no hit, unless the hit ignores defences
//!   ([`Simulation::unit_in_contact_war_factory`]).
//! - `0x00738535..0x0073866E`: a computer's vehicle charges an attacker it
//!   can crush, or, as a damaged miner, heads for a dock
//!   ([`Simulation::unit_damage_response`]).
//!
//! Evidence: instruction reading of both blocks and of
//! `UnitClass::Should_Crush_It @ 0x007438F0` (Ghidra `UnitClass__ShouldCrashIt`).
//! Native execution: `tools/unit_crush_oracle.py` runs `0x007438F0` on scratch
//! objects; `unit_damage_response_tests` replays its rows through
//! [`CrushCharge::admits`]. The response body draws no random number and
//! writes no timer; the destination setter, the radio and the mission queue it
//! calls keep their own.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::capture_manager::capture_effective_count;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::bump_crush::{CrushTarget, object_is_crushable_by};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectPlacementScope;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::owner_is_human;
use crate::util::native_x87::{MaskedX87Ordering, sqrt_approx_length};

/// What `UnitClass::Should_Crush_It @ 0x007438F0` asks about a computer's
/// unit and the object that hit it, in its order.
///
/// Its human-owner arm (`0x007439B9..0x007439E6`: `[CombatDamage]
/// PlayerAutoCrush=`, `Rules+0x17EB`, or the type's `AutoCrush=`, `+0xD2D`)
/// is unreachable: its only caller (`0x00738583`) runs after
/// `0x0073856D..0x0073857A` has turned away an owner a human controls, and
/// both ask `IsControlledByHuman @ 0x0050B730` of the same house.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CrushCharge {
    /// UnitType `Crusher=` (`+0xD28`), or the rank's CRUSHER ability
    /// (`HasWeaponAbility(0x11) @ 0x0070D0D0`).
    pub(crate) crusher: bool,
    /// `ObjectClass::Is_Crushable_By @ 0x005F6CD0` of the source, the unit
    /// crushing. Its ally refusal is the response's own gate
    /// (`HouseClass::IsAlliedWith @ 0x004F9A90` of the unit's owner about the
    /// source, `0x0073855F`), already passed.
    pub(crate) crushable: bool,
    /// Leptons between both objects' GetCoords ([`crush_distance`]).
    pub(crate) distance: i32,
    /// `[CombatDamage] Crush=` (`Rules+0x1728`).
    pub(crate) reach: i32,
    /// The owner's difficulty (`+0x184`) is Easy (2).
    pub(crate) easy: bool,
    /// The owner's CurrentIQ (`+0x24C`).
    pub(crate) iq: i32,
    /// `[IQ] AutoCrush=` (`Rules+0x1448`).
    pub(crate) iq_auto_crush: i32,
    /// The source's `IsDisguisedTo(owner)` (vt+0xC8).
    pub(crate) disguised: bool,
}

impl CrushCharge {
    /// `0x007438F0` for an owner no human controls: a crusher, a crushable
    /// source within `Crush=` (`JG` refuses, `0x007439B3`), not Easy
    /// (`0x007439F5`), an IQ of at least `AutoCrush=` (`JL` refuses,
    /// `0x00743A19`), and a source not disguised to the owner (`SETE` on
    /// vt+0xC8, `0x00743A30`).
    pub(crate) fn admits(self) -> bool {
        self.crusher
            && self.crushable
            && self.distance <= self.reach
            && !self.easy
            && self.iq >= self.iq_auto_crush
            && !self.disguised
    }
}

/// `0x00743934..0x007439A6`: both objects' GetCoords (vt+0x48) differenced
/// unit minus source, `(dx² + dz²) + dy²` on the x87 stack, `Sqrt_Approx
/// @ 0x004CAC40` and the truncating ftol.
pub(crate) fn crush_distance(unit: [i32; 3], source: [i32; 3]) -> i32 {
    sqrt_approx_length([
        unit[0].wrapping_sub(source[0]),
        unit[2].wrapping_sub(source[2]),
        unit[1].wrapping_sub(source[1]),
    ])
}

/// Steam gamemd UnitReceiveDamage73838A..738457, after passenger/crew
/// escape and before Crash/UnInit. Trucks and trains have separate flags;
/// neither alone admits a type without CarriesCrate. The first FNPC has
/// literal Track/zone-1/Normal/1x1, no target/height/occupancy; PlaceCrate
/// then performs its own surface-based snap and one timer ranged call;
/// the existing crate owner retains any rejection draws within that call.
pub(crate) fn drop_unit_cargo_crate(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &mut ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let Some(unit) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(unit.type_ref(), rules) else {
        return;
    };
    if !object.carries_crate()
        || !(if object.is_train {
            session.train_crate()
        } else {
            session.truck_crate()
        })
    {
        return;
    }
    //73840A is vt1B8 GetMapCoords (signed coordinate /256), not a
    // neighbouring entity, its former NavCom or a cached path cell.
    let coord = crate::sim::movement::ground_pose::position_world_coord(&unit.position);
    let cell = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        &*terrain_objects,
        map.zone_grid.as_ref(),
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        session.binary_frame(),
        (
            i32::from(crate::util::lepton::lepton_to_cell_packed(coord.x)),
            i32::from(crate::util::lepton::lepton_to_cell_packed(coord.y)),
        ),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Track,
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    );
    // A8B261 is the existing session Crates option. Native checks it
    // AFTER FNPC, whose Dummy writes must survive even when disabled.
    if let Some((x, y)) = cell.filter(|&cell| cell != (0, 0))
        && session.game_options().crates
        && let Some(registry) = registry
    {
        if let Err(error) = crate::sim::crates::place_crate(
            playfield_bounds,
            playfield_size_height,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            object_placement_scope,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            rules,
            registry,
            (x as i16, y as i16),
            Some(20),
        ) {
            log::error!("Unit cargo crate placement failed: {error}");
        }
    }
}

/// `0x00738535..0x0073866E`, reached for results 0 to 3 of
/// `FootClass::ReceiveDamage` (result 0 skips only the ping,
/// `0x007384BB`). A unit in no team (`+0x5D4`), hit by a source, not
/// tethered (`+0x418`), whose owner is not allied to the source
/// (`0x004F9A90`) and is no human's (`0x0050B730`):
/// - charges a source it should crush ([`unit_should_crush`]):
///   `SetDestination(source, 1)` (vt+0x480, `0x00741970`) and
///   `Queue_Mission(Move, 0)` (vt+0x1E8);
/// - otherwise, as a `Harvester=` (`+0xE0E`) or `Weeder=` (`+0xE0F`) with
///   positive pips ([`GameEntity::techno_pip_fill_level`], Unit740E50's
///   base708C30 thunk) at or below `ConditionYellow`
///   (`GetHealthRatio @ 0x005F5C60` against `Rules+0x1700`: below, equal
///   or unordered), asks each `Dock=` type in order for a narrow bay
///   (vt+0x530, [`find_docking_bay_of_type`]) and takes the first answer;
///   a bay not already among its contacts (`0x0065AD50`) that answers its
///   HELLO (vt+0x278) with ROGER gets it `Queue_Mission(Enter, 0)`.
///
/// A source no longer represented is a null source. The charge's setter
/// and its Move are left for the world caller, in that order
/// ([`CallFollowUp::UnitDestination`], [`CallFollowUp::QueueMission`]).
///
/// [`find_docking_bay_of_type`]: crate::sim::miner::miner_system::find_docking_bay_of_type
pub(crate) fn unit_damage_response(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    id: u64,
    source: Option<u64>,
    rules: &RuleSet,
) {
    let Some(unit) = substrate.entities.get(id) else {
        return;
    };
    let Some((source, source_owner)) = source.and_then(|source| {
        let owner = substrate.entities.get(source)?.owner();
        Some((source, owner))
    }) else {
        return;
    };
    let owner = unit.owner();
    if !unit.category().is_unit()
        || teams.team_of(id).is_some()
        || unit.seldom.tether.partner().is_some()
        || crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            owner,
            source_owner,
        )
        || owner_is_human(session, houses, owner)
    {
        return;
    }
    // Auto-crush queues a Move directly, bypassing retaliation and target
    // acquisition. Keep the boarding post or service destination instead.
    if houses.get(&owner).is_some_and(|house| house.holds_vehicle(id)) {
        return;
    }
    let now = session.binary_frame();
    if unit_should_crush(
        &substrate.entities,
        interner,
        fog,
        alliances,
        houses,
        terrain,
        session.binary_frame(),
        id,
        source,
        rules,
    ) {
        let notes = &mut substrate.call_follow_ups;
        notes.push(CallFollowUp::UnitDestination {
            id,
            target: NavTargetRef::object(source),
            clear_queue: true,
        });
        notes.push(CallFollowUp::QueueMission {
            id,
            mission: MissionType::Move,
            commence: false,
        });
        return;
    }
    let Some((unit, unit_core)) = substrate.entities.get_with_core(id) else {
        return;
    };
    let Some(object) = interner.object_type(unit.type_ref(), rules) else {
        return;
    };
    if !(object.harvester || object.weeder)
        || unit.techno_pip_fill_level(
            substrate.miners.get(id),
            object,
            rules,
            capture_effective_count(&substrate.entities, interner, id, rules),
        ) <= 0
        || unit_core
            .health()
            .compare_ratio(object.strength, rules.general.condition_yellow)
            == MaskedX87Ordering::Greater
    {
        return;
    }
    let Some(dock) = object.dock.iter().find_map(|dock_type| {
        crate::sim::miner::miner_system::find_docking_bay_of_type(
            playfield_bounds,
            playfield_size_height,
            &mut *substrate,
            interner,
            production,
            terrain_objects,
            session,
            alliances,
            &mut *lifecycle_test_events,
            houses,
            zone_grid,
            terrain,
            ares_tunnels,
            rules,
            id,
            dock_type,
        )
    }) else {
        return;
    };
    if substrate
        .entities
        .get(id)
        .is_some_and(|unit| !unit.seldom.radio_contacts.contains(dock))
        && crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            dock,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
        ) == RadioResponse::Roger
    {
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.miners,
            interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Enter),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
    }
}

/// `UnitClass::Should_Crush_It @ 0x007438F0` from its only caller, the
/// response above, for an owner no human controls ([`CrushCharge`]).
fn unit_should_crush(
    entities: &EntityStore,
    interner: &StringInterner,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    source: u64,
    rules: &RuleSet,
) -> bool {
    let (Some((unit, unit_status)), Some((victim, victim_status))) = (
        entities.get_with_status(id),
        entities.get_with_status(source),
    ) else {
        return false;
    };
    let Some(object) = interner.object_type(unit.type_ref(), rules) else {
        return false;
    };
    let Some(house) = houses.get(&unit.owner()) else {
        return false;
    };
    let terrain = resolved_terrain;
    let coords = |entity: &GameEntity, status: crate::sim::entity_store::HotStatus| {
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            terrain,
        );
        [coord.x, coord.y, coord.z]
    };
    CrushCharge {
        crusher: crate::sim::combat::veterancy::is_crusher(unit.veterancy.rank_kind(), object),
        // `0x00743927`: Is_Crushable_By, its ally test included.
        crushable: object_is_crushable_by(
            object.omni_crusher,
            CrushTarget::from_entity(
                victim,
                entities.mover_facts(source).unwrap_or_default(),
                binary_frame,
                entities.invulnerability(source),
            ),
            |owner| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(alliances),
                    interner,
                    unit.owner(),
                    owner,
                )
            },
        ),
        distance: crush_distance(coords(unit, unit_status), coords(victim, victim_status)),
        reach: rules.combat_damage.crush,
        easy: house.difficulty() == crate::sim::house_state::HouseDifficulty::Easy,
        iq: house.current_iq(),
        iq_auto_crush: rules.general.iq_auto_crush,
        disguised: victim.is_disguised_to(unit.owner(), Some(fog), Some(alliances), interner),
    }
    .admits()
}
