//! Retained Bullet rendering: original Object5F4B10 -> Bullet468090.
//! Coordinates, lifetime and Display order stay with the simulation; this
//! read-only adapter resolves the current bridge surface and emits draw pieces.

use super::helpers::LocalTacticalView;
use crate::app::PlatformState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::render::draw_plan_lowering::{
    NativeDisplayOrder, ObjectPieceInstance, ObjectTexture, PlannedObjects,
};
use crate::app::presentation::world::PresentationMatch;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::render::batch::{DepthAxis, SpriteInstance};
use crate::render::palette_light::PaletteLight;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::tactical_draw_plan::{BlitPolicy, RenderZPolicy, SpriteEncoding};
use crate::render::terrain_draw::TerrainPiece;
use crate::rules::house_colors::HouseColorIndex;
use crate::rules::projectile_type::ProjectileType;
use crate::sim::projectile::{Projectile, ProjectileCoord};
use crate::ui::game_screen::GameScreen;
use crate::util::lepton::absolute_leptons_to_screen;
use crate::util::native_x87::adjust_for_z_standard;

#[derive(Debug, Clone, Copy, PartialEq)]
struct BulletPieceGeometry {
    point: [f32; 2],
    z_adjust: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct BulletGeometry {
    body: BulletPieceGeometry,
    shadow: Option<BulletPieceGeometry>,
}

/// Full original draw-call arguments are pinned in bridge_render.json.
/// Raw Z is in leptons, and OnBridge is independent of structural Cell flags.
#[cfg(test)]
fn geometry(
    coord: ProjectileCoord,
    ground_z: i32,
    structural_deck_z: Option<i32>,
    on_bridge: bool,
    shadow: bool,
) -> BulletGeometry {
    let (x, y) = absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    geometry_at(
        [x, y],
        coord.z,
        ground_z,
        structural_deck_z,
        on_bridge,
        shadow,
        None::<fn(i32) -> [f32; 2]>,
    )
}

fn geometry_at(
    point: [f32; 2],
    z: i32,
    ground_z: i32,
    structural_deck_z: Option<i32>,
    on_bridge: bool,
    shadow: bool,
    shadow_point: Option<impl FnOnce(i32) -> [f32; 2]>,
) -> BulletGeometry {
    let body = BulletPieceGeometry {
        point,
        z_adjust: (-30i32).wrapping_sub(adjust_for_z_standard(z)),
    };
    let deck = structural_deck_z
        .unwrap_or_else(|| ground_z.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS));
    let height_surface = if on_bridge || structural_deck_z.is_some() && z >= deck {
        deck
    } else {
        ground_z
    };
    let height = z.wrapping_sub(height_surface);
    // Bullet468090 keeps the floor for the shadow Z argument on its OnBridge arm.
    let surface_z = if on_bridge { ground_z } else { height_surface };
    let shadow = (shadow && height > 0).then(|| BulletPieceGeometry {
        point: shadow_point.map_or_else(
            || [point[0], point[1] + adjust_for_z_standard(height) as f32],
            |project| project(height_surface),
        ),
        z_adjust: (-10i32).wrapping_sub(adjust_for_z_standard(surface_z)),
    });
    BulletGeometry { body, shadow }
}

/// One Display member's Bullet, if `id` names one that draws. The caller
/// visits the members in Display order, so a voxel Bullet's render meets
/// the buffers the render before it left.
pub(crate) fn projectile_visitor<'a>(
    platform: &'a PlatformState,
    config: &'a crate::app::config::Config,
    renderer: &RendererState,
    screen: &'a GameScreen,
    match_state: PresentationMatch<'a>,
    process_assets: &'a ProcessAssets,
    settings: &'a RetailOptionsProfile,
    order: &'a NativeDisplayOrder,
) -> Option<
    impl FnMut(&mut crate::app::renderer_state::UnitFrameCaches, &mut PlannedObjects, u64)
    + 'a
    + use<'a>,
