//! Phobos `[VehicleType] KeepTargetOnMove` through the production Move command
//! and Unit post-Foot AI call: a Move keeps a reachable target, the per-turn
//! range check drops one that left, `ExtraDistance` widens that check, and a
//! stopped Guard with `NoMorePursuit=no` queues Attack instead of dropping it.

use super::world_commands::MegaMissionExecution;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::MegaMissionTarget;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::sim_construction::{intern_rule_type_ids, resolve_type_handles};

/// The object pass' application of the post-Foot-AI decision, which is what
/// the tests drive after asking the production owner for its answer.
fn run_post_foot_ai(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    use super::keep_target_on_move::{KeepTargetAction, set_keep_target_on_move};

    let action = super::keep_target_on_move::update_keep_target_on_move(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.substrate.occupancy,
        &sim.house_alliances,
        &sim.houses,
        &sim.bombs,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        id,
        rules,
    );
    match action {
        KeepTargetAction::Keep => {}
        KeepTargetAction::ClearLatch => {
            set_keep_target_on_move(&mut sim.substrate.entities, id, false);
        }
        KeepTargetAction::DropTarget => {
            let _ = sim.assign_target_represented(id, None, rules, &mut FrameEffects::default());
            set_keep_target_on_move(&mut sim.substrate.entities, id, false);
        }
        KeepTargetAction::QueueAttack => {
            crate::sim::mission::authority::queue_mission(
                &mut sim.substrate.entities,
                id,
                MissionType::Attack,
            );
            set_keep_target_on_move(&mut sim.substrate.entities, id, false);
        }
    }
}

fn rules(extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=TEST\n\
         [TEST]\nStrength=300\nArmor=none\nSpeed=20\nSpeedType=Track\nPrimary=GUN\n{extra}\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=10\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n\
         [WH]\nCellSpread=0\n"
    )))
    .expect("rules")
}

/// `TEST` at (10,10) and an enemy at (target_x,10), the target set directly
/// as a fixture would.
fn scene(extra: &str, target_x: u16) -> (Simulation, RuleSet, u64, u64) {
    let rules = rules(extra);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let attacker = sim
        .spawn_object("TEST", "Americans", 10, 10, 0, &rules)
        .expect("attacker");
    let target = sim
        .spawn_object("TEST", "Russians", target_x, 10, 0, &rules)
        .expect("target");
    sim.substrate
        .entities
        .attack_target_mut_for_test(attacker)
        .expect("attacker")
        .set_for_test(Some(TargetKind::Entity(target)));
    (sim, rules, attacker, target)
}

fn move_order(sim: &mut Simulation, rules: &RuleSet, id: u64, destination: (u16, u16)) {
    let execution = sim.apply_megamission_command(
        id,
        MissionType::Move,
        None,
        Some(TargetKind::Cell(destination.0, destination.1)),
        MegaMissionTarget::Null,
        rules,
        &mut FrameEffects::default(),
    );
    assert_eq!(execution, MegaMissionExecution::Executed);
}

#[test]
fn a_move_keeps_a_reachable_target_and_sets_the_latch() {
    let (mut sim, rules, attacker, target) = scene("KeepTargetOnMove=yes\n", 14);
    move_order(&mut sim, &rules, attacker, (20, 10));
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(
        sim.entities().attack_target_of(attacker),
        Some(TargetKind::Entity(target))
    );
    assert!(entity.keep_target_on_move);
}

#[test]
fn a_later_non_move_command_clears_the_latch() {
    let (mut sim, rules, attacker, _target) = scene("KeepTargetOnMove=yes\n", 14);
    move_order(&mut sim, &rules, attacker, (20, 10));
    assert!(
        sim.entities()
            .get(attacker)
            .expect("attacker")
            .keep_target_on_move
    );
    let execution = sim.apply_megamission_command(
        attacker,
        MissionType::Guard,
        None,
        Some(TargetKind::Cell(10, 10)),
        MegaMissionTarget::Null,
        &rules,
        &mut FrameEffects::default(),
    );
    assert_eq!(execution, MegaMissionExecution::Executed);
    assert!(
        !sim.entities()
            .get(attacker)
            .expect("attacker")
            .keep_target_on_move
    );
}

#[test]
fn a_later_move_with_a_target_clears_the_latch() {
    let (mut sim, rules, attacker, target) = scene("KeepTargetOnMove=yes\n", 14);
    move_order(&mut sim, &rules, attacker, (20, 10));
    let execution = sim.apply_megamission_command(
        attacker,
        MissionType::Move,
        Some(TargetKind::Entity(target)),
        Some(TargetKind::Cell(20, 10)),
        MegaMissionTarget::Null,
        &rules,
        &mut FrameEffects::default(),
    );
    assert_eq!(execution, MegaMissionExecution::Executed);
    assert!(
        !sim.entities()
            .get(attacker)
            .expect("attacker")
            .keep_target_on_move
    );
}

#[test]
fn the_latch_is_part_of_the_state_hash() {
    let (mut sim, _rules, attacker, _target) = scene("KeepTargetOnMove=yes\n", 14);
    let before = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(attacker)
        .expect("attacker")
        .keep_target_on_move = true;
    assert_ne!(sim.state_hash(), before);
}

