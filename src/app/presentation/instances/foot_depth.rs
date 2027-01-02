//! Read-only production adapter for FootClass draw depth.
//! Native identities and pure arithmetic live in render::foot_depth. All unit
//! pieces consume one result; camera visibility never mutates the sim's dummy.

use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::render::foot_depth::{DepthCell, FootDepthCoefficients, FootDepthContext};
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::overlay_grid::OverlayGrid;
use crate::util::native_x87::adjust_for_z_standard;

/// Cell578080's floor height at world X/Y and, on a structural cell, its
/// bridge Z, without the shared dummy-coordinate write.
/// Rendering must not change a retained DummyCell target or future
/// gameplay/RNG state. `None` for a cell slope the map data gives that has no
/// native height: the object is not drawn there.
pub(super) fn floor_probe(
    terrain: &ResolvedTerrainGrid,
    x: i32,
    y: i32,
) -> Option<(i32, Option<i32>)> {
    let cell = depth_cell(terrain, None, None, [(x / 256) as i16, (y / 256) as i16]);
    let ground =
        crate::util::lepton::ground_height_leptons(cell.level as u8, cell.ramp, x, y).ok()?;
    Some((
        ground,
        (cell.flags & 0x100 != 0).then(|| cell.deck_z(ground)),
    ))
}

/// Exact fixed-slot aliases and fallback values, without GetCell's simulation
/// dummy stamp. The pure evaluator retains dummy identity/coordinates locally.
pub(crate) fn depth_cell(
    terrain: &ResolvedTerrainGrid,
    overlays: Option<&OverlayGrid>,
    registry: Option<&OverlayTypeRegistry>,
    coord: [i16; 2],
) -> DepthCell {
    let rock = |id: Option<crate::rules::overlay_types::OverlayId>| {
        id.map(|id| {
            registry
                .and_then(|r| r.flags(id))
                .is_some_and(|f| f.is_a_rock)
        })
    };
    if let Some(index) = terrain.native_fixed_cell_index(coord[0], coord[1]) {
        let cell = terrain.draw_cell_at(index);
        let overlay_id = overlays.and_then(|o| o.cell(cell.rx, cell.ry).overlay_id);
        DepthCell {
            coord: [cell.rx as i16, cell.ry as i16],
            level: cell.level as i8,
            fixed_deck_z: crate::sim::movement::ground_pose::corrected_deck_z(
                terrain,
                crate::map::cell_index::NativeCellIdentity::Real(index),
            ),
            ramp: cell.slope_type,
            flags: cell.bridge_facts.raw_flags,
            iso_tile_index: cell.final_tile_index,
            low_bridge: cell.land_type == crate::rules::terrain_rules::LandType::Tunnel.as_index()
                && terrain.tube_at_cell(cell.rx, cell.ry).is_some(),
            overlay_rock: rock(overlay_id),
            tmp_height: terrain.native_tmp_draw_height(cell.final_tile_index, cell.final_sub_tile),
            is_dummy: false,
        }
    } else {
        let dummy = terrain.shared_cell_dummy();
        let snapshot = dummy.snapshot();
        DepthCell {
            coord,
            level: snapshot.level,
            ramp: snapshot.slope_type,
            flags: snapshot.bridge_flags_0x1180,
            overlay_rock: rock(dummy.overlay_fields().0),
            tmp_height: terrain.native_tmp_draw_height(0xffff, 0),
            is_dummy: true,
            ..Default::default()
        }
    }
}

fn coefficients(object: Option<&ObjectType>) -> FootDepthCoefficients {
    object.map_or_else(FootDepthCoefficients::default, |o| FootDepthCoefficients {
        cliff: o.zfudge_cliff,
        column: o.zfudge_column,
        tunnel: o.zfudge_tunnel,
        bridge: o.zfudge_bridge,
    })
}

fn draw_type<'a>(
    runtime: &'a crate::sim::runtime::SimRuntime,
    entity: &ObjectRecord,
    unloading_body: bool,
) -> Option<&'a ObjectType> {
    let (interner, rules) = (runtime.view().interner(), &runtime.resources.rules);
    let type_ref = if unloading_body {
        super::helpers::unit_draw_type_ref(entity, interner, Some(rules))
    } else {
        entity.type_ref()
    };
    interner.object_type(type_ref, rules)
}

/// The world a draw asks for an object's depth: the presentation copy of the
/// world and its frame, whose records name the other objects.
#[derive(Clone, Copy)]
pub(crate) struct DepthWorld<'a> {
    pub(crate) runtime: Option<&'a crate::sim::runtime::SimRuntime>,
    pub(crate) frame: Option<&'a PresentationFrame>,
}

