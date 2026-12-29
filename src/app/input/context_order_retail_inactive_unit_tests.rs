//! Objects that cannot act over an object or a Cell, on retail rules: a Unit
//! that is not IsActive (`UnitClass::What_Action_OnObject @ 0x0073FD50`,
//! `0x0073FE48`), and one being warped out (Techno `0x006FFF03`,
//! `0x00700731`), through the attack rung, the cursor and the click.

use super::retail_entry_tests::{arena, retail};
use super::*;
use crate::app::types::CursorId;
use crate::sim::world::Simulation;

#[test]
fn an_armed_aircraft_can_force_fire_through_the_visible_cell_under_a_deep_target() {
    use crate::sim::vision_fixtures::FogStateFixtures;
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let jet = sim
        .spawn_object("ORCA", "Americans", 15, 16, 0, rules)
        .unwrap();
    let transport = sim
        .spawn_object("CARGOPLANE", "Americans", 15, 17, 0, rules)
        .unwrap();
    let enemy = sim
        .spawn_object("HTNK", "Russians", 17, 16, 0, rules)
        .unwrap();
    sim.entity_mut_for_test(enemy)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(-20));
    let target = TargetKind::Entity(enemy);
    let action =
        |sim: &Simulation, id, ctrl| attack_action(sim, rules, id, &target, ctrl, Some(&registry));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    assert_ne!(action(&sim, jet, true), AttackAction::Attack);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    assert_ne!(action(&sim, transport, true), AttackAction::Attack);
    assert_eq!(action(&sim, jet, false), AttackAction::Move);
    assert_eq!(action(&sim, jet, true), AttackAction::Attack);
    let order = attack_branch_orders(
        &sim,
        rules,
        &[jet],
        target,
        true,
        OrderMode::Move,
        &registry,
    );
    assert_eq!(
        order.commands,
        [Command::Attack {
            attacker_id: jet,
            target_id: enemy
        }]
    );
}

#[test]
fn a_tank_cannot_force_fire_on_a_deep_target_but_can_fire_at_its_cell() {
    use crate::app::types::HoverTargetKind;
    let Some((retail, registry)) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = arena(rules);
    let tank = sim
        .spawn_object("MTNK", "Americans", 15, 16, 0, rules)
        .unwrap();
    let enemy = sim
        .spawn_object("HTNK", "Russians", 17, 16, 0, rules)
        .unwrap();
    crate::sim::arena_fixture::discover(&mut sim, enemy);
    for (height, cursor) in [
        (-19, CursorId::Attack),
        (-20, CursorId::NoMove),
        (-21, CursorId::NoMove),
    ] {
        sim.entity_mut_for_test(enemy)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(height));
        let prior = sim.state_hash();
        for modifier in [OrderModifier::Normal, OrderModifier::ForceFire] {
            assert_eq!(
                hover_cursor(
                    &sim,
                    rules,
                    &registry,
                    tank,
                    enemy,
                    HoverTargetKind::EnemyUnit,
                    modifier
                ),
                Some(cursor)
            );
        }
        let forced = attack_branch_orders(
            &sim,
            rules,
            &[tank],
            TargetKind::Entity(enemy),
            true,
            OrderMode::Move,
            &registry,
        );
        assert!(forced.consumed);
        if height == -19 {
            assert_eq!(
                forced.commands,
                [Command::Attack {
                    attacker_id: tank,
                    target_id: enemy
                }]
            );
        } else {
            assert!(matches!(forced.commands.as_slice(), [Command::Move { .. }]));
        }
        let ground = attack_branch_orders(
            &sim,
            rules,
            &[tank],
            TargetKind::Cell(17, 16),
            true,
            OrderMode::Move,
            &registry,
        );
        assert_eq!(
            ground.commands,
            [Command::ForceAttackCell {
                attacker_id: tank,
                target_rx: 17,
                target_ry: 16
            }]
        );
        assert_eq!(sim.state_hash(), prior);
    }
}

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
    sim.entities_mut_for_test()
        .status_mut_for_test(gi)
        .unwrap()
        .deactivated_mut_for_test()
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
    sim.entities_mut_for_test()
        .status_mut_for_test(gi)
        .unwrap()
        .deactivated_mut_for_test()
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
    sim.entities_mut_for_test().set_emp_remaining_for_test(gi, 150);
    assert_eq!(
        hover_cursor(&sim, rules, &registry, gi, gi, kind, OrderModifier::Normal),
        Some(CursorId::NoDeploy)
    );
    assert_eq!(release(&sim, &[gi]), Some(Ok(LeftRelease::Dispatch)));
    for id in [gi, other] {
        {
            let (_, status) = sim
                .entities_mut_for_test()
                .get_mut_with_status_for_test(id)
                .unwrap();
            status.deactivated_mut_for_test().set_for_test(true);
        }
        sim.entities_mut_for_test().set_emp_remaining_for_test(id, 150);
    }
    assert_eq!(release(&sim, &[gi, other]), Some(Ok(LeftRelease::Dispatch)));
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
    let (tank_entity, tank_status) = sim
        .entities_mut_for_test()
        .get_mut_with_status_for_test(tank)
        .unwrap();
    tank_entity.set_temporal_for_test(
        tank_status,
        crate::sim::temporal::TemporalState::warped_by_for_test(99),
    );
    assert!(sim.entities().status(tank).unwrap().is_warped_out());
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
    sim.entities_mut_for_test()
        .set_selected_for_test(tank, true);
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
    sim.entities_mut_for_test().set_selected_for_test(mcv, true);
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
    let (mcv_entity, mcv_status) = sim
        .entities_mut_for_test()
        .get_mut_with_status_for_test(mcv)
        .unwrap();
    mcv_entity.set_temporal_for_test(
        mcv_status,
        crate::sim::temporal::TemporalState::warped_by_for_test(99),
    );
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
