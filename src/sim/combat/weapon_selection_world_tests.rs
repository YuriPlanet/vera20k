//! Tests of `vera20k-sim-combat-core`'s weapon selection that run through a
//! runtime `Simulation`: its entity store, terrain objects and map entities.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::*;
use crate::sim::combat::veterancy::RANK_ELITE_U16;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::Simulation;

#[test]
fn installed_upgrade_records_select_per_index_and_follow_removal() {
    let ini = IniFile::from_str(
        "[BuildingTypes]\n0=BASE\n1=UP1\n2=UP2\n\
         [BASE]\nStrength=500\nUpgrades=3\nPrimary=HOST\nElitePrimary=ELITE\nLandTargeting=2\n\
         [UP1]\nStrength=100\nPowersUpBuilding=BASE\nPowersUpToLevel=2\nPrimary=FIRST\nElitePrimary=WRONG\n\
         [UP2]\nStrength=100\nPowersUpBuilding=BASE\nPrimary=SECOND\nSecondary=SECOND\n\
         [HOST]\nWarhead=WH\n[ELITE]\nWarhead=WH\n[FIRST]\nWarhead=WH\n\
         [WRONG]\nWarhead=WH\n[SECOND]\nWarhead=WH\n[WH]\n\
         [Structures]\n0=Americans,BASE,256,10,12,0,None,1,0,1,2,0,UP1,UP2,None,0,1\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut world = Simulation::new();
    assert_eq!(
        world.spawn_from_map(
            &crate::map::entities::parse_map_entities(&ini, 4),
            Some(&rules)
        ),
        3
    );
    world
        .substrate
        .entities
        .get_mut(1)
        .unwrap()
        .veterancy
        .set_elite();
    let obj = rules.object("BASE").unwrap();
    let host = world.substrate.entities.get(1).unwrap();
    assert_eq!(host.building_upgrades().count(), 3);
    assert_eq!(host.building_upgrades().types()[0], None);
    assert_eq!(
        get_weapon(
            host,
            obj,
            0,
            &world.substrate.entities,
            &rules,
            &world.interner
        )
        .unwrap()
        .id,
        "FIRST"
    );
    assert_eq!(
        get_weapon(
            host,
            obj,
            1,
            &world.substrate.entities,
            &rules,
            &world.interner
        )
        .unwrap()
        .id,
        "SECOND"
    );
    let selected = resolve_selected_weapon(
        &rules,
        host,
        obj,
        &attacker_facts_with_gattling_stage(
            host,
            world.substrate.entities.mission(1).unwrap_or_default(),
            obj,
            world.substrate.entities.gattling(1).stage(),
        ),
        Some(&TargetFacts::Cell {
            cell: (0, 0),
            land_type: 0,
            tile_in_water_set: false,
            bridge_flag: false,
            webbable: true,
            overlay_wall: false,
            overlay_wall_wood: false,
            overlay_wall_intact: false,
            techno_content: None,
        }),
        &world.substrate.entities,
        &world.interner,
    )
    .unwrap();
    assert_eq!((selected.index, selected.weapon_id), (1, "SECOND"));
    assert_eq!(
        world.power_down_building_upgrade_for_test(1, &rules),
        world.interner.get("UP2")
    );
    let host = world.substrate.entities.get(1).unwrap();
    assert!(
        get_weapon(
            host,
            obj,
            1,
            &world.substrate.entities,
            &rules,
            &world.interner
        )
        .is_none()
    );
    assert_eq!(
        world.power_down_building_upgrade_for_test(1, &rules),
        world.interner.get("UP1")
    );
    let host = world.substrate.entities.get(1).unwrap();
    assert_eq!(
        current_weapon(
            host,
            obj,
            &world.substrate.entities,
            &rules,
            &world.interner
        )
        .unwrap()
        .id,
        "ELITE"
    );
}

#[test]
fn occupied_record_keeps_dedicated_and_primary_fallback_offsets_distinct() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=HOUSE\n[InfantryTypes]\n0=GI\n\
         [HOUSE]\nCanBeOccupied=yes\nCanOccupyFire=yes\n\
         [GI]\nPrimary=PRIMARY\nElitePrimary=ELITE\nOccupyWeapon=OCCUPY\n",
        ),
        &IniFile::from_str(
            "[GI]\nPrimaryFireFLH=1,2,3\nElitePrimaryFireFLH=4,5,6\n\
         [HOUSE]\nSecondaryFireFLH=7,8,9\n",
        ),
    )
    .unwrap();
    let mut world = Simulation::new();
    let mut host = GameEntity::test_default_of_category(
        1,
        "HOUSE",
        "Americans",
        5,
        5,
        EntityCategory::Structure,
    );
    host.passenger_role_mut_for_test()
        .occupants_mut()
        .add_for_test(2);
    world.substrate.entities.insert(host);
    world
        .substrate
        .entities
        .insert(GameEntity::test_default_of_category(
            2,
            "GI",
            "Americans",
            5,
            5,
            EntityCategory::Infantry,
        ));
    world.interner = crate::sim::intern::test_interner();
    let obj = rules.object("HOUSE").unwrap();
    let read = |world: &Simulation| {
        get_weapon_record(
            world.substrate.entities.get(1).unwrap(),
            obj,
            1,
            &world.substrate.entities,
            &rules,
            &world.interner,
        )
        .unwrap()
    };
    assert_eq!(
        (read(&world).weapon_id, read(&world).flh.height),
        (Some("OCCUPY"), 0)
    );
    world
        .substrate
        .entities
        .get_mut(2)
        .unwrap()
        .veterancy
        .set_elite();
    assert_eq!(
        (read(&world).weapon_id, read(&world).flh.height),
        (Some("ELITE"), 6)
    );
    // No WeaponType in a valid own slot does not erase its retained FLH.
    let empty = weapon_for_index(obj, 0, 1).unwrap();
    assert_eq!((empty.weapon_id, empty.flh.height), (None, 9));
}

