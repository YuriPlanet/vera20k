//! Objects that cannot act over an object or a Cell, on retail rules: a Unit
//! that is not IsActive (`UnitClass::What_Action_OnObject @ 0x0073FD50`,
//! `0x0073FE48`), and one being warped out (Techno `0x006FFF03`,
//! `0x00700731`), through the attack rung, the cursor and the click.

use super::retail_entry_tests::{arena, retail};
use super::*;
use crate::app::types::CursorId;
use crate::sim::world::Simulation;

/// Infantry51F190 reaches Foot4D769F's IsActive gate only for the final
/// object Attack. Cell Attack4D80B1 does not repeat that gate.
#[test]
fn retail_inactive_gi_refuses_object_attack_but_keeps_cell_attack() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let gi = sim
        .spawn_object("E1", "Americans", 16, 16, 0, rules)
        .unwrap();
    let enemy = sim
        .spawn_object("E1", "Russians", 17, 16, 0, rules)
        .unwrap();
    sim.entity_mut_for_test(gi)
        .unwrap()
        .deactivated
        .set_for_test(true);
    assert_eq!(
        object_attack_click_command(
            &sim,
            rules,
            &registry,
            owner,
            OrderMode::Move,
            OrderModifier::ForceFire,
            false,
            gi,
            enemy
        ),
        None
    );
    let forced_object = attack_branch_orders(
        &sim,
        rules,
        &[gi],
        TargetKind::Entity(enemy),
        true,
        OrderMode::Move,
        &registry,
    );
    assert!(forced_object.consumed && forced_object.commands.is_empty());
    let cell = attack_branch_orders(
        &sim,
        rules,
        &[gi],
        TargetKind::Cell(17, 16),
        true,
        OrderMode::Move,
        &registry,
    );
    assert_eq!(
        cell.commands,
        [Command::ForceAttackCell {
            attacker_id: gi,
            target_rx: 17,
            target_ry: 16
        }]
    );
    sim.entity_mut_for_test(gi)
        .unwrap()
        .deactivated
        .set_for_test(false);
    assert_eq!(
        object_click_payload(&sim, rules, OrderMode::Move, gi, gi),
        None
    );
    assert_eq!(
        object_click_payload(&sim, rules, OrderMode::Move, gi, enemy),
        Some(Command::Attack {
            attacker_id: gi,
            target_id: enemy
        })
    );
}

/// The cursor of the lone selected `actor` over `target`.
fn hover_cursor(
    sim: &Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    actor: u64,
    target: u64,
    kind: crate::app::types::HoverTargetKind,
    modifier: OrderModifier,
) -> Option<CursorId> {
    crate::app::input::cursor::cursor_id_for_feedback(
        crate::app::input::cursor::capability_cursor_for_hover(
            sim,
            &[actor],
            Some(actor),
            &crate::app::input::entity_pick::HoverTargetKindWithId {
                kind,
                stable_id: target,
            },
            Some(rules),
            Some(registry),
            modifier,
            false,
            false,
            &mut Default::default(),
        ),
    )
}

