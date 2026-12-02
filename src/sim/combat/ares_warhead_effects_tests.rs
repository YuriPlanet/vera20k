//! Ares 3.0 WarheadTypeExt effects part 2 through the production detonation,
//! receiver, curtain and fire-error owners: IronCurtain.Duration/Cap with the
//! TechnoType curtain modifiers, MindControl.Permanent,
//! Sonar.Duration, DisableWeapons.Duration and InfDeathAnim.

use super::{EntityDamageEvent, ReceiverCallFlags};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation};

/// A firer and a Strength-1000 `TARGET` (with `target_ini`), the weapon `GUN`
/// (Damage 30, warhead `WH` with `wh_ini`), the curtain-stopping warhead
/// `STOP` and `extra` sections.
fn rules(wh_ini: &str, target_ini: &str, extra: &str) -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TARGET\n\
         [WeaponTypes]\n0=GUN\n\
         [GUN]\nDamage=30\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n1=STOP\n\
         [STOP]\nCellSpread=1\nIronCurtain.Duration=-100\n\
         [WH]\nCellSpread=1\nVerses=50%,50%,50%,50%,50%,50%,50%,50%,50%,50%,50%\n{wh_ini}\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nPrimary=GUN\n\
         [TARGET]\nStrength=1000\nArmor=none\nSpeed=6\nPrimary=GUN\n{target_ini}\n{extra}"
    )))
    .expect("warhead effect rules")
}

fn scene(rules: &RuleSet) -> (Simulation, u64, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x1C_AA);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, rules)
        .expect("firer");
    let target = sim
        .spawn_object("TARGET", "Russians", 23, 20, 0, rules)
        .expect("target");
    (sim, firer, target)
}

/// The same aftermath (1004AB50) restarts the SonarTimer with
/// `Sonar.Duration` only while that is longer than the time left, which
/// CloakDisallowed (10043A40) then reads.
#[test]
fn sonar_duration_extends_the_sonar_timer() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("Sonar.Duration=60\n", "", "");
    let (mut sim, firer, target) = scene(&rules);
    let hit = |sim: &mut Simulation| {
        let event = EntityDamageEvent::direct_receiver(
            target,
            10,
            0,
            firer,
            None,
            sim.interner.intern("WH"),
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        let _ =
            sim.commit_direct_damage_receiver(&rules, None, event, &mut FrameEffects::default());
    };
    let left = |sim: &Simulation| {
        let frame = sim.session.binary_frame() as i32;
        sim.entities()
            .get(target)
            .unwrap()
            .seldom
            .ares
            .sonar_timer
            .remaining(frame)
    };
    hit(&mut sim);
    assert_eq!(left(&sim), 60);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .seldom
        .ares
        .sonar_timer
        .start(sim.session.binary_frame() as i32, 90);
    hit(&mut sim);
    assert_eq!(left(&sim), 90, "a longer running timer is kept");
}
