use super::*;
use crate::sim::arena_fixture::{flood, rival_arena_with_size};
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::FrameEffects;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::sim::world::world_commands::encode_megamission_record;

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

/// A stock HARV naturally misses every ore overlay, receives an explicit
/// Repair order and establishes the depot contact while still human-owned.
/// The next caller can exercise `BuildingClass::MissionRepairAndProduce`'s
/// current-owner gate without manufacturing the native useless latch.
fn useless_harvester_contact() -> Option<(Simulation, RuleSet, PathGrid, u64, u64, u64)> {
    let Some((mut sim, rules, grid)) = scene() else {
        return None;
    };
    let americans = sim.interner.get("Americans").unwrap();
    let russians = sim.interner.get("Russians").unwrap();
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_multiplay_passive_for_test(true);
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(10_000);
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(10_000);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(48, 48));
    let targeter = spawn(&mut sim, &rules, "GAPOWR", "Americans", 40, 40);
    spawn(&mut sim, &rules, "NAPOWR", "Russians", 43, 43);
    spawn(&mut sim, &rules, "GAREFN", "Americans", 10, 10);
    let depot = spawn(&mut sim, &rules, "GADEPT", "Americans", 24, 20);
    let harvester = spawn(&mut sim, &rules, "HARV", "Americans", 13, 11);
    let _ = sim.substrate.mission_assign_exact(
        harvester,
        MissionId::from_known(MissionType::Harvest),
        sim.session.binary_frame(),
    );
    let registry = crate::sim::tiberium::test_support::overlay_registry_with_land();
    for _ in 0..500 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&commands, Some(&rules), Some(&grid), Some(registry), 33);
    }
    assert!(
        sim.substrate.entities.get(harvester)?.is_useless(),
        "a real no-ore Harvest miss writes Techno+3D0"
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "useless-harvester-sale", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&saved)
        .expect("production save preserves the common Techno useless latch")
        .sim;
    assert!(
        restored.substrate.entities.get(harvester)?.is_useless(),
        "the serialized Techno+3D0 latch remains set after save/load"
    );
    // Continue the end-to-end service path on the original simulation; this
    // loaded copy is inspected only for serialization of the new field.
    let ap = sim.interner.intern("AP");
    let harvester_strength = rules.object("HARV")?.strength;
    sim.commit_direct_damage_receiver(
        &rules,
        None,
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            harvester,
            harvester_strength / 4,
            0,
            0,
            None,
            ap,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
        &mut FrameEffects::default(),
    );
    assert!(
        !sim.substrate
            .entities
            .health(harvester)?
            .is_full(harvester_strength),
        "the contacted HARV satisfies MissionRepairAndProduce's native damaged gate"
    );
    let command = crate::sim::command::Command::clicked_mission(
        harvester,
        MissionType::Repair,
        TargetKind::Entity(depot),
    );
    let record = encode_megamission_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        americans,
        &command,
    )
    .unwrap();
    let directed = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        sim.session.tick(),
    )
    .expect("Repair event decodes with its depot destination");
    sim.advance_tick(&[directed], Some(&rules), Some(&grid), Some(registry), 33);
    assert_eq!(
        sim.substrate
            .entities
            .get(harvester)?
            .seldom
            .radio_contacts
            .slot(0),
        Some(depot),
        "explicit Repair HELLO establishes the native sale contact"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(depot)?
            .seldom
            .radio_contacts
            .slot(0),
        Some(harvester),
        "the depot owns the reciprocal contact"
    );
    assert_eq!(
        sim.substrate.entities.get(harvester)?.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::object(depot)),
        "the native Repair event installs its depot destination"
    );
    // Do not change ownership while the Unit is still travelling. The
    // building must receive DockNow and enter its real Repair state first;
    // otherwise ChangeOwner sends the Unit to Guard and no RepairTick can
    // reach the native sale gate.
    let mut repair_service_ready = false;
    for _ in 0..800 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&commands, Some(&rules), Some(&grid), Some(registry), 33);
        if sim.substrate.entities.mission(depot).is_some_and(|mission| {
            mission.current().known() == Some(MissionType::Repair) && mission.handler_state() == 1
        }) {
            repair_service_ready = true;
            break;
        }
    }
    assert!(
        repair_service_ready,
        "a real HELLO/Enter/DockNow path reaches the depot's Repair state 1"
    );
    assert!(
        sim.substrate.entities.health(harvester)?.current() < harvester_strength,
        "the dock is ready before the first RepairTick heals the damaged HARV"
    );
    Some((sim, rules, grid, harvester, depot, targeter))
}

