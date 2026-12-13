//! What module actions leave held between frames, beside the modifiers:
//! timed conversions, house type restrictions, kept animations and visual overrides.
//! [`ActionHeld`] is the one
//! owner; it is saved with the modules and hashed when it holds anything.
//!
//! - A timed `Convert` (`value2` frames) remembers the object's type before
//!   its first conversion; the module phase of the frame the time is up
//!   converts it back through the same owner (Ares ConvertToType
//!   `0x10043650`). A later timed conversion of the same object restarts the
//!   time and keeps that first type; a permanent one drops the reversion.
//!   The object leaving the game drops it too.
//! - `AllowType` with 0 forbids a TechnoType to one house: CanBuild
//!   (`production::can_build`) refuses it there as it refuses a room ban,
//!   for the sidebar, the production event and the computer's choosers
//!   alike. 1 lifts the module's forbid; it does not grant a type the
//!   house's prerequisites, tech level or build limit refuse.
//! - `AttachAnim` with `value2` other than 0 keeps its animation looping on
//!   the object, as a Phobos AttachEffect keeps its own (`hold_loops`, the
//!   Ares attached-animation byte 255 at Anim+0x195): a positive count
//!   until the module phase of the frame it runs out, a negative one until
//!   `DetachAnim` removes it. Each module phase keeps exactly the wanted
//!   animations alive, as Phobos' AttachEffect `CreateAnim`/`KillAnim` do
//!   ([`Simulation::maintain_ext_module_anims`]): it destroys one whose time
//!   is up or whose object left the game, takes one off while its object is
//!   in limbo (a transport) or fully cloaked, so it gives no hidden object
//!   away, and puts it back once the object shows again or the engine
//!   destroyed it. It follows the object's coordinates.
//! - A `DoorOpen` write holds how a war factory's or gate's door is drawn,
//!   open (1) or shut (0), until -1 lets the door show its own state again.
//!   Only the picture follows it ([`Simulation::ext_module_door`]): the door
//!   itself, production, the exit and a gate's passage keep running as they
//!   would.
//! - `ImageOverride` draws one object as another TechnoType of its
//!   category, building excepted, without changing what it is: the draw
//!   reads the type name ([`Simulation::ext_module_image`]) where it picks
//!   the model or the infantry image. A write of 0 drops it, and so does the
//!   object leaving the game; a conversion keeps it, as a conversion stays
//!   in the category.
//! - The house production controls (appendix 7.5), by house array index:
//!   `IgnorePrerequisites` lets CanBuild (`production::can_build`) skip the
//!   technology, country and prerequisite gates for that house as the
//!   developer trainer's Tech All does, but after the room bans and module
//!   refusals, and keeping the build limits; `InstantProduction` finishes
//!   that house's builds of the factory kinds in its mask in the Factory
//!   sweep (`production::step_factories`), as the trainer's Instant Build
//!   does. One value per house, whichever source wrote last; the house's
//!   defeat leaves them, as it leaves `AllowType`.

use std::collections::{BTreeMap, BTreeSet};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::TechnoTypeReference;
use crate::sim::anim_class::AnimId;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::destroy_anim_with_context;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::ext_modules::ExtModules;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{FrameEffects, Simulation};

/// A pending reversion of a timed conversion.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct Reversion {
    /// The type the object had before its first timed conversion.
    original: TechnoTypeReference,
    /// The frame whose module phase converts it back.
    at: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ActionHeld {
    /// By object creation serial.
    conversions: BTreeMap<u64, Reversion>,
    /// (house array index, TechnoType ID) pairs a module forbade.
    forbidden: BTreeSet<(u32, u32)>,
    /// The animations `AttachAnim` keeps, in attach order.
    #[serde(default)]
    anims: Vec<HeldAnim>,
    /// `DoorOpen` writes: how each building's door is drawn, by creation
    /// serial.
    #[serde(default)]
    doors: BTreeMap<u64, bool>,
    /// `ImageOverride`: the TechnoType each object is drawn as, by
    /// creation serial.
    #[serde(default)]
    images: BTreeMap<u64, String>,
    /// `IgnorePrerequisites` and `InstantProduction` writes, by house array
    /// index; a house both cleared drops out.
    #[serde(default)]
    houses: BTreeMap<u32, HouseControls>,
}

