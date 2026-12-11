//! A vehicle's or infantryman's approach to what it attacks, through the
//! production frame: its mission's Approach (`FootClass::Approach_Target @
//! 0x004D5690`, reached through `UnitClass::Approach_Target @ 0x007414E0` or
//! `InfantryClass::Approach_Target @ 0x00522340`) picks a cell to fire from,
//! and the per-cell range stop (`0x004D882F..0x004D896E`) halts it on
//! entering a cell with a Foot Target in range. Expected behaviour comes from
//! instruction reading.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::command::CommandEnvelope;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::foot_approach::owns_foot_approach;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::powered_unit::has_powered_center;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

fn retail_rules() -> Option<RuleSet> {
    crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
}

/// The flat arena with the computer `Russians` and the human `Americans`.
fn arena(rules: &RuleSet) -> Simulation {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x4D5690);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session.set_binary_frame_for_test(1);
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, cell: (u16, u16)) -> u64 {
    sim.spawn_object(kind, owner, cell.0, cell.1, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn start_mission(sim: &mut Simulation, id: u64, mission: MissionType) {
    let now = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(id, MissionId::from_known(mission), now)
        .unwrap();
    let _ = sim.substrate.mission_commence_exact(id, now);
}

fn target(sim: &mut Simulation, id: u64, target: u64) {
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(target)));
}

fn order(sim: &mut Simulation, owner: &str, command: Command) {
    let owner = sim.interner.intern(owner);
    let tick = sim.session.tick() + 1;
    sim.queue_command(CommandEnvelope::new(owner, tick, command));
}

fn step(sim: &mut Simulation, rules: &RuleSet) {
    let commands = sim.take_due_commands();
    let grid = path_grid_snapshot(&sim.map.path_grid);
    sim.advance_tick(&commands, Some(rules), grid.as_deref(), None, 33);
}

/// What one frame left of the pursuer and its Target.
#[derive(Debug, Clone, Copy)]
struct Frame {
    /// The pursuer's coordinate, in leptons.
    at: (i32, i32),
    nav_com: Option<NavTargetRef>,
    /// Lepton distance from the pursuer to the Target's coordinate.
    distance: f64,
}

impl Frame {
    fn at_cell_centre(&self) -> bool {
        self.at.0.rem_euclid(256) == 128 && self.at.1.rem_euclid(256) == 128
    }

    /// Within a quarter cell of a cell centre on both axes, where a Hover
    /// takes its next cell.
    fn near_cell_centre(&self) -> bool {
        (self.at.0.rem_euclid(256) - 128).abs() <= 64
            && (self.at.1.rem_euclid(256) - 128).abs() <= 64
    }

    fn cell(&self) -> (u16, u16) {
        ((self.at.0 / 256) as u16, (self.at.1 / 256) as u16)
    }
}

fn frame(sim: &Simulation, pursuer: u64, target: u64) -> Frame {
    let own = position_world_coord(&sim.substrate.entities.get(pursuer).unwrap().position);
    let aim = position_world_coord(&sim.substrate.entities.get(target).unwrap().position);
    let (dx, dy, dz) = (
        f64::from(own.x - aim.x),
        f64::from(own.y - aim.y),
        f64::from(own.z - aim.z),
    );
    Frame {
        at: (own.x, own.y),
        nav_com: sim
            .substrate
            .entities
            .get(pursuer)
            .unwrap()
            .navigation
            .nav_com(),
        distance: (dx * dx + dy * dy + dz * dz).sqrt(),
    }
}

/// Steps until the pursuer, once it holds a NavCom, lets it go. Answers every
/// frame from the first NavCom to the stop, which is last.
fn chase(sim: &mut Simulation, rules: &RuleSet, pursuer: u64, target: u64) -> Vec<Frame> {
    let mut frames = Vec::new();
    for _ in 0..900 {
        step(sim, rules);
        let now = frame(sim, pursuer, target);
        if now.nav_com.is_some() || !frames.is_empty() {
            frames.push(now);
        }
        if now.nav_com.is_none() && !frames.is_empty() {
            return frames;
        }
    }
    panic!("the pursuer never stopped");
}

fn range(rules: &RuleSet, weapon: &str) -> f64 {
    f64::from(rules.weapon(weapon).unwrap().range_leptons)
}

