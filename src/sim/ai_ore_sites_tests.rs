//! `RefineryAtOre=`: VERA AI's new refinery goes by the ore no refinery of
//! it serves yet, in reach of its yards; the base's own search places it
//! otherwise, and for every other house, the historical commanders included.

use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::miner::ResourceType;
use crate::sim::tiberium::test_support::{place_tiberium_on_map, tiberium_rules_text};
use crate::sim::world::Simulation;

fn ore_rules() -> RuleSet {
    use crate::sim::arena_fixture::clear_ground_ini;
    let text = format!(
        "[AI]\nBuildConst=GACNST\nBuildRefinery=GAREFN\nBuildWeapons=GAWEAP\nAIBaseSpacing=1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=GACNST\n1=GAREFN\n2=GAWEAP\n3=OIL\n4=OUTPOST\n5=RELAY\n6=DECOR\n[RELAY]\nStrength=500\nBaseNormal=yes\nFoundation=2x2\n[DECOR]\nStrength=500\nBaseNormal=no\nFoundation=2x2\n[OUTPOST]\nStrength=1000\nBaseNormal=yes\nNeedsEngineer=yes\nUnitRepair=yes\nFoundation=2x2\n[OIL]\nStrength=1000\nBaseNormal=yes\nNeedsEngineer=yes\nProduceCashAmount=20\nFoundation=2x2\n\
         [GACNST]\nStrength=1000\nCost=3000\nSight=8\nOwner=Americans,Russians\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nFoundation=3x3\n\
         [GAREFN]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=GACNST\nRefinery=yes\nAIBuildThis=yes\nTechLevel=1\nFoundation=3x3\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nOwner=Americans,Russians\nPrerequisite=GACNST\nFactory=UnitType\nAIBuildThis=yes\nTechLevel=1\nFoundation=3x3\n{}",
        tiberium_rules_text()
    );
    let ini = clear_ground_ini(&text);
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &ini).unwrap()
}

/// A 64-cell arena where the Russians, playing `profile` at Hard, hold a
/// yard at (20, 32) and a war factory at (24, 32), with ore fields of 25
/// full cells centred on each of `fields`.
fn ore_arena(
    rules: &RuleSet,
    profile: AiProfile,
    fields: &[(u16, u16)],
) -> (Simulation, InternedId) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 3, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.get("Russians").unwrap();
    {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(profile, rules, 0, 0);
        house.set_base_center_for_test(Some((20, 32)));
        house.anchor_base_plan((20, 32));
    }
    sim.spawn_object("GACNST", "Russians", 20, 32, 0, rules)
        .unwrap();
    sim.spawn_object("GAWEAP", "Russians", 24, 32, 0, rules)
        .unwrap();
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(64, 64));
    for &(fx, fy) in fields {
        for y in fy - 2..=fy + 2 {
            for x in fx - 2..=fx + 2 {
                place_tiberium_on_map(&mut sim, (x, y), ResourceType::Ore, 11);
            }
        }
    }
    (sim, owner)
}

fn ore_site(sim: &Simulation, rules: &RuleSet, owner: InternedId) -> Option<(i16, i16)> {
    crate::sim::ai_base_building::refinery_ore_site(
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
        rules.object("GAREFN").unwrap(),
        super::SITE_MIN_VALUE,
        None,
    )
}

/// The middle cell of a 3x3 refinery whose top-left cell is `site`.
fn middle(site: (i16, i16)) -> (i32, i32) {
    (i32::from(site.0) + 1, i32::from(site.1) + 1)
}

fn distance_sq(a: (i32, i32), b: (u16, u16)) -> i32 {
    let (dx, dy) = (a.0 - i32::from(b.0), a.1 - i32::from(b.1));
    dx * dx + dy * dy
}

