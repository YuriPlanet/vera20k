//! What a captive does with the attack-move it was on, with Phobos and
//! without.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::NavTargetRef;
use crate::sim::mission::MissionType;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

const RULES: &str = "[InfantryTypes]\n0=YURI\n[VehicleTypes]\n0=TANK\n1=DUMMY\n\
[AircraftTypes]\n[BuildingTypes]\n\
[YURI]\nStrength=1000\nSpeed=4\nSight=8\nPrimary=Mind\nImmuneToPsionics=yes\n\
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
[TANK]\nStrength=400\nArmor=heavy\nTurret=yes\nSpeed=6\nROT=5\nSight=8\nPrimary=Gun\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
[DUMMY]\nStrength=400\nArmor=heavy\nSpeed=0\nSight=1\nImmuneToPsionics=yes\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
[Mind]\nDamage=1\nROF=200\nRange=7\nProjectile=Ray\nWarhead=Control\n\
[Gun]\nDamage=20\nROF=20\nRange=4\nProjectile=Ray\nWarhead=AP\n\
[Projectiles]\n0=Ray\n[Ray]\nInviso=yes\nImage=none\n\
[Warheads]\n0=AP\n1=Control\n[Control]\nMindControl=yes\n\
Verses=100%,100%,100%,100%,100%,100%,0%,0%,0%,100%,100%\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

const TANK_START: (u16, u16) = (4, 16);
const DESTINATION: (u16, u16) = (28, 16);

struct Scene {
    sim: Simulation,
    grid: PathGrid,
    rules: RuleSet,
    tank: u64,
    enemy: u64,
}

impl Scene {
    /// A player's tank and another player's vehicle on its way.
    fn new(phobos: bool) -> Self {
        let mut rules =
            RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(RULES)).unwrap();
        rules.set_phobos_for_test(phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        sim.set_input_delay_ticks(0);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let russians = sim.interner.get("Russians").unwrap();
        let house = sim.houses.get_mut(&russians).unwrap();
        house.set_is_human_for_test(true);
        let grid = (*path_grid_snapshot(&sim.map.path_grid).unwrap()).clone();
        let mut scene = Self {
            sim,
            grid,
            rules,
            tank: 0,
            enemy: 0,
        };
        scene.tank = scene.spawn("TANK", "Americans", TANK_START);
        scene.enemy = scene.spawn("DUMMY", "Russians", (10, 16));
        scene
    }

    fn spawn(&mut self, kind: &str, owner: &str, (x, y): (u16, u16)) -> u64 {
        let id = self
            .sim
            .spawn_object(kind, owner, x, y, 0, &self.rules)
            .unwrap();
        crate::sim::arena_fixture::discover(&mut self.sim, id);
        id
    }

    fn order(&mut self, owner: &str, command: Command) {
        let owner = self.sim.interner.get(owner).unwrap();
        let tick = self.sim.session.tick() + 1;
        self.sim
            .queue_command(CommandEnvelope::new(owner, tick, command));
    }

    fn frame(&mut self) {
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
    }

    fn captured(&self) -> bool {
        let tank = self.sim.substrate.entities.get(self.tank).unwrap();
        self.sim.interner.resolve(tank.owner()) == "Russians"
    }

    fn cell(&self) -> (u16, u16) {
        let tank = self.sim.substrate.entities.get(self.tank).unwrap();
        (tank.position.rx(), tank.position.ry())
    }

    fn state(&self) -> (Option<MissionType>, Option<NavTargetRef>) {
        let (tank, hot) = self.sim.substrate.entities.get_with_hot(self.tank).unwrap();
        (hot.mission().effective().known(), tank.navigation.nav_com())
    }

    fn attack_move(&mut self) {
        let tank = self.tank;
        self.order(
            "Americans",
            Command::AttackMove {
                entity_id: tank,
                target: None,
                destination: Some(TargetKind::Cell(DESTINATION.0, DESTINATION.1)),
            },
        );
    }
}

/// Yuri takes a tank that stands in a fight on its attack-move. With Phobos
/// it drives on to the order's destination for its new owner. Natively it
/// stands where it was taken, and only a fight with another target, here one
/// of its former friends, sends it on (`0x004DF4B0`).
#[test]
fn phobos_captive_goes_on_with_its_attack_move() {
    for (phobos, friend, goes_on) in [
        (false, false, false),
        (true, false, true),
        (false, true, true),
        (true, true, true),
    ] {
        let mut scene = Scene::new(phobos);
        let (tank, enemy) = (scene.tank, scene.enemy);
        scene.attack_move();
        for _ in 0..150 {
            scene.frame();
        }
        assert_eq!(
            scene.sim.substrate.entities.attack_target_of(tank),
            Some(TargetKind::Entity(enemy))
        );
        assert_eq!(scene.state(), (Some(MissionType::Attack), None));
        let stand = scene.cell();
        let friend = friend.then(|| scene.spawn("DUMMY", "Americans", (9, 13)));
        let yuri = scene.spawn("YURI", "Russians", (13, 16));
        scene.order(
            "Russians",
            Command::Attack {
                attacker_id: yuri,
                target_id: tank,
            },
        );
        assert!((0..100).any(|_| {
            scene.frame();
            scene.captured()
        }));
        assert_eq!(scene.cell(), stand);
        for _ in 0..900 {
            scene.frame();
        }
        assert!(scene.captured());
        let case = format!("phobos {phobos} friend {friend:?}");
        let expected = if goes_on { DESTINATION } else { stand };
        assert_eq!(scene.cell(), expected, "{case}");
        if let Some(friend) = friend {
            assert!(!scene.sim.substrate.entities.is_alive(friend), "{case}");
        }
    }
}

/// Capture itself (`0x00471D40`): the original's reset (`0x00471EA5`) takes
/// the destination the change of owner resumed. A captive on a plain move or
/// on guard stands on Guard either way, as the change of owner ends those.
#[test]
fn phobos_capture_leaves_out_the_order_reset() {
    for phobos in [false, true] {
        for order in ["attack-move", "move", "guard"] {
            let mut scene = Scene::new(phobos);
            let tank = scene.tank;
            let yuri = scene.spawn("YURI", "Russians", (14, 18));
            match order {
                "attack-move" => scene.attack_move(),
                "move" => scene.order(
                    "Americans",
                    Command::Move {
                        entity_id: tank,
                        target_rx: DESTINATION.0,
                        target_ry: DESTINATION.1,
                    },
                ),
                _ => scene.order(
                    "Americans",
                    Command::Guard {
                        entity_id: tank,
                        target: Some(TargetKind::Cell(TANK_START.0, TANK_START.1)),
                    },
                ),
            }
            for _ in 0..12 {
                scene.frame();
            }
            assert!(scene.sim.capture_unit(
                yuri,
                tank,
                &scene.rules,
                None,
                &mut crate::sim::world::FrameEffects::default()
            ));
            let expected = if phobos && order == "attack-move" {
                (
                    Some(MissionType::Move),
                    Some(NavTargetRef::cell(DESTINATION.0, DESTINATION.1)),
                )
            } else {
                (Some(MissionType::Guard), None)
            };
            assert_eq!(scene.state(), expected, "{order} phobos {phobos}");
        }
    }
}
