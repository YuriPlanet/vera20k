//! Regression: a computer house loses its refinery in combat, then receives a
//! replacement refinery elsewhere on the map. The surviving harvester must
//! leave Harvest while the house has no refinery, and must go back to
//! harvesting and consume ore once the replacement refinery is standing.

use super::ResourceType;
use super::pad_nudge_tests::{scene, spawn};
use crate::rules::vera_ai::AiProfile;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::tiberium::test_support::{
    bales_at, overlay_registry_with_land, place_tiberium_on_map,
};
use crate::sim::world::{FrameEffects, Simulation};

/// A generous ore patch, within every long scan on the 40x40 arena and big
/// enough that the harvester cannot exhaust it while the test runs.
const ORE: [(u16, u16); 8] = [
    (24, 12),
    (24, 13),
    (25, 13),
    (25, 12),
    (26, 12),
    (26, 13),
    (24, 14),
    (25, 14),
];

fn frames(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    grid: &crate::sim::pathfinding::PathGrid,
    count: u32,
) {
    for _ in 0..count {
        let commands = sim.take_due_commands();
        sim.advance_tick(
            &commands,
            Some(rules),
            Some(grid),
            Some(overlay_registry_with_land()),
            33,
        );
    }
}

fn ore_left(sim: &Simulation) -> u32 {
    ORE.iter()
        .map(|&(x, y)| u32::from(bales_at(sim, x, y)))
        .sum()
}

/// Kill a building through the ordinary combat receiver with the retail
/// absolute-damage warhead, as a player's weapons would: NowDead contacts
/// (RUN_AWAY/C4) and the destructor's Remove_Tracking both run.
fn kill(sim: &mut Simulation, rules: &crate::rules::ruleset::RuleSet, id: u64) {
    let warhead = sim.interner.intern("Super");
    let hit = EntityDamageEvent::direct_receiver(
        id,
        100_000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(rules, None, &[hit], &mut FrameEffects::default());
}

#[test]
fn old_harvester_returns_to_harvest_after_its_refinery_is_lost_and_rebuilt() {
    let Some((mut sim, rules, grid)) = scene() else {
        return;
    };
    let russians = sim.interner.get("Russians").unwrap();
    {
        let house = sim.houses.get_mut(&russians).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Normal);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 100);
    }
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(40, 40));
    spawn(&mut sim, &rules, "GAPOWR", "Americans", 34, 34);
    let refinery = spawn(&mut sim, &rules, "NAREFN", "Russians", 10, 10);
    for cell in ORE {
        place_tiberium_on_map(&mut sim, cell, ResourceType::Ore, 11);
    }
    let harv = sim.interner.get("HARV").unwrap();
    let miners: Vec<u64> = sim
        .substrate
        .entities
        .values()
        .filter(|e| e.owner() == russians && e.type_ref() == harv)
        .map(|e| e.stable_id())
        .collect();
    assert_eq!(miners.len(), 1);
    let miner = miners[0];
    let harvest = MissionId::from_known(MissionType::Harvest);

    // Harvest for a while so the loop is established.
    let before = ore_left(&sim);
    frames(&mut sim, &rules, &grid, 400);
    assert!(ore_left(&sim) < before, "the harvester works the ore field");

    // Destroy the refinery in combat and let the house sit without one.
    kill(&mut sim, &rules, refinery);
    frames(&mut sim, &rules, &grid, 200);
    assert!(
        !sim.substrate.entities.is_object_alive(refinery),
        "the hit destroys the refinery"
    );
    assert_ne!(
        sim.substrate
            .entities
            .mission(miner)
            .map(|mission| mission.current()),
        Some(harvest),
        "the harvester leaves Harvest while the house has no refinery"
    );
    let without_refinery = ore_left(&sim);

    // A replacement refinery stands elsewhere; the same old harvester returns.
    let _refinery2 = spawn(&mut sim, &rules, "NAREFN", "Russians", 10, 16);
    frames(&mut sim, &rules, &grid, 600);
    assert_eq!(
        sim.substrate
            .entities
            .mission(miner)
            .map(|mission| mission.current()),
        Some(harvest),
        "the old harvester should be harvesting again"
    );
    assert!(
        ore_left(&sim) < without_refinery,
        "the old harvester keeps working the ore field ({} -> {} left)",
        without_refinery,
        ore_left(&sim)
    );
}
