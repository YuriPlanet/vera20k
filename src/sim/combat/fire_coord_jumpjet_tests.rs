//! Phobos' Jumpjet Draw_Matrix (vtable slot `0x007ECD8C`) through GetFLH
//! (`0x006F3AD0`): where a Jumpjet's shots start. No game files are needed.
use super::{FireSource, fire_coordinate};
use crate::rules::art_data::ArtRegistry;
use crate::rules::flh::Flh;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::FacingClass;
use crate::sim::movement::jumpjet_movement::jumpjet_flight::{
    STATE_ASCEND, STATE_GROUND, STATE_HOLD,
};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::rocking::RockingState;
use crate::sim::world::Simulation;
use crate::sim::world::path_grid_snapshot;

/// A Jumpjet vehicle whose gun sits at `flh`.
fn jet_rules(flh: &str, turret: bool, phobos: bool) -> RuleSet {
    let art = IniFile::from_str(&format!("[JET]\nPrimaryFireFLH={flh}\n"));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[VehicleTypes]\n0=JET\n1=TARGET\n\
             [JET]\nStrength=300\nArmor=light\nSpeed=8\nROT=5\nSight=8\nPrimary=GUN\n\
             Turret={}\nJumpJet=yes\nHoverAttack=no\nMovementZone=Fly\nSpeedType=Winged\n\
             Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
             [TARGET]\nStrength=1000\nArmor=light\nSpeed=8\nROT=5\nSight=8\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
             [GUN]\nDamage=10\nROF=20\nRange=5\nSpeed=30\nProjectile=SHELL\nWarhead=SA\n\
             [SHELL]\nROT=8\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            if turret { "yes" } else { "no" },
        )),
        &art,
    )
    .unwrap();
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&art));
    rules.set_phobos_for_test(phobos);
    rules
}

struct Jet {
    phase: i32,
    /// The hull's facing, and the locomotor's own.
    hull: u16,
    flying: u16,
    lifted: bool,
    angles: [f32; 2],
    slope: u8,
}

const JET: Jet = Jet {
    phase: STATE_ASCEND,
    hull: 0,
    flying: 0,
    lifted: false,
    angles: [0.0; 2],
    slope: 0,
};

/// Weapon 0's launch offset, aimed along `aim` when it has a turret.
fn launch_offset(rules: &RuleSet, jet: Jet, aim: Option<u16>) -> [i32; 3] {
    let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(24);
    terrain.cell_mut_for_test(10, 11).unwrap().slope_type = jet.slope;
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "JET", "Americans", 10, 11);
    let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Jumpjet);
    let runtime = locomotor.jumpjet_runtime_mut().unwrap();
    let mut flight = runtime.flight();
    *flight.facing_mut() = FacingClass::new(jet.flying, 0);
    *runtime = runtime
        .clone()
        .with_phase_for_test(jet.phase)
        .with_flight_for_test(flight);
    entity.locomotor = Some(locomotor);
    sim.substrate.entities.insert(entity);
    let mut lift = crate::sim::locomotor_lift_state::LocomotorLift::default();
    lift.set_swap_active_for_test(jet.lifted);
    sim.substrate.entities.set_lift_for_test(1, lift);
    let mut rocking = RockingState::default();
    rocking.set_angles_native_for_test(jet.angles);
    assert!(
        sim.substrate
            .entities
            .set_rocking_for_test(1, Some(rocking))
    );
    let entity = sim.substrate.entities.get(1).unwrap();
    let mut source = FireSource::of_entity(entity, FacingClass::new(jet.hull, 0), None);
    source.barrel_facing = aim.map(|aim| FacingClass::new(aim, 0));
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let shot = fire_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        Some(&terrain),
        12,
        rules,
        &source,
        rules.object("JET").unwrap(),
        0,
        0,
        Flh::default(),
    );
    [
        shot.coord.x - location.x,
        shot.coord.y - location.y,
        shot.coord.z - shot.source_z,
    ]
}

/// In the air the matrix turns with the locomotor's facing, which the hull's
/// follows a step behind. A landed Jumpjet, and one a Magnetron's locomotor
/// carries, launch from the hull's.
#[test]
fn phobos_launches_from_the_facing_a_jumpjet_flies_at() {
    const AIR: i32 = STATE_ASCEND;
    for (phobos, phase, lifted, flying, expected) in [
        (false, AIR, false, 35839, [19, -46, -140]),
        (true, AIR, false, 35839, [9, -49, -140]),
        (true, AIR, false, 35840, [19, -46, -140]),
        (true, AIR, true, 35839, [19, -46, -140]),
        (true, STATE_GROUND, false, 35839, [19, -46, -140]),
    ] {
        let rules = jet_rules("-50,0,-140", false, phobos);
        let jet = Jet {
            phase,
            hull: 35950,
            flying,
            lifted,
            ..JET
        };
        assert_eq!(
            launch_offset(&rules, jet, None),
            expected,
            "phobos={phobos} phase={phase} lifted={lifted} flying={flying}"
        );
    }
}