/// A Robot Tank whose control is offline (not IsActive, `0x007010D0`)
/// answers Move over an enemy GI it may crush and Select over an enemy tank
/// with Ctrl, and shows those cursors; an active one attacks both. Without
/// Ctrl it answers 0, the arrow: its GetFireError (vt+0x3C0) is ILLEGAL,
/// which Techno's attack rung refuses without force
/// (`0x00700542..0x0070055B`). Its Ctrl click on the GI sends
/// no order: `FootClass::ClickedAction_Object` (`0x004D74E0`) refuses Move
/// for an object that is not controllable (vt+0xA0). The one on the tank
/// selects.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_inactive_robot_tank_crushes_or_selects_instead_of_attacking() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some((retail, registry)) = retail() else {
            return;
        };
        let rules = &retail.rules;
        let mut sim = arena(rules);
        // The Russians keep a building, so the skirmish has no winner.
        sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
            .expect("russian power plant");
        let robot = sim
            .spawn_object("ROBO", "Americans", 16, 16, 0, rules)
            .expect("robot tank");
        let gi = sim
            .spawn_object("E1", "Russians", 17, 16, 0, rules)
            .expect("gi");
        let tank = sim
            .spawn_object("MTNK", "Russians", 16, 17, 0, rules)
            .expect("tank");
        let action = |sim: &Simulation, target, forced| {
            attack_action(
                sim,
                rules,
                robot,
                &TargetKind::Entity(target),
                forced,
                Some(&registry),
            )
        };
        let enemy_cursor = |sim: &Simulation, target, modifier| {
            hover_cursor(
                sim,
                rules,
                &registry,
                robot,
                target,
                crate::app::types::HoverTargetKind::EnemyUnit,
                modifier,
            )
        };
        for forced in [false, true] {
            assert_eq!(action(&sim, gi, forced), AttackAction::Attack);
            assert_eq!(action(&sim, tank, forced), AttackAction::Attack);
        }
        // The active robot's Ctrl click on the GI fires.
        let fire = attack_branch_orders(
            &sim,
            rules,
            &[robot],
            TargetKind::Entity(gi),
            true,
            OrderMode::Move,
            &registry,
        );
        assert!(!fire.commands.is_empty());
        sim.entity_mut_for_test(robot)
            .unwrap()
            .deactivated
            .set_for_test(true);
        assert_eq!(action(&sim, gi, false), AttackAction::None);
        assert_eq!(action(&sim, tank, false), AttackAction::None);
        assert_eq!(action(&sim, gi, true), AttackAction::Move);
        assert_eq!(action(&sim, tank, true), AttackAction::Select);
        assert_eq!(
            enemy_cursor(&sim, gi, OrderModifier::Normal),
            Some(CursorId::Default)
        );
        // Ares hook 0x73FD5A (1004CF50): a Deactivated Unit answers
        // GetDeactivatedAction alone, 0 over another House's object.
        let (gi_forced, tank_forced) = if ares_way {
            (CursorId::Default, CursorId::Default)
        } else {
            (CursorId::Move, CursorId::Select)
        };
        assert_eq!(
            enemy_cursor(&sim, gi, OrderModifier::ForceFire),
            Some(gi_forced)
        );
        assert_eq!(
            enemy_cursor(&sim, tank, OrderModifier::ForceFire),
            Some(tank_forced)
        );
        let crush = attack_branch_orders(
            &sim,
            rules,
            &[robot],
            TargetKind::Entity(gi),
            true,
            OrderMode::Move,
            &registry,
        );
        assert!(crush.consumed && !crush.select_fallback);
        assert!(crush.commands.is_empty(), "{:?}", crush.commands);
        let select = attack_branch_orders(
            &sim,
            rules,
            &[robot],
            TargetKind::Entity(tank),
            true,
            OrderMode::Move,
            &registry,
        );
        assert!(select.select_fallback && select.commands.is_empty());
    }
}

/// Ares' Deactivated rungs (hooks 0x73FD5A, 0x7404B9, 0x4D74EC, 0x4D7D58;
/// 1004CF50, 1004CF30, 1004CBC0, 1004CBA0): an offline Robot Tank answers
/// Select over an own tank and 0 over a Cell, and no click order reaches it.
#[test]
fn ares_deactivated_robot_tank_only_selects_and_takes_no_click() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    let robot = sim
        .spawn_object("ROBO", "Americans", 16, 16, 0, rules)
        .expect("robot tank");
    let own = sim
        .spawn_object("MTNK", "Americans", 16, 17, 0, rules)
        .expect("own tank");
    let viewer = sim.interner().get("Americans").unwrap();
    let query = crate::sim::world::CellActionQuery {
        mouse_over: true,
        shift: false,
    };
    assert_eq!(
        sim.cell_move_action(viewer, robot, (18, 18), query, rules),
        Ok(crate::sim::world::MoveAction::Move)
    );
    sim.entity_mut_for_test(robot)
        .unwrap()
        .deactivated
        .set_for_test(true);
    assert_eq!(
        hover_cursor(
            &sim,
            rules,
            &registry,
            robot,
            own,
            crate::app::types::HoverTargetKind::FriendlyUnit,
            OrderModifier::Normal,
        ),
        Some(CursorId::Select)
    );
    assert_eq!(
        sim.cell_move_action(viewer, robot, (18, 18), query, rules),
        Ok(crate::sim::world::MoveAction::None)
    );
    assert!(sim.click_order_receivers(&[robot, own], true) == [own]);
}

