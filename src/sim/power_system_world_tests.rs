//! Power system behaviour that runs through runtime owners: House unit counts,
//! the unit power totals, passengers and House lifecycle.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern;
use crate::sim::power_system::*;

fn insert_on_map_building(store: &mut EntityStore, (building, hp): (GameEntity, i32)) {
    let id = store.insert(building);
    finish_on_map_building(store, id, hp);
}

fn insert_on_map_building_with_passenger_role(
    store: &mut EntityStore,
    (building, hp): (GameEntity, i32),
    role: crate::sim::passenger::PassengerRole,
) {
    let id = store.insert_with_passenger_role_for_test(building, role);
    finish_on_map_building(store, id, hp);
}

fn finish_on_map_building(store: &mut EntityStore, id: u64, hp: i32) {
    store.health_mut_for_test(id).unwrap().set_for_test(hp);
    let status = store.status_mut_for_test(id).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
}

fn test_interner() -> intern::StringInterner {
    intern::test_interner()
}

fn building_at(
    id: u64,
    type_ref: &str,
    owner: &str,
    rx: u16,
    ry: u16,
    hp: i32,
) -> (GameEntity, i32) {
    let mut e = GameEntity::test_default_of_category(
        id,
        type_ref,
        owner,
        rx,
        ry,
        EntityCategory::Structure,
    );
    e.set_building_online_for_test(true);
    (e, hp)
}

fn make_building(id: u64, type_ref: &str, owner: &str, hp: i32) -> (GameEntity, i32) {
    let e = GameEntity::test_default_of_category(
        id,
        type_ref,
        owner,
        10,
        10,
        EntityCategory::Structure,
    );
    (e, hp)
}

fn unit_power_enhancer_rules(power_plants: &str, range: f64, max_count: i32) -> RuleSet {
    unit_power_enhancer_rules_with(power_plants, None, range, max_count)
}

fn unit_power_rules(unit_power_drain: bool) -> RuleSet {
    let general = if unit_power_drain {
        "UnitPowerDrain=yes"
    } else {
        ""
    };
    rules_from_ini(&format!(
        "\
[General]
{general}
[InfantryTypes]
0=GI
[VehicleTypes]
0=TANK
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=GAPOWR
[GI]
Power=-5
Strength=100
[TANK]
Power=-20
Strength=100
[PLANE]
Power=30
Strength=100
[GAPOWR]
Power=100
Strength=100
Powered=no
"
    ))
}

/// Build a minimal RuleSet with the given INI text.
fn rules_from_ini(text: &str) -> RuleSet {
    let ini = IniFile::from_str(text);
    RuleSet::from_ini(&ini).expect("test rules")
}

fn unit_power_enhancer_rules_with(
    power_plants: &str,
    affect_types: Option<&str>,
    range: f64,
    max_count: i32,
) -> RuleSet {
    let affect_types = affect_types.map_or_else(String::new, |types| {
        format!("PowerPlantEnhancer.AffectTypes={types}\n")
    });
    rules_from_ini(&format!(
        "\
[General]
UnitPowerDrain=yes
[InfantryTypes]
0=GI
[VehicleTypes]
0=TANK
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=ENH
[GI]
Power=-5
Strength=100
[TANK]
Power=-20
Strength=100
[PLANE]
Power=30
Strength=100
[ENH]
Power=0
Strength=100
Powered=no
PowerPlantEnhancer.PowerPlants={power_plants}
{affect_types}PowerPlantEnhancer.Amount=0
PowerPlantEnhancer.Factor=2.0
PowerPlantEnhancer.Range={range}
PowerPlantEnhancer.MaxCount={max_count}
"
    ))
}

fn insert_unit(
    entities: &mut EntityStore,
    id: u64,
    type_ref: &str,
    rx: u16,
    ry: u16,
    category: EntityCategory,
) {
    entities.insert(GameEntity::test_default_of_category(
        id, type_ref, "A", rx, ry, category,
    ));
    let status = entities.status_mut_for_test(id).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status
        .lifecycle_mut_for_test()
        .set_cell_marked_for_test(true);
    assert!(entities.is_alive(id));
}

fn house_with_unit_counts() -> HouseState {
    let mut house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
    let tracking = house.tracking_mut_for_test();
    tracking.set_active_for_test(EntityCategory::Infantry, intern::test_intern("GI"), 3);
    tracking.set_active_for_test(EntityCategory::Unit, intern::test_intern("TANK"), 1);
    tracking.set_active_for_test(EntityCategory::Aircraft, intern::test_intern("PLANE"), 2);
    // Structures must not be counted twice: their native Power= stays in
    // the building path.
    tracking.set_active_for_test(EntityCategory::Structure, intern::test_intern("GAPOWR"), 1);
    house
}

