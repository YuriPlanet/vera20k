//! Entity picking, hover-target resolution, and selection snapshot computation.
//!
//! Handles click and box selection logic, enemy target picking for attack
//! commands, and hover-target classification (friendly/enemy/structure/unit).
//!
//! Split from the presentation render path to keep files under 400 lines.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::tactical_queries;
use crate::app::types::{HoverTargetKind, PaintedAnchors, ScreenSpan};
use crate::map::entities::EntityCategory;
use crate::render::locomotor_visual::HighTerrainLift;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::vision::FogState;
use crate::sim::world::ControlProjection;

/// Selection uses the last prepared presentation sample, not a temporary
/// mutation of authoritative entities. Native callers/tests retain raw geometry.
/// Where an object is drawn is [`ScreenPickSource`]'s: the type selections
/// that read no position take any source.
pub trait PickSource: Copy {
    fn entities(&self) -> &EntityStore;
    fn terrain(&self) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        None
    }
    /// Anchors of the units actually drawn, independent of camera motion.
    fn painted_anchors(&self) -> Option<&PaintedAnchors> {
        None
    }
    /// Type facts are supplied by the live presentation view. Bare stores used
    /// for Tactical6DA380 fixtures have no rules and leave Display's gate open.
    fn type_invisible(&self, _entity: &crate::sim::game_entity::GameEntity) -> bool {
        false
    }
    /// A Building whose type has `InvisibleInGame=` (Type+0x1701).
    /// `AppendVisibleBuildingSelectables @ 0x006D9CE0` never registers one
    /// (0x006D9D5E..0x006D9D6C), so neither the point pick's anchor pass nor
    /// the band scan meets it.
    fn invisible_in_game_building(&self, _entity: &crate::sim::game_entity::GameEntity) -> bool {
        false
    }
    /// The cell's ground-list head the point picker falls back to. A bare
    /// EntityStore has no cell lists.
    fn first_ground_cell_object(&self, _cell: (u16, u16)) -> Option<CellObjectMember> {
        None
    }
    /// The cell's first Building (`Look_up_building_in_cell @ 0x0047C520`)
    /// when the session plays with FogOfWar (Scenario bit `0x1000`). A bare
    /// EntityStore has neither.
    fn fog_of_war_cell_building(&self, _cell: (u16, u16)) -> Option<u64> {
        None
    }
    /// Whether `FogState::is_object_fogged` hides live buildings from `player`:
    /// false for defeated houses and seated observers whose entire map is
    /// revealed without FogOfWar concealment.
    fn object_fog_active(&self, _player: InternedId) -> bool {
        true
    }
    /// Has the presentation left this object out of the draw plan? No pick
    /// may find what is not drawn. Only VERA's translucent fog does this;
    /// native draws every object and lets the A buffer darken it.
    fn conceals(&self, _entity: &crate::sim::game_entity::GameEntity) -> bool {
        false
    }
    /// `HouseClass::IsHumanPlayer @ 0x0050B6F0` of the object's owning house,
    /// the one owner test on the band path. `DisplayClass::BandBox_LeftUp @
    /// 0x004AB9B0` hands the per-object callback `0x004AC2B0` to the band
    /// walk (`0x004ABCE6` → `0x006D9FF0`, which normalises the rectangle and
    /// calls `Tactical::Select_These @ 0x006DA5C0` at `0x006DA05A`). The walk
    /// calls that callback for every live drawn object inside the rectangle
    /// (`0x006DA67E..0x006DA684`, `0x006DA729`), and the callback
    /// asks `+0x3C` GetOwningHouse (`0x004AC2B5`) then `0x50B6F0` of it
    /// (`0x004AC2BE..0x004AC2C5`) before the selectability virtuals `+0x138`
    /// and `+0x13C`, the limbo byte `+0x81` and `Select` `+0x14C`. The
    /// callback-less arm of Select_These asks the same question
    /// (`0x006DA6B3..0x006DA6C7`). Nothing on this path compares the owner
    /// with the local player's House pointer, so a campaign House flagged
    /// `PlayerControl=yes` (SOV04's Germans, Premier Romanov's owner)
    /// band-selects exactly like the player's own House.
    ///
    /// Band and shift-click use ControlProjection::can_order (0x0050B6F0).
    /// TypeSelect uses ControlProjection::can_select, including the narrower
    /// mode-zero PlayerControl test (0x00732580, 0x00732770, 0x006DA770).
    /// A bare EntityStore leaves the caller's exact-owner fallback in place.
    fn selection_control(&self) -> Option<ControlProjection<'_>> {
        None
    }
    /// Full runtime selectability check matching simulation selection gates
    /// (limbo, warp-out, disguise concealment, mission-only, spawned aircraft).
    /// Bare `EntityStore` fixtures without a simulation leave this open.
    fn can_select_entity(&self, _stable_id: u64, _rules: &RuleSet) -> bool {
        true
    }
    /// `VeinholeMonsterClass::Add_To_Selectables @ 0x6D4656`: the monster is
    /// not a Cell occupier, so native scores it in the anchor pass from its
    /// hole cell centre. Return `(Terrain id, projected anchor)`.
    fn selectable_veinholes(&self) -> Vec<(u64, (f32, f32))> {
        Vec::new()
    }
}
impl PickSource for &EntityStore {
    fn entities(&self) -> &EntityStore {
        self
    }
}

/// A [`PickSource`] that knows where its objects are drawn, as the point
/// pick, the band and the double-click read it. In play that is the
/// presented world ([`presented`]), which places buildings on high terrain
/// as the player's `[graphics] high_terrain_building_lift` draws them; the
/// bare stores of the tests place them as gamemd does.
pub trait ScreenPickSource: PickSource {
    /// A tag can still alter the selection before this input commits.
    fn selection_may_change(&self) -> bool {
        false
    }

    /// Where `entity` is drawn, in projected world pixels.
    fn screen_position(&self, entity: &crate::sim::game_entity::GameEntity) -> (f32, f32);
}
#[cfg(any(test, feature = "test-support"))]
impl ScreenPickSource for &EntityStore {
    fn screen_position(&self, entity: &crate::sim::game_entity::GameEntity) -> (f32, f32) {
        crate::render::locomotor_visual::screen_position(entity, HighTerrainLift::Native)
    }
}

pub trait PickWorld: ScreenPickSource {
    fn simulation(&self) -> &crate::sim::world::Simulation;
    /// The rules the Ground draw order reads (`Simulation::ground_draw_order`).
    fn rules(&self) -> Option<&RuleSet> {
        None
    }
}
impl PickSource for &crate::sim::world::Simulation {
    fn terrain(&self) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.resolved_terrain()
    }
    fn entities(&self) -> &EntityStore {
        crate::sim::world::Simulation::entities(self)
    }
    fn first_ground_cell_object(&self, cell: (u16, u16)) -> Option<CellObjectMember> {
        crate::sim::world::Simulation::first_ground_cell_object(self, cell)
    }
    fn fog_of_war_cell_building(&self, cell: (u16, u16)) -> Option<u64> {
        if !self.session().game_options().fog_of_war {
            return None;
        }
        self.occupancy().first_building_on_layer(
            cell.0,
            cell.1,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
    }
    fn object_fog_active(&self, player: InternedId) -> bool {
        !self.viewer_is_defeated(Some(player))
    }
    fn selection_control(&self) -> Option<ControlProjection<'_>> {
        Some(self.control_projection())
    }
    fn can_select_entity(&self, stable_id: u64, rules: &RuleSet) -> bool {
        self.can_select_object(stable_id, rules)
    }
    fn selectable_veinholes(&self) -> Vec<(u64, (f32, f32))> {
        self.terrain_objects()
            .veinhole_ids()
            .into_iter()
            .filter_map(|id| {
                let object = self.terrain_objects().get(id)?;
                let runtime = object.veinhole()?;
                if runtime.dead {
                    return None;
                }
                let coord = object.world_coord();
                let (screen_x, screen_y) =
                    crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
                // `Draw_It` selects at `drawpoint.Y + 49`, i.e. the cell
                // anchor before the shape's 49 px lift. Terrain's draw point
                // is that same anchor: world centre minus half a tile.
                Some((
                    id,
                    (
                        screen_x - crate::map::terrain::TILE_WIDTH / 2.0,
                        screen_y - crate::map::terrain::TILE_HEIGHT / 2.0,
                    ),
                ))
            })
            .collect()
    }
}
#[cfg(any(test, feature = "test-support"))]
impl ScreenPickSource for &crate::sim::world::Simulation {
    fn selection_may_change(&self) -> bool {
        self.has_pending_selection_gesture()
    }

    fn screen_position(&self, entity: &crate::sim::game_entity::GameEntity) -> (f32, f32) {
        crate::render::locomotor_visual::screen_position(entity, HighTerrainLift::Native)
    }
}
#[cfg(any(test, feature = "test-support"))]
impl PickWorld for &crate::sim::world::Simulation {
    fn simulation(&self) -> &crate::sim::world::Simulation {
        self
    }
}

#[derive(Clone, Copy)]
pub struct PresentedWorld<'a> {
    pub sim: &'a crate::sim::world::Simulation,
    pub rules: Option<&'a RuleSet>,
    pub painted_anchors: Option<&'a PaintedAnchors>,
    /// [`crate::app::match_runtime::tactical_queries::translucent_fog_viewer_for`].
    pub translucent_viewer: Option<InternedId>,
    /// Where buildings on high terrain are drawn, and so picked
    /// ([`crate::app::config::Config::high_terrain_building_lift`]).
    pub high_terrain: HighTerrainLift,
}
impl PickSource for PresentedWorld<'_> {
    fn terrain(&self) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim.resolved_terrain()
    }
    fn painted_anchors(&self) -> Option<&PaintedAnchors> {
        self.painted_anchors
    }
    fn type_invisible(&self, entity: &crate::sim::game_entity::GameEntity) -> bool {
        self.rules
            .and_then(|rules| self.sim.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.invisible)
    }
    fn invisible_in_game_building(&self, entity: &crate::sim::game_entity::GameEntity) -> bool {
        entity.category() == EntityCategory::Structure
            && self
                .rules
                .and_then(|rules| self.sim.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.invisible_in_game)
    }
    fn entities(&self) -> &EntityStore {
        self.sim.entities()
    }
    fn first_ground_cell_object(&self, cell: (u16, u16)) -> Option<CellObjectMember> {
        self.sim.first_ground_cell_object(cell)
    }
    fn fog_of_war_cell_building(&self, cell: (u16, u16)) -> Option<u64> {
        PickSource::fog_of_war_cell_building(&self.sim, cell)
    }
    fn object_fog_active(&self, player: InternedId) -> bool {
        PickSource::object_fog_active(&self.sim, player)
    }
    fn conceals(&self, entity: &crate::sim::game_entity::GameEntity) -> bool {
        let Some(viewer) = self.translucent_viewer else {
            return false;
        };
        tactical_queries::translucent_fog_conceals_entity(self.sim, viewer, entity)
            || (entity.category() == EntityCategory::Structure
                && self
                    .rules
                    .and_then(|rules| self.sim.object_type(entity.type_ref(), rules))
                    .and_then(|object| {
                        tactical_queries::civilian_exterior_owner(self.sim, viewer, entity, object)
                    })
                    .is_some())
    }
    fn selection_control(&self) -> Option<ControlProjection<'_>> {
        Some(self.sim.control_projection())
    }
    fn can_select_entity(&self, stable_id: u64, rules: &RuleSet) -> bool {
        self.sim.can_select_object(stable_id, rules)
    }
    fn selectable_veinholes(&self) -> Vec<(u64, (f32, f32))> {
        PickSource::selectable_veinholes(&self.sim)
    }
}
impl ScreenPickSource for PresentedWorld<'_> {
    fn selection_may_change(&self) -> bool {
        self.sim.has_pending_selection_gesture()
    }

    fn screen_position(&self, entity: &crate::sim::game_entity::GameEntity) -> (f32, f32) {
        if let Some(&[x, y]) = self
            .painted_anchors
            .and_then(|drawn| drawn.get(&entity.stable_id()))
        {
            return (x, y);
        }
        let (x, y) = crate::render::locomotor_visual::screen_position(entity, self.high_terrain);
        (
            x,
            y - f32::from(
                self.sim
                    .entities()
                    .ion_blast_lift_pixels(entity.stable_id()),
            ),
        )
    }
}
impl PickWorld for PresentedWorld<'_> {
    fn simulation(&self) -> &crate::sim::world::Simulation {
        self.sim
    }
    fn rules(&self) -> Option<&RuleSet> {
        self.rules
    }
}
pub fn presented_for<'a>(
    config: &'a crate::app::config::Config,
    sim_runtime: &'a SimHost,
    sandbox_full_visibility: bool,
    painted_anchors: Option<&'a PaintedAnchors>,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    sim: &'a crate::sim::world::Simulation,
) -> PresentedWorld<'a> {
    PresentedWorld {
        sim,
        rules,
        painted_anchors,
        translucent_viewer: tactical_queries::translucent_fog_viewer_for(
            config,
            sandbox_full_visibility,
            sim_runtime.local_player_owner(),
            sim,
        ),
        high_terrain: config.high_terrain_building_lift(),
    }
}

