//! Save/load boundaries in the ordinary physical FV bridge-collapse chain.
use super::{AmbientAnims, command_paid_fv, prepared_paid_scene};
use crate::headless_scenario::{HeadlessScenario, SIM_TICK_MS};
use crate::rules::mission_data::MissionType;
use crate::sim::mission::MissionId;
use crate::sim::scenario_tests::world::bridge_test_evidence::{
    assert_navigation_fields_equal, navigation_authority, rebuilt_graphs, restored_retail,
    retail_anytown_map_bytes, save_scene,
};
use crate::sim::world::sim_state_access::rng_state;
use crate::sim::world::{Simulation, TickLane};
use crate::util::save_codec;
use serde_json::{Value, json};

fn authority(sim: &Simulation, source: u64, expected_load: bool) -> Value {
    let actor = sim
        .test_parts()
        .substrate
        .entities
        .get(source)
        .unwrap()
        .clone();
    let mut hot = sim.test_parts().substrate.entities.hot_of(source).unwrap();
    if expected_load {
        // Unit/Foot Load executes FootClass::Load's audio-reset tail
        // @ 0x004DB60D..0x004DB624, rebuilding Foot+0x544 and clearing the
        // logical MoveSound latch/countdown at +0x53C/+0x540. Compare the
        // saved authority with the original post-Load fields.
        hot.clear_move_sound_for_test();
    }
    let bullets: Vec<_> = sim
        .test_parts()
        .projectiles
        .iter()
        .map(|(_, bullet)| {
            let mut bullet = bullet.clone();
            if expected_load {
                // Original Bullet Load46AE9C..46AEB0 restarts the timer;
                // the remaining saved guidance, launch and fuse state survives.
                bullet
                    .arm_timer_mut_for_test()
                    .start(sim.test_parts().session.binary_frame() as i32, 0);
            }
            json!({"state":bullet,"in_logic":sim.in_logic_vector(bullet.id())})
        })
        .collect();
    let damage_fires = crate::util::sparse::Sparse::from_value(
        *sim.test_parts().substrate.entities.damage_fires(source),
    );
    let entities = &sim.test_parts().substrate.entities;
    let voxel_recoil = entities
        .voxel_recoil_slot_at(entities.slot_of(source).unwrap())
        .as_deref();
    let gattling =
        crate::util::sparse::Sparse::from_value(*entities.gattling(source));
    let rare_links = crate::util::sparse::Sparse::from_value(*entities.rare_links(source));
    json!({
        "actor":actor,"actor_hot":crate::util::sha256::sha256_hex(&save_codec::serialize(&crate::sim::game_entity::GameEntityWireRef::from_parts(&actor, hot, entities.cloak(source), &damage_fires, voxel_recoil, entities.rocking(source), entities.berserk(source), entities.low_bridge_tube_slot_at(entities.slot_of(source).unwrap()).as_deref(), &gattling, entities.flight_attitude(source), entities.kratos_aircraft_attitude_slot_at(entities.slot_of(source).unwrap()).as_deref(), &rare_links, entities.invulnerability_slot_at(entities.slot_of(source).unwrap()).as_ref(), entities.foot_air_slot_at(entities.slot_of(source).unwrap()).as_deref(), entities.parasite(source), entities.production_start_price(source), entities.nominal_survivor(source))).unwrap()),
        "actor_in_logic":sim.in_logic_vector(actor.stable_id()),
        "bullets":bullets,
        "anims":sim.test_parts().substrate.anims.iter().map(|(_, anim)|
            json!({"state":anim,"in_logic":sim.in_logic_vector(anim.stable_id()),
                "building_slot":anim.building_slot(),"damage_fire_slot":anim.damage_fire_slot()})
        ).collect::<Vec<_>>(),
        "logic":sim.test_parts().substrate.logic.snapshot(),"display":sim.test_parts().substrate.display,
        "pending_delete":sim.test_parts().substrate.pending_delete.object_ids(),
        "native_id_cursor":sim.test_parts().native_unique_ids.as_ref().unwrap().current_raw(),
        "next_stable_id":sim.next_stable_object_id(),
        "clock":[sim.test_parts().session.tick(), u64::from(sim.test_parts().session.binary_frame())],
        "bridge_authority":crate::util::sha256::sha256_hex(
            &save_codec::serialize(&sim.test_parts().map.bridge_state).unwrap()),
        "cell_memberships":crate::util::sha256::sha256_hex(
            &save_codec::serialize(&sim.test_parts().substrate.occupancy).unwrap()),
    })
}

fn transient_ids(sim: &Simulation, ambient: &AmbientAnims) -> Vec<u64> {
    sim.test_parts()
        .projectiles
        .iter()
        .map(|(id, _)| *id)
        .chain(
            sim.test_parts()
                .substrate
                .anims
                .iter()
                .filter(|(id, _)| !ambient.contains(id))
                .map(|(id, _)| *id),
        )
        .collect()
}