/// The body and any lifted shadow share the depth at the displayed
/// position. A projected aircraft shadow has its own point instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UnitDepth {
    pub z_adjust: i32,
    pub split: bool,
    /// Nonzero when the voxel shader adds the terrain term to `z_adjust`.
    pub terrain_bits: u32,
}

fn navigating_to_factory(runtime: &crate::sim::runtime::SimRuntime, entity: &ObjectRecord) -> bool {
    entity.has_destination
        && entity
            .first_contact()
            .filter(|contact| contact.category.is_structure())
            .and_then(|contact| {
                runtime
                    .resources
                    .rules
                    .object(runtime.view().interner().resolve(contact.type_ref))
            })
            .is_some_and(|object| object.weapons_factory)
}

/// Direct SHP Unit no-turret branch 0x73CE0D..0x73CE7F (stock SQD).
/// It changes the whole body's a7 by -16 and a8 to gradient zero, with
/// neither the composite's factory alternative nor its height > 16 test.
pub(super) fn shp_unit_bridge_fudge(
    world: DepthWorld<'_>,
    entity: &ObjectRecord,
    draw_coord: Option<[i32; 3]>,
) -> bool {
    if !entity.category().is_unit() {
        return false;
    }
    let Some(runtime) = world.runtime else {
        return false;
    };
    let Some(object) = draw_type(runtime, entity, true) else {
        return false;
    };
    if object.has_turret || !object.too_big_to_fit_under_bridge {
        return false;
    }
    let view = runtime.view();
    let Some(terrain) = view.resolved_terrain() else {
        return false;
    };
    let [x, y] = draw_coord.map_or([entity.hud.location.x, entity.hud.location.y], |p| {
        [p[0], p[1]]
    });
    crate::render::foot_depth::unit_composite_split(
        FootDepthContext {
            cell: [(x / 256) as i16, (y / 256) as i16],
            on_bridge: entity.on_bridge(),
            bridge_set_base: terrain.concrete_bridge_set_base(),
            ..Default::default()
        },
        object.too_big_to_fit_under_bridge,
        false,
        |coord| {
            depth_cell(
                terrain,
                view.overlay_grid(),
                Some(runtime.resources.rules.overlay_registry()),
                coord,
            )
        },
    )
}

/// SHP's 0x705E00 gate is GetHeight()==0, not a display-layer test. Aircraft
/// always bypass Foot. Raw VXL and OREGATH callers use Foot directly instead.
/// Original gamemd.exe InfantryClass::DrawIt @00518F90 supplies -10 from
/// 00825500 at005195AF. TechnoClass::DrawSHP @00705E00 includes that caller
/// input in both Foot (00706024) and height-only (0070603D) body depth before
/// the common -2 (00706430); its separate shadow depth does not use it.
pub(super) fn shp_z_adjust(
    world: DepthWorld<'_>,
    entity: &ObjectRecord,
    draw_coord: Option<[i32; 3]>,
) -> f32 {
    let caller_z_adjust: i32 = if entity.category().is_infantry() {
        -10
    } else {
        0
    };
    let [x, y, world_z] = draw_coord.unwrap_or([
        entity.hud.location.x,
        entity.hud.location.y,
        entity.place.world_z_leptons_off_map,
    ]);
    let height_only = caller_z_adjust
        .wrapping_sub(adjust_for_z_standard(world_z))
        .wrapping_sub(2);
    if !matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) {
        return height_only as f32;
    }
    let Some(terrain) = world.runtime.and_then(|rt| rt.view().resolved_terrain()) else {
        return height_only as f32;
    };
    let xy = [x, y];
    let cell = depth_cell(
        terrain,
        None,
        None,
        [(xy[0] / 256) as i16, (xy[1] / 256) as i16],
    );
    let Ok(ground) =
        crate::util::lepton::ground_height_leptons(cell.level as u8, cell.ramp, xy[0], xy[1])
    else {
        return height_only as f32;
    };
    let surface = if entity.on_bridge() {
        cell.deck_z(ground)
    } else {
        ground
    };
    // Ordinary ground movement supplies exact sampled ramp Z. Legacy or
    // independent-altitude inputs can still lack that coordinate; retain their
    // semantic altitude for the grounded gate. Exact coordinates use the full
    // native GetHeight subtraction without a second render-side terrain snap.
    let height_above_ground = if entity.position.exact_z_leptons().is_some() {
        world_z.wrapping_sub(surface)
    } else {
        world_z.wrapping_sub(
            i32::from(entity.position.z() as i8) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        )
    };
    if height_above_ground == 0 {
        unit_z_adjust(world, entity, true, draw_coord)
            .wrapping_add(caller_z_adjust)
            .wrapping_sub(2) as f32
    } else {
        height_only as f32
    }
}