fn cell_centre_distance(cell: (u16, u16), sim: &Simulation, target: u64) -> f64 {
    let aim = position_world_coord(&sim.substrate.entities.get(target).unwrap().position);
    let (x, y) = (
        f64::from(i32::from(cell.0) * 256 + 128),
        f64::from(i32::from(cell.1) * 256 + 128),
    );
    ((x - f64::from(aim.x)).powi(2) + (y - f64::from(aim.y)).powi(2)).sqrt()
}

/// A human's Rhino ordered to attack a tank 20 cells away sets out for a cell
/// its Approach picks within 120mm range, not the tank's own cell. It keeps
/// that NavCom while it drives, also through the frames where the tank first
/// comes in range between cell centres, and lets it go on entering the first
/// cell from which the tank is in range.
#[test]
fn a_rhino_stops_on_entering_the_first_cell_with_its_target_in_range() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let rhino = spawn(&mut sim, &rules, "HTNK", "Americans", (4, 10));
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", (24, 10));
    order(
        &mut sim,
        "Americans",
        Command::Attack {
            attacker_id: rhino,
            target_id: tank,
        },
    );
    let frames = chase(&mut sim, &rules, rhino, tank);
    let reach = range(&rules, "120mm");

    let Some(NavTargetRef::Cell { rx, ry }) = frames[0].nav_com else {
        panic!("Approach sets a cell: {:?}", frames[0].nav_com);
    };
    assert_ne!((rx, ry), (24, 10));
    assert!(cell_centre_distance((rx, ry), &sim, tank) <= reach);

    let (stop, before) = frames.split_last().unwrap();
    assert!(stop.at_cell_centre(), "stopped mid-cell at {:?}", stop.at);
    assert!(stop.distance <= reach, "{stop:?}");
    assert!(
        before
            .iter()
            .any(|f| !f.at_cell_centre() && f.distance <= reach),
        "the tank came in range between cell centres"
    );
    let last_centre = before
        .iter()
        .rev()
        .find(|f| f.at_cell_centre() && f.at != stop.at);
    assert!(
        last_centre.is_none_or(|f| f.distance > reach),
        "{last_centre:?}"
    );
}

/// A Rhino attacking a power plant drives to the cell its Approach picks,
/// whose ring the foundation widens (Approach may pick again on the way, once
/// that cell lies beyond weapon range of the plant's centre), and stops there
/// on arrival: the per-cell range stop measures only a Foot Target.
#[test]
fn a_rhino_drives_to_its_approach_cell_to_shell_a_building() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let rhino = spawn(&mut sim, &rules, "HTNK", "Americans", (4, 10));
    let plant = spawn(&mut sim, &rules, "NAPOWR", "Russians", (24, 10));
    order(
        &mut sim,
        "Americans",
        Command::Attack {
            attacker_id: rhino,
            target_id: plant,
        },
    );
    let frames = chase(&mut sim, &rules, rhino, plant);
    let Some(NavTargetRef::Cell { rx, ry }) = frames[0].nav_com else {
        panic!("Approach sets a cell: {:?}", frames[0].nav_com);
    };
    assert!(!(24..=25).contains(&rx) || !(10..=12).contains(&ry));
    let (stop, before) = frames.split_last().unwrap();
    assert!(stop.at_cell_centre(), "stopped mid-cell at {:?}", stop.at);
    let (x, y) = stop.cell();
    assert_eq!(
        before.last().unwrap().nav_com,
        Some(NavTargetRef::cell(x, y)),
        "stopped short of its approach cell"
    );
}