#[test]
fn a_latched_unit_stays_latched_through_a_snapshot() {
    let (mut sim, rules, attacker, _target) = scene("KeepTargetOnMove=yes\n", 14);
    move_order(&mut sim, &rules, attacker, (20, 10));
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "keep-target", 0);
    let loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("load")
        .sim;
    assert!(
        loaded
            .substrate
            .entities
            .get(attacker)
            .expect("attacker")
            .keep_target_on_move
    );
}

#[test]
fn stock_move_still_clears_the_target() {
    let (mut sim, rules, attacker, _target) = scene("", 14);
    move_order(&mut sim, &rules, attacker, (20, 10));
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(sim.entities().attack_target_of(attacker), None);
    assert!(!entity.keep_target_on_move);
    assert_eq!(
        sim.entities().mission(attacker).unwrap().queued().known(),
        Some(MissionType::Move)
    );
}

#[test]
fn a_target_outside_the_weapon_reach_keeps_the_stock_move_clear() {
    let (mut sim, rules, attacker, _target) = scene("KeepTargetOnMove=yes\n", 30);
    move_order(&mut sim, &rules, attacker, (20, 10));
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(sim.entities().attack_target_of(attacker), None);
    assert!(!entity.keep_target_on_move);
}

#[test]
fn the_unit_ai_drops_a_target_that_left_the_weapon_reach() {
    let (mut sim, rules, attacker, _target) = scene("KeepTargetOnMove=yes\n", 20);
    let entity = sim.substrate.entities.get_mut(attacker).expect("attacker");
    entity.keep_target_on_move = true;
    sim.substrate
        .entities
        .mission_mut_for_test(attacker)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
    run_post_foot_ai(&mut sim, &rules, attacker);
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(sim.entities().attack_target_of(attacker), None);
    assert!(!entity.keep_target_on_move);
}

#[test]
fn extra_distance_widens_the_per_turn_range_check() {
    let (mut sim, rules, attacker, target) = scene(
        "KeepTargetOnMove=yes\nKeepTargetOnMove.ExtraDistance=20\n",
        20,
    );
    let entity = sim.substrate.entities.get_mut(attacker).expect("attacker");
    entity.keep_target_on_move = true;
    sim.substrate
        .entities
        .mission_mut_for_test(attacker)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
    run_post_foot_ai(&mut sim, &rules, attacker);
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(
        sim.entities().attack_target_of(attacker),
        Some(TargetKind::Entity(target))
    );
    assert!(entity.keep_target_on_move);
}

#[test]
fn a_negative_extra_distance_tightens_the_per_turn_check() {
    let (mut sim, rules, attacker, _target) = scene(
        "KeepTargetOnMove=yes\nKeepTargetOnMove.ExtraDistance=-20\n",
        14,
    );
    let entity = sim.substrate.entities.get_mut(attacker).expect("attacker");
    entity.keep_target_on_move = true;
    sim.substrate
        .entities
        .mission_mut_for_test(attacker)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
    run_post_foot_ai(&mut sim, &rules, attacker);
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(sim.entities().attack_target_of(attacker), None);
    assert!(!entity.keep_target_on_move);
}

#[test]
fn a_stopped_guard_without_pursuit_queues_attack() {
    let (mut sim, rules, attacker, target) = scene(
        "KeepTargetOnMove=yes\nKeepTargetOnMove.NoMorePursuit=no\n",
        30,
    );
    let entity = sim.substrate.entities.get_mut(attacker).expect("attacker");
    entity.keep_target_on_move = true;
    sim.substrate
        .entities
        .mission_mut_for_test(attacker)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    run_post_foot_ai(&mut sim, &rules, attacker);
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(
        sim.entities().mission(attacker).unwrap().queued().known(),
        Some(MissionType::Attack)
    );
    assert_eq!(
        sim.entities().attack_target_of(attacker),
        Some(TargetKind::Entity(target))
    );
    assert!(!entity.keep_target_on_move);
}

#[test]
fn a_guard_that_still_pursues_drops_the_target() {
    let (mut sim, rules, attacker, _target) = scene("KeepTargetOnMove=yes\n", 30);
    let entity = sim.substrate.entities.get_mut(attacker).expect("attacker");
    entity.keep_target_on_move = true;
    sim.substrate
        .entities
        .mission_mut_for_test(attacker)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    run_post_foot_ai(&mut sim, &rules, attacker);
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(sim.entities().attack_target_of(attacker), None);
    assert!(!entity.keep_target_on_move);
}

#[test]
fn a_type_without_the_key_clears_the_latched_target() {
    let (mut sim, rules, attacker, _target) = scene("", 14);
    let entity = sim.substrate.entities.get_mut(attacker).expect("attacker");
    entity.keep_target_on_move = true;
    sim.substrate
        .entities
        .mission_mut_for_test(attacker)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
    run_post_foot_ai(&mut sim, &rules, attacker);
    let entity = sim.entities().get(attacker).expect("attacker");
    assert_eq!(sim.entities().attack_target_of(attacker), None);
    assert!(!entity.keep_target_on_move);
}