#[test]
fn vera_ai_puts_its_refinery_by_the_ore_its_refineries_do_not_serve() {
    let rules = ore_rules();
    let (east, south) = ((31, 31), (20, 42));
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[east, south]);
    assert!(
        sim.houses[&owner].plays_commander(),
        "VERA AI plays the commander"
    );
    let site = ore_site(&sim, &rules, owner).expect("a site by the ore");
    let first = if distance_sq(middle(site), east) <= distance_sq(middle(site), south) {
        east
    } else {
        south
    };
    assert!(
        distance_sq(middle(site), first) <= 7 * 7,
        "the refinery's middle {:?} lies within 7 cells of the field at {first:?}",
        middle(site)
    );
    // That field is served once a refinery stands there: the next goes by the other.
    sim.spawn_object(
        "GAREFN",
        "Russians",
        site.0 as u16,
        site.1 as u16,
        0,
        &rules,
    )
    .unwrap();
    let other = if first == east { south } else { east };
    let next = ore_site(&sim, &rules, owner).expect("a site by the other field");
    assert!(
        distance_sq(middle(next), other) <= 7 * 7,
        "the next refinery {:?} goes by the field no refinery serves, {other:?}",
        middle(next)
    );
}

#[test]
fn without_ore_in_reach_or_for_other_ais_the_base_places_the_refinery() {
    let rules = ore_rules();
    // Ore farther than 20 cells from the yard, and none near it.
    let (sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[(52, 10)]);
    assert_eq!(
        ore_site(&sim, &rules, owner),
        None,
        "no ore in reach: the base's own search"
    );
    // Original AI keeps the base's search.
    let (sim, owner) = ore_arena(&rules, AiProfile::Original, &[(31, 31)]);
    assert_eq!(
        ore_site(&sim, &rules, owner),
        None,
        "Original AI places it as gamemd does"
    );
    // So does a historical commander (`RefineryAtOre=no` in vera_ai.ini).
    let (sim, owner) = ore_arena(&rules, AiProfile::Vera, &[(31, 31)]);
    assert!(sim.houses[&owner].plays_commander());
    assert_eq!(
        ore_site(&sim, &rules, owner),
        None,
        "a historical commander places it as before"
    );
}

