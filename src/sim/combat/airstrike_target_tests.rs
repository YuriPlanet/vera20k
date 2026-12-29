//! Phobos airstrike target eligibility through the production consumers:
//! `WarheadType::AirstrikeTargets`, `TechnoType::AllowAirstrike`, the
//! `What_Weapon_Should_I_Use` arm at `0x6F3477` and the `CanFire` gate.
//! Source: `src/Ext/Techno/Hooks.Airstrike.cpp`,
//! `src/Ext/Techno/Hooks.Firing.cpp`, `src/Ext/WarheadType/Body.cpp:400`.

use super::TargetKind;
use super::combat_weapon::{
    attacker_facts_with_gattling_stage, get_weapon, techno_target_facts,
    what_weapon_should_i_use,
};
use super::fire_error::FireError;
use super::fire_error_world::FireSubject;
use crate::rules::{ini_parser::IniFile, object_type::ObjectCategory, ruleset::RuleSet};
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

/// A Boris-shaped vehicle: primary `PRIMARY`, secondary `SECONDARY` whose
/// warhead carries the airstrike flag under test.
fn rules_for(airstrike_targets: &str, target_flags: &str, primary_airstrike: bool) -> RuleSet {
    rules_for_with_general("", airstrike_targets, target_flags, primary_airstrike)
}

fn rules_for_with_general(
    general: &str,
    airstrike_targets: &str,
    target_flags: &str,
    primary_airstrike: bool,
) -> RuleSet {
    let airstrike = if primary_airstrike {
        format!("Airstrike=yes\nAirstrikeTargets={airstrike_targets}\n")
    } else {
        String::new()
    };
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "{general}[Clear]\nTrack=100%\nBuildable=yes\n\
         [VehicleTypes]\n0=SCORER\n1=TARGET\n\
         [InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n\
         [SCORER]\nStrength=300\nSpeed=6\nSight=8\n\
         Primary=PRIMARY\nSecondary=SECONDARY\nCanRetaliate=yes\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
         [TARGET]\nStrength=300\nSpeed=6\nSight=8\n{target_flags}\n\
         Primary=PRIMARY\nSecondary=SECONDARY\nCanRetaliate=yes\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
         [PRIMARY]\nDamage=101\nROF=30\nRange=6\nProjectile=SHOT\nWarhead=SWH\nOmniFire=yes\n\
         [SECONDARY]\nDamage=101\nROF=30\nRange=6\nProjectile=SHOT\nWarhead=AWH\nOmniFire=yes\n\
         [SHOT]\nInviso=yes\nAG=yes\nAA=no\n\
         [SWH]\nCellSpread=0\n{airstrike}\
         [AWH]\nCellSpread=0\nAirstrike=yes\nAirstrikeTargets={airstrike_targets}\n"
    )))
    .expect("airstrike rules")
}

fn rules_for_building(
    airstrike_targets: &str,
    target_flags: &str,
    primary_airstrike: bool,
) -> RuleSet {
    let airstrike = if primary_airstrike {
        "Airstrike=yes\n"
    } else {
        ""
    };
    let rules = IniFile::from_str(&format!(
        "[VehicleTypes]\n0=SCORER\n\
         [InfantryTypes]\n[BuildingTypes]\n0=PLAIN\n1=STRANGE\n[AircraftTypes]\n\
         [SCORER]\nStrength=300\nSpeed=6\nSight=8\n\
         Primary=PRIMARY\nSecondary=SECONDARY\nCanRetaliate=yes\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
         [PLAIN]\nStrength=300\n{target_flags}\n\
         [STRANGE]\nStrength=300\nUndeploysInto=SCORER\n\
         [PRIMARY]\nDamage=101\nROF=30\nRange=6\nProjectile=SHOT\nWarhead=SWH\nOmniFire=yes\n\
         [SECONDARY]\nDamage=101\nROF=30\nRange=6\nProjectile=SHOT\nWarhead=AWH\nOmniFire=yes\n\
         [SHOT]\nInviso=yes\nAG=yes\nAA=no\n\
         [SWH]\nCellSpread=0\n{airstrike}AirstrikeTargets={airstrike_targets}\n\
         [AWH]\nCellSpread=0\nAirstrike=yes\nAirstrikeTargets={airstrike_targets}\n"
    ));
    let art = IniFile::from_str("[PLAIN]\nFoundation=1x1\n[STRANGE]\nFoundation=1x1\n");
    RuleSet::from_ini_with_fixed_art_for_test(&rules, &art).expect("airstrike building rules")
}

fn scene(rules: &RuleSet) -> (Simulation, u64, u64) {
    scene_for(rules, "TARGET")
}

fn scene_for(rules: &RuleSet, target_type: &str) -> (Simulation, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let scorer = sim
        .spawn_object("SCORER", "Russians", 10, 10, 0, rules)
        .unwrap();
    let target = if rules.object(target_type).unwrap().category == ObjectCategory::Building {
        let target = sim
            .spawn_object_limbo_at_height(target_type, "Americans", 12, 10, 0, 0, rules)
            .unwrap();
        // FireError treats a limbo target as illegal; the airstrike gate is
        // under test, not the limbo predicate.
        sim.substrate
            .entities
            .status_mut_for_test(target)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        target
    } else {
        sim.spawn_object(target_type, "Americans", 12, 10, 0, rules)
            .unwrap()
    };
    (sim, scorer, target)
}

