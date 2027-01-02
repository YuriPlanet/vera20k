//! Entity boundary for active Drive instance installation and retirement.
//!
//! Native SetDestination7425F8 reuses an active Drive, otherwise ends an
//! active piggyback that may end (7425FE..742681), allocates a Drive
//! (41C250), links it (7426C9), begins piggyback (74276F) and swaps (74277E).
//! Constructor4AF540 initializes its own destination/head/track/speed state.
//! END4AF930 transfers the stashed object; owner742587 / FootAI4DAEC3 then
//! release the displaced complete instance, including its private retained
//! state. The END owner is [`Simulation::try_end_piggyback`] /
//! [`Simulation::end_admitted_piggyback`]; other class policies stay with
//! their existing owners. These helpers do not mutate Cell occupation.
//!
//! [`Simulation::try_end_piggyback`]: crate::sim::world::Simulation::try_end_piggyback
//! [`Simulation::end_admitted_piggyback`]: crate::sim::world::Simulation::end_admitted_piggyback

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::jumpjet_movement::release_jumpjet_occupation_before_foot_limbo;
use crate::sim::movement::track_host::track_occupation_cleared;
use crate::sim::movement::walk_head::release_walk_occupation_before_foot_limbo;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::rng::SimRng;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{CallFollowUp, CallFollowUps};

/// The Unit setter's Drive for a Teleporter (`0x007425E6..0x0074277E`): the
/// Chrono Miner stays a Teleport unit while a Drive drives it. An active
/// Drive is reused (`0x007425F8`). Otherwise an active piggyback that may end
/// ends first (`0x007425FE..0x00742681`), and a fresh Drive then suspends
/// whatever is active without the setter asking its class again: a miner
/// whose Chrono Warp Teleport ends onto the Drive it suspended gets a second
/// Drive over that one.
///
/// The Teleporter arm is skipped while a Magnetron holds the object
/// (`0x007423E1..0x00742405`), so the END here is never a lift's.
///
/// `BuildingClass::Mission_Unload` state 2 (`0x0044DFAD..0x0044E163`) runs the
/// same install for a product whose active locomotor is Teleport, before its
/// bay track. Its END asks only Is_Piggybacking (IPiggyback vt+0x1C,
/// `0x0044DFE1`), where the setter also asks Is_Ok_To_End (vt+0x14,
/// `0x0074264E`); a product fresh from ExitObject carries no piggyback, so
/// both skip it. An active Teleport is never a lift's Jumpjet.
pub(crate) fn begin_drive_for_teleporter(entity: &mut GameEntity, binary_frame: u32) -> bool {
    let Some(locomotor) = entity.locomotor.as_ref() else {
        return false;
    };
    if locomotor.effective_kind() != LocomotorKind::Teleport {
        return false;
    }
    if locomotor.active_kind() == LocomotorKind::Drive {
        return true;
    }
    if piggyback_end_admitted(entity) {
        let ended = end_piggyback(entity);
        debug_assert!(!ended.lift_ended, "a lifted object takes no Teleporter arm");
    }
    entity
        .locomotor
        .as_mut()
        .is_some_and(|locomotor| locomotor.begin_piggyback(LocomotorKind::Drive, binary_frame))
}

/// The active locomotor's END gate (`IPiggyback::Is_Ok_To_End`). VERA
/// installs four piggybacks, each over the displaced locomotor: a Walk for
/// a grounded JumpJet infantryman, behind its gate at 0x0075C8E0, a Drive (the
/// Unit setter's Teleporter arm), behind the Drive's own gate, the Chrono
/// Warp's Teleport (`SuperClass::Launch @ 0x006CCB4A`), behind Teleport's
/// ([`teleport_end_admitted`]), and the Magnetron's Jumpjet
/// (`TechnoClass::ImbueLocomotor @ 0x00710000`), behind Jumpjet's
/// ([`jumpjet_end_admitted`]). Each END restores the next object of the
/// chain.
pub(crate) fn piggyback_end_admitted(entity: &GameEntity) -> bool {
    drive_end_admitted(entity)
        || ship_end_admitted(entity)
        || teleport_end_admitted(entity)
        || jumpjet_end_admitted(entity)
        || (!entity.lift().swap_active()
            && entity
                .locomotor
                .as_ref()
                .is_some_and(|loco| loco.walk_can_end()))
}

