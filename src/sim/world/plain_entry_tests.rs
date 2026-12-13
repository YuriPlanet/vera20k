//! The plain-step shortcut ([`plain_entry`]) against the full +1AC body
//! ([`full_foot_entry`]): it answers only steps whose every test before the
//! land row passes, and then as the body does.

use super::*;
use crate::map::cell_index::NativeCellIdentity;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::world::entry_test_fixture;

/// Beside the fixture's Foot engineer: a Wheel truck, a Unit restricted to
/// Clear land, a Unit whose SpeedType does not parse, the stone wall `O2`
/// and the crate `O4`.
const RULES: &str = "[VehicleTypes]\n0=TRUCK\n1=BOAT\n2=ODD\n\
     [TRUCK]\nSpeedType=Wheel\nStrength=100\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [BOAT]\nSpeedType=Wheel\nMovementRestrictedTo=Clear\nStrength=100\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [ODD]\nSpeedType=Bogus\nStrength=100\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [O2]\nWall=yes\nStrength=300\n[O4]\nCrate=yes\n";

const ENGINEER: u64 = 90;
const TRUCK: u64 = 91;
const BOAT: u64 = 92;
const ODD: u64 = 93;

/// The step east from (15, 15) to (16, 15), direction 2.
const SOURCE: (i16, i16) = (15, 15);
const TARGET: (i16, i16) = (16, 15);
const EAST: i32 = 2;

fn fixture() -> (Simulation, RuleSet) {
    let (mut sim, rules, _) = entry_test_fixture::fixture_with_rules(RULES);
    let owner = sim.intern("Americans");
    for (id, name, category, kind) in [
        (
            ENGINEER,
            "ENGINEER",
            EntityCategory::Infantry,
            LocomotorKind::Walk,
        ),
        (TRUCK, "TRUCK", EntityCategory::Unit, LocomotorKind::Drive),
        (BOAT, "BOAT", EntityCategory::Unit, LocomotorKind::Drive),
        (ODD, "ODD", EntityCategory::Unit, LocomotorKind::Drive),
    ] {
        let mut mover = GameEntity::test_default(id, name, "Americans", 15, 15);
        mover.set_owner_for_test(owner);
        mover.set_type_ref_for_test(sim.intern(name));
        mover.set_category_for_test(category);
        mover.locomotor = Some(LocomotorState::for_test_kind(kind));
        sim.substrate.entities.insert(mover);
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .set_in_playfield_for_test(true);
    }
    (sim, rules)
}

fn cell(sim: &Simulation, coord: (i16, i16)) -> NativeCellIdentity {
    sim.map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity(coord)
}

fn terrain_cell(
    sim: &mut Simulation,
    (x, y): (i16, i16),
) -> &mut crate::map::resolved_terrain::ResolvedTerrainCell {
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(x as u16, y as u16)
        .unwrap()
}

/// A tube at `at`, rebuilding the terrain with it.
fn tube_at(sim: &mut Simulation, at: (i16, i16)) {
    use crate::map::tube_facts::{TubeFact, TubeId, TubeSource};
    let mut cells = sim.map.resolved_terrain.take().unwrap().cells().to_vec();
    let at = (at.0 as u16, at.1 as u16);
    cells
        .iter_mut()
        .find(|cell| (cell.rx, cell.ry) == at)
        .unwrap()
        .tube_index = Some(TubeId(0));
    let tube = TubeFact {
        entry: at,
        exit: (20, 20),
        direction: EAST,
        path_steps: Vec::new(),
        source: TubeSource::ExplicitMap,
    };
    sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells_with_tubes(
        33,
        33,
        cells,
        vec![tube],
    ));
}

/// Mover `id`'s step to `target`: the shortcut's answer through a path
/// batch's facts, and the full body's from the world.
fn step_to(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    target: (i16, i16),
    args: InfantryEntryArgs,
) -> (Option<u8>, Result<u8, String>) {
    let kept = EntryFacts::fitted(&sim.substrate.entities, sim.map.resolved_terrain.as_ref());
    let batched = foot_entry_receiver(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        id,
        rules,
        Some(&kept),
    )
    .unwrap();
    let world = foot_entry_receiver(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        id,
        rules,
        None,
    )
    .unwrap();
    let target = cell(sim, target);
    (
        plain_entry(&batched.live, &batched.mover, target, args, false),
        full_foot_entry(&world.live, &world.mover, target, args, false),
    )
}

/// Mover `id`'s step to `TARGET`.
fn step(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    args: InfantryEntryArgs,
) -> (Option<u8>, Result<u8, String>) {
    step_to(sim, rules, id, TARGET, args)
}

