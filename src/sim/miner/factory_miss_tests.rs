//! A computer house's first harvester from its war factory: the scan it makes
//! the frame it leaves the factory, while the factory still holds its orders
//! (#5622 f). Original AI latches `House+0x242` there, as gamemd does; VERA AI,
//! and Original AI under Fix Original Gameplay Bugs, do not, and still latch
//! once a harvester out of the factory finds no ore
//! (`miner_system::ignores_factory_miss`).

use super::ResourceType;
use super::pad_nudge_tests::{scene, spawn};
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::retail_ini_fixture::{art_registry, retail_rules_and_art};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::PathGrid;
use crate::sim::tiberium::test_support::{
    bales_at, overlay_registry_with_land, place_tiberium_on_map,
};
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation, dispatch_foot_mission};

/// Ore cells within the harvester's scan, east of the war factory.
const ORE: [(u16, u16); 3] = [(29, 21), (29, 22), (30, 22)];
const HOVER_HARVESTER_PATCH: &str = "[HARV]\nSpeedType=Hover\nLocomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\nMovementZone=AmphibiousDestroyer\n";

struct Scene {
    sim: Simulation,
    rules: RuleSet,
    grid: PathGrid,
    russians: InternedId,
    factory: u64,
}

fn rules_with_patch(patch: &str) -> Option<RuleSet> {
    let (ini, art) = retail_rules_and_art()?;
    let mut layers = RulesLayerStack::new(ini);
    layers.push(RulesLayerKind::Scenario, IniFile::from_str(patch));
    let mut rules =
        RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
    rules.install_art_data(art_registry(&art));
    Some(rules)
}

fn scene_with_rules(rules: RuleSet) -> Option<(Simulation, RuleSet, PathGrid)> {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x6778, 40);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session
        .set_current_house_for_test(sim.interner.get("Americans"));
    let russians = sim.interner.get("Russians").unwrap();
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_multiplay_passive_for_test(true);
    sim.session.set_binary_frame_for_test(100);
    let grid = path_grid_snapshot(&sim.map.path_grid).map(|grid| (*grid).clone())?;
    Some((sim, rules, grid))
}

/// The Russians, a Normal computer house playing `profile`, with two
/// refineries and a war factory; ore east of the factory when `ore`.
fn factory_scene(profile: AiProfile, ore: bool) -> Option<Scene> {
    factory_scene_with(profile, ore, None)
}

fn factory_scene_with(profile: AiProfile, ore: bool, patch: Option<&str>) -> Option<Scene> {
    let (mut sim, rules, grid) = match patch {
        Some(patch) => {
            let rules = rules_with_patch(patch)?;
            scene_with_rules(rules)?
        }
        None => scene()?,
    };
    let russians = sim.interner.get("Russians").unwrap();
    {
        let house = sim.houses.get_mut(&russians).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Normal);
        house.play_ai_profile(profile, &rules, 0, 100);
    }
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(40, 40));
    // The human house keeps a building, so the match does not end.
    spawn(&mut sim, &rules, "GAPOWR", "Americans", 34, 34);
    // Two refineries, so `HarvestersPerRefinery=` admits another harvester
    // beside the two they come with. Those sleep, so only the new one
    // looks for ore.
    spawn(&mut sim, &rules, "NAREFN", "Russians", 10, 10);
    spawn(&mut sim, &rules, "NAREFN", "Russians", 10, 16);
    let harv = sim.interner.get("HARV").unwrap();
    let free: Vec<u64> = sim
        .substrate
        .entities
        .values()
        .filter(|e| e.owner() == russians && e.type_ref() == harv)
        .map(|e| e.stable_id())
        .collect();
    assert_eq!(free.len(), 2, "each refinery comes with a harvester");
    for id in free {
        sim.substrate
            .mission_assign_exact(id, MissionId::from_known(MissionType::Sleep), 100)
            .unwrap();
    }
    let factory = spawn(&mut sim, &rules, "NAWEAP", "Russians", 20, 20);
    if ore {
        for cell in ORE {
            place_tiberium_on_map(&mut sim, cell, ResourceType::Ore, 11);
        }
    }
    Some(Scene {
        sim,
        rules,
        grid,
        russians,
        factory,
    })
}

