//! GetFireError through the production fire path: the facts the world
//! supplies and each class's reaction to the code.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;

fn rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n1=MEDV\n2=HOUND\n3=BEAST\n4=CARR\n\
         [InfantryTypes]\n\
         [BuildingTypes]\n0=COIL\n1=BUNK\n\
         [AircraftTypes]\n\
         [TANK]\nStrength=300\nArmor=heavy\nPrimary=Gun\n\
         [MEDV]\nStrength=300\nArmor=heavy\nPrimary=Mend\n\
         [HOUND]\nStrength=300\nArmor=heavy\nPrimary=Gun\nNatural=yes\n\
         [BEAST]\nStrength=300\nArmor=heavy\nPrimary=Gun\nUnnatural=yes\n\
         [CARR]\nStrength=300\nArmor=heavy\nPrimary=Launch\n\
         [COIL]\nStrength=600\nArmor=concrete\nPrimary=Zap\nPowered=yes\nPower=-75\n\
         [BUNK]\nStrength=600\nArmor=concrete\nCanBeOccupied=yes\nCanOccupyFire=yes\n\
         MaxNumberOccupants=5\n\
         [Gun]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [Mend]\nDamage=-50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [Launch]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\nSpawner=yes\n\
         [Zap]\nDamage=100\nROF=60\nRange=6\nWarhead=AP\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("fire-error fixture rules")
}

fn spawn(
    store: &mut EntityStore,
    id: u64,
    type_name: &str,
    category: EntityCategory,
    owner: &str,
    at: (u16, u16),
) {
    let mut entity = GameEntity::test_default(id, type_name, owner, at.0, at.1);
    entity.set_category_for_test(category);
    store.insert(entity);
    let (_, mut hot) = store.hot_slot_mut_for_test(id).unwrap();
    hot.health_mut().set_for_test(300);
    hot.status_mut()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
}

#[test]
fn a_retired_target_with_health_has_no_live_firing_coordinates() {
    let rules = rules();
    let mut sim = crate::sim::world::Simulation::new();
    let target = crate::sim::combat::TargetKind::Entity(1);
    spawn(&mut sim.substrate.entities, 1, "TANK", EntityCategory::Unit, "Americans", (6, 7));
    sim.interner = test_interner();
    let coordinates = |entities: &EntityStore| {
        super::ResolvedTarget::read(
            Some(target),
            entities,
            &sim.terrain_objects,
            &sim.interner,
            &rules,
        )
        .live_coords(target, None)
    };
    assert!(coordinates(&sim.substrate.entities).is_some());
    assert!(sim.substrate.entities.begin_uninit(1));
    assert!(sim.substrate.entities.get_with_core(1).unwrap().1.health().is_alive());
    assert!(coordinates(&sim.substrate.entities).is_none());
}

/// A flat 16x16 map whose row `y = 10` from `x = 10` to `x = 12` is a bridge
/// (cell flag `0x100`).
fn bridge_row_terrain() -> crate::map::resolved_terrain::ResolvedTerrainGrid {
    let cells = (0..16u16)
        .flat_map(|ry| (0..16u16).map(move |rx| (rx, ry)))
        .map(|(rx, ry)| {
            let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
            if ry == 10 && (10..=12).contains(&rx) {
                cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            }
            cell
        })
        .collect();
    crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(16, 16, cells)
}

fn bridge_scene(firer: &str) -> crate::sim::world::Simulation {
    let mut sim = crate::sim::world::Simulation::new();
    sim.map.resolved_terrain = Some(bridge_row_terrain());
    spawn(
        &mut sim.substrate.entities,
        1,
        firer,
        EntityCategory::Unit,
        "Soviet",
        (10, 10),
    );
    spawn(
        &mut sim.substrate.entities,
        2,
        "TANK",
        EntityCategory::Unit,
        "Americans",
        (12, 10),
    );
    // After the spawns: `test_default` interns their names.
    sim.interner = test_interner();
    sim
}

#[path = "fire_error_cell_tests.rs"]
mod cell_queries;

