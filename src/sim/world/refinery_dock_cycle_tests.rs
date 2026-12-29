//! War Miner refinery visits through the production frame (`advance_tick`):
//! Harvest's return states, Mission_Enter's docking handshake and pad drive,
//! the hull turn, Mission_Unload's dumps and the departure, on the oracle
//! replay's scene (a single-dock refinery at NW (6, 9), pad (9, 10)).

use super::refinery_dock_oracle_tests::{Scene, scene, scene_with};
use crate::rules::ruleset::RuleSet;
use crate::sim::miner::{CargoBale, MinerState, ResourceType};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::command_schedule::take_due_commands;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_frame_upkeep::install_fixture_path_grid;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::world_orders::unit_building_click_action;

/// One miner's observable state after a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    cell: (u16, u16),
    mission: MissionId,
    contact: Option<u64>,
    tethered: bool,
    unloading: bool,
    facing: u16,
    ore: usize,
}

fn sample(s: &Scene, id: u64) -> Sample {
    let (miner, miner_hot) = s.sim.substrate.entities.get_with_hot(id).unwrap();
    let state = s.sim.miner_of(miner).unwrap();
    Sample {
        cell: (miner.position.rx(), miner.position.ry()),
        mission: miner_hot.mission().current(),
        contact: miner.seldom.radio_contacts.slot(0),
        tethered: miner.seldom.tether.partner().is_some(),
        unloading: state.unload_active(),
        facing: s
            .sim
            .substrate
            .entities
            .body_facing_current(id, s.sim.session.binary_frame())
            .unwrap(),
        ore: state
            .cargo()
            .iter()
            .filter(|b| b.resource_type == ResourceType::Ore)
            .count(),
    }
}

/// Run frames until the miner's unload latch is up (the Unload first pass).
fn run_until_unloading(s: &mut Scene) {
    for _ in 0..1500 {
        frame(s);
        if sample(s, s.miner).unloading {
            return;
        }
    }
    panic!("the miner never started unloading");
}

fn credits(s: &Scene) -> i32 {
    let owner = s.sim.interner.get("Americans").unwrap();
    s.sim.houses[&owner].economy().credits()
}

/// Advance one production frame; returns the owner's credits after it.
fn frame(s: &mut Scene) -> i32 {
    frame_with_effects(s, &[], &mut crate::sim::world::FrameEffects::default())
}

/// Same fixture frame as `advance_tick`, with caller-owned frame effects.
fn frame_with_effects(
    s: &mut Scene,
    commands: &[crate::sim::command::CommandEnvelope],
    effects: &mut crate::sim::world::FrameEffects<'_>,
) -> i32 {
    let overlay = crate::sim::tiberium::test_support::overlay_registry();
    let grid = path_grid_snapshot(&s.sim.map.path_grid);
    install_fixture_path_grid(&mut s.sim.map.path_grid, grid.as_deref());
    s.sim
        .advance_master_frame(
            commands,
            &s.rules,
            Some(overlay),
            67,
            crate::sim::world::TickLane::Ordinary,
            false,
            effects,
        )
        .expect("fixture frame must complete")
        .into_tick();
    credits(s)
}

/// Run the headless fixture frame with the owner's retained sidebar visits.
fn frame_with_production_strip(s: &mut Scene, owner: crate::sim::intern::InternedId) -> i32 {
    let previous_house = s.sim.session.current_house();
    s.sim.session.set_current_house_for_test(Some(owner));
    let due = take_due_commands(&s.sim.session, &mut s.sim.pending_commands);
    let visits = s.sim.production.factories().strip_visits_for_test(owner);
    let mut effects = crate::sim::world::FrameEffects::default().with_production_strip(&visits);
    let balance = frame_with_effects(s, &due, &mut effects);
    s.sim.session.set_current_house_for_test(previous_house);
    balance
}

/// A second full War Miner in Mission_Harvest's FINDING_HOME state.
fn spawn_returning_miner(s: &mut Scene, cell: (u16, u16)) -> u64 {
    let id = s
        .sim
        .spawn_object("HARV", "Americans", cell.0, cell.1, 0, &s.rules)
        .expect("second miner");
    let now = s.sim.session.binary_frame();
    s.sim
        .substrate
        .mission_assign_exact(id, MissionId::from_known(MissionType::Harvest), now)
        .unwrap();
    s.sim
        .substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
        .set_handler_state(MinerState::ReturnToRefinery.cursor());
    s.sim.substrate.update_miner(id, |record| {
        record.set_cargo_for_test(vec![
            CargoBale {
                tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
                resource_type: ResourceType::Ore,
                value: 25,
            };
            40
        ]);
    });
    id
}