/// Kratos `FootClass_GetZAdjustment` hook (`0x4DB091`): a non-train Stand
/// returns its master's `GetZAdjustment` instead of its own Foot value. With a
/// building master, `ZOffset < 0` adds 3; otherwise it adds
/// `-AdjustForZ(stand.GetZ())`, the building's minimum `BuildingAnim[0..0x15].ZAdjust`
/// (including slot 9), and -14.
fn kratos_stand_z_adjust_in(world: DepthWorld<'_>, entity: &ObjectRecord) -> Option<i32> {
    let stand = entity.details().stand?;
    if stand.is_train {
        return None;
    }
    let master = world.frame?.object(stand.master)?;
    let mut z = unit_z_adjust(world, master, false, None);
    if master.category() == EntityCategory::Structure {
        if stand.z_offset < 0 {
            z = z.wrapping_add(3);
        } else {
            z = z.wrapping_sub(adjust_for_z_standard(entity.place.world_z_leptons_off_map));
            let mut min_z_adjust = 0i32;
            if let Some(runtime) = world.runtime {
                let view = runtime.view();
                let rules = &runtime.resources.rules;
                let type_name = view.interner().resolve(master.type_ref());
                if let Some(object) = rules.object(type_name) {
                    (_, min_z_adjust) = crate::rules::art_data::building_anim_sort_and_z_extremes(
                        rules.art(),
                        type_name,
                        object,
                    );
                }
            }
            z = z.wrapping_add(min_z_adjust).wrapping_sub(14);
        }
    }
    Some(z)
}

/// Draw the unloading body with its own depth coefficients. Camouflage
/// and alternative art keep the actor's coefficients. Aircraft shadows
/// supply their projected height through the draw coordinate.
pub(super) fn unit_z_adjust(
    world: DepthWorld<'_>,
    entity: &ObjectRecord,
    unloading_body: bool,
    draw_coord: Option<[i32; 3]>,
) -> i32 {
    unit_depth(world, entity, unloading_body, draw_coord).z_adjust
}

/// One terrain walk supplies both the vertical adjustment and the raw
/// bridge tests. The split uses the column score before any type multipliers.
pub(super) fn unit_depth(
    world: DepthWorld<'_>,
    entity: &ObjectRecord,
    unloading_body: bool,
    draw_coord: Option<[i32; 3]>,
) -> UnitDepth {
    let mut depth = resolve_depth(world, entity, unloading_body, draw_coord, None, None);
    if let Some(z) = kratos_stand_z_adjust_in(world, entity) {
        depth.z_adjust = z;
    }
    depth
}

/// Keep the tile cache inside the visitor that borrows this picture.
pub(super) fn voxel_depths<'a>(
    runtime: &'a crate::sim::runtime::SimRuntime,
    frame: &'a PresentationFrame,
) -> impl FnMut(
    &ObjectRecord,
    [i32; 3],
    Option<&mut crate::render::foot_depth::gpu::DepthPages>,
) -> UnitDepth
+ 'a {
    let world = DepthWorld {
        runtime: Some(runtime),
        frame: Some(frame),
    };
    let mut grid = crate::render::foot_depth::DepthGrid::default();
    move |entity, xyz, pages| resolve_depth(world, entity, true, Some(xyz), Some(&mut grid), pages)
}

/// The native bridge check assumes that a vehicle on a deck has no roof.
/// At a crossing the top of a tall composite can win the vertical Z walk
/// against the next deck. Reuse the under-bridge split, including the edge
/// where the turret overlaps the deck before the vehicle centre reaches it.
fn under_higher_span(terrain: &ResolvedTerrainGrid, [x, y]: [i16; 2], z: i32) -> bool {
    let Some(spans) = terrain.bridge_spans() else {
        return false;
    };
    let Some(level) = spans.level_at_z((x as u16, y as u16), z) else {
        return false;
    };
    [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)]
        .into_iter()
        .any(|(dx, dy)| {
            spans
                .decks((x.wrapping_add(dx) as u16, y.wrapping_add(dy) as u16))
                .next_back()
                .is_some_and(|deck| deck.level > level)
        })
}