/// A world without resolved terrain asks the shared mapless range
/// (`in_range::mapless_in_range`): `Range=-2` is always in range, where the
/// flat fallback read -512 leptons as a two-cell reach, and MinimumRange
/// refuses a target inside it.
#[test]
fn a_mapless_fire_gate_takes_the_shared_range_answer() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=ASW\n1=ART\n2=TANK\n\
         [InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n\
         [ASW]\nStrength=300\nArmor=heavy\nPrimary=Depth\n\
         [ART]\nStrength=300\nArmor=heavy\nPrimary=Shell\n\
         [TANK]\nStrength=300\nArmor=heavy\n\
         [Depth]\nDamage=50\nROF=30\nRange=-2\nWarhead=AP\nOmniFire=yes\n\
         [Shell]\nDamage=50\nROF=30\nRange=8\nMinimumRange=3\nWarhead=AP\nOmniFire=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("mapless fire fixture rules");
    let mut sim = crate::sim::world::Simulation::new();
    for (id, kind, owner, at) in [
        (1, "ASW", "Soviet", (5, 5)),
        (2, "ART", "Soviet", (5, 7)),
        (3, "TANK", "Americans", (6, 7)),
        (4, "TANK", "Americans", (10, 7)),
        (5, "TANK", "Americans", (40, 5)),
    ] {
        spawn(
            &mut sim.substrate.entities,
            id,
            kind,
            EntityCategory::Unit,
            owner,
            at,
        );
    }
    // After the spawns: `test_default` interns their names.
    sim.interner = test_interner();
    assert!(sim.map.resolved_terrain.is_none());
    let error = |firer: u64, kind: &str, target: u64| {
        crate::sim::combat::fire_error_world::FireSubject {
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
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(firer).unwrap(),
            obj: rules.object(kind).unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(target)),
            weapon_index: 0,
        }
        .fire_error(true)
    };
    use crate::sim::combat::fire_error::FireError;
    assert_ne!(error(1, "ASW", 5), FireError::Range, "35 cells away");
    assert_eq!(error(2, "ART", 3), FireError::Range, "inside MinimumRange");
    assert_ne!(error(2, "ART", 4), FireError::Range, "5 cells away");
    assert_eq!(error(2, "ART", 5), FireError::Range, "beyond Range");
}

/// T18 (`0x006FC2A3`): a BalloonHover target still tethered to its war
/// factory (`+0x418`, set by the factory's TETHER) and not yet high-flying
/// is illegal to fire at; once untethered it is a normal target.
#[test]
fn a_tethered_low_balloon_is_illegal_to_fire_at() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n1=ZEP\n\
         [InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n\
         [TANK]\nStrength=300\nArmor=heavy\nPrimary=Gun\n\
         [ZEP]\nStrength=300\nArmor=heavy\nBalloonHover=yes\n\
         [Gun]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("balloon fixture rules");
    let mut sim = crate::sim::world::Simulation::new();
    spawn(
        &mut sim.substrate.entities,
        1,
        "TANK",
        EntityCategory::Unit,
        "Americans",
        (5, 5),
    );
    spawn(
        &mut sim.substrate.entities,
        2,
        "ZEP",
        EntityCategory::Unit,
        "Soviet",
        (7, 5),
    );
    sim.interner = test_interner();
    let error = |sim: &crate::sim::world::Simulation| {
        crate::sim::combat::fire_error_world::FireSubject {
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
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(1).unwrap(),
            obj: rules.object("TANK").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(2)),
            weapon_index: 0,
        }
        .fire_error(true)
    };
    use crate::sim::combat::fire_error::FireError;
    assert_ne!(error(&sim), FireError::Illegal, "untethered");
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .seldom
        .tether
        .set_for_test(Some(99));
    assert_eq!(error(&sim), FireError::Illegal, "tethered to its factory");
}