/// SelectBestObjectForAction (0x005353D0) ranks an EMPed object 1 (vt+0x37C),
/// below an unarmed one. A Deactivated cursor owner decides the whole
/// release (DetermineAction 0x00692634): 0 over a Cell does nothing and Select
/// over an own tank selects it, so the engineer beside it is sent nowhere.
#[test]
fn ares_deactivated_cursor_owner_decides_the_release_for_the_selection() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((retail, _registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    let robot = sim
        .spawn_object("ROBO", "Americans", 16, 16, 0, rules)
        .expect("robot tank");
    let engineer = sim
        .spawn_object("ENGINEER", "Americans", 15, 16, 0, rules)
        .expect("engineer");
    let own = sim
        .spawn_object("MTNK", "Americans", 16, 17, 0, rules)
        .expect("own tank");
    let selection = [engineer, robot];
    let over_tank = HoverTargetKindWithId {
        kind: crate::app::types::HoverTargetKind::FriendlyUnit,
        stable_id: own,
    };
    let release = |sim: &Simulation, hover: Option<&HoverTargetKindWithId>| {
        ares_head_hook_selection_click(sim, rules, &selection, hover, (18, 18))
    };
    assert_eq!(release(&sim, None), None, "an active robot");
    sim.entity_mut_for_test(robot)
        .unwrap()
        .deactivated
        .set_for_test(true);
    assert_eq!(release(&sim, None), Some(Ok(LeftRelease::Nothing)));
    assert_eq!(
        release(&sim, Some(&over_tank)),
        Some(Ok(LeftRelease::Select))
    );
    sim.entity_mut_for_test(robot)
        .unwrap()
        .set_emp_remaining_for_test(30);
    assert_eq!(release(&sim, None), None, "the engineer owns the cursor");
}

/// Ares' InfantryClass_GetActionOnObject_EMP (`10053DB0`, hook `0x0051E3B0`)
/// answers NoDeploy for an EMP'd `Deployer=` GI over himself, online or not.
/// Still online (Ares defers deactivation in Unload), the cursor is NoDeploy
/// and the release dispatches, so the self click does not deploy him.
/// Offline, it
/// precedes the Deactivated hook's Select (`0x0051E440`): the click
/// dispatches, which keeps the selection where Select would narrow it to
/// him.
#[test]
fn ares_emped_deployer_answers_no_deploy_over_himself() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let gi = sim
        .spawn_object("E1", "Americans", 16, 16, 0, rules)
        .expect("GI");
    let other = sim
        .spawn_object("E1", "Americans", 17, 16, 0, rules)
        .expect("second GI");
    let kind = crate::app::types::HoverTargetKind::FriendlyUnit;
    let over_gi = HoverTargetKindWithId {
        kind,
        stable_id: gi,
    };
    let release = |sim: &Simulation, selection: &[u64]| {
        ares_head_hook_selection_click(sim, rules, selection, Some(&over_gi), (16, 16))
    };
    sim.entity_mut_for_test(gi)
        .unwrap()
        .set_emp_remaining_for_test(150);
    assert_eq!(
        hover_cursor(&sim, rules, &registry, gi, gi, kind, OrderModifier::Normal),
        Some(CursorId::NoDeploy)
    );
    assert_eq!(release(&sim, &[gi]), Some(Ok(LeftRelease::Dispatch)));
    for id in [gi, other] {
        let entity = sim.entity_mut_for_test(id).unwrap();
        entity.deactivated.set_for_test(true);
        entity.set_emp_remaining_for_test(150);
    }
    assert_eq!(release(&sim, &[gi, other]), Some(Ok(LeftRelease::Dispatch)));
}

/// Under Shift too, the Ares hooks at the head of the cursor owner's class
/// What_Action answer before Techno's ToggleSelect (`0x00700107`): a
/// Deactivated robot's Select over an own tank, and an EMP'd deployer's
/// NoDeploy over himself, which dispatches. Another receiver's own Shift
/// rung then answers ToggleSelect, which orders nothing (`0x004D7CC0`).
#[test]
fn ares_head_hooks_answer_before_shift_toggle_select() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    // The Russians keep a building, so the skirmish has no winner.
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    let robot = sim
        .spawn_object("ROBO", "Americans", 16, 16, 0, rules)
        .expect("robot tank");
    let own = sim
        .spawn_object("MTNK", "Americans", 16, 17, 0, rules)
        .expect("own tank");
    let gi = sim
        .spawn_object("E1", "Americans", 17, 16, 0, rules)
        .expect("GI");
    let head = |sim: &Simulation, actor, object| {
        let shift = object_key_action(
            sim,
            rules,
            actor,
            object,
            Some(object),
            OrderModifier::Shift,
            false,
        );
        let hover = HoverTargetKindWithId {
            kind: crate::app::types::HoverTargetKind::FriendlyUnit,
            stable_id: object,
        };
        head_release(sim, rules, &[actor], Some(&hover), (16, 16), shift)
    };
    assert_eq!(head(&sim, robot, own), Some(HeadRelease::ToggleSelect));
    sim.entity_mut_for_test(robot)
        .unwrap()
        .deactivated
        .set_for_test(true);
    assert_eq!(
        head(&sim, robot, own),
        Some(HeadRelease::Hook(Ok(LeftRelease::Select)))
    );
    sim.entity_mut_for_test(gi)
        .unwrap()
        .set_emp_remaining_for_test(150);
    assert_eq!(
        head(&sim, gi, gi),
        Some(HeadRelease::Hook(Ok(LeftRelease::Dispatch)))
    );
    // He is in the selection, so the tank's attack rung would answer 0,
    // which a Unit makes NoMove (`0x007403EB`).
    sim.entity_mut_for_test(gi)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    let owner = sim.interner().get("Americans").unwrap();
    assert_eq!(
        object_attack_click_command(
            &sim,
            rules,
            &registry,
            owner,
            crate::app::types::OrderMode::Move,
            OrderModifier::Shift,
            false,
            own,
            gi,
        ),
        None
    );
}