#[test]
fn unit_power_sums_present_infantry_vehicles_and_aircraft_by_type() {
    let rules = unit_power_rules(true);
    assert!(rules.phobos(), "UnitPowerDrain is a Phobos key");
    let house = house_with_unit_counts();
    let interner = test_interner();
    assert_eq!(
        unit_power_totals_for_house(&house, &rules, &interner),
        (60, 35),
        "PLANE 30x2 produces, GI -5x3 and TANK -20 drain"
    );
}

#[test]
fn unit_power_stays_off_without_unit_power_drain() {
    let rules = unit_power_rules(false);
    assert!(!rules.phobos());
    let house = house_with_unit_counts();
    let interner = test_interner();
    assert_eq!(
        unit_power_totals_for_house(&house, &rules, &interner),
        (0, 0)
    );
}

#[test]
fn unit_power_enhancer_changes_only_supply_and_replaces_counted_instances() {
    let rules = unit_power_enhancer_rules("PLANE,GI", 0.0, -1);
    let house = house_with_unit_counts();
    let mut entities = EntityStore::new();
    insert_on_map_building(&mut entities, building_at(1, "ENH", "A", 10, 10, 100));
    insert_unit(&mut entities, 2, "PLANE", 10, 10, EntityCategory::Aircraft);
    insert_unit(&mut entities, 3, "PLANE", 10, 10, EntityCategory::Aircraft);
    let interner = test_interner();
    assert_eq!(
        unit_power_totals_for_house(&house, &rules, &interner),
        (60, 35),
        "base PLANE 30x2, GI -5x3 and TANK -20"
    );

    assert_eq!(
        unit_power_totals_for_owner(
            &house,
            intern::test_intern("A"),
            &entities,
            &[1],
            &rules,
            &interner,
        ),
        (120, 35),
        "each live PLANE's supply is doubled; GI drain stays 5x3 and TANK stays 20"
    );
}

#[test]
fn unit_power_enhancer_affect_types_replaces_power_plants() {
    let rules = unit_power_enhancer_rules_with("TANK", Some("PLANE"), 0.0, -1);
    let mut house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
    let tracking = house.tracking_mut_for_test();
    tracking.set_active_for_test(EntityCategory::Unit, intern::test_intern("TANK"), 1);
    tracking.set_active_for_test(EntityCategory::Aircraft, intern::test_intern("PLANE"), 2);
    let mut entities = EntityStore::new();
    insert_on_map_building(&mut entities, building_at(1, "ENH", "A", 10, 10, 100));
    insert_unit(&mut entities, 2, "PLANE", 10, 10, EntityCategory::Aircraft);
    insert_unit(&mut entities, 3, "PLANE", 10, 10, EntityCategory::Aircraft);
    insert_unit(&mut entities, 4, "TANK", 10, 10, EntityCategory::Unit);
    let interner = test_interner();
    assert_eq!(
        unit_power_totals_for_owner(
            &house,
            intern::test_intern("A"),
            &entities,
            &[1],
            &rules,
            &interner,
        ),
        (120, 20),
        "AffectTypes replaces the deprecated PowerPlants names; TANK drain is untouched"
    );
}

#[test]
fn unit_power_enhancer_respects_range_and_max_count() {
    let range_rules = unit_power_enhancer_rules("PLANE", 1.0, -1);
    let mut range_house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
    range_house.tracking_mut_for_test().set_active_for_test(
        EntityCategory::Aircraft,
        intern::test_intern("PLANE"),
        2,
    );
    let mut entities = EntityStore::new();
    insert_on_map_building(&mut entities, building_at(1, "ENH", "A", 10, 10, 100));
    insert_unit(&mut entities, 2, "PLANE", 10, 10, EntityCategory::Aircraft);
    insert_unit(&mut entities, 3, "PLANE", 10, 13, EntityCategory::Aircraft);
    insert_on_map_building(&mut entities, building_at(4, "ENH", "A", 10, 10, 100));
    let interner = test_interner();
    assert_eq!(
        unit_power_totals_for_owner(
            &range_house,
            intern::test_intern("A"),
            &entities,
            &[1],
            &range_rules,
            &interner,
        ),
        (90, 0),
        "only the PLANE inside the one-cell ring is doubled"
    );

    let max_count_rules = unit_power_enhancer_rules("PLANE", 0.0, 1);
    assert_eq!(
        unit_power_totals_for_owner(
            &range_house,
            intern::test_intern("A"),
            &entities,
            &[1, 4],
            &max_count_rules,
            &interner,
        ),
        (120, 0),
        "MaxCount=1 lets one of the two same-type enhancers apply per PLANE"
    );

    let all_enhancers_rules = unit_power_enhancer_rules("PLANE", 0.0, -1);
    assert_eq!(
        unit_power_totals_for_owner(
            &range_house,
            intern::test_intern("A"),
            &entities,
            &[1, 4],
            &all_enhancers_rules,
            &interner,
        ),
        (240, 0),
        "both same-type enhancers apply without MaxCount"
    );

    let building_only_rules = unit_power_enhancer_rules("ENH", 1.0, -1);
    assert!(
        unit_power_requires_recheck(&entities, &[1], &range_rules, &interner,),
        "a positive-range enhancer naming a unit type needs the per-update recheck"
    );
    assert!(!unit_power_requires_recheck(
        &entities,
        &[1],
        &building_only_rules,
        &interner,
    ));
}

