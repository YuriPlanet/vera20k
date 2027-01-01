//! Team-script tests moved from `sim/world/unit_repair_seek_tests.rs`.

use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::rival_arena_with_size;
use crate::sim::combat::TargetKind;
use crate::sim::mission::MissionId;
use crate::sim::mission::MissionType;
use crate::sim::pathfinding::PathGrid;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::encode_megamission_record;
use crate::sim::world::sim_construction::intern_rule_type_ids;

const ARENA: u16 = 48;

/// The retail-rules rival arena (`Russians` a computer house, `Americans`
/// human) at frame 160, a multiple of 16, with its path grid.
fn scene() -> Option<(Simulation, RuleSet, PathGrid)> {
    let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
    let mut sim = rival_arena_with_size(&rules, 0x0073_671F, ARENA);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let americans = sim.interner().get("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(americans);
    sim.session_mut_for_test().set_binary_frame_for_test(160);
    let grid = sim
        .path_grid_snapshot()
        .map(|grid| (*grid).clone())
        .unwrap();
    Some((sim, rules, grid))
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, x: u16, y: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, x, y, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns at ({x}, {y})"))
}

/// A stock HARV naturally misses every ore overlay, receives an explicit
/// Repair order and establishes the depot contact while still human-owned.
/// The next caller can exercise `BuildingClass::MissionRepairAndProduce`'s
/// current-owner gate without manufacturing the native useless latch.
fn useless_harvester_contact() -> Option<(Simulation, RuleSet, PathGrid, u64, u64, u64)> {
    let Some((mut sim, rules, grid)) = scene() else {
        return None;
    };
    let americans = sim.interner().get("Americans").unwrap();
    let russians = sim.interner().get("Russians").unwrap();
    sim.houses_mut_for_test()
        .get_mut(&russians)
        .unwrap()
        .set_multiplay_passive_for_test(true);
    sim.houses_mut_for_test()
        .get_mut(&russians)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(10_000);
    sim.houses_mut_for_test()
        .get_mut(&americans)
        .unwrap()
        .economy_mut()
        .set_credits_for_test(10_000);
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(48, 48));
    let targeter = spawn(&mut sim, &rules, "GAPOWR", "Americans", 40, 40);
    spawn(&mut sim, &rules, "NAPOWR", "Russians", 43, 43);
    spawn(&mut sim, &rules, "GAREFN", "Americans", 10, 10);
    let depot = spawn(&mut sim, &rules, "GADEPT", "Americans", 24, 20);
    let harvester = spawn(&mut sim, &rules, "HARV", "Americans", 13, 11);
    let now = sim.session().binary_frame();
    let _ = sim.substrate_mut_for_test().mission_assign_exact(
        harvester,
        MissionId::from_known(MissionType::Harvest),
        now,
    );
    let registry = crate::sim::test_hooks::overlay_registry_with_land_for_test();
    for _ in 0..500 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), Some(registry), 33);
    }
    let _ = sim.entities().get(harvester)?;
    assert!(
        sim.entities().useless(harvester),
        "a real no-ore Harvest miss writes Techno+3D0"
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "useless-harvester-sale", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&saved)
        .expect("production save preserves the common Techno useless latch")
        .sim;
    let _ = restored.entities().get(harvester)?;
    assert!(
        restored.entities().useless(harvester),
        "the serialized Techno+3D0 latch remains set after save/load"
    );
    // Continue the end-to-end service path on the original simulation; this
    // loaded copy is inspected only for serialization of the new field.
    let ap = sim.interner_mut_for_test().intern("AP");
    let harvester_strength = rules.object("HARV")?.strength;
    sim.commit_direct_damage_receiver(
        &rules,
        None,
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            harvester,
            harvester_strength / 4,
            0,
            0,
            None,
            ap,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
        &mut FrameEffects::default(),
    );
    assert!(
        !sim.entities()
            .health(harvester)?
            .is_full(harvester_strength),
        "the contacted HARV satisfies MissionRepairAndProduce's native damaged gate"
    );
    let command = crate::sim::command::Command::clicked_mission(
        harvester,
        MissionType::Repair,
        TargetKind::Entity(depot),
    );
    let record = encode_megamission_record(
        sim.entities(),
        sim.session(),
        sim.houses(),
        americans,
        &command,
    )
    .unwrap();
    let directed = sim
        .decode_native_command_record(&record, sim.session().tick())
        .expect("Repair event decodes with its depot destination");
    sim.advance_tick(&[directed], Some(&rules), Some(&grid), Some(registry), 33);
    assert_eq!(
        sim.entities().get(harvester)?.seldom.radio_contacts.slot(0),
        Some(depot),
        "explicit Repair HELLO establishes the native sale contact"
    );
    assert_eq!(
        sim.entities().get(depot)?.seldom.radio_contacts.slot(0),
        Some(harvester),
        "the depot owns the reciprocal contact"
    );
    assert_eq!(
        sim.entities().get(harvester)?.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::object(depot)),
        "the native Repair event installs its depot destination"
    );
    // Do not change ownership while the Unit is still travelling. The
    // building must receive DockNow and enter its real Repair state first;
    // otherwise ChangeOwner sends the Unit to Guard and no RepairTick can
    // reach the native sale gate.
    let mut repair_service_ready = false;
    for _ in 0..800 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), Some(registry), 33);
        if sim.entities().mission(depot).is_some_and(|mission| {
            mission.current().known() == Some(MissionType::Repair) && mission.handler_state() == 1
        }) {
            repair_service_ready = true;
            break;
        }
    }
    assert!(
        repair_service_ready,
        "a real HELLO/Enter/DockNow path reaches the depot's Repair state 1"
    );
    assert!(
        sim.entities().health(harvester)?.current() < harvester_strength,
        "the dock is ready before the first RepairTick heals the damaged HARV"
    );
    Some((sim, rules, grid, harvester, depot, targeter))
}