#[test]
fn completed_outpost_refinery_waits_for_its_yard_or_yields_the_queue() {
    use crate::sim::ai_base_building::{BuildingExit, exit_building};
    use crate::sim::commander_state::OutpostRefinery;
    let rules = ore_rules();
    let goal = (49, 26);
    let (mut arena, owner) = ore_arena(&rules, AiProfile::Adaptive, &[(31, 31), goal]);
    let sim = &mut arena;
    let yard = sim
        .substrate
        .entities
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GACNST")
        .map(|(id, _)| id)
        .unwrap();
    let product = sim
        .construct_object_limbo_at_height(
            "GAREFN",
            "Russians",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let exit = |sim: &mut Simulation| {
        exit_building(
            sim,
            &rules,
            yard,
            product,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
    };
    let set = |sim: &mut Simulation, wanted| {
        let state = sim
            .houses
            .get_mut(&owner)
            .unwrap()
            .vera_commander_mut()
            .unwrap();
        state.outpost_refinery = Some(OutpostRefinery {
            goal,
            product: Some(product),
            since: 0,
        });
        state.wanted_building = wanted;
    };
    set(sim, None);
    let mut timed = sim.clone();
    // A replay has no live reservation. It must still wait and then give
    // up on the same frames as the yard that recorded these decisions.
    let mut viewer = sim.clone();
    timed.begin_action_capture().unwrap();
    viewer.play_computer_inputs().unwrap();
    assert!(viewer.houses[&owner].vera_commander().is_none());
    for (frame, expected) in [(1199, BuildingExit::TryLater), (1200, BuildingExit::Failed)] {
        timed.session.set_binary_frame_for_test(frame);
        viewer.session.set_binary_frame_for_test(frame);
        assert_eq!(exit(&mut timed), expected);
        let tape = timed.take_frame_actions().computers;
        assert!(!tape.is_empty());
        viewer.queue_computer_inputs(&tape).unwrap();
        assert_eq!(exit(&mut viewer), expected);
        viewer.check_computer_inputs().unwrap();
    }
    // An out-of-map destination from a saved trip cannot overflow the distance check.
    timed
        .vera_commander_mut(owner)
        .unwrap()
        .outpost_refinery
        .as_mut()
        .unwrap()
        .goal = (u16::MAX, u16::MAX);
    assert_eq!(exit(&mut timed), BuildingExit::Failed);
    assert_eq!(exit(sim), BuildingExit::TryLater);
    set(sim, rules.building_type_index("GAWEAP"));
    assert_eq!(exit(sim), BuildingExit::Failed);
    set(sim, None);
    // The 3x3 yard must clear the ore starting at x = 47.
    sim.spawn_object("GACNST", "Russians", 44, 25, 0, &rules)
        .unwrap();
    // Separate the expansion from a rich, legal home field. Every
    // point on this small island lies within reach from the coast.
    let mut island = sim.clone();
    crate::sim::arena_fixture::flood(&mut island, &rules, 64,
        (39..=56).flat_map(|x| [(x, 18), (x, 34)])
            .chain((18..=34).flat_map(|y| [(39, y), (56, y)])));
    // Installing the water grid replaces the land types. Restore both
    // fields so the test has a real choice between the island and home.
    for (fx, fy) in [(31, 31), goal] {
        for y in fy - 2..=fy + 2 {
            for x in fx - 2..=fx + 2 {
                place_tiberium_on_map(&mut island, (x, y), ResourceType::Ore, 11);
            }
        }
    }
    island.vera_commander_mut(owner).unwrap().army.naval_reach = Some(true);
    assert!(ore_site(&island, &rules, owner).is_some());
    assert_eq!(exit(&mut island), BuildingExit::Placed);
    let dock = &island.substrate.entities.get(product).unwrap().position;
    assert!((40..=53).contains(&dock.rx()) && (19..=31).contains(&dock.ry()));
    assert_eq!(exit(sim), BuildingExit::Placed);
    let pos = &sim.substrate.entities.get(product).unwrap().position;
    assert!(distance_sq(middle((pos.rx() as i16, pos.ry() as i16)), goal) <= 100);
}

#[test]
fn the_outpost_refinery_has_its_own_candidate_budget() {
    let rules = ore_rules();
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[]);
    sim.spawn_object("GACNST", "Russians", 10, 10, 0, &rules)
        .unwrap();
    sim.spawn_object("GACNST", "Russians", 47, 49, 0, &rules)
        .unwrap();
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    // Ore generators around the two home yards outscore the lone one at
    // the new yard. The ordinary shortlist contains only the rich sites.
    let mut spawners = std::collections::BTreeSet::new();
    for x in (2..=33).step_by(3) {
        for y in (2..=45).step_by(3) {
            spawners.insert((x, y));
        }
    }
    spawners.insert((54, 50));
    let sites = super::OreSites::read(
        &super::OreWorld {
            entities: &sim.substrate.entities,
            interner: &sim.interner,
            terrain,
            overlays: sim.map.overlay_grid.as_ref(),
            spawners: &spawners,
            rules: &rules,
            harvest_zones: None,
        },
        owner,
    )
    .unwrap();
    let candidates = |goal| sites.candidates(terrain, (3, 3), super::SITE_MIN_VALUE, goal, None);
    let global = candidates(None);
    assert_eq!(global.len(), super::MOST_TRIES);
    assert!(global.iter().all(|c| c.value > super::SPAWNER_VALUE));
    let goal = (47, 49);
    assert!(global.iter().all(|c| distance_sq(c.site, goal) > 144));
    let local = candidates(Some(goal));
    assert!(local.iter().any(|c| c.value == super::SPAWNER_VALUE));
    assert!(local.iter().all(|c| distance_sq(c.site, goal) <= 144));
    assert!(candidates(Some((u16::MAX, u16::MAX))).is_empty());
}

#[test]
fn a_deferred_placement_cannot_delay_a_war_factory_in_playback() {
    use crate::sim::computer_inputs::HOLD_SITE;
    let rules = ore_rules();
    let (mut live, owner) = ore_arena(&rules, AiProfile::Adaptive, &[]);
    let product = live
        .construct_object_limbo_at_height(
            "GAWEAP",
            "Russians",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let mut viewer = live.clone();
    viewer.play_computer_inputs().unwrap();
    live.begin_action_capture().unwrap();
    live.computer_site(&rules, owner, product, |_| Some(HOLD_SITE));
    viewer
        .queue_computer_inputs(&live.take_frame_actions().computers)
        .unwrap();
    assert!(
        viewer
            .computer_site(&rules, owner, product, |_| panic!())
            .is_none()
    );
    assert!(viewer.check_computer_inputs().is_err());
}

/// The refinery a house's yard finished goes up at the site
/// `exit_building` gives it; its middle.
fn built_refinery_middle(sim: &mut Simulation, rules: &RuleSet) -> (i32, i32) {
    use crate::sim::ai_base_building::{BuildingExit, exit_building};
    let yard = sim
        .substrate
        .entities
        .iter_sorted()
        .find(|(_, entity)| sim.interner.resolve(entity.type_ref()) == "GACNST")
        .map(|(id, _)| id)
        .unwrap();
    let product = sim
        .construct_object_limbo_at_height(
            "GAREFN",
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
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(exit, BuildingExit::Placed);
    let refinery = sim.substrate.entities.get(product).unwrap();
    middle((refinery.position.rx() as i16, refinery.position.ry() as i16))
}

#[test]
fn the_refinery_vera_ai_builds_goes_up_by_the_ore() {
    let rules = ore_rules();
    let field = (31, 31);
    let (mut sim, _) = ore_arena(&rules, AiProfile::Adaptive, &[field]);
    let at = built_refinery_middle(&mut sim, &rules);
    assert!(
        distance_sq(at, field) <= 7 * 7,
        "VERA AI's refinery {at:?} goes up within 7 cells of the ore at {field:?}"
    );
    // A historical commander's goes where its base puts it, as before.
    let (mut sim, _) = ore_arena(&rules, AiProfile::Vera, &[field]);
    let before = built_refinery_middle(&mut sim, &rules);
    assert!(
        distance_sq(before, field) > 7 * 7,
        "the historical commander's refinery {before:?} goes where its base search puts it"
    );
}

#[test]
fn overlapping_yard_on_different_elevation_does_not_block_lower_yard() {
    let rules = ore_rules();
    let field = (36, 32);
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[field]);
    // Raise the older yard at (20, 32) onto a plateau (level 4) while a newer
    // expansion yard at (28, 32) stands on low ground (level 0) within 20
    // cells of both the older yard and the ore field.
    for y in 20..=35 {
        for x in 19..=23 {
            sim.map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap()
                .level = 4;
        }
    }
    sim.spawn_object("GACNST", "Russians", 28, 32, 0, &rules)
        .unwrap();
    let site = ore_site(&sim, &rules, owner)
        .expect("lower expansion yard still admits the low-ground ore site");
    assert!(
        distance_sq(middle(site), field) <= 7 * 7,
        "refinery {:?} goes by the low-ground ore field {field:?}",
        middle(site)
    );
}

#[test]
fn an_owned_derrick_opens_a_field_beyond_the_construction_yard() {
    let rules = ore_rules();
    let field = (54, 32);
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[field]);
    assert!(ore_site(&sim, &rules, owner).is_none());
    sim.spawn_object("OIL", "Russians", 47, 32, 0, &rules).unwrap();
    let site = ore_site(&sim, &rules, owner).unwrap();
    assert!(distance_sq(middle(site), field) <= 7 * 7);
}

#[test]
fn a_distant_tech_repair_outpost_can_host_a_refinery() {
    let rules = ore_rules();
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[(54, 32)]);
    sim.spawn_object("OUTPOST", "Russians", 47, 32, 0, &rules).unwrap();
    assert!(ore_site(&sim, &rules, owner).is_some());
}

