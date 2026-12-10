//! Phobos' `TargetZoneScanType` ([`zone_admits`]) in a hunt across water,
//! through the production scan on retail rules and a map that sets the key: a
//! 48-cell rival arena whose columns from 24 on are Water, so a tank on the
//! land and a Destroyer on the water are in different zones.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{RetailBattleRules, retail_battle_rules_with_map_patch};
use crate::sim::combat::ThreatOrder;
use crate::sim::combat::threat_range::{PhobosTargetType, ScanMission};
use crate::sim::world::greatest_threat_represented;
use crate::sim::world::intern_rule_type_ids;

/// Retail rules with a map that gives the Rhino `any` and the Grizzly
/// `inrange`, which turns Phobos on.
fn phobos_rules() -> Option<RetailBattleRules> {
    phobos_rules_with_patch(
        "[HTNK]\nTargetZoneScanType=any\n[MTNK]\nTargetZoneScanType=InRange\n\
         [APOC]\nTargetZoneScanType=nowhere\n",
    )
}

fn phobos_rules_with_patch(patch: &str) -> Option<RetailBattleRules> {
    let rules = retail_battle_rules_with_map_patch(&IniFile::from_str(patch))?;
    assert!(rules.rules.phobos());
    Some(rules)
}

/// Whether a Russian `hunter` on the land at (20, 24) picks the player's
/// Destroyer at (`ship_x`, 24) when it hunts.
fn hunt_takes_ship(rules: &RuleSet, hunter: &str, ship_x: u16) -> bool {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let hunter = sim
        .spawn_object(hunter, "Russians", 20, 24, 64, rules)
        .expect("tank on land");
    let ship = sim
        .spawn_object("DEST", "Americans", ship_x, 24, 64, rules)
        .expect("destroyer on water");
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
        hunter,
        ScanMission::Hunt,
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id)
        == Some(ship)
}

/// `PhobosAttack`'s leader-distance order: with two Destroyers in the water,
/// returns `(target, near destroyer, far destroyer)`.
fn attack_takes_ship(rules: &RuleSet, order: ThreatOrder) -> (Option<u64>, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, rules)
        .expect("tank on land");
    let near = sim
        .spawn_object("DEST", "Americans", 26, 24, 64, rules)
        .expect("near destroyer");
    let far = sim
        .spawn_object("DEST", "Americans", 40, 24, 64, rules)
        .expect("far destroyer");
    let target = greatest_threat_represented(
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
        hunter,
        ScanMission::PhobosAttack {
            target: Some(PhobosTargetType::Anything),
            list: None,
            only_target_house_enemy: None,
            order,
            agent_mode: false,
        },
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    (target, near, far)
}

#[test]
fn phobos_attack_distance_orders_keep_the_nearest_and_farthest() {
    let Some(phobos) = phobos_rules() else {
        return;
    };
    let (nearest, near, far) = attack_takes_ship(&phobos.rules, ThreatOrder::Nearest);
    assert_eq!(nearest, Some(near));
    let (farthest, _, far) = attack_takes_ship(&phobos.rules, ThreatOrder::Farthest);
    assert_eq!(farthest, Some(far));
}

/// `calcThreatMode` 0/1 uses Phobos' own value: a half-health target at the
/// same distance earns a damage bonus that gamemd's `Calculate_Threat_Score`
/// does not have (its health term prefers the healthy target).
#[test]
fn phobos_attack_greatest_prefers_the_damaged_equal_distance_target() {
    let Some(phobos) = phobos_rules() else {
        return;
    };
    let rules = &phobos.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, rules)
        .expect("tank on land");
    let full = sim
        .spawn_object("DEST", "Americans", 24, 20, 64, rules)
        .expect("healthy enemy destroyer");
    let damaged = sim
        .spawn_object("DEST", "Americans", 24, 28, 64, rules)
        .expect("damaged enemy destroyer");
    let strength = sim
        .substrate
        .entities
        .get(damaged)
        .and_then(|entity| sim.interner.object_type(entity.type_ref(), rules))
        .expect("enemy type")
        .strength;
    sim.substrate
        .entities
        .get_mut(damaged)
        .unwrap()
        .health
        .set_for_test(strength / 2);
    let target = greatest_threat_represented(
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
        hunter,
        ScanMission::PhobosAttack {
            target: Some(PhobosTargetType::Anything),
            list: None,
            only_target_house_enemy: None,
            order: ThreatOrder::Greatest,
            agent_mode: false,
        },
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    assert_eq!(target, Some(damaged));
    assert_ne!(target, Some(full));
}

