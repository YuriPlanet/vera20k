//! Type-select admission for structures.
//!
//! Retail's ID match (`0x00732C30`) admits a building only when its type has
//! `UndeploysInto=` (`0x00732C61..0x00732C83`). Phobos
//! `[General] BuildingTypeSelectable`, live only with Ares, admits every
//! building that passes its TechnoClass checks. These tests drive the tap that
//! reads that gate, not the gate alone.
use crate::app::input::entity_pick::compute_type_select_tap;
use crate::app::types::TypeSelectOutcome;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::BuildingTypeSelectAdmission;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

/// One ordinary building (`GAPOWR`, no `UndeploysInto`) and one construction
/// yard that undeploys into its vehicle form.
fn rules(general: &str) -> RuleSet {
    rules_with_gapowr(general, "")
}

fn rules_with_gapowr(general: &str, gapowr_extra: &str) -> RuleSet {
    let ini = format!(
        "[General]\n{general}\
         [BuildingTypes]\n0=GAPOWR\n1=GACNST\n\
         [VehicleTypes]\n0=AMCV\n\
         [GAPOWR]\nStrength=750\n{gapowr_extra}\
         [GACNST]\nStrength=1000\nUndeploysInto=AMCV\n\
         [AMCV]\nStrength=200\n"
    );
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

fn structure(
    id: u64,
    owner: InternedId,
    type_ref: InternedId,
) -> (GameEntity, crate::sim::entity_store::HotRow) {
    let (entity, mut hot) = GameEntity::new_at_frame_for_test(
        id,
        10 + id as u16,
        10,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Structure,
        0,
        5,
        false,
        0,
    );
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    (entity, hot)
}

fn vehicle(
    id: u64,
    owner: InternedId,
    type_ref: InternedId,
) -> (GameEntity, crate::sim::entity_store::HotRow) {
    let (entity, mut hot) = GameEntity::new_at_frame_for_test(
        id,
        10 + id as u16,
        10,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Unit,
        0,
        5,
        false,
        0,
    );
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    (entity, hot)
}

/// `(sim, order)`, with entity 1 selected and entity 2 of the same type.
fn two_buildings(type_id: &str) -> (Simulation, Vec<u64>) {
    let mut sim = Simulation::new();
    let owner = sim.intern("me");
    let ty = sim.intern(type_id);
    for id in [1u64, 2] {
        let (entity, hot) = structure(id, owner, ty);
        sim.entities_mut_for_test()
            .insert_with_hot_for_test(entity, hot);
    }
    (sim, vec![1, 2])
}

/// Run the tap the way a second press of T does with the map scope already
/// chosen, so the result is the ID match alone.
fn tap(
    entities: &EntityStore,
    order: &[u64],
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> Vec<u64> {
    let result = compute_type_select_tap(
        entities,
        order,
        order,
        &[1],
        None,
        Some("me"),
        Some(rules),
        Some(interner),
        false,
        true,
    );
    assert_eq!(result.outcome, TypeSelectOutcome::Map);
    result.mutation.select
}

#[test]
fn a_plain_building_is_not_a_type_select_seed_without_the_switch() {
    let (sim, order) = two_buildings("GAPOWR");
    let rules = rules("");
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::Refused
    );
    assert!(
        tap(sim.entities(), &order, &rules, sim.interner()).is_empty(),
        "the retail gate admits no plain building"
    );
}

#[test]
fn a_considered_vehicle_is_a_type_select_seed() {
    let (sim, order) = two_buildings("GAPOWR");
    let rules = rules_with_gapowr("Phobos=yes\n", "ConsideredVehicle=yes\n");
    assert!(
        rules
            .object("GAPOWR")
            .is_some_and(|object| object.is_1x1_with_undeploy()),
        "ConsideredVehicle=yes replaces the stock CanBeSelectedNow answer"
    );
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::CanBeSelectedNow
    );
    assert_eq!(
        tap(sim.entities(), &order, &rules, sim.interner()),
        vec![1, 2]
    );
}

#[test]
fn an_undeploysinto_building_stays_admissible() {
    let (sim, order) = two_buildings("GACNST");
    let rules = rules("");
    assert_eq!(
        rules.building_type_select_admission("GACNST"),
        BuildingTypeSelectAdmission::Unconditional
    );
    assert_eq!(
        tap(sim.entities(), &order, &rules, sim.interner()),
        vec![1, 2]
    );
}

