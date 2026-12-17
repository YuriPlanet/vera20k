//! *(VERA)* The all-buildings mode (`HouseState::attack_move_buildings`): a
//! player's attack-mover or unit standing on Guard in it takes an enemy
//! building the G24 gate keeps from the player's units, a power plant with no
//! weapon and no `ThreatPosed=`. On a plain move, for a defence building, or
//! with the mode off, the gate holds as in gamemd.
use super::*;
use crate::sim::mission::mega_mission::MegaMission;
use crate::sim::world::Simulation;
use crate::sim::world::greatest_threat_represented;

fn guard_pick(sim: &mut Simulation, rules: &RuleSet, scanner: u64) -> Option<u64> {
    greatest_threat_represented(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.bombs,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        rules,
        None,
        scanner,
        super::super::ScanMission::Guard,
        None,
    )
    .and_then(super::super::TargetKind::object_id)
}

fn set_mode(sim: &mut Simulation, on: bool) {
    let americans = sim.interner.get("Americans").expect("the player's House");
    sim.houses
        .get_mut(&americans)
        .expect("the player's House")
        .set_attack_move_buildings(on);
}

#[test]
fn an_attack_mover_in_the_buildings_mode_takes_an_unarmed_power_plant() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 3, 64);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let tank = sim
        .spawn_object("MTNK", "Americans", 20, 20, 0, rules)
        .expect("tank");
    let plant = sim
        .spawn_object("NAPOWR", "Russians", 23, 20, 0, rules)
        .expect("power plant");
    crate::sim::arena_fixture::discover(&mut sim, plant);
    let frame = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(
            tank,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            frame,
        )
        .expect("guard mission");

    assert_eq!(
        guard_pick(&mut sim, rules, tank),
        None,
        "gamemd's gate holds"
    );
    set_mode(&mut sim, true);
    assert_eq!(
        guard_pick(&mut sim, rules, tank),
        Some(plant),
        "a unit standing on Guard takes it"
    );
    sim.substrate
        .mission_assign_exact(
            tank,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
            frame,
        )
        .expect("move mission");
    assert_eq!(
        guard_pick(&mut sim, rules, tank),
        None,
        "a plain move passes it by"
    );
    *sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .seldom
        .mega_mission = MegaMission::attack_move(Some(super::super::TargetKind::Cell(50, 20)));
    assert_eq!(guard_pick(&mut sim, rules, tank), Some(plant));
    set_mode(&mut sim, false);
    assert_eq!(
        guard_pick(&mut sim, rules, tank),
        None,
        "a plain attack-move leaves the plant"
    );
}

#[test]
fn a_defence_building_keeps_gamemds_gate_in_the_buildings_mode() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 3, 64);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let pillbox = sim
        .spawn_object("GAPILL", "Americans", 20, 20, 0, rules)
        .expect("pillbox");
    let plant = sim
        .spawn_object("NAPOWR", "Russians", 22, 20, 0, rules)
        .expect("power plant");
    crate::sim::arena_fixture::discover(&mut sim, plant);
    set_mode(&mut sim, true);
    assert_eq!(guard_pick(&mut sim, rules, pillbox), None);
}

/// The button's record switches its sender's House, and only that one, as
/// every peer applies it.
#[test]
fn the_attack_move_buildings_record_switches_the_senders_house() {
    use crate::sim::command::CommandEnvelope;

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(""),
        &crate::rules::ini_parser::IniFile::from_str(""),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let me = sim.interner.get("Americans").unwrap();
    let rival = sim.interner.get("Russians").unwrap();
    sim.session.install_current_house(Some(me));
    let issue = |sim: &mut Simulation, on| {
        let record = sim.encode_attack_move_buildings_record(me, on).unwrap();
        let tick = sim.session.tick();
        sim.apply_due_commands(
            &[CommandEnvelope::synchronized(record, tick)],
            &rules,
            tick,
            &mut crate::sim::world::FrameEffects::default(),
        );
    };
    let mode = |sim: &Simulation, house| sim.houses.get(&house).unwrap().attack_move_buildings();
    issue(&mut sim, true);
    assert!(mode(&sim, me));
    assert!(!mode(&sim, rival));
    issue(&mut sim, false);
    assert!(!mode(&sim, me));
}
