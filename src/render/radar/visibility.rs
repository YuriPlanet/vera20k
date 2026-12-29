//! Native `TechnoClass` / `BuildingClass` radar-registration visibility.
//!
//! These are client-local presentation predicates: they read the current
//! player, that player's shroud/sensor plane, and fresh mutable MapClass bounds.

use crate::map::cell_index::NativeCellIdentity;
#[cfg(test)]
use crate::map::entities::EntityCategory;
use crate::rules::object_type::Ability;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::veterancy_state::has_weapon_ability;
use crate::sim::intern::InternedId;
use crate::sim::render_view::RadarControl;
use crate::sim::vision::FogState;

use super::helpers::world_to_minimap_pixel;
use super::tracker::{RadarObjectUpdate, RadarProjectionFacts};

fn radar_packed_cell_from_leptons(x: i32, y: i32) -> (i32, i32) {
    // Coord2Cell uses signed division and then narrows to signed words.
    (
        i32::from((x / crate::util::lepton::LEPTONS_PER_CELL_I32) as i16),
        i32::from((y / crate::util::lepton::LEPTONS_PER_CELL_I32) as i16),
    )
}

fn radar_fog_cell_from_leptons(x: i32, y: i32) -> Option<(u16, u16)> {
    let (x, y) = radar_packed_cell_from_leptons(x, y);
    (x >= 0 && y >= 0).then_some((x as u16, y as u16))
}

fn enemy_sensed_prefilter(
    entity: &crate::sim::game_entity_state::GameEntity,
    active_tube: Option<vera20k_sim_world::sim::movement::state::LowBridgeTubeMovementState>,
) -> bool {
    if entity.category().is_structure() {
        true
    } else if entity.category().is_aircraft() {
        entity.ammo().is_none_or(|ammo| (ammo.current() as i8) < 0)
    } else {
        active_tube.is_none()
    }
}

/// `IsCellInPlayfield(GetCoords, 1)` for the radar, through the pass's
/// isolated query `cells`: the pass may read the live world, and an object
/// off the map makes the lookup stamp the Dummy, which must stay the
/// simulation's.
pub fn radar_fresh_mode_one_membership(
    entity: &impl crate::render::snapshot::SnapshotObject,
    playfield_bounds: Option<crate::map::playfield::PlayfieldBounds>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    let Some(bounds) = playfield_bounds else {
        // Presentation-only/headless fixtures without an installed MapClass
        // authority preserve their historical admission behavior.
        return true;
    };
    let Some(cells) = cells else {
        // A configured LocalSize without its CellClass level/slope authority
        // cannot be replaced by a rectangular or geometry-only approximation.
        return false;
    };
    // ObjectClass virtual `GetCoords`.
    let [x, y] = entity.center_xy();
    crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
        radar_packed_cell_from_leptons(x, y),
        Some(bounds),
        Some(cells.terrain()),
        Some(cells),
    )
}

fn radar_get_height_leptons(
    entity: &impl crate::render::snapshot::SnapshotObject,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> i32 {
    // ObjectClass virtual `GetCoords`.
    let [x, y] = entity.center_xy();
    let (rx, ry) = radar_packed_cell_from_leptons(x, y);
    let ground = resolved_terrain
        .and_then(|terrain| {
            (rx >= 0 && ry >= 0)
                .then(|| terrain.cell(rx as u16, ry as u16))
                .flatten()
        })
        .and_then(|cell| {
            crate::util::lepton::ground_height_leptons(cell.level, cell.slope_type, x, y).ok()
        })
        .unwrap_or_else(|| {
            i32::from(entity.position().z() as i8)
                .wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
        });
    // `object_world_z_leptons(entity, None)`.
    let surface = if entity.on_bridge() {
        resolved_terrain
            .and_then(|terrain| terrain.corrected_high_bridge_deck_level((rx as u16, ry as u16)))
            .map_or_else(
                || ground.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS),
                |deck| i32::from(deck) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
            )
    } else {
        ground
    };
    entity.world_z_leptons_off_map().wrapping_sub(surface)
}

