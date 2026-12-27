//! A VERA AI computer's no-ore rescan (`miner::no_ore_rescan`): with its
//! latch set, the house clears it once ore lies in reach of a refinery or a
//! harvester, then chooses harvesters and sends its parked ones back to the
//! ore. Ore across water, under a tree or beyond the long scan leaves the
//! latch set, and Original AI keeps it for good, as gamemd does, unless Fix
//! Original Gameplay Bugs is on (`no_ore_rescan::takes_no_ore_fixes`).

use super::ResourceType;
use super::no_ore_rescan::RESCAN_FRAMES;
use super::pad_nudge_tests::{scene, scene_with_size, spawn};
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::pathfinding::PathGrid;
use crate::sim::tiberium::test_support::{
    bales_at, overlay_registry_with_land, place_tiberium_on_map,
};
use crate::sim::world::Simulation;

struct Scene {
    sim: Simulation,
    rules: RuleSet,
    grid: PathGrid,
    russians: InternedId,
}

/// The Russians, a Normal computer house playing `profile` with a refinery
/// at (10, 10) on a `size` x `size` arena, the cells `water` flooded. The
/// refinery's free harvester stays when `harvester`.
fn rescan_scene(
    profile: AiProfile,
    size: u16,
    water: &[(u16, u16)],
    harvester: bool,
) -> Option<Scene> {
    let (mut sim, rules, grid) = if size == 40 {
        scene()?
    } else {
        scene_with_size(size)?
    };
    let russians = sim.interner.get("Russians").unwrap();
    {
        let house = sim.houses.get_mut(&russians).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Normal);
        house.play_ai_profile(profile, &rules, 0, 100);
    }
    // The human house keeps a building, so the match does not end.
    spawn(&mut sim, &rules, "GAPOWR", "Americans", size - 6, size - 6);
    spawn(&mut sim, &rules, "NAREFN", "Russians", 10, 10);
    if !water.is_empty() {
        crate::sim::arena_fixture::flood(&mut sim, &rules, size, water.iter().copied());
        assert!(sim.rebuild_dynamic_navigation(&rules));
    }
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(size, size));
    let harv = sim.interner.get("HARV").unwrap();
    let free: Vec<u64> = sim
        .substrate
        .entities
        .values()
        .filter(|e| e.owner() == russians && e.type_ref() == harv)
        .map(|e| e.stable_id())
        .collect();
    assert_eq!(free.len(), 1, "the refinery comes with a harvester");
    if !harvester {
        for id in free {
            sim.despawn_entity_for_test(id);
        }
    }
    let mut scene = Scene {
        sim,
        rules,
        grid,
        russians,
    };
    if !harvester {
        // The despawned harvester leaves at the frame's end.
        scene.frames(1);
    }
    Some(scene)
}