/// Phobos compares its threat value as a C++ `double`. Around half health the
/// health term's derivative is zero, so one more hit point changes the value by
/// less than one while still ordering the two candidates; an integer score
/// truncates both to the same number and keeps the first one scanned.
#[test]
fn phobos_attack_greatest_keeps_a_fractional_threat_difference() {
    let Some(phobos) = phobos_rules() else {
        return;
    };
    let rules = &phobos.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, rules)
        .expect("tank on land");
    let lower = sim
        .spawn_object("DEST", "Americans", 24, 20, 64, rules)
        .expect("first enemy destroyer");
    let higher = sim
        .spawn_object("DEST", "Americans", 24, 28, 64, rules)
        .expect("second enemy destroyer");
    let strength = sim
        .substrate
        .entities
        .get(higher)
        .and_then(|entity| sim.interner.object_type(entity.type_ref(), rules))
        .expect("enemy type")
        .strength;
    for (id, health) in [(lower, strength / 2 + 1), (higher, strength / 2)] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .health
            .set_for_test(health);
    }
    let target = greatest_threat_represented(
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
        hunter,
        ScanMission::PhobosAttack {
            target: Some(PhobosTargetType::Anything),
            list: None,
            only_target_house_enemy: None,
            order: ThreatOrder::Greatest,
            agent_mode: false,
        },
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    assert_eq!(target, Some(higher));
    assert_ne!(target, Some(lower));
}

/// A type with no weapon has no range to reach the shore; VERA models the
/// missing WeaponType as zero range instead of Phobos' null dereference, so
/// the `inrange` scan refuses the cross-zone ship and carries on.
#[test]
fn phobos_inrange_without_a_weapon_refuses_the_cross_zone_ship() {
    let Some(phobos) = phobos_rules_with_patch(
        "[HTNK]\nTargetZoneScanType=any\n[SMCV]\nTargetZoneScanType=InRange\n",
    ) else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&phobos.rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &phobos.rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, &phobos.rules);
    sim.resolve_type_handles(&phobos.rules);
    let hunter = sim
        .spawn_object("SMCV", "Russians", 20, 24, 64, &phobos.rules)
        .expect("unarmed construction vehicle on land");
    let ship = sim
        .spawn_object("DEST", "Americans", 26, 24, 64, &phobos.rules)
        .expect("destroyer on water");
    let target = greatest_threat_represented(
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
        &phobos.rules,
        None,
        hunter,
        ScanMission::PhobosAttack {
            target: Some(PhobosTargetType::Naval),
            list: None,
            only_target_house_enemy: None,
            order: ThreatOrder::Greatest,
            agent_mode: true,
        },
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    assert_eq!(target, None, "an unarmed inrange scanner must not acquire");
    assert_ne!(target, Some(ship));
}

