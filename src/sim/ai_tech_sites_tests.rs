//! `TechSiting=`, `TechWalls=`: VERA AI puts a tech building where it is
//! safest from what it knows, and walls it in; every other house, the
//! historical commanders included, places it as before.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::vera_ai::AiProfile;
use crate::sim::ai_base_building::{BuildingExit, exit_building};
use crate::sim::commander_state::Remembered;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::world::Simulation;

fn tech_rules() -> RuleSet {
    tech_rules_with_mobile_base(false)
}

fn tech_rules_with_mobile_base(mobile: bool) -> RuleSet {
    tech_rules_with_extra(mobile, "")
}

fn tech_rules_with_extra(mobile: bool, extra: &str) -> RuleSet {
    let mut text = "[AI]\nBuildConst=YARD\nBuildRefinery=REFN\nBuildWeapons=WEAP\nBuildTech=LAB\n\
         ConcreteWalls=WALL\nAIBaseSpacing=1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n\
         [BuildingTypes]\n0=YARD\n1=REFN\n2=WEAP\n3=LAB\n4=REACTOR\n5=POWR\n6=PILL\n7=DEPOT\n8=WALL\n9=CLON\n10=BARR\n11=VAULT\n12=AIRPORT\n13=AA\n14=SILO\n15=PROTECTED\n\
         [SuperWeaponTypes]\n0=ParaDropSpecial\n1=NukeSpecial\n\
         [ParaDropSpecial]\nType=ParaDrop\n[NukeSpecial]\nType=MultiMissile\n\
         [PROTECTED]\nStrength=400\nIsBaseDefense=yes\nAntiInfantryValue=10\nSuperWeapon=NukeSpecial\n\
         [SILO]\nStrength=500\nNeedsEngineer=yes\nSuperWeapon=NukeSpecial\nBaseNormal=yes\n\
         [AA]\nStrength=500\nIsBaseDefense=yes\nAntiAirValue=10\n[AIRPORT]\nStrength=500\nNeedsEngineer=yes\nSuperWeapon=ParaDropSpecial\nBaseNormal=yes\n\
         [YARD]\nStrength=1000\nCost=3000\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [REFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nRefinery=yes\nTechLevel=1\n\
         [WEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nFactory=UnitType\nTechLevel=1\n\
         [LAB]\nStrength=500\nCost=2000\nPower=-100\nOwner=Americans,Russians\nAIBuildThis=yes\nTechLevel=1\n\
         [REACTOR]\nStrength=1000\nCost=1000\nPower=2000\nExplodes=yes\nDeathWeapon=NUKEDEATH\nOwner=Americans,Russians\nTechLevel=1\n\
         [POWR]\nStrength=750\nCost=800\nPower=200\nOwner=Americans,Russians\nTechLevel=1\n\
         [PILL]\nAntiInfantryValue=10\nStrength=400\nCost=500\nPower=-10\nIsBaseDefense=yes\nPrimary=GUN\nOwner=Americans,Russians\nTechLevel=1\n\
         [DEPOT]\nStrength=1200\nCost=800\nPower=-25\nUnitRepair=yes\nOwner=Americans,Russians\nTechLevel=1\n\
         [WALL]\nStrength=300\nCost=100\nWall=yes\nGuardRange=5\nInsignificant=yes\nBaseNormal=no\nOwner=Americans,Russians\nTechLevel=1\n\
         [CLON]\nStrength=600\nCost=2500\nPower=-200\nCloning=yes\nOwner=Americans,Russians\nTechLevel=1\n\
         [BARR]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Americans,Russians\nTechLevel=1\n\
         [VAULT]\nStrength=800\nCost=2000\nPower=-50\nOwner=Americans,Russians\nTechLevel=1\n\
         [NUKEDEATH]\nDamage=600\nRange=1\nWarhead=NUKE\n[NUKE]\nCellSpread=10\n\
         [GUN]\nDamage=10\nRange=5\nWarhead=AP\n[AP]\nCellSpread=0\n"
        .to_string();
    if mobile {
        text = text.replacen("[VehicleTypes]\n", "[VehicleTypes]\n0=TANK\n", 1);
        text.push_str(
            "[CombatDamage]\nAllowUnitAsBaseNormal=yes\n\
             [TANK]\nStrength=300\nCost=700\nOwner=Americans,Russians\nSpeed=6\n\
             BaseNormal=yes\n",
        );
    }
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(&text);
    ini.merge(&IniFile::from_str(extra));
    RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &IniFile::from_str(
            "[YARD]\nFoundation=3x3\n[REFN]\nFoundation=3x3\n[WEAP]\nFoundation=3x3\n\
             [LAB]\nFoundation=3x3\n[REACTOR]\nFoundation=4x4\n[POWR]\nFoundation=2x2\n\
             [PILL]\nFoundation=1x1\n[DEPOT]\nFoundation=3x3\n[CLON]\nFoundation=3x3\n[BARR]\nFoundation=2x2\n[VAULT]\nFoundation=6x4\n[WALL]\nFoundation=1x1\nToOverlay=WALL\n",
        ),
    )
    .unwrap()
}

fn wall_registry() -> crate::rules::overlay_types::OverlayTypeRegistry {
    crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
        &IniFile::from_str("[General]\n[OverlayTypes]\n0=WALL\n[WALL]\nWall=yes\nStrength=300\n"),
        None,
    )
}

/// A 64-cell arena where the Russians, playing `profile` at Hard with
/// `credits`, hold a yard at (30, 30) and a war factory at (26, 30).
fn tech_arena(rules: &RuleSet, profile: AiProfile, credits: i32) -> (Simulation, InternedId) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 3, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.get("Russians").unwrap();
    {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(profile, rules, 0, 0);
        house.set_base_center_for_test(Some((31, 31)));
        house.anchor_base_plan((31, 31));
        house.economy_mut_for_test().set_credits_for_test(credits);
    }
    sim.spawn_object("YARD", "Russians", 30, 30, 0, rules)
        .unwrap();
    sim.spawn_object("WEAP", "Russians", 26, 30, 0, rules)
        .unwrap();
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(64, 64));
    (sim, owner)
}

