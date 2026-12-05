//! Native `TechnoClass` / `BuildingClass` radar-registration visibility.
//!
//! These are client-local presentation predicates: they read the current
//! player, that player's shroud/sensor plane, and fresh mutable MapClass bounds.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::Ability;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::veterancy::has_weapon_ability;
use crate::sim::intern::InternedId;
use crate::sim::vision::FogState;
use crate::sim::world::ControlProjection;

use super::helpers::{parse_foundation_size, world_to_minimap_pixel};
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

fn enemy_sensed_prefilter(entity: &crate::sim::game_entity::GameEntity) -> bool {
    if entity.category() == EntityCategory::Structure {
        true
    } else if entity.category() == EntityCategory::Aircraft {
        entity.ammo().is_none_or(|ammo| (ammo.current() as i8) < 0)
    } else {
        entity.active_tube().is_none()
    }
}

fn radar_fresh_mode_one_membership(
    entity: &impl crate::render::snapshot::SnapshotObject,
    playfield_bounds: Option<crate::map::playfield::PlayfieldBounds>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    let Some(bounds) = playfield_bounds else {
        // Presentation-only/headless fixtures without an installed MapClass
        // authority preserve their historical admission behavior.
        return true;
    };
    let Some(resolved_terrain) = resolved_terrain else {
        // A configured LocalSize without its CellClass level/slope authority
        // cannot be replaced by a rectangular or geometry-only approximation.
        return false;
    };
    // ObjectClass virtual `GetCoords`.
    let [x, y] = entity.center_xy();
    crate::sim::cell_rect::cell_is_in_playfield_leptons(
        (x, y, 0),
        Some(bounds),
        Some(resolved_terrain),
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
pub(super) struct RadarVisibilityResult {
    pub visible: bool,
    pub out_code: u8,
}

impl RadarVisibilityResult {
    const HIDDEN: Self = Self {
        visible: false,
        out_code: 0,
    };
    const VISIBLE: Self = Self {
        visible: true,
        out_code: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RadarMobileVisibilityFacts {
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
pub(super) struct RadarBuildingVisibilityFacts {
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
pub(super) enum RadarRegistrationVisibilityFacts {
    Mobile(RadarMobileVisibilityFacts),
    Building(RadarBuildingVisibilityFacts),
}

impl RadarRegistrationVisibilityFacts {
    pub(super) fn evaluate(self, discovered: bool) -> RadarVisibilityResult {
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
    position: &crate::sim::components::Position,
    foundation: (u32, u32),
    object: Option<&crate::rules::object_type::ObjectType>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    if let Some(object) = object {
        fog.all_cells_object_fogged(
            viewer,
            object.foundation.cell_offsets().filter_map(|(dx, dy)| {
                Some((
                    position.rx().checked_add_signed(dx)?,
                    position.ry().checked_add_signed(dy)?,
                ))
            }),
            cells,
        )
    } else {
        let (width, height) = (foundation.0.min(32) as u16, foundation.1.min(32) as u16);
        fog.all_cells_object_fogged(
            viewer,
            (0..height).flat_map(|dy| {
                (0..width).map(move |dx| {
                    (
                        position.rx().wrapping_add(dx),
                        position.ry().wrapping_add(dy),
                    )
                })
            }),
            cells,
        )
    }
}

/// Whether `build_radar_object_update` cannot read or stamp the fallback Cell
/// for `entity`. Such updates may run side by side; every other update keeps
/// the pass's original serial query and its retained Dummy state.
#[allow(clippy::too_many_arguments)]
pub(super) fn radar_object_update_is_dummy_free(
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
        && facts.navigation_cell == Some(crate::map::cell_index::NativeCellIdentity::Dummy)
    {
        return false;
    }
    if !full_visibility && local_owner.is_some() {
        if !raised_cells_are_real(facts.location(), terrain) {
            return false;
        }
        if let Some((width, height)) = facts.foundation {
            let far = crate::sim::components::DriveCoord {
                x: facts
                    .location()
                    .x
                    .wrapping_add((width as i32).wrapping_sub(1).wrapping_mul(256)),
                y: facts
                    .location()
                    .y
                    .wrapping_add((height as i32).wrapping_sub(1).wrapping_mul(256)),
                z: facts.location().z,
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

pub(super) fn build_radar_object_update(
    entity: &impl crate::render::snapshot::SnapshotObject,
    local_owner: Option<InternedId>,
    fog: &FogState,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    full_visibility: bool,
    control: &ControlProjection<'_>,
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
    let [raw_x, raw_y] = crate::sim::movement::ground_pose::position_world_xy(entity.position());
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
    let foundation = facts.foundation;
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
    let location = facts.location();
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
    // VERA's translucent fog under FogOfWar (`conceal_unseen`) hides what
    // the tactical view hides: an enemy mobile outside current sight counts
    // as shrouded, and an enemy building whose whole foundation the fog has
    // stamped as fogged. Retail shows both: the radar's Fog of War arm asks
    // the `0x005865E0` stub, which never answers fogged.
    let conceal = !full_visibility && conceal_unseen && !allied_with_current_player;
    let effective_type_invisible =
        object.is_some_and(|object| object.invisible || object.invisible_in_game);
    let fresh_in_playfield =
        radar_fresh_mode_one_membership(entity, playfield_bounds, resolved_terrain);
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
                || !full_visibility
                    && local_owner
                        .is_some_and(|local| fog.is_object_fogged(local, entity.stable_id())),
            has_sensor,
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
                    true,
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
            has_sensor,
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

/// `0x0070DB0A..0x0070DB21`: `MapClass::Is_Cell_In_Playfield @ 0x00578540`
/// (mode 1) on the object's GetCell (vt+0x1C4,
/// [`crate::sim::movement::ground_pose::entity_navigation_cell_identity`]). Without
/// the map the object stays off the radar, as it did before this step.
fn radar_edge_cell_in_playfield(
    facts: &RadarFacts,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    bounds: Option<crate::map::playfield::PlayfieldBounds>,
) -> bool {
    cells.is_some_and(|cells| {
        facts.navigation_cell.is_some_and(|cell| {
            crate::sim::cell_rect::retained_cell_is_in_playfield(cell, bounds, cells)
        })
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::super::helpers::test_radar_session;
    use super::*;
    use crate::sim::scenario_session::ScenarioGameMode;

    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::map::tube_facts::TubeId;
    use crate::sim::ammo::TechnoAmmo;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;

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
        let mut entity =
            crate::sim::game_entity::GameEntity::test_default(1, "MTNK", "Soviet", 4, 5);
        assert!(enemy_sensed_prefilter(&entity));
        entity.low_bridge_tube_state = Some(LowBridgeTubeMovementState::for_test(
            TubeId(2),
            0,
            DriveCoord { x: 0, y: 0, z: 0 },
        ));
        assert!(!enemy_sensed_prefilter(&entity));

        entity.set_category_for_test(EntityCategory::Aircraft);
        entity.low_bridge_tube_state = None;
        entity.install_ammo_for_test(Some(TechnoAmmo::new(3)));
        assert!(!enemy_sensed_prefilter(&entity));
        entity.install_ammo_for_test(None);
        assert!(
            enemy_sensed_prefilter(&entity),
            "Ammo=-1 keeps the signed byte negative"
        );

        entity.set_category_for_test(EntityCategory::Structure);
        entity.install_ammo_for_test(Some(TechnoAmmo::new(3)));
        assert!(
            enemy_sensed_prefilter(&entity),
            "Building lacks AbstractFlags IsFoot"
        );
    }

    fn flat_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            ..crate::map::resolved_terrain::test_smudge_cell(rx, ry)
        }
    }

    pub(super) fn flat_terrain(side: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(side, side, flat_cell)
    }

    pub(super) fn visibility_projection() -> RadarProjectionFacts {
        RadarProjectionFacts {
            native_surface: None,
            world_origin_x: 0.0,
            world_origin_y: 0.0,
            world_width: 1.0,
            world_height: 1.0,
            map_offset_x: 0.0,
            map_offset_y: 0.0,
            map_pixel_w: 1.0,
            map_pixel_h: 1.0,
        }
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

    #[test]
    fn radar_visibility_fresh_mode_one_ignores_stale_stored_membership() {
        let bounds = crate::map::playfield::PlayfieldBounds {
            base: 16,
            off_fc: 2,
            off_100: 2,
            off_104: 12,
            off_108: 8,
        };
        let terrain = flat_terrain(32);
        let mut entity =
            crate::sim::game_entity::GameEntity::test_default(1, "DOT", "Enemy", 12, 10);
        entity.set_in_playfield(false);
        assert!(radar_fresh_mode_one_membership(
            &crate::app::presentation::frame::ObjectRecord::of_test(&entity),
            Some(bounds),
            Some(&terrain),
        ));
        entity.set_in_playfield(true);
        entity.position.set_rx_for_test(2);
        entity.position.set_ry_for_test(2);
        assert!(!radar_fresh_mode_one_membership(
            &crate::app::presentation::frame::ObjectRecord::of_test(&entity),
            Some(bounds),
            Some(&terrain),
        ));
        assert!(!radar_fresh_mode_one_membership(
            &crate::app::presentation::frame::ObjectRecord::of_test(&entity),
            Some(bounds),
            None,
        ));
    }

    /// `0x0070D30E..0x0070D34B` and `0x00457117..0x0045714B` ask
    /// `MapClass::IsShrouded @ 0x00586360` at the Location, which raises the
    /// point by its height. On level-4 ground an enemy at (10, 10) is tested
    /// at (8, 8), and a 2x2 building's far corner (11, 11) at (9, 9).
    #[test]
    fn radar_shroud_is_tested_at_the_height_raised_location() {
        let local = crate::sim::intern::test_intern("Local");
        let terrain =
            crate::map::resolved_terrain::test_grid(32, 32, |rx, ry| ResolvedTerrainCell {
                level: 4,
                ..flat_cell(rx, ry)
            });
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
        let visible = |entity: &crate::sim::game_entity::GameEntity, revealed: &[(u16, u16)]| {
            let mut fog = FogState::default();
            for &(rx, ry) in revealed {
                fog.mark_visible_for_owner(local, rx, ry);
            }
            build_radar_object_update(
                &crate::app::presentation::frame::ObjectRecord::of_test_in(
                    entity,
                    Some(&terrain),
                    crate::rules::ruleset::RuleSet::empty_for_test(),
                ),
                Some(local),
                &fog,
                &Default::default(),
                false,
                &ControlProjection::for_native_view(
                    &test_radar_session(ScenarioGameMode::Skirmish),
                    &crate::sim::houses::Houses::default(),
                ),
                None,
                None,
                visibility_projection(),
                None,
                Some(&cells),
                false,
            )
            .visibility
            .evaluate(false)
            .visible
        };

        let mut unit = crate::sim::game_entity::GameEntity::test_default(1, "DOT", "Enemy", 10, 10);
        // Standing on its ground: GetHeight (`vt+0x1C8`) is zero.
        unit.position.set_z_for_test(4);
        unit.lifecycle.set_in_limbo_for_test(false);
        assert!(
            !visible(&unit, &[(10, 10)]),
            "mapping its own cell leaves a raised unit shrouded"
        );
        assert!(visible(&unit, &[(8, 8)]));

        let mut building =
            crate::sim::game_entity::GameEntity::test_default(2, "BLDG", "Enemy", 10, 10);
        building.set_category_for_test(EntityCategory::Structure);
        building
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        building.lifecycle.set_in_limbo_for_test(false);
        assert!(!visible(&building, &[(10, 10), (11, 11)]));
        assert!(visible(&building, &[(9, 9)]), "the raised far corner");
    }

    /// Retail keeps an enemy dot on explored ground out of sight; VERA's
    /// translucent fog under FogOfWar drops it until sight returns.
    #[test]
    fn translucent_fog_drops_enemy_dots_out_of_current_sight() {
        let local = crate::sim::intern::test_intern("Local");
        let terrain = flat_terrain(32);
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
        let mut unit = crate::sim::game_entity::GameEntity::test_default(1, "DOT", "Enemy", 10, 10);
        unit.lifecycle.set_in_limbo_for_test(false);
        let record = crate::app::presentation::frame::ObjectRecord::of_test_in(
            &unit,
            Some(&terrain),
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        let visible = |fog: &FogState, conceal_unseen| {
            build_radar_object_update(
                &record,
                Some(local),
                fog,
                &Default::default(),
                false,
                &ControlProjection::for_native_view(
                    &test_radar_session(ScenarioGameMode::Skirmish),
                    &crate::sim::houses::Houses::default(),
                ),
                None,
                None,
                visibility_projection(),
                None,
                Some(&cells),
                conceal_unseen,
            )
            .visibility
            .evaluate(false)
            .visible
        };
        let mut explored = FogState::new(32, 32);
        explored.set_ground_bits_for_test(local, 10, 10, 0x08);
        assert_eq!(
            [visible(&explored, false), visible(&explored, true)],
            [true, false]
        );

        let mut in_sight = FogState::new(32, 32);
        in_sight.mark_visible_for_owner(local, 10, 10);
        assert!(visible(&in_sight, true));
    }

    /// Under translucent fog, an explored enemy building stays on the radar
    /// until FogCell stamps its whole foundation, while an allied building
    /// stays visible even when its cells carry FogCell stamps.
    #[test]
    fn translucent_fog_hides_enemy_building_on_radar_only_when_all_cells_fogged() {
        let local = crate::sim::intern::test_intern("Local");
        let terrain = flat_terrain(32);
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
        let mut enemy_bldg =
            crate::sim::game_entity::GameEntity::test_default(1, "BLDG", "Enemy", 10, 10);
        enemy_bldg.set_category_for_test(EntityCategory::Structure);
        enemy_bldg
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        enemy_bldg.lifecycle.set_in_limbo_for_test(false);
        let enemy_record = crate::app::presentation::frame::ObjectRecord::of_test_in(
            &enemy_bldg,
            Some(&terrain),
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );

        let mut own_bldg =
            crate::sim::game_entity::GameEntity::test_default(2, "BLDG", "Local", 10, 10);
        own_bldg.set_category_for_test(EntityCategory::Structure);
        own_bldg
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        own_bldg.lifecycle.set_in_limbo_for_test(false);
        let own_record = crate::app::presentation::frame::ObjectRecord::of_test_in(
            &own_bldg,
            Some(&terrain),
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );

        let visible = |record: &crate::app::presentation::frame::ObjectRecord,
                       fog: &FogState,
                       conceal_unseen| {
            build_radar_object_update(
                record,
                Some(local),
                fog,
                &Default::default(),
                false,
                &ControlProjection::for_native_view(
                    &test_radar_session(ScenarioGameMode::Skirmish),
                    &crate::sim::houses::Houses::default(),
                ),
                None,
                None,
                visibility_projection(),
                None,
                Some(&cells),
                conceal_unseen,
            )
            .visibility
            .evaluate(true)
            .visible
        };

        let mut fog = FogState::new(32, 32);
        for &(x, y) in &[(10, 10), (11, 10), (10, 11), (11, 11)] {
            fog.set_ground_bits_for_test(local, x, y, 0x08);
        }
        // Explored but out of sight and unfogged: still visible under translucent fog.
        assert!(visible(&enemy_record, &fog, true));

        // Only 3 of 4 foundation cells stamped as fogged: still visible.
        for &(x, y) in &[(10, 10), (11, 10), (10, 11)] {
            fog.set_cell_object_fogged_for_test(local, (x, y), true);
        }
        assert!(visible(&enemy_record, &fog, true));

        // All 4 foundation cells stamped: hidden under translucent fog, kept in retail.
        fog.set_cell_object_fogged_for_test(local, (11, 11), true);
        assert_eq!(
            [
                visible(&enemy_record, &fog, false),
                visible(&enemy_record, &fog, true),
            ],
            [true, false]
        );
        // Own building stays visible even with all cells stamped.
        assert!(visible(&own_record, &fog, true));
    }

    /// Rules-backed `3x3Refinery` omits `(2, 1)` from its occupy list: stamping
    /// the 8 occupied cells hides it under translucent fog even when `(2, 1)`
    /// stays unfogged. A sensor reveals both unseen mobiles and all-fogged
    /// buildings with `out_code == 0`, allied objects stay visible, and
    /// `radar_object_update_is_dummy_free` drops back to serial when a raw
    /// footprint cell falls off the allocated terrain grid.
    #[test]
    fn translucent_fog_radar_handles_refinery_sensor_allies_and_dummy_guard() {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::rules::ini_parser::IniFile::from_str(
                "[BuildingTypes]\n0=NAREFN\n[NAREFN]\nStrength=1000\n",
            ),
            &crate::rules::ini_parser::IniFile::from_str(
                "[NAREFN]\nFoundation=3x3Refinery\n",
            ),
        )
        .expect("refinery rules");
        let mut interner = crate::sim::intern::StringInterner::new();
        let local = interner.intern("Local");
        let ally = interner.intern("Ally");
        let enemy = interner.intern("Enemy");
        let narefn_type = interner.intern("NAREFN");
        let dot_type = interner.intern("DOT");
        let terrain = flat_terrain(32);
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(&terrain);
        let alliances = super::super::helpers::test_alliances(
            crate::map::houses::HouseAllianceMap::from([(
                "LOCAL".to_string(),
                std::collections::BTreeSet::from(["ALLY".to_string()]),
            )]),
        );

        let make_building = |id, owner, rx, ry| {
            let mut b = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                id,
                rx,
                ry,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(1000),
                narefn_type,
                EntityCategory::Structure,
                0,
                0,
                false,
            );
            b.seldom
                .type_facts
                .set_foundation_for_test("3x3Refinery".to_string().into());
            b.lifecycle.set_in_limbo_for_test(false);
            crate::app::presentation::frame::ObjectRecord::of_test_in(&b, Some(&terrain), &rules)
        };
        let make_unit = |id, owner, rx, ry| {
            let mut u = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
                id,
                rx,
                ry,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                dot_type,
                EntityCategory::Unit,
                0,
                0,
                false,
            );
            u.lifecycle.set_in_limbo_for_test(false);
            crate::app::presentation::frame::ObjectRecord::of_test_in(&u, Some(&terrain), &rules)
        };

        let enemy_refinery = make_building(1, enemy, 10, 10);
        let ally_refinery = make_building(2, ally, 10, 10);
        let enemy_unit = make_unit(3, enemy, 10, 10);
        let ally_unit = make_unit(4, ally, 10, 10);

        let eval = |record: &crate::app::presentation::frame::ObjectRecord, fog: &FogState| {
            build_radar_object_update(
                record,
                Some(local),
                fog,
                &alliances,
                false,
                &ControlProjection::for_native_view(
                    &test_radar_session(ScenarioGameMode::Skirmish),
                    &crate::sim::houses::Houses::default(),
                ),
                Some(&rules),
                Some(&interner),
                visibility_projection(),
                None,
                Some(&cells),
                true,
            )
            .visibility
            .evaluate(true)
        };

        let mut fog = FogState::new(32, 32);
        for dy in 0..3 {
            for dx in 0..3 {
                fog.set_ground_bits_for_test(local, 10 + dx, 10 + dy, 0x08);
                if (dx, dy) != (2, 1) {
                    fog.set_cell_object_fogged_for_test(local, (10 + dx, 10 + dy), true);
                }
            }
        }
        // `(12, 11)` (offset `(2, 1)`) is NOT in `3x3Refinery`'s occupy list,
        // so all 8 occupied cells being stamped conceals the enemy refinery.
        assert!(!eval(&enemy_refinery, &fog).visible);
        assert!(!eval(&enemy_unit, &fog).visible);
        // Allied refinery and allied unit stay visible on radar.
        assert!(eval(&ally_refinery, &fog).visible);
        assert!(eval(&ally_unit, &fog).visible);

        // A Sensor Array covering the centre reveals both with out_code == 0.
        fog.increment_sensor_at(local, 10, 10);
        fog.increment_sensor_at(local, 11, 11);
        assert_eq!(eval(&enemy_unit, &fog), RadarVisibilityResult::VISIBLE);
        assert_eq!(eval(&enemy_refinery, &fog), RadarVisibilityResult::VISIBLE);

        // On elevated terrain (level 4, shift 2), a 3x3 building at (30, 30)
        // has both raised corners inside the 32x32 grid ((28, 28) and (30, 30)),
        // while its raw footprint cell (32, 30) falls off the grid: retail stays
        // dummy-free, while `conceal_unseen` must fall back to the serial query.
        let raised = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            32,
            32,
            (0..32)
                .flat_map(|y| {
                    (0..32).map(move |x| {
                        let mut cell =
                            crate::map::resolved_terrain::ResolvedTerrainCell::clear_for_test(x, y);
                        cell.level = 4;
                        cell
                    })
                })
                .collect(),
        );
        let mut edge_bldg = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
            5,
            30,
            30,
            4,
            0,
            enemy,
            crate::sim::combat::Health::new(1000),
            narefn_type,
            EntityCategory::Structure,
            0,
            0,
            false,
        );
        edge_bldg
            .seldom
            .type_facts
            .set_foundation_for_test("3x3Refinery".to_string().into());
        edge_bldg.lifecycle.set_in_limbo_for_test(false);
        let edge_refinery =
            crate::app::presentation::frame::ObjectRecord::of_test_in(&edge_bldg, Some(&raised), &rules);
        assert!(radar_object_update_is_dummy_free(
            &edge_refinery,
            Some(local),
            false,
            Some(&rules),
            Some(&interner),
            visibility_projection(),
            None,
            Some(&raised),
            false,
        ));
        assert!(!radar_object_update_is_dummy_free(
            &edge_refinery,
            Some(local),
            false,
            Some(&rules),
            Some(&interner),
            visibility_projection(),
            None,
            Some(&raised),
            true,
        ));
    }
}

/// What the radar reads of one object that its record does not carry,
/// captured into the record (`app::presentation::frame_scene::SceneFacts`)
/// by the functions the radar asked of the object.
#[derive(Clone, Debug, Default)]
pub(crate) struct RadarFacts {
    /// [`enemy_sensed_prefilter`].
    enemy_sensed_prefilter: bool,
    /// A Structure's [`parse_foundation_size`] of its type's Foundation.
    foundation: Option<(u32, u32)>,
    /// `ground_pose::object_location` (Location `+0x9C`) on the map.
    location: [i32; 3],
    /// `ground_pose::entity_navigation_cell_identity` (GetCell, vt+0x1C4) on
    /// the map; `None` without the map or when it fails.
    navigation_cell: Option<crate::map::cell_index::NativeCellIdentity>,
    /// `radar_combat_flash.remaining` at the committed binary frame.
    pub(super) combat_flash_remaining: i32,
    /// `GameEntity::disguise_house(false, local player, allied)` for
    /// `allied` false and true.
    pub(super) disguise_house: [Option<InternedId>; 2],
    /// A radar click's cell words for it (`0x006567EF..0x00656828`):
    /// `Simulation::navigation_target_coordinate` with no requester,
    /// truncated and packed.
    pub(crate) navigation_cell_words: Option<(i16, i16)>,
}

impl RadarFacts {
    /// Captured with the live world: `location` is
    /// `ground_pose::object_location` on the map, `cells` the capture's
    /// isolated query of the map, `observer` the local player.
    pub(crate) fn capture(
        entity: &crate::sim::game_entity::GameEntity,
        location: crate::sim::components::DriveCoord,
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
        binary_frame: u32,
        observer: Option<InternedId>,
    ) -> Self {
        Self {
            enemy_sensed_prefilter: enemy_sensed_prefilter(entity),
            foundation: (entity.category() == EntityCategory::Structure)
                .then(|| parse_foundation_size(entity.seldom.type_facts.foundation())),
            location: [location.x, location.y, location.z],
            navigation_cell: cells.and_then(|cells| {
                crate::sim::movement::ground_pose::entity_navigation_cell_identity(
                    entity,
                    cells,
                    Some((rules, sim.interner())),
                )
                .ok()
            }),
            combat_flash_remaining: entity
                .seldom
                .radar_combat_flash
                .remaining(binary_frame as i32),
            disguise_house: [false, true]
                .map(|allied| entity.disguise_house(false, observer, allied)),
            navigation_cell_words: sim
                .navigation_target_coordinate(
                    crate::sim::components::NavTargetRef::object(entity.stable_id()),
                    None,
                    rules,
                )
                .ok()
                .map(|point| {
                    (
                        crate::util::lepton::lepton_to_cell_packed(point.x),
                        crate::util::lepton::lepton_to_cell_packed(point.y),
                    )
                }),
        }
    }

    fn location(&self) -> crate::sim::components::DriveCoord {
        let [x, y, z] = self.location;
        crate::sim::components::DriveCoord { x, y, z }
    }
}