impl Scene {
    /// A HARV placed by ExitObject's War Factory arm (`0x00444492`): it
    /// unlimbos in the bay, linked to the factory, on Harvest. The Logic loop
    /// re-reads its count (`0x0055B613`), so the new harvester's mission AI
    /// can run in the same frame, before the factory's Unload starts.
    fn place_harvester(&mut self) -> u64 {
        let miner = self
            .sim
            .construct_object_limbo_at_height(
                "HARV",
                "Russians",
                0,
                0,
                0,
                0,
                &self.rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert!(matches!(
            crate::sim::production::exit_produced_object(
                &mut self.sim,
                &self.rules,
                self.factory,
                miner,
                (0, 0),
                None,
                &mut FrameEffects::default(),
            ),
            crate::sim::ai_base_building::BuildingExit::Placed
        ));
        assert_eq!(
            self.sim
                .substrate
                .entities
                .mission(miner)
                .unwrap()
                .current()
                .known(),
            Some(MissionType::Harvest)
        );
        assert!(
            self.leaving_factory(miner),
            "the bay links it to the factory"
        );
        miner
    }

    fn deliver_harvester(&mut self) -> u64 {
        let miner = self.place_harvester();
        dispatch_foot_mission(
            &mut self.sim,
            miner,
            &self.rules,
            &mut ObjectAiCtx {
                overlay_registry: Some(overlay_registry_with_land()),
                ..Default::default()
            },
        )
        .unwrap();
        miner
    }

    fn set_rally(&mut self, rx: u16, ry: u16) {
        self.sim
            .substrate
            .entities
            .get_mut(self.factory)
            .unwrap()
            .set_archive_target(Some(crate::sim::combat::TargetKind::Cell(rx, ry)));
    }

    fn frame(&mut self) {
        let commands = self.sim.take_due_commands();
        self.sim.advance_tick(
            &commands,
            Some(&self.rules),
            Some(&self.grid),
            Some(overlay_registry_with_land()),
            33,
        );
    }

    /// The harvester's radio contact 0 is still its war factory.
    fn leaving_factory(&self, miner: u64) -> bool {
        self.sim
            .substrate
            .entities
            .get(miner)
            .and_then(|unit| unit.seldom.radio_contacts.slot(0))
            == Some(self.factory)
    }

    fn on_factory(&self, miner: u64) -> bool {
        let unit = self.sim.substrate.entities.get(miner).unwrap();
        self.sim.substrate.occupancy.first_building_on_layer(
            unit.position.rx(),
            unit.position.ry(),
            MovementLayer::Ground,
        ) == Some(self.factory)
    }

    fn cell(&self, miner: u64) -> (u16, u16) {
        let unit = self.sim.substrate.entities.get(miner).unwrap();
        (unit.position.rx(), unit.position.ry())
    }

    fn active_locomotor(&self, miner: u64) -> LocomotorKind {
        self.sim
            .substrate
            .entities
            .get(miner)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .active_kind()
    }

    fn latched(&self) -> bool {
        self.sim.houses[&self.russians].harvester_no_ore()
    }

    /// Runs frames until the miner is out of the factory: whether the latch
    /// was set while it was still leaving.
    fn latched_while_leaving(&mut self, miner: u64) -> bool {
        let mut frames = 0;
        while self.leaving_factory(miner) {
            if self.latched() {
                return true;
            }
            self.frame();
            frames += 1;
            assert!(frames < 2000, "the harvester leaves the factory");
        }
        false
    }

    fn ore_left(&self) -> u32 {
        ORE.iter()
            .map(|&(x, y)| u32::from(bales_at(&self.sim, x, y)))
            .sum()
    }

    fn mission(&self, miner: u64) -> Option<MissionType> {
        self.sim
            .substrate
            .entities
            .mission(miner)
            .unwrap()
            .current()
            .known()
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

/// Original AI: the scan the new harvester makes while still leaving its
/// factory misses (the factory arm `0x00742D46` defers its destination), so
/// `0x0073E911` latches the house's no-ore flag, as in gamemd, and the house
/// stops choosing harvesters though ore lies in reach.
#[test]
fn original_ai_latches_no_ore_as_its_first_factory_harvester_leaves() {
    let Some(mut scene) = factory_scene(AiProfile::Original, true) else {
        return;
    };
    let harv = scene
        .rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "HARV");
    assert!(!scene.latched());
    assert_eq!(Some(scene.unit_choice()), harv);
    let miner = scene.deliver_harvester();
    assert!(scene.leaving_factory(miner));
    assert!(scene.latched(), "0x0073E911 in the frame it leaves");
    assert_ne!(Some(scene.unit_choice()), harv);
}

/// VERA AI: the same harvester leaves the latch clear, harvests the ore it
/// found, and the house still chooses another harvester.
#[test]
fn vera_ai_ignores_the_miss_of_a_harvester_leaving_its_factory() {
    let Some(mut scene) = factory_scene(AiProfile::Vera, true) else {
        return;
    };
    let harv = scene
        .rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "HARV");
    let miner = scene.deliver_harvester();
    assert!(!scene.latched_while_leaving(miner));
    let ore = scene.ore_left();
    let mut frames = 0;
    while scene.ore_left() == ore {
        scene.frame();
        frames += 1;
        assert!(frames < 1500, "the harvester harvests the ore it found");
    }
    assert!(!scene.latched(), "ore lies in reach");
    assert_eq!(Some(scene.unit_choice()), harv);
}

/// VERA AI with no ore anywhere: once out of the factory the harvester scans
/// again, misses, and latches the flag, so the house stops choosing
/// harvesters as the original AI does.
#[test]
fn vera_ai_still_latches_no_ore_once_the_harvester_is_out() {
    let Some(mut scene) = factory_scene(AiProfile::Vera, false) else {
        return;
    };
    let harv = scene
        .rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "HARV");
    let miner = scene.deliver_harvester();
    assert!(!scene.latched_while_leaving(miner));
    assert_eq!(Some(scene.unit_choice()), harv, "no miss latched yet");
    let mut frames = 0;
    while !scene.latched() {
        scene.frame();
        frames += 1;
        assert!(frames < 1500, "a miss out of the factory latches");
    }
    assert!(!scene.leaving_factory(miner));
    assert_ne!(Some(scene.unit_choice()), harv);
}

