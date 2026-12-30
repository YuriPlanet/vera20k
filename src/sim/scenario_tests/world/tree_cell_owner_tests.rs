//! Fix Original Gameplay Bugs through the production walk: an infantryman stops in a cell that
//! holds a retail temperate tree's raw bit (`TemperateOccupationBits=4`,
//! sub-cell 4, `0x10`) and walks on. Natively his Clear on leaving keeps the
//! cell's owner (`InfantryClass::UnmarkCellOccupancy`, `0x005218C8`, resets
//! it only once sub-cells 2..4 are clear), so a Soviet conscript later sent
//! there finds it claimed by the Americans and is refused. Under Fix
//! Original Gameplay Bugs the cell's last man resets it (Phobos's
//! `CellExt::InfantryCount`, hook `0x5218C2`) and the Soviet walks in, in a
//! game that was saved and loaded too.

use super::*;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use crate::sim::occupancy::RawCellKey;
use crate::sim::pathfinding::PathGrid;
use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};

const TREE: (u16, u16) = (12, 10);

/// A retail temperate tree's raw bit: `TemperateOccupationBits=4`.
const TREE_BIT: u8 = 0x10;

fn rules(fix: bool) -> RuleSet {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nFixOriginalBugs={}\n\
         [InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSpeed=4\n\
         Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n",
        if fix { "yes" } else { "no" }
    )))
    .unwrap();
    assert_eq!(rules.counts_cell_infantry_for_owner_reset(), fix);
    rules
}

/// The arena with two human houses and the tree's raw bit at [`TREE`].
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = Simulation::with_seed(0x222);
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let parts = sim.test_parts_mut();
        let id = parts.interner.intern(name);
        parts
            .houses
            .register(crate::sim::house_state::HouseState::new(
                id, side, None, true, 0, 10,
            ));
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    // A player save needs the map's overlay grid.
    *sim.test_parts_mut().map.overlay_grid =
        Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    intern_rule_type_ids(sim.test_parts_mut().interner, rules);
    sim.resolve_type_handles(rules);
    sim.raw_cell_occupation_mut_for_test()
        .mark_ground(TREE.0, TREE.1, TREE_BIT);
    (sim, grid)
}

fn run(sim: &mut Simulation, rules: &RuleSet, grid: &PathGrid, frames: usize) {
    for _ in 0..frames {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
    }
}

fn order(sim: &mut Simulation, owner: InternedId, id: u64, to: (u16, u16)) {
    let tick = sim.session().tick() + 1;
    sim.queue_command(CommandEnvelope::new(
        owner,
        tick,
        Command::Move {
            entity_id: id,
            target_rx: to.0,
            target_ry: to.1,
        },
    ));
}

fn at(sim: &Simulation, id: u64) -> (u16, u16) {
    let entity = sim.entities().get(id).unwrap();
    (entity.position.rx(), entity.position.ry())
}

/// The tree cell's ground bits and infantry owner.
fn tree_cell(sim: &Simulation) -> (u8, Option<InternedId>) {
    sim.raw_cell_occupation()
        .occupant_at_for_test(RawCellKey::Real(TREE.0, TREE.1), MovementLayer::Ground)
}

/// The American walks into the tree's cell and stops there.
fn american_in_the_tree_cell(rules: &RuleSet) -> (Simulation, PathGrid, u64) {
    let (mut sim, grid) = arena(rules);
    let americans = sim.intern("Americans");
    let walker = sim
        .spawn_object("E1", "Americans", 10, 10, 0, rules)
        .unwrap();
    order(&mut sim, americans, walker, TREE);
    run(&mut sim, rules, &grid, 150);
    assert_eq!(at(&sim, walker), TREE);
    let (bits, owner) = tree_cell(&sim);
    assert!(bits & TREE_BIT != 0 && bits != TREE_BIT, "{bits:#x}");
    assert_eq!(owner, Some(americans));
    assert_eq!(
        sim.raw_cell_occupation()
            .ground_infantry_count(TREE.0, TREE.1),
        Some(1)
    );
    (sim, grid, walker)
}