impl Scene {
    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            let commands = self.sim.take_due_commands();
            self.sim.advance_tick(
                &commands,
                Some(&self.rules),
                Some(&self.grid),
                Some(overlay_registry_with_land()),
                33,
            );
        }
    }

    fn latched(&self) -> bool {
        self.sim.houses[&self.russians].harvester_no_ore()
    }

    fn latch(&mut self) {
        self.sim
            .houses
            .get_mut(&self.russians)
            .unwrap()
            .set_harvester_no_ore_for_test(true);
    }

    fn ore(&mut self, cells: &[(u16, u16)]) {
        for &cell in cells {
            place_tiberium_on_map(&mut self.sim, cell, ResourceType::Ore, 11);
        }
    }

    /// One whole rescan period of frames, so the house rescans once.
    fn period(&mut self) {
        self.frames(RESCAN_FRAMES);
    }

    /// The rescan alone, in a frame it is due.
    fn rescan_now(&mut self) {
        let index = self
            .sim
            .houses
            .order()
            .iter()
            .position(|&owner| owner == self.russians)
            .unwrap();
        let frame = self.sim.session.binary_frame();
        let due = frame + (RESCAN_FRAMES - (frame + index as u32) % RESCAN_FRAMES) % RESCAN_FRAMES;
        self.sim.session.set_binary_frame_for_test(due);
        self.sim.rescan_no_ore(
            &self.rules,
            Some(overlay_registry_with_land()),
            self.russians,
            index,
        );
    }

    fn harv(&self) -> Option<i32> {
        self.rules.type_array_index(ObjectCategory::Vehicle, "HARV")
    }

    /// The house's Unit choice from a clear slot.
    fn unit_choice(&mut self) -> i32 {
        self.sim
            .houses
            .get_mut(&self.russians)
            .unwrap()
            .ai_unit_choices_mut()
            .clear_all();
        crate::sim::ai_unit_choice::choose(
            &crate::sim::ai_unit_choice::TeamDemand::new(
                &*self.sim.team_script_vm,
                &self.sim.substrate.entities,
                self.russians,
            ),
            &self.sim.interner,
            &self.sim.type_tech_levels,
            &self.sim.production,
            &self.sim.session,
            &self.sim.debug_tools,
            &mut self.sim.scenario_rng,
            &mut self.sim.houses,
            &self.sim.trigger_runtime,
            &self.sim.ext_modules,
            &self.rules,
            UnitChoiceKind::Unit,
        );
        self.sim.houses[&self.russians]
            .ai_unit_choices()
            .get(UnitChoiceKind::Unit)
    }
}

/// Ore east of the refinery, within its harvester's long scan.
const NEAR_ORE: [(u16, u16); 3] = [(24, 12), (24, 13), (25, 13)];

/// No harvester left: with no ore the latch holds through a rescan; once ore
/// lies in reach of the refinery the next rescan clears it, and the house
/// chooses a harvester again.
#[test]
fn vera_ai_clears_no_ore_once_ore_lies_in_reach_of_its_refinery() {
    let Some(mut scene) = rescan_scene(AiProfile::Vera, 40, &[], false) else {
        return;
    };
    scene.latch();
    scene.period();
    assert!(scene.latched(), "no ore anywhere");
    assert_ne!(Some(scene.unit_choice()), scene.harv());
    scene.ore(&NEAR_ORE);
    scene.period();
    assert!(!scene.latched(), "the rescan finds the ore");
    assert_eq!(Some(scene.unit_choice()), scene.harv());
}

/// Original AI keeps the latch with ore in reach, as gamemd has no clearing
/// writer.
#[test]
fn original_ai_keeps_no_ore_with_ore_in_reach() {
    let Some(mut scene) = rescan_scene(AiProfile::Original, 40, &[], false) else {
        return;
    };
    scene.latch();
    scene.ore(&NEAR_ORE);
    scene.period();
    scene.period();
    assert!(scene.latched());
    assert_ne!(Some(scene.unit_choice()), scene.harv());
}

/// Fix Original Gameplay Bugs: an Original AI computer rescans as VERA AI
/// does, so ore in reach of its refinery clears the latch and it chooses a
/// harvester again.
#[test]
fn original_ai_clears_no_ore_under_fix_original_bugs() {
    let Some(mut scene) = rescan_scene(AiProfile::Original, 40, &[], false) else {
        return;
    };
    scene.rules.general.fix_original_bugs = true;
    scene.latch();
    scene.period();
    assert!(scene.latched(), "no ore anywhere");
    scene.ore(&NEAR_ORE);
    scene.period();
    assert!(!scene.latched(), "the rescan finds the ore");
    assert_eq!(Some(scene.unit_choice()), scene.harv());
}

