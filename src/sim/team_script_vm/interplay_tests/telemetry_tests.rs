//! Team-script tests moved from `sim/telemetry_tests.rs`.

use crate::map::entities::EntityCategory;
use crate::sim::combat::Health;
use crate::sim::house_state::HouseState;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::telemetry::{HousePopulation, TelemetrySnapshot};
use crate::sim::world::Simulation;

fn house_row<'a>(snapshot: &'a TelemetrySnapshot, name: &str) -> &'a HousePopulation {
    snapshot
        .houses
        .iter()
        .find(|house| house.name == name)
        .unwrap_or_else(|| panic!("no house row for {name} in {snapshot:?}"))
}

#[test]
fn roster_keeps_identical_names_in_distinct_categories_and_reads_team_flags() {
    let mut sim = Simulation::with_seed(83);
    crate::sim::team_script_vm::attach(&mut sim);
    let owner = sim.intern("Americans");
    let kind = sim.intern("SharedName");
    let script = sim.intern("Script");
    sim.houses_mut_for_test()
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    let mut members = Vec::new();
    for category in [EntityCategory::Unit, EntityCategory::Infantry] {
        members.push(sim.insert_synthetic_techno_for_diagnostics(
            3,
            3,
            0,
            0,
            owner,
            Health::new(100),
            kind,
            category,
            0,
            1,
            false,
        ));
    }
    sim.team_script_vm_mut()
        .vm_mut()
        .create_team(owner, script, members, 0);
    let snapshot = sim.telemetry_snapshot();
    let house = house_row(&snapshot, "Americans");
    assert_eq!(house.roster.len(), 2);
    assert_eq!(house.counts.unit, 1);
    assert_eq!(house.counts.infantry, 1);
    assert_eq!(house.squads[0].composition.len(), 2);
    assert_eq!(house.squads[0].members, 2);
    assert!(house.squads[0].formed, "read the actual Team owner");
    assert!(!house.squads[0].under_strength);
    assert!(!house.squads[0].suspended);
}
