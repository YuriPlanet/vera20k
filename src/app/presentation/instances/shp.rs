//! SHP entity instance builders — per-frame SpriteInstance generation for buildings and infantry.
//!
//! Handles independently ordered building animations, bibs, build-up
//! animations, and infantry sprite frame resolution.
//! Split from `presentation::instances` to keep files under the 600-line limit.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use super::helpers::{
    ANIM_DRAW_DEPTH_BIAS_PX, apply_shape_z_adjust, compute_sprite_depth_params,
    compute_sprite_depth_params_lifted, depth_axis, ground_sort_row, in_view, lifted_z_adjust,
    tactical_entity_admission,
};
use crate::app::PlatformState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::render::draw_plan_lowering::{
    NativeDisplayOrder, ObjectPieceInstance, ObjectTexture, PlannedBuildingPieceInstance,
    PlannedObjects,
};
use crate::app::presentation::world::PresentationMatch;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::map::entities::EntityCategory;
use crate::render::batch::{DepthAxis, SpriteInstance};
use crate::render::draw_state::DrawState;
use crate::render::native_z::{
    self, SHP_DRAW_Z_ADJUST_PX, ZGradient, ZSHAPE_MAX_FOUNDATION_WIDTH, pack_z_gradient,
};
use crate::render::sprite_atlas::{ShpSpriteKey, building_art_palette_context};
use crate::render::tactical_draw_plan::{BlitPolicy, BuildingPieceKind, SpriteEncoding};
use crate::render::unit_atlas::{UnitSpriteKey, VxlLayer, canonical_turret_facing};
use crate::rules::house_colors::HouseColorIndex;
use crate::sim::animation;
use crate::ui::game_screen::GameScreen;
use smol_str::StrExt;

/// Frame offset between a turret heading bucket and the SHP turret frame an
/// SHP Unit draws for it: UnitClass SHP draw `0x0073CCF4` adds 4 to the
/// 32-step turret heading and masks it to the ring (`0x0073CCFE`).
const SHP_TURRET_FRAME_BIAS: u16 = 4;

/// The body-SHP frame a `Turret=yes` SHP Unit draws for one turret heading
/// (`0x0073CCB2..0x0073CD03`): `((step + 4) & 31)` past the block's first
/// frame ([`ShpUnitLayout::turret_start_frame`]), with the turret facing
/// (`+0x3A0`) rounded to 32 steps as the voxel turret does.
fn shp_turret_frame(start_frame: u16, heading: u16) -> u16 {
    let step = u16::from(canonical_turret_facing(heading)) >> 3;
    start_frame.saturating_add(
        (step + SHP_TURRET_FRAME_BIAS) % crate::rules::art_data::SHP_TURRET_FACING_FRAMES,
    )
}

/// Borrowed live inputs for the SHP body emitter. The application and offscreen
/// comparisons use the same admission, frame, light, depth and piece owners.
pub(crate) struct ShpInputs<'a> {
    pub motion: Option<&'a crate::app::presentation::unit_motion::UnitMotion>,
    pub diagnostics: Option<&'a crate::app::match_diagnostics::MatchDiagnosticsState>,
    pub runtime: &'a crate::sim::runtime::SimRuntime,
    pub frame: &'a crate::app::presentation::frame::PresentationFrame,
    pub atlas: Option<&'a crate::render::sprite_atlas::SpriteAtlas>,
    pub overlay_atlas: Option<&'a crate::render::overlay_atlas::OverlayAtlas>,
    pub unit_atlas: Option<&'a crate::render::unit_atlas::UnitAtlas>,
    /// Renders a building gun's depth-tested image; None draws the atlas's.
    pub depth_tested_images: Option<crate::render::unit_atlas::UnitImages<'a>>,
    pub camera: [f32; 2],
    pub render_size: [u32; 2],
    pub zoom: f32,
    /// Unzoomed world-surface camera/clip, from the shared tactical viewport.
    pub building_viewport: crate::app::presentation::target_lines::TacticalViewport,
    pub axis: DepthAxis,
    pub local_owner: Option<&'a str>,
    pub ignore_visibility: bool,
    pub lighting: &'a crate::map::lighting::CellLightGrid,
    pub house_colors: &'a crate::map::houses::HouseColorMap,
    /// The loaded BUILDNGZ frame's offset in its canvas.
    pub building_zshape: Option<(i32, i32)>,
}

/// `extra_light` is the class's
/// [`crate::app::presentation::lighting::body_extra_light`].
///
/// RESIDUAL: an aircraft type without a voxel draws no body in gamemd.
/// AircraftClass::Draw_It branches (`0x00414673`, `0x00414681`) past its
/// light block to `0x004149E5`, whose call `0x004DB250` is a bare `RET 8`;
/// VERA draws its SHP body here, lit as a voxel aircraft. Trigger: an
/// AircraftType whose art lacks `Voxel=yes`. Frequency: none in retail data;
/// the one such type, APACHE, has no art section, and VERA sends a type
/// without art to the voxel draw (`world_spawn.rs` `object_uses_voxel`).
/// Effect: the aircraft is visible. Downstream: presentation only.
fn shp_body_tint(
    grid: &crate::map::lighting::CellLightGrid,
    cell: (u16, u16),
    category: EntityCategory,
    extra_light: i32,
) -> [f32; 3] {
    match category {
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft => {
            grid.body_tint_at(cell, extra_light)
        }
        EntityCategory::Structure => grid.building_body_tint_at(cell),
    }
}

/// The production inputs; `local_owner` is the preferred local owner's name.
pub(crate) fn shp_inputs<'a>(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &'a GameScreen,
    match_state: PresentationMatch<'a>,
    frame: &'a crate::app::presentation::frame::PresentationFrame,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    process_assets: &'a ProcessAssets,
    settings: &RetailOptionsProfile,
    local_owner: Option<&'a str>,
) -> Option<ShpInputs<'a>> {
    let runtime = match_state.sim_runtime.presentation()?;
    let presentation = &match_state.match_presentation;
    let camera = [match_state.input.camera_x(), match_state.input.camera_y()];
    let building_viewport = crate::app::presentation::render::tactical_world_view(
        platform,
        renderer,
        screen,
        match_state,
        settings,
    );
    let unit_atlas = presentation.atlases().unit_atlas();
    Some(ShpInputs {
        motion: presentation
            .effects()
            .unit_motion()
            .sampling()
            .then_some(presentation.effects().unit_motion()),
        diagnostics: match_state
            .match_diagnostics
            .traces_actor_draws()
            .then_some(&match_state.match_diagnostics),
        runtime,
        frame,
        atlas: presentation.atlases().sprite_atlas(),
        overlay_atlas: presentation.atlases().overlay_atlas(),
        unit_atlas,
        depth_tested_images: unit_atlas
            .zip(process_assets.manager())
            .map(|(atlas, assets)| atlas.images(assets, rules)),
        camera,
        render_size: [
            renderer.render_width(screen),
            renderer.render_height(screen),
        ],
        zoom: match_state.input.zoom_level(),
        building_viewport,
        axis: depth_axis(&match_state.match_presentation),
        local_owner,
        ignore_visibility: match_state.sandbox_full_visibility(),
        lighting: presentation.effects().lighting().grid(),
        house_colors: presentation.effective_house_color_map(),
        building_zshape: presentation
            .atlases()
            .building_zshape()
            .map(|zshape| zshape.frame_offset),
    })
}

/// A mobile shape keeps its native facing bank and animation stage. Its
/// displayed world point supplies the body, row depth and shadows. On a pure climb, INFSHDW keeps its place on the floor.
struct ShpPlacement {
    sample: crate::app::presentation::unit_motion::UnitSample,
    screen: [f32; 2],
    coord: [i32; 3],
    height: i32,
    lift_px: i32,
    sort_lift_offset: f32,
    shadow_body_y: f32,
}

impl ShpPlacement {
    fn read(
        entity: &crate::app::presentation::frame::ObjectRecord,
        motion: &crate::app::presentation::unit_motion::UnitMotion,
        layer: crate::render::tactical_draw_plan::TacticalLayer,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
        high_terrain: crate::render::locomotor_visual::HighTerrainLift,
    ) -> Option<Self> {
        let band = super::helpers::layer_draw_band(
            crate::sim::world::display_layers::DisplayLayer::from_index(layer.0)?,
        )?;
        let committed = entity.hud.location;
        let (_, ground_y) =
            crate::util::lepton::absolute_leptons_to_screen(committed.x, committed.y, 0);
        let sample = motion.sample(
            entity,
            band,
            crate::app::presentation::unit_motion::AirPose {
                ground_y,
                ..Default::default()
            },
        )?;
        let screen = motion.pose(sample, entity.pose).screen;
        let ground = motion.air_pose(sample).ground_y;
        let current = [
            committed.x,
            committed.y,
            entity.place.world_z_leptons_off_map,
        ];
        let mut coord = motion.world_coord(sample, current);
        let mut height = entity.place.flight_height;
        if coord != current && entity.position.exact_z_leptons().is_some() {
            let point = crate::sim::components::DriveCoord {
                x: coord[0],
                y: coord[1],
                z: coord[2],
            };
            if height == 0 && band == super::helpers::EntityDrawBand::Ground {
                // A ground foot remains on the sampled ramp. Interpolating
                // Z across a ramp edge could otherwise invent a few leptons
                // of flight and replace its embedded SHP shadow with INFSHDW.
                if let Some(floor) = cells.and_then(|c| {
                    crate::sim::movement::ground_pose::query_surface_z(c, point, entity.on_bridge())
                        .ok()
                }) {
                    coord[2] = floor;
                }
            } else {
                height = crate::sim::movement::air_movement::object_height_in_query(
                    point,
                    entity.on_bridge(),
                    cells,
                );
            }
        }
        let lift_px = if entity.position.exact_z_leptons().is_some() {
            crate::util::native_x87::adjust_for_z_standard(coord[2])
        } else {
            crate::render::locomotor_visual::screen_lift_px(entity, high_terrain)
        };
        Some(Self {
            sample,
            screen,
            coord,
            height,
            lift_px,
            sort_lift_offset: (ground - ground_y) - (screen[1] - entity.pose.screen[1]),
            shadow_body_y: if entity.position.exact_z_leptons().is_some() {
                ground - lift_px as f32
            } else {
                screen[1]
            },
        })
    }
}

impl ShpInputs<'_> {
    /// Only submitted mobile shapes (or their visible shadows) can request an
    /// extra refresh. A carried unit is drawn inside its carrier's parent.
    fn record_shape<'a>(
        &self,
        entity: &crate::app::presentation::frame::ObjectRecord,
        placement: Option<&ShpPlacement>,
        point: [f32; 2],
        facing: u16,
        frame: u16,
        body: Option<&SpriteInstance>,
        pieces: impl Iterator<Item = &'a ObjectPieceInstance>,
    ) {
        if placement.is_none() && self.diagnostics.is_none() {
            return;
        }
        let view = self.building_viewport;
        let on_screen = |s: &SpriteInstance| {
            in_view(
                s.position[0],
                s.position[1],
                s.size[0],
                s.size[1],
                (view.camera[0] + view.clip[0]) as f32,
                (view.camera[1] + view.clip[1]) as f32,
                view.clip[2] as f32,
                view.clip[3] as f32,
                0.0,
            )
        };
        let body_visible = body.is_some_and(on_screen);
        let mut pieces = pieces;
        if let (Some(motion), Some(placement)) = (self.motion, placement)
            && (body_visible || pieces.any(|p| on_screen(&p.instance)))
        {
            motion.drawn(entity.stable_id(), placement.sample);
        }
        if let Some(diagnostics) = self.diagnostics.filter(|_| body_visible) {
            let native = [
                entity.pose.screen[0],
                entity.pose.screen[1] - entity.pose.visual_lift,
            ];
            diagnostics.record_actor_draw(
                entity.stable_id(),
                self.frame.traced.as_ref(),
                self.runtime.simulation.session().binary_frame(),
                point,
                native,
                facing,
                Some(frame),
            );
        }
    }
}

/// Where [`shp_visitor`] puts an object's pieces.
pub(crate) enum ShpDraw<'a> {
    /// A Display member, planned under its own parent.
    Member(&'a mut PlannedObjects),
    /// The Unit a Carryall carries, which `AircraftClass::Draw_It` draws
    /// before the Carryall's own shadow and body (`0x0041461D..0x00414653`)
    /// at the Carryall's body point `carrier`: its pieces join the Carryall's
    /// ([`super::units::unit_visitor`]). It is lit at `light_at`, where a
    /// smoothed Carryall is drawn (`None`: at its own points).
    Carried {
        carrier: [f32; 2],
        light_at: Option<crate::sim::components::DriveCoord>,
        pieces: &'a mut Vec<ObjectPieceInstance>,
    },
}

/// A [`shp_visitor`], as the unit visitor calls it for an SHP cargo.
pub(crate) type ShpVisit<'v> = dyn FnMut(
        &mut crate::app::renderer_state::UnitFrameCaches,
        ShpDraw<'_>,
        &crate::app::presentation::frame::ObjectRecord,
    ) + 'v;

/// Whether this SHP body is drawing the Techno's disguise image rather than
/// its ordinary type. Phobos marks the disguise context at `0x7060D6`; the
/// later water-image, UnloadingClass and similar replacements do not enter
/// it. Only SHP Unit and Aircraft use that context.
fn shp_body_draws_disguise(
    category: EntityCategory,
    disguise: Option<&crate::sim::cloak_disguise::DisguiseRuntime>,
    drawn_type: &str,
    interner: &crate::sim::intern::StringInterner,
) -> bool {
    if !matches!(category, EntityCategory::Unit | EntityCategory::Aircraft) {
        return false;
    }
    disguise
        .and_then(|state| state.type_id())
        .is_some_and(|id| interner.resolve(id).eq_ignore_ascii_case(drawn_type))
}

/// Tests' driver: [`shp_visitor`] over every object in encounter order.
#[cfg(test)]
pub(crate) fn build_shp_instances_from_inputs(
    input: &ShpInputs<'_>,
    ground_objects: &mut PlannedObjects,
    ground_order: &NativeDisplayOrder,
) {
    let mut caches = crate::app::renderer_state::UnitFrameCaches::default();
    let mut visit = shp_visitor(input, ground_order);
    for (entity, _) in super::helpers::drawn_display_entities(input.frame) {
        visit(&mut caches, ShpDraw::Member(ground_objects), entity);
    }
}

/// Build the SpriteInstances of one Display member that draws a body, if it
/// is an SHP entity (building or infantry). The caller visits the members in
/// Display order, so a building gun's voxel render meets the buffers the
/// render before it left.
///
/// Ground bodies, building bibs, and building turret VXLs are emitted as
/// one parent-owned group so the native global order cannot split their display
/// call at an atlas boundary.
/// Air and Top bodies retain the same parent ownership in their own Display layers.
/// Building bodies write their own per-pixel Z in the Ground pass, which is
/// what the post-shroud selection-bracket redraw tests against; no separate
/// depth stamp exists any more.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn shp_visitor<'a>(
    input: &'a ShpInputs<'a>,
    ground_order: &'a NativeDisplayOrder,
) -> impl FnMut(
    &mut crate::app::renderer_state::UnitFrameCaches,
    ShpDraw<'_>,
    &crate::app::presentation::frame::ObjectRecord,
) + 'a {
    shp_visitor_with_smooth(input, ground_order, false)
}

