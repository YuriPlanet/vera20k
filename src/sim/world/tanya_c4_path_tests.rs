//! The amphibious C4 carrier's walk to a building across open water.
//!
//! `TANY` is the retail Allied commando of "Operation: Time Lapse": her type
//! carries `SpeedType=Amphibious`, `MovementZone=AmphibiousDestroyer` and
//! `C4=yes`, so the mission sends her across the water to the Psychic
//! Dominator on Alcatraz Island and has her plant the charge that ends it.
//!
//! The walk therefore crosses open water and ends on a building's cell, which
//! the amphibious land row does not admit. The retail `[Water]` land type
//! gives the Amphibious speed type a nonzero row (`Amphibious=100%`), so the
//! water leg is admitted, and the target cell is reached through the Sabotage
//! C4 carrier's own entry admission.

use super::sim_construction::intern_rule_type_ids;
use super::sim_construction::resolve_type_handles;
use super::{FrameEffects, Simulation, TickLane};
use crate::sim::command::Command;

/// The retail rules, a 64x64 arena and a channel of open water at `x == 32`.
fn scene() -> Option<(Simulation, crate::rules::ruleset::RuleSet)> {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?;
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x6fa04f, 64);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let owner = sim.interner.get("Americans")?;
    sim.session.set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        64,
        (0..64).map(|y| (32u16, y)),
    );
    Some((sim, rules))
}

#[test]
fn an_amphibious_c4_carrier_walks_across_water_and_plants_the_charge() {
    let Some((mut sim, rules)) = scene() else {
        return;
    };
    let target = sim
        .spawn_object("GAPOWR", "Russians", 40, 12, 0, &rules)
        .unwrap();
    let tanya = sim
        .spawn_object("TANY", "Americans", 12, 12, 0, &rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::PlantC4 {
            attacker_id: tanya,
            target_building_id: target,
        },
        Some(&rules),
    ));
    let mut crossed_water = false;
    let mut planted = false;
    for _ in 0..1800 {
        sim.advance_app_frame(
            &[],
            &rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::empty(),
        )
        .unwrap();
        if sim.entities().get(tanya).is_some_and(|entity| {
            entity.position.rx() == 32 && entity.position.ry() == 12
        }) {
            crossed_water = true;
        }
        if sim
            .entities()
            .get(target)
            .is_some_and(|entity| entity.building.pending_c4_detonation.pending().is_some())
        {
            planted = true;
            break;
        }
    }
    assert!(
        crossed_water,
        "the amphibious carrier must stand on the water column at x == 32"
    );
    assert!(
        planted,
        "the amphibious carrier must reach the building across the water and plant the charge"
    );
}