/// The same explicit Repair contact is not sold while its current owner is
/// human (`HouseClass::IsControlledByHuman @ 0x0050B730`).
#[test]
#[ignore = "slow; CI runs it"]
fn a_human_owned_useless_harvester_is_not_sold() {
    let Some((mut sim, rules, grid, harvester, _depot, _targeter)) = useless_harvester_contact()
    else {
        return;
    };
    let americans = sim.interner.get("Americans").unwrap();
    let credits_before = sim.houses[&americans].economy().credits();
    let repair_cost =
        crate::sim::production::repair_step_cost(&rules, rules.object("HARV").unwrap());
    let health_before = sim
        .substrate
        .entities
        .health(harvester)
        .unwrap()
        .current();
    let mut first_repair_step = false;

    for _ in 0..8 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if sim
            .substrate
            .entities
            .health(harvester)
            .is_some_and(|health| health.current() > health_before)
        {
            first_repair_step = true;
            break;
        }
        if !sim.substrate.entities.is_object_alive(harvester) {
            break;
        }
    }

    assert!(
        first_repair_step,
        "the depot's first production RepairTick reached the human-owned contact"
    );
    assert!(sim.substrate.entities.is_object_alive(harvester));
    assert_eq!(
        sim.houses[&americans].economy().credits(),
        credits_before - repair_cost,
        "the human repair is billed once and IsControlledByHuman withholds the sale refund"
    );
}

/// `Mission_Harvest` installs the existing ArchiveTarget destination before
/// its ore scan. A subsequent miss therefore reads a live NavCom and clears a
/// stale useless latch at the native post-scan branch.
#[test]
#[ignore = "slow; CI runs it"]
fn an_archive_destination_clears_a_stale_useless_latch_after_a_scan_miss() {
    let Some((mut sim, rules, _grid, harvester, _depot, _targeter)) = useless_harvester_contact()
    else {
        return;
    };
    assert!(sim.substrate.entities.get(harvester).unwrap().is_useless());
    sim.substrate
        .entities
        .get_mut(harvester)
        .unwrap()
        .set_archive_target(Some(TargetKind::Cell(15, 15)));
    let now = sim.session.binary_frame();
    let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules: &rules };
    mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.miners,
        &sim.interner,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        harvester,
        MissionId::from_known(MissionType::Harvest),
        1,
        now,
        &readiness,
    )
    .unwrap();
    assert_eq!(
        sim.substrate
            .entities
            .mission(harvester)
            .unwrap()
            .current()
            .known(),
        Some(MissionType::Harvest),
        "the real mission queue recommences Harvest"
    );
    crate::sim::world::dispatch_foot_mission(
        &mut sim,
        harvester,
        &rules,
        &mut crate::sim::world::ObjectAiCtx {
            overlay_registry: Some(
                crate::sim::tiberium::test_support::overlay_registry_with_land(),
            ),
            ..Default::default()
        },
    )
    .unwrap();
    let entity = sim.substrate.entities.get(harvester).unwrap();
    assert_eq!(
        entity.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::cell(15, 15)),
        "the archive setter installs a destination before the scan miss"
    );
    assert_eq!(entity.archive_target(), None);
    assert!(
        !entity.is_useless(),
        "the post-scan-miss NavCom read clears Techno+3D0"
    );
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
        .health_mut_for_test(tank)
        .unwrap()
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