/// `AITargetTypes` action: the list admits only its named types even when a
/// nearer, otherwise legal enemy is outside the list.
#[test]
fn phobos_attack_type_list_filters_candidates() {
    let Some(phobos) =
        phobos_rules_with_patch("[AITargetTypes]\n0=DEST\n[HTNK]\nTargetZoneScanType=any\n")
    else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&phobos.rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &phobos.rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, &phobos.rules);
    sim.resolve_type_handles(&phobos.rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, &phobos.rules)
        .expect("tank on land");
    let nearby_outside_list = sim
        .spawn_object("HTNK", "Americans", 22, 24, 64, &phobos.rules)
        .expect("nearby tank");
    let listed = sim
        .spawn_object("DEST", "Americans", 26, 24, 64, &phobos.rules)
        .expect("listed destroyer");
    let target = greatest_threat_represented(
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
        &phobos.rules,
        None,
        hunter,
        ScanMission::PhobosAttack {
            target: None,
            list: Some(0),
            only_target_house_enemy: None,
            order: ThreatOrder::Nearest,
            agent_mode: false,
        },
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    assert_eq!(target, Some(listed));
    assert_ne!(target, Some(nearby_outside_list));
}

/// Target type 8: an object whose current target belongs to the leader's
/// house is a house threat even when another enemy is nearer.
#[test]
fn phobos_attack_house_threat_follows_the_current_target_owner() {
    let Some(phobos) = phobos_rules() else {
        return;
    };
    let rules = &phobos.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 20, 64, rules)
        .expect("tank on land");
    let nearer = sim
        .spawn_object("GAPOWR", "Americans", 12, 20, 64, rules)
        .expect("nearer structure");
    let threat = sim
        .spawn_object("E1", "Americans", 4, 18, 64, rules)
        .expect("infantry targeting the leader");
    sim.substrate
        .entities
        .get_mut(threat)
        .unwrap()
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(hunter)));
    let target = greatest_threat_represented(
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
        hunter,
        ScanMission::PhobosAttack {
            target: Some(PhobosTargetType::HouseThreats),
            list: None,
            only_target_house_enemy: None,
            order: ThreatOrder::Greatest,
            agent_mode: false,
        },
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    assert_eq!(target, Some(threat));
    assert_ne!(target, Some(nearer));
}

/// `EvaluateObjectWithMask` target types 2/4/15: each action argument keeps
/// its own class and ignores nearer objects of another class.
#[test]
fn phobos_attack_target_types_select_their_own_class() {
    let Some(phobos) = phobos_rules() else {
        return;
    };
    let rules = &phobos.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 20, 64, rules)
        .expect("tank on land");
    let building = sim
        .spawn_object("GAPOWR", "Americans", 22, 20, 64, rules)
        .expect("enemy power plant");
    let infantry = sim
        .spawn_object("E1", "Americans", 21, 21, 64, rules)
        .expect("enemy infantry");
    let ship = sim
        .spawn_object("DEST", "Americans", 26, 24, 64, rules)
        .expect("enemy destroyer");

    let mut pick = |target| {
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
            hunter,
            ScanMission::PhobosAttack {
                target: Some(target),
                list: None,
                only_target_house_enemy: None,
                order: ThreatOrder::Greatest,
                agent_mode: false,
            },
            None,
        )
        .and_then(crate::sim::combat::TargetKind::object_id)
    };
    assert_eq!(pick(PhobosTargetType::Structures), Some(building));
    assert_eq!(pick(PhobosTargetType::Infantry), Some(infantry));
    assert_eq!(pick(PhobosTargetType::Naval), Some(ship));
}

/// `inrange`: the Grizzly's 105mm (`Range=5.75`) reaches a ship two cells off
/// the shore from the land cell nearest it, but not one 16 cells off.
#[test]
fn phobos_inrange_hunts_a_ship_its_gun_reaches_from_the_shore() {
    let Some(phobos) = phobos_rules() else {
        return;
    };
    assert!(hunt_takes_ship(&phobos.rules, "MTNK", 26));
    assert!(!hunt_takes_ship(&phobos.rules, "MTNK", 40));
}

