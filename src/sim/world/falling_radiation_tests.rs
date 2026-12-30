//! Radiation that takes the last Health of a flyer that is already falling
//! (Phobos hook `0x004D7431`).

use super::{FrameEffects, Simulation};
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};

fn rules() -> RuleSet {
    RuleSet::from_ini(&clear_ground_ini(
        "[InfantryTypes]\n0=ROCK\n[VehicleTypes]\n[AircraftTypes]\n\
         [ROCK]\nStrength=150\nArmor=light\nSpeed=9\nExplodes=yes\n\
         Crashable=yes\nJumpJet=yes\nBalloonHover=yes\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
         [Radiation]\nRadApplicationDelay=1\nRadLevelMax=500\nRadLevelFactor=1\n\
         RadSiteWarhead=Hit\nRadDurationMultiple=1\nRadLevelDelay=90\n\
         [Warheads]\n0=Hit\n\
         [Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap()
}

fn shoot_down(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let warhead = sim.interner.intern("Hit");
    let flags = ReceiverCallFlags {
        ignore_defenses: true,
        arg6: true,
    };
    let event =
        EntityDamageEvent::direct_receiver(id, 500, 0, RAD_NO_ATTACKER, None, warhead, flags);
    sim.commit_direct_damage_receiver(rules, None, event, &mut FrameEffects::default());
}

/// A falling wreck can regain some Health, and radiation near the ground takes
/// it again. The wreck falls on in that frame.
#[test]
fn a_wreck_falls_on_through_radiation() {
    for phobos in [false, true] {
        let mut rules = rules();
        rules.set_phobos_for_test(phobos);
        let mut sim = rival_arena(&rules, 31);
        let wreck = sim
            .spawn_object("ROCK", "Russians", 10, 16, 0, &rules)
            .unwrap();
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        let fall = |sim: &mut Simulation| {
            let height = |sim: &Simulation| {
                let wreck = sim.substrate.entities.get(wreck).unwrap();
                crate::sim::movement::ground_pose::position_world_coord(&wreck.position).z
            };
            let before = height(sim);
            let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            (height(sim), before - height(sim))
        };
        assert!(sim.apply_command(
            "Russians",
            &crate::sim::command::Command::Move {
                entity_id: wreck,
                target_rx: 20,
                target_ry: 16,
            },
            Some(&rules),
        ));
        let climbs = (0..300).any(|_| fall(&mut sim).0 >= 400);
        assert!(climbs, "it takes off");
        shoot_down(&mut sim, &rules, wreck);
        let mut heights = Vec::new();
        while heights.last().is_none_or(|&height| height > 150) {
            heights.push(fall(&mut sim).0);
            assert!(heights.len() < 60, "Phobos {phobos}: {heights:?}");
        }
        let center = {
            let position = &sim.substrate.entities.get(wreck).unwrap().position;
            (position.rx(), position.ry())
        };
        sim.apply_radiation_detonation_for_test(
            crate::sim::radiation::RadDetonation {
                rx: center.0,
                ry: center.1,
                rad_level: 500,
                spread: 2,
                rad_type: None,
                firing_house: None,
                invoker: None,
            },
            "TEMPERATE",
            &rules,
        );
        let (_, health) = sim.substrate.entities.get_mut_with_health(wreck).unwrap();
        health.set(1);
        let (_, fallen) = fall(&mut sim);
        let health = sim.substrate.entities.health(wreck).unwrap().current();
        assert_eq!(health, 0, "Phobos {phobos}: radiation reaches it");
        assert!(fallen > 0, "Phobos {phobos}: {fallen}");
    }
}