#[test]
fn captured_build_area_counts_only_reachable_unserved_fringe_ore() {
    use super::{OreSites, OreWorld, ZoneMap};
    let rules = ore_rules();
    for kind in ["OUTPOST", "OIL"] {
        let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[(57, 32)]);
        // A little local ore and a much larger patch just beyond seven cells.
        place_tiberium_on_map(&mut sim, (52, 32), ResourceType::Ore, 5);
        let center = (46, 32);
        let ground = ZoneMap::new(vec![1; 64 * 64], None, 64, 64);
        let read = |sim: &Simulation| {
            OreSites::read(
                &OreWorld {
                    entities: &sim.substrate.entities,
                    interner: &sim.interner,
                    terrain: sim.map.resolved_terrain.as_ref().unwrap(),
                    overlays: sim.map.overlay_grid.as_ref(),
                    spawners: sim.terrain_objects.spawning_cells(),
                    rules: &rules,
                    harvest_zones: Some(&ground),
                },
                owner,
            )
            .unwrap()
        };
        assert_eq!(read(&sim).outpost_value(center, &ground), 0);
        sim.spawn_object(kind, "Russians", 42, 32, 0, &rules)
            .unwrap();
        let legal = ore_site(&sim, &rules, owner).expect("the outpost can serve this field");
        let sites = read(&sim);
        assert!(
            sites.value_at(middle(legal)) < super::SITE_MIN_VALUE,
            "the old radius alone should not qualify {legal:?}"
        );
        let funded = crate::sim::commander_bridge::refinery_field_best_value(
            &sim,
            &rules,
            owner,
            rules.object("GAREFN").unwrap(),
            super::SITE_MIN_VALUE,
        );
        assert!(
            funded.is_some(),
            "production must accept the placement opportunity"
        );
        assert!(sites.value_at(center) < super::SITE_MIN_VALUE);
        let worth = sites.outpost_value(center, &ground);
        assert!(worth >= super::SITE_MIN_VALUE);
        let split = ZoneMap::new(
            (0..64 * 64)
                .map(|i| if i % 64 >= 54 { 2 } else { 1 })
                .collect(),
            None,
            64,
            64,
        );
        assert_eq!(sites.outpost_value(center, &split), 0);
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let score = |goal, zones| {
            sites
                .candidates(terrain, (3, 3), super::SITE_MIN_VALUE, goal, zones)
                .into_iter()
                .find(|c| c.center == center)
                .map(|c| c.value)
        };
        assert_eq!(score(None, Some(&ground)), Some(worth));
        assert_eq!(score(None, None), None);
        assert_eq!(score(Some((45, 31)), Some(&ground)), None);

        // Another owned shore has ore inside the seven-cell circle.
        // Its ore must not inflate this offer, nor may its refinery cancel it.
        let banks = ZoneMap::new(
            (0..64 * 64)
                .map(|i| if i / 64 <= 28 { 2 } else { 1 })
                .collect(),
            None,
            64,
            64,
        );
        sim.spawn_object(kind, "Russians", 42, 24, 0, &rules)
            .unwrap();
        place_tiberium_on_map(&mut sim, (46, 26), ResourceType::Ore, 11);
        let both = read(&sim);
        assert!(both.value_at(center) > sites.value_at(center));
        assert_eq!(both.outpost_value(center, &banks), worth);
        sim.spawn_object("GAREFN", "Russians", 48, 24, 0, &rules)
            .unwrap();
        let served = read(&sim);
        assert_eq!(served.outpost_value(center, &ground), 0);
        assert_eq!(served.outpost_value(center, &banks), worth);
    }
}