/// RA2's ID match (game.exe `0x006F7610`) compares IDs only, with no
/// CanBeSelectedNow or `UndeploysInto=` arm (YR `0x00732C57..0x00732C83`), so
/// a plain power plant is type-selected without Ares or Phobos. YR keeps the
/// `UndeploysInto=` gate.
#[test]
fn ra2_admits_a_plain_building_without_the_phobos_switch() {
    let (sim, order) = two_buildings("GAPOWR");
    let mut rules = rules("");
    assert!(!rules.ra2(), "a new rule set starts in YR mode");
    assert!(!rules.phobos());
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::Refused
    );
    assert!(
        tap(sim.entities(), &order, &rules, sim.interner()).is_empty(),
        "YR keeps the native UndeploysInto gate"
    );

    rules.set_ra2_for_test(true);
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::Unconditional
    );
    assert_eq!(
        tap(sim.entities(), &order, &rules, sim.interner()),
        vec![1, 2],
        "RA2 type-selects every building of the listed type"
    );
}

/// RA2's first press keeps to the screen and the next widens to the map,
/// buildings included: game.exe's screen pass (`0x006F749E..0x006F751D`)
/// and map pass (`0x006F7569..0x006F758F`) both walk buildings, and its ID
/// match (`0x006F7610`) asks nothing more.
#[test]
fn ra2_type_select_takes_the_screens_buildings_then_the_maps() {
    let mut sim = Simulation::new();
    let owner = sim.intern("me");
    let ty = sim.intern("GAPOWR");
    for id in [1u64, 2, 3] {
        let (entity, hot) = structure(id, owner, ty);
        sim.entities_mut_for_test()
            .insert_with_hot_for_test(entity, hot);
    }
    let mut rules = rules("");
    rules.set_ra2_for_test(true);
    let press = |selection: &[u64]| {
        compute_type_select_tap(
            sim.entities(),
            &[1, 2],
            &[1, 2, 3],
            selection,
            None,
            Some("me"),
            Some(&rules),
            Some(sim.interner()),
            false,
            false,
        )
    };
    let first = press(&[1]);
    assert_eq!(first.outcome, TypeSelectOutcome::Screen);
    assert_eq!(
        first.mutation.select,
        vec![1, 2],
        "the screen's power plants"
    );
    let second = press(&[1, 2]);
    assert_eq!(second.outcome, TypeSelectOutcome::Map);
    assert_eq!(second.mutation.select, vec![1, 2, 3], "then the map's");
}

/// The RA2 path does not depend on either extension being loaded.
#[test]
fn ra2_type_select_does_not_need_ares_or_phobos() {
    let mut rules = rules("Phobos=no\n");
    assert!(!rules.phobos());
    assert!(!rules.ares());
    rules.set_ra2_for_test(true);
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::Unconditional
    );
}

#[test]
fn the_switch_admits_a_plain_building() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (sim, order) = two_buildings("GAPOWR");
    let rules = rules("BuildingTypeSelectable=yes\n");
    assert!(
        rules.phobos(),
        "reading the key as a Phobos key turns Phobos on"
    );
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::CanBeSelectedNow
    );
    assert_eq!(
        tap(sim.entities(), &order, &rules, sim.interner()),
        vec![1, 2]
    );
}

#[test]
fn the_switch_stays_off_without_ares() {
    let (sim, order) = two_buildings("GAPOWR");
    let rules = rules("BuildingTypeSelectable=yes\n");
    assert!(rules.phobos(), "the Phobos key alone is enough to load it");
    assert!(!rules.ares(), "no Ares key or ares.mix is present");
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::Refused
    );
    assert!(
        tap(sim.entities(), &order, &rules, sim.interner()).is_empty(),
        "Phobos' hook returns before Ares loads"
    );
}

#[test]
fn the_phobos_master_switch_can_keep_the_building_switch_off() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("Phobos=no\nBuildingTypeSelectable=yes\n");
    assert!(!rules.phobos(), "[General] Phobos=no wins over the key");
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::Refused
    );
}

/// Phobos' hook only makes the `0x00465D40` type query answer true; the
/// building must still pass `CanBeSelectedNow`'s TechnoClass checks
/// (`0x006FC030`). A bunker-linked building is refused there.
#[test]
fn the_switch_still_requires_the_techno_class_checks() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, order) = two_buildings("GAPOWR");
    let rules = rules("BuildingTypeSelectable=yes\n");
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::CanBeSelectedNow
    );
    sim.entities_mut_for_test()
        .bunker_mut_for_test(1)
        .unwrap()
        .set_bunker_occupant_for_test(Some(2));
    assert_eq!(
        tap(sim.entities(), &order, &rules, sim.interner()),
        vec![2],
        "the hooked type query does not bypass the TechnoClass checks"
    );
}

