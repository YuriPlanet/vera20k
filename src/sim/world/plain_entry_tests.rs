//! The plain-step shortcut ([`plain_entry`]), its walk of an ordinary ground
//! list, and the empty-step exit of [`EntryReadContext::admit`] against the
//! full body ([`full_foot_entry`]): each answers only the steps it can answer
//! as the body does, and then as the body does.

use super::*;
use crate::map::cell_index::NativeCellIdentity;
use crate::sim::cloak_disguise::{CloakRuntime, DisguiseRuntime};
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotion::piggyback::LocomotorRuntimePayload;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::occupancy::{CellListInsertion, RawCellKey};
use crate::sim::world::entry_test_fixture;

/// Beside the fixture's Foot engineer: a Wheel truck, a Unit restricted to
/// Clear land, a Unit whose SpeedType does not parse, an armed Infantry, an
/// armed Track Unit, an armed Crusher, an armed OmniCrusher, an unarmed
/// Crusher, the stone wall `O2` and the crate `O4`.
const RULES: &str = "[InfantryTypes]\n2=GI\n\
     [VehicleTypes]\n0=TRUCK\n1=BOAT\n2=ODD\n3=TANK\n4=CRUSHER\n5=OMNI\n6=RAM\n\
     [TRUCK]\nSpeedType=Wheel\nStrength=100\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [BOAT]\nSpeedType=Wheel\nMovementRestrictedTo=Clear\nStrength=100\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [ODD]\nSpeedType=Bogus\nStrength=100\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [GI]\nSpeedType=Foot\nStrength=125\nPrimary=TESTGUN\n\
     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
     [TANK]\nSpeedType=Track\nStrength=300\nPrimary=TESTGUN\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [CRUSHER]\nSpeedType=Track\nStrength=300\nCrusher=yes\nPrimary=TESTGUN\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [OMNI]\nSpeedType=Track\nStrength=300\nCrusher=yes\nOmniCrusher=yes\n\
     Primary=TESTGUN\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [RAM]\nSpeedType=Track\nStrength=300\nCrusher=yes\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [TESTGUN]\nDamage=1\nROF=20\nRange=5\nProjectile=TESTPROJECTILE\nWarhead=SA\n\
     [TESTPROJECTILE]\nAG=yes\n\
     [O2]\nWall=yes\nStrength=300\n[O4]\nCrate=yes\n";

const ENGINEER: u64 = 90;
const TRUCK: u64 = 91;
const BOAT: u64 = 92;
const ODD: u64 = 93;
const GI: u64 = 94;
const TANK: u64 = 95;
const CRUSHER: u64 = 96;
const OMNI: u64 = 97;
const RAM: u64 = 98;

/// The movers that may take the shortcut: an unarmed and an armed Infantry,
/// an unarmed and an armed Unit, and an armed Crusher, an armed OmniCrusher
/// and an unarmed Crusher.
const MOVERS: [u64; 7] = [ENGINEER, GI, TRUCK, TANK, CRUSHER, OMNI, RAM];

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
        (GI, "GI", EntityCategory::Infantry, LocomotorKind::Walk),
        (TANK, "TANK", EntityCategory::Unit, LocomotorKind::Drive),
        (CRUSHER, "CRUSHER", EntityCategory::Unit, LocomotorKind::Drive),
        (OMNI, "OMNI", EntityCategory::Unit, LocomotorKind::Drive),
        (RAM, "RAM", EntityCategory::Unit, LocomotorKind::Drive),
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

/// Mover `id`'s receiver, reading kept `facts`, or the world when `None`.
fn receiver<'a>(
    sim: &'a Simulation,
    rules: &'a RuleSet,
    id: u64,
    facts: Option<&'a EntryFacts>,
) -> FootEntryReceiver<'a> {
    foot_entry_receiver(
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
        facts,
    )
    .unwrap()
}

/// Mover `id`'s step to `target`: the shortcut's answer through `kept`
/// facts, and the full body's from the world.
fn step_through(
    sim: &Simulation,
    rules: &RuleSet,
    kept: &EntryFacts,
    id: u64,
    target: (i16, i16),
    args: InfantryEntryArgs,
) -> (Option<u8>, Result<u8, String>) {
    let batched = receiver(sim, rules, id, Some(kept));
    let world = receiver(sim, rules, id, None);
    let target = cell(sim, target);
    (
        plain_entry(&batched.live, &batched.mover, target, args, false),
        full_foot_entry(&world.live, &world.mover, target, args, false),
    )
}

