//! Overlay, AnimClass, and fog snapshot instance builders.
//!
//! Generates SpriteInstances for map overlays (ore/gems, bridges, terrain objects),
//! the simulation's AnimClass objects, and fog-of-war building snapshots.
//! Split from `presentation::instances` to keep files under the 600-line limit.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use smol_str::StrExt;
use std::collections::{BTreeMap, HashMap};

use crate::app::presentation::world::PresentationMatch;
use crate::map::terrain::{self, TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::SpriteInstance;
use crate::render::bridge_atlas::is_high_bridge_body_identity;
use crate::render::native_z::{self, ZGradient, pack_z_gradient};
use crate::render::overlay_atlas::{CRATE_BODY_FRAME, OverlaySpriteKey};
use crate::render::sprite_atlas::ShpSpriteKey;
use crate::render::tactical_draw_plan::{RenderZPolicy, SpriteEncoding};
use crate::rules::art_data::{AnimTypeRuntimeConfig, anim_translucency_source_alpha};
use crate::rules::house_colors::HouseColorIndex;
use crate::rules::overlay_types::OverlayTypeFlags;
use crate::rules::overlay_types::is_bridge_overlay_index;

use super::helpers::{
    ANIM_DRAW_DEPTH_BIAS_PX, LocalTacticalView, apply_shape_z_adjust, compute_sprite_depth_params,
    in_view,
};

/// Map terrain entries remain the render metadata source, but once rules-backed
/// simulation authority exists the live cell index decides whether an instance
/// still exists. This keeps loading/fallback screens static without letting a
/// destroyed runtime object remain visible forever.
#[cfg(test)]
fn terrain_object_is_render_visible(
    object: &crate::map::overlay::TerrainObject,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    authority: Option<&crate::sim::terrain_object::TerrainObjectStore>,
) -> bool {
    let (Some(rules), Some(terrain_objects)) = (rules, authority) else {
        return true;
    };
    if rules
        .terrain_object_type_case_insensitive(&object.name)
        .is_none()
    {
        return true;
    }
    let Some(stable_id) = terrain_objects.id_at((object.rx, object.ry)) else {
        return false;
    };
    terrain_objects
        .get(stable_id)
        .is_some_and(|terrain| terrain.is_live() && terrain.cell() == (object.rx, object.ry))
}

/// Body frame the native overlay draw selects for a non-bridge overlay cell.
///
/// `Crate=yes` overlays take a dedicated branch that hardcodes frame 0; every
/// other overlay draws its cell overlay-data byte directly (ore density, wall
/// `damage << 4 | connectivity`).
fn overlay_body_frame(is_crate: bool, overlay_data: u8) -> u8 {
    if is_crate {
        CRATE_BODY_FRAME
    } else {
        overlay_data
    }
}

/// The ordinary overlay pass must not own any identity whose live numeric ID
/// dispatches through native high-bridge Mark, even when layered rules rename
/// its art away from the stock BRIDGE1/2 family.
fn ordinary_overlay_accepts_identity(
    overlay_id: crate::rules::overlay_types::OverlayId,
    name: &str,
) -> bool {
    !is_high_bridge_body_identity(overlay_id, name)
}

/// `CellClass::DrawOverlay_Body @ 0x0047F6A0` returns before drawing for two
/// literal live identities (`CMP [Cell+0x44],0xA7` at `0x0047F6AC`, `0xB2` at
/// `0x0047F6B7`); retail `[OverlayTypes]` declares `USELESS` and
/// `VEINHOLEDUMMY` there.
fn body_draw_skips_live_identity(overlay_id: crate::rules::overlay_types::OverlayId) -> bool {
    matches!(overlay_id, 0xA7 | 0xB2)
}

/// Ordinary overlay bodies are SHP draws, not TMP tiles. The active path is
/// `Cell_ContentRendering @ 0x006D6D10 -> DrawOverlay_Body @ 0x0047F6A0`.
/// Every body requests 0x4E00; selector 0x00490B90's +0xBC family tests and
/// writes Z (same opaque leaf as buildings). Wall (+0x2A8) forces gradient 2
/// with `-15 * level - 2`; ordinary non-walls use DrawFlat (+0x2B3), adding
/// -15 only for upright non-rock art. Tiberium's flat branch uses gradient 0.
///
/// Sloped resources and literal legacy identity7E also select the raw
/// optional surface owned by OverlayAtlas. IsVeins/IsVeinholeMonster do
/// not disable native depth. Rubble swaps in its building's art but keeps the
/// ordinary flags-derived Z: 0047F6A0's IsRubble arm computes level,
/// gradient and DrawFlat term exactly as the ordinary arm does.
struct OverlayBodyDepth {
    render_z: RenderZPolicy,
    z_adjust: f32,
    gradient: ZGradient,
    shape: Option<crate::render::overlay_atlas::OverlayShapeRequest>,
}

fn ordinary_overlay_z(
    overlay_id: crate::rules::overlay_types::OverlayId,
    flags: Option<&OverlayTypeFlags>,
    slope: u8,
    level: u8,
) -> Option<OverlayBodyDepth> {
    let Some(flags) = flags else {
        return Some(OverlayBodyDepth {
            render_z: RenderZPolicy::None,
            z_adjust: 0.0,
            gradient: ZGradient::Flat,
            shape: None,
        });
    };
    let legacy_veins = !flags.tiberium && !flags.wall && overlay_id == 0x7E;
    let shape = if (flags.tiberium || legacy_veins) && slope != 0 {
        // Only AA1060..AA106C are native optional-shape pointers. Higher
        // slopes index unrelated globals; skip that malformed draw safely.
        if !(1..=4).contains(&slope) {
            return None;
        }
        Some(crate::render::overlay_atlas::OverlayShapeRequest {
            slope,
            offset: if legacy_veins { [30, -2] } else { [0, 0] },
        })
    } else {
        None
    };
    let (gradient, class_term) = if flags.tiberium || legacy_veins {
        (ZGradient::Flat, -2)
    } else if flags.wall {
        (ZGradient::Vertical, -2)
    } else {
        (
            if flags.draw_flat {
                ZGradient::Flat
            } else {
                ZGradient::Vertical
            },
            if flags.draw_flat || flags.is_a_rock {
                -2
            } else {
                -17
            },
        )
    };
    Some(OverlayBodyDepth {
        render_z: RenderZPolicy::ReadWrite,
        z_adjust: native_z::ground_anchored_z_adjust(i32::from(level as i8), class_term) as f32,
        gradient,
        shape,
    })
}

/// `CellClass::DrawOverlay_Body @ 0x0047F6A0`'s IsRubble arm: the cell draws
/// its recorded building type's rubble frame (`Cell+0x40`, `0x0045F160`), and
/// nothing when it has none or the type's image carries no rubble.
fn rubble_sprite_key(
    live_cell: Option<&crate::sim::overlay_grid::OverlayCell>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Option<OverlaySpriteKey> {
    let type_id = live_cell?.rubble_building_type?;
    let art = rules?.building_rubble_art(interner?.resolve(type_id))?;
    Some(crate::render::overlay_atlas::rubble_key(
        &art.shp,
        art.body_frame,
    ))
}

/// Resolve the CellClass overlay identity/data used by the tactical overlay
/// draw. Low-bridge damage and repair mutate the identity in place, so a map
/// pack entry is only the iteration anchor once live cell authority exists.
pub(super) fn overlay_render_identity(
    static_overlay_id: crate::rules::overlay_types::OverlayId,
    static_overlay_data: u8,
    live_cell: Option<&crate::sim::overlay_grid::OverlayCell>,
) -> Option<(crate::rules::overlay_types::OverlayId, u8)> {
    let Some(live_cell) = live_cell else {
        return Some((static_overlay_id, static_overlay_data));
    };
    if is_bridge_overlay_index(static_overlay_id) {
        return live_cell
            .overlay_id
            .map(|overlay_id| (overlay_id, live_cell.overlay_data));
    }
    (live_cell.overlay_id == Some(static_overlay_id))
        .then_some((static_overlay_id, live_cell.overlay_data))
}

/// Choose the display-only identity for a resource cell.
///
/// Active YR `CellClass__DrawOverlay_Body @ 0x0047F6A0` keeps the Cell's
/// overlay identity/data as resource state but selects a coordinate-derived
/// image for the resolved slope. Missing metadata/non-resource overlays keep
/// the live identity. Native-invalid slope selectors are skipped safely.
fn overlay_display_identity(
    live_overlay_id: crate::rules::overlay_types::OverlayId,
    overlay_data: u8,
    rx: u16,
    ry: u16,
    slope_type: Option<u8>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    tiberium_types: Option<&crate::rules::tiberium_type::TiberiumTypeRegistry>,
) -> Option<(crate::rules::overlay_types::OverlayId, u8)> {
    let (Some(overlay_registry), Some(tiberium_types)) = (overlay_registry, tiberium_types) else {
        return Some((live_overlay_id, overlay_data));
    };
    if slope_type.is_none()
        || !overlay_registry
            .flags(live_overlay_id)
            .is_some_and(|flags| flags.tiberium)
    {
        return Some((live_overlay_id, overlay_data));
    }

    let slope = slope_type.unwrap_or(0);
    match overlay_registry.tiberium_display_overlay_id(
        tiberium_types,
        live_overlay_id,
        rx,
        ry,
        slope,
    ) {
        Ok(display) => display.map(|display| (display, overlay_data)),
        Err(error) => {
            // Safe presentation refusal for native-invalid input. Do not
            // substitute the live image and disguise a missing binding.
            log::warn!("Cannot draw Tiberium at ({rx},{ry}): {error}");
            None
        }
    }
}

/// Borrowed inputs to the one retained dynamic-effect traversal. App startup,
/// platform windows and unrelated presentation resources are not draw inputs.
pub(crate) struct DisplayEffectInputs<'a> {
    pub unit_motion: Option<&'a crate::app::presentation::unit_motion::UnitMotion>,
    pub sim: &'a crate::sim::world::Simulation,
    /// The objects drawing reads (`presentation::frame`).
    pub frame: &'a crate::app::presentation::frame::PresentationFrame,
    pub rules: &'a crate::rules::ruleset::RuleSet,
    pub camera: [f32; 2],
    pub render_size: [u32; 2],
    pub tactical: [u32; 4],
    pub zoom: f32,
    pub axis: crate::render::batch::DepthAxis,
    /// This frame's Z-buffer row seed (`native_z::ZSeed`).
    pub z_seed: i32,
    pub atlas: Option<&'a crate::render::sprite_atlas::SpriteAtlas>,
    /// The owner's cell (`MatchPresentationState::detail`), stepped per draw.
    pub detail: &'a std::cell::RefCell<crate::app::presentation::detail::DetailState>,
    pub detail_level: u32,
    pub lighting: &'a crate::map::lighting::CellLightGrid,
    pub retained_anim_intensities: Option<&'a BTreeMap<u64, i32>>,
    pub house_colors: &'a crate::map::houses::HouseColorMap,
    pub hidden_super_anims: &'a std::collections::BTreeSet<crate::sim::anim_class::AnimId>,
    /// The local Show Hidden option (`Options+0x1F`).
    pub show_hidden: bool,
    pub local_owner: Option<crate::sim::intern::InternedId>,
    pub observe_particles: bool,
}

impl DisplayEffectInputs<'_> {
    /// The battlefield every Display member is admitted in, as gamemd
    /// admits them all in one rect (Tactical6D2140, 0xB0CE28).
    pub(crate) fn tactical_admission(&self) -> LocalTacticalView {
        LocalTacticalView::from_viewport(self.camera, self.tactical, self.zoom)
    }
}

/// Where an Anim's DrawIt draws: its admission point, cell, lift and drawn
/// coordinate. The point is in world screen pixels, before the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AnimDrawPoint {
    /// SetOwnerObject's relative coordinates follow its visible vehicle.
    owner: Option<u64>,
    pub(crate) center: [f32; 2],
    cell: (u16, u16),
    lift_px: i32,
    drawn_coord: [i32; 3],
}

/// Where Anim `id`'s Display encounter draws it, before the view test, or
/// `None` when that encounter stops first: AnimDrawIfVisible422C70 rejects
/// delay+184 before Object5F4B10's Tactical6D2140 projection gate. A frame
/// keeps it for each of its Anims
/// ([`crate::app::presentation::display_members::EffectKind::Anim`]).
pub(crate) fn anim_screen_point(
    frame: &crate::app::presentation::frame::PresentationFrame,
    anim: &crate::sim::anim_class::AnimObject,
    id: u64,
) -> Option<AnimDrawPoint> {
    if anim.runtime().delay_remaining != 0 {
        return None;
    }
    // AnimGetCoords422BE0 resolves owner-relative coordinates. Admission
    // uses the same painted point as the existing body emitter, without
    // image offsets or the parent Building's viewport/body visibility.
    let anim_coord = frame.anim_coord(id)?;
    let (center_x, mut center_y, rx, ry, _, mut lift_px) = anim_world_render_coords(anim_coord);
    if let Some(building) = anim.building_slot().and_then(|(id, _)| frame.object(id)) {
        let correction = crate::render::locomotor_visual::building_terrain_correction(
            i32::from(building.position.z() as i8),
            frame.high_terrain_lift(),
        );
        center_y -= correction as f32;
        lift_px += correction;
    }
    Some(AnimDrawPoint {
        owner: anim.owner_entity(),
        center: [center_x, center_y],
        cell: (rx, ry),
        lift_px,
        drawn_coord: [anim_coord.x, anim_coord.y, anim_coord.z],
    })
}

impl AnimDrawPoint {
    fn for_draw(
        mut self,
        motion: Option<&crate::app::presentation::unit_motion::UnitMotion>,
    ) -> Self {
        if let (Some(owner), Some(motion)) = (self.owner, motion) {
            let [dx, dy] = motion.offset(owner);
            self.center[0] += dx;
            self.center[1] += dy;
        }
        self
    }
}

/// The point Anim `id`'s Display encounter admits and draws it at, or `None`
/// when that encounter stops before the mutative DrawIt55AF60 query: the
/// [`anim_screen_point`] Tactical6D2140 admits. Whole-slot controls:
/// spatial_oracle/building_anim_detail.json.
fn anim_draw_point(
    frame: &crate::app::presentation::frame::PresentationFrame,
    anim: &crate::sim::anim_class::AnimObject,
    id: u64,
    view: LocalTacticalView,
) -> Option<AnimDrawPoint> {
    anim_screen_point(frame, anim, id).filter(|point| view.contains_world_point(point.center))
}

/// Building slot Anim `id`, when its Display encounter can reach its
/// prepared parent: [`anim_draw_point`] admits it. Slot preparation skips
/// every slot this rejects, so it only drops parents the traversal would
/// never consume.
pub(super) fn admitted_slot_anim<'a>(
    sim: &'a crate::sim::world::Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    id: u64,
    view: LocalTacticalView,
) -> Option<&'a crate::sim::anim_class::AnimObject> {
    sim.anim(id)
        .filter(|anim| anim.is_building_anim() && anim_draw_point(frame, anim, id, view).is_some())
}