#[test]
fn an_outpost_covering_one_field_does_not_cancel_a_separate_expansion() {
    use crate::sim::commander_bridge::{refinery_field_site, refinery_serves_ore};
    let rules = ore_rules();
    let nearby = (45, 33);
    let remote = (60, 32);
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[nearby, remote]);
    sim.spawn_object("OUTPOST", "Russians", 45, 29, 0, &rules).unwrap();
    let mut centers = Vec::new();
    refinery_field_site(
        &sim, &rules, owner, rules.object("GAREFN").unwrap(), super::SITE_MIN_VALUE,
        Some(&mut centers),
    )
    .unwrap();
    assert!(refinery_serves_ore(&centers, nearby));
    assert!(!refinery_serves_ore(&centers, remote));
    assert!(refinery_serves_ore(&[(50, 32)], (57, 32)));
    assert!(!refinery_serves_ore(&[(50, 32)], (58, 32)));
    assert!(!refinery_serves_ore(&[(50, 32)], remote));
}

#[test]
fn an_outpost_above_a_field_can_host_a_refinery_on_the_lower_ground() {
    use crate::sim::commander_bridge::{refinery_field_site, refinery_serves_ore};
    let field = (54, 32);
    for (anchor, provides_space) in [("OIL", true), ("OUTPOST", true), ("OIL", false)] {
        let mut rules = ore_rules();
        assert_eq!(rules.object("GAREFN").unwrap().foundation.dimensions(), (3, 3));
        assert_eq!(rules.object(anchor).unwrap().foundation.dimensions(), (2, 2));
        rules.object_mut_for_test(anchor).unwrap().base_normal = provides_space;
        let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[field]);
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        for y in 32..=33 {
            for x in 47..=48 {
                terrain.cell_mut_for_test(x, y).unwrap().level = 4;
            }
        }
        terrain.refresh_hot_cells();
        sim.spawn_object(anchor, "Russians", 47, 32, 0, &rules).unwrap();

        // The production and MCV planners must see the site that placement uses.
        let mut centers = Vec::new();
        let value = refinery_field_site(
            &sim,
            &rules,
            owner,
            rules.object("GAREFN").unwrap(),
            4_000,
            Some(&mut centers),
        );
        assert_eq!(value.is_some(), provides_space, "{anchor}");
        assert_eq!(refinery_serves_ore(&centers, field), provides_space);
        if provides_space {
            let at = built_refinery_middle(&mut sim, &rules);
            assert_eq!(centers[0], (at.0 as u16, at.1 as u16));
            assert!(distance_sq(at, field) <= 7 * 7);
        } else {
            assert!(ore_site(&sim, &rules, owner).is_none());
        }
    }
}

