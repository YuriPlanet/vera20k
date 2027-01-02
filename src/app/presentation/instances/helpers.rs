//! Shared helpers for instance builders — depth sorting, visibility.
//!
//! These utilities are used by the unit, SHP, and overlay instance builders.
//! Split from `presentation::instances` to keep files under the 600-line limit.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::PlatformState;
#[cfg(any(test, feature = "test-support"))]
pub use crate::app::match_runtime::tactical_queries::tactical_entity_encounter_order;
#[cfg(test)]
use crate::app::match_runtime::tactical_queries::{
    object_shown_to_local_owner, translucent_fog_conceals,
};
pub(crate) use crate::app::match_runtime::tactical_queries::{
    cell_revealed, translucent_fog_conceals_cell,
};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::frame::ObjectRecord;
use crate::app::presentation::render::draw_plan_lowering::ObjectTexture;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::PresentationMatch;
use crate::app::renderer_state::RendererState;
#[cfg(test)]
use crate::map::entities::EntityCategory;
use crate::map::terrain;
use crate::render::batch::DepthAxis;
use crate::render::native_z;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::sim::intern::InternedId;
use crate::sim::vision::FogState;
use crate::ui::game_screen::GameScreen;

/// Drawing and screen selection share lifecycle/DrawState admission, but an
/// object's pixels may cross the shroud frontier before its anchor does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TacticalEntityPurpose {
    Drawing,
    /// Health bars and other class extras draw separately from the body.
    Extras,
    /// The selectable list (`TacticalClass::AddSelectable @ 0x006D9EF0`).
    ScreenSelection,
}

/// The viewer's relationship with one owner is the same for every object
/// in this picture. Detection still depends on the individual object.
#[derive(Clone, Copy)]
pub(crate) struct ObserverHouse {
    observer_view: bool,
    viewer: Option<InternedId>,
    allied: bool,
    mutual: bool,
    player: bool,
    shows_disguise: bool,
}

impl ObserverHouse {
    pub(crate) fn read(
        sim: crate::sim::world::ClientWorld<'_>,
        viewer: Option<InternedId>,
        owner: InternedId,
        _rules: &crate::rules::ruleset::RuleSet,
    ) -> Self {
        let observer_view = sim.session().is_observer_view()
            || viewer.is_some_and(|id| sim.session().is_observer_house(id));
        let viewer = viewer.filter(|_| !observer_view);
        let alliances = sim.house_alliances();
        let allied = viewer.is_some_and(|id| alliances.is_allied(sim.interner(), id, owner));
        let player = !observer_view && sim.house_is_human_player(owner);
        #[cfg(not(feature = "phobos"))]
        let shows_disguise = player;
        #[cfg(feature = "phobos")]
        let shows_disguise = {
            use crate::rules::phobos_shields::AffectedHouse;
            let flags = _rules.phobos_draw_globals().disguise_blinking_visibility;
            // Campaign player control uses the owner and ally bits directly.
            let controlled = !sim.session().game_mode_nonzero()
                && sim
                    .houses()
                    .get(&owner)
                    .is_some_and(|house| house.is_human() || house.player_control());
            if controlled {
                flags.contains(AffectedHouse::OWNER)
                    || (allied && flags.contains(AffectedHouse::ALLIES))
            } else {
                viewer.is_none_or(|id| {
                    crate::sim::combat::can_target_house(
                        flags,
                        id,
                        owner,
                        sim.houses(),
                        alliances,
                        sim.interner(),
                    )
                })
            }
        };
        Self {
            observer_view,
            viewer,
            allied,
            mutual: allied
                && viewer.is_some_and(|id| alliances.is_allied(sim.interner(), owner, id)),
            player,
            shows_disguise: observer_view || shows_disguise,
        }
    }

    pub(crate) fn observe(
        self,
        sim: crate::sim::world::ClientWorld<'_>,
        entity: &crate::sim::game_entity::GameEntity,
        rules: &crate::rules::ruleset::RuleSet,
        object: Option<&crate::rules::object_type::ObjectType>,
    ) -> crate::render::draw_state::ObserverDrawContext {
        let local_owner_id = self.viewer;
        let disguise_cell = entity
            .active_disguise()
            .and(sim.resolved_terrain())
            .map(|terrain| {
                // Presentation queries isolate Dummy and never change lockstep state.
                let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                let cell = crate::sim::movement::ground_pose::query_object_cell(
                    &cells,
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                );
                cells.coord(cell)
            });
        crate::render::draw_state::ObserverDrawContext {
            owner_is_allied: self.allied,
            owner_is_mutually_allied: self.mutual,
            observer_present: local_owner_id.is_some(),
            detects_cloak: self.observer_view
                || local_owner_id
                    .is_some_and(|observer| sim.fog().senses_object_for_house(observer, entity)),
            cloaking_stages: object.map_or(rules.general.cloaking_stages, |obj| {
                obj.cloaking_stages(rules.general.cloaking_stages)
            }),
            invisible: object.is_some_and(|obj| {
                obj.invisible
                    || (entity.category().is_structure() && obj.invisible_in_game)
            }),
            is_campaign: !sim.session().game_mode_nonzero(),
            owner_is_current_player: self.player,
            disguise_owner_visible: self.shows_disguise,
            disguise_cell_present: disguise_cell.is_some(),
            detects_disguise: (self.observer_view && disguise_cell.is_some())
                || local_owner_id
                    .zip(disguise_cell)
                    .is_some_and(|(observer, cell)| {
                        sim.fog()
                            .detects_disguise_for_house(observer, cell.0 as u16, cell.1 as u16)
                    }),
            drawn_voxel: None,
            double_thick_building: entity.category().is_structure()
                && object.is_some_and(|obj| {
                    rules
                        .art()
                        .resolve_metadata_entry(
                            sim.interner().resolve(entity.type_ref()),
                            &obj.image,
                        )
                        .is_some_and(|art| art.building_double_thick)
                }),
        }
    }
}

pub(crate) fn observer_draw_context(
    sim: crate::sim::world::ClientWorld<'_>,
    entity: &crate::sim::game_entity::GameEntity,
    viewer: Option<InternedId>,
    rules: &crate::rules::ruleset::RuleSet,
) -> crate::render::draw_state::ObserverDrawContext {
    ObserverHouse::read(sim, viewer, entity.owner(), rules).observe(
        sim,
        entity,
        rules,
        sim.interner().object_type(entity.type_ref(), rules),
    )
}

