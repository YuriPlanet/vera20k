//! A retail skirmish saved and loaded through the player-file path
//! (`restore_player_world` with the saved Cell Land values), against the
//! save bugs Ares and Phobos fix in gamemd: the loaded game keeps its crates
//! (Ares `0x00483BF1`/`0x00565215`), its GameModeOptions (Phobos P001) and a
//! Chrono Legionnaire's warp-in timer (Phobos P103, Teleport Load
//! `0x00719CBC`).

use crate::headless_scenario::{HeadlessScenario, attach_snapshot_drivers};
use crate::rules::retail_ini_fixture::retail_scenario_assets;
use crate::sim::command::Command;
use crate::sim::movement::teleport_movement::TeleportPhase;
use crate::sim::runtime::SimRuntime;
use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
use crate::sim::world::{FrameEffects, SnapshotProcessState, TickLane};

const MAP: &str = "amazon.mmx";

fn load_battle() -> Option<HeadlessScenario> {
    let (root, mut assets) = retail_scenario_assets()?;
    let mut session = crate::headless_scenario::battle_session(
        MAP,
        &[(
            crate::skirmish_launch::LaunchCountry::Russia,
            crate::skirmish_launch::AiDifficulty::Hard,
        )],
    );
    // Options away from their defaults, so a load that dropped or reset
    // them would show.
    let options = &mut session.options;
    assert!(options.crates, "Battle starts with crates");
    options.build_off_ally = !options.build_off_ally;
    options.mcv_redeploy = !options.mcv_redeploy;
    options.multi_engineer = !options.multi_engineer;
    options.short_game = !options.short_game;
    let launch =
        crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(session).unwrap();
    Some(
        crate::headless_scenario::load_with_registered_scenario_assets(
            &root,
            MAP,
            0x5A7E,
            launch,
            &mut assets,
        )
        .unwrap(),
    )
}

fn step(runtime: &mut SimRuntime) {
    runtime
        .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
        .expect("ordinary frame");
}

/// Every crate overlay on the map: cell, overlay id and data byte.
fn crate_overlays(
    runtime: &SimRuntime,
) -> Vec<((u16, u16), crate::rules::overlay_types::OverlayId, u8)> {
    let sim = &runtime.simulation;
    let registry = runtime.resources.rules.overlay_registry();
    let grid = sim.overlay_grid().unwrap();
    let mut found = Vec::new();
    for ry in 0..grid.height() {
        for rx in 0..grid.width() {
            let cell = grid.cell(rx, ry);
            if let Some(id) = cell.overlay_id
                && registry.flags(id).is_some_and(|flags| flags.crate_type)
            {
                found.push(((rx, ry), id, cell.overlay_data));
            }
        }
    }
    found
}

/// Retail Battle on Amazon with a Chrono Legionnaire mid warp-in: a save
/// and an ordinary player load, in game or from the main menu, keep the
/// crates (cells, overlay types, data and all 256 slots with their timers),
/// the lobby options and the warp-in timer, and the loaded game goes on
/// regenerating its crates.
#[test]
#[ignore = "slow; requires retail assets"]
fn a_loaded_retail_skirmish_keeps_crates_options_and_the_warp_in_timer() {
    // Two save loads and a match whose VERA AI thinks, unoptimized: the
    // game's stack, not libtest's.
    crate::test_fixture::on_game_stack(
        loaded_retail_skirmish_keeps_crates_options_and_the_warp_in_timer,
    );
}

