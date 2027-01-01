//! Phobos: a Magnetron holds its victim only while that victim is its target.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::{FrameEffects, Simulation};

const LIFTER_CELL: (u16, u16) = (10, 16);

fn lift_rules(phobos: bool, lifter_keys: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=LIFTER\n1=TANK\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [LIFTER]\nStrength=150\nArmor=light\nTurret=yes\nSpeed=5\nROT=5\nSize=6\nSight=10\n\
         Primary=Beam\n{lifter_keys}\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Destroyer\n\
         [TANK]\nStrength=300\nArmor=heavy\nTurret=yes\nSpeed=7\nROT=5\nSize=3\nSight=8\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
         [Projectiles]\n0=Ray\n[Ray]\nInviso=yes\nImage=none\n\
         [Beam]\nDamage=5000\nROF=20\nRange=12\nMinimumRange=3\nSpeed=100\nProjectile=Ray\n\
         Warhead=Lift\n\
         [Warheads]\n0=Lift\n[Lift]\nIsLocomotor=yes\n\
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
    held: u64,
}

impl Scene {
    /// A player's Magnetron in range of a computer house's tank.
    fn new(rules: RuleSet) -> Self {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        sim.set_input_delay_ticks(0);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let grid = (*path_grid_snapshot(&sim.map.path_grid).unwrap()).clone();
        let (x, y) = LIFTER_CELL;
        let lifter = sim
            .spawn_object("LIFTER", "Americans", x, y, 0, &rules)
            .unwrap();
        let held = sim
            .spawn_object("TANK", "Russians", 16, 16, 0, &rules)
            .unwrap();
        Self {
            sim,
            grid,
            rules,
            lifter,
            held,
        }
    }

    /// The Magnetron has just lifted the tank by an ordinary attack order,
    /// through the production frame.
    fn lifted(phobos: bool) -> Self {
        Self::lifted_with_rules(lift_rules(phobos, "CanPassiveAquire=no"))
    }

    /// As [`Self::lifted`], with rules the caller prepared (`phobos` or
    /// `fix_original_bugs`).
    fn lifted_with_rules(rules: RuleSet) -> Self {
        let mut scene = Self::new(rules);
        let (lifter, held) = (scene.lifter, scene.held);
        scene.order(Command::Attack {
            attacker_id: lifter,
            target_id: held,
        });
        let lifted = (0..120).any(|_| {
            scene.frame();
            scene.holds() && scene.height() > 200
        });
        assert!(lifted, "the beam lifts the tank");
        scene
    }

    fn order(&mut self, command: Command) {
        let owner = self.sim.interner.get("Americans").unwrap();
        let tick = self.sim.session.tick() + 1;
        self.sim
            .queue_command(CommandEnvelope::new(owner, tick, command));
    }

    fn frame(&mut self) {
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
    }

    /// Both ends of the lift agree in every frame.
    fn holds(&self) -> bool {
        let entities = &self.sim.substrate.entities;
        let holds = entities.get(self.lifter).unwrap().lift().target() == Some(self.held);
        assert_eq!(
            entities.get(self.held).unwrap().lift().source() == Some(self.lifter),
            holds
        );
        holds
    }

    fn height(&self) -> i32 {
        crate::sim::movement::air_movement::current_fly_height(
            self.sim.substrate.entities.get(self.held).unwrap(),
            self.sim.substrate.entities.on_bridge(self.held),
            self.sim.map.resolved_terrain.as_ref(),
        )
    }

    fn target(&self) -> Option<TargetKind> {
        self.sim.substrate.entities.attack_target_of(self.lifter)
    }

    fn assign(&mut self, target: Option<TargetKind>) {
        let _ = self.sim.assign_target_represented(
            self.lifter,
            target,
            &self.rules,
            &mut FrameEffects::default(),
        );
    }
}

