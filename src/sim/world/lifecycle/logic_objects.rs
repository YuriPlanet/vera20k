//! Logic-vector membership and non-entity objects: object classification,
//! Logic register/unregister, anim, particle, terrain, projectile and wave
//! registration and retirement.

use crate::rules::ruleset::RuleSet;
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::display_layers::DisplayLayer;
use crate::sim::world::substrate::{DeferredDeleteTicket, ObjectKind};
use crate::sim::world::{ObjectSubstrate, Simulation};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::UninitContext;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::sound_ini::SoundReference;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::submit_anim_display;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DeferredDeleteQueue;
use crate::sim::world::FrameChannel;
use crate::sim::world::LogicVector;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::alpha_shape::AlphaShapes;
use crate::sim::world::alpha_shape::unlimbo_alpha_shape;
use crate::sim::world::client_world;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::object_sound::detach_custom_sound;
use crate::sim::world::object_sound::object_sound_conceal;
use crate::sim::world::sim_navigation_rebuild::finish_terrain_navigation_changes;
use crate::sim::world::sim_navigation_rebuild::publish_recalculated_cells;
use crate::sim::world::spotlight::SpotlightStore;

/// The kind of the object `stable_id` names, or `None` when no store
/// holds it. Object IDs are unique across stores, so the probe order is
/// only a cost: entities and anims first, as most Logic slots are; then
/// the store the Logic list noted at the id's registration (a bullet's
/// every visit, and its retirement until it leaves Logic, ask here);
/// then the other stores in [`ObjectKind::ALL`]'s order, with particles
/// last, as finding one walks the systems. VERA-only: gamemd's objects
/// carry their class in their vtable.
pub(crate) fn classify_object(
    logic: &LogicVector,
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> Option<ObjectKind> {
    const COMMON: [ObjectKind; 2] = [ObjectKind::Entity, ObjectKind::Anim];
    let holds = |kind| {
        object_store_holds(
            entities,
            anims,
            voxel_anims,
            spotlights,
            particle_systems,
            terrain_objects,
            projectiles,
            waves,
            smudge_grid,
            kind,
            stable_id,
        )
    };
    if let Some(kind) = COMMON.into_iter().find(|&kind| holds(kind)) {
        return Some(kind);
    }
    if let Some(kind) = logic.kind_of(stable_id)
        && holds(kind)
    {
        return Some(kind);
    }
    ObjectKind::ALL
        .into_iter()
        .filter(|kind| !COMMON.contains(kind))
        .find(|&kind| holds(kind))
}

/// Whether `kind`'s store holds `stable_id`.
pub(in crate::sim::world) fn object_store_holds(
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    kind: ObjectKind,
    stable_id: u64,
) -> bool {
    match kind {
        ObjectKind::Entity => entities.contains(stable_id),
        ObjectKind::Anim => anims.contains_key(stable_id),
        ObjectKind::VoxelAnim => voxel_anims.contains_key(stable_id),
        ObjectKind::Spotlight => spotlights.contains_key(stable_id),
        ObjectKind::ParticleSystem => particle_systems.contains_key(stable_id),
        ObjectKind::Terrain => terrain_objects.objects().contains_key(&stable_id),
        ObjectKind::Projectile => projectiles.get(stable_id).is_some(),
        ObjectKind::Wave => waves.get(stable_id).is_some(),
        ObjectKind::Smudge => smudge_grid
            .and_then(|grid| grid.object(stable_id))
            .is_some(),
        ObjectKind::Particle => particle_systems.particle(stable_id).is_some(),
    }
}

/// Read the per-object `in_logic_vector` membership flag for a classified
/// object. The flag lives on the object in its own store; this is the
/// single dispatch the registration/removal contract reads through.
/// For a Techno, `Object+0x98`: RegisterObject sets it (`0x0055BAC6`).
pub(in crate::sim::world) fn logic_membership_flag(
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    stable_id: u64,
    kind: ObjectKind,
) -> bool {
    match kind {
        ObjectKind::Spotlight => spotlights
            .get(stable_id)
            .is_some_and(|l| l.in_logic_vector()),
        ObjectKind::Smudge | ObjectKind::Particle => false,
        ObjectKind::Anim => anims
            .get(stable_id)
            .is_some_and(|anim| anim.in_logic_vector()),
        ObjectKind::VoxelAnim => voxel_anims
            .get(stable_id)
            .is_some_and(|debris| debris.in_logic_vector()),
        ObjectKind::ParticleSystem => particle_systems
            .get(stable_id)
            .is_some_and(|system| system.in_logic_vector()),
        ObjectKind::Terrain => terrain_objects
            .objects()
            .get(&stable_id)
            .is_some_and(|terrain| terrain.in_logic_vector()),
        ObjectKind::Projectile => projectiles
            .get(stable_id)
            .is_some_and(|projectile| projectile.in_logic_vector()),
        ObjectKind::Wave => waves
            .get(stable_id)
            .is_some_and(|wave| wave.in_logic_vector()),
        ObjectKind::Entity => entities
            .get(stable_id)
            .is_some_and(|entity| entity.seldom.in_logic_vector.is_member()),
    }
}

impl Simulation {
    /// Write the per-object `in_logic_vector` membership flag for a classified
    /// object. The single dispatch the registration/removal contract repairs
    /// the flag through. For a Techno it is RegisterObject's set (`0x0055BAC6`)
    /// or UnregisterObject's clear (`0x0055BB27`).
    pub(in crate::sim::world) fn set_logic_membership_flag(
        terrain_objects: &mut TerrainObjectStore,
        substrate: &mut ObjectSubstrate,
        projectiles: &mut ProjectileStore,
        waves: &mut WaveStore,
        stable_id: u64,
        kind: ObjectKind,
        member: bool,
    ) {
        match kind {
            ObjectKind::Spotlight => {
                if let Some(l) = substrate.spotlights.get_mut(stable_id) {
                    l.mark_logic_membership(member);
                }
            }
            ObjectKind::Smudge | ObjectKind::Particle => {
                assert!(!member, "{kind:?} {stable_id} never joins Logic");
            }
            ObjectKind::Anim => {
                if let Some(anim) = substrate.anims.get_mut(stable_id) {
                    anim.mark_logic_membership(member);
                }
            }
            ObjectKind::VoxelAnim => {
                if let Some(debris) = substrate.voxel_anims.get_mut(stable_id) {
                    debris.mark_logic_membership(member);
                }
            }
            ObjectKind::ParticleSystem => {
                if let Some(system) = substrate.particle_systems.get_mut(stable_id) {
                    system.mark_logic_membership(member);
                }
            }
            ObjectKind::Terrain => {
                terrain_objects.set_logic_membership(stable_id, member);
            }
            ObjectKind::Projectile => {
                if let Some(projectile) = projectiles.get_mut(stable_id) {
                    projectile.mark_logic_membership(member);
                }
            }
            ObjectKind::Wave => {
                if let Some(wave) = waves.get_mut(stable_id) {
                    wave.mark_logic_membership(member);
                }
            }
            ObjectKind::Entity => {
                if let Some(entity) = substrate.entities.get_mut(stable_id) {
                    entity.seldom.in_logic_vector.mark(member);
                }
            }
        }
    }
}

/// gamemd-derived: active YR `LogicClass__RegisterObject @ 0x0055BAA0`
/// gates on the object's membership flag, appends at the live tail, then
/// sets the flag only after insertion succeeds.
pub(super) fn register_logic_object(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let kind = classify_object(
        &substrate.logic,
        &substrate.entities,
        &substrate.anims,
        &substrate.voxel_anims,
        &substrate.spotlights,
        &substrate.particle_systems,
        &*terrain_objects,
        &*projectiles,
        &*waves,
        smudge_grid,
        stable_id,
    );
    if let Some(kind) = kind
        && logic_membership_flag(
            &substrate.entities,
            &substrate.anims,
            &substrate.voxel_anims,
            &substrate.spotlights,
            &substrate.particle_systems,
            &*terrain_objects,
            &*projectiles,
            &*waves,
            stable_id,
            kind,
        )
    {
        return true;
    }
    let Some(kind) = kind else {
        return false;
    };
    if !kind.joins_logic() {
        return false;
    }
    let entity_slot = if kind == ObjectKind::Entity {
        substrate.entities.slot_of(stable_id)
    } else {
        None
    };
    if substrate
        .logic
        .try_push_with_slot(stable_id, kind, entity_slot)
        .is_err()
    {
        return false;
    }
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(lifecycle_test_events, LifecycleTestEvent::LogicAppended);
    Simulation::set_logic_membership_flag(
        &mut *terrain_objects,
        &mut *substrate,
        &mut *projectiles,
        &mut *waves,
        stable_id,
        kind,
        true,
    );
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        lifecycle_test_events,
        LifecycleTestEvent::LogicMembershipSet,
    );
    true
}