/// A Robot Tank, on Hover, approaches the same way. Its Process runs
/// Per_Cell_Process(2) as it takes its next cell (`0x00515A1C`) or arrives
/// (`0x005146CA`), near a cell centre, so it stops there.
#[test]
fn a_robot_tank_stops_on_entering_the_first_cell_with_its_target_in_range() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    // `PoweredUnit=` wants a powered Robot Control Center.
    spawn(&mut sim, &rules, "GAPOWR", "Americans", (2, 20));
    spawn(&mut sim, &rules, "GAROBO", "Americans", (6, 20));
    let robot = spawn(&mut sim, &rules, "ROBO", "Americans", (4, 10));
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", (24, 13));
    // Placement counts the Center's drain at once (0x00502B48..0x00502B52)
    // but the plant's output only at the House's first power assessment, so
    // the Center first counts as powered in the second frame. Its
    // RobotTanksBackOnline (0x0050E010) Reactivates the tank, which resets
    // its orders (0x0070FBE0): order the tank after that.
    let americans = sim.interner.get("Americans").unwrap();
    for _ in 0..10 {
        if has_powered_center(&sim.houses, americans) {
            break;
        }
        step(&mut sim, &rules);
    }
    assert!(
        has_powered_center(&sim.houses, americans),
        "the Center powers up"
    );
    order(
        &mut sim,
        "Americans",
        Command::Attack {
            attacker_id: robot,
            target_id: tank,
        },
    );
    let frames = chase(&mut sim, &rules, robot, tank);
    let reach = range(&rules, "Robogun");
    let Some(NavTargetRef::Cell { rx, ry }) = frames[0].nav_com else {
        panic!("Approach sets a cell: {:?}", frames[0].nav_com);
    };
    assert_ne!((rx, ry), (24, 13));
    assert!(cell_centre_distance((rx, ry), &sim, tank) <= reach);
    let stop = frames.last().unwrap();
    assert!(stop.near_cell_centre(), "stopped mid-cell at {:?}", stop.at);
    assert!(stop.distance <= reach, "{stop:?}");
}

/// A computer's Rhino on Hunt approaches what its scan picks up the same way:
/// to a cell in range, stopping on entering the first cell with the tank in
/// range.
#[test]
fn a_hunting_rhino_approaches_its_quarry_and_stops_in_range() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (4, 10));
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", (24, 10));
    start_mission(&mut sim, rhino, MissionType::Hunt);
    let frames = chase(&mut sim, &rules, rhino, tank);
    let reach = range(&rules, "120mm");
    let Some(NavTargetRef::Cell { rx, ry }) = frames[0].nav_com else {
        panic!("Approach sets a cell: {:?}", frames[0].nav_com);
    };
    assert_ne!((rx, ry), (24, 10));
    assert!(cell_centre_distance((rx, ry), &sim, tank) <= reach);
    let (stop, before) = frames.split_last().unwrap();
    assert!(stop.at_cell_centre(), "stopped mid-cell at {:?}", stop.at);
    assert!(stop.distance <= reach, "{stop:?}");
    assert!(
        before
            .iter()
            .any(|f| !f.at_cell_centre() && f.distance <= reach),
        "the tank came in range between cell centres"
    );
    assert_eq!(
        sim.substrate.entities.get(rhino).unwrap().mission.current(),
        MissionId::from_known(MissionType::Hunt)
    );
}

/// When the tank drives at the Rhino after Approach picked its cell, the
/// Rhino lets its NavCom go on entering the first cell from which the tank is
/// in range, short of that cell. It then comes to rest at most one cell on:
/// a stop at a track chain point (`0x004B1CF5`) still drives the track it had
/// chained into.
#[test]
fn a_rhino_stops_short_of_its_approach_cell_when_its_target_closes_in() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let rhino = spawn(&mut sim, &rules, "HTNK", "Americans", (4, 10));
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", (24, 10));
    order(
        &mut sim,
        "Americans",
        Command::Attack {
            attacker_id: rhino,
            target_id: tank,
        },
    );
    // Synthetic setup uses the registered human sender without changing
    // the Russian actor's AI flags or the order's frame-tail timing.
    order(
        &mut sim,
        "Americans",
        Command::Move {
            entity_id: tank,
            target_rx: 4,
            target_ry: 13,
        },
    );
    let frames = chase(&mut sim, &rules, rhino, tank);
    let reach = range(&rules, "120mm");
    let (stop, before) = frames.split_last().unwrap();
    assert!(stop.at_cell_centre(), "stopped mid-cell at {:?}", stop.at);
    assert!(stop.distance <= reach, "{stop:?}");
    let (x, y) = stop.cell();
    assert_ne!(
        before.last().unwrap().nav_com,
        Some(NavTargetRef::cell(x, y)),
        "arrived at its approach cell instead"
    );
    assert!(
        before
            .iter()
            .any(|f| !f.at_cell_centre() && f.distance <= reach),
        "the tank came in range between cell centres"
    );

    let mut rest = stop.at;
    for _ in 0..30 {
        step(&mut sim, &rules);
        rest = frame(&sim, rhino, tank).at;
    }
    let cell = ((rest.0 / 256) as u16, (rest.1 / 256) as u16);
    assert!(
        cell.0.abs_diff(x) <= 1 && cell.1.abs_diff(y) <= 1,
        "came to rest at {cell:?}, stopped at {:?}",
        (x, y)
    );
    let entity = sim.substrate.entities.get(rhino).unwrap();
    assert!(entity.attack_target.target().is_some());
}

