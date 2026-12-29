//! Stock blocking-wall history and explicit Cell-collection boundary controls.

use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::NavTargetRef;
use crate::sim::mission::MissionType;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_map_services::set_input_delay_ticks;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;

/// Drive4B3BE9 suspends the Move to attack an uncrushable wall. The bullet's
/// AreaDamage4896BA restores it through Foot4D8F99 before returning, after
/// the firer's Process has already run in that frame.
#[test]
fn retail_blocking_wall_restores_the_move_in_the_detonation_frame() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &retail.processed_rules,
        Some(&retail.fixed_art),
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 43);
    set_input_delay_ticks(&mut sim.input_delay_ticks, 0);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let wall = registry.id_for_name("GAWALL").unwrap();
    assert!(!registry.flags(wall).unwrap().crushable);
    // A complete enemy wall line makes shooting the wall the admitted route;
    // there is no cheaper gap for the native A* class-5 cost to choose.
    for y in 0..32 {
        assert!(
            sim.spawn_object_with_overlay_registry(
                "GAWALL", "Russians", 16, y, 0, rules, &registry,
            )
            .is_some()
        );
    }
    let tank = sim
        .spawn_object_with_overlay_registry("MTNK", "Americans", 12, 16, 64, rules, &registry)
        .unwrap();
    let owner = sim.substrate.entities.get(tank).unwrap().owner();
    let goal = NavTargetRef::cell(20, 16);
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: tank,
            target_rx: 20,
            target_ry: 16,
        },
    ));
    let mut blocker = None;
    for _ in 0..3600 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        sim.advance_tick(&commands, Some(rules), Some(&grid), Some(&registry), 33);
        let (actor, actor_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
        if blocker.is_none()
            && actor_hot.mission().current().known() == Some(MissionType::Attack)
            && actor_hot.mission().suspended().known() == Some(MissionType::Move)
            && let Some(TargetKind::Cell(x, y)) = actor_hot.attack_target().target()
        {
            assert_eq!(x, 16);
            assert_eq!(actor.navigation.suspended_nav_com(), Some(goal));
            assert_eq!(
                sim.map.overlay_grid.as_ref().unwrap().cell(x, y).overlay_id,
                Some(wall)
            );
            blocker = Some((x, y));
        }
        if let Some((x, y)) = blocker
            && sim
                .map
                .overlay_grid
                .as_ref()
                .unwrap()
                .cell(x, y)
                .overlay_id
                .is_none()
        {
            assert_eq!(
                actor_hot.mission().current().known(),
                Some(MissionType::Move)
            );
            assert_eq!(actor.navigation.nav_com(), Some(goal));
            assert!(
                !actor.navigation.pending_destination_setter(),
                "Foot Restore pays the class setter inside AreaDamage, before the next Process"
            );
            return;
        }
    }
    let (actor, actor_hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
    panic!(
        "ordinary Move must breach the real concrete wall: blocker={blocker:?}, position={:?}, mission={:?}, nav={:?}, target={:?}",
        actor.position,
        actor_hot.mission().current(),
        actor.navigation.nav_com(),
        actor_hot.attack_target().target()
    );
}

/// AreaDamage489614 admits the original overlay before ReduceTiberium;
/// 4896B2 still detaches when that non-wall overlay becomes empty.
/// The scene enables ChainReaction through the production overlay reader;
/// stock TIB01 leaves this gate disabled. Units and warhead remain stock.
#[test]
fn ore_removal_runs_the_outer_sweep_but_an_empty_cell_does_not() {
    use crate::rules::cncnet_client::CncnetClient;
    ore_removal_sweeps_with(None, true);
    ore_removal_sweeps_with(Some(CncnetClient::V9_5_3), true);
    // The 9.5.4 client jumps from 4896B2 to 4896BF.
    ore_removal_sweeps_with(Some(CncnetClient::V9_5_4), false);
}