/// Plan a spotlight, particle system or particle at its Display encounter;
/// the loop plans an Anim itself.
fn plan_effect_body(
    input: &DisplayEffectInputs<'_>,
    member: &crate::app::presentation::display_members::EffectMember,
    context: &super::particles::ParticleDrawContext,
    objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
    observations: &mut Option<Vec<super::particles::ParticleDrawObservation>>,
    mut stats: Option<&mut super::particles::ParticleBuildStats>,
) {
    use crate::app::presentation::display_members::EffectKind;
    let (sim, id) = (input.sim, member.id);
    match member.kind {
        EffectKind::Anim(_) => {}
        EffectKind::Spotlight(_) => {
            if let Some(&light) = input.frame.scene.spotlights.get(&id) {
                super::particles::build_spotlight_instance(
                    input, id, light, context, objects, order,
                );
            }
        }
        EffectKind::ParticleSystem(_) => {
            #[cfg(any(test, feature = "perf"))]
            let started = stats.is_some().then(crate::util::time::Instant::now);
            if let Some(system) = sim.particle_systems().get(id) {
                super::particles::build_particle_system_instance(
                    input, system, context, objects, order,
                );
            }
            #[cfg(any(test, feature = "perf"))]
            if let (Some(stats), Some(started)) = (stats, started) {
                stats.build_time += started.elapsed();
            }
            #[cfg(not(any(test, feature = "perf")))]
            let _ = &mut stats;
        }
        EffectKind::Particle(place, _) => {
            #[cfg(any(test, feature = "perf"))]
            let started = stats.is_some().then(crate::util::time::Instant::now);
            if let Some((system, particle)) = sim.particle_systems().display_particle_at(id, place)
            {
                super::particles::build_particle_instance(
                    input,
                    system,
                    particle,
                    context,
                    objects,
                    order,
                    observations,
                    stats.as_deref_mut(),
                );
            }
            #[cfg(any(test, feature = "perf"))]
            if let (Some(stats), Some(started)) = (stats, started) {
                stats.build_time += started.elapsed();
            }
        }
    }
}

/// Whether effect `member`, passed by off the view, would have planned
/// nothing: an Anim's draw point is refused, and any other kind's builder
/// plans nothing.
fn passed_by_effect_plans_nothing(
    input: &DisplayEffectInputs<'_>,
    member: &crate::app::presentation::display_members::EffectMember,
    context: &super::particles::ParticleDrawContext,
    order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
) -> bool {
    use crate::app::presentation::display_members::EffectKind;
    let id = member.id;
    if let EffectKind::Anim(_) = member.kind {
        return input.sim.anim(id).is_none_or(|anim| {
            anim_screen_point(input.frame, anim, id).is_none_or(|point| {
                !input
                    .tactical_admission()
                    .contains_world_point(point.for_draw(input.unit_motion).center)
            })
        });
    }
    let mut scratch =
        crate::app::presentation::render::draw_plan_lowering::PlannedObjects::default();
    plan_effect_body(input, member, context, &mut scratch, order, &mut None, None);
    scratch.is_empty()
}

/// Under NPatch bug fixes, hide a mind-control ring while its owner is
/// cloaked so the ring does not reveal stealth; the animation itself stays
/// active and reappears when the owner decloaks.
fn npatch_control_ring_hidden(
    anim: &crate::sim::anim_class::AnimObject,
    type_name: &str,
    frame: &crate::app::presentation::frame::PresentationFrame,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    if !rules.npatch_fixes() {
        return false;
    }
    let is_control_ring = [
        rules.mind_control.controlled_anim.as_deref(),
        rules.mind_control.perma_controlled_anim.as_deref(),
    ]
    .into_iter()
    .flatten()
    .any(|ring| ring.eq_ignore_ascii_case(type_name));
    is_control_ring
        && anim.owner_entity().is_some_and(|owner| {
            frame
                .object(owner)
                .and_then(|entity| entity.details().cloak.as_ref())
                .is_some_and(|cloak| cloak.state() != 0)
        })
}

/// Traverse dynamic effect bodies in actual Display order. Anim and particle
/// consumers share the mutative55AF60 FPS latch; grouping them by class changes
/// native admission when the unsigned minimum/buffer arithmetic wraps.
/// Prepared building slots keep their binding/light owner, but query and append
/// only at their own encounter, even when preparation produced no visible piece.
#[cfg(test)]
pub(crate) fn build_display_effect_instances(
    input: &DisplayEffectInputs<'_>,
    ground_objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    ground_order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
    prepared_building_anims: crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
) -> Option<Vec<super::particles::ParticleDrawObservation>> {
    build_display_effect_instances_with_stats(
        input,
        ground_objects,
        ground_order,
        prepared_building_anims,
        None,
    )
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn build_display_effect_instances_with_stats(
    input: &DisplayEffectInputs<'_>,
    ground_objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    ground_order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
    prepared_building_anims: crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    particle_stats: Option<&mut super::particles::ParticleBuildStats>,
) -> Option<Vec<super::particles::ParticleDrawObservation>> {
    build_display_effect_instances_with_smooth(
        input,
        ground_objects,
        ground_order,
        prepared_building_anims,
        particle_stats,
        false,
        super::MatchEffectSight::new(input.sim, false),
    )
}

pub(crate) fn build_display_effect_instances_with_smooth(
    input: &DisplayEffectInputs<'_>,
    ground_objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    ground_order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
    prepared_building_anims: crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    mut particle_stats: Option<&mut super::particles::ParticleBuildStats>,
    smooth_lighting: bool,
    effect_sight: Option<super::MatchEffectSight<'_>>,
) -> Option<Vec<super::particles::ParticleDrawObservation>> {
    // The building slot anims planned ahead, each taken at its own encounter.
    let (prepared, prepared_sprites) = prepared_building_anims.into_parts();
    let mut prepared_building_anims: BTreeMap<crate::sim::anim_class::AnimId, _> = prepared
        .into_iter()
        .map(|parent| (parent.parent.id, parent))
        .collect();
    let mut observations = input.observe_particles.then(Vec::new);
    let sim = input.sim;
    let context = super::particles::ParticleDrawContext::new(input);
    let z2 = input.zoom;
    let (cam_x, cam_y, sw, sh) = (
        input.camera[0],
        input.camera[1],
        input.render_size[0] as f32 / z2,
        input.render_size[1] as f32 / z2,
    );
    let admission = input.tactical_admission();
    let local_owner = input.local_owner;
    // Only the members this loop draws, filed once for the frame; Display
    // still supplies the order. Particles have their own AIR registrations,
    // including live bodies detached from a System.
    use crate::app::presentation::display_members::EffectKind;
    // One read of each Anim type's art, and of each house's scheme, for the
    // whole draw.
    let mut anim_types = input
        .atlas
        .map(|atlas| AnimTypeArts::new(input.rules, atlas));
    let phobos = input.rules.phobos();
    // `IsVeins` uses the local player's scheme even when visibility is unrestricted.
    let player_house_color = crate::render::sprite_atlas::local_player_scheme(
        sim.session().current_house(),
        sim.interner(),
        Some(input.house_colors),
    );
    for member in input.frame.display_members(sim).effects() {
        let stable_id = member.id;
        // Tactical_ObjectRenderingLoop6D8DB0 tests each member's place
        // before its draw: AnimDrawIfVisible422C70 and Object5F4B10 return at
        // Tactical6D2140's bounds, before DrawIt's mutative55AF60 query, and
        // the particle builders test their point first too. So a member off
        // the view is passed by on the point its frame keeps, before any
        // store is asked.
        let mut member = *member;
        if let EffectKind::Anim(Some(point)) = &mut member.kind {
            *point = point.for_draw(input.unit_motion);
        }
        let member = &member;
        let admitted = member
            .point()
            .is_some_and(|point| admission.contains_world_point(point));
        if !admitted {
            debug_assert!(
                passed_by_effect_plans_nothing(input, member, &context, ground_order),
                "effect {stable_id} was passed by but draws"
            );
            continue;
        }
        let EffectKind::Anim(Some(AnimDrawPoint {
            center: [center_x, center_y],
            cell: (rx, ry),
            lift_px,
            drawn_coord,
            ..
        })) = member.kind
        else {
            plan_effect_body(
                input,
                member,
                &context,
                ground_objects,
                ground_order,
                &mut observations,
                particle_stats.as_deref_mut(),
            );
            continue;
        };
        let Some(anim) = sim.anim(stable_id) else {
            continue;
        };
        let (Some(atlas), Some(anim_types)) = (input.atlas, anim_types.as_mut()) else {
            continue;
        };
        // Paradrop creates a retained Anim, whose GetCoords resolves its
        // owner-relative75-lepton lift. Draw it at its own Display encounter.
        // Paradrop5F5AF1 retains the canopy at Object+88. Ares10047C60
        // changes its type, and another attached effect can share its art.
        let is_parachute = anim
            .owner_entity()
            .and_then(|owner| input.frame.object(owner))
            .is_some_and(|record| record.details().parachute == Some(stable_id));
        let type_name: &str = sim.interner().resolve(anim.type_id());
        // NPatch (NPExt item 64, #2976): a control ring must not reveal a
        // cloaked victim. The ring anim itself stays; only its draw is gated,
        // so it reappears when the victim decloaks.
        if npatch_control_ring_hidden(anim, type_name, input.frame, input.rules) {
            continue;
        }
        let AnimTypeArt {
            config,
            frame_count,
            behind,
        } = anim_types.of(anim.type_id(), type_name);
        if config
            .is_some_and(|config| !config.art_body_read && config.raw_shp_frame_count.is_none())
        {
            continue;
        }
        let is_building_anim = anim.is_building_anim();
        if !crate::sim::anim_class::anim_draw_detail_visible(
            crate::sim::anim_class::AnimDrawDetailInput {
                frame_rate_below_minimum: {
                    let mut detail = input.detail.borrow_mut();
                    detail.frame_rate() < detail.minimum_frame_rate()
                },
                type_detail_level: config.map_or(0, |value| value.detail_level),
                game_detail_level: input.detail_level as i32,
                // `AnimClass::AI` rewrites a PsiWarning anim's hidden byte
                // every frame from the local player's detection.
                hidden: match config.is_some_and(|config| config.psi_warning) {
                    true => !input.frame.scene.psi_warnings_detected.contains(&stable_id),
                    // ... and the `[General] Behind=` anim's from the local
                    // Show Hidden option (`0x00423B62..0x00423B88`).
                    false if behind => !input.show_hidden,
                    // A Super's ChronoPlacement anim: the client's byte
                    // (`match_runtime::super_selection`).
                    false => {
                        anim.hidden_for(local_owner)
                            || input.hidden_super_anims.contains(&stable_id)
                    }
                },
                special_hidden: anim.draw_runtime().special_hidden,
                // `+0x374` is `ShouldFogRemove=`; the fog check below ports
                // this gate.
                type_special_hide: false,
            },
        ) {
            continue;
        }
        // AnimDrawIt423014..423026 applies the fog byte after its detail
        // queries, and only when AnimType.ShouldFogRemove is set. Defeated
        // viewers and seated observers drop FogOfWar and draw live building anims.
        if config.is_none_or(|config| config.should_fog_remove)
            && !sim.viewer_is_defeated(local_owner)
            && local_owner.is_some_and(|viewer| sim.fog().is_object_fogged(viewer, stable_id))
        {
            continue;
        }
        // Phobos `AnimClass_DrawIt_Visibility`: `VisibleTo` and
        // `RestrictVisibilityIfCloaked` per viewer. Building-slot anims take
        // the prepared-piece arm below, so the gate must run before it.
        let attached_id = anim
            .owner_entity()
            .or_else(|| anim.building_slot().map(|(building, _)| building));
        if !crate::sim::anim_class::anim_phobos_visible_to(
            anim,
            local_owner,
            local_owner.is_none(),
            input.rules,
            sim.entities(),
            sim.houses(),
            sim.house_alliances(),
            sim.interner(),
            sim.fog(),
            attached_id,
        ) {
            continue;
        }
        if is_building_anim {
            // DrawIt queries detail before hidden/image/material rejection.
            // An absent prepared piece must not suppress that query.
            if let Some(parent) = prepared_building_anims.remove(&stable_id) {
                // The copy stays: the building pass plans these pieces before
                // Display order reaches the anim, and only an encountered
                // anim draws, so its few pieces move into this plan here.
                ground_objects.push_from(&prepared_sprites, parent);
            }
            continue;
        }
        // DrawIt423055..42305D resolves every arm's source, and the HasBounce
        // ground shadow's (4233CD), as AC + AnimType.Start, just as the
        // building-slot caller.
        let start = config.map_or(0, |config| config.start);
        let Ok(frame) = u16::try_from(anim.runtime().current_frame.wrapping_add(start)) else {
            continue;
        };
        // `IsVeins` takes priority over terrain defaults and Phobos overrides.
        let cell_drawer =
            crate::render::sprite_atlas::anim_cell_drawer(config, anim.use_cell_drawer(), phobos);
        // Cell colours take priority over explicit remaps and `AltPalette`.
        // Other animations use the same scheme selection as the atlas.
        let palette_key = if cell_drawer {
            None
        } else {
            crate::render::sprite_atlas::anim_palette_key(
                anim,
                config,
                sim.interner(),
                input.house_colors,
                Some(input.rules),
                player_house_color,
            )
        };
        let remap_color = palette_key.map(|(_, color)| color);
        let palette_light = crate::app::presentation::lighting::anim_palette_light_with_smooth(
            input.lighting,
            (rx, ry),
            config,
            cell_drawer,
            anim.remap().as_ref(),
            input
                .retained_anim_intensities
                .and_then(|samples| samples.get(&stable_id))
                .copied()
                .unwrap_or(1000),
            phobos,
            smooth_lighting.then_some(lift_px),
        );
        let key = ShpSpriteKey {
            palette_context: if cell_drawer {
                crate::render::sprite_atlas::ShpPaletteContext::AnimCell
            } else if let Some((context, _)) = palette_key {
                context
            } else {
                crate::render::sprite_atlas::ShpPaletteContext::GlobalAnim
            },
            // The interner preserves the first spelling it saw. ART and
            // the atlas identify the same effect regardless of that spelling.
            type_id: type_name.to_ascii_uppercase_smolstr(),
            facing: 0,
            frame,
            house_color: if cell_drawer {
                HouseColorIndex(0)
            } else {
                remap_color.unwrap_or(HouseColorIndex(0))
            },
        };
        let entry = atlas.get(&key);
        // DrawIt422CA0's D4 instance Convert carries its palette/FC into
        // the ordinary native blitter. Sparse FC absence means ctor1000;
        // it is not a reason to choose the compatibility material.
        let instance_scheme = remap_color.is_some()
            && !cell_drawer
            && entry.is_some_and(|entry| {
                crate::render::sprite_atlas::source_palette_indexed(entry.source_palette)
            });
        let tint = if is_parachute || instance_scheme {
            [1.0; 3]
        } else {
            input.lighting.anim_tint_at((rx, ry), config)
        };
        // Phobos `AnimClass_Draw_TintColor` (`0x423420`) recognises the Unit
        // whose `DeployAnim` is this anim. Its Unit branch admits the Berserk
        // word; with `UseNormalLight=no`, `GetDeployingAnimIntensity` also
        // replaces the anim's light with the Unit's effect light.
        let deploy_unit = crate::app::presentation::lighting::phobos_deploying_anim_unit(
            anim,
            input.frame,
            input.rules,
        );
        let palette_light = match deploy_unit {
            // Phobos `DeployingAnim.UseUnitDrawer=no` leaves the animation's
            // own palette in place; `GetDeployingAnimIntensity` still runs.
            Some(unit)
                if sim
                    .interner()
                    .object_type(unit.type_ref(), input.rules)
                    .is_none_or(|object| object.deploying_anim_use_unit_drawer) =>
            {
                palette_light.with_colour_word(crate::app::presentation::lighting::shp_colour_word(
                    unit,
                    sim,
                    input.rules,
                    || false,
                ))
            }
            _ => palette_light,
        };
        let (tint, palette_light) = match deploy_unit {
            Some(unit) if config.is_none_or(|config| !config.use_normal_light) => {
                let cells = sim
                    .resolved_terrain()
                    .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
                crate::app::presentation::lighting::unit_deploy_anim_effect_light(
                    unit,
                    tint,
                    palette_light,
                    sim,
                    input.lighting,
                    cells.as_ref(),
                    input.rules,
                )
            }
            _ => (tint, palette_light),
        };
        if !crate::sim::anim_class::anim_kratos_visible_to(
            anim,
            local_owner,
            sim.interner(),
            sim.house_alliances(),
        ) {
            continue;
        }
        let Some(flags) = anim_instance_flags(
            config,
            anim.draw_flags(),
            anim.runtime().current_frame,
            i32::from(frame_count.unwrap_or(0)),
            input.detail_level as i32,
            anim.draw_runtime(),
            phobos,
            anim_attached_cloaked(input.frame, anim),
        ) else {
            continue;
        };
        // Ordinary DrawIt422CA0 -> 4AED70 carries Convert's selector into
        // the packed RGB565 blitter, rather than alpha-blending the source.
        // Original full draw controls: spatial_oracle/anim_translucency.
        let (alpha, draw_state) = if remap_color.is_none() || instance_scheme {
            (
                1.0,
                crate::render::draw_state::DrawState::from_native_selector(0, (flags & 6) as u8),
            )
        } else {
            // Remapped compatibility sources without native palette metadata
            // retain their existing material.
            (anim_translucency_source_alpha(flags), Default::default())
        };
        let (origin_y, world_height) = (input.axis.origin_y, input.axis.world_height);
        let fire_depth = super::helpers::compute_sprite_depth_params_lifted(
            origin_y,
            world_height,
            center_y,
            lift_px,
        );
        // Phobos `AnimClass_DrawIt_DrawOffset` (`0x423122`, 6 bytes replaced):
        // DrawIt's location takes the effect's accumulated
        // `Animation.DrawOffsetN` after admission, so the sort row and the
        // admission point keep the anim's own coordinate.
        let (center_x, center_y) = {
            let offset = attach_effect_draw_offset(input.frame, input.rules, anim);
            (center_x + offset[0], center_y + offset[1])
        };
        debug_assert!(!anim.terrain_attached() || anim.use_cell_drawer());
        // Prepare the ordinary body coordinate/material. The shared DrawIt
        // pass builder owns Flat's separate Z term and the optional shadow.
        let instance = SpriteInstance {
            depth: apply_shape_z_adjust(
                fire_depth,
                anim.z_adjust() + ANIM_DRAW_DEPTH_BIAS_PX,
                world_height,
            ),
            tint,
            palette_light,
            alpha,
            draw_state,
            // YDrawOffset is baked into the atlas offset, so it must also
            // ride the Z term to keep Z on the un-offset row, as natively.
            z_adjust: super::helpers::lifted_z_adjust(
                lift_px,
                anim.z_adjust() + config.map_or(0, |c| c.y_draw_offset) + ANIM_DRAW_DEPTH_BIAS_PX,
            ),
            z_gradient: crate::render::native_z::pack_z_gradient(
                if config.is_some_and(|c| c.flat) {
                    crate::render::native_z::ZGradient::Flat
                } else {
                    crate::render::native_z::ZGradient::Vertical
                },
                false,
            ),
            ..Default::default()
        };
        let surface_wake = config.is_some_and(|art| art.flat && !art.tiled)
            && anim.owner_entity().is_none()
            && type_name.eq_ignore_ascii_case(&input.rules.general.wake.name);
        if let Some(parent) = ground_order.anim_draw(anim.stable_id(), surface_wake) {
            ground_objects.object_with(parent, |pieces| {
                super::anim_draw::anim_draw_pieces(
                    atlas,
                    super::anim_draw::AnimDrawInput {
                        key: &key,
                        entry,
                        point: [center_x, center_y],
                        body: instance,
                        config,
                        flags,
                        lift_px,
                        axis: input.axis,
                        viewport: [cam_x, cam_y, sw, sh],
                        legacy_policy: parent.policy.render_z,
                        phobos,
                        bounce_drop_px: super::anim_draw::anim_bounce_drop_px(
                            sim,
                            anim,
                            drawn_coord,
                        ),
                        extra_shadow: !input.rules.phobos()
                            || config.is_none_or(|config| config.phobos_extra_shadow),
                    },
                    pieces,
                )
            });
        }
    }
    // Ares hook 0x6D9427: its particle records after the Air layer.
    #[cfg(any(test, feature = "perf"))]
    let ares_started = particle_stats
        .is_some()
        .then(crate::util::time::Instant::now);
    super::particles::build_ares_particle_draws(
        input,
        &context,
        ground_objects,
        particle_stats.as_deref_mut(),
        effect_sight,
    );
    #[cfg(any(test, feature = "perf"))]
    if let (Some(stats), Some(started)) = (particle_stats, ares_started) {
        stats.build_time += started.elapsed();
    }
    observations
}

/// Source-pixel weight one animation frame draws with.
///
/// gamemd picks a blitter family per draw from the art type's `Translucency=` /
/// `Translucent=` keys ([`crate::sim::anim_class::anim_translucency_selection`]);
/// this returns the weight the family gives the incoming sprite pixel. An art type
/// the registry does not know draws opaque, matching the resolver's own
/// no-keys result.
#[cfg(test)]
fn anim_instance_alpha(
    config: Option<&AnimTypeRuntimeConfig>,
    current_frame: i32,
    shp_frame_count: i32,
) -> f32 {
    anim_instance_alpha_with_flags(
        config,
        0,
        current_frame,
        shp_frame_count,
        2,
        crate::sim::anim_class::AnimDrawRuntime::default(),
    )
    .unwrap_or(0.0)
}

/// `AnimClass::DrawIt`'s translucency selection (`0x00423061`) as a source
/// alpha, or `None` where it skips the draw. Free anims and building slot
/// anims both draw through it.
#[cfg(test)]
pub(super) fn anim_instance_alpha_with_flags(
    config: Option<&AnimTypeRuntimeConfig>,
    base_flags: u32,
    current_frame: i32,
    shp_frame_count: i32,
    game_detail_level: i32,
    draw_runtime: crate::sim::anim_class::AnimDrawRuntime,
) -> Option<f32> {
    anim_instance_flags(
        config,
        base_flags,
        current_frame,
        shp_frame_count,
        game_detail_level,
        draw_runtime,
        false,
        false,
    )
    .map(anim_translucency_source_alpha)
}

/// Phobos `AnimClass_DrawIt_Translucency` checks its attached object through
/// `abstract_cast<TechnoClass*>` and alternates between `CloakState` 1
/// (cloaking) and 2 (cloaked) only; state 3 (uncloaking) is not cloaked there.
pub(super) fn anim_attached_cloaked(
    frame: &crate::app::presentation::frame::PresentationFrame,
    anim: &crate::sim::anim_class::AnimObject,
) -> bool {
    use crate::render::snapshot::SnapshotObject;
    let entity_id = anim
        .owner_entity()
        .or_else(|| anim.building_slot().map(|(building, _)| building));
    entity_id
        .and_then(|id| frame.object(id))
        .is_some_and(|entity| matches!(entity.cloak_state(), 1 | 2))
}

/// Keep DrawIt's selected flags for the body material and its later shadow.
pub(super) fn anim_instance_flags(
    config: Option<&AnimTypeRuntimeConfig>,
    base_flags: u32,
    current_frame: i32,
    shp_frame_count: i32,
    game_detail_level: i32,
    draw_runtime: crate::sim::anim_class::AnimDrawRuntime,
    phobos: bool,
    attached_cloaked: bool,
) -> Option<u32> {
    let phobos_translucency = phobos.then(|| {
        config.map_or(0, |config| {
            i32::from(crate::rules::art_data::phobos_anim_translucency_level(
                config,
                current_frame,
                attached_cloaked,
            ))
        })
    });
    let result = crate::sim::anim_class::anim_translucency_selection(
        crate::sim::anim_class::AnimTranslucencyInput {
            base_flags,
            forced_translucent: draw_runtime.forced_translucent || draw_runtime.kratos_translucent,
            double_thick: config.is_some_and(|value| value.double_thick),
            translucency_detail_level: config.map_or(0, |value| value.translucency_detail_level),
            // Draw-time detail is presentation state and does not enter simulation.
            game_detail_level,
            translucent_ramp: config.is_some_and(|value| value.translucent),
            current_frame,
            end_frame: config.map_or(shp_frame_count, |value| value.loaded_end(shp_frame_count)),
            explicit_translucency: config.map_or(0, |value| value.translucency),
            instance_ramp: i32::from(draw_runtime.translucency_ramp),
            phobos_translucency,
        },
    );
    result.draw.then_some(result.flags)
}

/// One Anim type's art for a draw: its runtime config, its loaded frame
/// count and whether it is the `[General] Behind=` type.
#[derive(Clone, Copy)]
pub(super) struct AnimTypeArt<'a> {
    pub(super) config: Option<&'a AnimTypeRuntimeConfig>,
    pub(super) frame_count: Option<u16>,
    pub(super) behind: bool,
}

