//! Phobos's Stop in running games, next to the original's.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::NavTargetRef;
use crate::sim::mission::MissionType;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

const RULES: &str = "[General]\nFlightLevel=1500\nGuardAreaTargetingDelay=10\n\
[VehicleTypes]\n0=TANK\n1=DRONE\n2=DUMMY\n3=ROCK\n4=KIROV\n5=GASSER\n6=SIMPLE\n\
[InfantryTypes]\n0=GUNNER\n\
[AircraftTypes]\n0=HELI\n1=ORCA\n[BuildingTypes]\n0=DEPOT\n\
[TANK]\nStrength=400\nArmor=heavy\nTurret=yes\nSpeed=6\nROT=5\nSight=8\nPrimary=Gun\n\
GuardRange=9\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
[DRONE]\nStrength=400\nArmor=heavy\nTurret=yes\nSpeed=6\nROT=5\nSight=8\nPrimary=Gun\n\
GuardRange=9\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
DefaultToGuardArea=yes\n\
[DUMMY]\nStrength=400\nArmor=heavy\nSpeed=0\nSight=1\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
[ROCK]\nStrength=125\nArmor=none\nSpeed=9\nSight=8\nPrimary=Gun\nMovementZone=Fly\n\
SpeedType=Hover\nConsideredAircraft=yes\nJumpjetSpeed=30\nJumpjetClimb=20\nJumpjetAccel=10\n\
JumpjetTurnRate=10\nJumpjetHeight=500\nJumpjetNoWobbles=yes\nBalloonHover=yes\nHoverAttack=yes\n\
Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
[KIROV]\nStrength=2000\nArmor=medium\nSight=8\nSpeed=5\nPrimary=Drop\n\
BalloonHover=yes\nConsideredAircraft=yes\nSpeedType=Hover\nMovementZone=Fly\n\
JumpjetSpeed=5\nJumpjetClimb=6\nJumpJetAccel=10\nJumpJetTurnRate=2\n\
JumpjetHeight=750\nJumpjetNoWobbles=yes\n\
Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
[GASSER]\nStrength=130\nArmor=light\nSpeed=8\nROT=40\nSight=6\nPrimary=Gas\n\
DeployFire=yes\nDefaultToGuardArea=yes\nCanPassiveAquire=no\nCanRetaliate=no\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
[SIMPLE]\nStrength=130\nArmor=light\nSpeed=8\nROT=40\nSight=6\nPrimary=Gas\n\
DeployFire=yes\nIsSimpleDeployer=yes\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
[GUNNER]\nStrength=125\nArmor=none\nSpeed=4\nSight=5\nPrimary=Gun\nDeployFire=yes\n\
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
[HELI]\nStrength=150\nSpeed=14\nAmmo=5\nLandable=yes\n\
Primary=Gun\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
[ORCA]\nStrength=150\nSpeed=14\nAmmo=2\nLandable=yes\nAirportBound=yes\n\
Primary=Gun\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
[DEPOT]\nStrength=1000\nFoundation=2x2\n\
[Gun]\nDamage=20\nROF=20\nRange=4\nProjectile=Ray\nWarhead=AP\n\
[Gas]\nDamage=5\nROF=30\nRange=4\nProjectile=Ray\nWarhead=Cloud\n\
[Drop]\nDamage=1\nROF=50\nRange=1.5\nCellRangefinding=yes\nOmniFire=yes\n\
Speed=20\nProjectile=Bomb\nWarhead=AP\n\
[Projectiles]\n0=Ray\n1=Bomb\n[Ray]\nInviso=yes\nImage=none\nAA=yes\n\
[Bomb]\nArm=10\nAcceleration=1\nVertical=yes\nDetonationAltitude=20000\n\
[Warheads]\n0=AP\n1=Cloud\n\
[Cloud]\nCellSpread=2\nPercentAtMax=1\n\
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

fn rules(phobos: bool) -> RuleSet {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(RULES)).unwrap();
    rules.set_phobos_for_test(phobos);
    rules
}

struct Scene {
    sim: Simulation,
    grid: PathGrid,
    rules: RuleSet,
}