fn settled(sim: &Simulation, source: u64, ambient: &AmbientAnims) -> bool {
    let entities = sim.entities();
    let (actor, hot) = entities.get_with_hot(source).unwrap();
    hot.attack_target().target().is_none()
        && actor.navigation.nav_com().is_none()
        && actor
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .is_some_and(|drive| drive.destination().is_none() && drive.head_to().is_none())
        && hot.mission().current() == MissionId::from_known(MissionType::Guard)
        && hot.mission().queued() == MissionId::NONE
        && transient_ids(sim, ambient).is_empty()
        && sim.test_parts().substrate.pending_delete.is_empty()
}

struct Checkpoint {
    name: &'static str,
    bytes: Vec<u8>,
    authority: Value,
    navigation: Value,
    transients: Vec<u64>,
    collapsed: bool,
}

fn checkpoint(
    scene: &HeadlessScenario,
    source: u64,
    ambient: &AmbientAnims,
    name: &'static str,
) -> Checkpoint {
    let sim = scene.sim();
    eprintln!(
        "FV restore checkpoint {name} before frame{}",
        sim.test_parts().session.binary_frame()
    );
    Checkpoint {
        name,
        bytes: save_scene(scene, name),
        authority: authority(sim, source, true),
        navigation: navigation_authority(
            sim,
            (48..=59).flat_map(|y| (84..=90).map(move |x| (x, y))),
        ),
        transients: transient_ids(sim, ambient),
        collapsed: sim
            .test_parts()
            .map
            .overlay_grid
            .as_ref()
            .unwrap()
            .cell(87, 54)
            .overlay_id
            == Some(232),
    }
}