/// The player sends a Magnetron holding a tank at another target or stops
/// it. With Phobos the tank falls in the frame the order runs and lands;
/// without it, it is still held.
#[test]
fn phobos_drops_the_held_tank_when_the_target_changes() {
    for phobos in [false, true] {
        for order in ["attack", "ground", "stop", "same"] {
            let mut scene = Scene::lifted(phobos);
            let other = scene
                .sim
                .spawn_object("TANK", "Russians", 10, 26, 0, &scene.rules)
                .unwrap();
            let lifter = scene.lifter;
            let (command, target) = match order {
                "attack" => (
                    Command::Attack {
                        attacker_id: lifter,
                        target_id: other,
                    },
                    Some(TargetKind::Entity(other)),
                ),
                "ground" => (
                    Command::ForceAttackCell {
                        attacker_id: lifter,
                        target_rx: 10,
                        target_ry: 26,
                    },
                    Some(TargetKind::Cell(10, 26)),
                ),
                "stop" => (Command::Stop { entity_id: lifter }, None),
                _ => (
                    Command::Attack {
                        attacker_id: lifter,
                        target_id: scene.held,
                    },
                    Some(TargetKind::Entity(scene.held)),
                ),
            };
            scene.order(command);
            scene.frame();
            assert_eq!(scene.target(), target, "{order} phobos {phobos}");
            assert_eq!(
                scene.holds(),
                !phobos || order == "same",
                "{order} phobos {phobos}"
            );
            if phobos && order != "same" {
                assert!((0..200).any(|_| {
                    scene.frame();
                    let held = scene.sim.substrate.entities.get(scene.held).unwrap();
                    !held.lift().swap_active() && !held.crash.is_crashing()
                }));
                assert_eq!(scene.height(), 0, "{order}: the tank lands");
            }
        }
    }
}

/// Left alone, the Magnetron pulls the tank in and sets it down beside
/// itself, with Phobos as without it.
#[test]
fn phobos_keeps_an_undisturbed_lift_to_its_end() {
    let pulls: Vec<_> = [false, true]
        .into_iter()
        .map(|phobos| {
            let mut scene = Scene::lifted(phobos);
            let frames = (0..600)
                .take_while(|_| {
                    scene.frame();
                    scene.holds()
                })
                .count();
            let held = scene.sim.substrate.entities.get(scene.held).unwrap();
            (frames, held.position.rx(), held.position.ry())
        })
        .collect();
    assert_eq!(pulls[0], pulls[1]);
    let (frames, x, y) = pulls[1];
    assert!(frames > 0 && x.abs_diff(LIFTER_CELL.0) <= 1 && y.abs_diff(LIFTER_CELL.1) <= 1);
}

/// A Magnetron on guard that fires by itself: no order names the tank, and
/// the lift still runs to its end.
#[test]
fn phobos_keeps_a_lift_the_magnetron_began_on_guard() {
    for phobos in [false, true] {
        let mut scene = Scene::new(lift_rules(phobos, ""));
        crate::sim::arena_fixture::discover(&mut scene.sim, scene.held);
        assert!((0..300).any(|_| {
            scene.frame();
            scene.holds() && scene.height() > 200
        }));
        let frames = (0..600)
            .take_while(|_| {
                scene.frame();
                scene.holds()
            })
            .count();
        let held = scene.sim.substrate.entities.get(scene.held).unwrap();
        let (x, y) = (held.position.rx(), held.position.ry());
        assert!(frames > 0, "phobos {phobos}");
        assert!(
            x.abs_diff(LIFTER_CELL.0) <= 1 && y.abs_diff(LIFTER_CELL.1) <= 1,
            "phobos {phobos}: pulled to {x},{y} in {frames} frames"
        );
    }
}

/// `TechnoClass::Stun` stores a null target too. Its detach at the end lets
/// go in any case, but a Magnetron that is lifted itself skips that.
#[test]
fn phobos_stunned_magnetron_drops_the_tank() {
    for phobos in [false, true] {
        for lifted in [false, true] {
            let mut scene = Scene::lifted(phobos);
            let lifter = scene.sim.substrate.entities.get_mut(scene.lifter).unwrap();
            lifter.lift_mut().set_swap_active_for_test(lifted);
            scene.sim.stun(
                scene.lifter,
                crate::sim::world::UninitContext::new(&scene.rules),
            );
            assert_eq!(scene.target(), None);
            assert_eq!(
                scene.holds(),
                lifted && !phobos,
                "phobos {phobos} lifted {lifted}"
            );
        }
    }
}