fn returning_input() -> serde_json::Value {
    serde_json::json!({
        "name": "cycle",
        "linked": false,
        "mission": "harvest",
        "status": 2,
        "miner_cell": [14, 12],
        "storage": [40.0, 0.0],
    })
}

fn returning_scene() -> Scene {
    scene(&returning_input())
}

/// Original43C366/4DEF0C call Radio65ADF0 against actual slots, not the
/// type's capacity. The single critic's original supplied-state probe has
/// NumberOfDocks1 and [OTHER,NULL], and returns1. Additional retained slot
/// controls live in tools/spatial_oracle/refinery_dock.json.
#[test]
fn admission_owner_uses_actual_sparse_contact_slots() {
    let mut s = returning_scene();
    let refinery = s.sim.substrate.entities.get_mut(s.refinery).unwrap();
    *refinery.seldom.radio_contacts = crate::sim::radio::Contacts::with_capacity(2);
    refinery.seldom.radio_contacts.insert(99).unwrap();
    let before_rng = s.sim.scenario_rng.logical_state();
    assert_eq!(
        crate::sim::radio::transmit(
            &mut s.sim,
            s.miner,
            s.refinery,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::default(),
            &s.rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        crate::sim::radio::RadioResponse::Roger,
        "CAN_LOAD must share the actual-slot Radio owner"
    );
    assert_eq!(
        crate::sim::miner::miner_system::find_docking_bay(
            s.sim.playfield_bounds(),
            s.sim.playfield_size_height(),
            &mut s.sim.substrate,
            &s.sim.interner,
            &s.sim.production,
            &s.sim.terrain_objects,
            &s.sim.session,
            &s.sim.house_alliances,
            &mut s.sim.lifecycle_test_events,
            &s.sim.houses,
            s.sim.map.zone_grid.as_ref(),
            s.sim.map.resolved_terrain.as_ref(),
            &s.sim.ares_tunnels,
            &s.rules,
            s.miner,
            &s.rules.object("HARV").unwrap().dock,
            false,
            false
        ),
        Some(s.refinery),
        "the narrow scan must share the same actual-slot predicate"
    );
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert_eq!(refinery.seldom.radio_contacts.slot(0), Some(99));
    assert_eq!(refinery.seldom.radio_contacts.slot(1), None);
    assert_eq!(s.sim.scenario_rng.logical_state(), before_rng);
}

/// Join Unit73E4A9 -> House4F9610 with the later Factory4C9B20 sweep.
/// The full cargo/return state is an explicit prior, not a harvest-origin
/// proof. Payout deltas come from the consumed native money control; cadence
/// and charging also have their own native comparisons in production/factory.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_ore_deposit_funds_the_retained_cash_stalled_build() {
    use crate::sim::production::{BuildQueueState, ProductionCategory, enqueue_by_type};

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let native = crate::test_fixture::json("tools/house_money_oracle.json")["add_tiberium_credits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "a deposit")
        .unwrap();
    let payout = (native["expected"]["balance"].as_i64().unwrap()
        - native["balance"].as_i64().unwrap()) as i32;
    let score =
        (native["expected"]["score"].as_i64().unwrap() - native["score"].as_i64().unwrap()) as i32;
    assert_eq!(native["bales"], 40);
    let ore = retail
        .rules
        .tiberium_types
        .get(retail.rules.tiberium_types.id_by_name("Riparius").unwrap())
        .unwrap();
    assert_eq!(native["value"], ore.value);

    // Vary only when the player queues. No timer, Factory stage, held identity
    // or cash-stall flag is injected. Cover both due and not-due deposits.
    let mut phases = [false; 2];
    for queue_delay in 0..4 {
        let mut input = returning_input();
        input["balance"] = 50.into();
        input["unlimbo_at_cell"] = true.into();
        let mut s = scene_with(&input, retail.rules.clone(), &ini);
        let owner = s.sim.interner.get("Americans").unwrap();
        s.sim
            .houses
            .get_mut(&owner)
            .unwrap()
            .set_country_for_test(Some(owner));
        for (name, x, y) in [("GACNST", 20, 12), ("GAPILE", 20, 6), ("GAPOWR", 20, 3)] {
            s.sim
                .spawn_object(name, "Americans", x, y, 0, &s.rules)
                .unwrap();
        }
        for _ in 0..queue_delay {
            frame(&mut s);
        }
        for _ in 0..2 {
            assert!(
                enqueue_by_type(
                    &mut s.sim,
                    &s.rules,
                    "Americans",
                    "E1",
                    &mut Default::default(),
                    false,
                )
                .is_ok()
            );
        }
        let factory = |s: &Scene| {
            s.sim
                .production
                .factories()
                .iter_insertion_ordered()
                .into_iter()
                .find(|f| f.owner() == owner && f.category() == ProductionCategory::Infantry)
                .unwrap()
                .clone()
        };
        let first = factory(&s);
        let head = first.object().unwrap().entity_id.unwrap();
        let mut stalled = false;
        let mut deposited = false;
        for _ in 0..1500 {
            let before = factory(&s);
            let now = s.sim.session.binary_frame();
            let spent_before = s.sim.houses[&owner].economy().spent_credits();
            let cash_before = credits(&s);
            let cargo_before = sample(&s, s.miner).ore;
            frame(&mut s);
            let after = factory(&s);
            let spent = s.sim.houses[&owner].economy().spent_credits() - spent_before;
            if sample(&s, s.miner).ore < cargo_before {
                assert!(stalled, "the paid head stalled before the unload");
                assert_eq!(cargo_before, 40);
                assert_eq!(credits(&s), cash_before + payout - spent);
                // Ares' DepositTiberium (10044230, hook 0x73E4A2) adds no
                // score.
                if !s.rules.ares() {
                    assert_eq!(s.sim.houses[&owner].economy().score(), score);
                }
                assert_eq!(after.object(), before.object());
                assert_eq!(after.queue(), first.queue());
                assert_eq!(after.insertion_seq(), first.insertion_seq());
                assert_eq!(after.balance(), before.balance() - spent);
                let due = before.step_timer().expired(now as i32);
                phases[usize::from(due)] = true;
                assert_eq!(after.progress(), before.progress() + u16::from(due));
                assert_eq!(
                    spent > 0,
                    due,
                    "income is available to this frame's due sweep"
                );
                if !due {
                    assert_eq!(after.step_timer(), before.step_timer());
                }
                deposited = true;
                break;
            }
            if after.on_hold() {
                stalled = true;
                assert!(after.progress() > 0, "some of the paid head was funded");
                let view = s
                    .sim
                    .production
                    .factories()
                    .view(owner, ProductionCategory::Infantry)
                    .unwrap();
                assert!(view.is_running());
                assert!(!after.suspended());
                assert_eq!(after.object(), first.object());
                assert_eq!(after.queue(), first.queue());
                assert_eq!(spent, 0, "failed due visits cannot debit cash");
                assert_eq!(after.progress(), before.progress());
                assert_eq!(after.balance(), before.balance());
                assert_eq!(view.cameo_state(), BuildQueueState::Building);
            }
        }
        assert!(deposited);
        // No Resume or replacement enqueue: the same paid head leaves, then
        // the queued successor is constructed and delivered through ExitObject.
        for _ in 0..1500 {
            frame_with_production_strip(&mut s, owner);
            if s.sim
                .production
                .factories()
                .view(owner, ProductionCategory::Infantry)
                .is_some_and(|f| f.object.is_none() && f.queue.is_empty())
            {
                break;
            }
        }
        let products: Vec<_> = s
            .sim
            .substrate
            .entities
            .values_with_status()
            .filter(|(e, status)| {
                s.sim.interner.resolve(e.type_ref()) == "E1" && !status.in_limbo()
            })
            .map(|(e, _)| e)
            .collect();
        assert_eq!(products.len(), 2);
        assert!(products.iter().any(|e| e.stable_id() == head));
        let spent = 2 * s.rules.object("E1").unwrap().cost;
        assert_eq!(s.sim.houses[&owner].economy().spent_credits(), spent);
        assert_eq!(credits(&s), 50 + payout - spent);
        // Ares' DepositTiberium (10044230, hook 0x73E4A2) adds no score.
        if !s.rules.ares() {
            assert_eq!(s.sim.houses[&owner].economy().score(), score);
        }
        assert!(!sample(&s, s.miner).tethered);
    }
    assert_eq!(phases, [true, true]);
}

/// A refinery's single dock held by one miner refuses a second miner's
/// CAN_LOAD, so the click's What_Action leaves Select (`0x0074017E`) and no
/// order goes out; the docked miner's own slot still admits it.
#[test]
fn a_busy_refinery_leaves_a_second_miners_click_on_select() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let second = spawn_returning_miner(&mut s, (15, 15));
    // What_Action admits only a human player's Unit (House `0x0050B6F0`).
    s.sim
        .session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    s.sim
        .session
        .set_current_house_for_test(Some(s.sim.substrate.entities.get(s.miner).unwrap().owner()));
    assert_eq!(
        unit_building_click_action(
            &s.sim.substrate.occupancy,
            &s.sim.substrate.entities,
            &s.sim.interner,
            &s.sim.session,
            &s.sim.house_alliances,
            &s.sim.houses,
            &s.sim.ares_tunnels,
            second,
            s.refinery,
            &s.rules
        ),
        None
    );
    assert_eq!(
        unit_building_click_action(
            &s.sim.substrate.occupancy,
            &s.sim.substrate.entities,
            &s.sim.interner,
            &s.sim.session,
            &s.sim.house_alliances,
            &s.sim.houses,
            &s.sim.ares_tunnels,
            s.miner,
            s.refinery,
            &s.rules
        ),
        Some(crate::sim::world::EntryClickAction::Enter)
    );
}