> {
    let rt = match_state.sim_runtime.presentation()?;
    let frame = match_state
        .match_presentation
        .frame(&match_state.sim_runtime)?;
    let atlas = match_state.match_presentation.atlases().sprite_atlas();
    let assets = process_assets.manager();
    let sim = &rt.simulation;
    let terrain = sim.resolved_terrain()?;
    let rules = &rt.resources.rules;
    let ares = rules.ares_form();
    let admission =
        super::helpers::tactical_admission(platform, renderer, screen, match_state, settings);
    let axis = super::helpers::depth_axis(&match_state.match_presentation);
    // Bullet468090's FirersPalette arm (`0x004683A1..0x004683D1`): the
    // retained +114 House's scheme, else the local player's.
    let house_colors = match_state.match_presentation.effective_house_color_map();
    let local_owner = crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime);
    let local_scheme = local_owner
        .as_deref()
        .and_then(|owner| house_colors.get(owner).copied())
        .unwrap_or(crate::rules::house_colors::NO_REMAP);
    let viewer = local_owner
        .as_deref()
        .and_then(|name| sim.interner().get(name));
    let conceal_bullets =
        config.fog_conceals_objects(sim.session()) && !match_state.sandbox_full_visibility();
    let scheme_rgb = match_state
        .match_presentation
        .effects().lighting()
        .grid()
        .color_scheme_rgb();
    let unit_motion = match_state
        .match_presentation
        .effects()
        .unit_motion()
        .sampling()
        .then_some(match_state.match_presentation.effects().unit_motion());
    // Each firer's scheme, looked up once per draw.
    let mut firer_schemes: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        crate::rules::house_colors::HouseColorIndex,
    > = Default::default();
    Some(
        move |caches: &mut crate::app::renderer_state::UnitFrameCaches,
              objects: &mut PlannedObjects,
              id: u64| {
            let Some(projectile) = sim.projectiles().get(id) else {
                return;
            };
            // The screen test reads only the position and everything up to it
            // below only reads, so a bullet off the view stops here, before its
            // type and its firer's colour are looked up by name.
            if !projectile_in_view(projectile, admission) {
                return;
            }
            let Some((kind, type_id)) = projectile.payload().projectile_type().and_then(|id| {
                let kind = sim.interner().projectile_type(id, rules)?;
                Some((kind, sim.interner().resolve(id)))
            }) else {
                return;
            };
            let scheme = projectile.firer_house().map_or(local_scheme, |house| {
                *firer_schemes.entry(house).or_insert_with(|| {
                    house_colors
                        .get(sim.interner().resolve(house))
                        .copied()
                        .unwrap_or(local_scheme)
                })
            });
            let position = projectile.position();
            // VERA's translucent fog: enemy bullets and their trails would outline
            // an unseen firing position. Superweapon impact visuals are separate
            // effect owners and stay visible.
            if conceal_bullets
                && super::helpers::translucent_fog_conceals_bullet(
                    sim,
                    &frame,
                    projectile,
                    [position.x, position.y, position.z],
                    local_owner.as_deref(),
                    viewer,
                    super::helpers::effective_fog_of_war(sim, viewer),
                )
            {
                return;
            }
            // VERA-only, experimental (docs/en/picture-model-art.md): a type whose
            // `Image=` art declares `Model=` draws the model and never opens its
            // VXL; a refused model draws nothing.
            let model = kind
                .voxel
                .then(|| rules.projectile_model(&kind.id))
                .flatten();
            projectile_draw_instance_for_frame(
                projectile,
                sim.session().binary_frame(),
                ares,
                kind,
                type_id,
                scheme,
                scheme_rgb,
                atlas,
                terrain,
                admission,
                axis,
                order,
                unit_motion,
                objects,
                // Bullet46B0C0 draws uncached in the style 0xB43180 holds.
                |image, matrix| {
                    if let Some(model) = model {
                        return super::model_art::projectile_model_entry(
                            caches.models_mut(),
                            rules,
                            model?,
                            matrix,
                            kind.color_scheme(),
                        );
                    }
                    let (cache, images) = caches.voxels();
                    let mut render = |depth_tested, depth| {
                        cache.render_matrix(
                            assets?,
                            image,
                            matrix,
                            0,
                            true,
                            crate::render::vxl_raster::VxlLighting::Diffuse,
                            depth_tested,
                            depth,
                        )
                    };
                    let clean = render(images.part_style(false), None)?;
                    let entry = if !images.render_part(false, clean.native_size()).stale {
                        clean
                    } else {
                        render(true, Some(images.depth_map()))?
                    };
                    Some((ObjectTexture::UnitPosePage(entry.page), entry))
                },
            );
        },
    )
}