/// What modules set on one house's production (appendix 7.5).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct HouseControls {
    /// `IgnorePrerequisites`: CanBuild skips the technology, country and
    /// prerequisite gates, keeping bans, module refusals and build limits.
    pub ignore_prerequisites: bool,
    /// `InstantProduction`: the factory kinds whose builds finish at once,
    /// bits in `Factory.<Kind>` order.
    pub instant_production: u8,
}

/// An animation a module keeps on an object.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct HeldAnim {
    /// The object's creation serial.
    object: u64,
    /// The AnimType array index `AttachAnim` took, which `DetachAnim` names.
    anim_type: i32,
    origin: super::ModuleSource,
    /// The frame whose module phase destroys it; `None` until `DetachAnim`.
    until: Option<u32>,
    /// The live animation; `None` while its object is hidden.
    anim: Option<AnimId>,
}

impl ActionHeld {
    pub(super) fn is_empty(&self) -> bool {
        self.conversions.is_empty()
            && self.forbidden.is_empty()
            && self.doors.is_empty()
            && self.images.is_empty()
            && self.houses.is_empty()
            && self.anims.is_empty()
    }

    /// A held animation lives in engine memory across module callbacks. Bound
    /// the total, including attachments waiting for their owner to reappear.
    pub(crate) fn can_hold_anim(&self) -> bool {
        self.anims.len() < 65_536
    }

    /// A `DoorOpen` write: draw `object`'s door open or shut, or (`None`)
    /// as it is.
    pub(crate) fn hold_door(&mut self, object: u64, open: Option<bool>) {
        match open {
            Some(open) => self.doors.insert(object, open),
            None => self.doors.remove(&object),
        };
    }

    /// One house's production controls, the defaults when none is held.
    pub fn house_controls(&self, house: u32) -> HouseControls {
        self.houses.get(&house).copied().unwrap_or_default()
    }