/// Which houses take the no-ore fixes, the factory miss and the rescan
/// alike: every computer under Fix Original Gameplay Bugs, else only VERA
/// AI's; never a human house. The rescan is due only for such a house with
/// its latch set, alive, once every period.
#[test]
fn the_no_ore_fixes_follow_the_profile_and_fix_original_bugs() {
    use super::no_ore_rescan::{rescan_due, takes_no_ore_fixes};
    use crate::rules::rule_policy::RulePolicy;
    use crate::sim::house_state::HouseState;
    let policy = RulePolicy::stock_multiplayer();
    let mut interner = crate::sim::intern::StringInterner::default();
    let name = interner.intern("H0");
    for fix in [false, true] {
        let mut rules =
            RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
        rules.general.fix_original_bugs = fix;
        for profile in [AiProfile::Original, AiProfile::Vera, AiProfile::Adaptive] {
            for human in [false, true] {
                let mut house = HouseState::new(name, 0, None, human, 0, 10);
                house.play_ai_profile(profile, &rules, 0, 0);
                let expected = !human && (fix || profile != AiProfile::Original);
                let case = format!("fix {fix}, {profile:?}, human {human}");
                assert_eq!(takes_no_ore_fixes(&house, &rules, policy), expected, "{case}");
                assert!(!rescan_due(&house, 0, 0, &rules, policy), "{case}: no latch");
                house.set_harvester_no_ore_for_test(true);
                assert_eq!(rescan_due(&house, 0, 0, &rules, policy), expected, "{case}");
                assert!(!rescan_due(&house, 0, 1, &rules, policy), "{case}: off period");
                house.set_is_defeated_for_test(true);
                assert!(!rescan_due(&house, 0, 0, &rules, policy), "{case}: defeated");
            }
        }
    }
}

#[test]
fn original_ai_ore_fixes_respect_campaign_player_control() {
    use super::no_ore_rescan::{rescan_due, takes_no_ore_fixes};
    use crate::rules::rule_policy::RulePolicy;
    use crate::sim::house_state::HouseState;

    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
    rules.general.fix_original_bugs = true;
    let mut interner = crate::sim::intern::StringInterner::default();
    let mut house = HouseState::new(interner.intern("H0"), 0, None, false, 0, 10);
    house.play_ai_profile(AiProfile::Original, &rules, 0, 0);
    house.set_player_control_for_test(true);
    house.set_harvester_no_ore_for_test(true);

    let campaign = RulePolicy::stock_campaign();
    let multiplayer = RulePolicy::stock_multiplayer();
    assert!(!takes_no_ore_fixes(&house, &rules, campaign));
    assert!(!rescan_due(&house, 0, 0, &rules, campaign));
    assert!(rescan_due(&house, 0, 0, &rules, multiplayer));
    house.set_player_control_for_test(false);
    assert!(rescan_due(&house, 0, 0, &rules, campaign));
}

/// Ore across water lies in another zone: the latch holds. Ore on the
/// refinery's side clears it.
#[test]
fn vera_ai_keeps_no_ore_for_ore_across_water() {
    let water: Vec<(u16, u16)> = (0..40)
        .flat_map(|y| (18..=20).map(move |x| (x, y)))
        .collect();
    let Some(mut scene) = rescan_scene(AiProfile::Vera, 40, &water, false) else {
        return;
    };
    scene.latch();
    scene.ore(&NEAR_ORE);
    scene.period();
    assert!(scene.latched(), "the ore lies across water");
    scene.ore(&[(15, 16)]);
    scene.period();
    assert!(!scene.latched(), "ore on the refinery's side");
}

/// Ore beyond the long scan of the refinery holds the latch; a harvester
/// standing near that ore clears it.
#[test]
fn vera_ai_rescan_reaches_as_far_as_the_long_scan_of_a_refinery_or_harvester() {
    let Some(mut scene) = rescan_scene(AiProfile::Vera, 128, &[], false) else {
        return;
    };
    scene.latch();
    let far = [(100, 100), (101, 100)];
    scene.ore(&far);
    scene.rescan_now();
    assert!(scene.latched(), "beyond the refinery's long scan");
    let miner = spawn(&mut scene.sim, &scene.rules, "HARV", "Russians", 95, 95);
    scene
        .sim
        .substrate
        .mission_assign_exact(miner, MissionId::from_known(MissionType::Sleep), 100)
        .unwrap();
    scene.rescan_now();
    assert!(!scene.latched(), "in the harvester's long scan");
}

