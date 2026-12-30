//! Retail Engineer/FV cargo selection composed with normal friendly repair input.
//! Flat-map placement, including a screen-space pick of a sinking ship.

use super::*;
use crate::app::input::cursor::{capability_cursor_for_hover, cursor_id_for_feedback};
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::app::types::{CursorFeedbackKind, CursorId, HoverTargetKind, OrderMode};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;
use crate::sim::world::UnitRepairAction;

const OWNER: &str = "Americans";

pub fn boarded_ifv(rules: &RuleSet, passenger_type: &str) -> (Simulation, u64, u64) {
    let mut sim = Simulation::new();
    for (name, side) in [(OWNER, 0), ("Russians", 1)] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, side, None, true, 0, 10));
    }
    let house = sim.interner().get(OWNER);
    sim.session_mut_for_test().set_current_house_for_test(house);
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    // The arena supplies terrain/navigation. Real Spark ground-contact
    // queries also need the map's mutable overlay owner, even on clear cells.
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(
        sim.session().map_width(),
        sim.session().map_height(),
    ));
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let ifv = sim.spawn_object("FV", OWNER, 16, 16, 64, rules).unwrap();
    let engineer = sim
        .spawn_object(passenger_type, OWNER, 16, 15, 64, rules)
        .unwrap();
    assert!(sim.apply_command(
        OWNER,
        &Command::clicked_mission(
            engineer,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(ifv)
        ),
        Some(rules)
    ));
    let grid = sim.path_grid_snapshot().unwrap();
    for _ in 0..240 {
        if sim
            .entities()
            .get(engineer)
            .unwrap()
            .passenger_role()
            .is_inside_transport()
        {
            break;
        }
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
    }
    assert!(
        sim.entities()
            .get(engineer)
            .unwrap()
            .passenger_role()
            .inside_transport_id()
            == Some(ifv)
    );
    let tank = sim.spawn_object("MTNK", OWNER, 17, 16, 64, rules).unwrap();
    sim.entities_mut_for_test()
        .health_mut_for_test(tank)
        .unwrap()
        .set_for_test(100);
    (sim, ifv, tank)
}

pub fn repair_ifv(rules: &RuleSet) -> (Simulation, u64, u64) {
    let (sim, ifv, tank) = boarded_ifv(rules, "ENGINEER");
    assert_eq!(sim.entities().get(ifv).unwrap().current_weapon_number(), 1);
    assert_eq!(
        crate::sim::combat::combat_weapon::weapon_damage_value(
            sim.entities().get(ifv).unwrap(),
            rules.object("FV").unwrap(),
            sim.entities(),
            rules,
            sim.interner(),
        ),
        -50
    );
    (sim, ifv, tank)
}

fn repair_click(sim: &Simulation, rules: &RuleSet, ifv: u64, tank: u64) -> Command {
    let owner = sim.entities().get(ifv).unwrap().owner();
    let prior = sim.state_hash();
    let dispatch = unit_repair_branch_orders(
        sim,
        rules,
        &[ifv],
        &[ifv],
        &HoverTargetKindWithId {
            kind: HoverTargetKind::FriendlyUnit,
            stable_id: tank,
        },
        owner,
        OrderModifier::Normal,
        OrderMode::Move,
        false,
    );
    assert!(dispatch.consumed && !dispatch.select_fallback);
    assert_eq!(dispatch.receivers, [ifv].into_iter().collect());
    assert_eq!(dispatch.commands.len(), 1);
    assert!(
        matches!(dispatch.commands[0], Command::Attack { attacker_id, target_id }
        if attacker_id == ifv && target_id == tank)
    );
    assert_eq!(
        sim.state_hash(),
        prior,
        "input must not mutate gameplay/RNG"
    );
    dispatch.commands.into_iter().next().unwrap()
}

