//! State that `movement::air_movement` owns.

use crate::map::entities::EntityCategory;
use crate::sim::components::DriveCoord;

/// Shared Object virtual+50/+54 (5F6B60/5F6B90), after class overrides.
/// Callers with a read-only terrain snapshot can supply its height without
/// stamping the simulation's shared fallback Cell (presentation does this).
pub fn object_flight_predicate(marked: bool, height: impl FnOnce() -> i32, high: bool) -> bool {
    // The original short-circuits before GetHeight; a map query can stamp the
    // shared fallback cell even when its numeric result would be discarded.
    marked && (height() >= crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32) == high
}

/// The runtime's `current_fly_height` through the caller's cell query. A draw passes its
/// isolated query, so a miss stamps its own dummy, not the simulation's.
#[inline]
pub fn queried_flight_height(
    entity: &crate::sim::game_entity_state::GameEntity,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> i32 {
    queried_flight_height_with_quiet(entity, on_bridge, cells).0
}

/// [`queried_flight_height`] together with whether the lookup stamped nothing
/// (no lookup needed, or the single lookup resolved a real allocated cell).
/// Avoids issuing a second terrain lookup to check quietness in hot range loops.
#[inline]
pub fn queried_flight_height_with_quiet(
    entity: &crate::sim::game_entity_state::GameEntity,
    on_bridge: bool,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> (i32, bool) {
    sample_height(entity, on_bridge, cells, |cells, x, y| {
        cells.lookup_world(x, y)
    })
}

#[inline]
pub fn sample_height(
    entity: &crate::sim::game_entity_state::GameEntity,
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
        return (super::position::height_at_z(z, 0, on_bridge), true);
    };
    let [x, y] = super::position::position_world_xy(&entity.position);
    let coord = DriveCoord { x, y, z };
    let cell = resolve(cells, x, y);
    let quiet = matches!(cell, crate::map::cell_index::NativeCellIdentity::Real(_));
    (
        height_in_resolved_cell(coord, on_bridge, cells, cell),
        quiet,
    )
}

#[inline]
pub fn height_in_resolved_cell(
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
    if on_bridge && let Some(deck) = crate::sim::sim_geo::corrected_deck_z(cells.terrain(), cell) {
        return coord.z.wrapping_sub(deck);
    }
    match crate::sim::sim_geo::ground_height_in_cell(cells, cell, coord) {
        Ok(ground) => coord
            .z
            .wrapping_sub(crate::sim::sim_geo::z_at_height(ground, 0, on_bridge)),
        Err(_) => super::position::height_at_z(coord.z, 0, on_bridge),
    }
}

/// Object virtual+54 /5F6B90 and Aircraft41B920. The two Rules-designated
/// missile aircraft ask their Rocket interface+80 instead of Mark/GetHeight.
/// Existing native comparisons: tools/spatial_oracle/foot_neighbors and
/// object_flight_height. Missing Rules context cannot dispatch named types.
pub fn is_high_flying(
    entity: &crate::sim::game_entity_state::GameEntity,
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
    entity: &crate::sim::game_entity_state::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    rules_context: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> bool {
    query_flight_predicate(entity, status, Some(cells), rules_context, true)
}

pub fn query_flight_predicate(
    entity: &crate::sim::game_entity_state::GameEntity,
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
            let xy = super::position::position_world_xy(&entity.position);
            if cells.find_world(xy[0], xy[1]).is_some() {
                return !high;
            }
        } else if let Some(level) = cells.terrain().uniform_flat_level() {
            let xy = super::position::position_world_xy(&entity.position);
            if cells.find_world(xy[0], xy[1]).is_some() {
                let height = z.wrapping_sub(crate::util::lepton::flat_ground_height_leptons(level));
                return (height >= threshold) == high;
            }
        }
    }
    let height = queried_flight_height(entity, status.on_bridge(), cells);
    (height >= crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32) == high
}

pub fn missile_flight_override(
    entity: &crate::sim::game_entity_state::GameEntity,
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