fn ore_removal_sweeps_with(
    client: Option<crate::rules::cncnet_client::CncnetClient>,
    sweeps: bool,
) {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    rules.set_recording_for_test(client.map(crate::rules::recording_rules::RecordingRules::new));
    let rules = &rules;
    let mut overlay_ini = retail.processed_rules.as_ref().clone();
    overlay_ini.merge(&crate::rules::ini_parser::IniFile::from_str(
        "[TIB01]\nChainReaction=yes\n",
    ));
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &overlay_ini,
        Some(&retail.fixed_art),
    );
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 43);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    let ore = registry.id_for_name("TIB01").unwrap();
    let flags = registry.flags(ore).unwrap();
    assert!(flags.tiberium && flags.chain_reaction && !flags.wall);
    let warhead = rules.warhead("HE").unwrap();
    assert!(warhead.tiberium);
    let tank = sim
        .spawn_object_with_overlay_registry("MTNK", "Americans", 12, 16, 64, rules, &registry)
        .unwrap();
    let target = Some(TargetKind::Cell(16, 16));
    let mut effects = crate::sim::world::FrameEffects::default();
    let he = sim.interner.intern("HE");
    sim.map
        .overlay_grid
        .as_mut()
        .unwrap()
        .place_overlay(16, 16, ore, 0);
    sim.assign_target_represented(tank, target, rules, &mut effects)
        .unwrap();
    let removed = crate::sim::combat::world_receiver::collect_area(
        &mut sim,
        rules,
        Some(&registry),
        (16, 16),
        10,
        warhead,
        true,
        (crate::sim::combat::RAD_NO_ATTACKER, None, he),
        None,
        0,
        &mut effects,
    );
    assert_eq!(
        sim.map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(16, 16)
            .overlay_id,
        None
    );
    let swept: Vec<u64> = removed
        .cell_target_detaches
        .iter()
        .map(|detach| detach.listener_id)
        .collect();
    assert_eq!(swept, if sweeps { vec![tank] } else { vec![] });
    assert_eq!(
        sim.substrate.entities.attack_target_of(tank),
        target.filter(|_| !sweeps)
    );

    sim.assign_target_represented(tank, target, rules, &mut effects)
        .unwrap();
    let empty = crate::sim::combat::world_receiver::collect_area(
        &mut sim,
        rules,
        Some(&registry),
        (16, 16),
        10,
        warhead,
        true,
        (crate::sim::combat::RAD_NO_ATTACKER, None, he),
        None,
        0,
        &mut effects,
    );
    assert!(empty.cell_target_detaches.is_empty());
    assert_eq!(sim.substrate.entities.attack_target_of(tank), target);
}

/// AreaDamage sweeps only its spread cells (`0x004896B2..0x004896BA`). A
/// damaged GAWALL beside the one a blast destroys is left isolated and removed
/// by `PostDestructionWallCleanup` (`0x004808A2`) with no sweep, so a tank
/// force-firing it keeps its Cell target; Fix Original Gameplay Bugs sweeps it
/// (Phobos `0x4808A9`). The struck wall keeps its one native sweep, and the
/// surviving neighbour keeps its attacker.
#[test]
fn cleanup_removed_wall_keeps_its_attacker_on_the_ground_natively() {
    cleanup_removed_wall_detaches_its_attacker_with(false, None);
}

#[test]
fn fix_original_bugs_detaches_the_attacker_of_a_cleanup_removed_wall() {
    cleanup_removed_wall_detaches_its_attacker_with(true, None);
}

/// The 9.5.4 client does it as each wall goes, the 9.5.3 client not at all.
#[test]
fn a_recordings_client_decides_about_the_attacker_of_a_cleanup_removed_wall() {
    use crate::rules::cncnet_client::CncnetClient;
    cleanup_removed_wall_detaches_its_attacker_with(false, Some(CncnetClient::V9_5_3));
    cleanup_removed_wall_detaches_its_attacker_with(true, Some(CncnetClient::V9_5_4));
}

