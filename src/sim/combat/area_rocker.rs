//! AreaDamage489B49..489E87: post-receiver, live-cell rocker producer.
//! The transaction owner retains its original source and pre-receiver layer.
//! Native arithmetic/argument controls: tools/projectile_oracle/area_rocker.json.

use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::combat::RAD_NO_ATTACKER;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::map::bridge_topology::ListLayer;
use crate::sim::movement::ground_pose;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rocking::{RockerImpulse, apply_rocker_impulse};
#[cfg(all(test, any(tests_sim_combat_a_c, tests_sim_combat_d_z)))]
use crate::sim::world::Simulation;
use crate::sim::world::effective_shared_cell_dummy;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, X87Chop53 as X, X87Ordering, sqrt_approx_f32,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct AreaRockerInput {
    pub impact: ProjectileCoord,
    pub cell: (u16, u16),
    pub damage: i32,
    pub source_id: u64,
    pub list_layer: ListLayer,
}

//489B49..81: signed damage, original0.01 double, cap4, binary64 spill.
// Phobos `Ext/WarheadType/Hooks.cpp:412-424` (0x489B49, size 0xA, return
// 0x489B53) replaces the `fild` + `fmul` pair with a binary64
// override/multiplier calculation and loads it into x87 before the same 4.0 cap.
fn force(damage: i32, warhead: &WarheadType, phobos: bool) -> NativeF64Bits {
    if phobos {
        let base = f64::from(warhead.rocker_amplitude_override().unwrap_or(damage));
        let scale = 0.01_f64 * warhead.rocker_amplitude_multiplier();
        let rocker = base * scale;
        // Phobos Parser<double> narrows through binary32, so an extreme finite
        // value can reach the hook as infinity and multiply zero into NaN.
        // Native 0x489B53 caps +infinity to 4.0; 0x489B99 rejects unordered
        // and -infinity at the 0.2 gate. Keep the spilled value finite here,
        // because the stock x87 path cannot load non-finite operands.
        let capped = if rocker.is_nan() || rocker == f64::NEG_INFINITY {
            0.0_f64
        } else if rocker < 4.0 {
            rocker
        } else {
            4.0_f64
        };
        return NativeF64Bits::from_bits(capped.to_bits());
    }
    let scaled = X::mul(
        X::load_i32(damage),
        X::load_f64(NativeF64Bits::from_bits(0x3f84_7ae1_47ae_147b)).unwrap(),
    );
    let cap = NativeF64Bits::from_bits(0x4010_0000_0000_0000);
    if X::compare(scaled, X::load_f64(cap).unwrap()) == X87Ordering::Less {
        X::store_f64(scaled).expect("finite area rocker force")
    } else {
        cap
    }
}

///489C6F..489DFB: source-relative point only for the impact cell.
fn center_point(position: [i32; 3], source: [i32; 3]) -> [i32; 3] {
    let delta = std::array::from_fn::<_, 3, _>(|axis| {
        X::store_f32(X::load_i32(source[axis].wrapping_sub(position[axis])))
            .expect("finite area rocker component")
    });
    let [x, y, z] = delta.map(|word| X::load_f32(word).unwrap());
    let squared = X::add(X::add(X::mul(x, x), X::mul(y, y)), X::mul(z, z));
    //489CE5 spills a double before the shared Sqrt_Approx4CAC40 call.
    let squared = X::load_f64(X::store_f64(squared).unwrap()).unwrap();
    let distance = X::load_f32(sqrt_approx_f32(squared).unwrap()).unwrap();
    let zero = X::compare(distance, X::load_i32(0)) == X87Ordering::Equal;
    std::array::from_fn(|axis| {
        let component = X::load_f32(delta[axis]).unwrap();
        let normalized = if zero {
            delta[axis]
        } else {
            X::store_f32(X::div(component, distance).unwrap()).unwrap()
        };
        let scaled = X::store_f32(X::mul(
            X::load_f32(normalized).unwrap(),
            X::load_f32(NativeF32Bits::from_bits(0x4120_0000)).unwrap(),
        ))
        .unwrap();
        position[axis].wrapping_add(X::ftol_i32_low_masked(X::load_f32(scaled).unwrap()))
    })
}