/// Under the attack-move chord, ClickedMission promotes the repair click's
/// Attack too (`0x006FFC09..0x006FFC1E`) and keeps the friend as the event
/// target, which `Assign_Target_Command` stores as MegaTarget.
#[cfg(test)]
#[test]
fn retail_repair_click_under_the_attack_move_chord_keeps_the_friend_as_target() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (sim, ifv, tank) = repair_ifv(rules);
    let owner = sim.entities().get(ifv).unwrap().owner();
    let dispatch = unit_repair_branch_orders(
        &sim,
        rules,
        &[ifv],
        &[ifv],
        &HoverTargetKindWithId {
            kind: HoverTargetKind::FriendlyUnit,
            stable_id: tank,
        },
        owner,
        OrderModifier::Normal,
        OrderMode::AttackMove,
        false,
    );
    assert_eq!(
        dispatch.commands,
        [Command::AttackMove {
            entity_id: ifv,
            target: Some(TargetKind::Entity(tank)),
            destination: None,
        }]
    );
}

#[cfg(test)]
#[test]
fn retail_engineer_ifv_offers_normal_repair_cursor_on_damaged_friend() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let (sim, ifv, tank) = repair_ifv(&retail.rules);
    let prior = sim.state_hash();
    let hover = HoverTargetKindWithId {
        kind: HoverTargetKind::FriendlyUnit,
        stable_id: tank,
    };
    let feedback = capability_cursor_for_hover(
        &sim,
        &[ifv],
        Some(ifv),
        &hover,
        Some(&retail.rules),
        None,
        crate::app::input::context_order::OrderModifier::Normal,
        false,
        false,
        &mut Default::default(),
    );
    assert_eq!(feedback, CursorFeedbackKind::RepairAction(true));
    assert_eq!(cursor_id_for_feedback(feedback), Some(CursorId::Repair));
    assert_eq!(
        sim.state_hash(),
        prior,
        "a hover must not mutate gameplay or RNG"
    );
}

#[cfg(test)]
#[test]
#[ignore = "slow; CI runs it"]
fn retail_berserk_engineer_ifv_keeps_cursor_but_refuses_click() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let (mut sim, ifv, tank) = repair_ifv(rules);
        let already_sent = repair_click(&sim, rules, ifv, tank);
        sim.entities_mut_for_test().set_berserk_for_test(
            ifv,
            crate::sim::combat::BerserkState::for_test(true, 0),
        );
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/bunker_attack_action.json",
        ))
        .unwrap();
        let control = native["repair_rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "berserk_friend")
            .unwrap();
        assert_eq!(control["action"], 29);
        assert_eq!(control["cursor"]["output"]["cursor_row"], 33);
        assert!(!control["trace"].to_string().contains("command_sink"));
        let hover = HoverTargetKindWithId {
            kind: HoverTargetKind::FriendlyUnit,
            stable_id: tank,
        };
        let prior = sim.state_hash();
        let feedback = capability_cursor_for_hover(
            &sim,
            &[ifv],
            Some(ifv),
            &hover,
            Some(rules),
            None,
            crate::app::input::context_order::OrderModifier::Normal,
            false,
            false,
            &mut Default::default(),
        );
        assert_eq!(feedback, CursorFeedbackKind::RepairAction(true));
        assert_eq!(cursor_id_for_feedback(feedback), Some(CursorId::Repair));
        // DetermineAction still answers Repair29, which dispatches (the click is
        // consumed and the action-line timer starts), but Unit738890 refuses the
        // berserk IFV, so it sends nothing.
        assert!(
            sim.click_order_receivers(&[ifv], ares_way).is_empty(),
            "native Unit738890 refuses berserk clicks"
        );
        let owner = sim.entities().get(ifv).unwrap().owner();
        assert_eq!(
            berserk_selection_click(&sim, rules, &[ifv], Some(&hover), (0, 0), owner),
            LeftRelease::Dispatch
        );
        // Over itself the healer arm answers Select (`0x0073FE3B`), since the
        // berserk base answer (0) skips the self action.
        let over_itself = HoverTargetKindWithId {
            kind: HoverTargetKind::FriendlyUnit,
            stable_id: ifv,
        };
        assert_eq!(
            berserk_selection_click(&sim, rules, &[ifv], Some(&over_itself), (0, 0), owner),
            LeftRelease::Select
        );
        assert_eq!(sim.state_hash(), prior);
        // The refusal belongs to ClickedAction, not Event::Execute. An event
        // already published before the actor became berserk is still received.
        assert!(sim.apply_command(OWNER, &already_sent, Some(rules)));
        assert_eq!(
            sim.entities().attack_target_of(ifv),
            Some(TargetKind::Entity(tank))
        );
    }
}