fn cleanup_removed_wall_detaches_its_attacker_with(
    fix: bool,
    client: Option<crate::rules::cncnet_client::CncnetClient>,
) {
    use crate::sim::overlay_grid::WallMutationKind;
    // GAWALL is overlay index 2, the isolated-removal row of
    // `PostDestructionWallCleanup` at damage byte 0x20.
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=WH\n\
         [OverlayTypes]\n0=GASAND\n1=CYCL\n2=GAWALL\n\
         [WH]\nCellSpread=0\nWall=yes\nWallAbsoluteDestroyer=yes\n\
         [MTNK]\nStrength=300\n\
         [GAWALL]\nWall=yes\nArmor=concrete\nStrength=400\nDamageLevels=3\n",
    );
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("wall rules");
    rules.general.fix_original_bugs = fix && client.is_none();
    if let Some(client) = client {
        rules.set_phobos_for_test(true);
        rules.set_recording_for_test(Some(crate::rules::recording_rules::RecordingRules::new(
            client,
        )));
    }
    assert_eq!(rules.detaches_destroyed_wall_targets(), fix);
    let rules = &rules;
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let wall = registry.id_for_name("GAWALL").unwrap();
    assert_eq!(wall, 0x02);
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 43);
    let mut overlay = crate::sim::overlay_grid::OverlayGrid::new(32, 32);
    overlay.place_overlay(15, 16, wall, 0);
    overlay.place_overlay(16, 16, wall, 0);
    overlay.place_overlay(17, 16, wall, 0x20);
    sim.map.overlay_grid = Some(overlay);
    // One tank force-fires each wall: the struck one, the damaged one the
    // cleanup removes, and the pristine one that stays.
    let mtnk = sim.interner.intern("MTNK");
    for (id, rx) in [(3, 16), (4, 17), (5, 15)] {
        let mut tank =
            crate::sim::game_entity::GameEntity::test_default(id, "MTNK", "Americans", 12, 16);
        tank.set_type_ref_for_test(mtnk);
        sim.substrate.entities.insert(tank);
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.substrate
            .entities
            .attack_target_mut_for_test(id)
            .unwrap()
            .set_for_test(Some(TargetKind::Cell(rx, 16)));
    }
    let warhead = rules.warhead("WH").unwrap().clone();
    let wh = sim.interner.intern("WH");
    let mut effects = crate::sim::world::FrameEffects::default();
    let result = crate::sim::combat::world_receiver::collect_area(
        &mut sim,
        rules,
        Some(&registry),
        (16, 16),
        10,
        &warhead,
        true,
        (crate::sim::combat::RAD_NO_ATTACKER, None, wh),
        None,
        0,
        &mut effects,
    );
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    assert_eq!(
        grid.cell(16, 16).overlay_id,
        None,
        "the blast destroyed its wall"
    );
    assert_eq!(
        grid.cell(17, 16).overlay_id,
        None,
        "cleanup removed the isolated one"
    );
    assert_eq!(
        grid.cell(15, 16).overlay_id,
        Some(wall),
        "the pristine one stays"
    );
    // Each wall is removed once, the struck one directly and the damaged one
    // by the cleanup.
    let removed: Vec<_> = result
        .wall_mutations
        .iter()
        .filter(|m| {
            matches!(
                m.kind,
                WallMutationKind::DirectRemoved | WallMutationKind::CleanupRemoved
            )
        })
        .map(|m| ((m.rx, m.ry), m.kind))
        .collect();
    assert_eq!(
        removed,
        vec![
            ((16, 16), WallMutationKind::DirectRemoved),
            ((17, 16), WallMutationKind::CleanupRemoved),
        ]
    );
    // Each attacker of a removed wall is detached once: the struck wall's by
    // AreaDamage's own sweep, the cleanup's only under the fix.
    let detached: Vec<u64> = result
        .cell_target_detaches
        .iter()
        .map(|detach| detach.listener_id)
        .collect();
    assert_eq!(detached, if fix { vec![3, 4] } else { vec![3] });
    let held = |id| sim.substrate.entities.attack_target(id).unwrap().target();
    assert_eq!(held(3), None);
    assert_eq!(
        held(4),
        (!fix).then_some(TargetKind::Cell(17, 16)),
        "only the fix drops the wall the cleanup removed"
    );
    assert_eq!(held(5), Some(TargetKind::Cell(15, 16)));
}