impl Scene {
    fn new(phobos: bool) -> Self {
        Self::with_rules(rules(phobos))
    }

    fn with_rules(rules: RuleSet) -> Self {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        sim.set_input_delay_ticks(0);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let grid = (*path_grid_snapshot(&sim.map.path_grid).unwrap()).clone();
        Self { sim, grid, rules }
    }

    fn spawn(&mut self, kind: &str, owner: &str, cell: (u16, u16)) -> u64 {
        self.spawn_facing(kind, owner, cell, 0)
    }

    fn spawn_facing(&mut self, kind: &str, owner: &str, (x, y): (u16, u16), facing: u8) -> u64 {
        let id = self
            .sim
            .spawn_object(kind, owner, x, y, facing, &self.rules)
            .unwrap();
        crate::sim::arena_fixture::discover(&mut self.sim, id);
        id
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

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    fn stop(&mut self, id: u64) {
        self.order(Command::Stop { entity_id: id });
        self.frame();
    }

    fn move_to(&mut self, id: u64, (x, y): (u16, u16)) {
        self.order(Command::Move {
            entity_id: id,
            target_rx: x,
            target_ry: y,
        });
    }

    fn cell(&self, id: u64) -> (u16, u16) {
        let entity = self.sim.substrate.entities.get(id).unwrap();
        (entity.position.rx(), entity.position.ry())
    }

    fn mission(&self, id: u64) -> Option<MissionType> {
        self.sim
            .substrate
            .entities
            .mission(id)
            .unwrap()
            .effective()
            .known()
    }

    fn target(&self, id: u64) -> Option<TargetKind> {
        self.sim.substrate.entities.attack_target_of(id)
    }

    fn destination(&self, id: u64) -> Option<NavTargetRef> {
        let entity = self.sim.substrate.entities.get(id).unwrap();
        entity.navigation.nav_com()
    }

    fn heading(&self, id: u64) -> u16 {
        let entity = self.sim.substrate.entities.get(id).unwrap();
        let jumpjet = entity
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap();
        jumpjet
            .flight()
            .facing()
            .current(self.sim.session.binary_frame())
    }

    fn height(&self, id: u64) -> i32 {
        crate::sim::movement::air_movement::current_fly_height(
            self.sim.substrate.entities.get(id).unwrap(),
            self.sim.substrate.entities.on_bridge(id),
            self.sim.map.resolved_terrain.as_ref(),
        )
    }
}

/// A tank stopped in a fight on its attack-move. Natively the order survives
/// (`0x004DF4B0` resumes it from the idle entry): once the enemy is dead the
/// tank drives on. With Phobos it stays and fights from where it stopped.
#[test]
fn phobos_stop_ends_an_attack_move() {
    for phobos in [false, true] {
        let mut scene = Scene::new(phobos);
        let tank = scene.spawn("TANK", "Americans", (6, 16));
        let enemy = scene.spawn("DUMMY", "Russians", (14, 16));
        scene.order(Command::AttackMove {
            entity_id: tank,
            target: None,
            destination: Some(TargetKind::Cell(26, 16)),
        });
        assert!((0..200).any(|_| {
            scene.frame();
            scene.cell(tank) == (10, 16)
        }));
        assert_eq!(scene.target(tank), Some(TargetKind::Entity(enemy)));
        scene.stop(tank);
        assert_eq!(scene.target(tank), None);
        scene.frames(800);
        assert!(!scene.sim.substrate.entities.is_alive(enemy));
        let expected = if phobos { (10, 16) } else { (26, 16) };
        assert_eq!(scene.cell(tank), expected, "phobos {phobos}");
    }
}

/// A tank told to guard an area and then stopped. Natively it is still on
/// Area Guard and drives at an enemy out of its weapon's reach. With Phobos
/// it is on Guard and stays; a type that guards areas by default does not.
#[test]
fn phobos_stop_gives_up_a_guarded_area() {
    for (kind, phobos, chases) in [
        ("TANK", false, true),
        ("TANK", true, false),
        ("DRONE", true, true),
    ] {
        let mut scene = Scene::new(phobos);
        let guard = scene.spawn(kind, "Americans", (6, 16));
        scene.order(Command::Guard {
            entity_id: guard,
            target: Some(TargetKind::Cell(6, 16)),
        });
        scene.frames(30);
        assert_eq!(scene.mission(guard), Some(MissionType::AreaGuard));
        scene.stop(guard);
        scene.spawn("DUMMY", "Russians", (14, 16));
        scene.frames(200);
        assert_eq!(
            scene.cell(guard) != (6, 16),
            chases,
            "{kind} phobos {phobos}"
        );
    }
}

/// On flat ground drawn behind a cliff the original drops the order
/// (`0x004C752A..0x004C7577`). Phobos lets go of the target there and leaves
/// the move alone.
#[test]
fn phobos_stop_clears_only_the_target_behind_a_cliff() {
    use crate::map::resolved_terrain::ResolvedTerrainCell;
    for phobos in [false, true] {
        let mut scene = Scene::new(phobos);
        let tank = scene.spawn("TANK", "Americans", (6, 16));
        let enemy = scene.spawn("DUMMY", "Russians", (6, 26));
        scene.sim.map.resolved_terrain =
            Some(crate::map::resolved_terrain::test_grid(32, 32, |rx, ry| {
                let mut cell = ResolvedTerrainCell::clear_for_test(rx, ry);
                if (rx, ry) == (7, 17) {
                    cell.level = 4;
                }
                cell
            }));
        scene.order(Command::Attack {
            attacker_id: tank,
            target_id: enemy,
        });
        scene.frames(12);
        assert_eq!(scene.cell(tank), (6, 16));
        let destination = scene.destination(tank);
        assert!(destination.is_some());
        scene.stop(tank);
        assert_eq!(scene.target(tank).is_none(), phobos);
        assert_eq!(scene.destination(tank), destination);
    }
}

/// A Rocketeer in the air over that ground. The original ignores its Stop;
/// with Phobos it halts ahead as anywhere else.
#[test]
fn phobos_stop_halts_a_jumpjet_over_ground_behind_a_cliff() {
    use crate::map::resolved_terrain::ResolvedTerrainCell;
    for phobos in [false, true] {
        let mut scene = Scene::new(phobos);
        let jet = scene.spawn("ROCK", "Americans", (4, 16));
        scene.sim.map.resolved_terrain =
            Some(crate::map::resolved_terrain::test_grid(32, 32, |rx, ry| {
                let mut cell = ResolvedTerrainCell::clear_for_test(rx, ry);
                if (rx, ry) == (14, 17) {
                    cell.level = 4;
                }
                cell
            }));
        scene.move_to(jet, (28, 16));
        assert!((0..200).any(|_| {
            scene.frame();
            scene.cell(jet) == (13, 16)
        }));
        scene.stop(jet);
        let expected = if phobos { (14, 16) } else { (28, 16) };
        assert_eq!(
            scene.destination(jet),
            Some(NavTargetRef::cell(expected.0, expected.1))
        );
    }
}

/// A Rocketeer stopped past the middle of its cell. Natively it turns round
/// for the cell below it; with Phobos it flies straight into the next one.
#[test]
fn phobos_stop_halts_a_jumpjet_in_the_next_cell() {
    for phobos in [false, true] {
        let mut scene = Scene::new(phobos);
        // It faces east, the way it flies, so it has no turn left to finish.
        let jet = scene.spawn_facing("ROCK", "Americans", (4, 16), 0x40);
        scene.move_to(jet, (28, 16));
        assert!((0..200).any(|_| {
            scene.frame();
            scene.cell(jet) == (13, 16)
        }));
        scene.frames(5);
        let heading = scene.heading(jet);
        scene.stop(jet);
        assert_eq!(
            scene.destination(jet),
            phobos.then_some(NavTargetRef::cell(14, 16))
        );
        scene.frames(60);
        assert_eq!(scene.cell(jet), (if phobos { 14 } else { 13 }, 16));
        assert_eq!(scene.heading(jet) == heading, phobos);
        assert_eq!(scene.height(jet), 500);

        // It hovers at its destination: Stop leaves that alone with Phobos.
        let before = scene.destination(jet);
        scene.stop(jet);
        assert_eq!(scene.destination(jet), before);
    }
}

/// An attacking Rocketeer that has no destination, as it is while it shoots
/// from where it hovers. With Phobos Stop puts it on Guard at once.
#[test]
fn phobos_stop_puts_a_jumpjet_without_destination_on_guard() {
    for phobos in [false, true] {
        let mut scene = Scene::new(phobos);
        let jet = scene.spawn("ROCK", "Americans", (4, 16));
        let enemy = scene.spawn("DUMMY", "Russians", (6, 16));
        scene.order(Command::Attack {
            attacker_id: jet,
            target_id: enemy,
        });
        scene.frames(20);
        assert_eq!(scene.target(jet), Some(TargetKind::Entity(enemy)));
        assert_eq!(scene.mission(jet), Some(MissionType::Attack));
        let entity = scene.sim.substrate.entities.get_mut(jet).unwrap();
        entity.navigation.set_nav_com_for_test(None);
        let stop = Command::Stop { entity_id: jet };
        assert!(
            scene
                .sim
                .apply_command("Americans", &stop, Some(&scene.rules))
        );
        assert_eq!(scene.target(jet), None);
        assert_eq!(
            scene.mission(jet),
            Some(if phobos {
                MissionType::Guard
            } else {
                MissionType::Attack
            })
        );
    }
}

/// A Kirov on its way to a target: the second pass of the original for
/// `BalloonHover=` types must not take the new destination away.
#[test]
fn phobos_stop_halts_an_attacking_kirov_ahead() {
    for phobos in [false, true] {
        let mut scene = Scene::new(phobos);
        let kirov = scene.spawn("KIROV", "Americans", (4, 16));
        let target = scene.spawn("DUMMY", "Russians", (24, 16));
        scene.order(Command::Attack {
            attacker_id: kirov,
            target_id: target,
        });
        scene.frames(300);
        let (x, y) = scene.cell(kirov);
        assert!(x > 4 && x < 20);
        scene.stop(kirov);
        assert_eq!(scene.target(kirov), None);
        assert_eq!(
            scene.destination(kirov),
            phobos.then_some(NavTargetRef::cell(x + 1, y))
        );
    }
}

/// An aircraft that needs no airfield halts ahead too. One sent for a single
/// mission or an airstrike takes the ground units' arm, which only clears the
/// destination.
#[test]
fn phobos_stop_halts_a_free_aircraft_ahead() {
    for (mission_only, airstrike) in [(false, false), (true, false), (false, true)] {
        let mut scene = Scene::new(true);
        let plane = scene.spawn("HELI", "Americans", (4, 16));
        scene.move_to(plane, (28, 16));
        assert!((0..300).any(|_| {
            scene.frame();
            scene.cell(plane).0 >= 10
        }));
        let caller = scene.spawn("TANK", "Americans", (4, 20));
        let entity = scene.sim.substrate.entities.get_mut(plane).unwrap();
        if mission_only {
            entity.seldom.mission_only.mark();
        }
        if airstrike {
            entity.seldom.airstrike.attach_link(caller);
        }
        let old = scene.destination(plane);
        assert_eq!(old, Some(NavTargetRef::cell(28, 16)));
        let (x, y) = scene.cell(plane);
        let stop = Command::Stop { entity_id: plane };
        assert!(
            scene
                .sim
                .apply_command("Americans", &stop, Some(&scene.rules))
        );
        assert_eq!(
            scene.destination(plane) == Some(NavTargetRef::cell(x + 1, y)),
            !mission_only && !airstrike,
            "{:?}",
            scene.destination(plane)
        );
        assert_ne!(scene.destination(plane), old);
    }
}

/// The post and the place in a building's queue go with a vehicle's Stop, the
/// post also with any aircraft's: an ordinary one, one sent for a single
/// mission and an airstrike's. A building's own order leaves the field alone.
#[test]
fn phobos_stop_forgets_the_post_and_the_waiting_place() {
    for phobos in [false, true] {
        let mut scene = Scene::new(phobos);
        let depot = scene.spawn("DEPOT", "Americans", (20, 20));
        let tank = scene.spawn("TANK", "Americans", (6, 16));
        let [plane, sent, striker] = [8, 10, 12].map(|y| scene.spawn("HELI", "Americans", (6, y)));
        let entities = &mut scene.sim.substrate.entities;
        entities.get_mut(sent).unwrap().seldom.mission_only.mark();
        let link = &mut entities.get_mut(striker).unwrap().seldom.airstrike;
        link.attach_link(tank);
        let post = Some(TargetKind::Cell(9, 9));
        let all = [depot, tank, plane, sent, striker];
        for id in all {
            let entity = scene.sim.substrate.entities.get_mut(id).unwrap();
            entity.set_archive_target(post);
        }
        let entities = &mut scene.sim.substrate.entities;
        crate::sim::docking::building_dock::set_pending_entry(entities, tank, Some(depot));
        for id in all {
            let stop = Command::Stop { entity_id: id };
            assert!(
                scene
                    .sim
                    .apply_command("Americans", &stop, Some(&scene.rules))
            );
        }
        let entity = |id| scene.sim.substrate.entities.get(id).unwrap();
        for id in [tank, plane, sent, striker] {
            assert_eq!(
                entity(id).archive_target(),
                post.filter(|_| !phobos),
                "phobos {phobos}, unit {id}"
            );
        }
        assert_eq!(
            entity(tank).pending_entry(),
            (!phobos).then_some(depot),
            "phobos {phobos}"
        );
        assert_eq!(entity(depot).archive_target(), post);
    }
}

/// With `ExtendedAircraftMissions=yes` an aircraft flies to its guarded place
/// for as long as it remembers it. Stopped on the way it stays away.
#[test]
fn phobos_stop_takes_an_aircraft_off_its_guarded_area() {
    let text = RULES.replace("[General]", "[General]\nExtendedAircraftMissions=yes");
    let ini = crate::sim::arena_fixture::clear_ground_ini(&text);
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.set_phobos_for_test(true);
    for stop in [false, true] {
        let mut scene = Scene::with_rules(rules.clone());
        let plane = scene.spawn("HELI", "Americans", (4, 16));
        scene.order(Command::Guard {
            entity_id: plane,
            target: Some(TargetKind::Cell(26, 16)),
        });
        assert!((0..300).any(|_| {
            scene.frame();
            scene.cell(plane).0 >= 10
        }));
        if stop {
            scene.stop(plane);
        }
        scene.frames(600);
        assert_eq!(scene.cell(plane).0 > 20, !stop, "stop {stop}");
    }
}

/// The clients' older Phobos leaves a stopped aircraft its guarded area, so in
/// a recording it goes on to it. A tank forgets its own there too.
#[test]
fn a_recorded_stop_leaves_an_aircraft_its_guarded_area() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    let text = RULES.replace("[General]", "[General]\nExtendedAircraftMissions=yes");
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&text)).unwrap();
    rules.set_phobos_for_test(true);
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let mut scene = Scene::with_rules(rules.clone());
        let tank = scene.spawn("TANK", "Americans", (6, 20));
        let plane = scene.spawn("HELI", "Americans", (4, 16));
        for id in [tank, plane] {
            scene.order(Command::Guard {
                entity_id: id,
                target: Some(TargetKind::Cell(26, 16)),
            });
        }
        assert!((0..300).any(|_| {
            scene.frame();
            scene.cell(plane).0 >= 10
        }));
        scene.stop(tank);
        scene.stop(plane);
        let post = |id| {
            scene
                .sim
                .substrate
                .entities
                .get(id)
                .unwrap()
                .archive_target()
        };
        let kept = [tank, plane].map(|id| post(id).is_some());
        assert_eq!(kept, [false, client.is_some()], "{client:?}");
        scene.frames(600);
        assert_eq!(scene.cell(plane).0 > 20, client.is_some(), "{client:?}");
    }
}

