//! Ares advanced rubble: `BuildingTypeExt::SwitchRubble @ 1000F2B0` from the
//! destruction hook (`0x00441F12`, `10017160`) and the engineer's rebuild
//! (`0x00519FAF`, `100257A0`), and `EngineerRepairable` (`10014850`).

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation};

const RULES: &str = "[InfantryTypes]\n0=ENGI\n\
    [ENGI]\nStrength=75\nSpeed=4\nSpeedType=Foot\nEngineer=yes\n\
    Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
    [BuildingTypes]\n0=BLDG\n1=RUIN\n2=SHED\n3=PASS\n\
    [PASS]\nStrength=100\nIsPassable=yes\n\
    [BLDG]\nStrength=1000\nRepairable=yes\nCapturable=yes\n\
    Rubble.Destroyed=RUIN\nRubble.Destroyed.Strength=-50\n\
    [RUIN]\nStrength=400\nRepairable=yes\nRubble.Intact=BLDG\n\
    [SHED]\nStrength=500\nRepairable=yes\nEngineerRepairable=no\n\
    [Warheads]\n0=Super\n[Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
    [General]\nEngineerCaptureLevel=0.5\n[CombatDamage]\nC4Warhead=Super\n";

fn arena() -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &IniFile::from_str(
            "[BLDG]\nFoundation=2x2\n[RUIN]\nFoundation=2x2\n[SHED]\nFoundation=2x2\n",
        ),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x441F12);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    (sim, rules)
}

fn origin(sim: &Simulation, id: u64) -> (u16, u16) {
    let position = sim.substrate.entities.get(id).unwrap().position;
    (position.rx(), position.ry())
}

/// An Americans engineer on Capture, selected or not, arriving in
/// `building`; then PerCell's building entry.
fn arrive(sim: &mut Simulation, rules: &RuleSet, building: u64, selected: bool) -> u64 {
    use crate::sim::components::{DriveCoord, NavTargetRef};
    use crate::sim::mission::{MissionId, MissionType};
    let engineer = sim
        .spawn_object("ENGI", "Americans", 13, 4, 0, rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(engineer)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(selected);
    sim.substrate
        .mission_assign_exact(engineer, MissionId::from_known(MissionType::Capture), 0)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(engineer)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::Object { id: building }));
    let (rx, ry) = origin(sim, building);
    foot_set_location_marked(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        engineer,
        DriveCoord {
            x: i32::from(rx) * 256 + 128,
            y: i32::from(ry) * 256 + 128,
            z: 0,
        },
        rules,
        None,
    );
    let result = sim
        .infantry_per_cell_building_entry(engineer, rules, None, &mut FrameEffects::default())
        .unwrap();
    assert!(result.return_before_foot);
    engineer
}

/// `EngineerRepairable=no` overrides `Repairable=yes`: no repair action over
/// the damaged building, and an arriving engineer is turned away unspent.
#[test]
fn engineer_repairable_no_keeps_engineers_off_a_damaged_building() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules) = arena();
    let shed = sim
        .spawn_object("SHED", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(shed)
        .unwrap()
        .health
        .set_for_test(100);
    let probe = sim
        .spawn_object("ENGI", "Americans", 4, 4, 0, &rules)
        .unwrap();
    assert_eq!(sim.engineer_building_action(probe, shed, &rules), None);

    let engineer = arrive(&mut sim, &rules, shed, false);

    assert_eq!(
        sim.substrate.entities.get(shed).unwrap().health.current(),
        100
    );
    assert!(
        sim.substrate
            .entities
            .get(engineer)
            .unwrap()
            .is_object_alive()
    );
}