fn east(sim: &Simulation, height: i32) -> InfantryEntryArgs {
    InfantryEntryArgs {
        direction: EAST,
        height,
        previous_cell: Some(cell(sim, SOURCE)),
    }
}

#[test]
fn shared_traffic_matches_raw_claims_and_friendly_groups() {
    let (mut sim, rules) = fixture();
    let fresh = InfantryEntryArgs {
        previous_cell: None,
        ..east(&sim, 0)
    };
    let check = |sim: &Simulation| {
        for id in [ENGINEER, TRUCK] {
            let (fast, full) = step(sim, &rules, id, fresh);
            assert_eq!(fast.map(Ok), Some(full), "mover {id}");
        }
    };
    sim.substrate.raw_cell_occupation.mark_ground(16, 15, 0x20);
    check(&sim);
    for id in 100..=102 {
        let mut unit = GameEntity::test_default(id, "ENGINEER", "Americans", 16, 15);
        unit.set_owner_for_test(sim.intern("Americans"));
        unit.set_type_ref_for_test(sim.intern("ENGINEER"));
        unit.set_category_for_test(EntityCategory::Infantry);
        sim.substrate.entities.insert(unit);
        sim.substrate.occupancy.add(
            16,
            15,
            id,
            MovementLayer::Ground,
            None,
            CellListInsertion::from_category(EntityCategory::Infantry),
        );
        check(&sim);
    }
    // With both houses represented the original list ordering matters.
    let mut enemy = GameEntity::test_default(103, "TRUCK", "Russians", 16, 15);
    enemy.set_owner_for_test(sim.intern("Russians"));
    enemy.set_type_ref_for_test(sim.intern("TRUCK"));
    enemy.set_category_for_test(EntityCategory::Unit);
    sim.substrate.entities.insert(enemy);
    sim.substrate.occupancy.add(
        16,
        15,
        103,
        MovementLayer::Ground,
        None,
        CellListInsertion::from_category(EntityCategory::Unit),
    );
    assert!(step(&sim, &rules, TRUCK, fresh).0.is_none());
}

#[test]
fn fresh_steps_infer_the_backstep_only_on_safe_interior_ground() {
    let (mut sim, rules) = fixture();
    let fresh = InfantryEntryArgs {
        previous_cell: None,
        ..east(&sim, 0)
    };
    for direction in 0..8 {
        for id in [ENGINEER, TRUCK] {
            let args = InfantryEntryArgs { direction, ..fresh };
            let (fast, full) = step(&sim, &rules, id, args);
            assert_eq!(
                fast.map(Ok),
                Some(full),
                "mover {id}, direction {direction}"
            );
        }
    }
    let mut blocker = GameEntity::test_default(92, "TRUCK", "Russians", 16, 15);
    blocker.set_owner_for_test(sim.intern("Russians"));
    blocker.set_type_ref_for_test(sim.intern("TRUCK"));
    blocker.set_category_for_test(EntityCategory::Unit);
    sim.substrate.entities.insert(blocker);
    sim.substrate.occupancy.add(
        16,
        15,
        92,
        MovementLayer::Ground,
        None,
        CellListInsertion::from_category(EntityCategory::Unit),
    );
    let (fast, full) = step(&sim, &rules, TRUCK, fresh);
    assert_eq!(fast.map(Ok), Some(full));
    terrain_cell(&mut sim, SOURCE).bridge_facts.raw_flags = 0x100;
    assert_eq!(step(&sim, &rules, TRUCK, fresh).0, None);
    assert_eq!(step_to(&sim, &rules, TRUCK, (0, 15), fresh).0, None);
}