/// Elliptical distance threshold for picking objects at a screen point.
/// `dx*dx + 0.5*dy*dy < 200` with 0.5 Y-weight compensating for isometric projection.
/// Max horizontal reach: sqrt(200) ≈ 14px, max vertical reach: sqrt(400) = 20px.
const PICK_DISTANCE_THRESHOLD: f32 = 200.0;
/// The simulation's house table, as the picker needs it: owner → player state.
type HouseStates = crate::sim::houses::Houses;

use crate::sim::command::SelectionKind;
pub use crate::sim::command::SelectionMutation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeSelectTapResult {
    pub mutation: SelectionMutation,
    pub outcome: crate::app::types::TypeSelectOutcome,
    pub across_map: bool,
}

/// EntityStore keys are monotonic object identities, hence creation order.
pub fn map_entity_creation_order(entities: &EntityStore) -> Vec<u64> {
    entities.values().map(|entity| entity.stable_id()).collect()
}

/// Y-axis weight in the elliptical pick distance formula.
/// Makes the hit zone taller than wide, matching the isometric projection where
/// units appear elongated vertically.
const PICK_Y_WEIGHT: f32 = 0.5;

/// Compute the elliptical pick distance for object selection.
/// Returns `dx² + 0.5 * dy²` — an ellipse wider vertically than horizontally.
fn pick_distance_sq(dx: f32, dy: f32) -> f32 {
    dx * dx + PICK_Y_WEIGHT * dy * dy
}

/// The object under the cursor that DetermineAction sees, for the cursor and
/// the click. ProcessClickCoords692515 calls TacticalPick6DA380 once before
/// passing that same identity to DetermineAction and LeftUp693271/69328B:
/// a Techno classified for the local player, or a Terrain object.
pub fn hover_object_at_point(
    source: impl PickWorld,
    world_x: f32,
    world_y: f32,
    local_owner: &str,
    ignore_visibility: bool,
) -> Option<HoverObject> {
    tactical_hover_object_at_point(
        source,
        None::<std::iter::Empty<_>>,
        world_x,
        world_y,
        local_owner,
        ignore_visibility,
        false,
    )
}

/// Pick from nearby spans in display order. Tooltips need just the
/// object, including in an observer view with no player to classify it for.
pub fn pick_object_with_spans<'a>(
    source: impl PickWorld,
    pick_spans: Option<impl Iterator<Item = (&'a u64, ScreenSpan)>>,
    world_x: f32,
    world_y: f32,
    viewer: Option<InternedId>,
    ignore_visibility: bool,
) -> Option<CellObjectMember> {
    let sim = source.simulation();
    let fog = (!ignore_visibility).then_some(sim.fog());
    let pick = |order: &mut dyn Iterator<Item = &u64>| {
        pick_object_at_point(
            source,
            order,
            fog,
            viewer,
            world_x,
            world_y,
            sim.resolved_terrain(),
        )
    };
    match pick_spans {
        Some(spans) => {
            // A drawn unit may have moved beyond the span at its new position.
            // Test the anchors on screen once, keeping the draw list's order
            // for ties. Most cursor positions have no more than one candidate.
            let nearby: Vec<u64> = source
                .painted_anchors()
                .into_iter()
                .flatten()
                .filter_map(|(&id, &[x, y])| {
                    (pick_distance_sq(x - world_x, y - world_y) < PICK_DISTANCE_THRESHOLD)
                        .then_some(id)
                })
                .collect();
            let picked = pick(&mut spans.filter_map(|(id, span)| {
                (may_pick(span, world_x, world_y) || nearby.contains(id)).then_some(id)
            }));
            // The cross-check picks again over every drawn object: debug
            // builds only.
            if cfg!(debug_assertions) {
                let unfiltered =
                    pick(&mut tactical_queries::display_draw_ids(sim, source.rules()).iter());
                assert_eq!(
                    picked, unfiltered,
                    "the pick's pre-filter passed by the object at {world_x}, {world_y}"
                );
            }
            picked
        }
        None => pick(&mut tactical_queries::display_draw_ids(sim, source.rules()).iter()),
    }
}

/// Whether an object whose span is `span` can win the pick at `x`, `y`: its
/// pick point lies in the span, and `dx² + 0.5·dy² < 200`
/// ([`PICK_DISTANCE_THRESHOLD`]) needs `|dx|` under 14.2 and `|dy|` under 20.
fn may_pick(span: ScreenSpan, x: f32, y: f32) -> bool {
    (span.x - x).abs() < 15.0 && y > span.top - 21.0 && y < span.bottom + 21.0
}

/// Live tactical hover admission, separate from raw geometric picking.
/// ScrollClass::UpdateMouseScrolling (0x00692F30, gate 0x00692F3D) skips
/// TacticalPick while input is locked. All frame hover consumers share this
/// gate, including health bars, even while the hidden pointer keeps moving.
/// Native Display (0x004AAEEC) sets Techno+0x431 and Techno AI (0x006F9E65)
/// clears it. This immediate suppression does not retain that old flag until
/// its object's next AI visit; lock/pause transition timing remains a residual.
pub fn tactical_hover_object_at_point<'a>(
    source: impl PickWorld,
    pick_spans: Option<impl Iterator<Item = (&'a u64, ScreenSpan)>>,
    world_x: f32,
    world_y: f32,
    local_owner: &str,
    ignore_visibility: bool,
    input_locked: bool,
) -> Option<HoverObject> {
    if input_locked {
        return None;
    }
    let sim = source.simulation();
    match pick_object_with_spans(
        source,
        pick_spans,
        world_x,
        world_y,
        sim.interner().get(local_owner),
        ignore_visibility,
    )? {
        CellObjectMember::Entity(id) => hover_object_by_id(sim, id, local_owner),
        CellObjectMember::Terrain(id) => Some(HoverObject::Terrain(id)),
    }
}

/// Classify an identity already picked by a retained input source (radar or
/// tactical). Do not perform another geometric pick at its coordinates.
pub fn hover_object_by_id(
    sim: &crate::sim::world::Simulation,
    stable_id: u64,
    local_owner: &str,
) -> Option<HoverObject> {
    let entity = sim.entities().get(stable_id)?;
    let is_structure = entity.category() == EntityCategory::Structure;
    // What_Action asks the actor's house, here the local player's
    // (HouseClass::Is_Ally_ByObject4F9A90 at 7003C4).
    let is_friendly = crate::map::houses::is_allied_with(
        sim.house_alliances().as_map(),
        local_owner,
        sim.interner().resolve(entity.owner()),
    );
    let kind = match (is_friendly, is_structure) {
        (true, true) => HoverTargetKind::FriendlyStructure,
        (true, false) => HoverTargetKind::FriendlyUnit,
        (false, true) => HoverTargetKind::EnemyStructure,
        (false, false) => HoverTargetKind::EnemyUnit,
    };
    Some(HoverObject::Techno(HoverTargetKindWithId {
        kind,
        stable_id,
    }))
}

/// The Techno [`hover_object_at_point`] finds, for consumers that answer a
/// Terrain object under the cursor as its cell.
pub fn hover_target_at_point(
    source: impl PickWorld,
    world_x: f32,
    world_y: f32,
    local_owner: &str,
    ignore_visibility: bool,
) -> Option<HoverTargetKindWithId> {
    hover_object_at_point(source, world_x, world_y, local_owner, ignore_visibility)?.techno()
}

/// What [`hover_object_at_point`] found under the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverObject {
    Techno(HoverTargetKindWithId),
    /// A Terrain object, reached only through the clicked cell's list.
    Terrain(u64),
}

impl HoverObject {
    pub fn techno(self) -> Option<HoverTargetKindWithId> {
        match self {
            Self::Techno(target) => Some(target),
            Self::Terrain(_) => None,
        }
    }

