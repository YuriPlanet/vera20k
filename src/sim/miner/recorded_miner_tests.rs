//! The miners of a match played from a CnCNet recording: what the client's
//! hooks in Mission_Harvest and Mission_Guard change, with either release and
//! without a recording.

use super::*;
use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
use crate::rules::recording_rules::RecordingRules;
use crate::sim::miner::miner_system::within_detour;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse, transmit};
use crate::sim::world::FrameEffects;

/// Every kind of match: no recording, or one of either client.
fn matches() -> [(Option<RecordingRules>, OutboundContractOracle); 3] {
    [None, Some(V9_5_3), Some(V9_5_4)].map(|client| {
        let recording = client.map(RecordingRules::new);
        let mut oracle = outbound_contract_oracle();
        oracle.rules.set_recording_for_test(recording);
        (recording, oracle)
    })
}

fn is_9_5_4(recording: Option<RecordingRules>) -> bool {
    recording.is_some_and(|rules| rules.client() == V9_5_4)
}

fn kind_of(type_id: &str) -> MinerKind {
    match type_id {
        "HARV" => MinerKind::War,
        _ => MinerKind::Chrono,
    }
}

/// An open map without ore, with a refinery of the human house at each place.
fn world(
    oracle: &OutboundContractOracle,
    refineries: &[(u16, u16)],
) -> (Simulation, PathGrid, Vec<u64>) {
    let mut sim = production_sim(0x73E5E0, oracle);
    seed_human_house(&mut sim, "Americans");
    let refinery = oracle.rules.object("GAREFN").unwrap();
    let mut grid = PathGrid::new(GRID_SIZE, GRID_SIZE);
    for &(x, y) in refineries {
        grid.block_building_movement_cells(x, y, &refinery.foundation, refinery.bib);
    }
    install_world(&mut sim, oracle, &grid, &[], true);
    let ids = refineries
        .iter()
        .map(|&at| spawn_stock_refinery(&mut sim, oracle, at))
        .collect();
    (sim, grid, ids)
}

fn mission(sim: &Simulation, id: u64) -> crate::sim::mission::MissionCom {
    sim.substrate.entities.mission(id).unwrap()
}

/// The setters' last frame may still hold the mission in the queue.
fn on(sim: &Simulation, id: u64, wanted: MissionType) -> bool {
    let mission = mission(sim, id);
    let wanted = Some(wanted);
    mission.queued().known() == wanted
        || (mission.queued().known().is_none() && mission.current().known() == wanted)
}

fn give(sim: &mut Simulation, id: u64, wanted: MissionType) {
    let now = sim.session.binary_frame();
    let _ = sim
        .substrate
        .mission_assign_exact(id, MissionId::from_known(wanted), now);
    arm_dispatch_now(sim, id);
}

/// Ore that grew at `cell` after the match began.
fn grow_ore(sim: &mut Simulation, oracle: &OutboundContractOracle, cell: (u16, u16)) {
    let ore = staged_terrain(oracle, &[cell])
        .cell(cell.0, cell.1)
        .cloned();
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    *terrain.cell_mut_for_test(cell.0, cell.1).unwrap() = ore.unwrap();
    let overlays = sim.map.overlay_grid.as_mut().unwrap();
    overlays.place_overlay(cell.0, cell.1, oracle.tib01, 11);
}

/// A War Miner's field runs dry and grows back. With the 9.5.4 client it
/// looks again and digs; otherwise it stands on Guard until it is told to.
#[test]
fn a_recorded_miner_finds_ore_that_grew_back_as_its_client_did() {
    for (recording, oracle) in matches() {
        let (mut sim, grid, _) = world(&oracle, &[(10, 10)]);
        let miner = spawn_stock_miner(&mut sim, &oracle, "HARV", MinerKind::War);
        give(&mut sim, miner, MissionType::Harvest);
        for _ in 0..300 {
            advance(&mut sim, &oracle, &grid);
        }
        let waits = is_9_5_4(recording);
        assert_eq!(on(&sim, miner, MissionType::Guard), !waits, "{recording:?}");
        grow_ore(&mut sim, &oracle, (34, 32));
        for _ in 0..400 {
            advance(&mut sim, &oracle, &grid);
        }
        let unit = sim.substrate.entities.get(miner).unwrap();
        let dug = !sim.miner_of(unit).unwrap().cargo().is_empty();
        assert_eq!(dug, waits, "{recording:?}");
    }
}