fn resolve_depth(
    world: DepthWorld<'_>,
    entity: &ObjectRecord,
    unloading_body: bool,
    draw_coord: Option<[i32; 3]>,
    grid: Option<&mut crate::render::foot_depth::DepthGrid>,
    pages: Option<&mut crate::render::foot_depth::gpu::DepthPages>,
) -> UnitDepth {
    // Shadows and bodies query the cell under the displayed world position.
    let [x, y, world_z] = draw_coord.unwrap_or_else(|| {
        [
            entity.hud.location.x,
            entity.hud.location.y,
            entity.place.world_z_leptons_off_map,
        ]
    });
    let height_only = |split| UnitDepth {
        z_adjust: adjust_for_z_standard(world_z).wrapping_neg(),
        split,
        terrain_bits: 0,
    };
    if !matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    ) {
        return height_only(false);
    }
    let Some(runtime) = world.runtime else {
        return height_only(false);
    };
    let view = runtime.view();
    let object = draw_type(runtime, entity, unloading_body);
    let too_big = entity.category().is_unit()
        && object.is_some_and(|o| o.too_big_to_fit_under_bridge);
    let factory = too_big && navigating_to_factory(runtime, entity);
    let Some(terrain) = view.resolved_terrain() else {
        return height_only(factory);
    };
    let sim = &runtime.simulation;
    let xy = [x, y];
    // ObjectClass cell getter 0x41BEA0 truncates signed coordinates toward zero.
    let coord = [(xy[0] / 256) as i16, (xy[1] / 256) as i16];
    let special = if entity.category().is_unit() {
        let contact = entity.first_contact().filter(|_| entity.tethered);
        if contact.is_some_and(|other| {
            other.category.is_structure() && other.mission.effective().raw() == 16
        }) {
            Some(-3)
        } else if object.is_some_and(|o| o.harvester) {
            let cell = depth_cell(terrain, None, None, coord);
            sim.occupancy()
                .first_building_on_layer(
                    cell.coord[0] as u16,
                    cell.coord[1] as u16,
                    MovementLayer::Ground,
                )
                .and_then(|id| world.frame?.object(id))
                .and_then(|building| {
                    runtime
                        .resources
                        .rules
                        .object(view.interner().resolve(building.type_ref()))
                })
                .filter(|o| o.refinery)
                .map(|_| -14)
        } else {
            None
        }
    } else {
        None
    };
    let body_facing_now = entity.primary_facing;
    let context = FootDepthContext {
        cell: coord,
        on_bridge: entity.on_bridge(),
        facing_u16: body_facing_now,
        world_z_leptons: world_z,
        // Drive 0x4B4870, Ship 0x6A3EA0, and the shared 0x55ABA0 inherited
        // by Walk/Hover/Fly/Jumpjet/Teleport all return zero at loco slot +0x38.
        // Tunnel overrides it with Z_Adjust 0x00729E50, which also adds how
        // far the owner's Z projects below the floor Map 0x00578080 reads.
        locomotor_z: entity.tunnel().map_or(0, |tunnel| {
            let floor_rows = floor_probe(terrain, xy[0], xy[1]).map_or(0, |(floor, _)| {
                adjust_for_z_standard(floor).wrapping_sub(adjust_for_z_standard(world_z))
            });
            let frame = view.session().binary_frame();
            tunnel.draw_z_adjust(frame, body_facing_now, floor_rows)
        }),
        bridge_set_base: terrain.concrete_bridge_set_base(),
        unit_special_adjustment: special,
    };
    let overlays = view.overlay_grid();
    let registry = Some(runtime.resources.rules.overlay_registry());
    let lookup = |requested| depth_cell(terrain, overlays, registry, requested);
    let coeff = coefficients(object);
    // Ordinary units can send one terrain address for the body and its
    // shadows. The page rejects bridges, tunnels, map edges and aliases.
    if let Some(pages) = pages
        && entity.category().is_unit()
        && !factory
        && !context.on_bridge
        && context.locomotor_z == 0
        && special.is_none()
        && coeff.cliff == 10
    {
        let mut depth = height_only(false);
        if depth.z_adjust.unsigned_abs() <= crate::render::foot_depth::gpu::MAX_ADJUST as u32 {
            depth.terrain_bits = pages.gradient(coord, body_facing_now, lookup);
            if depth.terrain_bits != 0 {
                return depth;
            }
        }
    }
    let terms = match grid {
        Some(grid) => grid.terms(context, coeff, lookup),
        None => crate::render::foot_depth::foot_depth_terms(context, coeff, lookup),
    };
    UnitDepth {
        z_adjust: terms.z_adjust,
        terrain_bits: 0,
        split: factory
            || (too_big && terms.near_bridge && terms.column_score == 0)
            || (context.on_bridge
                && entity.category().is_unit()
                && under_higher_span(terrain, coord, world_z)),
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "foot_depth_tests.rs"]
mod tests;