    /// The object's id in the shared runtime-object namespace.
    pub fn id(self) -> u64 {
        match self {
            Self::Techno(target) => target.stable_id,
            Self::Terrain(id) => id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoverTargetKindWithId {
    pub kind: HoverTargetKind,
    pub stable_id: u64,
}

#[cfg(any(test, feature = "test-support"))]
pub fn compute_click_selection_snapshot(
    entities: &EntityStore,
    encounter_order: &[u64],
    current_selection: &[u64],
    fog: Option<&FogState>,
    local_owner: Option<&str>,
    world_x: f32,
    world_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Option<SelectionMutation> {
    compute_click_selection_snapshot_for_source(
        entities,
        encounter_order,
        current_selection,
        fog,
        local_owner,
        world_x,
        world_y,
        additive,
        rules,
        interner,
        None,
    )
}

pub fn compute_click_selection_snapshot_for_source(
    source: impl ScreenPickSource,
    encounter_order: &[u64],
    current_selection: &[u64],
    fog: Option<&FogState>,
    local_owner: Option<&str>,
    world_x: f32,
    world_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<SelectionMutation> {
    let entities = source.entities();
    let Some(picked_sid) = pick_entity_at_point(
        source,
        encounter_order,
        fog,
        local_owner,
        world_x,
        world_y,
        interner,
        terrain,
    ) else {
        // Non-shift click clears selection; shift-click with no hit keeps it.
        return if additive || current_selection.is_empty() {
            None
        } else {
            Some(SelectionMutation {
                clear: true,
                ..Default::default()
            })
        };
    };

    let (picked, picked_core) = entities.get_with_core(picked_sid)?;
    let type_str = interner.map_or("", |i| i.resolve(picked.type_ref()));
    // A nonempty selection delegates to WhatActionOnObject; its source/target
    // and modifier gates differ. Don't apply the no-selection leaf to that
    // path or forced/type selection.
    let player = local_owner.and_then(|owner| interner.and_then(|i| i.get(owner)));
    let object_fog_active = player.is_none_or(|p| source.object_fog_active(p));
    let admitted = (!current_selection.is_empty()
        || !no_selection_refuses_select(picked, fog, player, object_fog_active))
        && static_selection_gate(picked, picked_core, type_str, rules)
        && rules.is_none_or(|rules| source.can_select_entity(picked_sid, rules));
    // A shift-click adds when the selection it is joining is the local player's,
    // whatever was clicked. The native toggle-select arm (action 8,
    // `cmp ebx, 8` at 0x004ABD24; the ordinary ACTION_SELECT arm at
    // 0x004ABDC5..0x004ABE4A is the one that clears first) asks
    // `HouseClass__IsHumanPlayer(CurrentObjects[0]->Owner)` — 0x004ABD42 loads
    // `CurrentObjects[0]`, calls its owner virtual `+0x3C`, and 0x004ABD50 calls
    // 0x0050B6F0 (`house == g_PlayerPtr` in a nonzero game mode, 0x0050B716;
    // the House's IsHuman/PlayerControl bytes in a campaign, 0x0050B6F9 and
    // 0x0050B703); a false answer at 0x004ABD57 jumps to the replace path. It
    // is a test on what is ALREADY selected, never on whether the clicked
    // object matches it.
    //
    // Enemy clicks genuinely reach this arm. `TechnoClass__What_Action_OnObject`
    // 0x006FFEC0 short-circuits to toggle-select (`mov eax, 8` at 0x00700107)
    // whenever the
    // Shift pair `DAT_00A8EC08`/`0C` is down and the Ctrl pair is not — gated on
    // `IsHumanPlayer` of the SELECTED object's owner `[ESI+0x21C]`, with no test
    // on the clicked object at all.
    //
    // That first test is only half the decision. The arm's add branch calls the
    // clicked object's vtable `+0x14C` Select (`TechnoClass__Select`
    // 0x006FBFA0, 0x004ABDBA), whose `ObjectClass__Select` 0x005F4520 runs
    // `Unselect_All_With_Mode_Reset` 0x0048DC90 (0x005F45AF..0x005F45F8) when
    // the new object is not the player's. The selection ledger owns that Select
    // (`resolve_selection_mutation`): shift-clicking an enemy while your own
    // army is selected drains the army and leaves the enemy alone selected,
    // and an enemy that Select refuses leaves the army selected.
    // Residual: a pick this gate refuses answers no snapshot, so it starts no
    // action-line timer; native starts it after the toggle arm (0x004ABFAE).
    // Visible only as a missing line flash on such a refused Shift-click.
    //
    // VERA-internal: gamemd always has a `g_PlayerPtr`, so it has no answer for
    // "the local house is unknown". Sandbox and test callers pass no owner, and
    // those keep the ordinary add/toggle rather than being forced down the
    // replace path. gamemd equivalent UNCHECKED because the state cannot arise —
    // both production call sites always pass a resolved owner and interner.
    let selection_is_local =
        first_selected_is_players(source, current_selection, local_owner, interner);
    let kind = if additive && admitted && source.selection_may_change() {
        SelectionKind::Toggle
    } else {
        SelectionKind::Direct
    };

    if !additive || current_selection.is_empty() || !selection_is_local {
        return admitted.then(|| SelectionMutation {
            kind,
            clear: true,
            select: vec![picked_sid],
            ..Default::default()
        });
    }
    if current_selection.contains(&picked_sid) {
        Some(SelectionMutation {
            kind,
            deselect: vec![picked_sid],
            ..Default::default()
        })
    } else {
        admitted.then(|| SelectionMutation {
            kind,
            select: vec![picked_sid],
            ..Default::default()
        })
    }
}

/// BandBox_LeftUp's toggle arm (action 8) runs only while the first selected
/// object's House passes IsHumanPlayer (`0x004ABD35..0x004ABD57`,
/// `0x0050B6F0`); otherwise the click becomes action 7, which unselects all
/// (`0x004ABE4A`) before it selects, with or without T held (`0x004ABE67`).
fn first_selected_is_players(
    source: impl PickSource,
    current_selection: &[u64],
    local_owner: Option<&str>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    current_selection
        .first()
        .and_then(|id| source.entities().get(*id))
        .is_some_and(|entity| match (local_owner, interner) {
            (Some(owner), Some(names)) => source
                .selection_control()
                .map(|control| control.can_order(entity.owner()))
                .unwrap_or_else(|| names.resolve(entity.owner()).eq_ignore_ascii_case(owner)),
            _ => true,
        })
}

/// Did the band box catch anything at all?
///
/// gamemd asks this before it clears the selection, and the question is far
/// looser than "which objects join the selection": it walks the drawn-object
/// list and accepts any live object inside the rectangle — no owner filter, no
/// `Selectable=`, no limbo or docked test. A rectangle holding nothing but enemy
/// units, or a single building, still counts as caught and still replaces the
/// selection. A rectangle holding nothing at all leaves the selection untouched
/// and the release falls through to the ordinary click/action path.
///
/// Limbo is the one exclusion, and it is a registration property rather than a
/// filter: an object without map presence is never in the drawn-object list, so
/// a passenger inside a transport cannot make a rectangle "non-empty".
///
/// The list is not shroud-filtered. Mobile objects append themselves from
/// inside their own draw routine (`UnitClass::DrawIt` registers at
/// `0x0073CF6B`), which the object loop `0x006D8DB0` reaches with no shroud
/// test, the shroud only masking their pixels; buildings are appended in bulk
/// from the whole building array. A rectangle over black shroud therefore
/// catches an enemy beneath it and replaces the selection. The loop's FogOfWar
/// test, `MapClass::IsFogged @ 0x005865E0`, always answers no, so FogOfWar
/// changes nothing here.
///
/// The registration helper (`0x006D9EF0`) is called only from draw routines:
/// `UnitClass::DrawIt`, `InfantryClass::DrawIt` (its two draw paths),
/// `AircraftClass::Draw_It` and the VeinholeMonster's draw (`0x0074D558`,
/// Tiberian Sun content). Nothing outside a draw routine registers an object.
pub fn band_rect_contains_drawn_object(
    source: impl ScreenPickSource,
    encounter_order: &[u64],
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> bool {
    let entities = source.entities();
    encounter_order.iter().any(|id| {
        let Some((entity, status)) = entities.get_with_status(*id) else {
            return false;
        };
        if !status.is_object_alive() || status.in_limbo() {
            return false;
        }
        let (sx, sy) = source.screen_position(entity);
        if !(sx >= min_x && sx <= max_x && sy >= min_y && sy <= max_y) {
            return false;
        }
        if entity.category() == EntityCategory::Structure {
            // Bulk-registered, shroud or no shroud, frozen in fog or not:
            // AppendVisibleBuildingSelectables 0x006D9CE0 tests only +0x90,
            // +0x74 and InvisibleInGame (Type+0x1701, 0x006D9D5E..0x006D9D6C).
            // Translucent fog leaves that alone; a frozen building's
            // FoggedObject still draws in both fog modes.
            return !source.invisible_in_game_building(entity);
        }
        !source.conceals(entity)
    })
}

/// Whether `Tactical::PickObjectAtScreenPoint @ 0x006DA380` considers a
/// Techno under the cursor: alive and out of limbo, and, unless the player
/// owns it (`+0x41A`), not cloaked (CloakState 2) or with the cell of its
/// GetCoords (`0x006DA425`) under the player's sensors. `+0x41A` is the owned-by-the-local-player byte
/// (`TechnoClass::PointerExpired @ 0x007077C0` clears it with `pOwner`), so
/// an ally's cloaked object is not exempt. `DisplayClass::ProcessClickCoords`
/// asks the cloak test again of the object it returns (`0x00692529..0x0069257F`),
/// and that one object is what both DetermineAction and BandBox_LeftUp get
/// (`ScrollClass::HandleMouseMessage`, `0x00693271` → `0x0069328B`). So an
/// unsensed submerged submarine is no object to hover, click or select.
///
/// Without fog (sandbox full visibility) or a known player, only the first
/// part applies. ProcessClickCoords also drops its chosen nonlocal object's
/// TypeInvisible (`+0xC9A`, `0x0069256B..0x0069257F`) after the scan; that
/// gate is applied after the winner below. Building's InvisibleInGame can
/// derive this byte too. Tooltips retain their separately repeated gate.
pub fn pick_admits_object(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    fog: Option<&FogState>,
    player: Option<InternedId>,
) -> bool {
    if !status.is_object_alive() || status.in_limbo() {
        return false;
    }
    let (Some(fog), Some(player)) = (fog, player) else {
        return true;
    };
    //6DA3FF reads retained Techno+41A. Its owner classifies this at
    // InitManagers6F3F43 and ChangeOwner70173B; save/load preserves the byte.
    entity.seldom.discovery.owned_by_current_house()
        || !entity.cloak().is_some_and(|cloak| cloak.is_fully_cloaked())
        || fog.senses_object_for_house(player, entity)
}

/// Would the local player see this object drawn right now? Presentation's
/// screen-selection rule ([`crate::app::match_runtime::tactical_queries::object_shown_to_local_owner`]).
///
/// Deliberately distinct from the eligibility gate's visibility tail: with no
/// fog state at all (the sandbox full-visibility switch) everything is drawn,
/// where the eligibility gate falls back to an owner test.
fn is_drawn_for_local_owner(
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    entity_owner: &str,
    entity: &crate::sim::game_entity::GameEntity,
    local_owner_id: Option<InternedId>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    let Some((fog, alliances)) = fog else {
        // Sandbox full visibility: everything is drawn.
        return true;
    };
    crate::app::match_runtime::tactical_queries::object_shown_to_local_owner(
        local_owner,
        local_owner_id,
        fog,
        alliances,
        &entity.position,
        entity_owner,
        false,
        terrain,
    )
}

/// Resolve a band-box release into the selection snapshot to commit.
///
/// Three outcomes, matching the native release:
/// * `None` — the rectangle caught no drawn object (or a shift-drag added
///   nothing). The selection is left exactly as it was.
/// * `Some(list)` — the rectangle caught something. A plain drag replaces the
///   selection with the eligible members; a shift drag **adds** them.
///
/// A rectangle that caught something but nothing eligible — a box over an enemy
/// patrol, say — returns an empty list, because the native clear runs before the
/// per-object filter does.
#[cfg(any(test, feature = "test-support"))]
pub fn compute_box_selection_snapshot(
    entities: &EntityStore,
    preflight_order: &[u64],
    encounter_order: &[u64],
    current_selection: &[u64],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    houses: Option<&HouseStates>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Option<SelectionMutation> {
    compute_box_selection_snapshot_for_source(
        entities,
        preflight_order,
        encounter_order,
        current_selection,
        fog,
        local_owner,
        min_x,
        min_y,
        max_x,
        max_y,
        additive,
        rules,
        houses,
        interner,
    )
}

pub fn compute_box_selection_snapshot_for_source(
    source: impl ScreenPickSource,
    preflight_order: &[u64],
    encounter_order: &[u64],
    current_selection: &[u64],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    houses: Option<&HouseStates>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Option<SelectionMutation> {
    if !band_rect_contains_drawn_object(source, preflight_order, min_x, min_y, max_x, max_y) {
        return None;
    }
    let mut candidates = entities_in_rect(
        source,
        encounter_order,
        fog.map(|(fog, _)| fog),
        local_owner,
        min_x,
        min_y,
        max_x,
        max_y,
        rules,
        houses,
        interner,
    );
    // A shift band only adds. With pending callbacks, a predicted member
    // may still need its own attempt after those callbacks finish.
    if additive && !source.selection_may_change() {
        candidates.retain(|id| !current_selection.contains(id));
    }
    if additive && candidates.is_empty() {
        return None;
    }
    Some(SelectionMutation {
        clear: !additive,
        select: candidates,
        kind: SelectionKind::Band,
        ..Default::default()
    })
}

pub fn compute_type_select_tap(
    source: impl PickSource,
    screen_order: &[u64],
    map_order: &[u64],
    current_selection: &[u64],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
    across_map: bool,
) -> TypeSelectTapResult {
    let entities = source.entities();
    let control = source.selection_control();
    let mut mutation = SelectionMutation::default();
    let mut selected = current_selection.to_vec();
    if selected.len() == 1 {
        // `Tactical::Unselect_If_Not_Owned @ 0x006DA770`.
        let nonlocal = entities.get(selected[0]).is_some_and(|entity| {
            !type_select_owner_admits(control.as_ref(), local_owner, entity, interner)
        });
        if nonlocal {
            mutation.deselect.push(selected[0]);
            selected.clear();
        }
    }

    let mut seeds: Vec<TypeSelectionSeed> = Vec::new();
    for id in selected.iter().copied() {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        push_type_select_entity_seeds(&mut seeds, entity, rules, interner, ifv_type_select);
    }
    if seeds.is_empty() {
        // `TypeSelectCommand::ExecuteTap @ 0x00732950` has no seedless return:
        // no screen object matches, so the scope byte B0FE64 turns to the map
        // (0x00732AAD), and a held-T click or band that follows selects across
        // the map (`TypeSelect__SelectExactTypeBatch` reads it at 0x007327D3).
        return TypeSelectTapResult {
            mutation,
            outcome: crate::app::types::TypeSelectOutcome::Empty,
            across_map: true,
        };
    }

    if !across_map {
        let visible = type_select_candidates(
            source,
            control.as_ref(),
            screen_order,
            &seeds,
            fog,
            local_owner,
            rules,
            interner,
            ifv_type_select,
            true,
        );
        if visible.iter().any(|id| !selected.contains(id)) {
            mutation.select.extend(type_select_final_admissions(
                entities, &visible, rules, interner,
            ));
            return TypeSelectTapResult {
                mutation,
                outcome: crate::app::types::TypeSelectOutcome::Screen,
                across_map: false,
            };
        }
    }

    let map_candidates = type_select_candidates(
        source,
        control.as_ref(),
        map_order,
        &seeds,
        None,
        local_owner,
        rules,
        interner,
        ifv_type_select,
        false,
    );
    mutation.select.extend(type_select_final_admissions(
        entities,
        &map_candidates,
        rules,
        interner,
    ));
    TypeSelectTapResult {
        mutation,
        outcome: crate::app::types::TypeSelectOutcome::Map,
        across_map: true,
    }
}

/// Ares GetSelectionGroupID1003DB30/1003DB50 and strcmpi10003990, used by
/// IDMatches732C30 ->1004A490, click/band4ABD6C..4ABE58 ->10041760 and
/// PlayerOwnedAliveAndNamed7327AA ->10041CD0. The rules owner provides the
/// same key for all these callers; ownership, scope and admission stay here.
///
/// A Gunner's Phobos `GetGunnerID` is the extra group its current weapon mode
/// contributes. It is resolved when the seed is made so the selection pass
/// compares labels without looking up the type again.
#[derive(Debug, Clone)]
struct TypeSelectionSeed {
    type_ref: InternedId,
    category: EntityCategory,
    ifv_group: Option<Box<str>>,
}

/// The selected or banded seeds and the Gunner groups they contributed.
/// Phobos `IFVGroups` gates a candidate Gunner only when at least one
/// selected object contributed a group; a non-Gunner candidate is never
/// filtered by that layer.
struct TypeSelectionCriteria {
    seeds: Vec<TypeSelectionSeed>,
    ifv_groups: Vec<Box<str>>,
}

impl TypeSelectionCriteria {
    fn from_seeds(seeds: &[TypeSelectionSeed]) -> Self {
        let mut ifv_groups: Vec<Box<str>> = Vec::new();
        for group in seeds.iter().filter_map(|seed| seed.ifv_group.as_deref()) {
            if !ifv_groups
                .iter()
                .any(|known| known.eq_ignore_ascii_case(group))
            {
                ifv_groups.push(group.into());
            }
        }
        Self {
            seeds: seeds.to_vec(),
            ifv_groups,
        }
    }

    fn matches(
        &self,
        candidate: &TypeSelectionSeed,
        rules: Option<&RuleSet>,
        interner: Option<&crate::sim::intern::StringInterner>,
    ) -> bool {
        if !self
            .seeds
            .iter()
            .any(|seed| base_type_selection_matches(seed, candidate, rules, interner))
        {
            return false;
        }
        let Some(group) = candidate.ifv_group.as_deref() else {
            return true;
        };
        if self.ifv_groups.is_empty() {
            return true;
        }
        // `TechnoClass_IDMatches` compares the candidate's current-mode group
        // against the operation's whole `IFVGroups` set, after the base match.
        if self
            .ifv_groups
            .iter()
            .any(|known| known.eq_ignore_ascii_case(group))
        {
            return true;
        }
        false
    }
}

fn base_type_selection_matches(
    left: &TypeSelectionSeed,
    right: &TypeSelectionSeed,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    if let (Some(rules), Some(interner)) = (rules, interner)
        && rules.ares()
    {
        return rules
            .type_selection_key(left.category.into(), interner.resolve(left.type_ref))
            .eq_ignore_ascii_case(
                rules.type_selection_key(right.category.into(), interner.resolve(right.type_ref)),
            );
    }
    left.type_ref == right.type_ref
}

fn same_type_selection_seed(
    left: &TypeSelectionSeed,
    right: &TypeSelectionSeed,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    if !base_type_selection_matches(left, right, rules, interner) {
        return false;
    }
    match (left.ifv_group.as_deref(), right.ifv_group.as_deref()) {
        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
        (None, None) => true,
        _ => false,
    }
}

fn entity_ifv_group(
    entity: &crate::sim::game_entity::GameEntity,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
) -> Option<Box<str>> {
    let rules = rules?;
    let interner = interner?;
    rules
        .ifv_selection_group(
            entity.category().into(),
            interner.resolve(entity.type_ref()),
            entity.current_weapon_number(),
            ifv_type_select,
        )
        .map(|group| group.into_owned().into_boxed_str())
}

fn entity_type_selection_seed(
    entity: &crate::sim::game_entity::GameEntity,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
) -> TypeSelectionSeed {
    TypeSelectionSeed {
        type_ref: entity.type_ref(),
        category: entity.category(),
        ifv_group: entity_ifv_group(entity, rules, interner, ifv_type_select),
    }
}

fn push_type_select_seed(
    seeds: &mut Vec<TypeSelectionSeed>,
    seed: TypeSelectionSeed,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) {
    if !seeds
        .iter()
        .any(|existing| same_type_selection_seed(existing, &seed, rules, interner))
    {
        seeds.push(seed);
    }
}

/// One object's TypeSelect seeds: its exact type and, while
/// `General/TypeSelectUseDeploy` admits it, the types it deploys into and
/// undeploys into (`TypeSelectCommand::ExecuteTap @ 0x00732950` seeds the walk
/// this way). Shared by the T tap and VERA's right-click-orders double-click.
fn push_type_select_entity_seeds(
    seeds: &mut Vec<TypeSelectionSeed>,
    entity: &crate::sim::game_entity::GameEntity,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
) {
    let own = interner.map_or("", |i| i.resolve(entity.type_ref()));
    push_type_select_seed(
        seeds,
        entity_type_selection_seed(entity, rules, interner, ifv_type_select),
        rules,
        interner,
    );
    if rules.is_none_or(RuleSet::type_select_uses_deploy)
        && let Some(object) = rules.and_then(|r| r.object(own))
    {
        if let Some(deploys_into) = object.deploys_into.as_deref()
            && let Some(type_ref) = interner.and_then(|i| i.get(deploys_into))
        {
            push_type_select_seed(
                seeds,
                TypeSelectionSeed {
                    type_ref,
                    category: EntityCategory::Structure,
                    ifv_group: None,
                },
                rules,
                interner,
            );
        }
        if let Some(undeploys_into) = object.undeploys_into.as_deref()
            && let Some(type_ref) = interner.and_then(|i| i.get(undeploys_into))
        {
            push_type_select_seed(
                seeds,
                TypeSelectionSeed {
                    type_ref,
                    category: EntityCategory::Unit,
                    ifv_group: None,
                },
                rules,
                interner,
            );
        }
    }
}

fn type_select_candidates(
    source: impl PickSource,
    control: Option<&ControlProjection<'_>>,
    source_order: &[u64],
    seeds: &[TypeSelectionSeed],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
    screen_only: bool,
) -> Vec<u64> {
    let entities = source.entities();
    let criteria = TypeSelectionCriteria::from_seeds(seeds);
    let local_owner_id = local_owner.and_then(|owner| interner.and_then(|i| i.get(owner)));
    source_order
        .iter()
        .filter_map(|id| {
            let (entity, status) = entities.get_with_status(*id)?;
            let owner = interner.map_or("", |i| i.resolve(entity.owner()));
            let type_id = interner.map_or("", |i| i.resolve(entity.type_ref()));
            let candidate = entity_type_selection_seed(entity, rules, interner, ifv_type_select);
            if !status.is_object_alive()
                || !type_select_owner_admits(control, local_owner, entity, interner)
                || !criteria.matches(&candidate, rules, interner)
                || (screen_only
                    && entity.category() != EntityCategory::Structure
                    && !is_drawn_for_local_owner(
                        fog,
                        local_owner,
                        owner,
                        entity,
                        local_owner_id,
                        source.terrain(),
                    ))
            {
                return None;
            }
            let dynamic = selection_dynamic_prefix(entity, entities, rules, interner)
                && type_is_selectable(type_id, rules);
            // The ID match's independent building arm (732C61..732C83)
            // admits UndeploysInto even when the dynamic virtual refuses it.
            let structure_admission = entity.category() == EntityCategory::Structure
                && rules.is_some_and(|rules| rules.structure_type_selectable(type_id));
            (dynamic || structure_admission).then_some(*id)
        })
        .collect()
}

/// The owner arm of the T key's predicates, asked of the object's House
/// ([ControlProjection::can_select]). A world without a local player
/// keeps every owner, as the headless fixtures always have; a source without
/// a house table falls back to exact local-owner identity.
fn type_select_owner_admits(
    control: Option<&ControlProjection<'_>>,
    local_owner: Option<&str>,
    entity: &crate::sim::game_entity::GameEntity,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    local_owner.is_none_or(|local| {
        control
            .map(|control| control.can_select(entity.owner()))
            .unwrap_or_else(|| {
                interner
                    .map_or("", |i| i.resolve(entity.owner()))
                    .eq_ignore_ascii_case(local)
            })
    })
}

fn type_select_final_admissions(
    entities: &EntityStore,
    candidates: &[u64],
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Vec<u64> {
    candidates
        .iter()
        .copied()
        .filter(|id| {
            entities.get_with_core(*id).is_some_and(|(entity, core)| {
                let type_id = interner.map_or("", |i| i.resolve(entity.type_ref()));
                static_selection_gate(entity, core, type_id, rules)
            })
        })
        .collect()
}

pub fn compute_type_select_click_mutation(
    source: impl PickSource,
    scope_order: &[u64],
    current_selection: &[u64],
    clicked_id: u64,
    additive: bool,
    local_owner: Option<&str>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
) -> SelectionMutation {
    let Some((clicked, clicked_core)) = source.entities().get_with_core(clicked_id) else {
        return SelectionMutation::default();
    };
    let clicked_type_str = interner.map_or("", |i| i.resolve(clicked.type_ref()));
    if !static_selection_gate(clicked, clicked_core, clicked_type_str, rules)
        || !rules.is_none_or(|rules| source.can_select_entity(clicked_id, rules))
    {
        return SelectionMutation::default();
    }
    let clicked_type = entity_type_selection_seed(clicked, rules, interner, ifv_type_select);
    let control = source.selection_control();
    let additive = additive
        && (current_selection.is_empty()
            || first_selected_is_players(source, current_selection, local_owner, interner));
    if additive && current_selection.contains(&clicked_id) {
        return SelectionMutation {
            deselect: matching_type_group(
                source,
                control.as_ref(),
                scope_order,
                clicked_type.clone(),
                local_owner,
                rules,
                interner,
                ifv_type_select,
                false,
            )
            .into_iter()
            .filter(|id| current_selection.contains(id))
            .collect(),
            ..Default::default()
        };
    }
    SelectionMutation {
        clear: !additive,
        select: matching_type_group(
            source,
            control.as_ref(),
            scope_order,
            clicked_type,
            local_owner,
            rules,
            interner,
            ifv_type_select,
            true,
        ),
        ..Default::default()
    }
}

/// VERA right-click orders: a double-click on an object selects every object
/// of its type that the local player controls and that the screen currently
/// shows, the T key's screen pass applied to the object under the cursor
/// instead of the current selection.
///
/// `None` unless the click found an object the local player controls and the
/// selection gates admit, so ground, an enemy and a refused object all keep
/// the ordinary click's meaning. There is no map fallback: a type with one
/// on-screen member keeps just that member selected, where the T tap would
/// widen the scope to the whole map. VERA-only, reached only under the
/// `RightClickOrders` option.
pub fn compute_double_click_type_select(
    source: impl ScreenPickSource,
    click_order: &[u64],
    screen_order: &[u64],
    fog: Option<(&FogState, &crate::map::houses::HouseAllianceMap)>,
    local_owner: Option<&str>,
    world_x: f32,
    world_y: f32,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<SelectionMutation> {
    let clicked_id = pick_entity_at_point(
        source,
        click_order,
        fog.map(|(fog, _)| fog),
        local_owner,
        world_x,
        world_y,
        interner,
        terrain,
    )?;
    let entities = source.entities();
    let control = source.selection_control();
    let (clicked, clicked_core) = entities.get_with_core(clicked_id)?;
    if !type_select_owner_admits(control.as_ref(), local_owner, clicked, interner) {
        return None;
    }
    let type_id = interner.map_or("", |i| i.resolve(clicked.type_ref()));
    if !static_selection_gate(clicked, clicked_core, type_id, rules) {
        return None;
    }
    let mut seeds = Vec::new();
    push_type_select_entity_seeds(&mut seeds, clicked, rules, interner, ifv_type_select);
    let visible = type_select_candidates(
        source,
        control.as_ref(),
        screen_order,
        &seeds,
        fog,
        local_owner,
        rules,
        interner,
        ifv_type_select,
        true,
    );
    let select = type_select_final_admissions(entities, &visible, rules, interner);
    if select.is_empty() {
        // Never let a double-click select less than its first click would.
        return None;
    }
    Some(SelectionMutation {
        clear: true,
        select,
        ..Default::default()
    })
}

pub fn compute_type_select_box_mutation(
    source: impl ScreenPickSource,
    screen_order: &[u64],
    scope_order: &[u64],
    current_selection: &[u64],
    _fog: Option<&FogState>,
    local_owner: Option<&str>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    additive: bool,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
) -> SelectionMutation {
    let entities = source.entities();
    let mut represented_types = Vec::new();
    for &id in screen_order {
        let Some((entity, status)) = entities.get_with_status(id) else {
            continue;
        };
        let (sx, sy) = source.screen_position(entity);
        if !status.is_object_alive()
            || sx < min_x
            || sx > max_x
            || sy < min_y
            || sy > max_y
            || source.conceals(entity)
        {
            continue;
        }
        push_type_select_seed(
            &mut represented_types,
            entity_type_selection_seed(entity, rules, interner, ifv_type_select),
            rules,
            interner,
        );
    }

    let control = source.selection_control();
    let mut select = Vec::new();
    let mut starts = Vec::new();
    let skip_selected = additive && !source.selection_may_change();
    for type_ref in represented_types {
        let mut group = matching_type_group(
            source,
            control.as_ref(),
            scope_order,
            type_ref,
            local_owner,
            rules,
            interner,
            ifv_type_select,
            true,
        );
        if skip_selected {
            group.retain(|id| !current_selection.contains(id));
        }
        if !group.is_empty() && !select.is_empty() {
            starts.push(select.len() as u32);
        }
        select.extend(group);
    }
    SelectionMutation {
        clear: !additive,
        select,
        kind: SelectionKind::TypeBand { starts },
        ..Default::default()
    }
}

fn matching_type_group(
    source: impl PickSource,
    control: Option<&ControlProjection<'_>>,
    source_order: &[u64],
    type_ref: TypeSelectionSeed,
    local_owner: Option<&str>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    ifv_type_select: bool,
    selecting: bool,
) -> Vec<u64> {
    let criteria = TypeSelectionCriteria::from_seeds(std::slice::from_ref(&type_ref));
    source_order
        .iter()
        .filter_map(|id| {
            let (entity, core) = source.entities().get_with_core(*id)?;
            let status = core.status();
            let type_id = interner.map_or("", |i| i.resolve(entity.type_ref()));
            let candidate = entity_type_selection_seed(entity, rules, interner, ifv_type_select);
            if !status.is_object_alive()
                || status.in_limbo()
                || !criteria.matches(&candidate, rules, interner)
                || !type_select_owner_admits(control, local_owner, entity, interner)
                || (selecting && !static_selection_gate(entity, core, type_id, rules))
            {
                return None;
            }
            Some(*id)
        })
        .collect()
}

fn entities_in_rect(
    source: impl ScreenPickSource,
    encounter_order: &[u64],
    _fog: Option<&FogState>,
    local_owner: Option<&str>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    rules: Option<&RuleSet>,
    _houses: Option<&HouseStates>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> Vec<u64> {
    let entities = source.entities();
    let control = source.selection_control();
    let covered: Vec<u64> = encounter_order
        .iter()
        .filter_map(|entity| {
            let (entity, core) = entities.get_with_core(*entity)?;
            // Rectangle first, the way the native walk does it: the per-object
            // filter only runs for objects the box actually covers.
            let (sx, sy) = source.screen_position(entity);
            if !(sx >= min_x && sx <= max_x && sy >= min_y && sy <= max_y) {
                return None;
            }
            let owner_str = interner.map_or("", |i| i.resolve(entity.owner()));
            let type_str = interner.map_or("", |i| i.resolve(entity.type_ref()));
            if !is_local_band_candidate(
                control.as_ref(),
                local_owner,
                owner_str,
                entity,
                core,
                type_str,
                rules,
            ) {
                return None;
            }
            if !selection_dynamic_prefix(entity, entities, rules, interner) {
                return None;
            }
            Some(entity.stable_id())
        })
        .collect();
    units_over_buildings(covered, entities, rules)
}

/// VERA `PerFactoryQueues=yes` (docs/en/multi-factory-production.md):
/// a box that covers any unit selects only the units, so dragging over an
/// army near the base never picks up the factories.
fn units_over_buildings(
    mut covered: Vec<u64>,
    entities: &EntityStore,
    rules: Option<&RuleSet>,
) -> Vec<u64> {
    let structure = |id: &u64| {
        entities
            .get(*id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
    };
    if rules.is_some_and(|rules| rules.general.per_factory_queues)
        && covered.iter().any(|id| !structure(id))
    {
        covered.retain(|id| !structure(id));
    }
    covered
}

/// Shared prefix of Techno6FC030, used by band, TypeSelect and N/M.
/// Its final virtual+138 call belongs to `Simulation::object_is_selectable`.
/// N/M invokes that owner during its candidate walk; every selection mutation
/// invokes it at final admission. The older band/type candidate builders lack
/// world context for the disguise branch and retain that candidate-tail gap
/// until their held migration resumes.
///
/// A single click reaches an object through a shorter chain than a band box
/// does: only the band path asks `CanBeSelectedNow`, which refuses an object
/// that is enslaved, powered down, linked into a bunker, or radio-docked on a
/// building. The docked clause is the one players feel — it keeps the miner
/// unloading on the refinery pad out of a box dragged across the base, while a
/// direct click on that same miner still selects it.
///
/// The radio-dock clause is a **pair** of tests, and both halves matter: the
/// dock flag alone is not enough, the object also has to be standing on a
/// building. That second half is what keeps the rule narrow — the same flag is
/// raised on a vehicle leaving a war factory, and such a vehicle stops being
/// refused the moment it drives clear of the factory footprint, exactly as the
/// native cell lookup behaves.
///
/// The enslaved test reads the slave-owner pointer (`TechnoClass+0x2DC`,
/// `SlaveLink::owner`), which a freed slave no longer carries; a
/// mind-controlled unit is a different field in the original and is
/// deliberately not tested here.
///
/// Native +2E4 is the occupant on a Building and the installed-in link on a
/// Foot. The Foot approach marker remains separate from its installed link.
///
/// The powered-down clause reads byte `+0x1C8` (`0x006FC041`), and it is NOT a
/// deploy-transition flag. An exhaustive instruction search finds exactly three
/// writers — the `TechnoClass` constructor (`0x006F2C9A`), Deactivate
/// (`0x0070FD62`, Ghidra's `OnDeployBegin`) and Reactivate
/// (`0x0070FC6D`/`0x0070FC7A`, Ghidra's `OnUndeployComplete`), reached only from
/// `HouseClass::LostPoweredCenter`, `Removed_From_Game`,
/// `UnitClass::Per_Cell_Process` and `RobotTanksBackOnline`. So it is a *latch*
/// held for as long as a Robot Tank is offline for want of a Robot Control
/// Center (`GameEntity::deactivated`, owned by `sim::powered_unit`), never
/// raised by an infantry deploy toggle or an ordinary MCV deploy: a GI in its
/// deploy animation stays band-selectable.
///
/// The docked clause is YR's (`0x006FC05D..0x006FC07E`, CellClass::GetBuilding
/// `0x0047C520` on the object's cell). RA2 mode admits the docked object:
/// game.exe has no Techno6FC030 counterpart, and its band callback
/// (`0x0049C3F0`) asks the object's selectability (vt+0x130, `0x005D54B0`
/// for a Unit) and then selects it (`0x006C91C0`), neither with a docked
/// test, so a tank parked on a Service Depot joins a box selection.
pub fn selection_dynamic_prefix(
    entity: &crate::sim::game_entity::GameEntity,
    entities: &EntityStore,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    // BuildingClass::CanBeSelectedNow459C00 calls the existing type query
    // Is1x1WithUndeploy465D40 before the shared Techno6FC030 prefix below.
    let building = entity.category() == EntityCategory::Structure;
    // Ares 3.0 10013CF0 (hook 0x00459C03): `MassSelectable=` overrides
    // that answer ([`ObjectType::band_selectable`]).
    if building
        && !rules
            .zip(interner)
            .and_then(|(rules, interner)| rules.object(interner.resolve(entity.type_ref())))
            .is_some_and(|object| {
                object
                    .band_selectable_in(rules.is_some_and(|rules| rules.general.per_factory_queues))
            })
    {
        return false;
    }
    if entity.seldom.slave.owner().is_some() || entities.is_offline(entity.stable_id()) {
        return false;
    }
    let bunker_linked = if building {
        entity.bunker.occupant().is_some()
    } else {
        entity.bunker.link().installed_in().is_some()
    };
    if bunker_linked {
        return false;
    }
    // YR's docked test (0x006FC05D..0x006FC07E). RA2's band callback
    // (game.exe 0x0049C3F0) has none: a docked object standing on a
    // building still joins the box.
    let ra2_admits_docked = rules.is_some_and(|rules| rules.ra2());
    if !ra2_admits_docked
        && entity.seldom.tether.partner().is_some()
        && building_covers_cell(entities, entity.position.rx(), entity.position.ry())
    {
        return false;
    }
    true
}

/// Techno virtual+64, original6F32D0. Discovery is retained +41B, not the
/// current fog tile or viewport. House50B6F0 owns campaign/current-house policy.
/// This gate does not read Alive, Foot+6AD or Techno+270; later virtuals do.
pub fn is_local_player_selectable_object(
    interner: &crate::sim::intern::StringInterner,
    control: &ControlProjection<'_>,
    rules: Option<&RuleSet>,
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    health: crate::sim::combat::Health,
) -> bool {
    health.is_alive()
        && !status.in_limbo()
        && status.in_playfield()
        && entity.category() != EntityCategory::Structure
        && entity.seldom.discovery.discovered_by_current_house()
        && type_is_selectable(interner.resolve(entity.type_ref()), rules)
        && control.can_order(entity.owner())
}

/// Does a building's footprint cover this cell? The native lookup asks the cell
/// itself; VERA has no cell→occupier index on this path, so the building list is
/// walked instead. It only runs for an object that already carries the dock
/// flag, which is a handful of objects in a normal match.
///
/// A destroyed building is skipped as well as a limboed one: the native cell
/// occupier is cleared the moment the building leaves the map, so a dead
/// refinery must not keep the miner standing on its pad out of a band box.
///
/// Read the existing marked-footprint owner. Bounding rectangles must not hide
/// tethered units standing in a hole of an Ares custom foundation.
fn building_covers_cell(entities: &EntityStore, rx: u16, ry: u16) -> bool {
    entities.values_with_status().any(|(candidate, status)| {
        if candidate.category() != EntityCategory::Structure
            || status.in_limbo()
            || !status.is_object_alive()
        {
            return false;
        }
        candidate.footprint_contains_cell((rx, ry))
    })
}

/// The entity [`pick_object_at_point`] finds; a Terrain object counts as no
/// entity.
pub fn pick_entity_at_point<'a>(
    source: impl ScreenPickSource,
    encounter_order: impl IntoIterator<Item = &'a u64>,
    fog: Option<&FogState>,
    local_owner: Option<&str>,
    world_x: f32,
    world_y: f32,
    interner: Option<&crate::sim::intern::StringInterner>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<u64> {
    let player = local_owner.and_then(|o| interner.and_then(|i| i.get(o)));
    match pick_object_at_point(
        source,
        encounter_order,
        fog,
        player,
        world_x,
        world_y,
        terrain,
    )? {
        CellObjectMember::Entity(id) => Some(id),
        CellObjectMember::Terrain(_) => None,
    }
}

/// `Tactical::PickObjectAtScreenPoint @ 0x006DA380`, with the cloak test
/// ProcessClickCoords repeats on its result (`0x00692529..0x0069257F`).
///
/// A shrouded clicked cell picks nothing (`DisplayClass::ProcessClickCoords @
/// 0x00692300`, `0x00692480`). Neither does one whose first Building is
/// frozen in FogOfWar (Building `+0x6E7`, `0x006924A4..0x006924FA`), so the
/// live building and any unit on that cell stay out of reach. That arm's
/// IsFogged for a cell without a Building is `0x005865E0`, which always
/// answers false. Otherwise the nearest admitted
/// registered object wins on `ftol(dx² + 0.5·dy²) < 200`, the first in
/// `encounter_order` on a tie. With none, the pick is the head of the clicked
/// cell's ground list (`CellClass+0xE4`, `0x006DA4B8..0x006DA4FB`): a
/// building over its whole foundation, a unit standing beyond the ellipse, or
/// a Terrain object. The bridge-deck list (`+0xE8`) is never read. An
/// unadmitted head picks nothing; the pick never looks behind it. An object
/// VERA's translucent fog leaves undrawn ([`PickSource::conceals`]) is not
/// admitted either. An InvisibleInGame building is never registered
/// ([`PickSource::invisible_in_game_building`]): only the cell fallback can
/// reach one, and the TypeInvisible gate below then refuses it.
///
/// Residual: the anchor pass scores only entities. Native also scores a
/// registered Terrain object whose type has `IsVeinhole=` (`+0x2B4`);
/// VERA reaches one only through its cell.
pub fn pick_object_at_point<'a>(
    source: impl ScreenPickSource,
    encounter_order: impl IntoIterator<Item = &'a u64>,
    fog: Option<&FogState>,
    player: Option<InternedId>,
    world_x: f32,
    world_y: f32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<CellObjectMember> {
    let entities = source.entities();
    let cells = terrain.map(|terrain| terrain as &dyn crate::map::terrain::TacticalCellLookup);
    let click_cell =
        crate::app::match_runtime::sim_tick::world_point_to_cell(world_x, world_y, cells);
    if let (Some(fog), Some(player)) = (fog, player) {
        let (rx, ry) = click_cell;
        if crate::app::match_runtime::tactical_queries::cell_visibility_for_local_owner(
            Some(player),
            Some(fog),
            rx,
            ry,
            false,
            terrain,
        ) == crate::app::match_runtime::tactical_queries::CellVisibilityState::Shrouded
            || (source.object_fog_active(player)
                && source
                    .fog_of_war_cell_building(click_cell)
                    .is_some_and(|building| fog.is_object_fogged(player, building)))
        {
            return None;
        }
    }
    let mut best: Option<(CellObjectMember, i32)> = None;

    for &stable_id in encounter_order {
        let Some((entity, status)) = entities.get_with_status(stable_id) else {
            continue;
        };
        // Native6DA380 tests lifecycle/cloak after the clicked Cell gate;
        // it does not repeat a raw anchor-cell shroud or discovery test.
        // VERA-only order: the distance test comes first, and only an
        // object that would become the nearest asks the admission tests.
        // They only read, so the winner is the same.
        let (sx, sy) = source.screen_position(entity);
        let distance = pick_distance_sq(sx - world_x, sy - world_y) as i32;
        if distance < PICK_DISTANCE_THRESHOLD as i32
            && best.is_none_or(|(_, best_distance)| distance < best_distance)
            && pick_admits_object(entity, status, fog, player)
            && !source.conceals(entity)
            && !source.invisible_in_game_building(entity)
        {
            best = Some((CellObjectMember::Entity(entity.stable_id()), distance));
        }
    }

    // `VeinholeMonsterClass::Add_To_Selectables @ 0x6D4656` registers the
    // monster's hole anchor even though no Cell list contains it. The first
    // monster on a distance tie wins, matching the registration order.
    for (id, (sx, sy)) in source.selectable_veinholes() {
        let distance = pick_distance_sq(sx - world_x, sy - world_y) as i32;
        if distance < PICK_DISTANCE_THRESHOLD as i32
            && best.is_none_or(|(_, best_distance)| distance < best_distance)
        {
            best = Some((CellObjectMember::Terrain(id), distance));
        }
    }

    let picked = match best {
        Some((member, _)) => Some(member),
        None => match source.first_ground_cell_object(click_cell)? {
            CellObjectMember::Entity(id) => entities
                .get_with_status(id)
                .filter(|(entity, status)| {
                    pick_admits_object(entity, *status, fog, player) && !source.conceals(entity)
                })
                .map(|_| CellObjectMember::Entity(id)),
            terrain => Some(terrain),
        },
    }?;
    // DisplayClass::ProcessClickCoords @0x00692300, 0x0069252D..0x00692585:
    // after Tactical::PickObjectAtScreenPoint6DA380 and its cell fallback,
    // TypeInvisible+0xC9A clears the winner unless Techno+0x41A is set.
    // Source: retail gamemd.exe instructions. Never retry objects behind it.
    match picked {
        CellObjectMember::Entity(id) => {
            let entity = entities.get(id)?;
            (entity.seldom.discovery.owned_by_current_house()
                || !source.type_invisible(entity) && !faded_out_unsensed(entity, fog, player))
            .then_some(picked)
        }
        CellObjectMember::Terrain(_) => Some(picked),
    }
}

/// Returns whether the pre-gate hovered object at `(world_x, world_y)` fails
/// `DetermineAction`'s no-selection owner/cloak, type `+0xC9A`, or faded-out
/// Building gates (`0x00692677..0x0069272C`) before `FindBeacon` (`0x006927BC`).
///
/// Mirrors `ProcessClickCoords` (`0x00692480`, `0x006924A4..0x006924FA`): over
/// a shrouded cell or a FogOfWar-frozen ground building, native hands
/// `DetermineAction` `NULL`, which skips `0x00692677..0x0069272C` and reaches
/// `FindBeacon`. Otherwise, if an admitted anchor wins the ellipse pass
/// (`Tactical::PickObjectAtScreenPoint @ 0x006DA380`), that winner is tested
/// (rather than an `InvisibleInGame` building under it); if none wins, the
/// cell's ground-list head (`CellClass+0xE4`) is tested.
pub fn hovered_object_blocks_beacon_select(
    source: impl ScreenPickSource,
    fog: Option<&FogState>,
    player: Option<InternedId>,
    observer_view: bool,
    world_x: f32,
    world_y: f32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    let entities = source.entities();
    let cells = terrain.map(|terrain| terrain as &dyn crate::map::terrain::TacticalCellLookup);
    let click_cell =
        crate::app::match_runtime::sim_tick::world_point_to_cell(world_x, world_y, cells);
    let effective_fog = (!observer_view).then_some(fog).flatten();
    let effective_player = (!observer_view).then_some(player).flatten();
    if let (Some(fog), Some(player)) = (effective_fog, effective_player) {
        let (rx, ry) = click_cell;
        if crate::app::match_runtime::tactical_queries::cell_visibility_for_local_owner(
            Some(player),
            Some(fog),
            rx,
            ry,
            false,
            terrain,
        ) == crate::app::match_runtime::tactical_queries::CellVisibilityState::Shrouded
            || (source.object_fog_active(player)
                && source
                    .fog_of_war_cell_building(click_cell)
                    .is_some_and(|building| fog.is_object_fogged(player, building)))
        {
            return false;
        }
    }

    let mut best: Option<(CellObjectMember, i32)> = None;
    for entity in entities.values() {
        let stable_id = entity.stable_id();
        let Some((entity, status)) = entities.get_with_status(stable_id) else {
            continue;
        };
        let (sx, sy) = source.screen_position(entity);
        let distance = pick_distance_sq(sx - world_x, sy - world_y) as i32;
        if distance < PICK_DISTANCE_THRESHOLD as i32
            && best.is_none_or(|(_, best_distance)| distance < best_distance)
            && pick_admits_object(entity, status, effective_fog, effective_player)
            && !source.conceals(entity)
            && !source.invisible_in_game_building(entity)
        {
            best = Some((CellObjectMember::Entity(stable_id), distance));
        }
    }
    for (id, (sx, sy)) in source.selectable_veinholes() {
        let distance = pick_distance_sq(sx - world_x, sy - world_y) as i32;
        if distance < PICK_DISTANCE_THRESHOLD as i32
            && best.is_none_or(|(_, best_distance)| distance < best_distance)
        {
            best = Some((CellObjectMember::Terrain(id), distance));
        }
    }

    let candidate = match best {
        Some((member, _)) => Some(member),
        None => source.first_ground_cell_object(click_cell),
    };
    let Some(CellObjectMember::Entity(id)) = candidate else {
        return false;
    };
    let Some((entity, status)) = entities.get_with_status(id) else {
        return false;
    };
    if !status.is_object_alive() || status.in_limbo() {
        return false;
    }
    if !observer_view && entity.seldom.discovery.owned_by_current_house() {
        return false;
    }
    if source.type_invisible(entity) {
        return true;
    }
    if let (Some(fog), Some(player)) = (effective_fog, effective_player) {
        let cloaked_unsensed = entity.cloak().is_some_and(|cloak| cloak.is_fully_cloaked())
            && !fog.senses_object_for_house(player, entity);
        if cloaked_unsensed || faded_out_unsensed(entity, Some(fog), Some(player)) {
            return true;
        }
    }
    false
}

/// ProcessClickCoords' Building arm (`0x00692585..0x006925E6`): a nonlocal
/// Building faded out (`+0x6ED` 15) is no object unless the player's sensors
/// cover the cell of its GetCoords (vt+0x48, `CellClass::SensorCountForHouse
/// @ 0x004870D0`). DetermineAction (`0x006926DB..0x0069272C`) and
/// BandBox_LeftUp (`0x004ABE18..0x004ABE48`, through vt+0x328) repeat this
/// test on the object it returns.
fn faded_out_unsensed(
    entity: &crate::sim::game_entity::GameEntity,
    fog: Option<&FogState>,
    player: Option<InternedId>,
) -> bool {
    entity.category() == EntityCategory::Structure
        && entity.building_cloak_stage() == 15
        && fog
            .zip(player)
            .is_some_and(|(fog, player)| !fog.senses_object_for_house(player, entity))
}

/// With nothing selected, DetermineAction (`0x00692610`, its no-selection arm
/// from `0x00692673`) refuses ACTION_SELECT for a picked Building frozen in
/// FogOfWar (`+0x6E7`, `0x0069274C..0x00692760`) and for a Techno that
/// retains `+0x3D4` (`0x00692762..0x00692778`). The click and the cursor
/// share this leaf. A fogged building's own cell already picks nothing; this
/// reaches the one picked through its anchor from a neighbouring cell.
pub fn no_selection_refuses_select(
    entity: &crate::sim::game_entity::GameEntity,
    fog: Option<&FogState>,
    player: Option<InternedId>,
    object_fog_active: bool,
) -> bool {
    (object_fog_active
        && entity.category() == EntityCategory::Structure
        && fog
            .zip(player)
            .is_some_and(|(fog, player)| fog.is_object_fogged(player, entity.stable_id())))
        || entity.is_mission_only()
}

/// Final object admission shared by selection callers. Ownership and the
/// band/TypeSelect dynamic gates are applied by callers: an ordinary discovered
/// nonlocal click may reach this gate, the band collects candidates the player
/// can order ([ControlProjection::can_order]), and TypeSelect collects
/// selectable local candidates. Newly selected objects must be alive, present,
/// statically selectable, and outside active warp-out.
///
/// Playfield membership is intentionally not checked here: retail click,
/// band-box, and type-selection all admit objects whose origin cell lies
/// outside the inner playfield rect (such as buildings placed along the right
/// map border). Only next/previous-object cycling checks playfield membership
/// (see [`is_local_player_selectable_object`]).
fn static_selection_gate(
    entity: &crate::sim::game_entity::GameEntity,
    core: crate::sim::entity_store::HotCore,
    entity_type: &str,
    rules: Option<&RuleSet>,
) -> bool {
    let status = core.status();
    status.is_object_alive()
        && core.is_alive()
        && !status.in_limbo()
        && !status.is_warped_out()
        && entity.module_selectable()
        && type_is_selectable(entity_type, rules)
}

fn type_is_selectable(entity_type: &str, rules: Option<&RuleSet>) -> bool {
    rules.is_none_or(|r| r.object(entity_type).is_none_or(|obj| obj.selectable))
}

/// Band-box selection filter: the owning house must be player-orderable
/// ([ControlProjection::can_order]) and pass [`static_selection_gate`]. A world
/// without a local player keeps the band open to every owner, as headless
/// fixtures expect; a source without a house table falls back to exact
/// local-owner identity.
fn is_local_band_candidate(
    control: Option<&ControlProjection<'_>>,
    local_owner: Option<&str>,
    entity_owner: &str,
    entity: &crate::sim::game_entity::GameEntity,
    core: crate::sim::entity_store::HotCore,
    entity_type: &str,
    rules: Option<&RuleSet>,
) -> bool {
    local_owner.is_none_or(|local| {
        control
            .map(|control| control.can_order(entity.owner()))
            .unwrap_or_else(|| entity_owner.eq_ignore_ascii_case(local))
    }) && static_selection_gate(entity, core, entity_type, rules)
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_reveal_tests.rs"]
mod reveal_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_building_type_select_tests.rs"]
mod building_type_select_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_group_as_tests.rs"]
mod group_as_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_invisible_tests.rs"]
mod invisible_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_band_owner_tests.rs"]
mod band_owner_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_double_click_tests.rs"]
mod double_click_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "entity_pick_ra2_docked_tests.rs"]
mod ra2_docked_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::StringInterner;

    fn item83_entity(
        id: u64,
        rx: u16,
        ry: u16,
        owner: InternedId,
        type_ref: InternedId,
        category: EntityCategory,
        selected: bool,
    ) -> (GameEntity, crate::sim::entity_store::HotRow) {
        let (entity, mut hot) = GameEntity::new_at_frame_for_test(
            id,
            rx,
            ry,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            category,
            0,
            5,
            category == EntityCategory::Aircraft,
            0,
        );
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        hot.set_selected_for_test(selected);
        (entity, hot)
    }

    /// The pick asks its admission tests only of an object near enough to
    /// win; an object far from the point costs only its distance.
    #[test]
    fn a_pick_asks_admission_only_near_the_point() {
        use crate::sim::world::Simulation;

        #[derive(Clone, Copy)]
        struct Counting<'a> {
            sim: &'a Simulation,
            asked: &'a std::cell::Cell<u32>,
        }
        impl PickSource for Counting<'_> {
            fn entities(&self) -> &EntityStore {
                self.sim.entities()
            }
            fn conceals(&self, _entity: &GameEntity) -> bool {
                self.asked.set(self.asked.get() + 1);
                false
            }
        }
        impl ScreenPickSource for Counting<'_> {
            fn screen_position(&self, entity: &GameEntity) -> (f32, f32) {
                crate::render::locomotor_visual::screen_position(entity, HighTerrainLift::Native)
            }
        }

        let mut sim = Simulation::new();
        let viewer = sim.intern("viewer");
        let typ = sim.intern("INIT");
        for (id, rx) in [(1, 10), (2, 30), (3, 50)] {
            let (entity, hot) =
                item83_entity(id, rx, 10, viewer, typ, EntityCategory::Infantry, false);
            sim.entities_mut_for_test()
                .insert_with_hot_for_test(entity, hot);
        }
        let asked = std::cell::Cell::new(0);
        let source = Counting {
            sim: &sim,
            asked: &asked,
        };
        let (x, y) = crate::render::locomotor_visual::screen_position(
            sim.entities().get(1).unwrap(),
            HighTerrainLift::Native,
        );
        assert_eq!(
            pick_object_at_point(source, &[1, 2, 3], None, None, x, y, None),
            Some(CellObjectMember::Entity(1))
        );
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn hover_and_click_match_original_weighted_pick_and_encounter_ties() {
        use crate::sim::world::Simulation;

        // These points are declared native registration inputs, not a second
        // projection implementation. The ordinary retail scene is exercised
        // separately by the bunker entry regression.
        #[derive(Clone, Copy)]
        struct Registrations<'a> {
            sim: &'a Simulation,
            points: [(f32, f32); 2],
        }
        impl PickSource for Registrations<'_> {
            fn entities(&self) -> &EntityStore {
                self.sim.entities()
            }
        }
        impl ScreenPickSource for Registrations<'_> {
            fn screen_position(&self, entity: &GameEntity) -> (f32, f32) {
                self.points[entity.stable_id() as usize - 1]
            }
        }
        impl PickWorld for Registrations<'_> {
            fn simulation(&self) -> &Simulation {
                self.sim
            }
        }

        let corpus = crate::test_fixture::json("tools/spatial_oracle/pointer_pick.json");
        for row in corpus["controls"].as_array().unwrap() {
            let mut sim = Simulation::new();
            let viewer = sim.intern("viewer");
            let typ = sim.intern("INIT");
            for id in [1, 2] {
                let (entity, hot) =
                    item83_entity(id, 10, 10, viewer, typ, EntityCategory::Infantry, false);
                sim.entities_mut_for_test()
                    .insert_with_hot_for_test(entity, hot);
            }
            let order: Vec<_> = row["registration_order"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_u64().unwrap() + 1)
                .collect();
            for &id in &order {
                sim.resubmit_entity_display_for_test(id);
            }
            let point = |value: &serde_json::Value| {
                (
                    value[0].as_f64().unwrap() as f32,
                    value[1].as_f64().unwrap() as f32,
                )
            };
            let source = Registrations {
                sim: &sim,
                points: [point(&row["positions"][0]), point(&row["positions"][1])],
            };
            let (x, y) = point(&row["cursor"]);
            let expected = Some(row["picked"].as_u64().unwrap() + 1);
            assert_eq!(
                pick_entity_at_point(
                    source,
                    &order,
                    None,
                    Some("viewer"),
                    x,
                    y,
                    Some(sim.interner()),
                    None,
                ),
                expected,
                "click: {}",
                row["name"]
            );
            assert_eq!(
                hover_target_at_point(source, x, y, "viewer", true).map(|hover| hover.stable_id),
                expected,
                "hover: {}",
                row["name"]
            );
        }
    }

    /// With no registered object near the point, the pick is the head of the
    /// clicked cell's ground list (`0x006DA4B8..0x006DA4FB`): a unit standing
    /// beyond the ellipse, ahead of the building whose foundation it stands
    /// on (AddContent `0x0047E8A0` prepends it), or a Terrain object, which
    /// only the object pick returns.
    /// An empty selection, or a lone enemy the tap drops, leaves no seed, and
    /// the seedless tap turns the scope to the map (0x00732AAD).
    #[test]
    fn a_seedless_type_select_tap_turns_the_scope_to_the_map() {
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let me = sim.intern("me");
        let enemy = sim.intern("enemy");
        let tank = sim.intern("HTNK");
        for (id, owner) in [(1, me), (2, enemy)] {
            let (entity, hot) = item83_entity(
                id,
                10 + id as u16,
                10,
                owner,
                tank,
                EntityCategory::Unit,
                false,
            );
            sim.entities_mut_for_test()
                .insert_with_hot_for_test(entity, hot);
        }
        for selection in [&[][..], &[2]] {
            let tap = compute_type_select_tap(
                sim.entities(),
                &[1, 2],
                &[1, 2],
                selection,
                None,
                Some("me"),
                None,
                Some(sim.interner()),
                false,
                false,
            );
            assert_eq!(tap.outcome, crate::app::types::TypeSelectOutcome::Empty);
            assert!(tap.across_map, "selection {selection:?}");
        }
    }

    #[test]
    fn a_moving_unit_remains_selectable_at_its_painted_anchor() {
        let mut sim = crate::sim::world::Simulation::new();
        let viewer = sim.intern("viewer");
        let typ = sim.intern("HTNK");
        let (unit, hot) = item83_entity(1, 10, 10, viewer, typ, EntityCategory::Unit, false);
        let (x, y) =
            crate::render::locomotor_visual::screen_position(&unit, HighTerrainLift::Native);
        sim.entities_mut_for_test()
            .insert_with_hot_for_test(unit, hot);
        sim.resubmit_entity_display_for_test(1);
        let mut drawn = PaintedAnchors::default();
        drawn.insert(1, [x + 48.0, y]);
        let world = PresentedWorld {
            sim: &sim,
            rules: None,
            painted_anchors: Some(&drawn),
            translucent_viewer: None,
            high_terrain: HighTerrainLift::Native,
        };
        let span = ScreenSpan {
            x,
            top: y,
            bottom: y,
        };
        let pick = |pixel| {
            tactical_hover_object_at_point(
                world,
                Some(std::iter::once((&1, span))),
                pixel,
                y,
                "viewer",
                true,
                false,
            )
        };
        assert_eq!(
            pick(x + 48.0)
                .and_then(|hit| hit.techno())
                .map(|hit| hit.stable_id),
            Some(1)
        );
        assert_eq!(pick(x), None);
    }

    #[test]
    fn the_point_pick_falls_back_to_the_clicked_cells_ground_list_head() {
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellListInsertion;
        use crate::sim::terrain_object::TerrainObjectState;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let viewer = sim.intern("viewer");
        let typ = sim.intern("HTNK");
        let building_type = sim.intern("GAPOWR");
        let (unit, unit_hot) = item83_entity(1, 10, 10, viewer, typ, EntityCategory::Unit, false);
        let (x, y) =
            crate::render::locomotor_visual::screen_position(&unit, HighTerrainLift::Native);
        sim.entities_mut_for_test()
            .insert_with_hot_for_test(unit, unit_hot);
        let (bldg, bldg_hot) = item83_entity(
            2,
            9,
            9,
            viewer,
            building_type,
            EntityCategory::Structure,
            false,
        );
        sim.entities_mut_for_test()
            .insert_with_hot_for_test(bldg, bldg_hot);
        for (id, insertion) in [
            (2, CellListInsertion::AppendBuilding),
            (1, CellListInsertion::PrependNonBuilding),
        ] {
            sim.occupancy_mut()
                .add(10, 10, id, MovementLayer::Ground, None, insertion);
        }
        sim.resubmit_entity_display_for_test(1);
        // dx = 20 scores 400, outside the anchor ellipse's 200.
        let (x, y) = (x + 20., y);
        assert_eq!(
            crate::app::match_runtime::sim_tick::world_point_to_cell(x, y, None),
            (10, 10)
        );
        let pick = |sim: &Simulation, x, y| {
            pick_entity_at_point(
                sim,
                &[2, 1],
                None,
                Some("viewer"),
                x,
                y,
                Some(sim.interner()),
                None,
            )
        };
        assert_eq!(pick(&sim, x, y), Some(1));
        assert_eq!(
            hover_target_at_point(&sim, x, y, "viewer", true).map(|hover| hover.stable_id),
            Some(1)
        );

        let tree_type = sim.intern("TREE01");
        let terrain = sim.terrain_objects_mut_for_test();
        terrain.cell_index_mut_for_test().insert((12, 12), 50);
        terrain
            .objects_mut_for_test()
            .insert(50, TerrainObjectState::for_test(50, tree_type, 12, 12));
        let half = crate::util::fixed_math::SimFixed::from_num(128);
        let (x, y) = crate::util::lepton::lepton_to_screen(12, 12, half, half, 0);
        assert_eq!(
            hover_object_at_point(&sim, x, y, "viewer", true),
            Some(HoverObject::Terrain(50))
        );
        assert_eq!(hover_target_at_point(&sim, x, y, "viewer", true), None);
        assert_eq!(pick(&sim, x, y), None);
    }

    #[test]
    fn a_veinhole_is_picked_from_its_anchor_outside_the_cell_list() {
        use crate::sim::terrain_object::TerrainObjectState;
        use crate::sim::veinhole::VeinholeRuntime;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::new();
        let type_ref = sim.intern("VEINTREE");
        let viewer = sim.intern("viewer");
        let mut state = TerrainObjectState::for_test(50, type_ref, 12, 12);
        let coord = state.world_coord();
        state.set_veinhole_for_test(VeinholeRuntime::new((12, 12), 100));
        sim.terrain_objects_mut_for_test()
            .objects_mut_for_test()
            .insert(50, state);
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let x = x - crate::map::terrain::TILE_WIDTH / 2.0;
        let y = y - crate::map::terrain::TILE_HEIGHT / 2.0;
        assert_eq!(
            pick_object_at_point(&sim, &[] as &[u64], None, Some(viewer), x, y, None),
            Some(CellObjectMember::Terrain(50))
        );
        assert!(
            !sim.terrain_objects().cell_index().contains_key(&(12, 12)),
            "the hole is not a Cell occupier"
        );
    }

    #[test]
    fn mission_only_empty_selection_click_matches_native_flag_gate() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/aircraft_mission_only.json",
        ))
        .unwrap();
        let mut interner = StringInterner::new();
        let owner = interner.intern("Americans");
        let type_ref = interner.intern("PLANE");
        for row in rows {
            let mut entities = EntityStore::new();
            let (mut plane, plane_hot) =
                item83_entity(1, 10, 10, owner, type_ref, EntityCategory::Aircraft, false);
            if row["mission_only"].as_bool().unwrap() {
                plane.seldom.mission_only.mark();
            }
            let (x, y) =
                crate::render::locomotor_visual::screen_position(&plane, HighTerrainLift::Native);
            entities.insert_with_hot_for_test(plane, plane_hot);
            let result = compute_click_selection_snapshot(
                &entities,
                &[1],
                &[],
                None,
                Some("Americans"),
                x,
                y,
                false,
                None,
                Some(&interner),
            );
            assert_eq!(
                result.is_some_and(|m| !m.select.is_empty()),
                row["click_action"] == 7,
                "{row}"
            );
        }
    }

    #[test]
    fn native_bunker_install_head_allows_tank_click_and_force_attack() {
        use crate::sim::command::Command;
        use crate::sim::docking::bunker_link::BunkerLink;
        use crate::sim::world::Simulation;
        use crate::util::fixed_math::SimFixed;

        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/locomotor_force_track.bunker_install.json",
        ))
        .unwrap();
        let row = native["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "same_raw_cell")
            .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        let tank_type = sim.intern("LTNK");
        let bunker_type = sim.intern("NATBNK");
        let mut at = |id, type_ref, category, coords: &serde_json::Value| {
            let xyz: [i32; 3] = std::array::from_fn(|i| coords[i].as_i64().unwrap() as i32);
            let (mut entity, mut hot) = item83_entity(
                id,
                (xyz[0] / 256) as u16,
                (xyz[1] / 256) as u16,
                owner,
                type_ref,
                category,
                false,
            );
            entity
                .position
                .set_sub_x_for_test(SimFixed::from_num(xyz[0] % 256));
            entity
                .position
                .set_sub_y_for_test(SimFixed::from_num(xyz[1] % 256));
            entity.position.set_exact_z_leptons_for_test(Some(xyz[2]));
            hot.status_mut_for_test().set_in_playfield_for_test(true);
            sim.entities_mut_for_test()
                .insert_with_hot_for_test(entity, hot);
        };
        at(
            2,
            bunker_type,
            EntityCategory::Structure,
            &row["input"]["building_location"],
        );
        at(
            1,
            tank_type,
            EntityCategory::Unit,
            &row["output"]["force_coordinate"],
        );
        at(
            3,
            tank_type,
            EntityCategory::Unit,
            &serde_json::json!([4352, 2816, 312]),
        );
        sim.entity_mut_for_test(1)
            .unwrap()
            .bunker
            .set_bunker_link_for_test(BunkerLink::Installed(2));
        sim.entity_mut_for_test(2)
            .unwrap()
            .bunker
            .set_bunker_occupant_for_test(Some(1));

        let pick = |sim: &Simulation, point: (f32, f32)| {
            pick_entity_at_point(
                sim.entities(),
                &[2, 1],
                None,
                Some("Americans"),
                point.0,
                point.1,
                Some(sim.interner()),
                sim.resolved_terrain(),
            )
        };
        // Original6D461A registers buildings before mobile drawing6D465F;
        // 6DA47C keeps the first equal score. Preserve that existing policy.
        // The native ForceTrack head is supplied as a parked pose here; this
        // checks its input consumers, not Drive Process completion/rendering.
        let native_position = sim.entities().get(1).unwrap().position;
        let point = crate::render::locomotor_visual::screen_position(
            sim.entities().get(1).unwrap(),
            HighTerrainLift::Native,
        );
        assert_eq!(pick(&sim, point), Some(1));
        sim.entity_mut_for_test(1).unwrap().position = sim.entities().get(2).unwrap().position;
        let old_point = crate::render::locomotor_visual::screen_position(
            sim.entities().get(1).unwrap(),
            HighTerrainLift::Native,
        );
        assert_eq!(
            pick(&sim, old_point),
            Some(2),
            "raw-location overlap reproduces the wrong pick"
        );
        sim.entity_mut_for_test(1).unwrap().position = native_position;
        let selection = compute_click_selection_snapshot_for_source(
            sim.entities(),
            &[2, 1],
            &[],
            None,
            Some("Americans"),
            point.0,
            point.1,
            false,
            Some(&retail.rules),
            Some(sim.interner()),
            sim.resolved_terrain(),
        )
        .unwrap();
        assert_eq!(selection.select, [1]);
        assert!(sim.apply_command(
            "Americans",
            &Command::Attack {
                attacker_id: selection.select[0],
                target_id: 3,
            },
            Some(&retail.rules)
        ));
        let tank = sim.entities().get(1).unwrap();
        assert_eq!(tank.bunker.link().installed_in(), Some(2));
        assert_eq!(
            sim.entities().attack_target_of(1),
            Some(crate::sim::combat::TargetKind::Entity(3))
        );
        assert_eq!(sim.entities().get(2).unwrap().bunker.occupant(), Some(1));
    }

    #[test]
    fn edge_building_outside_playfield_bounds_remains_selectable_by_click_box_and_type_select() {
        use crate::map::resolved_terrain::test_flat_ground_grid;
        use crate::rules::art_data::ArtRegistry;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::RulesLayerStack;
        use crate::sim::cell_rect::PlayfieldBounds;
        use crate::sim::house_state::HouseState;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::Simulation;

        let art = IniFile::from_str("[CACABT]\nFoundation=2x2\n");
        let processed = RulesLayerStack::new(IniFile::from_str(
            "[BuildingTypes]\n0=CACABT\n\
             [VehicleTypes]\n0=HTNK\n\
             [CACABT]\nStrength=600\nSelectable=yes\n\
             [HTNK]\nStrength=300\nSelectable=yes\nSpeed=4\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
        ))
        .process_with_fixed_art(&art)
        .expect("processed rules");
        let mut rules = RuleSet::from_processed_rules(&processed).expect("rules");
        rules.install_art_data(ArtRegistry::from_ini(&art));

        let mut sim = Simulation::new();
        let width = 32u16;
        let height = 32u16;
        sim.install_resolved_terrain_for_new_map(test_flat_ground_grid(width));
        let bounds =
            PlayfieldBounds::from_raw_local_size(i32::from(width), i32::from(height), [2, 2, 12, 12]);
        sim.set_playfield_bounds_for_test(Some(bounds));

        let local = sim.intern("Americans");
        let neutral = sim.intern("Neutral");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        let mut neutral_house = HouseState::new(neutral, 1, None, false, 0, 10);
        neutral_house.set_multiplay_passive_for_test(true);
        sim.houses_mut_for_test().register(neutral_house);

        // Pick three separated border origins outside LocalSize whose SW
        // footprint cell (rx, ry + 1) lies inside LocalSize.
        let mut edge_origins: Vec<(u16, u16)> = Vec::new();
        for y in 2..(height - 3) {
            for x in 2..(width - 3) {
                let origin_in = crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(x), i32::from(y)),
                    Some(bounds),
                    sim.resolved_terrain(),
                );
                let inner_in = crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(x), i32::from(y + 1)),
                    Some(bounds),
                    sim.resolved_terrain(),
                );
                if !origin_in
                    && inner_in
                    && edge_origins.iter().all(|&(ox, oy)| {
                        x.abs_diff(ox) >= 3 || y.abs_diff(oy) >= 3
                    })
                {
                    edge_origins.push((x, y));
                }
            }
        }
        assert!(
            edge_origins.len() >= 3,
            "map border must have at least 3 separated straddling origins, found {edge_origins:?}"
        );
        let (bx, by) = edge_origins[0];
        let (nbx, nby) = edge_origins[1];
        let (ux, uy) = edge_origins[2];

        // 1. Player-owned (e.g. garrisoned) edge building with in_playfield == false.
        let building_id = sim
            .with_object_placement_scope(|sim| {
                sim.spawn_object("CACABT", "Americans", bx, by, 0, &rules)
            })
            .expect("spawn player edge building");
        assert!(
            !sim.entities().in_playfield(building_id),
            "building origin at ({bx}, {by}) must be outside LocalSize"
        );
        let encounter =
            crate::app::match_runtime::tactical_queries::tactical_entity_encounter_order(
                &sim,
                Some(&rules),
            );
        assert!(encounter.contains(&building_id));

        // Clicking either the building's anchor or its in-playfield footprint cell selects it.
        let (anchor_x, anchor_y) = crate::render::locomotor_visual::screen_position(
            sim.entities().get(building_id).unwrap(),
            HighTerrainLift::Native,
        );
        let (fx, fy) = crate::map::terrain::iso_to_screen(bx, by + 1, 0);
        let footprint_click = (
            fx + crate::map::terrain::TILE_WIDTH / 2.0,
            fy + crate::map::terrain::TILE_HEIGHT / 2.0,
        );
        for (label, (wx, wy)) in [
            ("anchor", (anchor_x, anchor_y)),
            ("in-playfield footprint", footprint_click),
        ] {
            let mutation = compute_click_selection_snapshot_for_source(
                &sim,
                &encounter,
                &[],
                None,
                Some("Americans"),
                wx,
                wy,
                false,
                Some(&rules),
                Some(sim.interner()),
                sim.resolved_terrain(),
            )
            .unwrap_or_else(|| panic!("expected click selection on {label}"));
            assert_eq!(
                mutation.select,
                vec![building_id],
                "edge building must be click-selectable at {label}"
            );
            assert!(sim.can_select_object(building_id, &rules));
            assert!(sim.techno_select_admits(building_id));
        }

        // 2. Discovered neutral edge building (ungarrisoned civilian structure).
        let neutral_building_id = sim
            .with_object_placement_scope(|sim| {
                sim.spawn_object("CACABT", "Neutral", nbx, nby, 0, &rules)
            })
            .expect("spawn neutral edge building");
        assert!(!sim.entities().in_playfield(neutral_building_id));
        let encounter =
            crate::app::match_runtime::tactical_queries::tactical_entity_encounter_order(
                &sim,
                Some(&rules),
            );
        let (nx, ny) = crate::render::locomotor_visual::screen_position(
            sim.entities().get(neutral_building_id).unwrap(),
            HighTerrainLift::Native,
        );
        let neutral_click = compute_click_selection_snapshot_for_source(
            &sim,
            &encounter,
            &[],
            None,
            Some("Americans"),
            nx,
            ny,
            false,
            Some(&rules),
            Some(sim.interner()),
            sim.resolved_terrain(),
        )
        .expect("neutral edge building click selection");
        assert_eq!(neutral_click.select, vec![neutral_building_id]);
        assert!(sim.can_select_object(neutral_building_id, &rules));
        assert!(sim.techno_select_admits(neutral_building_id));

        // 3. Edge mobile unit outside LocalSize: selectable by click, band-box, and
        //    type-select, while Next/Prev object navigation still requires playfield membership.
        let unit_id = sim
            .with_object_placement_scope(|sim| {
                sim.spawn_object("HTNK", "Americans", ux, uy, 0, &rules)
            })
            .expect("spawn edge tank");
        assert!(!sim.entities().in_playfield(unit_id));
        let encounter =
            crate::app::match_runtime::tactical_queries::tactical_entity_encounter_order(
                &sim,
                Some(&rules),
            );
        let (unit_sx, unit_sy) = crate::render::locomotor_visual::screen_position(
            sim.entities().get(unit_id).unwrap(),
            HighTerrainLift::Native,
        );
        let box_sel = compute_box_selection_snapshot_for_source(
            &sim,
            &encounter,
            &encounter,
            &[],
            None,
            Some("Americans"),
            unit_sx - 20.0,
            unit_sy - 20.0,
            unit_sx + 20.0,
            unit_sy + 20.0,
            false,
            Some(&rules),
            Some(sim.houses()),
            Some(sim.interner()),
        )
        .expect("band-box over edge unit");
        assert_eq!(box_sel.select, vec![unit_id]);

        let tap = compute_type_select_tap(
            &sim,
            &encounter,
            &encounter,
            &[unit_id],
            None,
            Some("Americans"),
            Some(&rules),
            Some(sim.interner()),
            false,
            true,
        );
        assert_eq!(tap.mutation.select, vec![unit_id]);

        let dbl = compute_double_click_type_select(
            &sim,
            &encounter,
            &encounter,
            None,
            Some("Americans"),
            unit_sx,
            unit_sy,
            Some(&rules),
            Some(sim.interner()),
            false,
            sim.resolved_terrain(),
        )
        .expect("double-click edge unit");
        assert_eq!(dbl.select, vec![unit_id]);

        // Next/Prev object cycling still honors playfield membership.
        let (unit_entity, unit_core) = sim.entities().get_with_core(unit_id).unwrap();
        let control = sim.control_projection();
        assert!(
            !is_local_player_selectable_object(
                sim.interner(),
                &control,
                Some(&rules),
                unit_entity,
                unit_core.status(),
                unit_core.health(),
            ),
            "next/previous object cycling must still reject objects outside the playfield"
        );
    }

    #[test]
    fn clicking_unselectable_object_preserves_existing_selection_and_type_select_click() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::house_state::HouseState;
        use crate::sim::world::Simulation;

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n[VehicleTypes]\n0=TANK\n1=PROP\n\
             [TANK]\nStrength=300\nSpeed=6\nSelectable=yes\n\
             [PROP]\nStrength=300\nSpeed=6\nSelectable=no\n",
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::empty()).unwrap();
        let mut sim = Simulation::with_seed(7);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));

        let tank = sim.spawn_object("TANK", "Americans", 10, 10, 0, &rules).unwrap();
        let unselectable = sim.spawn_object("PROP", "Americans", 14, 10, 0, &rules).unwrap();
        let warped = sim.spawn_object("TANK", "Americans", 18, 10, 0, &rules).unwrap();
        sim.entities_mut_for_test()
            .status_mut_for_test(warped)
            .unwrap()
            .set_warped_out_for_test(true);

        let order = [tank, unselectable, warped];
        for blocked in [unselectable, warped] {
            let (wx, wy) = crate::render::locomotor_visual::screen_position(
                sim.entities().get(blocked).unwrap(),
                HighTerrainLift::Native,
            );
            let click = compute_click_selection_snapshot_for_source(
                &sim,
                &order,
                &[tank],
                None,
                Some("Americans"),
                wx,
                wy,
                false,
                Some(&rules),
                Some(sim.interner()),
                sim.resolved_terrain(),
            );
            assert_eq!(
                click, None,
                "clicking unselectable entity {blocked} must not wipe current selection"
            );

            let type_click = compute_type_select_click_mutation(
                &sim,
                &order,
                &[tank],
                blocked,
                false,
                Some("Americans"),
                Some(&rules),
                Some(sim.interner()),
                false,
            );
            assert_eq!(
                type_click,
                SelectionMutation::default(),
                "type-select click on unselectable entity {blocked} must not wipe current selection"
            );
        }
    }
}
