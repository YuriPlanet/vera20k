//! `AircraftClass::Drop_Payload @ 0x00415C60`: one passenger out of the
//! paradrop plane, each visit of Mission_ParadropOverfly within the radius
//! ([`super::paradrop_mission`]), and out of any aircraft whose Fire_At finds
//! a passenger aboard ([`super::fire_at`]).
//!
//! In order:
//! - The cargo's head leaves (`CargoClass::RemoveFirstPassenger @
//!   0x00473430`); with none, nothing happens. Ammo (`+0x2FC`) drops by one.
//! - The landing point is half a cell to the side of the plane's coordinate
//!   (GetCoords, vt+0x48): its facing turned a quarter left for an odd Ammo,
//!   right for an even one ([`drop_world_xy`]).
//! - The passenger's `Can_Enter_Cell` (vt+0x1AC, Infantry `0x0051BF90`) on
//!   that cell, with direction -1, height -1, no previous cell and mode 1,
//!   must answer 0 (`0x00415D7D..0x00415D95`).
//! - `CellClass::PlaceInfantryInCell @ 0x00481180` picks a ground spot
//!   there, with no priority (`0x00415D9B..0x00415DD1`); a full cell refuses.
//! - SpawnParachuted (vt+0xE8, [`spawn_parachuted`]) at the spot's XY and
//!   the plane's Z (`0x00415DD7..0x00415DF0`).
//! - Success: ChuteSound (`[AudioVisual] ChuteSound=`, `Rules+0x71C`) plays
//!   at the plane's Location (`0x00415DF6..0x00415E21`), the passenger's
//!   neighbour cell (`+0x55C`) becomes the landing cell
//!   (`0x00415E26..0x00415E6E`), it leaves the plane's team
//!   (`TeamClass::Remove @ 0x006EA870`, `0x00415E74..0x00415E83`), and the
//!   plane gets its five passes back (`+0x6D3`) and restarts its rearm timer
//!   (`+0x2EC`) with no time (`0x00415E88..0x00415EAA`).
//! - Failure (`0x00415EB1..0x00415EC7`): the passenger boards again at the
//!   head (`CargoClass::AddPassenger @ 0x004733A0`), forgets its discovery
//!   ([`Simulation::techno_clear_discovery_on_conceal`], vt+0x11C) and Ammo
//!   gets its point back. The next Overfly visit tries again.
//!
//! The landing coordinate keeps the original's arithmetic: the full facing
//! word, the ±0x3FFF wrap and the truncation after adding the table
//! displacement to world XY (`native_trig` owns that math).
//!
//! When Ares plays, AircraftClass_Paradrop_Units (Ares.dll `10048BA0`,
//! hook `0x415CA6`) sends a passenger that is not Infantry straight to
//! SpawnParachuted (`0x00415DE3`) at the centre of the cell under the plane's
//! coordinate, one lepton below it: no side step, Can_Enter_Cell or
//! PlaceInfantryInCell. The success tail and the refusal are the same.
//!
//! Phobos replaces `FootClass`'s `SpawnParachuted` slot for Infantry and Unit.
//! Its custom mission reads `[General] ParadropMission=`/`AIParadropMission=`
//! and a TechnoType's nullable overrides; [`spawn_parachuted`] applies that
//! only while [`RuleSet::phobos`] is on.
//!
//! Evidence: `tools/superweapon_oracle.py` sections `drop_payload` and
//! `spawn_parachuted` run Drop_Payload and SpawnParachuted;
//! `superweapon/paradrop_tests.rs` replays them. The landing coordinates
//! over every facing: `tools/spatial_oracle/paradrop_coordinates.*`.
//!
//! RESIDUALS:
//! - ObjectClass::Paradrop raises the falling byte (`+0x8D`, `0x005F5965`)
//!   before its checks and keeps it when one refuses; VERA starts the fall
//!   once they pass. A refused passenger rides on in limbo, where no
//!   gameplay code reads the byte (ComputeCRC `0x005F62FA` hashes it), and
//!   its next drop raises it again: the same answer.
//! - Paradrop passes the landing cell's zone (`MapClass::GetZoneID @
//!   0x0056D230` with OnBridge, which a bridge cell has just set) to
//!   [`check_cell_passability`], which compares it with the same cell's zone
//!   for isBridge 1; VERA passes zone -1, the same answer.
//!
//! Ledger:
//! - Scenario draws: PlaceInfantryInCell's row draw for a centre or
//!   north-west spot (none for an Ares non-infantry passenger), and the
//!   Unlimbo's.
//! - Timer writes: the plane's rearm timer (`+0x2EC`) on success.
//! - Detach calls: none.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, map/, util/native_trig, sim/cell_rect,
//!   sim/find_nearby_cell, sim/movement, sim/passenger, sim/world.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::bridge_facts::{BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::cell_rect::{
    CellPassabilityArgs, canonical_cell_ref, cell_is_in_playfield_leptons, check_cell_passability,
};
use crate::sim::components::DriveCoord;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, PassabilityArgs, nearby_passable_cell,
};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::infantry_action::DO_PARADROP;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::parachute_descent::attach_parachute_anim;
use crate::sim::movement::parachute_descent::begin_parachute_descent;
use crate::sim::movement::{ground_pose, walk_head};
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::passenger::PassengerRole;
use crate::sim::passenger::{DepartureFailure, DepartureRoute, depart_cargo_head};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUp;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::owner_is_human;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, SimSoundEvent,
    Simulation, UninitContext,
};
use crate::util::native_trig::facing_step_world_xy;

/// The landing point's distance from the plane's coordinate (`0x007E2808`,
/// 128.0 leptons, half a cell).
const V_PATTERN_RADIUS_LEPTONS: i32 = 128;

/// Unlimbo's direction for a paradropped object (`PUSH 0x80` at
/// `0x005F5A35`): it lands facing south.
const PARADROP_UNLIMBO_FACING: u8 = 0x80;

/// What [`drop_payload`] called, in the oracle's terms (observation only).
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Observed {
    /// Map[coord] (`0x00565730`) for the landing point, then for the spot.
    CellAt([i32; 3]),
    /// The passenger's Can_Enter_Cell and the plane's Ammo at the call.
    CanEnter(u64, i32),
    /// PlaceInfantryInCell's input coordinate.
    Subposition([i32; 3]),
    /// SpawnParachuted's coordinate.
    SpawnParachuted(u64, [i32; 3]),
    /// SpawnParachuted's Queue_Mission (vt+0x1E8) for the placed passenger.
    Queue(u64, MissionId),
    /// SpawnParachuted's Do_Action (vt+0x558): the action and its force.
    DoAction(u64, i32, bool),
    /// ChuteSound's coordinate.
    PlayAt([i32; 3]),
    /// The plane's team let the passenger go.
    RemoveMember(u64),
    /// A refused passenger boarded again (AddPassenger's Limbo), then vt+0x11C.
    Limbo(u64),
    Conceal(u64),
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Observation only: what [`drop_payload`] called on this thread while a
    /// test holds `Some`.
    pub(crate) static OBSERVED: std::cell::RefCell<Option<Vec<Observed>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn observe(call: Observed) {
    OBSERVED.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(call);
        }
    });
}