#[test]
fn arriving_refinery_keeps_its_space_while_a_factory_finishes() {
    use crate::sim::ai_base_building::near_pending_refinery;
    use crate::sim::commander_state::OutpostRefinery;
    let rules = ore_rules();
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[(49, 26)]);
    let state = sim.houses.get_mut(&owner).unwrap().vera_commander_mut().unwrap();
    state.outpost_refinery = Some(OutpostRefinery {
        goal: (49, 26),
        product: None,
        since: 100,
    });
    let reserved = |frame, ty, at| near_pending_refinery(
        &sim.houses, owner, frame, &rules, rules.object(ty).unwrap(), at,
    );
    assert!(reserved(160, "GAWEAP", (50, 30)));
    assert!(!reserved(160, "GAWEAP", (22, 30)));
    assert!(!reserved(160, "GAREFN", (50, 30)));
    assert!(!reserved(280, "GAWEAP", (50, 30)));
}

#[test]
fn a_surviving_build_radius_keeps_an_outlying_field_available() {
    let rules = ore_rules();
    for (building, available) in [("RELAY", true), ("DECOR", false)] {
        let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[(54, 32)]);
        sim.spawn_object(building, "Russians", 47, 32, 0, &rules).unwrap();
        assert_eq!(ore_site(&sim, &rules, owner).is_some(), available, "{building}");
    }
}

#[test]
fn two_nearby_refineries_leave_the_next_slot_to_a_different_ore_field() {
    let rules = ore_rules();
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[(20, 42)]);
    let first = ore_site(&sim, &rules, owner).unwrap();
    for x in [16, 24] {
        sim.spawn_object("GAREFN", "Russians", x, 35, 0, &rules).unwrap();
    }
    let zones = sim.zone_grid().unwrap().map_for(crate::rules::locomotor_type::MovementZone::Crusher).unwrap();
    let local = |at: (i16,i16)| {
        let cell = (at.0 as u16 + 1, at.1 as u16 + 1);
        [17, 25].into_iter().all(|x| crate::sim::commander_bridge::shared_refinery_area(zones, cell, (x,36)))
    };
    assert!(local(first));
    assert!(!ore_site(&sim, &rules, owner).is_some_and(local));
}