/// `JumpjetLocomotionClass::Is_Ok_To_End @ 0x0054DB00`: not moving (its
/// Is_Moving, the moving byte), a stash (`+0x94`), the constructor-only
/// `+0x91` clear, and no lift or one that may end (Foot `+0x6AD` without
/// `+0x6AE`, `0x0054DB24..0x0054DB36`).
fn jumpjet_end_admitted(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.piggyback().is_some()
            && locomotor
                .jumpjet_runtime()
                .is_some_and(|runtime| !runtime.moving())
    }) && (!entity.lift().swap_active() || entity.lift().may_end())
}

/// `TeleportLocomotionClass::Is_Ok_To_End @ 0x00719F30`: not moving (its
/// Is_Moving, `+0x34`), a stash (`+0x48`), the constructor-only `+0x35`
/// clear, no warp latch (Techno `+0x27C`), state (`+0x38`) 0 and no Foot
/// locomotor swap (`+0x6AD`). The warp's payload holds the latch and the
/// state and goes at state 7, so its absence is both tests.
fn teleport_end_admitted(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.piggyback().is_some()
            && locomotor
                .teleport_runtime()
                .is_some_and(|runtime| !runtime.is_moving() && runtime.chrono().is_none())
    }) && !entity.lift().swap_active()
}

/// `DriveLocomotionClass::Is_Ok_To_End @ 0x004AF970` tests IsMoving, the
/// stash, Drive `+0x65` and Foot `+0x6AD` only; animation phase and unrelated
/// deploy/teleport adapters add no gate. A missing lazily allocated Drive
/// payload has its constructor's true permission.
///
/// IsMoving here is the Drive's own Is_Moving (`0x004AFB80`, its destination
/// +34 and its head, not the owner's order): the Drive holds +34 until it
/// arrives, so a Chrono Miner's Drive does not end mid-route. It is not
/// Is_Moving_Now, which also counts hull rotation and live speed.
fn drive_end_admitted(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.active_kind() == LocomotorKind::Drive
            && locomotor.piggyback().is_some()
            && locomotor.drive_end_permitted()
    }) && super::motion_query::is_moving(entity, false) != Some(true)
        && !entity.lift().swap_active()
}

fn ship_end_admitted(entity: &GameEntity) -> bool {
    entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.active_kind() == LocomotorKind::Ship
            && locomotor.piggyback().is_some()
            && locomotor.ship_end_permitted()
    }) && super::motion_query::is_moving(entity, false) != Some(true)
        && !entity.lift().swap_active()
}

/// What one END did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PiggybackEnd {
    /// The stash became active again (`S_OK`); without one, `S_FALSE`.
    restored: bool,
    /// Jumpjet's END ended a Magnetron lift (`+0x6AD` or `+0x6AE` was up).
    lift_ended: bool,
}

/// `End_Piggyback` of the active class, its owner writes then the transfer
/// of the object it suspended: one link of the chain. Drive's
/// (`0x004AF930`) only transfers. Teleport's (`0x00719EE0`) first clears the
/// drop and warp credits (`+0x428`, `+0x42C`). Jumpjet's (`0x0054DA50`)
/// first ends a Magnetron lift (`+0x6AD`, `+0x6AE`) and then clears the
/// credits. The caller has already evaluated its END gate, at its own
/// required point in the callback sequence.
fn end_piggyback(entity: &mut GameEntity) -> PiggybackEnd {
    let physical = super::foot_coordinate::current_coordinate(entity);
    let Some(kind) = entity
        .locomotor
        .as_ref()
        .map(|locomotor| locomotor.active_kind())
    else {
        return PiggybackEnd {
            restored: false,
            lift_ended: false,
        };
    };
    // An object whose lift has no storage of its own holds neither latch, so
    // there is nothing to end and the answer is false.
    let lift_ended = kind == LocomotorKind::Jumpjet
        && entity.lift_if_stored_mut().is_some_and(|lift| lift.end());
    if matches!(kind, LocomotorKind::Jumpjet | LocomotorKind::Teleport) {
        entity.seldom.drop_credit.forget();
    }
    let restored = entity
        .locomotor
        .as_mut()
        .is_some_and(|locomotor| locomotor.end_piggyback().is_some());
    if restored {
        // END transfers the controller without moving Object+9C.
        entity.position.put_z(physical.z);
    }
    PiggybackEnd {
        restored,
        lift_ended,
    }
}