/// A computer harvester that finds no ore latches the flag and parks on
/// Guard (`no_ore_park_tests`). Once ore appears near it, the rescan clears
/// the latch and Mission_Guard's AI arm (`0x00740922`) sends it back to
/// Harvest.
#[test]
fn vera_ai_parked_harvester_goes_back_to_the_ore_after_the_rescan() {
    let Some(mut scene) = rescan_scene(AiProfile::Vera, 40, &[], true) else {
        return;
    };
    scene.frames(500);
    assert!(scene.latched(), "its harvester found no ore");
    let miner = scene
        .sim
        .substrate
        .entities
        .values()
        .find(|e| {
            e.owner() == scene.russians
                && e.category() == crate::map::entities::EntityCategory::Unit
        })
        .map(|e| e.stable_id())
        .unwrap();
    let guard = MissionId::from_known(MissionType::Guard);
    assert_eq!(
        scene
            .sim
            .substrate
            .entities
            .mission(miner)
            .unwrap()
            .current(),
        guard
    );
    let unit = scene.sim.substrate.entities.get(miner).unwrap();
    let ore = (unit.position.rx() + 2, unit.position.ry());
    scene.ore(&[ore]);
    scene.period();
    assert!(!scene.latched(), "the rescan finds the ore");
    let mut frames = 0;
    while bales_at(&scene.sim, ore.0, ore.1) == 11 {
        scene.frames(1);
        frames += 1;
        assert!(frames < 600, "the harvester goes back to the ore");
    }
}

/// Ore under a tree: no harvester can enter the cell, so the latch holds.
/// Ore on a free cell beside it clears it.
#[test]
fn vera_ai_keeps_no_ore_for_ore_under_a_tree() {
    let Some(mut scene) = rescan_scene(AiProfile::Vera, 40, &[], false) else {
        return;
    };
    scene.latch();
    scene.ore(&[(24, 12)]);
    let tree = scene.sim.interner.intern("TREE01");
    scene.sim.terrain_objects.insert_constructed(
        crate::sim::terrain_object::TerrainObjectState::for_test(900_000, tree, 24, 12),
        false,
    );
    scene.sim.terrain_objects.add_to_cell(900_000, (24, 12));
    scene.rescan_now();
    assert!(scene.latched(), "a tree stands on the only ore");
    scene.ore(&[(25, 12)]);
    scene.rescan_now();
    assert!(!scene.latched(), "ore on a free cell");
}

#[test]
fn parked_harvester_recovers_when_only_its_refinery_can_see_ore() {
    let Some(mut scene) = rescan_scene(AiProfile::Vera, 128, &[], false) else {
        return;
    };
    let miner = spawn(&mut scene.sim, &scene.rules, "HARV", "Russians", 90, 30);
    scene.frames(500);
    assert!(scene.latched());
    assert!(scene.sim.entities().get(miner).unwrap().is_useless());
    let ore = (24, 12);
    scene.ore(&[ore]);
    scene.rescan_now();
    assert!(!scene.latched());
    for _ in 0..(RESCAN_FRAMES * 4) {
        scene.frames(1);
        if bales_at(&scene.sim, ore.0, ore.1) < 11 {
            return;
        }
    }
    let unit = scene.sim.entities().get(miner).unwrap();
    panic!(
        "ore untouched after four rescan periods, miner at {:?}, latched={}",
        (unit.position.rx(), unit.position.ry()),
        scene.latched()
    );
}