/// A tank being warped out (Temporal, vt+0x1D4) answers 0 over an enemy
/// (`0x006FFF03..0x006FFF8A`: armed, and another House's object) and on the ground with
/// Ctrl (`0x00700731`), and Select over an own unselected tank: no attack and
/// no force-fire.
#[test]
fn retail_tank_being_warped_out_neither_attacks_nor_fires() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    let tank = sim
        .spawn_object("MTNK", "Americans", 16, 16, 0, rules)
        .expect("tank");
    let enemy = sim
        .spawn_object("MTNK", "Russians", 17, 16, 0, rules)
        .expect("enemy");
    let own = sim
        .spawn_object("MTNK", "Americans", 16, 17, 0, rules)
        .expect("own tank");
    let action = |sim: &Simulation, target: TargetKind| {
        attack_action(sim, rules, tank, &target, true, Some(&registry))
    };
    assert_eq!(
        action(&sim, TargetKind::Entity(enemy)),
        AttackAction::Attack
    );
    assert_eq!(action(&sim, TargetKind::Cell(18, 18)), AttackAction::Attack);
    sim.entity_mut_for_test(tank)
        .unwrap()
        .set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(99));
    assert!(sim.entities().get(tank).unwrap().is_warped_out());
    assert_eq!(action(&sim, TargetKind::Entity(enemy)), AttackAction::None);
    assert_eq!(action(&sim, TargetKind::Cell(18, 18)), AttackAction::None);
    assert_eq!(action(&sim, TargetKind::Entity(own)), AttackAction::Select);
    let fire = attack_branch_orders(
        &sim,
        rules,
        &[tank],
        TargetKind::Cell(18, 18),
        true,
        OrderMode::Move,
        &registry,
    );
    assert!(fire.commands.is_empty(), "{:?}", fire.commands);
    // The warp arm precedes Shift's Select and the self rung: Select over
    // the own tank, which is not selected, and the arrow over itself, which
    // is.
    sim.entity_mut_for_test(tank)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    let own_cursor = |sim: &Simulation, target, modifier| {
        hover_cursor(
            sim,
            rules,
            &registry,
            tank,
            target,
            crate::app::types::HoverTargetKind::FriendlyUnit,
            modifier,
        )
    };
    assert_eq!(
        own_cursor(&sim, own, OrderModifier::Shift),
        Some(CursorId::Select)
    );
    assert_eq!(
        own_cursor(&sim, tank, OrderModifier::Normal),
        Some(CursorId::Default)
    );
    assert_eq!(
        own_cursor(&sim, tank, OrderModifier::Shift),
        Some(CursorId::Default)
    );
}

/// An MCV being warped out (the Chronosphere's warp-out leaves it selected;
/// the Temporal one stands in) answers 0 over itself, as the warp arm
/// (`0x006FFF03..0x006FFF8A`) precedes the self rung (`0x007000B9`): no
/// Deploy, no NoDeploy and the arrow, where a calm one deploys.
#[test]
fn retail_mcv_being_warped_out_does_not_deploy() {
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    sim.spawn_object("NAPOWR", "Russians", 3, 3, 0, rules)
        .expect("russian power plant");
    let mcv = sim
        .spawn_object("AMCV", "Americans", 16, 16, 0, rules)
        .expect("mcv");
    sim.entity_mut_for_test(mcv)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    let owner = sim.entities().get(mcv).unwrap().owner();
    let hover = HoverTargetKindWithId {
        kind: HoverTargetKind::FriendlyUnit,
        stable_id: mcv,
    };
    let deploys = |sim: &Simulation| {
        self_click_command(
            sim,
            rules,
            Some(&registry),
            owner,
            &[mcv],
            Some(&hover),
            false,
        )
    };
    let self_cursor = |sim: &Simulation| {
        hover_cursor(
            sim,
            rules,
            &registry,
            mcv,
            mcv,
            HoverTargetKind::FriendlyUnit,
            OrderModifier::Normal,
        )
    };
    assert!(deploys(&sim).is_some());
    assert_eq!(self_cursor(&sim), Some(CursorId::Deploy));
    sim.entity_mut_for_test(mcv)
        .unwrap()
        .set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(99));
    assert_eq!(deploys(&sim), None);
    assert!(!self_answers_no_deploy(
        &sim,
        rules,
        Some(&registry),
        owner,
        &[mcv],
        &hover,
        false
    ));
    assert_eq!(self_cursor(&sim), Some(CursorId::Default));
}