/// The callers that QueryInterface the active locomotor for IPiggyback
/// and END it when its `Is_Ok_To_End` allows, whatever its class: Foot
/// AI's tail (`0x004DAE5F..0x004DAEC3`), Foot Enter_Idle_Mode
/// (`0x004D831A..0x004D8376`), the Foot setter's NavQueue arm
/// (`0x004D9309..0x004D937C`) and the Unit setter's pad arm
/// (`0x0074250E..0x0074258A`, which asks `Is_Piggybacking` first; the
/// gates include the stash).
pub(crate) fn try_end_piggyback(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(piggyback_end_admitted)
        && end_admitted_piggyback(
            occupancy,
            entities,
            miners,
            call_follow_ups,
            interner,
            houses,
            terrain,
            binary_frame,
            id,
            rules,
        )
}

/// A landing can end in the ordinary movement update or earlier when a
/// Change House trigger sends the unit idle. Whichever gets there first
/// restores the unit's own locomotor and its power exactly once.
/// Phobos (hook `0x0054DADC`) then powers the locomotor a Jumpjet hands back
/// as its owner now is: on, or off for a Deactivated one or one under EMP.
/// gamemd leaves the power it had when it was suspended, because an edge
/// while aloft reaches the Jumpjet alone. An unpowered Hover settles, and no
/// unpowered unit scatters. Fly's own Power_Off (`0x004CFD20`) adds nothing
/// here: it acts on a moving Fly, and this one has just landed.
pub(crate) fn foot_ai_end_piggyback(
    scenario_rng: &mut SimRng,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = substrate.entities.get(id) else {
        return false;
    };
    if !piggyback_end_admitted(entity) {
        return false;
    }
    let jumpjet = entity
        .locomotor
        .as_ref()
        .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Jumpjet);
    let restored = end_admitted_piggyback(
        &substrate.occupancy,
        &mut substrate.entities,
        &substrate.miners,
        &mut substrate.call_follow_ups,
        interner,
        houses,
        resolved_terrain.as_ref(),
        binary_frame,
        id,
        rules,
    );
    if !(restored && jumpjet && rules.phobos()) {
        return restored;
    }
    let entities = &mut substrate.entities;
    if entities.is_offline(id) || entities.is_under_emp(id) {
        if !Simulation::hover_power_off(scenario_rng, substrate, resolved_terrain, id)
            && let Some(locomotor) = substrate
                .entities
                .get_mut(id)
                .and_then(|entity| entity.locomotor.as_mut())
        {
            locomotor.power_off();
        }
    } else if let Some(locomotor) = entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
    {
        locomotor.power_on();
    }
    restored
}

/// END of the active piggyback ([`end_piggyback`]) for a caller that has
/// evaluated its gate. Jumpjet's END that ends a lift also sends a
/// computer house's `ResourceGatherer=` back to Harvest (`0x0054DA92..
/// 0x0054DABB`, `Queue_Mission(Harvest, 0)`), before the transfer
/// natively; the two touch separate state. Returns whether the stash
/// became active.
pub(crate) fn end_admitted_piggyback(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get_mut(id) else {
        return false;
    };
    let ended = end_piggyback(entity);
    // Phobos (hook `0x0054DAC4`) gives the body the turn rate back that the
    // lift took (`locomotor_lift::turn_as_a_jumpjet`).
    if ended.lift_ended && rules.phobos() {
        call_follow_ups.push(CallFollowUp::TypeBodyRot { id });
    }
    if ended.lift_ended
        && let Some(entity) = entities.get(id)
    {
        let computer = houses
            .get(&entity.owner())
            .is_some_and(|house| !house.is_human());
        let gatherer = interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.resource_gatherer);
        if computer && gatherer {
            let now = binary_frame;
            let _ = mission_queue_exact(
                occupancy,
                entities,
                miners,
                interner,
                houses,
                terrain,
                binary_frame,
                id,
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Harvest,
                ),
                0,
                now,
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
    }
    ended.restored
}