/// T9 (`0x006FC13F`) compares the target with the firer's `+0x11C` before
/// any `+0x82` test; a garrison occupant or cargo rider has no Transporter,
/// so its carrier is not T9's `Transporter::Target`. A rider whose
/// Transporter is set is still refused. vera20k#3838.
#[test]
fn a_cargo_rider_is_not_bound_to_its_carrier_as_transporter() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=CARR\n\
         [InfantryTypes]\n0=RIDER\n\
         [BuildingTypes]\n[AircraftTypes]\n\
         [CARR]\nStrength=300\nArmor=heavy\nPassengers=1\n\
         [RIDER]\nStrength=100\nArmor=none\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("transporter fixture rules");
    let mut sim = crate::sim::world::Simulation::new();
    spawn(
        &mut sim.substrate.entities,
        1,
        "CARR",
        EntityCategory::Unit,
        "Americans",
        (10, 10),
    );
    let rider = GameEntity::test_default_of_category(
        2,
        "RIDER",
        "Americans",
        11,
        10,
        EntityCategory::Infantry,
    );
    sim.substrate.entities.insert(rider);
    sim.substrate
        .entities
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    sim.interner = test_interner();
    let error = |sim: &crate::sim::world::Simulation| {
        crate::sim::combat::fire_error_world::FireSubject {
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
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(2).unwrap(),
            obj: rules.object("RIDER").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(1)),
            weapon_index: 0,
        }
        .fire_error(true)
    };
    use crate::sim::combat::fire_error::FireError;
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(
            1, false,
        ));
    assert_ne!(
        error(&sim),
        FireError::Illegal,
        "a garrison occupant or cargo rider stores no Transporter"
    );
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::boarded_for_test(
            1, false,
        ));
    assert_eq!(
        error(&sim),
        FireError::Illegal,
        "a rider's Transporter is the target whatever +0x82 says"
    );
}

/// NPatch (NPExt bug-fix changelog item 72, issue #2961): a NavalTargeting=6
/// firer refuses a force-attack on open water, which native T41
/// (`0x006FC7EB..0x006FC868`) admitted; a NavalTargeting=0 firer still fires
/// at the same water cell.
fn npatch_naval_targeting_six_refuses_the_water_surface_with(npatch: bool, fix: bool) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n\
         [InfantryTypes]\n0=SQUID\n\
         [SQUID]\nStrength=300\nArmor=light\nPrimary=Tentacle\nNavalTargeting=6\n\
         [TANK]\nStrength=300\nArmor=heavy\nPrimary=Gun\n\
         [Tentacle]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [Gun]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    rules.set_npatch_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let cells = (0..16u16)
        .flat_map(|ry| (0..16u16).map(move |rx| (rx, ry)))
        .map(|(rx, ry)| {
            let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
            if (10..=12).contains(&rx) && ry == 10 {
                cell.land_type = 2;
            }
            cell
        })
        .collect();
    let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(16, 16, cells);
    let mut sim = crate::sim::world::Simulation::new();
    sim.map.resolved_terrain = Some(terrain);
    spawn(
        &mut sim.substrate.entities,
        1,
        "SQUID",
        EntityCategory::Infantry,
        "Soviet",
        (11, 10),
    );
    spawn(
        &mut sim.substrate.entities,
        2,
        "TANK",
        EntityCategory::Unit,
        "Soviet",
        (9, 10),
    );
    sim.interner = test_interner();
    let error = |firer: u64, kind: &str| {
        crate::sim::combat::fire_error_world::FireSubject {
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
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(firer).unwrap(),
            obj: rules.object(kind).unwrap(),
            target: Some(crate::sim::combat::TargetKind::Cell(12, 10)),
            weapon_index: 0,
        }
        .fire_error(false)
    };
    use crate::sim::combat::fire_error::FireError;
    assert_eq!(error(1, "SQUID"), FireError::Illegal, "NavalTargeting=6");
    assert_ne!(error(2, "TANK"), FireError::Illegal, "NavalTargeting=0");
}