/// Mover `id`'s step to `target`: the shortcut's answer through a path
/// batch's facts, whose searches share their ground lists, and the full
/// body's from the world.
fn step_to(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    target: (i16, i16),
    args: InfantryEntryArgs,
) -> (Option<u8>, Result<u8, String>) {
    let kept = EntryFacts::fitted(&sim.substrate.entities, sim.map.resolved_terrain.as_ref());
    step_through(sim, rules, &kept, id, target, args)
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

/// Mover `id`'s step to `TARGET` through facts that share no ground list,
/// as the movement pass and a search at a Foot's own turn keep them, so the
/// shortcut walks the list itself.
fn walk(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    args: InfantryEntryArgs,
) -> (Option<u8>, Result<u8, String>) {
    let mut kept = EntryFacts::default();
    let cells = sim
        .map
        .resolved_terrain
        .as_ref()
        .map_or(0, |terrain| terrain.cells().len());
    kept.reset(cells, sim.substrate.entities.slot_count());
    step_through(sim, rules, &kept, id, TARGET, args)
}

/// The price a batch that shares its ground lists keeps for mover `id`'s
/// fresh step onto `TARGET`, if any.
fn priced(sim: &Simulation, rules: &RuleSet, id: u64) -> Option<u8> {
    let kept = EntryFacts::fitted(&sim.substrate.entities, sim.map.resolved_terrain.as_ref());
    let batched = receiver(sim, rules, id, Some(&kept));
    let NativeCellIdentity::Real(target) = cell(sim, TARGET) else {
        unreachable!("the target is a real cell")
    };
    let (live, mover) = (&batched.live, &batched.mover);
    read_ground_traffic(live, live.cell_facts(&kept, target))?
        .price(mover, || armed_against_enemy(live, mover))
}

/// Mover `id`'s step to `TARGET` admitted through kept `facts`
/// ([`EntryReadContext::admit_step`]), and as the world answers it.
fn admitted(
    sim: &Simulation,
    rules: &RuleSet,
    facts: &EntryFacts,
    id: u64,
    args: InfantryEntryArgs,
) -> (Result<u8, String>, Result<u8, String>) {
    let (slot, actor) = sim.substrate.entities.get_in_hot_slot(id).unwrap();
    let target = cell(sim, TARGET);
    (
        sim.entry_read_context_for_test(rules, Some(facts))
            .admit_step(slot, actor, target, args),
        sim.entry_read_context_for_test(rules, None)
            .admit_step(slot, actor, target, args),
    )
}

/// What [`EntryReadContext::admit`] answers mover `id`'s step to `TARGET`
/// with before it reads the rest of the mover, if anything.
fn empty_exit(
    sim: &Simulation,
    rules: &RuleSet,
    facts: &EntryFacts,
    id: u64,
    args: InfantryEntryArgs,
) -> Option<u8> {
    let live = sim.entry_read_context_for_test(rules, Some(facts));
    let actor = sim.substrate.entities.get(id).unwrap();
    let obj = sim
        .interner
        .object_type_in_category(actor.type_ref(), actor.category().into(), rules)
        .unwrap();
    let infantry = actor.category() == EntityCategory::Infantry;
    if !infantry && obj.movement_restricted_to.is_some() {
        return None;
    }
    let has_tubes = live.terrain().has_tubes();
    let step = plain_step(&live, facts, cell(sim, TARGET), args, has_tubes, false)?;
    if !step.to.empty() {
        return None;
    }
    plain_empty_entry(
        &live,
        facts,
        step,
        args.direction,
        has_tubes,
        || infantry && actor.seldom.tether.partner().is_some(),
        PlainCell::speed_row(obj.speed_type),
    )
}

/// Object `id`, a `name` of `house`, listed in `TARGET`'s ground list once
/// `dress` has set it up.
fn stand(
    sim: &mut Simulation,
    id: u64,
    name: &str,
    house: &str,
    category: EntityCategory,
    dress: impl FnOnce(&mut GameEntity),
) {
    let mut object = GameEntity::test_default(id, name, house, 16, 15);
    object.set_owner_for_test(sim.intern(house));
    object.set_type_ref_for_test(sim.intern(name));
    object.set_category_for_test(category);
    dress(&mut object);
    sim.substrate.entities.insert(object);
    sim.substrate.occupancy.add(
        16,
        15,
        id,
        MovementLayer::Ground,
        None,
        CellListInsertion::from_category(category),
    );
}

/// Fully cloaked.
fn cloaked(object: &mut GameEntity) {
    let mut cloak = CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    object.set_cloak_for_test(Some(Box::new(cloak)));
}

/// Disguised.
fn disguised(object: &mut GameEntity) {
    let mut disguise = DisguiseRuntime::new(0);
    disguise.acquire(0, None, None);
    object.seldom.disguise = Some(disguise);
}

/// `Crushable=yes`.
fn crushable(object: &mut GameEntity) {
    object.set_crushable_for_test(true);
}

/// An Infantry on the move.
fn walking(object: &mut GameEntity) {
    let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Walk);
    let LocomotorRuntimePayload::Walk(walk) = locomotor.runtime_payload_mut_for_test() else {
        unreachable!("a Walk locomotor")
    };
    walk.set_moving_for_test(true);
    object.locomotor = Some(locomotor);
}