/// The house remembers an enemy building at `cell`.
fn remember_enemy_base(sim: &mut Simulation, owner: InternedId, cell: (u16, u16)) {
    let enemy = sim.interner.get("Americans").unwrap();
    let yard = sim.interner.get("YARD").unwrap();
    let state = sim
        .houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .expect("a commander");
    state.memory.objects.insert(
        900_001,
        Remembered {
            owner: enemy,
            type_id: yard,
            cell,
            hp: 1000,
            seen: 0,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
}

/// Rows `0..rows` of the arena are water enemy ships can sail, and the
/// house's navy reaches the enemy.
fn water_north(sim: &mut Simulation, owner: InternedId, rows: u16) {
    for y in 0..rows {
        for x in 0..64 {
            let cell = sim
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap();
            cell.land_type = LandType::Water.as_index();
            cell.base_land_type = LandType::Water.as_index();
            cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
            cell.ground_walk_blocked = true;
            cell.base_ground_walk_blocked = true;
        }
    }
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .unwrap()
        .army
        .naval_reach = Some(true);
}

/// The yard finishes a `name` and the building exit places it; its top-left
/// cell.
fn build(
    sim: &mut Simulation,
    rules: &RuleSet,
    name: &str,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<(i32, i32)> {
    let yard = sim
        .substrate
        .entities
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "YARD")
        .map(|(id, _)| id)
        .unwrap();
    let product = sim
        .construct_object_limbo_at_height(
            name,
            "Russians",
            0,
            0,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let exit = exit_building(
        sim,
        rules,
        yard,
        product,
        registry,
        &mut crate::sim::world::FrameEffects::default(),
    );
    if exit != BuildingExit::Placed {
        return None;
    }
    let placed = sim.substrate.entities.get(product)?;
    Some((
        i32::from(placed.position.rx()),
        i32::from(placed.position.ry()),
    ))
}

/// [`super::tech_site`] on the world `sim`.
fn tech_site(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> Option<(i16, i16)> {
    super::preferred_site(&sim.open_site_test(rules, owner, ty)?, true)
}

/// [`super::read_scene`] on the world `sim`.
fn read_scene(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> Option<Scene> {
    super::read_scene(&OpenSiteTest {
        bounds: sim.playfield_bounds(),
        placement_depth: sim.object_placement_scope_depth(),
        substrate: &sim.substrate,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        debug_tools: &sim.debug_tools,
        alliances: &sim.house_alliances,
        houses: &sim.houses,
        map: &sim.map,
        terrain: sim.map.resolved_terrain.as_ref()?,
        rules,
        owner,
        ty,
    })
}

/// [`super::plan_tech_walls`] on the world `sim`.
fn plan_tech_walls(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    site: (i16, i16),
    node: Option<usize>,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> usize {
    super::plan_tech_walls(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.map,
        rules,
        owner,
        ty,
        site,
        node,
        registry,
    )
}

/// [`super::fill_by_door`] on the world `sim`.
fn fill_by_door(
    sim: &Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    owner: InternedId,
    ty: &ObjectType,
    site: (i16, i16),
) -> bool {
    super::fill_by_door(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.map,
        rules,
        registry,
        owner,
        ty,
        site,
    )
}

/// [`OpenSiteTest::admits`] of a `ty` at `at` on the world `sim`.
fn admits(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    at: (i32, i32),
) -> Option<(i16, i16)> {
    let test = OpenSiteTest {
        bounds: sim.playfield_bounds(),
        placement_depth: sim.object_placement_scope_depth(),
        substrate: &sim.substrate,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        debug_tools: &sim.debug_tools,
        alliances: &sim.house_alliances,
        houses: &sim.houses,
        map: &sim.map,
        terrain: sim.map.resolved_terrain.as_ref()?,
        rules,
        owner,
        ty,
    };
    let level = test.level(31, 31);
    test.admits(at.0, at.1, level)
}

/// A wall of `owner`'s own at each of `cells`.
fn stamp_walls(sim: &mut Simulation, owner: InternedId, cells: &[(i32, i32)]) {
    let grid = sim.map.overlay_grid.as_mut().unwrap();
    for &(x, y) in cells {
        grid.stamp_wall_identity(x as u16, y as u16, 0, 0);
        grid.set_wall_owner(x as u16, y as u16, owner);
    }
}

fn keep(at: (i32, i32), size: (i32, i32)) -> Keep {
    Keep { at, size, gap: 0 }
}

// ---------------------------------------------------------------- scenarios

#[test]
fn a_forward_edge_is_costlier_than_the_sheltered_core() {
    let scene = Scene { threats: vec![(60, 30)], ..plain_scene() };
    assert!(exposure_penalty(&scene, (46, 30)) > 10 * SHORE_POINTS);
    assert_eq!(exposure_penalty(&scene, (25, 30)), 0);
}

#[test]
fn a_raid_at_the_lab_outweighs_room_for_walls_and_three_towers() {
    let scene = Scene {
        defenses: vec![(31, 23), (32, 22), (33, 24)],
        raids: vec![(31, 23)],
        ..plain_scene()
    };
    let exposed = score(&scene, (30, 22), (3, 3), true);
    let sheltered = score(&scene, (30, 36), (3, 3), false);
    assert!(sheltered > exposed);
}

#[test]
fn vera_ai_puts_its_battle_lab_on_the_far_side_of_its_base_from_the_enemy() {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    assert!(sim.houses[&owner].plays_commander());
    remember_enemy_base(&mut sim, owner, (58, 31));
    let at = build(&mut sim, &rules, "LAB", None).expect("the lab stands");
    let middle = (at.0 + 1, at.1 + 1);
    assert!(
        middle.0 < 31,
        "the lab {middle:?} stands west of the base's middle, away from the enemy in the east"
    );
    for (name, other) in [("yard", (30, 30)), ("war factory", (26, 30))] {
        let gap = gap_between(at, (3, 3), &keep(other, (3, 3)));
        assert!(gap >= CORE_GAP, "{gap} cells clear of the {name}");
    }
    // With the enemy in the west, the lab goes east.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    remember_enemy_base(&mut sim, owner, (2, 31));
    let at = build(&mut sim, &rules, "LAB", None).expect("the lab stands");
    assert!(
        at.0 + 1 > 31,
        "the lab {at:?} stands east of the base's middle, away from the enemy in the west"
    );
}

#[test]
fn vera_ai_puts_its_battle_lab_by_its_defences_and_away_from_raiders() {
    let rules = tech_rules();
    // Nothing known of the enemy: the lab goes by its pillbox in the south-east.
    let (mut sim, _) = tech_arena(&rules, AiProfile::Adaptive, 0);
    sim.spawn_object("PILL", "Russians", 38, 38, 0, &rules)
        .unwrap();
    let at = build(&mut sim, &rules, "LAB", None).expect("the lab stands");
    let middle = (at.0 + 1, at.1 + 1);
    assert!(
        distance(middle, (38, 38)) <= DEFENSE_NEAR,
        "the lab {middle:?} stands by the pillbox"
    );
    // An enemy tank seen just now north of the base's middle: the lab goes
    // out of its reach.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    let enemy = sim.interner.get("Americans").unwrap();
    let tank = sim.interner.intern("TANK");
    let frame = sim.session.binary_frame();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .unwrap()
        .memory
        .objects
        .insert(
            900_002,
            Remembered {
                owner: enemy,
                type_id: tank,
                cell: (31, 22),
                hp: 300,
                seen: frame,
                building: false,
                lost: false,
                cargo: Vec::new(),
            },
        );
    let _ = owner;
    let at = build(&mut sim, &rules, "LAB", None).expect("the lab stands");
    let middle = (at.0 + 1, at.1 + 1);
    assert!(
        distance(middle, (31, 22)) >= RAID_REACH,
        "the lab {middle:?} stands out of the raider's reach"
    );
}

#[test]
fn before_it_has_seen_an_enemy_base_the_start_places_it_has_not_seen_are_the_enemy() {
    use crate::map::waypoints::Waypoint;
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    // Its own start at the base, the other one south of it.
    sim.session
        .install_waypoints(&std::collections::HashMap::from([
            (
                0,
                Waypoint {
                    index: 0,
                    rx: 31,
                    ry: 31,
                },
            ),
            (
                1,
                Waypoint {
                    index: 1,
                    rx: 31,
                    ry: 60,
                },
            ),
        ]));
    let scene = read_scene(&sim, &rules, owner, rules.object("LAB").unwrap()).unwrap();
    assert_eq!(
        scene.threats,
        vec![(31, 60)],
        "the other start place, not its own"
    );
    let at = build(&mut sim, &rules, "LAB", None).expect("the lab stands");
    assert!(
        at.1 + 1 < 31,
        "the lab's middle row {} lies north of the base's",
        at.1 + 1
    );
    // A start place it has seen empty is no threat.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    sim.session
        .install_waypoints(&std::collections::HashMap::from([
            (
                0,
                Waypoint {
                    index: 0,
                    rx: 31,
                    ry: 31,
                },
            ),
            (
                1,
                Waypoint {
                    index: 1,
                    rx: 31,
                    ry: 60,
                },
            ),
        ]));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .unwrap()
        .memory
        .seen_starts
        .push((31, 60));
    let scene = read_scene(&sim, &rules, owner, rules.object("LAB").unwrap()).unwrap();
    assert!(scene.threats.is_empty());
}

#[test]
fn vera_ai_keeps_its_battle_lab_out_of_reach_of_ships_from_the_water() {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    water_north(&mut sim, owner, 24);
    let at = build(&mut sim, &rules, "LAB", None).expect("the lab stands");
    assert!(
        at.1 - 23 > SHIP_RANGE,
        "the lab's top row {} lies more than {SHIP_RANGE} cells from the water at row 23",
        at.1
    );
}

#[test]
fn vera_ai_keeps_its_reactor_half_its_blast_from_its_yard_and_factory() {
    let rules = tech_rules();
    let (mut sim, _) = tech_arena(&rules, AiProfile::Adaptive, 0);
    // Power plants east of the yard give it room to build farther out.
    sim.spawn_object("POWR", "Russians", 36, 30, 0, &rules)
        .unwrap();
    sim.spawn_object("POWR", "Russians", 40, 30, 0, &rules)
        .unwrap();
    let at = build(&mut sim, &rules, "REACTOR", None).expect("the reactor stands");
    for (name, other) in [("yard", (30, 30)), ("war factory", (26, 30))] {
        let gap = gap_between(at, (4, 4), &keep(other, (3, 3)));
        assert!(
            gap >= 5,
            "the reactor stands {gap} cells clear of the {name}"
        );
    }
}

#[test]
fn other_houses_and_buildings_keep_the_bases_own_search() {
    let rules = tech_rules();
    for profile in [AiProfile::Vera, AiProfile::Original] {
        let (mut sim, owner) = tech_arena(&rules, profile, 10_000);
        remember_enemy_base_if_commander(&mut sim, owner);
        assert_eq!(
            tech_site(&sim, &rules, owner, rules.object("LAB").unwrap()),
            None,
            "{profile:?} places its lab as before"
        );
        assert!(build(&mut sim, &rules, "LAB", Some(&wall_registry())).is_some());
        // Even where VERA AI with `TechWalls=` would (see the last case of
        // `walls_need_a_way_round_and_must_not_join_another_wall`).
        sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
            .unwrap();
        assert_eq!(
            plan_tech_walls(
                &mut sim,
                &rules,
                owner,
                rules.object("LAB").unwrap(),
                (30, 40),
                None,
                Some(&wall_registry()),
            ),
            0,
            "{profile:?} walls nothing in"
        );
    }
    let (sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    for name in ["POWR", "WEAP", "REFN", "PILL"] {
        assert_eq!(
            tech_site(&sim, &rules, owner, rules.object(name).unwrap()),
            None,
            "VERA AI's {name} is no tech building"
        );
    }
}

fn remember_enemy_base_if_commander(sim: &mut Simulation, owner: InternedId) {
    if sim.houses[&owner].vera_commander().is_some() {
        remember_enemy_base(sim, owner, (58, 31));
    }
}

#[test]
fn vera_ai_walls_its_battle_lab_in_and_the_walls_go_where_it_planned_them() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    let before = sim.houses[&owner].base_plan().nodes().len();
    let at = build(&mut sim, &rules, "LAB", Some(&registry)).expect("the lab stands");
    let wall = rules.building_type_index("WALL").unwrap();
    let ring = ring_cells(at, (3, 3), 1);
    let planned: BTreeSet<(i32, i32)> = sim.houses[&owner].base_plan().nodes()[before..]
        .iter()
        .filter(|node| node.type_or_control == wall)
        .map(|node| {
            let (x, y) = unpack_base_plan_cell(node.packed_cell);
            (i32::from(x), i32::from(y))
        })
        .collect();
    assert_eq!(
        planned,
        ring.iter().copied().collect(),
        "a wall node for each cell round the lab"
    );
    let wall_overlay = registry.id_for_name("WALL").unwrap();
    let open = |sim: &Simulation| {
        ring.iter()
            .filter(|&&(x, y)| {
                sim.map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .cell(x as u16, y as u16)
                    .overlay_id
                    != Some(wall_overlay)
            })
            .count()
    };
    let mut built = 0;
    while open(&sim) > 0 {
        build(&mut sim, &rules, "WALL", Some(&registry)).expect("each wall goes up");
        built += 1;
        assert!(built <= ring.len(), "no wall goes anywhere else");
    }
    // A wall finished after the ring closed is abandoned, not put elsewhere.
    assert_eq!(build(&mut sim, &rules, "WALL", Some(&registry)), None);
    let walls_anywhere = |sim: &Simulation| {
        let grid = sim.map.overlay_grid.as_ref().unwrap();
        (0..grid.height())
            .flat_map(|y| (0..grid.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| grid.cell(x, y).overlay_id == Some(wall_overlay))
            .map(|(x, y)| (i32::from(x), i32::from(y)))
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(walls_anywhere(&sim), ring.iter().copied().collect());
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    for (x, y) in ring {
        let cell = grid.cell(x as u16, y as u16);
        assert_eq!(
            (cell.overlay_id, cell.wall_owner),
            (Some(wall_overlay), Some(owner)),
            "a wall of its own at ({x}, {y})"
        );
    }
}

#[test]
fn a_wall_whose_cell_is_taken_goes_up_nowhere_else() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    let at = build(&mut sim, &rules, "LAB", Some(&registry)).expect("the lab stands");
    let ring = ring_cells(at, (3, 3), 1);
    // A power plant goes up on the ring's north-west corner after the plan.
    sim.spawn_object(
        "POWR",
        "Russians",
        (at.0 - 2) as u16,
        (at.1 - 2) as u16,
        0,
        &rules,
    )
    .unwrap();
    for _ in 0..2 * ring.len() {
        let _ = build(&mut sim, &rules, "WALL", Some(&registry));
    }
    let wall_overlay = registry.id_for_name("WALL").unwrap();
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    let walls: BTreeSet<(i32, i32)> = (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| (x, y)))
        .filter(|&(x, y)| grid.cell(x, y).overlay_id == Some(wall_overlay))
        .map(|(x, y)| (i32::from(x), i32::from(y)))
        .collect();
    let _ = owner;
    assert!(!walls.is_empty(), "the open cells take their walls");
    assert!(
        walls.iter().all(|cell| ring.contains(cell)),
        "every wall {walls:?} stands on the ring"
    );
    assert!(!walls.contains(&(at.0 - 1, at.1 - 1)));
}

#[test]
fn vera_ai_walls_nothing_in_without_the_money_for_the_ring_and_its_spare() {
    let rules = tech_rules();
    let registry = wall_registry();
    // Its 4 posts at 100 each and 2000 spare: 2399 is short of it.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 2_399);
    let before = sim.houses[&owner].base_plan().nodes().len();
    build(&mut sim, &rules, "LAB", Some(&registry)).expect("the lab stands");
    assert_eq!(sim.houses[&owner].base_plan().nodes().len(), before);
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 2_400);
    build(&mut sim, &rules, "LAB", Some(&registry)).expect("the lab stands");
    assert_eq!(sim.houses[&owner].base_plan().nodes().len(), before + 16);
}

/// The walls of `registry`'s WALL overlay standing anywhere on `sim`'s map.
fn walls_anywhere(
    sim: &Simulation,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> BTreeSet<(i32, i32)> {
    let wall_overlay = registry.id_for_name("WALL").unwrap();
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| (x, y)))
        .filter(|&(x, y)| grid.cell(x, y).overlay_id == Some(wall_overlay))
        .map(|(x, y)| (i32::from(x), i32::from(y)))
        .collect()
}

#[test]
fn vera_ai_buys_only_its_rings_posts_and_their_fill_closes_it() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    let at = build(&mut sim, &rules, "LAB", Some(&registry)).expect("the lab stands");
    let ring: BTreeSet<(i32, i32)> = ring_cells(at, (3, 3), 1).into_iter().collect();
    let corners = BTreeSet::from([
        (at.0 - 1, at.1 - 1),
        (at.0 + 3, at.1 - 1),
        (at.0 - 1, at.1 + 3),
        (at.0 + 3, at.1 + 3),
    ]);
    let mut bought = 0;
    while walls_anywhere(&sim, &registry) != ring {
        build(&mut sim, &rules, "WALL", Some(&registry)).expect("each wall goes up");
        bought += 1;
        let walls = walls_anywhere(&sim, &registry);
        assert!(walls.is_subset(&ring), "no wall {walls:?} off the ring");
        assert!(bought <= corners.len(), "only the posts are bought");
    }
    // Four walls of 16 bought, the corners, and no wall node is left open:
    // the fill put up the other 12 for nothing.
    assert_eq!(bought, corners.len());
    let wall = rules.building_type_index("WALL").unwrap();
    let nodes = sim.houses[&owner].base_plan().nodes();
    assert_eq!(
        nodes
            .iter()
            .filter(|node| node.type_or_control == wall)
            .count(),
        16
    );
    assert!(
        nodes.iter().all(|node| {
            node.type_or_control != wall
                || crate::sim::ai_base_building::node_satisfied(
                    &sim.substrate,
                    sim.map.overlay_grid.as_ref(),
                    &rules,
                    owner,
                    node,
                    Some(&registry),
                )
        }),
        "every wall node is met"
    );
    assert_eq!(build(&mut sim, &rules, "WALL", Some(&registry)), None);
}

#[test]
fn vera_ai_posts_a_wide_ring_a_fill_reach_apart() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    // A 6x4 building's 8x6 ring: the long sides' corners are 7 apart, past
    // the fill's reach of 5, so each takes a post 5 from its first corner.
    sim.spawn_object("VAULT", "Russians", 40, 40, 0, &rules)
        .unwrap();
    let vault = rules.object("VAULT").unwrap();
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &rules,
            owner,
            vault,
            (40, 40),
            None,
            Some(&registry)
        ),
        24
    );
    let ring: BTreeSet<(i32, i32)> = ring_cells((40, 40), (6, 4), 1).into_iter().collect();
    let mut bought = 0;
    while walls_anywhere(&sim, &registry) != ring {
        build(&mut sim, &rules, "WALL", Some(&registry)).expect("each wall goes up");
        bought += 1;
        assert!(bought <= 6, "only the posts are bought");
    }
    // Six walls of 24: the corners and a post on each long side.
    assert_eq!(bought, 6);
}

