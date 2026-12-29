//! Phobos (hook `0x54DADC`): the locomotor a lifted unit gets back at landing
//! is powered as the unit now is, not as it was when the lift began.

use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::{FrameEffects, Simulation};

fn lift_rules(phobos: bool) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=LIFTER\n1=VICTIM\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [LIFTER]\nStrength=150\nArmor=light\nSpeed=5\nROT=5\nSize=6\nSight=10\n\
         Primary=Beam\nCanPassiveAquire=no\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Destroyer\n\
         [VICTIM]\nStrength=300\nArmor=heavy\nSpeed=7\nROT=5\nSize=3\nSight=8\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\nMovementZone=AmphibiousDestroyer\n\
         SpeedType=Hover\n\
         [Projectiles]\n0=Ray\n[Ray]\nInviso=yes\nImage=none\n\
         [Beam]\nDamage=5000\nROF=20\nRange=12\nMinimumRange=3\nSpeed=100\nProjectile=Ray\n\
         Warhead=Lift\n\
         [Warheads]\n0=Lift\n1=Boom\n[Lift]\nIsLocomotor=yes\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Boom]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Clear]\nBuildable=yes\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(phobos);
    rules
}

struct Scene {
    sim: Simulation,
    grid: PathGrid,
    rules: RuleSet,
    lifter: u64,
    victim: u64,
}

impl Scene {
    fn new(rules: RuleSet) -> Self {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        sim.set_input_delay_ticks(0);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let grid = (*path_grid_snapshot(&sim.map.path_grid).unwrap()).clone();
        let lifter = sim
            .spawn_object("LIFTER", "Americans", 10, 16, 0, &rules)
            .unwrap();
        let victim = sim
            .spawn_object("VICTIM", "Russians", 16, 16, 0, &rules)
            .unwrap();
        Self {
            sim,
            grid,
            rules,
            lifter,
            victim,
        }
    }

    fn frame(&mut self) {
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
    }

    /// The lifter's beam takes the victim into the air.
    fn lift(&mut self) {
        let owner = self.sim.interner.get("Americans").unwrap();
        let tick = self.sim.session.tick() + 1;
        self.sim.queue_command(CommandEnvelope::new(
            owner,
            tick,
            Command::Attack {
                attacker_id: self.lifter,
                target_id: self.victim,
            },
        ));
        assert!((0..120).any(|_| {
            self.frame();
            self.lifted() && self.height() > 200
        }));
    }

    fn lifted(&self) -> bool {
        let victim = self.sim.substrate.entities.get(self.victim).unwrap();
        victim.lift().swap_active()
    }

    fn height(&self) -> i32 {
        crate::sim::movement::air_movement::current_fly_height(
            self.sim.substrate.entities.get(self.victim).unwrap(),
            self.sim.substrate.entities.on_bridge(self.victim),
            self.sim.map.resolved_terrain.as_ref(),
        )
    }

    fn drop_victim(&mut self) {
        self.sim.release_locomotor(
            self.lifter,
            true,
            &self.rules,
            None,
            &mut FrameEffects::default(),
        );
        assert!((0..300).any(|_| {
            self.frame();
            !self.lifted()
        }));
    }

    fn deactivate(&mut self) {
        self.sim
            .techno_deactivate_for_test(self.victim, &self.rules, &mut FrameEffects::default());
        self.sim.apply_call_follow_ups_for_test(&self.rules);
    }

    fn reactivate(&mut self) {
        self.sim
            .techno_reactivate_for_test(self.victim, &self.rules);
        self.sim.apply_call_follow_ups_for_test(&self.rules);
    }

    fn powered(&self) -> bool {
        let victim = self.sim.substrate.entities.get(self.victim).unwrap();
        victim.locomotor.as_ref().unwrap().is_powered()
    }
}

/// A Robot Tank whose Control Center goes or comes back while a Magnetron
/// holds it. With Phobos it hovers after landing exactly when it is active;
/// without it, as it did before the lift.
#[test]
fn phobos_landing_powers_the_hover_unit_as_it_now_is() {
    for phobos in [false, true] {
        for (before, after) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut scene = Scene::new(lift_rules(phobos));
            for _ in 0..40 {
                scene.frame();
            }
            if !before {
                scene.deactivate();
                for _ in 0..60 {
                    scene.frame();
                }
            }
            assert_eq!(scene.powered(), before);
            scene.lift();
            if before && !after {
                scene.deactivate();
            } else if !before && after {
                scene.reactivate();
            }
            scene.drop_victim();
            let case = format!("phobos {phobos} before {before} after {after}");
            let expected = if phobos { after } else { before };
            assert_eq!(scene.powered(), expected, "{case}");
            for _ in 0..100 {
                scene.frame();
            }
            assert_eq!(scene.height() > 0, expected, "{case}: hover height");
        }
    }
}

/// One under EMP lands with its own locomotor off, a Hover or a Drive,
/// whatever it had before, and a Chrono Warp's end (`0x00719F17`) is not a
/// landing.
#[test]
fn phobos_end_under_emp_and_from_teleport() {
    for (phobos, hull) in [
        (false, LocomotorKind::Hover),
        (true, LocomotorKind::Hover),
        (false, LocomotorKind::Drive),
        (true, LocomotorKind::Drive),
    ] {
        for (kind, emp, before, expected) in [
            (LocomotorKind::Jumpjet, 100, true, !phobos),
            (LocomotorKind::Jumpjet, 0, true, true),
            (LocomotorKind::Jumpjet, 0, false, phobos),
            (LocomotorKind::Teleport, 100, true, true),
        ] {
            let mut scene = Scene::new(lift_rules(phobos));
            scene
                .sim
                .substrate
                .entities
                .set_emp_remaining_for_test(scene.victim, emp);
            let victim = scene.sim.substrate.entities.get_mut(scene.victim).unwrap();
            let mut locomotor = LocomotorState::for_test_kind(hull);
            if !before {
                locomotor.power_off();
            }
            assert!(locomotor.begin_piggyback(kind, 0));
            victim.locomotor = Some(locomotor);
            super::foot_ai_end_piggyback(
                &mut scene.sim.scenario_rng,
                &mut scene.sim.substrate,
                &scene.sim.interner,
                &scene.sim.houses,
                &scene.sim.map.resolved_terrain,
                scene.sim.session.binary_frame(),
                scene.victim,
                &scene.rules,
            );
            let victim = scene.sim.substrate.entities.get(scene.victim).unwrap();
            let active = victim.locomotor.as_ref().unwrap().active_kind();
            assert_eq!(active, hull);
            assert_eq!(
                scene.powered(),
                expected,
                "phobos {phobos} {hull:?} {kind:?} emp {emp} before {before}"
            );
        }
    }
}
