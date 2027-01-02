//! Regression tests for Phobos `DropCrate=` through the production
//! destruction transaction (`Simulation::record_the_kill`, the
//! `0x702E4E` hook site). Expectations follow the instruction reading in
//! `phobos_drop_crate`; they are not native goldens.

use crate::rules::phobos_techno_extras::PhobosTechnoExtras;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{KillCallback, KillSource};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::{Simulation, UninitContext};

const RULES: &str = "\
[InfantryTypes]
[VehicleTypes]
0=GIFT
[AircraftTypes]
[BuildingTypes]
[OverlayTypes]
0=SILVER
1=WOOD
2=WATER
[CrateRules]
CrateImg=SILVER
WoodCrateImg=WOOD
WaterCrateImg=WATER
[SILVER]
Crate=yes
[WOOD]
Crate=yes
[WATER]
Crate=yes
[GIFT]
Name=Gift
Strength=100
";

fn rules(gift_keys: &str) -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "{RULES}{gift_keys}\n"
    )))
    .expect("drop-crate rules")
}

fn sim(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 11);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    sim
}

fn destroy(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    sim.record_the_kill(
        id,
        KillSource::Techno(None),
        KillCallback::Terminal,
        UninitContext::new(rules),
    );
}

fn info(rules: &RuleSet) -> PhobosTechnoExtras {
    rules
        .object("GIFT")
        .expect("GIFT type")
        .phobos_techno_extras
        .clone()
}

/// `TechnoExt::GetDropCrateIndex` + `TryToCreateCrate`
/// (`Ext/Techno/Hooks.cpp:667-686`, `Ext/Techno/Body.cpp:579-656`): a
/// `DropCrate=Money` victim leaves exactly one crate carrying the `[Powerups]`
/// slot within the ten-cell ring scan.
#[test]
fn drop_crate_places_its_powerup_near_the_death_cell() {
    let rules = rules("DropCrate=Money");
    assert_eq!(info(&rules).drop_crate, Some(0), "the reader saw Money");
    let mut sim = sim(&rules);
    let victim = sim
        .spawn_object("GIFT", "Americans", 10, 10, 0, &rules)
        .expect("victim");

    destroy(&mut sim, &rules, victim);

    // `TryToCreateCrate` scans outward because the dying object can still
    // occupy its cell, so the first accepted cell is the death cell or a
    // nearby ring. Exactly one crate is placed, within the 10-cell range.
    let grid = sim.map.overlay_grid.as_ref().unwrap();
    let mut crates = Vec::new();
    for x in 0..32u16 {
        for y in 0..32u16 {
            let cell = grid.cell(x, y);
            if cell.overlay_id.is_some()
                && cell.overlay_data == crate::rules::powerups::POWERUP_MONEY as u8
            {
                crates.push((x, y));
            }
        }
    }
    assert_eq!(crates.len(), 1, "one crate is placed: {crates:?}");
    assert!(
        crates[0].0.abs_diff(10) <= 10 && crates[0].1.abs_diff(10) <= 10,
        "the crate lands within the scan range of the death cell: {crates:?}"
    );
}

/// An unset `DropCrate=` leaves nothing: `GetDropCrateIndex` answers `-1`
/// and the hook places no crate.
#[test]
fn an_unset_drop_crate_places_nothing() {
    let rules = rules("");
    let mut sim = sim(&rules);
    let victim = sim
        .spawn_object("GIFT", "Americans", 10, 10, 0, &rules)
        .expect("victim");

    destroy(&mut sim, &rules, victim);

    let grid = sim.map.overlay_grid.as_ref().unwrap();
    assert!(
        (0..32u16).all(|x| (0..32u16).all(|y| grid.cell(x, y).overlay_id.is_none())),
        "no crate appears anywhere on the grid"
    );
}

/// The master switch off clears the type key before the destruction
/// transaction sees it.
#[test]
fn phobos_master_switch_off_places_no_drop_crate() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "{RULES}[General]\nPhobos=no\nDropCrate=Money\n"
    )))
    .expect("drop-crate rules");
    assert!(!rules.phobos());
    assert_eq!(info(&rules).drop_crate, None);
    let mut sim = sim(&rules);
    let victim = sim
        .spawn_object("GIFT", "Americans", 10, 10, 0, &rules)
        .expect("victim");

    destroy(&mut sim, &rules, victim);

    let grid = sim.map.overlay_grid.as_ref().unwrap();
    assert!(
        (0..32u16).all(|x| (0..32u16).all(|y| grid.cell(x, y).overlay_id.is_none())),
        "no crate appears when Phobos is switched off"
    );
}