#[test]
fn a_tech_walls_fill_leaves_the_door_of_a_factory_that_came_first_open() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    // A reactor's 6x6 ring: a side's corners are 5 apart, the fill's reach.
    sim.spawn_object("REACTOR", "Russians", 30, 40, 0, &rules)
        .unwrap();
    let reactor = rules.object("REACTOR").unwrap();
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &rules,
            owner,
            reactor,
            (30, 40),
            None,
            Some(&registry)
        ),
        20
    );
    // A barracks goes up by the middle of the ring's west side, beside
    // (29, 40..=43), before its walls do; the corners (29, 39) and (29, 44)
    // are clear of it.
    sim.spawn_object("BARR", "Russians", 27, 41, 0, &rules)
        .unwrap();
    for _ in 0..40 {
        let _ = build(&mut sim, &rules, "WALL", Some(&registry));
    }
    let walls = walls_anywhere(&sim, &registry);
    let ring = ring_cells((30, 40), (4, 4), 1);
    for y in 40..=43 {
        assert!(!walls.contains(&(29, y)), "no wall at the door (29, {y})");
    }
    assert!(
        ring.iter()
            .filter(|&&(x, _)| x > 29)
            .all(|cell| walls.contains(cell)),
        "the ring past its west side stands: {walls:?}"
    );
    assert!(walls.iter().all(|cell| ring.contains(cell)));
}

#[test]
fn vera_ai_leaves_its_cloning_vats_open_so_the_clones_walk_out() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    let before = sim.houses[&owner].base_plan().nodes().len();
    let at = build(&mut sim, &rules, "CLON", Some(&registry)).expect("the vats stand");
    assert!(
        at.0 + 1 < 31,
        "the vats {at:?} are sited as a tech building"
    );
    assert_eq!(
        sim.houses[&owner].base_plan().nodes().len(),
        before,
        "no wall shuts the clones in"
    );
}

#[test]
fn a_tech_building_it_sites_keeps_a_free_cell_from_its_walls() {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    remember_enemy_base(&mut sim, owner, (58, 31));
    let lab = rules.object("LAB").unwrap();
    let best = tech_site(&sim, &rules, owner, lab).expect("a site");
    let best = (i32::from(best.0), i32::from(best.1));
    // A wall of its own runs down the west side of that site.
    let wall: Vec<(i32, i32)> = (best.1 - 1..=best.1 + 3).map(|y| (best.0 - 1, y)).collect();
    stamp_walls(&mut sim, owner, &wall);
    let at = build(&mut sim, &rules, "LAB", None).expect("the lab stands");
    let round = ring_cells(at, (3, 3), 1);
    assert!(
        round.iter().all(|cell| !wall.contains(cell)),
        "the lab {at:?} keeps a cell free of the wall {wall:?}"
    );
}

#[test]
fn a_tech_wall_at_the_door_of_a_factory_that_came_first_is_dropped() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    let at = build(&mut sim, &rules, "LAB", Some(&registry)).expect("the lab stands");
    let ring = ring_cells(at, (3, 3), 1);
    // A war factory goes up on the ring's west side before its walls do.
    sim.spawn_object(
        "WEAP",
        "Russians",
        (at.0 - 4) as u16,
        at.1 as u16,
        0,
        &rules,
    )
    .unwrap();
    let by_door: BTreeSet<(i32, i32)> = ring
        .iter()
        .copied()
        .filter(|&(x, _)| x == at.0 - 1)
        .collect();
    for _ in 0..2 * ring.len() {
        let _ = build(&mut sim, &rules, "WALL", Some(&registry));
    }
    let wall_overlay = registry.id_for_name("WALL").unwrap();
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    let walled =
        |&(x, y): &(i32, i32)| grid.cell(x as u16, y as u16).overlay_id == Some(wall_overlay);
    assert!(
        by_door.iter().all(|cell| !walled(cell)),
        "no wall at the factory's side"
    );
    assert!(
        ring.iter()
            .filter(|cell| !by_door.contains(cell))
            .all(walled),
        "the rest of the ring stands"
    );
    let wall = rules.building_type_index("WALL").unwrap();
    assert!(
        sim.houses[&owner].base_plan().nodes().iter().all(|node| {
            let (x, y) = unpack_base_plan_cell(node.packed_cell);
            node.type_or_control != wall || !by_door.contains(&(i32::from(x), i32::from(y)))
        }),
        "no wall is left to build: the dropped ones leave the plan"
    );
}

/// The Russians' arena with the enemy in the east and water no ship of
/// note sails everywhere west of the yard's east side but under the yard
/// and the war factory: every site on the far side of the base from the
/// enemy, more than 600 of the best ones, is refused.
fn water_behind() -> (RuleSet, Simulation, InternedId) {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    remember_enemy_base(&mut sim, owner, (58, 31));
    for y in 0..64 {
        for x in 0..33 {
            if (26..=32).contains(&x) && (30..=32).contains(&y) {
                continue;
            }
            let cell = sim
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap();
            cell.land_type = LandType::Water.as_index();
            cell.base_land_type = LandType::Water.as_index();
            cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
            cell.ground_walk_blocked = true;
            cell.base_ground_walk_blocked = true;
        }
    }
    (rules, sim, owner)
}

#[test]
fn vera_ai_sites_its_lab_past_the_refused_best_sites() {
    let (rules, mut sim, _) = water_behind();
    let at = build(&mut sim, &rules, "LAB", None).expect("the lab stands");
    for (name, other) in [("yard", (30, 30)), ("war factory", (26, 30))] {
        let gap = gap_between(at, (3, 3), &keep(other, (3, 3)));
        assert!(
            gap >= CORE_GAP,
            "the lab {at:?} stands {gap} cells clear of the {name}"
        );
    }
}

#[test]
fn tech_site_tries_every_site_in_reach_not_only_the_best_ones() {
    let (rules, sim, owner) = water_behind();
    let lab = rules.object("LAB").unwrap();
    let scene = read_scene(&sim, &rules, owner, lab).unwrap();
    assert!(scene.shore.is_none(), "no ship can come");
    let site = tech_site(&sim, &rules, owner, lab).expect("the best open site, past the water");
    assert!(site.0 >= 33, "{site:?} stands on land");
}

// ---------------------------------------------------------------- branches

#[test]
fn a_wall_beside_its_yard_factory_or_refinery_is_by_a_door_with_tech_walls_only() {
    let rules = tech_rules();
    let wall = rules.object("WALL").unwrap();
    for (profile, on) in [(AiProfile::Adaptive, true), (AiProfile::Vera, false)] {
        let (sim, owner) = tech_arena(&rules, profile, 0);
        let by = |site| {
            wall_by_door(
                &sim.substrate,
                &sim.interner,
                &sim.houses,
                &rules,
                owner,
                wall,
                site,
            )
        };
        // The war factory stands at (26, 30), 3x3; the yard at (30, 30).
        assert_eq!(by((25, 31)), on, "{profile:?}: west of the factory");
        assert_eq!(
            by((29, 33)),
            on,
            "{profile:?}: between factory and yard, diagonal"
        );
        assert!(!by((24, 31)), "{profile:?}: a cell off");
        assert!(!by((31, 36)), "{profile:?}: clear of both");
    }
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    assert!(!wall_by_door(
        &sim.substrate,
        &sim.interner,
        &sim.houses,
        &rules,
        owner,
        rules.object("POWR").unwrap(),
        (25, 31)
    ));
    // Another house's war factory at (40, 40) has no door of its own.
    sim.spawn_object("WEAP", "Americans", 40, 40, 0, &rules)
        .unwrap();
    assert!(
        !wall_by_door(
            &sim.substrate,
            &sim.interner,
            &sim.houses,
            &rules,
            owner,
            wall,
            (39, 41)
        ),
        "beside another house's factory"
    );
}

