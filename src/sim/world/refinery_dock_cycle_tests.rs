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
    let miner = s.sim.substrate.entities.get(id).unwrap();
    let state = miner.miner().unwrap();
    Sample {
        cell: (miner.position.rx(), miner.position.ry()),
        mission: miner.mission.current(),
        contact: miner.seldom.radio_contacts.slot(0),
        tethered: miner.seldom.tether.partner().is_some(),
        unloading: state.unload_active(),
        facing: miner.body_facing_current(s.sim.session.binary_frame()),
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
    let entity = s.sim.substrate.entities.get_mut(id).unwrap();
    entity
        .mission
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

/// One whole visit: tethered on the pad, east before the first dump, 1000
/// credits for 40 ore, and the refinery's slot free again afterwards.
fn assert_whole_visit(s: &mut Scene) {
    let mut samples = Vec::new();
    for _ in 0..1500 {
        let paid = frame(s);
        samples.push((sample(s, s.miner), paid));
    }
    let (docked, _) = samples
        .iter()
        .find(|(x, _)| x.tethered)
        .expect("the miner tethers to the refinery");
    assert_eq!(docked.cell, (9, 10), "tethered on the pad");
    assert_eq!(docked.contact, Some(s.refinery));
    let latch = samples
        .iter()
        .position(|(x, _)| x.unloading)
        .expect("the Unload first pass raises the latch");
    let first_pay_frame = samples
        .iter()
        .position(|(_, paid)| *paid > 0)
        .expect("the unload pays");
    // The first pass arms the StageClass at rate 1; the stage ticks after each
    // dispatch (0x006FABC4), so the dump dispatch sees Value 15 sixteen frames
    // after the first pass (`stage_tick` oracle rows).
    assert_eq!(
        first_pay_frame - latch,
        16,
        "first dump at the first pass + 16"
    );
    let (first_pay, _) = &samples[first_pay_frame];
    assert_eq!(
        first_pay.mission,
        MissionId::from_known(MissionType::Unload)
    );
    assert_eq!(
        first_pay.facing, 0x4000,
        "the hull faces east before the first dump"
    );
    let (end, paid) = samples.last().unwrap();
    assert_eq!(end.ore, 0);
    assert_eq!(*paid, 1000, "40 ore bales at 25");
    assert!(!end.tethered);
    assert_eq!(end.contact, None);
    assert_ne!(end.mission, MissionId::from_known(MissionType::Unload));
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert!(
        refinery.seldom.radio_contacts.is_empty(),
        "the slot is free again"
    );
    assert_eq!(refinery.seldom.tether.partner(), None);
}

#[test]
fn war_miner_docks_unloads_and_leaves_through_the_production_frame() {
    assert_whole_visit(&mut returning_scene());
}

/// The same visit on retail RULESMD.INI and ARTMD.INI through the production
/// readers: HARV (`Dock=NAREFN,GAREFN`, `Storage=40`, `Turret=yes`), GAREFN
/// (`DockUnload=yes`, `NumberImpassableRows=3`, art `QueueingCell=4,1`) and
/// the constructor `HarvesterDumpRate` the retail rules leave unset.
#[test]
#[ignore = "slow; CI runs it"]
fn war_miner_visit_on_retail_rules() {
    let Some(rules_ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let refinery = rules.object("GAREFN").unwrap();
    assert!(refinery.dock_unload && refinery.refinery);
    assert_eq!(refinery.queueing_cell, [4, 1]);
    assert_eq!(refinery.number_impassable_rows, 3);
    assert_eq!(rules.general.harvester_dump_frames, 15);
    assert_eq!(rules.general.harvester_too_far_distance, 5);
    assert_whole_visit(&mut scene_with(&returning_input(), rules, &rules_ini));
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
            .values()
            .filter(|e| s.sim.interner.resolve(e.type_ref()) == "E1" && !e.lifecycle.in_limbo())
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

/// Two full miners, one dock: the second's HELLO is refused while the first
/// holds the slot, and it docks once the first has left. Both loads pay.
#[test]
fn a_second_war_miner_docks_after_the_first_leaves() {
    let mut s = returning_scene();
    let second = spawn_returning_miner(&mut s, (15, 15));
    let mut tethered: Vec<(u64, usize)> = Vec::new();
    let mut untethered: Vec<(u64, usize)> = Vec::new();
    let mut was = [false, false];
    let mut paid = 0;
    for n in 0..3000 {
        paid = frame(&mut s);
        for (slot, id) in [s.miner, second].into_iter().enumerate() {
            let now = sample(&s, id).tethered;
            if now && !was[slot] {
                tethered.push((id, n));
            }
            if !now && was[slot] {
                untethered.push((id, n));
            }
            was[slot] = now;
        }
        if paid == 2000 && untethered.len() == 2 {
            break;
        }
    }
    assert_eq!(paid, 2000, "both loads pay");
    assert_eq!(tethered.len(), 2, "each miner docks once: {tethered:?}");
    let (first, first_docked) = tethered[0];
    let (next, next_docked) = tethered[1];
    assert_ne!(first, next);
    let first_left = untethered
        .iter()
        .find(|(id, _)| *id == first)
        .map(|&(_, n)| n)
        .expect("the first miner leaves");
    assert!(
        first_docked < first_left && first_left <= next_docked,
        "one miner on the pad at a time: {tethered:?} / {untethered:?}"
    );
}

/// Mixed cargo: one slot per dump, ore first, the second dump fifteen frames
/// after the first (the stage restarts at 0 on each dump).
#[test]
fn mixed_cargo_dumps_ore_then_gems_fifteen_frames_apart() {
    let mut input = returning_input();
    input["storage"] = serde_json::json!([5.0, 3.0]);
    let mut s = scene(&input);
    let mut paid = Vec::new();
    for n in 0..1500 {
        let credits = frame(&mut s);
        if paid
            .last()
            .map_or(credits > 0, |&(_, last)| credits != last)
        {
            paid.push((n, credits));
        }
    }
    assert_eq!(
        paid.iter().map(|&(_, c)| c).collect::<Vec<_>>(),
        vec![125, 125 + 150],
        "ore slot (5 x 25), then the gem slot (3 x 50)"
    );
    assert_eq!(paid[1].0 - paid[0].0, 15);
}

/// A player refinery order in the middle of an unload (MEGAMISSION Enter):
/// the MEGAMISSION breaks the link and tether (`0x004C72E8..0x004C7342`), and
/// the Enter arm's DOCKING (`0x00741DDA`) links the refinery again, whose pad
/// arm finds the miner already there and tethers it (`0x0043CA71..`). The
/// unload latch stays up until Mission_Unload sees the new order
/// (`0x0073E539`). The miner docks again and pays the load it still
/// carries, and the refinery's slot ends free.
#[test]
fn a_refinery_order_mid_unload_redocks_and_pays() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    assert!(s.sim.apply_command(
        "Americans",
        &crate::sim::command::Command::clicked_mission(
            s.miner,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(s.refinery)
        ),
        Some(&s.rules),
    ));
    let after_order = sample(&s, s.miner);
    assert!(after_order.unloading && after_order.tethered);
    assert_eq!(after_order.contact, Some(s.refinery));
    let mut paid = 0;
    for _ in 0..1500 {
        paid = frame(&mut s);
        if paid == 1000 && !sample(&s, s.miner).tethered {
            break;
        }
    }
    assert_eq!(paid, 1000, "the whole load is paid after the re-dock");
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    assert!(refinery.seldom.radio_contacts.is_empty());
    assert_eq!(refinery.seldom.tether.partner(), None);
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

/// An idle miner's refinery order that arrives after another miner docked
/// (the slot filled between the click and the event): the busy refinery
/// becomes its ArchiveTarget (`0x00741D41..0x00741D44`) and the Dock arm sends
/// it to a passable cell near the refinery (`0x00742FE9..0x00743123`).
/// Mission_Enter's probe of the ArchiveTarget (`0x004D929F`) docks it, still
/// on Enter, once the first has left.
#[test]
fn an_order_to_a_busy_refinery_waits_nearby_and_docks_on_enter_after_it_frees() {
    let mut s = returning_scene();
    run_until_unloading(&mut s);
    let second = spawn_returning_miner(&mut s, (15, 15));
    // Idle, so Harvest's own return cannot be what brings it home.
    let now = s.sim.session.binary_frame();
    s.sim
        .substrate
        .mission_assign_exact(second, MissionId::from_known(MissionType::Guard), now)
        .unwrap();
    assert!(s.sim.apply_command(
        "Americans",
        &crate::sim::command::Command::clicked_mission(
            second,
            MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(s.refinery)
        ),
        Some(&s.rules),
    ));
    let waiter = s.sim.substrate.entities.get(second).unwrap();
    assert_eq!(waiter.mission.queued().known(), Some(MissionType::Enter));
    assert_eq!(
        waiter.archive_target(),
        Some(crate::sim::combat::TargetKind::Entity(s.refinery))
    );
    // A cell outside the refinery's 4x3 foundation at NW (6, 9).
    let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) = waiter.navigation.nav_com()
    else {
        panic!(
            "the Dock arm's nearby cell: {:?}",
            waiter.navigation.nav_com()
        );
    };
    assert!(!((6..=9).contains(&rx) && (9..=11).contains(&ry)));
    let mut first_left = None;
    let mut docked = None;
    for n in 0..3000 {
        frame(&mut s);
        if first_left.is_none() && !sample(&s, s.miner).tethered {
            first_left = Some(n);
        }
        let now = sample(&s, second);
        if docked.is_none() && now.tethered {
            docked = Some((n, now.mission));
        }
        if docked.is_some() && now.ore == 0 && !now.tethered {
            break;
        }
    }
    let first_left = first_left.expect("the first miner leaves");
    let (docked_at, docked_on) = docked.expect("the ordered miner docks");
    assert!(first_left <= docked_at);
    assert_eq!(docked_on, MissionId::from_known(MissionType::Enter));
    assert_eq!(
        sample(&s, second).ore,
        0,
        "the ordered miner unloads its load"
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
    let miner = s.sim.substrate.entities.get(s.miner).unwrap();
    assert_eq!(miner.seldom.radio_contacts.slot(0), Some(s.refinery));
    assert_eq!(miner.mission.queued().known(), Some(MissionType::Enter));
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
    let building = s.sim.substrate.entities.get(refinery).unwrap();
    assert!(!building.lifecycle.object_alive() && !building.lifecycle.cell_marked());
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

/// Stop while the miner drives onto the pad (Enter, not yet tethered): the
/// IDLE event breaks the link and clears the NavCom without writing a
/// mission (`0x004C74CB..0x004C76BB`); the next Mission_Enter finds no target
/// and parks the human player's miner on Guard. It does not dock again.
#[test]
fn stop_on_the_pad_approach_parks_the_miner() {
    let mut s = returning_scene();
    for _ in 0..1500 {
        frame(&mut s);
        let now = sample(&s, s.miner);
        if now.mission == MissionId::from_known(MissionType::Enter) && !now.tethered {
            break;
        }
    }
    assert_eq!(
        sample(&s, s.miner).mission,
        MissionId::from_known(MissionType::Enter)
    );
    assert!(s.sim.apply_command(
        "Americans",
        &crate::sim::command::Command::Stop { entity_id: s.miner },
        Some(&s.rules),
    ));
    for _ in 0..200 {
        frame(&mut s);
    }
    let end = sample(&s, s.miner);
    assert_eq!(end.mission, MissionId::from_known(MissionType::Guard));
    assert!(!end.tethered && end.contact.is_none());
    assert_eq!(end.ore, 40, "it did not dock and unload");
}