fn chosen_weapon(rules: &RuleSet, sim: &Simulation, scorer: u64, target: u64) -> i32 {
    chosen_weapon_for(rules, sim, scorer, target, "TARGET")
}

fn chosen_weapon_for(
    rules: &RuleSet,
    sim: &Simulation,
    scorer: u64,
    target: u64,
    target_type: &str,
) -> i32 {
    let actor = sim.substrate.entities.get(scorer).unwrap();
    let object = rules.object("SCORER").unwrap();
    let (target_entity, target_status) = sim.substrate.entities.get_with_status(target).unwrap();
    let facts = techno_target_facts(
        target_entity,
        target_status,
        rules.object(target_type).unwrap(),
        sim.map.resolved_terrain.as_ref(),
        false,
        0,
        rules,
        &sim.interner,
        sim.substrate.entities.emp_remaining(target_entity.stable_id()),
    );
    what_weapon_should_i_use(
        rules,
        object,
        &attacker_facts_with_gattling_stage(
            actor,
            sim.substrate
                .entities
                .mission(actor.stable_id())
                .unwrap_or_default(),
            object,
            sim.substrate.entities.gattling(actor.stable_id()).stage(),
        ),
        Some(&facts),
        |index| {
            get_weapon(
                actor,
                object,
                index,
                &sim.substrate.entities,
                rules,
                &sim.interner,
            )
        },
    )
}

#[test]
fn the_default_target_list_refuses_a_vehicle() {
    // `AirstrikeTargets` unset keeps Phobos' `buildings` default, so the
    // secondary airstrike weapon is not selected against a vehicle.
    let rules = rules_for("", "", false);
    let (sim, scorer, target) = scene(&rules);
    assert_eq!(chosen_weapon(&rules, &sim, scorer, target), 0);
}

#[test]
fn units_in_the_list_select_the_airstrike_weapon() {
    let rules = rules_for("units", "", false);
    assert!(rules.phobos(), "AirstrikeTargets is a Phobos key");
    let (sim, scorer, target) = scene(&rules);
    assert_eq!(chosen_weapon(&rules, &sim, scorer, target), 1);
}

#[test]
fn building_allow_airstrike_follows_can_c4_and_the_explicit_value() {
    let default = rules_for_building("buildings", "", false);
    let plain = default.object("PLAIN").unwrap();
    assert!(plain.can_c4, "CanC4 defaults true for a building");
    assert!(plain.allows_airstrike(true));
    assert!(plain.allows_airstrike_weapon(true));

    let c4_off = rules_for_building("buildings", "CanC4=no", false);
    let plain = c4_off.object("PLAIN").unwrap();
    assert!(!plain.allows_airstrike(true));
    assert!(!plain.allows_airstrike_weapon(true));

    let explicit = rules_for_building("buildings", "CanC4=no\nAllowAirstrike=yes", false);
    let plain = explicit.object("PLAIN").unwrap();
    assert!(plain.allows_airstrike(true));
    assert!(plain.allows_airstrike_weapon(true));

    let denied = rules_for_building("buildings", "CanC4=yes\nAllowAirstrike=no", false);
    let plain = denied.object("PLAIN").unwrap();
    assert!(!plain.allows_airstrike(true));
    assert!(!plain.allows_airstrike_weapon(true));

    let resource = rules_for_building(
        "buildings",
        "CanC4=yes\nResourceDestination=yes\nResourceGatherer=yes",
        false,
    );
    let plain = resource.object("PLAIN").unwrap();
    assert!(plain.allows_airstrike(true));
    assert!(!plain.allows_airstrike_weapon(true));
}

#[test]
fn strange_buildings_read_the_units_target_bit() {
    let units = rules_for_building("units", "", false);
    let (sim, scorer, target) = scene_for(&units, "STRANGE");
    assert_eq!(
        chosen_weapon_for(&units, &sim, scorer, target, "STRANGE"),
        1,
        "Phobos' IsStrange building uses the units bit"
    );
    let (sim, scorer, target) = scene_for(&units, "PLAIN");
    assert_eq!(
        chosen_weapon_for(&units, &sim, scorer, target, "PLAIN"),
        0,
        "a normal building still reads the buildings bit"
    );

    let buildings = rules_for_building("buildings", "", false);
    let (sim, scorer, target) = scene_for(&buildings, "STRANGE");
    assert_eq!(
        chosen_weapon_for(&buildings, &sim, scorer, target, "STRANGE"),
        0
    );
    let (sim, scorer, target) = scene_for(&buildings, "PLAIN");
    assert_eq!(
        chosen_weapon_for(&buildings, &sim, scorer, target, "PLAIN"),
        1
    );
}

