//! Ares EMP victims hit by real fire: retail Hills rules with an EMP gun
//! layered in through the map, the attacker ordered by a queued Attack
//! command and every frame stepped by `advance_tick`.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::MissionType;
use crate::sim::pathfinding::PathGrid;
use crate::sim::vision::FogState;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use std::sync::Arc;

/// The Grizzly's and the Destroyer's guns fire one EMP shell each; the
/// warhead's `Malicious=no` keeps the damage path's own warnings quiet. The
/// building tests (`emp_building_tests.rs`) also take the Cloning Vats (not
/// prone by type) and a Flak Cannon made a LaserFencePost. The weaponless
/// civilian truck digs as a mod's Tunnel unit does, slowly (ROT 1).
const PATCH: &str = "[MTNK]\nPrimary=EMPGun\n[DEST]\nPrimary=EMPGun\n\
     [EMPGun]\nDamage=1\nROF=1000\nRange=6\nProjectile=Invisible\nSpeed=100\nWarhead=EMPWH\n\
     [EMPWH]\nCellSpread=2\nMalicious=no\nEMP.Duration=150\n\
     [E1]\nImmuneToEMP=no\n[V3]\nImmuneToEMP=yes\n\
     [NACLON]\nImmuneToEMP=no\n[NASAM]\nLaserFencePost=yes\n\
     [TRUCKB]\nLocomotor={4A582743-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Subterannean\nROT=1\n";

pub(super) fn rules() -> Option<RuleSet> {
    let rules = crate::test_fixture::once_per_process("ares emp victims", || {
        crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(
            PATCH,
        ))
        .map(|retail| retail.rules)
    })?;
    Some(rules.with_fresh_serial())
}

/// The rival arena (human Americans, computer Russians), every cell seen by
/// the Americans, commands executing on the next frame.
pub(super) fn scene(rules: &RuleSet, water: bool) -> (Simulation, Arc<PathGrid>) {
    let mut sim = if water {
        crate::sim::arena_fixture::rival_water_arena(rules, 0xE3B, 32)
    } else {
        crate::sim::arena_fixture::rival_arena(rules, 0xE3B)
    };
    sim.set_input_delay_ticks(0);
    let americans = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(americans));
    *sim.fog = FogState::new(32, 32);
    for y in 0..32 {
        for x in 0..32 {
            sim.fog.mark_visible_for_owner(americans, x, y);
        }
    }
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let grid = path_grid_snapshot(&sim.map.path_grid).expect("arena path grid");
    (sim, grid)
}

pub(super) fn spawn(
    sim: &mut Simulation,
    rules: &RuleSet,
    kind: &str,
    owner: &str,
    rx: u16,
    ry: u16,
) -> u64 {
    sim.spawn_object(kind, owner, rx, ry, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

/// The human Americans send every order: DoList skips a computer House's
/// events, and the order's actor need not be the sender's.
pub(super) fn order(sim: &mut Simulation, command: Command) {
    let americans = sim.interner.intern("Americans");
    let tick = sim.session.tick() + 1;
    sim.queue_command(CommandEnvelope::new(americans, tick, command));
}

pub(super) fn step(sim: &mut Simulation, rules: &RuleSet, grid: &PathGrid) {
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
}

pub(super) fn emp(sim: &Simulation, id: u64) -> i32 {
    sim.entities()
        .get(id)
        .map_or(0, |entity| entity.emp_remaining())
}

pub(super) fn offline(sim: &Simulation, id: u64) -> bool {
    sim.entities()
        .get(id)
        .is_some_and(|entity| entity.deactivated.is_offline())
}

/// Steps until `until` holds, at most `frames` frames; whether it held.
pub(super) fn run(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    frames: u32,
    mut until: impl FnMut(&Simulation) -> bool,
) -> bool {
    for _ in 0..frames {
        if until(sim) {
            return true;
        }
        step(sim, rules, grid);
    }
    until(sim)
}

/// `attacker` fires its EMP shell at `target`; true once `victim` is hit.
pub(super) fn fire(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    attacker: u64,
    target: u64,
    victim: u64,
) -> bool {
    order(
        sim,
        Command::Attack {
            attacker_id: attacker,
            target_id: target,
        },
    );
    run(sim, rules, grid, 60, |sim| emp(sim, victim) > 0)
}

pub(super) fn missions(sim: &Simulation, id: u64) -> (Option<MissionType>, Option<MissionType>) {
    let entity = sim.entities().get(id).unwrap();
    (
        entity.mission.current().known(),
        entity.mission.queued().known(),
    )
}

/// DisableEMPEffect100627F0's Unit Harvester/ResourceGatherer branch: a
/// human War Miner, Chrono Miner (Teleport) and Slave Miner start their
/// saved mission again, Enter for a saved Guard, instead of nothing.
#[test]
fn ares_emp_miners_restart_their_saved_mission() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(rules) = rules() else {
        return;
    };
    let (mut sim, grid) = scene(&rules, false);
    let gun = spawn(&mut sim, &rules, "MTNK", "Russians", 12, 10);
    let harv = spawn(&mut sim, &rules, "HARV", "Americans", 15, 10);
    let cmin = spawn(&mut sim, &rules, "CMIN", "Americans", 15, 11);
    let smin = spawn(&mut sim, &rules, "SMIN", "Americans", 16, 10);
    let miners = [harv, cmin, smin];
    step(&mut sim, &rules, &grid);
    let before = miners.map(|id| missions(&sim, id).0);
    assert!(
        fire(&mut sim, &rules, &grid, gun, harv, harv),
        "HARV is hit"
    );
    for id in miners {
        assert!(
            emp(&sim, id) > 0 && offline(&sim, id),
            "{id} shares the spread"
        );
    }
    assert!(run(&mut sim, &rules, &grid, 200, |sim| miners
        .iter()
        .all(|&id| emp(sim, id) == 0)));
    for (id, before) in miners.into_iter().zip(before) {
        assert!(!offline(&sim, id));
        let expected = match before {
            Some(MissionType::Guard) => Some(MissionType::Enter),
            other => other,
        };
        assert_eq!(missions(&sim, id).0, expected, "saved {before:?}");
    }
}