/// gamemd-derived: active YR `LogicClass__UnregisterObject @ 0x0055BAE0`
/// gates removal on the object's membership flag, performs the first-match
/// stable erase, then repairs that flag.
pub(super) fn unregister_logic_object(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    let Some(kind) = classify_object(
        &substrate.logic,
        &substrate.entities,
        &substrate.anims,
        &substrate.voxel_anims,
        &substrate.spotlights,
        &substrate.particle_systems,
        &*terrain_objects,
        &*projectiles,
        &*waves,
        smudge_grid,
        stable_id,
    ) else {
        return false;
    };
    if !logic_membership_flag(
        &substrate.entities,
        &substrate.anims,
        &substrate.voxel_anims,
        &substrate.spotlights,
        &substrate.particle_systems,
        &*terrain_objects,
        &*projectiles,
        &*waves,
        stable_id,
        kind,
    ) {
        return false;
    }
    let _ = substrate.logic.remove_first(stable_id);
    Simulation::set_logic_membership_flag(
        &mut *terrain_objects,
        &mut *substrate,
        &mut *projectiles,
        &mut *waves,
        stable_id,
        kind,
        false,
    );
    true
}

impl Simulation {
    /// Phobos `TerrainClass_FireOut_Crumbling`/`TakeDamage_NowDead_Add`
    /// (`0x71C6EE`/`0x71BB2C`): keep the zero-health object in Logic, play
    /// `CrumblingSound` once and let `tick_terrain_object_ai` run the native
    /// two-frame Stage timer to `Frames / 2`.
    pub(crate) fn begin_terrain_crumbling(&mut self, stable_id: u64, rules: &RuleSet) -> bool {
        let now = self.session.binary_frame() as i32;
        let Some((type_ref, coordinate)) =
            self.terrain_objects
                .object_mut(stable_id)
                .and_then(|terrain| {
                    terrain
                        .begin_crumbling(now)
                        .then(|| (terrain.type_ref(), terrain.world_coord()))
                })
        else {
            return false;
        };
        let registered = self.register_logic_object_for_crumbling(stable_id);
        if !registered {
            return false;
        }
        if let Some(terrain_type) =
            rules.terrain_object_type_case_insensitive(self.interner.resolve(type_ref))
            && let Some(sound) = terrain_type.crumbling_sound()
        {
            self.sound_events
                .emit(crate::sim::world::SimSoundEvent::voc_at_world_coord(
                    rules.sound_name(sound),
                    coordinate.into(),
                ));
        }
        true
    }