#[test]
fn the_can_fire_gate_uses_the_same_strange_building_answer() {
    let units = rules_for_building("units", "", true);
    let (sim, scorer, target) = scene_for(&units, "STRANGE");
    assert_ne!(
        fire_error(&units, &sim, scorer, target, 0),
        FireError::Illegal,
        "a strange building is admitted by the units bit"
    );

    let buildings = rules_for_building("buildings", "", true);
    let (sim, scorer, target) = scene_for(&buildings, "STRANGE");
    assert_eq!(
        fire_error(&buildings, &sim, scorer, target, 0),
        FireError::Illegal,
        "a strange building is not admitted by the buildings bit"
    );
}

#[test]
fn a_general_phobos_no_keeps_the_target_keys_dormant() {
    let rules = rules_for_with_general("[General]\nPhobos=no\n", "units", "", false);
    assert!(!rules.phobos());
    let (sim, scorer, target) = scene(&rules);
    // The vanilla arm selects a secondary airstrike weapon only for a
    // C4-able building, so the vehicle stays on its primary.
    assert_eq!(chosen_weapon(&rules, &sim, scorer, target), 0);
}

#[test]
fn allow_airstrike_no_refuses_a_type_the_list_admits() {
    let rules = rules_for("all", "AllowAirstrike=no", false);
    let (sim, scorer, target) = scene(&rules);
    assert_eq!(chosen_weapon(&rules, &sim, scorer, target), 0);
}

#[test]
fn allow_airstrike_reads_can_c4_for_a_building_and_true_otherwise() {
    let rules = rules_for("all", "", false);
    let target = rules.object("TARGET").unwrap();
    // A vehicle: CanC4 defaults false, yet the non-building default is true.
    assert!(!target.can_c4);
    assert!(target.allows_airstrike(false));
    assert!(target.allows_airstrike_weapon(false));
    let denied = rules_for("all", "AllowAirstrike=no", false);
    let target = denied.object("TARGET").unwrap();
    assert!(!target.allows_airstrike(false));
}

#[test]
fn a_primary_airstrike_warhead_refuses_an_ineligible_target() {
    // Phobos Hooks.Firing: the gate runs whatever the weapon slot, so a
    // primary airstrike warhead cannot fire at a kind its list excludes.
    let rules = rules_for("buildings", "", true);
    let (sim, scorer, target) = scene(&rules);
    assert_eq!(
        fire_error(&rules, &sim, scorer, target, 0),
        FireError::Illegal
    );
}

#[test]
fn a_cell_bit_alone_admits_a_vehicle_but_empty_does_not() {
    let rules = rules_for("land", "", true);
    assert!(rules.phobos(), "land is a parsed AirstrikeTargets value");
    let warhead = rules.warhead("SWH").unwrap();
    assert!(warhead.airstrike);
    assert!(
        warhead
            .airstrike_targets
            .allows(crate::rules::airstrike_targets::AirstrikeKind::Unit),
        "land alone admits a vehicle"
    );
    assert!(rules.object("TARGET").unwrap().allows_airstrike(false));
    let (sim, scorer, target) = scene(&rules);
    assert_ne!(
        fire_error(&rules, &sim, scorer, target, 0),
        FireError::Illegal,
        "land alone falls through to allowed != None"
    );

    let rules = rules_for("empty", "", true);
    let (sim, scorer, target) = scene(&rules);
    assert_eq!(
        fire_error(&rules, &sim, scorer, target, 0),
        FireError::Illegal,
        "empty alone is NoContent, not every Techno"
    );

    let rules = rules_for("land,infantry", "", true);
    let (sim, scorer, target) = scene(&rules);
    assert_eq!(
        fire_error(&rules, &sim, scorer, target, 0),
        FireError::Illegal,
        "a contents bit makes the list read only the target-kind bits"
    );
}

#[test]
fn phobos_off_keeps_the_vanilla_can_fire_answer() {
    let rules = rules_for_with_general("[General]\nPhobos=no\n", "buildings", "", true);
    assert!(!rules.phobos());
    let (sim, scorer, target) = scene(&rules);
    assert_ne!(
        fire_error(&rules, &sim, scorer, target, 0),
        FireError::Illegal,
        "the vanilla CanFire has no AirstrikeTargets gate"
    );
}

fn fire_error(
    rules: &RuleSet,
    sim: &Simulation,
    scorer: u64,
    target: u64,
    weapon_index: i32,
) -> FireError {
    FireSubject {
        occupancy: &sim.substrate.occupancy,
        entities: &sim.substrate.entities,
        spawn_managers: &sim.substrate.spawn_managers,
        bombs: &sim.bombs,
        voxel_anims: &sim.substrate.voxel_anims,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        alliances: &sim.house_alliances,
        active_wave_links: &sim.active_wave_links,
        houses: &sim.houses,
        terrain: sim.map.resolved_terrain.as_ref(),
        overlays: sim.map.overlay_grid.as_ref(),
        power_states: &sim.power_states,
        rules,
        fog: None,
        firer: sim.substrate.entities.get(scorer).unwrap(),
        obj: rules.object("SCORER").unwrap(),
        target: Some(TargetKind::Entity(target)),
        weapon_index,
    }
    .fire_error(false)
}