#[test]
fn npatch_naval_targeting_six_refuses_the_water_surface() {
    npatch_naval_targeting_six_refuses_the_water_surface_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_naval_targeting_six_refuses_the_water_surface() {
    npatch_naval_targeting_six_refuses_the_water_surface_with(false, true);
}

/// A Flak Track on a high bridge, ordered to shoot down an airship that hangs
/// over the same bridge.
#[test]
fn a_flak_track_on_a_bridge_shoots_an_airship_over_it_with_phobos() {
    for phobos in [false, true] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos={phobos}\n[VehicleTypes]\n0=HTK\n1=ZEP\n\
             [HTK]\nStrength=180\nArmor=heavy\nSpeed=8\nSight=8\nPrimary=FlakGun\nTurret=yes\nROT=10\n\
             Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n\
             [ZEP]\nStrength=2000\nArmor=heavy\nSpeed=5\nSight=8\nBalloonHover=yes\n\
             JumpJet=yes\nJumpjetHeight=1500\nJumpjetClimb=20\n\
             Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\nMovementZone=Fly\n\
             [FlakGun]\nDamage=50\nROF=30\nRange=10\nSpeed=100\nProjectile=Flak\nWarhead=AP\n\
             [Flak]\nInviso=yes\nAA=yes\nAG=yes\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        )))
        .expect("bridge anti-air rules");
        assert_eq!(rules.phobos(), phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x6FCBE6);
        let mut terrain = sim.map.resolved_terrain.take().unwrap();
        for x in 6..=14 {
            let cell = terrain.cell_mut_for_test(x, 10).unwrap();
            cell.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            cell.has_bridge_deck = true;
            cell.bridge_deck_level = 4;
        }
        sim.install_resolved_terrain_for_new_map(terrain);
        let flak = sim
            .spawn_object_at_height("HTK", "Americans", 8, 10, 64, 4, &rules)
            .expect("Flak Track");
        sim.substrate
            .entities
            .status_mut_for_test(flak)
            .unwrap()
            .set_on_bridge_for_test(true);
        let airship = sim
            .spawn_object_at_height("ZEP", "Russians", 12, 10, 0, 14, &rules)
            .expect("airship");
        crate::sim::arena_fixture::discover(&mut sim, airship);
        assert!(!sim.substrate.entities.status(airship).unwrap().on_bridge());
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::Attack {
                attacker_id: flak,
                target_id: airship,
            },
            Some(&rules),
        ));
        let mut fired = false;
        for _ in 0..200 {
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            fired |= sim
                .fire_events
                .iter()
                .any(|event| event.attacker_id == flak);
        }
        assert_eq!(fired, phobos, "Phobos {phobos}");
        assert!(sim.substrate.entities.status(flak).unwrap().on_bridge());
    }
}

/// NPATCH #2963: a crash-latched aircraft is no firer and no target. Native
/// T19 tests only `+0x8D` (falling), and the native target gates test
/// `in_limbo`, not the crash latch the wreck keeps until impact.
fn npatch_a_crashing_firer_or_target_is_illegal_with(npatch: bool, fix: bool) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n\
         [InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n\
         [TANK]\nStrength=300\nArmor=heavy\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("crash fixture rules");
    let mut sim = crate::sim::world::Simulation::new();
    spawn(
        &mut sim.substrate.entities,
        1,
        "TANK",
        EntityCategory::Unit,
        "Soviet",
        (5, 5),
    );
    spawn(
        &mut sim.substrate.entities,
        2,
        "TANK",
        EntityCategory::Unit,
        "Americans",
        (6, 5),
    );
    sim.interner = test_interner();
    let error = |rules: &RuleSet, sim: &crate::sim::world::Simulation| {
        crate::sim::combat::fire_error_world::FireSubject {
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
            firer: sim.substrate.entities.get(1).unwrap(),
            obj: rules.object("TANK").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(2)),
            weapon_index: 0,
        }
        .fire_error(true)
    };
    use crate::sim::combat::fire_error::FireError;
    assert_ne!(
        error(&rules, &sim),
        FireError::Illegal,
        "stock: both fly normally"
    );
    rules.set_npatch_fixes_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    sim.substrate
        .entities
        .get_mut_for_test(1)
        .unwrap()
        .crash
        .set_crashing_for_test(true);
    assert_eq!(error(&rules, &sim), FireError::Illegal, "a crashing firer");
    sim.substrate
        .entities
        .get_mut_for_test(1)
        .unwrap()
        .crash
        .set_crashing_for_test(false);
    sim.substrate
        .entities
        .get_mut_for_test(2)
        .unwrap()
        .crash
        .set_crashing_for_test(true);
    assert_eq!(error(&rules, &sim), FireError::Illegal, "a crashing target");
    // Stock ignores the crash latch on both sides.
    rules.set_npatch_fixes_for_test(false);
    rules.general.fix_original_bugs = false;
    assert_ne!(error(&rules, &sim), FireError::Illegal, "stock target gate");
}