/// Each Anim type's [`AnimTypeArt`], read once per draw: the free Anims'
/// loop and the building slots' each keep one.
pub(super) struct AnimTypeArts<'a> {
    rules: &'a crate::rules::ruleset::RuleSet,
    frame_counts: &'a HashMap<String, u16>,
    types: crate::util::lookup_hash::LookupMap<crate::sim::intern::InternedId, AnimTypeArt<'a>>,
}

impl<'a> AnimTypeArts<'a> {
    pub(super) fn new(
        rules: &'a crate::rules::ruleset::RuleSet,
        atlas: &'a crate::render::sprite_atlas::SpriteAtlas,
    ) -> Self {
        Self {
            rules,
            frame_counts: &atlas.active_anim_frame_counts,
            types: Default::default(),
        }
    }

    /// The art of type `id`, named `name`.
    pub(super) fn of(&mut self, id: crate::sim::intern::InternedId, name: &str) -> AnimTypeArt<'a> {
        let (rules, frame_counts) = (self.rules, self.frame_counts);
        *self.types.entry(id).or_insert_with(|| AnimTypeArt {
            config: rules.art().anim_runtime_config(name),
            frame_count: presentation_anim_frame_count(frame_counts, name),
            behind: rules
                .general
                .behind
                .as_deref()
                .is_some_and(|behind| behind.eq_ignore_ascii_case(name)),
        })
    }
}

pub(super) fn presentation_anim_frame_count(
    frame_counts: &HashMap<String, u16>,
    type_name: &str,
) -> Option<u16> {
    frame_counts.get(type_name).copied().or_else(|| {
        crate::util::native_string::with_ascii_uppercase(type_name, |canonical| {
            frame_counts.get(canonical).copied()
        })
    })
}

/// `UpdateConditionalAnimDrawingLogic`'s offset for one attach-effect
/// animation: identify the effect instance that owns the anim, then sum every
/// `Animation.DrawOffsetN` rule whose `RequiredTypes` set is satisfied. Zero
/// for every other animation. Read only.
fn attach_effect_draw_offset(
    frame: &crate::app::presentation::frame::PresentationFrame,
    rules: &crate::rules::ruleset::RuleSet,
    anim: &crate::sim::anim_class::AnimObject,
) -> [f32; 2] {
    let Some(owner) = anim.owner_entity() else {
        return [0.0, 0.0];
    };
    let Some(entity) = frame.object(owner) else {
        return [0.0, 0.0];
    };
    let list = entity.phobos_attach_effects();
    let Some(index) = list
        .instances()
        .iter()
        .position(|instance| instance.anim() == Some(anim.stable_id()))
    else {
        return [0.0, 0.0];
    };
    let [x, y] = list.draw_offset(index, rules.attach_effect_types().types());
    [x as f32, y as f32]
}

/// Screen position, cell, height level and the exact pixel lift of an anim.
///
/// The sprite sits at the anim's exact Z (a muzzle or an airburst is not on a
/// level boundary). The lift is the same `AdjustForZ(z)` the projection
/// subtracted, so depth can cancel exactly what was drawn, as
/// `AnimClass::DrawIt @ 0x00422CA0` does.
pub(super) fn anim_world_render_coords(
    world: crate::sim::anim_class::AnimWorldCoord,
) -> (f32, f32, u16, u16, u8, i32) {
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    let (screen_x, screen_y) =
        crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world.z);
    let lift_px = crate::util::native_x87::adjust_for_z_standard(world.z);
    (screen_x, screen_y, rx, ry, z, lift_px)
}

/// The Convert and scalar 0047F6A0 passes for one overlay body, in its branch
/// order: resource (+0x2A9) and overlay index 0x7E (`0x0047F9C6..0x0047FA5C`,
/// the literal index, not IsVeins) use the global x_PAL Convert, with
/// resource brightness fixed at 1000 and 0x7E at the cell's common scalar;
/// every other overlay takes its cell's Convert at that scalar. Walls
/// (OverlayType+0x2A8, 0047F96A..0047F9C1) take the current house's
/// ColorScheme Convert (A83D4C+0x16054 -> B054D4[]+0x30C) at the cell's
/// +0x10A scalar. Every Convert reads A, so unexplored shroud selects palette
/// row 0 (black). Wall house-colour remapping is baked per house colour into
/// the overlay atlas and selected per cell (local player by default, or the
/// cell's wall owner with local-player fallback under Ares).
fn ordinary_overlay_palette_light(
    overlay_id: crate::rules::overlay_types::OverlayId,
    flags: Option<&OverlayTypeFlags>,
    light_grid: &crate::map::lighting::CellLightGrid,
    cell: (u16, u16),
    smooth_lift_px: Option<i32>,
) -> crate::render::palette_light::PaletteLight {
    use crate::render::palette_light::{PaletteLight, SMOOTH_MODE_LIFT};
    match flags {
        Some(f) if f.tiberium => PaletteLight::plain(53, 1000),
        Some(f) if f.wall => crate::app::presentation::lighting::body_palette_light_with_smooth(
            light_grid,
            cell,
            0,
            smooth_lift_px,
        ),
        _ if overlay_id == 0x7E => match smooth_lift_px {
            Some(lift_px) => PaletteLight::plain(
                53,
                light_grid
                    .cell_light_at(cell)
                    .map_or(1000, |l| l.base_top_no_lights()),
            )
            .with_smooth(lift_px, SMOOTH_MODE_LIFT),
            None => PaletteLight::plain(
                53,
                light_grid
                    .cell_light_at(cell)
                    .map_or(1000, |l| l.common_scalar),
            ),
        },
        _ => match smooth_lift_px {
            Some(lift_px) => PaletteLight::cell_smooth(light_grid, cell, lift_px, SMOOTH_MODE_LIFT),
            None => PaletteLight::cell(light_grid, cell, false),
        },
    }
}

