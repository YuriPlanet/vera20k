//! Phobos `TurretRecoil.Suppress=` on the FireAt recoil arm through
//! production: a shot whose weapon suppresses recoil leaves the firer's
//! turret and barrel at rest (`Ext/Techno/Hooks.Firing.cpp:820-833`).

use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::RetailBattleRules;
use crate::sim::command::Command;
use crate::sim::vision::FogState;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

/// Retail `MTNK` with recoil enabled and its `105mm` carrying the switch.
fn suppressed_tank_rules(suppress: &str) -> Option<RetailBattleRules> {
    crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(
        &format!(
            "[MTNK]\nTurretRecoil=yes\n\
             [105mm]\nTurretRecoil.Suppress={suppress}\n"
        ),
    ))
}

/// The same tank with a one-frame ROF and a long recovery, so a second shot
/// arrives while the first shot's displacement is still on the turret.
fn rapid_fire_tank_rules() -> Option<RetailBattleRules> {
    crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(
        "[MTNK]\nTurretRecoil=yes\nTurretRecoverFrames=40\n\
         [105mm]\nTurretRecoil.Suppress=no\nROF=1\n",
    ))
}

/// A Grizzly ordered to attack a passive Grizzly three cells east.
fn tank_attack(rules: &crate::rules::ruleset::RuleSet) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0xF1A3_E000);
    sim.fog = FogState::new(32, 32);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let source = sim
        .spawn_object("MTNK", "Americans", 16, 16, 64, rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 19, 16, 0, rules)
        .unwrap();
    sim.fog.mark_visible_for_owner(owner, 19, 16);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: source,
            target_id: target
        },
        Some(rules),
    ));
    (sim, source)
}

/// Run until the Grizzly's shot leaves FireAt, then answer whether its recoil
/// state is armed right after that frame.
fn recoil_after_first_shot(rules: &crate::rules::ruleset::RuleSet) -> bool {
    let (mut sim, source) = tank_attack(rules);
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    let fired = (0..64).any(|_| {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        sim.fire_events
            .iter()
            .any(|shot| shot.attacker_id == source)
    });
    assert!(fired, "the Grizzly did not fire");
    sim.substrate.entities.get(source).unwrap().voxel_recoil().1
}

/// Run until the Grizzly has fired twice while its first recoil is still
/// active, then return the two-part travel left by the second shot and
/// whether the first recoil was still active when the second shot arrived.
fn recoil_after_second_shot(rules: &crate::rules::ruleset::RuleSet) -> ([f32; 2], bool) {
    let (mut sim, source) = tank_attack(rules);
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    let mut shots = 0;
    for _ in 0..64 {
        let active_before = sim.substrate.entities.get(source).unwrap().voxel_recoil().1;
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        let fired = sim
            .fire_events
            .iter()
            .filter(|shot| shot.attacker_id == source)
            .count();
        if fired > 0 {
            shots += fired;
            if shots >= 2 {
                return (
                    sim.substrate.entities.get(source).unwrap().voxel_recoil().0,
                    active_before,
                );
            }
        }
    }
    panic!("the Grizzly did not fire twice");
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_weapon_that_suppresses_recoil_leaves_the_firing_tank_at_rest() {
    let Some(armed) = suppressed_tank_rules("no") else {
        return;
    };
    assert!(
        armed.rules.phobos(),
        "the weapon key switches Phobos on by itself"
    );
    let Some(suppressed) = suppressed_tank_rules("yes") else {
        return;
    };
    assert!(suppressed.rules.phobos());
    // The control shot arms the native recoil arm.
    assert!(
        recoil_after_first_shot(&armed.rules),
        "an ordinary 105mm shot must recoil"
    );
    // `TurretRecoil.Suppress=yes` returns before the whole arm.
    assert!(
        !recoil_after_first_shot(&suppressed.rules),
        "a suppressed shot must leave the turret and barrel at rest"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_phobos_unit_restarts_recoil_from_zero_on_a_rapid_refire() {
    let Some(phobos) = rapid_fire_tank_rules() else {
        return;
    };
    assert!(phobos.rules.phobos());
    let (travel, active_before) = recoil_after_second_shot(&phobos.rules);
    assert!(
        active_before,
        "the second shot must arrive while the first recoil is active"
    );
    // Native preserves the first shot's displacement, so it would be about
    // two steps (4 px) after the second shot; Phobos zeroes it first.
    assert!(
        travel.iter().all(|part| *part < 3.0),
        "the Phobos arm must zero travel before refiring, got {travel:?}"
    );
}