    /// The production controls as checksum bytes, `None` when no house
    /// holds any.
    pub(super) fn house_controls_bytes(&self) -> Option<impl Iterator<Item = u8> + '_> {
        (!self.houses.is_empty()).then(|| {
            self.houses.iter().flat_map(|(house, c)| {
                house
                    .to_le_bytes()
                    .into_iter()
                    .chain([u8::from(c.ignore_prerequisites), c.instant_production])
            })
        })
    }

    /// Stores `house`'s production controls; the defaults drop the entry.
    pub(crate) fn set_house_controls(&mut self, house: u32, controls: HouseControls) {
        if controls == HouseControls::default() {
            self.houses.remove(&house);
        } else {
            self.houses.insert(house, controls);
        }
    }

    /// `ImageOverride`: draws `object` as `image`, or as itself with `None`.
    pub(crate) fn set_image(&mut self, object: u64, image: Option<String>) {
        match image {
            Some(image) => self.images.insert(object, image),
            None => self.images.remove(&object),
        };
    }

    /// After `AttachAnim` attached `anim` to `object`: kept for `frames`
    /// frames from `frame`, or until `DetachAnim` when `frames` is negative.
    pub(crate) fn hold_anim(
        &mut self,
        anim: Option<AnimId>,
        object: u64,
        anim_type: i32,
        origin: super::ModuleSource,
        frames: i64,
        frame: u32,
    ) {
        let until =
            (frames >= 0).then(|| frame.saturating_add(u32::try_from(frames).unwrap_or(u32::MAX)));
        self.anims.push(HeldAnim {
            object,
            anim_type,
            origin,
            until,
            anim,
        });
    }

    /// `DetachAnim`: takes the animations `origin` keeps on `object`, those
    /// of AnimType `anim_type` only unless it is -1; the live ones' IDs.
    pub(crate) fn take_anims_of(
        &mut self,
        object: u64,
        anim_type: i32,
        origin: super::ModuleSource,
    ) -> Vec<AnimId> {
        let mut taken = Vec::new();
        self.anims.retain(|held| {
            let take = held.object == object
                && held.origin == origin
                && (anim_type == -1 || held.anim_type == anim_type);
            if take {
                taken.extend(held.anim);
            }
            !take
        });
        taken
    }

    /// After `Convert` turned `object` from `original`: a timed conversion
    /// (`frames` > 0) undoes at `frame + frames`, a permanent one (0) keeps
    /// the new type.
    pub(crate) fn note_conversion(
        &mut self,
        object: u64,
        original: TechnoTypeReference,
        frames: u32,
        frame: u32,
    ) {
        if frames == 0 {
            self.conversions.remove(&object);
            return;
        }
        let at = frame.saturating_add(frames);
        self.conversions
            .entry(object)
            .and_modify(|reversion| reversion.at = at)
            .or_insert(Reversion { original, at });
    }

    /// `AllowType`: forbids or allows TechnoType `type_id` to house `house`.
    pub(crate) fn allow_type(&mut self, house: u32, type_id: u32, allow: bool) {
        if allow {
            self.forbidden.remove(&(house, type_id));
        } else {
            self.forbidden.insert((house, type_id));
        }
    }

    pub(super) fn forget_object(&mut self, object: u64) {
        self.images.remove(&object);
        self.doors.remove(&object);
        self.conversions.remove(&object);
    }

    /// The reversions due at `frame`, taken out, in object order.
    fn take_due(&mut self, frame: u32) -> Vec<(u64, TechnoTypeReference)> {
        let due: Vec<u64> = self
            .conversions
            .iter()
            .filter(|(_, reversion)| reversion.at <= frame)
            .map(|(object, _)| *object)
            .collect();
        due.into_iter()
            .filter_map(|object| {
                let reversion = self.conversions.remove(&object)?;
                Some((object, reversion.original))
            })
            .collect()
    }
}

pub(crate) fn held_anim_hidden(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
) -> bool {
    status.in_limbo() || entity.cloak().is_some_and(|cloak| cloak.is_fully_cloaked())
}

impl Simulation {
    /// How a module's `DoorOpen` write has object `id`'s door drawn.
    pub fn ext_module_door(&self, id: u64) -> Option<bool> {
        ext_module_door(&self.ext_modules, id)
    }
}

/// How a module's `DoorOpen` write has object `id`'s door drawn.
pub fn ext_module_door(ext_modules: &ExtModules, id: u64) -> Option<bool> {
    ext_modules.held.doors.get(&id).copied()
}

impl Simulation {
    /// Every TechnoType a module's `ImageOverride` draws some object as.
    pub fn ext_module_images(&self) -> impl Iterator<Item = &str> {
        ext_module_images(&self.ext_modules)
    }
}

/// Every TechnoType a module's `ImageOverride` draws some object as.
pub fn ext_module_images(ext_modules: &ExtModules) -> impl Iterator<Item = &str> {
    ext_modules.held.images.values().map(String::as_str)
}

impl Simulation {
    /// The TechnoType a module's `ImageOverride` draws object `id` as.
    pub fn ext_module_image(&self, id: u64) -> Option<&str> {
        ext_module_image(&self.ext_modules, id)
    }
}

/// The TechnoType a module's `ImageOverride` draws object `id` as.
pub fn ext_module_image(ext_modules: &ExtModules, id: u64) -> Option<&str> {
    ext_modules.held.images.get(&id).map(String::as_str)
}

impl Simulation {
    /// The module phase's kept animations, in attach order: one whose time
    /// is up or whose object left the game is destroyed and dropped; one
    /// whose object is in limbo or fully cloaked is destroyed and kept; one
    /// that is gone or no longer the object's while it shows is made again.
    pub fn maintain_ext_module_anims(&mut self, rules: &RuleSet) {
        maintain_ext_module_anims(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            &mut self.ext_modules,
            rules,
        );
    }
}

