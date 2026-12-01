use super::*;
use crate::sim::arena_fixture::{flood, rival_arena_with_size};
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::FrameEffects;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;

const ARENA: u16 = 48;

/// The retail-rules rival arena (`Russians` a computer house, `Americans`
/// human) at frame 160, a multiple of 16, with its path grid.
fn scene() -> Option<(Simulation, RuleSet, PathGrid)> {
    let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
    let mut sim = rival_arena_with_size(&rules, 0x0073_671F, ARENA);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session
        .set_current_house_for_test(sim.interner.get("Americans"));
    sim.session.set_binary_frame_for_test(160);
    let grid = path_grid_snapshot(&sim.map.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    Some((sim, rules, grid))
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, x: u16, y: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, x, y, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns at ({x}, {y})"))
}

/// A tank of `owner` at `cell` on `mission`, at half its Strength.
fn damaged_tank(
    sim: &mut Simulation,
    rules: &RuleSet,
    kind: &str,
    owner: &str,
    cell: (u16, u16),
    mission: MissionType,
) -> u64 {
    let tank = spawn(sim, rules, kind, owner, cell.0, cell.1);
    let strength = rules.object(kind).unwrap().strength;
    let now = sim.session.binary_frame();
    let _ = sim
        .substrate
        .mission_assign_exact(tank, MissionId::from_known(mission), now);
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .health
        .set_for_test(strength / 2);
    tank
}

fn seek(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    unit_ai_seek_repair(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        &sim.map,
        &sim.ares_tunnels,
        &sim.ext_modules,
        id,
        rules,
    );
    sim.apply_call_follow_ups_for_test(rules);
}

#[test]
fn repair_mission_hello_queues_enter_without_commencing_or_setting_destination() {
    let Some((mut sim, rules, _)) = scene() else {
        return;
    };
    let depot = spawn(&mut sim, &rules, "GADEPT", "Americans", 24, 20);
    let tank = damaged_tank(
        &mut sim,
        &rules,
        "MTNK",
        "Americans",
        (14, 20),
        MissionType::Repair,
    );
    let before_rng = sim.scenario_rng.logical_state();
    assert_eq!(mission_repair(&mut sim, tank, &rules), 1);
    let unit = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(unit.mission.current().known(), Some(MissionType::Repair));
    assert_eq!(unit.mission.queued().known(), Some(MissionType::Enter));
    assert_eq!(unit.seldom.radio_contacts.slot(0), Some(depot));
    assert_eq!(unit.navigation.nav_com(), None);
    assert_eq!(sim.scenario_rng.logical_state(), before_rng);
}

#[test]
fn repair_mission_without_a_bay_waits_at_its_unjittered_rate() {
    let Some((mut sim, rules, _)) = scene() else {
        return;
    };
    let tank = damaged_tank(
        &mut sim,
        &rules,
        "MTNK",
        "Americans",
        (14, 20),
        MissionType::Repair,
    );
    let before_rng = sim.scenario_rng.logical_state();
    assert_eq!(
        mission_repair(&mut sim, tank, &rules),
        rules.mission_control.rate_frames(MissionType::Repair)
    );
    let unit = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(unit.mission.current().known(), Some(MissionType::Repair));
    assert_eq!(unit.mission.queued(), MissionId::NONE);
    assert_eq!(unit.seldom.radio_contacts.slot(0), None);
    assert_eq!(sim.scenario_rng.logical_state(), before_rng);
}

#[test]
fn repair_mission_keeps_waiting_for_an_occupied_retail_depot() {
    let Some((mut sim, rules, _)) = scene() else {
        return;
    };
    let depot = spawn(&mut sim, &rules, "GADEPT", "Americans", 24, 20);
    let waiting = damaged_tank(
        &mut sim,
        &rules,
        "MTNK",
        "Americans",
        (14, 20),
        MissionType::Repair,
    );
    let occupant = damaged_tank(
        &mut sim,
        &rules,
        "MTNK",
        "Americans",
        (16, 20),
        MissionType::Enter,
    );
    sim.substrate
        .entities
        .get_mut(depot)
        .unwrap()
        .seldom
        .radio_contacts
        .set_slot(0, occupant);
    sim.substrate
        .entities
        .get_mut(occupant)
        .unwrap()
        .seldom
        .radio_contacts
        .set_slot(0, depot);
    let before_rng = sim.scenario_rng.logical_state();
    let delay = mission_repair(&mut sim, waiting, &rules);
    assert_eq!(
        sim.substrate
            .entities
            .get(waiting)
            .unwrap()
            .mission
            .current()
            .known(),
        Some(MissionType::Repair)
    );
    assert_eq!(
        delay,
        rules.mission_control.rate_frames(MissionType::Repair)
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(waiting)
            .unwrap()
            .mission
            .queued()
            .known(),
        None
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(depot)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        Some(occupant)
    );
    assert_eq!(sim.scenario_rng.logical_state(), before_rng);
}

fn queued(sim: &Simulation, id: u64) -> MissionId {
    sim.substrate.entities.get(id).unwrap().mission.queued()
}

fn heads_for(sim: &Simulation, id: u64, station: u64) -> bool {
    let unit = sim.substrate.entities.get(id).unwrap();
    unit.navigation.nav_com() == Some(NavTargetRef::object(station))
        || unit.pending_entry() == Some(station)
        || unit.seldom.radio_contacts.slot(0) == Some(station)
}

#[test]
fn the_station_reach_is_twenty_cell_diagonals() {
    // ftol(Sqrt_Approx(131072) * 20): 20 * 362.04 leptons.
    assert_eq!(unit_repair_reach(), 7240);
}

/// The gates of `0x0073671F..0x0073679A`: the 16-frame cadence, a computer
/// House, Guard or AreaGuard with nothing queued, damage, no ArchiveTarget
/// unless on AreaGuard, and no `Harvester=`.
#[test]
fn only_a_damaged_idle_computer_vehicle_seeks_repair() {
    let Some((mut sim, rules, _)) = scene() else {
        return;
    };
    let _depot = spawn(&mut sim, &rules, "GADEPT", "Russians", 24, 20);
    let _player_depot = spawn(&mut sim, &rules, "GADEPT", "Americans", 24, 30);
    let enter = MissionId::from_known(MissionType::Enter);

    let off_cadence = damaged_tank(
        &mut sim,
        &rules,
        "HTNK",
        "Russians",
        (14, 14),
        MissionType::Guard,
    );
    sim.session.set_binary_frame_for_test(161);
    seek(&mut sim, &rules, off_cadence);
    assert_eq!(queued(&sim, off_cadence), MissionId::NONE);
    sim.session.set_binary_frame_for_test(176);
    seek(&mut sim, &rules, off_cadence);
    assert_eq!(queued(&sim, off_cadence), enter);

    let human = damaged_tank(
        &mut sim,
        &rules,
        "MTNK",
        "Americans",
        (14, 30),
        MissionType::Guard,
    );
    seek(&mut sim, &rules, human);
    assert_eq!(queued(&sim, human), MissionId::NONE);

    let whole = damaged_tank(
        &mut sim,
        &rules,
        "HTNK",
        "Russians",
        (14, 16),
        MissionType::Guard,
    );
    let strength = rules.object("HTNK").unwrap().strength;
    sim.substrate
        .entities
        .get_mut(whole)
        .unwrap()
        .health
        .set_for_test(strength);
    seek(&mut sim, &rules, whole);
    assert_eq!(queued(&sim, whole), MissionId::NONE);

    let hunting = damaged_tank(
        &mut sim,
        &rules,
        "HTNK",
        "Russians",
        (14, 18),
        MissionType::Hunt,
    );
    seek(&mut sim, &rules, hunting);
    assert_eq!(queued(&sim, hunting), MissionId::NONE);

    let posted = damaged_tank(
        &mut sim,
        &rules,
        "HTNK",
        "Russians",
        (14, 22),
        MissionType::Guard,
    );
    let post = Some(TargetKind::Cell(3, 3));
    sim.substrate
        .entities
        .get_mut(posted)
        .unwrap()
        .set_archive_target(post);
    seek(&mut sim, &rules, posted);
    assert_eq!(queued(&sim, posted), MissionId::NONE);

    // Something already queued bars it.
    let busy = damaged_tank(
        &mut sim,
        &rules,
        "HTNK",
        "Russians",
        (14, 28),
        MissionType::Guard,
    );
    let move_ = MissionId::from_known(MissionType::Move);
    let now = sim.session.binary_frame();
    let _ = mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        busy,
        move_,
        0,
        now,
        &LiveReadyInputProvider { rules: &rules },
    );
    seek(&mut sim, &rules, busy);
    assert_eq!(queued(&sim, busy), move_);

    let miner = damaged_tank(
        &mut sim,
        &rules,
        "HARV",
        "Russians",
        (14, 26),
        MissionType::Guard,
    );
    seek(&mut sim, &rules, miner);
    assert_eq!(queued(&sim, miner), MissionId::NONE);
}