/// Open ground, a plain overlay, a zero land row (which a tethered Infantry
/// does not read) and a level change the path height already made are
/// answered, each as the full body answers.
#[test]
fn a_plain_step_answers_as_the_full_body() {
    let (mut sim, rules) = fixture();
    // An interior target, whose backstep is found by its index.
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    assert!(
        terrain
            .interior_cells()
            .is_some_and(|interior| interior.contains((16, 15)))
    );
    let answered = |sim: &Simulation, id, height| {
        let (plain, full) = step(sim, &rules, id, east(sim, height));
        assert_eq!(plain.map(Ok), Some(full.clone()), "mover {id}");
        full.unwrap()
    };
    for id in [ENGINEER, TRUCK] {
        assert_eq!(answered(&sim, id, 0), 0);
    }
    // An overlay that is neither wall nor crate (O5 is plain Clear land).
    sim.map
        .overlay_grid
        .as_mut()
        .unwrap()
        .place_overlay(16, 15, 5, 0);
    for id in [ENGINEER, TRUCK] {
        assert_eq!(answered(&sim, id, 0), 0);
    }
    // A zero Wheel row refuses only the truck.
    terrain_cell(&mut sim, TARGET).speed_costs.wheel =
        Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    assert_eq!(answered(&sim, ENGINEER, 0), 0);
    assert_eq!(answered(&sim, TRUCK, 0), 7);
    terrain_cell(&mut sim, TARGET).speed_costs.foot =
        Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    assert_eq!(answered(&sim, ENGINEER, 0), 7);
    sim.substrate
        .entities
        .get_mut(ENGINEER)
        .unwrap()
        .seldom
        .tether
        .set_for_test(Some(TRUCK));
    assert_eq!(answered(&sim, ENGINEER, 0), 0);
    // A higher target the path height has reached: the prelude compares the
    // path height, not the source's level, with a flat source's target.
    terrain_cell(&mut sim, TARGET).level = 1;
    assert_eq!(answered(&sim, ENGINEER, 1), 0);
}

/// Every step the body might answer otherwise, or might not answer at all,
/// goes to the body.
#[test]
fn a_step_needing_more_than_the_land_row_takes_the_full_body() {
    let skipped = |change: &dyn Fn(&mut Simulation),
                   args: &dyn Fn(&Simulation) -> InfantryEntryArgs| {
        let (mut sim, rules) = fixture();
        change(&mut sim);
        for id in [ENGINEER, TRUCK] {
            assert_eq!(step(&sim, &rules, id, args(&sim)).0, None);
        }
    };
    let level = |sim: &Simulation| east(sim, 0);
    // Raw occupation, a listed object and a wall on the target.
    skipped(
        &|sim| sim.substrate.raw_cell_occupation.mark_ground(16, 15, 0x20),
        &level,
    );
    skipped(
        &|sim| {
            let mut blocker = GameEntity::test_default(92, "TRUCK", "Russians", 16, 15);
            blocker.set_owner_for_test(sim.intern("Russians"));
            blocker.set_type_ref_for_test(sim.intern("TRUCK"));
            blocker.set_category_for_test(EntityCategory::Unit);
            sim.substrate.entities.insert(blocker);
            sim.substrate.occupancy.add(
                16,
                15,
                92,
                MovementLayer::Ground,
                None,
                CellListInsertion::from_category(EntityCategory::Unit),
            );
        },
        &level,
    );
    skipped(
        &|sim| {
            sim.map
                .overlay_grid
                .as_mut()
                .unwrap()
                .place_overlay(16, 15, 2, 0);
        },
        &level,
    );
    // A crate.
    skipped(
        &|sim| {
            sim.map
                .overlay_grid
                .as_mut()
                .unwrap()
                .place_overlay(16, 15, 4, 0);
        },
        &level,
    );
    // A tube on either cell.
    skipped(&|sim| tube_at(sim, TARGET), &level);
    skipped(&|sim| tube_at(sim, SOURCE), &level);
    // A structural bridge on either cell, and an unresolved land row.
    skipped(
        &|sim| terrain_cell(sim, TARGET).bridge_facts.raw_flags = 0x100,
        &level,
    );
    skipped(
        &|sim| terrain_cell(sim, SOURCE).bridge_facts.raw_flags = 0x100,
        &level,
    );
    skipped(
        &|sim| {
            let costs = &mut terrain_cell(sim, TARGET).speed_costs;
            (costs.foot, costs.wheel) = (None, None);
        },
        &level,
    );
    // A level change, a previous cell other than the backstep, the tube
    // jump, an undirected ask and an unknown height.
    skipped(&|sim| terrain_cell(sim, TARGET).level = 1, &level);
    skipped(&|_| {}, &|sim| InfantryEntryArgs {
        previous_cell: Some(cell(sim, (15, 14))),
        ..east(sim, 0)
    });
    for direction in [8, -1] {
        skipped(&|_| {}, &|sim| InfantryEntryArgs {
            direction,
            ..east(sim, 0)
        });
    }
    skipped(&|_| {}, &|sim| east(sim, -1));
}