/// A Rhino on Area Guard with a Target out of range approaches it the same
/// way, from the post the mission takes (`0x004D6F32`), and stops on entering
/// the first cell with the tank in range, inside its leash.
#[test]
fn an_area_guarding_rhino_approaches_its_target_and_stops_in_range() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let rhino = spawn(&mut sim, &rules, "HTNK", "Americans", (10, 10));
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", (18, 10));
    target(&mut sim, rhino, tank);
    start_mission(&mut sim, rhino, MissionType::AreaGuard);
    assert!(owns_foot_approach(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.zone_grid.as_ref(),
        &sim.map.resolved_terrain,
        rhino,
        &rules
    ));
    let frames = chase(&mut sim, &rules, rhino, tank);
    let reach = range(&rules, "120mm");
    let Some(NavTargetRef::Cell { rx, ry }) = frames[0].nav_com else {
        panic!("Approach sets a cell: {:?}", frames[0].nav_com);
    };
    assert_ne!((rx, ry), (18, 10));
    assert!(cell_centre_distance((rx, ry), &sim, tank) <= reach);
    let stop = frames.last().unwrap();
    assert!(stop.at_cell_centre(), "stopped mid-cell at {:?}", stop.at);
    assert!(stop.distance <= reach, "{stop:?}");
    assert_eq!(
        sim.substrate.entities.get(rhino).unwrap().mission.current(),
        MissionId::from_known(MissionType::AreaGuard)
    );
}

/// A Chrono Legionnaire on Area Guard takes the same Foot body through
/// Infantry `0x00522340` as on Attack: Approach picks a cell in range, not
/// the Target's own.
#[test]
fn an_area_guarding_chrono_legionnaire_approaches_through_the_foot_body() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let legionnaire = spawn(&mut sim, &rules, "CLEG", "Americans", (6, 14));
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", (24, 14));
    target(&mut sim, legionnaire, tank);
    start_mission(&mut sim, legionnaire, MissionType::AreaGuard);
    assert!(owns_foot_approach(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.zone_grid.as_ref(),
        &sim.map.resolved_terrain,
        legionnaire,
        &rules
    ));
    sim.approach_target(
        legionnaire,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let nav_com = sim
        .substrate
        .entities
        .get(legionnaire)
        .unwrap()
        .navigation
        .nav_com();
    let Some(NavTargetRef::Cell { rx, ry }) = nav_com else {
        panic!("Approach sets a cell: {nav_com:?}");
    };
    assert_ne!((rx, ry), (24, 14));
}

/// A Night Hawk's Approach (`0x007414E0`, no BalloonHover) runs the Foot body
/// too, which picks a cell in its cannon's range, not the target's own.
#[test]
fn a_night_hawks_approach_picks_a_cell_in_range() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let hawk = spawn(&mut sim, &rules, "SHAD", "Americans", (6, 14));
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", (24, 14));
    target(&mut sim, hawk, tank);
    start_mission(&mut sim, hawk, MissionType::Attack);
    assert!(owns_foot_approach(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.zone_grid.as_ref(),
        &sim.map.resolved_terrain,
        hawk,
        &rules
    ));
    sim.approach_target(
        hawk,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let nav_com = sim
        .substrate
        .entities
        .get(hawk)
        .unwrap()
        .navigation
        .nav_com();
    let Some(NavTargetRef::Cell { rx, ry }) = nav_com else {
        panic!("Approach sets a cell: {nav_com:?}");
    };
    assert_ne!((rx, ry), (24, 14));
    assert!(cell_centre_distance((rx, ry), &sim, tank) <= range(&rules, "BlackHawkCannon"));
}