/// The landing point's world XY, in whole leptons, from the plane's
/// coordinate, its body facing word (`FacingClass::Current @ 0x004C93D0` of
/// `+0x388`) and its Ammo after the decrement.
///
/// `0x00415CA6..0x00415D78`: an odd Ammo (its low byte's bit 0) turns the
/// facing 0x3FFF left, an even one 0x3FFF right, then the same signed-angle
/// table step as Walk and Fly moves 128 leptons that way. Rounding a separate
/// offset would lose the original's final truncation and can change the cell.
/// Native corpus: `tools/spatial_oracle/paradrop_coordinates.{py,json,md}`.
fn drop_world_xy(current: [i32; 2], facing: u16, ammo: i32) -> [i32; 2] {
    let drop_facing = if ammo & 1 == 0 {
        facing.wrapping_add(0x3FFF)
    } else {
        facing.wrapping_sub(0x3FFF)
    };
    facing_step_world_xy(current, drop_facing, V_PATTERN_RADIUS_LEPTONS)
}

/// `AircraftClass::Drop_Payload @ 0x00415C60` for plane `id`: see the module
/// doc.
pub(crate) fn drop_payload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let mut head = None;
    let result = depart_cargo_head(
        sim,
        rules,
        id,
        DepartureRoute::Paradrop,
        |sim, passenger, effects| {
            head = Some(passenger);
            let ammo = add_ammo(&mut sim.substrate, id, -1);
            let (landing, spot) = drop_passenger(
                sim.playfield_bounds(),
                &sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.object_placement_scope,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &*sim.team_script_vm,
                &sim.houses,
                &sim.map,
                &sim.ares_firestorm,
                rules,
                id,
                passenger,
                ammo,
            )?;
            spawn_parachuted(sim, rules, passenger, landing, spot, effects)?;
            land_tail(
                &mut sim.substrate,
                &mut sim.sound_events,
                &*sim.team_script_vm,
                &sim.map.resolved_terrain,
                rules,
                id,
                passenger,
                landing,
            );
            sim.apply_call_follow_ups(rules, effects);
            restore_plane_passes(&mut sim.substrate.entities, sim.session.binary_frame(), id);
            Ok(())
        },
        effects,
    );
    if let (Err(failure), Some(passenger)) = (result, head)
        && failure != DepartureFailure::NoCargo
    {
        #[cfg(any(test, feature = "test-support"))]
        {
            observe(Observed::Limbo(passenger));
            observe(Observed::Conceal(passenger));
        }
        Simulation::techno_clear_discovery_on_conceal(
            &sim.session,
            &mut sim.substrate,
            &sim.houses,
            passenger,
        );
        add_ammo(&mut sim.substrate, id, 1);
    }
}

/// Adds `delta` to the plane's Ammo (`+0x2FC`, a signed int that wraps) and
/// returns the new count. `AircraftClass::Drop_Payload` (`0x00415C60`) takes
/// one at `0x00415C7D..0x00415C8D` and gives it back at `0x00415EC7`.
fn add_ammo(substrate: &mut ObjectSubstrate, id: u64, delta: i32) -> i32 {
    substrate
        .entities
        .get_mut(id)
        .and_then(|plane| plane.ammo_mut())
        .map_or(0, |ammo| ammo.add(delta))
}