/// Shared production adapter used by full SHP/atlas/GPU native comparisons.
/// Retained Display membership is admission; storage alone never draws a Bullet.
/// The battlefield is at `camera`, `viewport` across.
#[cfg(test)]
pub(crate) fn projectile_draw_instance(
    projectile: &Projectile,
    kind: &ProjectileType,
    type_id: &str,
    scheme: HouseColorIndex,
    atlas: Option<&SpriteAtlas>,
    terrain: &ResolvedTerrainGrid,
    camera: [f32; 2],
    viewport: [f32; 2],
    axis: DepthAxis,
    order: &NativeDisplayOrder,
    render_voxel: impl FnOnce(&str, glam::Mat4) -> Option<crate::render::unit_atlas::UnitSpriteEntry>,
) -> Option<crate::app::presentation::render::draw_plan_lowering::OwnedPlannedObject> {
    let mut objects = PlannedObjects::default();
    projectile_draw_instance_for_frame(
        projectile,
        0,
        // The stock frame getter, which the tests' native draws use.
        false,
        kind,
        type_id,
        scheme,
        [1000; 3],
        atlas,
        terrain,
        LocalTacticalView::from_corner_size(camera, viewport),
        axis,
        order,
        None,
        &mut objects,
        |image, matrix| {
            render_voxel(image, matrix)
                .map(|entry| (ObjectTexture::UnitPosePage(entry.page), entry))
        },
    )?;
    objects.into_owned().pop()
}

/// Whether `projectile`'s point passes the padded projection admission that
/// precedes its draw.
fn projectile_in_view(projectile: &Projectile, admission: LocalTacticalView) -> bool {
    let position = projectile.position();
    let (x, y) = absolute_leptons_to_screen(position.x, position.y, position.z);
    admission.contains_world_point([x, y])
}