/// The active locomotor's `Mark_All_Occupation_Bits(mode)` (ILocomotion
/// `+0x9C`): Drive `0x004B48D0` / Ship `0x006A3F00` release their track
/// occupation. Hover `0x005171C0`, Mech `0x005B1A50`, Walk `0x0075CA30`, Teleport `0x0071A090` and Jumpjet
/// `0x0054D930` clear the owner's raw occupation at their head; Fly and
/// Rocket take the empty base (`0x004B6620`). Foot Limbo calls it on the
/// first Limbo (`0x004DB324`), the Chrono Warp on a Unit it arms
/// (`0x006CCA65`), and Unit Deploy739692/739A94. The represented
/// live callers skip an object already in Limbo. Drive/Ship share their
/// existing Apply_Track_Occupation_Mode owner for both modes.
///
/// Hover and Mech return immediately for mode1. Mode1 for Walk/Teleport/Jumpjet
/// remains unported: selected retail MCV and
/// Slave Miner Deploy use Drive; modded other-class Deploy failure can
/// miss that class's head claim before its ordinary Foot Mark(DOWN).
/// Hover5171C0 and Mech5B1A50 call their Head_To slot (514D10 / 5AFFE0),
/// then the Foot owner’s +F4. Both getters fall back to Location.
/// `ares` is the game's `RuleSet::ares_form`, for the Unit's raw mark
/// (`Self::track_raw_mark_at`).
pub(crate) fn locomotor_mark_all_occupation_bits(
    substrate: &mut ObjectSubstrate,
    lifecycle_test_events: &mut LifecycleTestEvents,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    put: bool,
    ares: bool,
) {
    let kind = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref().map(|loco| loco.active_kind()));
    match kind {
        Some(crate::rules::locomotor_type::LocomotorKind::Drive) => {
            crate::sim::world::Simulation::track_apply_occupation(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                super::track_process::TrackFamily::Drive,
                put,
                ares,
            );
        }
        Some(crate::rules::locomotor_type::LocomotorKind::Ship) => {
            crate::sim::world::Simulation::track_apply_occupation(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                super::track_process::TrackFamily::Ship,
                put,
                ares,
            );
        }
        Some(
            crate::rules::locomotor_type::LocomotorKind::Hover
            | crate::rules::locomotor_type::LocomotorKind::Mech,
        ) => {
            if !put && let Some(entity) = substrate.entities.get(id) {
                let coord = super::foot_coordinate::head_or_current(
                    super::foot_coordinate::stored_head(entity),
                    super::foot_coordinate::current_coordinate(entity),
                );
                crate::sim::world::Simulation::object_raw_receiver_at(
                    &mut *substrate,
                    path_grid_slot,
                    resolved_terrain,
                    id,
                    coord,
                    false,
                    ares,
                );
            }
        }
        Some(
            crate::rules::locomotor_type::LocomotorKind::Fly
            | crate::rules::locomotor_type::LocomotorKind::Rocket,
        ) => {}
        _ if !put => {
            release_walk_occupation_before_foot_limbo(
                &mut substrate.raw_cell_occupation,
                &substrate.entities,
                &mut *lifecycle_test_events,
                path_grid_slot.as_deref(),
                resolved_terrain.as_ref(),
                id,
            );
            crate::sim::world::Simulation::release_teleport_occupation_before_foot_limbo(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                ares,
            );
            release_jumpjet_occupation_before_foot_limbo(
                substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                ares,
            );
        }
        Some(kind) => {
            log::debug!("unported {kind:?} Mark_All_Occupation_Bits(1) for {id}");
        }
        None => {}
    }
}

/// The raw (Cell, plane) pairs whose vehicle bit
/// [`locomotor_mark_all_occupation_bits`]`(id, false)` clears, read
/// without clearing them. Drive and Ship answer their track's own cells;
/// other locomotors answer none.
///
/// RESIDUAL: Hover, Walk, Teleport and Jumpjet clear the owner's bit at
/// their head, which this does not read. Its one caller lifts a
/// `DeploysInto=` unit, and every retail one (AMCV, SMCV, PCV, SMIN) is
/// `Locomotor=` Drive.
pub(crate) fn locomotor_occupation_cleared(
    substrate: &ObjectSubstrate,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Vec<((u16, u16), super::locomotor::MovementLayer)> {
    let kind = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref().map(|loco| loco.active_kind()));
    match kind {
        Some(crate::rules::locomotor_type::LocomotorKind::Drive) => track_occupation_cleared(
            substrate,
            path_grid,
            terrain,
            id,
            super::track_process::TrackFamily::Drive,
        ),
        Some(crate::rules::locomotor_type::LocomotorKind::Ship) => track_occupation_cleared(
            substrate,
            path_grid,
            terrain,
            id,
            super::track_process::TrackFamily::Ship,
        ),
        _ => Vec::new(),
    }
}

/// Techno70C5B0/70C5C0 expose the represented warp bytes to Walk/Fly: the
/// teleport's warp-out and warp-in and a Temporal warp.
pub(crate) fn owner_is_warping(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
) -> bool {
    entity.is_warping_in() || status.is_warped_out()
}

#[cfg(all(test, tests_sim_movement))]
#[path = "locomotor_owner_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "locomotor_owner_lift_tests.rs"]
mod lift_tests;