/// The Unit setter's Dock arm (`0x00742E47..0x0074312A`) for a guarding miner
/// sent to a free refinery of its `Dock=` list: the refinery takes its HELLO
/// (`0x00742EF7`), so it queues Enter (`0x00742F37`) and the destination
/// becomes NULL.
#[test]
fn a_guarding_miner_sent_to_a_free_refinery_queues_enter_without_a_destination() {
    let mut s = returning_scene();
    let now = s.sim.session.binary_frame();
    s.sim
        .substrate
        .mission_assign_exact(s.miner, MissionId::from_known(MissionType::Guard), now)
        .unwrap();
    s.sim.set_unit_destination(
        s.miner,
        crate::sim::components::NavTargetRef::Object { id: s.refinery },
        &s.rules,
        true,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let (miner, miner_hot) = s.sim.substrate.entities.get_with_hot(s.miner).unwrap();
    assert_eq!(miner.seldom.radio_contacts.slot(0), Some(s.refinery));
    assert_eq!(
        miner_hot.mission().queued().known(),
        Some(MissionType::Enter)
    );
    assert_eq!(miner.navigation.nav_com(), None);
}

/// Selling the refinery under an unloading miner: the sale's stage-0 visit,
/// the frame after the order's, broadcasts RUN_AWAY (`0x0044AB5A`), which
/// drops the latch and hands the miner to Harvest (`0x00737A98`) with its
/// cargo and its contact; the next visit's OVER_OUT (stage 1) releases it
/// from the pad.
#[test]
fn selling_the_refinery_mid_unload_hands_the_miner_to_harvest() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let refinery = s.refinery;
    let type_id = s
        .sim
        .interner
        .resolve(s.sim.substrate.entities.get(refinery).unwrap().type_ref())
        .to_string();
    s.rules.set_buildup_control_for_test(&type_id, [0, 25, 2]);
    let sale_order = crate::sim::command::CommandEnvelope::new(
        s.sim.substrate.entities.get(refinery).unwrap().owner(),
        s.sim.session.tick() + 1,
        crate::sim::command::Command::SellBuilding {
            entity_id: refinery,
        },
    );
    // The order stands for this frame's event (`EventClass::Execute`); the
    // frame's own Selling mission does not visit yet.
    let overlay = crate::sim::tiberium::test_support::overlay_registry();
    let grid = path_grid_snapshot(&s.sim.map.path_grid);
    let tick = s.sim.advance_tick(
        &[sale_order],
        Some(&s.rules),
        grid.as_deref(),
        Some(overlay),
        67,
    );
    assert_eq!(tick.executed_commands, 1);
    assert!(
        sample(&s, s.miner).unloading,
        "the order's frame changes nothing"
    );
    frame(&mut s);
    let after = sample(&s, s.miner);
    assert!(!after.unloading, "RUN_AWAY dropped the latch");
    assert!(after.tethered);
    assert_eq!(after.contact, Some(refinery), "RUN_AWAY keeps the contact");
    assert_eq!(after.ore, 40, "nothing was dumped");
    assert_eq!(
        after.mission,
        MissionId::from_known(MissionType::Harvest),
        "Harvest queued and commenced"
    );
    assert_eq!(
        s.sim
            .substrate
            .entities
            .get(s.miner)
            .unwrap()
            .seldom
            .display_type_override
            .image(),
        None
    );
    frame(&mut s);
    let after = sample(&s, s.miner);
    assert!(!after.tethered, "OVER_OUT released the miner");
    assert_eq!(after.contact, None);
    assert_eq!(after.ore, 40);
}