#[test]
fn a_rings_posts_are_its_corners_and_a_cell_every_reach_along_each_side() {
    // A 3x3 building: corners 4 apart, within the reach of 5.
    assert_eq!(
        ring_posts((10, 10), (3, 3), 5),
        BTreeSet::from([(9, 9), (13, 9), (9, 13), (13, 13)])
    );
    // A 4x4 building: corners 5 apart, the reach itself.
    assert_eq!(
        ring_posts((10, 10), (4, 4), 5),
        BTreeSet::from([(9, 9), (14, 9), (9, 14), (14, 14)])
    );
    // A 5x5 building: corners 6 apart, so one more post on each side.
    assert_eq!(
        ring_posts((10, 10), (5, 5), 5),
        BTreeSet::from([
            (9, 9),
            (14, 9),
            (15, 9),
            (9, 14),
            (15, 14),
            (9, 15),
            (14, 15),
            (15, 15)
        ])
    );
    // A 4x2 building with a reach of 2: every other cell, and the corners.
    assert_eq!(
        ring_posts((10, 10), (4, 2), 2),
        BTreeSet::from([
            (9, 9),
            (11, 9),
            (13, 9),
            (14, 9),
            (9, 11),
            (14, 11),
            (9, 12),
            (11, 12),
            (13, 12),
            (14, 12)
        ])
    );
    // No fill: every cell of the ring is a post.
    for reach in [0, 1] {
        assert_eq!(
            ring_posts((10, 10), (3, 3), reach),
            ring_cells((10, 10), (3, 3), 1).into_iter().collect()
        );
    }
}

#[test]
fn a_wall_whose_fill_reaches_its_yard_factory_or_refinery_fills_by_a_door() {
    let rules = tech_rules();
    let registry = wall_registry();
    let wall = rules.object("WALL").unwrap();
    for (profile, on) in [(AiProfile::Adaptive, true), (AiProfile::Vera, false)] {
        // The yard stands at (30, 30), 3x3: (33, 29..=33) lie by it.
        let (mut sim, owner) = tech_arena(&rules, profile, 0);
        stamp_walls(&mut sim, owner, &[(33, 30), (36, 31)]);
        let fills = |site| fill_by_door(&sim, &rules, Some(&registry), owner, wall, site);
        // (33, 35) fills (33, 34..=31) up to the wall at (33, 30).
        assert_eq!(fills((33, 35)), on, "{profile:?}: fills by the yard");
        // (36, 35) fills (36, 34..=32), clear of the yard.
        assert!(!fills((36, 35)), "{profile:?}: fills clear of it");
        // (33, 36): the wall is 6 cells off, past the reach.
        assert!(!fills((33, 36)), "{profile:?}: fills nothing");
        assert!(
            !fill_by_door(&sim, &rules, None, owner, wall, (33, 35)),
            "{profile:?}: no overlay registry, no fill"
        );
        assert!(
            !fill_by_door(
                &sim,
                &rules,
                Some(&registry),
                owner,
                rules.object("POWR").unwrap(),
                (33, 35)
            ),
            "{profile:?}: not a wall"
        );
        // Another house's wall: no fill.
        let (mut sim, owner) = tech_arena(&rules, profile, 0);
        let enemy = sim.interner.get("Americans").unwrap();
        stamp_walls(&mut sim, enemy, &[(33, 30)]);
        assert!(
            !fill_by_door(&sim, &rules, Some(&registry), owner, wall, (33, 35)),
            "{profile:?}: another house's wall"
        );
    }
}

#[test]
fn a_wall_whose_fill_runs_by_a_factory_either_way_on_either_axis_fills_by_a_door() {
    let rules = tech_rules();
    let registry = wall_registry();
    let wall = rules.object("WALL").unwrap();
    // A barracks at (45, 45), 2x2: (44..=47, 44) and (44, 44..=47) lie by
    // it. Each site, clear of it, fills the four cells past it to the wall
    // five off: north, east, south and west.
    for (site, standing) in [
        ((44, 48), (44, 43)),
        ((43, 44), (48, 44)),
        ((44, 43), (44, 48)),
        ((48, 44), (43, 44)),
    ] {
        let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
        sim.spawn_object("BARR", "Russians", 45, 45, 0, &rules)
            .unwrap();
        stamp_walls(&mut sim, owner, &[standing]);
        assert!(
            fill_by_door(&sim, &rules, Some(&registry), owner, wall, site),
            "{site:?} fills to {standing:?} by the barracks"
        );
    }
}

#[test]
fn the_open_site_test_keeps_the_ring_free_of_its_walls_with_tech_walls_only() {
    let rules = tech_rules();
    let lab = rules.object("LAB").unwrap();
    // A site its player may build on, in the same arena for both profiles.
    let at = {
        let (sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
        let site = tech_site(&sim, &rules, owner, lab).expect("a site");
        (i32::from(site.0), i32::from(site.1))
    };
    for (profile, walls_count) in [(AiProfile::Adaptive, true), (AiProfile::Vera, false)] {
        let (mut sim, owner) = tech_arena(&rules, profile, 0);
        assert!(
            admits(&sim, &rules, owner, lab, at).is_some(),
            "{profile:?}: open"
        );
        stamp_walls(&mut sim, owner, &[(at.0 - 1, at.1 + 1)]);
        assert_eq!(
            admits(&sim, &rules, owner, lab, at).is_none(),
            walls_count,
            "{profile:?}: a wall of its own beside the site"
        );
    }
}

#[test]
fn a_cloning_vats_is_not_walled_in() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("CLON", "Russians", 30, 40, 0, &rules)
        .unwrap();
    assert!(is_tech_building(rules.object("CLON").unwrap()));
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &rules,
            owner,
            rules.object("CLON").unwrap(),
            (30, 40),
            None,
            Some(&registry)
        ),
        0
    );
}

#[test]
fn tech_buildings_neither_make_units_defend_gather_nor_serve_units() {
    let rules = tech_rules();
    let tech = |name: &str| is_tech_building(rules.object(name).unwrap());
    assert!(tech("LAB"), "a battle lab is");
    assert!(tech("REACTOR"), "a reactor that explodes is");
    assert!(!tech("POWR"), "a power plant that does not explode is not");
    assert!(!tech("YARD") && !tech("WEAP"), "factories are not");
    assert!(!tech("REFN"), "a refinery is not");
    assert!(!tech("PILL"), "a defense is not");
    assert!(!tech("DEPOT"), "a repair depot is not");
    assert!(!tech("WALL"), "a wall is not");
}

#[test]
fn a_reactor_keeps_half_its_blast_clear_and_others_the_core_gap() {
    let rules = tech_rules();
    assert_eq!(blast_gap(&rules, rules.object("REACTOR").unwrap()), 5);
    assert_eq!(blast_gap(&rules, rules.object("LAB").unwrap()), CORE_GAP);
}

fn plain_scene() -> Scene {
    Scene {
        center: (30, 30),
        ..Scene::default()
    }
}

#[test]
fn a_site_farther_than_the_middle_from_the_enemy_scores_higher() {
    let scene = Scene {
        threats: vec![(60, 30)],
        ..plain_scene()
    };
    let behind = score(&scene, (23, 29), (3, 3), false);
    let ahead = score(&scene, (35, 29), (3, 3), false);
    assert!(behind > ahead, "behind {behind} > ahead {ahead}");
    // With a second enemy behind, the nearer one counts: neither side is safe.
    let both = Scene {
        threats: vec![(60, 30), (0, 30)],
        ..plain_scene()
    };
    assert!(score(&both, (29, 22), (3, 3), false) > score(&both, (23, 29), (3, 3), false));
}

#[test]
fn a_site_in_a_ships_reach_from_the_water_scores_lower() {
    let scene = Scene {
        center: (30, 16),
        shore: Some(Shore::read((0, 0), (64, 64), SHIP_RANGE, |_, y| y < 10)),
        ..Scene::default()
    };
    assert_eq!(scene.shore.as_ref().unwrap().steps(30, 18), 9);
    let near = score(&scene, (29, 12), (3, 3), false);
    let far = score(&scene, (29, 19), (3, 3), false);
    assert_eq!(
        far - near,
        SHORE_POINTS * i64::from(SHIP_RANGE + 1 - 3),
        "the near site, 3 steps from the water, loses points for each step short"
    );
}

#[test]
fn a_site_short_of_its_gap_scores_lower_by_the_cells_it_lacks() {
    let scene = Scene {
        keep: vec![Keep {
            at: (30, 30),
            size: (3, 3),
            gap: 3,
        }],
        ..plain_scene()
    };
    // One cell free between them: two short.
    let close = score(&scene, (34, 30), (3, 3), false);
    let clear = score(&scene, (36, 30), (3, 3), false);
    assert_eq!(gap_between((34, 30), (3, 3), &scene.keep[0]), 1);
    assert_eq!(clear - close, 2 * GAP_POINTS);
}

#[test]
fn defenses_near_and_room_for_walls_score_higher_and_raiders_lower() {
    let scene = Scene {
        defenses: vec![(31, 25)],
        raids: vec![(31, 37)],
        ..plain_scene()
    };
    let north = score(&scene, (30, 24), (3, 3), false);
    let south = score(&scene, (30, 34), (3, 3), false);
    assert_eq!(
        north - south,
        DEFENSE_POINTS + RAID_POINTS * i64::from(RAID_REACH - 2)
    );
    assert_eq!(
        score(&plain_scene(), (30, 24), (3, 3), true)
            - score(&plain_scene(), (30, 24), (3, 3), false),
        ROOM_POINTS
    );
}

#[test]
fn walls_need_a_way_round_and_must_not_join_another_wall() {
    let rules = tech_rules();
    let registry = wall_registry();
    let lab = rules.object("LAB").unwrap();
    // A power plant on the second ring: no way round the walls.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
        .unwrap();
    sim.spawn_object("POWR", "Russians", 34, 40, 0, &rules)
        .unwrap();
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &rules,
            owner,
            lab,
            (30, 40),
            None,
            Some(&registry)
        ),
        0
    );
    // A wall node of its own in line, within the fill reach: it would join.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
        .unwrap();
    let wall = rules.building_type_index("WALL").unwrap();
    {
        let plan = sim.houses.get_mut(&owner).unwrap().base_plan_mut();
        let end = plan.nodes().len();
        plan.insert(
            end,
            BasePlanNode {
                type_or_control: wall,
                packed_cell: pack_base_plan_cell(38, 41),
                filled: false,
                retry_count: 0,
            },
        );
    }
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &rules,
            owner,
            lab,
            (30, 40),
            None,
            Some(&registry)
        ),
        0
    );
    // A war factory three cells off: the walls would crowd its door.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
        .unwrap();
    sim.spawn_object("WEAP", "Russians", 35, 40, 0, &rules)
        .unwrap();
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &rules,
            owner,
            lab,
            (30, 40),
            None,
            Some(&registry)
        ),
        0
    );
    // Out of line, it walls the lab in.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
        .unwrap();
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &rules,
            owner,
            lab,
            (30, 40),
            None,
            Some(&registry)
        ),
        16
    );
    // With the lab's own node, the ring goes in right after it, ahead of
    // what the plan wanted next.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
        .unwrap();
    let node = |ty: &str| BasePlanNode {
        type_or_control: rules.building_type_index(ty).unwrap(),
        packed_cell: 0,
        filled: false,
        retry_count: 0,
    };
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![node("LAB"), node("POWR")]);
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &rules,
            owner,
            lab,
            (30, 40),
            Some(0),
            Some(&registry)
        ),
        16
    );
    let types: Vec<i32> = sim.houses[&owner]
        .base_plan()
        .nodes()
        .iter()
        .map(|node| node.type_or_control)
        .collect();
    let mut want = vec![rules.building_type_index("LAB").unwrap()];
    want.extend([wall; 16]);
    want.push(rules.building_type_index("POWR").unwrap());
    assert_eq!(types, want);
}