/// Mission_Harvest state 4: 100 frames and a new search with the 9.5.4
/// client, 15 frames and the same state on a refinery, no random number and
/// no Guard. The original queues Guard and draws the Rate epilogue's number,
/// and its way off the refinery drops the queued waypoints.
#[test]
fn state_four_returns_what_the_recording_s_client_did() {
    let next = NavTargetRef::cell(40, 40);
    for (recording, oracle) in matches() {
        for on_pad in [false, true] {
            let case = format!("{recording:?}, on a refinery: {on_pad}");
            let refinery = if on_pad { (29, 31) } else { (10, 10) };
            let (mut sim, grid, ids) = world(&oracle, &[refinery]);
            let miner = spawn_stock_miner(&mut sim, &oracle, "HARV", MinerKind::War);
            let cell = sim.substrate.occupancy.first_building_on_layer(
                START.0,
                START.1,
                MovementLayer::Ground,
            );
            assert_eq!(cell, on_pad.then_some(ids[0]));
            give(&mut sim, miner, MissionType::Harvest);
            let mut state = sim.substrate.entities.mission_mut_for_test(miner).unwrap();
            state.set_handler_state(MinerState::WaitNoOre.cursor());
            let unit = sim.substrate.entities.get_mut(miner).unwrap();
            unit.navigation.set_nav_queue_for_test(vec![next]);
            let untouched = sim.scenario_rng.logical_state();
            let drawn = scenario_after_one_epilogue_draw(&mut sim);
            advance(&mut sim, &oracle, &grid);

            let mission = mission(&sim, miner);
            let state = MinerState::from_cursor(mission.handler_state());
            let navigation = &sim.substrate.entities.get(miner).unwrap().navigation;
            let kept = navigation.nav_queue().contains(&next);
            assert_eq!(navigation.nav_com().is_some(), on_pad, "{case}");
            let random = sim.scenario_rng.logical_state();
            if is_9_5_4(recording) {
                assert!(on(&sim, miner, MissionType::Harvest), "{case}");
                assert_eq!(random, untouched, "{case}");
                assert!(kept, "{case}");
                let (wait, goes_on) = if on_pad {
                    (15, MinerState::WaitNoOre)
                } else {
                    (100, MinerState::SearchOre)
                };
                assert_eq!(mission.dispatch_timer().delay(), wait, "{case}");
                assert_eq!(state, Some(goes_on), "{case}");
            } else {
                assert!(on(&sim, miner, MissionType::Guard), "{case}");
                assert_eq!(random, drawn, "{case}");
                assert_eq!(kept, !on_pad, "{case}");
            }
        }
    }
}

/// Mission_Guard next to a refinery: the 9.5.4 client sends every player's
/// miner back to work beside its own, the original only a Chrono Miner.
#[test]
fn a_recorded_miner_beside_its_refinery_resumes_as_its_client_did() {
    for (recording, oracle) in matches() {
        for (kind, gap, resumes) in [
            ("HARV", 1, is_9_5_4(recording)),
            ("HARV", 2, false),
            ("CMIN", 1, true),
            ("CMIN", 2, false),
        ] {
            // The foundation is four cells wide; its last column is the pad.
            let at = (START.0 - 3 - gap, START.1);
            let (mut sim, grid, _) = world(&oracle, &[at]);
            let miner = spawn_stock_miner(&mut sim, &oracle, kind, kind_of(kind));
            give(&mut sim, miner, MissionType::Guard);
            advance(&mut sim, &oracle, &grid);
            let case = format!("{recording:?} {kind} {gap}");
            assert_eq!(on(&sim, miner, MissionType::Harvest), resumes, "{case}");
        }
    }
}

/// `ChronoHarvDetourDistance=` is read, -1 without it, and answered only in a
/// recorded match.
#[test]
fn the_detour_key_counts_in_recorded_matches_only() {
    for (line, cells) in [
        ("", None),
        ("HarvesterTooFarDistance=5", None),
        ("ChronoHarvDetourDistance=-2", None),
        ("ChronoHarvDetourDistance=0", Some(0)),
        ("ChronoHarvDetourDistance=7", Some(7)),
    ] {
        let mut rules =
            RuleSet::from_ini(&IniFile::from_str(&format!("[General]\n{line}\n"))).unwrap();
        for recording in [None, Some(V9_5_3), Some(V9_5_4)] {
            rules.set_recording_for_test(recording.map(RecordingRules::new));
            let expected = cells.filter(|_| recording.is_some());
            assert_eq!(
                rules.chrono_miner_detour(),
                expected,
                "{line} {recording:?}"
            );
        }
    }
}