/// From the landing point to the SpawnParachuted call
/// (`0x00415C93..0x00415DF0`): answers the coordinate the passenger lands at
/// and its ground spot (0 on the Ares path), which the caller hands to
/// [`spawn_parachuted`] next.
fn drop_passenger(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    plane: u64,
    passenger: u64,
    ammo: i32,
) -> Result<(DriveCoord, u8), DepartureFailure> {
    match substrate.entities.status(passenger) {
        None => return Err(DepartureFailure::MissingPassenger),
        Some(status) if !(status.is_object_alive() && status.in_limbo()) => {
            return Err(DepartureFailure::NotReady);
        }
        Some(_) => {}
    }
    // Ares 10048BA0 (hook 0x415CA6): `(X & ~0x7F) | 0x80` and the same for
    // Y over GetCoords, Z - 1, then 0x415DE3 (the caller's SpawnParachuted).
    if rules.ares_form()
        && substrate
            .entities
            .get(passenger)
            .is_some_and(|rider| !rider.category().is_infantry())
    {
        let Some((plane_entity, plane_status)) = substrate.entities.get_with_status(plane) else {
            return Err(DepartureFailure::Placement);
        };
        let [x, y] = ground_pose::position_world_xy(&plane_entity.position);
        let z = ground_pose::object_world_z_leptons(
            plane_entity,
            plane_status.on_bridge(),
            map.resolved_terrain.as_ref(),
        );
        let landing = DriveCoord {
            x: (x & !0x7F) | 0x80,
            y: (y & !0x7F) | 0x80,
            z: z.wrapping_sub(1),
        };
        return Ok((landing, 0));
    }
    let frame = session.binary_frame();
    let terrain = map.resolved_terrain.as_ref();
    let Some((plane_entity, plane_status)) = substrate.entities.get_with_status(plane) else {
        return Err(DepartureFailure::Placement);
    };
    let Some(plane_facing) = substrate.entities.body_facing_current(plane, frame) else {
        return Err(DepartureFailure::Placement);
    };
    // GetCoords (`0x00415C93`): the landing point keeps the plane's Z.
    let [x, y] = drop_world_xy(
        ground_pose::position_world_xy(&plane_entity.position),
        plane_facing,
        ammo,
    );
    let z = ground_pose::object_world_z_leptons(plane_entity, plane_status.on_bridge(), terrain);
    let point = DriveCoord { x, y, z };
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::CellAt([x, y, z]));
    let cell = terrain.map(|terrain| NativeCellQuery::canonical(terrain).lookup_world(x, y));

    // Headless fixtures have no map cells to ask.
    if let Some(cell) = cell {
        #[cfg(any(test, feature = "test-support"))]
        observe(Observed::CanEnter(passenger, ammo));
        match crate::sim::world::entry_reads(
            playfield_bounds,
            object_placement_scope.depth(),
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            ares_firestorm,
            rules,
        )
        .foot_can_enter(passenger, cell, InfantryEntryArgs::REPAIR)
        {
            Ok(0) => {}
            Ok(_) => return Err(DepartureFailure::Placement),
            Err(cause) => {
                log::debug!("paradrop passenger {passenger} Can_Enter_Cell: {cause}");
                return Err(DepartureFailure::Placement);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::Subposition([x, y, z]));
    let Some(spot) = Simulation::place_infantry_in_ground_cell(
        interner,
        rng,
        substrate,
        &map.resolved_terrain,
        rules,
        point,
    ) else {
        return Err(DepartureFailure::Placement);
    };
    let spot_xy = walk_head::selected_head(point, spot, z, false);
    let landing = DriveCoord {
        x: spot_xy.x,
        y: spot_xy.y,
        z,
    };
    Ok((landing, spot))
}

/// `InfantryClass::SpawnParachuted @ 0x00521760` (vt+0xE8) at `landing`:
/// ObjectClass::Paradrop ([`paradrop`]'s checks and fall, then the Unlimbo
/// and the canopy here), then, once it placed the passenger, Guard for a
/// house controlled by a human, else Hunt (`HouseClass::IsControlledByHuman
/// @ 0x0050B730`, Queue_Mission at `0x00521788`/`0x00521798`), and a forced
/// Paradrop action (Do_Action `0x21`, `0x005217A8`). UnitClass keeps the
/// base slot (its vtable `0x007F5C70` +0xE8 is ObjectClass::Paradrop), so a
/// Unit is only placed and keeps its current mission.
///
/// Phobos' `FootClass_Paradrop` replaces both the Infantry and Unit slots:
/// after a successful SpawnParachuted it queues the house's human/AI mission,
/// read from the TechnoType's `ParadropMission`/`AIParadropMission` or the
/// `[General]` fallback, for an Infantry or Unit; only Infantry then plays its
/// Paradrop sequence. That extension path runs only when [`RuleSet::phobos`]
/// answers yes, leaving the stock branches above unchanged.
pub(crate) fn spawn_parachuted(
    sim: &mut Simulation,
    rules: &RuleSet,
    passenger: u64,
    landing: DriveCoord,
    spot: u8,
    effects: &mut FrameEffects<'_>,
) -> Result<(), DepartureFailure> {
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::SpawnParachuted(
        passenger,
        [landing.x, landing.y, landing.z],
    ));
    let request = paradrop(
        sim.playfield_bounds(),
        &sim.substrate.raw_cell_occupation,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.map,
        rules,
        passenger,
        landing,
        spot,
    )?;
    // ObjectClass::Paradrop's Unlimbo (vt+0xD8) facing south, then
    // SetLocation (vt+0x1B4), which keeps the Z the fall gave it.
    let outcome = sim.try_reveal_entity_with_context(
        passenger,
        request,
        UninitContext::new(rules)
            .with_effects(effects)
            .with_unlimbo_facing(Some(PARADROP_UNLIMBO_FACING)),
    );
    if !matches!(outcome, RevealOutcome::Revealed { .. }) {
        return Err(DepartureFailure::ParachuteReveal(outcome));
    }
    attach_parachute_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.projectiles,
        &sim.houses,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        passenger,
    );
    let Some(rider) = sim.substrate.entities.get(passenger) else {
        return Ok(());
    };
    let category = rider.category();
    let rider_type = rider.type_ref();
    let owner = rider.owner();
    // Stock InfantryClass::SpawnParachuted queues Guard/Hunt itself; the
    // UnitClass vtable's +0xE8 slot is ObjectClass::Paradrop, which only
    // places the unit and leaves its current mission alone. Phobos replaces
    // those two slots with FootClass_Paradrop, so with Phobos playing an
    // Infantry or Unit takes its configured mission after the placement.
    let phobos_foot =
        rules.phobos() && matches!(category, EntityCategory::Infantry | EntityCategory::Unit);
    if phobos_foot {
        // Phobos `FootClass_Paradrop` raises `TechnoExt::OnParachuted` after
        // the successful base SpawnParachuted: the custom falling-damage
        // landing consumes it and skips the ratio hit.
        if let Some(rider) = sim.substrate.entities.get_mut(passenger) {
            rider.mark_on_parachuted();
        }
    }
    if !phobos_foot && !category.is_infantry() {
        return Ok(());
    }
    let human = owner_is_human(&sim.session, &sim.houses, owner);
    let mission = if phobos_foot {
        let type_missions = sim.interner.object_type(rider_type, rules);
        let configured = if human {
            type_missions
                .and_then(|object| object.paradrop_mission())
                .unwrap_or(rules.general.paradrop_mission)
        } else {
            type_missions
                .and_then(|object| object.ai_paradrop_mission())
                .unwrap_or(rules.general.ai_paradrop_mission)
        };
        MissionId::from_known(configured)
    } else if human {
        MissionId::from_known(MissionType::Guard)
    } else {
        MissionId::from_known(MissionType::Hunt)
    };
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::Queue(passenger, mission));
    if let Some((rider, rider_mission)) = sim.substrate.entities.get_mut_with_mission(passenger) {
        crate::sim::mission::authority::queue_entity_mission_deferred(
            rider,
            rider_mission,
            mission,
        );
    }
    if !category.is_infantry() {
        return Ok(());
    }
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::DoAction(passenger, DO_PARADROP, true));
    let answer = sim.infantry_do_action(passenger, DO_PARADROP, true, rules);
    sim.apply_call_follow_ups(rules, effects);
    if let Err(cause) = answer {
        log::debug!("paradrop passenger {passenger} Do_Action: {cause}");
    }
    Ok(())
}