/// The ore cell the orders below click, away from both refineries.
const CLICKED_ORE: (u16, u16) = (15, 14);

fn click_order(s: &Scene, mission: MissionType) -> crate::sim::command::Command {
    let cell = crate::sim::combat::TargetKind::Cell(CLICKED_ORE.0, CLICKED_ORE.1);
    crate::sim::command::Command::clicked_mission(s.miner, mission, cell)
}

/// `mission` ordered on the ore cell in the frame after the unload's first
/// pass. The samples from the order's frame on, until the miner leaves the pad.
fn ordered_as_the_unload_starts(mission: MissionType) -> Vec<Sample> {
    let mut s = returning_scene();
    crate::sim::tiberium::test_support::place_tiberium_on_map(
        &mut s.sim,
        CLICKED_ORE,
        ResourceType::Ore,
        11,
    );
    run_until_unloading(&mut s);
    let pad = sample(&s, s.miner).cell;
    let owner = s.sim.substrate.entities.get(s.miner).unwrap().owner();
    let order = crate::sim::command::CommandEnvelope::new(
        owner,
        s.sim.session.tick() + 1,
        click_order(&s, mission),
    );
    frame_with_effects(
        &mut s,
        &[order],
        &mut crate::sim::world::FrameEffects::default(),
    );
    let mut samples = vec![sample(&s, s.miner)];
    while samples.last().unwrap().cell == pad {
        assert!(samples.len() < 200, "the ordered miner must leave");
        assert_eq!(frame(&mut s), 0, "nothing is paid");
        samples.push(sample(&s, s.miner));
    }
    samples
}