/// `MapClass::IsShrouded @ 0x00586360` for `viewer` at `point`
/// ([`crate::sim::vision::point_is_shrouded`]), which raises the point by
/// its height before testing the shroud lattice. A fixture without terrain
/// tests the flat cell.
fn radar_point_shrouded(
    fog: &FogState,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    viewer: InternedId,
    point: crate::sim::components::DriveCoord,
) -> bool {
    match cells {
        Some(cells) => crate::sim::vision::point_is_shrouded(fog, cells, viewer, point),
        None => radar_fog_cell_from_leptons(point.x, point.y)
            .is_none_or(|(rx, ry)| !fog.is_cell_revealed(viewer, rx, ry)),
    }
}

/// RenderCellPixel's shroud test (`0x00655D06..0x00655D5B`): IsShrouded
/// at a radar Cell's centre raised to its floor (`0x00578080`), which is
/// [`crate::sim::vision::cell_is_shrouded`]. A fixture without terrain
/// tests the flat cell.
pub(super) fn radar_cell_shrouded(
    fog: &FogState,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    viewer: InternedId,
    cell: (u16, u16),
) -> bool {
    match cells {
        Some(cells) => crate::sim::vision::cell_is_shrouded(fog, cells, viewer, cell),
        None => !fog.is_cell_revealed(viewer, cell.0, cell.1),
    }
}

