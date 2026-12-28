//! Production regression for the post-driver Cell487720 receiver.
//! Move and occupation are ordinary production behavior; damage starts at
//! Map587180, after the separate AreaDamage admission boundary. No supplied
//! head, raw occupation, bridge state, health, timer or RNG state.

use super::*;
use crate::sim::bridge_state::damage_dispatch;
use crate::sim::bridge_state::ramp_repair;
use crate::sim::world::bridge_orchestrator::{
    BridgeDamageDrivers, LiveCells, PendingBridgeCell, moving_collapse,
};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::DriveCoord;
use crate::sim::movement::at_coord::AtCoordQuery;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{CellObjectMember, RawCellKey};
use crate::sim::world::TickLane;
use crate::sim::world::cell_content::cell_object_list_location;
use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

fn hills_battle() -> Option<crate::headless_scenario::HeadlessScenario> {
    let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return None;
    };
    let mut launch = crate::headless_scenario::battle_session(
        "Hills.mmx",
        &[(LaunchCountry::America, AiDifficulty::Easy)],
    );
    launch.options.bases = false;
    launch.options.unit_count = 0;
    launch.options.short_game = false;
    Some(crate::headless_scenario::load_session(&retail, "Hills.mmx", 0x0B21_D6E5, launch).unwrap())
}