/// Clicking ore as the unload starts: like a Move order, it waits out the
/// delay Mission_Unload's first pass returned (`[Unload] Rate=.016`, 14 to 16
/// frames), as the unload latch refuses Ready (`0x007442AB`). The next
/// dispatch finds the contact gone, drops the latch and commences the order
/// (`0x0073DEEB..0x0073DF43`). The load stays aboard.
#[test]
fn an_ore_click_as_the_unload_starts_waits_like_a_move() {
    let harvest = ordered_as_the_unload_starts(MissionType::Harvest);
    let waited = harvest.iter().take_while(|x| x.unloading).count();
    assert!((13..=15).contains(&waited), "waited {waited} frames");
    for x in &harvest[..waited] {
        assert_eq!(x.mission, MissionId::from_known(MissionType::Unload));
        assert_eq!(x.contact, None, "the order broke the contact at once");
    }
    for x in &harvest[waited..] {
        assert_eq!(x.mission, MissionId::from_known(MissionType::Harvest));
    }
    assert!(harvest.iter().all(|x| x.ore == 40), "nothing is dumped");

    let moved = ordered_as_the_unload_starts(MissionType::Move);
    assert_eq!(moved.iter().take_while(|x| x.unloading).count(), waited);
    assert_eq!(moved.len(), harvest.len(), "both leave the pad together");
}

/// The order itself: MEGAMISSION (`0x004C72E8..0x004C73B9`) breaks the contact
/// and queues Harvest, but writes neither the latch nor the unloading model.
#[test]
fn a_harvest_order_leaves_the_unload_latch_up() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let image = |s: &Scene| {
        let miner = s.sim.substrate.entities.get(s.miner).unwrap();
        miner.seldom.display_type_override.image()
    };
    let unloading_model = image(&s);
    assert!(unloading_model.is_some());
    let order = click_order(&s, MissionType::Harvest);
    assert!(s.sim.apply_command("Americans", &order, Some(&s.rules)));
    let after = sample(&s, s.miner);
    assert!(after.unloading);
    assert_eq!(image(&s), unloading_model);
    assert_eq!((after.contact, after.tethered), (None, false));
    let mission = s.sim.substrate.entities.mission(s.miner).unwrap();
    assert_eq!(mission.current().known(), Some(MissionType::Unload));
    assert_eq!(mission.queued().known(), Some(MissionType::Harvest));
}

/// A refinery captured under an unloading miner: `BuildingClass::ChangeOwner`
/// takes along only contacts at their dock coordinate
/// (`0x00448559..0x004486C8`), and a refinery's is the cell beside the pad
/// the miner stands on. So the miner keeps its owner, RUN_AWAY drops its
/// unload latch and OVER_OUT releases it.
#[test]
fn capturing_the_refinery_mid_unload_sends_the_miner_off() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let owner = s.sim.substrate.entities.get(s.miner).unwrap().owner();
    let russians = s.sim.interner.intern("Russians");
    s.sim
        .houses
        .register(crate::sim::house_state::HouseState::new(
            russians, 1, None, false, 0, 10,
        ));
    s.sim.change_owner_with_rules(
        s.refinery,
        russians,
        &s.rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert_eq!(refinery.owner(), russians);
    assert!(refinery.seldom.radio_contacts.is_empty());
    assert_eq!(refinery.seldom.tether.partner(), None);
    let after = sample(&s, s.miner);
    assert_eq!(
        s.sim.substrate.entities.get(s.miner).unwrap().owner(),
        owner
    );
    assert!(!after.unloading, "RUN_AWAY dropped the latch");
    assert!(!after.tethered, "OVER_OUT released the miner");
    assert_eq!(after.contact, None);
    assert_eq!(after.ore, 40, "nothing was dumped");
}

