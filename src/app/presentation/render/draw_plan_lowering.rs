//! Safe lowering from native-shaped tactical plans to existing GPU buffers.
//!
//! The simulation supplies retained Display order. Builders attach pieces to
//! those parent slots before lowering them to atlas draw runs.

use crate::app::presentation::ui_overlays::TechnoExtras;
use crate::render::batch::SpriteInstance;
use crate::render::surface_line::SurfaceDraw;
use crate::render::tactical_draw_plan::{
    BlitPolicy, BuildingPieceKind, DrawId, ObjectDraw, RenderZPolicy, SpriteEncoding,
    TacticalLayer, building_piece_order,
};
use crate::sim::world::display_layers::{DisplayLayer, DrawSlot};
use crate::util::lookup_hash::LookupMap;

/// One GPU sprite that remains owned by a single building during lowering.
///
/// Keeping the atlas page alongside the sprite lets the render submission
/// preserve `BuildingClass::Draw` piece order without inferring it from floats.
#[derive(Clone)]
pub(crate) struct PlannedBuildingPieceInstance {
    pub kind: BuildingPieceKind,
    pub policy: BlitPolicy,
    pub target: ObjectTexture,
    pub instance: SpriteInstance,
}

pub use crate::app::terrain_picture::{ObjectDrawRun, ObjectTexture};

/// One already-resolved sprite owned by one retained Display parent object.
#[derive(Clone)]
pub struct ObjectPieceInstance {
    pub target: ObjectTexture,
    /// Which depth pipeline draws it (`RenderZPolicy::None` passthrough,
    /// `ReadOnly` Z-tested, `ReadWrite` Z-tested and written).
    pub render_z: RenderZPolicy,
    pub instance: SpriteInstance,
}

/// A native body that edits the destination without a source sprite.
pub(crate) enum ObjectBodyDraw {
    Surface(SurfaceDraw),
    Spotlight {
        glow: Option<crate::render::combat_light::CombatLightDrawRecord>,
        beams: [Option<SurfaceDraw>; 2],
    },
    CombatLight(crate::render::combat_light::CombatLightDrawRecord),
}

/// Where one planned parent's sprites lie in its plan's buffers
/// ([`PlannedSprites`]). Only a plan makes one, so a span always indexes the
/// buffers of the plan that holds its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PieceSpan {
    start: usize,
    end: usize,
}

impl PieceSpan {
    fn range(self) -> std::ops::Range<usize> {
        self.start..self.end
    }
}

/// A planned parent's sprites: ordinary pieces, or a building's own pieces,
/// which the tactical plan orders by kind inside its slot.
#[derive(Clone, Copy, Debug)]
enum ParentSprites {
    Object(PieceSpan),
    Building(PieceSpan),
}

/// The sprites of every parent of one plan, each parent's in a contiguous
/// span. One buffer per frame instead of a list per drawn object: the plan is
/// rebuilt every render frame for every drawn unit, bullet and particle.
#[derive(Default)]
pub(crate) struct PlannedSprites {
    pieces: Vec<ObjectPieceInstance>,
    building_pieces: Vec<PlannedBuildingPieceInstance>,
}

impl PlannedSprites {
    fn object(&mut self, pieces: impl IntoIterator<Item = ObjectPieceInstance>) -> ParentSprites {
        let start = self.pieces.len();
        self.pieces.extend(pieces);
        ParentSprites::Object(PieceSpan {
            start,
            end: self.pieces.len(),
        })
    }

    fn building(
        &mut self,
        pieces: impl IntoIterator<Item = PlannedBuildingPieceInstance>,
    ) -> ParentSprites {
        let start = self.building_pieces.len();
        self.building_pieces.extend(pieces);
        ParentSprites::Building(PieceSpan {
            start,
            end: self.building_pieces.len(),
        })
    }

    /// `sprites` of another plan, copied into these buffers.
    fn copy_of(&mut self, from: &Self, sprites: ParentSprites) -> ParentSprites {
        match sprites {
            ParentSprites::Object(span) => self.object(from.pieces[span.range()].iter().cloned()),
            ParentSprites::Building(span) => {
                self.building(from.building_pieces[span.range()].iter().cloned())
            }
        }
    }
}

/// The end of a plan's piece buffer, lent to one parent's builder
/// ([`PlannedObjects::object_with`]): it appends that parent's pieces and
/// cannot reach the pieces planned before them.
pub(crate) struct PieceSink<'a> {
    pieces: &'a mut Vec<ObjectPieceInstance>,
}

impl PieceSink<'_> {
    /// Copy a contiguous batch and keep the builder's scratch allocation.
    pub(crate) fn append(&mut self, pieces: &mut Vec<ObjectPieceInstance>) {
        self.pieces.append(pieces);
    }
}

impl Extend<ObjectPieceInstance> for PieceSink<'_> {
    fn extend<I: IntoIterator<Item = ObjectPieceInstance>>(&mut self, pieces: I) {
        self.pieces.extend(pieces);
    }
}

/// One frame's draw plan: the Display parents the class builders planned, in
/// the order they planned them, and the sprites each one's draw owns.
/// [`lower_object_instances_with_status`] restores the Display order.
#[derive(Default)]
pub struct PlannedObjects {
    objects: Vec<PlannedObjectInstance>,
    sprites: PlannedSprites,
}

impl PlannedObjects {
    /// Plans `parent`, drawing `pieces` in this order, and hands it back for
    /// its other draws.
    pub(crate) fn object(
        &mut self,
        parent: ObjectDraw,
        pieces: impl IntoIterator<Item = ObjectPieceInstance>,
    ) -> &mut PlannedObjectInstance {
        let sprites = self.sprites.object(pieces);
        self.push(parent, sprites)
    }

    /// Plans `parent` with the pieces `draw` appends, in that order, and
    /// hands it back for its other draws.
    pub(crate) fn object_with(
        &mut self,
        parent: ObjectDraw,
        draw: impl FnOnce(&mut PieceSink<'_>),
    ) -> &mut PlannedObjectInstance {
        let start = self.sprites.pieces.len();
        draw(&mut PieceSink {
            pieces: &mut self.sprites.pieces,
        });
        let span = PieceSpan {
            start,
            end: self.sprites.pieces.len(),
        };
        self.push(parent, ParentSprites::Object(span))
    }

    /// Plans the building `parent` with its own `pieces`, which stay in its
    /// slot, and hands it back for its other draws.
    pub(crate) fn building(
        &mut self,
        parent: ObjectDraw,
        pieces: impl IntoIterator<Item = PlannedBuildingPieceInstance>,
    ) -> &mut PlannedObjectInstance {
        let sprites = self.sprites.building(pieces);
        self.push(parent, sprites)
    }

    fn push(&mut self, parent: ObjectDraw, sprites: ParentSprites) -> &mut PlannedObjectInstance {
        let index = self.objects.len();
        self.objects.push(PlannedObjectInstance {
            parent,
            sprites,
            body_draw: None,
            tail_draws: Vec::new(),
            brackets: None,
            tether_redraws: Vec::new(),
            drawn_by_tether: false,
            static_tree: false,
        });
        &mut self.objects[index]
    }

    /// Plans `object` of another plan, whose sprites `from` holds
    /// ([`Self::into_parts`]).
    pub(crate) fn push_from(&mut self, from: &PlannedSprites, object: PlannedObjectInstance) {
        let sprites = self.sprites.copy_of(from, object.sprites);
        self.objects
            .push(PlannedObjectInstance { sprites, ..object });
    }

    /// The parents, and the buffers that hold their sprites.
    pub(crate) fn into_parts(self) -> (Vec<PlannedObjectInstance>, PlannedSprites) {
        (self.objects, self.sprites)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, PlannedObjectInstance> {
        self.objects.iter()
    }

    /// The parents, for the brackets and tether redraws added after their sprites.
    pub(crate) fn iter_mut(&mut self) -> std::slice::IterMut<'_, PlannedObjectInstance> {
        self.objects.iter_mut()
    }

    /// Drops the parents `keep` refuses. Their sprites stay in the buffers,
    /// unreferenced, until the plan is dropped.
    pub(crate) fn retain(&mut self, keep: impl FnMut(&PlannedObjectInstance) -> bool) {
        self.objects.retain(keep);
    }

    /// `object`'s ordinary pieces; empty for a building.
    pub fn pieces(&self, object: &PlannedObjectInstance) -> &[ObjectPieceInstance] {
        match object.sprites {
            ParentSprites::Object(span) => &self.sprites.pieces[span.range()],
            ParentSprites::Building(_) => &[],
        }
    }

    /// The emitted ordinary body of a building, not its bib, shadow or buildup.
    pub(crate) fn building_body(&self, object: &PlannedObjectInstance) -> Option<&SpriteInstance> {
        let ParentSprites::Building(span) = object.sprites else {
            return None;
        };
        self.sprites.building_pieces[span.range()]
            .iter()
            .find(|piece| piece.kind == BuildingPieceKind::Body)
            .map(|piece| &piece.instance)
    }

    /// Adjust prepared object sprites without moving their retained Display slots.
    pub(crate) fn visit_object_pieces_mut(
        &mut self,
        mut visit: impl FnMut(DrawId, &mut ObjectPieceInstance),
    ) {
        for object in &self.objects {
            if let ParentSprites::Object(span) = object.sprites {
                for piece in &mut self.sprites.pieces[span.range()] {
                    visit(object.parent.id, piece);
                }
            }
        }
    }

    /// The parents, each with its own sprites, for a test to read or plan
    /// again.
    #[cfg(test)]
    pub(crate) fn into_owned(self) -> Vec<OwnedPlannedObject> {
        self.objects
            .into_iter()
            .map(|object| {
                let (pieces, building_pieces) = match object.sprites {
                    ParentSprites::Object(span) => {
                        (self.sprites.pieces[span.range()].to_vec(), None)
                    }
                    ParentSprites::Building(span) => (
                        Vec::new(),
                        Some(self.sprites.building_pieces[span.range()].to_vec()),
                    ),
                };
                OwnedPlannedObject {
                    object,
                    pieces,
                    building_pieces,
                }
            })
            .collect()
    }
}

/// Tests' form of a planned parent, which holds its own sprites: what a test
/// builds by hand or reads back ([`PlannedObjects::into_owned`]). A list of
/// them plans again in its order (`PlannedObjects: From<Vec<_>>`).
#[cfg(test)]
pub(crate) struct OwnedPlannedObject {
    object: PlannedObjectInstance,
    pub pieces: Vec<ObjectPieceInstance>,
    pub building_pieces: Option<Vec<PlannedBuildingPieceInstance>>,
}

#[cfg(test)]
impl OwnedPlannedObject {
    pub(crate) fn object(parent: ObjectDraw, pieces: Vec<ObjectPieceInstance>) -> Self {
        let mut plan = PlannedObjects::default();
        plan.object(parent, pieces);
        plan.into_owned().remove(0)
    }