/// The American walks on; then a Soviet is sent into the tree's cell.
/// Whether he gets in.
fn american_leaves_and_soviet_enters(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    walker: u64,
    fix: bool,
) -> bool {
    let americans = sim.intern("Americans");
    let russians = sim.intern("Russians");
    order(sim, americans, walker, (14, 10));
    run(sim, rules, grid, 150);
    assert_eq!(at(sim, walker), (14, 10), "fix {fix}");
    assert_eq!(
        tree_cell(sim),
        (TREE_BIT, (!fix).then_some(americans)),
        "fix {fix}"
    );
    assert!(sim.raw_infantry_count_mismatches().is_empty(), "fix {fix}");
    let soviet = sim
        .spawn_object("E1", "Russians", 12, 13, 0, rules)
        .unwrap();
    order(sim, russians, soviet, TREE);
    run(sim, rules, grid, 200);
    at(sim, soviet) == TREE
}

#[test]
fn fix_original_bugs_frees_a_tree_cell_an_infantryman_crossed() {
    for fix in [false, true] {
        let rules = rules(fix);
        let (mut sim, grid, walker) = american_in_the_tree_cell(&rules);
        assert_eq!(sim.raw_cell_occupation().counts_infantry(), fix);
        assert_eq!(
            american_leaves_and_soviet_enters(&mut sim, &rules, &grid, walker, fix),
            fix,
            "fix {fix}: the Soviet enters"
        );
    }
}

/// A save holds neither the switch nor the counts: the player load takes the
/// switch from the rules and counts the American still standing in the
/// tree's cell, so the cell keeps its owner while he is there and is free
/// once he leaves, as in the game that was not saved.
#[test]
fn fix_original_bugs_frees_a_tree_cell_after_a_load() {
    for fix in [false, true] {
        let rules = rules(fix);
        let (sim, grid, walker) = american_in_the_tree_cell(&rules);
        let terrain = sim
            .test_parts()
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .clone();
        let bytes = GameSnapshot::save(&sim, 0, rules.simulation_config_hash(), "tree cell", 0);
        let (mut loaded, _) = GameSnapshot::load(&bytes)
            .unwrap()
            .restore_player_world(
                SnapshotProcessState::Live(&sim),
                &rules,
                terrain,
                Default::default(),
                PlayerSaveCells::FixtureBaseline,
            )
            .unwrap();
        assert_eq!(loaded.raw_cell_occupation(), sim.raw_cell_occupation());
        assert_eq!(loaded.raw_cell_occupation().counts_infantry(), fix);
        assert_eq!(
            loaded
                .raw_cell_occupation()
                .ground_infantry_count(TREE.0, TREE.1),
            Some(1),
            "fix {fix}"
        );
        assert!(loaded.raw_infantry_count_mismatches().is_empty());
        assert_eq!(
            american_leaves_and_soviet_enters(&mut loaded, &rules, &grid, walker, fix),
            fix,
            "fix {fix}: the Soviet enters the loaded game's tree cell"
        );
    }
}