/// Shared ordinary input fixture: real boarding, normal repair dispatch and
/// committed Logic create the first live Welding children. No particle, timer,
/// Display or effect field is installed by this fixture.
pub struct OrdinaryWeldingScene {
    pub sim: Simulation,
    pub ifv: u64,
    pub target: u64,
    pub system: u64,
    pub first_repair_health: i32,
}

/// The WeldingSys's sparks: ParticleClass children, or under Ares the Spark
/// records the system keeps itself (hooks 0x62DF05, 0x62FD60).
fn welding_has_children(system: &crate::sim::particles::ParticleSystem) -> bool {
    if system
        .ares()
        .is_some_and(|ares| !ares.particles().is_empty())
    {
        return true;
    }
    !system.particles().is_empty()
}

pub fn ordinary_welding_children(rules: &RuleSet) -> OrdinaryWeldingScene {
    let (mut sim, ifv, tank) = repair_ifv(rules);
    // No Ctrl: the actual normal-click producer uses the existing friendly
    // Attack-event alias. It is one native Attack mission, not force-fire state.
    let command = repair_click(&sim, rules, ifv, tank);
    assert!(sim.apply_command(OWNER, &command, Some(rules)));
    assert_eq!(
        sim.entities().attack_target_of(ifv),
        Some(TargetKind::Entity(tank))
    );
    let grid = sim.path_grid_snapshot().unwrap();
    let before = sim.entities().health(tank).unwrap().current();
    for _ in 0..120 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if sim.entities().health(tank).unwrap().current() > before {
            break;
        }
    }
    let after = sim.entities().health(tank).unwrap().current();
    assert!(
        after > before && after <= rules.object("MTNK").unwrap().strength,
        "the ordinary selected repair weapon must raise target health"
    );
    // FireAt6FF1AD..6FF1F5 constructs the selected RepairBullet's retained
    // WeldingSys before GetROF/rearm. Healing alone does not exercise that
    // connected effect: its actual system must enter ordinary Logic/Display.
    let welding = rules.ps_type_id_by_name("WeldingSys").unwrap();
    let systems: Vec<_> = sim
        .particle_systems()
        .iter()
        .filter(|(_, system)| system.type_id() == welding)
        .collect();
    let [(_, system)] = systems.as_slice() else {
        panic!("the first ordinary repair must create one WeldingSys");
    };
    assert_eq!(system.owner_entity(), Some(ifv));
    assert_eq!(
        system.target_ref(),
        Some(crate::sim::combat::TargetKind::Entity(tank))
    );
    assert!(sim.in_logic_vector(system.stable_id()));
    assert!(
        sim.display_layers()
            .ordered_ids()
            .any(|&id| id == system.stable_id()),
        "the constructed system must retain its ordinary Display membership"
    );
    let first_system = system.stable_id();
    for _ in 0..120 {
        if sim
            .particle_systems()
            .get(first_system)
            .is_some_and(welding_has_children)
        {
            break;
        }
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
    }
    let system = sim
        .particle_systems()
        .get(first_system)
        .expect("the first system still lives");
    assert!(
        welding_has_children(system),
        "ordinary Logic must create real Welding children"
    );
    assert_eq!(
        sim.entities().health(tank).unwrap().current(),
        after,
        "the fixture stops before the next repair"
    );
    OrdinaryWeldingScene {
        sim,
        ifv,
        target: tank,
        system: first_system,
        first_repair_health: after,
    }
}

#[cfg(test)]
#[test]
fn retail_engineer_ifv_plain_repair_click_reaches_attack_mission_and_heals() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let OrdinaryWeldingScene {
        mut sim,
        ifv,
        target: tank,
        system: first_system,
        first_repair_health: after,
    } = ordinary_welding_children(rules);
    let grid = sim.path_grid_snapshot().unwrap();
    let welding = rules.ps_type_id_by_name("WeldingSys").unwrap();
    let mut drained_after_emission = false;
    let mut retired = false;
    for _ in 0..300 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        match sim.particle_systems().get(first_system) {
            Some(system) => {
                drained_after_emission |= system.spark_spawn_frames() <= 0
                    && system.done_spawning()
                    && welding_has_children(system);
            }
            None => retired = true,
        }
        if sim.entities().health(tank).unwrap().current() > after {
            break;
        }
    }
    assert!(
        drained_after_emission,
        "the real children outlive the emission countdown"
    );
    assert!(retired, "the first system must retire through ordinary AI");
    assert!(
        sim.entities().health(tank).unwrap().current() > after,
        "the next ordinary repair must resume after actual system expiry and rearm"
    );
    assert!(sim.particle_systems().iter().any(|(&id, system)| {
        id != first_system && system.type_id() == welding && system.owner_entity() == Some(ifv)
    }));
}