    pub(crate) fn building(parent: ObjectDraw, pieces: Vec<PlannedBuildingPieceInstance>) -> Self {
        let mut plan = PlannedObjects::default();
        plan.building(parent, pieces);
        plan.into_owned().remove(0)
    }
}

/// The planned parent's own fields (`parent`, `tail_draws` and the
/// rest), as a test reads and sets them.
#[cfg(test)]
impl std::ops::Deref for OwnedPlannedObject {
    type Target = PlannedObjectInstance;

    fn deref(&self) -> &PlannedObjectInstance {
        &self.object
    }
}

#[cfg(test)]
impl std::ops::DerefMut for OwnedPlannedObject {
    fn deref_mut(&mut self) -> &mut PlannedObjectInstance {
        &mut self.object
    }
}

#[cfg(test)]
impl From<Vec<OwnedPlannedObject>> for PlannedObjects {
    fn from(owned: Vec<OwnedPlannedObject>) -> Self {
        owned.into_iter().collect()
    }
}

#[cfg(test)]
impl FromIterator<OwnedPlannedObject> for PlannedObjects {
    fn from_iter<I: IntoIterator<Item = OwnedPlannedObject>>(owned: I) -> Self {
        let mut plan = Self::default();
        for parent in owned {
            let sprites = match parent.building_pieces {
                Some(pieces) => plan.sprites.building(pieces),
                None => plan.sprites.object(parent.pieces),
            };
            plan.objects.push(PlannedObjectInstance {
                sprites,
                ..parent.object
            });
        }
        plan
    }
}

/// One native Display registration and every sprite its display call owns.
/// Its plan ([`PlannedObjects`]) holds the sprites.
pub struct PlannedObjectInstance {
    pub parent: ObjectDraw,
    sprites: ParentSprites,
    pub(crate) body_draw: Option<ObjectBodyDraw>,
    /// Destination stores the parent's draw call makes after its sprites, such
    /// as the target laser at the end of `UnitClass::Draw_It` (`0x0073D43A`).
    pub tail_draws: Vec<SurfaceDraw>,
    pub(crate) brackets: Option<crate::app::presentation::selection_brackets::BuildingBracketLines>,
    /// The contacts a building draws again at the start of its Display slot,
    /// in radio order ([`assign_tether_redraws`]).
    ///
    /// [`assign_tether_redraws`]: crate::app::presentation::instances::assign_tether_redraws
    pub tether_redraws: Vec<DrawId>,
    /// A Unit that draws only in its tether building's slot.
    pub drawn_by_tether: bool,
    /// A live Terrain object whose type is not `IsAnimated`. The Display loop
    /// skips it (`Tactical_ObjectRenderingLoop @ 0x006D8DB0` draws RTTI 0x24
    /// only when `IsAnimated` (type+0x2B3) or crumbling (+0xCD) is set);
    /// `0x006D97D0` draws it instead, walking Ground backward, from
    /// `Tactical_layer_building_overlays @ 0x006D3AC0` (`0x006D44D3`), before
    /// the building bases ([`ObjectLayerPass::static_tree_runs`]).
    pub static_tree: bool,
}

impl PlannedObjectInstance {
    /// A building parent, whose body opportunity counts even with no pixels.
    pub(crate) fn is_building(&self) -> bool {
        matches!(self.sprites, ParentSprites::Building(_))
    }
}

/// One contiguous GPU-buffer run sharing a texture/pipeline binding.
/// The second Extras sweep (6D9789), in retained Display parent order.
/// Lines use live Z; ordinary health stores never read or write it. Native
///6F5190 submits each parent's clock/wrench/rank before its health and pips.
pub(crate) enum ObjectExtrasRun {
    Lines {
        #[cfg(test)]
        parent: DrawId,
        lines: std::ops::Range<usize>,
        batch: crate::render::terrain_draw::SurfaceLineBatch,
    },
    Status {
        #[cfg(test)]
        parent: DrawId,
        bomb_clock: Option<u32>,
        /// The Ares `IvanBomb.Image` strip `bomb_clock` was cut from; `None`
        /// binds BOMBCURS.SHP (`SelectionOverlay::bomb_strip`).
        bomb_image: Option<usize>,
        wrench: Option<u32>,
        /// Ares POWEROFF marker (10049FE0), after the wrench; `None` unless
        /// the Rules were read the Ares way (`techno_extras_for_parent`).
        power_off: Option<u32>,
        rank: Option<u32>,
        /// The rank's custom insignia SHP; `None` binds the stock PIPS strip.
        rank_insignia: Option<String>,
        background: Option<u32>,
        shield_background: Option<u32>,
        /// VERA: a teammate's solid health bar (`TechnoExtras::teammate_bar`).
        teammate_bar: Option<u32>,
        fills: std::ops::Range<u32>,
        scale: std::ops::Range<u32>,
        self_heal: Option<u32>,
        group_rectangles: std::ops::Range<u32>,
        group_text: std::ops::Range<u32>,
        health_text_rectangles: std::ops::Range<u32>,
        health_text_text: std::ops::Range<u32>,
        /// Kratos HealthText custom-SHP digits: normalised file name and the
        /// uploaded instance range.
        health_text_shapes: Option<(String, std::ops::Range<u32>)>,
        /// Phobos digital display text: per-entry backing/glyph ranges in
        /// list order (rectangles, then glyphs).
        digital_text: Vec<(u32, std::ops::Range<u32>, std::ops::Range<u32>)>,
        /// Phobos digital display custom-SHP glyphs: catalog index and the
        /// uploaded instance index, in emission order.
        digital_shapes: Vec<(u32, u32)>,
        talk_bubble: Option<u32>,
    },
}

/// One parent's health strip drawn above the zoomed battlefield.
pub(crate) struct FrameHealthBar {
    pub background: Option<u32>,
    pub shield_background: Option<u32>,
    pub teammate_bar: Option<u32>,
    pub fills: std::ops::Range<u32>,
}

/// One pairwise-disjoint wave of plain status sub-layers whose instances are
/// compacted contiguously in `ObjectLayerPass::extras_instances`.
#[derive(Default)]
pub(crate) struct StatusBatch {
    pub rank: std::ops::Range<u32>,
    pub backgrounds: std::ops::Range<u32>,
    pub fills: std::ops::Range<u32>,
    pub scale: std::ops::Range<u32>,
    pub self_heal: std::ops::Range<u32>,
}

/// One replay step in the late Extras sweep (`object_extras::draw_object_extras`).
pub(crate) enum ExtrasDrawOp {
    /// Replay `ObjectLayerPass::extras_runs[index]` directly.
    Run(usize),
    /// Replay one pairwise-disjoint wave of plain status runs.
    Batch(StatusBatch),
}

/// One pairwise-disjoint wave of deferred zoomed frame health bars.
pub(crate) struct FrameHealthBatch {
    pub backgrounds: std::ops::Range<u32>,
    pub teammate_bars: std::ops::Range<u32>,
    pub fills: std::ops::Range<u32>,
}

/// One native layer output: exact integer parent order plus flat GPU instances.
#[derive(Default)]
pub(crate) struct ObjectLayerPass {
    pub instances: Vec<SpriteInstance>,
    pub runs: Vec<ObjectDrawRun>,
    /// Building6D9920 draws bases before rally6D4648. Base and later dynamic
    /// Display runs share one flat instance upload; each range draws once.
    pub building_base_runs: Vec<ObjectDrawRun>,
    /// Static trees ([`PlannedObjectInstance::static_tree`]) in reverse
    /// Ground order: `0x006D97D0` counts down from the last member
    /// (`0x006D9805`, `0x006D98FA`/`0x006D98FF` DEC/JNS). They draw once,
    /// before `building_base_runs`, from the same instance upload.
    pub static_tree_runs: Vec<ObjectDrawRun>,
    /// Native6D913C/6D9153 lines and Particle body points, in parent order.
    pub surface_draws: Vec<Vec<crate::render::surface_line::SurfaceDraw>>,
    /// Frame-local uploads of `surface_draws`, prepared after the shared A plane.
    pub line_batches: Vec<crate::render::terrain_draw::SurfaceLineBatch>,
    pub light_records: Vec<crate::render::combat_light::CombatLightDrawRecord>,
    /// Derived offset into this frame's single light upload; assigned on prepare.
    pub light_record_base: usize,
    /// Native6D9789 repeats Extras in the same five retained layer orders.
    pub extras_lines: Vec<crate::render::surface_line::SurfaceLine>,
    pub extras_instances: Vec<SpriteInstance>,
    pub extras_runs: Vec<ObjectExtrasRun>,
    /// Optional compacted replay plan over `extras_runs` built before upload
    /// (`object_extras::prepare_status_batches`). When empty, replay walks
    /// `extras_runs` directly.
    pub extras_batches: Vec<ExtrasDrawOp>,
    /// Wheel-zoom health commands removed from both world Extras visits.
    /// Indices still refer to the single `extras_instances` upload.
    pub frame_health: Vec<FrameHealthBar>,
    /// Optional pairwise-disjoint waves over `frame_health` built before upload.
    pub frame_health_batches: Vec<FrameHealthBatch>,
    /// Aligned with `instances`; retained for executable ordering checks.
    #[cfg(test)]
    pub owners: Vec<DrawId>,
}

/// All ranks are offsets in one layer-ordered list. Picture-only effects
/// occupy a rank but have no entry in the simulation's Display lists.
#[derive(Clone, Debug, Default)]
pub struct NativeDisplayOrder {
    positions: LookupMap<DrawId, usize>,
    ordered: Vec<DrawSlot>,
    starts: [usize; 5],
}

impl NativeDisplayOrder {
    fn index(&mut self) {
        self.positions.clear();
        self.positions.reserve(self.ordered.len());
        let mut prior = None;
        for (index, slot) in self.ordered.iter().enumerate() {
            if prior != Some(slot.layer) {
                self.starts[usize::from(slot.layer.index())] = index;
                prior = Some(slot.layer);
            }
            self.positions.insert(slot.id, index);
        }
    }