/// Both rocking angles turn the muzzle, in the air and on the ground.
#[test]
fn phobos_rocks_a_jumpjets_muzzle() {
    const ROLL: f32 = -0.027_974_663;
    let flat = [-114, 158, 90];
    for (phobos, phase, angles, expected) in [
        (false, STATE_ASCEND, [ROLL, 0.0], flat),
        (true, STATE_ASCEND, [ROLL, 0.0], [-114, 160, 84]),
        (true, STATE_GROUND, [ROLL, 0.0], [-114, 160, 84]),
        (true, STATE_ASCEND, [ROLL, 0.04], [-118, 159, 82]),
        (true, STATE_ASCEND, [0.0, 0.04], [-117, 157, 88]),
        (true, STATE_ASCEND, [-0.005, 0.0], flat),
    ] {
        let rules = jet_rules("45,190,90", false, phobos);
        let jet = Jet {
            phase,
            hull: 52588,
            flying: 52588,
            angles,
            ..JET
        };
        assert_eq!(
            launch_offset(&rules, jet, None),
            expected,
            "phobos={phobos} phase={phase} {angles:?}"
        );
    }
}

/// A landed Jumpjet's muzzle leans with its cell, an airborne one's does not.
#[test]
fn phobos_leans_a_landed_jumpjets_muzzle_with_its_cell() {
    let flat = [-76, -184, 250];
    for (phobos, phase, slope, expected) in [
        (false, STATE_GROUND, 1, flat),
        (false, STATE_GROUND, 5, flat),
        (true, STATE_ASCEND, 1, flat),
        (true, STATE_ASCEND, 5, flat),
        (true, STATE_GROUND, 0, flat),
        // The straight ramps, at Phobos' shallow angle.
        (true, STATE_GROUND, 1, [-162, -184, 204]),
        (true, STATE_GROUND, 2, [-77, -262, 165]),
        (true, STATE_GROUND, 3, [19, -184, 260]),
        (true, STATE_GROUND, 4, [-76, -80, 300]),
        (true, STATE_GROUND, 5, [-132, -239, 165]),
        (true, STATE_GROUND, 6, [-16, -245, 205]),
        (true, STATE_GROUND, 7, [-3, -111, 300]),
        (true, STATE_GROUND, 8, [-145, -116, 260]),
        (true, STATE_GROUND, 13, [-146, -254, 127]),
        (true, STATE_GROUND, 16, [-170, -91, 255]),
    ] {
        let rules = jet_rules("200,0,250", true, phobos);
        let jet = Jet {
            phase,
            hull: 16384,
            flying: 16384,
            slope,
            ..JET
        };
        assert_eq!(
            launch_offset(&rules, jet, Some(61849)),
            expected,
            "phobos={phobos} phase={phase} slope {slope}"
        );
    }
}