fn spawn_mtnk(scene: &mut crate::headless_scenario::HeadlessScenario, p: (u16, u16)) -> u64 {
    let owner = scene.sim().test_parts().session.current_house().unwrap();
    let owner_name = scene.sim().resolve(owner).to_owned();
    let runtime = &mut scene.runtime;
    let id = runtime
        .simulation
        .spawn_object("MTNK", &owner_name, p.0, p.1, 0, &runtime.resources.rules)
        .expect("ordinary retail MTNK Unlimbo on physical Hills terrain");
    runtime.simulation.resolve_type_handles(&runtime.resources.rules);
    id
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_hills_ordinary_move_reserves_a_collapsing_deck_cell() {
    let Some(mut scene) = hills_battle() else {
        return;
    };
    let owner = scene.sim().test_parts().session.current_house().unwrap();
    let id = spawn_mtnk(&mut scene, (75, 75));
    let runtime = &mut scene.runtime;
    let target = (76, 75);
    let cell = runtime
        .simulation
        .test_parts().map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cell(target.0, target.1)
        .unwrap();
    assert!(cell.bridge_facts.has_structural_bridge());
    let ground = crate::sim::cell_rect::CellRef::Real(cell)
        .center_coordinate()
        .unwrap();
    let probe = DriveCoord {
        x: ground.x,
        y: ground.y,
        z: ground.z + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS,
    };
    let mut admitted = None;
    for step in 0..256 {
        let commands = if step == 0 {
            vec![CommandEnvelope::new(
                owner,
                scene.sim().test_parts().session.tick(),
                Command::Move {
                    entity_id: id,
                    target_rx: 80,
                    target_ry: 75,
                },
            )]
        } else {
            Vec::new()
        };
        scene
            .runtime
            .advance_frame(
                &commands,
                crate::headless_scenario::SIM_TICK_MS,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let sim = scene.sim();
        let actor = sim.entities().get(id).unwrap();
        let raw = sim
            .test_parts().substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Real(target.0, target.1), MovementLayer::Bridge);
        let list = cell_object_list_location(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.test_parts().substrate.occupancy,
            &sim.test_parts().substrate.entities,
            &sim.test_parts().terrain_objects,
            sim.test_parts().map.resolved_terrain.as_ref(),
            CellObjectMember::Entity(id),
        );
        let matches = AtCoordQuery::from_entity(actor).is_some_and(|q| q.matches(probe));
        if step < 8 || raw != 0 {
            eprintln!(
                "step{} pos{:?} list{list:?} raw{raw:x} matches{matches} head{:?}",
                step + 1,
                (actor.position.rx(), actor.position.ry()),
                AtCoordQuery::from_entity(actor).map(|q| q.cells())
            );
        }
        if raw != 0 && matches && list.is_some_and(|(cell, _)| cell != target) {
            admitted = Some(step + 1);
            break;
        }
    }
    let step = admitted
        .expect("ordinary Move must produce neighboring-list/deck-claim/IsAtCoord admission");
    eprintln!("admitted moving collapse boundary at step{step}, actor{id}, probe{probe:?}");
    let runtime = &mut scene.runtime;
    for hit in 0..8 {
        let mut drivers = BridgeDamageDrivers {
            sim: &mut runtime.simulation,
            rules: &runtime.resources.rules,
            collapsed: false,
            frame_effects: FrameEffects::default(),
        };
        let returned = drivers.apply_damage_to_cell((target.0 as i16, target.1 as i16));
        let sim = &runtime.simulation;
        let structural = sim
            .test_parts().map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(target.0, target.1)
            .unwrap()
            .bridge_facts
            .has_structural_bridge();
        let raw = sim
            .test_parts().substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Real(target.0, target.1), MovementLayer::Bridge);
        let actor = sim.entities().get_with_hot(id);
        let matches = actor
            .map(|(e, _)| e)
            .and_then(AtCoordQuery::from_entity)
            .is_some_and(|q| q.matches(probe));
        eprintln!(
            "hit{hit} returned{returned} structural{structural} raw{raw:x} matches{matches} actor{:?}",
            actor.map(|(_, h)| (h.health().current(), h.status().is_object_alive()))
        );
        if !structural {
            if actor.is_some_and(|(_, h)| h.status().is_object_alive() && h.health().current() > 0) {
                assert!(
                    raw != 0 && matches,
                    "surviving actor must still meet post-driver487720 admission before claiming a missing kill"
                );
            }
            assert!(
                actor.is_none_or(|(_, h)| !h.status().is_object_alive() || h.health().current() <= 0),
                "native487720 must send currentHP/C4/ignore-defenses through the neighboring mover's damage receiver"
            );
            assert_eq!(
                raw, 0,
                "fatal receiver clears the committed deck reservation"
            );
            assert!(
                cell_object_list_location(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &sim.test_parts().substrate.occupancy,
                    &sim.test_parts().substrate.entities,
                    &sim.test_parts().terrain_objects,
                    sim.test_parts().map.resolved_terrain.as_ref(),
                    CellObjectMember::Entity(id)
                )
                .is_none()
            );
            assert_eq!(
                sim.test_parts().map.pending_bridge_collapses.at(0),
                None,
                "Map587180 final clear"
            );
            for _ in 0..64 {
                if scene.sim().entities().get(id).is_none() {
                    break;
                }
                scene.tick();
            }
            assert!(
                scene.sim().entities().get(id).is_none(),
                "ordinary deferred deletion retires the victim"
            );
            return;
        }
    }
    panic!("physical bridge did not collapse through Map587180");
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_hills_empty_claim_nonmatching_head_and_stale_pending_controls() {
    let Some(mut scene) = hills_battle() else {
        return;
    };
    let deck = spawn_mtnk(&mut scene, (75, 75));
    let runtime = &mut scene.runtime;
    let before = runtime.simulation.state_hash();
    moving_collapse::apply(
        &mut runtime.simulation,
        &runtime.resources.rules,
        Some(runtime.resources.rules.overlay_registry()),
        PendingBridgeCell {
            point: (76, 75),
            corrected_deck_level: None,
        },
        &mut FrameEffects::default(),
    );
    assert_eq!(
        runtime.simulation.state_hash(),
        before,
        "empty deck byte returns without effects"
    );

    // The public spawn helper uses ground-height admission, which cannot
    //place this tank directly on the deck. Reach it through ordinary Move.
    let owner = scene.sim().test_parts().session.current_house().unwrap();
    let command = CommandEnvelope::new(
        owner,
        scene.sim().test_parts().session.tick(),
        Command::Move {
            entity_id: deck,
            target_rx: 76,
            target_ry: 75,
        },
    );
    scene
        .runtime
        .advance_frame(
            &[command],
            crate::headless_scenario::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    let mut arrived = false;
    for _ in 0..256 {
        let blocks_landing = scene.sim().entities().flight_attitude(deck).blocks_landing();
        let (e, status) = scene.sim().entities().get_with_status(deck).unwrap();
        if (e.position.rx(), e.position.ry()) == (76, 75)
            && status.on_bridge()
            && crate::sim::movement::motion_query::is_moving(e, blocks_landing) == Some(false)
        {
            arrived = true;
            break;
        }
        scene.tick();
    }
    assert!(
        arrived,
        "ordinary Move must admit the selected-cell control"
    );
    let bank = spawn_mtnk(&mut scene, (75, 75));
    let runtime = &mut scene.runtime;
    assert_ne!(
        runtime
            .simulation
            .test_parts().substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Real(76, 75), MovementLayer::Bridge),
        0
    );
    let before = runtime.simulation.state_hash();
    moving_collapse::apply(
        &mut runtime.simulation,
        &runtime.resources.rules,
        Some(runtime.resources.rules.overlay_registry()),
        PendingBridgeCell {
            point: (76, 75),
            corrected_deck_level: None,
        },
        &mut FrameEffects::default(),
    );
    assert_eq!(
        runtime.simulation.state_hash(),
        before,
        "selected-cell members are skipped; neighboring stationary Foot does not target the deck"
    );
    assert_eq!(
        runtime
            .simulation
            .entities()
            .health(bank)
            .unwrap()
            .current(),
        300
    );
    assert_eq!(
        runtime
            .simulation
            .entities()
            .health(deck)
            .unwrap()
            .current(),
        300
    );

    // A native-save pending vector is independent of the next requested cell.
    // Even no-driver587180 clears it before considering these coordinates.
    let stale = PendingBridgeCell {
        point: (76, 75),
        corrected_deck_level: Some(8),
    };
    runtime
        .simulation
        .test_parts_mut().map
        .pending_bridge_collapses
        .append(stale);
    runtime
        .simulation
        .test_parts_mut().map
        .pending_bridge_collapses
        .append(stale);
    let mut driver = BridgeDamageDrivers {
        sim: &mut runtime.simulation,
        rules: &runtime.resources.rules,
        collapsed: false,
        frame_effects: FrameEffects::default(),
    };
    let no_driver = (90, 44);
    let cell = driver
        .sim
        .test_parts().map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity(no_driver);
    assert!(
        damage_dispatch::select_driver(
            &mut LiveCells::new(
                driver.sim.test_parts().map.resolved_terrain.as_ref(),
                driver.sim.test_parts().map.overlay_grid.as_ref()
            ),
            cell
        )
        .is_none()
    );
    assert!(!driver.apply_damage_to_cell(no_driver));
    assert_eq!(runtime.simulation.test_parts().map.pending_bridge_collapses.at(0), None);
    assert_eq!(
        runtime.simulation.state_hash(),
        before,
        "no-driver clear does not dispatch stale entries"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_hills_tanya_charge_collapses_under_an_ordinary_incoming_tank() {
    let Some(mut scene) = hills_battle() else {
        return;
    };
    let owner = scene.sim().test_parts().session.current_house().unwrap();
    let owner_name = scene.sim().resolve(owner).to_owned();
    let victim = spawn_mtnk(&mut scene, (75, 75));
    let runtime = &mut scene.runtime;
    assert!(runtime.resources.rules.object("TANY").unwrap().c4);
    assert_eq!(runtime.resources.rules.c4_delay_frames(), 26);
    let tanya = runtime
        .simulation
        .spawn_object("TANY", &owner_name, 74, 75, 0, &runtime.resources.rules)
        .expect("ordinary TANY Unlimbo on the physical bank");
    runtime.simulation.resolve_type_handles(&runtime.resources.rules);
    let hut = runtime
        .simulation
        .entities()
        .iter_sorted()
        .find_map(|(id, e)| {
            (runtime.simulation.resolve(e.type_ref()) == "CABHUT"
                && (e.position.rx(), e.position.ry()) == (73, 73))
                .then_some(id)
        })
        .expect("actual physical Hills CABHUT73,73");
    let (anchor, _) = ramp_repair::hut_anchor(
        &mut LiveCells::new(
            runtime.simulation.test_parts().map.resolved_terrain.as_ref(),
            runtime.simulation.test_parts().map.overlay_grid.as_ref(),
        ),
        (73, 73),
    )
    .unwrap()
    .expect("native hut starter admission");
    assert_eq!(anchor, (76, 75));
    let health = runtime
        .simulation
        .entities()
        .health(hut)
        .unwrap()
        .current();
    let cell = runtime
        .simulation
        .test_parts().map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cell(76, 75)
        .unwrap();
    let ground = crate::sim::cell_rect::CellRef::Real(cell)
        .center_coordinate()
        .unwrap();
    let probe = DriveCoord {
        x: ground.x,
        y: ground.y,
        z: ground.z + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS,
    };
    let mut stopped = false;
    let mut ordered = None;
    let mut observed_claim = None;
    for step in 0..512 {
        let mut commands = Vec::new();
        let tick = scene.sim().test_parts().session.tick();
        if step == 0 {
            commands.push(CommandEnvelope::new(
                owner,
                tick,
                Command::PlantC4 {
                    attacker_id: tanya,
                    target_building_id: hut,
                },
            ));
        }
        let pending = scene
            .sim()
            .entities()
            .get(hut)
            .unwrap()
            .building
            .pending_c4_detonation_for_test()
            .pending();
        if let Some(charge) = pending {
            let remaining = charge
                .timer()
                .remaining(scene.sim().test_parts().session.binary_frame() as i32);
            if !stopped {
                eprintln!("TANY actual plant atstep{step}, remaining{remaining}");
                commands.push(CommandEnvelope::new(
                    owner,
                    tick,
                    Command::Stop { entity_id: tanya },
                ));
                stopped = true;
            }
            // Ordinary input timed against the observed real fuse. The tank
            //turns naturally; no heading, head, timer or raw plane is assigned.
            if ordered.is_none() && remaining <= 15 {
                commands.push(CommandEnvelope::new(
                    owner,
                    tick,
                    Command::Move {
                        entity_id: victim,
                        target_rx: 80,
                        target_ry: 75,
                    },
                ));
                ordered = Some(step);
                eprintln!("ordinary victimMove step{step} remaining{remaining}");
            }
        }
        scene
            .runtime
            .advance_frame(
                &commands,
                crate::headless_scenario::SIM_TICK_MS,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let sim = scene.sim();
        let structural = sim
            .test_parts().map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(76, 75)
            .unwrap()
            .bridge_facts
            .has_structural_bridge();
        let raw = sim
            .test_parts().substrate
            .raw_cell_occupation
            .bits_at(RawCellKey::Real(76, 75), MovementLayer::Bridge);
        let actor = sim.entities().get(victim);
        let at = actor
            .and_then(AtCoordQuery::from_entity)
            .is_some_and(|q| q.matches(probe));
        let list = cell_object_list_location(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.test_parts().substrate.occupancy,
            &sim.test_parts().substrate.entities,
            &sim.test_parts().terrain_objects,
            sim.test_parts().map.resolved_terrain.as_ref(),
            CellObjectMember::Entity(victim),
        );
        if raw != 0 && at && list.is_some_and(|(p, _)| p != (76, 75)) {
            observed_claim = Some(step + 1);
            eprintln!("C4chain claimstep{} raw{raw:x} list{list:?}", step + 1);
        }
        if !structural {
            eprintln!(
                "C4collapse step{} victim{:?} ordered{ordered:?} claim{observed_claim:?}",
                step + 1,
                sim.entities()
                    .get_with_hot(victim)
                    .map(|(_, h)| (h.health().current(), h.status().is_object_alive()))
            );
            assert!(
                stopped && ordered.is_some() && observed_claim.is_some(),
                "ordinary C4/Move must admit a neighboring live deck claimant before the collapse"
            );
            assert!(sim
                .entities()
                .get_with_hot(victim)
                .is_none_or(|(_, h)| h.health().current() <= 0 && !h.status().is_object_alive()));
            let (hut, hut_hot) = sim.entities().get_with_hot(hut).unwrap();
            assert!(hut_hot.status().is_object_alive());
            assert_eq!(
                hut_hot.health().current(),
                health,
                "hut C4 expiry preserves the hut"
            );
            assert!(hut.building.pending_c4_detonation_for_test().pending().is_none());
            assert_eq!(sim.test_parts().map.pending_bridge_collapses.at(0), None);
            return;
        }
    }
    panic!("ordinary TANY C4 did not reach the selected bridge collapse");
}

#[test]
fn pending_bridge_cells_retain_order_duplicates_and_snapshot_state() {
    let mut sim = Simulation::with_seed(0);
    let empty_hash = sim.state_hash();
    let corrected = PendingBridgeCell {
        point: (76, 75),
        corrected_deck_level: Some(8),
    };
    let stock = PendingBridgeCell {
        corrected_deck_level: None,
        ..corrected
    };
    let signed_point = PendingBridgeCell {
        point: (-1, 12),
        corrected_deck_level: None,
    };
    sim.test_parts_mut().map.pending_bridge_collapses.append(stock);
    let stock_hash = sim.state_hash();
    sim.test_parts_mut().map.pending_bridge_collapses.clear();
    sim.test_parts_mut().map.pending_bridge_collapses.append(corrected);
    let corrected_hash = sim.state_hash();
    assert_ne!(
        corrected_hash, stock_hash,
        "captured height participates in the hash"
    );
    sim.test_parts_mut().map.pending_bridge_collapses.append(corrected);
    sim.test_parts_mut().map.pending_bridge_collapses.append(signed_point);
    assert_ne!(sim.state_hash(), corrected_hash);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "bridge", 0);
    let saved = crate::sim::snapshot::GameSnapshot::load(&bytes).unwrap();
    assert_eq!(
        saved.sim.test_parts().map.pending_bridge_collapses.at(0),
        Some(corrected)
    );
    assert_eq!(
        saved.sim.test_parts().map.pending_bridge_collapses.at(1),
        Some(corrected)
    );
    assert_eq!(
        saved.sim.test_parts().map.pending_bridge_collapses.at(2),
        Some(signed_point)
    );
    assert_eq!(saved.sim.test_parts().map.pending_bridge_collapses.at(3), None);
    sim.test_parts_mut().map.pending_bridge_collapses.clear();
    assert_eq!(sim.state_hash(), empty_hash);
}
