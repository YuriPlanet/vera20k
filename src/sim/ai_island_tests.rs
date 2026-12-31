//! VERA AI on maps where its land army reaches no enemy: `IslandFactories=`
//! caps its war factories, `IslandDefenses=` its base defenses until an enemy
//! lands, and `SafeFactorySites=` keeps its factories out of the reach of the
//! enemy ships it knows of.

use super::*;
use crate::rules::vera_ai::AiProfile;
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell};
use crate::sim::commander_state::Remembered;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::world::{FrameEffects, Simulation};

fn island_rules() -> RuleSet {
    use crate::sim::arena_fixture::clear_ground_ini;
    let text = "[AI]\nBuildConst=GACNST\nBuildWeapons=GAWEAP\nAIBaseSpacing=1\n\
         [General]\nShipyard=GAYARD\n[Clear]\nFloat=0%\n[Water]\nFloat=100%\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SHELL]\nAG=yes\n[FLAK]\nAA=yes\nAG=no\n\
         [Cannon]\nDamage=100\nROF=60\nRange=8\nWarhead=AP\nProjectile=SHELL\n\
         [Gun]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [Missile]\nDamage=50\nROF=30\nRange=9\nWarhead=AP\nProjectile=FLAK\n\
         [Torpedo]\nDamage=100\nROF=60\nRange=8\nWarhead=AP\nProjectile=SHELL\n\
         [VehicleTypes]\n0=DEST\n1=MTNK\n2=HARV\n3=SUBM\n\
         [DEST]\nStrength=600\nCost=1000\nSpeed=6\nNaval=yes\nMovementZone=Water\nTechLevel=1\nOwner=Americans,Russians\nPrimary=Cannon\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=6\nTechLevel=1\nOwner=Americans,Russians\nPrimary=Gun\n\
         [SUBM]\nStrength=600\nCost=1000\nSpeed=6\nNaval=yes\nMovementZone=Water\nLandTargeting=1\nTechLevel=1\nOwner=Americans,Russians\nPrimary=Torpedo\n\
         [HARV]\nStrength=600\nCost=1400\nSpeed=4\nHarvester=yes\nTechLevel=1\nOwner=Americans,Russians\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nTechLevel=1\nOwner=Americans,Russians\nPrimary=Gun\n\
         [BuildingTypes]\n0=GACNST\n1=GAWEAP\n2=GAPILL\n3=NASAM\n4=GAYARD\n5=YAGGUN\n6=CAOILD\n[CAOILD]\nStrength=1000\nNeedsEngineer=yes\nBaseNormal=yes\n\
         [GACNST]\nStrength=1000\nCost=3000\nSight=8\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nFoundation=3x3\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=GACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\nFoundation=3x3\n\
         [GAPILL]\nStrength=400\nCost=500\nOwner=Americans,Russians\nIsBaseDefense=yes\nTechLevel=1\nFoundation=1x1\nPrimary=Gun\n\
         [NASAM]\nStrength=400\nCost=700\nOwner=Americans,Russians\nIsBaseDefense=yes\nTechLevel=1\nFoundation=1x1\nPrimary=Missile\n\
         [GAYARD]\nStrength=1000\nCost=1000\nOwner=Americans,Russians\nPrerequisite=GACNST\nNaval=yes\nWaterBound=yes\nFactory=UnitType\nTechLevel=1\n\
         [YAGGUN]\nStrength=400\nCost=1000\nOwner=Americans,Russians\nIsBaseDefense=yes\nTechLevel=1\nFoundation=1x1\nPrimary=Gun\nSecondary=Missile\n";
    RuleSet::from_ini(&clear_ground_ini(text)).unwrap()
}

/// A 64-cell arena where the Russians, playing `profile` at Hard with
/// `credits`, hold a construction yard at (20, 32); the Americans are their
/// enemy. With `island`, its commander knows its land army reaches no enemy.
fn island_arena(
    rules: &RuleSet,
    profile: AiProfile,
    credits: i32,
    island: Option<bool>,
) -> (Simulation, InternedId, InternedId) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 3, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.get("Russians").unwrap();
    let enemy = sim.interner.get("Americans").unwrap();
    {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(profile, rules, 0, 0);
        house.set_base_center_for_test(Some((20, 32)));
        house.anchor_base_plan((20, 32));
        house.economy_mut().add_credits(credits);
    }
    sim.spawn_object("GACNST", "Russians", 20, 32, 0, rules)
        .unwrap();
    if let Some(state) = sim.vera_commander_mut(owner) {
        state.army.land_reach = island.map(|island| !island);
    }
    (sim, owner, enemy)
}