#[test]
fn npatch_a_crashing_firer_or_target_is_illegal() {
    npatch_a_crashing_firer_or_target_is_illegal_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_a_crashing_firer_or_target_is_illegal() {
    npatch_a_crashing_firer_or_target_is_illegal_with(false, true);
}

/// NPATCH #2985 (NPExt changelog item 77): a submerged LandTargeting=1 unit
/// refuses a terrain tree on land. Native T41's land refusal is Cell-only; a
/// tree is an Object target and its torpedo is AG=yes, so it was admitted.
fn npatch_a_submerged_unit_refuses_a_shore_tree_with(npatch: bool, fix: bool) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=SUB\n\
         [InfantryTypes]\n\
         [TerrainTypes]\n0=TREE01\n\
         [SUB]\nStrength=300\nArmor=light\nPrimary=Torpedo\nLandTargeting=1\n\
         [Torpedo]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nProjectile=TorpedoP\n\
         [TorpedoP]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [TREE01]\nStrength=50\n",
    ))
    .unwrap();
    let cells = (0..16u16)
        .flat_map(|ry| (0..16u16).map(move |rx| (rx, ry)))
        .map(|(rx, ry)| crate::map::resolved_terrain::test_flat_cell(rx, ry))
        .collect();
    let mut sim = crate::sim::world::Simulation::new();
    sim.map.resolved_terrain =
        Some(crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(16, 16, cells));
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    spawn(
        &mut sim.substrate.entities,
        1,
        "SUB",
        EntityCategory::Unit,
        "Soviet",
        (10, 10),
    );
    crate::sim::terrain_spawn::construct_terrain_objects(
        &mut sim,
        &[crate::map::overlay::TerrainObject {
            rx: 12,
            ry: 10,
            name: "TREE01".into(),
        }],
        &rules,
        false,
    );
    let tree = sim.terrain_objects.cell_index()[&(12, 10)];
    sim.interner = test_interner();
    let error = |rules: &RuleSet, sim: &crate::sim::world::Simulation| {
        crate::sim::combat::fire_error_world::FireSubject {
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
            firer: sim.substrate.entities.get(1).unwrap(),
            obj: rules.object("SUB").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(tree)),
            weapon_index: 0,
        }
        .fire_error(false)
    };
    use crate::sim::combat::fire_error::FireError;
    assert_ne!(
        error(&rules, &sim),
        FireError::Illegal,
        "stock admits the tree force-attack"
    );
    rules.set_npatch_fixes_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    assert_eq!(
        error(&rules, &sim),
        FireError::Illegal,
        "the shore tree is refused under NPatch"
    );
}

#[test]
fn npatch_a_submerged_unit_refuses_a_shore_tree() {
    npatch_a_submerged_unit_refuses_a_shore_tree_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_a_submerged_unit_refuses_a_shore_tree() {
    npatch_a_submerged_unit_refuses_a_shore_tree_with(false, true);
}

#[test]
fn firer_part_ignores_mission_ai_counter_but_tracks_effective_mission() {
    let rules = rules();
    let mut sim = bridge_scene("TANK");
    let firer_part = |sim: &crate::sim::world::Simulation| {
        crate::sim::combat::fire_error_world::FireSubject {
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
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(1).unwrap(),
            obj: rules.object("TANK").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(2)),
            weapon_index: 0,
        }
        .firer_part()
    };

    let before = firer_part(&sim);
    sim.substrate.entities.count_mission_ai_visit(1);
    assert_eq!(
        firer_part(&sim),
        before,
        "stepping the mission AI visit counter must not invalidate cached firer facts"
    );

    let (_, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(1).unwrap();
    hot.mission_mut().set_current_for_test(
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Unload),
        0,
    );
    assert_ne!(
        firer_part(&sim),
        before,
        "changing the effective mission must invalidate cached firer facts"
    );
}