#[test]
fn destroyed_tech_building_abandons_orphaned_walls_without_scattering_them() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    let at = build(&mut sim, &rules, "LAB", Some(&registry)).expect("the lab stands");
    let lab_id = sim
        .substrate
        .entities
        .iter_sorted()
        .find(|(_, e)| sim.interner.resolve(e.type_ref()) == "LAB")
        .map(|(id, _)| id)
        .unwrap();
    // Destroy the battle lab before any of its planned walls go up.
    sim.despawn_entity_for_test(lab_id);
    // `find_node(-1)` prunes the orphaned wall nodes so the AI never starts them
    // and they cannot block future tech rings or revive on later power plants.
    assert_eq!(
        crate::sim::ai_base_building::find_node(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            sim.map.overlay_grid.as_ref(),
            &rules,
            owner,
            -1,
            Some(&registry),
        ),
        None,
        "orphaned wall nodes are pruned by the base planner"
    );
    let wall = rules.building_type_index("WALL").unwrap();
    assert!(
        sim.houses[&owner]
            .base_plan()
            .nodes()
            .iter()
            .all(|node| node.type_or_control != wall),
        "no orphaned wall nodes remain in the base plan"
    );
    // Any wall already finishing in the yard is abandoned rather than placed
    // elsewhere in the base.
    assert_eq!(build(&mut sim, &rules, "WALL", Some(&registry)), None);
    assert!(
        walls_anywhere(&sim, &registry).is_empty(),
        "no stray wall placed anywhere after lab at {at:?} was destroyed"
    );
    // Placing a Power Plant on the old lab's spot does not resurrect walls,
    // and rebuilding a Battle Lab on the same site can still plan its ring.
    sim.spawn_object("POWR", "Russians", at.0 as u16, at.1 as u16, 0, &rules)
        .unwrap();
    assert_eq!(build(&mut sim, &rules, "WALL", Some(&registry)), None);
    assert!(walls_anywhere(&sim, &registry).is_empty());
    let new_at = build(&mut sim, &rules, "LAB", Some(&registry)).expect("rebuilt lab stands");
    assert!(
        sim.houses[&owner]
            .base_plan()
            .nodes()
            .iter()
            .any(|node| node.type_or_control == wall),
        "rebuilt lab at {new_at:?} schedules its fresh wall ring cleanly"
    );
}

#[test]
fn broken_filled_tech_wall_rebuilds_on_its_ring_cell_not_elsewhere() {
    let rules = tech_rules();
    let registry = wall_registry();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    let at = build(&mut sim, &rules, "LAB", Some(&registry)).expect("the lab stands");
    let wall = rules.building_type_index("WALL").unwrap();
    let corner = (at.0 - 1, at.1 - 1);
    // Simulate a filled wall node whose overlay was destroyed while the lab survives.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![BasePlanNode {
            type_or_control: wall,
            packed_cell: pack_base_plan_cell(corner.0, corner.1),
            filled: true,
            retry_count: 0,
        }]);
    let found = crate::sim::ai_base_building::find_node(
        &sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.houses,
        sim.map.overlay_grid.as_ref(),
        &rules,
        owner,
        -1,
        Some(&registry),
    );
    assert_eq!(found, Some(0), "live lab keeps the wall node replannable");
    assert_eq!(
        unpack_base_plan_cell(sim.houses[&owner].base_plan().nodes()[0].packed_cell),
        (corner.0 as i16, corner.1 as i16),
        "replanning preserves the planned ring cell"
    );
    build(&mut sim, &rules, "WALL", Some(&registry)).expect("replacement wall stands");
    assert_eq!(walls_anywhere(&sim, &registry), BTreeSet::from([corner]));
}

#[test]
fn wall_ring_checks_prerequisites_and_phobos_clean_wall_node() {
    let base = "[AI]\nBuildConst=YARD\nBuildRefinery=REFN\nBuildWeapons=WEAP\nBuildTech=LAB\n\
         ConcreteWalls=WALL\nAIBaseSpacing=1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n[AircraftTypes]\n[VehicleTypes]\n\
         [BuildingTypes]\n0=YARD\n1=WEAP\n2=LAB\n3=BARR\n4=WALL\n\
         [YARD]\nStrength=1000\nCost=3000\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\n\
         [WEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nFactory=UnitType\nTechLevel=1\n\
         [LAB]\nStrength=500\nCost=2000\nPower=-100\nOwner=Americans,Russians\nTechLevel=1\n\
         [BARR]\nStrength=500\nCost=500\nFactory=InfantryType\nOwner=Americans,Russians\nTechLevel=1\n\
         [WALL]\nStrength=300\nCost=100\nWall=yes\nGuardRange=5\nInsignificant=yes\nBaseNormal=no\n\
         Owner=Americans,Russians\nPrerequisite=BARR\nTechLevel=1\n";
    let art = IniFile::from_str(
        "[YARD]\nFoundation=3x3\n[WEAP]\nFoundation=3x3\n[LAB]\nFoundation=3x3\n\
         [BARR]\nFoundation=2x2\n[WALL]\nFoundation=1x1\nToOverlay=WALL\n",
    );
    let rules =
        RuleSet::from_ini_with_fixed_art_for_test(&crate::sim::arena_fixture::clear_ground_ini(base), &art)
            .unwrap();
    let registry = wall_registry();
    let lab = rules.object("LAB").unwrap();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
        .unwrap();
    assert_eq!(
        plan_tech_walls(&mut sim, &rules, owner, lab, (30, 40), None, Some(&registry)),
        0,
        "cannot plan walls without barracks prerequisite"
    );
    sim.spawn_object("BARR", "Russians", 20, 20, 0, &rules)
        .unwrap();
    assert_eq!(
        plan_tech_walls(&mut sim, &rules, owner, lab, (30, 40), None, Some(&registry)),
        16,
        "plans walls once prerequisite stands"
    );

    // Under Phobos with [AI] AICleanWallNode=yes, a tech building without
    // ProtectWithWall=yes must not schedule walls that exit_building strips.
    let phobos_text = format!(
        "[General]\nPhobos=yes\n{}",
        base.replacen("[AI]\n", "[AI]\nAICleanWallNode=yes\n", 1)
    );
    let phobos_rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&phobos_text),
        &art,
    )
    .unwrap();
    let (mut sim, owner) = tech_arena(&phobos_rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("BARR", "Russians", 20, 20, 0, &phobos_rules)
        .unwrap();
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &phobos_rules)
        .unwrap();
    assert_eq!(
        plan_tech_walls(
            &mut sim,
            &phobos_rules,
            owner,
            phobos_rules.object("LAB").unwrap(),
            (30, 40),
            None,
            Some(&registry),
        ),
        0,
        "skips walls under Phobos AICleanWallNode when building lacks ProtectWithWall=yes"
    );
}

#[test]
fn wall_ring_refuses_impassable_ring2_and_service_building_doors() {
    let rules = tech_rules();
    let registry = wall_registry();
    let lab = rules.object("LAB").unwrap();
    // Blocked terrain on ring 2: no way round.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
        .unwrap();
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(34, 41)
        .unwrap()
        .ground_walk_blocked = true;
    assert_eq!(
        plan_tech_walls(&mut sim, &rules, owner, lab, (30, 40), None, Some(&registry)),
        0,
        "blocked ring-2 terrain rejects walling"
    );
    // Repair depot within CORE_GAP: its service pad counts as a door/dock.
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    sim.spawn_object("LAB", "Russians", 30, 40, 0, &rules)
        .unwrap();
    sim.spawn_object("DEPOT", "Russians", 35, 40, 0, &rules)
        .unwrap();
    assert_eq!(
        plan_tech_walls(&mut sim, &rules, owner, lab, (30, 40), None, Some(&registry)),
        0,
        "repair depot near lab rejects walling"
    );
}

#[test]
fn later_factory_moves_away_from_existing_tech_walls() {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    // Reserve a planned site for BARR right next to an existing wall of ours.
    let barr_idx = rules.building_type_index("BARR").unwrap();
    stamp_walls(&mut sim, owner, &[(34, 34), (35, 34), (36, 34)]);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(vec![BasePlanNode {
            type_or_control: barr_idx,
            packed_cell: pack_base_plan_cell(34, 35),
            filled: false,
            retry_count: 0,
        }]);
    let at = build(&mut sim, &rules, "BARR", None).expect("barracks stands");
    let ring = ring_cells(at, (2, 2), 1);
    assert!(
        !ring.contains(&(34, 34)) && !ring.contains(&(35, 34)) && !ring.contains(&(36, 34)),
        "barracks at {at:?} moved away from existing tech walls"
    );
}

#[test]
fn building_upgrade_is_not_a_tech_building() {
    let text = "[BuildingTypes]\n0=HOST\n1=UPGR\n\
         [HOST]\nStrength=500\nCost=500\nPower=200\nUpgrades=1\n\
         [UPGR]\nStrength=200\nCost=200\nPower=-10\nPowersUpBuilding=HOST\n";
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(text),
        &IniFile::from_str("[HOST]\nFoundation=2x2\n[UPGR]\nFoundation=1x1\n"),
    )
    .unwrap();
    assert!(!is_tech_building(rules.object("UPGR").unwrap()));
}

#[test]
fn mobile_base_normal_provider_adds_a_tech_site_box() {
    let rules = tech_rules_with_mobile_base(true);
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 0);
    sim.spawn_object("TANK", "Russians", 12, 10, 0, &rules)
        .unwrap();
    let ty = rules.object("LAB").unwrap();
    let test = OpenSiteTest {
        bounds: sim.playfield_bounds(),
        placement_depth: sim.object_placement_scope_depth(),
        substrate: &sim.substrate,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        debug_tools: &sim.debug_tools,
        alliances: &sim.house_alliances,
        houses: &sim.houses,
        map: &sim.map,
        terrain: sim.map.resolved_terrain.as_ref().unwrap(),
        rules: &rules,
        owner,
        ty,
    };
    let boxes = super::build_area_provider_boxes(&test, super::foundation_size(ty));
    // LAB is 3x3 with Adjacent=3: one cell at (12,10) yields x 6..=16,
    // y 4..=14 in the pack's (min_x, max_x, min_y, max_y) convention.
    assert!(boxes.contains(&(6, 16, 4, 14)), "{boxes:?}");
}