#[test]
fn a_parked_harvester_needs_its_own_route_to_the_refinery_field() {
    let water: Vec<_> = (0..128)
        .flat_map(|y| (55..=57).map(move |x| (x, y)))
        .collect();
    let Some(mut scene) = rescan_scene(AiProfile::Vera, 128, &water, false) else {
        return;
    };
    let miner = spawn(&mut scene.sim, &scene.rules, "HARV", "Russians", 90, 30);
    let reachable = spawn(&mut scene.sim, &scene.rules, "HARV", "Russians", 25, 95);
    scene.frames(500);
    assert!(scene.sim.entities().get(miner).unwrap().is_useless());
    assert!(scene.sim.entities().get(reachable).unwrap().is_useless());
    scene.ore(&[(24, 12)]);
    scene.rescan_now();
    assert!(!scene.latched(), "the refinery can reach the field");
    let retry = |scene: &Scene, id| {
        let sim = &scene.sim;
        super::no_ore_rescan::OreReach::new(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.entities,
            &sim.interner,
            &sim.substrate.occupancy,
            &sim.terrain_objects,
            &sim.map,
            &scene.rules,
            Some(overlay_registry_with_land()),
        )
        .refinery_ore_after_miss(
            &sim.houses,
            sim.session.rule_policy(),
            &*sim.team_script_vm,
            &sim.ext_modules,
            id,
        )
    };
    assert_eq!(retry(&scene, miner), None, "the miner is across water");
    // Both miners resumed, then the stranded one missed first.
    scene.latch();
    assert_eq!(retry(&scene, reachable), Some((24, 12)));
    scene
        .rules
        .object_mut_for_test("NAREFN")
        .unwrap()
        .dock_unload = false;
    assert_eq!(
        retry(&scene, reachable),
        None,
        "a refinery that cannot accept cargo"
    );
    scene
        .rules
        .object_mut_for_test("NAREFN")
        .unwrap()
        .dock_unload = true;
    assert_eq!(retry(&scene, reachable), Some((24, 12)));
    use vera20k_wasm_ext_abi::{DOMAIN_PRODUCTION, Status};
    assert_eq!(
        scene
            .sim
            .claim_for_test("Russians", DOMAIN_PRODUCTION as u8, &scene.rules),
        Status::Ok
    );
    assert_eq!(
        retry(&scene, reachable),
        None,
        "the module directs this economy"
    );
}

#[test]
fn stranded_miners_cannot_delay_the_first_reachable_retry() {
    let water: Vec<_> = (0..128)
        .flat_map(|y| (55..=57).map(move |x| (x, y)))
        .collect();
    for (count, first) in [(1, false), (1, true), (12, false), (12, true)] {
        let Some(mut scene) = rescan_scene(AiProfile::Vera, 128, &water, false) else {
            return;
        };
        let add =
            |scene: &mut Scene| spawn(&mut scene.sim, &scene.rules, "HARV", "Russians", 25, 95);
        let reachable = first.then(|| add(&mut scene));
        let stranded: Vec<_> = (0..count)
            .map(|i| {
                spawn(
                    &mut scene.sim,
                    &scene.rules,
                    "HARV",
                    "Russians",
                    90,
                    30 + 3 * i,
                )
            })
            .collect();
        let reachable = reachable.unwrap_or_else(|| add(&mut scene));
        scene.frames(500);
        assert!(scene.latched());
        scene.ore(&[(24, 12)]);
        let before = scene.sim.session.binary_frame();
        let index = scene.sim.houses.index_of(scene.russians).unwrap() as u32;
        let until_scan = (RESCAN_FRAMES - (before + index) % RESCAN_FRAMES) % RESCAN_FRAMES;
        let start = (1..=RESCAN_FRAMES).find(|_| {
            scene.frames(1);
            scene
                .sim
                .entities()
                .get(reachable)
                .unwrap()
                .navigation
                .nav_com()
                .is_some()
        });
        assert!(
            start.is_some_and(|n| n <= until_scan + 3),
            "stranded={count}, first={first}, start={start:?}"
        );
        for (i, id) in stranded.into_iter().enumerate() {
            let unit = scene.sim.entities().get(id).unwrap();
            assert_eq!(
                (unit.position.rx(), unit.position.ry()),
                (90, 30 + 3 * i as u16)
            );
            assert!(unit.navigation.nav_com().is_none());
        }
    }
}