/// Which aircraft pick their next mission at once and which lose their
/// destination: a spent one linked to its dock is left alone, a spent one
/// without the link only goes idle, and an `AirportBound=` one with ammo does
/// both.
#[test]
fn phobos_stop_sends_an_aircraft_idle_unless_its_dock_expects_it() {
    use crate::sim::mission::MissionId;
    for (kind, ammo, linked, idle_calls, keeps_destination) in [
        ("ORCA", 0, true, 0, true),
        ("ORCA", 0, false, 1, true),
        ("ORCA", 2, false, 1, false),
        ("HELI", 0, true, 0, true),
        ("HELI", 0, false, 1, true),
    ] {
        let mut scene = Scene::new(true);
        let dock = scene.spawn("DEPOT", "Americans", (24, 24));
        let plane = scene.spawn(kind, "Americans", (4, 16));
        scene.move_to(plane, (28, 16));
        scene.frames(60);
        let entity = scene.sim.substrate.entities.get_mut(plane).unwrap();
        entity.install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(ammo)));
        let note = entity.note_names();
        entity.ammo_mut().unwrap().set_dock(Some(dock), note);
        entity.seldom.radio_contacts.clear_all();
        if linked {
            entity.seldom.radio_contacts.set_slot(0, dock);
        }
        scene
            .sim
            .substrate
            .entities
            .mission_mut_for_test(plane)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Enter), 0);
        let old = scene.destination(plane);
        assert_eq!(old, Some(NavTargetRef::cell(28, 16)));
        let (applied, calls) = crate::sim::aircraft::record_idle_calls_for_test(|| {
            let stop = Command::Stop { entity_id: plane };
            scene
                .sim
                .apply_command("Americans", &stop, Some(&scene.rules))
        });
        let case = format!("{kind} ammo {ammo} linked {linked}");
        assert!(applied, "{case}");
        assert_eq!(calls, idle_calls, "{case}");
        assert_eq!(scene.destination(plane) == old, keeps_destination, "{case}");
    }
}