/// A target outside the playfield, a Unit restricted to a land type, and a
/// Unit with no land row (an unparsed SpeedType) go to the body.
#[test]
fn a_boundary_a_restricted_unit_or_an_unknown_speed_takes_the_full_body() {
    let (sim, rules) = fixture();
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let outside = (0..33)
        .flat_map(|y| (1..33).map(move |x| (x, y)))
        .find(|&target| {
            !crate::sim::cell_rect::retained_cell_is_in_playfield(
                cell(&sim, target),
                sim.playfield_bounds,
                &query,
            )
        })
        .expect("a cell outside the playfield");
    let from = (outside.0 - 1, outside.1);
    let args = InfantryEntryArgs {
        previous_cell: Some(cell(&sim, from)),
        ..east(&sim, 0)
    };
    for id in [ENGINEER, TRUCK] {
        assert_eq!(step_to(&sim, &rules, id, outside, args).0, None);
    }
    assert_eq!(step(&sim, &rules, BOAT, east(&sim, 0)).0, None);
    let (plain, full) = step(&sim, &rules, ODD, east(&sim, 0));
    assert_eq!(plain, None);
    assert!(full.is_err(), "{full:?}");
}

/// Verified-backstep (`backstep_verified = true`) matches the un-shortcutted
/// full body on both interior-to-interior and interior-to-border steps, and
/// `plain_entry` answers without populating `EntryFacts::cells`.
#[test]
fn verified_backstep_matches_unverified_full_body_without_filling_cell_facts() {
    let (sim, rules) = fixture();
    let facts = EntryFacts::fitted(&sim.substrate.entities, sim.map.resolved_terrain.as_ref());
    let ctx = foot_entry_receiver(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        ENGINEER,
        &rules,
        Some(&facts),
    )
    .unwrap();
    let target = cell(&sim, TARGET);
    let args = east(&sim, 0);
    let verified_plain = plain_entry(&ctx.live, &ctx.mover, target, args, true);
    let verified_full = full_foot_entry(&ctx.live, &ctx.mover, target, args, true);
    let unverified_full = full_foot_entry(&ctx.live, &ctx.mover, target, args, false);
    assert_eq!(verified_plain, Some(0));
    assert_eq!(verified_full, Ok(0));
    assert_eq!(unverified_full, Ok(0));

    // Also verify interior-to-border step parity when `backstep_verified = true`.
    let border_from = (1, 15);
    let border_target = (0, 15);
    let border_args = InfantryEntryArgs {
        direction: 6, // West
        previous_cell: Some(cell(&sim, border_from)),
        ..east(&sim, 0)
    };
    let border_cell = cell(&sim, border_target);
    assert_eq!(
        full_foot_entry(&ctx.live, &ctx.mover, border_cell, border_args, true),
        full_foot_entry(&ctx.live, &ctx.mover, border_cell, border_args, false),
    );
}