#[test]
fn turreted_selection_does_not_resolve_the_target() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TURRET\n[TURRET]\nStrength=100\nTurretCount=1\n",
    ))
    .unwrap();
    let obj = rules.object("TURRET").unwrap();
    let mut entity = GameEntity::test_default(1, "TURRET", "Americans", 0, 0);
    entity.set_category_for_test(EntityCategory::Unit);
    let mut attacker = attacker_facts(&entity, crate::sim::mission::MissionCom::default(), obj);
    attacker.current_weapon_number = 1;
    let sim = Simulation::new();
    let interner = crate::sim::intern::test_interner();

    assert_eq!(
        select_weapon_index_against_in_query(
            &rules,
            &entity,
            obj,
            &attacker,
            Some(&TargetKind::Entity(99)),
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            &interner,
            None,
            None,
        ),
        Some(1),
        "the turreted arm needs no target facts"
    );
}

/// The threat scan and allied-target drop read `TechnoClass+0x11C`
/// (`0x006F7EA2`, `0x006F89D1`, `0x006F8FA8`, `0x006FA30C`): a garrison
/// occupant or a `CargoClass::AddPassenger` rider stores a carrier
/// relation without setting Transporter (vera20k#3838), so it has no
/// controlled-transport house.
#[test]
fn a_cargo_rider_has_no_controlled_transport_house() {
    use crate::sim::capture_manager::MindControlLink;
    use crate::sim::passenger::PassengerRole;
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=CARRIER\n[InfantryTypes]\n0=RIDER\n\
         [BuildingTypes]\n[AircraftTypes]\n\
         [CARRIER]\nStrength=200\nPassengers=1\nOpenTopped=yes\n\
         [RIDER]\nStrength=100\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert!(rules.object("CARRIER").unwrap().open_topped);
    let mut sim = Simulation::with_seed(0x3838);
    sim.substrate
        .entities
        .insert(GameEntity::test_default(1, "CARRIER", "Americans", 10, 10));
    sim.substrate
        .entities
        .insert(GameEntity::test_default_of_category(
            2,
            "RIDER",
            "Americans",
            11,
            10,
            EntityCategory::Infantry,
        ));
    sim.substrate
        .entities
        .insert(GameEntity::test_default_of_category(
            3,
            "RIDER",
            "Soviet",
            12,
            10,
            EntityCategory::Infantry,
        ));
    // The fixture entities' names were interned by `test_default`.
    sim.interner = crate::sim::intern::test_interner();
    *sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .seldom
        .mind_control = MindControlLink::controlled_by_for_test(3);
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
    let rider = sim.substrate.entities.get(2).unwrap();
    assert_eq!(
        controlled_transport_house(&sim.substrate.entities, &rules, &sim.interner, rider),
        None,
        "a garrison occupant or cargo rider stores no Transporter"
    );
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::boarded_for_test(1, true));
    let expected = sim.substrate.entities.get(3).unwrap().owner();
    let rider = sim.substrate.entities.get(2).unwrap();
    assert_eq!(
        controlled_transport_house(&sim.substrate.entities, &rules, &sim.interner, rider),
        Some(expected),
        "a transport-arm rider reaches its OpenTopped carrier's controller"
    );
    let sync_rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\nPassengers.SyncOwner=yes\n\
         [VehicleTypes]\n0=CARRIER\n[InfantryTypes]\n0=RIDER\n\
         [CARRIER]\nStrength=200\nPassengers=1\nOpenTopped=yes\n\
         [RIDER]\nStrength=100\n",
    ))
    .unwrap();
    assert!(
        sync_rules.phobos_globals.passengers_sync_owner
            && sync_rules
                .object("CARRIER")
                .unwrap()
                .passengers_sync_owner()
                .is_none()
    );
    assert_eq!(
        controlled_transport_house(&sim.substrate.entities, &sync_rules, &sim.interner, rider),
        None,
        "Passengers.SyncOwner skips the controlled-transport house lookup"
    );
}

