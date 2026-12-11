//! Stock DESO overlap at the Cell487CE0 -> Cell487CB0 -> Foot4DA604 boundary.
//!
//! Original field/Foot/concrete-DOG receiver controls are retained in
//! tools/spatial_oracle/radiation_overlap.json. These tests join that numeric
//! boundary to stock Guard/self-shot admission, later pulses and persistence.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::WeaponSlot;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::world::{FrameEffects, SimFrameOutput, Simulation, TickLane};
use crate::util::save_codec;

const CENTERS: [(u16, u16); 3] = [(17, 24), (31, 24), (24, 17)];
const DOG_CELL: (u16, u16) = (24, 24);

fn advance(sim: &mut Simulation, rules: &RuleSet) -> SimFrameOutput {
    let commands = sim.take_due_commands();
    let output = sim
        .advance_app_frame(
            &commands,
            rules,
            33,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("ordinary DESO overlap frame");
    assert!(output.tick.frame_committed);
    output
}

fn create_overlap(rules: &RuleSet, count: usize, dog_cell: (u16, u16)) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 31, 64);
    let mut desos = Vec::new();
    for (index, &(rx, ry)) in CENTERS[..count].iter().enumerate() {
        let id = sim
            .spawn_object("DESO", "Americans", rx, ry, 0, rules)
            .unwrap();
        let actor = sim.test_parts_mut().substrate.entities.get_mut(id).unwrap();
        actor.mission_leaf.set_infantry_doing_verified(27).unwrap();
        let frame = 13 + index as u32;
        actor.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Guard),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: frame,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(frame),
        });
        desos.push(id);
    }
    sim.test_parts_mut().session.set_binary_frame_for_test(13);
    assert!(sim.test_parts().radiation.is_empty());
    // Separate ordinary frames retain the native compacting-Bullet skip rule:
    // no second adjacent Inviso Bullet can lose its first AI behind retirement.
    // All three fields predate16 and their first level-decay timer remains90.
    for frame in 13..=15 {
        assert_eq!(sim.test_parts().session.binary_frame(), frame);
        let output = advance(&mut sim, rules);
        let parts = sim.test_parts();
        let index = (frame - 13) as usize;
        let shots: Vec<_> = output
            .fire_events
            .iter()
            .filter(|shot| {
                desos.contains(&shot.attacker_id)
                    && parts.interner.resolve(shot.weapon_id) == "RadEruptionWeapon"
            })
            .collect();
        if index < count {
            assert_eq!(shots.len(), 1, "one first Guard shot on frame{frame}");
            assert_eq!(shots[0].attacker_id, desos[index]);
            assert_eq!(shots[0].weapon_slot, WeaponSlot::Secondary);
            assert_eq!(
                shots[0].target,
                TargetKind::Cell(CENTERS[index].0, CENTERS[index].1)
            );
            assert!(
                parts.radiation.site_at(CENTERS[index]).is_some(),
                "the real Bullet must create its site before frame16"
            );
        } else {
            assert!(shots.is_empty());
        }
    }
    {
        let parts = sim.test_parts();
        assert_eq!(parts.session.binary_frame(), 16);
        assert_eq!(parts.radiation.sites().count(), count);
        for center in &CENTERS[..count] {
            let site = parts.radiation.site_at(*center).unwrap();
            assert_eq!(site.level(), 500);
            assert_eq!(site.radius_leptons(), 2688);
        }
    }
    // Admit the fresh target after all direct self-shot damage has completed.
    // Field geometry and stock DOG health are the native comparison inputs.
    let dog = sim
        .spawn_object("DOG", "Americans", dog_cell.0, dog_cell.1, 0, rules)
        .unwrap();
    assert_eq!(
        sim.test_parts()
            .substrate
            .entities
            .get(dog)
            .unwrap()
            .health
            .current(),
        100
    );
    (sim, dog)
}