fn east(sim: &Simulation, height: i32) -> InfantryEntryArgs {
    InfantryEntryArgs {
        direction: EAST,
        height,
        previous_cell: Some(cell(sim, SOURCE)),
    }
}

/// [`east`] at ground height as a fresh movement step, which names no
/// previous cell.
fn fresh_east(sim: &Simulation) -> InfantryEntryArgs {
    InfantryEntryArgs {
        previous_cell: None,
        ..east(sim, 0)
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
    // With both houses represented the original list ordering matters: the
    // batch keeps no price, and the shortcut walks the list as the body does.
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
    for id in [ENGINEER, TRUCK] {
        assert_eq!(priced(&sim, &rules, id), None, "mover {id}");
    }
    check(&sim);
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

/// Every raw claim and reservation over up to four friendly Infantry is
/// answered, as the full body answers it: by the batch's shared price, or,
/// where a hostile reservation leaves the batch none, by the walk.
#[test]
fn shared_prices_match_entry_for_subcell_and_vehicle_reservations() {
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
                    assert_eq!(
                        fast.map(Ok),
                        Some(full),
                        "count={count} bits={bits} owner={owner:?} mover={id}"
                    );
                }
            }
        }
    }
}

/// [`EntryReadContext::admit`] answers a step onto an empty cell before it
/// reads the rest of the mover, as the full body answers: open ground, a
/// zero land row, a tethered Infantry over a zero Foot row, and a higher
/// level the path height has reached. A Unit restricted to a land type, a
/// step at another height, a wall or a crate, and a structural bridge or a
/// tube on either cell are left to the rest of the check, which answers as
/// the body does too.
#[test]
fn an_empty_step_is_admitted_before_the_mover_is_read() {
    let movers = [ENGINEER, GI, TRUCK, TANK, BOAT];
    let zero = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    // `exits` is what the empty-step exit answers each of `movers`, `None`
    // where it leaves the step to the rest of the check.
    let case = |change: &dyn Fn(&mut Simulation), height: i32, exits: [Option<u8>; 5]| {
        let (mut sim, rules) = fixture();
        change(&mut sim);
        let facts = EntryFacts::fitted(&sim.substrate.entities, sim.map.resolved_terrain.as_ref());
        for (id, exit) in movers.into_iter().zip(exits) {
            let from_source = east(&sim, height);
            let fresh = InfantryEntryArgs {
                previous_cell: None,
                ..from_source
            };
            for args in [from_source, fresh] {
                let (kept, full) = admitted(&sim, &rules, &facts, id, args);
                assert_eq!(kept, full, "mover {id}, {args:?}");
                assert_eq!(
                    empty_exit(&sim, &rules, &facts, id, args),
                    exit,
                    "mover {id}, {args:?}"
                );
                if let Some(code) = exit {
                    assert_eq!(full, Ok(code), "mover {id}, {args:?}");
                }
            }
        }
    };
    let open = [Some(0), Some(0), Some(0), Some(0), None];
    case(&|_| {}, 0, open);
    // Zero land rows: Wheel refuses only the truck, Foot both Infantry
    // unless tethered.
    case(
        &|sim| terrain_cell(sim, TARGET).speed_costs.wheel = zero,
        0,
        [Some(0), Some(0), Some(7), Some(0), None],
    );
    case(
        &|sim| terrain_cell(sim, TARGET).speed_costs.foot = zero,
        0,
        [Some(7), Some(7), Some(0), Some(0), None],
    );
    case(
        &|sim| {
            terrain_cell(sim, TARGET).speed_costs.foot = zero;
            sim.substrate
                .entities
                .get_mut(ENGINEER)
                .unwrap()
                .seldom
                .tether
                .set_for_test(Some(TRUCK));
        },
        0,
        [Some(0), Some(7), Some(0), Some(0), None],
    );
    // A higher target: answered at the path height that reached it, left to
    // the rest of the check at another.
    case(&|sim| terrain_cell(sim, TARGET).level = 1, 1, open);
    case(&|sim| terrain_cell(sim, TARGET).level = 1, 0, [None; 5]);
    // A wall, a crate, and a structural bridge or a tube on either cell.
    for overlay in [2, 4] {
        case(
            &|sim| {
                sim.map
                    .overlay_grid
                    .as_mut()
                    .unwrap()
                    .place_overlay(16, 15, overlay, 0);
            },
            0,
            [None; 5],
        );
    }
    for at in [TARGET, SOURCE] {
        case(
            &|sim| terrain_cell(sim, at).bridge_facts.raw_flags = 0x100,
            0,
            [None; 5],
        );
        case(&|sim| tube_at(sim, at), 0, [None; 5]);
    }
}