/// `enemy`'s `name` the commander saw at `cell` on `seen`.
fn remember(
    sim: &mut Simulation,
    owner: InternedId,
    enemy: InternedId,
    id: u64,
    name: &str,
    cell: (u16, u16),
    seen: u32,
) {
    let type_id = sim.interner.get(name).unwrap();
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
                seen,
                building: false,
                lost: false,
                cargo: Vec::new(),
            },
        );
}

fn node(type_or_control: i32, cell: (i32, i32), filled: bool) -> BasePlanNode {
    BasePlanNode {
        type_or_control,
        packed_cell: if cell == (0, 0) {
            0
        } else {
            pack_base_plan_cell(cell.0, cell.1)
        },
        filled,
        retry_count: 0,
    }
}

fn choose(sim: &mut Simulation, rules: &RuleSet, owner: InternedId) {
    choose_building(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &mut sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        owner,
        None,
    );
}

#[test]
fn island_factories_caps_war_factories_only_where_no_land_way_is_known() {
    let rules = island_rules();
    for (profile, island, expected) in [
        (AiProfile::Adaptive, Some(true), Some(2)),
        (AiProfile::Adaptive, Some(false), None),
        (AiProfile::Adaptive, None, None),
        // A historical commander keeps the key off.
        (AiProfile::Vera, Some(true), None),
        (AiProfile::Original, Some(true), None),
    ] {
        let (sim, owner, _) = island_arena(&rules, profile, 0, island);
        assert_eq!(
            island_factories(&sim.houses[&owner], &rules),
            expected,
            "{profile:?} island {island:?}"
        );
    }
}

/// With two war factories standing and money to spare, VERA AI plans a
/// third on a land map; on an island, none.
#[test]
fn on_an_island_vera_ai_plans_no_third_war_factory() {
    let rules = island_rules();
    let yard = rules.building_type_index("GACNST").unwrap();
    let weap = rules.building_type_index("GAWEAP").unwrap();
    let planned = |island: bool| {
        let (mut sim, owner, _) = island_arena(&rules, AiProfile::Adaptive, 100_000, Some(island));
        sim.spawn_object("GAWEAP", "Russians", 26, 32, 0, &rules)
            .unwrap();
        sim.spawn_object("GAWEAP", "Russians", 14, 32, 0, &rules)
            .unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .base_plan_mut()
            .set_nodes_for_test(vec![
                node(yard, (20, 32), true),
                node(weap, (26, 32), true),
                node(weap, (14, 32), true),
            ]);
        choose(&mut sim, &rules, owner);
        sim.houses[&owner]
            .base_plan()
            .nodes()
            .iter()
            .filter(|node| node.type_or_control == weap)
            .count()
    };
    assert_eq!(planned(false), 3, "a land map: a third war factory");
    assert_eq!(planned(true), 2, "an island: two in all");
}

#[test]
fn only_land_units_seen_lately_by_the_base_count_as_landed() {
    let rules = island_rules();
    let landed = |name: &str, cell: (u16, u16), seen: u32, lost: bool| {
        let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
        remember(&mut sim, owner, enemy, 900, name, cell, seen);
        sim.vera_commander_mut(owner)
            .unwrap()
            .memory
            .objects
            .get_mut(&900)
            .unwrap()
            .lost = lost;
        let commander = sim.houses[&owner].vera_commander().unwrap();
        landed_lately(
            &sim.substrate,
            &sim.interner,
            &rules,
            commander,
            owner,
            2000,
        )
    };
    // The yard stands at (20, 32).
    assert!(landed("MTNK", (27, 32), 2000, false));
    assert!(landed("E1", (20, 40), 200, false));
    assert!(!landed("MTNK", (29, 32), 2000, false), "9 cells away");
    assert!(!landed("MTNK", (27, 32), 199, false), "seen too long ago");
    assert!(!landed("MTNK", (27, 32), 2000, true), "lost from there");
    assert!(!landed("DEST", (24, 32), 2000, false), "a ship");
    assert!(!landed("HARV", (24, 32), 2000, false), "a miner");
}

#[test]
fn anti_aircraft_defenses_do_not_count_as_ground_defenses() {
    let rules = island_rules();
    assert!(ground_defense(&rules, rules.object("GAPILL").unwrap()));
    assert!(!ground_defense(&rules, rules.object("NASAM").unwrap()));
    assert!(
        ground_defense(&rules, rules.object("YAGGUN").unwrap()),
        "it hits the ground as well as aircraft"
    );
    assert!(!ground_defense(&rules, rules.object("GAWEAP").unwrap()));
}