pub(crate) fn shp_visitor_with_smooth<'a>(
    input: &'a ShpInputs<'a>,
    ground_order: &'a NativeDisplayOrder,
    smooth_lighting: bool,
) -> impl FnMut(
    &mut crate::app::renderer_state::UnitFrameCaches,
    ShpDraw<'_>,
    &crate::app::presentation::frame::ObjectRecord,
) + 'a {
    let runtime = input.runtime;
    let sim = &runtime.simulation;
    let rules = Some(&runtime.resources.rules);
    let atlas = input.atlas;
    // Where the frame placed its buildings on high terrain: every lift and
    // sort row below places them the same way.
    let high_terrain = input.frame.high_terrain_lift();
    let z = input.zoom;
    let (cam_x, cam_y, sw, sh) = (
        input.camera[0],
        input.camera[1],
        input.render_size[0] as f32 / z,
        input.render_size[1] as f32 / z,
    );
    let local_owner = input.local_owner;
    let local_owner_id = local_owner.and_then(|o| sim.interner().get(o));
    let ignore_visibility = input.ignore_visibility;
    let art_reg = rules.map(|rules| rules.art());

    // Drawing borrows live map fields but uses its own small Dummy identity,
    // so native-style misses cannot mutate lockstep simulation state.
    let terrain = sim.resolved_terrain();
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    // A building type's bounds, asked by name once per draw: every building
    // on the map reads them for its cull.
    // A house's colour, asked by name once per draw and not per object.
    let mut owner_colours: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        HouseColorIndex,
    > = Default::default();
    let mut type_bounds_seen: crate::util::lookup_hash::LookupMap<
        crate::sim::intern::InternedId,
        Option<[i32; 4]>,
    > = Default::default();
    // One object's pieces, built here before the object is planned; reused
    // for every object of the draw. The copy into the plan stays: the pieces
    // are pushed between the body, bib, door and turret decisions, which
    // finish before the parent is planned, and draining a few pieces into
    // the plan allocates nothing once these have grown.
    let mut pieces = Vec::new();
    let mut building_pieces = Vec::new();
    move |caches: &mut crate::app::renderer_state::UnitFrameCaches,
          mut draw: ShpDraw<'_>,
          entity: &crate::app::presentation::frame::ObjectRecord| {
        let stable_id = entity.stable_id();
        let (carrier, carried_light_at) = match &draw {
            ShpDraw::Carried {
                carrier, light_at, ..
            } => (Some(*carrier), *light_at),
            ShpDraw::Member(_) => (None, None),
        };
        // Only a Unit is lifted (`Simulation::carryall_tote_target`).
        if carrier.is_some() && !entity.category().is_unit() {
            return;
        }
        // `0x00487950` on the local player's map: a sandbox view, or a viewer
        // with no house, sees no shroud.
        let shrouded = |cell: (u16, u16)| {
            !ignore_visibility
                && local_owner_id
                    .zip(cells.as_ref())
                    .is_some_and(|(viewer, cells)| {
                        crate::sim::vision::cell_is_shrouded(sim.fog(), cells, viewer, cell)
                    })
        };
        let mobile_shape = carrier.is_none()
            && !entity.is_voxel()
            && matches!(
                entity.category(),
                EntityCategory::Infantry | EntityCategory::Unit
            );
        // Buildings are the one class gamemd draws off its own render-coordinate
        // virtual rather than the plain object coordinate; everything below this
        // point — body, bib, anims, turret, and the row they sort on — wants that
        // lifted anchor. See `locomotor_visual::BUILDING_ART_LIFT_PX`. The screen
        // bounds use this same anchor, before any turret pitch cache is touched.
        // The screen cull reads only the position: most objects stop here.
        let (sx, sy) = if let Some(carrier) = carrier {
            let [x, y] = super::units::carried_body_point(carrier, entity);
            (x, y)
        } else {
            let [x, y] = entity.pose.screen;
            if entity.category().is_structure() {
                crate::render::locomotor_visual::building_art_anchor(x, y)
            } else {
                // Infantry DrawIt519524/51958A uses the signed Foot+6B4 lift.
                (x, y - f32::from(entity.ion_blast_lift_pixels()))
            }
        };
        let type_bounds = (entity.category().is_structure())
            .then(|| {
                *type_bounds_seen
                    .entry(entity.type_ref())
                    .or_insert_with(|| {
                        atlas.and_then(|atlas| {
                            atlas.building_type_bounds(sim.interner().resolve(entity.type_ref()))
                        })
                    })
            })
            .flatten();
        // A carried cargo is drawn where its Carryall is, not culled by its own
        // point.
        let visible = if carrier.is_some() {
            true
        } else if let Some([left, top, width, height]) = type_bounds {
            // Building455C20 translates Type465570 by its render point.
            // DrawIfVisible43CF49..43CF78 tests four strict edges, without
            // a positive-area guard: a known empty point can be admitted.
            let view = input.building_viewport;
            let [clip_x, clip_y, clip_width, clip_height] = view.clip.map(|v| v as f32);
            let left = sx - view.camera[0] as f32 + left as f32;
            let top = sy - view.camera[1] as f32 + top as f32;
            clip_x < left + width as f32
                && clip_y < top + height as f32
                && clip_x + clip_width > left
                && clip_y + clip_height > top
        } else {
            // Non-Buildings and an atlas that has not prepared this type keep
            // their existing broad gate; missing metadata is not an empty box.
            in_view(sx, sy, 200.0, 200.0, cam_x, cam_y, sw, sh, 200.0)
        };
        if !visible
            && !(mobile_shape
                && input
                    .motion
                    .and_then(|m| m.painted_anchor(stable_id))
                    .is_some_and(|[x, y]| in_view(x, y, 200.0, 200.0, cam_x, cam_y, sw, sh, 200.0)))
        {
            return;
        }
        // Common visibility, passenger, limbo, and DrawState admission is shared below.
        let owner_str = sim.interner().resolve(entity.owner());
        let mut observer = entity.seen.observer;
        // Infantry's draw (0x00518DDF) and the shared remap (0x00705DAB) both
        // ask vt+0x440 (0x0070EE30) before taking the disguise.
        let active_disguise = entity.details().disguise.as_ref().filter(|disguise| {
            disguise.is_disguised()
                && DrawState::draws_disguise(entity, sim.session().binary_frame(), observer)
        });
        let type_name = if entity.category().is_unit() {
            // Phobos `UnitClass_Draw_It_KeepUnitVisible` (hook 0x73CF46):
            // `DeployingAnim.KeepUnitVisible=yes` keeps the body drawn while
            // the deployment animation plays; a deploying unit without an
            // animation is always visible.
            let keep_visible = rules.is_some_and(|rules| {
                rules.phobos()
                    && sim
                        .interner()
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.deploying_anim_keep_unit_visible)
            });
            if entity.unit_deploying() && !keep_visible && entity.has_deploy_anim() {
                return;
            }
            super::units::drawn_model_id(
                entity,
                sim.interner(),
                rules,
                sim.session().binary_frame(),
                observer,
            )
        } else {
            std::borrow::Cow::Borrowed(
                active_disguise
                    .and_then(|state| state.type_id())
                    .map(|id| sim.interner().resolve(id))
                    // VERA: a module's `ImageOverride` image.
                    .unwrap_or_else(|| {
                        sim.interner()
                            .resolve(entity.module_image().unwrap_or(entity.type_ref()))
                    }),
            )
        };
        if super::helpers::drawn_type_uses_voxel(entity, type_name.as_ref(), sim.interner(), rules)
        {
            return;
        }
        // Ares `UnitClass_DrawSHP_WaterType` (hook `0x0073C5FC`, Ares.dll
        // `0x10048190`, resuming at `0x0073C602`): on a water cell the water
        // type's image replaces GetImage, after DrawIt's SHP/VXL dispatch and
        // over a disguise. A null image skips the draw (`0x0073CE00`); the
        // atlas miss below does the same.
        let water_type = if entity.category().is_unit() {
            super::units::water_image_type(entity, sim.interner(), rules, cells.as_ref())
        } else {
            None
        };
        let type_name = if entity.category().is_unit() {
            let condition = super::units::condition_image_type(
                entity,
                sim.interner(),
                rules,
                cells.as_ref(),
                sim.session().binary_frame(),
            );
            // Phobos SHP hook keeps the previous image when the custom
            // type has no loaded SHP (`GetImage() == null`).
            let condition = loaded_condition_shp_type(condition, atlas);
            condition
                .or(water_type)
                .map_or(type_name, std::borrow::Cow::Borrowed)
        } else {
            type_name
        };
        let type_str = type_name.as_ref();
        // `TechnoClass_DrawShape_DisguiseTint_SetContext` (`0x7060D6`) marks
        // only the SHP Unit/Aircraft disguise context; a later water image,
        // UnloadingClass or other replacement is not that disguise body.
        let draws_disguise =
            shp_body_draws_disguise(entity.category(), active_disguise, type_str, sim.interner());
        let disable_tint = draws_disguise && rules.is_some_and(|rules| rules.phobos());
        // `InfantryClass_Draw_Droppod` (`0x519140..0x519176`, Phobos hook
        // `0x519168`): while a DropPod locomotor carries the Foot, the body is
        // the pod SHP at frame 0, or `POD` when `DropPod.AirImage=` is unset.
        // An explicit clearing token draws no body.
        let drop_pod_layer = super::helpers::drop_pod_air_image(entity, rules, sim.interner());
        let pod_image = match drop_pod_layer {
            Some(Some(image)) => Some(image),
            Some(None) => return,
            None => None,
        };
        let pod_draw = drop_pod_layer.is_some();
        // The drawn type's rules record, found once for everything below.
        let object_type = super::units::drawn_model_object(entity, type_str, sim.interner(), rules);
        // One fresh read for this read-only entity draw, reused for the
        // infantry direction and building gun. Never retain it across draws.
        let render_pose = entity.pose;
        observer.drawn_voxel = Some(false);
        let remap_owner = active_disguise
            .and_then(|state| state.house())
            .map(|id| sim.interner().resolve(id))
            .unwrap_or(owner_str);
        // Wall buildings render as overlays (auto-tiled connectivity frames).
        // Their fixed-cell overlay pass owns the connected wall frame.
        // Skip them here to avoid drawing frame0 (an isolated pillar).
        if entity.category().is_structure() && object_type.is_some_and(|o| o.wall) {
            return;
        }
        let pos = &entity.position;
        let remap_owner_id = active_disguise
            .and_then(|state| state.house())
            .unwrap_or(entity.owner());
        let hc: HouseColorIndex = *owner_colours.entry(remap_owner_id).or_insert_with(|| {
            input
                .house_colors
                .get(remap_owner)
                .copied()
                .unwrap_or(crate::rules::house_colors::NO_REMAP)
        });
        let remap_row = super::units::house_color_to_remap_row(hc);
        let admission = match carrier {
            Some(_) => super::units::carried_admission(
                entity,
                sim.session().binary_frame(),
                remap_row,
                observer,
            ),
            None => tactical_entity_admission(
                super::helpers::TacticalEntityPurpose::Drawing,
                entity,
                local_owner_id,
                sim.fog(),
                ignore_visibility || sim.viewer_is_defeated(local_owner_id),
                sim.session().binary_frame(),
                remap_row,
                observer,
            ),
        };
        let Some(draw_decision) = admission else {
            return;
        };
        // A carried cargo is no Display member: it takes the policy its parent
        // would ([`NativeDisplayOrder::object_draw`]).
        let parent = match carrier {
            Some(_) => None,
            None => match ground_order.object_draw(stable_id, SpriteEncoding::Plain) {
                Some(parent) => Some(parent),
                None => return,
            },
        };
        let committed_screen = [sx, sy];
        let placement = mobile_shape
            .then(|| {
                let motion = input.motion?;
                let cell = (pos.rx(), pos.ry());
                let hidden = if cells.is_some() {
                    shrouded(cell)
                } else {
                    // A headless or synthetic world can have reveal state without a map.
                    !ignore_visibility
                        && local_owner_id.is_some_and(|viewer| {
                            !sim.fog().is_cell_revealed(viewer, cell.0, cell.1)
                        })
                };
                if hidden {
                    return None;
                }
                ShpPlacement::read(entity, motion, parent?.layer, cells.as_ref(), high_terrain)
            })
            .flatten();
        let [sx, sy] = placement.as_ref().map_or(committed_screen, |p| p.screen);
        let interp_z = pos.z();
        // The lift `screen_position` drew this body with. A building's draw
        // cancels exactly that for its sort row and per-pixel Z seed
        // (`NormalZAdjust - AdjustForZ(Z)`), so its body, bib, anims and
        // turret sort and clip against the height they are drawn at.
        let lift_px = crate::render::locomotor_visual::screen_lift_px(entity, high_terrain);
        let draw_state = draw_decision.state;
        if entity.category().is_unit()
            && rules.is_some_and(|rules| {
                rules
                    .terrain_object_type_case_insensitive(type_str)
                    .is_some()
            })
        {
            // RESIDUAL: a carried Unit drawn as a TerrainType image draws
            // nothing; DrawIt would draw it at the carried point. Trigger: a
            // mod Carryall lifting a Unit whose `Image=` names a TerrainType;
            // none in retail. Effect: the cargo is not drawn while carried.
            let ShpDraw::Member(ground_objects) = draw else {
                return;
            };
            if let Some((frame, _)) = resolve_object_shp_frame_with_facing(
                Some(runtime),
                rules,
                sim.interner().resolve(entity.type_ref()),
                entity,
                render_pose.body,
                cells.as_ref(),
                sim.session().binary_frame(),
                input.atlas,
            ) {
                emit_unit_terrain_body(
                    input,
                    entity,
                    type_str,
                    frame,
                    [sx, sy],
                    placement.as_ref(),
                    draw_decision,
                    cells.as_ref(),
                    ground_order,
                    ground_objects,
                    smooth_lighting,
                );
            }
            return;
        }
        let Some(atlas) = atlas else { return };
        // Determine if this building is in its make/build-up or build-down animation.
        // Only BState 0 runs the construction animation; a pack-up shows
        // the completed body until Sell's stage 1 starts it again
        // (`Begin_Mode(0)`).
        let is_building_up: bool = entity.category().is_structure()
            && !entity.building_down()
            && entity.in_construction_bstate();
        let is_building_down: bool = entity.category().is_structure()
            && entity.building_down()
            && entity.in_construction_bstate();
        // The image DrawBody draws. A building not yet opened outside BState
        // 0 (a human player's placement, idle for a frame before its
        // Construction mission begins) draws its Buildup at the completed
        // body's frame; a null Buildup draws neither body nor bib.
        let structure_art = entity.structure_art();
        let image = structure_art.map(|art| {
            art.image[usize::from(rules.is_none_or(|rules| rules.has_buildup(type_str)))]
        });
        let null_image = image == Some(crate::sim::building_art::BuildingImage::Null);
        let draws_buildup =
            image.is_some_and(|image| image != crate::sim::building_art::BuildingImage::Body);
        let unopened_buildup = draws_buildup && !is_building_up && !is_building_down;
        // A building's ART section, found once for the gate, door, light, Z
        // and turret below; every reader is a building's, so infantry skip
        // the search. A building with no rules record reads its own section
        // for light and Z (`structure_entry`), as with no `Image=`.
        let is_structure = entity.category().is_structure();
        let art_entry = object_type.filter(|_| is_structure).and_then(|object| {
            art_reg.and_then(|registry| registry.resolve_metadata_entry(type_str, &object.image))
        });
        let structure_entry = match object_type {
            _ if !is_structure => None,
            Some(_) => art_entry,
            None => {
                art_reg.and_then(|registry| registry.resolve_metadata_entry(type_str, type_str))
            }
        };
        // In BState 0 DrawBody draws the Buildup at GetCurrentFrame
        // (`0x0043EF90`, the capture's `building_art::current_body_frame`):
        // its LaserFence and FirestormWall tests (Ares: `Firestorm.Wall` and
        // `IsTrench`, hook `0x43EFB3`), then the construction stage with the
        // gate and sale reflections.
        let make_frame = || {
            // A name this short stays inline: the per-frame key allocates nothing.
            let make_key = smol_str::format_smolstr!("{type_str}_MAKE");
            let total_make_frames: u16 = atlas
                .make_frame_counts
                .get(make_key.as_str())
                .copied()
                .unwrap_or(0);
            if total_make_frames == 0 {
                return (0, None);
            }
            let stage = structure_art.map_or(0, |art| art.current_body_frame);
            let frame = stage.clamp(0, i32::from(total_make_frames) - 1) as u16;
            (frame, Some(make_key))
        };
        // A completed building's GetCurrentFrame43EF90. It shares receiver
        // health comparisons: Idle's damaged frame is base+1, including the
        // first frame after Construction; it is not always body frame0. The
        // body and the bib (DrawBody 0x0043D8D4) both draw it.
        let current_frame = match (entity.category(), rules, object_type) {
            (EntityCategory::Structure, Some(_), Some(_))
                if !is_building_up && !is_building_down =>
            {
                structure_art.map(|art| art.current_body_frame)
            }
            _ => None,
        };
        // DrawBody's gate branch (`0x0043D546..0x0043D68F`) replaces
        // GetCurrentFrame while the gate opens, stands open or closes.
        let gate_open_frame = match (rules, object_type, current_frame) {
            (Some(_), Some(object), Some(_)) if object.gate => {
                structure_art.and_then(|art| art.gate_open_body_frame)
            }
            _ => None,
        };
        let mut body_facing = render_pose.body;
        let in_bstate_zero = is_building_up || is_building_down;
        let (shp_frame, make_type_id): (u16, Option<smol_str::SmolStr>) = if in_bstate_zero {
            make_frame()
        } else {
            match entity.category() {
                EntityCategory::Structure => {
                    let frame = if let Some(current) = current_frame {
                        u16::try_from(gate_open_frame.unwrap_or(current)).unwrap_or(0)
                    } else {
                        0
                    };
                    (
                        frame,
                        unopened_buildup.then(|| smol_str::format_smolstr!("{type_str}_MAKE")),
                    )
                }
                _ => {
                    let Some((frame, facing)) = resolve_object_shp_frame_with_facing(
                        Some(runtime),
                        rules,
                        type_str,
                        entity,
                        render_pose.body,
                        cells.as_ref(),
                        sim.session().binary_frame(),
                        Some(atlas),
                    ) else {
                        return;
                    };
                    body_facing = facing;
                    (frame, None)
                }
            }
        };
        // The browser build's picture budget: a build-up draws each of its
        // frames once, so one read only when drawn would miss every frame.
        // Its frames still to come are asked for now, and the next hook
        // reads them with one read of the file
        // (`render/sprite_atlas_budget.rs`). Those already on a page, or
        // already asked for, cost a map lookup each.
        #[cfg(picture_budget)]
        if is_building_up && let Some(make) = &make_type_id {
            let total = atlas
                .make_frame_counts
                .get(make.as_str())
                .copied()
                .unwrap_or(0);
            for frame in shp_frame..total {
                atlas.want(&ShpSpriteKey {
                    palette_context: crate::render::sprite_atlas::ShpPaletteContext::Legacy,
                    type_id: make.clone(),
                    facing: 0,
                    frame,
                    house_color: hc,
                });
            }
            // And the finished building's own art, which draws the frame
            // the build-up ends: kept on its pages, or read, before then.
            atlas.warm_type(type_str);
        }
        // Mission Unload's war-factory art ([`factory_unload_art`]).
        let unload_art = (entity.category().is_structure() && !is_building_up && !is_building_down)
            .then(|| rules.zip(art_entry))
            .flatten()
            .and_then(|(rules, art)| factory_unload_art(sim, rules, entity, art, type_str));
        // A loaded `DeployingAnim=` replaces the body image and its
        // NormalZAdjust; its frame is GetCurrentFrame, at most half the
        // image's frame count (`0x0043D7A7..0x0043D7F0`).
        let door_body = unload_art.as_ref().and_then(|art| {
            let (name, z_adjust) = art.body?;
            let count = atlas.object_shp_frame_count(name)?;
            Some((
                name.to_ascii_uppercase_smolstr(),
                count / 2,
                z_adjust,
                art.palette,
            ))
        });
        // Firestorm 2.0 `InfantryClass::Get_Image_Data` 0x004D9030: a man
        // doing Struggle draws `[AudioVisual] WebbedInfantry=`'s image, at
        // his own Struggle frame (docs/en/ts-webs.md). The atlas plans it for
        // each type with a Struggle record.
        let webbed_image = entity
            .infantry_sprite_pose()
            .filter(|&(doing, _)| doing == crate::rules::infantry_sequence::DO_STRUGGLE)
            .and(rules)
            .and_then(|rules| rules.general.webbed_infantry.as_deref())
            .map(|name| name.to_ascii_uppercase_smolstr());
        let key: ShpSpriteKey = if let Some(image) = pod_image {
            drop_pod_air_image_key(image, hc)
        } else {
            match &door_body {
                Some((name, half, _, palette)) => ShpSpriteKey {
                    palette_context: *palette,
                    type_id: name.clone(),
                    facing: 0,
                    // A door a module holds open shows its last opening frame.
                    frame: if entity.structure_art().and_then(|art| art.module_door) == Some(true) {
                        half.saturating_sub(1)
                    } else {
                        shp_frame.min(*half)
                    },
                    house_color: hc,
                },
                None => ShpSpriteKey {
                    palette_context: crate::render::sprite_atlas::ShpPaletteContext::Legacy,
                    type_id: webbed_image
                        .unwrap_or_else(|| make_type_id.as_deref().unwrap_or(type_str).into()),
                    facing: 0,
                    frame: shp_frame,
                    house_color: hc,
                },
            }
        };
        // Fallback: a CanBeOccupied building requesting frame 1/2/3 may miss the
        // atlas if its SHP has fewer than 4 frames. Retry with frame 0 so the
        // building still draws (Approach A in the design doc). Non-garrisonable
        // misses keep their existing skip path.
        let (body_key, entry) = match atlas.get(&key) {
            _ if null_image => (key.clone(), None),
            Some(e) => (key.clone(), Some(e)),
            None if shp_frame != 0
                && entity.category().is_structure()
                && object_type.is_some_and(|o| o.can_be_occupied) =>
            {
                let fallback_key = ShpSpriteKey {
                    palette_context: crate::render::sprite_atlas::ShpPaletteContext::Legacy,
                    type_id: make_type_id.as_deref().unwrap_or(type_str).into(),
                    facing: 0,
                    frame: 0,
                    house_color: hc,
                };
                match atlas.get(&fallback_key) {
                    Some(e) => (fallback_key, Some(e)),
                    None => return,
                }
            }
            // An empty (0x0) body frame has no atlas entry: `NAMISL`'s six
            // frames are all empty and its SuperAnims are the silo. The body
            // draw paints nothing and the building's bib, anims and turret
            // still draw after it.
            None if entity.category().is_structure() => (key.clone(), None),
            None => return,
        };

        let base_depth: f32 = match entity.category() {
            EntityCategory::Structure => {
                // `sy` already carries the render-coordinate lift, so it *is* the
                // NW footprint cell's tile row — the row gamemd's YSort (X + Y
                // off the render coords) reduces to. A building therefore sorts
                // on its own cell rather than one iso row north of it.
                let axis = input.axis;
                compute_sprite_depth_params_lifted(axis.origin_y, axis.world_height, sy, lift_px)
            }
            _ => {
                // The drawn row carries this body's height lift; the sort key
                // must not. A hovering Rocketeer or a descending paradrop key
                // off the cell it is over, exactly like a GI standing there.
                // Only a Structure reaches here without a body entry.
                let canvas = entry.map_or([0.0; 4], |entry| entry.canvas_rect);
                let depth_y: f32 = sy + canvas[1] + canvas[3];
                compute_sprite_depth_params(
                    input.axis.origin_y,
                    input.axis.world_height,
                    ground_sort_row(entity, depth_y, high_terrain)
                        + placement.as_ref().map_or(0.0, |p| p.sort_lift_offset),
                    interp_z,
                )
            }
        };
        let depth: f32 = base_depth;
        // A smoothed shape reads its light where it is drawn
        // (`lighting::body_extra_light_at`), a carried one where its smoothed
        // Carryall is: it has the Carryall's Location (AircraftClass::AI,
        // SetLocation vt+0x1B4 at `0x004151AA`).
        let drawn = placement
            .as_ref()
            .map(|placement| {
                let [x, y, z] = placement.coord;
                crate::sim::components::DriveCoord { x, y, z }
            })
            .or(carried_light_at);
        let extra_light = crate::app::presentation::lighting::body_extra_light_at(
            entity,
            drawn,
            &runtime.resources.rules,
            sim,
            cells.as_ref(),
        );
        // Stock Infantry5192C9 retains Object5F69C0 -> Foot4DBDF0's navigation
        // Cell for both top-light arms51940A/51943F. A destination alone
        // does not change it: the active locomotor's head/null-current
        // projection (or Tube exit) owns this read. A Phobos Jumpjet
        // Infantry takes GetLevelIntensity's physical GetMapCoords Cell
        // instead. Physical position still owns shroud, depth and the
        // extra's side/ground/height queries; on a smoothed frame depth and
        // those queries read the drawn point.
        let light_cell = match (entity.category(), entity.radar.navigation_cell_words) {
            (EntityCategory::Infantry, Some((x, y)))
                if !crate::app::presentation::lighting::phobos_jumpjet_level_light(
                    entity,
                    &runtime.resources.rules,
                ) =>
            {
                (x as u16, y as u16)
            }
            _ => crate::app::presentation::lighting::body_light_cell((pos.rx(), pos.ry()), drawn),
        };
        let tint = shp_body_tint(input.lighting, light_cell, entity.category(), extra_light);
        // Asked only where it is used: a building's body takes its own
        // light below, so only a voxel turret reads this one.
        let non_additive_effect = crate::app::presentation::lighting::has_non_additive_effect_light(
            entity,
            sim,
            rules,
            disable_tint,
            false,
        );
        let smooth_lift = (smooth_lighting && !non_additive_effect).then(|| {
            if carrier.is_some() {
                let z_leptons = carried_light_at.map_or(entity.hud.location.z, |c| c.z);
                let drop = if entity.on_carryall {
                    super::units::CARRIED_DROP_PIXELS as i32
                } else {
                    0
                };
                crate::util::native_x87::adjust_for_z_standard(z_leptons)
                    + i32::from(entity.ion_blast_lift_pixels())
                    - drop
            } else if entity.category().is_structure() {
                lift_px
            } else {
                placement
                    .as_ref()
                    .map_or(lift_px + i32::from(entity.ion_blast_lift_pixels()), |p| {
                        p.lift_px
                    })
            }
        });
        let selected_palette_light = || {
            crate::app::presentation::lighting::body_palette_light_with_smooth(
                input.lighting,
                light_cell,
                extra_light,
                smooth_lift,
            )
        };
        let palette_light = if entity.category().is_structure() {
            let crate::sim::components::DriveCoord { x, y, .. } = entity.hud.center();
            let coords_cell = (
                crate::util::lepton::lepton_to_cell(x) as u16,
                crate::util::lepton::lepton_to_cell(y) as u16,
            );
            crate::app::presentation::lighting::building_palette_light_with_smooth(
                input.lighting,
                (pos.rx(), pos.ry()),
                coords_cell,
                structure_entry,
                gate_open_frame.is_some(),
                smooth_lift,
            )
        } else {
            selected_palette_light()
        };
        // The shared DrawSHP curtain intensity and the class caller's colour
        // word have separate owners. Infantry tests the Location cell;
        // Building's body/bib/buildup test the object's centre cell.
        let (body_tint, palette_light) = if disable_tint {
            // `TechnoClass_DrawShape_GetTintIntensity` (`0x70632E`) skips the
            // curtain and airstrike stages, and the colour hook (`0x706389`)
            // clears the class and custom word for this body.
            crate::app::presentation::lighting::techno_effect_light_without_tint(
                entity,
                tint,
                palette_light,
                sim,
            )
        } else {
            crate::app::presentation::lighting::techno_effect_light(
                entity,
                tint,
                palette_light,
                sim,
                rules,
                crate::app::presentation::lighting::TechnoDraw::Shape,
            )
        };
        let mut colour_word = if disable_tint {
            0
        } else {
            match rules {
                Some(rules) => {
                    crate::app::presentation::lighting::shp_colour_word(entity, sim, rules, || {
                        let cell = if entity.category().is_structure() {
                            let crate::sim::components::DriveCoord { x, y, .. } =
                                entity.hud.center();
                            ((x / 256) as u16, (y / 256) as u16)
                        } else {
                            (pos.rx(), pos.ry())
                        };
                        shrouded(cell)
                    })
                }
                _ => 0,
            }
        };
        let palette_light = if disable_tint {
            palette_light
        } else if let Some(rules) = rules {
            if let Some(word) = crate::app::presentation::lighting::paintball_colour_word(
                entity,
                sim,
                rules,
                Some(input.house_colors),
            ) {
                colour_word = word;
            }
            crate::app::presentation::lighting::apply_paintball_light(
                entity,
                sim,
                rules,
                Some(input.house_colors),
                palette_light,
            )
        } else {
            palette_light
        };
        // Direct SHP and infantry keep native Ground parent order. Infantry
        // does not use the Unit composite bridge split at 0x73B140.
        // Native per-pixel Z. Buildings (`BuildingClass_DrawBody`, flags
        // 0x6E00) seed from `NormalZAdjust - AdjustForZ(Z)`
        // minus DrawSHP's 2, write Z, and subtract the BUILDNGZ z-shape placed
        // by `ZShapePointMove` and the foundation (dropped for foundations 8
        // wide or more). Raw frames only clip to the shape. Extended BUILDNGZ
        // uses a constant seed;
        // ordinary sprites walk gradient 2. Infantry (`InfantryClass Draw_It`, flags 0x2E00) walks
        // entry 2 from `Get_Z_Adjust - 2`, whose base term also cancels the
        // lift, and never writes.
        let (z_adjust, z_gradient, zshape_origin) = if entity.category().is_structure() {
            let normal_z_adjust: i32 = match &door_body {
                Some((_, _, z_adjust, _)) => *z_adjust,
                None => structure_entry.map_or(0, |a| a.normal_z_adjust),
            };
            let point_move = building_zshape_point_move(
                entity,
                structure_entry,
                rules.is_some_and(|rules| rules.phobos()),
            );
            let foundation: (u16, u16) = object_type
                .map(|o| o.foundation.dimensions())
                .unwrap_or((1, 1));
            // The gate branch's DrawSHP (`0x0043D683`) passes a null z-shape
            // (a12, pushed at `0x0043D633`); the ordinary body passes
            // BUILDNGZ (`0x0043D806`).
            let zshape = input.building_zshape.is_some()
                && foundation.0 <= ZSHAPE_MAX_FOUNDATION_WIDTH
                && gate_open_frame.is_none();
            let origin = native_z::zshape_origin(
                native_z::ZSHAPE_ANCHOR,
                (sx.round() as i32, sy.round() as i32),
                foundation,
                point_move,
                input.building_zshape.unwrap_or_default(),
            );
            (
                lifted_z_adjust(lift_px, normal_z_adjust + SHP_DRAW_Z_ADJUST_PX),
                native_z::pack_building_z_gradient(
                    zshape,
                    entry.is_some_and(|entry| entry.extended),
                ),
                [origin.0 as f32, origin.1 as f32],
            )
        } else {
            // Unit no-turret SHP branch 0x73CE0D..0x73CE7F, active for SQD:
            // one complete draw with a7=-16, a8=0. Infantry is excluded by
            // the adapter. This is distinct from VXL's two-region composite.
            let world = super::foot_depth::DepthWorld {
                runtime: Some(runtime),
                frame: Some(input.frame),
            };
            let bridge_fudge = super::foot_depth::shp_unit_bridge_fudge(
                world,
                entity,
                placement.as_ref().map(|p| p.coord),
            );
            (
                super::foot_depth::shp_z_adjust(world, entity, placement.as_ref().map(|p| p.coord))
                    - if bridge_fudge { 16.0 } else { 0.0 },
                pack_z_gradient(
                    if bridge_fudge {
                        ZGradient::Flat
                    } else {
                        ZGradient::Vertical
                    },
                    false,
                ),
                [0.0, 0.0],
            )
        };
        let parent_policy = parent.map_or(BlitPolicy::z_read(SpriteEncoding::Plain), |parent| {
            parent.policy
        });
        // Building DrawBody's pieces use 0x6E00 (Z read/write), whose raw
        // leaf drops the word. Infantry518F90 uses 0x2E00 (Z read only),
        // whose raw and RLE leaves both OR it. The retained mobile parent
        // already owns that policy; use the same parent below for emission.
        let body_policy = if entity.category().is_structure() {
            BlitPolicy::opaque(SpriteEncoding::Plain)
        } else {
            parent_policy
        };
        let body = entry.map(|entry| {
            let mut instance = SpriteInstance {
                affine: [0.0; 4],
                position: [sx + entry.offset_x, sy + entry.offset_y],
                size: entry.pixel_size,
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                source_palette: entry.source_palette,
                depth,
                tint: body_tint,
                palette_light: palette_light.with_colour_word(
                    if body_policy.ors_colour_word(entry.extended) {
                        colour_word
                    } else {
                        0
                    },
                ),
                alpha: 1.0,
                draw_state,
                z_adjust,
                z_gradient: z_gradient | native_z::shp_frame_flag(entry.extended),
                zshape_origin,
            };
            if z_gradient & native_z::Z_GRADIENT_ZSHAPE_FLAG != 0 {
                let skip = native_z::zshape_lead_skip(
                    input.building_viewport.camera[0],
                    instance.position[0],
                );
                instance.draw_state.fx_params[3] =
                    caches.zshape_skips().slot(atlas, &body_key, entry, skip);
            }
            (ObjectTexture::ShpPage(entry.page as usize), instance)
        });

        building_pieces.clear();
        if entity.category().is_structure() {
            if let Some((target, instance)) = body {
                building_pieces.push(PlannedBuildingPieceInstance {
                    kind: if draws_buildup {
                        BuildingPieceKind::BuildupOrSpecial
                    } else {
                        BuildingPieceKind::Body
                    },
                    // Body and buildup go through the same Z-writing body draw.
                    policy: body_policy,
                    target,
                    instance,
                });
                if !draws_buildup
                    && door_body.is_none()
                    && let Some(object) = object_type
                    && let Some(pad) = super::helpers::yard_pad_overlay(
                        &instance,
                        rules.is_some_and(|rules| rules.fixes_original_bugs()),
                        object.construction_yard,
                        object.foundation.dimensions(),
                        structure_entry,
                        terrain,
                        (pos.rx(), pos.ry()),
                    )
                {
                    building_pieces.push(PlannedBuildingPieceInstance {
                        kind: BuildingPieceKind::Body,
                        policy: BlitPolicy::z_read(SpriteEncoding::Plain),
                        target,
                        instance: pad,
                    });
                }
                // DrawSHP's shadow arm (`0x00705E00`) follows whichever
                // image GetImage returned, the Buildup included.
                if let Some(body_entry) = entry
                    && let Some(shadow) = embedded_shp_shadow_piece(
                        atlas,
                        object_type,
                        entity,
                        None,
                        &body_key,
                        body_entry,
                        instance,
                        draw_decision,
                        body_policy,
                        high_terrain,
                    )
                {
                    building_pieces.push(PlannedBuildingPieceInstance {
                        kind: BuildingPieceKind::Shadow,
                        policy: body_policy,
                        target: shadow.target,
                        instance: shadow.instance,
                    });
                }
            }
        } else if let Some((target, instance)) = body {
            let actual_type = rules.and_then(|rules| {
                sim.interner().object_type_in_category(
                    entity.type_ref(),
                    entity.category().into(),
                    rules,
                )
            });
            let ares_unit = entity.category().is_unit()
                && rules.is_some_and(crate::rules::ruleset::RuleSet::ares);
            let depth_world = super::foot_depth::DepthWorld {
                runtime: Some(runtime),
                frame: Some(input.frame),
            };
            // The turret block's first frame when this Unit takes the turreted
            // branch (`Turret=yes`, `+0xCA1`, gate `0x0073C725`). With Ares,
            // `UnitClass_DrawSHP_DrawShadowEarlier` sends a Unit whose
            // disguise shows (TechnoClass::IsClearlyVisibleTo(player)
            // `0x0070EE30` false) to the no-turret branch (`0x0073CE0D`).
            let turret_start = if entity.category().is_unit()
                && !(ares_unit
                    && DrawState::draws_disguise(entity, sim.session().binary_frame(), observer))
            {
                rules
                    .and_then(|rules| {
                        sim.interner().animation_sequence_in_category(
                            entity.type_ref(),
                            entity.category().into(),
                            rules,
                        )
                    })
                    .and_then(|actual| {
                        ShpUnitLayout::of(
                            actual,
                            rules,
                            Some(sim.interner()),
                            entity,
                            cells.as_ref(),
                            sim.session().binary_frame(),
                            Some(atlas),
                        )
                        .turret_start_frame()
                    })
            } else {
                None
            };
            // Phobos `<Image>tur.shp`: the synthetic atlas key for the
            // separate turret, shared by its shadow and turret draws.
            let separate_turret_key = rules.filter(|rules| rules.phobos()).and_then(|rules| {
                let drawn_type = body_key.type_id.as_str();
                let rules_image = rules
                    .object(drawn_type)
                    .map(|object| object.image.clone())
                    .unwrap_or_else(|| drawn_type.to_string());
                let image = rules
                    .art()
                    .resolve_effective_image_id(drawn_type, &rules_image)
                    .to_ascii_uppercase();
                Some(ShpSpriteKey {
                    palette_context: crate::render::sprite_atlas::ShpPaletteContext::SelectedScheme,
                    type_id: format!("{image}tur").into(),
                    frame: shp_turret_frame(0, render_pose.turret),
                    facing: 0,
                    house_color: body_key.house_color,
                })
            });
            // Ares draws an admitted SHP Unit's shadow before its body; the
            // outer `Some` is the skip flag, set even when no frame draws.
            let ares_shadow = (ares_unit
                && ares_shp_unit_shadow_admitted(actual_type, entity, draw_decision))
            .then(|| {
                ares_shp_unit_shadow_piece(
                    atlas,
                    depth_world,
                    entity,
                    placement.as_ref(),
                    &body_key,
                    [sx, sy],
                    instance,
                    parent_policy,
                )
            });
            let skip_embedded_shadow = ares_shadow.is_some();
            let shadow = match entity.category() {
                EntityCategory::Infantry if pod_draw => None,
                EntityCategory::Infantry => infantry_air_shadow_piece(
                    atlas,
                    entity,
                    cells.as_ref(),
                    placement.as_ref(),
                    [sx, sy],
                    depth,
                ),
                EntityCategory::Unit if !ares_unit && turret_start.is_some() => {
                    stock_turreted_shp_shadow_piece(
                        atlas,
                        depth_world,
                        entity,
                        placement.as_ref(),
                        &body_key,
                        [sx, sy],
                        instance,
                        parent_policy,
                    )
                }
                _ => ares_shadow.flatten(),
            };
            // The separate turret file's second half holds its 32 shadow
            // frames. Draw that shadow at the same body point as the stock
            // turreted-unit shadow when the file provides a complete half.
            let separate_turret_shadow =
                if entity.category().is_unit() && !ares_unit && turret_start.is_some() {
                    separate_turret_key.as_ref().and_then(|key| {
                        let count = atlas.object_shp_frame_count(key.type_id.as_str())?;
                        let count = separate_turret_shadow_frames(count)?;
                        shp_shadow_half(
                            atlas,
                            key,
                            count,
                            instance,
                            [sx, sy - carried_shadow_raise(entity)],
                            super::foot_depth::unit_z_adjust(
                                depth_world,
                                entity,
                                true,
                                placement.as_ref().map(|p| p.coord),
                            )
                            .wrapping_sub(2) as f32,
                            parent_policy,
                        )
                    })
                } else {
                    None
                };
            // A `Turret=yes` SHP Unit (`+0xCA1`, gate `0x0073C725`) draws its
            // turret from the same SHP after the body (`0x0073CD08`), at the
            // body's draw point; no `TurretOffset` applies. That draw goes
            // through `TechnoClass_DrawSHP @ 0x00705E00` too, whose `+0x6D3`
            // gate draws no embedded shadow for it. Both go through the Unit
            // composite ([`shp_unit_composite`]).
            // RESIDUAL: the branch also draws the type's barrel voxel
            // (`+0xC0`, before or after the turret by its facing,
            // `0x0073CC3C..0x0073CCA8`, `0x0073CD0E..0x0073CD7A`) when it
            // loaded. Its slots load only with the Voxel byte set
            // (`TechnoRead716090..7160A4`) and this draw needs it clear, so
            // only a type that a later rules pass turns `Voxel=no` reaches
            // it; VERA draws none there.
            let turret = turret_start.and_then(|start_frame| {
                // Phobos `<Image>tur.shp`: when the separate turret file was
                // loaded into the atlas (under the synthetic uppercase image
                // name + "tur" with the unit palette), draw it from frame 0.
                let turret_key = separate_turret_key
                    .clone()
                    .filter(|key| atlas.get(key).is_some())
                    .unwrap_or_else(|| ShpSpriteKey {
                        frame: shp_turret_frame(start_frame, render_pose.turret),
                        ..body_key.clone()
                    });
                let turret_entry = atlas.get(&turret_key)?;
                let turret_instance = SpriteInstance {
                    affine: [0.0; 4],
                    position: [sx + turret_entry.offset_x, sy + turret_entry.offset_y],
                    size: turret_entry.pixel_size,
                    uv_origin: turret_entry.uv_origin,
                    uv_size: turret_entry.uv_size,
                    source_palette: turret_entry.source_palette,
                    depth,
                    tint: body_tint,
                    palette_light: palette_light.with_colour_word(
                        if parent_policy.ors_colour_word(turret_entry.extended) {
                            colour_word
                        } else {
                            0
                        },
                    ),
                    alpha: 1.0,
                    draw_state,
                    z_adjust,
                    z_gradient: z_gradient | native_z::shp_frame_flag(turret_entry.extended),
                    zshape_origin,
                };
                Some((turret_entry.page as usize, turret_instance))
            });
            let mut instance = instance;
            let mut turret = turret;
            if turret_start.is_some() {
                shp_unit_composite(
                    depth_world,
                    entity,
                    placement.as_ref().map(|p| p.coord),
                    [
                        Some(&mut instance),
                        turret.as_mut().map(|(_, turret)| turret),
                    ],
                );
            }
            pieces.clear();
            pieces.extend(shadow);
            if let Some(separate_shadow) = separate_turret_shadow {
                pieces.push(separate_shadow);
            }
            pieces.push(ObjectPieceInstance {
                target,
                render_z: parent_policy.render_z,
                instance,
            });
            // Unit73CE5E/73CEAD -> Foot41C090 -> Techno705E00 draws
            // the embedded stencil after the body. Infantry51958A also calls
            // this shared Techno draw. Its separate airborne INFSHDW draw
            // above remains before its body.
            // Native positive/NoShadow controls:
            // tools/procedural_drawing_oracle/infantry_embedded_shadow.json.
            // The turreted branch sets Unit `+0x6D3` (`0x0073C7F2`) until it
            // returns (`0x0073CDF9`), and Techno705E00 clears the embedded
            // shadow of a Unit with it set (`0x00706151..0x00706163`): neither
            // its body nor its turret draws one, in either game.
            if matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            ) && !skip_embedded_shadow
                && turret_start.is_none()
                && let Some(body_entry) = entry
                && let Some(shadow) = embedded_shp_shadow_piece(
                    atlas,
                    actual_type,
                    entity,
                    placement.as_ref().map(|p| (p.height, p.lift_px)),
                    &body_key,
                    body_entry,
                    instance,
                    draw_decision,
                    parent_policy,
                    high_terrain,
                )
            {
                pieces.push(shadow);
            }
            if let Some((page, turret_instance)) = turret {
                pieces.push(ObjectPieceInstance {
                    target: ObjectTexture::ShpPage(page),
                    render_z: parent_policy.render_z,
                    instance: turret_instance,
                });
            }
            match (&mut draw, parent) {
                (ShpDraw::Member(objects), Some(parent)) => {
                    if mobile_shape {
                        input.record_shape(
                            entity,
                            placement.as_ref(),
                            [sx, sy],
                            body_facing,
                            body_key.frame,
                            Some(&instance),
                            pieces.iter(),
                        );
                    }
                    objects.object(parent, pieces.drain(..));
                }
                (ShpDraw::Carried { pieces: cargo, .. }, _) => cargo.extend(pieces.drain(..)),
                (ShpDraw::Member(_), None) => {}
            }
        }

        // Emit building animation overlays and bib — but NOT during build-up/down.
        // Bibs and anims use the raw cell position (sy) — their own SHP offsets
        // (baked into the canvas) handle correct placement relative to the cell.
        if entity.category().is_structure() && !is_building_up && !is_building_down {
            if !null_image {
                // Bib is drawn INSIDE BuildingClass_DrawBody in the original engine,
                // right after the main body sprite, as part of the same object pass.
                // It overwrites the body's terrain-colored pixels at the ramp area.
                emit_building_bib(
                    &mut building_pieces,
                    atlas,
                    object_type,
                    structure_entry,
                    BibDraw {
                        entity,
                        rules,
                        decision: draw_decision,
                        frame: current_frame.map_or(0, |frame| u16::try_from(frame).unwrap_or(0)),
                    },
                    hc,
                    sx,
                    sy,
                    lift_px,
                    depth,
                    body_tint,
                    palette_light,
                    colour_word,
                    draw_state,
                    high_terrain,
                );
            }
            if let Some(name) = unload_art.as_ref().and_then(|art| art.under_door)
                && let Some(rules) = rules
            {
                emit_factory_under_door(
                    &mut building_pieces,
                    atlas,
                    rules,
                    object_type,
                    entity,
                    ShpSpriteKey {
                        palette_context: unload_art.as_ref().map_or(
                            crate::render::sprite_atlas::ShpPaletteContext::SelectedScheme,
                            |art| art.palette,
                        ),
                        type_id: name.to_ascii_uppercase_smolstr(),
                        facing: 0,
                        frame: 0,
                        house_color: hc,
                    },
                    [sx, sy],
                    lift_px,
                    depth,
                    body_tint,
                    palette_light,
                    colour_word,
                    draw_state,
                    draw_decision,
                    high_terrain,
                );
            }
        }
        if entity.category().is_structure() {
            // VERA-only, experimental (docs/en/picture-model-art.md): guns whose
            // art declares `Model=` draw the model; `Some(None)`, a refused
            // model, draws nothing. None keeps the VXL path below.
            let gun_model = object_type
                .filter(|rules_obj| rules_obj.turret_anim_is_voxel)
                .zip(rules)
                .and_then(|(rules_obj, rules)| rules.building_gun_model(&rules_obj.id));
            if let Some(Some(model)) = gun_model
                && let (Some(rules_obj), Some(rules)) = (object_type, rules)
                && building_voxel_turret_visible(entity, rules_obj.artillary)
            {
                let (tint, light) = crate::app::presentation::lighting::techno_effect_light(
                    entity,
                    tint,
                    selected_palette_light(),
                    sim,
                    Some(rules),
                    crate::app::presentation::lighting::TechnoDraw::Voxel,
                );
                super::model_art::emit_building_gun_model(
                    caches.models_mut(),
                    rules,
                    &rules_obj.id,
                    model,
                    super::model_art::BuildingGunDraw {
                        turret_facing: render_pose.body,
                        barrel_elevation: render_pose.barrel,
                        recoil: render_pose.recoil.0,
                        turret_offset: art_entry
                            .map_or([0; 3], |art| art.effective_turret_offset(rules.phobos())),
                        anchor: [
                            sx + rules_obj.turret_anim_x as f32,
                            sy + rules_obj.turret_anim_y as f32,
                        ],
                        lift_px,
                        depth,
                        tint,
                        light,
                        colour_word,
                        draw_state,
                        z_adjust: rules_obj.turret_anim_z_adjust,
                        house: hc,
                        frame_counter: entity.turret_anim_frame.frame(),
                    },
                    &mut building_pieces,
                );
            }
            // Building voxel guns remain inside their SHP hull's draw call.
            if let Some(rules_obj) = object_type
                && gun_model.is_none()
                && rules_obj.turret_anim_is_voxel
                && building_voxel_turret_visible(entity, rules_obj.artillary)
                && let Some(unit_atlas) = input.unit_atlas
            {
                let turret_offset = art_entry.map_or([0; 3], |art| {
                    art.effective_turret_offset(rules.is_some_and(|rules| rules.phobos()))
                });
                // TechnoClass::Draw's curtain arm (`0x0070678D..0x007067E2`)
                // and BuildingClass::Draw's colour word (`0x0043DC1C..
                // 0x0043DDF1`, DrawBody's) on the voxel cache blit.
                let (turret_tint, turret_light) =
                    crate::app::presentation::lighting::techno_effect_light(
                        entity,
                        tint,
                        selected_palette_light(),
                        sim,
                        rules,
                        crate::app::presentation::lighting::TechnoDraw::Voxel,
                    );
                let (poses, images) = caches.voxels();
                emit_building_turret_vxl(
                    poses,
                    unit_atlas,
                    images,
                    input.depth_tested_images,
                    super::units::VoxelDrawer::of(rules, type_str),
                    type_str,
                    render_pose.body,
                    render_pose.barrel,
                    entity.turret_anim_frame.frame(),
                    render_pose.recoil,
                    turret_offset,
                    sx,
                    sy,
                    lift_px,
                    depth,
                    turret_tint,
                    // Building VXL43DA80 reads top directly;707194 selects
                    // the scheme. SHP TerrainPalette/ExtraLight don't apply.
                    turret_light,
                    colour_word,
                    draw_state,
                    rules_obj.turret_anim_x,
                    rules_obj.turret_anim_y,
                    rules_obj.turret_anim_z_adjust,
                    |step, frame| {
                        let hd = input.atlas?.hd_voxels()?;
                        super::hd_units::building_gun_pictures(
                            hd, rules?, type_str, step, frame, hc,
                        )
                    },
                    &mut building_pieces,
                );
            }
        }

        if entity.category().is_structure()
            && let (ShpDraw::Member(objects), Some(parent)) = (&mut draw, parent)
        {
            for body in 0..building_pieces.len() {
                let PlannedBuildingPieceInstance {
                    policy,
                    target,
                    instance,
                    ..
                } = building_pieces[body];
                if let Some(instance) =
                    super::helpers::soft_edge(atlas, target, policy.render_z, &instance)
                {
                    building_pieces.push(PlannedBuildingPieceInstance {
                        kind: BuildingPieceKind::SoftEdge,
                        policy: BlitPolicy::z_read(policy.encoding),
                        target,
                        instance,
                    });
                }
            }
            objects.building(parent, building_pieces.drain(..));
        }
    }
}

