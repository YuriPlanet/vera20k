//! What the scene's drawers other than the object bodies read of the
//! world's objects, captured into the presentation frame
//! (`presentation::frame`): projectiles, anims, debris, fogged buildings,
//! bridges, the radar, the sidebar and the other world overlays.

use crate::app::presentation::frame::Capture;
use std::collections::{HashMap, HashSet};

use crate::sim::game_entity::GameEntity;

/// One object's part.
#[derive(Clone, Debug, Default)]
pub(crate) struct SceneFacts {
    /// What the radar reads of it (`render::radar`).
    pub(crate) radar: crate::render::radar::RadarFacts,
}

impl SceneFacts {
    /// `location` is `ground_pose::object_location` on the live map.
    pub(crate) fn capture(
        entity: &GameEntity,
        at: &Capture<'_>,
        location: crate::sim::components::DriveCoord,
    ) -> Self {
        Self {
            radar: crate::render::radar::RadarFacts::capture(
                entity,
                location,
                at.sim,
                at.rules(),
                at.cells.as_ref(),
                at.binary_frame,
                at.player_viewer_id,
            ),
        }
    }
}

/// The frame's part that belongs to no one object.
#[derive(Clone, Debug, Default)]
pub(crate) struct SceneFrame {
    /// What the sidebar, the house UI and the sounds read of the objects
    /// (`presentation::sidebar_render`).
    pub(crate) ui: crate::app::presentation::sidebar_render::UiFrame,
    /// Each drawn building spotlight's draw inputs, by its id
    /// (`Simulation::building_spotlight` for the local player), for the
    /// Display members that are spotlights.
    pub(crate) spotlights: HashMap<u64, crate::sim::world::BuildingSpotlight>,
    /// The PsiWarning anims the local player detects
    /// (`Simulation::psi_warning_detected_by`), whose hidden byte
    /// `AnimClass::AI` clears.
    pub(crate) psi_warnings_detected: HashSet<u64>,
    /// The planning graph the current house draws, without a hovered or
    /// highlighted node (`render::planning_lines`).
    pub(crate) planning: Option<PlanningGraph>,
    /// The alpha-image light glows drawn into the tactical shroud plane,
    /// resolved against live objects at capture so lent-tick draws never
    /// read the detached entity store.
    pub(crate) alpha_shapes: Vec<crate::render::shroud_buffer::AlphaShapeDraw>,
}

/// `Simulation::planning_draw_graph` for `viewer`, with no hovered or
/// highlighted node: the draw takes those, local input, from its nodes.
#[derive(Clone, Debug)]
pub(crate) struct PlanningGraph {
    pub(crate) viewer: crate::sim::intern::InternedId,
    pub(crate) graph: crate::sim::world::PlanningDrawGraph,
}

impl SceneFrame {
    pub(crate) fn capture(at: &Capture<'_>) -> Self {
        Self {
            ui: crate::app::presentation::sidebar_render::UiFrame::capture(at),
            spotlights: spotlights(at),
            psi_warnings_detected: psi_warnings_detected(at),
            planning: at
                .capture_planning
                .then(|| at.sim.session().current_house())
                .flatten()
                .map(|viewer| PlanningGraph {
                    viewer,
                    graph: at.sim.planning_draw_graph(viewer, None, None),
                }),
            alpha_shapes: alpha_shapes(at),
        }
    }
}

/// The alpha-image glows drawn into the tactical shroud plane, resolved
/// against the live objects at capture (including Ares visibility filtering
/// and facing-frame selection).
fn alpha_shapes(at: &Capture<'_>) -> Vec<crate::render::shroud_buffer::AlphaShapeDraw> {
    let rules = at.rules();
    at.sim
        .alpha_shape_draws(rules)
        .filter_map(|shape| {
            Some(crate::render::shroud_buffer::AlphaShapeDraw {
                origin: shape.origin,
                image: rules.alpha_image(shape.image)?.clone(),
                frame: shape.frame,
            })
        })
        .collect()
}

/// The spotlights among the Display members, with what drawing reads of
/// each. The spotlights are few and the Display members many, so the
/// spotlights are asked whether they are members.
fn spotlights(at: &Capture<'_>) -> HashMap<u64, crate::sim::world::BuildingSpotlight> {
    let sim = at.sim;
    sim.spotlight_ids()
        .filter(|&id| sim.display_layers().layer_of(id).is_some())
        .filter_map(|id| {
            Some((
                id,
                sim.building_spotlight(id, at.player_viewer_id, at.rules())?,
            ))
        })
        .collect()
}

/// The PsiWarning anims (`AnimType.PsiWarning`) the local player detects.
fn psi_warnings_detected(at: &Capture<'_>) -> HashSet<u64> {
    let sim = at.sim;
    let rules = at.rules();
    let Some(viewer) = at.player_viewer_id else {
        return HashSet::new();
    };
    // Each type's `PsiWarning=` is asked once, not once per Anim by name.
    let mut psi_warning = crate::util::lookup_hash::LookupMap::default();
    sim.anims()
        .filter(|(_, anim)| {
            *psi_warning.entry(anim.type_id()).or_insert_with(|| {
                rules
                    .art()
                    .anim_runtime_config(sim.interner().resolve(anim.type_id()))
                    .is_some_and(|config| config.psi_warning)
            })
        })
        .filter(|(_, anim)| sim.psi_warning_detected_by(viewer, anim, rules))
        .map(|(&id, _)| id)
        .collect()
}
