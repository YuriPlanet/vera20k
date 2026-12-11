//! The no-ore rescan (`miner::no_ore_rescan`) of a computer on Original AI
//! (bugfix) or VERA AI: with its latch set, the house clears it once ore lies
//! in reach of a refinery or a harvester, then chooses harvesters and sends
//! its parked ones back to the ore. Ore across water, under a tree or beyond
//! the long scan leaves the latch set, and Original AI keeps it for good, as
//! gamemd does.

use super::ResourceType;
use super::no_ore_rescan::{RESCAN_FRAMES, rescans_no_ore};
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
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.type_tech_levels,
            &self.sim.production,
            &self.sim.session,
            &self.sim.debug_tools,
            &mut self.sim.scenario_rng,
            &*self.sim.team_script_vm,
            &mut self.sim.houses,
            &self.sim.trigger_runtime,
            &self.sim.ext_modules,
            &self.rules,
            self.russians,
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

/// With ore in reach, the AIs that take the fixes for original-AI bugs clear
/// the latch and choose a harvester again: Original AI (bugfix) and VERA AI
/// (#5746). Original AI keeps the latch, as gamemd has no clearing writer.
#[test]
fn only_original_ai_keeps_no_ore_with_ore_in_reach() {
    for (profile, clears) in [
        (AiProfile::Original, false),
        (AiProfile::OriginalFixed, true),
        (AiProfile::Vera, true),
    ] {
        let Some(mut scene) = rescan_scene(profile, 40, &[], false) else {
            return;
        };
        assert_eq!(
            rescans_no_ore(&scene.sim.houses[&scene.russians]),
            clears,
            "{profile:?}"
        );
        scene.latch();
        scene.ore(&NEAR_ORE);
        scene.period();
        scene.period();
        assert_eq!(scene.latched(), !clears, "{profile:?}");
        assert_eq!(
            Some(scene.unit_choice()) == scene.harv(),
            clears,
            "{profile:?}: a harvester chosen"
        );
    }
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
            .get(miner)
            .unwrap()
            .mission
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