/// Plans `projectile`'s draw into `objects`; `None` when it draws nothing.
/// `ares`: the Rules were read the Ares way (`RuleSet::ares_form`), which
/// picks Ares' SHP frame getter. `render_voxel` places a voxel body on a
/// texture of its choosing: the pose page for a VXL, the model page for a
/// declared model (`docs/en/picture-model-art.md`).
pub(crate) fn projectile_draw_instance_for_frame(
    projectile: &Projectile,
    logic_frame: u32,
    ares: bool,
    kind: &ProjectileType,
    type_id: &str,
    scheme: HouseColorIndex,
    scheme_rgb: [i32; 3],
    atlas: Option<&SpriteAtlas>,
    terrain: &ResolvedTerrainGrid,
    admission: LocalTacticalView,
    axis: DepthAxis,
    order: &NativeDisplayOrder,
    unit_motion: Option<&crate::app::presentation::unit_motion::UnitMotion>,
    objects: &mut PlannedObjects,
    render_voxel: impl FnOnce(
        &str,
        glam::Mat4,
    )
        -> Option<(ObjectTexture, crate::render::unit_atlas::UnitSpriteEntry)>,
) -> Option<()> {
    let encoding = if kind.voxel {
        SpriteEncoding::Voxel
    } else {
        SpriteEncoding::Plain
    };
    let mut parent = order.object_draw(projectile.id(), encoding)?;
    // `0x004680E2..0x004680FE`: an `Inviso=` type and a bullet waiting on
    // its `NUKE` anim (`+0x158`) draw nothing.
    if kind.inviso || projectile.awaiting_anim() {
        return None;
    }
    if !projectile_in_view(projectile, admission) {
        return None;
    }
    let position = projectile.position();
    let preview = unit_motion.and_then(|motion| {
        motion.preview_projectile(projectile.id(), [position.x, position.y, position.z])
    });
    let (point, coord, subpixel) = preview.map_or_else(
        || {
            let (x, y) = absolute_leptons_to_screen(position.x, position.y, position.z);
            ([x, y], [position.x, position.y, position.z], false)
        },
        |p| (p.point, p.coord, p.subpixel),
    );
    let subpixel_flags = if subpixel {
        crate::render::draw_state::FX_SUBPIXEL
    } else {
        0
    };
    let (view_corner, view_size) = admission.corner_and_size();
    let piece_visible = |p: &ObjectPieceInstance| {
        super::helpers::in_view(
            p.instance.position[0],
            p.instance.position[1],
            p.instance.size[0],
            p.instance.size[1],
            view_corner[0],
            view_corner[1],
            view_size[0],
            view_size[1],
            0.0,
        )
    };
    let depth = crate::render::native_z::depth_for_row(
        point[1] + adjust_for_z_standard(coord[2]) as f32,
        axis.origin_y,
        axis.world_height,
    );
    if kind.voxel {
        // Bullet468104..46824A returns before the SHP frame, shadow and
        // palette arms. Its retained LoadVoxelAssets5F8110 pair supplies
        // frame0, diffuse lighting, type Color and no owner/cell lighting.
        let image = kind.voxel_image_load()?;
        let matrix =
            crate::render::vxl_raster::projectile_voxel_matrix(projectile.velocity().native())?;
        let (target, entry) = render_voxel(image, matrix)?;
        let runtime_scheme = u32::try_from(kind.color_scheme()).ok()?;
        let remap_row = runtime_scheme / 2 + 1;
        let shades = if runtime_scheme & 1 == 0 { 1 } else { 53 };
        // ColorScheme[Type+2D4]+30C (`0x0046B1E3..0x0046B23C`): RecalcLighting
        // (`0x0053AD00`) retints only schemes with more than one shade.
        let rgb = if shades > 1 { scheme_rgb } else { [1000; 3] };
        let palette_light = PaletteLight::new(rgb, shades, 1000, true);
        // Flat46B1AC..46B21A: flags2800 select Convert+98 ->494B60,
        // a strict Z-read/no-write leaf, gradient0 and file-backed81AF00=-65.
        // Non-Flat flags800 retain Convert+6C ->493DF0 (no Z test/store),
        // gradient2 and zero adjustment. Both use the same body and palette.
        let (policy, z_adjust, gradient) = if kind.flat {
            (
                BlitPolicy::z_read(encoding),
                -65.0,
                crate::render::native_z::ZGradient::Flat,
            )
        } else {
            (
                BlitPolicy::z_none(encoding),
                0.0,
                crate::render::native_z::ZGradient::Vertical,
            )
        };
        parent.policy = policy;
        let piece = ObjectPieceInstance {
            target,
            render_z: policy.render_z,
            instance: SpriteInstance {
                position: [point[0] + entry.offset_x, point[1] + entry.offset_y],
                size: entry.pixel_size,
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                depth,
                tint: crate::map::lighting::DEFAULT_TINT,
                palette_light,
                alpha: 1.0,
                draw_state: crate::render::draw_state::DrawState {
                    remap_row,
                    fx_flags: subpixel_flags,
                    ..Default::default()
                },
                z_adjust,
                z_gradient: crate::render::native_z::pack_z_gradient(gradient, false),
                ..Default::default()
            },
        };
        if let (Some(motion), Some(preview)) = (unit_motion, preview.as_ref())
            && piece_visible(&piece)
        {
            motion.drawn_projectile(projectile.id(), preview);
        }
        objects.object(parent, [piece]);
        return Some(());
    }
    let frame = crate::sim::projectile::projectile_shp_frame(projectile, kind, logic_frame, ares);
    let entry = atlas?.projectile_sprite(type_id, kind, frame, scheme)?;
    let (ground_z, deck_z) = super::foot_depth::floor_probe(terrain, coord[0], coord[1])
        .or_else(|| super::foot_depth::floor_probe(terrain, position.x, position.y))?;
    let shadow_projector = unit_motion
        .zip(preview)
        .map(|(motion, preview)| move |surface_z| motion.projectile_shadow_point(&preview, surface_z));
    let geometry = geometry_at(
        point,
        coord[2],
        ground_z,
        deck_z,
        projectile.on_bridge(),
        kind.shadow,
        shadow_projector,
    );
    let mut visible = false;
    let pieces: Vec<ObjectPieceInstance> = geometry
        .shadow
        .map(|shadow| (TerrainPiece::Shadow, shadow))
        .into_iter()
        .chain(std::iter::once((TerrainPiece::Body, geometry.body)))
        .map(|(piece, geometry)| {
            let built = ObjectPieceInstance {
                target: ObjectTexture::SpriteAtlasEdit(entry.page as usize, piece),
                render_z: RenderZPolicy::ReadOnly,
                instance: SpriteInstance {
                    position: [
                        geometry.point[0] + entry.offset_x,
                        geometry.point[1] + entry.offset_y,
                    ],
                    size: entry.pixel_size,
                    uv_origin: entry.uv_origin,
                    uv_size: entry.uv_size,
                    source_palette: entry.source_palette,
                    depth,
                    tint: crate::map::lighting::DEFAULT_TINT,
                    // The shadow darkens through the theater Convert (`0x00468308..
                    // 0x00468374`); only the body takes the type's Convert.
                    palette_light: match piece {
                        TerrainPiece::Shadow => PaletteLight::plain(53, 1000),
                        _ => bullet_shp_palette_light(kind, scheme_rgb),
                    },
                    alpha: 1.0,
                    draw_state: crate::render::draw_state::DrawState {
                        fx_flags: subpixel_flags,
                        ..Default::default()
                    },
                    z_adjust: geometry.z_adjust as f32,
                    z_gradient: 0,
                    ..Default::default()
                },
            };
            visible |= piece_visible(&built);
            built
        })
        .collect();
    if let (Some(motion), Some(preview)) = (unit_motion, preview.as_ref())
        && visible
    {
        motion.drawn_projectile(projectile.id(), preview);
    }
    objects.object(parent, pieces);
    Some(())
}