/// Ares `MassSelectable=no` (`0x00459C03`) still overrides the Phobos hook's
/// `0x00465D40` answer.
#[test]
fn ares_mass_selectable_no_overrides_the_phobos_switch() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (sim, order) = two_buildings("GAPOWR");
    let rules = rules_with_gapowr("BuildingTypeSelectable=yes\n", "MassSelectable=no\n");
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::Refused
    );
    assert!(
        tap(sim.entities(), &order, &rules, sim.interner()).is_empty(),
        "Ares MassSelectable=no overrides the Phobos type query"
    );
}

/// `ConsideredVehicle=yes` also reaches `CanBeSelectedNow` through the
/// `0x00465D40` type query, so it still needs the TechnoClass checks.
#[test]
fn a_considered_vehicle_still_requires_the_techno_class_checks() {
    let (mut sim, order) = two_buildings("GAPOWR");
    let rules = rules_with_gapowr("Phobos=yes\n", "ConsideredVehicle=yes\n");
    assert_eq!(
        rules.building_type_select_admission("GAPOWR"),
        BuildingTypeSelectAdmission::CanBeSelectedNow
    );
    sim.entities_mut_for_test()
        .bunker_mut_for_test(1)
        .unwrap()
        .set_bunker_occupant_for_test(Some(2));
    assert_eq!(tap(sim.entities(), &order, &rules, sim.interner()), vec![2]);
}

/// The YR ID match's independent `UndeploysInto=` arm bypasses
/// `CanBeSelectedNow`, including its TechnoClass checks.
#[test]
fn an_undeploysinto_building_bypasses_the_techno_class_checks() {
    let (mut sim, order) = two_buildings("GACNST");
    let rules = rules("");
    assert_eq!(
        rules.building_type_select_admission("GACNST"),
        BuildingTypeSelectAdmission::Unconditional
    );
    sim.entities_mut_for_test()
        .bunker_mut_for_test(1)
        .unwrap()
        .set_bunker_occupant_for_test(Some(2));
    assert_eq!(
        tap(sim.entities(), &order, &rules, sim.interner()),
        vec![1, 2]
    );
}

/// NPatch (NPExt bug-fix changelog item 45, issue #2980): the native seed set
/// grows the `DeploysInto`/`UndeploysInto` counterpart type
/// (`TypeSelect__BuildSeedTypeIDs @ 0x00732D10`, Type+0x404/+0x408), so T
/// gathers the MCV and the Construction Yard together. Under npatch the seed
/// set stays the selected types alone, and neither side reaches for the other.
#[test]
fn npatch_type_select_keeps_the_mcv_and_the_yard_apart() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=GACNST\n[VehicleTypes]\n0=AMCV\n\
         [GACNST]\nStrength=1000\nUndeploysInto=AMCV\n\
         [AMCV]\nStrength=200\nDeploysInto=GACNST\n\
         [General]\nVehicleParachute=VEHCHUTE\n",
    ))
    .expect("rules read");
    assert!(rules.npatch(), "the fixture key turns NPatch on");
    rules.set_npatch_for_test(true);
    assert_eq!(
        rules.building_type_select_admission("GACNST"),
        BuildingTypeSelectAdmission::Unconditional
    );
    let mut sim = Simulation::new();
    let owner = sim.intern("me");
    let mcv_type = sim.intern("AMCV");
    let yard_type = sim.intern("GACNST");
    let (mcv, mcv_hot) = vehicle(1, owner, mcv_type);
    sim.entities_mut_for_test()
        .insert_with_hot_for_test(mcv, mcv_hot);
    let (yard, yard_hot) = structure(2, owner, yard_type);
    sim.entities_mut_for_test()
        .insert_with_hot_for_test(yard, yard_hot);
    let order = vec![1u64, 2];

    // T with the MCV selected gathers MCVs, not the yard it deploys into.
    let result = compute_type_select_tap(
        sim.entities(),
        &order,
        &order,
        &[1],
        None,
        Some("me"),
        Some(&rules),
        Some(sim.interner()),
        false,
        true,
    );
    assert_eq!(result.outcome, TypeSelectOutcome::Map);
    assert_eq!(
        result.mutation.select,
        vec![1],
        "the yard the MCV deploys into stays out of the T group"
    );

    // T with the yard selected gathers yards, not the MCV it undeploys into.
    let result = compute_type_select_tap(
        sim.entities(),
        &order,
        &order,
        &[2],
        None,
        Some("me"),
        Some(&rules),
        Some(sim.interner()),
        false,
        true,
    );
    assert_eq!(result.outcome, TypeSelectOutcome::Map);
    assert_eq!(
        result.mutation.select,
        vec![2],
        "the MCV the yard undeploys into stays out of the T group"
    );
}