/// The actual UnitType during UnitClass::DrawIt (73CEC0).73D29C saves
/// Type,73D2C4 temporarily substitutes a Harvester's unloading type while
/// +6D1 is set, and73D3A2 restores it. Miner owns the display-image latch.
/// Simple deployment and disguise choose art and leave the actual type alone.
pub(super) fn unit_draw_type_ref(
    entity: &ObjectRecord,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> InternedId {
    let original = entity.type_ref();
    let Some(rules) = rules else { return original };
    if entity.category().is_unit()
        && interner
            .object_type(original, rules)
            .is_some_and(|object| object.harvester)
        && let Some(unloading) = entity.details().display_type_override
        && interner.object_type(unloading, rules).is_some()
    {
        unloading
    } else {
        original
    }
}

/// Unit73D2CA..73D38F dispatches on the selected type's Voxel field. The
/// original identity remains authoritative for animation, pose and lifecycle.
pub fn drawn_type_uses_voxel(
    entity: &ObjectRecord,
    type_id: &str,
    interner: &crate::sim::intern::StringInterner,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> bool {
    if type_id == interner.resolve(entity.type_ref()) {
        return entity.is_voxel();
    }
    let Some(rules) = rules else {
        return entity.is_voxel();
    };
    if rules
        .terrain_object_type_case_insensitive(type_id)
        .is_some()
    {
        return rules.art().get(type_id).is_some_and(|art| art.voxel);
    }
    rules
        .object(type_id)
        .and_then(|object| rules.art().resolve_metadata_entry(type_id, &object.image))
        .map_or(entity.is_voxel(), |art| art.voxel)
}

/// Native Building6D9920 ->43CEA0 ->43D290 submits ordinary building bodies
/// independently of top/center shroud; the existing ABuffer clips their pixels.
/// Unit73B0B0 and Infantry/Aircraft5F4B10 likewise reach their original
/// DrawIt entries without querying anchor shroud, and screen selection follows
/// them; lifecycle and DrawState still own transport/cloak admission.
/// Native controls: tools/procedural_drawing_oracle/{building_reveal,entity_reveal}.md.
pub(crate) fn tactical_entity_admission(
    purpose: TacticalEntityPurpose,
    entity: &ObjectRecord,
    local_owner_id: Option<InternedId>,
    fog: &FogState,
    ignore_visibility: bool,
    current_frame: u32,
    remap_row: u32,
    observer: crate::render::draw_state::ObserverDrawContext,
) -> Option<crate::render::draw_state::DrawDecision> {
    // AddSelectable (0x006D9EF0) tests no shroud, and the object loop
    // (0x006D8DB0) reaches a Techno's DrawIt, which registers it (UnitClass at
    // 0x0073CF6B), with no shroud test either: its FogOfWar test,
    // MapClass::IsFogged 0x005865E0, always answers no. The shroud only masks
    // the pixels, so screen selection takes what the draw takes.
    if (entity.category().is_structure() && !entity.lifecycle.object_alive())
        // Tactical6D9985..6D9996 skips the live building while its frozen
        // FoggedObjectClass is drawn by the separate4D1890 base pass.
        || (purpose != TacticalEntityPurpose::ScreenSelection
            && entity.category().is_structure()
            && !ignore_visibility
            && local_owner_id
                .is_some_and(|viewer| fog.is_object_fogged(viewer, entity.stable_id())))
        // BuildingClass::DrawIt (gamemd 0x0043D308..0x0043D316, RA2 game.exe
        // 0x0043A658..0x0043A666) skips the body even for the lamp's owner.
        || (purpose == TacticalEntityPurpose::Drawing
            && entity.structure_art().is_some_and(|art| art.invisible_in_game))
        // Unit DrawIt 73D30E skips both voxel and SHP bodies in a tube;
        // Infantry DrawIt 5190DE branches to AddSelectable at 519609.
        || (purpose == TacticalEntityPurpose::Drawing && entity.in_tube)
        // VERA: a client module's `Decoration` with `HideAnchor` hides the
        // body on this screen; it is still listed and selected.
        || (purpose == TacticalEntityPurpose::Drawing && entity.local_look().hidden)
        || entity.lifecycle.in_limbo()
        || entity.inside_transport
        // UnitClass::DrawIt returns before AddSelectable while the unit
        // deploys or undeploys (+0x6E1 / +0x6E2, 0x0073CF46..0x0073CF5C); its
        // Extras still draw (0x006D9789), so only the list leaves it out.
        // RESIDUAL (dormant, no retail rules use drop pods): InfantryClass::
        // DrawIt also skips AddSelectable for an infantry still falling by
        // DropPod locomotor (0x0051913B..0x0051928C); VERA lists it.
        || (purpose == TacticalEntityPurpose::ScreenSelection
            && entity.category().is_unit()
            && entity.unit_deploying())
    {
        return None;
    }
    let decision = crate::render::draw_state::DrawState::for_entity(
        entity,
        current_frame,
        remap_row,
        observer,
    );
    decision.visible.then_some(decision)
}

/// The current visible-object window in the same encounter order used above.
/// Retail registration rejects anchors more than 32 screen pixels outside the
/// tactical viewport. Keep that bound here so TypeSelect's screen stage and
/// held exact-type scope cannot pull objects from elsewhere on the map.
pub fn tactical_screen_entity_encounter_order(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
) -> Vec<u64> {
    tactical_bounded_entity_encounter_order(
        platform,
        renderer,
        screen,
        match_state,
        settings,
        false,
    )
}

/// Native band-box caught-anything source: render-tracked mobiles plus the
/// live building array registered in bulk without a shroud test.
pub fn tactical_band_preflight_entity_encounter_order(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
) -> Vec<u64> {
    tactical_bounded_entity_encounter_order(platform, renderer, screen, match_state, settings, true)
}

fn tactical_bounded_entity_encounter_order(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
    bulk_register_live_buildings: bool,
) -> Vec<u64> {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return Vec::new();
    };
    let local_owner = crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime);
    // Screen selection takes what the battlefield shows.
    let Some(frame) = match_state
        .match_presentation
        .frame(&match_state.sim_runtime)
    else {
        return Vec::new();
    };
    let zoom = match_state.input.zoom_level().max(f32::EPSILON);
    // RESIDUAL: the 32 pixels are `TacticalClass::AddSelectable @ 0x006D9EF0`'s,
    // for mobiles. `0x006D9CE0` first clips a building's anchor to the tactical
    // rectangle Draw passes (0x00886FA0, `0x006D45F2..0x006D461A`), so natively a
    // building just outside the view is never registered; here it is, and a click
    // at the view's edge can reach it through its anchor rather than its cell.
    let margin = 32.0 / zoom;
    // The world rectangle the battlefield shows: from the camera, the
    // frame's corner, in by the battlefield's own corner.
    let (left_px, top_px, width_px, height_px) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let left = match_state.input.camera_x() + left_px as f32 / zoom;
    let top = match_state.input.camera_y() + top_px as f32 / zoom;
    let min_x = left - margin;
    let min_y = top - margin;
    let max_x = left + width_px as f32 / zoom + margin;
    let max_y = top + height_px as f32 / zoom + margin;
    let local_owner_id = local_owner
        .as_deref()
        .and_then(|owner| sim.interner().get(owner));

    compose_tactical_screen_entity_encounter_order(
        sim,
        &frame,
        match_state.match_presentation.effects().unit_motion(),
        (min_x, min_y, max_x, max_y),
        local_owner_id,
        match_state.sandbox_full_visibility(),
        bulk_register_live_buildings,
    )
}

fn compose_tactical_screen_entity_encounter_order(
    sim: &crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    unit_motion: &crate::app::presentation::unit_motion::UnitMotion,
    bounds: (f32, f32, f32, f32),
    local_owner_id: Option<InternedId>,
    ignore_visibility: bool,
    bulk_register_live_buildings: bool,
) -> Vec<u64> {
    let (min_x, min_y, max_x, max_y) = bounds;
    // RESIDUAL (kept by the maintainer, for big battles): AddSelectable
    // (0x006D9EF0) refuses entries past 500, so with more objects in view the
    // band box and the T key's screen pass reach only the first 500 drawn.
    // VERA registers all.
    let displayed = frame
        .display_order()
        .ordered()
        .filter_map(|(_, id)| frame.object(id));
    // The band box also admits live buildings without a Display slot.
    let unregistered = bulk_register_live_buildings
        .then(|| frame.structures())
        .into_iter()
        .flatten()
        .filter(|entity| sim.display_layers().layer_of(entity.stable_id()).is_none());
    let visible = ignore_visibility || sim.viewer_is_defeated(local_owner_id);
    displayed
        .chain(unregistered)
        .filter(|entity| {
            let admitted =
                if bulk_register_live_buildings && entity.category().is_structure() {
                    entity.lifecycle.object_alive() && !entity.lifecycle.in_limbo()
                } else {
                    tactical_entity_admission(
                        TacticalEntityPurpose::ScreenSelection,
                        entity,
                        local_owner_id,
                        sim.fog(),
                        visible,
                        sim.session().binary_frame(),
                        0,
                        entity.seen.observer,
                    )
                    .is_some()
                };
            if !admitted {
                return false;
            }
            // `entity_pick::PresentedWorld::screen_position`.
            let [x, y] = unit_motion
                .painted_anchor(entity.stable_id())
                .unwrap_or_else(|| {
                    let [x, y] = entity.pose.screen;
                    [x, y - entity.pose.visual_lift]
                });
            x >= min_x && x <= max_x && y >= min_y && y <= max_y
        })
        .map(|entity| entity.stable_id())
        .collect()
}