/// A vehicle releasing its deploy weapon over its own cell, as a deployed
/// Chaos Drone does. Natively Stop leaves it on Unload and it fires on; with
/// Phobos it stops for good.
#[test]
fn phobos_stop_ends_a_deploy_fire() {
    for phobos in [false, true] {
        let mut scene = Scene::new(phobos);
        let drone = scene.spawn("GASSER", "Americans", (6, 16));
        let enemy = scene.spawn("DUMMY", "Russians", (7, 16));
        let health = |scene: &Scene| {
            let (_, hot) = scene.sim.substrate.entities.get_with_hot(enemy).unwrap();
            hot.health().current()
        };
        scene.order(Command::DeployMcv { entity_id: drone });
        scene.frames(100);
        assert_eq!(scene.mission(drone), Some(MissionType::Unload));
        let before = health(&scene);
        assert!(before < 400);
        scene.stop(drone);
        // A shot of the frame of the order itself.
        scene.frames(5);
        let stopped = health(&scene);
        scene.frames(200);
        assert_eq!(health(&scene) == stopped, phobos, "phobos {phobos}");
        assert_eq!(scene.mission(drone) == Some(MissionType::Unload), !phobos);
        assert_eq!(scene.target(drone).is_none(), phobos);
    }
}

/// Which Unload the deploy weapon's Stop ends: a vehicle's with `DeployFire=`
/// that is no simple deployer. Every other one keeps its mission, and so does
/// that vehicle on a move.
#[test]
fn phobos_stop_takes_only_a_deploy_firing_vehicle_off_unload() {
    use crate::sim::mission::MissionId;
    let (unload, moving) = (MissionType::Unload, MissionType::Move);
    for (kind, phobos, mission, expected) in [
        ("GASSER", true, unload, MissionType::Guard),
        ("GASSER", false, unload, unload),
        ("GASSER", true, moving, moving),
        ("SIMPLE", true, unload, unload),
        ("TANK", true, unload, unload),
        ("GUNNER", true, unload, unload),
    ] {
        let mut scene = Scene::new(phobos);
        let id = scene.spawn(kind, "Americans", (6, 16));
        scene
            .sim
            .substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(mission), 0);
        let stop = Command::Stop { entity_id: id };
        assert!(
            scene
                .sim
                .apply_command("Americans", &stop, Some(&scene.rules))
        );
        assert_eq!(
            scene.mission(id),
            Some(expected),
            "{kind} phobos {phobos} {mission:?}"
        );
    }
}