#[test]
fn successful_rescan_leaves_existing_orders_and_module_timers_alone() {
    use vera20k_wasm_ext_abi::{DOMAIN_PRODUCTION, Status};
    let Some(mut scene) = rescan_scene(AiProfile::Vera, 40, &[], false) else {
        return;
    };
    let miner = spawn(&mut scene.sim, &scene.rules, "HARV", "Russians", 20, 25);
    scene.frames(500);
    assert!(scene.latched());
    assert!(scene.sim.entities().get(miner).unwrap().is_useless());
    scene.ore(&NEAR_ORE);
    let mission = |scene: &Scene| scene.sim.entities().mission(miner).unwrap();
    let now = scene.sim.session.binary_frame();
    scene
        .sim
        .substrate
        .entities
        .mission_mut(miner)
        .unwrap()
        .write_dispatch_epilogue(now as i32, 1000);
    crate::sim::mission::authority::queue_mission(
        &mut scene.sim.substrate.entities,
        miner,
        MissionType::Move,
    );
    let ordered = mission(&scene);
    assert_eq!(ordered.queued().known(), Some(MissionType::Move));
    scene.rescan_now();
    assert!(!scene.latched());
    assert_eq!(mission(&scene), ordered);

    scene
        .sim
        .substrate
        .mission_assign_exact(miner, MissionId::from_known(MissionType::Guard), now)
        .unwrap();
    assert_eq!(
        scene
            .sim
            .claim_for_test("Russians", DOMAIN_PRODUCTION as u8, &scene.rules),
        Status::Ok
    );
    scene.latch();
    scene
        .sim
        .substrate
        .entities
        .mission_mut(miner)
        .unwrap()
        .write_dispatch_epilogue(now as i32, 1000);
    let claimed = mission(&scene);
    assert_eq!(claimed.queued(), MissionId::NONE);
    scene.rescan_now();
    assert!(!scene.latched());
    assert_eq!(mission(&scene), claimed);
}

#[test]
fn a_mission_step_binding_protects_only_its_own_miners_guard_delay() {
    use crate::sim::ext_modules::ModuleSource;
    use crate::sim::trigger_runtime::{ModuleTrigger, TriggerScope};
    use vera20k_wasm_ext_abi::decide::EVENT_MISSION_STEP;
    use vera20k_wasm_ext_abi::triggers::{EventDef, Repeat, TriggerDef};

    let Some(mut scene) = rescan_scene(AiProfile::Vera, 40, &[], false) else {
        return;
    };
    let [bound, other] =
        [20, 22].map(|x| spawn(&mut scene.sim, &scene.rules, "HARV", "Russians", x, 25));
    scene.frames(500);
    assert!(scene.latched());
    scene.ore(&NEAR_ORE);
    let trigger = ModuleTrigger::new(
        ModuleSource::Map,
        &TriggerDef {
            house: -1,
            repeat: Repeat::Repeating,
            difficulty: 0b111,
            flags: 0,
            decide_key: 1,
            events: vec![EventDef {
                kind: EVENT_MISSION_STEP,
                op: 0,
                id: 0,
                value: 0,
                interval: 0,
                clauses: Vec::new(),
            }],
            actions: Vec::new(),
        },
        None,
        TriggerScope::Object { weapon: false },
        Vec::new(),
        0,
    );
    let triggers = scene.sim.module_triggers_mut();
    triggers.create(1, trigger);
    triggers.bind_object(1, bound);
    let delay = |scene: &Scene, id| {
        scene
            .sim
            .entities()
            .mission(id)
            .unwrap()
            .dispatch_timer()
            .delay()
    };
    for by_type in [false, true] {
        if by_type {
            let kind = scene.rules.type_handle("HARV").unwrap().0;
            scene.sim.module_triggers_mut().bind_type(1, kind);
        }
        scene.latch();
        let now = scene.sim.session.binary_frame();
        for id in [bound, other] {
            scene
                .sim
                .substrate
                .entities
                .mission_mut(id)
                .unwrap()
                .write_dispatch_epilogue(now as i32, 1000);
        }
        scene.rescan_now();
        assert!(!scene.latched());
        assert_eq!(delay(&scene, bound), 1000);
        assert_eq!(delay(&scene, other), if by_type { 1000 } else { 0 });
    }
}
