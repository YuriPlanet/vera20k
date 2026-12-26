//! `DetonateWeapon` (1025) through the module action call: its target object
//! and its source.

use super::{ActionContext, run_action};
use crate::rules::ruleset::RuleSet;
use crate::sim::ext_modules::{ModuleSource, cell_ref};
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids};
use vera20k_wasm_ext::{ActionParams, Status, action_kind_id};

fn scene() -> (Simulation, RuleSet) {
    let verses = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[VehicleTypes]\n0=TANK\n1=YURI\n2=DRONE\n\
         [TANK]\nStrength=100\nArmor=none\nSpeed=4\nPrimary=BOMB\n\
         [YURI]\nStrength=100\nArmor=none\nSpeed=4\nPrimary=MIND\n\
         [DRONE]\nStrength=100\nArmor=none\nSpeed=4\nPrimary=BITE\n\
         [BOMB]\nDamage=30\nRange=5\nWarhead=BLAST\n\
         [BLAST]\nCellSpread=1\nPercentAtMax=1\n{verses}\
         [MIND]\nDamage=1\nRange=5\nWarhead=CONTROL\n[CONTROL]\nMindControl=yes\n{verses}\
         [BITE]\nDamage=50\nRange=2\nWarhead=PARA\nLimboLaunch=yes\n[PARA]\nParasite=yes\n{verses}"
    )))
    .expect("detonation rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 3);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    (sim, rules)
}

fn detonate(sim: &mut Simulation, rules: &RuleSet, weapon: &str, target: i64, source: u64) {
    let params = ActionParams {
        id: rules.weapon_index(weapon).expect("weapon") as i32,
        other: source as i64,
        ..ActionParams::default()
    };
    let mut effects = FrameEffects::default();
    let (_, status) = run_action(
        sim,
        action_kind_id("DetonateWeapon").expect("known action"),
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
    assert_eq!(status, Status::Ok);
    sim.apply_call_follow_ups(rules, &mut effects);
}

fn owner(sim: &Simulation, id: u64) -> String {
    let owner = sim.entities().get(id).expect("live object").owner();
    sim.interner().resolve(owner).to_owned()
}

#[test]
fn a_mind_control_weapon_captures_an_object_but_not_a_cell() {
    let (mut sim, rules) = scene();
    let tank = sim
        .spawn_object("TANK", "Russians", 20, 20, 0, &rules)
        .expect("spawn tank");
    let yuri = sim
        .spawn_object("YURI", "Americans", 24, 24, 0, &rules)
        .expect("spawn controller");
    detonate(&mut sim, &rules, "MIND", cell_ref(20, 20), yuri);
    assert_eq!(owner(&sim, tank), "Russians");
    detonate(&mut sim, &rules, "MIND", tank as i64, yuri);
    assert_eq!(owner(&sim, tank), "Americans");
}

#[test]
fn an_object_or_a_cell_target_takes_the_area_damage() {
    let (mut sim, rules) = scene();
    let tank = sim
        .spawn_object("TANK", "Russians", 20, 20, 0, &rules)
        .expect("spawn tank");
    detonate(&mut sim, &rules, "BOMB", tank as i64, 0);
    assert_eq!(sim.entities().health(tank).unwrap().current(), 70);
    detonate(&mut sim, &rules, "BOMB", cell_ref(20, 20), 0);
    assert_eq!(sim.entities().health(tank).unwrap().current(), 40);
}

#[test]
fn a_parasite_source_survives_its_own_weapon() {
    let (mut sim, rules) = scene();
    let tank = sim
        .spawn_object("TANK", "Russians", 20, 20, 0, &rules)
        .expect("spawn tank");
    let drone = sim
        .spawn_object("DRONE", "Americans", 24, 24, 0, &rules)
        .expect("spawn drone");
    for target in [cell_ref(20, 20), tank as i64] {
        detonate(&mut sim, &rules, "BITE", target, drone);
        assert!(sim.entities().is_object_alive(drone));
    }
}