/// `ObjectClass::Paradrop @ 0x005F5940` at `landing` up to its Unlimbo, in
/// order:
/// - the coordinate over the playfield (`MapClass::IsCoordInPlayfield @
///   0x005785F0`);
/// - a bridge cell (`+0x140 & 0x100`) sets OnBridge (`0x005F5986`), which
///   no refusal clears, and needs the `0x200` flag too
///   (`0x005F598D..0x005F5996`);
/// - a Techno needs [`check_cell_passability`] with (SpeedType, 0, 0, zone,
///   MovementZone, -1, 1) (`0x005F599C..0x005F5A2D`);
/// - the fall starts ([`begin_parachute_descent`]), whose Z the Unlimbo's
///   SetLocation (vt+0x1B4) keeps.
///
/// Answers the request for the Unlimbo (vt+0xD8) at the coordinate. The
/// caller, [`spawn_parachuted`], makes that Reveal facing south and then
/// adds the canopy ([`crate::sim::movement::parachute_descent::attach_parachute_anim`]).
///
/// A passenger refused over a bridge cell thus boards again with OnBridge
/// set. Its next drop, over ground too, falls to the deck's height (GetHeight
/// `0x005F5F40`), and it walks there until it steps off a bridge cell
/// (`0x0075C180..0x0075C193`) or boards a transport (`0x0051A407`).
fn paradrop(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    map: &WorldMap,
    rules: &RuleSet,
    passenger: u64,
    landing: DriveCoord,
    spot: u8,
) -> Result<RevealRequest, DepartureFailure> {
    if !cell_is_in_playfield_leptons(
        (landing.x, landing.y, landing.z),
        playfield_bounds,
        map.resolved_terrain.as_ref(),
    ) {
        return Err(DepartureFailure::Placement);
    }
    let mut position = entities
        .get(passenger)
        .map(|rider| rider.position)
        .ok_or(DepartureFailure::MissingPassenger)?;
    position.put_world_xy([landing.x, landing.y]);
    let (rx, ry) = (position.rx(), position.ry());
    // The landing Cell, from `MapClass::operator[]`.
    let landing_cell = map.resolved_terrain.as_ref().map(|terrain| {
        (
            terrain,
            NativeCellQuery::canonical(terrain).lookup_world(landing.x, landing.y),
        )
    });
    let flags = landing_cell.map_or(0, |(terrain, cell)| terrain.native_cell_flags(cell));
    // OnBridge goes up before the tests below and stays up: neither a refusal
    // here nor Drop_Payload's AddPassenger lowers it, so a passenger refused
    // over a bridge drops later as if onto a deck. Its locomotor layer is the
    // OnBridge projection.
    if flags & BRIDGE_FLAG_STRUCTURAL != 0
        && let Some((rider, status)) = entities.get_mut_with_status(passenger)
    {
        status.on_bridge_mut().store(true);
        if let Some(locomotor) = rider.locomotor.as_mut() {
            locomotor.store_ground_layer(true);
        }
    }
    if flags & BRIDGE_FLAG_STRUCTURAL != 0 && flags & BRIDGE_FLAG_TRANSITION == 0 {
        return Err(DepartureFailure::Placement);
    }

    let (speed_type, movement_zone) = passenger_movement(entities, interner, rules, passenger)
        .ok_or(DepartureFailure::MissingPassenger)?;
    let admitted = landing_cell.is_some_and(|(terrain, cell)| {
        check_cell_passability(
            &canonical_cell_ref(terrain, cell),
            CellPassabilityArgs {
                speed_type,
                ignore_infantry: false,
                ignore_vehicles: false,
                zone: None,
                movement_zone,
                level: None,
                is_bridge: true,
            },
            &cell_passability_map(
                raw_occupation,
                map.zone_grid.as_ref(),
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
            ),
        )
        .admits()
    });
    if !admitted {
        return Err(DepartureFailure::Placement);
    }

    // Unlimbo places the passenger at the spot PlaceInfantryInCell chose; the
    // falling Z keeps the plane's. OnBridge, from this cell or an earlier
    // refused one, makes GetHeight measure the fall to the deck's height.
    let on_bridge = entities
        .get_mut_with_status(passenger)
        .is_some_and(|(rider, status)| {
            if rider.category().is_infantry() {
                rider.seldom.sub_cell.hold(spot);
            } else {
                rider.seldom.sub_cell.release();
            }
            rider.passenger_role_mut().clear_carrier_relation();
            status.on_bridge()
        });
    if !begin_parachute_descent(entities, passenger, landing.z) {
        return Err(DepartureFailure::ParachuteAttach);
    }
    let level = map
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(0, |cell| cell.level.wrapping_add(u8::from(on_bridge) * 4));
    Ok(RevealRequest {
        position: RevealPosition::new(rx, ry, level, None, position.sub_x(), position.sub_y()),
        placement: PlacementEvidence::MarkSucceeded,
        logic_eligible: true,
    })
}

/// The SpeedType and MovementZone [`paradrop`] tests a landing cell with.
fn passenger_movement(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    passenger: u64,
) -> Option<(SpeedType, MovementZone)> {
    let rider = entities.get(passenger)?;
    let locomotor = rider.locomotor.as_ref();
    let object_type = interner.object_type(rider.type_ref(), rules);
    Some((
        locomotor
            .map(|locomotor| locomotor.speed_type())
            .or_else(|| object_type.map(|object_type| object_type.speed_type))
            .unwrap_or(SpeedType::Foot),
        locomotor
            .map(|locomotor| locomotor.movement_zone())
            .or_else(|| object_type.map(|object_type| object_type.movement_zone))
            .unwrap_or(MovementZone::Normal),
    ))
}

/// VERA ([`RuleSet::paradrops_beside_crowd`]): a cell near `target` with room
/// for `plane`'s next passenger. A clear three by three block comes first, as
/// the plane drops half a cell to the side of its course, then a single cell;
/// ground connected to `target` comes before ground that is not. The search is
/// [`nearby_passable_cell`], whose cell test is the one [`paradrop`] makes, and
/// draws no random number.
pub(super) fn open_ground_near(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    interner: &StringInterner,
    map: &WorldMap,
    frame: u32,
    rules: &RuleSet,
    plane: u64,
    target: (i32, i32),
) -> Option<(u16, u16)> {
    let cargo = entities.get(plane)?.passenger_role().cargo()?;
    let passenger = *cargo.passengers().first()?;
    let (speed_type, movement_zone) = passenger_movement(entities, interner, rules, passenger)?;
    let terrain = map.resolved_terrain.as_ref()?;
    let zone = map.zone_grid.as_ref().and_then(|zones| {
        zones.get_zone_id_native(
            terrain,
            (target.0 as u16, target.1 as u16),
            movement_zone,
            false,
        )
    });
    let search = |required_zone_id, size: i32| {
        // The search anchors a block at its corner; this centres it.
        let half = size / 2;
        nearby_passable_cell(
            playfield_bounds,
            playfield_size_height,
            occupancy,
            raw_occupation,
            entities,
            terrain_objects,
            map.zone_grid.as_ref(),
            map.path_grid.as_deref(),
            Some(terrain),
            map.overlay_grid.as_ref(),
            frame,
            (target.0 - half, target.1 - half),
            NearbyArgs {
                allow_bridge_cells: false,
                ..NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type,
                        required_zone_id,
                        movement_zone,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::new(size, size),
                )
            },
        )
        .filter(|&cell| cell != (0, 0))
        .map(|(x, y)| (x + half as u16, y + half as u16))
        // The search tests a block's corner alone for the playfield and for a
        // bridge; [`paradrop`] refuses its centre over either.
        .filter(|&(x, y)| {
            let (x, y) = (i32::from(x) * 256 + 128, i32::from(y) * 256 + 128);
            let cell = NativeCellQuery::canonical(terrain).lookup_world(x, y);
            terrain.native_cell_flags(cell) & BRIDGE_FLAG_STRUCTURAL == 0
                && cell_is_in_playfield_leptons((x, y, 0), playfield_bounds, Some(terrain))
        })
    };
    zone.and_then(|zone| search(Some(zone), 3).or_else(|| search(Some(zone), 1)))
        .or_else(|| search(None, 3))
        .or_else(|| search(None, 1))
}