    #[cfg(test)]
    fn push(&mut self, layer: DisplayLayer, id: DrawId, ground_key: i32, registered: bool) {
        self.ordered.push(DrawSlot {
            layer,
            id,
            ground_key,
            ground_tiebreak: 0,
            ground_internal: 0,
            registered,
            submission: self.ordered.len() as u64,
        });
    }
    pub fn from_world(
        sim: &crate::sim::world::Simulation,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Self {
        Self::default().capture(sim, rules)
    }

    pub(in crate::app::presentation) fn capture(
        mut self,
        sim: &crate::sim::world::Simulation,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Self {
        sim.fill_picture_draw_order(rules, &mut self.ordered);
        self.index();
        self
    }

    #[cfg(test)]
    pub(crate) fn from_ordered(ordered: Vec<(DisplayLayer, u64)>) -> Self {
        let mut order = Self::default();
        for (layer, id) in ordered {
            order.push(layer, id, 0, true);
        }
        order.index();
        order
    }

    /// Use the regular visible-parent sort for the interpolated geometry.
    /// Its first word is the sampled signed Ground key in ascending order.
    /// Exact ties preserve the committed order. On a committed picture every
    /// sort and lookup below is skipped.
    pub(super) fn apply_unit_motion(
        &self,
        plan: &mut PlannedObjects,
        motion: &crate::app::presentation::unit_motion::UnitMotion,
        sim: &crate::sim::world::Simulation,
    ) {
        if !motion.ground_order_changed() || self.ordered.len() > u32::MAX as usize {
            return;
        }
        for entry in plan.iter_mut() {
            let parent = &mut entry.parent;
            if parent.layer.0 != DisplayLayer::GROUND.index() {
                continue;
            }
            let Some(&slot) = self.positions.get(&parent.id) else {
                continue;
            };
            let id = sim
                .anim(parent.id)
                .and_then(|a| a.owner_entity())
                .unwrap_or(parent.id);
            let sampled = self.ordered[slot]
                .ground_key
                .wrapping_add(motion.sort_delta(id));
            let biased = (sampled as u32) ^ (1 << 31);
            parent.display_order |= u64::from(biased) << 32;
        }
    }

    pub(crate) fn slots(&self) -> &[DrawSlot] {
        &self.ordered
    }

    pub(crate) fn ordered(&self) -> impl Iterator<Item = (DisplayLayer, u64)> + '_ {
        self.ordered.iter().filter_map(DrawSlot::member)
    }

    /// The order of a bare `display`, Ground as it holds its members.
    #[cfg(test)]
    pub(crate) fn from_display(display: &crate::sim::world::display_layers::DisplayLayers) -> Self {
        Self::from_ordered(display.members_in_order().collect())
    }

    #[cfg(test)]
    pub(crate) fn new(ids: &[DrawId]) -> Self {
        Self::from_ordered(ids.iter().map(|&id| (DisplayLayer::GROUND, id)).collect())
    }

    /// `id`'s place in the Display walk, `None` for an id no layer holds:
    /// ordering by it is the order of [`Self::ordered`], with each
    /// presentation anim in its place (`Simulation::picture_draw_order`).
    pub(crate) fn position(&self, id: DrawId) -> Option<(TacticalLayer, u64)> {
        let index = *self.positions.get(&id)?;
        let layer = self.ordered[index].layer.index();
        Some((
            TacticalLayer(layer),
            (index - self.starts[usize::from(layer)]) as u64,
        ))
    }

    pub(crate) fn object_draw(&self, id: DrawId, encoding: SpriteEncoding) -> Option<ObjectDraw> {
        let policy = match encoding {
            SpriteEncoding::Terrain => BlitPolicy::z_none(encoding),
            _ => BlitPolicy::z_read(encoding),
        };
        let (layer, display_order) = self.position(id)?;
        Some(ObjectDraw {
            id,
            layer,
            display_order,
            policy,
        })
    }

    pub(crate) fn anim_draw(&self, id: DrawId, surface_wake: bool) -> Option<ObjectDraw> {
        let mut draw = self.object_draw(id, SpriteEncoding::Plain)?;
        if surface_wake && draw.layer.0 == DisplayLayer::GROUND.index() {
            // Hulls only read depth. Sailing up-screen can put an older ripple
            // after the hull even with the wake's negative YSortAdjust. Draw
            // it on Surface, using its absolute rank to keep wakes in order
            // after existing Surface draws and before every Ground unit.
            draw.display_order += self.starts[usize::from(draw.layer.0)] as u64;
            draw.layer = TacticalLayer(DisplayLayer::SURFACE.index());
        }
        Some(draw)
    }
}

/// Restore the Display draw order ([`NativeDisplayOrder`]) after the
/// class-specific builders. Native Tactical6D8F39 reads members in order;
/// sprite depth does not participate. Building pieces remain contiguous in
/// their slot.
#[cfg(test)]
pub(crate) fn lower_object_instances(mut plan: PlannedObjects) -> [ObjectLayerPass; 5] {
    lower_object_instances_with_status(&mut plan, &mut |_| None)
}

/// Build each surviving parent's status strip directly into its layer.
/// The strip has room for every status family, even if none draws. Keeping
/// just the current strip avoids copying it with every parent in the plan.
/// Drain the plan so the next frame can reuse its three allocations.
pub(super) fn lower_object_instances_with_status(
    plan: &mut PlannedObjects,
    status: &mut dyn FnMut(DrawId) -> Option<TechnoExtras>,
) -> [ObjectLayerPass; 5] {
    let PlannedObjects {
        objects: entries,
        sprites,
    } = plan;
    // Sort only slots. A radio contact is the only draw that can name
    // another slot.
    // Keep the input slot as the final key so ties retain insertion order.
    let mut order = Vec::with_capacity(entries.len());
    let mut has_redraws = false;
    for (slot, entry) in entries.iter().enumerate() {
        order.push((entry.parent.display_key(), slot));
        has_redraws |= !entry.tether_redraws.is_empty();
    }
    order.sort_unstable();
    let mut contacts = LookupMap::default();
    if cfg!(debug_assertions) || has_redraws {
        contacts.reserve(entries.len());
        for (slot, entry) in entries.iter().enumerate() {
            let previous = contacts.insert(entry.parent.id, slot);
            debug_assert!(
                previous.is_none(),
                "each Display parent must be emitted once"
            );
        }
    }

    let mut layers: [ObjectLayerPass; 5] = std::array::from_fn(|_| ObjectLayerPass::default());
    let mut static_tree_pieces = Vec::new();
    let mut ground_pads = Vec::new();
    for layer in order.chunk_by(|((a, _), _), ((b, _), _)| a == b) {
        let ((key, _), _) = layer[0];
        let lowered = &mut layers[usize::from(key.0)];
        for &(_, slot) in layer {
            let entry = &mut entries[slot];
            let owner = entry.parent.id;
            let is_building = entry.is_building();
            let lines = entry.brackets.take();
            let strip = status(owner).map(|strip| {
                let bomb_clock = strip.bomb_clock.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                let wrench = strip.wrench.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                let power_off = strip.power_off.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                let rank = strip.rank.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                let background = strip.background.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                let shield_background = strip.shield_background.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                let teammate_bar = strip.teammate_bar.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                let start = lowered.extras_instances.len() as u32;
                lowered.extras_instances.extend(strip.fills);
                let end = lowered.extras_instances.len() as u32;
                lowered.extras_instances.extend(strip.scale);
                let scale_end = lowered.extras_instances.len() as u32;
                let self_heal = strip.self_heal.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                let rectangles_start = lowered.extras_instances.len() as u32;
                lowered.extras_instances.extend(strip.group.rectangles);
                let rectangles_end = lowered.extras_instances.len() as u32;
                lowered.extras_instances.extend(strip.group.text);
                let text_end = lowered.extras_instances.len() as u32;
                let health_rectangles_start = lowered.extras_instances.len() as u32;
                lowered
                    .extras_instances
                    .extend(strip.health_text.rectangles);
                let health_rectangles_end = lowered.extras_instances.len() as u32;
                lowered.extras_instances.extend(strip.health_text.text);
                let health_text_end = lowered.extras_instances.len() as u32;
                let health_text_shapes = strip.health_text_shapes.map(|(name, shapes)| {
                    let start = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.extend(shapes);
                    let end = lowered.extras_instances.len() as u32;
                    (name, start..end)
                });
                // VERA's Convenience Help rows follow Phobos' DigitalDisplay
                // text: the same GAME.FNT material, drawn in list order.
                let mut digital_text =
                    Vec::with_capacity(strip.digital_text.len() + strip.info_text.len());
                for (catalog, text) in strip.digital_text {
                    let rectangles_start = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.extend(text.rectangles);
                    let rectangles_end = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.extend(text.text);
                    let text_end = lowered.extras_instances.len() as u32;
                    digital_text.push((
                        catalog,
                        rectangles_start..rectangles_end,
                        rectangles_end..text_end,
                    ));
                }
                for text in strip.info_text {
                    let rectangles_start = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.extend(text.rectangles);
                    let rectangles_end = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.extend(text.text);
                    let text_end = lowered.extras_instances.len() as u32;
                    digital_text.push((
                        u32::MAX,
                        rectangles_start..rectangles_end,
                        rectangles_end..text_end,
                    ));
                }
                let digital_shapes = strip
                    .digital_shapes
                    .into_iter()
                    .map(|(catalog, instance)| {
                        let index = lowered.extras_instances.len() as u32;
                        lowered.extras_instances.push(instance);
                        (catalog, index)
                    })
                    .collect();
                let talk_bubble = strip.talk_bubble.map(|instance| {
                    let index = lowered.extras_instances.len() as u32;
                    lowered.extras_instances.push(instance);
                    index
                });
                ObjectExtrasRun::Status {
                    #[cfg(test)]
                    parent: owner,
                    bomb_clock,
                    bomb_image: strip.bomb_image,
                    wrench,
                    power_off,
                    rank,
                    rank_insignia: strip.rank_insignia,
                    background,
                    shield_background,
                    teammate_bar,
                    fills: start..end,
                    scale: end..scale_end,
                    self_heal,
                    group_rectangles: rectangles_start..rectangles_end,
                    group_text: rectangles_end..text_end,
                    health_text_rectangles: health_rectangles_start..health_rectangles_end,
                    health_text_text: health_rectangles_end..health_text_end,
                    health_text_shapes,
                    digital_text,
                    digital_shapes,
                    talk_bubble,
                }
            });
            // Clock6F524E, wrench6F5340 and rank6F5382 precede Building lines
            //6F5396..5E10; health6F5E27 follows. Split that prefix when lines
            // fence it, retaining one upload for both native Extras visits.
            let mut split_prefix = None;
            if lines.as_ref().is_some_and(|lines| !lines.extras.is_empty()) {
                if let Some(ObjectExtrasRun::Status {
                    bomb_clock,
                    bomb_image,
                    wrench,
                    power_off,
                    rank,
                    rank_insignia,
                    fills,
                    ..
                }) = &strip
                    && (bomb_clock.is_some()
                        || wrench.is_some()
                        || rank.is_some()
                        || power_off.is_some())
                {
                    split_prefix = Some(lowered.extras_runs.len());
                    lowered.extras_runs.push(ObjectExtrasRun::Status {
                        #[cfg(test)]
                        parent: owner,
                        bomb_clock: *bomb_clock,
                        bomb_image: *bomb_image,
                        wrench: *wrench,
                        power_off: *power_off,
                        rank: *rank,
                        rank_insignia: rank_insignia.clone(),
                        background: None,
                        shield_background: None,
                        teammate_bar: None,
                        fills: fills.start..fills.start,
                        scale: fills.start..fills.start,
                        self_heal: None,
                        group_rectangles: fills.start..fills.start,
                        group_text: fills.start..fills.start,
                        health_text_rectangles: fills.start..fills.start,
                        health_text_text: fills.start..fills.start,
                        health_text_shapes: None,
                        digital_text: Vec::new(),
                        digital_shapes: Vec::new(),
                        talk_bubble: None,
                    });
                }
            }
            if let Some(lines) = lines {
                if let Some(index) = split_prefix.filter(|_| is_building) {
                    push_surface_draws(
                        lowered,
                        lines
                            .behind
                            .into_iter()
                            .map(crate::render::surface_line::SurfaceDraw::Line),
                    );
                    push_initial_status(lowered, index);
                    push_surface_draws(
                        lowered,
                        lines
                            .extras
                            .iter()
                            .copied()
                            .map(crate::render::surface_line::SurfaceDraw::Line),
                    );
                } else {
                    let mut before = lines.behind;
                    before.extend_from_slice(&lines.extras);
                    push_surface_draws(
                        lowered,
                        before
                            .into_iter()
                            .map(crate::render::surface_line::SurfaceDraw::Line),
                    );
                }
                let start = lowered.extras_lines.len();
                lowered.extras_lines.extend(lines.extras);
                let end = lowered.extras_lines.len();
                if start != end {
                    lowered.extras_runs.push(ObjectExtrasRun::Lines {
                        #[cfg(test)]
                        parent: owner,
                        lines: start..end,
                        batch: Default::default(),
                    });
                }
            }
            if let Some(ObjectExtrasRun::Status {
                bomb_clock,
                bomb_image,
                wrench,
                power_off,
                rank,
                rank_insignia,
                background,
                shield_background,
                teammate_bar,
                fills,
                scale,
                self_heal,
                group_rectangles,
                group_text,
                health_text_rectangles,
                health_text_text,
                health_text_shapes,
                digital_text,
                digital_shapes,
                talk_bubble,
                ..
            }) = strip
            {
                let bomb_clock = bomb_clock.filter(|_| split_prefix.is_none());
                let wrench = wrench.filter(|_| split_prefix.is_none());
                let power_off = power_off.filter(|_| split_prefix.is_none());
                let marker = power_off.is_some();
                let rank = rank.filter(|_| split_prefix.is_none());
                if bomb_clock.is_some()
                    || wrench.is_some()
                    || marker
                    || rank.is_some()
                    || background.is_some()
                    || shield_background.is_some()
                    || teammate_bar.is_some()
                    || !fills.is_empty()
                    || !scale.is_empty()
                    || self_heal.is_some()
                    || !group_rectangles.is_empty()
                    || !group_text.is_empty()
                    || !health_text_rectangles.is_empty()
                    || !health_text_text.is_empty()
                    || health_text_shapes.is_some()
                    || !digital_text.is_empty()
                    || !digital_shapes.is_empty()
                    || talk_bubble.is_some()
                {
                    if is_building {
                        // Tactical6D9153 calls Building Extras before its body;
                        //6D9789 calls it again later. One frame-local strip is
                        // replayed twice, never produced or uploaded twice.
                        push_initial_status(lowered, lowered.extras_runs.len());
                    }
                    lowered.extras_runs.push(ObjectExtrasRun::Status {
                        #[cfg(test)]
                        parent: owner,
                        bomb_clock,
                        bomb_image,
                        wrench,
                        power_off,
                        rank,
                        rank_insignia,
                        background,
                        shield_background,
                        teammate_bar,
                        fills,
                        scale,
                        self_heal,
                        group_rectangles,
                        group_text,
                        health_text_rectangles,
                        health_text_text,
                        health_text_shapes,
                        digital_text,
                        digital_shapes,
                        talk_bubble,
                    });
                }
            }
            if let Some(body) = entry.body_draw.take() {
                assert!(
                    matches!(entry.sprites, ParentSprites::Object(span) if span.range().is_empty()),
                    "one Display body uses sprites or one surface operation"
                );
                match body {
                    ObjectBodyDraw::Surface(draw) => {
                        push_surface_draws(lowered, std::iter::once(draw))
                    }
                    ObjectBodyDraw::Spotlight { glow, beams } => {
                        if let Some(record) = glow {
                            push_combat_light(lowered, record);
                        }
                        push_surface_draws(lowered, beams.into_iter().flatten());
                    }
                    ObjectBodyDraw::CombatLight(record) => {
                        push_combat_light(lowered, record);
                    }
                }
            }
            // Display6D916C's43DA80 opens with the tether redraw (43DAA0), after
            // this building's Extras and before its voxel turret. It repeats
            // each contact's own draw, sprites and tail stores alike, whichever
            // of the two Display slots comes first: neither slot takes the
            // contact's entries out of their tables.
            let entry = &entries[slot];
            for &contact in &entry.tether_redraws {
                let Some(&other) = contacts.get(&contact) else {
                    continue;
                };
                let other = &entries[other];
                let ParentSprites::Object(span) = other.sprites else {
                    continue;
                };
                for piece in &sprites.pieces[span.range()] {
                    let run = push_object_piece(lowered, contact, piece);
                    append_object_run(&mut lowered.runs, run);
                }
                if !other.tail_draws.is_empty() {
                    push_surface_draws(lowered, other.tail_draws.iter().copied());
                }
            }
            let refused = entry.drawn_by_tether;
            match entry.sprites {
                ParentSprites::Object(span) => {
                    if entry.static_tree {
                        static_tree_pieces.push((owner, span));
                        continue;
                    }
                    // Unit73B0B0 refuses the body to a tethered Unit; its
                    // building's redraw draws it.
                    if !refused {
                        for piece in &sprites.pieces[span.range()] {
                            let run = push_object_piece(lowered, owner, piece);
                            append_object_run(&mut lowered.runs, run);
                        }
                    }
                }
                ParentSprites::Building(span) => {
                    let pieces = &mut sprites.building_pieces[span.range()];
                    pieces.sort_by_key(|piece| building_piece_order(piece.kind));
                    // A building with an empty body frame (e.g. NATBNK) has just
                    // a ground pad for its base. Draw that surface before any
                    // building shadow can store -4 and reject the pad at -3.
                    // Keep its own shadow, HD edge and turret in their slots.
                    let pad_only = pieces
                        .first()
                        .is_some_and(|p| p.kind == BuildingPieceKind::Bib);
                    for piece in pieces {
                        let ground_pad = pad_only && piece.kind == BuildingPieceKind::Bib;
                        let overlay = piece.kind == BuildingPieceKind::PoweredOrActiveOverlay;
                        let piece = ObjectPieceInstance {
                            target: piece.target,
                            render_z: piece.policy.render_z,
                            instance: piece.instance,
                        };
                        let run = push_object_piece(lowered, owner, &piece);
                        // Building6D9920 ->43CEA0(...,0) draws43D290's base
                        // before rally6D4648. Display6D916C passes1 instead:
                        //43CEA0 dispatches only the voxel turret43DA80 there.
                        let runs = if ground_pad {
                            &mut ground_pads
                        } else if overlay {
                            &mut lowered.runs
                        } else {
                            &mut lowered.building_base_runs
                        };
                        append_object_run(runs, run);
                    }
                }
            }
            if !refused && !entry.tail_draws.is_empty() {
                push_surface_draws(lowered, entry.tail_draws.iter().copied());
            }
        }
        if !ground_pads.is_empty() {
            lowered
                .building_base_runs
                .splice(..0, ground_pads.drain(..));
        }
        for (owner, span) in static_tree_pieces.drain(..).rev() {
            for piece in &sprites.pieces[span.range()] {
                let run = push_object_piece(lowered, owner, piece);
                append_object_run(&mut lowered.static_tree_runs, run);
            }
        }
    }
    entries.clear();
    sprites.pieces.clear();
    sprites.building_pieces.clear();
    layers
}

/// FoggedObjectClass::DrawAll4D1890 has its own sorted index, outside
/// Display. Lower in supplied order using the same primitive GPU writers.
pub(crate) fn lower_fogged_object_pieces(
    entries: impl IntoIterator<Item = (DrawId, Vec<ObjectPieceInstance>)>,
) -> ObjectLayerPass {
    let mut pass = ObjectLayerPass::default();
    for (id, pieces) in entries {
        for piece in &pieces {
            let run = push_object_piece(&mut pass, id, piece);
            append_object_run(&mut pass.runs, run);
        }
    }
    pass
}

fn push_combat_light(
    pass: &mut ObjectLayerPass,
    record: crate::render::combat_light::CombatLightDrawRecord,
) {
    let index = pass.light_records.len();
    pass.light_records.push(record);
    pass.runs.push(ObjectDrawRun {
        target: ObjectTexture::CombatLight(index),
        render_z: RenderZPolicy::None,
        packed_parent: None,
        start: pass.instances.len() as u32,
        count: 0,
    });
}

fn push_surface_draws(
    pass: &mut ObjectLayerPass,
    draws: impl IntoIterator<Item = crate::render::surface_line::SurfaceDraw>,
) {
    // Adjacent surface-only bodies share immutable Z. Keeping their ordered
    // stores in one batch avoids a snapshot/pass pair per Spark, while any
    // sprite, status or light command remains a destination/order fence.
    if let Some(ObjectDrawRun {
        target: ObjectTexture::SurfaceLines(index),
        ..
    }) = pass.runs.last()
    {
        pass.surface_draws[*index].extend(draws);
        return;
    }
    let index = pass.surface_draws.len();
    pass.surface_draws.push(draws.into_iter().collect());
    pass.runs.push(ObjectDrawRun {
        target: ObjectTexture::SurfaceLines(index),
        render_z: RenderZPolicy::ReadOnly,
        packed_parent: None,
        start: pass.instances.len() as u32,
        count: 0,
    });
}

fn push_initial_status(pass: &mut ObjectLayerPass, index: usize) {
    pass.runs.push(ObjectDrawRun {
        target: ObjectTexture::Status(index),
        render_z: RenderZPolicy::None,
        packed_parent: None,
        start: pass.instances.len() as u32,
        count: 0,
    });
}

#[cfg(test)]
pub(crate) fn lower_ground_object_instances(plan: impl Into<PlannedObjects>) -> ObjectLayerPass {
    let mut layers = lower_object_instances(plan.into());
    std::mem::take(&mut layers[2])
}

fn push_object_piece(
    pass: &mut ObjectLayerPass,
    owner: DrawId,
    piece: &ObjectPieceInstance,
) -> ObjectDrawRun {
    // Unit73B140 composites its opaque source cache once; SHP705E00 selects
    // the packed leaves through Convert490E50. Source pieces retain their
    // parent here so hull/turret/barrel are not blended separately. Native
    // selectors and coverage: procedural_drawing_oracle/translucent_blitter_a.md.
    let packed_body = matches!(
        piece.target,
        ObjectTexture::UnitAtlasPage(_)
            | ObjectTexture::UnitPosePage(_)
            | ObjectTexture::ShpPage(_)
            | ObjectTexture::TerrainShp(crate::render::terrain_draw::TerrainPiece::Body)
            | ObjectTexture::TerrainShp4x(crate::render::terrain_draw::TerrainPiece::Body)
    ) && piece.instance.draw_state.native_selector_bits() & 6 != 0
        && piece.instance.draw_state.fx_flags & crate::render::draw_state::FX_SHADOW == 0;
    // Anim42389E can select the no-Z shadow leaf496250. Its nonzero index
    // stencil uses the existing packed-half operation, not Terrain's Z-tested
    // edit pipeline. Retain the parent so it also fences adjacent edit spans.
    let packed_shadow = matches!(
        piece.target,
        ObjectTexture::SpriteAtlasEdit(_, crate::render::terrain_draw::TerrainPiece::Shadow)
    ) && piece.render_z == RenderZPolicy::None;
    let packed_parent = (packed_body || packed_shadow).then_some(owner);
    let start = pass.instances.len() as u32;
    let run = ObjectDrawRun {
        target: piece.target,
        render_z: piece.render_z,
        packed_parent,
        start,
        count: 1,
    };
    pass.instances.push(piece.instance);
    #[cfg(test)]
    pass.owners.push(owner);
    run
}

fn append_object_run(runs: &mut Vec<ObjectDrawRun>, next: ObjectDrawRun) {
    if let Some(run) = runs.last_mut().filter(|run| {
        run.target == next.target
            && run.render_z == next.render_z
            && run.packed_parent == next.packed_parent
            && run.start + run.count == next.start
    }) {
        run.count += next.count;
    } else {
        runs.push(next);
    }
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;
    use crate::render::draw_state::DrawState;
    use crate::render::tactical_draw_plan::{BlitPolicy, RenderZPolicy, SpriteEncoding};

    #[test]
    fn tether_reuses_the_contacts_sprites_and_tail_in_either_display_order() {
        let parent = |id, display_order| ObjectDraw {
            id,
            layer: TacticalLayer(2),
            display_order,
            policy: BlitPolicy::z_read(SpriteEncoding::Rle),
        };
        let tail = SurfaceDraw::OpaqueRect {
            rect: [0, 0, 1, 1],
            word: 17,
        };
        for building_order in [0, 2] {
            for only_tether in [false, true] {
                let mut plan = PlannedObjects::default();
                let unit = plan.object(parent(77, 1), [marked_piece(ObjectTexture::ShpPage(0), 7)]);
                unit.tail_draws.push(tail);
                unit.drawn_by_tether = only_tether;
                let building = plan.building(parent(88, building_order), []);
                building.tether_redraws.extend([999, 77]);
                let pass = lower_ground_object_instances(plan);
                let count = if only_tether { 1 } else { 2 };
                assert_eq!(pass.owners, vec![77; count]);
                assert_eq!(pass.surface_draws, vec![vec![tail]; count]);
            }
        }
    }

    #[test]
    fn status_is_built_once_in_display_order_for_surviving_parents() {
        let order = NativeDisplayOrder::new(&[42, 9, 18]);
        let mut plan = PlannedObjects::default();
        let mut cargo = vec![marked_piece(ObjectTexture::ShpPage(0), 1)];
        let mut body = vec![marked_piece(ObjectTexture::UnitAtlasPage(0), 2)];
        plan.object_with(plain_parent(&order, 18), |sink| {
            sink.append(&mut cargo);
            sink.append(&mut body);
        });
        plan.object(plain_parent(&order, 9), []);
        plan.building(
            plain_parent(&order, 42),
            [PlannedBuildingPieceInstance {
                kind: BuildingPieceKind::Body,
                policy: BlitPolicy::opaque(SpriteEncoding::Plain),
                target: ObjectTexture::ShpPage(1),
                instance: SpriteInstance::default(),
            }],
        );
        plan.retain(|entry| entry.parent.id != 9);
        let mut visited = Vec::new();
        let layers = lower_object_instances_with_status(&mut plan, &mut |id| {
            visited.push(id);
            Some(TechnoExtras {
                rank: Some(SpriteInstance {
                    source_palette: id as u32,
                    ..Default::default()
                }),
                ..Default::default()
            })
        });
        assert_eq!(visited, [42, 18]);
        assert!(plan.is_empty());
        assert!(plan.sprites.pieces.is_empty());
        assert!(plan.sprites.building_pieces.is_empty());
        let ground = &layers[2];
        assert_eq!(ground.extras_runs.len(), 2);
        assert_eq!(ground.extras_instances.len(), 2);
        assert_eq!(ground.extras_instances[0].source_palette, 42);
        assert_eq!(ground.extras_instances[1].source_palette, 18);
        assert_eq!(ground.runs[0].target, ObjectTexture::Status(0));
        assert_eq!(ground.owners, [42, 18, 18]);
        assert_eq!(ground.instances[1].draw_state.fx_flags, 1);
        assert_eq!(ground.instances[2].draw_state.fx_flags, 2);
        assert!(cargo.is_empty() && body.is_empty());
        let next = lower_object_instances_with_status(&mut plan, &mut |_| unreachable!());
        assert!(next.iter().all(|layer| layer.instances.is_empty()));
    }

    #[test]
    fn selected_brackets_follow_display_parents_and_fence_body_batching() {
        use crate::app::presentation::selection_brackets::BuildingBracketLines;
        use crate::render::surface_line::{SurfaceLine, SurfaceLineBlend};
        let line = |color| SurfaceLine {
            from: [0, 0],
            to: [8, 0],
            z_adjust: [14, 14],
            blend: SurfaceLineBlend::Replace(color),
        };
        let mut plan = PlannedObjects::default();
        let mut parent = |id, display_order, selected| {
            let parent = plan.object(
                ObjectDraw {
                    id,
                    layer: TacticalLayer(2),
                    display_order,
                    policy: BlitPolicy::z_read(SpriteEncoding::Rle),
                },
                [ObjectPieceInstance {
                    target: ObjectTexture::ShpPage(0),
                    render_z: RenderZPolicy::ReadOnly,
                    instance: SpriteInstance::default(),
                }],
            );
            if selected {
                parent.brackets = Some(BuildingBracketLines {
                    behind: vec![line(id as u16)],
                    extras: vec![line(id as u16 + 1)],
                });
            }
        };
        // Storage/ID order differs from Display. Original6D913C/9153 precede
        // this parent's body;6D9789 repeats Extras in that same Display order.
        parent(1, 2, true);
        parent(500, 1, false);
        parent(900, 0, true);
        let pass = lower_ground_object_instances(plan);
        assert_eq!(pass.owners, [900, 500, 1]);
        assert_eq!(
            pass.surface_draws,
            [
                vec![SurfaceDraw::Line(line(900)), SurfaceDraw::Line(line(901))],
                vec![SurfaceDraw::Line(line(1)), SurfaceDraw::Line(line(2))]
            ]
        );
        assert_eq!(pass.extras_lines, [line(901), line(2)]);
        assert!(matches!(&pass.extras_runs[..], [
            ObjectExtrasRun::Lines { parent: 900, lines: a, .. },
            ObjectExtrasRun::Lines { parent: 1, lines: b, .. },
        ] if *a == (0..1) && *b == (1..2)));
        assert!(matches!(
            pass.runs[0].target,
            ObjectTexture::SurfaceLines(0)
        ));
        assert_eq!((pass.runs[1].start, pass.runs[1].count), (0, 2));
        assert!(matches!(
            pass.runs[2].target,
            ObjectTexture::SurfaceLines(1)
        ));
        assert_eq!((pass.runs[3].start, pass.runs[3].count), (2, 1));
    }

    /// A parent's tail stores (the target laser at the end of
    /// `UnitClass::Draw_It`, `0x0073D43A`) follow its own sprites in its
    /// Display slot and precede the next parent's.
    #[test]
    fn tail_draws_follow_their_parents_sprites() {
        let store = |word| SurfaceDraw::OpaqueRect {
            rect: [0, 0, 1, 1],
            word,
        };
        let mut plan = PlannedObjects::default();
        let mut parent = |id, display_order, tail_draws: Vec<SurfaceDraw>| {
            let piece = || ObjectPieceInstance {
                target: ObjectTexture::ShpPage(0),
                render_z: RenderZPolicy::ReadOnly,
                instance: SpriteInstance::default(),
            };
            plan.object(
                ObjectDraw {
                    id,
                    layer: TacticalLayer(2),
                    display_order,
                    policy: BlitPolicy::z_read(SpriteEncoding::Rle),
                },
                [piece(), piece()],
            )
            .tail_draws = tail_draws;
        };
        parent(8, 1, Vec::new());
        parent(7, 0, vec![store(1), store(2)]);
        let pass = lower_ground_object_instances(plan);
        assert_eq!(pass.owners, [7, 7, 8, 8]);
        assert_eq!(pass.surface_draws, [vec![store(1), store(2)]]);
        assert_eq!(
            pass.runs
                .iter()
                .map(|run| (run.target, run.start, run.count))
                .collect::<Vec<_>>(),
            [
                (ObjectTexture::ShpPage(0), 0, 2),
                (ObjectTexture::SurfaceLines(0), 2, 0),
                (ObjectTexture::ShpPage(0), 2, 2),
            ]
        );
    }

    #[test]
    fn static_trees_leave_display_and_draw_backward_before_the_bases() {
        use crate::render::terrain_draw::TerrainPiece;
        let piece = |target, render_z| ObjectPieceInstance {
            target,
            render_z,
            instance: SpriteInstance::default(),
        };
        let mut plan = PlannedObjects::default();
        let mut parent = |id, static_tree| {
            plan.object(
                ObjectDraw {
                    id,
                    layer: TacticalLayer(2),
                    display_order: id,
                    policy: BlitPolicy::z_read(SpriteEncoding::Terrain),
                },
                [
                    piece(
                        ObjectTexture::TerrainShp(TerrainPiece::Body),
                        RenderZPolicy::ReadWrite,
                    ),
                    piece(
                        ObjectTexture::TerrainShp(TerrainPiece::Shadow),
                        RenderZPolicy::ReadWrite,
                    ),
                ],
            )
            .static_tree = static_tree;
        };
        // Ground order 1, 2, 3; 2 stands for an animated tree or a unit.
        parent(1, true);
        parent(2, false);
        parent(3, true);
        let pass = lower_ground_object_instances(plan);
        let owners = |runs: &[ObjectDrawRun]| -> Vec<DrawId> {
            runs.iter()
                .flat_map(|run| run.start..run.start + run.count)
                .map(|index| pass.owners[index as usize])
                .collect()
        };
        // 0x006D97D0 counts down; each tree draws its body, then its shadow.
        assert_eq!(owners(&pass.static_tree_runs), [3, 3, 1, 1]);
        assert_eq!(
            pass.static_tree_runs
                .iter()
                .map(|run| run.target)
                .collect::<Vec<_>>(),
            [
                ObjectTexture::TerrainShp(TerrainPiece::Body),
                ObjectTexture::TerrainShp(TerrainPiece::Shadow),
                ObjectTexture::TerrainShp(TerrainPiece::Body),
                ObjectTexture::TerrainShp(TerrainPiece::Shadow),
            ]
        );
        // 0x006D8DB0 skips them: only the Display member remains.
        assert_eq!(owners(&pass.runs), [2, 2]);
    }

    #[test]
    fn native_non_entity_lifetimes_reach_their_layers_without_family_or_page_sorting() {
        use crate::sim::world::display_layers::{DisplayLayer, DisplayLayers};
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/display_non_entity.json",
        ))
        .unwrap();
        for row in rows {
            let actors = row["input"]["actors"].as_array().unwrap();
            let mut keys: Vec<_> = row["queries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|query| query["key"].as_i64().map(|key| key as i32))
                .collect();
            let mut display = DisplayLayers::default();
            for (step, expected) in row["input"]["steps"]
                .as_array()
                .unwrap()
                .iter()
                .zip(row["after_steps"].as_array().unwrap())
            {
                let actor = step["actor"].as_u64().map(|id| id as usize);
                match step["op"].as_str().unwrap() {
                    "submit" => {
                        let actor = actor.unwrap();
                        let layer = DisplayLayer::from_index(
                            row["queries"][actor]["layer"].as_u64().unwrap() as u8,
                        );
                        display.submit(actor as u64 + 1, layer);
                    }
                    "remove" => {
                        display.remove(actor.unwrap() as u64 + 1);
                    }
                    "coordinates" => {
                        keys[actor.unwrap()] = Some(
                            (step["xyz"][0].as_i64().unwrap() as i32)
                                .wrapping_add(step["xyz"][1].as_i64().unwrap() as i32),
                        );
                    }
                    // VERA's simulation keeps Ground unordered; the picture
                    // sorts it at once (`Simulation::ground_draw_order`).
                    "sort" => {}
                    other => panic!("unexpected native step {other}"),
                }
                // Load must preserve the retained order even when it is only
                // partly sorted. Removed actors remain in storage below.
                let display: DisplayLayers = crate::util::save_codec::deserialize(
                    &crate::util::save_codec::serialize(&display).unwrap(),
                )
                .unwrap();
                // Ground by key, as `Simulation::ground_draw_order` sorts it.
                // Equal keys by id here: this checks that lowering keeps the
                // order it is handed, not how ties are broken.
                let ground_key = |id: u64| (keys[id as usize - 1].unwrap_or(i32::MIN), id);
                let mut ordered: Vec<_> = display.members_in_order().collect();
                // Stable: the other layers keep their members' order.
                ordered.sort_by_key(|&(layer, id)| {
                    let key = if layer == DisplayLayer::GROUND {
                        ground_key(id)
                    } else {
                        (0, 0)
                    };
                    (layer.index(), key)
                });
                let order = NativeDisplayOrder::from_ordered(ordered);
                let mut entries = PlannedObjects::default();
                for (index, actor) in actors.iter().enumerate().rev() {
                    let id = index as u64 + 1;
                    let Some(parent) = order.object_draw(id, SpriteEncoding::Plain) else {
                        continue;
                    };
                    let pieces: Vec<_> = if actor["kind"] == "bullet" {
                        [
                            crate::render::terrain_draw::TerrainPiece::Shadow,
                            crate::render::terrain_draw::TerrainPiece::Body,
                        ]
                        .into_iter()
                        .map(|piece| {
                            marked_piece(
                                ObjectTexture::SpriteAtlasEdit(index % 2, piece),
                                id as u32,
                            )
                        })
                        .collect()
                    } else {
                        vec![marked_piece(ObjectTexture::ShpPage(index % 2), id as u32)]
                    };
                    entries.object(parent, pieces);
                }
                let lowered = lower_object_instances(entries);
                for (index, pass) in lowered.iter().enumerate() {
                    let mut members: Vec<u64> = expected[index]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|value| value.as_u64().unwrap())
                        .collect();
                    if index == usize::from(DisplayLayer::GROUND.index()) {
                        members.sort_by_key(|&actor| ground_key(actor + 1));
                    }
                    let owners: Vec<_> = members
                        .iter()
                        .flat_map(|&value| {
                            let actor = value as usize;
                            std::iter::repeat_n(
                                actor as u64 + 1,
                                if actors[actor]["kind"] == "bullet" {
                                    2
                                } else {
                                    1
                                },
                            )
                        })
                        .collect();
                    assert_eq!(
                        pass.owners, owners,
                        "{}: {step}, layer{index}",
                        row["input"]["name"]
                    );
                }
            }
        }
    }