/// `0x005F6440` takes (4 + 3) * 64 leptons off each distance to a refinery,
/// and leaves no less than 0.
#[test]
fn the_detour_is_measured_to_the_refineries_edges() {
    let oracle = outbound_contract_oracle();
    // The miner is 1180 leptons from the middle of the first refinery, 1920
    // from the second, and 384 from the third, on whose pad it stands.
    let (mut sim, _, ids) = world(&oracle, &[(35, 32), (23, 31), (29, 31)]);
    let miner = spawn_stock_miner(&mut sim, &oracle, "CMIN", MinerKind::Chrono);
    let detour = |free, nearest, cells| {
        let terrain = sim.map.resolved_terrain.as_ref();
        within_detour(
            &sim.substrate.entities,
            terrain,
            miner,
            free,
            nearest,
            cells,
        )
    };
    assert!(detour(ids[1], ids[0], 3));
    assert!(!detour(ids[1], ids[0], 2));
    assert!(detour(ids[0], ids[0], 0));
    // 1180 - 448 is 732: within 3 cells of an edge 0 away, not within 2.
    assert!(detour(ids[0], ids[2], 3));
    assert!(!detour(ids[0], ids[2], 2));
}

/// A full Chrono Miner whose nearest refinery is busy goes to a free one that
/// is no farther than the detour allows, and else waits by the nearest one:
/// it drives there, stays where it is within three cells, and does not stop
/// for the far one on the way. A War Miner has no such limit.
#[test]
fn a_recorded_chrono_miner_waits_by_the_nearest_refinery() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Goes {
        Free,
        Near,
        Nowhere,
        OnItsWay,
    }
    let way = NavTargetRef::cell(33, 40);
    for (recording, mut oracle) in matches() {
        let recorded = recording.is_some();
        // The miner; where the refineries stand, busy one first; the key;
        // whether the miner is on its way; where it goes in a recorded match.
        for (kind, places, cells, driving, goes) in [
            ("CMIN", [(20, 31), (50, 31)], -1, false, Goes::Free),
            ("CMIN", [(20, 31), (50, 31)], 9, false, Goes::Free),
            ("CMIN", [(20, 31), (50, 31)], 8, false, Goes::Near),
            ("CMIN", [(29, 29), (50, 31)], 8, false, Goes::Nowhere),
            ("CMIN", [(20, 31), (50, 31)], 9, true, Goes::Free),
            ("CMIN", [(20, 31), (50, 31)], 8, true, Goes::OnItsWay),
            ("CMIN", [(29, 29), (35, 31)], 1, false, Goes::Nowhere),
            ("HARV", [(29, 29), (35, 31)], 1, false, Goes::Free),
        ] {
            let case = format!("{recording:?} {kind} {places:?} {cells} {driving}");
            oracle.rules.general.chrono_harv_detour_distance = cells;
            let (mut sim, grid, ids) = world(&oracle, &places);
            let other = sim
                .spawn_object("CMIN", "Americans", 5, 5, 0, &oracle.rules)
                .unwrap();
            let hello = transmit(
                &mut sim,
                other,
                ids[0],
                RadioMessage::Hello,
                RadioPayload::default(),
                &oracle.rules,
                &mut FrameEffects::default(),
            );
            assert_eq!(hello, RadioResponse::Roger);
            let miner = spawn_stock_miner(&mut sim, &oracle, kind, kind_of(kind));
            give(&mut sim, miner, MissionType::Harvest);
            arm_full_ore_return(&mut sim, miner, &oracle.rules);
            if driving {
                let unit = sim.substrate.entities.get_mut(miner).unwrap();
                unit.navigation.set_nav_com_for_test(Some(way));
            }
            advance(&mut sim, &oracle, &grid);
            let unit = sim.substrate.entities.get(miner).unwrap();
            let went = if unit.seldom.radio_contacts.contains(ids[1]) {
                Goes::Free
            } else {
                match unit.navigation.nav_com() {
                    None => Goes::Nowhere,
                    Some(target) if target == way => Goes::OnItsWay,
                    Some(target) => {
                        let queueing = NavTargetRef::cell(places[0].0 + 4, places[0].1 + 1);
                        assert_eq!(target, queueing, "{case}");
                        Goes::Near
                    }
                }
            };
            assert_eq!(went, if recorded { goes } else { Goes::Free }, "{case}");
        }
    }
}