/// A no-ore HARV contact sold by a repair depot is refunded to its current AI
/// owner exactly once, then follows the shared Stun/Limbo/UnInit cleanup.
#[test]
#[ignore = "slow; CI runs it"]
fn a_useless_harvester_contact_is_sold_to_its_current_ai_owner() {
    let Some((mut sim, rules, grid, harvester, depot, targeter)) = useless_harvester_contact()
    else {
        return;
    };
    crate::sim::team_script_vm::attach(&mut sim);
    let americans = sim.interner().get("Americans").unwrap();
    let russians = sim.interner().get("Russians").unwrap();
    let old_owner_credits = sim.houses()[&americans].economy().credits();
    sim.change_owner_with_rules(
        harvester,
        russians,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    let _ = crate::sim::team_script_vm::join_team_for_test(&mut sim, &[harvester], false, false);
    assert!(
        sim.assign_target_represented(
            targeter,
            Some(TargetKind::Entity(harvester)),
            &rules,
            &mut FrameEffects::default(),
        )
        .is_ok()
    );
    assert_eq!(
        sim.entities()
            .get(harvester)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        Some(depot),
        "ChangeOwner retains the explicit Repair contact"
    );
    let expected_refund = crate::sim::production::techno_refund(
        sim.entities(),
        sim.interner(),
        sim.session(),
        sim.houses(),
        &rules,
        harvester,
    )
    .unwrap();
    let repair_cost =
        crate::sim::production::repair_step_cost(&rules, rules.object("HARV").unwrap());
    let credits_before = sim.houses()[&russians].economy().credits();

    for _ in 0..8 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if !sim.entities().is_object_alive(harvester) {
            break;
        }
    }
    let stop_state = sim
        .entities()
        .get_with_hot(depot)
        .map(|(building, building_hot)| {
            format!(
                "depot current={:?} queued={:?} effective={:?} state={} contact={:?}",
                building_hot.mission().current().known(),
                building_hot.mission().queued().known(),
                building_hot.mission().effective().known(),
                building_hot.mission().handler_state(),
                building.seldom.radio_contacts.slot(0),
            )
        });
    let useless = sim.entities().useless(harvester);
    let unit_state = sim
        .entities()
        .get_with_hot(harvester)
        .map(|(unit, unit_hot)| {
            format!(
                "owner={:?} useless={} health={} current={:?} queued={:?} nav={:?} contact={:?}",
                unit.owner(),
                useless,
                unit_hot.health().current(),
                unit_hot.mission().current().known(),
                unit_hot.mission().queued().known(),
                unit.navigation.nav_com(),
                unit.seldom.radio_contacts.slot(0),
            )
        });
    assert!(
        !sim.entities().is_object_alive(harvester),
        "native sale gate should consume the first accepted RepairTick; {stop_state:?} {unit_state:?}"
    );
    assert_eq!(
        sim.houses()[&russians].economy().credits(),
        credits_before - repair_cost + expected_refund,
        "RepairTick bills once, then Techno GetRefund and House Add_Credits pay the current owner once"
    );
    assert_eq!(
        sim.houses()[&americans].economy().credits(),
        old_owner_credits,
        "the former owner is not paid"
    );
    assert_eq!(
        sim.entities()
            .get(depot)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        None,
        "Limbo broadcasts BREAK before UnInit"
    );
    let (depot_state, depot_hot) = sim.entities().get_with_hot(depot).unwrap();
    assert_eq!(
        depot_hot.mission().handler_state(),
        0,
        "MissionRepairAndProduce resets the native +0xBC service state after On_Sold"
    );
    assert_eq!(
        depot_state.building_ready_latch(),
        1,
        "MissionRepairAndProduce sets the native +0x6DD ready latch after On_Sold"
    );
    assert_eq!(
        sim.entities().attack_target_of(targeter),
        None,
        "Techno Stun Detach_All expires external targeters"
    );
    assert!(
        sim.team_script_vm()
            .vm()
            .teams_in_order()
            .all(|team| !team.members().any(|member| member == harvester)),
        "Foot UnInit removes the sold object from its team"
    );
    // Native 0x0044C819 returns Repair Rate; the no-contact visit is timer-gated.
    let next_visit_delay = sim
        .entities()
        .mission(depot)
        .unwrap()
        .dispatch_timer()
        .remaining_if_pending(sim.session().binary_frame())
        .unwrap_or(0)
        .max(0) as u32;
    for _ in 0..=next_visit_delay {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if sim
            .entities()
            .mission(depot)
            .is_some_and(|mission| mission.current().known() == Some(MissionType::Guard))
        {
            break;
        }
    }
    assert_eq!(
        sim.entities().mission(depot).unwrap().current().known(),
        Some(MissionType::Guard),
        "the ready, state-zero repair depot promotes to Guard on its next no-contact visit"
    );
}