/// [`Simulation::maintain_ext_module_anims`] over the stores it touches.
fn maintain_ext_module_anims(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    ext_modules: &mut ExtModules,
    rules: &RuleSet,
) {
    if ext_modules.held.anims.is_empty() {
        return;
    }
    let frame = session.binary_frame();
    let mut held = std::mem::take(&mut ext_modules.held.anims);
    held.retain_mut(|kept| {
        let entry = substrate.entities.get_with_status(kept.object);
        let gone = kept.until.is_some_and(|until| until <= frame)
            || entry.is_none_or(|(_, status)| !status.is_object_alive());
        let hidden = entry.is_some_and(|(entity, status)| held_anim_hidden(entity, status));
        let live = kept.anim.filter(|&anim| {
            substrate
                .anims
                .get(anim)
                .is_some_and(|live| live.owner_entity() == Some(kept.object))
        });
        if gone || hidden {
            if let Some(anim) = live {
                destroy_anim_with_context(
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    building_upgrade_art_names,
                    terrain_objects,
                    ore_growth_config,
                    ore_growth_state,
                    session,
                    rng,
                    native_unique_ids_slot,
                    fog,
                    lifecycle_test_events,
                    sounds,
                    projectiles,
                    waves,
                    expiry_listeners,
                    resolved_terrain,
                    shared_cell_dummy,
                    overlay_grid,
                    smudge_grid_slot,
                    dirty_cells,
                    power_states,
                    alpha_shapes,
                    anim,
                    rules,
                );
            }
            kept.anim = None;
            return !gone;
        }
        if live.is_none() {
            kept.anim = spawn_attached_anim(
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                kept.object,
                kept.anim_type,
                true,
            );
        }
        true
    });
    ext_modules.held.anims = held;
}

/// One pass (or held loops) of AnimType `anim_type` (its array index) attached to
/// `object` as team script action 51 (`0x006EF610`) attaches one: delay
/// 0, the type's loops, draw flags `0x600`, at the object's GetCoords.
/// `None` for an object not on the map or an animation that does not
/// construct.
pub(crate) fn spawn_attached_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    object: u64,
    anim_type: i32,
    hold: bool,
) -> Option<AnimId> {
    let type_name = rules.anim_type_runtime_key_by_index(anim_type)?;
    let placed = substrate
        .entities
        .status(object)
        .is_some_and(|status| status.is_object_alive() && !status.in_limbo());
    let world = placed
        .then(|| {
            anim_owner_coords(
                &substrate.entities,
                &*terrain_objects,
                resolved_terrain.as_ref(),
                object,
            )
        })
        .flatten()?;
    let type_id = interner.intern(&type_name);
    let (rx, ry, sub_x, sub_y, level) = world.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        loop_count: 1,
        draw_flags: 0x600,
        owner: Some(object),
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_id, rx, ry, sub_x, sub_y, level,
        )
    };
    let anim = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world,
    )
    .ok()?;
    if hold && let Some(live) = substrate.anims.get_mut(anim) {
        live.hold_loops();
    }
    Some(anim)
}

/// Destroys a module-kept animation the engine has not destroyed yet.
pub(crate) fn destroy_held_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    anim: AnimId,
    rules: &RuleSet,
) {
    if substrate.anims.get(anim).is_some() {
        destroy_anim_with_context(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            anim,
            rules,
        );
    }
}

/// Whether a module's `IgnorePrerequisites` holds for `owner`.
pub(crate) fn ext_module_ignores_prerequisites(
    houses: &Houses,
    ext_modules: &ExtModules,
    owner: InternedId,
) -> bool {
    let held = &ext_modules.held.houses;
    !held.is_empty()
        && houses
            .index_of(owner)
            .and_then(|index| u32::try_from(index).ok())
            .is_some_and(|house| held.get(&house).is_some_and(|c| c.ignore_prerequisites))
}