pub(super) fn apply(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &RuleSet,
    warhead: &WarheadType,
    input: AreaRockerInput,
) {
    let force = force(input.damage, warhead, rules.phobos());
    if !warhead.rocker
        || X::compare(
            X::load_f64(force).unwrap(),
            X::load_f64(NativeF64Bits::from_bits(0x3fd3_3333_3333_3333)).unwrap(),
        ) != X87Ordering::Greater
    {
        return;
    }
    let force = X::store_f32(X::load_f64(force).unwrap()).unwrap();
    let layer = match input.list_layer {
        ListLayer::Ground => MovementLayer::Ground,
        ListLayer::Bridge => MovementLayer::Bridge,
    };
    //489BAA..489E7E: signed packed centre, x-major49-cell traversal.
    let center = (
        i32::from(input.cell.0 as i16),
        i32::from(input.cell.1 as i16),
    );
    for x in center.0 - 3..=center.0 + 3 {
        for y in center.1 - 3..=center.1 + 3 {
            let Some(terrain) = resolved_terrain else {
                effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy)
                    .stamp_coord(x as i16 as i32, y as i16 as i32);
                continue;
            };
            let query = NativeCellQuery::canonical(terrain);
            let cell = query.lookup((x as i16, y as i16));
            if cell == NativeCellIdentity::Dummy {
                continue;
            }
            let (rx, ry) = query.coord(cell);
            let cell = (rx as u16, ry as u16);
            let mut current = occupancy
                .get(cell.0, cell.1)
                .and_then(|list| list.first_on_layer(layer));
            while let Some(id) = current {
                //40DD70 admits all four Techno classes. Their original+3D8
                //slots share70B280; its loaded-VXL gate decides admission.
                let request = entities.get_in_hot_slot(id).and_then(|(slot, entity)| {
                    let handle = interner.type_handle(entity.type_ref(), rules)?;
                    let object = rules.object_by_handle(handle);
                    let location = ground_pose::object_location(
                        entity,
                        entities.status_at(slot).on_bridge(),
                        resolved_terrain,
                    );
                    let position = [location.x, location.y, location.z];
                    let origin = if (x, y) == center && input.source_id != RAD_NO_ATTACKER {
                        //The stack argument survives PointerExpired on the Bullet.
                        //UnInit leaves its Location/storage until the deferred drain.
                        let source = entities
                            .get_with_status(input.source_id)
                            .map(|(source, status)| {
                                let p = ground_pose::object_location(
                                    source,
                                    status.on_bridge(),
                                    resolved_terrain,
                                );
                                [p.x, p.y, p.z]
                            })
                            .expect(
                                "AreaDamage source remains represented until deferred destruction",
                            );
                        center_point(position, source)
                    } else {
                        if warhead.cell_spread_f64.partial_cmp(&0.0)
                            != Some(std::cmp::Ordering::Greater)
                        {
                            return None;
                        }
                        [input.impact.x, input.impact.y, input.impact.z]
                    };
                    Some(RockerImpulse {
                        position,
                        origin,
                        body_facing: entities.body_facing_current_at(slot, binary_frame),
                        force,
                        weight: object.weight,
                        no_dampen: false,
                        has_loaded_voxel: rules.object_has_loaded_voxel(handle),
                    })
                });
                if let Some(request) = request {
                    #[cfg(any(test, feature = "test-support"))]
                    let before = words(&*entities, id);
                    entities
                        .get_mut(id)
                        .unwrap()
                        .with_rocking_slot(|slot| apply_rocker_impulse(slot, request));
                    #[cfg(any(test, feature = "test-support"))]
                    CALLS.with_borrow_mut(|capture| {
                        let Some(calls) = capture.as_mut() else {
                            return;
                        };
                        calls.push(ObservedCall {
                            id,
                            point: request.origin,
                            force: request.force.bits(),
                            before,
                            after: words(&*entities, id),
                        })
                    });
                }
                //489E44 reads the current object's link after its callback;
                //do not retain a pre-receiver or pre-call candidate snapshot.
                current = occupancy
                    .get(cell.0, cell.1)
                    .and_then(|list| list.next_on_layer(layer, id));
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
struct ObservedCall {
    id: u64,
    point: [i32; 3],
    force: u32,
    before: [u32; 4],
    after: [u32; 4],
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    //Comparison capture only; no observer state in Simulation/save/hash.
    static CALLS: std::cell::RefCell<Option<Vec<ObservedCall>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn words(entities: &EntityStore, id: u64) -> [u32; 4] {
    entities
        .get(id)
        .unwrap()
        .rocking()
        .map_or([0; 4], |state| state.native_bits())
}

#[cfg(all(test, any(tests_sim_combat_a_c, tests_sim_combat_d_z)))]
mod tests {
    use super::*;
    use crate::sim::components::DriveCoord;
    use crate::sim::rng::SimRng;
    use serde_json::{Value, json};

    fn xyz(value: &Value) -> [i32; 3] {
        std::array::from_fn(|axis| value[axis].as_i64().unwrap() as i32)
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn area_rocker_arguments_and_retained_words_match_original() {
        let corpus: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/area_rocker.json",
        ))
        .unwrap();
        let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let mut rules = fixture.rules;
        let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
        rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
        assert!(rules.object_has_loaded_voxel(rules.type_handle("MTNK").unwrap()));
        for (name, expected) in corpus["initial"]["model_input"]["files"]
            .as_object()
            .unwrap()
        {
            let physical = assets.load_file_from_mix(name).unwrap();
            assert_eq!(json!(physical.bytes.len()), expected["bytes"]);
            assert_eq!(
                crate::util::sha256::sha256_hex(&physical.bytes),
                expected["sha256"].as_str().unwrap()
            );
        }
        assert_eq!(
            rules
                .object("MTNK")
                .unwrap()
                .weight
                .to_num::<f64>()
                .to_bits(),
            u64::from_str_radix(
                corpus["initial"]["type_input"]["weight_bits"]
                    .as_str()
                    .unwrap(),
                16
            )
            .unwrap()
        );
        let patch = crate::rules::ini_parser::IniFile::from_str("[BlimpHE]\nCellSpread=0\n");
        let zero_rules =
            crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
                .unwrap()
                .rules;
        let zero_spread = zero_rules.warhead("BlimpHE").unwrap().clone();
        assert_eq!(corpus["rows"].as_array().unwrap().len(), 9);
        for row in corpus["rows"].as_array().unwrap() {
            let input = &row["input"];
            let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 31, 64);
            crate::sim::world::intern_rule_type_ids(&mut world.interner, &rules);
            world.resolve_type_handles(&rules);
            for cell in world
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cells_mut_for_test()
            {
                cell.level = 6;
            }
            let mut targets = Vec::new();
            for resident in corpus["initial"]["residents"].as_array().unwrap() {
                let cell = &resident["cell"];
                let id = world
                    .spawn_object(
                        "MTNK",
                        "Americans",
                        cell[0].as_u64().unwrap() as u16,
                        cell[1].as_u64().unwrap() as u16,
                        (resident["facing"].as_u64().unwrap() >> 8) as u8,
                        &rules,
                    )
                    .unwrap();
                let (entity, status) = world.substrate.entities.get_with_status(id).unwrap();
                let p = ground_pose::object_location(
                    entity,
                    status.on_bridge(),
                    world.map.resolved_terrain.as_ref(),
                );
                assert_eq!([p.x, p.y, p.z], xyz(&resident["position"]));
                assert_eq!(
                    u64::from(
                        world
                            .substrate
                            .entities
                            .body_facing_current(id, world.session.binary_frame())
                            .unwrap()
                    ),
                    resident["facing"].as_u64().unwrap()
                );
                targets.push((resident["name"].as_str().unwrap(), id));
            }
            //Explicit raw source Location is the declared component prior,
            //not a claim of ordinary Kirov flight/placement in this comparison.
            let source_id = if input["source"].is_null() {
                RAD_NO_ATTACKER
            } else {
                let source = xyz(&input["source"]);
                let id = world
                    .spawn_object("MTNK", "Americans", 30, 30, 0, &rules)
                    .unwrap();
                //The native source is a retained, unlisted component input.
                //Use the existing Mark owner, not a second occupancy list.
                world.remove_entity_occupancy(id);
                world
                    .substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .position
                    .put_location(DriveCoord {
                        x: source[0],
                        y: source[1],
                        z: source[2],
                    });
                id
            };
            let warhead = if input["cell_spread"] == "0" {
                zero_spread.clone()
            } else {
                rules.warhead("BlimpHE").unwrap().clone()
            };
            assert_eq!(
                warhead.rocker,
                row["warhead_after_read"]["rocker"].as_bool().unwrap()
            );
            assert_eq!(
                (warhead.cell_spread_f64 as f32).to_bits(),
                u32::from_str_radix(
                    row["warhead_after_read"]["cell_spread_bits"]
                        .as_str()
                        .unwrap(),
                    16
                )
                .unwrap()
            );
            world.main_rng =
                SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
            world.scenario_rng = SimRng::from_native_state_hex_for_test(
                row["rng_before"]["scenario"].as_str().unwrap(),
            );
            world.mapgen_rng = SimRng::from_native_state_hex_for_test(
                row["rng_before"]["mapgen"].as_str().unwrap(),
            );
            CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
            let impact = xyz(&input["impact"]);
            let request = AreaRockerInput {
                impact: ProjectileCoord::new(impact[0], impact[1], impact[2]),
                cell: (10, 20),
                damage: input["damage"].as_i64().unwrap() as i32,
                source_id,
                list_layer: ListLayer::Ground,
            };
            assert_eq!(
                format!(
                    "{:016x}",
                    force(request.damage, &warhead, rules.phobos()).bits()
                ),
                row["force_f64_bits"].as_str().unwrap()
            );
            apply(
                &world.substrate.occupancy,
                &mut world.substrate.entities,
                &world.interner,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                world.session.binary_frame(),
                &rules,
                &warhead,
                request,
            );
            let observed = CALLS.with_borrow_mut(Option::take).unwrap();
            let expected = row["calls"].as_array().unwrap();
            assert_eq!(observed.len(), expected.len(), "{}", input["name"]);
            for (actual, expected) in observed.iter().zip(expected) {
                assert_eq!(
                    targets.iter().find(|(_, id)| *id == actual.id).unwrap().0,
                    expected["target"].as_str().unwrap()
                );
                assert_eq!(json!(actual.point), expected["point"], "{}", input["name"]);
                assert_eq!(json!(actual.force), expected["force_bits"]);
                assert_eq!(expected["no_dampen"], 0);
                assert_eq!(json!(actual.before), expected["before_bits"]);
                assert_eq!(
                    json!(actual.after),
                    expected["after_bits"],
                    "{}",
                    input["name"]
                );
            }
            for expected in row["final"].as_array().unwrap() {
                let id = targets
                    .iter()
                    .find(|(name, _)| *name == expected["target"].as_str().unwrap())
                    .unwrap()
                    .1;
                assert_eq!(
                    json!(words(&world.substrate.entities, id)),
                    expected["bits"],
                    "{}",
                    input["name"]
                );
            }
            for (name, actual) in [
                ("main", world.main_rng.native_state_hex()),
                ("scenario", world.scenario_rng.native_state_hex()),
                ("mapgen", world.mapgen_rng.native_state_hex()),
            ] {
                assert_eq!(actual, row["rng_after"][name].as_str().unwrap());
            }
        }
    }

    fn scene() -> Option<(RuleSet, Simulation)> {
        let mut rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
        let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
        rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
        let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 64);
        crate::sim::world::intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        Some((rules, world))
    }

    fn blast(layer: ListLayer) -> AreaRockerInput {
        AreaRockerInput {
            impact: ProjectileCoord::new(2688, 5248, 0),
            cell: (10, 20),
            damage: 400,
            source_id: RAD_NO_ATTACKER,
            list_layer: layer,
        }
    }

    #[test]
    fn area_rocker_scans_all_radius_three_corners_and_keeps_shared_model_gate() {
        let Some((rules, mut world)) = scene() else {
            return;
        };
        let mut corners = Vec::new();
        for (x, y) in [(7, 17), (7, 23), (13, 17), (13, 23)] {
            corners.push(
                world
                    .spawn_object("MTNK", "Americans", x, y, 0, &rules)
                    .unwrap(),
            );
        }
        let outside = world
            .spawn_object("MTNK", "Americans", 6, 20, 0, &rules)
            .unwrap();
        let infantry = world
            .spawn_object("E1", "Americans", 9, 20, 0, &rules)
            .unwrap();
        assert!(!rules.object_has_loaded_voxel(rules.type_handle("E1").unwrap()));
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            blast(ListLayer::Ground),
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(
            calls.iter().map(|call| call.id).collect::<Vec<_>>(),
            vec![corners[0], corners[1], infantry, corners[2], corners[3]]
        );
        for id in corners {
            assert!(
                words(&world.substrate.entities, id)[2..]
                    .iter()
                    .any(|bits| bits & 0x7fff_ffff != 0)
            );
        }
        assert!(
            world
                .substrate
                .entities
                .get(outside)
                .unwrap()
                .rocking()
                .is_none()
        );
        assert!(
            world
                .substrate
                .entities
                .get(infantry)
                .unwrap()
                .rocking()
                .is_none()
        );
    }

    #[test]
    fn area_rocker_uses_frozen_layer_and_live_post_removal_membership() {
        let Some((rules, mut world)) = scene() else {
            return;
        };
        let lower = world
            .spawn_object("MTNK", "Americans", 11, 20, 0, &rules)
            .unwrap();
        let upper = world
            .spawn_object("MTNK", "Americans", 12, 20, 0, &rules)
            .unwrap();
        world.remove_entity_occupancy(upper);
        world
            .substrate
            .entities
            .status_mut_for_test(upper)
            .unwrap()
            .set_on_bridge_for_test(true);
        assert!(world.mark_entity_put(upper, crate::sim::world::UninitContext::new(&rules)));
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            blast(ListLayer::Bridge),
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(
            calls.iter().map(|call| call.id).collect::<Vec<_>>(),
            vec![upper]
        );
        assert!(
            world
                .substrate
                .entities
                .get(lower)
                .unwrap()
                .rocking()
                .is_none()
        );

        let older = world
            .spawn_object("E1", "Americans", 9, 20, 0, &rules)
            .unwrap();
        let head = world
            .spawn_object("E1", "Americans", 9, 20, 0, &rules)
            .unwrap();
        assert_eq!(
            world
                .substrate
                .occupancy
                .get(9, 20)
                .unwrap()
                .first_on_layer(MovementLayer::Ground),
            Some(head)
        );
        //Synchronous receiver cleanup leaves the object resolvable but unlisted.
        world.uninit_with_rules(head, &rules);
        assert!(world.substrate.entities.contains(head));
        assert_eq!(
            world
                .substrate
                .occupancy
                .get(9, 20)
                .unwrap()
                .first_on_layer(MovementLayer::Ground),
            Some(older)
        );
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            blast(ListLayer::Ground),
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(
            calls.iter().map(|call| call.id).collect::<Vec<_>>(),
            vec![older, lower]
        );
    }

    #[test]
    fn area_rocker_gates_preserve_state_and_expired_source_keeps_location() {
        let Some((rules, mut world)) = scene() else {
            return;
        };
        let target = world
            .spawn_object("MTNK", "Americans", 10, 20, 0, &rules)
            .unwrap();
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("AP").unwrap(),
            blast(ListLayer::Ground),
        );
        let mut small = blast(ListLayer::Ground);
        small.damage = 30;
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            small,
        );
        assert!(CALLS.with_borrow_mut(Option::take).unwrap().is_empty());
        assert!(
            world
                .substrate
                .entities
                .get(target)
                .unwrap()
                .rocking()
                .is_none()
        );

        let source = world
            .spawn_object("MTNK", "Americans", 30, 30, 0, &rules)
            .unwrap();
        world.uninit_with_rules(source, &rules);
        assert!(world.substrate.entities.contains(source));
        //An intervening coordinate writer is observed after callbacks, not cached
        //at area collection. Use the native coupled-center control's full inputs.
        let corpus: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/area_rocker.json",
        ))
        .unwrap();
        let row = &corpus["rows"][0];
        let position = xyz(&corpus["initial"]["residents"][0]["position"]);
        let source_position = xyz(&row["input"]["source"]);
        world
            .substrate
            .entities
            .get_mut(target)
            .unwrap()
            .position
            .put_location(DriveCoord {
                x: position[0],
                y: position[1],
                z: position[2],
            });
        world
            .substrate
            .entities
            .get_mut(source)
            .unwrap()
            .position
            .put_location(DriveCoord {
                x: source_position[0],
                y: source_position[1],
                z: source_position[2],
            });
        let mut request = blast(ListLayer::Ground);
        request.damage = 250;
        request.source_id = source;
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            request,
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(json!(calls[0].point), row["calls"][0]["point"]);
    }

    #[test]
    fn area_rocker_keeps_fixed_stride_aliases_outside_playable_coordinates() {
        let Some((rules, mut world)) = scene() else {
            return;
        };
        let target = world
            .spawn_object("MTNK", "Americans", 12, 19, 0, &rules)
            .unwrap();
        //5657A0(-500,20) aliases fixed512 slot(12,19). A rectangular
        //playfield clip would skip a real CellClass before model admission.
        let mut input = blast(ListLayer::Ground);
        input.cell = ((-500_i16) as u16, 20);
        input.impact = ProjectileCoord::new(-500 * 256 - 128, 20 * 256 + 128, 0);
        CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
        apply(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            world.session.binary_frame(),
            &rules,
            rules.warhead("BlimpHE").unwrap(),
            input,
        );
        let calls = CALLS.with_borrow_mut(Option::take).unwrap();
        assert_eq!(
            calls.iter().map(|call| call.id).collect::<Vec<_>>(),
            vec![target]
        );
        //The distant exact impact still reaches the one shared weak-force gate.
        assert!(
            world
                .substrate
                .entities
                .get(target)
                .unwrap()
                .rocking()
                .is_none()
        );
    }

    #[test]
    fn phobos_rocker_amplitude_applies_override_and_multiplier_before_the_native_cap() {
        use crate::rules::ini_parser::IniFile;

        fn rules(general: &str, warhead: &str) -> RuleSet {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{general}\n[Warheads]\n0=W\n[W]\nRocker=yes\n{warhead}\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )))
            .expect("rocker amplitude fixture")
        }

        fn bits(damage: i32, rules: &RuleSet) -> u64 {
            force(damage, rules.warhead("W").unwrap(), rules.phobos()).bits()
        }

        let stock = rules("FixtureOnly=1", "");
        assert!(!stock.phobos());
        let stock_bits = bits(50, &stock);
        let off = rules(
            "Phobos=no",
            "Rocker.AmplitudeMultiplier=2\nRocker.AmplitudeOverride=300",
        );
        assert!(!off.phobos());
        assert_eq!(
            bits(50, &off),
            stock_bits,
            "Phobos=no keeps the stock rocker force and ignores the new keys"
        );

        let override_only = rules("FixtureOnly=1", "Rocker.AmplitudeOverride=100");
        assert!(override_only.phobos());
        assert_eq!(bits(50, &override_only), 0x3ff0_0000_0000_0000);
        let multiplier_only = rules("FixtureOnly=1", "Rocker.AmplitudeMultiplier=1.5");
        assert_eq!(bits(200, &multiplier_only), 0x4008_0000_0000_0000);
        let both = rules(
            "FixtureOnly=1",
            "Rocker.AmplitudeMultiplier=1.5\nRocker.AmplitudeOverride=200",
        );
        assert_eq!(
            bits(50, &both),
            0x4008_0000_0000_0000,
            "override and multiplier both feed the rocker force"
        );
        let capped = rules(
            "FixtureOnly=1",
            "Rocker.AmplitudeMultiplier=2\nRocker.AmplitudeOverride=1000",
        );
        assert_eq!(
            bits(10, &capped),
            0x4010_0000_0000_0000,
            "the stock 4.0 cap still applies after the Phobos calculation"
        );
        let rounded = rules("FixtureOnly=1", "Rocker.AmplitudeMultiplier=0.333333333");
        assert_eq!(
            bits(123, &rounded),
            0x3fda_3d70_b0f5_c28f,
            "the Phobos double result is used as authored, without x87 chop"
        );
        let negative = rules("FixtureOnly=1", "Rocker.AmplitudeMultiplier=-1");
        assert_eq!(bits(50, &negative), 0xbfe0_0000_0000_0000);

        let positive_infinity = rules("FixtureOnly=1", "Rocker.AmplitudeMultiplier=1e39");
        assert_eq!(
            bits(50, &positive_infinity),
            0x4010_0000_0000_0000,
            "+infinity reaches the stock 4.0 cap branch"
        );
        let negative_infinity = rules("FixtureOnly=1", "Rocker.AmplitudeMultiplier=-1e39");
        assert_eq!(
            bits(50, &negative_infinity),
            0,
            "-infinity fails the stock 0.2 weak-force gate without reaching x87"
        );
        let not_a_number = rules(
            "FixtureOnly=1",
            "Rocker.AmplitudeMultiplier=1e39\nRocker.AmplitudeOverride=0",
        );
        assert_eq!(
            bits(50, &not_a_number),
            0,
            "0 * +infinity fails the stock 0.2 weak-force gate without panicking"
        );
    }

    #[test]
    fn phobos_non_finite_rocker_amplitude_applies_or_skips_without_panicking() {
        use crate::rules::ini_parser::IniFile;

        fn scene_with_patch(warhead: &str) -> Option<(RuleSet, Simulation)> {
            let patch =
                IniFile::from_str(&format!("[General]\nPhobos=yes\n[BlimpHE]\n{warhead}\n"));
            let mut rules =
                crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)?.rules;
            let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
            rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
            let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 64);
            crate::sim::world::intern_rule_type_ids(&mut world.interner, &rules);
            world.resolve_type_handles(&rules);
            Some((rules, world))
        }

        for (warhead, expected_force) in [
            ("Rocker.AmplitudeMultiplier=1e39", Some(0x4080_0000)),
            ("Rocker.AmplitudeMultiplier=-1e39", None),
            (
                "Rocker.AmplitudeMultiplier=1e39\nRocker.AmplitudeOverride=0",
                None,
            ),
        ] {
            let Some((rules, mut world)) = scene_with_patch(warhead) else {
                return;
            };
            assert!(rules.phobos(), "{warhead}");
            let target = world
                .spawn_object("MTNK", "Americans", 10, 20, 0, &rules)
                .unwrap();
            CALLS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
            apply(
                &world.substrate.occupancy,
                &mut world.substrate.entities,
                &world.interner,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                world.session.binary_frame(),
                &rules,
                rules.warhead("BlimpHE").unwrap(),
                blast(ListLayer::Ground),
            );
            let calls = CALLS.with_borrow_mut(Option::take).unwrap();
            match expected_force {
                Some(force) => {
                    assert_eq!(calls.len(), 1, "{warhead}");
                    assert_eq!(calls[0].force, force, "{warhead}");
                }
                None => {
                    assert!(calls.is_empty(), "{warhead}");
                    assert!(
                        world
                            .substrate
                            .entities
                            .get(target)
                            .unwrap()
                            .rocking()
                            .is_none(),
                        "{warhead}"
                    );
                }
            }
        }
    }
}