    #[test]
    fn native_ground_history_reaches_entity_picking_and_atlas_lowering() {
        use crate::app::presentation::instances::tactical_entity_encounter_order;
        use crate::app::presentation::render::draw_plan_lowering::{
            NativeDisplayOrder, ObjectPieceInstance, ObjectTexture, PlannedObjects,
            lower_ground_object_instances,
        };
        use crate::render::tactical_draw_plan::{RenderZPolicy, SpriteEncoding};
        use crate::sim::game_entity::GameEntity;
        use crate::sim::world::Simulation;
        use crate::sim::world::display_layers::DisplayLayer;
        use crate::util::fixed_math::SimFixed;

        // Original instructions produce a partially sorted vector after each
        // 551A30 call and reach the sorted order after three. VERA's
        // simulation keeps Ground unordered and the picture sorts it at once
        // (`Simulation::ground_draw_order`, a sim-scale deviation): picking and
        // drawing see the order native settles on as soon as members move.
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/crate_ground_membership.json",
        ))
        .unwrap();
        let row = rows
            .iter()
            .find(|row| row["input"]["name"] == "one_adjacent_sort_pass_per_call")
            .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        let type_id = sim.intern("E1");
        for (i, actor) in row["input"]["actors"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
                i as u64 + 1,
                10,
                10,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                type_id,
                crate::map::entities::EntityCategory::Unit,
                0,
                5,
                true,
            );
            entity.position.set_sub_x_for_test(SimFixed::from_num(
                128 + actor["delta"][0].as_i64().unwrap(),
            ));
            entity.position.set_sub_y_for_test(SimFixed::from_num(128));
            sim.entities_mut_for_test().insert_pair((entity, hot));
        }
        sim.set_logic_order_for_test(vec![4, 3, 2, 1]);
        let settled = row["after_steps"].as_array().unwrap().last().unwrap()["layers"][2].clone();
        let mut moved = false;
        for (step, observed) in row["input"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .zip(row["after_steps"].as_array().unwrap())
        {
            let id = step["actor"].as_u64().map(|index| index + 1);
            match step["op"].as_str().unwrap() {
                "submit" => sim.submit_object_display_for_test(id.unwrap(), DisplayLayer::GROUND),
                "coordinates" => {
                    moved = true;
                    let entity = sim.entity_mut_for_test(id.unwrap()).unwrap();
                    entity.position.set_sub_x_for_test(SimFixed::from_num(
                        step["xyz"][0].as_i64().unwrap() - 2560,
                    ));
                    entity.position.set_sub_y_for_test(SimFixed::from_num(
                        step["xyz"][1].as_i64().unwrap() - 2560,
                    ));
                }
                "sort" => {
                    sim.advance_tick(&[], None, None, None, 50);
                }
                op => panic!("unexpected {op}"),
            }
            // Between the moves the order follows whichever keys moved so far.
            if moved && step["op"] == "coordinates" {
                continue;
            }
            let native = if moved {
                &settled
            } else {
                &observed["layers"][2]
            };
            let expected: Vec<_> = native
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_u64().unwrap() + 1)
                .collect();
            assert_eq!(
                tactical_entity_encounter_order(&sim, None),
                expected,
                "pick: {step}"
            );
            let order = NativeDisplayOrder::new(&sim.ground_draw_order(None));
            let mut entries = PlannedObjects::default();
            for id in (1..=4).rev() {
                if let Some(parent) = order.object_draw(id, SpriteEncoding::Plain) {
                    entries.object(
                        parent,
                        [ObjectPieceInstance {
                            target: ObjectTexture::ShpPage(id as usize % 2),
                            render_z: RenderZPolicy::ReadOnly,
                            instance: Default::default(),
                        }],
                    );
                }
            }
            assert_eq!(
                lower_ground_object_instances(entries).owners,
                expected,
                "draw: {step}"
            );
        }
    }

    fn marked_piece(target: ObjectTexture, marker: u32) -> ObjectPieceInstance {
        ObjectPieceInstance {
            target,
            render_z: RenderZPolicy::ReadOnly,
            instance: SpriteInstance {
                draw_state: DrawState {
                    fx_flags: marker,
                    ..Default::default()
                },
                ..Default::default()
            },
        }
    }

    fn plain_parent(order: &NativeDisplayOrder, id: DrawId) -> ObjectDraw {
        order
            .object_draw(id, SpriteEncoding::Plain)
            .expect("registered parent")
    }

    #[test]
    fn gsi_13_03_equal_tree_unit_building_use_registration_not_atlas() {
        let order = NativeDisplayOrder::new(&[20, 30, 10]);
        let mut plan = PlannedObjects::default();
        plan.object(
            order.object_draw(10, SpriteEncoding::Terrain).unwrap(),
            [marked_piece(ObjectTexture::ShpPage(1), 10)],
        );
        plan.building(
            order.object_draw(30, SpriteEncoding::Plain).unwrap(),
            [PlannedBuildingPieceInstance {
                kind: BuildingPieceKind::Body,
                policy: BlitPolicy::opaque(SpriteEncoding::Plain),
                target: ObjectTexture::ShpPage(0),
                instance: marked_piece(ObjectTexture::ShpPage(0), 30).instance,
            }],
        );
        plan.object(
            plain_parent(&order, 20),
            [marked_piece(ObjectTexture::UnitAtlasPage(9), 20)],
        );
        let pass = lower_ground_object_instances(plan);

        assert_eq!(pass.owners, [20, 30, 10]);
        assert_eq!(
            pass.runs.iter().map(|run| run.target).collect::<Vec<_>>(),
            [ObjectTexture::UnitAtlasPage(9), ObjectTexture::ShpPage(1),]
        );
        assert_eq!(
            pass.building_base_runs
                .iter()
                .map(|run| run.target)
                .collect::<Vec<_>>(),
            [ObjectTexture::ShpPage(0)]
        );
    }

    #[test]
    fn a_standalone_bib_receives_shadows_from_either_display_order() {
        use crate::render::terrain_draw::TerrainPiece;
        let image = ObjectTexture::ShpPage(0);
        let shadow = ObjectTexture::SpriteAtlasEdit(0, TerrainPiece::Shadow);
        let piece = |kind, target, marker| PlannedBuildingPieceInstance {
            kind,
            policy: BlitPolicy::opaque(SpriteEncoding::Plain),
            target,
            instance: marked_piece(target, marker).instance,
        };
        for ids in [[1, 2], [2, 1]] {
            let order = NativeDisplayOrder::new(&ids);
            let mut plan = PlannedObjects::default();
            plan.building(
                plain_parent(&order, 1),
                [
                    piece(BuildingPieceKind::Body, image, 11),
                    piece(BuildingPieceKind::Shadow, shadow, 12),
                    piece(BuildingPieceKind::Bib, image, 13),
                ],
            );
            plan.building(
                plain_parent(&order, 2),
                [
                    piece(BuildingPieceKind::Bib, image, 21),
                    piece(BuildingPieceKind::BibShadow, shadow, 22),
                ],
            );
            let pass = lower_ground_object_instances(plan);
            let draws = pass
                .building_base_runs
                .iter()
                .flat_map(|run| run.start..run.start + run.count)
                .map(|i| pass.instances[i as usize].draw_state.fx_flags)
                .collect::<Vec<_>>();
            assert_eq!(
                draws,
                if ids[0] == 1 {
                    [21, 11, 12, 13, 22]
                } else {
                    [21, 22, 11, 12, 13]
                }
            );
        }
    }

    #[test]
    fn gsi_13_03_building_pieces_remain_contiguous_in_parent_slot() {
        let order = NativeDisplayOrder::new(&[1, 2, 3]);
        let building_piece = |kind, target, marker| PlannedBuildingPieceInstance {
            kind,
            policy: BlitPolicy::opaque(SpriteEncoding::Plain),
            target,
            instance: marked_piece(target, marker).instance,
        };
        let mut plan = PlannedObjects::default();
        plan.object(
            plain_parent(&order, 3),
            [marked_piece(ObjectTexture::UnitAtlasPage(0), 3)],
        );
        plan.building(
            plain_parent(&order, 2),
            [
                building_piece(
                    BuildingPieceKind::PoweredOrActiveOverlay,
                    ObjectTexture::UnitAtlasPage(2),
                    23,
                ),
                building_piece(BuildingPieceKind::Body, ObjectTexture::ShpPage(1), 22),
                building_piece(
                    BuildingPieceKind::Shadow,
                    ObjectTexture::SpriteAtlasEdit(
                        0,
                        crate::render::terrain_draw::TerrainPiece::Shadow,
                    ),
                    24,
                ),
                building_piece(BuildingPieceKind::Bib, ObjectTexture::ShpPage(0), 21),
            ],
        );
        plan.object(
            plain_parent(&order, 1),
            [marked_piece(ObjectTexture::ShpPage(2), 1)],
        );
        let pass = lower_ground_object_instances(plan);

        assert_eq!(pass.owners, [1, 2, 2, 2, 2, 3]);
        assert_eq!(
            pass.instances
                .iter()
                .map(|instance| instance.draw_state.fx_flags)
                .collect::<Vec<_>>(),
            [1, 22, 24, 21, 23, 3]
        );
    }
}

#[cfg(all(test, tests_app_presentation_render))]
#[test]
fn picture_only_effects_occupy_ranks_and_layers_start_at_zero() {
    let mut order = NativeDisplayOrder::default();
    order.push(DisplayLayer::GROUND, 4, 0, true);
    order.push(DisplayLayer::GROUND, 3, 1, false);
    order.push(DisplayLayer::GROUND, 1, 1, true);
    order.push(DisplayLayer::AIR, 9, 0, false);
    order.push(DisplayLayer::AIR, 7, 0, true);
    order.index();
    assert_eq!(order.position(3), Some((TacticalLayer(2), 1)));
    assert_eq!(order.position(1), Some((TacticalLayer(2), 2)));
    assert_eq!(order.position(9), Some((TacticalLayer(3), 0)));
    assert_eq!(order.position(7), Some((TacticalLayer(3), 1)));
    assert_eq!(
        order.ordered().map(|(_, id)| id).collect::<Vec<_>>(),
        [4, 1, 7]
    );
}