#[test]
fn kratos_crawling_flh_replaces_the_fire_flh_only_while_prone() {
    let roster = IniFile::from_str(
        "[InfantryTypes]\n0=GI\n1=HERO\n[GI]\nPrimary=GUN\n[HERO]\nPrimary=GUN\nFearless=yes",
    );
    let stock = RuleSet::from_ini_with_fixed_art_for_test(
        &roster,
        &IniFile::from_str("[GI]\nPrimaryFireFLH=80,0,105"),
    )
    .unwrap();
    assert!(!stock.kratos());
    assert_eq!(infantry_muzzle(&stock, "GI", 0, true, false), [80, 0, 105]);

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &roster,
        &IniFile::from_str(
            "[GI]\nPrimaryFireFLH=80,0,105\nSecondaryCrawlingFLH=7,8,9\n\
            [HERO]\nPrimaryFireFLH=60,0,101\nPrimaryCrawlingFLH=1,2,3",
        ),
    )
    .unwrap();
    assert!(rules.kratos());
    assert_eq!(infantry_muzzle(&rules, "GI", 0, false, false), [80, 0, 105]);
    assert_eq!(infantry_muzzle(&rules, "GI", 0, true, false), [80, 0, 20]);
    assert_eq!(
        infantry_muzzle(&rules, "HERO", 0, true, false),
        [60, 0, 101]
    );
}

fn infantry_muzzle(rules: &RuleSet, unit: &str, slot: i32, prone: bool, elite: bool) -> [i32; 3] {
    let world = Simulation::new();
    let mut entity =
        GameEntity::test_default_of_category(1, unit, "Americans", 5, 5, EntityCategory::Infantry);
    entity
        .infantry
        .as_mut()
        .unwrap()
        .set_is_prone_for_test(prone);
    if elite {
        entity.veterancy.set_rank_for_test(RANK_ELITE_U16);
    }
    get_weapon_record(
        &entity,
        rules.object(unit).unwrap(),
        slot,
        &world.substrate.entities,
        rules,
        &world.interner,
    )
    .unwrap()
    .flh
    .into()
}