/// With no ground list shared, the shortcut walks a list of two or three
/// objects, of the mover's house, of an enemy house or of both, as the full
/// body walks it, counting standing Infantry and clearing a Unit's own
/// claim. A building in the list, or a disguised enemy an armed Infantry
/// would have to see through, is left to the full body.
#[test]
fn a_walked_list_of_several_objects_answers_as_the_full_body() {
    let infantry = EntityCategory::Infantry;
    let unit = EntityCategory::Unit;
    // Each of `MOVERS`' answers; `declined` lists the movers it leaves to the
    // full body.
    let walked = |setup: &dyn Fn(&mut Simulation), declined: &[u64]| -> [Option<u8>; 7] {
        let (mut sim, rules) = fixture();
        setup(&mut sim);
        // Cell lists name their objects' slots, as after a sync.
        sim.substrate
            .occupancy
            .sync_entity_slots(&sim.substrate.entities);
        MOVERS.map(|id| {
            let (fast, full) = walk(&sim, &rules, id, fresh_east(&sim));
            if declined.contains(&id) {
                assert_eq!(fast, None, "mover {id}");
            } else {
                assert_eq!(fast.map(Ok), Some(full), "mover {id}");
            }
            fast
        })
    };
    let full_byte = |sim: &mut Simulation| {
        let owner = sim.intern("Americans");
        sim.substrate
            .raw_cell_occupation
            .mark_ground_infantry_for_test(16, 15, 0x1c, owner);
    };
    walked(
        &|sim| {
            for id in 100..102 {
                stand(sim, id, "ENGINEER", "Americans", infantry, |_| {});
            }
        },
        &[],
    );
    // Over a full raw byte the house holds, exactly three standing Infantry
    // turn an Infantry's 2 into 6.
    let three = walked(
        &|sim| {
            for id in 100..103 {
                stand(sim, id, "ENGINEER", "Americans", infantry, |_| {});
            }
            full_byte(sim);
        },
        &[],
    );
    assert_eq!(three[0], Some(6));
    let one_walking = walked(
        &|sim| {
            stand(sim, 100, "ENGINEER", "Americans", infantry, walking);
            for id in 101..103 {
                stand(sim, id, "ENGINEER", "Americans", infantry, |_| {});
            }
            full_byte(sim);
        },
        &[],
    );
    assert_eq!(one_walking[0], Some(2));
    // A friendly Infantry and a friendly Unit over a vehicle's claim.
    walked(
        &|sim| {
            sim.substrate.raw_cell_occupation.mark_ground(16, 15, 0x20);
            stand(sim, 100, "ENGINEER", "Americans", infantry, |_| {});
            stand(sim, 101, "TRUCK", "Americans", unit, |_| {});
        },
        &[],
    );
    // The truck listed itself over its own claim, beside a walking friend:
    // it passes its own claim.
    let own_claim = walked(
        &|sim| {
            sim.substrate.raw_cell_occupation.mark_ground(16, 15, 0x20);
            sim.substrate.occupancy.add(
                16,
                15,
                TRUCK,
                MovementLayer::Ground,
                None,
                CellListInsertion::from_category(unit),
            );
            stand(sim, 100, "ENGINEER", "Americans", infantry, walking);
        },
        &[],
    );
    assert_eq!(own_claim[2], Some(0));
    // Enemies: two Infantry, one crushable; an Infantry, a Unit and a
    // cloaked Infantry.
    walked(
        &|sim| {
            stand(sim, 100, "ENGINEER", "Russians", infantry, |_| {});
            stand(sim, 101, "ENGINEER", "Russians", infantry, crushable);
        },
        &[],
    );
    walked(
        &|sim| {
            stand(sim, 100, "ENGINEER", "Russians", infantry, |_| {});
            stand(sim, 101, "TANK", "Russians", unit, |_| {});
            stand(sim, 102, "GI", "Russians", infantry, cloaked);
        },
        &[],
    );
    // Both houses.
    walked(
        &|sim| {
            stand(sim, 100, "ENGINEER", "Americans", infantry, |_| {});
            stand(sim, 101, "ENGINEER", "Russians", infantry, |_| {});
            stand(sim, 102, "TRUCK", "Americans", unit, |_| {});
        },
        &[],
    );
    walked(
        &|sim| {
            stand(sim, 100, "ENGINEER", "Americans", infantry, |_| {});
            stand(sim, 101, "GI", "Russians", infantry, disguised);
        },
        &[GI],
    );
    walked(
        &|sim| {
            stand(sim, 100, "ENGINEER", "Americans", infantry, |_| {});
            stand(
                sim,
                101,
                "CABHUT",
                "Americans",
                EntityCategory::Structure,
                |_| {},
            );
        },
        &MOVERS,
    );
}