/// Fix Original Gameplay Bugs: an Original AI computer ignores the miss of a
/// harvester still leaving its factory, as VERA AI does, harvests the ore it
/// found and still chooses another harvester.
#[test]
fn original_ai_ignores_the_factory_miss_under_fix_original_bugs() {
    let Some(mut scene) = factory_scene(AiProfile::Original, true) else {
        return;
    };
    scene.rules.general.fix_original_bugs = true;
    let harv = scene
        .rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "HARV");
    let miner = scene.deliver_harvester();
    assert!(!scene.latched_while_leaving(miner));
    let ore = scene.ore_left();
    let mut frames = 0;
    while scene.ore_left() == ore {
        scene.frame();
        frames += 1;
        assert!(frames < 1500, "the harvester harvests the ore it found");
    }
    assert!(!scene.latched(), "ore lies in reach");
    assert_eq!(Some(scene.unit_choice()), harv);
}

/// Fix Original Gameplay Bugs with no ore anywhere: an Original AI
/// computer's harvester, once out of the factory, misses and latches the
/// flag, so only the miss in the factory is ignored.
#[test]
fn original_ai_still_latches_no_ore_out_of_the_factory_under_fix_original_bugs() {
    let Some(mut scene) = factory_scene(AiProfile::Original, false) else {
        return;
    };
    scene.rules.general.fix_original_bugs = true;
    let harv = scene
        .rules
        .type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, "HARV");
    let miner = scene.deliver_harvester();
    assert!(!scene.latched_while_leaving(miner));
    let mut frames = 0;
    while !scene.latched() {
        scene.frame();
        frames += 1;
        assert!(frames < 1500, "a miss out of the factory latches");
    }
    assert!(!scene.leaving_factory(miner));
    assert_ne!(Some(scene.unit_choice()), harv);
}