impl ExtModules {
    /// Each house a module's `InstantProduction` holds for, by house array
    /// index, with its factory-kind bits.
    pub(crate) fn instant_production(&self) -> impl Iterator<Item = (usize, u8)> + '_ {
        self.held
            .houses
            .iter()
            .filter(|(_, c)| c.instant_production != 0)
            .map(|(&house, c)| (house as usize, c.instant_production))
    }
}

/// Whether a module's `AllowType` forbade `obj` to `owner`.
pub(crate) fn ext_module_forbids(
    houses: &Houses,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
    let forbidden = &ext_modules.held.forbidden;
    if forbidden.is_empty() {
        return false;
    }
    let house = houses
        .index_of(owner)
        .and_then(|index| u32::try_from(index).ok());
    match (house, rules.type_handle_in_category(obj.category, &obj.id)) {
        (Some(house), Some(handle)) => forbidden.contains(&(house, handle.0)),
        _ => false,
    }
}

impl Simulation {
    /// The module phase's reversions: each timed conversion whose time is
    /// up converts back, in object order. One that no longer converts (the
    /// object changed class meanwhile) is dropped.
    pub fn revert_ext_module_conversions(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if self.ext_modules.held.conversions.is_empty() {
            return;
        }
        let frame = self.session.binary_frame();
        for (object, original) in self.ext_modules.held.take_due(frame) {
            if !self.convert_techno_type(object, &original, rules, frame_effects) {
                log::info!(target: "ext_module", "timed Convert of {object} could not revert");
            }
        }
    }

    /// A Wasm module's `AttachAnim`: one pass of animation `index` on
    /// object `id`, as team script action 51 attaches one to each member.
    /// `frames` other than 0 keeps it looping that many frames for
    /// `origin`, or until `DetachAnim` when negative; a held animation of
    /// an object in limbo or fully cloaked waits unseen. `false` when the
    /// object is not alive, no more animations may be held, or the
    /// animation does not construct.
    pub fn attach_module_anim(
        &mut self,
        rules: &RuleSet,
        id: u64,
        index: i32,
        origin: super::ModuleSource,
        frames: i64,
    ) -> bool {
        let Some((target, status)) = self
            .substrate
            .entities
            .get_with_status(id)
            .filter(|(_, status)| status.is_object_alive())
        else {
            return false;
        };
        let held = frames != 0;
        if held && !self.ext_modules.held.can_hold_anim() {
            return false;
        }
        let anim = if held && held_anim_hidden(target, status) {
            None
        } else {
            let Some(anim) = self.spawn_module_anim(rules, id, index, held) else {
                return false;
            };
            Some(anim)
        };
        if held {
            let frame = self.session.binary_frame();
            self.ext_modules
                .held
                .hold_anim(anim, id, index, origin, frames, frame);
        }
        true
    }