/// A batch prices a list of one enemy house once for every mover, as the
/// full body walks it: armed and unarmed Infantry and Units, a Crusher and an
/// OmniCrusher against crushable, uncrushable and OmniCrushResistant=
/// objects, cloaked objects, and a disguised Infantry that only an armed
/// Infantry must see through, over the claims and reservations of the cell.
#[test]
fn a_batch_prices_an_enemy_house_once_for_every_mover() {
    let infantry = EntityCategory::Infantry;
    let unit = EntityCategory::Unit;
    // `answers` is each of `MOVERS`' answer: the batch's price, the
    // shortcut's and the full body's; `None` where the batch keeps no price
    // and the shortcut leaves the step to the full body.
    let priced_as = |setup: &dyn Fn(&mut Simulation), answers: [Option<u8>; 7]| {
        let (mut sim, rules) = fixture();
        setup(&mut sim);
        sim.substrate
            .occupancy
            .sync_entity_slots(&sim.substrate.entities);
        for (id, answer) in MOVERS.into_iter().zip(answers) {
            let (fast, full) = step(&sim, &rules, id, fresh_east(&sim));
            assert_eq!(priced(&sim, &rules, id), answer, "mover {id}: shared price");
            assert_eq!(fast, answer, "mover {id}: shortcut");
            if let Some(code) = answer {
                assert_eq!(full, Ok(code), "mover {id}: full body");
            }
        }
    };
    let enemy = |sim: &mut Simulation, id: u64, dress: fn(&mut GameEntity)| {
        stand(sim, id, "ENGINEER", "Russians", infantry, dress);
    };
    let reserve = |sim: &mut Simulation, bits: u8| {
        let owner = sim.intern("Russians");
        sim.substrate
            .raw_cell_occupation
            .mark_ground_infantry_for_test(16, 15, bits, owner);
    };
    let (zero, one, two, five, seven) = (Some(0), Some(1), Some(2), Some(5), Some(7));
    //                      ENGINEER GI   TRUCK  TANK  CRUSHER OMNI RAM
    priced_as(
        &|sim| enemy(sim, 100, |_| {}),
        [seven, zero, seven, five, five, zero, seven],
    );
    priced_as(
        &|sim| enemy(sim, 100, crushable),
        [seven, zero, seven, five, zero, zero, zero],
    );
    priced_as(
        &|sim| {
            enemy(sim, 100, |_| {});
            assert!(
                sim.substrate
                    .entities
                    .set_omni_crush_resistant_for_test(100, true)
            );
        },
        [seven, zero, seven, five, five, five, seven],
    );
    priced_as(
        &|sim| stand(sim, 100, "TANK", "Russians", unit, |_| {}),
        [seven, five, seven, five, five, zero, seven],
    );
    priced_as(
        &|sim| stand(sim, 100, "GI", "Russians", infantry, cloaked),
        [one; 7],
    );
    priced_as(
        &|sim| stand(sim, 100, "GI", "Russians", infantry, disguised),
        [seven, None, seven, five, five, zero, seven],
    );
    // A vehicle's claim on the cell, and the enemy house's reservations.
    priced_as(
        &|sim| {
            enemy(sim, 100, |_| {});
            sim.substrate.raw_cell_occupation.mark_ground(16, 15, 0x20);
        },
        [seven, two, seven, five, five, two, seven],
    );
    priced_as(
        &|sim| {
            enemy(sim, 100, |_| {});
            reserve(sim, 0x04);
        },
        [seven, five, seven, five, five, zero, seven],
    );
    priced_as(
        &|sim| {
            enemy(sim, 100, cloaked);
            reserve(sim, 0x1c);
        },
        [seven, five, one, one, one, one, one],
    );
    // Full sub-cells nobody holds.
    priced_as(
        &|sim| {
            enemy(sim, 100, |_| {});
            sim.substrate.raw_cell_occupation.mark_ground(16, 15, 0x1c);
        },
        [seven, seven, seven, five, five, zero, seven],
    );
    // Several objects: one crushable, one not, and a cloaked Unit.
    priced_as(
        &|sim| {
            enemy(sim, 100, |_| {});
            enemy(sim, 101, crushable);
            stand(sim, 102, "TANK", "Russians", unit, cloaked);
        },
        [seven, one, seven, five, five, one, seven],
    );
    // A crushable Unit under a vehicle's claim: every crusher is admitted
    // onto the Unit it crushes.
    priced_as(
        &|sim| {
            stand(sim, 100, "TANK", "Russians", unit, crushable);
            sim.substrate.raw_cell_occupation.mark_ground(16, 15, 0x20);
        },
        [seven, five, seven, five, zero, zero, zero],
    );
}