#[test]
fn an_old_refinery_node_needs_fresh_demand_after_the_opening_pair() {
    use crate::sim::ai_base_building::{BuildingExit, exit_building, find_node};
    let rules = ore_rules();
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[]);
    let index = rules.building_type_index("GAREFN").unwrap();
    sim.houses.get_mut(&owner).unwrap().base_plan_mut().rebuild([index]);
    let next = |sim: &mut Simulation| find_node(
        &sim.substrate, &sim.interner, &sim.session, &mut sim.houses,
        sim.map.overlay_grid.as_ref(), &rules, owner, -1, None,
    );
    sim.spawn_object("GAREFN", "Russians", 16, 35, 0, &rules).unwrap();
    assert_eq!(next(&mut sim), Some(0));
    sim.spawn_object("GAREFN", "Russians", 24, 35, 0, &rules).unwrap();
    assert_eq!(next(&mut sim), None);
    sim.houses.get_mut(&owner).unwrap().vera_commander_mut().unwrap().wanted_building = Some(index);
    assert_eq!(next(&mut sim), Some(0));

    let yard = sim.substrate.entities.iter_sorted()
        .find(|(_, e)| sim.interner.resolve(e.type_ref()) == "GACNST").unwrap().0;
    let mut effects = crate::sim::world::FrameEffects::default();
    let product = sim.construct_object_limbo_at_height(
        "GAREFN", "Russians", 0, 0, 0, 0, &rules, &mut effects,
    ).unwrap();
    assert_eq!(exit_building(&mut sim, &rules, yard, product, None, &mut effects),
        BuildingExit::Failed, "the requested field is no longer productive");
}

#[test]
fn harvest_capacity_counts_a_shared_field_once_and_uses_effective_docking_rules() {
    use crate::sim::ai_ore_sites::HarvestMap;
    let rules = ore_rules();
    let (mut sim, owner) = ore_arena(&rules, AiProfile::Adaptive, &[(20, 42), (51, 42)]);
    // A synthetic miner with an explicit compatible dock, no stock miner ID.
    let mut miner = rules.object("GAWEAP").unwrap().clone();
    miner.id = "NewWorker".into();
    miner.category = crate::rules::object_type::ObjectCategory::Vehicle;
    miner.harvester = true;
    miner.storage = 20;
    miner.movement_zone = crate::rules::locomotor_type::MovementZone::Crusher;
    miner.dock = vec!["GAREFN".into()];
    let capacity = |sim: &Simulation, ty: &crate::rules::object_type::ObjectType| HarvestMap {
        terrain: sim.resolved_terrain().unwrap(),
        overlays: sim.overlay_grid().unwrap(),
        zones: sim.zone_grid().unwrap(),
    }.capacity(sim.entities(), sim.interner(), &rules, owner, ty);
    assert_eq!(capacity(&sim, &miner), None);
    for (x, slots) in [(16, 4), (24, 4), (46, 8)] {
        sim.spawn_object("GAREFN", "Russians", x, 35, 0, &rules).unwrap();
        assert_eq!(capacity(&sim, &miner), Some(slots));
    }
    miner.storage = 65;
    assert_eq!(capacity(&sim, &miner), Some(4));
    miner.harvester = false;
    assert_eq!(capacity(&sim, &miner), None);
    miner.harvester = true;
    miner.dock = vec!["OTHER".into()];
    assert_eq!(capacity(&sim, &miner), None);
}

#[test]
fn fragments_do_not_justify_extra_workers() {
    use crate::sim::ai_ore_sites::field_capacity;
    let strip = |n, bales| (0..n).map(|x| ((x, 2), bales)).collect();
    assert_eq!(field_capacity(strip(3, 20), 20), 0);
    assert_eq!(field_capacity(strip(12, 3), 20), 0);
    assert_eq!(field_capacity(strip(12, 6), 20), 1);
    assert_eq!(field_capacity(strip(12, 10), 20), 3);
    assert_eq!(field_capacity(strip(30, 10), 20), 4);
}
