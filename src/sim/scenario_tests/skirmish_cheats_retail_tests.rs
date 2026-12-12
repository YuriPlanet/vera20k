use crate::rules::ruleset::RuleSet;
use crate::sim::find_nearby_cell::RADIUS_HARD_CAP;
use crate::sim::skirmish_cheats::*;

#[test]
#[ignore = "slow; CI runs it"]
fn spawn_keeps_the_vehicle_when_other_classes_share_its_rules_id() {
    let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut scene = crate::headless_scenario::load(&retail, "Hills.mmx", 17).unwrap();
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=DUAL\n[InfantryTypes]\n0=DUAL\n[BuildingTypes]\n0=DUAL\n[DUAL]\nStrength=100\nSpeedType=Track\n",
    )).unwrap();
    let sim = &mut scene.runtime.simulation;
    let command = SkirmishCheat::Spawn {
        type_id: "dual".into(),
        count: 1,
    };
    assert_eq!(
        sim.apply_skirmish_cheat(&command, &rules),
        Ok(CheatEffect::Spawned {
            placed: 1,
            requested: 1,
            type_id: "DUAL".into()
        })
    );
    assert!(sim.entities().iter_with_hot().any(|(_, e, hot)| hot.status().is_live_on_map(hot.is_alive())
        && sim.resolve(e.type_ref()) == "DUAL"
        && e.category() == crate::map::entities::EntityCategory::Unit));
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_retail_skirmish_spawns_kirovs_aircraft_ships_and_infantry() {
    use crate::map::entities::EntityCategory;
    use crate::rules::terrain_rules::LandType;
    let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut scene = crate::headless_scenario::load(&retail, "Pacific.mmx", 17).unwrap();
    let sim = &mut scene.runtime.simulation;
    let owner = sim.test_parts().session.current_house().unwrap();
    let before = sim
        .entities()
        .values()
        .map(|e| e.stable_id())
        .max()
        .unwrap_or(0);
    let units = [
        ("ZEP", 100, EntityCategory::Unit),
        ("ORCA", 1, EntityCategory::Aircraft),
        ("SUB", 2, EntityCategory::Unit),
        ("E1", 3, EntityCategory::Infantry),
    ];
    for (id, count, _) in units {
        let command = SkirmishCheat::Spawn {
            type_id: id.into(),
            count,
        };
        assert_eq!(
            sim.apply_skirmish_cheat(&command, &scene.runtime.resources.rules),
            Ok(CheatEffect::Spawned {
                placed: count,
                requested: count,
                type_id: id.into()
            }),
            "{id}"
        );
    }
    scene
        .runtime
        .advance_frame(
            &[],
            67,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::empty(),
        )
        .unwrap();
    let sim = &scene.runtime.simulation;
    let terrain = sim.resolved_terrain().unwrap();
    for (id, count, category) in units {
        let members = sim.entities().iter_with_hot().filter(|&(_, e, hot)| {
            e.stable_id() > before
                && e.owner() == owner
                && hot.status().is_live_on_map(hot.is_alive())
                && e.category() == category
                && sim.resolve(e.type_ref()) == id
        });
        let cells: std::collections::BTreeSet<_> = members
            .map(|(_, e, _)| (e.position.rx(), e.position.ry()))
            .collect();
        assert_eq!(cells.len(), usize::from(count), "{id}");
        if id == "SUB" {
            assert!(
                cells
                    .iter()
                    .all(|&(x, y)| terrain.cell(x, y).unwrap().land_type
                        == LandType::Water.as_index())
            );
        }
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_retail_skirmish_grants_credits_reveals_the_map_and_places_200_rhinos() {
    let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut scene = crate::headless_scenario::load(&retail, "Hills.mmx", 17).unwrap();
    use crate::sim::replay::{REPLAY_VERSION, ReplayHeader, ReplayLog, ReplayRunner};
    let mut playback = crate::sim::runtime::SimRuntime {
        simulation: scene.runtime.simulation.clone(),
        resources: scene.runtime.resources.clone(),
    };
    let mut log = ReplayLog::new(ReplayHeader {
        version: REPLAY_VERSION,
        tick_hz: 15,
        seed: 17,
        rules_hash: scene.runtime.resources.rules.simulation_config_hash(),
        map_name: scene.sim().session().map_name().into(),
        pixel_conversion_bounds: scene.sim().session().pixel_conversion_bounds(),
    });
    let sim = &mut scene.runtime.simulation;
    let rules = &scene.runtime.resources.rules;
    let owner = sim.test_parts_mut().session.current_house().unwrap();
    let credits = sim.test_parts_mut().houses[&owner].economy().credits();
    assert_eq!(
        log.apply_skirmish_cheat(sim, rules, SkirmishCheat::Money(10000)),
        Ok(CheatEffect::Money(10000))
    );
    assert_eq!(sim.test_parts_mut().houses[&owner].economy().credits(), credits + 10000);
    let mut frame = scene
        .runtime
        .advance_frame(
            &[],
            67,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::empty(),
        )
        .unwrap();
    let admitted = frame.take_admitted_commands();
    log.record_tick(frame.tick.tick, admitted, frame.tick.state_hash);
    let sim = &mut scene.runtime.simulation;
    let rules = &scene.runtime.resources.rules;
    assert_eq!(
        log.apply_skirmish_cheat(sim, rules, SkirmishCheat::SpySat),
        Ok(CheatEffect::SpySat)
    );
    assert!(sim.test_parts().houses[&owner].map_is_clear());
    let before = sim
        .entities()
        .values()
        .map(|e| e.stable_id())
        .max()
        .unwrap_or(0);
    assert_eq!(
        log.apply_skirmish_cheat(
            sim,
            rules,
            SkirmishCheat::Spawn {
                type_id: "htnk".into(),
                count: 200
            }
        ),
        Ok(CheatEffect::Spawned {
            placed: 200,
            requested: 200,
            type_id: "HTNK".into()
        }),
    );
    let cells: std::collections::BTreeSet<_> = sim
        .entities()
        .iter_with_hot()
        .filter(|&(_, e, hot)| {
            e.stable_id() > before
                && e.owner() == owner
                && sim.resolve(e.type_ref()) == "HTNK"
                && hot.status().is_live_on_map(hot.is_alive())
        })
        .map(|(_, e, _)| (e.position.rx(), e.position.ry()))
        .collect();
    assert_eq!(cells.len(), 200);
    // The recorded legacy spawn above still starts at the base. Aim across
    // Hills at another player's unused starting cell and replay both orders.
    let base = sim.test_parts().houses[&owner].base_center().unwrap();
    let target = *sim
        .test_parts().session
        .mp_start_waypoints()
        .values()
        .find(|&&(x, y)| x.abs_diff(base.0).max(y.abs_diff(base.1)) > RADIUS_HARD_CAP)
        .unwrap();
    let spawn_at = |cell| SkirmishCheat::SpawnAt {
        type_id: "HTNK".into(),
        count: 1,
        cell,
    };
    let unchanged = sim.state_hash();
    assert_eq!(
        log.apply_skirmish_cheat(sim, rules, spawn_at((u16::MAX, u16::MAX))),
        Err("VERA:CheatPointAtMap")
    );
    assert_eq!(sim.state_hash(), unchanged);
    assert_eq!(
        log.apply_skirmish_cheat(sim, rules, spawn_at(target)),
        Ok(CheatEffect::Spawned {
            placed: 1,
            requested: 1,
            type_id: "HTNK".into()
        })
    );
    assert!(sim.entities().iter_with_hot().any(|(_, e, hot)| e.owner() == owner
        && hot.status().is_live_on_map(hot.is_alive())
        && sim.resolve(e.type_ref()) == "HTNK"
        && (e.position.rx(), e.position.ry()) == target));
    let saved = serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
    ReplayRunner::run_runtime(&mut playback, &saved, 67).unwrap();
    assert_eq!(playback.simulation.state_hash(), sim.state_hash());
}