#[test]
fn unit_power_enhancer_amount_sums_in_the_unit_paths_i64() {
    let rules = rules_from_ini(
        "\
[General]
UnitPowerDrain=yes
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=ENH1
1=ENH2
[PLANE]
Power=0
Strength=100
[ENH1]
Power=0
Strength=100
Powered=no
PowerPlantEnhancer.AffectTypes=PLANE
PowerPlantEnhancer.Amount=1500000000
[ENH2]
Power=0
Strength=100
Powered=no
PowerPlantEnhancer.AffectTypes=PLANE
PowerPlantEnhancer.Amount=1500000000
",
    );
    let mut house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
    house.tracking_mut_for_test().set_active_for_test(
        EntityCategory::Aircraft,
        intern::test_intern("PLANE"),
        1,
    );
    let mut entities = EntityStore::new();
    insert_on_map_building(&mut entities, building_at(1, "ENH1", "A", 0, 0, 100));
    insert_on_map_building(&mut entities, building_at(2, "ENH2", "A", 0, 0, 100));
    insert_unit(&mut entities, 3, "PLANE", 0, 0, EntityCategory::Aircraft);
    let interner = test_interner();
    assert_eq!(
        unit_power_totals_for_owner(
            &house,
            intern::test_intern("A"),
            &entities,
            &[1, 2],
            &rules,
            &interner,
        ),
        (3_000_000_000, 0),
        "the unit path sums two 1.5e9 Amounts in int64, where the int instantiation would wrap"
    );
}

#[test]
fn unit_power_keeps_the_combined_i64_before_clamping_once() {
    let rules = rules_from_ini(
        "\
[General]
UnitPowerDrain=yes
[AircraftTypes]
0=PLANE
[BuildingTypes]
0=DRAIN
[PLANE]
Power=1000000000
Strength=100
[DRAIN]
Power=-1000000000
Strength=100
Powered=no
",
    );
    let mut house = HouseState::new(intern::test_intern("A"), 0, None, false, 0, 10);
    house.tracking_mut_for_test().set_active_for_test(
        EntityCategory::Aircraft,
        intern::test_intern("PLANE"),
        3,
    );
    let mut entities = EntityStore::new();
    insert_on_map_building(&mut entities, building_at(1, "DRAIN", "A", 0, 0, 100));
    let interner = test_interner();
    assert_eq!(
        unit_power_totals_for_house(&house, &rules, &interner),
        (3_000_000_000, 0),
        "the unit subtotal is wider than i32"
    );
    assert_eq!(
        interner
            .object_type(intern::test_intern("DRAIN"), &rules)
            .unwrap()
            .power,
        -1_000_000_000,
        "the test rules retain the full signed drain"
    );
    let mut state = PowerState::default();
    assess_house_power(
        &mut state,
        &entities,
        &[1],
        &rules,
        &interner,
        0,
        false,
        (3_000_000_000, 0),
    );
    assert_eq!(
        (state.total_output(), state.total_drain()),
        (i32::MAX, 1_000_000_000),
        "3e9 unit output and 1e9 building drain each clamp once"
    );
}

