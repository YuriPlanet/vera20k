//! Phobos: a lifted vehicle turns at `JumpjetTurnRate=`, and its locomotor
//! takes over its heading as the lift starts.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::FacingClass;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::{FrameEffects, Simulation, intern_rule_type_ids, path_grid_snapshot};

/// A tank that turns one step a frame, lifted by a beam with `lift_keys`.
fn lift_rules(phobos: bool, lift_keys: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=LIFTER\n1=TANK\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [LIFTER]\nStrength=150\nArmor=light\nTurret=yes\nSpeed=5\nROT=5\nSize=6\nSight=10\n\
         Primary=Beam\nCanPassiveAquire=no\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Destroyer\n\
         [TANK]\nStrength=300\nArmor=heavy\nTurret=yes\nSpeed=7\nROT=1\nSize=3\nSight=8\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
         [Projectiles]\n0=Ray\n[Ray]\nInviso=yes\nImage=none\n\
         [Beam]\nDamage=5000\nROF=20\nRange=12\nMinimumRange=3\nSpeed=100\nProjectile=Ray\n\
         Warhead=Lift\n\
         [Warheads]\n0=Lift\n[Lift]\nIsLocomotor=yes\n{lift_keys}\n\
         Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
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
    tank: u64,
}

impl Scene {
    /// A Magnetron fires at a tank that has just begun to turn round.
    fn new(rules: RuleSet) -> Self {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        sim.set_input_delay_ticks(0);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let grid = (*path_grid_snapshot(&sim.map.path_grid).unwrap()).clone();
        let mut spawn = |name, owner, x| sim.spawn_object(name, owner, x, 16, 0, &rules).unwrap();
        let lifter = spawn("LIFTER", "Americans", 10);
        let tank = spawn("TANK", "Russians", 16);
        let frame = sim.session.binary_frame();
        let body = sim.substrate.entities.body_facing_mut(tank).unwrap();
        body.snap(0x8000, frame);
        body.set(0xF000, frame);
        let owner = sim.interner.get("Americans").unwrap();
        let tick = sim.session.tick() + 1;
        let attack = Command::Attack {
            attacker_id: lifter,
            target_id: tank,
        };
        sim.queue_command(CommandEnvelope::new(owner, tick, attack));
        Self {
            sim,
            grid,
            rules,
            lifter,
            tank,
        }
    }

    fn frame(&mut self) {
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
    }

    fn lifted(&self) -> bool {
        let tank = self.sim.substrate.entities.get(self.tank).unwrap();
        tank.lift().swap_active()
    }

    fn height(&self) -> i32 {
        crate::sim::movement::air_movement::current_fly_height(
            self.sim.substrate.entities.get(self.tank).unwrap(),
            self.sim.substrate.entities.on_bridge(self.tank),
            self.sim.map.resolved_terrain.as_ref(),
        )
    }

    fn body(&self) -> FacingClass {
        self.sim.substrate.entities.body_facing(self.tank).unwrap()
    }

    /// The heading of the locomotor that carries the tank.
    fn flight(&self) -> FacingClass {
        let tank = self.sim.substrate.entities.get(self.tank).unwrap();
        let jumpjet = tank.locomotor.as_ref().unwrap().jumpjet_runtime().unwrap();
        *jumpjet.flight().facing()
    }
}

#[test]
fn phobos_turns_a_lifted_tank_at_the_jumpjet_rate() {
    for (phobos, lift_keys, in_the_air) in [
        (true, "", 4),
        (true, "JumpjetTurnRate=9", 9),
        (false, "", 1),
    ] {
        let mut scene = Scene::new(lift_rules(phobos, lift_keys));
        let label = format!("phobos {phobos}, {lift_keys:?}");
        assert!((0..60).any(|_| {
            scene.frame();
            scene.lifted()
        }));
        let now = scene.sim.session.binary_frame();
        let (body, flight) = (scene.body(), scene.flight());
        assert_eq!(body.rot_per_frame(), in_the_air << 8, "{label}");
        assert_eq!(body.destination(), 0xF000, "{label}: the turn goes on");
        assert_ne!(body.current(now), 0xF000, "{label}: it is not over yet");
        if phobos {
            assert_eq!(flight.destination(), 0xF000, "{label}");
            assert!(flight.current(now) >= 0x8000, "{label}: from the body's");
        } else {
            // The value it is linked with. Its first frame replaces it.
            assert_eq!(flight.destination(), 0x4000, "{label}");
        }
        assert_eq!(
            flight.rot_per_frame(),
            if phobos { in_the_air << 8 } else { 4 << 8 }
        );

        assert!((0..60).any(|_| {
            scene.frame();
            scene.height() > 200
        }));
        let effects = &mut FrameEffects::default();
        scene
            .sim
            .release_locomotor(scene.lifter, true, &scene.rules, None, effects);
        assert!((0..300).any(|_| {
            scene.frame();
            !scene.lifted()
        }));
        assert_eq!(scene.body().rot_per_frame(), 1 << 8, "{label}: ROT= again");
    }
}