/// FootClass::AI @ 0x004DA5DE..0x004DA629 reads CellClass's combined F0
/// once, then converts/scales it for one direct receiver call. The native
/// two-site boundary here emits 11 damage; scaling the two sites separately
/// loses a point. Both fields come from real deployed DESO Guard/Bullet AI.
#[test]
fn overlapping_stock_fields_apply_one_combined_damage_packet() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let native = crate::test_fixture::json("tools/spatial_oracle/radiation_overlap.json");
    let row = native["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "two_sites")
        .unwrap();
    let sample = row["stages"][1]["samples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|sample| sample["cell"] == serde_json::json!([24, 31]))
        .unwrap();
    let (mut sim, dog) = create_overlap(&fixture.rules, 2, (24, 31));
    advance(&mut sim, &fixture.rules);
    assert_eq!(
        sim.test_parts()
            .substrate
            .entities
            .get(dog)
            .unwrap()
            .health
            .current(),
        100 - sample["base_damage"].as_i64().unwrap() as i32,
        "the stock aggregate reaches one concrete Infantry receiver"
    );
}

/// RadSiteClass::Load @ 0x0065B3F7..0x0065B40F retains the saved field
/// and source but restarts both decay clocks with duration zero. The first
/// ordinary resumed frame must therefore apply a level and light step.
#[test]
fn saved_deso_fields_decay_on_the_first_resumed_frame() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    let (sim, dog) = create_overlap(&rules, 3, DOG_CELL);
    let (frame, field, before) = {
        let parts = sim.test_parts();
        (
            parts.session.binary_frame(),
            parts.radiation.cell_level(DOG_CELL).to_bits(),
            parts.radiation.site_at(CENTERS[0]).unwrap().clone(),
        )
    };
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "DESO load", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    loaded.restore_after_snapshot_load().unwrap();
    // PreparedLoad reattaches these skipped map/rule caches before resuming.
    loaded.rebuild_caches_after_load(
        sim.test_parts().map.resolved_terrain.clone().unwrap(),
        sim.terrain_speed_config().clone(),
        &rules,
    );
    loaded.resolve_type_handles(&rules);
    {
        let parts = loaded.test_parts();
        assert_eq!(parts.radiation.cell_level(DOG_CELL).to_bits(), field);
        let site = parts.radiation.site_at(CENTERS[0]).unwrap();
        assert_eq!(site.remaining(), before.remaining());
        assert_eq!(site.light_source(), before.light_source());
        assert_eq!(
            site.level_timer(),
            crate::sim::timer::CdTimer::started(frame as i32, 0)
        );
    }

    let output = advance(&mut loaded, &rules);
    let parts = loaded.test_parts();
    let site = parts.radiation.site_at(CENTERS[0]).unwrap();
    assert_eq!(site.remaining(), before.remaining() - 1);
    assert_eq!(
        site.level_timer(),
        crate::sim::timer::CdTimer::started(frame as i32, rules.radiation.level_delay)
    );
    assert!(site.light_source().unwrap().intensity < before.light_source().unwrap().intensity);
    let changed: Vec<_> = output
        .lighting_events
        .iter()
        .filter_map(|event| match event {
            crate::sim::light_sources::LightingEvent::Radiation {
                site: _,
                center,
                source: Some(_),
            } => Some(*center),
            _ => None,
        })
        .collect();
    assert_eq!(changed, CENTERS.into_iter().rev().collect::<Vec<_>>());

    // The first decrement uses the same stored fields and reverse order as
    // the original first-decay control; the load advances that step to16.
    let native = crate::test_fixture::json("tools/spatial_oracle/radiation_overlap.json");
    let decay = native["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "overlap_first_decay")
        .unwrap();
    let sample = &decay["stages"].as_array().unwrap().last().unwrap()["samples"][0];
    assert_eq!(sample["cell"], serde_json::json!([DOG_CELL.0, DOG_CELL.1]));
    assert_eq!(
        format!("{:016x}", parts.radiation.cell_level(DOG_CELL).to_bits()),
        sample["level_bits"]
    );
    assert_eq!(
        parts.substrate.entities.get(dog).unwrap().health.current(),
        100 - sample["base_damage"].as_i64().unwrap() as i32
    );
}

#[test]
fn stock_dog_survives_first_pulse_from_three_real_deso_fields() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    let dog_type = rules.object("DOG").unwrap();
    assert_eq!(dog_type.strength, 100);
    assert!(!dog_type.immune_to_radiation);
    assert_eq!(rules.radiation.application_delay, 16);
    assert_eq!(rules.weapon("RadEruptionWeapon").unwrap().rad_level, 500);
    assert_eq!(
        rules.warhead("RadEruptionWarhead").unwrap().cell_spread_f64,
        10.0
    );
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/radiation_overlap.json",
    ))
    .unwrap();
    assert_eq!(native["schema_version"], 1);
    for (count, name) in [(1, "one_site"), (2, "two_sites"), (3, "three_sites")] {
        let field = native["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap();
        let receiver = native["concrete_receivers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap();
        assert_eq!(receiver["strength"], dog_type.strength);
        assert_eq!(receiver["base_damage"], field["base_damage"]);
        assert_eq!(receiver["alive"], true);
        assert_eq!(receiver["limbo"], false);
        assert_eq!(receiver["rng_unchanged"], true);
        for address in ["00517FA0", "004D7330", "00701900", "005F5390", "00489180"] {
            assert!(
                receiver["calls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|call| call == address)
            );
        }
        let expected_health = receiver["health"].as_i64().unwrap() as i32;
        let (mut sim, dog) = create_overlap(&rules, count, DOG_CELL);
        let expected_bits = u64::from_str_radix(field["level_bits"].as_str().unwrap(), 16).unwrap();
        assert_eq!(
            sim.test_parts().radiation.cell_level(DOG_CELL).to_bits(),
            expected_bits,
            "{name}: original Cell487CE0 accumulation stores"
        );
        assert_eq!(
            sim.test_parts()
                .radiation
                .damaging_level(DOG_CELL, rules.radiation.level_max),
            field["cell_damaging_level"].as_i64().unwrap() as i32
        );
        advance(&mut sim, &rules);
        let health = sim
            .test_parts()
            .substrate
            .entities
            .get(dog)
            .map(|actor| actor.health.current());
        assert_eq!(
            health,
            Some(expected_health),
            "{count} native-overlapping stock fields"
        );
        if count == 3 {
            while sim.test_parts().session.binary_frame() < 32 {
                advance(&mut sim, &rules);
                assert_eq!(
                    sim.test_parts()
                        .substrate
                        .entities
                        .get(dog)
                        .unwrap()
                        .health
                        .current(),
                    expected_health,
                    "the survivor is not hit between application boundaries"
                );
            }
            advance(&mut sim, &rules);
            assert!(
                sim.test_parts()
                    .substrate
                    .entities
                    .get(dog)
                    .is_none_or(|actor| actor.health.current() <= 0),
                "the next pulse kills the one-HP survivor through the real receiver"
            );
        }
    }
}

/// Numeric state persistence only: the exact field produced by real shots is
/// round-tripped through its existing serde and hashed by the world owner.
/// This deliberately does not exercise or claim saved-game loading parity.
#[test]
fn overlapping_stock_fields_preserve_serialized_bits_hash_and_decay() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    let (scene, _) = create_overlap(&rules, 3, DOG_CELL);
    let bytes = save_codec::serialize(scene.test_parts().radiation).unwrap();
    let mut reference = Simulation::with_seed(0);
    *reference.test_parts_mut().radiation = scene.test_parts().radiation.clone();
    let mut restored = Simulation::with_seed(0);
    *restored.test_parts_mut().radiation = save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.state_hash(), reference.state_hash());
    let before_decay = reference.test_parts().radiation.cell_level(DOG_CELL).to_bits();
    let initial_hash = reference.state_hash();
    // The actual sites were activated on13/14/15. Their first90-frame decay
    // deadlines are therefore103/104/105. Use the unchanged production owner.
    let terrain = scene.test_parts().map.resolved_terrain.clone();
    for frame in 16..110 {
        for world in [&mut reference, &mut restored] {
            world.test_parts_mut().radiation.tick_decay(
                frame,
                &rules,
                terrain.as_ref(),
                &mut crate::sim::light_sources::LightingSources::default(),
            );
        }
        assert_eq!(
            save_codec::serialize(restored.test_parts().radiation).unwrap(),
            save_codec::serialize(reference.test_parts().radiation).unwrap(),
            "retained cell bits/site timers after frame{frame}"
        );
        assert_eq!(
            restored.state_hash(),
            reference.state_hash(),
            "numeric-state hash continuation frame{frame}"
        );
    }
    assert_ne!(
        reference.test_parts().radiation.cell_level(DOG_CELL).to_bits(),
        before_decay,
        "the comparison must execute real field decay"
    );
    assert_ne!(
        reference.state_hash(),
        initial_hash,
        "the existing world hash must observe changed radiation state"
    );
}
