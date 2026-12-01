//! Plain and Ctrl clicks over a Terrain object on retail rules. The point
//! picker (`0x006DA380`) reaches a Terrain object only through the clicked
//! cell's ground list (`0x006DA4B8..0x006DA4FB`) and hands it to Techno
//! What_Action_OnObject (`0x006FFEC0`). Without Ctrl a tree is no legal
//! target (`0x00700400..0x0070043E`), so the answer is 0, which a player's
//! Unit (`0x0073FD50`) or Infantryman (`0x0051F05E`) turns into NoMove and a
//! Building keeps (no rally). With Ctrl an armed object attacks it; over an
//! `Immune=` TerrainType the Unit (`0x00740486`) and Infantry
//! (`0x0051F160..0x0051F179`) tails answer NoMove. Foot `0x004D74E0` sends
//! NoMove as a move near the object.

use super::retail_entry_tests::{arena, retail};
use super::*;
use crate::app::input::entity_pick::HoverObject;
use crate::app::types::CursorFeedbackKind;
use crate::map::overlay::TerrainObject;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

const TERRAIN_CELL: (u16, u16) = (16, 17);

/// The player's Grizzly and GI, and a `kind` Terrain object a few cells away.
fn scene(rules: &RuleSet, kind: &str) -> (Simulation, u64, u64, u64) {
    let mut sim = arena(rules);
    // The Russians keep a building, so the skirmish has no winner.
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    let tank = sim
        .spawn_object("MTNK", "Americans", 13, 16, 0, rules)
        .expect("tank");
    let gi = sim
        .spawn_object("E1", "Americans", 13, 19, 0, rules)
        .expect("gi");
    assert_eq!(
        crate::sim::terrain_spawn::construct_terrain_objects(
            &mut sim,
            &[TerrainObject {
                rx: TERRAIN_CELL.0,
                ry: TERRAIN_CELL.1,
                name: kind.into(),
            }],
            rules,
            false,
        ),
        1
    );
    let terrain = sim.terrain_objects().id_at(TERRAIN_CELL).expect(kind);
    (sim, tank, gi, terrain)
}

/// The object the picker hands DetermineAction at the centre of `cell`.
fn picked(sim: &Simulation, cell: (u16, u16)) -> Option<HoverObject> {
    let half = crate::util::fixed_math::SimFixed::from_num(128);
    let (x, y) = crate::util::lepton::lepton_to_screen(cell.0, cell.1, half, half, 0);
    crate::app::input::entity_pick::hover_object_at_point(sim, x, y, "Americans", true)
}

fn cursor(
    sim: &Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    actor: u64,
    terrain: u64,
    ctrl: bool,
) -> Option<CursorFeedbackKind> {
    crate::app::input::cursor::terrain_object_feedback(
        sim,
        actor,
        terrain,
        ctrl,
        1,
        Some(rules),
        Some(registry),
    )
}

/// Each of `movers` is sent a move near the object, nothing else.
fn assert_moves_near(commands: &[Command], movers: &[u64]) {
    assert_eq!(commands.len(), movers.len(), "{commands:?}");
    for (command, &mover) in commands.iter().zip(movers) {
        assert!(
            matches!(
                command,
                Command::Move { entity_id, .. } | Command::MoveToObject { entity_id, .. }
                    if *entity_id == mover
            ),
            "{command:?}"
        );
    }
}

#[test]
fn a_tree_under_ctrl_is_attacked() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, gi, tree) = scene(rules, "TREE01");
    assert!(
        !rules
            .terrain_object_type_case_insensitive("TREE01")
            .unwrap()
            .immune
    );
    assert_eq!(picked(&sim, TERRAIN_CELL), Some(HoverObject::Terrain(tree)));
    for actor in [tank, gi] {
        assert_eq!(
            cursor(&sim, rules, &registry, actor, tree, true),
            Some(CursorFeedbackKind::EnemyUnit)
        );
    }
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi],
        TargetKind::Entity(tree),
        true,
        OrderMode::Move,
        &registry,
    );
    assert_eq!(
        dispatch.commands,
        [tank, gi].map(|attacker_id| Command::Attack {
            attacker_id,
            target_id: tree,
        })
    );
    assert!(sim.apply_command("Americans", &dispatch.commands[0], Some(rules)));
    assert_eq!(
        sim.entities().get(tank).unwrap().attack_target.target(),
        Some(TargetKind::Entity(tree))
    );
}

#[test]
fn an_immune_terrain_object_under_ctrl_is_no_move() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (sim, tank, gi, tree) = scene(rules, "TIBTRE01");
    assert!(
        rules
            .terrain_object_type_case_insensitive("TIBTRE01")
            .unwrap()
            .immune
    );
    assert_eq!(picked(&sim, TERRAIN_CELL), Some(HoverObject::Terrain(tree)));
    for actor in [tank, gi] {
        assert_eq!(
            cursor(&sim, rules, &registry, actor, tree, true),
            Some(CursorFeedbackKind::Invalid)
        );
    }
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi],
        TargetKind::Entity(tree),
        true,
        OrderMode::Move,
        &registry,
    );
    assert!(dispatch.consumed);
    assert_moves_near(&dispatch.commands, &[tank, gi]);
}