/// An ordered attack by a Jumpjet standing on a corner ramp and facing west:
/// with Phobos its first shot starts from the leaning gun.
#[test]
fn a_landed_jumpjets_shot_leaves_the_leaning_muzzle_with_phobos() {
    const RAMP: u8 = 7;
    for phobos in [false, true] {
        let rules = jet_rules("100,0,100", false, phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(10, 10)
            .unwrap()
            .slope_type = RAMP;
        let jet = sim
            .spawn_object("JET", "Americans", 10, 10, 192, &rules)
            .expect("the ramp takes a vehicle");
        let target = sim
            .spawn_object("TARGET", "Russians", 7, 10, 64, &rules)
            .unwrap();
        let owner = sim.substrate.entities.get(jet).unwrap().owner();
        sim.fog.mark_visible_for_owner(owner, 7, 10);
        let mut order = Some(Command::Attack {
            attacker_id: jet,
            target_id: target,
        });
        let origin = (0..60)
            .find_map(|_| {
                let orders: Vec<_> = order
                    .take()
                    .map(|order| CommandEnvelope::new(owner, sim.session.tick() + 1, order))
                    .into_iter()
                    .collect();
                let grid = path_grid_snapshot(&sim.map.path_grid);
                let frame = sim.advance_tick(&orders, Some(&rules), grid.as_deref(), None, 67);
                assert!(frame.frame_committed);
                sim.projectiles
                    .iter()
                    .find(|(_, bullet)| bullet.source_id() == jet)
                    .map(|(_, bullet)| bullet.launch_origin())
            })
            .expect("the jumpjet fires at the target in range");
        let (entity, status) = sim.substrate.entities.get_with_status(jet).unwrap();
        let runtime = entity
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap();
        assert_eq!(runtime.phase(), STATE_GROUND);
        let from = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        let offset = [origin.x - from.x, origin.y - from.y, origin.z - from.z];
        let expected = if phobos {
            [-70, 29, 118]
        } else {
            [-99, 0, 100]
        };
        assert_eq!(offset, expected, "phobos={phobos}");
    }
}

/// A Jumpjet that flies, lands and turns on the ground by orders.
struct Flight {
    sim: Simulation,
    rules: RuleSet,
    jet: u64,
}

impl Flight {
    /// A Jumpjet with a Nighthawk's flight keys; `extra` completes its section.
    fn new(extra: &str, phobos: bool) -> Self {
        let art =
            IniFile::from_str("[JET]\nPrimaryFireFLH=100,0,100\nSecondaryFireFLH=200,0,250\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(&format!(
                "[InfantryTypes]\n0=RIDER\n[VehicleTypes]\n0=JET\n1=TARGET\n\
                 [JET]\nStrength=300\nArmor=light\nSpeed=14\nROT=5\nSight=8\nPrimary=GUN\n\
                 JumpJet=yes\nJumpjetSpeed=30\nJumpjetClimb=10\nJumpjetHeight=500\n\
                 JumpJetTurnRate=6\nJumpjetNoWobbles=yes\nMovementZone=Fly\nSpeedType=Hover\n\
                 Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n{extra}\
                 [RIDER]\nStrength=100\nArmor=none\nSpeed=4\nSight=5\nSize=1\n\
                 Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
                 [TARGET]\nStrength=1000\nArmor=light\nSpeed=8\nROT=5\nSight=8\n\
                 Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
                 [GUN]\nDamage=10\nROF=20\nRange=8\nSpeed=30\nProjectile=SHELL\nWarhead=SA\n\
                 [SHELL]\nROT=8\n\
                 [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 [AudioVisual]\nDeployDir=2\n[Unload]\nRate=0.016\n",
            )),
            &art,
        )
        .unwrap();
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&art));
        rules.set_phobos_for_test(phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        let jet = sim
            .spawn_object("JET", "Americans", 16, 16, 0, &rules)
            .unwrap();
        Self { sim, rules, jet }
    }

    fn step(&mut self, order: Option<Command>) {
        let owner = self.sim.substrate.entities.get(self.jet).unwrap().owner();
        let orders: Vec<_> = order
            .map(|order| CommandEnvelope::new(owner, self.sim.session.tick() + 1, order))
            .into_iter()
            .collect();
        let grid = path_grid_snapshot(&self.sim.map.path_grid);
        let frame = self
            .sim
            .advance_tick(&orders, Some(&self.rules), grid.as_deref(), None, 67);
        assert!(frame.frame_committed);
    }

    fn order(&mut self, order: Command, label: &str, done: impl Fn(&Simulation) -> bool) {
        self.step(Some(order));
        for _ in 0..800 {
            if done(&self.sim) {
                return;
            }
            self.step(None);
        }
        panic!("{label}");
    }

    fn runtime(
        sim: &Simulation,
        jet: u64,
    ) -> &crate::sim::movement::jumpjet_movement::JumpjetRuntime {
        let entity = sim.substrate.entities.get(jet).unwrap();
        entity
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
    }

    fn fly_to(&mut self, cell: (u16, u16), until_phase: i32) {
        let jet = self.jet;
        let order = Command::Move {
            entity_id: jet,
            target_rx: cell.0,
            target_ry: cell.1,
        };
        self.order(order, "the flight ends", |sim| {
            let at = &sim.substrate.entities.get(jet).unwrap().position;
            (at.rx(), at.ry()) == cell && Self::runtime(sim, jet).phase() == until_phase
        });
    }

    /// Enough frames to finish a turn on the ground.
    fn rest(&mut self) {
        for _ in 0..40 {
            self.step(None);
        }
    }

    fn body_heading(&self) -> u16 {
        let frame = self.sim.session.binary_frame();
        let entities = &self.sim.substrate.entities;
        entities.body_facing_current(self.jet, frame).unwrap()
    }

    /// Where the first shot at a new target `cell` starts, from the Jumpjet's
    /// location.
    fn shot_at(&mut self, cell: (u16, u16)) -> [i32; 3] {
        let jet = self.jet;
        let target = self
            .sim
            .spawn_object("TARGET", "Russians", cell.0, cell.1, 64, &self.rules)
            .unwrap();
        let owner = self.sim.substrate.entities.get(jet).unwrap().owner();
        self.sim.fog.mark_visible_for_owner(owner, cell.0, cell.1);
        let order = Command::Attack {
            attacker_id: jet,
            target_id: target,
        };
        let shot = |sim: &Simulation| {
            sim.projectiles
                .iter()
                .find(|(_, bullet)| bullet.source_id() == jet)
                .map(|(_, bullet)| bullet.launch_origin())
        };
        self.order(order, "it fires", |sim| shot(sim).is_some());
        assert_eq!(Self::runtime(&self.sim, jet).phase(), STATE_GROUND);
        let origin = shot(&self.sim).unwrap();
        let (entity, status) = self.sim.substrate.entities.get_with_status(jet).unwrap();
        let from = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            self.sim.map.resolved_terrain.as_ref(),
        );
        [origin.x - from.x, origin.y - from.y, origin.z - from.z]
    }
}