/// Kept [`CellFacts`] inline single-occupant fast path and multi-occupant
/// fallback must yield the exact same `(id, kind)` sequence as live
/// [`OccupancyGrid`] walks across empty, single non-building + terrain, single
/// building + multiple terrain, bridge, Air/Underground, and multi-occupant
/// cells.
#[test]
fn entry_cell_kept_objects_order_matches_live_across_inline_and_multi_cases() {
    use crate::sim::occupancy::CellListInsertion;
    use crate::sim::terrain_object::TerrainObjectState;

    let (mut sim, rules) = fixture();
    let tree_type = sim.intern("TREE01");
    let slot_eng = sim.substrate.entities.slot_of(ENGINEER);
    let slot_truck = sim.substrate.entities.slot_of(TRUCK);

    // Case A: empty cell (10, 10)
    // Case B: single ground non-building + 1 terrain object at (11, 10)
    //         -> non-building BEFORE terrain
    sim.substrate.occupancy.add_with_slot(
        11,
        10,
        ENGINEER,
        slot_eng,
        MovementLayer::Ground,
        None,
        CellListInsertion::PrependNonBuilding,
    );
    let tree_b = TerrainObjectState::for_test(501, tree_type, 11, 10);
    sim.terrain_objects.insert_constructed(tree_b, false);
    sim.terrain_objects.add_to_cell(501, (11, 10));

    // Case C: single ground building + 2 chained terrain objects at (12, 10)
    //         -> both terrain objects BEFORE building
    sim.substrate.occupancy.add_with_slot(
        12,
        10,
        700,
        None,
        MovementLayer::Ground,
        None,
        CellListInsertion::AppendBuilding,
    );
    let tree_c1 = TerrainObjectState::for_test(502, tree_type, 12, 10);
    let tree_c2 = TerrainObjectState::for_test(503, tree_type, 12, 10);
    sim.terrain_objects.insert_constructed(tree_c1, false);
    sim.terrain_objects.insert_constructed(tree_c2, false);
    sim.terrain_objects.add_to_cell(502, (12, 10));
    sim.terrain_objects.add_to_cell(503, (12, 10));

    // Case D: single bridge occupant at (13, 10)
    sim.substrate.occupancy.add_with_slot(
        13,
        10,
        TRUCK,
        slot_truck,
        MovementLayer::Bridge,
        None,
        CellListInsertion::PrependNonBuilding,
    );

    // Case E: single Air occupant at (14, 10) -> Ground & Bridge both empty
    sim.substrate.occupancy.add_with_slot(
        14,
        10,
        800,
        None,
        MovementLayer::Air,
        None,
        CellListInsertion::PrependNonBuilding,
    );

    // Case F: multi-occupant (non-building + building + terrain) at (15, 10)
    sim.substrate.occupancy.add_with_slot(
        15,
        10,
        ENGINEER,
        slot_eng,
        MovementLayer::Ground,
        None,
        CellListInsertion::PrependNonBuilding,
    );
    sim.substrate.occupancy.add_with_slot(
        15,
        10,
        701,
        None,
        MovementLayer::Ground,
        None,
        CellListInsertion::AppendBuilding,
    );
    let tree_f = TerrainObjectState::for_test(504, tree_type, 15, 10);
    sim.terrain_objects.insert_constructed(tree_f, false);
    sim.terrain_objects.add_to_cell(504, (15, 10));

    let kept = EntryFacts::fitted(&sim.substrate.entities, sim.map.resolved_terrain.as_ref());
    let ctx = foot_entry_receiver(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        ENGINEER,
        &rules,
        Some(&kept),
    )
    .unwrap();

    for coord in [(10, 10), (11, 10), (12, 10), (13, 10), (14, 10), (15, 10)] {
        let cell_id = cell(&sim, coord);
        let kept_cell = ctx.live.entry_cell(cell_id);
        assert!(matches!(kept_cell, EntryCell::Kept(_)));
        let live_cell = EntryCell::Live(cell_id);
        for layer in [MovementLayer::Ground, MovementLayer::Bridge] {
            let kept_items: Vec<_> = kept_cell.objects(&ctx.live, coord, layer).collect();
            let live_items: Vec<_> = live_cell.objects(&ctx.live, coord, layer).collect();
            assert_eq!(
                kept_items, live_items,
                "mismatch at coord={coord:?} layer={layer:?}"
            );
        }
    }
    // Sanity-check exact ordering on the tricky single-building + 2-terrain cell.
    let c_items: Vec<_> = ctx
        .live
        .entry_cell(cell(&sim, (12, 10)))
        .objects(&ctx.live, (12, 10), MovementLayer::Ground)
        .collect();
    assert_eq!(
        c_items,
        vec![
            CellObjectMemberSlot::Terrain(503),
            CellObjectMemberSlot::Terrain(502),
            CellObjectMemberSlot::Entity {
                id: 700,
                slot: None,
            },
        ]
    );
}

#[test]
fn shared_prices_match_entry_for_subcell_and_vehicle_reservations() {
    use crate::sim::occupancy::RawCellKey;
    let (mut sim, rules) = fixture();
    let friendly = sim.intern("Americans");
    let hostile = sim.intern("Russians");
    let key = RawCellKey::Real(16, 15);
    let args = InfantryEntryArgs {
        previous_cell: None,
        ..east(&sim, 0)
    };
    for count in 0..=4 {
        if count > 0 {
            let id = 100 + count;
            let mut u = GameEntity::test_default(id, "ENGINEER", "Americans", 16, 15);
            u.set_owner_for_test(friendly);
            u.set_type_ref_for_test(sim.intern("ENGINEER"));
            u.set_category_for_test(EntityCategory::Infantry);
            sim.substrate.entities.insert(u);
            sim.substrate.occupancy.add(
                16,
                15,
                id,
                MovementLayer::Ground,
                None,
                CellListInsertion::from_category(EntityCategory::Infantry),
            );
        }
        for owner in [None, Some(friendly), Some(hostile)] {
            for bits in [0, 4, 8, 16, 12, 20, 24, 28, 32, 36, 60] {
                let raw = &mut sim.substrate.raw_cell_occupation;
                raw.write_occupant(key, MovementLayer::Ground, 0x3f, None, false);
                raw.write_occupant(key, MovementLayer::Ground, bits, owner, true);
                for id in [ENGINEER, TRUCK] {
                    let (fast, full) = step(&sim, &rules, id, args);
                    if let Some(price) = fast {
                        assert_eq!(
                            Ok(price),
                            full,
                            "count={count} bits={bits} owner={owner:?} mover={id}"
                        );
                    } else {
                        assert!(
                            count > 1 && owner == Some(hostile),
                            "expected a price for count={count} bits={bits} owner={owner:?} mover={id}"
                        );
                    }
                }
            }
        }
    }
}