/// Borrowed inputs for the ordinary CellClass overlay pass. Live identity and
/// frame stay owned by OverlayGrid; the source entries only retain draw order.
struct CellOverlayInputs<'a> {
    entries: &'a [crate::map::overlay::OverlayEntry],
    atlas: &'a crate::render::overlay_atlas::OverlayAtlas,
    names: &'a std::collections::BTreeMap<crate::rules::overlay_types::OverlayId, String>,
    live_grid: Option<&'a crate::sim::overlay_grid::OverlayGrid>,
    registry: Option<&'a crate::rules::overlay_types::OverlayTypeRegistry>,
    /// Rules and interner resolving a rubble cell's recorded building type.
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    interner: Option<&'a crate::sim::intern::StringInterner>,
    tiberium_types: Option<&'a crate::rules::tiberium_type::TiberiumTypeRegistry>,
    terrain: Option<&'a crate::map::resolved_terrain::ResolvedTerrainGrid>,
    lighting: &'a crate::map::lighting::CellLightGrid,
    camera: [f32; 2],
    viewport: [f32; 2],
    origin_y: f32,
    world_height: f32,
    /// Local viewer for translucent fog, absent under full visibility.
    viewer: Option<crate::sim::intern::InternedId>,
    /// Unfiltered local player house used for wall colour remapping.
    local_house: Option<crate::sim::intern::InternedId>,
    /// Active house-colour map (including relation/team colour overrides).
    house_colors: Option<&'a crate::map::houses::HouseColorMap>,
    /// Match house-colour map used if an override colour was not pre-baked.
    fallback_house_colors: Option<&'a crate::map::houses::HouseColorMap>,
    fog: Option<&'a crate::sim::vision::FogState>,
    fog_of_war: bool,
    smooth_lighting: bool,
}

/// Both the body and shadow can give away an unseen crate or wall. Other
/// overlays, including ore, stay visible through translucent fog.
pub(super) fn translucent_fog_conceals_overlay(
    flags: Option<&OverlayTypeFlags>,
    wall_owner: Option<crate::sim::intern::InternedId>,
    cell: (u16, u16),
    viewer: Option<crate::sim::intern::InternedId>,
    fog: Option<&crate::sim::vision::FogState>,
    fog_of_war: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    let Some(flags) = flags.filter(|f| f.wall || f.crate_type) else {
        return false;
    };
    let (Some(viewer), Some(fog)) = (viewer, fog) else {
        return false;
    };
    !fog.client_sight(viewer).shows_wall_or_crate(
        cell,
        flags.crate_type,
        wall_owner,
        fog_of_war,
        terrain,
    )
}

/// House colour index used to remap a wall overlay's house-colour pixels.
///
/// Stock rules always draw wall overlays in the local player's house colour.
/// Under Ares, owned wall cells use their wall owner's house colour instead,
/// falling back to the local player's colour when the cell has no wall owner.
fn wall_remap_color(
    ares: bool,
    wall_owner: Option<crate::sim::intern::InternedId>,
    local_house: Option<crate::sim::intern::InternedId>,
    interner: Option<&crate::sim::intern::StringInterner>,
    house_colors: Option<&crate::map::houses::HouseColorMap>,
) -> Option<crate::rules::house_colors::HouseColorIndex> {
    let house = if ares {
        wall_owner.or(local_house)
    } else {
        local_house
    }?;
    let name = interner?.resolve(house);
    house_colors?
        .get(name)
        .copied()
        .filter(|&color| color != crate::rules::house_colors::NO_REMAP)
}

/// Resolve the sprite entry for an ordinary overlay body, preferring a baked
/// house-remapped wall sprite when available and falling back to the base key.
fn lookup_overlay_body_sprite<'a>(
    get: impl Fn(&OverlaySpriteKey) -> Option<&'a crate::render::overlay_atlas::OverlaySpriteEntry>,
    name: &str,
    render_frame: u8,
    overlay_flags: Option<&OverlayTypeFlags>,
    wall_color: Option<crate::rules::house_colors::HouseColorIndex>,
    fallback_wall_color: Option<crate::rules::house_colors::HouseColorIndex>,
) -> Option<&'a crate::render::overlay_atlas::OverlaySpriteEntry> {
    let frame = i32::from(render_frame);
    if overlay_flags.is_some_and(|flags| flags.tiberium) {
        return get(&crate::render::overlay_atlas::tiberium_image_key(
            name, frame,
        ));
    }
    if let Some(color) = wall_color
        && let Some(remapped) = get(&crate::render::overlay_atlas::wall_remapped_key(
            name, frame, color,
        ))
    {
        return Some(remapped);
    }
    if let Some(color) = fallback_wall_color.filter(|&c| Some(c) != wall_color)
        && let Some(remapped) = get(&crate::render::overlay_atlas::wall_remapped_key(
            name, frame, color,
        ))
    {
        return Some(remapped);
    }
    get(&OverlaySpriteKey {
        name: name.to_owned(),
        frame,
    })
}

/// Cell_ContentRendering @ 0x006D6D10 -> DrawOverlay_Body @ 0x0047F6A0 for
/// every cell whose overlay is not a high bridge; the cell body sweep
/// ([`super::submit_cell_body_sweep`]) orders them. Both the app and
/// offscreen retail witness use this one identity/frame/geometry owner.
/// Native 6D6D10 checks map bounds and art/clip rectangles, not exploration;
/// the 47FB90/47FDE0 rectangles and 47F6A0/47F510 draws never read Cell+12C/+130.
/// The shared ABuffer supplies per-pixel shroud independently of cell admission.
fn build_cell_overlay_bodies(input: &CellOverlayInputs<'_>, bodies: &mut Vec<super::CellBody>) {
    // Overlay entries from [OverlayPack]. `YR TacticalClass::Draw` keeps walls
    // in the fixed cell overlay family, not the `LayerClass` object sort.
    // One sprite search per overlay image and frame in a draw, not a key
    // string per cell: the live and display ids fix the name and the
    // tiberium prefix.
    let mut sprites: crate::util::lookup_hash::LookupMap<
        (
            crate::rules::overlay_types::OverlayId,
            crate::rules::overlay_types::OverlayId,
            u8,
            Option<crate::rules::house_colors::HouseColorIndex>,
            Option<crate::rules::house_colors::HouseColorIndex>,
        ),
        Option<&crate::render::overlay_atlas::OverlaySpriteEntry>,
    > = Default::default();
    let ares = input.rules.is_some_and(|rules| rules.ares());
    for entry in input.entries {
        let Some(static_name) = input.names.get(&entry.overlay_id) else {
            continue;
        };

        // High-bridge bodies are emitted by `instances::bridges` reading
        // live CellClass fields post-tick. Skip them here so they don't double-
        // render via the static map overlay list.
        if !ordinary_overlay_accepts_identity(entry.overlay_id, static_name) {
            continue;
        }

        // Low bridges remain in the ordinary overlay pass, but CellClass's
        // live identity—not the map-pack seed—selects damaged/collapsed art.
        let live_overlay_cell = input.live_grid.map(|grid| grid.cell(entry.rx, entry.ry));
        let Some((live_overlay_id, live_overlay_data)) =
            overlay_render_identity(entry.overlay_id, entry.frame, live_overlay_cell)
        else {
            continue;
        };
        if body_draw_skips_live_identity(live_overlay_id) {
            continue;
        }
        let overlay_registry = input.registry;
        let overlay_flags = overlay_registry.and_then(|reg| reg.flags(live_overlay_id));
        if translucent_fog_conceals_overlay(
            overlay_flags,
            live_overlay_cell.and_then(|cell| cell.wall_owner),
            (entry.rx, entry.ry),
            input.viewer,
            input.fog,
            input.fog_of_war,
            input.terrain,
        ) {
            continue;
        }
        let slope_type = input
            .terrain
            .and_then(|terrain| terrain.cell(entry.rx, entry.ry))
            .map(|cell| cell.slope_type);
        let Some((display_overlay_id, live_overlay_data)) = overlay_display_identity(
            live_overlay_id,
            live_overlay_data,
            entry.rx,
            entry.ry,
            slope_type,
            overlay_registry,
            input.tiberium_types,
        ) else {
            continue;
        };
        let name = if display_overlay_id == live_overlay_id {
            input.names.get(&live_overlay_id).map(String::as_str)
        } else {
            overlay_registry.and_then(|registry| registry.name(display_overlay_id))
        };
        let Some(name) = name else {
            continue;
        };
        if !ordinary_overlay_accepts_identity(live_overlay_id, name) {
            continue;
        }

        // The live identity owns resource type, wall/crate flags, and bridge
        // state even when a flat resource cell selects another display image.
        let is_crate: bool = overlay_flags.map(|f| f.crate_type).unwrap_or(false);
        let render_frame: u8 = overlay_body_frame(is_crate, live_overlay_data);
        let rubble_key = if overlay_flags.is_some_and(|f| f.is_rubble) {
            let Some(key) = rubble_sprite_key(live_overlay_cell, input.rules, input.interner)
            else {
                continue;
            };
            Some(key)
        } else {
            None
        };

        let z: u8 = input
            .terrain
            .and_then(|terrain| terrain.cell(entry.rx, entry.ry))
            .map_or(0, |cell| cell.level);
        let (screen_x, screen_y) = terrain::iso_to_screen(entry.rx, entry.ry, z);
        let live_flags = input
            .terrain
            .filter(|terrain| {
                terrain
                    .bridge_spans()
                    .is_none_or(|s| s.column((entry.rx, entry.ry)).is_empty())
            })
            .and_then(|terrain| terrain.cell(entry.rx, entry.ry))
            .map_or(0, |cell| cell.bridge_facts.raw_flags);
        let screen_y: f32 = screen_y
            + super::bridges::cell_overlay_y_offset(live_overlay_id, live_flags, live_overlay_data);

        // No LocalSize gate: gamemd draws overlays on border filler cells like
        // any other; camera/geometry admission precedes per-pixel shroud.
        // Rubble draws a whole building's art from one cell, so its margin
        // grows to the sprite.
        let cull_margin: f32 = rubble_key
            .as_ref()
            .and_then(|key| input.atlas.get(key))
            .map_or(120.0, |spr| {
                120.0f32.max(spr.pixel_size[0]).max(spr.pixel_size[1])
            });
        if !in_view(
            screen_x,
            screen_y,
            cull_margin,
            cull_margin,
            input.camera[0],
            input.camera[1],
            input.viewport[0],
            input.viewport[1],
            cull_margin,
        ) {
            continue;
        }

        // Exactly the frame the cell names, or nothing. Overlay draw:
        // `CellClass__DrawOverlay_Body @ 0x0047F6A0` blits `Cell+0x11E` with no
        // substitution, so a cell whose frame is empty art draws nothing — the
        // authored state for a low bridge's flanking columns (overlay data 0 and
        // 2, art only in frame 1). Collapsing to frame 0 here resurrected them
        // as phantom deck slabs. Frame selection lives in
        // `render::overlay_atlas::resolve_body_frame`.
        let (wall_color, fallback_wall_color) =
            if overlay_flags.is_some_and(|flags| flags.wall && !flags.tiberium) {
                let wall_owner = live_overlay_cell.and_then(|cell| cell.wall_owner);
                (
                    wall_remap_color(
                        ares,
                        wall_owner,
                        input.local_house,
                        input.interner,
                        input.house_colors,
                    ),
                    wall_remap_color(
                        ares,
                        wall_owner,
                        input.local_house,
                        input.interner,
                        input.fallback_house_colors,
                    ),
                )
            } else {
                (None, None)
            };
        let spr = match &rubble_key {
            Some(key) => input.atlas.get(key),
            None => *sprites
                .entry((
                    live_overlay_id,
                    display_overlay_id,
                    render_frame,
                    wall_color,
                    fallback_wall_color,
                ))
                .or_insert_with(|| {
                    lookup_overlay_body_sprite(
                        |key| input.atlas.get(key),
                        name,
                        render_frame,
                        overlay_flags,
                        wall_color,
                        fallback_wall_color,
                    )
                }),
        };
        let Some(spr) = spr else {
            continue;
        };
        let depth_z: u8 = z;
        let depth: f32 =
            compute_sprite_depth_params(input.origin_y, input.world_height, screen_y, depth_z);
        let Some(body_z) = ordinary_overlay_z(
            live_overlay_id,
            overlay_flags,
            slope_type.unwrap_or(0),
            depth_z,
        ) else {
            continue;
        };
        let tint: [f32; 3] = input.lighting.overlay_tint_at((entry.rx, entry.ry));
        let palette_light = ordinary_overlay_palette_light(
            live_overlay_id,
            overlay_flags,
            input.lighting,
            (entry.rx, entry.ry),
            input
                .smooth_lighting
                .then_some(i32::from(depth_z as i8) * 15),
        );
        let mut instance = SpriteInstance {
            position: [
                screen_x + TILE_WIDTH / 2.0 + spr.offset_x,
                screen_y + TILE_HEIGHT / 2.0 + spr.offset_y,
            ],
            size: spr.pixel_size,
            uv_origin: spr.uv_origin,
            uv_size: spr.uv_size,
            depth,
            tint,
            palette_light,
            alpha: 1.0,
            z_adjust: body_z.z_adjust,
            z_gradient: pack_z_gradient(body_z.gradient, false)
                | native_z::shp_frame_flag(spr.extended),
            ..Default::default()
        };
        if body_z.shape.is_some_and(|shape| {
            !input
                .atlas
                .apply_zshape(shape, spr, input.camera, input.viewport, &mut instance)
        }) {
            continue;
        }
        bodies.push(super::CellBody {
            cell: (entry.rx, entry.ry),
            draw: super::CellBodyDraw {
                atlas: if spr.page == 1 {
                    super::CellBodyAtlas::Overlay4x
                } else {
                    super::CellBodyAtlas::Overlay
                },
                render_z: body_z.render_z,
            },
            instance,
        });
    }
}

/// The cells whose overlay body [`build_cell_overlay_bodies`] can admit for
/// `camera`/`viewport` when every sprite lies in `art`. Its `in_view` box and
/// margin grow to a rubble sprite's size; [`super::bridges::cell_overlay_y_offset`]
/// moves the anchor up by at most 31 px.
fn overlay_body_window(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    art: crate::render::cell_window::ArtExtent,
    camera: [f32; 2],
    viewport: [f32; 2],
) -> crate::render::cell_window::CellWindow {
    let margin = 120.0f32.max(art.max_side());
    crate::render::cell_window::CellWindow::covering(
        crate::render::cell_window::AnchorBounds {
            left: camera[0] - 2.0 * margin,
            top: camera[1] - 2.0 * margin,
            right: camera[0] + viewport[0] + margin,
            bottom: camera[1] + viewport[1] + margin
                - super::bridges::BRIDGE_BODY_Y_OFFSET_STATE_9_TO_17,
        },
        terrain.map_or_else(Default::default, |terrain| terrain.level_span()),
    )
}

/// A terrain object's draw point less half a tile, and its lift.
/// Terrain Render71CD30 reads the retained Location through GetCoords 5F65A0;
/// DrawIt71C1B0 applies AdjustForZ to that retained height.
fn terrain_object_draw_point(
    obj: &crate::sim::terrain_object::TerrainObjectState,
) -> (f32, f32, i32) {
    let coord = obj.world_coord();
    let point = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    (
        point.0 - TILE_WIDTH / 2.0,
        point.1 - TILE_HEIGHT / 2.0,
        crate::util::native_x87::adjust_for_z_standard(coord.z),
    )
}

/// Slack around the terrain object window, in pixels: the draw point sits
/// half a tile off the cell anchor, and a retained height may differ from
/// the cell's level today.
const TERRAIN_OBJECT_WINDOW_SLACK: f32 = 64.0;