/// The original's Do_Turn (`0x0054B6E0`) turns a landed Jumpjet's body and
/// leaves the locomotor's own heading where the flight ended. The next shot
/// starts ahead of the body all the same. This one lands facing north and
/// turns away from its exit to unload.
#[test]
fn a_jumpjet_that_turned_to_unload_fires_from_its_front() {
    for phobos in [false, true] {
        let mut flight = Flight::new("Passengers=1\nSizeLimit=1\n", phobos);
        let jet = flight.jet;
        let rider = flight
            .sim
            .spawn_object("RIDER", "Americans", 17, 16, 0, &flight.rules)
            .unwrap();
        let enter = Command::MegaMission {
            entity_id: rider,
            mission: crate::sim::mission::MissionType::Enter,
            target: None,
            destination: Some(crate::sim::combat::TargetKind::Entity(jet)),
        };
        flight.order(enter, "the rider boards", |sim| {
            sim.substrate
                .entities
                .get(rider)
                .is_some_and(|rider| rider.passenger_role().is_inside_transport())
        });
        flight.fly_to((16, 10), STATE_GROUND);
        assert_ne!(flight.body_heading(), 0x2000);
        flight.order(
            Command::UnloadPassengers { transport_id: jet },
            "the rider leaves",
            |sim| {
                let jet = sim.substrate.entities.get(jet).unwrap();
                jet.passenger_role().passenger_count() == 0
            },
        );
        flight.rest();
        assert_eq!(flight.body_heading(), 0x2000, "phobos={phobos}");
        assert_eq!(
            flight.shot_at((19, 7)),
            [70, -70, 100],
            "phobos={phobos}: to the north-east"
        );
    }
}

/// As above, for a deployment. It lands facing `[AudioVisual] DeployDir=`,
/// east, and Phobos then turns a type with its own `DeployDir=`, here west.
#[test]
fn a_jumpjet_that_turned_to_deploy_fires_from_its_front() {
    for (phobos, body, target, expected) in [
        (false, 0x4000, (14, 16), [200, 0, 250]),
        (true, 0xC000, (6, 16), [-199, 0, 250]),
    ] {
        let mut flight = Flight::new(
            "Turret=yes\nSecondary=GUN\nDeployFire=yes\nIsSimpleDeployer=yes\n\
             DeployToLand=yes\nDeployDir=6\n",
            phobos,
        );
        let jet = flight.jet;
        flight.fly_to((10, 16), STATE_HOLD);
        flight.order(Command::DeployMcv { entity_id: jet }, "it deploys", |sim| {
            sim.substrate.entities.get(jet).unwrap().is_fully_deployed()
        });
        flight.rest();
        assert_eq!(flight.body_heading(), body, "phobos={phobos}");
        assert_eq!(flight.shot_at(target), expected, "phobos={phobos}");
    }
}

/// As above, for team script action 42: it lands facing west and its team
/// turns it east.
#[test]
fn a_jumpjet_its_team_turned_fires_from_its_front() {
    for phobos in [false, true] {
        let mut flight = Flight::new("", phobos);
        flight.fly_to((10, 16), STATE_GROUND);
        assert!(flight.body_heading() > 0x8000);
        flight.sim.team_member_turn(flight.jet, 0x4000);
        flight.rest();
        assert_eq!(flight.body_heading(), 0x4000, "phobos={phobos}");
        assert_eq!(flight.shot_at((14, 16)), [100, 0, 100], "phobos={phobos}");
    }
}