/// The tree cell of a recording. The 9.5.4 client ignores the sub-cells trees
/// hold when a soldier leaves; the 9.5.3 client keeps the owner as the original
/// does, though Phobos, which it carries in an older version, now counts heads.
/// A load keeps the rule, and so does a tree placed after the rules were read.
#[test]
fn a_recorded_client_frees_a_tree_cell_an_infantryman_crossed_or_not() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    for (client, frees) in [
        (None, false),
        (Some(CncnetClient::V9_5_3), false),
        (Some(CncnetClient::V9_5_4), true),
    ] {
        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSpeed=4\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [TerrainTypes]\n0=TREE01\n[TREE01]\nStrength=10\nArmor=wood\nImmune=no\n\
             TemperateOccupationBits=4\n[Warheads]\n0=WH\n[WH]\nWood=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .unwrap();
        rules.set_phobos_for_test(client.is_some());
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let (mut sim, grid) = arena(&rules);
        sim.raw_cell_occupation_mut_for_test()
            .clear_ground(TREE.0, TREE.1, TREE_BIT);
        let tree = crate::map::overlay::TerrainObject {
            rx: TREE.0,
            ry: TREE.1,
            name: "TREE01".into(),
        };
        crate::sim::terrain_spawn::construct_terrain_objects(&mut sim, &[tree], &rules, false);
        let americans = sim.intern("Americans");
        let walker = sim
            .spawn_object("E1", "Americans", 10, 10, 0, &rules)
            .unwrap();
        order(&mut sim, americans, walker, TREE);
        run(&mut sim, &rules, &grid, 150);
        assert_eq!(at(&sim, walker), TREE);

        let terrain = sim.resolved_terrain().unwrap().clone();
        let bytes = GameSnapshot::save(&sim, 0, rules.simulation_config_hash(), "tree cell", 0);
        let (mut loaded, _) = GameSnapshot::load(&bytes)
            .unwrap()
            .restore_player_world(
                SnapshotProcessState::Live(&sim),
                &rules,
                terrain,
                Default::default(),
                PlayerSaveCells::FixtureBaseline,
            )
            .unwrap();
        for sim in [&mut sim, &mut loaded] {
            assert_eq!(
                american_leaves_and_soviet_enters(sim, &rules, &grid, walker, frees),
                frees,
                "{client:?}: the Soviet enters"
            );
        }
    }
}

/// Off, the count is kept but read by nothing, so the switch changes no
/// frame of a game where no one crosses a tree's cell.
#[test]
fn infantry_counts_do_not_reach_the_state_hash() {
    let rules = rules(false);
    let (mut sim, _grid, _) = american_in_the_tree_cell(&rules);
    let before = sim.state_hash();
    let raw = sim.raw_cell_occupation_mut_for_test();
    raw.rebuild_infantry_counts([RawCellKey::Real(TREE.0, TREE.1); 3]);
    assert_eq!(raw.ground_infantry_count(TREE.0, TREE.1), Some(3));
    assert_eq!(sim.state_hash(), before);
}