/// The cells whose terrain object [`build_overlay_instances`] can admit for
/// `camera`/`viewport`: its `in_view` box of 120 px with a 120 px margin,
/// widened by [`TERRAIN_OBJECT_WINDOW_SLACK`].
fn terrain_object_window(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    camera: [f32; 2],
    viewport: [f32; 2],
) -> crate::render::cell_window::CellWindow {
    let slack = TERRAIN_OBJECT_WINDOW_SLACK;
    crate::render::cell_window::CellWindow::covering(
        crate::render::cell_window::AnchorBounds {
            left: camera[0] - 240.0 - slack,
            top: camera[1] - 240.0 - slack,
            right: camera[0] + viewport[0] + 120.0 + slack,
            bottom: camera[1] + viewport[1] + 120.0 + slack,
        },
        terrain.map_or_else(Default::default, |terrain| terrain.level_span()),
    )
}

/// Build the ordinary overlay bodies for the cell body sweep, and the
/// terrain objects.
///
/// High-bridge bodies and every overlay shadow come from `instances::bridges`.
/// Low bridges (LOBRDG*) are ordinary bodies on the regular overlay atlas.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_overlay_instances(
    config: &crate::app::config::Config,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    sw: f32,
    sh: f32,
    smooth_lighting: bool,
    bodies: &mut Vec<super::CellBody>,
    ground_objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    ground_order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
) {
    let atlas = match match_state.match_presentation.atlases().overlay_atlas() {
        Some(a) => a,
        None => return,
    };
    let (cam_x, cam_y) = (match_state.input.camera_x(), match_state.input.camera_y());
    let (origin_y, world_height) = match_state
        .match_presentation
        .map_view()
        .terrain_grid()
        .map(|g| (g.origin_y, g.world_height))
        .unwrap_or((0.0, 1.0));

    let (local_house, viewer, fog, fog_of_war) =
        match_state
            .sim_runtime
            .presentation()
            .map_or((None, None, None, false), |runtime| {
                let sim = &runtime.simulation;
                let local_house = crate::app::input::commands::preferred_local_owner_name(
                    &match_state.sim_runtime,
                )
                .as_deref()
                .and_then(|name| sim.interner().get(name));
                (
                    local_house,
                    local_house.filter(|_| {
                        config.fog_conceals_objects(sim.session())
                            && !match_state.sandbox_full_visibility()
                    }),
                    Some(sim.fog()),
                    super::helpers::effective_fog_of_war(sim, local_house),
                )
            });
    let terrain = match_state
        .sim_runtime
        .presentation()
        .and_then(|runtime| runtime.simulation.resolved_terrain());
    // Only the entries whose body can reach the view, still in index order:
    // the opaque leaf keeps the first pixel on equal Z (0x004991EA..0x004991EC),
    // so the bodies' order is part of the image.
    let window = overlay_body_window(terrain, atlas.art_extent(), [cam_x, cam_y], [sw, sh]);
    let overlays = match_state.match_presentation.map_view().overlays();
    let window_entries: Vec<_> = overlays.entries_in(window).copied().collect();
    let start = bodies.len();
    let input = CellOverlayInputs {
        entries: &window_entries,
        atlas,
        names: match_state.match_presentation.map_view().overlay_names(),
        live_grid: match_state
            .sim_runtime
            .presentation()
            .and_then(|runtime| runtime.simulation.overlay_grid()),
        registry: overlay_registry,
        rules,
        interner: match_state
            .sim_runtime
            .presentation()
            .map(|runtime| runtime.simulation.interner()),
        tiberium_types: rules.map(|rules| &rules.tiberium_types),
        terrain,
        lighting: match_state.match_presentation.effects().lighting().grid(),
        camera: [cam_x, cam_y],
        viewport: [sw, sh],
        origin_y,
        world_height,
        viewer,
        local_house,
        house_colors: Some(match_state.match_presentation.effective_house_color_map()),
        fallback_house_colors: Some(match_state.match_presentation.house_color_map()),
        fog,
        fog_of_war,
        smooth_lighting,
    };
    build_cell_overlay_bodies(&input, bodies);
    if cfg!(debug_assertions) && window != crate::render::cell_window::CellWindow::Whole {
        let mut whole = Vec::new();
        build_cell_overlay_bodies(
            &CellOverlayInputs {
                entries: overlays.as_slice(),
                ..input
            },
            &mut whole,
        );
        let windowed = &bodies[start..];
        assert!(
            windowed.len() == whole.len()
                && windowed.iter().zip(&whole).all(|(a, b)| {
                    a.cell == b.cell
                        && a.draw == b.draw
                        && bytemuck::bytes_of(&a.instance) == bytemuck::bytes_of(&b.instance)
                }),
            "the overlay window changed the overlay bodies"
        );
    }
    static DEBUG_BUCKETS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *DEBUG_BUCKETS.get_or_init(|| std::env::var("RA2_DEBUG_BRIDGE_RENDER_BUCKETS").is_ok()) {
        log::debug!("Cell overlay bodies: {}", bodies.len());
    }

    // Terrain objects from [Terrain] section.
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    // A map holds far more trees than a view: each one off the window costs
    // two integer tests here, not its draw point. The store's order stands.
    let tree_window = terrain_object_window(terrain, [cam_x, cam_y], [sw, sh]);
    let tree_in_view = |obj: &crate::sim::terrain_object::TerrainObjectState| {
        let (screen_x, screen_y, _) = terrain_object_draw_point(obj);
        in_view(
            screen_x, screen_y, 120.0, 120.0, cam_x, cam_y, sw, sh, 120.0,
        )
    };
    // What a type's name resolves to, asked once per draw and not per tree:
    // its rules flags, and each frame's body and shadow sprites.
    let mut type_flags: BTreeMap<crate::sim::intern::InternedId, (bool, bool, i32)> =
        BTreeMap::new();
    let mut type_pieces: BTreeMap<(crate::sim::intern::InternedId, i32), _> = BTreeMap::new();
    for obj in sim.terrain_objects().objects().values() {
        if !obj.is_live() {
            continue;
        }
        if obj.veinhole().is_some_and(|runtime| runtime.dead) {
            // `Draw_It` returns while IsDead, even though the shrinking body
            // still owns vein cells.
            continue;
        }
        let (rx, ry) = obj.cell();
        if !tree_window.contains(rx, ry) {
            debug_assert!(
                !tree_in_view(obj),
                "the tree window left out a tree in view at ({rx}, {ry})"
            );
            continue;
        }
        // Ordinary native Ground6D97D0 -> Terrain71CC50/71C1B0 admits live
        // static art independently of anchor exploration; ABuffer clips pixels.
        // An animated type draws in its Display slot instead (6D8DB0).

        // Terrain Render71CD30 reads the retained Location through GetCoords
        // 5F65A0; DrawIt71C1B0 applies AdjustForZ to that retained height.
        // Original call-chain outputs: tools/spatial_oracle/terrain_render.json.
        // a later map/deck change must not move a stationary tree's artwork.
        let (screen_x, screen_y, lift_px) = terrain_object_draw_point(obj);
        let (screen_x, screen_y) = if obj.veinhole().is_some() {
            // `VeinholeMonsterClass::Draw_It`: the cell centre lifted 49 px,
            // with `SHAPE_CENTER`; an ordinary Terrain uses its retained
            // Ground6D97D0 anchor instead.
            (
                screen_x,
                screen_y - crate::sim::veinhole::VEINHOLE_DRAW_LIFT_PX,
            )
        } else {
            (screen_x, screen_y)
        };
        // `TerrainClass::Get_Render_Rect @ 0x0071D160` unions frame0 and the
        // shadow frame for Render71CC50's cull and Take_Damage's dirty rect.
        // VERA redraws every frame; this box spans -150..+210 px across and
        // -135..+225 px down from the draw point, past every retail Terrain
        // SHP (widest frame0/shadow extents: 97 up, 67 left, 86 right).
        if !in_view(
            screen_x, screen_y, 120.0, 120.0, cam_x, cam_y, sw, sh, 120.0,
        ) {
            continue;
        }

        let type_ref = obj.type_ref();
        let name = sim.interner().resolve(type_ref);
        let terrain_type = rules.and_then(|rules| rules.terrain_object_type_case_insensitive(name));
        let (is_animated, spawns_tiberium, frame_count) =
            *type_flags.entry(type_ref).or_insert_with(|| {
                (
                    terrain_type.is_some_and(|terrain_type| terrain_type.is_animated),
                    terrain_type.is_some_and(|terrain_type| terrain_type.spawns_tiberium),
                    i32::from(
                        rules
                            .and_then(|rules| rules.terrain_spawner_frame_count(name))
                            .unwrap_or(0),
                    ),
                )
            });
        // Terrain DrawIt71C208 selects the Stage written by Terrain AI.
        // Wall-clock presentation cannot advance or restart a spawner.
        let stage = is_animated.then(|| {
            sim.terrain_objects()
                .animations()
                .get(&obj.stable_id())
                .map_or(0, |animation| animation.current_frame())
        });
        let frame = if let Some(runtime) = obj.veinhole() {
            // `VeinholeMonsterClass::Draw_It`: the AI-selected ShapeFrame.
            // Native forces frame 0 while its cell is fogged.
            let mut frame = runtime.shape_frame().max(0);
            if let (Some(viewer), Some(fog)) = (viewer, fog)
                && fog.is_object_fogged(viewer, obj.stable_id())
            {
                frame = 0;
            }
            frame
        } else {
            let phobos = rules.is_some_and(|rules| rules.phobos());
            let has_damaged_frames =
                phobos && terrain_type.is_some_and(|ty| ty.has_damaged_frames());
            let animation_length = terrain_type.and_then(|ty| ty.animation_length());
            let condition_yellow =
                rules.map_or(0.5, |rules| rules.general.condition_yellow_terrain());
            terrain_draw_frame_with_phobos(
                stage,
                obj.health(),
                obj.max_health(),
                is_animated,
                frame_count,
                obj.crumbling_frame(),
                has_damaged_frames,
                animation_length,
                condition_yellow,
            )
        };
        let (body, shadow) = if obj.veinhole().is_some() {
            // `VeinholeMonsterClass` loads `VEINHOLE.<theater>` at 0x4AD097 and
            // draws it with its own shape frame; it never uses the TerrainType
            // image.
            (
                atlas
                    .terrain_pieces("VEINHOLE", frame)
                    .0
                    .or_else(|| atlas.terrain_pieces("VEINHOLE", 0).0),
                None,
            )
        } else {
            *type_pieces
                .entry((type_ref, frame))
                .or_insert_with(|| atlas.terrain_pieces(name, frame))
        };
        if body.is_none() && shadow.is_none() {
            continue;
        }

        let depth = super::helpers::compute_sprite_depth_params_lifted(
            origin_y,
            world_height,
            screen_y,
            lift_px,
        );
        let tint: [f32; 3] = match_state
            .match_presentation
            .effects()
            .lighting()
            .grid()
            .terrain_object_tint_for_type(obj.cell(), spawns_tiberium);
        // Terrain DrawIt 0071C286..0071C304: SpawnsTiberium selects the
        // global ordinary Convert/top; ordinary trees select cell Convert/common.
        let light_grid = match_state.match_presentation.effects().lighting().grid();
        let palette_light = if spawns_tiberium {
            if smooth_lighting {
                crate::render::palette_light::PaletteLight::plain(
                    53,
                    light_grid
                        .cell_light_at(obj.cell())
                        .map_or(1000, |l| l.base_top_no_lights()),
                )
                .with_smooth(lift_px, crate::render::palette_light::SMOOTH_MODE_LIFT)
            } else {
                crate::render::palette_light::PaletteLight::plain(
                    53,
                    light_grid
                        .cell_light_at(obj.cell())
                        .map_or(1000, |l| l.top_scalar),
                )
            }
        } else if smooth_lighting {
            crate::render::palette_light::PaletteLight::cell_smooth(
                light_grid,
                obj.cell(),
                lift_px,
                crate::render::palette_light::SMOOTH_MODE_LIFT,
            )
        } else {
            crate::render::palette_light::PaletteLight::cell(light_grid, obj.cell(), false)
        };

        let Some(mut parent) = ground_order.object_draw(obj.stable_id(), SpriteEncoding::Terrain)
        else {
            continue;
        };
        use crate::app::presentation::render::draw_plan_lowering::{
            ObjectPieceInstance, ObjectTexture,
        };
        use crate::render::tactical_draw_plan::RenderZPolicy;
        use crate::render::terrain_draw::TerrainPiece;
        // Terrain DrawIt 0071C304/0071C34E preserves one draw point for
        // body and shadow. Each SHP's own integer canvas/frame offsets
        // then locate the stored rectangle.
        let point = [
            screen_x + TILE_WIDTH / 2.0,
            screen_y + TILE_HEIGHT / 2.0 - if spawns_tiberium { 16.0 } else { 0.0 },
        ];
        // DrawIt flags 2E00 read Z only for an animated type; 4E00 also write.
        let render_z = if is_animated {
            RenderZPolicy::ReadOnly
        } else {
            RenderZPolicy::ReadWrite
        };
        parent.policy.render_z = render_z;
        let pieces = [(TerrainPiece::Body, body), (TerrainPiece::Shadow, shadow)]
            .into_iter()
            .filter_map(|(piece, sprite)| {
                let sprite = sprite?;
                Some(ObjectPieceInstance {
                    target: if sprite.page == 1 {
                        ObjectTexture::TerrainShp4x(piece)
                    } else {
                        ObjectTexture::TerrainShp(piece)
                    },
                    render_z,
                    instance: native_terrain_instance(
                        sprite,
                        piece,
                        point,
                        lift_px,
                        depth,
                        tint,
                        palette_light,
                    ),
                })
            });
        ground_objects.object(parent, pieces).static_tree = !is_animated;
    }
}

/// Terrain DrawIt (0x71C1B0) frame: an IsAnimated type's stage, else frame 1
/// below 2 health, else 0. Its crumbling arm never draws: Take_Damage
/// (0x71B920) starts crumbling on a lethal hit and uninits the object in the
/// same call. `TerrainClass::DrawAgain @ 0x0071C360` (slot +0x118) has one
/// virtual caller, BuildingPlacement_OverlayRenderer at 0x006D53C5, which
/// draws the pending placement object only under the map-editor flag
/// 0x00A8ED6B (test at 0x006D5297; set only by Parse_Command_Line), so it
/// has no port.
fn terrain_draw_frame(stage: Option<i32>, health: i32) -> i32 {
    // Original71C208 keeps the whole signed Stage; frame bounds belong to
    // the image/atlas, not the cell overlay-data byte's0..255 domain.
    stage.unwrap_or_else(|| i32::from(health < 2))
}

