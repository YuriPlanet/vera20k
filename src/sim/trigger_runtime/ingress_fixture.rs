//! Trigger fixtures shared by this crate's trigger tests and the tests of
//! crates above it: a native-shaped arena whose maps install their triggers
//! through the production scenario-init readers.

use crate::rules::rule_policy::RulePolicy;
use crate::sim::trigger_runtime::{
    classify_map_triggers, initialize_trigger_definitions, install_authored_cell_trigger_tags,
};
use crate::sim::world::Simulation;

/// The registry index of TriggerType `id`, without registering a missing one.
pub fn trigger_type_index(sim: &Simulation, id: &str) -> usize {
    sim.trigger_runtime
        .definitions
        .trigger_types
        .iter()
        .position(|typ| typ.id == id)
        .unwrap()
}

/// The first live Trigger instance of TriggerType `type_index`.
pub fn live_trigger_of_type(sim: &Simulation, type_index: usize) -> usize {
    sim.trigger_runtime
        .triggers
        .iter()
        .position(|trigger| {
            trigger
                .as_ref()
                .is_some_and(|trigger| trigger.type_index == type_index)
        })
        .unwrap()
}

/// Shared native-shaped arena for synchronous Object and cell-entry consumers.
/// Rules, object construction and owner tracking use production ingress; the
/// three Houses deliberately include two different instances of Country0.
pub fn event_ingress_fixture() -> (
    Simulation,
    crate::rules::ruleset::RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    [crate::sim::intern::InternedId; 3],
) {
    event_ingress_fixture_with_rules("")
}

pub fn event_ingress_fixture_with_rules(
    extra_rules: &str,
) -> (
    Simulation,
    crate::rules::ruleset::RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
    [crate::sim::intern::InternedId; 3],
) {
    let mut countries = String::from("[Countries]\n");
    for index in 0..8 {
        countries.push_str(&format!("{index}=Country{index}\n"));
    }
    for index in 0..8 {
        countries.push_str(&format!("[Country{index}]\n"));
    }
    countries.push_str(
        "[VehicleTypes]\n0=TAGUNIT\n[TAGUNIT]\nStrength=100\nSpeed=5\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    );
    countries.push_str(extra_rules);
    let (mut sim, rules, overlays) =
        crate::sim::world::entry_test_fixture::fixture_with_rules(&countries);
    let houses = std::array::from_fn(|index| {
        let house = sim.interner.intern(&format!("House{index}"));
        let country = sim
            .interner
            .intern(if index == 1 { "Country7" } else { "Country0" });
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                house,
                index as u8,
                Some(country),
                false,
                0,
                10,
            ));
        house
    });
    (sim, rules, overlays, houses)
}

pub fn install_event_ingress_map(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    body: &str,
) -> crate::map::map_file::MapFile {
    let map = trigger_fixture_map(body);
    install_map_triggers(sim, &map);
    install_authored_cell_trigger_tags(
        &sim.session,
        &mut sim.scenario_rng,
        &sim.map.resolved_terrain,
        &mut sim.trigger_runtime,
        &map,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        rules,
    );
    map
}

pub fn spawn_event_ingress_unit(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    house: crate::sim::intern::InternedId,
    cell: (u16, u16),
) -> u64 {
    let owner = sim.interner.resolve(house).to_owned();
    sim.spawn_object_at_height("TAGUNIT", &owner, cell.0, cell.1, 0, 0, rules)
        .expect("fixture cell admits the normal production Unit constructor")
}

/// One fixture INI body behind a minimal map header, read by the production
/// map reader.
pub fn trigger_fixture_map(body: &str) -> crate::map::map_file::MapFile {
    let text = format!(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
         [Basic]\nNewINIFormat=4\n{body}"
    );
    crate::map::map_file::MapFile::from_bytes(text.as_bytes()).unwrap()
}

/// Install the map's trigger definitions through the production scenario-init
/// reader, including authored Teams but no fixed AIMD, EVA or sound tables.
/// Fill (`classify_map_triggers`) stays the caller's next step.
pub fn install_map_triggers(sim: &mut Simulation, map: &crate::map::map_file::MapFile) {
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::from_sources(
            &crate::rules::ini_parser::IniFile::empty(),
            &map.ini,
            RulePolicy::stock_multiplayer(),
        ),
        None,
        None,
        None,
    );
}