#[test]
fn disabling_building_radio_link_sync_owner_keeps_the_miner_at_the_refinery() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let before = sample(&s, s.miner);
    assert!(before.unloading);
    assert!(before.tethered);
    s.rules.general.phobos_building_radio_link_sync_owner = false;
    s.rules.set_phobos_for_test(true);
    let owner = s.sim.substrate.entities.get(s.miner).unwrap().owner();
    let russians = s.sim.interner.intern("Russians");
    s.sim
        .houses
        .register(crate::sim::house_state::HouseState::new(
            russians, 1, None, false, 0, 10,
        ));
    s.sim.change_owner_with_rules(
        s.refinery,
        russians,
        &s.rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        s.sim.substrate.entities.get(s.refinery).unwrap().owner(),
        russians
    );
    assert_eq!(
        s.sim.substrate.entities.get(s.miner).unwrap().owner(),
        owner,
        "the linked miner is not taken along"
    );
    let after = sample(&s, s.miner);
    assert!(after.unloading, "the ROGER contact is not sent away");
    assert!(after.tethered);
    assert_eq!(after.contact, Some(s.refinery));
    assert!(
        !s.sim
            .substrate
            .entities
            .get(s.refinery)
            .unwrap()
            .seldom
            .radio_contacts
            .is_empty(),
        "the refinery keeps its dock contact"
    );
}

#[test]
fn disabling_building_radio_link_sync_owner_by_type_keeps_the_miner_at_the_refinery() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let before = sample(&s, s.miner);
    assert!(before.unloading);
    assert!(before.tethered);
    let type_id = s
        .sim
        .interner
        .resolve(s.sim.substrate.entities.get(s.refinery).unwrap().type_ref())
        .to_string();
    s.rules
        .object_mut_for_test(&type_id)
        .expect("refinery type")
        .phobos_building_radio_link_sync_owner = Some(false);
    s.rules.set_phobos_for_test(true);
    assert!(s.rules.general.phobos_building_radio_link_sync_owner);
    let owner = s.sim.substrate.entities.get(s.miner).unwrap().owner();
    let russians = s.sim.interner.intern("Russians");
    s.sim
        .houses
        .register(crate::sim::house_state::HouseState::new(
            russians, 1, None, false, 0, 10,
        ));
    s.sim.change_owner_with_rules(
        s.refinery,
        russians,
        &s.rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        s.sim.substrate.entities.get(s.refinery).unwrap().owner(),
        russians
    );
    assert_eq!(
        s.sim.substrate.entities.get(s.miner).unwrap().owner(),
        owner,
        "a false BuildingType override disables the take-along"
    );
    let after = sample(&s, s.miner);
    assert!(after.unloading, "the ROGER contact is not sent away");
    assert!(after.tethered);
    assert_eq!(after.contact, Some(s.refinery));
}

#[test]
fn disabling_building_radio_link_sync_owner_continues_with_the_next_contact() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    s.rules.general.phobos_building_radio_link_sync_owner = false;
    s.rules.set_phobos_for_test(true);
    // The first contact answers ROGER and is skipped by the Phobos hook. A
    // moving second contact answers NEGATORY: the loop must still reach it and
    // send RUN_AWAY/OVER_OUT directly to that second contact, leaving slot 0
    // untouched.
    let second = spawn_returning_miner(&mut s, (28, 20));
    s.sim
        .substrate
        .entities
        .get_mut(second)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(30, 20)));
    frame(&mut s);
    assert!(
        crate::sim::movement::motion_query::is_moving(
            s.sim.substrate.entities.get(second).unwrap()
        )
        .unwrap_or(false),
        "the second contact must answer NEGATORY"
    );
    let refinery = s.sim.substrate.entities.get_mut(s.refinery).unwrap();
    *refinery.seldom.radio_contacts = crate::sim::radio::Contacts::with_capacity(2);
    refinery.seldom.radio_contacts.insert(s.miner).unwrap();
    refinery.seldom.radio_contacts.insert(second).unwrap();
    let owner = s.sim.substrate.entities.get(s.miner).unwrap().owner();
    let russians = s.sim.interner.intern("Russians");
    s.sim
        .houses
        .register(crate::sim::house_state::HouseState::new(
            russians, 1, None, false, 0, 10,
        ));
    s.sim.change_owner_with_rules(
        s.refinery,
        russians,
        &s.rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        s.sim.substrate.entities.get(s.refinery).unwrap().owner(),
        russians
    );
    assert_eq!(
        s.sim.substrate.entities.get(s.miner).unwrap().owner(),
        owner,
        "the first ROGER contact is not taken along"
    );
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert_eq!(
        refinery.seldom.radio_contacts.slot(0),
        Some(s.miner),
        "the skipped ROGER contact stays in slot 0"
    );
    assert_eq!(
        refinery.seldom.radio_contacts.slot(1),
        None,
        "the moving second contact is sent away and cleared from slot 1"
    );
}

