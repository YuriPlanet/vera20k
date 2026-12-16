//! A computer house's first harvester from its war factory: the scan it makes
//! the frame it leaves the factory, while the factory still holds its orders
//! (#5622 f). Original AI latches `House+0x242` there, as gamemd does; VERA AI,
//! and Original AI under Fix Original Gameplay Bugs, do not, and still latch
//! once a harvester out of the factory finds no ore
//! (`miner_system::ignores_factory_miss`).

use super::ResourceType;
use super::pad_nudge_tests::{scene, spawn};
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
use crate::sim::world::{FrameEffects, ObjectAiCtx, Simulation, dispatch_foot_mission};

/// Ore cells within the harvester's scan, east of the war factory.
const ORE: [(u16, u16); 3] = [(29, 21), (29, 22), (30, 22)];

struct Scene {
    sim: Simulation,
    rules: RuleSet,
    grid: PathGrid,
    russians: InternedId,
    factory: u64,
}

/// The Russians, a Normal computer house playing `profile`, with two
/// refineries and a war factory; ore east of the factory when `ore`.
fn factory_scene(profile: AiProfile, ore: bool) -> Option<Scene> {
    let (mut sim, rules, grid) = scene()?;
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
    /// A HARV out of the war factory: ExitObject's War Factory arm
    /// (`0x00444492`) unlimbos it in the bay, linked to the factory, on
    /// Harvest. The Logic loop re-reads its count (`0x0055B613`), so the
    /// new harvester's mission AI runs in the same frame, before the
    /// factory's Unload starts.
    fn deliver_harvester(&mut self) -> u64 {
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