/// Bullet468090's SHP body Convert at intensity 1000
/// (`0x0046837F..0x0046841D`): AnimPalette takes the plain ANIM Convert;
/// FirersPalette a house ColorScheme's LightConvert (`+0x30C`), which carries
/// the scheme RGB RecalcLighting (`0x0053AD00`) gives it during a storm,
/// Dominator or nuke flash and after a trigger retint; else the plain theater
/// Convert.
fn bullet_shp_palette_light(kind: &ProjectileType, scheme_rgb: [i32; 3]) -> PaletteLight {
    if kind.firers_palette && !kind.anim_palette {
        PaletteLight::color_scheme(scheme_rgb, 1000)
    } else {
        PaletteLight::plain(53, 1000)
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "projectile_render_tests.rs"]
mod native_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "projectile_flight_tests.rs"]
mod flight_tests;

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;

    /// Retail JUMP (the terror drone's leap) is FirersPalette; Cannon is not.
    /// During a storm the house schemes carry Ion's alternate RGB, which only
    /// the FirersPalette body takes.
    #[test]
    fn firers_palette_bullet_takes_the_house_scheme_retint() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let mut grid = crate::map::lighting::CellLightGrid::new();
        grid.set_alternate_rgb(Some([870, 300, 400]));
        let rgb = grid.color_scheme_rgb();
        assert_eq!(
            bullet_shp_palette_light(rules.projectile("JUMP").unwrap(), rgb),
            PaletteLight::color_scheme([870, 300, 400], 1000)
        );
        assert_eq!(
            bullet_shp_palette_light(rules.projectile("Cannon").unwrap(), rgb),
            PaletteLight::plain(53, 1000)
        );
    }

    #[test]
    fn projectile_bridge_height_matches_original_object_projection() {
        // Original5F4B10 ->6D2140: native(-300,315), VERA world row bias15.
        // This regression first failed on the old production builder: Y494.
        let actual = geometry(
            ProjectileCoord::new(2688, 5248, 1040),
            624,
            Some(1040),
            false,
            true,
        );
        assert_eq!(actual.body.point, [-300.0, 330.0]);
        assert_eq!(actual.body.z_adjust, -180);
        assert!(actual.shadow.is_none());
    }
}

#[cfg(test)] // shared by test groups
#[path = "projectile_voxel_tests.rs"]
mod voxel_tests;

#[cfg(test)]
pub(crate) use voxel_tests::{admitted_kirov_bomb, launched_stock_submarine_torpedo};