/// The base plan: the yard, `pills` defenses `ground` and `sams`
/// anti-aircraft defenses standing, an open defense slot, then a war
/// factory. Whether its next building is that war factory (the slot waits).
fn defense_slot_waits(
    rules: &RuleSet,
    profile: AiProfile,
    island: bool,
    ground: &str,
    pills: i32,
    sams: i32,
    landing: Option<(u16, u16)>,
) -> bool {
    let yard = rules.building_type_index("GACNST").unwrap();
    let weap = rules.building_type_index("GAWEAP").unwrap();
    let pill = rules.building_type_index(ground).unwrap();
    let sam = rules.building_type_index("NASAM").unwrap();
    let (mut sim, owner, enemy) = island_arena(rules, profile, 100_000, Some(island));
    let mut nodes = vec![node(yard, (20, 32), true)];
    for i in 0..pills + sams {
        let (name, ty) = if i < pills {
            (ground, pill)
        } else {
            ("NASAM", sam)
        };
        let x = 14 + 2 * i;
        sim.spawn_object(name, "Russians", x as u16, 28, 0, rules)
            .unwrap();
        nodes.push(node(ty, (x, 28), true));
    }
    nodes.push(node(-1, (0, 0), false));
    nodes.push(node(weap, (0, 0), false));
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_plan_mut()
        .set_nodes_for_test(nodes);
    if let Some(cell) = landing {
        remember(&mut sim, owner, enemy, 900, "MTNK", cell, 0);
    }
    choose(&mut sim, rules, owner);
    sim.houses[&owner].ai_production().building_choice == weap
}

/// On an island, with six defenses that do not hit aircraft standing and no
/// enemy landed, VERA AI adds no defense however much money it holds; an
/// enemy at its base, a land map or anti-aircraft defenses in the count let
/// the slot go ahead, as does the key off.
#[test]
fn on_an_island_vera_ai_stops_adding_defenses_until_an_enemy_lands() {
    let rules = island_rules();
    let adaptive = AiProfile::Adaptive;
    assert!(defense_slot_waits(
        &rules, adaptive, true, "GAPILL", 6, 0, None
    ));
    assert!(defense_slot_waits(
        &rules, adaptive, true, "GAPILL", 7, 0, None
    ));
    assert!(!defense_slot_waits(
        &rules, adaptive, true, "GAPILL", 5, 0, None
    ));
    assert!(
        !defense_slot_waits(&rules, adaptive, true, "GAPILL", 5, 3, None),
        "anti-aircraft defenses do not count"
    );
    assert!(
        defense_slot_waits(&rules, adaptive, true, "YAGGUN", 6, 0, None),
        "defenses that also hit aircraft count"
    );
    assert!(
        !defense_slot_waits(&rules, adaptive, true, "GAPILL", 6, 0, Some((24, 32))),
        "an enemy tank landed by the yard"
    );
    assert!(
        !defense_slot_waits(&rules, adaptive, false, "GAPILL", 6, 0, None),
        "a land map"
    );
    assert!(
        !defense_slot_waits(&rules, AiProfile::Vera, true, "GAPILL", 6, 0, None),
        "a historical commander keeps the key off"
    );
}

#[test]
fn a_ship_reaches_as_far_as_its_longest_ground_weapon() {
    let rules = island_rules();
    assert_eq!(ground_reach(&rules, rules.object("DEST").unwrap()), 8);
    assert_eq!(ground_reach(&rules, rules.object("NASAM").unwrap()), 0);
}

fn safe_site(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
    site: (i16, i16),
) -> Option<(i16, i16)> {
    safe_factory_site(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.house_alliances,
        &sim.houses,
        &sim.map,
        rules,
        owner,
        rules.object(name).unwrap(),
        site,
    )
}

/// Whether a war factory's foundation at `site` lies beyond `reach` cells of
/// `cell`.
fn beyond(site: (i16, i16), cell: (u16, u16), reach: i32) -> bool {
    let rules = island_rules();
    let (width, height) =
        crate::sim::ai_base_site::foundation_size(rules.object("GAWEAP").unwrap());
    let (x, y) = (i32::from(site.0), i32::from(site.1));
    let (cx, cy) = (i32::from(cell.0), i32::from(cell.1));
    let dx = (x - cx).max(cx - (x + width - 1)).max(0);
    let dy = (y - cy).max(cy - (y + height - 1)).max(0);
    dx * dx + dy * dy > reach * reach
}