/// Phobos `InfantryAutoDeploy`: after the Foot body the hook at `0x00522373`
/// enters the deploy arm, where a computer's still GI with the tank in his
/// deploy weapon's reach deploys (Do_Action(0x1B), `0x00522472`). Without
/// the key he takes only the Foot body.
#[test]
fn a_computers_gi_auto_deploys_with_a_target_in_reach() {
    use crate::sim::movement::infantry_action::DO_DEPLOY;
    let Some(mut rules) = retail_rules() else {
        return;
    };
    rules.set_phobos_for_test(true);
    for auto_deploy in [false, true] {
        rules.general.infantry_auto_deploy = auto_deploy;
        let mut sim = arena(&rules);
        let gi = spawn(&mut sim, &rules, "E1", "Russians", (10, 10));
        let tank = spawn(&mut sim, &rules, "MTNK", "Americans", (13, 10));
        target(&mut sim, gi, tank);
        start_mission(&mut sim, gi, MissionType::Attack);
        sim.approach_target(
            gi,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let entity = sim.substrate.entities.get(gi).unwrap();
        let doing = entity.mission_leaf.as_infantry().unwrap().doing();
        assert_eq!(
            doing == DO_DEPLOY,
            auto_deploy,
            "InfantryAutoDeploy={auto_deploy}"
        );
    }
}

#[test]
fn a_moving_computers_gi_arms_pending_deploy_after_the_stop() {
    let Some(mut rules) = retail_rules() else {
        return;
    };
    rules.set_phobos_for_test(true);
    rules.general.infantry_auto_deploy = true;
    let mut sim = arena(&rules);
    let gi = spawn(&mut sim, &rules, "E1", "Russians", (10, 10));
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", (13, 10));
    target(&mut sim, gi, tank);
    start_mission(&mut sim, gi, MissionType::Attack);
    {
        let actor = sim.substrate.entities.get_mut(gi).unwrap();
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .set_walk_destination_for_test(Some(crate::sim::components::DriveCoord::cell(
                11, 10, 0,
            )));
        assert_eq!(
            crate::sim::movement::motion_query::is_moving(actor),
            Some(true)
        );
    }
    let mut one_draw = sim.scenario_rng.clone();
    one_draw.next_range_u32_inclusive(0, 2);
    sim.approach_target(
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let actor = sim.substrate.entities.get(gi).unwrap();
    assert_eq!(
        actor.mission_leaf.as_infantry().unwrap().pending_deploy(),
        1,
        "the moving arm arms the pending deploy"
    );
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(actor),
        Some(false),
        "the stop clears the Walk moving byte"
    );
    assert_eq!(
        sim.scenario_rng.logical_state(),
        one_draw.logical_state(),
        "the arm draws exactly one Scenario RandomRanged(0, 2)"
    );
}

/// The spot an infantryman stands on in his cell, in leptons from its origin.
fn spot(sim: &Simulation, id: u64) -> (i32, i32) {
    let at = position_world_coord(&sim.substrate.entities.get(id).unwrap().position);
    (at.x.rem_euclid(256), at.y.rem_euclid(256))
}

/// A Brute beside a tank he cannot yet reach (`CloseRange=`, Smash's 1.1
/// cells) takes the one free spot in his own cell, which lies nearer the
/// tank's cell centre than his cell centre does (`0x004D5D37..0x004D5F62`):
/// his Walk head is that spot (Force_Immediate_Destination, `0x0075AE30`),
/// his NavCom the tank's own cell without a search (`0x004D689A`), and the
/// arm's one draw is PlaceInfantryInCell's centre row (`0x00481180`), the
/// tank standing at its cell centre.
#[test]
fn a_brute_beside_a_tank_takes_the_spot_in_his_cell_nearer_it() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", (10, 10));
    let brute = spawn(&mut sim, &rules, "BRUTE", "Americans", (10, 10));
    let taken = [spot(&sim, gi), spot(&sim, brute)];
    let free = [(192, 64), (64, 192), (192, 192)]
        .into_iter()
        .find(|spot| !taken.contains(spot))
        .unwrap();
    // The neighbour that spot is nearer and the Brute is out of reach of,
    // wherever the spawn put him.
    let tank_cell = match free {
        (192, 64) => (10, 9),
        (64, 192) => (9, 10),
        _ => (11, 11),
    };
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", tank_cell);
    target(&mut sim, brute, tank);
    start_mission(&mut sim, brute, MissionType::Attack);
    assert!(frame(&sim, brute, tank).distance > range(&rules, "Smash"));
    assert!(owns_foot_approach(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.zone_grid.as_ref(),
        &sim.map.resolved_terrain,
        brute,
        &rules
    ));
    let mut one_draw = sim.scenario_rng.clone();
    one_draw.next_range_u32(4);
    sim.approach_target(
        brute,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(sim.scenario_rng.logical_state(), one_draw.logical_state());
    let entity = sim.substrate.entities.get(brute).unwrap();
    let head = entity.locomotor.as_ref().unwrap().step_head();
    assert_eq!(
        head.map(|head| (head.x, head.y)),
        Some((10 * 256 + free.0, 10 * 256 + free.1))
    );
    assert_eq!(
        entity.navigation.nav_com(),
        Some(NavTargetRef::cell(tank_cell.0, tank_cell.1))
    );
    // Through the frame he steps onto that spot and smashes the tank from it.
    let strength = sim.substrate.entities.get(tank).unwrap().health.current();
    for _ in 0..120 {
        step(&mut sim, &rules);
        if sim.substrate.entities.get(tank).unwrap().health.current() < strength {
            assert_eq!(frame(&sim, brute, tank).cell(), (10, 10));
            assert_eq!(spot(&sim, brute), free);
            return;
        }
    }
    panic!("the Brute never smashed the tank");
}

/// Each candidate of a Brute's search is the spot PlaceInfantryInCell picks
/// in the candidate's cell for the tank's coordinate
/// (`0x004D6093..0x004D60F9`): one Scenario draw each, the tank standing at
/// its cell centre, whether the candidate is taken or not. Here none is. In
/// the cell beside the tank towards the Brute every spot lies beyond Smash's
/// reach and 307.2 leptons of the tank (the spot nearest it, (64, 64), is no
/// infantryman's), and a GI stands in each other cell his ring reaches. All
/// 25 candidates draw.
#[test]
fn a_brutes_search_draws_once_for_each_candidate() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", (16, 16));
    for cell in [(17, 16), (16, 17), (17, 15), (15, 17)] {
        spawn(&mut sim, &rules, "E1", "Americans", cell);
    }
    let brute = spawn(&mut sim, &rules, "BRUTE", "Americans", (21, 21));
    target(&mut sim, brute, tank);
    start_mission(&mut sim, brute, MissionType::Attack);
    let mut draws = sim.scenario_rng.clone();
    for _ in 0..25 {
        draws.next_range_u32(4);
    }
    sim.approach_target(
        brute,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let nav_com = sim
        .substrate
        .entities
        .get(brute)
        .unwrap()
        .navigation
        .nav_com();
    assert_eq!(
        sim.scenario_rng.logical_state(),
        draws.logical_state(),
        "{nav_com:?}"
    );
}

/// A Brute's candidate spot beyond Smash's reach is still taken when it lies
/// under 307.2 leptons from the tank (`0x004D622C..0x004D625C`). The tank has
/// driven off its cell centre into the south-west quarter, so each spot
/// request prefers spot 3, (64, 192), without a draw: in the cell west of the
/// tank that spot lies 302 leptons from it.
#[test]
fn a_brute_takes_a_spot_beyond_his_reach_under_307_leptons_from_the_tank() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", (17, 16));
    let position = &mut sim.substrate.entities.get_mut(tank).unwrap().position;
    position.set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(110));
    position.set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(192));
    let brute = spawn(&mut sim, &rules, "BRUTE", "Americans", (11, 16));
    target(&mut sim, brute, tank);
    start_mission(&mut sim, brute, MissionType::Attack);
    let aim = position_world_coord(&sim.substrate.entities.get(tank).unwrap().position);
    let reach = f64::from(16 * 256 + 64 - aim.x).hypot(f64::from(16 * 256 + 192 - aim.y));
    assert!(reach > range(&rules, "Smash") && reach < 307.2, "{reach}");
    let before = sim.scenario_rng.logical_state();
    sim.approach_target(
        brute,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(sim.scenario_rng.logical_state(), before);
    assert_eq!(
        sim.substrate
            .entities
            .get(brute)
            .unwrap()
            .navigation
            .nav_com(),
        Some(NavTargetRef::cell(16, 16))
    );
}