/// Presentation buckets for retained native Display membership.
/// Air and Top retain their distinct native Display vectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntityDrawBand {
    Ground,
    Air,
    Top,
}

/// Tactical6D8F19..6D95A9 draws the Display members' registered layers, not
/// a fresh GetLayer query. Height/locomotor changes take effect here only after their
/// simulation-owned remove/submit transaction (Fly phase4CD2A0, for example).
/// Unregistered objects and layers without an entity body stream emit nothing.
pub(crate) fn layer_draw_band(
    layer: crate::sim::world::display_layers::DisplayLayer,
) -> Option<EntityDrawBand> {
    use crate::sim::world::display_layers::DisplayLayer;
    match layer {
        DisplayLayer::GROUND => Some(EntityDrawBand::Ground),
        DisplayLayer::AIR => Some(EntityDrawBand::Air),
        DisplayLayer::TOP => Some(EntityDrawBand::Top),
        _ => None,
    }
}

/// The Display's entities that draw a body, in Tactical's order, with their bands.
pub(crate) fn drawn_display_entities(
    frame: &crate::app::presentation::frame::PresentationFrame,
) -> impl Iterator<
    Item = (
        &crate::app::presentation::frame::ObjectRecord,
        EntityDrawBand,
    ),
> {
    frame
        .display_order()
        .ordered()
        .filter_map(|(layer, id)| Some((frame.object(id)?, layer_draw_band(layer)?)))
}