#[test]
fn a_war_factory_under_a_known_ship_s_guns_moves_out_of_its_reach() {
    let rules = island_rules();
    let ship = (32, 32);
    let site = (26, 31);
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    assert_eq!(
        safe_site(&sim, &rules, owner, "GAWEAP", site),
        None,
        "no ship known"
    );
    remember(&mut sim, owner, enemy, 900, "DEST", ship, 0);
    let moved = safe_site(&sim, &rules, owner, "GAWEAP", site).expect("a safer site");
    assert!(
        beyond(moved, ship, 10),
        "{moved:?} lies beyond the ship's 8 cells and 2"
    );
    // Out of its reach already, a building that is not a factory, or a tank
    // in the ship's place: the site stands.
    assert_eq!(safe_site(&sim, &rules, owner, "GAWEAP", (12, 31)), None);
    assert_eq!(safe_site(&sim, &rules, owner, "GAPILL", site), None);
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    remember(&mut sim, owner, enemy, 900, "MTNK", ship, 0);
    assert_eq!(
        safe_site(&sim, &rules, owner, "GAWEAP", site),
        None,
        "not a ship"
    );
    // A ship lost from its last place, or the key off: the site stands.
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    remember(&mut sim, owner, enemy, 900, "DEST", ship, 0);
    sim.vera_commander_mut(owner)
        .unwrap()
        .memory
        .objects
        .get_mut(&900)
        .unwrap()
        .lost = true;
    assert_eq!(safe_site(&sim, &rules, owner, "GAWEAP", site), None, "lost");
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Vera, 0, Some(true));
    remember(&mut sim, owner, enemy, 900, "DEST", ship, 0);
    assert_eq!(
        safe_site(&sim, &rules, owner, "GAWEAP", site),
        None,
        "key off"
    );
}

/// A ship that may not fire at land (`LandTargeting=1`, a submarine) moves
/// a naval yard out of its reach, but not a war factory on land.
#[test]
fn a_ship_that_may_not_fire_at_land_moves_only_naval_yards() {
    let rules = island_rules();
    assert_eq!(rules.object("SUBM").unwrap().land_targeting, 1);
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    remember(&mut sim, owner, enemy, 900, "SUBM", (32, 32), 0);
    assert_eq!(
        safe_site(&sim, &rules, owner, "GAWEAP", (26, 31)),
        None,
        "a war factory on land stays"
    );
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        64,
        (0..64u16).flat_map(|y| (23..64u16).map(move |x| (x, y))),
    );
    remember(&mut sim, owner, enemy, 900, "SUBM", (30, 40), 0);
    assert!(
        safe_site(&sim, &rules, owner, "GAYARD", (23, 36)).is_some(),
        "a naval yard on the water moves"
    );
}

/// The war factory the yard finished: where it goes up.
fn built_war_factory(sim: &mut Simulation, rules: &RuleSet) -> (i16, i16) {
    let yard = sim
        .substrate
        .entities
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GACNST")
        .map(|(id, _)| id)
        .unwrap();
    let product = sim
        .construct_object_limbo_at_height(
            "GAWEAP",
            "Russians",
            0,
            0,
            0,
            0,
            rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
    let exit = exit_building(
        sim,
        rules,
        yard,
        product,
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(exit, BuildingExit::Placed);
    let factory = sim.substrate.entities.get(product).unwrap();
    (factory.position.rx() as i16, factory.position.ry() as i16)
}

/// The war factory VERA AI builds goes up out of the reach of an enemy
/// ship it knows of next to where its base would put it; a historical
/// commander's goes there as before.
#[test]
fn the_war_factory_vera_ai_builds_goes_up_out_of_known_ships_reach() {
    let rules = island_rules();
    let (mut sim, _, _) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    let usual = built_war_factory(&mut sim, &rules);
    // West of where its base puts it, the yard between: the far side of the
    // yard lies out of the ship's reach.
    let ship = ((i32::from(usual.0) - 6) as u16, usual.1 as u16);
    assert!(!beyond(usual, ship, 10));
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    remember(&mut sim, owner, enemy, 900, "DEST", ship, 0);
    let moved = built_war_factory(&mut sim, &rules);
    assert!(
        beyond(moved, ship, 10),
        "{moved:?} lies beyond the ship's reach, not at {usual:?}"
    );
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Vera, 0, Some(true));
    remember(&mut sim, owner, enemy, 900, "DEST", ship, 0);
    assert_eq!(built_war_factory(&mut sim, &rules), usual);
    // A submarine there may not fire at land: the war factory goes up where
    // its base puts it.
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    remember(&mut sim, owner, enemy, 900, "SUBM", ship, 0);
    assert_eq!(built_war_factory(&mut sim, &rules), usual, "a submarine");
}

/// A naval yard VERA AI would put on the water within a known ship's reach
/// goes to a water site out of it.
#[test]
fn a_naval_yard_under_a_known_ship_s_guns_moves_out_of_its_reach() {
    let rules = island_rules();
    assert!(rules.shipyard_types.iter().any(|id| id == "GAYARD"));
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 0, Some(true));
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        64,
        (0..64u16).flat_map(|y| (23..64u16).map(move |x| (x, y))),
    );
    let ship = (30, 40);
    let site = (23, 36);
    remember(&mut sim, owner, enemy, 900, "DEST", ship, 0);
    let moved = safe_site(&sim, &rules, owner, "GAYARD", site).expect("a water site out of reach");
    assert!(i32::from(moved.0) >= 23, "{moved:?} on the water");
    let (width, height) =
        crate::sim::ai_base_site::foundation_size(rules.object("GAYARD").unwrap());
    let (x, y) = (i32::from(moved.0), i32::from(moved.1));
    let dx = (x - 30).max(30 - (x + width - 1)).max(0);
    let dy = (y - 40).max(40 - (y + height - 1)).max(0);
    assert!(dx * dx + dy * dy > 100, "{moved:?} out of the ship's reach");
}