/// Techno705E00's embedded-shadow admission, also used when a Unit draws
/// a TerrainType image. Unit/Infantry GetHeight5F5F40 must be zero
/// (Infantry class15 dispatch705FA6..705FB2, shared70600C..70603F);
/// the existing isolated query includes live ramp and OnBridge height.
/// A Unit's visceroid type refuses it first (`0x00705FED..0x00706007`).
fn embedded_shp_shadow_admitted(
    object: Option<&crate::rules::object_type::ObjectType>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    displayed_height: Option<i32>,
    decision: crate::render::draw_state::DrawDecision,
) -> bool {
    matches!(decision.native_visual_state, 0 | 1)
        && !object.is_some_and(|object| object.no_shadow)
        && !(entity.category().is_unit()
            && object.is_some_and(crate::rules::object_type::ObjectType::visceroid))
        && (!matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        ) || displayed_height.unwrap_or(entity.place.flight_height) == 0)
}

/// The common embedded second-half shadow owner used by Building, Unit and Infantry
/// `TechnoClass_DrawSHP @ 0x00705E00` paths. Its caller passes the actual body
/// frame key/entry/instance and the same admitted native visual-state result;
/// this function does not infer a second frame, anchor, or visibility decision.
///
/// Native draws body frame `n`, then `n + frame_count/2` when its visual state
/// is 0/1 and `NoShadow=` is false. The darken blitter uses the shadow frame's
/// non-zero SHP indices as a mask and has no BUILDNGZ input. The caller's
/// Z policy survives: Unit2E01 only reads Z; Building6E01 reads/writes it.
pub(crate) fn embedded_shp_shadow_piece(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    object: Option<&crate::rules::object_type::ObjectType>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    placement: Option<(i32, i32)>,
    body_key: &ShpSpriteKey,
    body_entry: &crate::render::sprite_atlas::ShpSpriteEntry,
    body_instance: SpriteInstance,
    decision: crate::render::draw_state::DrawDecision,
    policy: BlitPolicy,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> Option<ObjectPieceInstance> {
    if !embedded_shp_shadow_admitted(
        object,
        entity,
        placement.map(|(height, _)| height),
        decision,
    ) {
        return None;
    }
    let frame_count = atlas.object_shp_frame_count(&body_key.type_id)?;
    if body_key.frame >= frame_count / 2 {
        return None;
    }
    // Building43D290's body point is the Location art anchor plus the frame's
    // canvas offset. Recover that shared anchor before applying the shadow
    // frame's own offset.
    // A carried object raises it (`0x00706481`, `0x00706559`).
    let anchor = [
        body_instance.position[0] - body_entry.offset_x,
        body_instance.position[1] - body_entry.offset_y - carried_shadow_raise(entity),
    ];
    let lift_px = placement.map_or_else(
        || crate::render::locomotor_visual::screen_lift_px(entity, high_terrain),
        |(_, lift)| lift,
    );
    shp_shadow_half(
        atlas,
        body_key,
        frame_count,
        body_instance,
        anchor,
        // Techno70647A/70649E (and70654F/706576 for visual state1) combine
        // both -2 terms before CC_Draw_Shape: -4 - AdjustForZ(Location.Z).
        lifted_z_adjust(lift_px, -4),
        policy,
    )
}

/// A separate `<Image>tur.shp` carries turret shadows only when the file has
/// the full 64-frame layout: frames 0..31 are the turret and 32..63 its
/// shadows. A 32-frame file never has its turret frames treated as a shadow
/// half. Files with more frames keep the first 64-frame layout the atlas
/// admits.
fn separate_turret_shadow_frames(count: u16) -> Option<u16> {
    (count >= 64).then_some(64)
}

/// The second-half frame `body + frames / 2` of the body's SHP, drawn
/// centred at `anchor` through the darkening blitter (flags `0x2E01` for a
/// Unit), as every SHP shadow arm draws it: body translucency cleared,
/// intensity 1000, colour word 0, Z gradient 0. A frame past the SHP draws
/// nothing.
fn shp_shadow_half(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    body_key: &ShpSpriteKey,
    frame_count: u16,
    body_instance: SpriteInstance,
    anchor: [f32; 2],
    z_adjust: f32,
    policy: BlitPolicy,
) -> Option<ObjectPieceInstance> {
    let shadow_frame = body_key
        .frame
        .checked_add(frame_count / 2)
        .filter(|&frame| frame < frame_count)?;
    let shadow_entry = atlas.get(&ShpSpriteKey {
        frame: shadow_frame,
        ..body_key.clone()
    })?;
    let mut instance = body_instance;
    instance.position = [
        anchor[0] + shadow_entry.offset_x,
        anchor[1] + shadow_entry.offset_y,
    ];
    instance.size = shadow_entry.pixel_size;
    instance.uv_origin = shadow_entry.uv_origin;
    instance.uv_size = shadow_entry.uv_size;
    instance.source_palette = shadow_entry.source_palette;
    // Both ordinary shadow arms clear body translucency and use intensity
    // 1000/colour word0 (706490..7064AC,706568..70657F).
    instance.draw_state = DrawState::default();
    instance.palette_light = instance
        .palette_light
        .with_brightness(1000)
        .with_colour_word(0);
    instance.alpha = 1.0;
    instance.z_adjust = z_adjust;
    instance.z_gradient = pack_z_gradient(ZGradient::Flat, false);
    instance.zshape_origin = [0.0, 0.0];
    Some(ObjectPieceInstance {
        render_z: policy.render_z,
        target: ObjectTexture::SpriteAtlasEdit(
            shadow_entry.page as usize,
            crate::render::terrain_draw::TerrainPiece::Shadow,
        ),
        instance,
    })
}

/// Whether Ares 3.0's `UnitClass_DrawSHP_DrawShadowEarlier` (hook
/// `0x0073C725`, Ares.dll `0x10047EA0`) draws an SHP Unit's shadow: its
/// VisualCharacter(false, null) (vt+0x68) is at most Indistinct, it is
/// uncloaked (`+0x220`), and its actual type is neither `Underwater=`
/// (`+0xD69`) nor a visceroid (`+0xE18`/`+0xE19`). Unlike the stock arms,
/// neither `NoShadow=` nor a height refuses it. Once admitted it sets the
/// flag `TechnoClass_Draw_A_SHP_File_SkipUnitShadow` (hook `0x00705FF3`,
/// Ares.dll `0x10047CD0`) clears, so the body's own embedded shadow is not
/// drawn (resume `0x00706007`).
fn ares_shp_unit_shadow_admitted(
    object: Option<&crate::rules::object_type::ObjectType>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    decision: crate::render::draw_state::DrawDecision,
) -> bool {
    matches!(decision.native_visual_state, 0 | 1)
        && entity
            .details()
            .cloak
            .as_ref()
            .is_none_or(|cloak| cloak.state() == 0)
        && !object.is_some_and(|object| object.underwater || object.visceroid())
}

/// The shadow Ares' `UnitClass_DrawSHP_DrawShadowEarlier` draws before an
/// admitted SHP Unit's body ([`ares_shp_unit_shadow_admitted`]): the body's
/// shadow half at the body point plus the locomotor's Shadow_Point
/// (vt+0x30, [`crate::render::unit_shadow::shadow_point_y`]), so a lifted
/// body's shadow lies on the ground, with Z adjust `GetZAdjustment() - 2`
/// (vt+0x2EC). It replaces the stock turreted branch's shadow
/// (`0x0073C733..0x0073C7AC`), which `UnitClass_DrawSHP_SkipTurretedShadow`
/// (Ares.dll `0x10048180`) jumps over. A carried Unit's is raised
/// ([`carried_shadow_raise`]).
fn ares_shp_unit_shadow_piece(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    world: super::foot_depth::DepthWorld<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    placement: Option<&ShpPlacement>,
    body_key: &ShpSpriteKey,
    body_point: [f32; 2],
    body_instance: SpriteInstance,
    policy: BlitPolicy,
) -> Option<ObjectPieceInstance> {
    let terrain = world.runtime?.view().resolved_terrain()?;
    let xyz = placement.map_or(
        [
            entity.hud.location.x,
            entity.hud.location.y,
            entity.hud.location.z,
        ],
        |p| p.coord,
    );
    let fly = entity.locomotor == Some(crate::rules::locomotor_type::LocomotorKind::Fly);
    let point_y =
        crate::render::unit_shadow::shadow_point_y(xyz, entity.on_bridge(), fly, |coord| {
            super::foot_depth::depth_cell(terrain, None, None, coord)
        })?;
    shp_shadow_half(
        atlas,
        body_key,
        atlas.object_shp_frame_count(&body_key.type_id)?,
        body_instance,
        [
            body_point[0],
            placement.map_or(body_point[1], |p| p.shadow_body_y) + point_y as f32
                - carried_shadow_raise(entity),
        ],
        super::foot_depth::unit_z_adjust(world, entity, true, placement.map(|p| p.coord))
            .wrapping_sub(2) as f32,
        policy,
    )
}

/// A turreted SHP Unit's body and turret reach the screen through the Unit
/// composite (`0x0073C7AC..0x0073CDF9`): both draw to the scratch surface
/// (`0x00B1D13C`) at its point (0x80, 0x80) with flags 0x2800 and 0x2820,
/// TechnoClass_DrawSHP unioning each frame's rectangle into `0x00B1CFC0`
/// (`0x00706177..0x007062EF`), and `UnitClass::Draw_Final @ 0x0073B140`
/// (vtable +0x55C, `0x0073CDDB`) blits that rectangle as it does a voxel
/// body: FootClass's Z adjust (vtable +0x2EC), the vertical gradient, split
/// over a bridge (`0x0073B1A8..0x0073B207`). So every part takes the
/// composite's rectangle and depth, not the no-turret branch's own rect and
/// `-16` (`0x0073CE0D..0x0073CE7F`).
fn shp_unit_composite(
    world: super::foot_depth::DepthWorld<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    coord: Option<[i32; 3]>,
    parts: [Option<&mut SpriteInstance>; 2],
) {
    let top = parts
        .iter()
        .flatten()
        .map(|part| part.position[1])
        .fold(f32::INFINITY, f32::min);
    let bottom = parts
        .iter()
        .flatten()
        .map(|part| part.position[1] + part.size[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let depth = super::foot_depth::unit_depth(world, entity, true, coord);
    let z_gradient = native_z::pack_voxel_z_gradient(ZGradient::Vertical, depth.split);
    for part in parts.into_iter().flatten() {
        part.z_adjust = depth.z_adjust as f32;
        part.z_gradient = z_gradient;
        part.zshape_origin = [top, bottom - top];
    }
}

/// The shadow stock gamemd's turreted SHP Unit branch draws before the body
/// (`0x0073C733..0x0073C7AC`): the body's shadow half at the body point, Z
/// adjust `GetZAdjustment() - 2` (vt+0x2EC), flags `0x2E01`. Nothing gates it:
/// it draws for a lifted, cloaking or `NoShadow=yes` Unit too. Ares replaces
/// it ([`ares_shp_unit_shadow_piece`]). A carried Unit's is raised
/// (`0x0073C753`, [`carried_shadow_raise`]).
fn stock_turreted_shp_shadow_piece(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    world: super::foot_depth::DepthWorld<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    placement: Option<&ShpPlacement>,
    body_key: &ShpSpriteKey,
    body_point: [f32; 2],
    body_instance: SpriteInstance,
    policy: BlitPolicy,
) -> Option<ObjectPieceInstance> {
    shp_shadow_half(
        atlas,
        body_key,
        atlas.object_shp_frame_count(&body_key.type_id)?,
        body_instance,
        [body_point[0], body_point[1] - carried_shadow_raise(entity)],
        super::foot_depth::unit_z_adjust(world, entity, true, placement.map(|p| p.coord))
            .wrapping_sub(2) as f32,
        policy,
    )
}

/// How far an SHP shadow arm raises a carried Unit's shadow above its body
/// point (IsOnCarryall `+0x424`): back to the point `UnitClass::DrawIt`
/// lowered the body from ([`super::units::carried_body_point`]). The stock
/// turreted branch (`0x0073C753`), TechnoClass_DrawSHP's embedded shadow
/// (`0x00706481`, `0x00706559`) and Ares' early shadow (Ares.dll
/// `10047F64..10047F70`) all do.
fn carried_shadow_raise(entity: &crate::app::presentation::frame::ObjectRecord) -> f32 {
    if entity.on_carryall {
        super::units::CARRIED_DROP_PIXELS
    } else {
        0.0
    }
}

/// The shadow `InfantryClass::DrawIt @ 0x00518F90` draws under an airborne
/// infantry, before its body (`0x0051945D..0x0051958A`).
///
/// - Height is GetHeight (vtable `+0x1C8`, `0x005F5F40`). Over a structural
///   bridge cell (`+0x140 & 0x100`) at deck height or above, it drops the deck
///   (`0x00A8F234`, 416) when the cell's neighbour along the bridge also
///   carries one: north (`Adjacent_Cell(0)`) with flag `0x800`, else west (6).
/// - Only a positive height draws `INFSHDW.SHP` frame 1, at the body point
///   lowered by `AdjustForZ(height)`, with flags `0x2601` (centred shadow
///   edit, Z read only), gradient 0 and
///   `a7 = -5 - AdjustForZ(Location.Z - height)`.
/// - The DropPod locomotor's `POD.SHP` arm (`0x00519140`), which skips this
///   shadow, is dormant in skirmish.
fn infantry_air_shadow_piece(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    entity: &crate::app::presentation::frame::ObjectRecord,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    placement: Option<&ShpPlacement>,
    body_point: [f32; 2],
    depth: f32,
) -> Option<ObjectPieceInstance> {
    use crate::map::bridge_facts::{BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL};
    use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
    use crate::util::native_x87::adjust_for_z_standard;
    let mut height = placement.map_or(entity.place.flight_height, |p| p.height);
    let location_z = placement.map_or(entity.place.world_z_leptons_off_map, |p| p.coord[2]);
    if let Some(cells) = cells {
        let [x, y] = placement.map_or([entity.hud.location.x, entity.hud.location.y], |p| {
            [p.coord[0], p.coord[1]]
        });
        let cell = cells.lookup_world(x, y);
        let flags = cells.flags(cell);
        let deck_lift = if let Some(deck) =
            crate::sim::movement::ground_pose::corrected_deck_z(cells.terrain(), cell)
        {
            if entity.on_bridge() {
                0
            } else {
                deck.wrapping_sub(location_z.wrapping_sub(height))
            }
        } else {
            BRIDGE_DECK_HEIGHT_LEPTONS
        };
        if flags & BRIDGE_FLAG_STRUCTURAL != 0 && height >= deck_lift {
            let direction = if flags & BRIDGE_FLAG_DIRECTION_ZERO != 0 {
                0
            } else {
                6
            };
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
            let (cx, cy) = cells.coord(cell);
            let neighbour = cells.lookup((cx.wrapping_add(dx as i16), cy.wrapping_add(dy as i16)));
            if cells.flags(neighbour) & BRIDGE_FLAG_STRUCTURAL != 0 {
                height = height.wrapping_sub(deck_lift);
            }
        }
    }
    if height <= 0 {
        return None;
    }
    let entry = atlas.infantry_air_shadow()?;
    Some(ObjectPieceInstance {
        target: ObjectTexture::SpriteAtlasEdit(
            entry.page as usize,
            crate::render::terrain_draw::TerrainPiece::Shadow,
        ),
        render_z: crate::render::tactical_draw_plan::RenderZPolicy::ReadOnly,
        instance: SpriteInstance {
            position: [
                body_point[0] + entry.offset_x,
                placement.map_or(body_point[1], |p| p.shadow_body_y)
                    + adjust_for_z_standard(height) as f32
                    + entry.offset_y,
            ],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            source_palette: entry.source_palette,
            depth,
            tint: crate::map::lighting::DEFAULT_TINT,
            palette_light: crate::render::palette_light::PaletteLight::plain(53, 1000),
            alpha: 1.0,
            z_adjust: (-5i32).wrapping_sub(adjust_for_z_standard(location_z.wrapping_sub(height)))
                as f32,
            z_gradient: pack_z_gradient(ZGradient::Flat, false),
            ..Default::default()
        },
    })
}

/// BuildingClass::DrawIt/DrawBody @ 0x0043DA80, original instructions
/// 0x0043DF6E..0x0043DFBB: Construction in either current (+AC) or queued
/// (+B4) mission hides the gun before the last Buildup stage (+F8, type
/// +F04/+F08). Selling checks only current and hides it after stage zero.
/// Artillary (type+16CA) bypasses both gates; BState does not gate the gun.
fn building_voxel_turret_visible(
    entity: &crate::app::presentation::frame::ObjectRecord,
    artillary: bool,
) -> bool {
    use crate::sim::mission::MissionType;
    let current = entity.mission.current().known();
    let queued = entity.mission.queued().known();
    let stage = entity.construction_stage_value();
    let [start, count, _] = entity.building_construction_control();
    let constructing =
        current == Some(MissionType::Construction) || queued == Some(MissionType::Construction);
    artillary
        || !(constructing && stage < start.wrapping_add(count).wrapping_sub(1)
            || current == Some(MissionType::Selling) && stage > 0)
}

/// Building draw43DA80's B8 and C0 HVA frames from the `+0x148` counter
/// (`0x0043E2FA`): the turret's modulo its frame count, the barrel's
/// modulo its own when there is no turret, else zero. A count is None for
/// a part that is not there. Shared by the VXL guns and, VERA-only and
/// experimental (`docs/en/picture-model-art.md`), a declared model's.
pub(super) fn building_gun_frames(
    frame_counter: i32,
    turret: Option<u32>,
    barrel: Option<u32>,
) -> [u32; 2] {
    let frame =
        |count: Option<u32>| count.map_or(0, |count| (frame_counter % count.max(1) as i32) as u32);
    [
        frame(turret),
        if turret.is_some() { 0 } else { frame(barrel) },
    ]
}

/// Emit a building's native B8 turret and C0 barrel at its TurretAnim anchor.
///
/// Building draw43DA80 uses the current primary facing and retained +148 HVA
/// counter; C0 pitches by +370 and stays on frame0 when a B8 turret exists.
/// The same cache key owns both parts, except during either part's recoil.
/// Executed controls: tools/voxel_oracle/building_barrel.json; the stock guns'
/// original rasters: tools/voxel_oracle/building_gun_raster.json.
///
/// The blit Z seed is Building vtable `0x7E3EBC+0x2EC` (`0x43E900`): it returns
/// `-AdjustForZ(this+0xA4)` plus `TurretAnimZAdjust` (`type+0x11E8`) when
/// `TurretAnimIsVoxel` (`type+0x16C5`) admits the voxel arm. The voxel blits pass
/// it as their Z argument: `0x707206` (uncached `0x706ED0`), `0x7073F1` (uncached
/// shadow `0x707280`) and `0x707706` (cached `0x707480`), plus the unit draws
/// `0x73B33D`/`0x73B3B2`/`0x73B412`, `0x73C772` and `0x73D236`. Shared `Techno`
/// draw `0x705E00` reaches the slot only on its `GetType()` 2 and 15 arms;
/// Building is type 6 (`0x459EC0`) and jumps past it, so a building's own SHP
/// draw never takes the adjustment:
/// Without it a gun loses the depth test to its own body and is clipped by the
/// base it stands on. Retail voxel-turret values: `NASAM`/`NALASR` `-20`,
/// `NAFLAK`/`YAGGUN` `-40`, `YAREFN` `-50`, `GTGCAN` `-60`, `CAOUTP` `-140`,
/// `CAEAST02` `-150`; `TESLA`/`ATESLA` set `-100` with no `TurretAnimIsVoxel`.
///
/// Neither gun blit takes a z-shape: 706ED0's 4AF2A0 call has none, and 707480
/// passes 437A10 a null one (`0x7076B7`, pushed at `0x7076F6`), so its per-pixel
/// adjustment row is the loader-zeroed `0x89C568`. The gun pieces carry none either.
///
/// It is not a ground-layer sort bias: the building's cell sort key reads only
/// `TurretAnimIsVoxel` (+32 leptons) and `Gate` (-16 leptons), so the turret
/// keeps the building's own sort depth. Folding the adjustment into the sort key
/// instead would pull the turret over units standing in front of the building.
///
/// VERA-only: `picture` gives HD art's pictures of the gun at a voxel facing
/// step and the running HVA counter (`hd_units::building_gun_pictures`). One
/// of the whole gun draws once in place of the parts, from the turret's draw
/// point (a lone barrel's without one), over the rows they cover together;
/// a turret's and a barrel's own each draw in place of their part, in the
/// native order and with its recoil. The voxel images are still looked up, so
/// the image cache keeps its native history.
fn emit_building_turret_vxl(
    poses: &mut crate::render::unit_pose_cache::VxlPoseFrameCache,
    unit_atlas: &crate::render::unit_atlas::UnitAtlas,
    voxel_images: &mut crate::render::voxel_image_cache::VoxelImageCache,
    depth_tested_images: Option<crate::render::unit_atlas::UnitImages<'_>>,
    drawer: super::units::VoxelDrawer,
    type_id: &str,
    turret_facing: u16,
    barrel_elevation: u16,
    frame_counter: i32,
    (recoil, recoil_active): ([f32; 2], bool),
    turret_offset: [i32; 3],
    building_sx: f32,
    building_sy: f32,
    lift_px: i32,
    building_depth: f32,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    colour_word: u16,
    draw_state: DrawState,
    anim_x: i32,
    anim_y: i32,
    anim_z_adjust: i32,
    picture: impl FnOnce(
        u8,
        u32,
    ) -> Option<
        super::hd_units::BuildingGun<crate::render::sprite_atlas::ShpSpriteEntry>,
    >,
    pieces: &mut Vec<PlannedBuildingPieceInstance>,
) {
    let frame_count = |layer| unit_atlas.frame_count(type_id, layer, 0);
    let turret_frames = frame_count(VxlLayer::Turret);
    let barrel_frames = frame_count(VxlLayer::Barrel);
    let has_turret = turret_frames.is_some();
    let [turret_frame, barrel_frame] =
        building_gun_frames(frame_counter, turret_frames, barrel_frames);
    let turret_key = UnitSpriteKey {
        type_id: type_id.into(),
        turret_index: 0,
        facing: canonical_turret_facing(turret_facing),
        layer: VxlLayer::Turret,
        frame: turret_frame,
        slope_type: 0, // building turrets don't tilt on slopes
        barrel_pitch: 0,
    };
    let mut barrel_key = UnitSpriteKey {
        layer: VxlLayer::Barrel,
        frame: barrel_frame,
        ..turret_key.clone()
    };
    // The gun images' key: facing and frame low byte (`0x0043E2FA`), -1
    // while a turret recoils. A stored barrel keeps the pitch it was drawn at.
    use crate::render::voxel_image_cache::{VoxelCache, VoxelImageKey};
    let gun_image = |cache| {
        (!(has_turret && recoil_active)).then(|| {
            let mut sprite = if has_turret { &turret_key } else { &barrel_key }.clone();
            sprite.frame &= 0xff;
            VoxelImageKey::new(cache, sprite)
        })
    };
    let turret_image = gun_image(VoxelCache::Turret);
    let barrel_image = gun_image(VoxelCache::Barrel);
    let pitch = crate::render::vxl_raster::voxel_facing_step_u16(barrel_elevation) as i8 - 8;
    barrel_key.barrel_pitch = barrel_image
        .as_ref()
        .filter(|_| !drawer.disable_voxel_cache)
        .and_then(|image| voxel_images.hit(image))
        .map_or(pitch, |stored| stored.barrel_pitch);
    let offsets = if has_turret {
        crate::render::vxl_raster::building_gun_screen_offsets(
            turret_offset,
            turret_key.facing,
            barrel_key.barrel_pitch,
            recoil,
        )
    } else {
        [[0.0; 2]; 2]
    };
    let picture = picture(
        crate::render::vxl_raster::voxel_facing_step_u16(turret_facing),
        frame_counter.max(0) as u32,
    );
    let gun_point = |[ox, oy]: [f32; 2]| {
        [
            building_sx + anim_x as f32 + ox,
            building_sy + anim_y as f32 + oy,
        ]
    };
    let parts_start = pieces.len();
    for (key, image, [ox, oy]) in super::units::native_turret_barrel_order(
        turret_facing,
        (&turret_key, turret_image, offsets[0]),
        (&barrel_key, barrel_image, offsets[1]),
    ) {
        let Some(super::units::VoxelPartDraw {
            entry,
            source,
            bit_blit,
        }) = super::units::cached_part_entry(
            poses,
            voxel_images,
            unit_atlas,
            depth_tested_images,
            drawer,
            image,
            key,
        )
        else {
            continue;
        };
        let tx = building_sx + anim_x as f32 + entry.offset_x + ox;
        let ty = building_sy + anim_y as f32 + entry.offset_y + oy;
        let zshape_origin = entry.native_draw_bounds.map_or([0.0, 0.0], |[_, y, _, h]| {
            [
                ((building_sy + anim_y as f32 + oy + 0.5).floor() as i32 + y) as f32,
                h as f32,
            ]
        });
        let policy = BlitPolicy::z_read(SpriteEncoding::Voxel);
        let mut piece = PlannedBuildingPieceInstance {
            kind: BuildingPieceKind::PoweredOrActiveOverlay,
            policy,
            target: source.target(),
            instance: SpriteInstance {
                position: [tx, ty],
                size: entry.pixel_size,
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                depth: building_depth,
                tint,
                palette_light: palette_light.with_colour_word(if policy.ors_colour_word(true) {
                    colour_word
                } else {
                    0
                }),
                alpha: 1.0,
                draw_state,
                z_adjust: lifted_z_adjust(lift_px, anim_z_adjust),
                z_gradient: if bit_blit {
                    crate::render::native_z::pack_voxel_z_gradient(ZGradient::Vertical, false)
                } else {
                    pack_z_gradient(ZGradient::Vertical, false)
                },
                zshape_origin,
                ..Default::default()
            },
        };
        if let Some(super::hd_units::BuildingGun::Parts { turret, barrel }) = picture {
            let own = if key.layer == VxlLayer::Barrel {
                barrel
            } else {
                turret
            };
            (piece.target, piece.instance) =
                super::hd_units::picture_instance(own, piece.instance, gun_point([ox, oy]));
        }
        pieces.push(piece);
    }
    if let Some(super::hd_units::BuildingGun::Whole(picture)) = picture
        && let Some(first) = pieces.get(parts_start).cloned()
    {
        let rows = |piece: &PlannedBuildingPieceInstance| {
            let [top, height] = piece.instance.zshape_origin;
            [top, top + height]
        };
        let [top, bottom] = pieces[parts_start..]
            .iter()
            .map(rows)
            .fold(rows(&first), |[top, bottom], [t, b]| {
                [top.min(t), bottom.max(b)]
            });
        let (target, instance) = super::hd_units::picture_instance(
            picture,
            SpriteInstance {
                zshape_origin: [top, bottom - top],
                ..first.instance
            },
            gun_point(offsets[0]),
        );
        pieces.truncate(parts_start);
        pieces.push(PlannedBuildingPieceInstance {
            target,
            instance,
            ..first
        });
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_turret_visibility_tests.rs"]
mod building_turret_visibility_tests;
#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_voxel_tests.rs"]
mod building_voxel_tests;

/// The war-factory unload art `BuildingClass::DrawIt @ 0x0043D290` swaps in
/// while the building's mission (GetMission, vt+0x184) is Unload (0x10). The
/// roof variants apply when radio contact 0's type is `JumpJet=` (`+0xD94`)
/// or `BalloonHover=` (`+0xD6A`) (`0x0043D33F..0x0043D381`). VERA keeps the
/// choice an Unload made at its start instead of re-reading contact 0 each
/// frame (`BuildingArt::factory_unload_roof`). A name whose SHP did not load
/// draws nothing in its place.
struct FactoryUnloadArt<'a> {
    /// `DeployingAnim=` or `RoofDeployingAnim=`, with the z adjustment that
    /// replaces `NormalZAdjust=` (-20 at `0x0043D6D3`, -40 at `0x0043D7D6`).
    body: Option<(&'a str, i32)>,
    /// `UnderDoorAnim=` or `UnderRoofDoorAnim=` (`0x0043D8EE..0x0043DA73`).
    under_door: Option<&'a str>,
    /// Both draw through the building's own DrawSHP palette, like its bib.
    palette: crate::render::sprite_atlas::ShpPaletteContext,
}

fn factory_unload_art<'a>(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    entity: &crate::app::presentation::frame::ObjectRecord,
    art: &'a crate::rules::art_data::ArtEntry,
    type_id: &str,
) -> Option<FactoryUnloadArt<'a>> {
    // VERA: a Wasm module's `DoorOpen` write holds the door drawn open or
    // shut (`ext_modules::held`), whatever the mission.
    let held = entity.structure_art().and_then(|art| art.module_door);
    let unloading =
        entity.mission.effective().known() == Some(crate::sim::mission::MissionType::Unload);
    if !held.unwrap_or(unloading) {
        return None;
    }
    // `contact0` is radio slot 0's object. VERA: an Unload keeps the choice it
    // made at its start, where gamemd switches to the front door once a
    // Floating Disc releases contact 0 before the door has closed.
    let live_roof = entity
        .first_contact()
        .and_then(|product| sim.interner().object_type(product.type_ref, rules))
        .is_some_and(|object| object.jumpjet || object.balloon_hover);
    let roof = if unloading {
        entity
            .structure_art()
            .and_then(|art| art.factory_unload_roof)
            .unwrap_or(live_roof)
    } else {
        live_roof
    };
    let door = &art.factory_door;
    let (body, under_door) = if roof {
        (
            door.roof_deploying.as_deref().map(|name| (name, -40)),
            door.under_roof_door.as_deref(),
        )
    } else {
        (
            door.deploying.as_deref().map(|name| (name, -20)),
            door.under_door.as_deref(),
        )
    };
    Some(FactoryUnloadArt {
        body,
        under_door,
        palette: building_art_palette_context(art, Some(rules), type_id),
    })
}

/// `UnderDoorAnim=` (or the roof variant) after the bib
/// (`BuildingClass::DrawIt @ 0x0043D8EE..0x0043DA73`): frame 1 at or below
/// `ConditionYellow=`, else 0, at the body's point. Like the bib it is a
/// 0x6E00 draw with gradient entry 0 and the colour word, but its a7 is
/// `-AdjustForZ(Z)`, and DrawSHP adds its embedded shadow.
fn emit_factory_under_door(
    pieces: &mut Vec<PlannedBuildingPieceInstance>,
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    rules: &crate::rules::ruleset::RuleSet,
    object: Option<&crate::rules::object_type::ObjectType>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    mut key: ShpSpriteKey,
    [screen_x, screen_y]: [f32; 2],
    lift_px: i32,
    building_depth: f32,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    colour_word: u16,
    draw_state: DrawState,
    decision: crate::render::draw_state::DrawDecision,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) {
    key.frame = u16::from(object.is_some_and(|object| {
        crate::sim::building_art::requested_damage_state(
            entity.health,
            object.strength,
            rules.general.condition_yellow,
        )
    }));
    let Some(entry) = atlas.get(&key) else {
        return;
    };
    let policy = BlitPolicy::opaque(SpriteEncoding::Plain);
    let instance = SpriteInstance {
        position: [screen_x + entry.offset_x, screen_y + entry.offset_y],
        size: entry.pixel_size,
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        source_palette: entry.source_palette,
        depth: building_depth,
        tint,
        palette_light: palette_light.with_colour_word(if policy.ors_colour_word(entry.extended) {
            colour_word
        } else {
            0
        }),
        alpha: 1.0,
        draw_state,
        z_adjust: lifted_z_adjust(lift_px, SHP_DRAW_Z_ADJUST_PX),
        z_gradient: pack_z_gradient(ZGradient::Flat, false),
        ..Default::default()
    };
    pieces.push(PlannedBuildingPieceInstance {
        kind: BuildingPieceKind::UnderDoor,
        policy,
        target: ObjectTexture::ShpPage(entry.page as usize),
        instance,
    });
    if let Some(shadow) = embedded_shp_shadow_piece(
        atlas,
        object,
        entity,
        None,
        &key,
        entry,
        instance,
        decision,
        policy,
        high_terrain,
    ) {
        pieces.push(PlannedBuildingPieceInstance {
            kind: BuildingPieceKind::UnderDoor,
            policy,
            target: shadow.target,
            instance: shadow.instance,
        });
    }
}

/// The live building's inputs to its bib draw.
struct BibDraw<'a> {
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    decision: crate::render::draw_state::DrawDecision,
    /// GetCurrentFrame43EF90, the frame DrawBody passes at `0x0043D8D4`.
    frame: u16,
}

/// Emit a building's BibShape, a separate ground-level pad SHP (e.g. GAREFNBB
/// for the Allied Refinery dock) drawn at the building's cell position.
///
/// `BuildingClass_DrawBody @ 0x0043D864..0x0043D8EC`: a completed building
/// with a BibShape draws it through its own DrawSHP at GetCurrentFrame, so a
/// damaged building draws the damaged pad. DrawSHP then draws the bib's
/// shadow half like any SHP body ([`embedded_shp_shadow_piece`]).
fn emit_building_bib(
    pieces: &mut Vec<PlannedBuildingPieceInstance>,
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    object: Option<&crate::rules::object_type::ObjectType>,
    art_entry: Option<&crate::rules::art_data::ArtEntry>,
    draw: BibDraw<'_>,
    house_color: HouseColorIndex,
    screen_x: f32,
    screen_y: f32,
    lift_px: i32,
    building_depth: f32,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
    colour_word: u16,
    draw_state: DrawState,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) {
    let Some(art_entry) = art_entry else {
        return;
    };
    let bib_name: &str = match art_entry.bib_shape.as_deref() {
        Some(name) => name,
        None => return,
    };
    let bib_key: ShpSpriteKey = ShpSpriteKey {
        palette_context: building_art_palette_context(
            art_entry,
            draw.rules,
            object.map_or("", |object| &object.id),
        ),
        type_id: bib_name.to_uppercase_smolstr(),
        facing: 0,
        frame: draw.frame,
        house_color,
    };
    let Some(bib_entry) = atlas.get(&bib_key) else {
        return;
    };
    let bx: f32 = screen_x + bib_entry.offset_x;
    let by: f32 = screen_y + bib_entry.offset_y;
    // The bib is drawn inside the building's draw body pass — it doesn't sort
    // independently. The entire building (body + bib) sorts as one unit at the
    // building's YSort position. Use the building's depth so bib and body stay
    // together in the Y-sorted merge, preventing bibs from incorrectly
    // overlapping walls at closer iso rows.
    //
    // Native Z (`BuildingClass_DrawBody @ 0x0043D8C3`): the bib is a second
    // 0x6E00 draw with gradient entry 0, a7 = `-1 - AdjustForZ(Z)`, no
    // z-shape; DrawSHP's shared case0 (0x00706430) adds -2. It tests and
    // writes Z like the body, and takes its colour word.
    let policy = BlitPolicy::opaque(SpriteEncoding::Plain);
    let instance = SpriteInstance {
        position: [bx, by],
        size: bib_entry.pixel_size,
        uv_origin: bib_entry.uv_origin,
        uv_size: bib_entry.uv_size,
        source_palette: bib_entry.source_palette,
        depth: building_depth,
        tint,
        palette_light: palette_light.with_colour_word(
            if policy.ors_colour_word(bib_entry.extended) {
                colour_word
            } else {
                0
            },
        ),
        alpha: 1.0,
        draw_state,
        z_adjust: lifted_z_adjust(lift_px, SHP_DRAW_Z_ADJUST_PX - 1),
        z_gradient: pack_z_gradient(ZGradient::Flat, false),
        ..Default::default()
    };
    pieces.push(PlannedBuildingPieceInstance {
        kind: BuildingPieceKind::Bib,
        policy,
        target: ObjectTexture::ShpPage(bib_entry.page as usize),
        instance,
    });
    if let Some(shadow) = embedded_shp_shadow_piece(
        atlas,
        object,
        draw.entity,
        None,
        &bib_key,
        bib_entry,
        instance,
        draw.decision,
        policy,
        high_terrain,
    ) {
        pieces.push(PlannedBuildingPieceInstance {
            kind: BuildingPieceKind::BibShadow,
            policy,
            target: shadow.target,
            instance: shadow.instance,
        });
    }
}

/// Building slot AnimClass objects retain their own Display membership.
/// Native Tactical6D91D8 recognizes Anim+118 and dispatches that member's
/// DrawIfVisible at6D916C; Building43D290 draws its body/bib, not these slots.
/// This entry is independent of the parent's body admission and viewport:
/// a slot offset can put an animation on screen while its parent is outside.
/// The existing slot palette/frame/light owner is shared by every building.
///
/// `admission` is the Display traversal's; only the
/// slots its encounter can consume ([`admitted_slot_anims`]) are prepared,
/// and a building with none is skipped before its own work.
/// How far, in pixels, a building's slot Anim or saved picture may reach from
/// its cell anchor and still be culled with it: past the largest building art
/// and Anim offsets by a wide margin (about 25 cells across).
pub(super) const BUILDING_SLOT_WINDOW_SLACK: f32 = 768.0;

/// The cells of the buildings whose slot Anims the slot admission
/// (`LocalTacticalView::contains_world_point`: 360 px across, 180 px down past the
/// view) can pass, widened by [`BUILDING_SLOT_WINDOW_SLACK`].
fn building_slot_window(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    admission: super::helpers::LocalTacticalView,
) -> crate::render::cell_window::CellWindow {
    let slack = BUILDING_SLOT_WINDOW_SLACK;
    let ([left, top], [width, height]) = admission.corner_and_size();
    crate::render::cell_window::CellWindow::covering(
        crate::render::cell_window::AnchorBounds {
            left: left - 360.0 - slack,
            top: top - 180.0 - slack,
            right: left + width + 360.0 + slack,
            bottom: top + height + 180.0 + slack,
        },
        terrain.map_or_else(Default::default, |terrain| terrain.level_span()),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_building_anim_instances(
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    admission: super::helpers::LocalTacticalView,
    smooth_lighting: bool,
    objects: &mut PlannedObjects,
    order: &NativeDisplayOrder,
) {
    let (Some(runtime), Some(atlas), Some(rules)) = (
        match_state.sim_runtime.presentation(),
        match_state.match_presentation.atlases().sprite_atlas(),
        rules,
    ) else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(frame) = match_state
        .match_presentation
        .frame(&match_state.sim_runtime)
    else {
        return;
    };
    let grid = match_state.match_presentation.effects().lighting().grid();
    let local_owner =
        crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime);
    let local_owner_id = local_owner
        .as_deref()
        .and_then(|name| sim.interner().get(name));
    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let shrouded = |cell| {
        !match_state.sandbox_full_visibility()
            && local_owner_id
                .zip(cells.as_ref())
                .is_some_and(|(viewer, cells)| {
                    crate::sim::vision::cell_is_shrouded(sim.fog(), cells, viewer, cell)
                })
    };
    let axis = depth_axis(&match_state.match_presentation);
    let zoom = match_state.input.zoom_level();
    let viewport = [
        match_state.input.camera_x(),
        match_state.input.camera_y(),
        renderer.render_width(screen) as f32 / zoom,
        renderer.render_height(screen) as f32 / zoom,
    ];
    let admitted_slots = |building| admitted_slot_anims(sim, &frame, building, admission);
    // A slot Anim stands on or beside its building, so a building far off
    // the view has none to admit: its cell passes it by before any slot is
    // projected. The window is the slot admission's box
    // (`LocalTacticalView::contains_world_point`) widened by the slack.
    let slot_window = building_slot_window(sim.resolved_terrain(), admission);
    let mut anim_types = super::overlays::AnimTypeArts::new(rules, atlas);
    for building in frame.structures() {
        if !slot_window.contains(building.position.rx(), building.position.ry()) {
            debug_assert!(
                admitted_slots(building).iter().all(Option::is_none),
                "the slot window left out a building with a slot Anim in view"
            );
            continue;
        }
        let slot_anims = admitted_slots(building);
        if slot_anims.iter().all(Option::is_none) {
            continue;
        }
        let house_colors = match_state.match_presentation.effective_house_color_map();
        let owner = sim.interner().resolve(building.owner());
        let house_color = house_colors
            .get(owner)
            .copied()
            .unwrap_or(crate::rules::house_colors::NO_REMAP);
        let mut observer = building.seen.observer;
        observer.drawn_voxel = Some(false);
        // Preserve the existing slot material selector. The parent's
        // lifecycle/viewport/body visibility is not this Anim's admission;
        // its own retained Display member and hidden byte decide that.
        let material = DrawState::for_building_slot_anims(
            building,
            sim.session().binary_frame(),
            super::units::house_color_to_remap_row(house_color),
            observer,
        );
        // Retain the preexisting material visibility policy while moving
        // ordering. RESIDUAL: the Anim+199 producer is not retained
        // separately; slots take their building's material, and a fading
        // building's +178 (`building_slot_anim_ramp`).
        // This does not gate on body viewport, lifecycle or anchor shroud.
        if !material.visible {
            continue;
        }
        let draw_state = material.state;
        let fade_ramp = crate::render::draw_state::building_slot_anim_ramp(
            building,
            material.native_visual_state,
        );
        let cell = (building.position.rx(), building.position.ry());
        let tint = grid.building_body_tint_at(cell);
        let extra_light = crate::app::presentation::lighting::body_extra_light(
            building,
            rules,
            sim,
            cells.as_ref(),
        );
        let building_lift = smooth_lighting.then(|| {
            crate::render::locomotor_visual::screen_lift_px(building, frame.high_terrain_lift())
        });
        let selected_palette = crate::app::presentation::lighting::body_palette_light_with_smooth(
            grid,
            cell,
            extra_light,
            building_lift,
        );
        emit_building_anims(
            objects,
            order,
            atlas,
            rules.art(),
            Some(rules),
            sim.interner().resolve(building.type_ref()),
            house_color,
            Some(house_colors),
            tint,
            selected_palette,
            grid,
            cell,
            sim,
            &frame,
            local_owner_id,
            building,
            &slot_anims,
            &mut anim_types,
            &|id| anim_colour_word(Some(rules), sim, &frame, cells.as_ref(), &shrouded, id),
            axis.origin_y,
            axis.world_height,
            viewport,
            draw_state,
            fade_ramp,
            match_state
                .match_presentation
                .in_game_options()
                .detail_level as i32,
        );
    }
}

/// `BuildingClass::DrawIt` adds `ZShapePointMove=` to the BUILDNGZ origin
/// except during Construction or Selling (`0x0043D6DB..0x0043D712`). Phobos
/// `ZShapePointMove.OnBuildup=` (`0x43D6E5`, Apply `0x43D6EF`, Skip
/// `0x43D712`) keeps the origin for those two missions, under the runtime
/// Phobos switch.
fn building_zshape_point_move(
    entity: &crate::app::presentation::frame::ObjectRecord,
    art: Option<&crate::rules::art_data::ArtEntry>,
    phobos: bool,
) -> (i32, i32) {
    let on_buildup = phobos && art.is_some_and(|art| art.z_shape_point_move_on_buildup);
    if (entity.building_up() || entity.building_down()) && !on_buildup {
        (0, 0)
    } else {
        art.map_or((0, 0), |art| art.z_shape_point_move)
    }
}

/// `BuildingClass::DrawIt` (`0x0043D2C1..0x0043D306`) hides all 21 slot
/// anims (Anim `+0x19D`) while the building plays its build-up backwards: a
/// sale or undeploy (Mission Selling, `0x13`) in BState 0. Native writes the
/// byte each time it draws the building, and nothing clears it before the
/// sale removes the building, so the draw itself asks the same question.
fn slot_anims_hidden_by_sale(building: &crate::app::presentation::frame::ObjectRecord) -> bool {
    building.building_down() && building.in_construction_bstate()
}

/// Building `building`'s slot Anims whose Display encounter can reach a
/// prepared parent ([`super::overlays::admitted_slot_anim`]), by slot; none
/// while a sale hides them.
fn admitted_slot_anims<'a>(
    sim: &'a crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    building: &crate::app::presentation::frame::ObjectRecord,
    admission: super::helpers::LocalTacticalView,
) -> [Option<&'a crate::sim::anim_class::AnimObject>; 21] {
    if slot_anims_hidden_by_sale(building) {
        return [None; 21];
    }
    building.building_art.anim_slots().map(|slot| {
        slot.and_then(|anim| super::overlays::admitted_slot_anim(sim, frame, anim, admission))
    })
}

/// Every one of `building`'s slot Anims, admitted or not.
#[cfg(test)]
fn every_slot_anim<'a>(
    sim: &'a crate::sim::world::Simulation,
    building: &crate::app::presentation::frame::ObjectRecord,
) -> [Option<&'a crate::sim::anim_class::AnimObject>; 21] {
    building
        .building_art
        .anim_slots()
        .map(|slot| slot.and_then(|anim| sim.anim(anim)))
}

fn emit_building_anims(
    objects: &mut PlannedObjects,
    order: &NativeDisplayOrder,
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    art_reg: &crate::rules::art_data::ArtRegistry,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    building_type: &str,
    house_color: HouseColorIndex,
    house_colors: Option<&crate::map::houses::HouseColorMap>,
    tint: [f32; 3],
    attached_palette: crate::render::palette_light::PaletteLight,
    light_grid: &crate::map::lighting::CellLightGrid,
    cell: (u16, u16),
    sim: &crate::sim::world::Simulation,
    presented: &crate::app::presentation::frame::PresentationFrame,
    local_owner_id: Option<crate::sim::intern::InternedId>,
    building: &crate::app::presentation::frame::ObjectRecord,
    slot_anims: &[Option<&crate::sim::anim_class::AnimObject>; 21],
    anim_types: &mut super::overlays::AnimTypeArts<'_>,
    anim_word: &dyn Fn(u64) -> u16,
    origin_y: f32,
    world_height: f32,
    viewport: [f32; 4],
    draw_state: DrawState,
    fade_ramp: u8,
    detail_level: i32,
) {
    let rules_image: &str =
        super::units::drawn_model_object(building, building_type, sim.interner(), rules)
            .map_or(building_type, |o| o.image.as_str());
    let art_entry = match art_reg.resolve_metadata_entry(building_type, rules_image) {
        Some(e) => e,
        None => return,
    };
    // Slot 9 follows the art rows: its record is read from rules
    // (`0x00464450`), so no art row names it. The turret animation in it
    // already holds the frame of the building's heading (`0x00451286`).
    for slot in art_entry
        .building_anims
        .iter()
        .map(|anim| anim.native_slot)
        .chain(std::iter::once(9))
    {
        let slot = usize::from(slot);
        let (Some(anim_id), Some(instance)) =
            (building.building_art.anim_slots()[slot], slot_anims[slot])
        else {
            continue;
        };
        let Some(parent) = order.object_draw(anim_id, SpriteEncoding::Plain) else {
            continue;
        };
        // Building's retained slot reaches DrawIt422CA0..4238AF until physical
        // release. That body gates on hidden19D, not19B or Logic membership.
        if instance.hidden_for(local_owner_id) {
            continue;
        }
        let anim_name = sim.interner().resolve(instance.type_id());
        let art = anim_types.of(instance.type_id(), anim_name);
        let Some(runtime_config) = art.config else {
            continue;
        };
        if !runtime_config.art_body_read && runtime_config.raw_shp_frame_count.is_none() {
            continue;
        }
        let phobos = rules.is_some_and(|rules| rules.phobos());
        // An explicit Phobos terrain palette can override a building's scheme.
        // Use the atlas rules for `IsVeins` and tiled variants too.
        let cell_palette =
            crate::render::sprite_atlas::building_anim_cell_drawer(Some(runtime_config), phobos);
        let scheme_drawer =
            crate::render::sprite_atlas::building_anim_scheme_drawer(Some(runtime_config));
        let player_house_color = if runtime_config.is_veins && !runtime_config.tiled {
            crate::render::sprite_atlas::local_player_scheme(
                local_owner_id,
                sim.interner(),
                house_colors,
            )
        } else {
            HouseColorIndex(0)
        };
        let (context, key_house_color) = crate::render::sprite_atlas::building_anim_palette_key(
            Some(runtime_config),
            phobos,
            rules,
            house_color,
            player_house_color,
        );
        // DrawIt's translucency selection (`0x00423061`): a building being
        // erased draws its slot anims at 50%, or 75% for `DoubleThick=`, and
        // a fading one by the `+0x178` it wrote them.
        let draw_runtime = crate::sim::anim_class::AnimDrawRuntime {
            translucency_ramp: fade_ramp,
            ..instance.draw_runtime()
        };
        let anim_frame = if slot == 9 {
            building
                .building_art
                .turret_anim_draw_frame()
                .unwrap_or(instance.runtime().current_frame)
        } else {
            instance.runtime().current_frame
        };
        let Some(flags) = super::overlays::anim_instance_flags(
            Some(runtime_config),
            instance.draw_flags(),
            // Phobos reads `AnimClass::Animation.Value` (this anim's own frame),
            // not the building's presentation turret draw frame.
            instance.runtime().current_frame,
            i32::from(art.frame_count.unwrap_or(0)),
            detail_level,
            draw_runtime,
            phobos,
            super::overlays::anim_attached_cloaked(presented, instance),
        ) else {
            continue;
        };
        let alpha = crate::rules::art_data::anim_translucency_source_alpha(flags);
        // Anim+AC is relative to this instance's current type Start. Replacement
        // copies only AC; its timer/loop state remains the new constructor's.
        let Ok(frame) = u16::try_from(anim_frame.wrapping_add(runtime_config.start)) else {
            continue;
        };
        let anim_key: ShpSpriteKey = ShpSpriteKey {
            palette_context: context,
            type_id: anim_name.to_ascii_uppercase_smolstr(),
            facing: 0,
            frame,
            house_color: key_house_color,
        };
        let anim_entry = atlas.get(&anim_key);

        // Slot construction/repositioning already converts art X/Y into
        // this Anim's retained coordinate. Consume that owner rather than
        // deriving a second coordinate from the current building body.
        let Some(coord) = presented.anim_coord(anim_id) else {
            continue;
        };
        let (screen_x, mut screen_y, anim_rx, anim_ry, _, mut lift_px) =
            super::overlays::anim_world_render_coords(coord);
        let correction = crate::render::locomotor_visual::building_terrain_correction(
            i32::from(building.position.z() as i8),
            presented.high_terrain_lift(),
        );
        screen_y -= correction as f32;
        lift_px += correction;
        // Original451988 copies the slot's ZAdjust even when it is zero;
        // the constructor's AnimType ZAdjust is not a zero-value fallback.
        let z_adjust_px = instance.z_adjust() + ANIM_DRAW_DEPTH_BIAS_PX;
        let anim_depth = apply_shape_z_adjust(
            compute_sprite_depth_params_lifted(origin_y, world_height, screen_y, lift_px),
            z_adjust_px,
            world_height,
        );

        let config = Some(runtime_config);
        // `IsVeins` and terrain palettes use the light where the animation draws.
        // Art offsets can put it on a different tile from its building. Tiling
        // changes the palette but keeps this brightness.
        let (anim_tint, palette_light) = if runtime_config.is_veins || cell_palette {
            (
                tint,
                crate::app::presentation::lighting::anim_palette_light_with_smooth(
                    light_grid,
                    (anim_rx, anim_ry),
                    config,
                    cell_palette,
                    None,
                    1000,
                    phobos,
                    attached_palette.is_smooth().then_some(lift_px),
                ),
            )
        } else if scheme_drawer {
            if runtime_config.use_normal_light {
                (
                    tint,
                    attached_palette.without_smooth().with_brightness(1000),
                )
            } else {
                crate::app::presentation::lighting::building_anim_light(
                    building,
                    tint,
                    attached_palette,
                    light_grid,
                    sim,
                    rules,
                )
            }
        } else {
            let custom_intensity = rules.map_or(0, |rules| {
                crate::app::presentation::lighting::custom_tint(building, sim, rules).1
            });
            let light = crate::app::presentation::lighting::anim_palette_light_with_smooth(
                light_grid,
                cell,
                config,
                false,
                instance.remap().as_ref(),
                1000,
                phobos,
                attached_palette
                    .is_smooth()
                    .then(|| attached_palette.smooth_lift_px()),
            );
            (
                tint,
                light.with_brightness(light.brightness().wrapping_add(custom_intensity)),
            )
        };
        // Preserve the existing body's color-word path. The shared pass
        // builder clears it independently for the later shadow.
        let policy = BlitPolicy::z_read(SpriteEncoding::Plain);
        // AnimClass::Draw's tint hook (`0x00423420`) ORs the owner's custom
        // tint (shield and AttachEffect) into the building anim's colour word
        // independently of the ShouldUseCellDrawer intensity arm.
        let custom_word = rules.map_or(0, |rules| {
            crate::app::presentation::lighting::custom_tint(building, sim, rules).0
        });
        let palette_light = palette_light.with_colour_word(anim_word(anim_id) | custom_word);
        // DrawIt422CA0 -> 4AED70 retains the Anim's Convert selector. Reducing
        // it to alpha loses the indexed palette/A lookup and packed RGB565
        // blend (spatial_oracle/building_anim_translucency). The inherited
        // cloak/effect composition is a separate, unresolved owner.
        // The shared pass builder replaces this material for the shadow.
        let (alpha, draw_state) = if flags & 6 != 0
            && anim_entry.is_some_and(|entry| {
                crate::render::sprite_atlas::source_palette_indexed(entry.source_palette)
            })
            && palette_light.rows() != 0
            && draw_state
                == (DrawState {
                    remap_row: draw_state.remap_row,
                    ..DrawState::default()
                }) {
            (
                1.0,
                DrawState::from_native_selector(draw_state.remap_row, (flags & 6) as u8),
            )
        } else {
            (alpha, draw_state)
        };
        objects.object_with(parent, |pieces| {
            super::anim_draw::anim_draw_pieces(
                atlas,
                super::anim_draw::AnimDrawInput {
                    key: &anim_key,
                    entry: anim_entry,
                    point: [screen_x, screen_y],
                    config,
                    flags,
                    lift_px,
                    axis: crate::render::batch::DepthAxis {
                        origin_y,
                        world_height,
                    },
                    viewport,
                    legacy_policy: policy.render_z,
                    bounce_drop_px: super::anim_draw::anim_bounce_drop_px(
                        sim,
                        instance,
                        [coord.x, coord.y, coord.z],
                    ),
                    extra_shadow: rules.is_none_or(|rules| !rules.phobos())
                        || config.is_none_or(|config| config.phobos_extra_shadow),
                    phobos,
                    body: SpriteInstance {
                        depth: anim_depth,
                        tint: anim_tint,
                        palette_light,
                        alpha,
                        draw_state,
                        // The anim's YDrawOffset is baked into the atlas offset, so it
                        // also rides the Z term (native `YDrawOffset + ZAdjust - 2`).
                        z_adjust: lifted_z_adjust(
                            lift_px,
                            z_adjust_px + runtime_config.y_draw_offset,
                        ),
                        z_gradient: pack_z_gradient(ZGradient::Vertical, false),
                        ..Default::default()
                    },
                },
                pieces,
            )
        });
    }
}

/// AnimClass::DrawIt's colour word for the anim `anim`
/// (`0x004233EE..0x00423630`): a building slot anim (its `+0x118`, set by
/// CreateAnimForSlot at `0x0045199B`) takes
/// [`crate::app::presentation::lighting::shp_colour_word`] of the first
/// building among the ground objects of the cell under its coordinate
/// (`0x00565730`, `0x0047C520`; off the map, the Dummy, which holds none),
/// with that cell's shroud. This building-slot path returns none for every
/// other anim; a Unit's deployment animation takes the ordinary Anim path in
/// `overlays`, where [`crate::app::presentation::lighting::phobos_deploying_anim_unit`]
/// applies Phobos' Unit branch. Phobos replaces the building block
/// through `AnimClass_Draw_TintColor` (`0x00423420`, resuming at `0x004235D3`)
/// with `GetTintColor(building, true, true, false)` plus the custom tint,
/// which `shp_colour_word` supplies. The lookup is read, not
/// executed: the oracle's rows stub the cell.
fn anim_colour_word(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    sim: &crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    shrouded: &impl Fn((u16, u16)) -> bool,
    anim: u64,
) -> u16 {
    let (Some(rules), Some(cells), Some(coord)) = (rules, cells, frame.anim_coord(anim)) else {
        return 0;
    };
    if !sim
        .anim(anim)
        .is_some_and(|object| object.is_building_anim())
    {
        return 0;
    }
    let cell = cells.lookup_world(coord.x, coord.y);
    if matches!(cell, crate::map::cell_index::NativeCellIdentity::Dummy) {
        return 0;
    }
    let (x, y) = cells.coord(cell);
    let cell = (x as u16, y as u16);
    sim.occupancy()
        .first_building_on_layer(
            cell.0,
            cell.1,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
        .and_then(|id| frame.object(id))
        .map_or(0, |building| {
            crate::app::presentation::lighting::shp_colour_word(building, sim, rules, || {
                shrouded(cell)
            })
        })
}

/// Unit73C5F0 remains the body owner when its image is a TerrainType. Only
/// the source texture and Cell Convert differ: no Terrain object, placement,
/// sorting key, or Terrain71C1B0 draw constants are introduced.
#[allow(clippy::too_many_arguments)]
fn emit_unit_terrain_body(
    input: &ShpInputs<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    type_id: &str,
    frame: u16,
    point: [f32; 2],
    placement: Option<&ShpPlacement>,
    decision: crate::render::draw_state::DrawDecision,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    order: &NativeDisplayOrder,
    output: &mut PlannedObjects,
    smooth_lighting: bool,
) {
    use crate::render::terrain_draw::TerrainPiece;
    let draw_state = decision.state;
    let Some(atlas) = input.overlay_atlas else {
        return;
    };
    // CC_Draw_Shape draws nothing for a missing or empty frame.
    let (body, shadow) = atlas.terrain_pieces(type_id, i32::from(frame));
    let Some(anchor) = body.or(shadow) else {
        return;
    };
    let Some(parent) = order.object_draw(entity.stable_id(), SpriteEncoding::Plain) else {
        return;
    };
    let runtime = input.runtime;
    let sim = &runtime.simulation;
    let grid = input.lighting;
    let Some(cells) = cells else { return };
    let coord = placement.map(|p| p.coord);
    let [x, y, z] = coord.unwrap_or([
        entity.hud.location.x,
        entity.hud.location.y,
        entity.place.world_z_leptons_off_map,
    ]);
    let physical = crate::sim::components::DriveCoord { x, y, z };
    let cell = cells.coord(crate::sim::movement::ground_pose::query_object_cell(
        cells, physical,
    ));
    let cell = (cell.0 as u16, cell.1 as u16);
    // Techno7060CC..70610A uses Cell+34 and the common/ground light+10C.
    let unit_lift_px = placement.map_or_else(
        || crate::render::locomotor_visual::screen_lift_px(entity, input.frame.high_terrain_lift()),
        |p| p.lift_px,
    );
    let palette_light = if smooth_lighting
        && !crate::app::presentation::lighting::has_non_additive_effect_light(
            entity,
            sim,
            Some(&runtime.resources.rules),
            false,
            false,
        ) {
        crate::render::palette_light::PaletteLight::cell_smooth(
            grid,
            cell,
            unit_lift_px,
            crate::render::palette_light::SMOOTH_MODE_LIFT,
        )
    } else {
        crate::render::palette_light::PaletteLight::cell(grid, cell, false)
    };
    let tint = grid.terrain_object_tint_for_type(cell, false);
    let (tint, palette_light) = crate::app::presentation::lighting::techno_effect_light(
        entity,
        tint,
        palette_light,
        sim,
        Some(&runtime.resources.rules),
        crate::app::presentation::lighting::TechnoDraw::Shape,
    );
    let depth = compute_sprite_depth_params(
        input.axis.origin_y,
        input.axis.world_height,
        ground_sort_row(
            entity,
            point[1] + anchor.offset_y + anchor.pixel_size[1],
            input.frame.high_terrain_lift(),
        ) + placement.map_or(0.0, |p| p.sort_lift_offset),
        entity.position.z(),
    );
    let world = super::foot_depth::DepthWorld {
        runtime: Some(runtime),
        frame: Some(input.frame),
    };
    let bridge_fudge = super::foot_depth::shp_unit_bridge_fudge(world, entity, coord);
    let body_z = super::foot_depth::shp_z_adjust(world, entity, coord)
        - if bridge_fudge { 16.0 } else { 0.0 };
    let shadow_z = lifted_z_adjust(
        placement.map_or_else(
            || {
                crate::render::locomotor_visual::screen_lift_px(
                    entity,
                    input.frame.high_terrain_lift(),
                )
            },
            |p| p.lift_px,
        ),
        -4,
    );
    let shadow_admitted = embedded_shp_shadow_admitted(
        sim.interner()
            .object_type(entity.type_ref(), &runtime.resources.rules),
        entity,
        placement.map(|p| p.height),
        decision,
    );
    let pieces = [
        (
            TerrainPiece::Body,
            body,
            body_z,
            if bridge_fudge {
                ZGradient::Flat
            } else {
                ZGradient::Vertical
            },
            draw_state,
        ),
        // Techno706469..7064CF clears translucency on the second-half stencil.
        (
            TerrainPiece::Shadow,
            shadow,
            shadow_z,
            ZGradient::Flat,
            DrawState::default(),
        ),
    ]
    .map(|(piece, sprite, z_adjust, gradient, material)| {
        let sprite = sprite.filter(|_| piece != TerrainPiece::Shadow || shadow_admitted)?;
        Some(ObjectPieceInstance {
            target: if sprite.page == 1 {
                ObjectTexture::TerrainShp4x(piece)
            } else {
                ObjectTexture::TerrainShp(piece)
            },
            render_z: parent.policy.render_z,
            instance: SpriteInstance {
                position: [point[0] + sprite.offset_x, point[1] + sprite.offset_y],
                size: sprite.pixel_size,
                uv_origin: sprite.uv_origin,
                uv_size: sprite.uv_size,
                depth,
                tint,
                palette_light: if piece == TerrainPiece::Shadow {
                    palette_light.with_brightness(1000)
                } else {
                    palette_light
                },
                alpha: 1.0,
                draw_state: material,
                z_adjust,
                z_gradient: pack_z_gradient(gradient, false)
                    | native_z::shp_frame_flag(sprite.extended),
                ..Default::default()
            },
        })
    });
    input.record_shape(
        entity,
        placement,
        point,
        entity.shp_body_facing,
        frame,
        pieces[0].as_ref().map(|p| &p.instance),
        pieces.iter().flatten(),
    );
    output.object(parent, pieces.into_iter().flatten());
}

pub fn resolve_object_shp_frame(
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    type_id: &str,
    entity: &crate::app::presentation::frame::ObjectRecord,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> Option<u16> {
    // The pose's body is `render_pose::body_draw_facing` at the frame's
    // committed binary frame.
    let facing = entity.pose.body;
    let runtime = match_state.sim_runtime.presentation();
    let binary_frame = runtime.map_or(0, |runtime| runtime.simulation.session().binary_frame());
    resolve_object_shp_frame_with_facing(
        runtime,
        rules,
        type_id,
        entity,
        facing,
        cells,
        binary_frame,
        match_state.match_presentation.atlases().sprite_atlas(),
    )
    .map(|(frame, _)| frame)
}

/// The types `UnitClass::Draw_Body_And_Turret @ 0x0073C5F0` reads for an
/// SHP Unit's body and turret frames.
struct ShpUnitLayout<'r> {
    /// The frame blocks, `IdleRate=` and `Turret=` the draw reads: the
    /// actual type (`+0x6C4`), or with Ares, on a water cell, its water type.
    /// Ares `UnitClass_DrawSHP_ChangeType1` (hooks `0x0073C655`, `0x0073C69D`
    /// and `0x0073C702`, Ares.dll `0x10047E80`) loads ECX from
    /// `GetUnitType10045340` in place of each `mov ecx,[ebp+0x6C4]`, and the
    /// `Turret=` test at `0x0073C725` reads that ECX.
    layout: &'r crate::rules::animation_sequence::SequenceSet,
    /// The actual type's own entry, whose turret block the stock draw places
    /// (`0x0073CCE1` reloads `+0x6C4`).
    actual: &'r crate::rules::animation_sequence::SequenceSet,
    /// The actual type's ART read: its `Facings=` buckets the body in either
    /// game, and with Ares places the turret block.
    actual_art: Option<&'r crate::rules::shp_vehicle_sequence::UnitShpReadState>,
    ares: bool,
    /// The actual type is a Tiberian Sun Limpet Drone (`IsLimpetDrone=`).
    /// Firestorm 2.0's Unit SHP draw (`0x00652EE0`) draws its body from the
    /// Stage in place of a facing and returns (`0x00652F2D` to `0x0065377F`),
    /// so no turret either; `sim::limpet::wrap_drone_stage` loops the Stage
    /// through ten frames.
    limpet_drone: bool,
}

impl<'r> ShpUnitLayout<'r> {
    fn of(
        actual: &'r crate::rules::animation_sequence::SequenceSet,
        rules: Option<&'r crate::rules::ruleset::RuleSet>,
        interner: Option<&crate::sim::intern::StringInterner>,
        entity: &crate::app::presentation::frame::ObjectRecord,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
        binary_frame: u32,
        atlas: Option<&crate::render::sprite_atlas::SpriteAtlas>,
    ) -> Self {
        use crate::rules::object_type::ObjectCategory;
        let water = interner
            .and_then(|interner| super::units::water_image_type(entity, interner, rules, cells));
        let condition = loaded_condition_shp_type(
            interner.and_then(|interner| {
                super::units::condition_image_type(entity, interner, rules, cells, binary_frame)
            }),
            atlas,
        );
        let layout = condition
            .or(water)
            .and_then(|name| rules?.animation_sequence_in_category(ObjectCategory::Vehicle, name))
            .unwrap_or(actual);
        let actual_type = rules.zip(interner).and_then(|(rules, interner)| {
            interner.object_type_in_category(entity.type_ref(), ObjectCategory::Vehicle, rules)
        });
        let actual_art = rules
            .zip(actual_type)
            .and_then(|(rules, object)| rules.unit_shp_read_state_of(object));
        Self {
            layout,
            actual,
            actual_art,
            ares: rules.is_some_and(crate::rules::ruleset::RuleSet::ares),
            limpet_drone: actual_type.is_some_and(|object| object.is_limpet_drone),
        }
    }

    /// The body image (`0x0073C5FC..0x0073C725`) for PrimaryFacing's
    /// current 16-bit facing, as the draw reads it
    /// ([`ObjectRecord::shp_body_facing`](crate::app::presentation::frame::ObjectRecord::shp_body_facing)).
    fn body_frame(&self, entity: &crate::app::presentation::frame::ObjectRecord) -> Option<u16> {
        if self.limpet_drone {
            // The +0xF8 Stage every object keeps (Firestorm's +0x84).
            return u16::try_from(entity.construction_stage_value()).ok();
        }
        let facing = entity.shp_body_facing;
        let facings = self.actual_art.map_or_else(
            || {
                self.actual
                    .get(&animation::SequenceKind::Stand)
                    .map_or(0, |def| i32::from(def.facings))
            },
            crate::rules::shp_vehicle_sequence::UnitShpReadState::facings,
        );
        let disguised = entity
            .details()
            .disguise
            .as_ref()
            .is_some_and(|disguise| disguise.is_disguised());
        animation::resolve_shp_vehicle_body_frame(
            self.layout,
            animation::shp_vehicle_facing_slot(facings, facing, disguised, self.ares),
            entity.body_frame_counter.get(),
            entity.unit_firing_counter.get(),
            entity.unit_death_counter.get(),
            // The draw asks the locomotor's Is_Moving (vt+0x10 at `0x0073C696`);
            // Kratos `UnitExtHook.cpp:434` (`0x73C69D`) bypasses that gate
            // with `TechnoStatus::StandIsMoving`.
            entity.place.moving == Some(true)
                || entity.details().stand.is_some_and(|stand| stand.moving),
            entity.foot_occupation_enabled,
        )
    }

    /// The turret block's first frame, when the layout type has `Turret=yes`:
    /// the actual type's `WalkFrames * 8` (`0x0073CCE1..0x0073CD03`), or with
    /// Ares its `WalkFrames * Facings` (`UnitClass_DrawSHP_FacingsB`).
    fn turret_start_frame(&self) -> Option<u16> {
        if self.limpet_drone {
            return None;
        }
        self.layout.shp_vehicle_turret()?;
        if self.ares {
            self.actual_art?.ares_turret_start_frame()
        } else {
            self.actual
                .shp_vehicle_turret()
                .map(|turret| turret.start_frame)
        }
    }
}

/// The draw already owns a fresh pose. Other callers still use the wrapper
/// above, which reads its own facing.
fn resolve_object_shp_frame_with_facing(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    type_id: &str,
    entity: &crate::app::presentation::frame::ObjectRecord,
    facing: u16,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    binary_frame: u32,
    atlas: Option<&crate::render::sprite_atlas::SpriteAtlas>,
) -> Option<(u16, u16)> {
    let interner = runtime.map(|runtime| runtime.simulation.interner());
    let type_id = if entity.category().is_unit() {
        interner.map_or(type_id, |interner| interner.resolve(entity.type_ref()))
    } else {
        type_id
    };
    // The drawn type is mostly the object's own, found by its id; a
    // disguise or art substitute is found by name.
    let category = entity.category().into();
    let own_type = interner.filter(|interner| interner.resolve(entity.type_ref()) == type_id);
    let sequence_set = rules.and_then(|rules| match own_type {
        Some(interner) => {
            interner.animation_sequence_in_category(entity.type_ref(), category, rules)
        }
        None => rules.animation_sequence_in_category(category, type_id),
    });
    if entity.category().is_unit()
        && entity.animation.as_ref().is_none_or(|anim_state| {
            matches!(
                anim_state.sequence(),
                animation::SequenceKind::Stand | animation::SequenceKind::Walk
            )
        })
        && let Some(actual) = sequence_set
    {
        // A retained signed/wide native layout can be outside the atlas frame
        // representation. Do not replace that failure with an infantry-facing
        // fallback, which would draw an unrelated valid frame.
        return ShpUnitLayout::of(actual, rules, interner, entity, cells, binary_frame, atlas)
            .body_frame(entity)
            .map(|frame| (frame, entity.shp_body_facing));
    }
    if let (Some((doing, stage)), Some(set)) = (entity.infantry_sprite_pose(), sequence_set) {
        // Original518D93..518DC8: Doing-1 draws Tread16 only when the
        // current CellClass+EC is Water2 and OnBridge is clear. This reads
        // live map land; it does not depend on the separate Infantry6E8 byte.
        let selected = if doing == -1 {
            let water = cells.is_some_and(|cells| {
                let cell = cells.lookup((entity.position.rx() as i16, entity.position.ry() as i16));
                cells.land_type(cell) == 2
            });
            if water && !entity.on_bridge() { 16 } else { 0 }
        } else {
            doing
        };
        let record = set.infantry_action(selected)?;
        let facing = rules
            .and_then(|rules| {
                let sim = &runtime?.simulation;
                sim.interner().object_type_in_category(
                    entity.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )
            })
            .filter(|object| object.jumpjet && !object.jumpjet_turn)
            .and(entity.place.jumpjet_target_facing)
            .unwrap_or(facing);
        // Native EAX remains signed. A negative/wide result cannot alias an
        // unrelated valid frame in the u16 SHP atlas. This is an asset boundary,
        // not evidence for native invalid-index shape-access behavior.
        return u16::try_from(animation::resolve_shp_frame(
            record,
            (facing >> 8) as u8,
            stage,
        ))
        .ok()
        .map(|frame| (frame, facing));
    }
    if let (Some(anim_state), Some(set)) = (entity.animation.as_ref(), sequence_set)
        && let Some(def) = set.get(&anim_state.sequence())
    {
        return u16::try_from(animation::resolve_shp_frame(
            def,
            (facing >> 8) as u8,
            i32::from(anim_state.frame_index()),
        ))
        .ok()
        .map(|frame| (frame, facing));
    }
    // Fallback when no sequence data was built for this type: the standing
    // block is frames 0..7, so the facing slot is the frame index. Uses the
    // same native facing table as the real path so the two cannot disagree.
    Some((animation::infantry_facing_slot((facing >> 8) as u8), facing))
}

fn drop_pod_air_image_key(
    image: &str,
    house_color: crate::rules::house_colors::HouseColorIndex,
) -> ShpSpriteKey {
    ShpSpriteKey {
        palette_context: crate::render::sprite_atlas::ShpPaletteContext::Legacy,
        type_id: image.to_ascii_uppercase_smolstr(),
        facing: 0,
        frame: 0,
        house_color,
    }
}

/// Phobos SHP hook: a custom condition image only replaces the body when the
/// atlas actually loaded frames for it; otherwise `GetImage()` is null and the
/// previous body/WaterImage stays.
fn loaded_condition_shp_type<'a>(
    condition: Option<&'a str>,
    atlas: Option<&crate::render::sprite_atlas::SpriteAtlas>,
) -> Option<&'a str> {
    condition.filter(|name| atlas.is_none_or(|atlas| atlas.object_shp_frame_count(name).is_some()))
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    #[test]
    fn missing_condition_shp_keeps_the_previous_image() {
        let mut atlas =
            crate::render::sprite_atlas::SpriteAtlas::from_test_entries(Default::default());
        atlas.set_object_shp_frame_count_for_test("ALT", 32);
        assert_eq!(
            super::loaded_condition_shp_type(Some("ALT"), Some(&atlas)),
            Some("ALT")
        );
        assert_eq!(
            super::loaded_condition_shp_type(Some("MISSING"), Some(&atlas)),
            None,
            "an unloaded custom type falls back to the previous body"
        );
        assert_eq!(
            super::loaded_condition_shp_type(Some("MISSING"), None),
            Some("MISSING"),
            "no atlas (screen-pick/tests) does not filter the type name"
        );
    }

    #[test]
    fn separate_turret_file_needs_a_full_shadow_half_for_its_shadow() {
        assert_eq!(super::separate_turret_shadow_frames(32), None);
        assert_eq!(super::separate_turret_shadow_frames(63), None);
        assert_eq!(super::separate_turret_shadow_frames(64), Some(64));
        assert_eq!(
            super::separate_turret_shadow_frames(66),
            Some(64),
            "frames past the admitted 64-frame layout do not move the shadow half"
        );
    }

    /// `0x0073CCF4` draws the frame four steps past the heading's bucket and
    /// wraps inside the ring.
    #[test]
    fn an_shp_unit_turret_draws_four_frames_clockwise_of_its_bucket() {
        assert_eq!(super::shp_turret_frame(176, 0), 180, "heading 0");
        assert_eq!(super::shp_turret_frame(176, 128 * 256), 196, "heading 180");
        assert_eq!(
            super::shp_turret_frame(176, 248 * 256),
            179,
            "the last bucket wraps to the ring's fourth frame"
        );
    }

    /// Ares `UnitClass_DrawSHP_FacingsA`/`FacingsB` (`0x0073C613`,
    /// `0x0073CD01`): a 16-facing turreted SHP Unit draws its body in the
    /// facing's sixteenth and its turret block at `WalkFrames * Facings`.
    /// Stock draws bucket 0 for any count but 8, and the turret at
    /// `WalkFrames * 8`.
    #[test]
    fn ares_draws_a_sixteen_facing_shp_unit_and_its_turret_block() {
        use crate::map::entities::EntityCategory;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::game_entity::GameEntity;

        let entity = GameEntity::test_default_of_category(
            1,
            "TANK",
            "Americans",
            0,
            0,
            EntityCategory::Unit,
        );
        let interner = crate::sim::intern::test_interner();
        let record = ObjectRecord::of_test_with_body_facing(
            &entity,
            crate::sim::movement::FacingClass::new(0x1000, 0),
        );
        let art = IniFile::from_str("[TANK]\nVoxel=no\nFacings=16\nWalkFrames=4\n");
        let draw = |ares_key: &str| {
            let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
                &IniFile::from_str(&format!(
                    "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nTurret=yes\n{ares_key}"
                )),
                &art,
            )
            .unwrap();
            rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
            let layout = super::ShpUnitLayout::of(
                rules.animation_sequence("TANK").unwrap(),
                Some(&rules),
                Some(&interner),
                &record,
                None,
                0,
                None,
            );
            (
                rules.ares(),
                layout.body_frame(&record),
                layout.turret_start_frame(),
            )
        };
        assert_eq!(draw(""), (false, Some(0), Some(32)));
        // `(((0x1000 + 0x2000) >> 11) + 1) >> 1` is bucket 3 of four frames.
        assert_eq!(draw("ImmuneToAbduction=yes\n"), (true, Some(12), Some(64)));
    }

    /// A Kratos Stand that moves with its master draws its walk although its
    /// own locomotor stands still.
    #[test]
    fn a_stand_that_moves_with_its_master_draws_its_walk() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::kratos_attach_effect::KratosAeStand;
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::kratos_attach_effect::KratosAeStandLink;
        use crate::sim::movement::locomotor::LocomotorState;

        let mut entity = GameEntity::test_default(1, "TANK", "Americans", 0, 0);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
        let interner = crate::sim::intern::test_interner();
        let art = IniFile::from_str(
            "[TANK]\nVoxel=no\nFacings=8\nWalkFrames=4\nStandingFrames=1\nStartStandFrame=40\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\n"),
            &art,
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let frame = |stand_is_moving| {
            let mut stand = entity.clone();
            stand.set_kratos_stand_link_for_test(Some(KratosAeStandLink {
                master: 2,
                master_is_spawned: false,
                stand_is_moving,
                data: KratosAeStand::default(),
            }));
            let record = ObjectRecord::of_test(&stand);
            assert_eq!(record.place.moving, Some(false));
            super::ShpUnitLayout::of(
                rules.animation_sequence("TANK").unwrap(),
                Some(&rules),
                Some(&interner),
                &record,
                None,
                0,
                None,
            )
            .body_frame(&record)
        };
        // North is the second of eight headings.
        assert_eq!([frame(false), frame(true)], [Some(41), Some(4)]);
    }

    /// Firestorm 2.0's Unit SHP draw (`0x00652F2D` to `0x0065377F`): a
    /// Limpet Drone's body is its Stage, whatever its facing, and it draws
    /// no turret.
    #[test]
    fn a_limpet_drone_draws_its_stage_and_no_turret() {
        use crate::map::entities::EntityCategory;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::game_entity::GameEntity;

        let entity = GameEntity::test_default_of_category(
            1,
            "LIMPET",
            "Americans",
            0,
            0,
            EntityCategory::Unit,
        );
        let record = ObjectRecord::of_test_with_stage_and_body_facing(
            &entity,
            7,
            crate::sim::movement::FacingClass::new(0x4000, 0),
        );
        let art = IniFile::from_str("[LIMPET]\nVoxel=no\nFacings=8\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=LIMPET\n[LIMPET]\nStrength=100\nTurret=yes\n\
                 IsLimpetDrone=yes\n",
            ),
            &art,
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let interner = crate::sim::intern::test_interner();
        let layout = super::ShpUnitLayout::of(
            rules.animation_sequence("LIMPET").unwrap(),
            Some(&rules),
            Some(&interner),
            &record,
            None,
            0,
            None,
        );
        assert_eq!(
            (layout.body_frame(&record), layout.turret_start_frame()),
            (Some(7), None)
        );
    }

    /// A building is passed by only when its cell is past the slot
    /// admission's box and the slack: one whose anchor sits 1,050 px left
    /// of the view may still hold a slot Anim the admission passes.
    #[test]
    fn a_building_near_the_view_stays_in_the_slot_window() {
        let window = super::building_slot_window(
            None,
            crate::app::presentation::instances::LocalTacticalView::from_corner_size(
                [0.0, 0.0],
                [600.0, 400.0],
            ),
        );
        // Anchor x = 30 * (10 - 44) - 30 = -1,050.
        assert!(window.contains(10, 44));
        // Anchor x = -3,330.
        assert!(!window.contains(10, 120));
    }

    use crate::app::presentation::frame::ObjectRecord;

    #[test]
    fn original_health_ratio_corpus_matches_requested_building_art_transition() {
        for row in crate::sim::health_ratio_fixture::rows() {
            assert_eq!(
                crate::sim::building_art::requested_damage_state(
                    crate::sim::combat::Health::new(row.input.current),
                    row.input.strength,
                    row.input.yellow(),
                ),
                row.output.generic_art_damaged,
                "{row:?}"
            );
        }
    }
    use crate::sim::building_art::occupied_body_frame;

    #[test]
    fn original_health_ratio_corpus_matches_completed_occupied_body_frame() {
        for row in crate::sim::health_ratio_fixture::rows() {
            for expected in &row.output.occupied_body_frames {
                assert_eq!(
                    occupied_body_frame(
                        expected.occupants,
                        row.input.current,
                        row.input.strength,
                        expected.tech_level,
                        row.input.yellow(),
                        row.input.red()
                    ),
                    expected.frame,
                    "{row:?}, {expected:?}"
                );
            }
        }
    }

    #[test]
    fn completed_garrison_body_frames_match_native_oracle() {
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/garrison_oracle/body_frame.json",
        ))
        .unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 54);
        for case in cases {
            let n = |key: &str| case[key].as_i64().unwrap();
            assert_eq!(
                occupied_body_frame(
                    n("occupants") as u32,
                    n("health") as i32,
                    2000,
                    n("tech_level") as i32,
                    0.5,
                    0.25,
                ),
                n("frame") as u16,
                "{case}"
            );
        }
    }

    #[test]
    fn a_disguise_body_is_only_the_drawn_disguise_type() {
        use crate::map::entities::EntityCategory;
        use crate::sim::cloak_disguise::DisguiseRuntime;

        let mut interner = crate::sim::intern::test_interner();
        let fake = interner.intern("FAKE");
        let mut disguise = DisguiseRuntime::new(0);
        disguise.acquire(0, Some(fake), None);
        assert!(super::shp_body_draws_disguise(
            EntityCategory::Unit,
            Some(&disguise),
            "FAKE",
            &interner
        ));
        assert!(super::shp_body_draws_disguise(
            EntityCategory::Aircraft,
            Some(&disguise),
            "fake",
            &interner
        ));
        assert!(
            !super::shp_body_draws_disguise(
                EntityCategory::Unit,
                Some(&disguise),
                "MTNK",
                &interner
            ),
            "a water image or UnloadingClass replacement is not the disguise body"
        );
        assert!(
            !super::shp_body_draws_disguise(
                EntityCategory::Infantry,
                Some(&disguise),
                "FAKE",
                &interner
            ),
            "Infantry has no TechnoClass_DrawShape disguise-tint context"
        );
        assert!(!super::shp_body_draws_disguise(
            EntityCategory::Unit,
            None,
            "FAKE",
            &interner
        ));
    }

    #[test]
    fn drop_pod_air_image_key_uppercases_mixed_case_image_names() {
        let key =
            super::drop_pod_air_image_key("PodArt", crate::rules::house_colors::HouseColorIndex(0));
        assert_eq!(key.type_id.as_str(), "PODART");
        assert_eq!(key.facing, 0);
        assert_eq!(key.frame, 0);
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_anim_tests.rs"]
mod building_anim_tests;

#[cfg(test)] // shared by test groups
#[path = "building_anim_translucency_gpu_tests.rs"]
mod building_anim_translucency_gpu_tests;
#[cfg(test)]
pub(crate) use building_anim_translucency_gpu_tests::{PLANT_OWNER, SlotScene};

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_anim_detail_tests.rs"]
mod building_anim_detail_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "anim_detail_delay_tests.rs"]
mod anim_detail_delay_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_sale_draw_tests.rs"]
mod building_sale_draw_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "factory_door_tests.rs"]
mod factory_door_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "infantry_air_shadow_tests.rs"]
mod infantry_air_shadow_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "infantry_motion_tests.rs"]
mod infantry_motion_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "embedded_shadow_tests.rs"]
mod embedded_shadow_tests;