#[cfg(test)]
#[test]
fn retail_far_repair_click_drives_into_range_and_heals_without_ctrl() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, ifv, _) = repair_ifv(rules);
    let far = sim.spawn_object("MTNK", OWNER, 25, 16, 64, rules).unwrap();
    sim.entities_mut_for_test()
        .health_mut_for_test(far)
        .unwrap()
        .set_for_test(100);
    let start = sim.entities().get(ifv).unwrap().position;
    let command = repair_click(&sim, rules, ifv, far);
    assert!(sim.apply_command(OWNER, &command, Some(rules)));
    let grid = sim.path_grid_snapshot().unwrap();
    for _ in 0..900 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if sim.entities().health(far).unwrap().current() > 100 {
            break;
        }
    }
    let current = sim.entities().get(ifv).unwrap().position;
    assert_ne!(
        (current.rx(), current.ry()),
        (start.rx(), start.ry()),
        "the ordered repair must approach a distant ally"
    );
    assert!(
        sim.entities().health(far).unwrap().current() > 100,
        "a normal repair click must reach its damaged target and fire"
    );
}

#[cfg(test)]
#[test]
fn retail_repair_click_preserves_native_modifier_and_target_controls() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let (mut sim, ifv, tank) = repair_ifv(rules);
        let owner = sim.entities().get(ifv).unwrap().owner();
        let hover = HoverTargetKindWithId {
            kind: HoverTargetKind::FriendlyUnit,
            stable_id: tank,
        };
        let packet: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/bunker_attack_action.json",
        ))
        .unwrap();
        for (modifier, name) in [
            (OrderModifier::Normal, "damaged_friend"),
            (OrderModifier::ForceFire, "ctrl_friend"),
            (OrderModifier::ForceMove, "alt_friend"),
            (OrderModifier::GuardArea, "ctrl_alt_friend"),
            (OrderModifier::Shift, "shift_friend"),
        ] {
            let native = packet["repair_rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["input"]["name"] == name)
                .unwrap();
            let dispatch = unit_repair_branch_orders(
                &sim,
                rules,
                &[ifv],
                &[ifv],
                &hover,
                owner,
                modifier,
                OrderMode::Move,
                false,
            );
            let native_orders: Vec<_> = native["trace"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|entry| entry["kind"] == "command_sink")
                .collect();
            // Ares 1004E5A0 (hook 0x73FDBD): Alt answers Select and Ctrl+Alt's
            // GuardArea keeps its own path, so neither repairs.
            let expected = if ares_way && matches!(name, "alt_friend" | "ctrl_alt_friend") {
                0
            } else {
                native_orders.len()
            };
            assert_eq!(dispatch.commands.len(), expected, "{name}");
            if expected != 0 {
                assert_eq!(native_orders[0]["mission"], 1);
                assert!(
                    matches!(dispatch.commands[0], Command::Attack { .. }),
                    "{name}"
                );
            }
        }
        assert_eq!(
            sim.unit_repair_action(
                ifv,
                tank,
                owner,
                crate::sim::world::HealArmKeys::default(),
                rules
            ),
            Some(UnitRepairAction::Repair)
        );
        assert_eq!(
            sim.unit_repair_action(
                ifv,
                ifv,
                owner,
                crate::sim::world::HealArmKeys::default(),
                rules
            ),
            Some(UnitRepairAction::Select)
        );
        let wrong_owner = sim.interner().get("Russians").unwrap();
        assert_eq!(
            sim.unit_repair_action(
                ifv,
                tank,
                wrong_owner,
                crate::sim::world::HealArmKeys::default(),
                rules
            ),
            None
        );
        sim.entities_mut_for_test()
            .health_mut_for_test(tank)
            .unwrap()
            .set_for_test(rules.object("MTNK").unwrap().strength);
        assert!(
            unit_repair_branch_orders(
                &sim,
                rules,
                &[ifv],
                &[ifv],
                &hover,
                owner,
                OrderModifier::Normal,
                OrderMode::Move,
                false
            )
            .commands
            .is_empty()
        );
        sim.entities_mut_for_test()
            .health_mut_for_test(tank)
            .unwrap()
            .set_for_test(100);
        let enemy = sim
            .spawn_object("MTNK", "Russians", 23, 16, 64, rules)
            .unwrap();
        sim.entities_mut_for_test()
            .health_mut_for_test(enemy)
            .unwrap()
            .set_for_test(100);
        assert_eq!(
            sim.unit_repair_action(
                ifv,
                enemy,
                owner,
                crate::sim::world::HealArmKeys::default(),
                rules
            ),
            Some(UnitRepairAction::Move)
        );
        let enemy_hover = HoverTargetKindWithId {
            kind: HoverTargetKind::EnemyUnit,
            stable_id: enemy,
        };
        let move_dispatch = unit_repair_branch_orders(
            &sim,
            rules,
            &[ifv],
            &[ifv],
            &enemy_hover,
            owner,
            OrderModifier::Normal,
            OrderMode::Move,
            false,
        );
        assert_eq!(move_dispatch.commands.len(), 1);
        assert!(
            matches!(move_dispatch.commands[0], Command::Move { entity_id, .. } if entity_id == ifv)
        );
        sim.house_alliances_mut_for_test()
            .entry(OWNER.to_ascii_uppercase())
            .or_default()
            .insert("RUSSIANS".to_string());
        assert_eq!(
            sim.unit_repair_action(
                ifv,
                enemy,
                owner,
                crate::sim::world::HealArmKeys::default(),
                rules
            ),
            Some(UnitRepairAction::Repair),
            "the actor's one-way alliance is the native query"
        );
        let empty = sim.spawn_object("FV", OWNER, 20, 20, 64, rules).unwrap();
        assert_eq!(
            sim.unit_repair_action(
                empty,
                tank,
                owner,
                crate::sim::world::HealArmKeys::default(),
                rules
            ),
            None
        );
        let (sim, gi_ifv, tank) = boarded_ifv(rules, "E1");
        assert_eq!(
            sim.unit_repair_action(
                gi_ifv,
                tank,
                sim.entities().get(gi_ifv).unwrap().owner(),
                crate::sim::world::HealArmKeys::default(),
                rules
            ),
            None,
            "a different passenger must not inherit Engineer repair admission"
        );
    }
}