/// Convert the screen row an entity is *drawn* at into the row it *sorts* at.
///
/// gamemd's sort key is `renderCoords.X + renderCoords.Y` — the object's world
/// position, with the Z component structurally absent from the sum, for every
/// class that does not override the key. The row an entity is drawn at is not
/// that row: `render::locomotor_visual` lifts the projection by the entity's
/// height first, 216 px for an aircraft at stock `FlightLevel=1500`. Feeding
/// the drawn row into the depth key would sort that aircraft ~14 iso rows
/// behind its own cell, where later ground objects cover it and the terrain
/// depth buffer clips it. Adding the lift back recovers the ground row, which
/// is the screen-space image of X+Y.
///
/// `height_lift_px` is therefore exactly the term needed to recover the Z-free
/// row, with the high-terrain building lift (`high_terrain`) the entity was
/// drawn with. Grounded infantry contribute zero lift, so their drawn and
/// sort rows are identical.
pub(crate) fn ground_sort_row(
    entity: &ObjectRecord,
    drawn_row_y: f32,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> f32 {
    drawn_row_y + crate::render::locomotor_visual::height_lift_px(entity, high_terrain)
}

/// Compute depth for a sprite from screen position.
///
/// The depth value is the painter's sort key for the residual depth-sorted
/// streams (largest = furthest back = drawn first) and the flat depth of
/// draws that go through the passthrough or depth-test pipelines. The
/// Z-tested pipelines recompute their per-pixel depth from `z_adjust` /
/// `z_gradient` on the same axis (`render::native_z`), so a sort depth and a
/// native Z are directly comparable: one native Z unit is one world row.
///
/// Lower screen_y → larger depth (further from camera). The height lift is
/// taken back off so the row is the ground-projected one, exactly as every
/// native class folds `-AdjustForZ(Location.Z)` into its Z term.
pub(crate) fn compute_sprite_depth(
    presentation: &MatchPresentationState,
    screen_y: f32,
    z: u8,
) -> f32 {
    let axis = depth_axis(presentation);
    compute_sprite_depth_params(axis.origin_y, axis.world_height, screen_y, z)
}

/// The normalised depth axis of the loaded map (`DepthAxis::NONE` outside a
/// match): what `BatchRenderer::update_camera` uploads for the shaders.
pub(crate) fn depth_axis(presentation: &MatchPresentationState) -> DepthAxis {
    presentation
        .map_view().terrain_grid()
        .map(|g| DepthAxis {
            origin_y: g.origin_y,
            world_height: g.world_height,
        })
        .unwrap_or(DepthAxis::NONE)
}

/// Compute sprite depth from explicit parameters.
/// Same formula as `compute_sprite_depth` but for callers that already have
/// origin_y and world_height (avoids re-extracting them from the presentation).
pub(crate) fn compute_sprite_depth_params(
    origin_y: f32,
    world_height: f32,
    screen_y: f32,
    z: u8,
) -> f32 {
    let iso_row: f32 = screen_y + f32::from(z as i8) * terrain::HEIGHT_STEP;
    native_z::depth_for_row(iso_row, origin_y, world_height)
}

/// Depth of a sprite whose rows were drawn lifted by `lift_px` pixels, the
/// exact `AdjustForZ(Location.Z)`; the un-lifted row is the ground-projected
/// one the depth keys on.
pub(crate) fn compute_sprite_depth_params_lifted(
    origin_y: f32,
    world_height: f32,
    screen_y: f32,
    lift_px: i32,
) -> f32 {
    native_z::depth_for_row(screen_y + lift_px as f32, origin_y, world_height)
}

/// `SpriteInstance::z_adjust` for a draw lifted by an exact `AdjustForZ`
/// rather than whole levels: every native class folds `-AdjustForZ` in.
pub(crate) fn lifted_z_adjust(lift_px: i32, class_term: i32) -> f32 {
    (class_term - lift_px) as f32
}

/// VERA-only (docs/en/hd-art.md): the soft edge of a building body or bib
/// drawn as `body` from an HD page, as one more instance. The body stores its
/// Z, so it is cut hard where it covers half a pixel; its edge draws after its
/// shadow, without storing Z, by what it covers of the pixels outside
/// ([`FX_EDGE`](crate::render::draw_state::FX_EDGE)). None for a body that is
/// see-through itself.
pub(super) fn soft_edge(
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    target: ObjectTexture,
    render_z: RenderZPolicy,
    body: &crate::render::batch::SpriteInstance,
) -> Option<crate::render::batch::SpriteInstance> {
    let ObjectTexture::ShpPage(page) = target else {
        return None;
    };
    let state = &body.draw_state;
    let subpixel = state.fx_flags & crate::render::draw_state::FX_SUBPIXEL;
    if render_z != RenderZPolicy::ReadWrite
        || body.alpha != 1.0
        || state.native_selector_bits() != 0
        || state.fx_flags & !crate::render::draw_state::FX_SUBPIXEL != 0
        || state.fx_params[0] != 1.0
        || !atlas.is_hd_page(page)
    {
        return None;
    }
    let mut edge = *body;
    edge.draw_state.fx_flags = crate::render::draw_state::FX_EDGE | subpixel;
    Some(edge)
}

/// Only correct recessed pad pixels in columns covered by adjacent cliffs.
/// Moving the whole building can hide its production animation, and raising
/// the pad on flat ground can cover infantry walking past a corner.
/// Draw the correction read-only after the ordinary body so later units
/// and animations still test against the original depth buffer.
pub(super) fn yard_pad_overlay(
    body: &crate::render::batch::SpriteInstance,
    fixes_original_bugs: bool,
    construction_yard: bool,
    foundation: (u16, u16),
    art: Option<&crate::rules::art_data::ArtEntry>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    (x, y): (u16, u16),
) -> Option<crate::render::batch::SpriteInstance> {
    if !fixes_original_bugs
        || !construction_yard
        || foundation != (4, 4)
        || body.z_gradient & native_z::Z_GRADIENT_ZSHAPE_FLAG == 0
        // A fade would blend a visible pad pixel twice.
        || body.draw_state.native_selector_bits() & 6 != 0
        || !art.is_some_and(|a| a.normal_z_adjust == 0 && a.z_shape_point_move == (0, 0))
    {
        return None;
    }
    let terrain = terrain?;
    let cliff = |dx, dy| {
        terrain
            .cell(x.saturating_add(dx), y.saturating_add(dy))
            .is_some_and(|cell| {
                cell.base_land_type == crate::rules::terrain_rules::LandType::Rock.as_index()
                    && (cell.template_height >= 4 || cell.render_offset_y < 0)
            })
    };
    // The two front edges project to opposite sides of the anchor. Each
    // adjacent tile spans two half-tile columns. The outermost centres are
    // four half-tiles left and right, so the ten columns start at -150 px.
    let mut columns = 0u32;
    for i in 0..4 {
        if cliff(i, 4) {
            columns |= 0b11 << i;
        }
        if cliff(4, i) {
            columns |= 0b11 << (8 - i);
        }
    }
    (columns != 0).then(|| {
        let mut overlay = *body;
        overlay.z_gradient |= columns << native_z::Z_GRADIENT_YARD_PAD_SHIFT;
        overlay
    })
}

/// Extra depth bias carried by every anim SHP draw in the original engine's
/// standard shape-depth expression, on top of the anim's own `ZAdjust=`.
pub(crate) const ANIM_DRAW_DEPTH_BIAS_PX: i32 = -2;

/// Apply a native `ZAdjust=` depth-sort bias to a computed sprite depth.
///
/// The original engine composes a draw's sort value as a cell/row base plus a
/// signed pixel bias, with the height correction subtracted — smaller value =
/// closer to the camera. Our normalized depth axis points the same way (lower
/// = closer) and the base depth already encodes the row term, so a ZAdjust of
/// N pixels maps to a depth delta of `N / world_height`. Negative ZAdjust
/// pulls the sprite toward the camera (damage fires, muzzle flashes, arrows
/// and parachutes all use negative values to draw in front).
///
/// Note: 1000 is NOT a neutral value here — that convention belongs to the
/// per-cell terrain z path, which is a separate mechanism. Neutral is 0.
pub(crate) fn apply_shape_z_adjust(depth: f32, z_adjust_px: i32, world_height: f32) -> f32 {
    (depth + z_adjust_px as f32 / world_height.max(1.0)).clamp(0.001, 0.999)
}

/// The local house VERA's translucent fog conceals other houses' unseen
/// objects from, or `None` under the retail fog or full visibility. The draw
/// plan and the tactical pickers both read it, so whatever the fog takes out
/// of the plan no pick finds.
pub(crate) fn translucent_fog_viewer(
    config: &crate::app::config::Config,
    match_state: PresentationMatch<'_>,
    sim: &crate::sim::world::Simulation,
) -> Option<InternedId> {
    crate::app::match_runtime::tactical_queries::translucent_fog_viewer_for(
        config,
        match_state.sandbox_full_visibility(),
        match_state.local_player_owner(),
        sim,
    )
}

/// `gamemd 0x00480249..0x00480290`: a defeated local house (or seated
/// lobby observer) drops `FogOfWar` blending and keeps only ground shroud.
pub(crate) fn effective_fog_of_war(
    sim: &crate::sim::world::Simulation,
    viewer: Option<InternedId>,
) -> bool {
    sim.effective_fog_of_war(viewer)
}

/// Enemy weapon projectiles and their trails are hidden under the same rule.
/// A bullet without a live source object is treated as hostile, so a stray
/// tracer cannot outline an unseen firing position.
pub(crate) fn translucent_fog_conceals_bullet(
    sim: &crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    bullet: &crate::sim::projectile::Projectile,
    coord: [i32; 3],
    local_owner: Option<&str>,
    viewer: Option<InternedId>,
    fog_of_war: bool,
) -> bool {
    let source_owner = frame
        .object(bullet.source_id())
        .map(|entity| sim.interner().resolve(entity.owner()));
    let allied = source_owner.is_some_and(|owner| {
        local_owner.is_some_and(|local| {
            crate::map::houses::is_allied_with(sim.house_alliances().as_map(), local, owner)
        })
    });
    if allied {
        return false;
    }
    let cell = lepton_cell(coord[0], coord[1]);
    translucent_fog_conceals_cell(
        viewer,
        Some(sim.fog()),
        cell.0,
        cell.1,
        fog_of_war,
        sim.resolved_terrain(),
    )
}

/// World-lepton coordinates to their map cell, clamped to the addressable
/// cell range.
pub(crate) fn lepton_cell(x: i32, y: i32) -> (u16, u16) {
    (
        (x / 256).clamp(0, i32::from(u16::MAX)) as u16,
        (y / 256).clamp(0, i32::from(u16::MAX)) as u16,
    )
}

/// `[General]` superweapon effect animations keep drawing over unseen cells:
/// these are the cinematic effects the fog must not swallow.
pub(crate) fn is_superweapon_effect_anim(
    name: &str,
    general: &crate::rules::ruleset::GeneralRules,
) -> bool {
    name.eq_ignore_ascii_case("NUKEBALL")
        || name.eq_ignore_ascii_case(&general.chrono_placement_anim)
        || name.eq_ignore_ascii_case(&general.chrono_blast_anim)
        || name.eq_ignore_ascii_case(&general.chrono_blast_dest_anim)
        || name.eq_ignore_ascii_case(&general.dominator_first_anim)
        || name.eq_ignore_ascii_case(&general.dominator_second_anim)
        || name.eq_ignore_ascii_case(&general.iron_curtain_invoke_anim)
        || name.eq_ignore_ascii_case(&general.force_shield_invoke_anim)
        || name.eq_ignore_ascii_case(&general.weather_con_bolt_explosion)
        || general
            .weather_con_clouds
            .iter()
            .any(|anim| name.eq_ignore_ascii_case(anim))
        || general
            .weather_con_bolts
            .iter()
            .any(|anim| name.eq_ignore_ascii_case(anim))
}

pub(crate) use crate::util::rect::LocalTacticalView;

/// Use the same inset and padding for object draws and local combat effects.
pub(crate) fn tactical_admission(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
) -> LocalTacticalView {
    crate::app::input::camera::local_tactical_view(
        platform,
        renderer,
        screen,
        match_state.input,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    )
}

/// Viewport frustum cull check: is the entity's bounding box visible on screen?
pub(crate) fn in_view(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
    m: f32,
) -> bool {
    x + w >= cam_x - m && x <= cam_x + sw + m && y + h >= cam_y - m && y <= cam_y + sh + m
}

/// The box a Display record's span must reach before the object loop hands
/// the record to the unit and SHP visitors: every view they admit from (the
/// battlefield the unit visitor takes, which the centring size from the
/// camera covers; the render size; the building clip), widened by the widest
/// margin either uses (the tactical view's 360 px) and by
/// [`super::shp::BUILDING_SLOT_WINDOW_SLACK`] for building art and aircraft
/// shadows. A record outside it plans nothing in either.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PassByWindow {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl PassByWindow {
    const MARGIN: f32 = 360.0 + super::shp::BUILDING_SLOT_WINDOW_SLACK;

    /// The window around `views`, each `[left, top, right, bottom]` in
    /// world pixels.
    pub(crate) fn around(views: impl IntoIterator<Item = [f32; 4]>) -> Self {
        let [left, top, right, bottom] = views.into_iter().fold(
            [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ],
            |[left, top, right, bottom], view| {
                [
                    left.min(view[0]),
                    top.min(view[1]),
                    right.max(view[2]),
                    bottom.max(view[3]),
                ]
            },
        );
        Self {
            left: left - Self::MARGIN,
            top: top - Self::MARGIN,
            right: right + Self::MARGIN,
            bottom: bottom + Self::MARGIN,
        }
    }

    /// The window of this draw: `building_view` is the SHP visitor's
    /// building clip, when it runs.
    pub(crate) fn of(
        platform: &PlatformState,
        renderer: &RendererState,
        screen: &GameScreen,
        match_state: PresentationMatch<'_>,
        settings: &RetailOptionsProfile,
        building_view: Option<crate::app::presentation::target_lines::TacticalViewport>,
    ) -> Self {
        let input = &match_state.input;
        let camera = [input.camera_x(), input.camera_y()];
        let zoom = input.zoom_level();
        let (centring_width, centring_height) = crate::app::input::camera::tactical_centring_size(
            platform,
            renderer,
            screen,
            match_state.match_presentation.sidebar_layout_spec(),
            settings,
        );
        let from_camera = |width: u32, height: u32| {
            [
                camera[0],
                camera[1],
                camera[0] + width as f32 / zoom,
                camera[1] + height as f32 / zoom,
            ]
        };
        let buildings = building_view.map(|view| {
            let [x, y] = view.camera.map(|v| v as f32);
            [x, y, x + view.clip[2] as f32, y + view.clip[3] as f32]
        });
        Self::around(
            [
                from_camera(centring_width, centring_height),
                from_camera(
                    renderer.render_width(screen),
                    renderer.render_height(screen),
                ),
            ]
            .into_iter()
            .chain(buildings),
        )
    }

    pub(crate) fn reaches_band(&self, top: f32, bottom: f32) -> bool {
        bottom >= self.top && top <= self.bottom
    }

    /// Whether `span` reaches the window.
    pub(crate) fn reaches(
        &self,
        span: crate::app::presentation::display_members::ScreenSpan,
    ) -> bool {
        span.x >= self.left && span.x <= self.right && self.reaches_band(span.top, span.bottom)
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::components::Position;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;

    #[test]
    fn a_level_below_zero_keeps_its_ground_row() {
        // Raw 0xFF is Level -1 on a terrain-deformation crater floor: drawn a
        // level lower, on the same ground row as Level 0 a level higher.
        assert_eq!(
            compute_sprite_depth_params(0.0, 1000.0, 115.0, 0xFF),
            compute_sprite_depth_params(0.0, 1000.0, 100.0, 0)
        );
    }

    #[test]
    fn only_default_shaped_construction_yards_get_the_pad_fix() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        use crate::rules::art_data::ArtRegistry;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::terrain_rules::LandType;

        let art = ArtRegistry::from_ini(&IniFile::from_str(
            "[YARD]\nFoundation=4x4\n[DEPTH]\nNormalZAdjust=-10\n[MOVED]\nZShapePointMove=30,15\n",
        ));
        let yard = art.get("YARD");
        let terrain = test_grid(16, 16, |x, y| {
            let mut tile = test_flat_cell(x, y);
            if (x, y) == (6, 3) {
                tile.base_land_type = LandType::Rock.as_index();
                tile.template_height = 4;
            }
            if (x, y) == (3, 6) {
                tile.base_land_type = LandType::Rock.as_index();
                tile.render_offset_y = -60;
            }
            tile
        });
        let normal = native_z::pack_building_z_gradient(true, true);
        let overlay = |base, on, is_yard, size, entry, cell| {
            let body = crate::render::batch::SpriteInstance {
                z_gradient: base,
                z_adjust: -2.0,
                ..Default::default()
            };
            let pad = yard_pad_overlay(&body, on, is_yard, size, entry, Some(&terrain), cell)?;
            assert_eq!(pad.z_adjust, body.z_adjust);
            Some(pad.z_gradient)
        };
        let pad = |cell| overlay(normal, true, true, (4, 4), yard, cell);
        let shift = native_z::Z_GRADIENT_YARD_PAD_SHIFT;
        assert_eq!(pad((2, 2)), Some(normal | (0b0110000110 << shift)));
        assert_eq!(pad((2, 3)), Some(normal | (0b1100000000 << shift)));
        assert_eq!(pad((3, 2)), Some(normal | (0b0000000011 << shift)));
        assert_eq!(pad((8, 8)), None, "flat ground");
        assert_eq!(pad((12, 12)), None, "map edge");
        let cell = (2, 2);
        let fading = crate::render::batch::SpriteInstance {
            z_gradient: normal,
            draw_state: crate::render::draw_state::DrawState::translucent(0),
            ..Default::default()
        };
        assert!(yard_pad_overlay(&fading, true, true, (4, 4), yard, Some(&terrain), cell).is_none());
        assert!(overlay(normal, false, true, (4, 4), yard, cell).is_none());
        assert!(overlay(normal, true, false, (4, 4), yard, cell).is_none());
        assert!(overlay(normal, true, true, (2, 2), yard, cell).is_none());
        for name in ["DEPTH", "MOVED"] {
            let custom = Some(art.get(name).expect("custom yard art"));
            assert!(overlay(normal, true, true, (4, 4), custom, cell).is_none());
        }
        for (mask, extended) in [(false, true), (true, false), (false, false)] {
            let base = native_z::pack_building_z_gradient(mask, extended);
            assert!(overlay(base, true, true, (4, 4), yard, cell).is_none());
        }
    }

    #[test]
    fn ordinary_building_admission_matches_executed_native_controls() {
        use crate::sim::combat::Health;

        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/procedural_drawing_oracle/building_reveal.json",
        ))
        .unwrap();
        let top: [u16; 2] = std::array::from_fn(|i| {
            u16::try_from(native["native_top_cell"][i].as_u64().unwrap()).unwrap()
        });
        let center: [u16; 2] = std::array::from_fn(|i| {
            u16::try_from(native["native_center_cell"][i].as_u64().unwrap()).unwrap()
        });
        // The record captures through the test interner.
        let local = crate::sim::intern::test_intern("Americans");
        let owner = crate::sim::intern::test_intern("Neutral");
        let type_id =
            crate::sim::intern::test_intern(native["physical_type"]["type_id"].as_str().unwrap());
        let mut compared = 0;
        for row in native["admission_cases"].as_array().unwrap() {
            let input = &row["input"];
            // Enabled FogOfWar snapshots are a separate lifecycle. Geometry
            // clipping belongs to the existing builders, beyond this gate.
            if input.get("is_fogged").is_some() || input.get("rectangle").is_some() {
                continue;
            }
            let mut fog = FogState::new(32, 32);
            fog.mark_visible_for_owner(local, 1, 1);
            for (cell, key) in [(top, "top_revealed"), (center, "center_revealed")] {
                if input[key].as_bool().unwrap_or(false) {
                    fog.mark_visible_for_owner(local, cell[0], cell[1]);
                }
            }
            let (building, mut hot) = GameEntity::new_at_frame_zero_for_test(
                7,
                top[0],
                top[1],
                0,
                0,
                owner,
                Health::new(100),
                type_id,
                EntityCategory::Structure,
                0,
                0,
                false,
            );
            let status = hot.status_mut_for_test();
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(input["active"].as_bool().unwrap_or(true));
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(input["limbo"].as_bool().unwrap_or(false));
            let coord = crate::sim::movement::ground_pose::position_world_coord(&building.position);
            assert_eq!(
                serde_json::json!([coord.x, coord.y, coord.z]),
                native["object_coords"]
            );
            let building = ObjectRecord::of_test_in_with_row(
                &building,
                hot,
                None,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            );
            let admitted = |purpose| {
                tactical_entity_admission(
                    purpose,
                    &building,
                    Some(local),
                    &fog,
                    false,
                    0,
                    0,
                    crate::render::draw_state::ObserverDrawContext::default(),
                )
                .is_some()
            };
            let expected = row["base_draw_called"].as_bool().unwrap();
            assert_eq!(
                admitted(TacticalEntityPurpose::Drawing),
                expected,
                "{input}"
            );
            // AddSelectable (0x006D9EF0) tests no shroud.
            assert_eq!(
                admitted(TacticalEntityPurpose::ScreenSelection),
                expected,
                "screen selection follows the draw: {input}",
            );
            compared += 1;
        }
        assert_eq!(
            compared, 6,
            "all ordinary visibility/lifecycle controls must run"
        );
    }

    #[test]
    fn shroud_pop_in_mobile_admission_matches_original_class_entries() {
        use crate::sim::combat::Health;

        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/procedural_drawing_oracle/entity_reveal.json",
        ))
        .unwrap();
        // The record captures through the test interner.
        let local = crate::sim::intern::test_intern("Americans");
        let owner = crate::sim::intern::test_intern("Neutral");
        let type_id = crate::sim::intern::test_intern("prepared-native-mobile");
        let mut compared = 0;
        for row in native["admission_cases"].as_array().unwrap() {
            let input = &row["input"];
            // Redraw scheduling and camera clipping precede/consume this
            // shared gate; their native controls do not invent entity fields.
            if input.get("redraw").is_some()
                || input.get("camera").is_some()
                || input.get("marked").is_some()
            {
                continue;
            }
            let category = match row["class_name"].as_str().unwrap() {
                "unit" => EntityCategory::Unit,
                "infantry" => EntityCategory::Infantry,
                "aircraft" => EntityCategory::Aircraft,
                other => panic!("unexpected native class {other}"),
            };
            let (mut entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
                7,
                10,
                20,
                0,
                0,
                owner,
                Health::new(100),
                type_id,
                category,
                0,
                0,
                true,
            );
            let status = hot.status_mut_for_test();
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(input["alive"].as_bool().unwrap_or(true));
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(input["limbo"].as_bool().unwrap_or(false));
            // Native fixture supplies its coordinate independently of class
            // construction; match it rather than testing Infantry's default slot.
            entity
                .position
                .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(
                    native["object_coords"][0].as_i64().unwrap().rem_euclid(256),
                ));
            entity
                .position
                .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(
                    native["object_coords"][1].as_i64().unwrap().rem_euclid(256),
                ));
            let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            assert_eq!(
                serde_json::json!([coord.x, coord.y, coord.z]),
                native["object_coords"]
            );
            let mut fog = FogState::new(32, 32);
            fog.mark_visible_for_owner(local, 1, 1);
            // Only raw native flag controls0/0x18 map to the ordinary Rust
            // unrevealed/revealed inputs. Partial0x08 is not a reveal producer.
            if input["cell_bits"].as_u64() == Some(0x08) {
                continue;
            }
            let revealed = input["cell_bits"].as_u64() == Some(0x18);
            if revealed {
                fog.mark_visible_for_owner(local, 10, 20);
            }
            let entity = ObjectRecord::of_test_in_with_row(
                &entity,
                hot,
                None,
                crate::rules::ruleset::RuleSet::empty_for_test(),
            );
            let admitted = |purpose| {
                tactical_entity_admission(
                    purpose,
                    &entity,
                    Some(local),
                    &fog,
                    false,
                    0,
                    0,
                    crate::render::draw_state::ObserverDrawContext::default(),
                )
                .is_some()
            };
            let expected = row["body_admitted"].as_bool().unwrap();
            assert_eq!(admitted(TacticalEntityPurpose::Drawing), expected, "{row}");
            assert_eq!(
                admitted(TacticalEntityPurpose::ScreenSelection),
                expected,
                "a shrouded body still registers: {row}"
            );
            compared += 1;
        }
        assert_eq!(compared, 12);
    }

    #[test]
    fn body_band_follows_retained_display_until_resubmission() {
        use crate::sim::world::Simulation;
        use crate::sim::world::display_layers::DisplayLayer;

        let mut sim = Simulation::new();
        *sim.fog_mut_for_test() = FogState::new(64, 64);
        let owner = sim.intern("Americans");
        let type_ref = sim.intern("BEAG");
        let (mut aircraft, mut hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            40,
            40,
            0,
            0,
            owner,
            crate::sim::combat::Health::new(100),
            type_ref,
            EntityCategory::Aircraft,
            0,
            5,
            true,
        );
        aircraft.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));
        aircraft.position.set_exact_z_leptons_for_test(Some(900));
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(true);
        sim.entities_mut_for_test().insert_pair((aircraft, hot));
        sim.reveal(1);
        // A headless Reveal commits no exact Z; lift the aircraft back to 900
        // and resubmit its display, as a takeoff does.
        sim.entity_mut_for_test(1)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(900));
        sim.resubmit_entity_display_for_test(1);
        assert_eq!(sim.display_layers().layer_of(1), Some(DisplayLayer::TOP));

        // Reproduce the stale-registration boundary: physical descent has
        // reached the ground, but the phase transaction has not resubmitted.
        // A fresh altitude classifier used to choose Ground and then lose the
        // body because NativeDisplayOrder correctly had no entry for this ID.
        sim.entity_mut_for_test(1)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(0));
        assert_eq!(
            sim.display_layers().layer_of(1).and_then(layer_draw_band),
            Some(EntityDrawBand::Top)
        );
        let ground = crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder::new(
            sim.display_layers().members(DisplayLayer::GROUND),
        );
        assert!(
            ground
                .object_draw(1, crate::render::tactical_draw_plan::SpriteEncoding::Voxel)
                .is_none()
        );

        // Exercise an existing real lifecycle resubmission. This establishes
        // the render consumer contract, not the still-missing landing callback.
        sim.conceal(1);
        assert_eq!(
            sim.display_layers().layer_of(1).and_then(layer_draw_band),
            None
        );
        sim.reveal(1);
        assert_eq!(
            sim.display_layers().layer_of(1).and_then(layer_draw_band),
            Some(EntityDrawBand::Ground)
        );
        let ground = crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder::new(
            sim.display_layers().members(DisplayLayer::GROUND),
        );
        assert!(
            ground
                .object_draw(1, crate::render::tactical_draw_plan::SpriteEncoding::Voxel)
                .is_some()
        );
    }

    /// VERA's translucent fog removes the A buffer's concealment, so the draw
    /// plan relies on this gate: terrain stays visible but enemy objects are
    /// withheld over unexplored ground; under FogOfWar they also need current
    /// sight. Allies always draw. Standard YR keeps explored enemies visible.
    #[test]
    fn translucent_fog_withholds_only_unseen_enemies() {
        use crate::sim::combat::Health;

        let viewer_name = "Americans";
        let viewer = crate::sim::intern::test_intern(viewer_name);
        let enemy = crate::sim::intern::test_intern("Soviet");
        let entity = |owner: InternedId| {
            GameEntity::new_at_frame_zero_for_test(
                1,
                3,
                3,
                0,
                0,
                owner,
                Health::new(100),
                crate::sim::intern::test_intern("E1"),
                EntityCategory::Unit,
                0,
                5,
                true,
            )
            .0
        };
        let enemy_entity = entity(enemy);
        let own_entity = entity(viewer);
        let conceal = |fog: &FogState, entity: &GameEntity, owner: &str, fog_of_war: bool| {
            !object_shown_to_local_owner(
                Some(viewer_name),
                Some(viewer),
                fog,
                &Default::default(),
                &entity.position,
                owner,
                fog_of_war,
                None,
            )
        };

        // Never explored: hidden in both modes; the wall path agrees.
        let fog = FogState::new(16, 16);
        assert!(conceal(&fog, &enemy_entity, "Soviet", false));
        assert!(conceal(&fog, &enemy_entity, "Soviet", true));
        assert!(!conceal(&fog, &own_entity, viewer_name, false));
        assert!(translucent_fog_conceals_cell(
            Some(viewer),
            Some(&fog),
            3,
            3,
            false,
            None
        ));

        // Explored in standard YR: enemies stay visible even without current
        // sight; this is the regression that made them vanish from lit ground.
        let mut explored = FogState::new(16, 16);
        explored.set_ground_bits_for_test(viewer, 3, 3, 0x08);
        assert!(explored.is_cell_revealed(viewer, 3, 3));
        assert!(!explored.is_cell_visible(viewer, 3, 3));
        assert!(!conceal(&explored, &enemy_entity, "Soviet", false));
        assert!(conceal(&explored, &enemy_entity, "Soviet", true));
        assert!(!translucent_fog_conceals_cell(
            Some(viewer),
            Some(&explored),
            3,
            3,
            false,
            None
        ));
        assert!(translucent_fog_conceals_cell(
            Some(viewer),
            Some(&explored),
            3,
            3,
            true,
            None
        ));

        // Current sight keeps the enemy object in both modes.
        explored.mark_visible_for_owner(viewer, 3, 3);
        assert!(!conceal(&explored, &enemy_entity, "Soviet", false));
        assert!(!conceal(&explored, &enemy_entity, "Soviet", true));
    }

    /// Under FogOfWar a live enemy building outlasts current sight until fog
    /// stamps its foundation, when its saved picture takes over; an enemy unit
    /// on the same unseen cell is withheld at once.
    #[test]
    fn a_fogged_building_stays_until_the_fog_covers_it() {
        use crate::sim::combat::Health;

        let mut sim = crate::sim::world::Simulation::new();
        let viewer = sim.intern("Americans");
        let enemy = sim.intern("Russians");
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        let object = |id, category| {
            GameEntity::new_at_frame_zero_for_test(
                id,
                3,
                3,
                0,
                0,
                enemy,
                Health::new(100),
                crate::sim::intern::test_intern("NAPOWR"),
                category,
                0,
                0,
                false,
            )
        };
        let building = sim
            .entities_mut_for_test()
            .insert_pair(object(1, EntityCategory::Structure));
        let unit = sim
            .entities_mut_for_test()
            .insert_pair(object(2, EntityCategory::Unit));
        let mut fog = FogState::new(16, 16);
        // Seen once, out of current sight now.
        fog.set_ground_bits_for_test(viewer, 3, 3, 0x08);
        *sim.fog_mut_for_test() = fog;
        let position = Position::new(3, 3, 0, None, Default::default(), Default::default());
        let hidden = |sim: &crate::sim::world::Simulation, id| {
            translucent_fog_conceals(sim, viewer, id, &position, enemy)
        };
        assert_eq!([hidden(&sim, building), hidden(&sim, unit)], [false, true]);

        sim.fog_mut_for_test()
            .set_cell_object_fogged_for_test(viewer, (3, 3), true);
        assert!(hidden(&sim, building));

        // Own and allied buildings are never concealed by FogCell stamps.
        let ally = sim.intern("French");
        sim.house_alliances_mut_for_test().insert(
            "AMERICANS".to_string(),
            std::collections::BTreeSet::from(["FRENCH".to_string()]),
        );
        let own_building = sim.entities_mut_for_test().insert_pair(
            GameEntity::new_at_frame_zero_for_test(
                3,
                3,
                3,
                0,
                0,
                viewer,
                Health::new(100),
                crate::sim::intern::test_intern("GAPOWR"),
                EntityCategory::Structure,
                0,
                0,
                false,
            ),
        );
        let allied_building = sim.entities_mut_for_test().insert_pair(
            GameEntity::new_at_frame_zero_for_test(
                4,
                3,
                3,
                0,
                0,
                ally,
                Health::new(100),
                crate::sim::intern::test_intern("GAPOWR"),
                EntityCategory::Structure,
                0,
                0,
                false,
            ),
        );
        assert!(!translucent_fog_conceals(
            &sim,
            viewer,
            own_building,
            &position,
            viewer,
        ));
        assert!(!translucent_fog_conceals(
            &sim,
            viewer,
            allied_building,
            &position,
            ally,
        ));

        // A multi-cell enemy building scouted from the south-east (anchor still
        // shrouded) stays visible while any footprint cell is explored and
        // unfogged, then hides once FogCell stamps every occupied cell.
        let (mut big, big_hot) = GameEntity::new_at_frame_zero_for_test(
            5,
            6,
            6,
            0,
            0,
            enemy,
            Health::new(100),
            crate::sim::intern::test_intern("NACNST"),
            EntityCategory::Structure,
            0,
            0,
            false,
        );
        big.seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        let big_id = sim.entities_mut_for_test().insert_pair((big, big_hot));
        let big_pos = Position::new(6, 6, 0, None, Default::default(), Default::default());
        for &(x, y) in &[(6, 6), (7, 6), (6, 7), (7, 7)] {
            sim.fog_mut_for_test()
                .set_cell_object_fogged_for_test(viewer, (x, y), true);
        }
        // Only the far SE corner is explored and unfogged; anchor (6, 6) stays shrouded.
        sim.fog_mut_for_test().set_ground_bits_for_test(viewer, 7, 7, 0x08);
        sim.fog_mut_for_test()
            .set_cell_object_fogged_for_test(viewer, (7, 7), false);
        assert!(!translucent_fog_conceals(&sim, viewer, big_id, &big_pos, enemy));
        sim.fog_mut_for_test()
            .set_cell_object_fogged_for_test(viewer, (7, 7), true);
        assert!(translucent_fog_conceals(&sim, viewer, big_id, &big_pos, enemy));

        // A defeated local house (or seated lobby observer) drops FogOfWar
        // concealment while keeping ground shroud, matching shroud_buffer.
        let mut defeated = crate::sim::house_state::HouseState::new(viewer, 0, None, true, 0, 0);
        defeated.set_is_defeated_for_test(true);
        sim.houses_mut_for_test().register(defeated);
        assert!(!hidden(&sim, unit));
        assert!(!hidden(&sim, building));
    }

    #[test]
    fn a_scout_sees_only_the_defender_in_sight_on_a_raised_gap_field() {
        use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};

        let mut sim = crate::sim::world::Simulation::new();
        let viewer = sim.intern("Russians");
        let enemy = sim.intern("Americans");
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        let terrain = (0..16).flat_map(|y| {
            (0..16).map(move |x| {
                let mut cell = ResolvedTerrainCell::clear_for_test(x, y);
                cell.level = if (x, y) == (10, 10) { 9 } else { 10 };
                cell
            })
        });
        *sim.resolved_terrain_mut_for_test() =
            Some(ResolvedTerrainGrid::from_cells(16, 16, terrain.collect()));
        let mut fog = FogState::new(16, 16);
        fog.mark_visible_for_owner(viewer, 6, 6);
        crate::sim::vision::publish_gap_generator_event(
            &mut fog,
            sim.house_alliances(),
            viewer,
            crate::sim::vision::GapGeneratorSource {
                stable_id: 0,
                owner: enemy,
                rx: 6,
                ry: 6,
                radius: 10,
            },
            true,
            false,
            sim.interner(),
            &Default::default(),
        );
        fog.mark_visible_for_owner(viewer, 6, 6);
        *sim.fog_mut_for_test() = fog;

        // The far unit's raw cell is lit. The unit on level 9 sits between
        // two shroud cells, only the second of which is lit.
        let hidden = |x, y, level| {
            let position = Position::new(x, y, level, None, Default::default(), Default::default());
            translucent_fog_conceals(&sim, viewer, 0, &position, enemy)
        };
        assert_eq!(
            [hidden(11, 11, 10), hidden(6, 6, 10), hidden(10, 10, 9)],
            [false, true, false]
        );
    }

    /// The pass-by window is the union of the views widened by its margin:
    /// a span on its edge reaches it and one a pixel past does not, and a
    /// column reaches it by either end, as an aircraft above the view does
    /// by its shadow.
    #[test]
    fn a_span_on_the_widened_views_edge_reaches_it_and_one_past_does_not() {
        use crate::app::presentation::display_members::ScreenSpan;
        let window = PassByWindow::around([[100., 50., 900., 650.], [100., 50., 1000., 600.]]);
        let margin = PassByWindow::MARGIN;
        let reaches = |x: f32, top: f32, bottom: f32| window.reaches(ScreenSpan { x, top, bottom });
        assert!(reaches(1000. + margin, 300., 300.));
        assert!(!reaches(1001. + margin, 300., 300.));
        assert!(reaches(100. - margin, 300., 300.));
        assert!(!reaches(99. - margin, 300., 300.));
        assert!(reaches(500., -2000. - margin, 50. - margin));
        assert!(!reaches(500., -2000. - margin, 49. - margin));
        assert!(reaches(500., 650. + margin, 2000. + margin));
        assert!(!reaches(500., 651. + margin, 2000. + margin));
    }

    fn fog_radar_projection() -> crate::render::radar::tracker::RadarProjectionFacts {
        crate::render::radar::tracker::RadarProjectionFacts {
            native_surface: None,
            world_origin_x: 0.0,
            world_origin_y: 0.0,
            world_width: 1024.0,
            world_height: 1024.0,
            map_offset_x: 0.0,
            map_offset_y: 0.0,
            map_pixel_w: 128.0,
            map_pixel_h: 128.0,
        }
    }

    #[test]
    fn a_map_reveal_shows_remote_mobiles_to_translucent_fog_draw_pick_and_radar() {
        use crate::app::match_runtime::tactical_queries::{
            translucent_fog_conceals_entity, translucent_fog_conceals_hostile_entity,
        };
        use crate::render::radar::visibility::{
            RadarRegistrationVisibilityFacts, build_radar_object_update,
        };
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Clear]\nBuildable=yes\n[InfantryTypes]\n0=SCOUT\n[SCOUT]\nStrength=100\n",
        ))
        .unwrap();
        let mut sim = Simulation::with_seed(5883);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let viewer = sim.intern("Player");
        let enemy = sim.intern("Other");
        sim.register_house(HouseState::new(viewer, 0, None, true, 0, 10));
        sim.register_house(HouseState::new(enemy, 1, None, false, 0, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        *sim.fog_mut_for_test() = FogState::new(32, 32);
        let unit = sim
            .spawn_object("SCOUT", "Other", 12, 12, 0, &rules)
            .unwrap();
        let check = |sim: &Simulation, hidden| {
            let entity = sim.entities().get(unit).unwrap();
            assert!(!sim.fog().is_cell_visible(viewer, 12, 12));
            assert_eq!(translucent_fog_conceals_entity(sim, viewer, entity), hidden);
            assert_eq!(
                translucent_fog_conceals_hostile_entity(sim, viewer, entity, true),
                hidden
            );
            let radar = build_radar_object_update(
                &ObjectRecord::of_test_in(entity, sim.resolved_terrain(), &rules),
                Some(viewer),
                sim.fog(),
                sim.house_alliances(),
                false,
                &sim.control_projection(),
                Some(&rules),
                Some(sim.interner()),
                fog_radar_projection(),
                None,
                None,
                true,
            );
            let RadarRegistrationVisibilityFacts::Mobile(facts) = radar.visibility else {
                panic!("expected a mobile contact");
            };
            assert_eq!(facts.shrouded, hidden);
        };
        sim.fog_mut_for_test()
            .set_ground_bits_for_test(viewer, 12, 12, 0x08);
        check(&sim, true);
        sim.set_map_explored_for_test(viewer, true, &rules);
        check(&sim, false);
        sim.set_map_explored_for_test(viewer, false, &rules);
        check(&sim, true);
    }

    #[test]
    fn defeated_viewer_keeps_fogged_live_buildings_visible_for_draw_radar_and_pick() {
        use crate::app::input::entity_pick::{PickSource, no_selection_refuses_select};
        use crate::render::radar::visibility::build_radar_object_update;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Clear]\nBuildable=yes\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Sides]\nAllied=Americans\nSoviet=Russians\n\
             [Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n\
             [BuildingTypes]\n0=GAPOWR\n\
             [GAPOWR]\nOwner=Americans,Russians\nCost=800\nTechLevel=1\nStrength=750\nSight=4\n",
        ))
        .unwrap();
        let mut sim = Simulation::with_seed(77);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let viewer = sim.intern("Americans");
        let enemy = sim.intern("Russians");
        sim.register_house(HouseState::new(viewer, 0, Some(viewer), true, 0, 10));
        sim.register_house(HouseState::new(enemy, 1, Some(enemy), false, 0, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        *sim.fog_mut_for_test() = FogState::new(32, 32);
        let bldg_id = sim
            .spawn_object("GAPOWR", "Russians", 12, 12, 0, &rules)
            .unwrap();
        sim.initialize_fog_of_war(crate::sim::world::UninitContext::new(&rules));
        sim.fog_mut_for_test()
            .set_ground_bits_for_test(viewer, 12, 12, 0x08);
        assert!(
            sim.fog().is_object_fogged(viewer, bldg_id),
            "startup fog_of_war must freeze the building in FogState"
        );

        let (entity, hot) = sim.entities().get_with_hot(bldg_id).unwrap();
        let record = ObjectRecord::of_test_in_with_row(entity, hot, sim.resolved_terrain(), &rules);
        let projection = fog_radar_projection();

        // Living viewer under FogOfWar=true: live fogged building is hidden
        // from tactical draw, radar, and no-selection pick (frozen snapshot draws).
        assert!(effective_fog_of_war(&sim, Some(viewer)));
        assert!(
            tactical_entity_admission(
                TacticalEntityPurpose::Drawing,
                &record,
                Some(viewer),
                sim.fog(),
                sim.viewer_is_defeated(Some(viewer)),
                0,
                0,
                crate::render::draw_state::ObserverDrawContext::default(),
            )
            .is_none()
        );
        let living_radar = build_radar_object_update(
            &record,
            Some(viewer),
            sim.fog(),
            sim.house_alliances(),
            false,
            &sim.control_projection(),
            Some(&rules),
            Some(sim.interner()),
            projection,
            None,
            None,
            false,
        );
        assert!(!living_radar.visibility.evaluate(true).visible);
        assert!(no_selection_refuses_select(
            entity,
            Some(sim.fog()),
            Some(viewer),
            (&sim).object_fog_active(viewer),
        ));

        // Defeated viewer (or seated observer after frame 1): FogOfWar drops,
        // so the live building draws, appears on radar, and stays pickable.
        sim.houses_mut_for_test()
            .get_mut(&viewer)
            .unwrap()
            .set_is_defeated_for_test(true);
        assert!(!effective_fog_of_war(&sim, Some(viewer)));
        assert!(
            tactical_entity_admission(
                TacticalEntityPurpose::Drawing,
                &record,
                Some(viewer),
                sim.fog(),
                sim.viewer_is_defeated(Some(viewer)),
                0,
                0,
                crate::render::draw_state::ObserverDrawContext::default(),
            )
            .is_some()
        );
        let defeated_radar = build_radar_object_update(
            &record,
            Some(viewer),
            sim.fog(),
            sim.house_alliances(),
            false,
            &sim.control_projection(),
            Some(&rules),
            Some(sim.interner()),
            projection,
            None,
            None,
            false,
        );
        assert!(defeated_radar.visibility.evaluate(true).visible);
        assert!(!no_selection_refuses_select(
            sim.entities().get(bldg_id).unwrap(),
            Some(sim.fog()),
            Some(viewer),
            (&sim).object_fog_active(viewer),
        ));
    }
}

/// The pod SHP an Infantry's DropPod flight draws. `None` inside the outer
/// option means the type cleared `DropPod.AirImage=`; the outer `None` means
/// the entity is not in a pod and keeps its normal body draw.
pub(crate) fn drop_pod_air_image<'a>(
    entity: &crate::app::presentation::frame::ObjectRecord,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    interner: &crate::sim::intern::StringInterner,
) -> Option<Option<&'a str>> {
    if !entity.category().is_infantry()
        || !entity.place.on_drop_pod
        || entity.place.flight_height <= 0
    {
        return None;
    }
    if let Some(rules) = rules
        && rules.phobos()
        && let Some(object) = rules.object(interner.resolve(entity.type_ref()))
    {
        return Some(object.phobos_drop_pod().air_image());
    }
    Some(Some("POD"))
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "building_warp_draw_tests.rs"]
mod building_warp_draw_tests;