/// `0x00457117..0x0045714B`: IsShrouded at the Location (`+0x9C`), then at
/// the Location plus `(dimension - 1)` cells along each foundation axis
/// (`0x0045EC90` width, `0x0045ECA0` height), at the Location's Z.
fn radar_building_both_corners_shrouded(
    fog: &FogState,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    local_owner: InternedId,
    location: crate::sim::components::DriveCoord,
    foundation: (u32, u32),
) -> bool {
    let far = crate::sim::components::DriveCoord {
        x: location
            .x
            .wrapping_add((foundation.0 as i32).wrapping_sub(1).wrapping_mul(256)),
        y: location
            .y
            .wrapping_add((foundation.1 as i32).wrapping_sub(1).wrapping_mul(256)),
        z: location.z,
    };
    radar_point_shrouded(fog, cells, local_owner, location)
        && radar_point_shrouded(fog, cells, local_owner, far)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadarVisibilityResult {
    pub visible: bool,
    pub out_code: u8,
}

impl RadarVisibilityResult {
    const HIDDEN: Self = Self {
        visible: false,
        out_code: 0,
    };
    pub const VISIBLE: Self = Self {
        visible: true,
        out_code: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadarMobileVisibilityFacts {
    pub type_invisible: bool,
    pub sinking: bool,
    pub object_alive: bool,
    pub in_limbo: bool,
    pub owner_is_human_player: bool,
    pub fresh_in_playfield: bool,
    pub shrouded: bool,
    pub cloak_state: i32,
    pub has_sensor: bool,
    /// The current player's house asks (`PlayerPtr->IsAlliedWith(Owner)`,
    /// `0x0070D394`, `HouseClass::IsAlliedWith @ 0x004F9A50`).
    pub allied_with_current_player: bool,
    pub height_leptons: i32,
    pub veteran_radar_invisible: bool,
}

/// Mobile virtual +0x324 @ 0x0070D1D0, in native branch order. Its Fog of
/// War arm (`0x0070D350..0x0070D384`: scenario flag `0x1000` and a fogged
/// Location) never applies: the fog test it calls, `0x005865E0`, is
/// `xor al, al; ret 4` in YR, so no fact stands for it here.
pub(super) fn radar_mobile_registration_visibility(
    facts: RadarMobileVisibilityFacts,
    discovered: bool,
) -> RadarVisibilityResult {
    if facts.type_invisible || facts.sinking || !facts.object_alive || facts.in_limbo {
        return RadarVisibilityResult::HIDDEN;
    }
    if facts.owner_is_human_player {
        return RadarVisibilityResult {
            visible: discovered,
            out_code: 0,
        };
    }
    if !facts.fresh_in_playfield {
        return RadarVisibilityResult::HIDDEN;
    }
    let needs_sensor = facts.cloak_state == 2
        || facts.height_leptons < -20
        || facts.veteran_radar_invisible
        || facts.shrouded;
    if !needs_sensor {
        return RadarVisibilityResult::VISIBLE;
    }
    if !facts.has_sensor {
        return RadarVisibilityResult::HIDDEN;
    }
    let out_code =
        if !facts.allied_with_current_player && !facts.veteran_radar_invisible && !facts.shrouded {
            if facts.height_leptons < -20 { 2 } else { 1 }
        } else {
            0
        };
    RadarVisibilityResult {
        visible: true,
        out_code,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadarBuildingVisibilityFacts {
    pub type_invisible: bool,
    pub in_limbo: bool,
    pub owner_is_human_player: bool,
    pub fresh_in_playfield: bool,
    pub both_corners_shrouded: bool,
    pub cloak_state: i32,
    /// BuildingClass+0x6ED, the fade stage.
    pub building_cloak_stage: u8,
    /// BuildingClass+0x6E7, the FogOfWar freeze flag set by the fogged-object
    /// constructor (`0x004D10D5`): `freeze_building_in_fog` and `clean_fog`
    /// keep it as `FogState::is_object_fogged` for the local player.
    pub fogged: bool,
    pub has_sensor: bool,
    /// The current player's house asks (`PlayerPtr->IsAlliedWith(Owner)`,
    /// `0x00457196`, `HouseClass::IsAlliedWith @ 0x004F9A50`).
    pub allied_with_current_player: bool,
}

/// Building override +0x324 @ 0x00457020, distinct from the mobile body.
pub(super) fn radar_building_registration_visibility(
    facts: RadarBuildingVisibilityFacts,
    discovered: bool,
) -> RadarVisibilityResult {
    if facts.type_invisible || facts.in_limbo {
        return RadarVisibilityResult::HIDDEN;
    }
    if facts.owner_is_human_player {
        return RadarVisibilityResult {
            visible: discovered,
            out_code: 0,
        };
    }
    if !facts.fresh_in_playfield {
        return RadarVisibilityResult::HIDDEN;
    }
    if facts.cloak_state != 2
        && facts.building_cloak_stage != 15
        && !facts.fogged
        && !facts.both_corners_shrouded
    {
        return RadarVisibilityResult::VISIBLE;
    }
    if !facts.has_sensor {
        return RadarVisibilityResult::HIDDEN;
    }
    let out_code = u8::from(
        !facts.allied_with_current_player && !facts.fogged && !facts.both_corners_shrouded,
    );
    RadarVisibilityResult {
        visible: true,
        out_code,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadarRegistrationVisibilityFacts {
    Mobile(RadarMobileVisibilityFacts),
    Building(RadarBuildingVisibilityFacts),
}

impl RadarRegistrationVisibilityFacts {
    pub fn evaluate(self, discovered: bool) -> RadarVisibilityResult {
        match self {
            Self::Mobile(facts) => radar_mobile_registration_visibility(facts, discovered),
            Self::Building(facts) => radar_building_registration_visibility(facts, discovered),
        }
    }
}

fn raised_cells_are_real(
    point: crate::sim::components::DriveCoord,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
) -> bool {
    let level = point.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
    let shift = level / 2 + i32::from(level & 1 != 0);
    let x = ((point.x / 256) as i16).wrapping_sub(shift as i16);
    let y = ((point.y / 256) as i16).wrapping_sub(shift as i16);
    terrain.native_fixed_cell_index(x, y).is_some()
        && (level & 1 == 0
            || terrain
                .native_fixed_cell_index(x.wrapping_add(1), y.wrapping_add(1))
                .is_some())
}

fn radar_building_footprint_all_real(
    position: &crate::sim::components::Position,
    foundation: (u32, u32),
    object: Option<&crate::rules::object_type::ObjectType>,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
) -> bool {
    if let Some(object) = object {
        object
            .foundation
            .cell_offsets()
            .filter_map(|(dx, dy)| {
                Some((
                    position.rx().checked_add_signed(dx)?,
                    position.ry().checked_add_signed(dy)?,
                ))
            })
            .all(|(x, y)| terrain.native_fixed_cell_index(x as i16, y as i16).is_some())
    } else {
        let (width, height) = (foundation.0.min(32) as u16, foundation.1.min(32) as u16);
        (0..height).all(|dy| {
            (0..width).all(|dx| {
                terrain
                    .native_fixed_cell_index(
                        position.rx().wrapping_add(dx) as i16,
                        position.ry().wrapping_add(dy) as i16,
                    )
                    .is_some()
            })
        })
    }
}

fn radar_building_all_cells_fogged(
    fog: &FogState,
    viewer: InternedId,
    local_sight: Option<bool>,
    position: &crate::sim::components::Position,
    foundation: (u32, u32),
    object: Option<&crate::rules::object_type::ObjectType>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    let terrain = cells.map(|query| query.terrain());
    let fogged = |cell: (u16, u16)| {
        if let Some(current) = local_sight {
            return !fog.shows_objects_to(viewer, cell.0, cell.1, current, terrain);
        }
        fog.is_cell_object_fogged(viewer, cell, cells)
            && !fog.unit_sees_cell(viewer, cell, terrain)
    };
    if let Some(object) = object {
        object
            .foundation
            .cell_offsets()
            .filter_map(|(dx, dy)| {
                Some((
                    position.rx().checked_add_signed(dx)?,
                    position.ry().checked_add_signed(dy)?,
                ))
            })
            .all(fogged)
    } else {
        let (width, height) = (foundation.0.min(32) as u16, foundation.1.min(32) as u16);
        (0..height).all(|dy| {
            (0..width).all(|dx| {
                fogged((
                    position.rx().wrapping_add(dx),
                    position.ry().wrapping_add(dy),
                ))
            })
        })
    }
}

/// Whether `build_radar_object_update` cannot read or stamp the fallback Cell
/// for `entity`. Such updates may run side by side; every other update keeps
/// the pass's original serial query and its retained Dummy state.
#[allow(clippy::too_many_arguments)]
pub fn radar_object_update_is_dummy_free(
    entity: &impl crate::render::snapshot::SnapshotObject,
    local_owner: Option<InternedId>,
    full_visibility: bool,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    projection: RadarProjectionFacts,
    playfield_bounds: Option<crate::map::playfield::PlayfieldBounds>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    conceal_unseen: bool,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return true;
    };
    if playfield_bounds.is_some() {
        let [x, y] = entity.center_xy();
        let (rx, ry) = radar_packed_cell_from_leptons(x, y);
        if terrain
            .native_fixed_cell_index(rx as i16, ry as i16)
            .is_none()
        {
            return false;
        }
    }
    let facts = entity.radar();
    if projection.native_surface.is_some()
        && facts.navigation_cell(terrain) == Some(NativeCellIdentity::Dummy)
    {
        return false;
    }
    if !full_visibility && local_owner.is_some() {
        let location = entity.location();
        if !raised_cells_are_real(location, terrain) {
            return false;
        }
        if let Some((width, height)) = entity.radar_foundation() {
            let far = crate::sim::components::DriveCoord {
                x: location
                    .x
                    .wrapping_add((width as i32).wrapping_sub(1).wrapping_mul(256)),
                y: location
                    .y
                    .wrapping_add((height as i32).wrapping_sub(1).wrapping_mul(256)),
                z: location.z,
            };
            if !raised_cells_are_real(far, terrain) {
                return false;
            }
            if conceal_unseen {
                let object = rules
                    .zip(interner)
                    .and_then(|(rules, interner)| interner.object_type(entity.type_ref(), rules));
                if !radar_building_footprint_all_real(
                    entity.position(),
                    (width, height),
                    object,
                    terrain,
                ) {
                    return false;
                }
            }
        }
    }
    true
}

pub fn build_radar_object_update(
    entity: &impl crate::render::snapshot::SnapshotObject,
    local_owner: Option<InternedId>,
    fog: &FogState,
    alliances: &crate::sim::house_diplomacy_state::HouseAlliances,
    full_visibility: bool,
    control: &impl RadarControl,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    projection: RadarProjectionFacts,
    playfield_bounds: Option<crate::map::playfield::PlayfieldBounds>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    conceal_unseen: bool,
) -> RadarObjectUpdate {
    let resolved_terrain = cells.map(crate::map::resolved_terrain::NativeCellQuery::terrain);
    let object = rules
        .zip(interner)
        .and_then(|(rules, interner)| interner.object_type(entity.type_ref(), rules));
    let [raw_x, raw_y] = crate::sim::movement::position::position_world_xy(entity.position());
    let origin = projection.native_surface.map_or_else(
        || {
            let (screen_x, screen_y) = entity.screen_position();
            let screen_y = screen_y - crate::map::terrain::TILE_HEIGHT / 2.0;
            let (x, y) = world_to_minimap_pixel(
                screen_x,
                screen_y,
                projection.world_origin_x,
                projection.world_origin_y,
                projection.world_width,
                projection.world_height,
                projection.map_offset_x,
                projection.map_offset_y,
                projection.map_pixel_w,
                projection.map_pixel_h,
            );
            (x as i32, y as i32)
        },
        // TechnoClass+0x4A0 passes clamp=0 to FUN_006557F0.
        |surface| surface.world_to_surface_pixel(raw_x, raw_y, false),
    );
    let facts = entity.radar();
    let foundation = entity.radar_foundation();
    let owner_is_human_player = local_owner
        .is_none_or(|local_owner| control.native_player_on(entity.owner(), Some(local_owner)));
    let [coord_x, coord_y] = entity.center_xy();
    let current_cell = radar_fog_cell_from_leptons(coord_x, coord_y);
    // The type-5 call at `0x0070DA95..0x0070DAD7` converts raw Object+0x9C,
    // not BuildingClass's centre-adjusted +0x324 coordinate.
    let event_source_cell = radar_fog_cell_from_leptons(raw_x, raw_y);
    // `TechnoClass::IdleAnimDispatch @ 0x0070DA79..0x0070DAD7` rejects a
    // FootClass object while its signed `+0x684` byte is nonnegative. For
    // Unit/Infantry that byte is the active TubeClass index; Aircraft uses the
    // same inherited byte as its finite current-ammo value. Buildings do not
    // carry the FootClass flag and bypass this prefilter.
    let enemy_sensed_prefilter = facts.enemy_sensed_prefilter;
    let discovery_observed = full_visibility
        || local_owner.is_none()
        || local_owner.is_some_and(|local_owner| {
            current_cell.is_some_and(|(rx, ry)| fog.is_cell_revealed(local_owner, rx, ry))
        });
    // Both bodies test the Location (`+0x9C`), not GetCoords: mobile
    // `0x0070D30E..0x0070D34B`, Building `0x00457117..0x0045714B`.
    let location = entity.location();
    let shrouded = !full_visibility
        && local_owner
            .is_some_and(|local_owner| radar_point_shrouded(fog, cells, local_owner, location));
    let both_corners_shrouded = !full_visibility
        && local_owner.is_some_and(|local_owner| {
            foundation.is_some_and(|foundation| {
                radar_building_both_corners_shrouded(fog, cells, local_owner, location, foundation)
            })
        });
    let has_sensor = full_visibility
        || local_owner.is_none()
        || local_owner.is_some_and(|local_owner| {
            current_cell.is_some_and(|(rx, ry)| fog.has_sensor_for_house(local_owner, rx, ry))
        });
    let allied_with_current_player = full_visibility
        || local_owner.is_none()
        || local_owner.is_some_and(|local_owner| {
            entity.owner() == local_owner
                || interner.is_some_and(|interner| {
                    alliances.is_allied(interner, local_owner, entity.owner())
                })
        });
    // Match fog uses the same current or explored sight as the battlefield.
    // Other modes retain their existing building and mobile checks.
    let conceal = !full_visibility && conceal_unseen && !allied_with_current_player;
    let local_sight = local_owner.and_then(|viewer| {
        fog.client_sight(viewer)
            .match_requires_sight(entity.owner())
    });
    let effective_type_invisible =
        object.is_some_and(|object| object.invisible || object.invisible_in_game);
    let fresh_in_playfield = radar_fresh_mode_one_membership(entity, playfield_bounds, cells);
    let cloak_state = entity.cloak_state();
    let veteran_radar_invisible = object.is_some_and(|object| {
        has_weapon_ability(
            entity.veterancy().rank_kind(),
            object,
            Ability::RadarInvisible,
        )
    });
    let visibility = if let Some(foundation) = foundation {
        let fogged_over = conceal
            && local_owner.is_some_and(|local_owner| {
                radar_building_all_cells_fogged(
                    fog,
                    local_owner,
                    local_sight,
                    entity.position(),
                    foundation,
                    object,
                    cells,
                )
            });
        RadarRegistrationVisibilityFacts::Building(RadarBuildingVisibilityFacts {
            type_invisible: effective_type_invisible,
            in_limbo: entity.lifecycle().in_limbo(),
            owner_is_human_player,
            fresh_in_playfield,
            both_corners_shrouded,
            cloak_state,
            building_cloak_stage: entity.building_cloak_stage(),
            fogged: fogged_over
                || local_sight.is_none()
                    && !full_visibility
                    && !control.viewer_is_defeated(local_owner)
                    && local_owner
                        .is_some_and(|local| fog.is_object_fogged(local, entity.stable_id())),
            // Detection can lift a cloak inside sight, never the fog itself.
            has_sensor: has_sensor && !(local_sight.is_some() && fogged_over),
            allied_with_current_player,
        })
    } else {
        let unseen = conceal
            && local_owner.is_some_and(|local_owner| {
                let position = entity.position();
                !fog.shows_objects_to(
                    local_owner,
                    position.rx(),
                    position.ry(),
                    local_sight.unwrap_or_else(|| control.requires_local_sight(local_owner)),
                    resolved_terrain,
                )
            });
        RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            type_invisible: effective_type_invisible,
            sinking: entity.sinking(),
            object_alive: entity.lifecycle().object_alive(),
            in_limbo: entity.lifecycle().in_limbo(),
            owner_is_human_player,
            fresh_in_playfield,
            shrouded: shrouded || unseen,
            cloak_state,
            has_sensor: has_sensor && !(local_sight.is_some() && unseen),
            allied_with_current_player,
            height_leptons: radar_get_height_leptons(entity, resolved_terrain),
            veteran_radar_invisible,
        })
    };

    RadarObjectUpdate {
        stable_id: entity.stable_id(),
        owner: entity.owner(),
        origin,
        event_source_cell,
        enemy_sensed_prefilter,
        sensor_array_warn: object.is_none_or(|object| object.sensor_array_warn()),
        foundation,
        radar_scale: projection.cell_axis_scale(),
        discovery_observed,
        visibility,
        // AddObjectToTracker @ 0x00655560 compares directly to g_PlayerPtr,
        // narrower than IsHumanPlayer's single-player shroud exception.
        local_front: local_owner == Some(entity.owner()),
        surface_edge: projection.native_surface.map(|surface| {
            let mut edge = super::tracker::RadarSurfaceEdge {
                size: surface.generated_size(),
                in_playfield_origin: None,
            };
            if (!edge.contains(origin) || foundation.is_some())
                && radar_edge_cell_in_playfield(facts, cells, playfield_bounds)
            {
                edge.in_playfield_origin = Some(surface.world_to_surface_pixel(raw_x, raw_y, true));
            }
            edge
        }),
    }
}

/// Test the object's [navigation cell](RadarFacts::navigation_cell) against
/// the height-aware playfield bounds. Without a map the object stays off radar.
fn radar_edge_cell_in_playfield(
    facts: &RadarFacts,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    bounds: Option<crate::map::playfield::PlayfieldBounds>,
) -> bool {
    cells.is_some_and(|cells| {
        facts.navigation_cell(cells.terrain()).is_some_and(|cell| {
            crate::sim::cell_rect::retained_cell_is_in_playfield(cell, bounds, cells)
        })
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::map::tube_facts::TubeId;
    use crate::sim::components::DriveCoord;
    use crate::sim_runtime::ammo::TechnoAmmo;
    use crate::sim_runtime::movement::tube_movement::LowBridgeTubeMovementState;

    #[test]
    fn navigation_uses_the_captured_words_without_a_new_fallback_stamp() {
        let terrain = crate::map::resolved_terrain::test_grid(
            16,
            16,
            crate::map::resolved_terrain::test_smudge_cell,
        );
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
        let mut radar = RadarFacts {
            navigation_cell_words: Some((3, 4)),
            ..RadarFacts::default()
        };
        assert_eq!(radar.navigation_cell(&terrain), None);
        radar.mapped = true;
        for coord in [(3, 4), (515, 3), (-1, -1), (27, 4)] {
            radar.navigation_cell_words = Some(coord);
            let expected = cells.lookup(coord);
            cells.lookup((-1, -2));
            assert_eq!(radar.navigation_cell(&terrain), Some(expected));
            assert_eq!(cells.coord(NativeCellIdentity::Dummy), (-1, -2));
        }
        radar.navigation_cell_words = None;
        assert_eq!(radar.navigation_cell(&terrain), None);
        assert!(std::mem::size_of::<RadarFacts>() <= 12);
    }

    fn mobile() -> RadarMobileVisibilityFacts {
        RadarMobileVisibilityFacts {
            type_invisible: false,
            sinking: false,
            object_alive: true,
            in_limbo: false,
            owner_is_human_player: false,
            fresh_in_playfield: true,
            shrouded: false,
            cloak_state: 0,
            has_sensor: false,
            allied_with_current_player: false,
            height_leptons: 0,
            veteran_radar_invisible: false,
        }
    }

    fn building() -> RadarBuildingVisibilityFacts {
        RadarBuildingVisibilityFacts {
            type_invisible: false,
            in_limbo: false,
            owner_is_human_player: false,
            fresh_in_playfield: true,
            both_corners_shrouded: false,
            cloak_state: 0,
            building_cloak_stage: 0,
            fogged: false,
            has_sensor: false,
            allied_with_current_player: false,
        }
    }

    #[test]
    fn enemy_sensed_prefilter_maps_native_foot_signed_684() {
        let entity =
            crate::sim::game_entity_state::GameEntity::test_default(1, "MTNK", "Soviet", 4, 5);
        assert!(enemy_sensed_prefilter(&entity, None));
        assert!(!enemy_sensed_prefilter(
            &entity,
            Some(LowBridgeTubeMovementState::for_test(
                TubeId(2),
                0,
                DriveCoord { x: 0, y: 0, z: 0 },
            ))
        ));

        let mut entity = entity;
        entity.set_category_for_test(EntityCategory::Aircraft);
        entity.install_ammo_for_test(Some(TechnoAmmo::new(3)));
        assert!(!enemy_sensed_prefilter(&entity, None));
        entity.install_ammo_for_test(None);
        assert!(
            enemy_sensed_prefilter(&entity, None),
            "Ammo=-1 keeps the signed byte negative"
        );

        entity.set_category_for_test(EntityCategory::Structure);
        entity.install_ammo_for_test(Some(TechnoAmmo::new(3)));
        assert!(
            enemy_sensed_prefilter(&entity, None),
            "Building lacks AbstractFlags IsFoot"
        );
    }

    #[test]
    fn radar_visibility_mobile_ctor_gates_precede_human_discovery() {
        for facts in [
            RadarMobileVisibilityFacts {
                type_invisible: true,
                owner_is_human_player: true,
                ..mobile()
            },
            RadarMobileVisibilityFacts {
                sinking: true,
                owner_is_human_player: true,
                ..mobile()
            },
            RadarMobileVisibilityFacts {
                object_alive: false,
                owner_is_human_player: true,
                ..mobile()
            },
            RadarMobileVisibilityFacts {
                in_limbo: true,
                owner_is_human_player: true,
                ..mobile()
            },
        ] {
            assert_eq!(
                radar_mobile_registration_visibility(facts, true),
                RadarVisibilityResult::HIDDEN
            );
        }
    }

    #[test]
    fn radar_visibility_human_owner_returns_cached_discovery_before_fresh_queries() {
        let facts = RadarMobileVisibilityFacts {
            owner_is_human_player: true,
            fresh_in_playfield: false,
            shrouded: true,
            cloak_state: 2,
            has_sensor: false,
            ..mobile()
        };
        assert!(!radar_mobile_registration_visibility(facts, false).visible);
        assert_eq!(
            radar_mobile_registration_visibility(facts, true),
            RadarVisibilityResult::VISIBLE
        );
    }

    #[test]
    fn radar_visibility_mobile_cloak_sensor_alliance_and_height_match_outcode() {
        let cloaked = RadarMobileVisibilityFacts {
            cloak_state: 2,
            ..mobile()
        };
        assert_eq!(
            radar_mobile_registration_visibility(cloaked, false),
            RadarVisibilityResult::HIDDEN
        );
        assert_eq!(
            radar_mobile_registration_visibility(
                RadarMobileVisibilityFacts {
                    has_sensor: true,
                    ..cloaked
                },
                false,
            ),
            RadarVisibilityResult {
                visible: true,
                out_code: 1,
            }
        );
        assert_eq!(
            radar_mobile_registration_visibility(
                RadarMobileVisibilityFacts {
                    has_sensor: true,
                    allied_with_current_player: true,
                    ..cloaked
                },
                false,
            )
            .out_code,
            0
        );
        assert_eq!(
            radar_mobile_registration_visibility(
                RadarMobileVisibilityFacts {
                    height_leptons: -21,
                    has_sensor: true,
                    ..mobile()
                },
                false,
            )
            .out_code,
            2
        );
        assert!(
            radar_mobile_registration_visibility(
                RadarMobileVisibilityFacts {
                    height_leptons: -20,
                    ..mobile()
                },
                false,
            )
            .visible
        );
    }

    #[test]
    fn radar_visibility_building_two_corner_and_cloak_contract_is_distinct() {
        let both_shrouded = RadarBuildingVisibilityFacts {
            both_corners_shrouded: true,
            ..building()
        };
        assert!(!radar_building_registration_visibility(both_shrouded, false).visible);
        assert_eq!(
            radar_building_registration_visibility(
                RadarBuildingVisibilityFacts {
                    has_sensor: true,
                    ..both_shrouded
                },
                false,
            ),
            RadarVisibilityResult::VISIBLE
        );
        assert_eq!(
            radar_building_registration_visibility(
                RadarBuildingVisibilityFacts {
                    cloak_state: 2,
                    has_sensor: true,
                    ..building()
                },
                false,
            )
            .out_code,
            1
        );
        // A visible far corner admits the building, while a mobile in shroud
        // at that same origin still requires a sensor.
        assert!(radar_building_registration_visibility(building(), false).visible);
        assert!(
            !radar_mobile_registration_visibility(
                RadarMobileVisibilityFacts {
                    shrouded: true,
                    ..mobile()
                },
                false,
            )
            .visible
        );
    }

    #[test]
    fn radar_visibility_building_human_and_type_lifecycle_order() {
        let human = RadarBuildingVisibilityFacts {
            owner_is_human_player: true,
            fresh_in_playfield: false,
            both_corners_shrouded: true,
            ..building()
        };
        assert!(radar_building_registration_visibility(human, true).visible);
        assert!(!radar_building_registration_visibility(human, false).visible);
        assert!(
            !radar_building_registration_visibility(
                RadarBuildingVisibilityFacts {
                    type_invisible: true,
                    ..human
                },
                true,
            )
            .visible
        );
        assert!(
            !radar_building_registration_visibility(
                RadarBuildingVisibilityFacts {
                    in_limbo: true,
                    ..human
                },
                true,
            )
            .visible
        );
    }
}

/// Radar clicks, lighting and visibility share one navigation coordinate.
#[derive(Clone, Debug, Default)]
pub struct RadarFacts {
    /// [`enemy_sensed_prefilter`].
    enemy_sensed_prefilter: bool,
    /// A record taken before the map was installed has no retained cell.
    mapped: bool,
    /// `radar_combat_flash.remaining` at the committed binary frame.
    pub(super) combat_flash_remaining: i32,
    /// A radar click's cell words for it (`0x006567EF..0x00656828`):
    /// `Simulation::navigation_target_coordinate` with no requester,
    /// truncated and packed.
    pub navigation_cell_words: Option<(i16, i16)>,
}

impl RadarFacts {
    /// Resolve the coordinate in this picture without moving the fallback
    /// cell. The radar pass retains its own coordinate for a miss.
    fn navigation_cell(
        &self,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    ) -> Option<NativeCellIdentity> {
        let (x, y) = self.navigation_cell_words?;
        self.mapped.then(|| {
            terrain
                .native_fixed_cell_index(x, y)
                .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real)
        })
    }

    /// `navigation_cell_words` is the cell the object's navigation coordinate
    /// names (the runtime's `ground_pose::entity_navigation_cell_words`), when
    /// it has one.
    pub fn capture(
        entity: &crate::sim::game_entity_state::GameEntity,
        active_tube: Option<vera20k_sim_world::sim::movement::state::LowBridgeTubeMovementState>,
        navigation_cell_words: Option<(i16, i16)>,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
        binary_frame: u32,
    ) -> Self {
        Self {
            enemy_sensed_prefilter: enemy_sensed_prefilter(entity, active_tube),
            mapped: cells.is_some(),
            navigation_cell_words,
            combat_flash_remaining: entity
                .seldom
                .radar_combat_flash
                .remaining(binary_frame as i32),
        }
    }
}