#[cfg(test)]
#[test]
fn issued_repair_attack_is_not_readmitted_when_health_or_cargo_changes() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, ifv, tank) = repair_ifv(rules);
    let command = repair_click(&sim, rules, ifv, tank);
    sim.entities_mut_for_test()
        .health_mut_for_test(tank)
        .unwrap()
        .set_for_test(rules.object("MTNK").unwrap().strength);
    assert!(sim.apply_command(OWNER, &command, Some(rules)));
    assert_eq!(
        sim.entities().attack_target_of(ifv),
        Some(TargetKind::Entity(tank)),
        "the event still commits its original target"
    );
    let (mut sim, ifv, tank) = repair_ifv(rules);
    let command = repair_click(&sim, rules, ifv, tank);
    use crate::sim::passenger::{DepartureRoute, depart_cargo_head_at_for_test};
    depart_cargo_head_at_for_test(&mut sim, rules, ifv, DepartureRoute::Vehicle, 16, 15, 0)
        .unwrap();
    assert_eq!(sim.entities().get(ifv).unwrap().current_weapon_number(), 0);
    assert!(sim.apply_command(OWNER, &command, Some(rules)));
    assert_eq!(
        sim.entities().attack_target_of(ifv),
        Some(TargetKind::Entity(tank)),
        "cargo changes do not replace the issued event"
    );
}

