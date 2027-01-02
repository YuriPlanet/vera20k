//! Phobos (hook `0x737D57`): a `Crashable=` vehicle killed while a Magnetron
//! holds it crashes like any other of its type.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_aoe::AreaDamageReceiver;
use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::{FrameEffects, Simulation};

fn lift_rules(phobos: bool, crashable: bool) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=LIFTER\n1=VICTIM\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [LIFTER]\nStrength=150\nArmor=light\nSpeed=5\nROT=5\nSize=6\nSight=10\n\
         Primary=Beam\nCanPassiveAquire=no\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Destroyer\n\
         [VICTIM]\nStrength=300\nArmor=heavy\nSpeed=7\nROT=5\nSize=3\nSight=8\n\
         JumpJet=yes\nJumpjetSpeed=30\nJumpjetClimb=10\nJumpjetCrash=40\nJumpjetHeight=500\n\
         Crashable={crashable}\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\nMovementZone=Fly\n\
         [Projectiles]\n0=Ray\n[Ray]\nInviso=yes\nImage=none\n\
         [Beam]\nDamage=5000\nROF=20\nRange=12\nMinimumRange=3\nSpeed=100\nProjectile=Ray\n\
         Warhead=Lift\n\
         [Warheads]\n0=Lift\n1=Boom\n[Lift]\nIsLocomotor=yes\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Boom]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Clear]\nBuildable=yes\n",
    )))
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

    /// Units the lifter's house killed and the victim's house lost.
    fn booked(&self) -> (u32, u32) {
        let stats = |name| {
            let house = self.sim.interner.get(name).unwrap();
            self.sim.houses[&house].stats()
        };
        (
            stats("Americans").units_killed(),
            stats("Russians").units_lost(),
        )
    }

    /// The lifter's side hits the victim down to `left` health.
    fn hit(&mut self, left: i32) {
        let health = self
            .sim
            .substrate
            .entities
            .health(self.victim)
            .unwrap()
            .current();
        self.damage(health - left);
    }

    fn damage(&mut self, amount: i32) {
        let warhead = self.sim.interner.intern("Boom");
        self.sim.commit_noncombat_aoe_receivers(
            &self.rules,
            None,
            &[AreaDamageReceiver::Entity(
                EntityDamageEvent::direct_receiver(
                    self.victim,
                    amount,
                    0,
                    self.lifter,
                    None,
                    warhead,
                    ReceiverCallFlags {
                        ignore_defenses: true,
                        arg6: false,
                    },
                ),
            )],
            &mut FrameEffects::default(),
        );
    }
}

/// A landed helicopter is lifted and shot down. With Phobos its fall ends
/// in its crash; without it the hull lands with no health and stays for good.
#[test]
fn phobos_held_crashable_vehicle_crashes_when_killed() {
    for phobos in [false, true] {
        let mut scene = Scene::new(lift_rules(phobos, true));
        scene.lift();
        scene.hit(0);
        let entities = &scene.sim.substrate.entities;
        let victim = entities.get(scene.victim).unwrap();
        assert!(victim.crash.is_crashing(), "it falls either way");
        assert_eq!(victim.lift().swap_active(), !phobos);
        let gone = (0..300).any(|_| {
            scene.frame();
            !scene.sim.substrate.entities.is_object_alive(scene.victim)
        });
        assert_eq!(gone, phobos);
        if !phobos {
            assert_eq!(scene.height(), 0);
            let entities = &scene.sim.substrate.entities;
            assert_eq!(entities.health(scene.victim).unwrap().current(), 0);
        }
        assert_eq!(
            scene.booked(),
            (1, 1),
            "phobos {phobos}: one kill, one loss"
        );
    }
}

/// Hits on the falling helicopter, which Phobos no longer counts as another
/// death, do not keep it from crashing.
#[test]
fn phobos_killed_crashable_vehicle_still_crashes_after_more_hits() {
    for phobos in [false, true] {
        let mut scene = Scene::new(lift_rules(phobos, true));
        scene.lift();
        scene.hit(0);
        scene.damage(100);
        scene.frame();
        scene.damage(100);
        let gone = (0..300).any(|_| {
            scene.frame();
            !scene.sim.substrate.entities.is_object_alive(scene.victim)
        });
        assert_eq!(gone, phobos);
        assert_eq!(
            scene.booked(),
            (1, 1),
            "phobos {phobos}: one kill, one loss"
        );
    }
}

/// Only a death ends the hold, and only for a `Crashable=` type: any other
/// vehicle is destroyed where it hangs, with Phobos as without it.
#[test]
fn phobos_damage_or_an_uncrashable_type_keeps_the_native_path() {
    for phobos in [false, true] {
        let mut scene = Scene::new(lift_rules(phobos, false));
        scene.lift();
        scene.hit(0);
        assert!(!scene.sim.substrate.entities.is_object_alive(scene.victim));
        assert_eq!(scene.booked(), (1, 1));

        let mut scene = Scene::new(lift_rules(phobos, true));
        scene.lift();
        scene.hit(1);
        let entities = &scene.sim.substrate.entities;
        assert_eq!(entities.health(scene.victim).unwrap().current(), 1);
        assert!(scene.lifted());
        scene.frame();
        assert!(scene.lifted(), "a damaged helicopter stays held");
    }
}

/// Phobos hook `0x737D57`'s vanilla fix plays under `Fix Original Gameplay
/// Bugs` without Phobos: a Crashable vehicle killed in the hold crashes down.
#[test]
fn fix_original_bugs_held_crashable_vehicle_crashes_when_killed() {
    for fixed in [false, true] {
        let mut rules = lift_rules(false, true);
        rules.general.fix_original_bugs = fixed;
        let mut scene = Scene::new(rules);
        scene.lift();
        scene.hit(0);
        let victim = scene.sim.substrate.entities.get(scene.victim).unwrap();
        assert!(victim.crash.is_crashing(), "fixed {fixed}: it falls");
        assert_eq!(
            victim.lift().swap_active(),
            !fixed,
            "fixed {fixed}: the hold ends only under the fix"
        );
        let gone = (0..300).any(|_| {
            scene.frame();
            !scene.sim.substrate.entities.is_object_alive(scene.victim)
        });
        assert_eq!(gone, fixed, "fixed {fixed}: the crash kills it");
        assert_eq!(scene.booked(), (1, 1), "fixed {fixed}: one kill, one loss");
    }
}