/// Drop_Payload's success tail (`0x00415DF6..0x00415EAA`) up to the
/// passenger's removal from the plane's team, which is left for the world
/// caller ([`CallFollowUp::TeamRemove`]); [`restore_plane_passes`] is the
/// rest.
fn land_tail(
    substrate: &mut ObjectSubstrate,
    sounds: &mut crate::sim::world::FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    plane: u64,
    passenger: u64,
    landing: DriveCoord,
) {
    // Ares 3.0 AircraftClass_Paradrop_Carryall (10048B80, hook 0x415DF6):
    // the paradropped passenger's Transporter (`+0x11C`) and IsOnCarryall
    // (`+0x424`) are cleared.
    if rules.ares_form()
        && let Some(entity) = substrate.entities.get_mut(passenger)
    {
        entity.passenger_role_mut().clear_transporter();
        entity.seldom.on_carryall.set(false);
    }
    let Some((plane_entity, plane_status)) = substrate.entities.get_with_status(plane) else {
        return;
    };
    #[cfg(any(test, feature = "test-support"))]
    {
        let location = ground_pose::object_location(
            plane_entity,
            plane_status.on_bridge(),
            resolved_terrain.as_ref(),
        );
        observe(Observed::PlayAt([location.x, location.y, location.z]));
    }
    sounds.emit(SimSoundEvent::ChuteSound {
        world: ground_pose::object_location(
            plane_entity,
            plane_status.on_bridge(),
            resolved_terrain.as_ref(),
        )
        .into(),
    });
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::CellAt([landing.x, landing.y, landing.z]));
    Simulation::foot_neighbors_after_payload_drop(
        &mut *substrate,
        resolved_terrain,
        passenger,
        ((landing.x / 256) as i16, (landing.y / 256) as i16),
    );
    if let Some(team) = teams.team_of(plane) {
        #[cfg(any(test, feature = "test-support"))]
        observe(Observed::RemoveMember(passenger));
        substrate.call_follow_ups.push(CallFollowUp::TeamRemove {
            team,
            id: passenger,
        });
    }
}