#[test]
fn admit_step_fast_occupied_path_matches_full_entry_for_missions_tubes_and_defer_full() {
    use crate::sim::combat::TargetKind;
    use crate::sim::mission::MissionId;
    use crate::sim::mission::state::MissionTestFixture;

    let (mut sim, rules) = fixture();
    // Place a friendly moving vehicle at TARGET and sync EntryFacts (enabling GroundTraffic).
    stand(&mut sim, 100, "TRUCK", "Americans", EntityCategory::Unit, |u| {
        u.navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 17, ry: 15 }));
    });
    sim.substrate
        .entities
        .set_foot_occupation_enabled_for_test(100, true);
    let mut facts = EntryFacts::default();
    let sync = |facts: &mut EntryFacts, sim: &mut Simulation| {
        let bounds = sim.playfield_bounds();
        let frame = sim.session.binary_frame();
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        facts.sync_for_pass(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &mut sim.substrate.raw_cell_occupation,
            &sim.terrain_objects,
            terrain,
            sim.map.overlay_grid.as_ref(),
            bounds,
            frame,
            &rules,
        );
    };
    sync(&mut facts, &mut sim);
    assert!(
        facts.ground_traffic(0, || None).is_some(),
        "sync_for_pass enables per-pass GroundTraffic"
    );

    let args = fresh_east(&sim);
    for id in MOVERS {
        let (kept, full) = admitted(&sim, &rules, &facts, id, args);
        assert_eq!(kept, full, "mover {id} with shared GroundTraffic");
    }

    // AreaGuard without entity ArchiveTarget stays on fast path; with entity ArchiveTarget matches full (7).
    let set_mission = |sim: &mut Simulation, id: u64, mission: MissionType, archive: Option<u64>, nav: Option<NavTargetRef>| {
        let frame = sim.session.binary_frame();
        let (entity, m) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
        m.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(mission),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: frame,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(frame),
        });
        entity.set_archive_target(archive.map(TargetKind::Entity));
        entity.navigation.set_nav_com_for_test(nav);
    };
    set_mission(&mut sim, TANK, MissionType::AreaGuard, None, None);
    set_mission(&mut sim, GI, MissionType::AreaGuard, None, None);
    sync(&mut facts, &mut sim);
    for id in [TANK, GI] {
        let (kept, full) = admitted(&sim, &rules, &facts, id, args);
        assert_eq!(kept, full, "AreaGuard without entity archive target for mover {id}");
        let (fast, _) = step_through(&sim, &rules, &facts, id, TARGET, args);
        assert_eq!(fast.map(Ok), Some(full), "AreaGuard without entity archive target uses plain path");
    }
    set_mission(&mut sim, TANK, MissionType::AreaGuard, Some(100), None);
    set_mission(&mut sim, GI, MissionType::AreaGuard, Some(100), None);
    sync(&mut facts, &mut sim);
    for id in [TANK, GI] {
        let (kept, full) = admitted(&sim, &rules, &facts, id, args);
        assert_eq!(kept, Ok(7), "AreaGuard guarding blocker must refuse");
        assert_eq!(kept, full);
    }

    // Enter without object NavCom stays on fast path; with object NavCom admits the target Unit (0).
    set_mission(
        &mut sim,
        TANK,
        MissionType::Enter,
        None,
        Some(NavTargetRef::Cell { rx: 16, ry: 15 }),
    );
    sync(&mut facts, &mut sim);
    let (kept, full) = admitted(&sim, &rules, &facts, TANK, args);
    assert_eq!(kept, full);
    set_mission(
        &mut sim,
        TANK,
        MissionType::Enter,
        None,
        Some(NavTargetRef::Object { id: 100 }),
    );
    sync(&mut facts, &mut sim);
    let (kept, full) = admitted(&sim, &rules, &facts, TANK, args);
    assert_eq!(kept, Ok(0));
    assert_eq!(kept, full);
    set_mission(&mut sim, TANK, MissionType::Guard, None, None);
    set_mission(&mut sim, GI, MissionType::Guard, None, None);

    // Stopping blocker without changing cells must invalidate GroundTraffic on the next sync_for_pass.
    sim.substrate
        .entities
        .get_mut(100)
        .unwrap()
        .navigation
        .set_nav_com_for_test(None);
    sync(&mut facts, &mut sim);
    let (kept, full) = admitted(&sim, &rules, &facts, TANK, args);
    assert_eq!(kept, Ok(6), "stopped friendly unit must switch price from 2 to 6");
    assert_eq!(kept, full);

    // A map with a tube elsewhere still lets flat non-tube cells take the plain occupied path.
    tube_at(&mut sim, (5, 5));
    sync(&mut facts, &mut sim);
    for id in MOVERS {
        let (kept, full) = admitted(&sim, &rules, &facts, id, args);
        assert_eq!(kept, full, "mover {id} on map with distant tube");
        let (fast, _) = step_through(&sim, &rules, &facts, id, TARGET, args);
        assert_eq!(fast.map(Ok), Some(full), "distant tube must not disable plain occupied entry");
    }

    // Adding a structure caches GroundTraffic::DEFER_FULL and still matches full_foot_entry.
    stand(&mut sim, 101, "CABHUT", "Americans", EntityCategory::Structure, |_| {});
    sync(&mut facts, &mut sim);
    for id in MOVERS {
        let (kept, full) = admitted(&sim, &rules, &facts, id, args);
        assert_eq!(kept, full, "mover {id} with structure in cell");
    }
    let target_idx = sim.map.resolved_terrain.as_ref().unwrap().index(16, 15).unwrap();
    let cached_traffic = facts.ground_traffic(target_idx, || unreachable!("must already be cached"));
    assert!(
        cached_traffic.is_some_and(|gt| gt.is_defer_full()),
        "structure cell must cache DEFER_FULL sentinel"
    );
}