#[test]
fn other_capturable_superweapons_do_not_get_airport_cover() {
    let rules = tech_rules();
    let silo = rules.object("SILO").unwrap();
    assert!(silo.needs_engineer && silo.base_normal && silo.super_weapon.is_some());
    assert!(!super::provides_paradrop(&rules, silo));
}

fn oil_rules() -> RuleSet {
    tech_rules_with_extra(
        false,
        "[Water]\nFloat=100%\n[BuildingTypes]\n16=PUMP\n17=BONUS\n18=RICH\n\
        [PUMP]\nStrength=800\nNeedsEngineer=yes\nBaseNormal=yes\nProduceCashAmount=20\nProduceCashDelay=100\n\
        [BONUS]\nStrength=800\nNeedsEngineer=yes\nBaseNormal=yes\nProduceCashStartup=1000\n\
        [RICH]\nStrength=800\nNeedsEngineer=no\nBaseNormal=yes\nProduceCashAmount=100\nProduceCashDelay=100\n",
    )
}

#[test]
fn a_second_barracks_and_a_tower_can_cover_a_remote_derrick() {
    let rules = oil_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    let barracks = rules.object("BARR").unwrap();
    let tower = rules.object("PILL").unwrap();
    remember_enemy_base(&mut sim, owner, (61, 31));
    sim.spawn_object("PUMP", "Russians", 51, 31, 0, &rules)
        .unwrap();
    assert!(tech_site(&sim, &rules, owner, barracks).unwrap().0 < 41);
    sim.spawn_object("BARR", "Russians", 30, 36, 0, &rules)
        .unwrap();
    let post = tech_site(&sim, &rules, owner, barracks).expect("room behind the derrick");
    assert!(post.0 < 51 && distance((post.0.into(), post.1.into()), (51, 31)) <= 8);
    assert!(
        super::preferred_site(&sim.open_site_test(&rules, owner, barracks).unwrap(), false).unwrap().0 < 41
    );
    assert!(tech_site(&sim, &rules, owner, tower).is_none());
    assert_eq!(
        build(&mut sim, &rules, "BARR", None),
        Some((post.0.into(), post.1.into()))
    );
    // A second derrick farther forward must wait for its own post.
    let id = sim
        .substrate
        .entities
        .iter_sorted()
        .find(|(_, e)| e.position.rx() == post.0 as u16 && e.position.ry() == post.1 as u16)
        .unwrap()
        .0;
    use crate::sim::game_entity::EntityStoreFixtures;
    sim.substrate
        .entities
        .finish_building_construction_for_test(id);
    sim.entity_mut_for_test(id)
        .unwrap()
        .set_building_online_for_test(true);
    sim.spawn_object("PUMP", "Russians", 61, 31, 0, &rules)
        .unwrap();
    assert!(tech_site(&sim, &rules, owner, barracks).unwrap().0 < 41);
    assert!(tech_site(&sim, &rules, owner, rules.object("AA").unwrap()).is_none());
    assert!(tech_site(&sim, &rules, owner, rules.object("PROTECTED").unwrap()).unwrap().0 < 41);
    assert!(super::preferred_site(&sim.open_site_test(&rules, owner, tower).unwrap(), false).is_none());
    let front = tech_site(&sim, &rules, owner, tower).unwrap();
    assert!((52..=56).contains(&front.0), "{front:?}");
    assert_eq!(
        build(&mut sim, &rules, "PILL", None),
        Some((front.0.into(), front.1.into()))
    );
    assert!(tech_site(&sim, &rules, owner, tower).is_none());
}

#[test]
fn income_posts_require_recurring_cash_distance_and_a_quiet_home() {
    let rules = oil_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    let barracks = rules.object("BARR").unwrap();
    let at = |s: &Simulation| place_at_income_post(&s.open_site_test(&rules, owner, barracks)?, true);
    remember_enemy_base(&mut sim, owner, (60, 31));
    sim.spawn_object("BARR", "Russians", 30, 36, 0, &rules)
        .unwrap();
    sim.spawn_object("BONUS", "Russians", 51, 16, 0, &rules)
        .unwrap();
    sim.spawn_object("RICH", "Russians", 51, 45, 0, &rules)
        .unwrap();
    sim.spawn_object("PUMP", "Russians", 49, 31, 0, &rules)
        .unwrap();
    assert_eq!(at(&sim), None);
    sim.spawn_object("PUMP", "Russians", 51, 31, 0, &rules)
        .unwrap();
    assert!(at(&sim).is_some());
    let enemy = sim.interner.get("Americans").unwrap();
    let type_id = sim.interner.get("WEAP").unwrap();
    let state = sim
        .houses
        .get_mut(&owner)
        .unwrap()
        .vera_commander_mut()
        .unwrap();
    state.memory.objects.insert(
        900_002,
        Remembered {
            owner: enemy,
            type_id,
            cell: (32, 33),
            hp: 100,
            seen: 0,
            building: false,
            lost: false,
            cargo: vec![],
        },
    );
    assert_eq!(at(&sim), None);
    sim.session.set_binary_frame_for_test(RAID_FRAMES + 1);
    assert!(at(&sim).is_some());
}

#[test]
fn no_barracks_when_only_the_far_bank_has_room_behind_the_derrick() {
    let rules = oil_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    remember_enemy_base(&mut sim, owner, (61, 31));
    sim.spawn_object("BARR", "Russians", 30, 36, 0, &rules)
        .unwrap();
    sim.spawn_object("PUMP", "Russians", 51, 31, 0, &rules)
        .unwrap();
    let at = |s: &Simulation| place_at_income_post(&s.open_site_test(&rules, owner, rules.object("BARR")?)?, true);
    assert!(at(&sim).is_some());
    crate::sim::arena_fixture::flood(&mut sim, &rules, 64, (0..64).map(|y| (50, y)));
    assert_eq!(at(&sim), None);
}

#[test]
fn cover_a_forward_airport_only_after_guarding_home() {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 5000);
    remember_enemy_base(&mut sim, owner, (60, 31));
    sim.spawn_object("AIRPORT", "Russians", 49, 31, 0, &rules).unwrap();
    sim.spawn_object("AA", "Russians", 31, 35, 0, &rules).unwrap();
    sim.spawn_object("AA", "Russians", 47, 32, 0, &rules).unwrap();
    let tower = rules.object_in_category(crate::rules::object_type::ObjectCategory::Building, "PILL").unwrap();
    assert!(tech_site(&sim, &rules, owner, tower).is_none());
    sim.spawn_object("PILL", "Russians", 34, 31, 0, &rules).unwrap();
    let protected = rules.object("PROTECTED").unwrap();
    assert!(protected.is_base_defense && protected.super_weapon.is_some());
    assert!(tech_site(&sim, &rules, owner, protected).unwrap().0 < 41);
    let site = tech_site(&sim, &rules, owner, tower).unwrap();
    assert!(site.0 > 49 && site.0 <= 54);
    sim.spawn_object("PILL", "Russians", site.0 as u16, site.1 as u16, 0, &rules).unwrap();
    assert!(tech_site(&sim, &rules, owner, tower).is_none());
}

#[test]
fn a_second_yard_does_not_pull_industry_to_the_front() {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    let front = sim
        .spawn_object("YARD", "Russians", 49, 30, 0, &rules)
        .unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .anchor_base_plan((50, 31));
    let lab = rules.object("LAB").unwrap();
    let scene = read_scene(&sim, &rules, owner, lab).unwrap();
    assert_eq!(scene.center, (30, 30));
    remember_enemy_base(&mut sim, owner, (61, 31));
    let lab_at = build(&mut sim, &rules, "LAB", None).unwrap();
    assert!(distance(lab_at, (30, 30)) < distance(lab_at, (49, 30)));
    // The second yard becomes the core once its industry overtakes home.
    sim.spawn_object("WEAP", "Russians", 49, 36, 0, &rules)
        .unwrap();
    sim.spawn_object("REFN", "Russians", 47, 22, 0, &rules)
        .unwrap();
    assert_eq!(
        read_scene(&sim, &rules, owner, lab).unwrap().center,
        (49, 30)
    );
    sim.despawn_entity_for_test(front);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .anchor_base_plan((28, 28));
    assert_eq!(
        read_scene(&sim, &rules, owner, lab).unwrap().center,
        (28, 28)
    );
}

#[test]
fn a_forward_yard_faces_a_recent_land_raider_with_a_matching_tower() {
    let rules = tech_rules_with_extra(
        false,
        "[InfantryTypes]\n0=RAIDER\n1=SNIPER\n2=ATSEA\n[ATSEA]\nStrength=120\nSpeed=4\nPrimary=GUN\nLandTargeting=2\n[Warheads]\n0=AP\n\
         [RAIDER]\nStrength=100\nSpeed=5\nPrimary=GUN\n\
         [SNIPER]\nStrength=120\nSpeed=4\nPrimary=LONG\n[LONG]\nDamage=10\nRange=12\nWarhead=AP\n",
    );
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    sim.spawn_object("YARD", "Russians", 49, 30, 0, &rules)
        .unwrap();
    let enemy = sim.interner.get("Americans").unwrap();
    let tower = rules.object("PILL").unwrap();
    let pick = |sim: &Simulation| tech_site(sim, &rules, owner, tower);
    assert_eq!(pick(&sim), None);
    let mut contact = Remembered {
        owner: enemy,
        type_id: sim.interner.get("SNIPER").unwrap(),
        cell: (59, 31),
        hp: 100,
        seen: 0,
        building: false,
        lost: false,
        cargo: vec![],
    };
    let remember = |sim: &mut Simulation, c: &Remembered| {
        sim.vera_commander_mut(owner)
            .unwrap()
            .memory
            .objects
            .insert(900_002, c.clone());
    };
    remember(&mut sim, &contact);
    assert_eq!(pick(&sim), None);
    contact.type_id = sim.interner.get("ATSEA").unwrap();
    remember(&mut sim, &contact);
    assert_eq!(pick(&sim), None);
    contact.type_id = sim.interner.get("RAIDER").unwrap();
    contact.lost = true;
    remember(&mut sim, &contact);
    assert_eq!(pick(&sim), None);
    contact.lost = false;
    sim.session.set_binary_frame_for_test(RAID_FRAMES + 1);
    remember(&mut sim, &contact);
    assert_eq!(pick(&sim), None);
    contact.seen = sim.session.battle_frame();
    remember(&mut sim, &contact);
    let site = pick(&sim).expect("a counter next to the outpost");
    assert!(site.0 > 51 && site.0 <= 55, "{site:?}");
    assert_eq!(
        admits(
            &sim,
            &rules,
            owner,
            tower,
            (i32::from(site.0), i32::from(site.1))
        ),
        Some(site)
    );
    assert!(tech_site(&sim, &rules, owner, rules.object("PROTECTED").unwrap()).unwrap().0 < 41);
    let guard = sim
        .spawn_object("PILL", "Russians", site.0 as u16, site.1 as u16, 0, &rules)
        .unwrap();
    assert_eq!(pick(&sim), None);
    sim.entity_mut_for_test(guard)
        .unwrap()
        .set_building_online_for_test(false);
    assert!(pick(&sim).is_some());
}