#[test]
fn stock_multi_contact_capture_sends_away_non_roger_contact_in_second_slot() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    s.rules.set_phobos_for_test(false);
    let second = spawn_returning_miner(&mut s, (28, 20));
    s.sim
        .substrate
        .entities
        .get_mut(second)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(30, 20)));
    frame(&mut s);
    let refinery = s.sim.substrate.entities.get_mut(s.refinery).unwrap();
    *refinery.seldom.radio_contacts = crate::sim::radio::Contacts::with_capacity(2);
    refinery.seldom.radio_contacts.insert(s.miner).unwrap();
    refinery.seldom.radio_contacts.insert(second).unwrap();
    let russians = s.sim.interner.intern("Russians");
    s.sim
        .houses
        .register(crate::sim::house_state::HouseState::new(
            russians, 1, None, false, 0, 10,
        ));
    s.sim.change_owner_with_rules(
        s.refinery,
        russians,
        &s.rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert_eq!(
        refinery.seldom.radio_contacts.slot(0),
        None,
        "slot 0 is sent away in stock capture"
    );
    assert_eq!(
        refinery.seldom.radio_contacts.slot(1),
        None,
        "slot 1 is also sent away directly rather than targeting empty slot 0"
    );
}

#[test]
fn weapons_factory_contacts_follow_building_radio_link_sync_owner() {
    for sync_owner in [true, false] {
        let mut s = returning_scene();
        let second = spawn_returning_miner(&mut s, (28, 20));
        // Use GAREFN only as the radio-link carrier for the WeaponsFactory
        // branch; the contact is off its dock coordinate.
        s.rules
            .object_mut_for_test("GAREFN")
            .expect("GAREFN")
            .weapons_factory = true;
        s.rules
            .set_phobos_for_test(true);
        if !sync_owner {
            s.rules.general.phobos_building_radio_link_sync_owner = false;
        }
        let refinery = s.sim.substrate.entities.get_mut(s.refinery).unwrap();
        *refinery.seldom.radio_contacts = crate::sim::radio::Contacts::with_capacity(1);
        refinery.seldom.radio_contacts.insert(second).unwrap();
        let old_owner = s.sim.substrate.entities.get(second).unwrap().owner();
        let russians = s.sim.interner.intern("Russians");
        s.sim
            .houses
            .register(crate::sim::house_state::HouseState::new(
                russians, 1, None, false, 0, 10,
            ));
        s.sim.change_owner_with_rules(
            s.refinery,
            russians,
            &s.rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            s.sim.substrate.entities.get(second).unwrap().owner(),
            if sync_owner { russians } else { old_owner },
            "a WeaponsFactory contact follows BuildingRadioLink.SyncOwner"
        );
    }
}

#[test]
fn building_radio_link_sync_owner_type_key_overrides_the_global_off() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    s.rules.general.phobos_building_radio_link_sync_owner = false;
    s.rules.set_phobos_for_test(true);
    let type_id = s
        .sim
        .interner
        .resolve(s.sim.substrate.entities.get(s.refinery).unwrap().type_ref())
        .to_string();
    s.rules
        .object_mut_for_test(&type_id)
        .expect("refinery type")
        .phobos_building_radio_link_sync_owner = Some(true);
    let owner = s.sim.substrate.entities.get(s.miner).unwrap().owner();
    let russians = s.sim.interner.intern("Russians");
    s.sim
        .houses
        .register(crate::sim::house_state::HouseState::new(
            russians, 1, None, false, 0, 10,
        ));
    s.sim.change_owner_with_rules(
        s.refinery,
        russians,
        &s.rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        s.sim.substrate.entities.get(s.refinery).unwrap().owner(),
        russians
    );
    let after = sample(&s, s.miner);
    assert_eq!(
        s.sim.substrate.entities.get(s.miner).unwrap().owner(),
        owner,
        "the type override keeps the stock send-away path"
    );
    assert!(!after.unloading);
    assert!(!after.tethered);
    assert_eq!(after.contact, None);
}

