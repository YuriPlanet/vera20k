//! Phobos targeting cadence through the simulation: the per-side and per-type
//! `...TargetingDelay=` keys the passive scan re-arms with
//! (`TechnoClass::Retaliate_And_Scan @ 0x00709820`, Phobos hook at `0x70982C`)
//! and `DistributeTargetingFrame=`'s first-timer spread
//! (`TechnoClass_Init @ 0x006F42F7`, `src/Ext/Techno/Hooks.cpp`).
use super::ObjectAiCtx;
use super::target_scan::{
    PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES, PlannedPassiveScan, commit_planned_passive_scan,
    resolved_targeting_delay, scan,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::combat::ScanMission;
use crate::sim::mission::mega_mission::MegaMission;
use crate::sim::world::Simulation;

/// The arena's rules: one tracked vehicle type, plus `general`/`tank` keys.
fn rules(general: &str, tank: &str) -> RuleSet {
    let ini: IniFile = clear_ground_ini(&format!(
        "[General]\n{general}\
         [VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=100\nSpeed=4\nSight=6\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n{tank}"
    ));
    RuleSet::from_ini(&ini).expect("targeting rules")
}

/// The cadence `id`'s next scan re-arms with, as the passive block reads it.
fn delay(sim: &Simulation, rules: &RuleSet, id: u64, area_guard: bool) -> i32 {
    resolved_targeting_delay(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
        area_guard,
    )
}

/// The passive scan's timer `(start frame, duration)`.
fn timer(sim: &Simulation, id: u64) -> (u32, u32) {
    let (_, hot) = sim
        .substrate
        .entities
        .get_with_hot(id)
        .expect("spawned object");
    let timer = hot.passive_scan().timer();
    (timer.start_frame(), timer.duration())
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, owner: &str, x: u16, y: u16) -> u64 {
    sim.spawn_object("TANK", owner, x, y, 0, rules)
        .unwrap_or_else(|| panic!("TANK for {owner} spawns"))
}

fn attack_move(sim: &mut Simulation, id: u64) {
    *sim.substrate
        .entities
        .get_mut(id)
        .expect("attack mover")
        .seldom
        .mega_mission = MegaMission::attack_move(None);
}

const PER_SIDE: &str = "Phobos=yes\nNormalTargetingDelay=27\nGuardAreaTargetingDelay=36\n\
     AINormalTargetingDelay=11\nPlayerNormalTargetingDelay=12\n\
     AIGuardAreaTargetingDelay=13\nPlayerGuardAreaTargetingDelay=14\n\
     AIAttackMoveTargetingDelay=15\nPlayerAttackMoveTargetingDelay=16\n";

#[test]
fn each_side_reads_its_own_normal_and_guard_area_delay() {
    let rules = rules(PER_SIDE, "");
    let mut sim = rival_arena(&rules, 626);
    let human = spawn(&mut sim, &rules, "Americans", 10, 10);
    let ai = spawn(&mut sim, &rules, "Russians", 20, 20);

    assert_eq!(delay(&sim, &rules, human, false), 12);
    assert_eq!(delay(&sim, &rules, ai, false), 11);
    assert_eq!(delay(&sim, &rules, human, true), 14);
    assert_eq!(delay(&sim, &rules, ai, true), 13);
}

#[test]
fn an_attack_mover_reads_the_attack_move_keys_before_area_guard() {
    let rules = rules(PER_SIDE, "");
    let mut sim = rival_arena(&rules, 626);
    let human = spawn(&mut sim, &rules, "Americans", 10, 10);
    let ai = spawn(&mut sim, &rules, "Russians", 20, 20);

    attack_move(&mut sim, human);
    attack_move(&mut sim, ai);
    assert_eq!(delay(&sim, &rules, human, false), 16);
    assert_eq!(delay(&sim, &rules, ai, false), 15);
    // Phobos tests MegaMissionIsAttackMove before Mission::Area_Guard.
    assert_eq!(delay(&sim, &rules, human, true), 16);
    assert_eq!(delay(&sim, &rules, ai, true), 15);

    // The clients' Phobos goes by the mission alone, as the original.
    let mut rules = rules;
    let general = &rules.general;
    let stock = [
        general.guard_area_targeting_delay,
        general.normal_targeting_delay,
    ];
    for client in crate::rules::cncnet_client::CncnetClient::ALL {
        rules.set_recording_for_test(Some(crate::rules::recording_rules::RecordingRules::new(
            client,
        )));
        assert_eq!(
            [true, false].map(|guard| delay(&sim, &rules, human, guard)),
            stock
        );
    }
}

#[test]
fn a_techno_types_own_key_wins_over_the_general_one() {
    let rules = rules(
        PER_SIDE,
        "PlayerNormalTargetingDelay=70\nAINormalTargetingDelay=71\n",
    );
    let mut sim = rival_arena(&rules, 626);
    let human = spawn(&mut sim, &rules, "Americans", 10, 10);
    let ai = spawn(&mut sim, &rules, "Russians", 20, 20);

    assert_eq!(delay(&sim, &rules, human, false), 70);
    assert_eq!(delay(&sim, &rules, ai, false), 71);
    assert_eq!(
        delay(&sim, &rules, human, true),
        14,
        "an unset type key inherits [General]"
    );
}

#[test]
fn without_the_keys_the_stock_delays_stand_whether_phobos_is_on_or_off() {
    for general in [
        "NormalTargetingDelay=27\nGuardAreaTargetingDelay=36\n",
        "Phobos=yes\nNormalTargetingDelay=27\nGuardAreaTargetingDelay=36\n",
    ] {
        let rules = rules(general, "");
        let mut sim = rival_arena(&rules, 626);
        let human = spawn(&mut sim, &rules, "Americans", 10, 10);
        let ai = spawn(&mut sim, &rules, "Russians", 20, 20);
        for id in [human, ai] {
            assert_eq!(delay(&sim, &rules, id, false), 27);
            assert_eq!(delay(&sim, &rules, id, true), 36);
        }
    }
}

#[test]
fn distribute_targeting_frame_spreads_an_ai_first_scan_by_0_to_15_frames() {
    let rules = rules("Phobos=yes\nDistributeTargetingFrame=yes\n", "");
    let mut sim = rival_arena(&rules, 626);
    let ai = spawn(&mut sim, &rules, "Russians", 10, 10);
    let human = spawn(&mut sim, &rules, "Americans", 20, 20);

    let (start, duration) = timer(&sim, ai);
    assert_eq!(start, sim.session.binary_frame());
    assert!(
        (PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES..=PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES + 15)
            .contains(&duration),
        "AI first scan is spread, got {duration}"
    );
    assert_eq!(
        timer(&sim, human).1,
        PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES,
        "DistributeTargetingFrame.AIOnly defaults on, so a human keeps 45"
    );
}

#[test]
fn ai_only_off_also_spreads_a_humans_first_scan() {
    let rules = rules(
        "Phobos=yes\nDistributeTargetingFrame=yes\nDistributeTargetingFrame.AIOnly=no\n",
        "",
    );
    let mut sim = rival_arena(&rules, 626);
    let human = spawn(&mut sim, &rules, "Americans", 10, 10);

    let duration = timer(&sim, human).1;
    assert!(
        (PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES..=PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES + 15)
            .contains(&duration),
        "a human's first scan is spread, got {duration}"
    );
}

#[test]
fn a_type_turning_distribution_off_keeps_the_construction_delay() {
    let rules = rules(
        "Phobos=yes\nDistributeTargetingFrame=yes\n",
        "DistributeTargetingFrame=no\n",
    );
    let mut sim = rival_arena(&rules, 626);
    let ai = spawn(&mut sim, &rules, "Russians", 10, 10);

    assert_eq!(timer(&sim, ai).1, PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES);
}

#[test]
fn distribution_off_leaves_the_construction_delay_for_every_owner() {
    let rules = rules("Phobos=yes\n", "");
    let mut sim = rival_arena(&rules, 626);
    let ai = spawn(&mut sim, &rules, "Russians", 10, 10);
    let human = spawn(&mut sim, &rules, "Americans", 20, 20);

    for id in [ai, human] {
        assert_eq!(timer(&sim, id).1, PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES);
    }
}

/// `Retaliate_And_Scan` through the production `WorldScan`: the timer it arms
/// carries the configured side's key plus its unconditional `RandomRanged(0, 2)`
/// (`0x00709820..0x007098B6`, Phobos' delay pick at `0x70982C`).
#[test]
fn retaliate_and_scan_arms_the_timer_with_the_configured_side_delay() {
    let rules = rules(PER_SIDE, "");
    let mut sim = rival_arena(&rules, 626);
    let human = spawn(&mut sim, &rules, "Americans", 10, 10);
    let ai = spawn(&mut sim, &rules, "Russians", 20, 20);
    sim.session.set_binary_frame_for_test(100);

    for id in [human, ai] {
        let mut ctx = ObjectAiCtx::default();
        scan(&mut sim, id, &rules, ScanMission::Guard, &mut ctx, None);
        let (start, duration) = timer(&sim, id);
        let expected = if id == human { 12 } else { 11 };
        assert_eq!(start, 100, "the scan stamps its own frame");
        assert!(
            (expected..=expected + 2).contains(&(duration as i32)),
            "scan for {id} re-armed with {duration}, expected {expected}+0..=2"
        );
    }
}

/// Phobos tests MegaMissionIsAttackMove before Mission::Area_Guard, and the
/// production host feeds the same mission fact into the delay pick.
#[test]
fn retaliate_and_scan_uses_the_attack_move_key_of_an_attack_mover() {
    let rules = rules(PER_SIDE, "");
    let mut sim = rival_arena(&rules, 626);
    let human = spawn(&mut sim, &rules, "Americans", 10, 10);
    attack_move(&mut sim, human);
    sim.session.set_binary_frame_for_test(100);

    let mut ctx = ObjectAiCtx::default();
    scan(&mut sim, human, &rules, ScanMission::Guard, &mut ctx, None);
    let (start, duration) = timer(&sim, human);
    assert_eq!(start, 100);
    assert!(
        (16..=18).contains(&(duration as i32)),
        "PlayerAttackMoveTargetingDelay=16 plus 0..=2, got {duration}"
    );
}

/// The planned commit path (`parallel_ai`'s empty passive scan) resolves the
/// same keys, not only the live scan above.
#[test]
fn the_planned_empty_passive_scan_arms_the_same_configured_delay() {
    let rules = rules(PER_SIDE, "");
    let mut sim = rival_arena(&rules, 626);
    let human = spawn(&mut sim, &rules, "Americans", 10, 10);

    let slot = sim.substrate.entities.slot_of(human).expect("human slot");
    let delay = delay(&sim, &rules, human, false);
    commit_planned_passive_scan(
        &mut sim.substrate.entities,
        &mut sim.scenario_rng,
        &mut sim.scan_batch,
        PlannedPassiveScan {
            delay,
            clears_retarget_after_stop: false,
            met_idle_disguise: false,
            requires_held_target: false,
            passively_acquired: false,
        },
        slot,
        200,
        human,
    );
    let (start, duration) = timer(&sim, human);
    assert_eq!(start, 200);
    assert!(
        (12..=14).contains(&(duration as i32)),
        "PlayerNormalTargetingDelay=12 plus 0..=2, got {duration}"
    );
}