#[test]
fn outpost_cover_must_reach_each_attackers_side_and_acquire_its_target() {
    let rules = tech_rules_with_extra(
        false,
        "[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [InfantryTypes]\n0=RAIDER\n[RAIDER]\nStrength=100\nSpeed=5\nPrimary=GUN\n\
         [VehicleTypes]\n0=MINER\n[MINER]\nStrength=300\nSpeed=4\nPrimary=GUN\nHarvester=yes\n\
         [BuildingTypes]\n16=POST\n17=MANUAL\n\
         [POST]\nStrength=500\nIsBaseDefense=yes\nCanBeOccupied=yes\nAntiInfantryValue=10\nPrimary=GUN\n\
         [MANUAL]\nStrength=500\nIsBaseDefense=yes\nCanPassiveAquire=no\nAntiInfantryValue=10\nPrimary=GUN\n\
         [PILL]\nAntiArmorValue=10\n",
    );
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    let enemy = sim.interner.get("Americans").unwrap();
    let tower = rules.object("PILL").unwrap();
    let pick = |sim: &Simulation| tech_site(sim, &rules, owner, tower);
    sim.spawn_object("YARD", "Russians", 49, 30, 0, &rules)
        .unwrap();
    sim.spawn_object("PILL", "Russians", 42, 30, 0, &rules)
        .unwrap();
    let remember = |sim: &mut Simulation, id, ty: &str, cell| {
        let type_id = sim.interner.get(ty).unwrap();
        sim.vera_commander_mut(owner)
            .unwrap()
            .memory
            .objects
            .insert(
                id,
                Remembered {
                    owner: enemy,
                    type_id,
                    cell,
                    hp: 100,
                    seen: 0,
                    building: false,
                    lost: false,
                    cargo: vec![],
                },
            );
    };
    remember(&mut sim, 900_010, "RAIDER", (46, 31));
    assert_eq!(pick(&sim), None);
    // The tower could damage this vehicle, but a miner does not qualify
    // as a raider when a tower is ordered or when it is placed.
    assert!(crate::sim::ai_tower_caps::yard_gun(
        &rules, tower, rules.object("MINER").unwrap(),
    ));
    remember(&mut sim, 900_011, "MINER", (55, 31));
    assert_eq!(pick(&sim), None);
    for (ty, y) in [("POST", 28), ("MANUAL", 34)] {
        assert!(!crate::sim::ai_tower_caps::yard_gun(
            &rules,
            rules.object(ty).unwrap(),
            rules.object("RAIDER").unwrap()
        ));
        sim.spawn_object(ty, "Russians", 54, y, 0, &rules).unwrap();
    }
    remember(&mut sim, 900_012, "RAIDER", (55, 31));
    let east = pick(&sim).expect("the western gun cannot reach the second raider");
    assert!(east.0 >= 52 && east.0 <= 55, "{east:?}");
    sim.spawn_object("PILL", "Russians", east.0 as u16, east.1 as u16, 0, &rules)
        .unwrap();
    assert_eq!(pick(&sim), None);
}

#[test]
fn a_short_gun_cannot_cover_a_distant_firing_line_from_the_yard() {
    let rules = tech_rules_with_extra(
        false,
        "[InfantryTypes]\n0=RAIDER\n[RAIDER]\nStrength=100\nSpeed=5\nPrimary=LongGun\n\
         [Warheads]\n0=AP\n[LongGun]\nDamage=10\nRange=7\nWarhead=AP\n\
         [BuildingTypes]\n16=SHORT\n[SHORT]\nStrength=300\nCost=100\nIsBaseDefense=yes\nAntiInfantryValue=10\nPrimary=ShortGun\nAdjacent=4\n\
         [ShortGun]\nDamage=10\nRange=1\nWarhead=AP\n[PILL]\nAdjacent=4\n",
    );
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    let yard = sim
        .spawn_object("YARD", "Russians", 49, 30, 0, &rules)
        .unwrap();
    let unit = sim.interner.get("RAIDER").unwrap();
    let enemy = sim.interner.get("Americans").unwrap();
    let short = rules.object("SHORT").unwrap();
    let long = rules.object("PILL").unwrap();
    let from = (61, 31);
    let raids = crate::sim::ai_tower_caps::yard_raiders(
        &sim.substrate.entities,
        &sim.interner,
        &rules,
        owner,
        (30, 30),
        sim.substrate.entities.get(yard).unwrap(),
        std::iter::once((unit, from)),
    );
    assert_eq!(raids[0].approach, (58, 31));
    assert_eq!(sim.yard_tower_site(&rules, owner, short, &raids[0]), None);
    let cell = sim.yard_tower_site(&rules, owner, long, &raids[0]).unwrap();
    sim.vera_commander_mut(owner)
        .unwrap()
        .memory
        .objects
        .insert(
            8004,
            Remembered {
                owner: enemy,
                type_id: unit,
                cell: from,
                hp: 100,
                seen: 0,
                building: false,
                lost: false,
                cargo: vec![],
            },
        );
    assert_eq!(tech_site(&sim, &rules, owner, short), None);
    assert_eq!(tech_site(&sim, &rules, owner, long), Some(cell));
    assert!((53..=55).contains(&cell.0));
}

#[test]
fn an_outpost_gun_must_clear_the_minimum_range_of_a_usable_weapon() {
    let rules = tech_rules_with_extra(
        false,
        "[InfantryTypes]\n0=RAIDER\n[RAIDER]\nStrength=100\nSpeed=5\nPrimary=LongGun\n\
         [Warheads]\n0=AP\n1=NoEffect\n[LongGun]\nDamage=10\nRange=7\nWarhead=AP\n\
         [BuildingTypes]\n16=MORTAR\n17=MIXED\n18=FORCED\n19=SWITCH\n\
         [MORTAR]\nStrength=300\nIsBaseDefense=yes\nAntiInfantryValue=10\nPrimary=SiegeGun\nAdjacent=4\n\
         [MIXED]\nStrength=300\nIsBaseDefense=yes\nAntiInfantryValue=10\nPrimary=SiegeGun\nSecondary=GUN\nAdjacent=4\n\
         [FORCED]\nStrength=300\nIsBaseDefense=yes\nAntiInfantryValue=10\nLandTargeting=2\nPrimary=SiegeGun\nSecondary=GUN\nAdjacent=4\n\
         [SWITCH]\nStrength=300\nIsBaseDefense=yes\nAntiInfantryValue=10\nPrimary=OtherGun\nSecondary=GUN\nAdjacent=4\n\
         [OtherGun]\nDamage=10\nMinimumRange=10\nRange=12\nWarhead=NoEffect\n\
         [NoEffect]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [SiegeGun]\nDamage=10\nMinimumRange=10\nRange=12\nWarhead=AP\n",
    );
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    let yard = sim
        .spawn_object("YARD", "Russians", 49, 30, 0, &rules)
        .unwrap();
    let unit = sim.interner.get("RAIDER").unwrap();
    let raids = |sim: &Simulation| {
        crate::sim::ai_tower_caps::yard_raiders(
            &sim.substrate.entities,
            &sim.interner,
            &rules,
            owner,
            (30, 30),
            sim.substrate.entities.get(yard).unwrap(),
            std::iter::once((unit, (61, 31))),
        )
    };
    let mortar = rules.object("MORTAR").unwrap();
    let mixed = rules.object("MIXED").unwrap();
    let raid = raids(&sim)[0];
    assert_eq!(raid.approach, (58, 31));
    assert_eq!(sim.yard_tower_site(&rules, owner, mortar, &raid), None);
    sim.spawn_object("MORTAR", "Russians", 54, 31, 0, &rules)
        .unwrap();
    assert_eq!(raids(&sim).len(), 1);
    // Range alone never switches an ordinary two-weapon building.
    assert_eq!(sim.yard_tower_site(&rules, owner, mixed, &raid), None);
    let mixed_id = sim
        .spawn_object("MIXED", "Russians", 54, 30, 0, &rules)
        .unwrap();
    assert_eq!(raids(&sim).len(), 1);
    let forced = rules.object("FORCED").unwrap();
    let at = sim.yard_tower_site(&rules, owner, forced, &raid).unwrap();
    let switch = rules.object("SWITCH").unwrap();
    assert_eq!(sim.yard_tower_site(&rules, owner, switch, &raid), Some(at));
    let forced_id = sim
        .spawn_object("FORCED", "Russians", at.0 as u16, at.1 as u16, 0, &rules)
        .unwrap();
    assert!(raids(&sim).is_empty());
    // Cross-check the prediction with the combat choices on this ground.
    let other_id = sim
        .spawn_object("SWITCH", "Russians", 53, 31, 0, &rules)
        .unwrap();
    let enemy_id = sim
        .spawn_object("RAIDER", "Americans", 58, 31, 0, &rules)
        .unwrap();
    let entities = &sim.substrate.entities;
    for (id, ty, expected) in [
        (mixed_id, mixed, 0),
        (forced_id, forced, 1),
        (other_id, switch, 1),
    ] {
        use crate::sim::combat::{TargetKind, combat_weapon};
        let (slot, gun) = entities.get_in_hot_slot(id).unwrap();
        let target = TargetKind::Entity(enemy_id);
        let (index, _) = combat_weapon::select_weapon_against(
            &rules,
            gun,
            ty,
            &combat_weapon::attacker_facts(gun, entities.mission_at(slot), ty),
            Some(&target),
            entities,
            &sim.terrain_objects,
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            Some(&sim.house_alliances),
        )
        .unwrap();
        assert_eq!(index, expected, "{}", ty.id);
    }
}

