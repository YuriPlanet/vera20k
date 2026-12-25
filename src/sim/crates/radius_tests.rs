//! Stock crate recipients on both sides of the three-cell limit.

use crate::rules::powerups::{POWERUP_ARMOR, POWERUP_FIREPOWER};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::world_fire::FireVisit;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, TargetKind};
use crate::sim::crates::{CrateSlot, pickup_crate};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids};

fn collect(sim: &mut Simulation, rules: &RuleSet, tank: u64, reward: usize) {
    let registry = rules.overlay_registry();
    let wood = registry.id_for_name("CRATE").unwrap();
    sim.map
        .overlay_grid
        .as_mut()
        .unwrap()
        .place_overlay(16, 16, wood, reward as u8);
    *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
        start_frame: 0,
        aux: 0,
        duration: 900,
        cell_x: 16,
        cell_y: 16,
    };
    assert!(pickup_crate(
        sim,
        rules,
        registry,
        (16, 16),
        tank,
        &mut FrameEffects::empty()
    ));
    assert!(
        sim.overlay_grid()
            .unwrap()
            .cell(16, 16)
            .overlay_id
            .is_none()
    );
}

fn take_hit(sim: &mut Simulation, rules: &RuleSet, building: u64) -> i32 {
    let before = sim.entities().health(building).unwrap().current();
    let warhead = sim.interner.intern(&rules.bridge_warheads.c4_name);
    let hit = EntityDamageEvent::direct_receiver(
        building,
        120,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: true,
        },
    );
    sim.commit_direct_damage_receiver(
        rules,
        Some(rules.overlay_registry()),
        hit,
        &mut FrameEffects::empty(),
    );
    before - sim.entities().health(building).unwrap().current()
}

fn next_shell_damage(sim: &mut Simulation, rules: &RuleSet, cannon: u64) -> i32 {
    let target = sim
        .spawn_object("MTNK", "Russians", 23, 16, 0, rules)
        .unwrap();
    assert_eq!(sim.building_operational_state(cannon, rules), Some(true));
    // Ballistic aim uses the cannon's retained target as well as the shot order.
    sim.assign_target_represented(
        cannon,
        Some(TargetKind::Entity(target)),
        rules,
        &mut FrameEffects::empty(),
    )
    .unwrap();
    assert_eq!(
        sim.entities().attack_target_of(cannon),
        Some(TargetKind::Entity(target))
    );
    sim.commit_fire_visit(
        FireVisit::Direct {
            id: cannon,
            target: TargetKind::Entity(target),
            weapon_index: 0,
        },
        rules,
        Some(rules.overlay_registry()),
        &mut FrameEffects::empty(),
    );
    sim.projectiles
        .iter()
        .find(|(_, shell)| shell.source_id() == cannon)
        .expect("the Grand Cannon fires")
        .1
        .payload()
        .base_damage
}

#[test]
fn stock_upgrades_measure_building_centers_and_reach_combat() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &battle.rules;
    assert_eq!(rules.crate_rules.radius, 768);
    // The crate is at (16,16). A War Factory at (17,15) is centered
    // exactly three cells east. Its bib adds no height to the foundation.
    // The Cannon at (13,15) is 652 leptons away on level ground.
    for (kind, owner, x, z, inside) in [
        ("GTGCAN", "Americans", 13, 0, true),
        ("GTGCAN", "Americans", 12, 0, false),
        ("GTGCAN", "Americans", 13, 416, false),
        ("GAWEAP", "Americans", 17, 0, false),
        ("GAREFN", "Russians", 18, 0, false),
        ("GACNST", "Russians", 12, 0, true),
        ("GAPILL", "Russians", 14, 0, true),
        ("GAPILL", "Russians", 13, 0, false),
    ] {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 7801);
        intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        sim.session.set_game_mode(ScenarioGameMode::Skirmish);
        let options = sim.session.game_options_mut_for_test();
        options.crates = false;
        options.bases = false;
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        if kind == "GTGCAN" {
            sim.spawn_object("GAPOWR", owner, 4, 24, 0, rules).unwrap();
            sim.assess_power_for_test(rules);
        }
        let building = sim.spawn_object(kind, owner, x, 15, 0, rules).unwrap();
        if z != 0 {
            sim.substrate
                .entities
                .get_mut(building)
                .unwrap()
                .position
                .set_exact_z_leptons_for_test(Some(z));
        }
        let tank = sim
            .spawn_object("MTNK", "Americans", 16, 16, 0, rules)
            .unwrap();

        collect(&mut sim, rules, tank, POWERUP_ARMOR);
        collect(&mut sim, rules, tank, POWERUP_FIREPOWER);
        for (id, upgraded) in [(tank, true), (building, inside)] {
            let recipient = sim.entities().get(id).unwrap();
            let armor = f64::from_bits(recipient.armor_multiplier().bits());
            let firepower = f64::from_bits(recipient.firepower_multiplier().bits());
            assert_eq!(
                (armor, firepower),
                if upgraded { (1.5, 2.0) } else { (1.0, 1.0) },
                "{kind} x={x} z={z} id={id}"
            );
        }
        assert_eq!(
            take_hit(&mut sim, rules, building),
            if inside { 80 } else { 120 },
            "{kind} x={x} z={z}"
        );
        if kind == "GTGCAN" && z == 0 {
            assert_eq!(
                next_shell_damage(&mut sim, rules, building),
                if inside { 300 } else { 150 },
                "x={x}"
            );
        }
    }
}