#[cfg(test)]
fn check_repair_input(sim: &Simulation, rules: &RuleSet, ifv: u64, target: u64, repair: bool) {
    use crate::render::locomotor_visual::{HighTerrainLift, screen_position};
    let prior = sim.state_hash();
    let (x, y) = screen_position(sim.entities().get(target).unwrap(), HighTerrainLift::Native);
    let hover =
        crate::app::input::entity_pick::hover_target_at_point(sim, x, y, OWNER, false).unwrap();
    assert_eq!(hover.stable_id, target);
    let feedback = capability_cursor_for_hover(
        sim,
        &[ifv],
        Some(ifv),
        &hover,
        Some(rules),
        None,
        OrderModifier::Normal,
        false,
        false,
        &mut Default::default(),
    );
    let cursor = if repair {
        CursorId::Repair
    } else {
        CursorId::Select
    };
    assert_eq!(cursor_id_for_feedback(feedback), Some(cursor));
    let dispatch = unit_repair_branch_orders(
        sim,
        rules,
        &[ifv],
        &[ifv],
        &hover,
        sim.entities().get(ifv).unwrap().owner(),
        OrderModifier::Normal,
        OrderMode::Move,
        false,
    );
    assert_eq!(dispatch.consumed, repair);
    assert_eq!(dispatch.commands.len(), usize::from(repair));
    assert_eq!(sim.state_hash(), prior);
}

#[cfg(test)]
#[test]
fn repair_input_checks_depth_relative_to_ground_or_deck_only_in_stock_mode() {
    for ares in [false, true] {
        let _mode = crate::rules::ares_switch::read_ares_way(ares);
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let (mut sim, ifv, tank) = repair_ifv(rules);
        let sent = repair_click(&sim, rules, ifv, tank);
        for on_deck in [false, true] {
            sim.entities_mut_for_test()
                .status_mut_for_test(tank)
                .unwrap()
                .set_on_bridge_for_test(on_deck);
            let surface = if on_deck { 416 } else { 0 };
            for height in [-19, -21, -20] {
                sim.entities_mut_for_test()
                    .get_mut(tank)
                    .unwrap()
                    .position
                    .set_exact_z_leptons_for_test(Some(surface + height));
                check_repair_input(&sim, rules, ifv, tank, ares || height == -19);
            }
        }
        // An order already on the wire keeps the target chosen at click time.
        assert!(sim.apply_command(OWNER, &sent, Some(rules)));
        assert_eq!(
            sim.entities().attack_target_of(ifv),
            Some(TargetKind::Entity(tank))
        );
    }
}

#[cfg(test)]
#[test]
fn a_sinking_destroyer_switches_from_repair_to_select_at_minus_twenty() {
    crate::test_fixture::on_game_stack(|| {
        let _stock = crate::rules::ares_switch::read_ares_way(false);
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let (mut sim, ifv, _) = repair_ifv(rules);
        crate::sim::arena_fixture::flood(
            &mut sim,
            rules,
            32,
            (20..31).flat_map(|x| (1..31).map(move |y| (x, y))),
        );
        let ship = sim.spawn_object("DEST", OWNER, 23, 16, 0, rules).unwrap();
        let ap = sim.intern("AP");
        crate::sim::combat::world_receiver::apply_area_damage(
            &mut sim,
            rules,
            Some(rules.overlay_registry()),
            crate::sim::projectile::ProjectileCoord::new(23 * 256 + 128, 16 * 256 + 128, 0),
            100_000,
            rules.warhead("AP").unwrap(),
            false,
            (crate::sim::combat::RAD_NO_ATTACKER, None, ap),
            &mut crate::sim::world::FrameEffects::default(),
        );
        let grid = sim.path_grid_snapshot().unwrap();
        for step in 0..=4 {
            let (body, core) = sim.entities().get_with_core(ship).unwrap();
            assert!(sim.entities().sinking_is_active(ship));
            assert_eq!(core.health().current(), 1);
            let height = crate::sim::movement::air_movement::current_fly_height(
                body,
                core.status().on_bridge(),
                sim.resolved_terrain(),
            );
            assert_eq!(height, -5 * step);
            check_repair_input(&sim, rules, ifv, ship, step < 4);
            sim.advance_tick(
                &[],
                Some(rules),
                Some(&grid),
                Some(rules.overlay_registry()),
                33,
            );
        }
    });
}