#[test]
fn a_derrick_can_open_a_different_sea_from_the_first_yard() {
    let rules = island_rules();
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 6000, Some(true));
    crate::sim::arena_fixture::flood(&mut sim, &rules, 64,
        (0..64u16).flat_map(|y| (23..31u16).chain(45..60u16).map(move |x| (x,y))));
    sim.spawn_object("GAYARD", "Russians", 24, 32, 0, &rules).unwrap();
    sim.spawn_object("CAOILD", "Russians", 44, 32, 0, &rules).unwrap();
    remember(&mut sim, owner, enemy, 900, "DEST", (55, 48), 0);
    let ty = rules.object("GAYARD").unwrap();
    let choose = |sim: &Simulation| {
        let test = sim.open_site_test(&rules, owner, ty)?;
        let memory = sim.houses.get(&owner)?.vera_commander().map(|c| &c.memory);
        shore_yard_site(&test, false, memory)
    };
    let (at, useful) = choose(&sim).expect("open water at the derrick");
    assert!(useful && at.0 >= 45, "should prefer the unserved sea at the derrick, got {at:?}");
    sim.spawn_object("GAYARD", "Russians", at.0 as u16, at.1 as u16, 0, &rules).unwrap();
    assert!(!choose(&sim).is_some_and(|(_, useful)| useful));

    let memory = std::mem::take(&mut sim.vera_commander_mut(owner).unwrap().memory);
    let plan = |capacity| crate::sim::commander_bridge::planned_sea(
        &sim, &rules, owner, ty, capacity, &memory);
    assert_ne!(plan(false), Some(true));
    assert_eq!(plan(true), Some(true));
}

#[test]
fn a_second_yard_covers_a_different_shore_of_the_same_sea() {
    let rules = island_rules();
    let (mut sim, owner, enemy) = island_arena(&rules, AiProfile::Adaptive, 10000, Some(true));
    // A peninsula with connected water on both sides. The first yard is
    // closer to the base than the far shore, even after leaving room for a dock.
    crate::sim::arena_fixture::flood(
        &mut sim, &rules, 64,
        (0..64u16).flat_map(|y| (0..64u16).filter(move |&x| x < 11 || x > 22 || y < 5)
            .map(move |x| (x, y))),
    );
    sim.spawn_object("GAYARD", "Russians", 24, 32, 0, &rules).unwrap();
    sim.spawn_object("CAOILD", "Russians", 11, 32, 0, &rules).unwrap();
    remember(&mut sim, owner, enemy, 900, "DEST", (45, 48), 0);
    let yard = rules.object("GAYARD").unwrap();
    let choose = |sim: &Simulation| {
        let test = sim.open_site_test(&rules, owner, yard).unwrap();
        let memory = &sim.houses.get(&owner).unwrap().vera_commander().unwrap().memory;
        shore_yard_site(&test, true, Some(memory)).unwrap()
    };
    let (at, useful) = choose(&sim);
    assert!(useful && at.0 < 11, "second yard should spread out, got {at:?}");
    remember(&mut sim, owner, enemy, 901, "DEST", (7, 32), 0);
    let (at, _) = choose(&sim);
    assert!(at.0 > 22, "keep the safe site if the other shore is under fire, got {at:?}");
}