/// Phobos `TerrainClass_Draw_PickFrame` (`0x71C1FE`): the same stock Stage,
/// but an `HasDamagedFrames` type tests `GetHealthPercentage() <=
/// ConditionYellow.Terrain` instead of `health < 2`, and an `IsCrumbling`
/// object draws the collapse frames after the ordinary/damaged frames.
///
/// Static: `frame = 1 + Stage` while crumbling, else the damaged frame 1.
/// Animated: `frame = Stage + isDamaged * AnimationLength` normally, and
/// `AnimationLength * (HasDamagedFrames + 1) + 1 + Stage` crumbling, where
/// `AnimationLength` defaults to `Frames / (2 * (HasDamagedFrames + 1))`.
fn terrain_draw_frame_with_phobos(
    stage: Option<i32>,
    health: i32,
    max_health: i32,
    is_animated: bool,
    frame_count: i32,
    crumbling_frame: Option<i32>,
    has_damaged_frames: bool,
    animation_length: Option<i32>,
    condition_yellow: f64,
) -> i32 {
    if !has_damaged_frames && crumbling_frame.is_none() {
        return terrain_draw_frame(stage, health);
    }
    let damaged = has_damaged_frames
        && max_health > 0
        && f64::from(health) / f64::from(max_health) <= condition_yellow;
    let damaged_flag = i32::from(damaged);
    // The native line divides by the type's `HasDamagedFrames`, not by the
    // health test: `Frames / (2 * (HasDamagedFrames + 1))`.
    let damaged_frames = i32::from(has_damaged_frames);
    let animation_length =
        animation_length.unwrap_or_else(|| frame_count / (2 * (damaged_frames + 1)));
    if let Some(value) = crumbling_frame {
        if is_animated {
            animation_length
                .wrapping_mul(damaged_frames + 1)
                .wrapping_add(1)
                .wrapping_add(value)
        } else {
            1i32.wrapping_add(value)
        }
    } else if is_animated {
        stage
            .unwrap_or(0)
            .wrapping_add(damaged_flag.wrapping_mul(animation_length))
    } else if damaged {
        1
    } else {
        0
    }
}

/// Ordinary Terrain DrawIt 0071C304/0071C34E: both stored frames share one
/// projected draw point. The body takes gradient 2 and class Z -12, the
/// shadow gradient 0 and -3.
fn native_terrain_instance(
    sprite: &crate::render::overlay_atlas::OverlaySpriteEntry,
    piece: crate::render::terrain_draw::TerrainPiece,
    point: [f32; 2],
    lift_px: i32,
    depth: f32,
    tint: [f32; 3],
    palette_light: crate::render::palette_light::PaletteLight,
) -> SpriteInstance {
    let (gradient, class_z) = match piece {
        crate::render::terrain_draw::TerrainPiece::Body => (2, -12),
        crate::render::terrain_draw::TerrainPiece::Shadow => (0, -3),
    };
    SpriteInstance {
        position: [point[0] + sprite.offset_x, point[1] + sprite.offset_y],
        size: sprite.pixel_size,
        uv_origin: sprite.uv_origin,
        uv_size: sprite.uv_size,
        depth,
        tint,
        palette_light,
        alpha: 1.0,
        z_gradient: gradient | native_z::shp_frame_flag(sprite.extended),
        z_adjust: super::helpers::lifted_z_adjust(lift_px, class_z),
        ..Default::default()
    }
}

/// Attach native Sonic/magnetic destination edits to retained Display parents.
pub(crate) fn build_weapon_wave_instances(
    match_state: PresentationMatch<'_>,
    objects: &mut crate::app::presentation::render::draw_plan_lowering::PlannedObjects,
    order: &crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder,
) {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    let observer = (!sim.session().is_observer_view()
        && !(sim.session().uses_match_fog() && match_state.sandbox_full_visibility()))
    .then(|| crate::app::input::commands::preferred_local_owner(&match_state.sim_runtime))
    .flatten()
    .as_deref()
    .and_then(|owner| sim.interner().get(owner));
    let camera = [match_state.input.camera_x(), match_state.input.camera_y()]
        .map(|value| value.floor() as i32);
    let rules = &match_state
        .sim_runtime
        .presentation()
        .expect("the wave owner's runtime")
        .resources
        .rules;
    // Ares' wave hooks draw when Ares plays, the answer under which the sim
    // registers a wave's weapon (`Wave::with_ares_weapon`).
    let ares = rules.ares();
    let ares_frame = if ares {
        let Some(frame) = match_state
            .match_presentation
            .frame(&match_state.sim_runtime)
        else {
            return;
        };
        Some(frame)
    } else {
        None
    };
    let colors = match_state.match_presentation.house_color_map();
    let blend = move |wave: &crate::sim::wave::Wave| match &ares_frame {
        Some(frame) => {
            crate::app::presentation::fire_effects::ares_wave_blend(sim, frame, rules, colors, wave)
        }
        None => crate::render::wave_geometry::WaveBlend::Native,
    };
    for (id, draw) in crate::app::presentation::fire_effects::build_weapon_wave_draws(
        sim, observer, camera, ares, blend,
    ) {
        use crate::app::presentation::render::draw_plan_lowering::ObjectBodyDraw;
        let Some(parent) = order.object_draw(id, SpriteEncoding::Plain) else {
            continue;
        };
        objects.object(parent, []).body_draw = Some(ObjectBodyDraw::Surface(
            crate::render::surface_line::SurfaceDraw::Wave(draw),
        ));
    }
    // Live BuildingLightRuntime producers are intentionally not lowered here:
    // native DrawExtras first uses SpotlightClass type 16's zero-blend
    // shape-blitter/light-mask path, which this renderer does not yet expose.
    // A white quad or alpha approximation would invent visible behavior.
}

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "ore_gpu_tests.rs"]
mod ore_gpu_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "ordinary_bridge_gpu_tests.rs"]
mod ordinary_bridge_gpu_tests;

