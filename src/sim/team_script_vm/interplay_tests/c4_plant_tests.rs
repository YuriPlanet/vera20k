//! Team-script tests moved from `sim/c4_plant_tests.rs`.

use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::NavTargetRef;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

/// Retail's demolition flags and weapons: Tanya's `Secondary=Sapper`, a
/// `CanC4=no` building, and `[CombatDamage] C4Delay=.03`.
const RULES: &str = "\
[InfantryTypes]
0=TANY
1=GHOST
2=E1
[BuildingTypes]
0=GAPILE
1=CAMISC01
[Attack]
Rate=.016
[Hunt]
Rate=.016
[Sabotage]
Rate=.016
[CombatDamage]
C4Warhead=SA
C4Delay=.03
[TANY]
Strength=125
Speed=4
C4=yes
Primary=Pistols
Secondary=Sapper
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[GHOST]
Strength=125
Speed=4
C4=yes
Primary=Pistols
Secondary=Sapper
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[E1]
Strength=125
Speed=4
Primary=Pistols
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[GAPILE]
Strength=500
Armor=wood
[CAMISC01]
Strength=600
CanC4=no
[Pistols]
Damage=10
ROF=20
Range=5
Warhead=SA
[Sapper]
Damage=2500
ROF=100
Range=1.5
Warhead=SA
[SA]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
InfDeath=1
";

const ART: &str = "\
[GAPILE]
Foundation=2x2
[CAMISC01]
Foundation=1x1
";

const SABOTAGE: MissionId = MissionId::from_known(MissionType::Sabotage);

fn rules() -> RuleSet {
    let art = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &art,
    )
    .expect("C4 plant rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

/// The flat arena with the computer `Russians` and the human `Americans`,
/// on a frame that is no multiple of 16 (`TechnoClass::AI_Update` lets go
/// of an unreachable target on those before the mission runs).
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x51A4BF);
    intern_rule_type_ids(sim.interner_mut_for_test(), rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session_mut_for_test().set_binary_frame_for_test(1);
    let grid = sim
        .path_grid_snapshot()
        .map(|grid| (*grid).clone())
        .unwrap();
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn step(sim: &mut Simulation, rules: &RuleSet, grid: &PathGrid) {
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
}

fn order_plant(sim: &mut Simulation, owner: &str, attacker_id: u64, target_building_id: u64) {
    let owner = sim.interner_mut_for_test().intern(owner);
    let tick = sim.session().tick() + 1;
    sim.queue_command(CommandEnvelope::new(
        owner,
        tick,
        Command::PlantC4 {
            attacker_id,
            target_building_id,
        },
    ));
}

/// Steps until `building` holds a charge, for at most 300 frames. Answers
/// the frame the plant ran on.
fn step_until_planted(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    building: u64,
) -> u32 {
    for _ in 0..300 {
        let frame = sim.session().binary_frame();
        step(sim, rules, grid);
        if sim.entities().get(building).is_some_and(|building| {
            building
                .building
                .pending_c4_detonation_for_test()
                .pending()
                .is_some()
        }) {
            return frame;
        }
    }
    panic!("no charge was planted");
}

/// A player's Sabotage order walks a Tanya into the building. On the cell
/// it reaches, the building takes a 26-frame charge and a 13-frame flash,
/// and the planter stops and rearms. Its Scatter refuses it, as the Walk
/// still heads for the building's centre, so the plant draws for the rearm
/// alone. That walk's next cell is the building's, which the planter may no
/// longer enter: the Walk's blocked arm puts her on Attack against the
/// building, and Mission_Attack's C4 arm sends her back in on Sabotage. The
/// charge goes off on its 26th frame.
#[test]
fn a_tanya_ordered_to_sabotage_walks_in_and_plants_the_charge() {
    let rules = rules();
    let (mut sim, grid) = arena(&rules);
    crate::sim::team_script_vm::attach(&mut sim);
    let building = spawn(&mut sim, &rules, "GAPILE", "Russians", 16, 10);
    let tanya = spawn(&mut sim, &rules, "TANY", "Americans", 10, 10);
    order_plant(&mut sim, "Americans", tanya, building);

    let (planted, draws) =
        crate::sim::rng::trace_draws(|| step_until_planted(&mut sim, &rules, &grid, building));

    let plant_draws: Vec<&str> = draws
        .iter()
        .filter_map(|draw| draw["callers"].as_str())
        .filter(|callers| callers.contains("infantry_per_cell_c4"))
        .collect();
    assert!(!plant_draws.is_empty(), "the plant draws for its rearm");
    assert!(
        plant_draws
            .iter()
            .all(|callers| callers.contains("rearm_c4_planter")
                && !callers.contains("scatter_from_building")),
        "only the rearm draws at the plant"
    );
    let pending = sim
        .entities()
        .get(building)
        .unwrap()
        .building
        .pending_c4_detonation_for_test()
        .pending()
        .unwrap();
    assert_eq!(pending.source_entity_id(), Some(tanya));
    assert_eq!(
        (pending.timer().start_frame(), pending.timer().duration()),
        (planted as i32, 26)
    );
    let flash = sim.entities().flashing(building).unwrap().frames();
    assert!((12..=13).contains(&flash), "flash {flash}");
    let planter = sim.entities().get(tanya).unwrap();
    let rearm = sim.entities().rearm_timer(tanya).unwrap();
    assert_eq!(rearm.start_frame(), planted as i32);
    assert!((3..=5).contains(&rearm.duration()));
    assert_eq!(planter.navigation.nav_com(), None, "the planter stopped");
    assert!(
        (16..18).contains(&planter.position.rx()) && (10..12).contains(&planter.position.ry()),
        "the planter did not scatter at the plant"
    );

    let attack = MissionId::from_known(MissionType::Attack);
    let (mut overridden, mut sent_back) = (false, false);
    loop {
        let frame = sim.session().binary_frame();
        step(&mut sim, &rules, &grid);
        let (planter, planter_hot) = sim.entities().get_with_hot(tanya).unwrap();
        let on_building = planter_hot
            .attack_target()
            .target()
            .is_some_and(|attack| attack == crate::sim::combat::TargetKind::Entity(building));
        overridden |= planter_hot.mission().current() == attack && on_building;
        sent_back |= overridden
            && planter_hot.mission().current() == SABOTAGE
            && planter.navigation.nav_com() == Some(NavTargetRef::object(building));
        let gone = sim
            .entities()
            .status(building)
            .is_none_or(|status| status.is_dying());
        if gone {
            assert_eq!(frame, planted + 26);
            break;
        }
        assert!(frame < planted + 26, "the charge went off late");
    }
    assert!(overridden && sent_back, "blocked, the planter goes back in");
    assert!(
        sim.entities()
            .status(tanya)
            .is_some_and(|status| !status.is_dying())
    );
}