/// On AreaGuard an ArchiveTarget does not bar the seek, and the seek keeps
/// it: only a missing one becomes the vehicle's own Cell (`0x007367B7`).
#[test]
fn an_area_guard_keeps_its_post_when_it_seeks_repair() {
    let Some((mut sim, rules, _)) = scene() else {
        return;
    };
    let depot = spawn(&mut sim, &rules, "GADEPT", "Russians", 24, 20);
    let tank = damaged_tank(
        &mut sim,
        &rules,
        "HTNK",
        "Russians",
        (14, 20),
        MissionType::AreaGuard,
    );
    let post = Some(TargetKind::Cell(3, 3));
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .set_archive_target(post);

    seek(&mut sim, &rules, tank);

    assert_eq!(
        queued(&sim, tank),
        MissionId::from_known(MissionType::Enter)
    );
    assert_eq!(
        sim.substrate.entities.get(tank).unwrap().archive_target(),
        post
    );
    assert!(heads_for(&sim, tank, depot));
}

/// `0x00455DD0` admits any nonzero CAN_LOAD answer: the Naval Yard answers a
/// land tank NEGATORY (`0x0043C3F3`), and being nearer it is the pick. A
/// station beyond the reach is not.
#[test]
fn a_refusing_naval_yard_nearer_than_the_depot_is_the_pick() {
    let Some((mut sim, rules, _)) = scene() else {
        return;
    };
    flood(
        &mut sim,
        &rules,
        ARENA,
        (30..40).flat_map(|y| (4..14).map(move |x| (x, y))),
    );
    let yard = spawn(&mut sim, &rules, "GAYARD", "Russians", 6, 32);
    let depot = spawn(&mut sim, &rules, "GADEPT", "Russians", 30, 20);
    let tank = damaged_tank(
        &mut sim,
        &rules,
        "HTNK",
        "Russians",
        (16, 28),
        MissionType::Guard,
    );
    assert_eq!(
        transmit(
            &mut sim,
            tank,
            yard,
            RadioMessage::CanEnter,
            RadioPayload::default(),
            &rules,
            &mut FrameEffects::default(),
        ),
        RadioResponse::Negatory
    );

    // Ares HouseClass_FindRepairBay (1005CB50, hook 0x455E4C) passes over
    // the yard, of the other Naval kind, and takes the depot.
    let expected = if rules.ares() { depot } else { yard };
    assert_eq!(
        nearest_unit_repair_station(
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            tank,
            &rules
        ),
        Some(expected)
    );

    // Beyond 7240 leptons of both, nothing is chosen.
    let far = damaged_tank(
        &mut sim,
        &rules,
        "HTNK",
        "Russians",
        (46, 46),
        MissionType::Guard,
    );
    let _ = depot;
    assert_eq!(
        nearest_unit_repair_station(
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            far,
            &rules
        ),
        None
    );
}

/// Mission_Repair through the Foot mission dispatch (`MissionClass::AI`):
/// the handler, the idle entry it may leave, then the delay its dispatch
/// timer takes.
fn mission_repair(sim: &mut Simulation, id: u64, rules: &RuleSet) -> i32 {
    crate::sim::world::dispatch_foot_mission(
        sim,
        id,
        rules,
        &mut crate::sim::world::ObjectAiCtx::default(),
    )
    .unwrap();
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .mission
        .dispatch_timer()
        .delay()
}
