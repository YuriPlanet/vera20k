//! Phobos `AircraftExt::PlaceReinforcementAircraft`: a reinforcement aircraft
//! spawns a fixed distance from its target and at an authored height, and
//! faces its target instead of the stock edge-facing direction. Its House
//! hooks call it from `0x65EB8D` (spy plane), `0x65E997` (airstrike) and
//! `0x65E73A` (paradrop), plus the Ares paradrop hook in
//! `src/Misc/Hooks.Ares.cpp`.
//!
//! The stock `PickEdgeCell` result is still chosen first; the distance is
//! measured from that edge cell through the target, so a negative distance
//! lands on the other side of the target exactly as Phobos'
//! `CalculateCoordsFromDistance` does. Trigonometry and the final float-to-
//! integer conversion use the retail table and x87 truncation owners, keeping
//! the placement deterministic.

use crate::util::direction_tables::{facing16_between, radians_from_facing16};
use crate::util::lepton::lepton_to_cell_packed;
use crate::util::native_x87::X87Chop53;

use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::movement::ground_pose::object_get_coords;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::WorldMap;

/// The placement overrides one reinforcement aircraft takes. Phobos off
/// returns the all-`None` default. With it on, `height` is present for every
/// aircraft type, while the coordinate and facings need a target.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ReinforcementSpawnSettings {
    /// Exact Unlimbo coordinate instead of the selected edge cell.
    pub(crate) coord: Option<DriveCoord>,
    /// The byte facing handed to Unlimbo.
    pub(crate) facing: Option<u8>,
    /// The full 16-bit desired facing set after Unlimbo.
    pub(crate) desired_facing: Option<u16>,
    /// The height set after Unlimbo, overriding `FlightLevel`.
    pub(crate) height: Option<i32>,
}

/// Read `SpawnDistanceFromTarget` and `SpawnHeight` for the aircraft type
/// `plane_type`, resolving `target` against the live world. Phobos only:
/// with the switch off nothing changes the stock placement. The world owners
/// are passed directly so this stays an object-pass helper.
pub(crate) fn phobos_reinforcement_spawn(
    rules: &RuleSet,
    plane_type: &str,
    edge_cell: (u16, u16),
    target: Option<TargetKind>,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
) -> ReinforcementSpawnSettings {
    if !rules.phobos() {
        return ReinforcementSpawnSettings::default();
    }
    let Some(object) = rules.object_in_category(ObjectCategory::Aircraft, plane_type) else {
        return ReinforcementSpawnSettings::default();
    };

    let mut settings = ReinforcementSpawnSettings {
        // Native calls `SetHeight(spawnHeight.isset() ? spawnHeight : type
        // flight level)` after Unlimbo, so the effective height is always
        // present even when only facing changes.
        height: Some(
            object
                .spawn_height
                .unwrap_or_else(|| object.flight_level(rules.general.flight_level)),
        ),
        ..ReinforcementSpawnSettings::default()
    };
    let Some(target) = target
        .and_then(|target| reinforcement_target_coords(target, entities, terrain_objects, map))
    else {
        return settings;
    };
    let edge = DriveCoord {
        x: i32::from(edge_cell.0) * 256 + 128,
        y: i32::from(edge_cell.1) * 256 + 128,
        z: 0,
    };

    let spawn = if let Some(distance) = object.spawn_distance_from_target {
        // Phobos measures along the target-to-edge direction; its
        // `+ Math::Pi` is why a positive distance sits between the target
        // and the edge rather than beyond the target.
        let direction = facing16_between([target.x, target.y], [edge.x, edge.y]);
        let radians = match X87Chop53::load_f64(radians_from_facing16(direction)) {
            Ok(radians) => radians,
            Err(_) => return settings,
        };
        let trig = crate::util::retail_trig::TrigTable::embedded();
        let (Ok(cos), Ok(sin)) = (
            X87Chop53::store_f64(trig.cos_from_table(radians)),
            X87Chop53::store_f64(trig.sin_from_table(radians)),
        ) else {
            return settings;
        };
        let cos = f64::from_bits(cos.bits());
        let sin = f64::from_bits(sin.bits());
        let distance = f64::from(distance);
        DriveCoord {
            x: X87Chop53::ftol_f64_low_masked(f64::from(target.x) + cos * distance),
            y: X87Chop53::ftol_f64_low_masked(f64::from(target.y) - sin * distance),
            z: target.z,
        }
    } else {
        edge
    };

    settings.coord = object.spawn_distance_from_target.map(|_| spawn);
    let desired_facing = facing16_between([spawn.x, spawn.y], [target.x, target.y]);
    if !rules.reinforcements_enter_facing_north() {
        settings.facing = Some((desired_facing >> 8) as u8);
        settings.desired_facing = Some(desired_facing);
    } else if settings.coord.is_some() {
        settings.desired_facing = Some(desired_facing);
    }
    settings
}

fn reinforcement_target_coords(
    target: TargetKind,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
) -> Option<DriveCoord> {
    match target {
        TargetKind::Cell(rx, ry) => Some(DriveCoord {
            x: i32::from(rx) * 256 + 128,
            y: i32::from(ry) * 256 + 128,
            z: 0,
        }),
        TargetKind::Entity(id) => entities
            .get_with_status(id)
            .map(|(entity, status)| {
                object_get_coords(entity, status.on_bridge(), map.resolved_terrain.as_ref())
            })
            .or_else(|| {
                terrain_objects.get(id).map(|terrain| {
                    let coord = terrain.world_coord();
                    DriveCoord {
                        x: coord.x,
                        y: coord.y,
                        z: coord.z,
                    }
                })
            }),
    }
}

/// The cell Phobos' `PickEdgeCellForPlane` receives for `Closest`: the
/// target object's coordinates narrowed by `CellClass::Coord2Cell`, or the
/// target cell itself.
pub(crate) fn reinforcement_target_cell(
    target: TargetKind,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
) -> Option<(i16, i16)> {
    reinforcement_target_coords(target, entities, terrain_objects, map).map(|coords| {
        (
            lepton_to_cell_packed(coords.x) as i16,
            lepton_to_cell_packed(coords.y) as i16,
        )
    })
}