/// `0x6FCF3E`: only a store that changes the target asks, and only the held
/// object itself keeps the lift. The new target stays stored.
#[test]
fn phobos_target_store_releases_anything_but_the_held_object() {
    for phobos in [false, true] {
        for (before, after, released) in [
            ("held", "held", false),
            ("held", "cell", true),
            ("held", "none", true),
            ("cell", "held", false),
            ("cell", "none", true),
            ("none", "none", false),
        ] {
            let mut scene = Scene::lifted(phobos);
            let held = scene.held;
            let kind = |name| match name {
                "held" => Some(TargetKind::Entity(held)),
                "cell" => Some(TargetKind::Cell(10, 26)),
                _ => None,
            };
            scene
                .sim
                .substrate
                .entities
                .attack_target_mut_for_test(scene.lifter)
                .unwrap()
                .set_for_test(kind(before));
            scene.assign(kind(after));
            assert_eq!(scene.target(), kind(after));
            assert_eq!(
                scene.holds(),
                !(phobos && released),
                "{before} to {after} phobos {phobos}"
            );
        }
    }
}

/// Phobos jumps over the idle entry's own release (`0x007389B1`).
#[test]
fn phobos_idle_entry_keeps_the_held_tank() {
    for phobos in [false, true] {
        let mut scene = Scene::lifted(phobos);
        scene.sim.unit_enter_idle_mode(
            scene.lifter,
            &scene.rules,
            false,
            &mut FrameEffects::default(),
        );
        assert_eq!(scene.holds(), phobos);
    }
}

/// A Magnetron that changes hands drops its victim. With Phobos it does so
/// as it loses its target, before the new house has it, so the fall is
/// credited to the house that held the victim.
#[test]
fn phobos_captured_magnetron_drops_the_tank_for_its_old_owner() {
    for phobos in [false, true] {
        let mut scene = Scene::lifted(phobos);
        let old = scene.sim.interner.get("Americans").unwrap();
        let new = scene.sim.interner.get("Russians").unwrap();
        scene.sim.change_owner_with_rules(
            scene.lifter,
            new,
            &scene.rules,
            None,
            &mut FrameEffects::default(),
        );
        assert!(!scene.holds());
        let entities = &scene.sim.substrate.entities;
        assert_eq!(entities.get(scene.lifter).unwrap().owner(), new);
        let held = entities.get(scene.held).unwrap();
        assert_eq!(
            held.seldom.drop_credit.warped_by_house(),
            Some(if phobos { old } else { new })
        );
    }
}

/// Phobos's vanilla fix "Locomotor warhead won't stop working when firer
/// (except for vehicle) stop firing": under `Fix Original Gameplay Bugs` a
/// non-Phobos game follows the same target-driven release.
#[test]
fn fix_original_bugs_releases_lift_with_the_target() {
    let fixed_rules = || {
        let mut rules = lift_rules(false, "CanPassiveAquire=no");
        rules.general.fix_original_bugs = true;
        rules
    };
    for order in ["attack", "ground", "stop", "same"] {
        let mut scene = Scene::lifted_with_rules(fixed_rules());
        let other = scene
            .sim
            .spawn_object("TANK", "Russians", 10, 26, 0, &scene.rules)
            .unwrap();
        let lifter = scene.lifter;
        let command = match order {
            "attack" => Command::Attack {
                attacker_id: lifter,
                target_id: other,
            },
            "ground" => Command::ForceAttackCell {
                attacker_id: lifter,
                target_rx: 10,
                target_ry: 26,
            },
            "stop" => Command::Stop { entity_id: lifter },
            _ => Command::Attack {
                attacker_id: lifter,
                target_id: scene.held,
            },
        };
        scene.order(command);
        scene.frame();
        assert_eq!(
            scene.holds(),
            order == "same",
            "{order}: only the held object keeps the lift"
        );
    }
    let mut scene = Scene::lifted_with_rules(fixed_rules());
    let lifter = scene.lifter;
    scene
        .sim
        .unit_enter_idle_mode(lifter, &scene.rules, false, &mut FrameEffects::default());
    assert!(scene.holds(), "idle entry keeps the hold, as under Phobos");
}