/// `Mission_Attack.cpp` 569–583: a cloaked submarine is skipped only by a
/// leader whose `NavalTargeting=` is `Underwater_Never` (0) or `Naval_None`
/// (6); a naval-capable leader still sees it through a sensor.
#[test]
fn phobos_attack_naval_targeting_skips_a_cloaked_submarine() {
    fn pick(patch: &str) -> Option<Option<u64>> {
        let phobos = phobos_rules_with_patch(patch)?;
        let rules = &phobos.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
        crate::sim::arena_fixture::flood(
            &mut sim,
            rules,
            48,
            (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
        );
        intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        let hunter = sim
            .spawn_object("HTNK", "Russians", 20, 20, 64, rules)
            .expect("tank on land");
        let submarine = sim
            .spawn_object("SUB", "Americans", 26, 24, 64, rules)
            .expect("submarine on water");
        let owner = sim.substrate.entities.get(hunter).unwrap().owner();
        sim.fog = crate::sim::vision::FogState::new(48, 48);
        {
            let entity = sim.substrate.entities.get_mut(submarine).unwrap();
            entity.set_cloak_for_test(Some(Box::new(
                crate::sim::cloak_disguise::CloakRuntime::new(0),
            )));
            entity.cloak_mut_for_test().unwrap().set_state_for_test(2);
        }
        sim.fog.increment_sensor_at(owner, 26, 24);
        Some(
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
                hunter,
                ScanMission::PhobosAttack {
                    target: Some(PhobosTargetType::Naval),
                    list: None,
                    only_target_house_enemy: None,
                    order: ThreatOrder::Greatest,
                    agent_mode: false,
                },
                None,
            )
            .and_then(crate::sim::combat::TargetKind::object_id),
        )
    }

    let base = "[HTNK]\nTargetZoneScanType=any\n";
    let Some(never) = pick(&format!("{base}NavalTargeting=0\n")) else {
        return;
    };
    let Some(none) = pick(&format!("{base}NavalTargeting=6\n")) else {
        return;
    };
    let Some(all) = pick(&format!("{base}NavalTargeting=5\n")) else {
        return;
    };
    assert_eq!(never, None, "Underwater_Never skips the cloaked submarine");
    assert_eq!(none, None, "Naval_None skips the cloaked submarine");
    assert!(
        all.is_some(),
        "Naval_All sees the cloaked submarine through the sensor"
    );
}

/// `AreaThreats` asks the leader's `GetGuardRange(1)`: on Area Guard the
/// `AreaGuardRange=` override is doubled before it measures the candidate.
/// The Rhino has no `GuardRange=` here, so without the override its doubled
/// weapon range (5.75 cells, 11.5 after the doubling, 2944 leptons) stops
/// short of a Destroyer at 12 cells (3072 leptons); `AreaGuardRange=8` doubles
/// to 16 cells and clears it by four, so the assertion does not sit on the
/// boundary the doubled value lands on.
#[test]
fn phobos_area_threats_uses_area_guard_range() {
    use crate::sim::mission::MissionId;

    let Some(phobos) =
        phobos_rules_with_patch("[HTNK]\nTargetZoneScanType=any\nAreaGuardRange=8\n")
    else {
        return;
    };
    let rules = &phobos.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 1, 48);
    crate::sim::arena_fixture::flood(
        &mut sim,
        rules,
        48,
        (0..48).flat_map(|y| (24..48).map(move |x| (x, y))),
    );
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let hunter = sim
        .spawn_object("HTNK", "Russians", 20, 24, 64, rules)
        .expect("tank on land");
    sim.substrate
        .entities
        .get_mut(hunter)
        .expect("hunter")
        .mission
        .set_current_for_test(MissionId::from_known(MissionType::AreaGuard), 0);
    let candidate = sim
        .spawn_object("DEST", "Americans", 32, 24, 64, rules)
        .expect("destroyer on water");
    let picked = greatest_threat_represented(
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
        hunter,
        ScanMission::PhobosAttack {
            target: Some(PhobosTargetType::AreaThreats),
            list: None,
            only_target_house_enemy: None,
            order: ThreatOrder::Nearest,
            agent_mode: false,
        },
        None,
    )
    .and_then(crate::sim::combat::TargetKind::object_id);
    assert_eq!(picked, Some(candidate));
}
