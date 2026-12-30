//! Phobos: a lifted vehicle turns at `JumpjetTurnRate=`, and its locomotor
//! takes over its heading as the lift starts.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::ext_modules::ModuleSource;
use crate::sim::ext_modules::modifiers::{Modifier, ModifierOp, Stat};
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

    /// The hull's turn rate, in `ROT=` steps.
    fn rate(&self) -> u16 {
        assert_eq!(self.body().rot_per_frame() & 0xFF, 0);
        self.body().rot_per_frame() >> 8
    }

    /// Plays until the beam lifts the tank.
    fn lift(&mut self) {
        assert!((0..60).any(|_| {
            self.frame();
            self.lifted()
        }));
    }

    /// Lets go of the tank high in the air and plays until it is down.
    fn drop_and_land(&mut self) {
        assert!((0..60).any(|_| {
            self.frame();
            self.height() > 200
        }));
        let effects = &mut FrameEffects::default();
        self.sim
            .release_locomotor(self.lifter, true, &self.rules, None, effects);
        assert!((0..300).any(|_| {
            self.frame();
            !self.lifted()
        }));
    }

    /// A Wasm module doubles the tank's `ROTMultiplier`.
    fn double_the_rate(&mut self) -> u64 {
        let modifier = Modifier {
            target: self.tank,
            stat: Stat::Rot,
            op: ModifierOp::Multiply,
            value: 2 << 16,
            expires: None,
            source: -1,
            group: 0,
            origin: ModuleSource::Mod,
        };
        self.sim
            .add_module_modifier(&self.rules, &mut FrameEffects::default(), modifier)
            .unwrap()
    }

    fn remove(&mut self, modifier: u64) {
        let effects = &mut FrameEffects::default();
        assert!(
            self.sim
                .remove_module_modifier(&self.rules, effects, modifier)
        );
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
        scene.lift();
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

        scene.drop_and_land();
        assert_eq!(scene.body().rot_per_frame(), 1 << 8, "{label}: ROT= again");
    }
}

/// The lift and the landing write a new native rate, so taking a module's
/// `ROTMultiplier` off gives back the rate of where the tank is then.
#[test]
fn a_rot_multiplier_taken_off_leaves_the_rate_of_the_moment() {
    for (added_in_the_air, removed_in_the_air) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let label = format!("added {added_in_the_air}, removed {removed_in_the_air}");
        let mut scene = Scene::new(lift_rules(true, ""));
        assert_eq!(scene.rate(), 1);
        let before = (!added_in_the_air).then(|| scene.double_the_rate());
        if before.is_some() {
            assert_eq!(scene.rate(), 2, "{label}: on the ground");
        }
        scene.lift();
        let modifier = before.unwrap_or_else(|| {
            assert_eq!(scene.rate(), 4, "{label}: in the air without it");
            scene.double_the_rate()
        });
        assert_eq!(scene.rate(), 8, "{label}: in the air");
        if removed_in_the_air {
            scene.remove(modifier);
            assert_eq!(scene.rate(), 4, "{label}: removed in the air");
        }
        scene.drop_and_land();
        if !removed_in_the_air {
            assert_eq!(scene.rate(), 2, "{label}: after the landing");
            scene.remove(modifier);
        }
        assert_eq!(scene.rate(), 1, "{label}: on the ground without it");
    }
}