/// Unit743270 accepts Repair; Unit740EF0 establishes contact and queues Enter
/// without inventing a destination. A destination-bearing Repair event then
/// uses the existing Enter/depot service chain, even for a human-owned tank.
#[test]
fn map_repair_waits_without_nav_and_a_directed_event_completes_service() {
    let Some((mut sim, rules, grid)) = scene() else {
        return;
    };
    // The generic seek arena starts both houses with no money. Depot service
    // charges its existing economy owner; supply ordinary skirmish funds.
    let owner = sim.interner.get("Americans").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(10_000);
    spawn(&mut sim, &rules, "GAPOWR", "Americans", 34, 30);
    // Keep the rival house alive so the ordinary skirmish victory path does
    // not stop the binary-frame clock before the service timers finish.
    spawn(&mut sim, &rules, "NAPOWR", "Russians", 40, 40);
    let depot = spawn(&mut sim, &rules, "GADEPT", "Americans", 24, 20);
    let placements = crate::map::entities::parse_map_entities(
        &crate::rules::ini_parser::IniFile::from_str(
            "[Units]\n0=Americans,MTNK,128,14,20,0,Repair,None,0,-1,0,-1,1,1\n",
        ),
        4,
    );
    assert_eq!(placements[0].mission, Some(MissionType::Repair));
    assert_eq!(sim.spawn_from_map(&placements, Some(&rules)), 1);
    let tank = sim
        .substrate
        .entities
        .values()
        .find(|entity| sim.interner.resolve(entity.type_ref()) == "MTNK")
        .unwrap()
        .stable_id();
    let initial_health = sim.substrate.entities.health(tank).unwrap().current();
    let mut entered = false;
    for _ in 0..64 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        assert!(
            sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33)
                .frame_committed
        );
        entered |= sim
            .substrate
            .entities
            .mission(tank)
            .unwrap()
            .current()
            .known()
            == Some(MissionType::Enter);
    }
    let (unit, unit_core) = sim.substrate.entities.get_with_core(tank).unwrap();
    assert!(entered);
    assert_eq!(unit.seldom.radio_contacts.slot(0), Some(depot));
    assert_eq!(unit.navigation.nav_com(), None);
    assert_eq!((unit.position.rx(), unit.position.ry()), (14, 20));
    assert_eq!(unit_core.health().current(), initial_health);
    let spent_before = sim.houses[&owner].economy().spent_credits();
    // The native MEGAMISSION envelope can supply both Repair and a depot
    // destination. Unlike the map's mission column, it also runs vt+480.
    let directed = crate::sim::command::Command::clicked_mission(
        tank,
        MissionType::Repair,
        TargetKind::Entity(depot),
    );
    let record = encode_megamission_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        owner,
        &directed,
    )
    .unwrap();
    let directed = decode_native_command_record(
        &sim.substrate.entities,
        &sim.session,
        &sim.houses,
        &record,
        sim.session.tick(),
    )
    .expect("native Repair event decodes with its depot destination");
    assert!(
        sim.advance_tick(&[directed], Some(&rules), Some(&grid), None, 33)
            .frame_committed
    );
    entered = sim
        .substrate
        .entities
        .mission(tank)
        .unwrap()
        .current()
        .known()
        == Some(MissionType::Enter);
    for _ in 0..3000 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        assert!(
            sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33)
                .frame_committed
        );
        let (unit, unit_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
        entered |= unit_hot.mission().current().known() == Some(MissionType::Enter);
        if unit_hot.health().current() == rules.object("MTNK").unwrap().strength
            && unit.seldom.radio_contacts.slot(0).is_none()
        {
            assert!(entered, "Repair must hand off to Enter before service");
            assert!(unit_hot.health().current() > initial_health);
            assert!(sim.houses[&owner].economy().spent_credits() > spent_before);
            assert!(
                !sim.substrate
                    .entities
                    .get(depot)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .iter_live()
                    .any(|id| id == tank)
            );
            return;
        }
    }
    let (unit, unit_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
    panic!(
        "Repair did not finish: health={}, mission={:?}, queued={:?}, contact={:?}, cell=({}, {}), nav={:?}, depot_mission={:?}, depot_status={}",
        unit_hot.health().current(),
        unit_hot.mission().current(),
        unit_hot.mission().queued(),
        unit.seldom.radio_contacts.slot(0),
        unit.position.rx(),
        unit.position.ry(),
        unit.navigation.nav_com(),
        sim.substrate.entities.mission(depot).unwrap().current(),
        sim.substrate
            .entities
            .mission(depot)
            .unwrap()
            .handler_state()
    );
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
    let (unit, unit_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
    assert_eq!(
        unit_hot.mission().current().known(),
        Some(MissionType::Repair)
    );
    assert_eq!(
        unit_hot.mission().queued().known(),
        Some(MissionType::Enter)
    );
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
    let (unit, unit_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
    assert_eq!(
        unit_hot.mission().current().known(),
        Some(MissionType::Repair)
    );
    assert_eq!(unit_hot.mission().queued(), MissionId::NONE);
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
            .mission(waiting)
            .unwrap()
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
            .mission(waiting)
            .unwrap()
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
    sim.substrate.entities.mission(id).unwrap().queued()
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
        .health_mut_for_test(whole)
        .unwrap()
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
        &mut sim.substrate.miners,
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
    // Fix Original Gameplay Bugs plays Ares's ROGER half without Ares: the
    // refusing yard is passed over (Ares's type filter is off here).
    let mut fixed = rules.clone();
    fixed.general.fix_original_bugs = true;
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
            &fixed
        ),
        Some(depot)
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
        .mission(id)
        .unwrap()
        .dispatch_timer()
        .delay()
}

#[test]
fn fix_original_bugs_tank_exit_blocks_ra2_depot_enter_only_inside_factory() {
    for (ra2, fix, inside) in [
        (true, false, true),
        (true, true, true),
        (true, true, false),
        (false, true, true),
    ] {
        let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        rules.set_ra2_for_test(ra2);
        let mut sim = rival_arena_with_size(&rules, 2, ARENA);
        intern_rule_type_ids(&mut sim.interner, &rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        rules.general.fix_original_bugs = fix;
        let factory = spawn(&mut sim, &rules, "GAWEAP", "Americans", 12, 12);
        let depot = spawn(&mut sim, &rules, "GADEPT", "Americans", 22, 10);
        let y = if inside { 12 } else { 18 };
        let tank = sim.with_object_placement_scope(|sim| {
            spawn(sim, &rules, "MTNK", "Americans", 14, y)
        });
        if inside {
            sim.mark_war_factory_spawn_contact_for_test(&rules, factory, tank);
        }
        let enter = crate::sim::command::Command::clicked_mission(
            tank,
            MissionType::Enter,
            TargetKind::Entity(depot),
        );
        assert_eq!(
            sim.apply_command("Americans", &enter, Some(&rules)),
            !(ra2 && fix && inside),
            "ra2={ra2} fix={fix} inside={inside}"
        );
    }
}

#[test]
fn fix_original_bugs_tank_exit_ra2_depot_order_during_production_exit() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::retail_ini_fixture::{art_registry, retail_archive_bytes};
    use crate::sim::command::Command;
    use crate::sim::production::ProductionCategory;
    use crate::sim::world::TickLane;
    use crate::util::ra2_launch;

    let (Some(ini), Some(art)) = (
        retail_archive_bytes("rules.ini"),
        retail_archive_bytes("art.ini"),
    ) else {
        return;
    };
    let ini = IniFile::from_bytes(&ini).unwrap();
    let art = IniFile::from_bytes(&art).unwrap();
    ra2_launch::set_override(true);
    let result = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art);
    ra2_launch::clear_override();
    let mut rules = result.unwrap();
    rules.install_art_data(art_registry(&art));
    assert!(rules.ra2());

    for fix in [false, true] {
        rules.general.fix_original_bugs = fix;
        for interrupt in [false, true] {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 2);
            intern_rule_type_ids(&mut sim.interner, &rules);
            resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
            let owner = sim.interner.intern("Americans");
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .economy_mut()
                .set_credits_for_test(10_000);
            sim.session.set_current_house_for_test(Some(owner));
            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
            );
            sim.session.game_options_mut_for_test().game_speed = 3;
            for (kind, x, y) in [
                ("GACNST", 3, 3),
                ("GAPOWR", 7, 3),
                ("GAPOWR", 10, 3),
                ("GAPOWR", 13, 3),
                ("GAPILE", 3, 8),
                ("GAREFN", 17, 3),
            ] {
                spawn(&mut sim, &rules, kind, "Americans", x, y);
            }
            spawn(&mut sim, &rules, "NACNST", "Russians", 26, 24);
            let factory = spawn(&mut sim, &rules, "GAWEAP", "Americans", 12, 12);
            let depot = spawn(&mut sim, &rules, "GADEPT", "Americans", 22, 10);
            let grid = path_grid_snapshot(&sim.map.path_grid);
            sim.advance_tick(&[], Some(&rules), grid.as_deref(), None, 33);
            let type_id = sim.interner.get("MTNK").unwrap();
            assert!(sim.apply_command(
                "Americans",
                &Command::QueueProduction { type_id },
                Some(&rules)
            ));
            let tank = sim
                .production
                .factories()
                .view(owner, ProductionCategory::Vehicle)
                .and_then(|v| v.object)
                .and_then(|o| o.entity_id)
                .expect("paid Grizzly");
            let advance = |sim: &mut Simulation| {
                let due = take_due_commands(&sim.session, &mut sim.pending_commands);
                let visits = sim.production.factories().strip_visits_for_test(owner);
                let mut effects = FrameEffects::default().with_production_strip(&visits);
                sim.advance_app_frame(&due, &rules, 67, TickLane::Ordinary, &mut effects)
                    .unwrap();
            };
            let pose = |sim: &Simulation| {
                let p = &sim.substrate.entities.get(tank).unwrap().position;
                (
                    p.rx(),
                    p.ry(),
                    p.sub_x().to_num::<i32>(),
                    p.sub_y().to_num::<i32>(),
                )
            };
            assert!(sim.substrate.entities.in_limbo(tank));
            assert!(
                (0..1200).any(|_| {
                    advance(&mut sim);
                    !sim.substrate.entities.in_limbo(tank)
                }),
                "Grizzly never appeared in the factory"
            );
            let bay = (14, 12, 0, 224);
            assert_eq!(pose(&sim), bay);
            assert_eq!(
                sim.substrate
                    .entities
                    .get(tank)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .slot(0),
                Some(factory)
            );
            if interrupt {
                let enter =
                    Command::clicked_mission(tank, MissionType::Enter, TargetKind::Entity(depot));
                sim.apply_command("Americans", &enter, Some(&rules));
            }
            for _ in 0..70 {
                advance(&mut sim);
            }
            let stuck = interrupt && !fix;
            assert_eq!(
                pose(&sim) == bay,
                stuck,
                "factory exit: fix={fix} interrupt={interrupt}"
            );
            assert!(sim.apply_command(
                "Americans",
                &Command::Move {
                    entity_id: tank,
                    target_rx: 6,
                    target_ry: 13
                },
                Some(&rules)
            ));
            for _ in 0..230 {
                advance(&mut sim);
            }
            let expected = if stuck {
                (6, 13, 0, 224)
            } else {
                (6, 13, 128, 128)
            };
            assert_eq!(
                pose(&sim),
                expected,
                "side exit: fix={fix} interrupt={interrupt}"
            );
        }
    }
}

#[test]
fn commander_repair_assignments_exclude_the_native_depot_seek() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::house_state::HouseDifficulty;
    let Some((mut sim, rules, _)) = scene() else {return};
    let owner = sim.interner.get("Russians").unwrap();
    spawn(&mut sim, &rules, "GADEPT", "Russians", 24, 20);
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    assert!(house.commander_controls_units(&rules));
    for (x, mission) in [(14, MissionType::Guard), (16, MissionType::AreaGuard)] {
        let tank = damaged_tank(&mut sim, &rules, "HTNK", "Russians", (x,14), mission);
        seek(&mut sim, &rules, tank);
        assert_eq!(queued(&sim,tank),MissionId::NONE);
        assert!(sim.substrate.entities.get(tank).unwrap().navigation.nav_com().is_none());
    }
}