/// A refinery destroyed under an unloading miner: the NowDead contact loop
/// (`0x00442511`) sends it RUN_AWAY, so it leaves Unload for Harvest with its
/// cargo instead of waiting on the rubble. The original Building wrapper
/// (`442230`) retains its pre-hit contacts across Destroy/Techno death effects;
/// its RUN_AWAY precedes DestructionEffects/UnInit and clears even an unrelated
/// pending entry (`4425AA`) after the receiver returns.
#[test]
fn a_refinery_destroyed_mid_unload_hands_the_miner_to_harvest() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::{
        EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, world_receiver,
    };
    use crate::sim::docking::building_dock;
    use crate::sim::world::lifecycle::LifecycleTestEvent;

    let ini = IniFile::from_str(&format!(
        "{}\n[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nBuildable=yes\n\
         [Warheads]\n0=C4\n[C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        super::refinery_dock_oracle_tests::RULES,
    ));
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
    let art = IniFile::from_str(
        "[GAREFN]\nFoundation=4x3\nQueueingCell=4,1\n\
         [GAREFX]\nFoundation=4x3\nQueueingCell=4,1\n[GAOREP]\nFoundation=2x2\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut s = scene_with(&returning_input(), rules, &ini);
    run_until_unloading(&mut s);
    let refinery = s.refinery;
    building_dock::set_pending_entry(&mut s.sim.substrate.entities, s.miner, Some(s.other));
    assert_eq!(
        s.sim
            .substrate
            .entities
            .get(s.miner)
            .unwrap()
            .pending_entry(),
        Some(s.other),
    );
    let trace_start = s.sim.lifecycle_test_events_for_test().len();
    let warhead = s.sim.interner.intern("C4");
    let event = EntityDamageEvent::direct_receiver(
        refinery,
        2000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: true,
            arg6: true,
        },
    );
    world_receiver::commit_entities(
        &mut s.sim,
        &mut world_receiver::ReceiverRun::default(),
        &[event],
        None,
        &s.rules,
        Some(crate::sim::tiberium::test_support::overlay_registry()),
        &mut Vec::new(),
    );
    let after = sample(&s, s.miner);
    assert!(!after.unloading);
    assert!(!after.tethered);
    assert_eq!(after.contact, None);
    assert_eq!(after.ore, 40);
    assert_eq!(after.mission, MissionId::from_known(MissionType::Harvest));
    assert_eq!(
        s.sim
            .substrate
            .entities
            .get(s.miner)
            .unwrap()
            .pending_entry(),
        None,
        "NowDead clears pending500 even though it names another building",
    );
    let building_status = s.sim.substrate.entities.status(refinery).unwrap();
    assert!(!building_status.is_object_alive() && !building_status.cell_marked());
    let trace = &s.sim.lifecycle_test_events_for_test()[trace_start..];
    let expiry = trace
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::UninitRemovalListenerVisited { expired_id, listener_id, .. }
                    if *expired_id == refinery && *listener_id == s.miner
            )
        })
        .expect("Destroy visits the miner before the Building wrapper resumes");
    let run_away = trace
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::BuildingNowDeadRunAway { building_id, contact_id }
                    if *building_id == refinery && *contact_id == s.miner
            )
        })
        .expect("the saved pre-hit contact still receives RUN_AWAY");
    let uninit = trace
        .iter()
        .position(|event| {
            matches!(
                event,
                LifecycleTestEvent::UninitRemovalNotifyBoundary { stable_id, .. }
                    if *stable_id == refinery
            )
        })
        .expect("the concrete Building postlude reaches UnInit");
    assert!(expiry < run_away && run_away < uninit);
}

/// A recording's harvester that is called away while it unloads leaves the
/// refinery's animation alone once their contact is broken, with Ares.
#[test]
fn an_undocked_harvester_leaves_a_recordings_unload_anim() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    for ares in [false, true] {
        for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
            for linked in [false, true] {
                let mut s = scene(&serde_json::json!({
                    "name": "called_away",
                    "linked": linked,
                    "mission": "unload",
                    "status": 1,
                    "miner_cell": [9, 10],
                    "special_anim": 1,
                }));
                s.rules.set_ares_for_test(ares);
                s.rules
                    .set_recording_for_test(client.map(RecordingRules::new));
                let anim = |s: &Scene| {
                    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
                    refinery.building_art.anim_slots()[10]
                };
                assert!(anim(&s).is_some());
                s.sim.set_unit_destination(
                    s.miner,
                    crate::sim::components::NavTargetRef::cell(14, 12),
                    &s.rules,
                    true,
                    &mut crate::sim::world::FrameEffects::default(),
                );
                assert_eq!(
                    anim(&s).is_some(),
                    ares && client.is_some() && !linked,
                    "{ares} {client:?} {linked}"
                );
            }
        }
    }
}
