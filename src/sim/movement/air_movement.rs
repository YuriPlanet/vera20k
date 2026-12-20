//! Fly movement helpers shared by the Process host
//! (`Simulation::fly_process`, `0x004CCB40`) and its callers: the paid speed,
//! the target speed and its ramp, the height step's inputs and the flight
//! queries. Jumpjet, Rocket and Parachute have separate owners.
//!
//! The vertical range is compared against original instructions in
//! `fly_height`, the target speed in `fly_target_speed`, the whole Process
//! in `fly_process`.

use crate::map::entities::EntityCategory;
use crate::sim::components::DriveCoord;
#[cfg(test)]
use crate::util::fixed_math::SimFixed;
#[cfg(test)]
use crate::util::native_x87::NativeF64Bits;
pub use vera20k_sim_world::sim::movement::air_movement_state::object_flight_predicate;

pub use vera20k_sim_world::sim::movement::state::{
    FlySlowFacts, FlySpeedFacts, MIN_CREEP_SPEED, current_fly_speed, fly_may_slow,
};

/// `TechnoTypeClass` constructor `SlowdownDistance` (`0x00710BB2`), for a
/// mover without a resolved type.
const DEFAULT_SLOWDOWN_DISTANCE: i32 = 500;

/// The facts [`FlyRuntime::write_target_speed`] reads from a live mover. Ammo is
/// represented on Aircraft only; no stock non-aircraft owner flies. Native reads
/// them in `FlyLocomotionClass::UpdateFlightMotion` (`0x004CD600`), `0x004CE145..0x004CE2DB`.
pub(crate) fn fly_speed_facts(
    entity: &crate::sim::game_entity::GameEntity,
    health: crate::sim::combat::Health,
    on_bridge: bool,
    has_target: bool,
    distance: i32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> FlySpeedFacts {
    let aircraft = entity.category() == EntityCategory::Aircraft;
    let object =
        rules_context.and_then(|(rules, interner)| interner.object_type(entity.type_ref(), rules));
    let strafe_or_fighter = aircraft
        && rules_context
            .zip(object)
            .is_some_and(|((rules, _), object)| {
                object.fighter
                    || crate::sim::combat::combat_weapon::aircraft_strafes(
                        rules,
                        object,
                        entity.veterancy.rank(),
                    )
            });
    FlySpeedFacts {
        health: health.current(),
        height: current_fly_height(entity, on_bridge, terrain),
        distance,
        slow: FlySlowFacts {
            aircraft,
            locked: entity
                .mission_leaf
                .as_aircraft()
                .is_some_and(|leaf| leaf.action_latch() != 0),
            fly_by: aircraft && object.is_some_and(|o| o.fly_by),
            strafe_or_fighter,
            ammo: entity.ammo_current(),
        },
        hunter_seeker: object.is_some_and(|o| o.hunter_seeker),
        target: has_target,
        slowdown_distance: object.map_or(DEFAULT_SLOWDOWN_DISTANCE, |o| o.slowdown_distance),
    }
}

/// Shared represented MoveTo/BeginTakeoff refusal gates. EMP still requires
/// its missing native owner, and Foot+6A0 paralysis
/// ([`FootParasite::is_paralyzed`](crate::sim::combat::parasite::FootParasite::is_paralyzed))
/// is not read here yet; do not substitute deploy state.
pub(crate) fn fly_coordinate_admitted(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
) -> bool {
    !entity.locomotor.as_ref().is_some_and(|l| !l.is_powered())
        && !super::locomotor_owner::owner_is_warping(entity, status)
}

/// `FlyLocomotionClass::Get_Status @ 0x004CFE50` (ILocomotion `+0x90`): 1
/// while descending, 0 while ascending, else 2 moving (`Is_Moving`) or 3.
/// `None` without a Fly locomotor.
pub(crate) fn fly_status(entity: &crate::sim::game_entity::GameEntity) -> Option<i32> {
    let state = entity.locomotor.as_ref()?.fly_runtime()?;
    Some(if state.landing() {
        1
    } else if state.taking_off() {
        0
    } else if super::motion_query::is_moving(entity) == Some(true) {
        2
    } else {
        3
    })
}

/// What an air Process visit reports to the object turn.
#[derive(Debug, Clone, Copy, Default)]
pub struct AirMovementTickStats {
    /// A Jumpjet's cruise ended or it touched down this visit.
    pub arrivals: u32,
    /// A dead Fly's fall reached the ground this visit: Process ends in the
    /// impact (`Simulation::fly_crash_impact`), which its caller commits.
    pub impact: bool,
    /// A Jumpjet reached touchdown54C8F0. Its host has already run PerCell2
    /// and class NULL synchronously, even when their effects abort landing.
    pub touched_down: bool,
    /// A receiver Process ran synchronously (a dropped Jumpjet's impact)
    /// changed a bridge.
    pub bridge_state_changed: bool,
}

/// `ObjectClass::GetHeight @ 0x005F5F40`, shared by every object vtable
/// (`+0x1C8`): the Location's Z less the ground under it and, on a bridge, the
/// deck. An exact coordinate is the Location's Z. An object without one
/// stands on its ground ([`object_world_z_leptons`]), so its height is 0.
///
/// [`object_world_z_leptons`]: super::ground_pose::object_world_z_leptons
pub fn current_fly_height(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> i32 {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    queried_flight_height(entity, on_bridge, cells.as_ref())
}

/// Aircraft IFlyControl41B6A0 through its shared live cargo/radio owner.
/// Read-only locomotor and presentation callers must use the same landing base.
pub fn aircraft_landing_base(
    entity: &crate::sim::game_entity::GameEntity,
    entities: &crate::sim::entity_store::EntityStore,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> i32 {
    crate::sim::aircraft::landing_base::landing_base(entity, entities, rules_context)
}

/// [`current_fly_height`] through the caller's cell query. A draw passes its
/// isolated query, so a miss stamps its own dummy, not the simulation's.
#[inline]
pub fn queried_flight_height(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> i32 {
    queried_flight_height_with_quiet(entity, on_bridge, cells).0
}

/// [`queried_flight_height`] together with whether the lookup stamped nothing
/// (no lookup needed, or the single lookup resolved a real allocated cell).
/// Avoids issuing a second terrain lookup to check quietness in hot range loops.
#[inline]
pub(crate) fn queried_flight_height_with_quiet(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> (i32, bool) {
    sample_height(entity, on_bridge, cells, |cells, x, y| {
        cells.lookup_world(x, y)
    })
}

/// Read just the attack decision for a target. The non-stamping lookup
/// below lets a selection share the map without allocating a private
/// fallback cell for every attacker.
#[inline]
pub fn above_manual_attack_cutoff(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    above_manual_target_cutoff(entity, on_bridge, cells.as_ref())
}

/// Object attacks and ordinary vehicle repairs require a height strictly above
/// -20, even under force fire. A pointer query must never stamp a missing cell.
#[inline]
pub fn above_manual_target_cutoff(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    use crate::map::cell_index::NativeCellIdentity;
    let (height, _) = sample_height(entity, on_bridge, cells, |cells, x, y| {
        cells
            .find_world(x, y)
            .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real)
    });
    height > -20
}

#[inline]
fn sample_height(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    resolve: impl FnOnce(
        &crate::map::resolved_terrain::NativeCellQuery<'_>,
        i32,
        i32,
    ) -> crate::map::cell_index::NativeCellIdentity,
) -> (i32, bool) {
    let Some(z) = entity.position.exact_z_leptons() else {
        return (0, true);
    };
    let Some(cells) = cells else {
        return (super::ground_pose::height_at_z(z, 0, on_bridge), true);
    };
    let [x, y] = super::ground_pose::position_world_xy(&entity.position);
    let coord = DriveCoord { x, y, z };
    let cell = resolve(cells, x, y);
    let quiet = matches!(cell, crate::map::cell_index::NativeCellIdentity::Real(_));
    (height_in_resolved_cell(coord, on_bridge, cells, cell), quiet)
}

#[inline]
fn height_in_resolved_cell(
    coord: DriveCoord,
    on_bridge: bool,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    cell: crate::map::cell_index::NativeCellIdentity,
) -> i32 {
    if matches!(cell, crate::map::cell_index::NativeCellIdentity::Real(_))
        && !on_bridge
        && let Some(level) = cells.terrain().uniform_flat_level()
    {
        let surface = crate::util::lepton::flat_ground_height_leptons(level);
        debug_assert_eq!(
            Ok(surface),
            crate::sim::sim_geo::ground_height_in_cell(cells, cell, coord)
        );
        return coord.z.wrapping_sub(surface);
    }
    if on_bridge && let Some(deck) = super::ground_pose::corrected_deck_z(cells.terrain(), cell) {
        return coord.z.wrapping_sub(deck);
    }
    match crate::sim::sim_geo::ground_height_in_cell(cells, cell, coord) {
        Ok(ground) => coord
            .z
            .wrapping_sub(super::ground_pose::z_at_height(ground, 0, on_bridge)),
        Err(_) => super::ground_pose::height_at_z(coord.z, 0, on_bridge),
    }
}

/// Object5F5F40: retained Location less the live ground and optional deck.
/// Techno, Terrain and the Anim draw (DrawIt42310A) queries use the same
/// ground/height boundary; a draw passes its isolated query.
#[inline]
pub fn object_height_in_query(
    coord: DriveCoord,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> i32 {
    let Some(cells) = cells else {
        return super::ground_pose::height_at_z(coord.z, 0, on_bridge);
    };
    let cell = cells.lookup_world(coord.x, coord.y);
    height_in_resolved_cell(coord, on_bridge, cells, cell)
}

/// Object virtual+50 /5F6B60. A marked grounded object is low; an unmarked
/// object is neither low nor high. This is not the complement of +54.
pub(crate) fn is_low_flying(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    query_flight_predicate(entity, status, cells.as_ref(), rules_context, false)
}

pub(crate) fn is_low_flying_in_query(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    query_flight_predicate(entity, status, Some(cells), rules_context, false)
}

/// Object virtual+54 /5F6B90 and Aircraft41B920. The two Rules-designated
/// missile aircraft ask their Rocket interface+80 instead of Mark/GetHeight.
/// Existing native comparisons: tools/spatial_oracle/foot_neighbors and
/// object_flight_height. Missing Rules context cannot dispatch named types.
pub fn is_high_flying(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    query_flight_predicate(entity, status, cells.as_ref(), rules_context, true)
}

/// The existing high-flight dispatch through a caller-owned query identity.
/// Presentation supplies an isolated query so drawing cannot stamp lockstep state.
pub fn is_high_flying_in_query(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    query_flight_predicate(entity, status, Some(cells), rules_context, true)
}

fn query_flight_predicate(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
    high: bool,
) -> bool {
    if let Some(moving) = missile_flight_override(entity, rules_context) {
        return moving == high;
    }
    if !status.cell_marked() {
        return false;
    }
    // Fast paths for grounded off-bridge entities on real cells: avoid loading
    // the hot terrain cell array or evaluating slope formulas when the map's
    // level bounds or uniform flat level already settle the threshold test.
    if !status.on_bridge()
        && let Some(cells) = cells
    {
        let Some(z) = entity.position.exact_z_leptons() else {
            return !high;
        };
        let threshold = crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32;
        if (0..threshold).contains(&z) && cells.terrain().level_span_min() >= 0 {
            let xy = super::ground_pose::position_world_xy(&entity.position);
            if cells.find_world(xy[0], xy[1]).is_some() {
                return !high;
            }
        } else if let Some(level) = cells.terrain().uniform_flat_level() {
            let xy = super::ground_pose::position_world_xy(&entity.position);
            if cells.find_world(xy[0], xy[1]).is_some() {
                let height = z.wrapping_sub(crate::util::lepton::flat_ground_height_leptons(level));
                return (height >= threshold) == high;
            }
        }
    }
    let height = queried_flight_height(entity, status.on_bridge(), cells);
    (height >= crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32) == high
}

/// [`is_high_flying_in_query`] (`high`) or [`is_low_flying_in_query`] with
/// the height [`queried_flight_height`] gives from `height`, which runs only
/// when the predicate reads it: a caller asking again may keep the height.
pub(crate) fn flight_predicate_with(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
    high: bool,
    height: impl FnOnce() -> i32,
) -> bool {
    if let Some(moving) = missile_flight_override(entity, rules_context) {
        // Aircraft41B920 returns moving; Aircraft41B980 returns !moving.
        return moving == high;
    }
    object_flight_predicate(status.cell_marked(), height, high)
}

fn missile_flight_override(
    entity: &crate::sim::game_entity::GameEntity,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Option<bool> {
    if entity.category() == EntityCategory::Aircraft
        && rules_context.is_some_and(|(rules, interner)| {
            // By name: the rules hold `V3RocketType=` and `DMislType=` as
            // names, and `interner.get` would cost a hash probe each. A
            // case-insensitive compare tests the lengths first, so for most
            // aircraft this is two length compares.
            let name = interner.resolve(entity.type_ref());
            name.eq_ignore_ascii_case(&rules.missile_spawn.v3.type_name)
                || name.eq_ignore_ascii_case(&rules.missile_spawn.dmisl.type_name)
        })
    {
        // Native asks the installed locomotor's `Is_Moving_Now` (`0x0041B965`,
        // `0x0041B9C5`). This reads the Rocket body directly: both types run
        // Rocket in retail, and `motion_query::is_moving_now` needs the frame
        // for its Drive and Ship turn arm, which the flight-level callers do
        // not carry.
        return Some(entity.locomotor.as_ref().is_some_and(|locomotor| {
            locomotor
                .rocket_runtime()
                .is_some_and(super::rocket_movement::RocketRuntime::is_moving_now)
        }));
    }
    None
}

/// The type's FlightLevel (type vt+0xBC): its `FlightLevel=`, else
/// `[General] FlightLevel=`. A world without rules has no type to ask; its
/// Fly flies at 500 (headless fixtures).
pub(crate) fn type_flight_level(
    entity: &crate::sim::game_entity::GameEntity,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> i32 {
    rules_context.map_or(500, |(rules, interner)| {
        interner
            .object_type(entity.type_ref(), rules)
            .map_or(rules.general.flight_level, |object| {
                object.flight_level(rules.general.flight_level)
            })
    })
}

/// Process's height step (`0x004CDD0D..0x004CDFB6`) on the object: GetHeight
/// from the placed Location, [`FlyRuntime::step_height`] and its SetHeight.
///
/// [`FlyRuntime::step_height`]: super::fly_height::FlyRuntime::step_height
pub(crate) fn update_fly_height(
    entity: &mut crate::sim::game_entity::GameEntity,
    status: &mut crate::sim::entity_store::HotStatus,
    health: crate::sim::combat::Health,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> super::fly_height::HeightOutput {
    let xy = super::ground_pose::position_world_xy(&entity.position);
    let ground_z = super::ground_pose::ground_surface_z_at(xy, false, terrain, None).unwrap_or(0);
    let bridge_deck_z = terrain.and_then(|grid| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(grid);
        let cell = cells.lookup_world(xy[0], xy[1]);
        (cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0)
            .then(|| super::ground_pose::deck_surface_z(&cells, cell, ground_z))
    });
    let object =
        rules_context.and_then(|(rules, interner)| interner.object_type(entity.type_ref(), rules));
    let flight_level = type_flight_level(entity, rules_context);
    let has_passenger = entity.category() == crate::map::entities::EntityCategory::Aircraft
        && entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| cargo.count() != 0);
    let on_bridge = status.on_bridge();
    let world_z = super::ground_pose::object_world_z_leptons(entity, on_bridge, terrain);
    let loco = entity
        .locomotor
        .as_mut()
        .expect("Fly process owns a locomotor");
    let output = loco
        .fly_runtime()
        .expect("Fly process owns Fly state")
        .step_height(super::fly_height::HeightInput {
            world_z,
            ground_z,
            on_bridge,
            bridge_deck_z,
            health: health.current(),
            has_passenger,
            is_dropship: object.is_some_and(|o| o.is_dropship),
            flight_level,
            hunter_seeker: rules_context
                .filter(|(rules, _)| rules.ares_form())
                .and_then(|(rules, _)| {
                    let o = object.filter(|o| o.hunter_seeker)?;
                    Some(o.techno_combat().hunter_seeker_climb(rules.ares_general()))
                }),
        });
    entity.position.put_z(output.world_z);
    status.on_bridge_mut().store(output.on_bridge);
    output
}

/// Fly `+0x34`: the Fly holds a move request. MoveTo sets it; only a
/// landing at its destination (`0x004CEF5F`) and Stop clear it.
#[cfg(any(test, feature = "test-support"))]
pub fn fly_moving(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.fly_runtime())
        .is_some_and(crate::sim::movement::fly_height::FlyRuntime::moving)
}

#[cfg(all(test, any(tests_sim_movement, tests_sim_a_b)))]
pub(crate) mod tests {
    use super::*;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::{AirMovePhase, LocomotorState};
    use crate::util::fixed_math::SIM_ONE;

    #[test]
    fn unit_over_a_depressed_lane_is_grounded_on_the_bridge() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{NativeCellQuery, test_flat_cell, test_grid};

        let mut terrain = test_grid(12, 12, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = if (x, y) == (6, 7) { 0 } else { 4 };
            cell
        });
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new((6, 6), 0, true),
            BridgeStampFamily::Nesw,
        );
        let cells = NativeCellQuery::canonical(&terrain);
        let point = DriveCoord {
            x: 6 * 256 + 128,
            y: 7 * 256 + 128,
            z: 832,
        };
        let height = || object_height_in_query(point, true, Some(&cells));
        assert_eq!(height(), 0);
        assert!(!object_flight_predicate(true, height, true));

        let mut tank = GameEntity::test_default(1, "MTNK", "Americans", 6, 7);
        for depth in [19, 20] {
            tank.position
                .set_exact_z_leptons_for_test(Some(point.z - depth));
            assert_eq!(
                above_manual_target_cutoff(&tank, true, Some(&cells)),
                depth == 19
            );
        }
    }

    #[test]
    fn manual_depth_uses_the_local_slope_and_leaves_missing_cells_untouched() {
        use crate::map::resolved_terrain::{NativeCellQuery, test_flat_cell, test_grid};
        let terrain = test_grid(12, 12, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = 3;
            cell.slope_type = 1;
            cell
        });
        terrain.stamp_dummy_cell_requested_coord(21, -47);
        terrain.test_set_dummy_cell_level_slope(2, 0);
        let cells = NativeCellQuery::canonical(&terrain);
        let _guard = terrain.shared_cell_dummy().guard_canonical_writes();
        for (x, level, slope) in [(7, 3, 1), (18, 2, 0)] {
            let mut tank = GameEntity::test_default(1, "MTNK", "Americans", x, 6);
            let [wx, wy] = crate::sim::movement::ground_pose::position_world_xy(&tank.position);
            let surface = crate::util::lepton::ground_height_leptons(level, slope, wx, wy).unwrap();
            for depth in [19, 20] {
                tank.position
                    .set_exact_z_leptons_for_test(Some(surface - depth));
                assert_eq!(
                    above_manual_target_cutoff(&tank, false, Some(&cells)),
                    depth == 19
                );
                assert_eq!(
                    above_manual_attack_cutoff(&tank, false, Some(&terrain)),
                    depth == 19
                );
                assert_eq!(terrain.dummy_cell_requested_coord(), (21, -47));
            }
        }
    }

    #[test]
    fn fly_move_to_a_cell_retains_its_centre_and_ascends() {
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 10, 10);
        entity.locomotor = Some(make_fly_loco());
        sim.substrate.entities.insert(entity);
        sim.interner = crate::sim::intern::test_interner();

        let ok = crate::sim::world::Simulation::move_air_coordinate(
            &mut sim.interner,
            &sim.session,
            &mut sim.substrate,
            &mut sim.sound_events,
            &sim.map.resolved_terrain,
            1,
            crate::sim::movement::target_cell_coord(20, 15, None),
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        assert!(ok);

        // MoveTo retains the cell's centre as the Fly destination and marks
        // it moving (`0x004CCE1C..0x004CCE6E`); no route.
        let (e, status) = sim.substrate.entities.get_with_status(1).expect("has entity");
        let fly = e.locomotor.as_ref().and_then(|l| l.fly_runtime()).unwrap();
        assert!(fly.moving());
        let destination = fly.destination();
        assert_eq!(
            (destination.x, destination.y),
            (20 * 256 + 128, 15 * 256 + 128)
        );
        assert!(e.navigation.path_replay().remaining_directions().is_empty());

        // Should trigger ascending.
        let loco = e.locomotor.as_ref().expect("has loco");
        assert_eq!(
            loco.air_phase(current_fly_height(
                e,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref()
            )),
            AirMovePhase::Ascending
        );
    }

    /// A vehicle Jumpjet's order takes its own `Move_To`: Foot's NavCom, then
    /// the locomotor's destination at the ordered cell's floor. Its phase is
    /// its own state field: `AirMovePhase` stays untouched.
    #[test]
    fn a_jumpjet_order_does_not_write_the_fly_phase() {
        // Unit orders now enter the class destination owner, whose type/speed
        // inputs come from the production rules and spawn path.
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
                 [VehicleTypes]\n0=SHAD\n\
                 [SHAD]\nStrength=300\nSpeed=12\nROT=5\n\
                 Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
                 SpeedType=Hover\nMovementZone=Fly\nJumpjetSpeed=30\n",
            ))
            .expect("Jumpjet Unit rules");
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let id = sim
            .spawn_object("SHAD", "Americans", 10, 10, 0, &rules)
            .expect("Jumpjet Unit");

        sim.assign_destination_represented(
            id,
            Some(crate::sim::components::NavTargetRef::cell(20, 15)),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("the Unit setter takes the cell");

        let e = sim.substrate.entities.get(id).expect("has entity");
        assert_eq!(
            crate::sim::movement::motion_query::is_moving(e),
            Some(true),
            "the order itself is accepted"
        );
        assert_eq!(
            e.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::cell(20, 15))
        );
        let runtime = e
            .locomotor
            .as_ref()
            .and_then(|l| l.jumpjet_runtime())
            .expect("jumpjet runtime");
        assert!(runtime.moving());
        assert_eq!(
            runtime.destination(),
            crate::sim::components::DriveCoord {
                x: 20 * 256 + 128,
                y: 15 * 256 + 128,
                z: 0
            }
        );
        assert_eq!(
            e.locomotor
                .as_ref()
                .unwrap()
                .air_phase(current_fly_height(
                    e,
                    sim.substrate.entities.on_bridge(e.stable_id()),
                    sim.map.resolved_terrain.as_ref()
                )),
            AirMovePhase::Landed
        );
    }

    #[test]
    fn fly_move_to_its_own_cell_still_moves() {
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        let mut entity = GameEntity::test_default(1, "ORCA", "Americans", 10, 10);
        entity.locomotor = Some(make_fly_loco());
        sim.substrate.entities.insert(entity);
        sim.interner = crate::sim::intern::test_interner();

        let ok = crate::sim::world::Simulation::move_air_coordinate(
            &mut sim.interner,
            &sim.session,
            &mut sim.substrate,
            &mut sim.sound_events,
            &sim.map.resolved_terrain,
            1,
            crate::sim::movement::target_cell_coord(10, 10, None),
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        assert!(ok);
        // Native MoveTo accepts a nonnull destination even at the owner cell.
        let e = sim.substrate.entities.get(1).expect("has entity");
        assert!(fly_moving(e));
    }

    fn make_fly_loco() -> LocomotorState {
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Fly);
        loco.fly_runtime_mut()
            .unwrap()
            .set_target_speed_for_test(SIM_ONE);
        loco
    }

    #[test]
    fn test_fly_speed_ramp() {
        let mut fly = crate::sim::movement::fly_height::FlyRuntime::default();
        fly.set_target_speed_for_test(SIM_ONE);
        // Original grounded MoveTo -> Process pays these fractions through
        // ApparentSpeed. The tenth PC53/chop addition is still below one.
        for native_paid in [3, 7, 10, 13, 17, 20, 24, 27, 31, 34] {
            fly.ramp_speed();
            assert_eq!(current_fly_speed(35, fly.current_speed()), native_paid);
        }
        assert_ne!(fly.current_speed(), NativeF64Bits::ONE);
        fly.ramp_speed();
        assert_eq!(fly.current_speed(), NativeF64Bits::ONE);
        assert_eq!(current_fly_speed(35, fly.current_speed()), 35);
    }

    #[test]
    fn test_fly_speed_ramp_decel() {
        let mut fly = crate::sim::movement::fly_height::FlyRuntime::default();
        fly.set_current_speed_for_test(SIM_ONE);
        for _ in 0..10 {
            fly.ramp_speed();
        }
        assert_eq!(fly.current_speed(), NativeF64Bits::POSITIVE_ZERO);
    }

    /// Every row of `tools/spatial_oracle/fly_target_speed`, the original
    /// Process target-speed writer, through [`FlyRuntime::write_target_speed`]: the
    /// gate, `0x004D0180`, HunterSeeker and the slowdown law. The declared Q16
    /// priors convert losslessly; both resulting binary64 stores match exactly.
    #[test]
    fn native_target_speed_rows() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_target_speed.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 374);
        for row in &rows {
            let input = &row["input"];
            let int = |name: &str, fallback: i64| input[name].as_i64().unwrap_or(fallback) as i32;
            let flag = |name: &str| input[name].as_bool().unwrap_or(false);
            let aircraft = input["kind"].as_str().unwrap_or("aircraft") == "aircraft";
            let class = input["class"].as_str().unwrap_or("neither");
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Fly);
            let destination = input["destination"]
                .as_array()
                .map_or([2944, 2688, 0], |xyz| {
                    [0, 1, 2].map(|n| xyz[n].as_i64().unwrap() as i32)
                });
            *loco.fly_runtime_mut().unwrap() = serde_json::from_value(serde_json::json!({
                "target_height": int("target_height", 1500),
                "taking_off": flag("taking_off"),
                "landing": flag("landing"),
                "destination": destination,
                "cruise_mode": flag("cruise"),
                "moving": true,
            }))
            .unwrap();
            let fly = loco.fly_runtime_mut().unwrap();
            fly.set_target_speed_for_test(SimFixed::from_bits(int("target_speed", 65536)));
            fly.set_current_speed_for_test(SimFixed::from_bits(int("current", 32768)));
            let facts = FlySpeedFacts {
                health: int("health", 100),
                // The takeoff rows stand over one level-0 cell.
                height: int("z", 1500),
                distance: int("distance", 0),
                slow: FlySlowFacts {
                    aircraft,
                    locked: flag("locked"),
                    fly_by: flag("fly_by"),
                    strafe_or_fighter: aircraft && matches!(class, "strafe" | "fighter"),
                    ammo: int("ammo", 1),
                },
                hunter_seeker: flag("hunter_seeker"),
                target: flag("target"),
                slowdown_distance: int("slowdown", 500),
            };
            loco.fly_runtime_mut().unwrap().write_target_speed(&facts);
            let fly = loco.fly_runtime().unwrap();
            for (actual, key) in [
                (fly.target_speed(), "target_speed_bits"),
                (fly.current_speed(), "current_bits"),
            ] {
                let native = u64::from_str_radix(row[key].as_str().unwrap(), 16).unwrap();
                assert_eq!(
                    actual.bits(),
                    native,
                    "{} {key}: {:016x} vs native {native:016x}",
                    input["name"],
                    actual.bits()
                );
            }
        }
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "object_flight_tests.rs"]
mod object_flight_tests;
