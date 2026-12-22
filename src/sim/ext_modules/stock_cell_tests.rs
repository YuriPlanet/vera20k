//! Stock waypoint actions (RFC 0001 appendix 5.2) aimed at a plain cell, an
//! object and a waypoint.

use super::{ActionContext, run_action};
use crate::rules::ruleset::RuleSet;
use crate::sim::ext_modules::{ModuleSource, REF_KIND_SHIFT, REF_WAYPOINT, cell_ref, house_ref};
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids};
use vera20k_wasm_ext::{ActionParams, Status, action_kind_id};

const fn waypoint_ref(number: i64) -> i64 {
    (REF_WAYPOINT << REF_KIND_SHIFT) | number
}

fn scene() -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nSpeed=4\nPrimary=BOMB\n\
         [BOMB]\nDamage=30\nRange=5\nWarhead=BLAST\n\
         [BLAST]\nCellSpread=1\nPercentAtMax=1\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("stock cell rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 3);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test()
        .install_waypoints(&std::collections::HashMap::from([(
            4,
            crate::map::waypoints::Waypoint {
                index: 4,
                rx: 9,
                ry: 11,
            },
        )]));
    (sim, rules)
}

fn run(sim: &mut Simulation, rules: &RuleSet, kind: &str, target: i64, cell: i64) -> Status {
    let params = ActionParams {
        cell,
        ..ActionParams::default()
    };
    let mut effects = FrameEffects::default();
    let (_, status) = run_action(
        sim,
        action_kind_id(kind).expect("known action"),
        target,
        &params,
        ActionContext {
            rules,
            overlay_registry: None,
            frame_effects: &mut effects,
            text: "",
            trigger_house: None,
            source: ModuleSource::Mod,
        },
    )
    .expect("valid arguments");
    status
}

/// SetAlternateBase (137) reads its waypoint operand from `cell`.
#[test]
fn a_house_action_takes_a_cell_an_object_or_a_waypoint() {
    let (mut sim, rules) = scene();
    let tank = sim
        .spawn_object("TANK", "Russians", 14, 15, 0, &rules)
        .expect("spawn tank");
    let house = sim.houses().order()[0];
    for (place, expected) in [
        (cell_ref(12, 13), (12, 13)),
        (tank as i64, (14, 15)),
        (waypoint_ref(4), (9, 11)),
    ] {
        assert_eq!(
            run(&mut sim, &rules, "SetAlternateBase", house_ref(0), place),
            Status::Ok
        );
        assert_eq!(
            sim.houses().get(&house).unwrap().alternate_base_center(),
            expected
        );
    }
}

/// DetonateWeaponAt (42) reads its waypoint operand from the target.
#[test]
fn a_cell_target_action_hits_the_plain_cell() {
    let (mut sim, rules) = scene();
    let tank = sim
        .spawn_object("TANK", "Russians", 20, 20, 0, &rules)
        .expect("spawn tank");
    assert_eq!(
        run(&mut sim, &rules, "DetonateWeaponAt", cell_ref(20, 20), 0),
        Status::Ok
    );
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(sim.entities().health(tank).unwrap().current(), 70);
}

#[test]
fn a_place_that_does_not_exist_is_not_found() {
    let (mut sim, rules) = scene();
    for place in [cell_ref(400, 400), waypoint_ref(i64::from(i32::MAX))] {
        assert_eq!(
            run(&mut sim, &rules, "LightningStrike", place, 0),
            Status::NotFound
        );
    }
}