#[cfg(all(test, tests_app_presentation_instances))]
#[path = "terrain_render_tests.rs"]
mod terrain_render_tests;

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    /// Phobos `UpdateConditionalAnimDrawingLogic` accumulates every
    /// `Animation.DrawOffsetN` rule whose `RequiredTypes` is satisfied; the
    /// renderer adds that offset only to an attach-effect animation.
    #[test]
    fn attach_effect_draw_offset_accumulates_the_matching_rules() {
        use crate::rules::art_data::ArtRegistry;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let ini = IniFile::from_str(
            "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n[Animations]\n\
             0=GLOW\n[VehicleTypes]\n0=TARGET\n\
             [TARGET]\nStrength=1000\nSpeed=6\nAttachEffect.AttachTypes=MAIN,OTHER\n\
             [AttachEffectTypes]\n0=MAIN\n1=OTHER\n\
             [MAIN]\nDuration=100\nAnimation=GLOW\n\
             Animation.DrawOffset0=4,-3\n\
             Animation.DrawOffset1=10,10\nAnimation.DrawOffset1.RequiredTypes=OTHER\n\
             [OTHER]\nDuration=100\n",
        );
        let art = IniFile::from_str("[GLOW]\nRate=900\nEnd=4\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules");
        let mut registry = ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("GLOW", 4);
        rules.install_art_data(registry);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let target = sim
            .spawn_object("TARGET", "Americans", 20, 20, 0, &rules)
            .expect("spawn");
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 22);
        let instances = sim
            .entities()
            .get(target)
            .unwrap()
            .phobos_attach_effects()
            .instances();
        let anim = instances
            .iter()
            .find_map(|instance| instance.anim())
            .expect("MAIN animation");
        assert_eq!(
            super::attach_effect_draw_offset(
                &crate::app::presentation::frame::PresentationFrame::of_test(&sim, &rules),
                &rules,
                sim.anim(anim).unwrap()
            ),
            [14.0, 7.0],
            "the unconditional rule and the OTHER rule add"
        );

        let free_id = sim.interner().get("GLOW").expect("interned anim type");
        let world = sim.anim_absolute_coord(anim).unwrap();
        let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
        let free = sim
            .spawn_anim_at_world(
                &rules,
                crate::sim::components::AnimClassSpawnDescriptor::new(
                    free_id, rx, ry, sub_x, sub_y, z,
                ),
                world,
            )
            .expect("free anim");
        assert_eq!(
            super::attach_effect_draw_offset(
                &crate::app::presentation::frame::PresentationFrame::of_test(&sim, &rules),
                &rules,
                sim.anim(free).unwrap()
            ),
            [0.0, 0.0],
            "a free animation carries no effect offset"
        );
    }

    /// The sprite is projected from the anim's exact Z. Half a level up lands
    /// between the two level rows; the old level-byte projection drew it on the
    /// lower row, and drew a 104-frame level-1 coordinate on row 0.
    #[test]
    fn anim_sprite_is_projected_at_its_exact_height() {
        let at = |z: i32| {
            super::anim_world_render_coords(crate::sim::anim_class::AnimWorldCoord {
                x: 10 * 256 + 128,
                y: 12 * 256 + 128,
                z,
            })
        };
        let (ground, half, level_one) = (at(0), at(52), at(104));
        assert_eq!((ground.0, ground.4), (level_one.0, 0));
        assert_eq!(level_one.4, 1, "104 leptons is height level 1");
        assert!(
            level_one.1 < half.1 && half.1 < ground.1,
            "screen Y rises with exact Z: {} < {} < {}",
            level_one.1,
            half.1,
            ground.1
        );
        // The lift handed to depth is exactly what the projection subtracted,
        // on and between levels, so the depth row is the ground row.
        assert_eq!(ground.5, 0);
        for lifted in [half, level_one] {
            assert_eq!(lifted.1 + lifted.5 as f32, ground.1);
        }
        assert_eq!(level_one.5, 15, "one level is one 15 px height step");
    }

    use super::{
        anim_instance_alpha, ordinary_overlay_z, overlay_render_identity,
        terrain_object_is_render_visible,
    };
    use crate::map::overlay::TerrainObject;
    use crate::render::tactical_draw_plan::RenderZPolicy;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::overlay_types::OverlayTypeFlags;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::intern::StringInterner;
    use crate::sim::overlay_grid::OverlayCell;
    use crate::sim::terrain_object::{
        TerrainObjectLifecycle, TerrainObjectState, TerrainObjectStore,
    };

    #[test]
    fn translucent_fog_hides_unseen_crates_and_walls_but_keeps_ore() {
        use crate::rules::overlay_types::OverlayTypeRegistry;
        use crate::sim::vision::FogState;

        let ini = IniFile::from_str(
            "[OverlayTypes]\n0=CRATE\n1=WCRATE\n2=FENCE\n3=ORE\n\
             [CRATE]\nCrate=yes\n[WCRATE]\nCrate=yes\nLand=Water\n\
             [FENCE]\nWall=yes\n[ORE]\nTiberium=yes\n",
        );
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        let owner = crate::sim::intern::test_intern("Americans");
        let viewer = Some(owner);
        let hidden = |name, viewer, fog: &FogState, fog_of_war| {
            let flags = registry.flags_by_name(name).unwrap();
            super::translucent_fog_conceals_overlay(
                Some(flags),
                None,
                (3, 4),
                viewer,
                Some(fog),
                fog_of_war,
                None,
            )
        };
        let mut fog = FogState::new(8, 8);
        assert!(hidden("CRATE", viewer, &fog, false));
        assert!(hidden("WCRATE", viewer, &fog, true));
        assert!(hidden("FENCE", viewer, &fog, true));
        assert!(!hidden("ORE", viewer, &fog, true));
        assert!(!hidden("CRATE", None, &fog, true));

        fog.mark_visible_for_owner(owner, 3, 4);
        assert!(!hidden("CRATE", viewer, &fog, true));
        fog.by_owner_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .clear_all_visible();
        assert!(!hidden("CRATE", viewer, &fog, false));
        assert!(hidden("CRATE", viewer, &fog, true));
    }

    #[test]
    fn match_fog_keeps_map_and_friendly_walls_but_conceals_crates_and_hostile_walls() {
        use crate::sim::vision::FogState;
        let mut sim = crate::sim::world::Simulation::new();
        let viewer = sim.intern("Viewer");
        let ally = sim.intern("Ally");
        let enemy = sim.intern("Enemy");
        let ini = IniFile::from_str(
            "[OverlayTypes]\n0=CRATE\n1=WCRATE\n2=FENCE\n3=ORE\n\
             [CRATE]\nCrate=yes\n[WCRATE]\nCrate=yes\nLand=Water\n\
             [FENCE]\nWall=yes\n[ORE]\nTiberium=yes\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let mut fog = FogState::new(8, 8);
        fog.set_ground_bits_for_test(viewer, 3, 4, 0x08);
        fog.prepare_unit_fog(
            viewer,
            [ally].into_iter(),
            true,
            sim.entities(),
            sim.interner(),
            None,
            &rules,
            None,
        );
        let hidden = |fog: &FogState, kind, owner| {
            let flags = rules.overlay_registry().flags_by_name(kind).unwrap();
            super::translucent_fog_conceals_overlay(
                Some(flags),
                owner,
                (3, 4),
                Some(viewer),
                Some(fog),
                true,
                None,
            )
        };
        assert!(!hidden(&fog, "ORE", None));
        for wall in [None, Some(viewer), Some(ally)] {
            assert!(!hidden(&fog, "FENCE", wall));
        }
        assert!(hidden(&fog, "FENCE", Some(enemy)));
        assert!(hidden(&fog, "CRATE", None));
        assert!(hidden(&fog, "WCRATE", Some(ally)));
        fog.mark_visible_for_owner(viewer, 3, 4);
        assert!(!hidden(&fog, "FENCE", Some(enemy)));
        assert!(!hidden(&fog, "CRATE", None));
    }

    #[test]
    fn gsi_04_10_render_visibility_distinguishes_unregistered_live_and_destroyed() {
        let ini = IniFile::from_str(
            "[General]\n\
             FixtureOnly=1\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n0=DUMMY\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [TerrainTypes]\n0=TREE01\n\
             [DUMMY]\nStrength=100\n\
             [TREE01]\nFixtureOnly=1\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let registered = TerrainObject {
            rx: 4,
            ry: 7,
            name: "TREE01".to_string(),
        };
        let unregistered = TerrainObject {
            rx: 8,
            ry: 9,
            name: "MAPONLY".to_string(),
        };
        let mut terrain_objects = TerrainObjectStore::default();

        assert!(terrain_object_is_render_visible(&registered, None, None));
        assert!(terrain_object_is_render_visible(
            &unregistered,
            Some(&rules),
            Some(&terrain_objects),
        ));
        assert!(!terrain_object_is_render_visible(
            &registered,
            Some(&rules),
            Some(&terrain_objects),
        ));

        let mut interner = StringInterner::default();
        let stable_id = 1;
        terrain_objects
            .cell_index_mut_for_test()
            .insert((4, 7), stable_id);
        terrain_objects.objects_mut_for_test().insert(stable_id, {
            let mut terrain =
                TerrainObjectState::for_test(stable_id, interner.intern("TREE01"), 4, 7);
            terrain.set_health_for_test(10);
            terrain.set_max_health_for_test(10);
            terrain.set_occupation_bits_for_test(7);
            terrain
        });
        assert!(terrain_object_is_render_visible(
            &registered,
            Some(&rules),
            Some(&terrain_objects),
        ));

        terrain_objects
            .objects_mut_for_test()
            .get_mut(&stable_id)
            .unwrap()
            .set_lifecycle_for_test(TerrainObjectLifecycle::Destroyed);
        assert!(!terrain_object_is_render_visible(
            &registered,
            Some(&rules),
            Some(&terrain_objects),
        ));
    }

    #[test]
    fn vein_flags_do_not_bypass_depth_or_select_a_shape() {
        // The ordinary47FB6B arm does not test these legacy INI flags.
        // Supplied flags cover custom overlays; VEINHOLE is not a retail
        // OverlayTypes entry, and the retail VEINHOLEDUMMY body is skipped.
        for flags in [
            OverlayTypeFlags {
                is_veins: true,
                ..Default::default()
            },
            OverlayTypeFlags {
                is_veinhole_monster: true,
                ..Default::default()
            },
        ] {
            for slope in 0..=4 {
                let depth = ordinary_overlay_z(0, Some(&flags), slope, 5).unwrap();
                assert_eq!(depth.render_z, RenderZPolicy::ReadWrite);
                assert!(depth.shape.is_none());
            }
        }
    }

    #[test]
    fn gsi_04_13_low_overlay_renderer_follows_live_identity_through_terminal_collapse() {
        let mut live = OverlayCell {
            overlay_id: Some(0x50),
            overlay_data: 0xA5,
            wall_owner: None,
            rubble_building_type: None,
        };

        assert_eq!(overlay_render_identity(0x4A, 7, None), Some((0x4A, 7)));
        assert_eq!(
            overlay_render_identity(0x4A, 7, Some(&live)),
            Some((0x50, 0xA5)),
            "first-damaged low bridge must select the live overlay variant"
        );

        live.overlay_id = Some(0x64);
        assert_eq!(
            overlay_render_identity(0x4A, 7, Some(&live)),
            Some((0x64, 0xA5)),
            "terminal collapse remains a drawable overlay identity"
        );

        live.overlay_id = Some(0x4D);
        assert_eq!(
            overlay_render_identity(0x4A, 7, Some(&live)),
            Some((0x4D, 0xA5)),
            "repair art must follow the live healthy variant"
        );

        live.overlay_id = None;
        assert_eq!(overlay_render_identity(0x4A, 7, Some(&live)), None);

        live.overlay_id = Some(6);
        assert_eq!(
            overlay_render_identity(5, 3, Some(&live)),
            None,
            "ordinary overlays retain exact identity matching"
        );
    }

    #[test]
    fn translucent_yes_divides_the_loaded_end_and_wins_over_translucency() {
        // AnimClass::DrawIt tests Type+0x36A (`Translucent=`) before Type+0x2EC
        // (`Translucency=`), and its ladder divides End (Type+0x2C0,
        // `0x004230AC`), which a Shadow=yes SHP halves and `End=` overrides.
        let ini = IniFile::from_str(
            "[SMKPUFF]\n\
             Translucent=yes\n\
             Translucency=50\n\
             [SHADOWED]\n\
             Translucent=yes\n\
             Shadow=yes\n\
             [CAPPED]\n\
             Translucent=yes\n\
             End=10\n",
        );
        let mut reg = ArtRegistry::from_ini(&ini);
        reg.bind_anim_frame_count_for_test("SMKPUFF", 10);

        let smoke = reg.anim_runtime_config("SMKPUFF");
        assert_eq!(anim_instance_alpha(smoke, 0, 10), 1.0);
        assert_eq!(anim_instance_alpha(smoke, 9, 10), 0.25);

        let shadowed = reg.anim_runtime_config("SHADOWED");
        assert_eq!(anim_instance_alpha(shadowed, 2, 20), 1.0);
        assert_eq!(anim_instance_alpha(shadowed, 5, 20), 0.5);

        let capped = reg.anim_runtime_config("CAPPED");
        assert_eq!(anim_instance_alpha(capped, 5, 100), 0.5);
    }

    /// Rubble draws a whole building's art from one cell, so the body cull's
    /// box and margin grow to the sprite's side; the body window must reach
    /// an anchor that far left of the view.
    #[test]
    fn rubble_anchor_at_the_cull_margin_stays_in_the_body_window() {
        use crate::render::cell_window::ArtExtent;
        // A 300 x 240 sprite: a 300 px box and margin.
        let art = ArtExtent {
            left: -150.0,
            top: -200.0,
            right: 150.0,
            bottom: 40.0,
        };
        let (camera, viewport) = ([0.0, 0.0], [600.0, 400.0]);
        // Anchor x = -600, the cull's left limit, 19 columns left of the view.
        let (rx, ry) = (5, 24);
        let (x, y) = crate::map::terrain::iso_to_screen(rx, ry, 0);
        let y = y + super::super::bridges::cell_overlay_y_offset(
            crate::sim::overlay_grid::RUBBLE_OVERLAY_INDEX,
            0,
            0,
        );
        assert!(super::super::helpers::in_view(
            x,
            y,
            300.0,
            300.0,
            camera[0],
            camera[1],
            viewport[0],
            viewport[1],
            300.0
        ));
        assert!(super::overlay_body_window(None, art, camera, viewport).contains(rx, ry));
    }

    fn test_anim_atlas(names: &[&str]) -> crate::render::sprite_atlas::SpriteAtlas {
        use crate::render::sprite_atlas::{
            ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey, SpriteAtlas,
        };
        use crate::rules::house_colors::HouseColorIndex;

        SpriteAtlas::from_test_entries(
            names
                .iter()
                .flat_map(|&name| {
                    (0..4).map(move |frame| {
                        (
                            ShpSpriteKey {
                                palette_context: ShpPaletteContext::GlobalAnim,
                                type_id: name.into(),
                                facing: 0,
                                frame,
                                house_color: HouseColorIndex(0),
                            },
                            ShpSpriteEntry {
                                custom_palette: false,
                                uv_origin: [0.0, 0.0],
                                uv_size: [1.0, 1.0],
                                pixel_size: [8.0, 8.0],
                                offset_x: -4.0,
                                offset_y: -4.0,
                                canvas_rect: [-4.0, -4.0, 8.0, 8.0],
                                extended: false,
                                page: 0,
                                source_palette: 1,
                            },
                        )
                    })
                })
                .collect(),
        )
    }

    fn draw_effects_on_presentation_copy(
        sim: &mut crate::sim::world::Simulation,
        rules: &RuleSet,
        atlas: &crate::render::sprite_atlas::SpriteAtlas,
        focus_anim: u64,
    ) -> Vec<crate::app::presentation::render::draw_plan_lowering::OwnedPlannedObject> {
        let colors = crate::map::houses::HouseColorMap::default();
        draw_effects_on_presentation_copy_with_house_colors(sim, rules, atlas, focus_anim, &colors)
    }

    fn draw_effects_on_presentation_copy_with_house_colors(
        sim: &mut crate::sim::world::Simulation,
        rules: &RuleSet,
        atlas: &crate::render::sprite_atlas::SpriteAtlas,
        focus_anim: u64,
        colors: &crate::map::houses::HouseColorMap,
    ) -> Vec<crate::app::presentation::render::draw_plan_lowering::OwnedPlannedObject> {
        use crate::app::presentation::detail::DetailState;
        use crate::app::presentation::frame::PresentationFrame;
        use crate::app::presentation::render::draw_plan_lowering::PlannedObjects;
        use std::cell::RefCell;

        let coord = sim.anim_absolute_coord(focus_anim).unwrap();
        let center = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let frame = PresentationFrame::of_test(sim, rules);
        frame.display_members(sim);
        let viewer = sim.session().current_house();
        let presentation = sim.presentation_copy(viewer, None);
        let lighting = crate::map::lighting::CellLightGrid::new();
        let hidden = Default::default();
        let detail = RefCell::new(DetailState::new());
        let mut parents = PlannedObjects::default();
        super::build_display_effect_instances(
            &super::DisplayEffectInputs {
                unit_motion: None,
                sim: &presentation,
                frame: &frame,
                rules,
                camera: [center.0 - 80.0, center.1 - 60.0],
                render_size: [160, 120],
                tactical: [0, 0, 160, 120],
                zoom: 1.0,
                axis: crate::render::batch::DepthAxis::NONE,
                z_seed: crate::render::native_z::DEFAULT_Z,
                atlas: Some(atlas),
                detail: &detail,
                detail_level: 2,
                lighting: &lighting,
                retained_anim_intensities: None,
                house_colors: colors,
                hidden_super_anims: &hidden,
                show_hidden: false,
                local_owner: viewer,
                observe_particles: false,
            },
            &mut parents,
            frame.display_order(),
            Default::default(),
        );
        parents.into_owned()
    }

    #[test]
    fn an_old_wake_stays_under_the_hull_after_the_ship_moves_up_screen() {
        use crate::app::presentation::render::draw_plan_lowering::{
            NativeDisplayOrder, ObjectPieceInstance, ObjectTexture, PlannedObjects,
            lower_object_instances,
        };
        use crate::render::tactical_draw_plan::SpriteEncoding;
        use crate::sim::anim_class::AnimWorldCoord;
        use crate::sim::components::AnimClassSpawnDescriptor;
        use crate::sim::world::Simulation;
        use crate::sim::world::display_layers::DisplayLayer;

        let ini = IniFile::from_str(
            "[General]\nWake=RIPPLE\n[Animations]\n0=RIPPLE\n1=BUBBLE\n2=MARK\n\
             [VehicleTypes]\n0=BOAT\n[BOAT]\nStrength=300\nNaval=yes\nSpeed=4\n",
        );
        let art = IniFile::from_str(
            "[RIPPLE]\nLayer=ground\nFlat=yes\nTranslucent=yes\nYSortAdjust=-288\n\
             [BUBBLE]\nLayer=surface\nFlat=yes\n[MARK]\nLayer=ground\nFlat=yes\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        let names = ["RIPPLE", "BUBBLE", "MARK"];
        for name in names {
            rules.bind_anim_frame_count_for_test(name, 4);
        }
        let mut sim = Simulation::new();
        let hull = sim
            .spawn_object("BOAT", "Russians", 10, 10, 0, &rules)
            .unwrap();
        let mut spawn = |name, y| {
            let world = AnimWorldCoord {
                x: 10 * 256 + 128,
                y: y * 256 + 128,
                z: 0,
            };
            let (rx, ry, sub_x, sub_y, level) = world.to_cell_sub_z();
            let descriptor =
                AnimClassSpawnDescriptor::new(sim.intern(name), rx, ry, sub_x, sub_y, level);
            sim.spawn_anim_at_world(&rules, descriptor, world).unwrap()
        };
        let old = spawn("RIPPLE", 12);
        let fresh = spawn("RIPPLE", 10);
        let bubble = spawn("BUBBLE", 10);
        let mark = spawn("MARK", 12);

        // The ship has passed the old ripple's sort adjustment. Only the
        // picture should change, even when pieces arrive in reverse order.
        let order = NativeDisplayOrder::from_world(&sim, Some(&rules));
        let boat = order.object_draw(hull, SpriteEncoding::Voxel).unwrap();
        assert!(order.position(old).unwrap() > order.position(hull).unwrap());
        let effects =
            draw_effects_on_presentation_copy(&mut sim, &rules, &test_anim_atlas(&names), fresh);
        let mut plan: PlannedObjects = effects.into_iter().rev().collect();
        plan.object(
            boat,
            [ObjectPieceInstance {
                target: ObjectTexture::UnitAtlasPage(0),
                render_z: RenderZPolicy::ReadOnly,
                instance: Default::default(),
            }],
        );
        let layers = lower_object_instances(plan);
        let surface = &layers[usize::from(DisplayLayer::SURFACE.index())];
        let ground = &layers[usize::from(DisplayLayer::GROUND.index())];
        assert_eq!(surface.owners, [bubble, fresh, old]);
        assert_eq!(ground.owners, [hull, mark]);
        assert!(
            surface
                .runs
                .iter()
                .all(|run| run.render_z == RenderZPolicy::ReadOnly)
        );
    }

    /// Under NPatch bug fixes, drawing a mind-control ring on a presentation
    /// copy reads the owner's cloak state from the presentation frame without
    /// touching detached entities, hiding both regular and permanent rings
    /// while cloaked and showing them again after decloak.
    #[test]
    fn npatch_control_ring_hidden_on_cloaked_owner_reads_presentation_frame() {
        use crate::map::entities::EntityCategory;
        use crate::sim::anim_class::AnimWorldCoord;
        use crate::sim::cloak_disguise::CloakRuntime;
        use crate::sim::components::AnimClassSpawnDescriptor;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::world::Simulation;
        use crate::util::fixed_math::SIM_ZERO;

        let art = IniFile::from_str(
            "[MINDANIM]\nEnd=2\nDetailLevel=0\n\
             [PERMANIM]\nEnd=2\nDetailLevel=0\n\
             [PLAIN]\nEnd=2\nDetailLevel=0\n",
        );
        let build_rules = |npatch: bool| {
            let switch = if npatch { "NPatch=yes\n" } else { "" };
            let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
                &IniFile::from_str(&format!(
                    "[General]\n{switch}\
                     [CombatDamage]\n\
                     ControlledAnimationType=MINDANIM\n\
                     PermaControlledAnimationType=PERMANIM\n\
                     [Animations]\n0=MINDANIM\n1=PERMANIM\n2=PLAIN\n"
                )),
                &art,
                &[],
            )
            .unwrap();
            assert_eq!(
                rules.mind_control.controlled_anim.as_deref(),
                Some("MINDANIM")
            );
            assert_eq!(
                rules.mind_control.perma_controlled_anim.as_deref(),
                Some("PERMANIM")
            );
            let mut art_registry = ArtRegistry::from_ini(&art);
            for name in ["MINDANIM", "PERMANIM", "PLAIN"] {
                art_registry.bind_anim_frame_count_for_test(name, 4);
            }
            rules.install_art_fixture(art_registry);
            rules
        };
        let npatch_rules = build_rules(true);
        assert!(npatch_rules.npatch_fixes());
        let stock_rules = build_rules(false);
        assert!(!stock_rules.npatch_fixes());

        let mut sim = Simulation::new();
        let victim = GameEntity::test_default_of_category(
            1,
            "MTNK",
            "Americans",
            10,
            10,
            EntityCategory::Unit,
        );
        let mut cloak = CloakRuntime::new(0);
        cloak.set_state_for_test(2);
        sim.entities_mut_for_test().insert(victim);
        sim.entities_mut_for_test().install_cloak_record(1, cloak);

        let world = AnimWorldCoord {
            x: 10 * 256 + 128,
            y: 10 * 256 + 128,
            z: 0,
        };
        let spawn = |sim: &mut Simulation, name: &str| {
            let type_id = sim.interner_mut_for_test().intern(name);
            let mut descriptor = AnimClassSpawnDescriptor {
                owner: Some(1),
                ..AnimClassSpawnDescriptor::new(type_id, 10, 10, SIM_ZERO, SIM_ZERO, 0)
            };
            descriptor.draw_flags = 0x600;
            sim.spawn_anim_at_world(&npatch_rules, descriptor, world)
                .unwrap()
        };
        let ring = spawn(&mut sim, "MINDANIM");
        let perma = spawn(&mut sim, "PERMANIM");
        let plain = spawn(&mut sim, "PLAIN");
        let atlas = test_anim_atlas(&["MINDANIM", "PERMANIM", "PLAIN"]);

        let ids = |drawn: Vec<
            crate::app::presentation::render::draw_plan_lowering::OwnedPlannedObject,
        >| {
            let mut ids: Vec<u64> = drawn.into_iter().map(|entry| entry.parent.id).collect();
            ids.sort_unstable();
            ids
        };

        assert_eq!(
            ids(draw_effects_on_presentation_copy(
                &mut sim,
                &npatch_rules,
                &atlas,
                plain
            )),
            vec![plain],
            "NPatch hides both control rings on a cloaked victim on a presentation copy"
        );
        assert_eq!(
            ids(draw_effects_on_presentation_copy(
                &mut sim,
                &stock_rules,
                &atlas,
                plain
            )),
            vec![ring, perma, plain],
            "stock rules still draw control rings on a cloaked victim"
        );

        sim.entities_mut_for_test()
            .update_cloak(1, |cloak| cloak.set_state_for_test(1))
            .unwrap();
        assert_eq!(
            ids(draw_effects_on_presentation_copy(
                &mut sim,
                &npatch_rules,
                &atlas,
                plain
            )),
            vec![plain],
            "NPatch also hides control rings during a cloak transition"
        );

        sim.entities_mut_for_test()
            .update_cloak(1, |cloak| cloak.set_state_for_test(0))
            .unwrap();
        assert_eq!(
            ids(draw_effects_on_presentation_copy(
                &mut sim,
                &npatch_rules,
                &atlas,
                plain
            )),
            vec![ring, perma, plain],
            "control rings reappear once the owner decloaks"
        );
    }

    #[test]
    fn phobos_alt_palette_cell_drawer_keeps_anim_cell_house_zero() {
        use crate::map::entities::EntityCategory;
        use crate::render::sprite_atlas::{
            ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey, SpriteAtlas,
        };
        use crate::rules::house_colors::HouseColorIndex;
        use crate::sim::anim_class::AnimWorldCoord;
        use crate::sim::components::AnimClassSpawnDescriptor;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::world::Simulation;
        use crate::util::fixed_math::SIM_ZERO;

        let art = IniFile::from_str(
            "[TILE]\nLayer=ground\nEnd=2\nShouldUseCellDrawer=yes\n\
             AltPalette=yes\nTheaterPalette=yes\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[General]\nPhobos=yes\n[Animations]\n0=TILE\n"),
            &art,
        )
        .unwrap();
        assert!(rules.phobos());
        let mut art_reg = ArtRegistry::from_ini(&art);
        art_reg.bind_anim_frame_count_for_test("TILE", 2);
        rules.install_art_fixture(art_reg);
        let key = |frame| ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimCell,
            type_id: "TILE".into(),
            facing: 0,
            frame,
            house_color: HouseColorIndex(0),
        };
        let atlas = SpriteAtlas::from_test_entries(
            (0..2)
                .map(|frame| {
                    (
                        key(frame),
                        ShpSpriteEntry {
                            custom_palette: false,
                            uv_origin: [0.0, 0.0],
                            uv_size: [1.0, 1.0],
                            pixel_size: [8.0, 8.0],
                            offset_x: -4.0,
                            offset_y: -4.0,
                            canvas_rect: [-4.0, -4.0, 8.0, 8.0],
                            extended: false,
                            page: 0,
                            source_palette: 1,
                        },
                    )
                })
                .collect(),
        );
        let mut colors = crate::map::houses::HouseColorMap::default();
        colors.insert("Americans".to_owned(), HouseColorIndex(2));

        for use_cell_drawer in [true, false] {
            let mut sim = Simulation::new();
            let owner = GameEntity::test_default_of_category(
                1,
                "MTNK",
                "Americans",
                10,
                10,
                EntityCategory::Unit,
            );
            sim.entities_mut_for_test().insert(owner);
            let world = AnimWorldCoord {
                x: 10 * 256 + 128,
                y: 10 * 256 + 128,
                z: 0,
            };
            let type_id = sim.interner_mut_for_test().intern("TILE");
            let mut descriptor = AnimClassSpawnDescriptor {
                owner: Some(1),
                use_cell_drawer,
                terrain_attached: use_cell_drawer,
                ..AnimClassSpawnDescriptor::new(type_id, 10, 10, SIM_ZERO, SIM_ZERO, 0)
            };
            descriptor.draw_flags = 0x600;
            let anim = sim.spawn_anim_at_world(&rules, descriptor, world).unwrap();
            let americans = sim.interner_mut_for_test().intern("Americans");
            sim.anims_mut_for_test()
                .get_mut(anim)
                .unwrap()
                .set_phobos_palette_houses_for_test(Some(americans), None);

            let drawn = draw_effects_on_presentation_copy_with_house_colors(
                &mut sim, &rules, &atlas, anim, &colors,
            );
            assert!(
                drawn.iter().any(|entry| entry.parent.id == anim),
                "cell-drawer AltPalette/TheaterPalette must use AnimCell house 0 \
                 (use_cell_drawer={use_cell_drawer})"
            );
        }
    }

    /// Under Phobos, a vehicle's retained deployment animation keeps the
    /// vehicle's tint colour word when drawn against a presentation copy,
    /// while an ordinary owned animation on the same vehicle does not.
    #[test]
    fn phobos_deploy_anim_takes_unit_tint_on_presentation_copy() {
        use crate::map::entities::EntityCategory;
        use crate::sim::anim_class::AnimWorldCoord;
        use crate::sim::components::AnimClassSpawnDescriptor;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
        use crate::sim::timer::CdTimer;
        use crate::sim::world::Simulation;
        use crate::util::fixed_math::SIM_ZERO;

        let art = IniFile::from_str(
            "[DEPLOY]\nEnd=2\nDetailLevel=0\n\
             [DEPLOYNORM]\nEnd=2\nDetailLevel=0\nUseNormalLight=yes\n\
             [OTHER]\nEnd=2\nDetailLevel=0\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
            &IniFile::from_str(
                "[General]\nPhobos=yes\n\
                 [AudioVisual]\nIronCurtainColor=1\nBerserkColor=4\n\
                 [ColorAdd]\n0=0,0,0\n1=31,0,0\n4=0,15,0\n\
                 [Animations]\n0=DEPLOY\n1=DEPLOYNORM\n2=OTHER\n",
            ),
            &art,
            &[],
        )
        .unwrap();
        let mut art_registry = ArtRegistry::from_ini(&art);
        art_registry.bind_anim_frame_count_for_test("DEPLOY", 4);
        art_registry.bind_anim_frame_count_for_test("DEPLOYNORM", 4);
        art_registry.bind_anim_frame_count_for_test("OTHER", 4);
        rules.install_art_fixture(art_registry);
        assert!(rules.phobos());

        let mut sim = Simulation::new();
        sim.session_mut_for_test().set_binary_frame_for_test(1050);
        let unit = GameEntity::test_default_of_category(
            1,
            "MTNK",
            "Americans",
            10,
            10,
            EntityCategory::Unit,
        );
        let unit_id = unit.stable_id();
        sim.entities_mut_for_test().insert(unit);
        sim.entities_mut_for_test().set_invulnerability_for_test(
            unit_id,
            Some(InvulnerabilityState::with_tint(
                CdTimer::from_raw(1050, 1000),
                InvulnKind::IronCurtain,
                2,
                CdTimer::from_raw(1050, 10),
            )),
        );
        sim.entities_mut_for_test()
            .set_berserk_for_test(unit_id, crate::sim::combat::BerserkState::for_test(true, 0));

        let world = AnimWorldCoord {
            x: 10 * 256 + 128,
            y: 10 * 256 + 128,
            z: 0,
        };
        let deploy_type = sim.interner_mut_for_test().intern("DEPLOY");
        let deploy_norm_type = sim.interner_mut_for_test().intern("DEPLOYNORM");
        let other_type = sim.interner_mut_for_test().intern("OTHER");
        let spawn = |sim: &mut Simulation, type_id| {
            let mut descriptor = AnimClassSpawnDescriptor {
                owner: Some(1),
                ..AnimClassSpawnDescriptor::new(type_id, 10, 10, SIM_ZERO, SIM_ZERO, 0)
            };
            descriptor.draw_flags = 0x600;
            sim.spawn_anim_at_world(&rules, descriptor, world).unwrap()
        };
        let deploy = spawn(&mut sim, deploy_type);
        let other = spawn(&mut sim, other_type);
        sim.entities_mut_for_test()
            .get_mut_for_test(1)
            .unwrap()
            .retain_deploy_anim_for_test(deploy);

        let atlas = test_anim_atlas(&["DEPLOY", "DEPLOYNORM", "OTHER"]);
        let drawn = draw_effects_on_presentation_copy(&mut sim, &rules, &atlas, deploy);
        let deploy_piece = drawn
            .iter()
            .find(|entry| entry.parent.id == deploy)
            .expect("deploy anim draws");
        let other_piece = drawn
            .iter()
            .find(|entry| entry.parent.id == other)
            .expect("other owned anim draws");
        let expected_word =
            rules.color_add.phobos_word(1, false) | rules.color_add.phobos_word(4, false);
        assert_eq!(
            deploy_piece.pieces[0].instance.palette_light.colour_word(),
            expected_word
        );
        assert_eq!(
            deploy_piece.pieces[0].instance.palette_light.brightness(),
            2000,
            "UseNormalLight=no deploy anim applies the deploying unit's Iron Curtain lighting"
        );
        assert_eq!(
            other_piece.pieces[0].instance.palette_light.brightness(),
            1000
        );
        assert_eq!(
            other_piece.pieces[0].instance.palette_light.colour_word(),
            0
        );

        let deploy_norm = spawn(&mut sim, deploy_norm_type);
        sim.entities_mut_for_test()
            .get_mut_for_test(1)
            .unwrap()
            .retain_deploy_anim_for_test(deploy_norm);
        let drawn_norm = draw_effects_on_presentation_copy(&mut sim, &rules, &atlas, deploy_norm);
        let norm_piece = drawn_norm
            .iter()
            .find(|entry| entry.parent.id == deploy_norm)
            .expect("UseNormalLight=yes deploy anim draws");
        assert_eq!(
            norm_piece.pieces[0].instance.palette_light.colour_word(),
            expected_word,
            "UseNormalLight=yes deploy anim still takes the vehicle tint colour word"
        );
        assert_eq!(
            norm_piece.pieces[0].instance.palette_light.brightness(),
            other_piece.pieces[0].instance.palette_light.brightness(),
            "UseNormalLight=yes keeps ordinary animation brightness"
        );
    }

    #[test]
    fn wall_remap_color_follows_local_player_in_stock_and_wall_owner_in_ares() {
        use super::wall_remap_color;
        use crate::map::houses::HouseColorMap;
        use crate::rules::house_colors::{HouseColorIndex, NO_REMAP};
        use crate::sim::intern::StringInterner;

        let mut interner = StringInterner::new();
        let player = interner.intern("Americans");
        let enemy = interner.intern("YuriCountry");
        let civilian = interner.intern("Civilian");

        let colors = HouseColorMap::from([
            ("Americans".to_string(), HouseColorIndex(2)),
            ("YuriCountry".to_string(), HouseColorIndex(6)),
            ("Civilian".to_string(), NO_REMAP),
        ]);

        // Stock rules: always uses the local player's colour regardless of wall owner.
        assert_eq!(
            wall_remap_color(
                false,
                Some(enemy),
                Some(player),
                Some(&interner),
                Some(&colors)
            ),
            Some(HouseColorIndex(2)),
            "stock rules remap enemy walls with the local player's colour"
        );
        assert_eq!(
            wall_remap_color(false, None, Some(player), Some(&interner), Some(&colors)),
            Some(HouseColorIndex(2)),
            "stock rules remap unowned walls with the local player's colour"
        );
        assert_eq!(
            wall_remap_color(false, Some(enemy), None, Some(&interner), Some(&colors)),
            None,
            "stock rules with no local player leave walls unremapped"
        );

        // Ares rules: uses the wall owner's colour, falling back to local player only when unowned.
        assert_eq!(
            wall_remap_color(
                true,
                Some(enemy),
                Some(player),
                Some(&interner),
                Some(&colors)
            ),
            Some(HouseColorIndex(6)),
            "Ares remaps owned walls with the wall owner's colour"
        );
        assert_eq!(
            wall_remap_color(
                true,
                Some(player),
                Some(player),
                Some(&interner),
                Some(&colors)
            ),
            Some(HouseColorIndex(2))
        );
        assert_eq!(
            wall_remap_color(true, None, Some(player), Some(&interner), Some(&colors)),
            Some(HouseColorIndex(2)),
            "Ares falls back to the local player's colour when a wall has no owner"
        );
        assert_eq!(
            wall_remap_color(
                true,
                Some(civilian),
                Some(player),
                Some(&interner),
                Some(&colors)
            ),
            None,
            "an owned wall whose house uses NO_REMAP stays unremapped rather than taking the player's colour"
        );
        assert_eq!(
            wall_remap_color(true, Some(enemy), None, Some(&interner), Some(&colors)),
            Some(HouseColorIndex(6)),
            "observer view under Ares still colours owned walls by their owner"
        );
    }

    #[test]
    fn wall_body_sprite_lookup_prefers_remapped_entry_and_falls_back_cleanly() {
        use super::lookup_overlay_body_sprite;
        use crate::render::overlay_atlas::{
            OverlaySpriteEntry, OverlaySpriteKey, tiberium_image_key, wall_remapped_key,
        };
        use crate::rules::house_colors::HouseColorIndex;
        use crate::rules::overlay_types::OverlayTypeFlags;
        use crate::util::lookup_hash::LookupMap;

        let make_entry = |tag: f32| OverlaySpriteEntry {
            uv_origin: [tag, 0.0],
            uv_size: [0.1, 0.1],
            pixel_size: [30.0, 30.0],
            offset_x: 0.0,
            offset_y: 0.0,
            draw_point_offset: [0, 0],
            extended: false,
            page: 0,
        };
        let mut entries: LookupMap<OverlaySpriteKey, OverlaySpriteEntry> = Default::default();
        entries.insert(
            OverlaySpriteKey {
                name: "GAFWLL".into(),
                frame: 5,
            },
            make_entry(0.0),
        );
        entries.insert(
            wall_remapped_key("GAFWLL", 5, HouseColorIndex(2)),
            make_entry(0.2),
        );
        entries.insert(
            wall_remapped_key("GAFWLL", 5, HouseColorIndex(6)),
            make_entry(0.6),
        );
        entries.insert(
            OverlaySpriteKey {
                name: "GAWALL".into(),
                frame: 5,
            },
            make_entry(0.9),
        );
        entries.insert(tiberium_image_key("HYBRID", 1), make_entry(0.5));

        let wall_flags = OverlayTypeFlags {
            wall: true,
            ..Default::default()
        };
        assert_eq!(
            lookup_overlay_body_sprite(
                |k| entries.get(k),
                "GAFWLL",
                5,
                Some(&wall_flags),
                Some(HouseColorIndex(6)),
                Some(HouseColorIndex(2)),
            )
            .map(|e| e.uv_origin[0]),
            Some(0.6),
            "remapped wall sprite is chosen when baked for the active colour"
        );
        assert_eq!(
            lookup_overlay_body_sprite(
                |k| entries.get(k),
                "GAFWLL",
                5,
                Some(&wall_flags),
                Some(HouseColorIndex(99)),
                Some(HouseColorIndex(2)),
            )
            .map(|e| e.uv_origin[0]),
            Some(0.2),
            "unbaked override colour falls back to the match house colour before unremapped"
        );
        assert_eq!(
            lookup_overlay_body_sprite(
                |k| entries.get(k),
                "GAWALL",
                5,
                Some(&wall_flags),
                Some(HouseColorIndex(6)),
                Some(HouseColorIndex(2)),
            )
            .map(|e| e.uv_origin[0]),
            Some(0.9),
            "walls without remap pixels fall back directly to their single base entry"
        );
        let tiberium_wall_flags = OverlayTypeFlags {
            tiberium: true,
            wall: true,
            ..Default::default()
        };
        assert_eq!(
            lookup_overlay_body_sprite(
                |k| entries.get(k),
                "HYBRID",
                1,
                Some(&tiberium_wall_flags),
                Some(HouseColorIndex(6)),
                None,
            )
            .map(|e| e.uv_origin[0]),
            Some(0.5),
            "tiberium branch retains priority over wall remapping"
        );
    }
}