fn run_factory_exit(scene: &mut Scene, miner: u64) -> (Option<usize>, Option<usize>) {
    let mut left = None;
    let mut harvested = None;
    for frame in 0..1500 {
        scene.frame();
        if left.is_none() && !scene.on_factory(miner) {
            left = Some(frame);
        }
        if scene.ore_left() < 33 {
            harvested = Some(frame);
            break;
        }
    }
    (left, harvested)
}

fn assert_factory_exit_harvests(scene: &mut Scene, miner: u64) {
    let (left, harvested) = run_factory_exit(scene, miner);
    assert!(
        left.is_some(),
        "the harvester leaves the War Factory exit without a rally point"
    );
    let harvested = harvested.expect("the harvester starts harvesting ore");
    assert!(
        left.unwrap() < harvested,
        "the harvester harvests only after leaving the factory"
    );
    assert!(
        ORE.contains(&scene.cell(miner)),
        "the harvester reaches the ore cell, at {:?}",
        scene.cell(miner)
    );
    assert_eq!(scene.mission(miner), Some(MissionType::Harvest));
}

/// Issue #6778: without a rally point, Mission_Unload sends a Hover
/// harvester to the War Factory exit through the Unit destination setter.
/// The factory arm keeps that arrived exit cell as NavCom; Hover's arrival
/// null destination keeps it, and RequestClearance's Queued reply clears the
/// tether without clearing it. The Harvester clearance branch queues Harvest
/// with the stale NavCom, so Search_For_Tiberium skips scanning and
/// harvest_looking_missed sees it driving forever. It must clear that
/// arrived exit destination and harvest.
#[test]
fn a_hover_harvester_leaves_a_war_factory_without_a_rally_point_and_harvests() {
    let Some(mut scene) = factory_scene_with(AiProfile::Vera, true, Some(HOVER_HARVESTER_PATCH))
    else {
        return;
    };
    let miner = scene.place_harvester();
    assert_eq!(scene.active_locomotor(miner), LocomotorKind::Hover);
    assert_factory_exit_harvests(&mut scene, miner);
}

/// A factory rally point is the producer's ArchiveTarget: with one set, the
/// Hover harvester must reach that rally point before harvesting, consume
/// the archive, and not be affected by the exit-clear fix.
#[test]
fn a_hover_harvester_with_a_rally_point_still_reaches_the_rally_before_harvesting() {
    let rally = (26, 17);
    let Some(mut scene) = factory_scene_with(AiProfile::Vera, true, Some(HOVER_HARVESTER_PATCH))
    else {
        return;
    };
    scene.set_rally(rally.0, rally.1);
    let miner = scene.place_harvester();
    let mut reached_rally = None;
    let mut harvested = None;
    for frame in 0..1800 {
        scene.frame();
        if reached_rally.is_none() && scene.cell(miner) == rally {
            reached_rally = Some(frame);
        }
        if scene.ore_left() < 33 {
            harvested = Some(frame);
            break;
        }
    }
    let reached_rally = reached_rally.expect("the Hover harvester reaches its rally point");
    let harvested = harvested.expect("the Hover harvester harvests ore after the rally");
    assert!(
        reached_rally < harvested,
        "the rally point is reached before harvesting"
    );
    assert_eq!(scene.mission(miner), Some(MissionType::Harvest));
    assert_eq!(
        scene
            .sim
            .substrate
            .entities
            .get(miner)
            .unwrap()
            .archive_target(),
        None,
        "Mission_Harvest consumes the factory's ArchiveTarget"
    );
}