fn loaded_retail_skirmish_keeps_crates_options_and_the_warp_in_timer() {
    let Some(scene) = load_battle() else {
        return;
    };
    let template = scene.sim().resolved_terrain().unwrap().clone();
    let map_hash = scene.map.ini.content_hash();
    let mut live = scene.runtime;
    let rules_hash = live.resources.rules.simulation_config_hash();
    assert!(!live.simulation.retains_snapshot_continuation());

    // A Chrono Legionnaire beside the player's start, sent eight cells east.
    let player = live.simulation.session().current_house().unwrap();
    let start = live
        .simulation
        .entities()
        .values()
        .find(|entity| entity.owner() == player)
        .map(|entity| (entity.position.rx(), entity.position.ry()))
        .unwrap();
    let rules = live.resources.rules.clone();
    let cleg = (2..8)
        .find_map(|dy| {
            live.simulation
                .spawn_object("CLEG", player, start.0, start.1 + dy, 0, &rules)
        })
        .expect("a CLEG near the start");
    let cell = {
        let entity = live.simulation.entities().get(cleg).unwrap();
        (entity.position.rx(), entity.position.ry())
    };
    assert!(live.simulation.apply_command(
        player,
        &Command::Move {
            entity_id: cleg,
            target_rx: cell.0 + 8,
            target_ry: cell.1,
        },
        Some(&rules),
    ));
    let mut warping = false;
    for _ in 0..120 {
        step(&mut live);
        let entity = live.simulation.entities().get(cleg).unwrap();
        if entity
            .teleport_state()
            .is_some_and(|state| state.phase() == TeleportPhase::ChronoDelay)
        {
            warping = true;
            break;
        }
    }
    assert!(warping, "the CLEG warps");
    step(&mut live);
    let teleport = live
        .simulation
        .entities()
        .get(cleg)
        .unwrap()
        .teleport_state()
        .cloned()
        .unwrap();
    assert!(teleport.warp_in_active());

    let crates = crate_overlays(&live);
    assert!(!crates.is_empty(), "Battle places its crates at the start");
    let slots = live.simulation.crate_authority().clone();

    let sim = &live.simulation;
    let land = |sim: &crate::sim::world::Simulation| {
        template
            .capture_user_saved_template(sim.resolved_terrain().unwrap())
            .unwrap()
            .user_load_land_values()
            .unwrap()
    };
    let bytes = GameSnapshot::save_validated(sim, map_hash, rules_hash, "player", 0);
    // From the main menu too: the cold process holds no game of its own.
    let cold_main = crate::sim::rng::MainRng::new(0x5A7E);
    let mut cold_snapshot =
        GameSnapshot::load_validated(&bytes, map_hash, rules_hash, MAP).unwrap();
    attach_snapshot_drivers(&mut cold_snapshot);
    let (cold, _) = cold_snapshot
        .restore_player_world(
            SnapshotProcessState::Cold(&cold_main),
            &rules,
            template.clone(),
            sim.terrain_speed_config().clone(),
            PlayerSaveCells::Saved {
                land: land(sim),
                prepare_assets: &mut |_, _, _| Ok(()),
            },
        )
        .unwrap();
    assert_eq!(cold.crate_authority(), &slots);
    assert_eq!(
        serde_json::to_value(cold.session().game_options()).unwrap(),
        serde_json::to_value(sim.session().game_options()).unwrap(),
    );
    assert_eq!(
        cold.entities().get(cleg).unwrap().teleport_state(),
        Some(&teleport)
    );
    let mut snapshot = GameSnapshot::load_validated(&bytes, map_hash, rules_hash, MAP).unwrap();
    attach_snapshot_drivers(&mut snapshot);
    let (restored, _) = snapshot
        .restore_player_world(
            SnapshotProcessState::Live(sim),
            &rules,
            template.clone(),
            sim.terrain_speed_config().clone(),
            PlayerSaveCells::Saved {
                land: land(sim),
                prepare_assets: &mut |_, _, _| Ok(()),
            },
        )
        .unwrap();
    let mut loaded = SimRuntime {
        simulation: restored,
        resources: live.resources.clone(),
    };

    // Crates: the same cells, types and data bytes, and every slot.
    assert_eq!(crate_overlays(&loaded), crates);
    assert_eq!(loaded.simulation.crate_authority(), &slots);
    // P001: the lobby options as they were.
    assert_eq!(
        serde_json::to_value(loaded.simulation.session().game_options()).unwrap(),
        serde_json::to_value(live.simulation.session().game_options()).unwrap(),
    );
    // P103: the warp-in timer survives, and the CLEG materializes on the
    // same frame as in the game that was not saved.
    assert_eq!(
        loaded
            .simulation
            .entities()
            .get(cleg)
            .unwrap()
            .teleport_state(),
        Some(&teleport)
    );
    let warp_in = |runtime: &SimRuntime| {
        runtime
            .simulation
            .entities()
            .get(cleg)
            .unwrap()
            .teleport_state()
            .is_some_and(|state| state.warp_in_active())
    };
    let mut ends = [None, None];
    for frame in 0..600 {
        for (end, runtime) in ends.iter_mut().zip([&mut live, &mut loaded]) {
            if end.is_none() {
                step(runtime);
                if !warp_in(runtime) {
                    *end = Some(frame);
                }
            }
        }
        if ends.iter().all(Option::is_some) {
            break;
        }
    }
    assert!(ends[0].is_some());
    assert_eq!(ends[0], ends[1]);

    // The loaded game regenerates: its earliest running slot expires on its
    // saved timer and its scan clears it and runs the placer again (natively
    // the load emptied every slot, so no crate ever came back).
    let now = loaded.simulation.session().binary_frame() as i32;
    let before = loaded.simulation.crate_authority().clone();
    let (index, left) = before
        .slots()
        .iter()
        .enumerate()
        .filter(|(_, slot)| !slot.is_empty() && !slot.timer().is_paused())
        .map(|(index, slot)| (index, slot.timer().remaining(now)))
        .min_by_key(|&(_, left)| left)
        .expect("a running crate timer");
    assert!(left > 0, "slot {index} is still running");
    let mut renewed = None;
    for _ in 0..=left + 1 {
        step(&mut loaded);
        let slot = loaded.simulation.crate_authority().slots()[index];
        if slot != before.slots()[index] {
            renewed = Some(slot);
            break;
        }
    }
    let renewed = renewed.expect("the saved slot expires on its timer");
    let occupied = |slots: &crate::sim::crates::CrateAuthority| {
        slots.slots().iter().filter(|slot| !slot.is_empty()).count()
    };
    assert_eq!(
        occupied(loaded.simulation.crate_authority()),
        occupied(&before),
        "the placer refills the expired slot (slot {index} is now {renewed:?})"
    );
}