/// The rest of Drop_Payload's success tail after the team removal: the
/// plane's paradrop passes are restored and its rearm timer starts.
fn restore_plane_passes(
    entities: &mut crate::sim::entity_store::EntityStore,
    binary_frame: u32,
    plane: u64,
) {
    let frame = binary_frame as i32;
    if let Some((plane_entity, rearm_timer)) = entities.get_mut_with_rearm_timer(plane) {
        plane_entity.mission_leaf.restore_paradrop_passes();
        rearm_timer.start(frame, 0);
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::map::playfield::PlayfieldBounds;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::ammo::TechnoAmmo;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::passenger::PassengerCargo;
    use crate::sim::world::RevealOutcome;
    use crate::util::lepton;

    fn drop_test_rules() -> RuleSet {
        drop_test_rules_with_art(&IniFile::empty())
    }

    fn drop_test_rules_with_art(art: &IniFile) -> RuleSet {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n\
             0=E1\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             0=PDPLANE\n\
             [BuildingTypes]\n\
             [Warheads]\n\
             0=SHOTWH\n\
             [E1]\n\
             Name=GI\n\
             Strength=100\n\
             Size=1\n\
             [PDPLANE]\n\
             Name=Paradrop Plane\n\
             Strength=400\n\
             Ammo=100\n\
             [SHOTWH]\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             InfDeath=1\n",
        );
        RuleSet::from_ini_with_fixed_art_for_test(&ini, art).expect("drop test rules should parse")
    }

    /// A playfield holding every cell the drops below use: the coordinate
    /// sum above 10 and at most 132, and `y - x` below 10.
    const DROP_PLAYFIELD: PlayfieldBounds = PlayfieldBounds {
        base: 10,
        off_fc: 0,
        off_100: 0,
        off_104: 60,
        off_108: 60,
    };

    /// Plane 1 over (50, 20) heading south with Ammo 4 (an odd 3 after the
    /// decrement, so the drop turns left) and passenger 2 aboard, over 64x64
    /// retail Clear ground unless the test installed its own map.
    fn insert_loaded_paradrop_pair(sim: &mut Simulation, aircraft_id: u64, passenger_id: u64) {
        if sim.map.resolved_terrain.is_none() {
            sim.install_resolved_terrain_for_new_map(
                crate::map::resolved_terrain::test_retail_clear_grid(64, 64),
            );
        }
        sim.set_playfield_bounds_for_test(Some(DROP_PLAYFIELD));
        let mut aircraft = GameEntity::test_default_of_category(
            aircraft_id,
            "PDPLANE",
            "Americans",
            50,
            20,
            EntityCategory::Aircraft,
        );
        aircraft.set_owner_for_test(sim.interner.intern("Americans"));
        aircraft.set_type_ref_for_test(sim.interner.intern("PDPLANE"));
        aircraft.install_ammo_for_test(Some(TechnoAmmo::new(4)));
        let mut cargo = PassengerCargo::new(8, 0.0);
        cargo.board_forced_chain(&[(passenger_id, 1.0)]);
        aircraft.set_passenger_role_for_test(PassengerRole::transport(cargo));
        sim.substrate.entities.insert(aircraft);
        sim.substrate
            .entities
            .body_facing_mut(aircraft_id)
            .unwrap()
            .snap(0x8000, 0);

        let (mut passenger, passenger_hot) = GameEntity::new_at_frame_zero_for_test(
            passenger_id,
            50,
            20,
            0,
            0,
            sim.interner.intern("Americans"),
            crate::sim::combat::Health::new(100),
            sim.interner.intern("E1"),
            EntityCategory::Infantry,
            0,
            0,
            false,
        );
        passenger.set_is_voxel_for_test(false);
        passenger.set_sub_cell_for_test(Some(2));
        passenger.set_passenger_role_for_test(PassengerRole::inside_for_test(aircraft_id, false));
        sim.substrate
            .entities
            .insert_with_hot_for_test(passenger, passenger_hot);
    }

    fn set_ammo(entities: &mut EntityStore, id: u64, ammo: i32) {
        entities
            .get_mut(id)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .set_current_for_test(ammo);
    }

    fn ammo(entities: &crate::sim::entity_store::EntityStore, id: u64) -> i32 {
        entities.get(id).unwrap().ammo().unwrap().current()
    }

    fn cargo(entities: &crate::sim::entity_store::EntityStore, id: u64) -> Vec<u64> {
        entities
            .get(id)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .passengers()
            .to_vec()
    }

    fn chute_sounds(sounds: &FrameChannel<SimSoundEvent>) -> Vec<(u16, u16)> {
        sounds
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::ChuteSound { world } => {
                    let (rx, ry, ..) = world.to_cell_sub_z();
                    Some((rx, ry))
                }
                _ => None,
            })
            .collect()
    }

    fn block_three_spots(sim: &mut Simulation, cell: (u16, u16)) {
        for (id, subcell) in [(90, 2), (91, 3), (92, 4)] {
            let mut blocker = GameEntity::test_default(id, "E1", "Americans", cell.0, cell.1);
            blocker.set_owner_for_test(sim.interner.intern("Americans"));
            blocker.set_type_ref_for_test(sim.interner.intern("E1"));
            blocker.set_category_for_test(EntityCategory::Infantry);
            blocker.set_is_voxel_for_test(false);
            blocker.set_sub_cell_for_test(Some(subcell));
            {
                let (sub_x, sub_y) = lepton::subcell_lepton_offset(Some(subcell));
                blocker.position.set_sub_x_for_test(sub_x);
                blocker.position.set_sub_y_for_test(sub_y);
            }
            sim.substrate.entities.insert(blocker);
            assert!(matches!(sim.reveal(id), RevealOutcome::Revealed { .. }));
        }
    }

    #[test]
    fn paradrop_landing_cell_matches_original_coordinate_prefix() {
        let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/paradrop_coordinates.json",
        ))
        .unwrap();
        let rules = drop_test_rules();
        let mut checked = 0;
        // All selected headings for both parities at (12928,5248). These are
        // original coordinate outputs, before native admission/subcell choice.
        for sweep in &oracle["sweeps"].as_array().unwrap()[..2] {
            assert_eq!(sweep["origin"], serde_json::json!([12928, 5248]));
            for row in sweep["samples"].as_array().unwrap() {
                let mut sim = Simulation::new();
                insert_loaded_paradrop_pair(&mut sim, 1, 2);
                let (plane, body_facing) =
                    sim.substrate.entities.get_mut_with_body_facing(1).unwrap();
                plane.position.put_world_xy([12928, 5248]);
                body_facing.snap(row["facing"].as_u64().unwrap() as u16, 0);
                set_ammo(
                    &mut sim.substrate.entities,
                    1,
                    sweep["post_count"].as_i64().unwrap() as i32 + 1,
                );
                let expected_cell = (
                    lepton::lepton_to_cell(row["world_xy"][0].as_i64().unwrap() as i32) as u16,
                    lepton::lepton_to_cell(row["world_xy"][1].as_i64().unwrap() as i32) as u16,
                );
                drop_payload(
                    &mut sim,
                    1,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                );
                assert!(
                    cargo(&sim.substrate.entities, 1).is_empty(),
                    "native row={row}"
                );
                let passenger = sim.substrate.entities.get(2).unwrap();
                assert_eq!(
                    (passenger.position.rx(), passenger.position.ry()),
                    expected_cell,
                    "native row={row}, post_count={}",
                    sweep["post_count"],
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 52);
    }

    #[test]
    fn paradrop_world_coordinates_match_all_native_headings() {
        use crate::util::sha256::{Sha256, digest_hex};
        let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/paradrop_coordinates.json",
        ))
        .unwrap();
        let sweeps = oracle["sweeps"].as_array().unwrap();
        assert_eq!(sweeps.len(), 6);
        for (index, sweep) in sweeps.iter().enumerate() {
            let origin = [[12928, 5248], [0, 0], [131071, 130816]][index / 2];
            let post_count = (index % 2) as i32;
            assert_eq!(sweep["origin"], serde_json::json!(origin));
            assert_eq!(sweep["post_count"], post_count);
            assert_eq!(sweep["facing_count"], 65536);
            for sample in sweep["samples"].as_array().unwrap() {
                assert_eq!(
                    serde_json::json!(drop_world_xy(
                        origin,
                        sample["facing"].as_u64().unwrap() as u16,
                        post_count
                    )),
                    sample["world_xy"],
                    "origin={origin:?}, post={post_count}, sample={sample}",
                );
            }
            let mut digest = Sha256::new();
            for facing in 0..=u16::MAX {
                for coordinate in drop_world_xy(origin, facing, post_count) {
                    digest.update(&coordinate.to_le_bytes());
                }
            }
            assert_eq!(digest_hex(digest.finalize()), sweep["world_xy_sha256"]);
        }
    }

    #[test]
    fn paradrop_uses_native_cell_for_occupancy_admission() {
        let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/paradrop_coordinates.json",
        ))
        .unwrap();
        let row = oracle["sweeps"][0]["samples"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["facing"] == 0x7F)
            .unwrap();
        let native_cell = (
            lepton::lepton_to_cell(row["world_xy"][0].as_i64().unwrap() as i32) as u16,
            lepton::lepton_to_cell(row["world_xy"][1].as_i64().unwrap() as i32) as u16,
        );
        let rules = drop_test_rules();
        for blocked in [false, true] {
            let mut sim = Simulation::new();
            insert_loaded_paradrop_pair(&mut sim, 1, 2);
            sim.substrate
                .entities
                .body_facing_mut(1)
                .unwrap()
                .snap(0x7F, 0);
            // An even Ammo after the decrement turns right.
            set_ammo(&mut sim.substrate.entities, 1, 1);
            // Opposite admission outcomes on the two adjacent cells: the old
            // byte-facing/offset path chose (51,20), the native row (50,20).
            block_three_spots(&mut sim, if blocked { native_cell } else { (51, 20) });
            drop_payload(
                &mut sim,
                1,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let (passenger, passenger_status) = sim.substrate.entities.get_with_status(2).unwrap();
            if blocked {
                assert_eq!(cargo(&sim.substrate.entities, 1), vec![2]);
                assert!(passenger_status.in_limbo());
                assert!(!passenger.is_falling_down());
            } else {
                assert!(cargo(&sim.substrate.entities, 1).is_empty());
                assert_eq!(
                    (passenger.position.rx(), passenger.position.ry()),
                    native_cell
                );
                assert!(!passenger_status.in_limbo());
            }
        }
    }

    /// The production path end to end: the drop attaches the canopy, the
    /// object turn winds it down on the landing edge, and the store plays it
    /// out to its last frame and removes it (`ObjectClass::Paradrop
    /// 0x005F5A9D`, `ObjectClass::AI 0x005F3F9D`, `AnimClass::AI 0x0042475A`).
    #[test]
    fn a_drop_attaches_a_canopy_that_winds_down_at_landing_and_plays_out() {
        use crate::rules::art_data::ArtRegistry;
        let mut sim = Simulation::new();
        let mut rules = drop_test_rules();
        rules.general.parachute_shp = Some("PARACH".to_string());
        let mut art = ArtRegistry::from_ini(&IniFile::from_str(
            "[PARACH]\nRate=900\nLoopStart=2\nLoopEnd=5\nLoopCount=-1\n",
        ));
        art.bind_anim_frame_count_for_test("PARACH", 9);
        // Synthetic fixture supplies ART directly, without native read-admission replay.
        rules.install_art_fixture(art);
        // The fixture places ids 1 and 2 by hand; keep the counter clear of them.
        let (aircraft_id, passenger_id) = (
            sim.substrate.allocate_stable_id(),
            sim.substrate.allocate_stable_id(),
        );
        insert_loaded_paradrop_pair(&mut sim, aircraft_id, passenger_id);

        drop_payload(
            &mut sim,
            aircraft_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(cargo(&sim.substrate.entities, aircraft_id).is_empty());
        let parachute = sim.interner.get("PARACH").expect("type interned");
        let canopy = |sim: &Simulation| {
            sim.substrate
                .anims
                .iter()
                .find(|(_, anim)| anim.type_id() == parachute)
                .map(|(id, anim)| (*id, anim.owner_entity(), anim.runtime().loop_remaining))
        };
        let (canopy_id, owner, loops) = canopy(&sim).expect("the drop attached a canopy");
        assert_eq!((owner, loops), (Some(passenger_id), u8::MAX));

        let mut wound_down = false;
        let mut played_out = false;
        for _ in 0..60 {
            sim.advance_tick(&[], Some(&rules), None, None, 100);
            let falling = sim
                .substrate
                .entities
                .get(passenger_id)
                .is_some_and(|passenger| passenger.is_falling_down());
            match canopy(&sim) {
                Some((id, owner, loops)) => {
                    assert_eq!((id, owner), (canopy_id, Some(passenger_id)));
                    assert_eq!(loops == 0, !falling, "zeroed exactly at the landing");
                    wound_down |= loops == 0;
                }
                None => {
                    played_out = true;
                    break;
                }
            }
        }
        assert!(wound_down, "the landing zeroed the remaining loops");
        assert!(played_out, "the canopy left at its last frame");
        assert!(sim.substrate.entities.get(passenger_id).is_some());
    }

    /// Over a structural bridge cell (`+0x140 & 0x100`) Paradrop sets OnBridge
    /// (`0x005F5986`) and refuses the cell unless it also has the `0x200` flag
    /// (`0x005F598D..0x005F5996`). The refused passenger boards again with
    /// OnBridge still set.
    #[test]
    fn a_drop_over_a_bridge_cell_needs_its_0x200_flag() {
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};

        let rules = drop_test_rules();
        let drop = |flags: u32| {
            let mut sim = Simulation::new();
            let cells = (0..64u16)
                .flat_map(|y| {
                    (0..64u16).map(move |x| {
                        let mut cell = test_flat_cell(x, y);
                        if (x, y) == (51, 20) {
                            cell.bridge_facts.raw_flags = flags;
                            cell.has_bridge_deck = true;
                            cell.bridge_deck_level = 4;
                        }
                        cell
                    })
                })
                .collect();
            sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(
                64, 64, cells,
            ));
            insert_loaded_paradrop_pair(&mut sim, 1, 2);
            drop_payload(
                &mut sim,
                1,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let (passenger, passenger_status) = sim.substrate.entities.get_with_status(2).unwrap();
            (
                passenger.passenger_role().is_inside_transport(),
                passenger_status.on_bridge(),
            )
        };

        assert_eq!(drop(BRIDGE_FLAG_STRUCTURAL), (true, true));
        assert_eq!(
            drop(BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_TRANSITION),
            (false, true)
        );
    }

    /// A refused drop (`0x00415EB1..0x00415EC7`): the passenger back at the
    /// head, in limbo and unmarked, Ammo restored, no sound, and the plane's
    /// passes and rearm timer untouched. A computer-owned passenger forgets
    /// that the current house discovered it (vt+0x11C); a human's keeps it.
    #[test]
    fn a_refused_drop_restores_the_head_and_ammo_and_clears_discovery() {
        let rules = drop_test_rules();
        for human in [false, true] {
            let mut sim = Simulation::new();
            let (aircraft_id, passenger_id) = (1, 2);
            insert_loaded_paradrop_pair(&mut sim, aircraft_id, passenger_id);
            let americans = sim.interner.intern("Americans");
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    americans, 0, None, human, 0, 10,
                ));
            sim.substrate
                .entities
                .get_mut(passenger_id)
                .unwrap()
                .seldom
                .discovery
                .set_discovered_by_current_house_for_test(true);
            sim.substrate
                .entities
                .get_mut(aircraft_id)
                .unwrap()
                .mission_leaf
                .set_paradrop_passes_for_test(2);
            block_three_spots(&mut sim, (51, 20));
            let rearm = sim
                .substrate
                .entities
                .rearm_timer(aircraft_id)
                .unwrap()
                .timer();

            drop_payload(
                &mut sim,
                aircraft_id,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            );

            assert!(chute_sounds(&sim.sound_events).is_empty());
            assert_eq!(
                cargo(&sim.substrate.entities, aircraft_id),
                vec![passenger_id]
            );
            assert_eq!(ammo(&sim.substrate.entities, aircraft_id), 4);
            let plane = sim.substrate.entities.get(aircraft_id).unwrap();
            assert_eq!(
                plane.mission_leaf.as_aircraft().unwrap().paradrop_passes(),
                2
            );
            assert_eq!(
                sim.substrate
                    .entities
                    .rearm_timer(aircraft_id)
                    .unwrap()
                    .timer(),
                rearm
            );
            let (passenger, passenger_status) = sim
                .substrate
                .entities
                .get_with_status(passenger_id)
                .unwrap();
            assert_eq!(
                passenger.passenger_role().inside_transport_id(),
                Some(aircraft_id)
            );
            assert!(!passenger.is_falling_down());
            assert!(passenger_status.is_object_alive() && passenger_status.in_limbo());
            assert!(!passenger_status.cell_marked() && !sim.in_logic_vector(passenger.stable_id()));
            assert_eq!(
                passenger.seldom.discovery.discovered_by_current_house(),
                human
            );
            assert!(
                !sim.substrate
                    .occupancy
                    .contains_entity(51, 20, passenger_id)
            );
        }
    }

    /// Ares 3.0 AircraftClass_Paradrop_Units (10048BA0, hook 0x415CA6): a
    /// Unit passenger skips the side step, Can_Enter_Cell and
    /// PlaceInfantryInCell and drops from the centre of the cell under the
    /// plane, one lepton below it. Its SpawnParachuted is ObjectClass::Paradrop
    /// (UnitClass vtable 0x007F5C70 +0xE8), so it gets no mission or action.
    #[test]
    fn ares_a_unit_passenger_drops_from_the_centre_of_the_planes_cell() {
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::movement::locomotor::LocomotorState;
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n[AircraftTypes]\n0=PDPLANE\n\
                 [BuildingTypes]\n[E1]\nStrength=100\n[MTNK]\nStrength=300\n\
                 [PDPLANE]\nStrength=400\nAmmo=100\n",
            ),
            &IniFile::empty(),
        )
        .expect("unit drop rules should parse");
        let mut sim = Simulation::new();
        insert_loaded_paradrop_pair(&mut sim, 1, 2);
        sim.substrate.entities.remove(2);
        let (mut tank, tank_hot) = GameEntity::new_at_frame_zero_for_test(
            2,
            50,
            20,
            0,
            0,
            sim.interner.intern("Americans"),
            crate::sim::combat::Health::new(300),
            sim.interner.intern("MTNK"),
            EntityCategory::Unit,
            0,
            0,
            true,
        );
        tank.set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
        sim.substrate
            .entities
            .insert_with_hot_for_test(tank, tank_hot);
        let plane_z = 1500;
        let plane = sim.substrate.entities.get_mut(1).unwrap();
        plane.position.put_world_xy([50 * 256 + 30, 20 * 256 + 200]);
        plane.position.set_exact_z_leptons_for_test(Some(plane_z));
        plane.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));

        OBSERVED.with(|log| *log.borrow_mut() = Some(Vec::new()));
        drop_payload(
            &mut sim,
            1,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let observed = OBSERVED.with(|log| log.borrow_mut().take()).unwrap();

        let centre = [50 * 256 + 128, 20 * 256 + 128, plane_z - 1];
        assert_eq!(observed[0], Observed::SpawnParachuted(2, centre));
        assert!(
            !observed
                .iter()
                .any(|call| matches!(call, Observed::Queue(..) | Observed::DoAction(..))),
            "{observed:?}"
        );
        assert!(cargo(&sim.substrate.entities, 1).is_empty());
        let (tank, tank_status) = sim.substrate.entities.get_with_status(2).unwrap();
        assert!(tank.is_falling_down() && !tank_status.in_limbo());
        assert_eq!(
            (tank.position.rx(), tank.position.ry()),
            (50, 20),
            "not half a cell aside"
        );
        assert_eq!(
            ground_pose::position_world_coord(&tank.position),
            DriveCoord {
                x: centre[0],
                y: centre[1],
                z: centre[2]
            }
        );
        assert_eq!(chute_sounds(&sim.sound_events), vec![(50, 20)]);
    }

    /// Phobos' `FootClass_Paradrop` queues the configured mission after a
    /// successful SpawnParachuted for a Unit too. `[General] Phobos=yes` uses
    /// the global Guard/Hunt defaults; a TechnoType's nullable keys replace
    /// them, and a type without a key inherits the global value.
    #[test]
    fn phobos_unit_paradrop_queues_configured_mission() {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nPhobos=yes\n\
                 [InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n1=MTNK2\n\
                 [AircraftTypes]\n0=PDPLANE\n[BuildingTypes]\n\
                 [E1]\nStrength=100\n\
                 [MTNK]\nStrength=300\n\
                 ParadropMission=Sleep\nAIParadropMission=Move\n\
                 [MTNK2]\nStrength=300\n\
                 [PDPLANE]\nStrength=400\nAmmo=100\n",
            ),
            &IniFile::empty(),
        )
        .expect("Phobos unit drop rules should parse");
        assert!(rules.phobos());

        for (kind, human, expected) in [
            ("MTNK", true, MissionType::Sleep),
            ("MTNK", false, MissionType::Move),
            ("MTNK2", true, MissionType::Guard),
            ("MTNK2", false, MissionType::Hunt),
        ] {
            let (rules, mut sim, owner) =
                crate::sim::superweapon::chronosphere_tests::world_with(rules.clone(), 32, &[]);
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .set_is_human_for_test(human);
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .set_player_control_for_test(human);
            let id = sim
                .construct_object_limbo_at_height(
                    kind,
                    "Americans",
                    16,
                    16,
                    0,
                    0,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap_or_else(|| panic!("{kind} enters limbo"));

            OBSERVED.with(|log| *log.borrow_mut() = Some(Vec::new()));
            spawn_parachuted(
                &mut sim,
                &rules,
                id,
                DriveCoord {
                    x: 16 * 256 + 128,
                    y: 16 * 256 + 128,
                    z: 0,
                },
                0,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap_or_else(|error| panic!("{kind} paradrops: {error:?}"));
            let observed = OBSERVED.with(|log| log.borrow_mut().take()).unwrap();
            let expected = MissionId::from_known(expected);
            assert!(
                observed.contains(&Observed::Queue(id, expected)),
                "{kind} human={human}: {observed:?}"
            );
            assert!(
                !observed
                    .iter()
                    .any(|call| matches!(call, Observed::DoAction(..))),
                "a Unit plays no Paradrop action: {observed:?}"
            );
            let mission = sim.substrate.entities.mission(id).unwrap();
            assert!(
                mission.queued() == expected || mission.current() == expected,
                "{kind} human={human}: requested {expected:?}, current {:?}, queued {:?}",
                mission.current(),
                mission.queued()
            );
        }
    }

    /// Phobos' Infantry path keeps its `DO_PARADROP` action and uses the
    /// TechnoType overrides just like the Unit path.
    #[test]
    fn phobos_infantry_paradrop_uses_configured_mission_and_action() {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nPhobos=yes\nAIParadropMission=Hunt\n\
                 [InfantryTypes]\n0=E1\n[VehicleTypes]\n\
                 [AircraftTypes]\n0=PDPLANE\n[BuildingTypes]\n\
                 [E1]\nStrength=100\nParadropMission=Area Guard\n\
                 [PDPLANE]\nStrength=400\nAmmo=100\n",
            ),
            &IniFile::empty(),
        )
        .expect("Phobos infantry drop rules should parse");
        assert!(rules.phobos());
        for (human, expected) in [(true, MissionType::AreaGuard), (false, MissionType::Hunt)] {
            let (rules, mut sim, owner) =
                crate::sim::superweapon::chronosphere_tests::world_with(rules.clone(), 32, &[]);
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .set_is_human_for_test(human);
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .set_player_control_for_test(human);
            let id = sim
                .construct_object_limbo_at_height(
                    "E1",
                    "Americans",
                    16,
                    16,
                    0,
                    0,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("E1 enters limbo");

            OBSERVED.with(|log| *log.borrow_mut() = Some(Vec::new()));
            spawn_parachuted(
                &mut sim,
                &rules,
                id,
                DriveCoord {
                    x: 16 * 256 + 128,
                    y: 16 * 256 + 128,
                    z: 0,
                },
                0,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("E1 paradrops");
            let observed = OBSERVED.with(|log| log.borrow_mut().take()).unwrap();
            let expected = MissionId::from_known(expected);
            assert!(
                observed.contains(&Observed::Queue(id, expected)),
                "human={human}: {observed:?}"
            );
            assert!(
                observed.contains(&Observed::DoAction(id, DO_PARADROP, true)),
                "Infantry still plays Paradrop: {observed:?}"
            );
        }
    }

    /// With Phobos off the Unit slot remains ObjectClass::Paradrop: it is
    /// placed but receives no mission of its own, as the stock Ares/engine
    /// path does.
    #[test]
    fn stock_unit_paradrop_leaves_its_mission_alone() {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n\
                 [AircraftTypes]\n0=PDPLANE\n[BuildingTypes]\n\
                 [E1]\nStrength=100\n[MTNK]\nStrength=300\n\
                 [PDPLANE]\nStrength=400\nAmmo=100\n",
            ),
            &IniFile::empty(),
        )
        .expect("stock unit drop rules should parse");
        assert!(!rules.phobos());
        let (rules, mut sim, _owner) =
            crate::sim::superweapon::chronosphere_tests::world_with(rules, 32, &[]);
        let id = sim
            .construct_object_limbo_at_height(
                "MTNK",
                "Americans",
                16,
                16,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("MTNK enters limbo");

        OBSERVED.with(|log| *log.borrow_mut() = Some(Vec::new()));
        spawn_parachuted(
            &mut sim,
            &rules,
            id,
            DriveCoord {
                x: 16 * 256 + 128,
                y: 16 * 256 + 128,
                z: 0,
            },
            0,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("MTNK paradrops");
        let observed = OBSERVED.with(|log| log.borrow_mut().take()).unwrap();
        assert!(
            !observed
                .iter()
                .any(|call| matches!(call, Observed::Queue(..) | Observed::DoAction(..))),
            "{observed:?}"
        );
        assert_eq!(
            sim.substrate.entities.mission(id).unwrap().queued(),
            MissionId::NONE
        );
    }
}