#[test]
fn counted_unit_add_and_remove_dirty_house_power_only_when_enabled() {
    use crate::sim::world::{CallFollowUps, begin_house_removed_from_game, house_added_to_game};

    for enabled in [true, false] {
        let rules = unit_power_rules(enabled);
        let owner = intern::test_intern("A");
        let mut houses: crate::sim::houses::Houses =
            [HouseState::new(owner, 0, None, false, 0, 10)]
                .into_iter()
                .collect();
        let mut power_states = PowerStates::default();
        *power_states.house_mut(owner) = PowerState::settled_for_test();
        let mut entities = EntityStore::new();
        entities.insert(GameEntity::test_default(1, "TANK", "A", 0, 0));
        let interner = test_interner();

        house_added_to_game(
            &mut entities,
            &interner,
            &mut houses,
            &mut power_states,
            1,
            &rules,
        );
        assert_eq!(
            power_states[&owner].power_recheck_for_test(),
            enabled,
            "Add_Tracking dirty state with UnitPowerDrain={enabled}"
        );

        *power_states.house_mut(owner) = PowerState::settled_for_test();
        let mut follow_ups = CallFollowUps::default();
        assert!(
            begin_house_removed_from_game(
                &mut entities,
                &mut follow_ups,
                &interner,
                &mut houses,
                &mut power_states,
                1,
                &rules,
            )
            .is_some()
        );
        assert_eq!(
            power_states[&owner].power_recheck_for_test(),
            enabled,
            "Remove_Tracking dirty state with UnitPowerDrain={enabled}"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn original_signed_health_power_corpus_through_owner_recalculation() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/power_health.json",
    ))
    .unwrap();
    assert_eq!(corpus["rows"].as_array().unwrap().len(), 429);
    let mut compared = 0;
    for row in corpus["rows"].as_array().unwrap() {
        let input = &row["input"];
        // These native branches have no equivalent Rust lifecycle producers
        // yet. The native corpus records them but cannot prove them migrated.
        if input["warped"].as_bool().unwrap() || input["overpowered"].as_bool().unwrap() {
            continue;
        }
        let value = |key: &str| input[key].as_i64().unwrap() as i32;
        let rules = rules_from_ini(&format!(
            "[BuildingTypes]\n0=TEST\n1=PRIOR\n2=DRAINMAX\n3=DRAINMIN\n\
             [TEST]\nStrength={}\nPower={}\nExtraPower={}\nUnitAbsorb={}\nInfantryAbsorb={}\n\
             [PRIOR]\nStrength=1\nPower=1\n[DRAINMAX]\nStrength=1\nPower=-2147483647\n\
             [DRAINMIN]\nStrength=1\nPower=-2147483648\n",
            value("strength"),
            value("power"),
            value("extra"),
            input["unit_absorb"].as_bool().unwrap(),
            input["infantry_absorb"].as_bool().unwrap()
        ));
        let mut store = EntityStore::new();
        let (mut building, building_hp) = make_building(1, "TEST", "Owner", value("actual"));
        building.set_building_online_for_test(input["online"].as_bool().unwrap());
        let occupants = value("occupants") as u32;
        let mut cargo = crate::sim::passenger::PassengerCargo::new(occupants, 0.0);
        cargo.set_passengers_for_test((0..occupants).map(|i| 100 + u64::from(i)).collect());
        cargo.set_passenger_sizes_for_test(vec![1.0; occupants as usize]);
        insert_on_map_building_with_passenger_role(
            &mut store,
            (building, building_hp),
            crate::sim::passenger::PassengerRole::transport(cargo),
        );
        // Supply existing aggregate output with a signed-HP Power=1 source.
        insert_on_map_building(
            &mut store,
            make_building(2, "PRIOR", "Owner", value("prior_output")),
        );
        match value("prior_drain") {
            0 => {}
            i32::MAX => {
                insert_on_map_building(&mut store, make_building(3, "DRAINMAX", "Owner", 1));
            }
            i32::MIN => {
                insert_on_map_building(&mut store, make_building(3, "DRAINMIN", "Owner", 1));
            }
            -1 => {
                insert_on_map_building(&mut store, make_building(3, "DRAINMAX", "Owner", 1));
                insert_on_map_building(&mut store, make_building(4, "DRAINMIN", "Owner", 1));
            }
            other => panic!("unrepresented fixture prior drain {other}"),
        }
        let owner = intern::test_intern("Owner");
        let interner = test_interner();
        let mut states = PowerStates::default();
        tick_power_states(&mut states, &mut store, &rules, &interner, 0);
        let state = &states[&owner];
        assert_eq!(
            state.total_output(),
            ares_power_output(
                &rules,
                row["output"]["total_output"].as_i64().unwrap() as i32,
            ),
            "{row}"
        );
        assert_eq!(
            state.total_drain(),
            row["output"]["total_drain"].as_i64().unwrap() as i32,
            "{row}"
        );
        compared += 1;
    }
    assert_eq!(compared, 423);
}

/// A stock total as it is stored when Ares plays: HouseClass_UpdatePower_
/// LocalDrain2 (10024760, hook 0x508D4A) raises a negative one to zero.
fn ares_power_output(rules: &RuleSet, native: i32) -> i32 {
    if rules.ares_form() {
        native.max(0)
    } else {
        native
    }
}