    fn register_logic_object_for_crumbling(&mut self, stable_id: u64) -> bool {
        register_logic_object(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        )
    }

    /// Test-only access to the exact LogicVector helper ordering. Returns the
    /// dispatch outcome so order/gate tests can assert it directly.
    #[cfg(any(test, feature = "test-support"))]
    pub fn register_live_object(&mut self, stable_id: u64) -> bool {
        register_live_object(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        )
    }
}

/// Test-only access to the exact LogicVector helper ordering. Returns the
/// dispatch outcome so order/gate tests can assert it directly.
#[cfg(any(test, feature = "test-support"))]
pub fn register_live_object(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    register_logic_object(
        substrate,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

/// Test-only access to the exact LogicVector helper ordering. Returns the
/// dispatch outcome so order/gate tests can assert it directly.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn unregister_live_object(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    unregister_logic_object(
        substrate,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

impl Simulation {
    /// Reveal, leaving out the Display submit when `submit` is false: the
    /// constructor's attach submits the Anim before anything reads Display
    /// (`spawn_anim_at_world_with_constructor`).
    #[cfg(test)]
    pub(crate) fn reveal_anim(&mut self, stable_id: u64, rules: &RuleSet, submit: bool) -> bool {
        reveal_anim(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.map.resolved_terrain.as_ref(),
            self.map.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            stable_id,
            rules,
            submit,
        )
    }
}

/// Reveal, leaving out the Display submit when `submit` is false: the
/// constructor's attach submits the Anim before anything reads Display
/// (`spawn_anim_at_world_with_constructor`).
pub(crate) fn reveal_anim(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    rules: &RuleSet,
    submit: bool,
) -> bool {
    // A physically retained Destroy/UnInit object has already left Logic
    // and Display. Its independent19B byte can still be zero, so it cannot
    // be resurrected through Reveal before the common deferred drain.
    if substrate.pending_delete.contains_object(&stable_id)
        || substrate.anims.local_delete_queued(stable_id)
        || !substrate
            .anims
            .get(stable_id)
            .is_some_and(|anim| !anim.runtime().inactive)
    {
        return false;
    }
    substrate.mark_anim_display(stable_id, true);
    if submit {
        submit_anim_display(substrate, interner, stable_id, rules);
    }
    // `ObjectClass::Unlimbo @ 0x005F4EC0` leaves an object with id -2 out
    // of Logic in LAN and online games: the local list runs it instead
    // (`FrameStep::LocalAnims`).
    let registered = !crate::sim::anim_class::is_local_anim_id(stable_id)
        && register_logic_object(
            substrate,
            terrain_objects,
            lifecycle_test_events,
            projectiles,
            waves,
            smudge_grid,
            stable_id,
        );
    // The glow block (`0x005F5045`) follows either way.
    unlimbo_alpha_shape(
        &substrate.entities,
        &substrate.anims,
        &substrate.voxel_anims,
        &substrate.particle_systems,
        interner,
        &*terrain_objects,
        &*projectiles,
        terrain,
        alpha_shapes,
        stable_id,
        ObjectKind::Anim,
        rules,
    );
    registered
}

pub(crate) fn conceal_anim(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    // `AnimClass::Limbo` clears `Map[PositionCoord].IsAnimAttached` only for
    // an `IsVeins` type. The flag is one bit on the cell, so any such
    // animation leaving clears it even when another vein attack remains.
    if let Some(anim) = substrate.anims.get(stable_id)
        && anim.runtime().is_veins
    {
        let cell = (
            crate::util::lepton::lepton_to_cell_packed(anim.world_coord().x) as u16,
            crate::util::lepton::lepton_to_cell_packed(anim.world_coord().y) as u16,
        );
        terrain_objects.detach_vein_anim(cell);
    }
    substrate.display.remove(stable_id);
    substrate.anims.conceal_presentation(stable_id);
    substrate.mark_anim_display(stable_id, false);
    unregister_logic_object(
        substrate,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

/// The BuildingLight constructor435820 explicitly joins the shared Logic owner.
pub(in crate::sim::world) fn register_spotlight_logic(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    id: u64,
) {
    register_logic_object(
        substrate,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        waves,
        smudge_grid,
        id,
    );
}

pub(in crate::sim::world) fn conceal_spotlight_logic(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    id: u64,
) {
    substrate.display.remove(id);
    unregister_logic_object(
        substrate,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        id,
    );
}

impl Simulation {
    /// `ObjectClass::Unlimbo` inside `VoxelAnimClass::Constructor @ 0x007493B0`
    /// reveals the piece, which is what puts it in the LogicClass vector.
    #[cfg(test)]
    pub(crate) fn reveal_voxel_anim(&mut self, stable_id: u64) -> bool {
        reveal_voxel_anim(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        )
    }
}

/// `ObjectClass::Unlimbo` inside `VoxelAnimClass::Constructor @ 0x007493B0`
/// reveals the piece, which is what puts it in the LogicClass vector.
pub(crate) fn reveal_voxel_anim(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    let Some(piece) = substrate.voxel_anims.get_mut(stable_id) else {
        return false;
    };
    if !piece.lifecycle().object_alive() {
        return false;
    }
    // ObjectUnlimbo5F4F4E / Mark5F58F7 update the base bytes even
    // though Voxel OccupyList74AB40 returns null: no Cell insertion.
    piece.lifecycle_mut().in_limbo = false;
    piece.lifecycle_mut().admit_mark_down();
    // VoxelAnim VT7F6318+78 ->74A960: always Air.
    Simulation::submit_object_display(&mut *substrate, stable_id, DisplayLayer::AIR);
    register_logic_object(
        substrate,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

impl Simulation {
    #[cfg(test)]
    pub(crate) fn reveal_particle_system(&mut self, stable_id: u64) -> bool {
        reveal_particle_system(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        )
    }
}

pub(crate) fn reveal_particle_system(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    if !substrate.particle_systems.contains_key(stable_id) {
        return false;
    }
    // ParticleSystem VT7EFB9C+78 ->62FE80: always Ground.
    // RESIDUAL: ObjectUnlimbo refuses the empty coordinate
    // (`0x005F4ECD..0x005F4EEF`), so gamemd leaves a system built at
    // 0,0,0 in Limbo; VERA reveals it. No producer builds one there.
    Simulation::submit_object_display(&mut *substrate, stable_id, DisplayLayer::GROUND);
    register_logic_object(
        substrate,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

pub(crate) fn conceal_particle_system(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    substrate.display.remove(stable_id);
    unregister_logic_object(
        substrate,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

impl Simulation {
    /// Particle62BB0E calls ObjectUnlimbo5F4EC0; GetLayer62D770 returns
    /// AIR (3), so Display4A9720 reaches the existing append owner5519B0.
    /// A particle is owned by its system and never joins global Logic. A
    /// presentation particle takes no Display slot: the picture draws it at
    /// its `presentation_order` (`Simulation::picture_draw_order`).
    pub(crate) fn reveal_particle(substrate: &mut ObjectSubstrate, stable_id: u64) {
        if crate::sim::particles::is_presented_particle_id(stable_id) {
            return;
        }
        Self::submit_object_display(substrate, stable_id, DisplayLayer::AIR);
    }
}

/// Spark62ED2C (and the other System AI cleanup callers) invokes the
/// Particle's inherited ObjectUnInit5F65F0. Transfer the unique body
/// first, then use that common lifecycle entry; it owns expiry, Limbo,
/// Alive and the one B0F698 queue. Physical destruction waits for725C70.
/// Source and executed queue controls: procedural_drawing_oracle/welding.
/// The UnInit is left for the world caller, which applies it before the
/// next child.
pub(crate) fn retire_particle(
    call_follow_ups: &mut CallFollowUps,
    particle_systems: &mut ParticleSystemStore,
    particle: crate::sim::particles::Particle,
) {
    // A presentation particle ends here: nothing lists it, and no
    // Display or pending-delete slot holds it.
    if crate::sim::particles::is_presented_particle_id(particle.stable_id()) {
        return;
    }
    let id = particle_systems.retain_detached_particle(particle);
    call_follow_ups.push(crate::sim::world::CallFollowUp::Teardown(
        crate::sim::world::Teardown::UnInit { id, effects: false },
    ));
}

impl Simulation {
    pub(crate) fn register_terrain_object(&mut self, stable_id: u64, rules: &RuleSet) -> bool {
        register_terrain_object(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &self.session,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.map.resolved_terrain.as_ref(),
            self.map.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            stable_id,
            rules,
        )
    }
}

pub(crate) fn register_terrain_object(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(terrain) = terrain_objects
        .get(stable_id)
        .filter(|terrain| terrain.is_live())
    else {
        return false;
    };
    let joins_logic = rules
        .terrain_object_type_case_insensitive(interner.resolve(terrain.type_ref()))
        .is_some_and(|terrain_type| {
            terrain.joins_logic_on_unlimbo(terrain_type, session.rule_policy(), rules.ares_form())
        });
    // Terrain ctor71BC76 reveals at the retained type-adjusted coordinate;
    // Object5F4260 selects Ground even on elevated cells.
    Simulation::submit_object_display(&mut *substrate, stable_id, DisplayLayer::GROUND);
    // ObjectUnlimbo5F4FE2 submits Display before the independent Logic
    // admission5F4FEF..5F5040; ordinary trees still complete Unlimbo.
    if joins_logic {
        register_logic_object(
            substrate,
            terrain_objects,
            lifecycle_test_events,
            projectiles,
            waves,
            smudge_grid,
            stable_id,
        );
    }
    unlimbo_alpha_shape(
        &substrate.entities,
        &substrate.anims,
        &substrate.voxel_anims,
        &substrate.particle_systems,
        interner,
        &*terrain_objects,
        &*projectiles,
        resolved_terrain,
        alpha_shapes,
        stable_id,
        ObjectKind::Terrain,
        rules,
    );
    true
}

/// Pickup reads the current Type cache, not construction-time instance
/// state: TerrainTypeLoad71E22D can bind a formerly null Occupy_List.
/// Resource-free synthetic callers retain their explicit legacy policy.
fn terrain_occupied_offsets(
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    stable_id: u64,
    rules: &RuleSet,
) -> Vec<(i16, i16)> {
    terrain_objects
        .get(stable_id)
        .and_then(|terrain| {
            rules.terrain_object_type_case_insensitive(interner.resolve(terrain.type_ref()))
        })
        .map_or_else(
            || vec![(0, 0)],
            |terrain_type| {
                terrain_type
                    .occupied_cell_offsets()
                    .expect("Terrain footprint admitted at construction or saved load")
            },
        )
}

impl Simulation {
    pub fn register_projectile(&mut self, stable_id: u64, flat: bool) -> bool {
        register_projectile(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
            flat,
        )
    }
}

pub fn register_projectile(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
    flat: bool,
) -> bool {
    if projectiles.get(stable_id).is_none() {
        return false;
    }
    // Bullet Fire468B6D ->Submit; GetLayer468B90 reads type+2F7.
    let layer = if flat {
        DisplayLayer::SURFACE
    } else {
        DisplayLayer::AIR
    };
    Simulation::submit_object_display(&mut *substrate, stable_id, layer);
    register_logic_object(
        substrate,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

pub(crate) fn register_wave(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    if waves.get(stable_id).is_none() {
        return false;
    }
    // Wave VT7F6BF4+78 ->75F890: always Air; Submit at75F952.
    Simulation::submit_object_display(&mut *substrate, stable_id, DisplayLayer::AIR);
    register_logic_object(
        substrate,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

pub(crate) fn unregister_non_entity_object(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    substrate.display.remove(stable_id);
    unregister_logic_object(
        substrate,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}

/// What TerrainLimbo71C930 read before ObjectLimbo's expiry callback
/// ([`begin_terrain_limbo`]), for the rest of it
/// ([`finish_terrain_limbo`]).
#[derive(Debug, Clone, Copy)]
pub(super) struct TerrainLimbo {
    /// The retained cell the navigation suffix recalculates.
    cell: (u16, u16),
    /// Whether the object was live, so ObjectLimbo5F4D30 runs its body: the
    /// expiry callback (`0x005F4D61`), which the caller makes, and the rest.
    pub(super) was_live: bool,
}

/// The start of TerrainLimbo71C930: the object's retained cell and whether
/// it was live, and for a live object TerrainLimbo71C937..71C9F8, which
/// precedes ObjectLimbo's expiry callback and Mark(UP); `None` when no
/// Terrain holds `stable_id`. The caller announces a live object's expiry
/// (ObjectLimbo5F4D61, [`Simulation::notify_pointer_expired`]), then
/// finishes the Limbo ([`finish_terrain_limbo`]).
#[must_use = "a live one owes notify_pointer_expired; then finish_terrain_limbo"]
pub(super) fn begin_terrain_limbo(
    terrain_objects: &TerrainObjectStore,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
) -> Option<TerrainLimbo> {
    let terrain = terrain_objects.get(stable_id)?;
    let cell = terrain.cell();
    let was_live = terrain.is_live();
    if was_live {
        terrain.limbo_prefix(raw_cell_occupation, resolved_terrain);
    }
    Some(TerrainLimbo { cell, was_live })
}

/// TerrainLimbo71C930 -> ObjectLimbo5F4D30 after [`begin_terrain_limbo`]
/// and, for a live object, the expiry callback its caller made: Mark(UP),
/// Display removal, ambient hard-stop5F4D81, custom detach5F4D89, Logic
/// removal5F4DD3, then Limbo flags. The Terrain-specific navigation
/// suffix follows, live or not.
pub(super) fn finish_terrain_limbo(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    super_weapons: &SuperWeapons,
    stable_id: u64,
    limbo: TerrainLimbo,
    mut context: UninitContext<'_>,
) {
    let TerrainLimbo { cell, was_live } = limbo;
    if was_live {
        let occupied_offsets =
            terrain_occupied_offsets(interner, terrain_objects, stable_id, context.rules());
        let recalculated = terrain_objects
            .begin_limbo(
                stable_id,
                &mut substrate.raw_cell_occupation,
                map.resolved_terrain.as_mut(),
                &occupied_offsets,
            )
            .expect("live Terrain enters PickUp");
        // MapPickUp5688EB/568911 Recalc each visited recipient. The
        // TerrainLimbo71CA23..65 source-only zone/radar suffix is below,
        // once after ObjectLimbo, never replayed for footprint cells.
        publish_recalculated_cells(
            playfield_bounds,
            &substrate.entities,
            interner,
            &mut map.zone_grid,
            &mut map.path_grid,
            &mut map.structure_navigation_cells,
            map.resolved_terrain.as_ref(),
            map.bridge_state.as_ref(),
            map.overlay_grid.as_ref(),
            context.rules(),
            &recalculated,
        );
        substrate.display.remove(stable_id);
        object_sound_conceal(
            &substrate.entities,
            interner,
            terrain_objects,
            sounds,
            object_custom_sounds,
            stable_id,
            context.rules(),
        );
        let rules = context.rules();
        context.effects().flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    map.resolved_terrain.as_ref(),
                    &substrate.entities,
                    sounds,
                    super_weapons,
                )
            },
            rules,
        );
        unregister_logic_object(
            substrate,
            terrain_objects,
            projectiles,
            waves,
            map.smudge_grid.as_ref(),
            stable_id,
        );
        terrain_objects.finish_limbo(stable_id);
    }
    finish_terrain_navigation_changes(
        playfield_bounds,
        &substrate.entities,
        interner,
        object_placement_scope.depth(),
        &mut map.zone_grid,
        &mut map.path_grid,
        &mut map.structure_navigation_cells,
        map.resolved_terrain.as_ref(),
        map.bridge_state.as_ref(),
        &mut map.overlay_grid,
        dirty_cells,
        context.rules(),
        &[cell],
    );
}

impl Simulation {
    /// Terminal Terrain/Bullet/Wave objects leave Logic immediately but retain
    /// their physical store identity until the common late delete drain.
    ///
    /// gamemd-derived: active YR `DrainDeferredFinalizationQueue @ 0x00725C70`
    /// performs scalar destruction/freeing only after the frame commit.
    pub fn retire_non_entity_object(
        &mut self,
        stable_id: u64,
        mut context: UninitContext<'_>,
    ) -> bool {
        let represented = matches!(
            classify_object(
                &self.substrate.logic,
                &self.substrate.entities,
                &self.substrate.anims,
                &self.substrate.voxel_anims,
                &self.substrate.spotlights,
                &self.substrate.particle_systems,
                &self.terrain_objects,
                &self.projectiles,
                &self.waves,
                self.map.smudge_grid.as_ref(),
                stable_id
            ),
            Some(ObjectKind::Terrain | ObjectKind::Projectile | ObjectKind::Wave)
        );
        if !represented {
            return false;
        }
        if self
            .terrain_objects
            .get(stable_id)
            .is_some_and(|terrain| terrain.object_alive())
        {
            // ObjectUnInit5F6616 and ObjectLimbo5F4D61 announce while this
            // instance is retained. TerrainLimbo71C930 unlinks only its ID;
            // a successor keeps its own Logic/Display, Stage and cell query.
            self.notify_pointer_expired(stable_id, context.reborrow());
            if let Some(limbo) = begin_terrain_limbo(
                &self.terrain_objects,
                &mut self.substrate.raw_cell_occupation,
                self.map.resolved_terrain.as_ref(),
                stable_id,
            ) {
                if limbo.was_live {
                    self.notify_pointer_expired(stable_id, context.reborrow());
                }
                finish_terrain_limbo(
                    self.playfield_bounds(),
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.session,
                    &self.object_placement_scope,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &self.object_custom_sounds,
                    &self.houses,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &self.super_weapons,
                    stable_id,
                    limbo,
                    context.reborrow(),
                );
            }
            self.terrain_objects.finish_uninit(stable_id);
        }
        if classify_object(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        ) == Some(ObjectKind::Projectile)
        {
            // `ObjectClass::UnInit @ 0x005F65F0` broadcasts the bullet's
            // expiry before it leaves Logic; an anim riding it ends
            // (`AnimClass::PointerExpired @ 0x00425150`, `+0x17C`).
            self.notify_pointer_expired(stable_id, context.reborrow());
            // ObjectLimbo5F4D61 repeats DetachAll before removing the fired
            // Bullet's membership. The later scalar destructor repeats once.
            self.notify_pointer_expired(stable_id, context);
        }
        if classify_object(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        ) != Some(ObjectKind::Terrain)
        {
            detach_custom_sound(
                &mut self.sound_events,
                &self.object_custom_sounds,
                stable_id,
            );
        }
        let _ = unregister_non_entity_object(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.projectiles,
            &mut self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        );
        self.substrate.pending_delete.queue_object(stable_id);
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::PendingDeleteQueued { stable_id },
        );
        true
    }

    /// Ordinary Terrain71B920 lethal tail: DetachAll, ObjectUnInit and
    /// ObjectLimbo each announce expiry while the retained object is still
    /// readable and marked. Only then may TerrainLimbo unlink its cell.
    pub(crate) fn terrain_lethal_uninit(
        &mut self,
        lethal: crate::sim::terrain_object::TerrainLethalDamage,
        finalizing: &mut std::collections::BTreeSet<u64>,
        mut context: UninitContext<'_>,
    ) -> bool {
        if !finalizing.contains(&lethal.stable_id) {
            return false;
        }
        // Phobos `TerrainTypeExt::PlayDestroyEffects` runs from the lethal
        // `TerrainClass::Take_Damage` arm (`0x0071BB2C`) while the object and
        // its type are still retained, before the UnInit announcements below.
        let destroy_effect = self.terrain_objects.get(lethal.stable_id).map(|terrain| {
            let coord = terrain.world_coord();
            (
                self.interner.resolve(terrain.type_ref()).to_string(),
                crate::sim::anim_class::AnimWorldCoord {
                    x: coord.x,
                    y: coord.y,
                    z: coord.z,
                },
            )
        });
        if let Some((type_name, coord)) = destroy_effect {
            let object_placement_scope_depth = self.object_placement_scope_depth();
            crate::sim::combat::destruction_effects::play_terrain_destroy_effects(
                object_placement_scope_depth,
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &self.receiver_fixture,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &self.effect_anims,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                context.rules(),
                &type_name,
                coord,
            );
        }
        // 71BB69->5F5311 precedes ordinary UnInit's5F6616/5F4D61.
        // Repeated announcements do not rematch a repaired Bullet.
        self.notify_pointer_expired(lethal.stable_id, context.reborrow());
        let finalized = self
            .terrain_objects
            .get(lethal.stable_id)
            .is_some_and(|terrain| terrain.object_alive());
        if finalized {
            let retired = self.retire_non_entity_object(lethal.stable_id, context);
            debug_assert!(retired);
        }
        finalizing.remove(&lethal.stable_id);
        finalized
    }
}

/// COM Release46AFF0 -> scalar Bullet destructor46B5C0 for a temporary
/// never-Fired Bullet. Its Limbo early-return performs no registration
/// changes; destruction still uses the common observer/cleanup owner,
/// left for the world caller
/// ([`Teardown::DestroyBullet`](crate::sim::world::Teardown::DestroyBullet)), which
/// applies it before the next constructor.
pub(crate) fn destroy_unfired_projectile(
    display: &DisplayLayers,
    call_follow_ups: &mut CallFollowUps,
    pending_delete: &mut DeferredDeleteQueue,
    projectiles: &ProjectileStore,
    id: u64,
) {
    let Some(bullet) = projectiles.get(id) else {
        return;
    };
    assert!(
        !bullet.in_logic_vector() && display.layer_of(id).is_none(),
        "temporary Bullet {id} must not be Fired before direct destruction"
    );
    pending_delete.remove(DeferredDeleteTicket::Object(id));
    call_follow_ups.push(crate::sim::world::CallFollowUp::Teardown(
        crate::sim::world::Teardown::DestroyBullet { id },
    ));
}

/// Open-topped cargo entry hides the passenger but then directly restores
/// its active membership. This is deliberately not Reveal: the passenger
/// remains limbo/unmarked while its AI stays in the live object order.
pub(crate) fn register_open_topped_passenger(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    if !substrate.entities.contains(stable_id) {
        return false;
    }
    register_logic_object(
        substrate,
        terrain_objects,
        lifecycle_test_events,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    )
}