/// Ordinary Drive harvesters use the War Factory bay track, never the Unit
/// NavCom exit path, so the #6778 stale-NavCom clear must not affect them.
#[test]
fn a_drive_harvester_leaves_a_war_factory_without_a_rally_point_and_harvests() {
    let Some(mut scene) = factory_scene_with(AiProfile::Vera, true, None) else {
        return;
    };
    let miner = scene.place_harvester();
    assert_eq!(scene.active_locomotor(miner), LocomotorKind::Drive);
    assert_factory_exit_harvests(&mut scene, miner);
}

/// Refinery baseline: NAREFN's GrandOpening places its FreeUnit and queues
/// Harvest directly (`production_refinery.rs`), with no War Factory contact
/// or exit clearance. A Hover HARV from that path must scan and harvest ore;
/// the #6778 exit-clear fix must not disturb this separate Harvest owner.
#[test]
fn a_hover_refinery_free_harvester_still_harvests_without_a_factory_exit() {
    let Some(rules) = rules_with_patch(HOVER_HARVESTER_PATCH) else {
        return;
    };
    let Some((mut sim, rules, grid)) = scene_with_rules(rules) else {
        return;
    };
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(40, 40));
    spawn(&mut sim, &rules, "GAPOWR", "Americans", 34, 34);
    spawn(&mut sim, &rules, "NAREFN", "Russians", 10, 10);
    let russians = sim.interner.get("Russians").unwrap();
    let harv = sim.interner.get("HARV").unwrap();
    let miner = sim
        .substrate
        .entities
        .values()
        .find(|e| e.owner() == russians && e.type_ref() == harv)
        .map(|e| e.stable_id())
        .expect("the refinery places its free harvester");
    let unit = sim.substrate.entities.get(miner).unwrap();
    assert_eq!(
        unit.locomotor.as_ref().unwrap().active_kind(),
        LocomotorKind::Hover
    );
    let (mx, my) = (unit.position.rx(), unit.position.ry());
    let candidates = [
        (mx.saturating_sub(2), my),
        (mx.saturating_sub(2), my.saturating_sub(1)),
        (mx, my.saturating_sub(2)),
        (mx.saturating_sub(3), my),
        (mx + 2, my),
        (mx + 2, my + 1),
        (mx + 3, my),
        (mx + 3, my + 1),
        (mx + 1, my + 2),
    ];
    let ore_cells: Vec<(u16, u16)> = candidates
        .into_iter()
        .filter(|&(x, y)| {
            x < 40
                && y < 40
                && sim
                    .substrate
                    .occupancy
                    .first_building_on_layer(x, y, MovementLayer::Ground)
                    .is_none()
        })
        .take(3)
        .collect();
    assert_eq!(ore_cells.len(), 3, "three free cells near ({mx}, {my})");
    for &(x, y) in &ore_cells {
        place_tiberium_on_map(&mut sim, (x, y), ResourceType::Ore, 11);
    }
    let ore_left = |sim: &Simulation| -> u32 {
        ore_cells
            .iter()
            .map(|&(x, y)| u32::from(bales_at(sim, x, y)))
            .sum()
    };
    assert_eq!(ore_left(&sim), 33);
    let mut harvested = false;
    for _ in 0..1800 {
        let commands = sim.take_due_commands();
        sim.advance_tick(
            &commands,
            Some(&rules),
            Some(&grid),
            Some(overlay_registry_with_land()),
            33,
        );
        if ore_left(&sim) < 33 {
            harvested = true;
            break;
        }
    }
    assert!(
        harvested,
        "the refinery's Hover FreeUnit harvests ore without a factory exit"
    );
    assert_eq!(
        sim.substrate
            .entities
            .mission(miner)
            .unwrap()
            .current()
            .known(),
        Some(MissionType::Harvest)
    );
}