/// Stock `[CombatDamage] BridgeStrength=1500` admits this 25-damage hit only
/// when the area-damage roll `RandomRanged(1, BridgeStrength)` @ 0x0065C7E0
/// (caller 0x0048A29F, `CMP EAX, damage; JGE` skip at 0x0048A2A4) is below 25,
/// so whether the stock bridge falls within the run depends on which Scenario
/// words reach the impacts. The v26 native packet collapsed at Logic 32 (roll
/// 10) only under its captured outside-call schedule; the current scene's
/// outside producers draw a different schedule and the original admission
/// rejects both stock hits (#2260). A stock-strength restore test therefore
/// tested the outside schedule, not save/load, and is retired.
///
/// RulesClass::ReadCombatDamage @ 0x0066CD66..0x0066CD86 reads this live map
/// layer over the stock value. With strength 1, RandomRanged(1, 1) returns 1
/// without drawing (`JZ` at 0x0065C7EF), so the first impact admits; the rest
/// of the original map is unchanged.
#[test]
#[ignore = "requires physical Anytown and retail TEMPERATE assets"]
fn retail_fv_pursuit_missiles_collapse_and_guard_survive_restore_with_map_strength_one() {
    let directory =
        crate::map::source::test_support::TestDirectory::new("fv-pursuit-bridge-strength-one");
    let mut bytes = retail_anytown_map_bytes();
    bytes.extend_from_slice(b"\r\n[CombatDamage]\r\nBridgeStrength=1\r\n");
    directory.write("XMP03T4.MAP", &bytes);
    let map_path = directory.path().join("XMP03T4.MAP");
    let pristine = {
        let (healthy, _) = prepared_paid_scene("healthy", Some(&map_path));
        healthy
            .sim()
            .test_parts()
            .map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .clone()
    };
    let (mut scene, ambient) = prepared_paid_scene("damaged", Some(&map_path));
    assert_eq!(
        scene.runtime.resources.rules.bridge_rules.strength, 1,
        "production map layer BridgeStrength"
    );
    // The v26 damaged case's declared seed 31 and FV coordinate; the
    // collapse no longer depends on the Scenario words the impacts draw.
    let source = command_paid_fv(&mut scene, [22400, 12414, 416], 31, 3);
    let mut checkpoints = Vec::new();
    for _ in 0..96 {
        let output = scene
            .runtime
            .advance_frame(
                &[],
                SIM_TICK_MS,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let sim = scene.sim();
        let entities = sim.entities();
        let actor = entities.get(source).unwrap();
        let name = match checkpoints.len() {
            0 if entities.attack_target_of(source).is_some()
                && actor.navigation.nav_com().is_some()
                && actor
                    .locomotor
                    .as_ref()
                    .and_then(|l| l.selected_drive_runtime())
                    .and_then(|r| r.retained())
                    .is_some_and(|drive| {
                        drive.destination().is_some()
                            && drive.head_to().is_some()
                            && drive.track_valid()
                    }) =>
            {
                Some("pursuing")
            }
            1 if sim
                .test_parts()
                .projectiles
                .iter()
                .filter(|(_, bullet)| bullet.source_id() == source && bullet.guidance().is_some())
                .count()
                == 2 =>
            {
                Some("both_missiles")
            }
            2 if output.tick.bridge_state_changed
                && entities.attack_target_of(source).is_none()
                && sim
                    .test_parts()
                    .map
                    .overlay_grid
                    .as_ref()
                    .unwrap()
                    .cell(87, 54)
                    .overlay_id
                    == Some(232) =>
            {
                Some("collapsed")
            }
            3 if settled(sim, source, &ambient) => Some("drained_guard"),
            _ => None,
        };
        if let Some(name) = name {
            checkpoints.push(checkpoint(&scene, source, &ambient, name));
        }
        if checkpoints.len() == 4 {
            break;
        }
    }
    assert_eq!(
        checkpoints.iter().map(|c| c.name).collect::<Vec<_>>(),
        ["pursuing", "both_missiles", "collapsed", "drained_guard"]
    );

    for saved in checkpoints {
        // Both loads receive the same live process input. Native Scenario Load
        // reseeds to zero; Main/MapGen retain the process cursors. Neither these
        // streams nor rebuilt hierarchy IDs must match an uninterrupted future.
        let first = restored_retail(&scene, &pristine, &saved.bytes);
        let mut second = restored_retail(&scene, &pristine, &saved.bytes);
        for restored in [&first, &second] {
            assert_eq!(
                authority(restored, source, false),
                saved.authority,
                "{} restored authority",
                saved.name
            );
            assert_navigation_fields_equal(
                &navigation_authority(
                    restored,
                    (48..=59).flat_map(|y| (84..=90).map(move |x| (x, y))),
                ),
                &saved.navigation,
                saved.name,
            );
            assert_eq!(
                restored.test_parts().scenario_rng.logical_state(),
                crate::sim::rng::SimRng::new(0).logical_state()
            );
            assert_eq!(
                restored.test_parts().main_rng.logical_state(),
                scene.sim().test_parts().main_rng.logical_state()
            );
            assert_eq!(
                restored.test_parts().mapgen_rng.logical_state(),
                scene.sim().test_parts().mapgen_rng.logical_state()
            );
        }
        assert_eq!(
            first.state_hash(),
            second.state_hash(),
            "{} independent loads",
            saved.name
        );
        assert_eq!(
            rng_state(
                &first.test_parts().scenario_rng,
                &first.test_parts().main_rng,
                &first.test_parts().mapgen_rng
            ),
            rng_state(
                &second.test_parts().scenario_rng,
                &second.test_parts().main_rng,
                &second.test_parts().mapgen_rng
            )
        );
        assert!(
            rebuilt_graphs(&first) == rebuilt_graphs(&second),
            "{} rebuilt graphs",
            saved.name
        );
        let live = std::mem::replace(&mut scene.runtime.simulation, first);
        for frame in 0..64 {
            for _ in 0..2 {
                scene
                    .runtime
                    .advance_frame(
                        &[],
                        SIM_TICK_MS,
                        TickLane::Ordinary,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
                std::mem::swap(&mut scene.runtime.simulation, &mut second);
            }
            assert_eq!(
                scene.sim().state_hash(),
                second.state_hash(),
                "{} restored future{frame}",
                saved.name
            );
            assert_eq!(
                scene.sim().rng_state(),
                rng_state(
                    &second.test_parts().scenario_rng,
                    &second.test_parts().main_rng,
                    &second.test_parts().mapgen_rng
                ),
                "{} restored RNG{frame}",
                saved.name
            );
            assert_eq!(
                authority(scene.sim(), source, false),
                authority(&second, source, false),
                "{} selected future{frame}",
                saved.name
            );
        }
        // A pre-collapse load can change later damage admission. Require the
        // saved missiles/effects to retire, without forcing a new collapse.
        for id in saved.transients {
            assert!(scene.sim().test_parts().projectiles.get(id).is_none());
            assert!(scene.sim().test_parts().substrate.anims.get(id).is_none());
            assert!(
                !scene
                    .sim()
                    .test_parts()
                    .substrate
                    .logic
                    .snapshot()
                    .contains(&id)
            );
            assert!(
                !scene
                    .sim()
                    .test_parts()
                    .substrate
                    .pending_delete
                    .contains_object(&id)
            );
        }
        if saved.collapsed {
            assert!(
                settled(scene.sim(), source, &ambient),
                "{} restored cleanup",
                saved.name
            );
        }
        assert!(
            rebuilt_graphs(scene.sim()) == rebuilt_graphs(&second),
            "{} graph futures",
            saved.name
        );
        // Retain the same process donor for the next checkpoint pair.
        scene.runtime.simulation = live;
    }
}