/// Rebuilding ground infantry counts skips falling infantry but for a step
/// Scatter started in the air, skips climbing jumpjets, counts a
/// landing-latched jumpjet at its destination even at cruise height, and
/// counts a teleporting infantryman at his resolved destination.
#[test]
fn rebuilt_infantry_counts_handle_falling_jumpjet_and_teleport() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::components::DriveCoord;

    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nFixOriginalBugs=yes\n\
         [InfantryTypes]\n0=E1\n1=JJ\n2=CLEG\n\
         [E1]\nStrength=125\nSpeed=4\nLocomotor={walk}\n\
         [JJ]\nStrength=125\nSpeed=6\nJumpJet=yes\nLocomotor={jj}\n\
         [CLEG]\nStrength=125\nSpeed=4\nTeleporter=yes\nLocomotor={tp}\n",
        walk = LocomotorKind::Walk.clsid(),
        jj = LocomotorKind::Jumpjet.clsid(),
        tp = LocomotorKind::Teleport.clsid(),
    )))
    .unwrap();
    let (mut sim, _grid) = arena(&rules);
    for cell in [
        (8, 8),
        (5, 8),
        (5, 9),
        (6, 8),
        (6, 9),
        (9, 8),
        (11, 10),
        (13, 10),
        (14, 10),
        (15, 10),
    ] {
        sim.raw_cell_occupation_mut_for_test()
            .mark_ground(cell.0, cell.1, TREE_BIT);
    }

    // 1. Falling Walk infantry holds no ground mark.
    let falling = sim
        .spawn_object("E1", "Americans", 8, 8, 0, &rules)
        .unwrap();
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(falling)
        .unwrap()
        .set_falling_down_for_test(true);

    // A step Scatter started in the air is held at its head; the step of a man
    // whose bridge fell, at the deck's height, is not.
    for (y, head_z) in [(8, 0), (9, crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)] {
        let man = sim
            .spawn_object("E1", "Americans", 5, y, 0, &rules)
            .unwrap();
        let man = sim
            .test_parts_mut()
            .substrate
            .entities
            .get_mut(man)
            .unwrap();
        man.set_falling_down_for_test(true);
        man.locomotor
            .as_mut()
            .unwrap()
            .set_step_head_for_test(Some(DriveCoord::cell(6, y, head_z)));
    }

    // 2. Climbing low-altitude Jumpjet (phase != 0, !landing_latched) holds no ground mark.
    let climbing = sim
        .spawn_object("JJ", "Americans", 9, 8, 0, &rules)
        .unwrap();
    {
        let entity = sim
            .test_parts_mut()
            .substrate
            .entities
            .get_mut(climbing)
            .unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(50));
        let loco = entity.locomotor.as_mut().unwrap();
        let rt = loco
            .jumpjet_runtime()
            .unwrap()
            .clone()
            .with_phase_for_test(1)
            .with_landing_latched_for_test(false);
        *loco.jumpjet_runtime_mut().unwrap() = rt;
    }

    // 3. Descending high-altitude Jumpjet (landing_latched) holds its mark at destination.
    let landing = sim
        .spawn_object("JJ", "Americans", 11, 10, 0, &rules)
        .unwrap();
    {
        let entity = sim
            .test_parts_mut()
            .substrate
            .entities
            .get_mut(landing)
            .unwrap();
        entity.position.set_exact_z_leptons_for_test(Some(400));
        let loco = entity.locomotor.as_mut().unwrap();
        let rt = loco
            .jumpjet_runtime()
            .unwrap()
            .clone()
            .with_phase_for_test(4)
            .with_landing_latched_for_test(true)
            .with_destination_for_test(DriveCoord::cell(13, 10, 0));
        *loco.jumpjet_runtime_mut().unwrap() = rt;
    }

    // 4. Teleport infantry holds its mark at resolved_destination when set.
    let chrono = sim
        .spawn_object("CLEG", "Americans", 14, 10, 0, &rules)
        .unwrap();
    sim.test_parts_mut()
        .substrate
        .entities
        .get_mut(chrono)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .teleport_runtime_mut()
        .unwrap()
        .set_resolved_destination(DriveCoord::cell(15, 10, 0));

    sim.rebuild_raw_infantry_counts();
    let raw = sim.raw_cell_occupation();
    assert_eq!(raw.ground_infantry_count(8, 8), Some(0), "falling infantry");
    assert_eq!(
        raw.ground_infantry_count(5, 8),
        Some(0),
        "scattered in the air"
    );
    assert_eq!(raw.ground_infantry_count(6, 8), Some(1), "his step's cell");
    assert_eq!(
        raw.ground_infantry_count(5, 9),
        Some(0),
        "fell with a bridge"
    );
    assert_eq!(
        raw.ground_infantry_count(6, 9),
        Some(0),
        "his deck step's cell"
    );
    assert_eq!(raw.ground_infantry_count(9, 8), Some(0), "climbing jumpjet");
    assert_eq!(
        raw.ground_infantry_count(11, 10),
        Some(0),
        "descending jumpjet current cell"
    );
    assert_eq!(
        raw.ground_infantry_count(13, 10),
        Some(1),
        "descending jumpjet destination"
    );
    assert_eq!(
        raw.ground_infantry_count(14, 10),
        Some(0),
        "teleport current cell"
    );
    assert_eq!(
        raw.ground_infantry_count(15, 10),
        Some(1),
        "teleport resolved destination"
    );
}