#[test]
fn a_plain_click_over_a_tree_moves_near_it_and_sets_no_rally() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, gi, tree) = scene(rules, "TREE01");
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 20, 4, 0, rules)
        .expect("war factory");
    for actor in [tank, gi] {
        assert_eq!(
            cursor(&sim, rules, &registry, actor, tree, false),
            Some(CursorFeedbackKind::Invalid)
        );
    }
    assert_eq!(
        cursor(&sim, rules, &registry, factory, tree, false),
        Some(CursorFeedbackKind::Default)
    );
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi, factory],
        TargetKind::Entity(tree),
        false,
        OrderMode::Move,
        &registry,
    );
    assert!(dispatch.consumed);
    assert!(dispatch.receivers.contains(&factory));
    assert_moves_near(&dispatch.commands, &[tank, gi]);
}

#[test]
fn an_unarmed_engineer_under_ctrl_moves_near_a_tree() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _, _, tree) = scene(rules, "TREE01");
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 13, 21, 0, rules)
        .expect("engineer");
    assert_eq!(
        cursor(&sim, rules, &registry, engineer, tree, true),
        Some(CursorFeedbackKind::Invalid)
    );
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[engineer],
        TargetKind::Entity(tree),
        true,
        OrderMode::Move,
        &registry,
    );
    assert_moves_near(&dispatch.commands, &[engineer]);
}

/// Ctrl+Alt over a tree with a Pillbox owning the cursor: a building no
/// player orders refuses the guard and Alt rungs (vt+0xA0), and the later
/// rungs still see Ctrl (`0x00700048..0x00700072`), so the Pillbox answers
/// its forced Attack in range and the release dispatches.
#[test]
fn ctrl_alt_over_a_tree_forces_a_pillbox_that_takes_no_key_rung() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, _, _, tree) = scene(rules, "TREE01");
    let pillbox = sim
        .spawn_object("GAPILL", "Americans", 15, 15, 0, rules)
        .expect("pillbox");
    assert_eq!(
        object_key_action(
            &sim,
            rules,
            pillbox,
            tree,
            None,
            OrderModifier::GuardArea,
            true
        ),
        None
    );
    assert!(terrain_forced(OrderModifier::GuardArea));
    assert!(!terrain_forced(OrderModifier::AttackMove));
    assert_eq!(
        cursor(&sim, rules, &registry, pillbox, tree, true),
        Some(CursorFeedbackKind::EnemyUnit)
    );
    assert_eq!(
        object_click_release(&sim, rules, &[pillbox], &[pillbox], tree, &registry, true),
        LeftRelease::Dispatch
    );
}

/// Ctrl over a tree in the attack-move mode: each receiver's forced Attack
/// is promoted by ClickedMission, whose chord test passes on the mode alone
/// (`0x00731BF0`), so it attack-moves onto the tree.
#[test]
fn ctrl_over_a_tree_in_the_attack_move_mode_attack_moves_onto_it() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, gi, tree) = scene(rules, "TREE01");
    let dispatch = attack_branch_orders(
        &sim,
        rules,
        &[tank, gi],
        TargetKind::Entity(tree),
        true,
        OrderMode::AttackMove,
        &registry,
    );
    assert_eq!(
        dispatch.commands,
        [tank, gi].map(|entity_id| Command::AttackMove {
            entity_id,
            target: Some(TargetKind::Entity(tree)),
            destination: None,
        })
    );
    assert!(sim.apply_command("Americans", &dispatch.commands[0], Some(rules)));
    assert_eq!(
        sim.entities().get(tank).unwrap().attack_target.target(),
        Some(TargetKind::Entity(tree))
    );
}

/// Ctrl on bare ground: the forced Attack on the Cell, which ClickedMission
/// promotes in the attack-move mode as it does any Attack
/// (`0x006FFC09..0x006FFC1E`), so the tank attack-moves with the Cell as its
/// target.
#[test]
fn ctrl_on_the_ground_in_the_attack_move_mode_attack_moves_onto_the_cell() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, tank, _, _) = scene(rules, "TREE01");
    let ground = TargetKind::Cell(16, 13);
    let dispatch = |sim: &Simulation, mode| {
        attack_branch_orders(sim, rules, &[tank], ground, true, mode, &registry).commands
    };
    assert_eq!(
        dispatch(&sim, OrderMode::Move),
        [Command::ForceAttackCell {
            attacker_id: tank,
            target_rx: 16,
            target_ry: 13,
        }]
    );
    let promoted = dispatch(&sim, OrderMode::AttackMove);
    assert_eq!(
        promoted,
        [Command::AttackMove {
            entity_id: tank,
            target: Some(ground),
            destination: None,
        }]
    );
    assert!(sim.apply_command("Americans", &promoted[0], Some(rules)));
    assert_eq!(
        sim.entities().get(tank).unwrap().attack_target.target(),
        Some(ground)
    );
}
