//! Infantry51F838..51F85B rewrites an Attack Cell action for negative average
//! weapon damage. The map override activates it with an existing retail weapon.

use super::*;
use crate::app::input::cursor::{ActionQuery, cursor_id_for_feedback};
use crate::app::types::{CursorFeedbackKind, CursorId};
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::Simulation;

#[test]
fn retail_healing_infantry_ctrl_cell_guards_the_clicked_post() {
    let patch = IniFile::from_str("[E1]\nPrimary=RepairBullet\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "Hills.mmx",
        &patch,
    ) else {
        return;
    };
    let overlays = OverlayTypeRegistry::from_ini(&retail.processed_rules, Some(&retail.fixed_art));
    let (mut sim, rules, actor) = Simulation::walk_cell_input_test_scene_with(retail.rules, false);
    assert_eq!(
        crate::sim::combat::combat_weapon::weapon_damage_value(
            sim.entities().get(actor).unwrap(),
            rules.object("E1").unwrap(),
            sim.entities(),
            &rules,
            sim.interner(),
        ),
        -12,
        "RepairBullet -50 and the retained Para 25 use the native signed average"
    );
    let selected = [actor];
    let query = ActionQuery {
        sim: &sim,
        rules: Some(&rules),
        overlays: Some(&overlays),
        viewer: sim.session().current_house(),
        selected: &selected,
        modifier: OrderModifier::ForceFire,
        force_move_key: false,
        order_mode: OrderMode::AttackMove,
        planning: false,
        mouse_over: true,
        full_visibility: true,
    };
    let before = sim.state_hash();
    let feedback = query.selection_action((5, 6), None).0;
    let click = attack_branch_orders(
        &sim,
        &rules,
        &selected,
        TargetKind::Cell(5, 6),
        true,
        OrderMode::AttackMove,
        &overlays,
    );
    let expected = Command::Guard {
        entity_id: actor,
        target: Some(TargetKind::Cell(5, 6)),
    };
    assert_eq!(
        (feedback, click.commands.as_slice()),
        (
            Some(CursorFeedbackKind::GuardArea),
            std::slice::from_ref(&expected)
        )
    );
    assert_eq!(
        cursor_id_for_feedback(feedback.unwrap()),
        Some(CursorId::GuardArea)
    );
    assert!(click.consumed && !click.select_fallback);
    assert_eq!(
        sim.state_hash(),
        before,
        "input queries must not change gameplay or RNG"
    );
    assert!(sim.apply_command("Local", &click.commands[0], Some(&rules)));
    let actor = sim.entities().get(actor).unwrap();
    assert_eq!(
        actor.mission.queued(),
        MissionId::from_known(MissionType::AreaGuard)
    );
    assert_eq!(actor.archive_target(), Some(TargetKind::Cell(5, 6)));
    assert_eq!(
        actor.navigation.nav_com(),
        Some(TargetKind::Cell(5, 6).into())
    );
    assert!(actor.attack_target.target().is_none());
}

#[test]
fn built_in_no_self_guard_area_skips_only_the_healer_self_action() {
    use crate::app::input::cursor::capability_cursor_for_hover;
    use crate::app::types::HoverTargetKind::FriendlyUnit;

    let _stock = crate::rules::ares_switch::read_ares_way(false);
    for (setting, self_guard) in [("no", true), ("yes", false)] {
        let patch = IniFile::from_str(&format!(
            "[E1]\nPrimary=RepairBullet\nNoSelfGuardArea={setting}\n"
        ));
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "Hills.mmx", &patch,
        ) else {
            return;
        };
        let (mut sim, rules, actor) = Simulation::walk_cell_input_test_scene_with(retail.rules, false);
        assert!(!rules.ares());
        let engineer = sim.spawn_object("ENGINEER", "Local", 5, 6, 0, &rules).unwrap();
        let owner = sim.session().current_house().unwrap();
        let cursor = |selected: &[u64]| {
            capability_cursor_for_hover(
                &sim,
                selected,
                cursor_owner(&sim, &rules, selected, actor),
                &HoverTargetKindWithId { kind: FriendlyUnit, stable_id: actor },
                Some(&rules),
                Some(rules.overlay_registry()),
                OrderModifier::Normal,
                false,
                false,
                &mut Default::default(),
            )
        };
        assert_eq!(cursor(&[actor]) == CursorFeedbackKind::GuardArea, self_guard);
        let mixed = [engineer, actor];
        let healer_owns_cursor = cursor_owner(&sim, &rules, &mixed, actor) == Some(actor);
        assert_eq!(
            cursor(&mixed) == CursorFeedbackKind::GuardArea,
            healer_owns_cursor && self_guard,
        );
        let payload = |target, modifier| {
            object_attack_click_command_with(
                &sim,
                &sim.control_projection(),
                &rules,
                rules.overlay_registry(),
                owner,
                OrderMode::Move,
                modifier,
                false,
                actor,
                target,
            )
        };
        let expected = Command::Guard { entity_id: actor, target: Some(TargetKind::Entity(actor)) };
        assert_eq!(payload(actor, OrderModifier::Normal) == Some(expected.clone()), self_guard);
        assert_eq!(
            payload(engineer, OrderModifier::GuardArea),
            Some(Command::Guard { entity_id: actor, target: Some(TargetKind::Entity(engineer)) })
        );
        if self_guard {
            assert!(sim.apply_command("Local", &expected, Some(&rules)));
            let actor = sim.entities().get(actor).unwrap();
            assert_eq!(actor.mission.queued(), MissionId::from_known(MissionType::AreaGuard));
            assert_eq!(actor.archive_target(), Some(TargetKind::Entity(actor.stable_id())));
        }
    }
}

#[test]
fn retail_damaging_infantry_ctrl_cell_still_attacks() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let overlays = OverlayTypeRegistry::from_ini(&retail.processed_rules, Some(&retail.fixed_art));
    let (sim, rules, actor) = Simulation::walk_cell_input_test_scene_with(retail.rules, false);
    assert_eq!(
        attack_branch_orders(
            &sim,
            &rules,
            &[actor],
            TargetKind::Cell(5, 6),
            true,
            OrderMode::Move,
            &overlays,
        )
        .commands,
        [Command::ForceAttackCell {
            attacker_id: actor,
            target_rx: 5,
            target_ry: 6
        }]
    );
}