    /// A Wasm module's `Convert`: object `id` becomes TechnoType
    /// `destination` through `Simulation::convert_techno_type` and stops
    /// any module push; `frames` > 0 converts it back that many frames
    /// later (`ActionHeld::note_conversion`). `false` when it has no type
    /// or does not convert.
    pub fn convert_for_module(
        &mut self,
        id: u64,
        destination: &TechnoTypeReference,
        frames: u32,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let original = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| crate::sim::world::entity_object_type(&self.interner, entity, rules))
            .map(|object| TechnoTypeReference {
                category: object.category,
                id: object.id.clone(),
            });
        let Some(original) = original else {
            return false;
        };
        if !self.convert_techno_type(id, destination, rules, frame_effects) {
            return false;
        }
        let frame = self.session.binary_frame();
        self.ext_modules
            .held
            .note_conversion(id, original, frames, frame);
        self.ext_modules.motions_mut().end_push(id);
        true
    }

    /// A Wasm module's `AllowType`: forbids TechnoType `type_id` to the
    /// house at array index `house`, or lifts this forbid, which CanBuild
    /// reads (`ext_module_forbids`).
    pub fn set_module_type_allowed(&mut self, house: u32, type_id: u32, allow: bool) {
        self.ext_modules.held.allow_type(house, type_id, allow);
    }

    /// Whether object `id` takes a Wasm module's `DoorOpen`: `Ok` for a war
    /// factory or a gate, `Unsupported` for other objects, `Gone` when there
    /// is no such object.
    pub fn module_door_answer(&self, id: u64, rules: &RuleSet) -> vera20k_wasm_ext_abi::Status {
        use vera20k_wasm_ext_abi::Status;
        let Some(entity) = self.substrate.entities.get(id) else {
            return Status::Gone;
        };
        let drawn = entity.category() == crate::map::entities::EntityCategory::Structure
            && crate::sim::world::entity_object_type(&self.interner, entity, rules)
                .is_some_and(|object| object.weapons_factory || object.gate);
        if drawn {
            Status::Ok
        } else {
            Status::Unsupported
        }
    }

    /// A Wasm module's `DoorOpen`: a war factory's or gate's door draws open
    /// (`Some(true)`) or shut until `None` lets it show its own state; the
    /// door and what it lets through run on. Other objects answer as
    /// [`Self::module_door_answer`] does.
    pub fn set_module_door(
        &mut self,
        id: u64,
        open: Option<bool>,
        rules: &RuleSet,
    ) -> vera20k_wasm_ext_abi::Status {
        let answer = self.module_door_answer(id, rules);
        if answer == vera20k_wasm_ext_abi::Status::Ok {
            self.ext_modules.held.hold_door(id, open);
        }
        answer
    }

    /// A Wasm module's production controls for the house at array index
    /// `house` (`IgnorePrerequisites`, `InstantProduction`). A change of
    /// `IgnorePrerequisites` asks for the house's tech-tree recheck
    /// (House+0x1FC), as the trainer's Tech All does, so its sidebar and
    /// superweapons follow at the late house step. `false` when there is no
    /// such house.
    pub fn set_module_house_controls(&mut self, house: u32, controls: HouseControls) -> bool {
        let Some(owner) = self.houses.order().get(house as usize).copied() else {
            return false;
        };
        let was = self
            .ext_modules
            .held
            .house_controls(house)
            .ignore_prerequisites;
        self.ext_modules.held.set_house_controls(house, controls);
        if was != controls.ignore_prerequisites {
            self.houses.request_house_tech_tree_recheck(owner);
        }
        true
    }

    /// `ImageOverride` as a whole: object `id` draws as TechnoType `image`,
    /// or as itself with `None` (`ActionHeld::set_image`); the draw finds
    /// the type by its interned name, and the atlas checks the new look.
    pub fn set_module_image(&mut self, id: u64, image: Option<String>) {
        if let Some(image) = image.as_deref() {
            self.interner.intern(image);
        }
        self.ext_modules.held.set_image(id, image);
        self.substrate.entities.note_look(id);
    }

    /// `AttachAnim`'s animation ([`spawn_attached_anim`]): one pass of
    /// animation `index` on object `id`, looping for the module when
    /// `held`. `None` when it does not construct.
    fn spawn_module_anim(
        &mut self,
        rules: &RuleSet,
        id: u64,
        index: i32,
        held: bool,
    ) -> Option<AnimId> {
        spawn_attached_anim(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            id,
            index,
            held,
        )
    }

    /// `DetachAnim`: destroys the animations `origin` keeps on object `id`,
    /// those of AnimType `anim_type` only unless it is -1
    /// (`ActionHeld::take_anims_of`).
    pub fn detach_module_anims(
        &mut self,
        id: u64,
        anim_type: i32,
        origin: super::ModuleSource,
        rules: &RuleSet,
    ) {
        let taken = self.ext_modules.held.take_anims_of(id, anim_type, origin);
        for anim in taken {
            destroy_held_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                anim,
                rules,
            );
        }
    }
}