/// Phobos `TechnoClass_CanFire`'s berzerk arm
/// (`Ext/Techno/Hooks.Firing.cpp:370-371`): `[CombatDamage] BerzerkTargeting=`
/// (default `all`) limits the houses a berserk firer may target; a
/// non-berserk firer or a game without Phobos is unaffected.
#[test]
fn berzerk_firers_respect_berzerk_targeting() {
    use crate::sim::combat::fire_error::FireError;
    let error = |phobos: bool, combat: &str, berserk: bool| {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos={phobos}\n[VehicleTypes]\n0=TANK\n[InfantryTypes]\n\
             [BuildingTypes]\n[AircraftTypes]\n\
             [TANK]\nStrength=300\nArmor=heavy\nPrimary=Gun\n\
             [Gun]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
             [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [CombatDamage]\n{combat}"
        )))
        .expect("berzerk fire fixture rules");
        let mut sim = crate::sim::world::Simulation::new();
        spawn(
            &mut sim.substrate.entities,
            1,
            "TANK",
            EntityCategory::Unit,
            "Soviet",
            (5, 5),
        );
        spawn(
            &mut sim.substrate.entities,
            2,
            "TANK",
            EntityCategory::Unit,
            "Soviet",
            (7, 5),
        );
        sim.interner = test_interner();
        sim.substrate
            .entities
            .set_berserk_for_test(1, crate::sim::combat::BerserkState::for_test(berserk, 600));
        crate::sim::combat::fire_error_world::FireSubject {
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
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(1).unwrap(),
            obj: rules.object("TANK").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(2)),
            weapon_index: 0,
        }
        .fire_error(true)
    };
    assert_ne!(error(true, "", false), FireError::Illegal, "not berzerk");
    assert_ne!(
        error(true, "BerzerkTargeting=enemies\n", false),
        FireError::Illegal,
        "not berzerk, restricted global"
    );
    assert_ne!(
        error(true, "", true),
        FireError::Illegal,
        "the default `all` admits the firer's own house"
    );
    assert_eq!(
        error(true, "BerzerkTargeting=enemies\n", true),
        FireError::Illegal,
        "`enemies` refuses the firer's own house"
    );
    assert_ne!(
        error(false, "BerzerkTargeting=enemies\n", true),
        FireError::Illegal,
        "Phobos off ignores the global"
    );
}

/// Phobos `JumpjetLocomotionClass_Can_Fire`: a Jumpjet in its crash state
/// (State 5) refuses to fire. The original lets it go on firing, and a flying
/// one fires either way. The firer here is alive, like a tank that a Magnetron
/// has dropped.
#[test]
fn phobos_a_falling_jumpjet_holds_its_fire() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::combat::fire_error::FireError;
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::{STATE_CRASH, STATE_HOLD};
    use crate::sim::movement::locomotor::LocomotorState;
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n\
         [InfantryTypes]\n[BuildingTypes]\n[AircraftTypes]\n\
         [TANK]\nStrength=300\nArmor=heavy\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=30\nRange=6\nWarhead=AP\nOmniFire=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("crash fixture rules");
    let mut sim = crate::sim::world::Simulation::new();
    for (id, owner, cell) in [(1, "Soviet", (5, 5)), (2, "Americans", (6, 5))] {
        spawn(
            &mut sim.substrate.entities,
            id,
            "TANK",
            EntityCategory::Unit,
            owner,
            cell,
        );
    }
    sim.interner = test_interner();
    for (phobos, phase, expected) in [
        (false, STATE_HOLD, FireError::Ok),
        (false, STATE_CRASH, FireError::Ok),
        (true, STATE_HOLD, FireError::Ok),
        (true, STATE_CRASH, FireError::Cant),
    ] {
        rules.set_phobos_for_test(phobos);
        let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
        let runtime = locomotor.jumpjet_runtime_mut().unwrap();
        *runtime = runtime.clone().with_phase_for_test(phase);
        sim.substrate
            .entities
            .get_mut_for_test(1)
            .unwrap()
            .locomotor = Some(locomotor);
        let answer = crate::sim::combat::fire_error_world::FireSubject {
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
            rules: &rules,
            fog: None,
            firer: sim.substrate.entities.get(1).unwrap(),
            obj: rules.object("TANK").unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(2)),
            weapon_index: 0,
        }
        .fire_error(true);
        assert_eq!(answer, expected, "Phobos {phobos}, state {phase}");
    }
}