#[test]
fn missile_cover_places_a_legal_tower_on_the_incoming_side_only() {
    let rules = tech_rules_with_extra(
        false,
        "[VehicleTypes]\n0=SHIP\n1=HEAVYSHIP\n[AircraftTypes]\n0=ROCKET\n1=HEAVYROCKET\n\
         [HEAVYSHIP]\nStrength=800\nNaval=yes\nPrimary=Launch\nSpawns=HEAVYROCKET\nSpawnsNumber=2\n\
         [HEAVYROCKET]\nStrength=50\nMissileSpawn=yes\nSpawned=yes\nArmor=special_2\n\
         [Warheads]\n0=INTERCEPT\n[INTERCEPT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,0%\n\
         [SHIP]\nStrength=800\nNaval=yes\nCost=2000\nPrimary=Launch\nSpawns=ROCKET\nSpawnsNumber=2\n\
         [ROCKET]\nStrength=50\nMissileSpawn=yes\nSpawned=yes\n\
         [Launch]\nSpawner=yes\nRange=50000\nProjectile=Shot\n[Shot]\nAG=yes\n\
         [BuildingTypes]\n16=INTERCEPTOR\n\
         [INTERCEPTOR]\nStrength=400\nCost=800\nAntiAirValue=10\nIsBaseDefense=yes\nPrimary=AAWeapon\nOwner=Russians\nTechLevel=1\n\
         [AAWeapon]\nDamage=50\nRange=50000\nProjectile=AirShot\nWarhead=INTERCEPT\n[AirShot]\nAA=yes\nAG=no\n",
    );
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 8000);
    let tower = rules.object("INTERCEPTOR").unwrap();
    let site = |sim: &Simulation| tech_site(sim, &rules, owner, tower);
    let mut ship = Remembered {
        owner: sim.interner.get("Americans").unwrap(),
        type_id: sim.interner.get("SHIP").unwrap(),
        cell: (u16::MAX, u16::MAX),
        hp: 60,
        building: false,
        seen: 0,
        lost: false,
        cargo: vec![],
    };
    let report = |sim: &mut Simulation, ship: &Remembered| {
        sim.vera_commander_mut(owner)
            .unwrap()
            .memory
            .objects
            .insert(8001, ship.clone());
    };
    report(&mut sim, &ship);
    assert_eq!(site(&sim), None);
    ship.cell = (58, 30);
    let ordinary = ship.type_id;
    ship.type_id = sim.interner.get("HEAVYSHIP").unwrap();
    report(&mut sim, &ship);
    assert_eq!(
        site(&sim),
        None,
        "this gun cannot intercept the armored payload"
    );
    ship.type_id = ordinary;
    report(&mut sim, &ship);
    let (x, y) = site(&sim).expect("open site between the yard and incoming missiles");
    assert!(x > 32, "{x},{y}");
    assert_eq!(
        admits(&sim, &rules, owner, tower, (i32::from(x), i32::from(y))),
        Some((x, y))
    );
    ship.lost = true;
    report(&mut sim, &ship);
    assert_eq!(site(&sim), None);
    ship.lost = false;
    report(&mut sim, &ship);
    let guards = [10, 15].map(|x| {
        sim.spawn_object("INTERCEPTOR", "Russians", x, 10, 0, &rules)
            .unwrap()
    });
    assert_eq!(site(&sim), None);
    sim.entity_mut_for_test(guards[0])
        .unwrap()
        .set_building_online_for_test(false);
    assert!(site(&sim).is_some());
}

#[test]
fn a_remote_rear_provider_can_win_for_a_lab_or_explosive_generator() {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    sim.spawn_object("POWR", "Russians", 7, 31, 0, &rules).unwrap();
    for name in ["LAB", "REACTOR", "VAULT"] {
        let ty = rules.object(name).unwrap();
        let site = tech_site(&sim, &rules, owner, ty).unwrap();
        assert!(site.0 < 11, "{name} on the exposed side at {site:?}");
    }
}

#[test]
fn superweapons_use_the_rear_even_with_a_defense_flag() {
    let rules = tech_rules();
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    sim.spawn_object("POWR", "Russians", 7, 31, 0, &rules).unwrap();
    for name in ["SILO","PROTECTED"] {
        let weapon = rules.object(name).unwrap();
        assert!(weapon.super_weapon.is_some());
        let at = tech_site(&sim,&rules,owner,weapon).unwrap();
        assert!(at.0<11,"{name} at {at:?}");
    }
}

#[test]
fn an_oversized_build_radius_only_searches_the_map() {
    let rules = tech_rules_with_extra(false, "[LAB]\nAdjacent=2147483647\n");
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    let lab = rules.object("LAB").unwrap();
    assert_eq!(lab.adjacent, i32::MAX);
    let site = tech_site(&sim, &rules, owner, lab).expect("a legal site");
    assert_eq!(
        admits(&sim, &rules, owner, lab, (i32::from(site.0), i32::from(site.1))),
        Some(site)
    );
}

#[test]
fn aircraft_production_and_land_service_use_open_rear_sites() {
    let rules = tech_rules_with_extra(false,
        "[BuildingTypes]\n16=STRIP\n17=PAD\n18=WORKS\n\
         [STRIP]\nStrength=600\nFactory=AircraftType\n[PAD]\nStrength=500\nUnitReload=yes\n\
         [WORKS]\nStrength=600\nUnitRepair=yes\n");
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    for name in ["STRIP", "PAD", "WORKS", "DEPOT"] {
        let mut ty = rules.object(name).unwrap().clone();
        let at = tech_site(&sim, &rules, owner, &ty).expect(name);
        assert!(at.0 < 31, "{name} at {at:?}");
        assert!(!is_tech_building(&ty));
        ty.naval = true;
        assert!(tech_site(&sim, &rules, owner, &ty).is_none());
    }
    let mut former = rules.object("WORKS").unwrap().clone();
    former.unit_repair = false;
    former.power = 200;
    // Switching to power production removes the repair access constraint,
    // but the same site risk still matters.
    assert!(tech_site(&sim, &rules, owner, &former).unwrap().0 < 31);
    former.is_base_defense = true;
    assert!(tech_site(&sim, &rules, owner, &former).is_none());
}

#[test]
fn a_rear_provider_across_water_is_only_useful_to_aircraft() {
    let rules = tech_rules_with_extra(false, "[BuildingTypes]\n16=STRIP\n[STRIP]\nStrength=600\nFactory=AircraftType\n");
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    sim.spawn_object("POWR", "Russians", 7, 31, 0, &rules).unwrap();
    crate::sim::arena_fixture::flood(&mut sim, &rules, 64, (0..64).map(|y| (16, y)));
    let at = |name| tech_site(&sim, &rules, owner, rules.object(name).unwrap()).unwrap().0;
    for name in ["DEPOT", "BARR", "WEAP"] {
        assert!(at(name) > 16, "{name}");
    }
    assert!(at("STRIP") < 16);
}

#[test]
fn a_known_gun_covers_the_nearest_edge_even_behind_the_base() {
    let fire = LandFire { guns: vec![((10, 31), 12)], size: (3, 3) };
    assert!(fire.covers((22, 30)));
    assert!(!fire.covers((23, 30)));
    let rules = tech_rules_with_extra(false,
        "[BuildingTypes]\n16=HELIPAD\n[HELIPAD]\nStrength=400\nHelipad=yes\nNumberOfDocks=2\nPower=10\n");
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10_000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    assert!(tech_site(&sim, &rules, owner, rules.object("HELIPAD").unwrap()).unwrap().0 < 31);
}

#[test]
fn inland_power_and_labs_respect_a_remapped_carriers_actual_launch_range() {
    for (land, child, reach) in [(0, 0, true), (1, 0, false), (0, 1, false)] {
        let rules = tech_rules_with_extra(false, &format!(
            "[VehicleTypes]\n0=DECK\n[AircraftTypes]\n0=PAYLOAD\n\
             [DECK]\nNaval=yes\nStrength=900\nPrimary=Flight\nSpawns=PAYLOAD\nSpawnsNumber=3\nLandTargeting={land}\n\
             [PAYLOAD]\nStrength=50\nLandTargeting={child}\nSpawned=yes\nMissileSpawn=yes\n\
             [Flight]\nDamage=60\nWarhead=HE\nSpawner=yes\nRange=25\nProjectile=Guided\n[Guided]\nAG=yes\n"
        ));
        let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10000);
        water_north(&mut sim, owner, 11);
        let ship = Remembered {
            owner: sim.interner.get("Americans").unwrap(),
            type_id: sim.interner.get("DECK").unwrap(),
            cell: (31, 8), hp: 900, building: false, seen: 0, lost: false, cargo: vec![],
        };
        sim.vera_commander_mut(owner).unwrap().memory.objects.insert(9300, ship);
        let lab = rules.object("LAB").unwrap();
        let shore = read_scene(&sim, &rules, owner, lab).unwrap().shore.unwrap();
        assert_eq!(shore.range >= 25, reach);
        assert_eq!(shore.exposure((30, 29), (3, 3)) > 0, reach);
        let power = tech_site(&sim, &rules, owner, rules.object("POWR").unwrap());
        if reach {
            assert!(power.unwrap().1 > 31);
        }
    }
}

#[test]
fn dock_ranking_balances_ore_shore_and_immediate_fire() {
    let scene = Scene {
        center: (30, 30),
        shore: Some(Shore::read((0, 0), (64, 64), 25, |_, y| y < 10)),
        ..Default::default()
    };
    let dock = |row, value| crate::sim::ai_ore_sites::Candidate {
        site: (30, row), center: (31, row + 1), value, yard_level: 0,
    };
    let admit = |c: &crate::sim::ai_ore_sites::Candidate| {
        (c.site.1 > 12).then_some((30, c.site.1 as i16))
    };
    let mut guns = LandFire { guns: vec![], size: (3, 3) };
    let pick = |guns: &LandFire, value| {
        ranked_dock(&scene, guns, &[dock(12, 5000), dock(20, 1000), dock(35, value)], (3, 3), admit)
    };
    assert_eq!(pick(&guns, 980), Some(((30, 35), 980)));
    assert_eq!(pick(&guns, 600), Some(((30, 20), 1000)));
    guns.guns.push(((32, 22), 6));
    assert_eq!(pick(&guns, 600), Some(((30, 35), 600)));
    assert_eq!(ranked_dock(&scene, &guns, &[dock(20, 900)], (3, 3), admit), Some(((30, 20), 900)));
    assert_eq!(ranked_dock(&scene, &guns, &[dock(12, 900)], (3, 3), admit), None);
}

#[test]
fn a_defended_shore_can_beat_an_exposed_inland_front() {
    let scene = Scene {
        center: (31, 32), threats: vec![(56, 32)], defenses: vec![(22, 23)],
        shore: Some(Shore::read((0, 0), (64, 64), 20, |_, y| y < 12)),
        ..Default::default()
    };
    let guns = LandFire { guns: vec![], size: (3, 3) };
    let value = |at| placement_score(&scene, &guns, at, guns.size, false);
    assert!(value((21, 21)) > value((45, 33)));
    assert!(value((21, 33)) > value((21, 21)));
}

#[test]
fn production_and_utilities_share_rear_sites_without_losing_their_roles() {
    let rules = tech_rules_with_extra(false,
        "[BuildingTypes]\n16=HALL\n17=SHOP\n18=SALVAGE\n19=BACKUP\n\
         [HALL]\nStrength=900\nFactory=InfantryType\n[SHOP]\nStrength=800\nFactory=UnitType\n\
         [SALVAGE]\nStrength=600\nGrinding=yes\n[BACKUP]\nStrength=300\nPower=100\n");
    let (mut sim, owner) = tech_arena(&rules, AiProfile::Adaptive, 10000);
    remember_enemy_base(&mut sim, owner, (58, 31));
    for name in ["WEAP", "BARR", "HALL", "SHOP", "SALVAGE", "BACKUP", "POWR", "LAB", "PROTECTED"] {
        let ty = rules.object(name).unwrap();
        let site = tech_site(&sim, &rules, owner, ty).expect(name);
        assert!(site.0 < 31, "{name} at {site:?}");
    }
    for name in ["PILL", "REFN", "YARD", "WALL"] {
        assert!(tech_site(&sim, &rules, owner, rules.object(name).unwrap()).is_none(), "{name}");
    }
}
