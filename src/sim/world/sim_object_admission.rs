//! `Simulation` object admission: projectile, bullet-scheme and wave
//! construction, logic-membership and lifecycle consistency checks, the live
//! object walk, and debris voxel admission.

use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::ProjectileStore;

use super::FrameEffects;
use super::LifecycleOutput;
#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::ObjectKind;
use super::ObjectSubstrate;
use super::Simulation;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_firestorm::ares_inviso_firestorm;
use crate::sim::combat::ares_inviso_obstacle;
use crate::sim::combat::ares_shrapnel_flak_placement;
#[cfg(debug_assertions)]
use crate::sim::movement::foot_mark::foot_mark_cell;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::particles::spawn::spawn_particle_system;
#[cfg(debug_assertions)]
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::alpha_shape::unlimbo_alpha_shape;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::register_projectile;
use crate::sim::world::lifecycle::register_wave;
use crate::sim::world::lifecycle::reveal_voxel_anim;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::trace_lifecycle_for_test;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;

/// How many Logic slots ahead of the turn it runs the live object walk asks
/// the processor for an object's record (`util::prefetch`; sim-scale, results
/// unchanged). In sim-bench's 20,000-unit battle on an Apple M4 a turn takes
/// one to two microseconds and main memory answers in about a tenth of one,
/// so one slot would do for turns that all run; four leaves room for the
/// sleepers and effects between them, and holds 9 KB of a 128 KB first-level
/// cache. Two builds started together took 2.7% less simulation-thread time
/// with it than without; distances of 2, 8 and 16 measured within noise of 4.
/// The phased pass's serial loops (Phase 1's deferred visits, the deferred
/// movers and Phase 3's serial visits) ask as many turns ahead, all of which
/// run; the distance was not measured there.
pub(super) const WARM_AHEAD: usize = 4;

impl Simulation {
    /// CreateBullet46B050 without Fire: consumes one native constructor ID,
    /// retains the independent construction fields and joins Object expiry
    /// listeners through the existing store, but not Logic or Display.
    #[cfg(test)]
    pub(crate) fn construct_projectile(
        &mut self,
        source: u64,
        target: crate::sim::projectile::ProjectileTarget,
        payload: crate::sim::projectile::ProjectilePayload,
        rules: &RuleSet,
    ) -> u64 {
        construct_projectile(
            &mut self.substrate,
            &self.interner,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &self.houses,
            self.session.binary_frame(),
            source,
            target,
            payload,
            rules,
        )
    }
}

/// CreateBullet46B050 without Fire: consumes one native constructor ID,
/// retains the independent construction fields and joins Object expiry
/// listeners through the existing store, but not Logic or Display.
pub(crate) fn construct_projectile(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    houses: &crate::sim::houses::Houses,
    binary_frame: u32,
    source: u64,
    target: crate::sim::projectile::ProjectileTarget,
    payload: crate::sim::projectile::ProjectilePayload,
    rules: &RuleSet,
) -> u64 {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    let native_id = crate::sim::native_identity::NativeUniqueIdCursor::assign_runtime(
        &mut *native_unique_ids_slot,
    );
    let id = substrate.allocate_stable_id();
    projectiles.construct(id, native_id, binary_frame, source, target, payload);
    crate::sim::world::Simulation::construct_bullet_scheme(
        interner,
        &*substrate,
        houses,
        &mut *projectiles,
        id,
        rules,
    );
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        lifecycle_test_events,
        LifecycleTestEvent::UnfiredProjectileConstructed {
            stable_id: id,
            native_id,
            source_id: source,
            target,
            payload,
            position: projectiles.get(id).expect("constructed Bullet").position(),
            in_logic: substrate.logic.contains(id),
            in_display: substrate.display.layer_of(id).is_some(),
        },
    );
    id
}

/// Leaves a Wasm module's `ProjectileIncoming` (RFC 0001 appendix 4.3)
/// for the world caller: bullet `id` of `source` was admitted at `target`.
pub(crate) fn announce_incoming(
    call_follow_ups: &mut crate::sim::world::CallFollowUps,
    trigger_runtime: &crate::sim::trigger_runtime::TriggerRuntime,
    id: u64,
    target: crate::sim::projectile::ProjectileTarget,
    source: u64,
) {
    if let crate::sim::projectile::ProjectileTarget::Entity(target) = target
        && trigger_runtime.module_listens(vera20k_wasm_ext_abi::triggers::EVENT_PROJECTILE_INCOMING)
    {
        call_follow_ups.push(crate::sim::world::CallFollowUp::ProjectileIncoming {
            projectile: id,
            target,
            source,
        });
    }
}

impl Simulation {
    /// A Wasm module's `CreateProjectile` ([`module_projectile::launch`]):
    /// admits the bullet and returns its ID. `None` when nothing launches or
    /// Ares's firestorm burnt the bullet.
    ///
    /// [`module_projectile::launch`]: crate::sim::combat::module_projectile::launch
    pub fn admit_module_projectile(
        &mut self,
        rules: &RuleSet,
        anchor: crate::sim::combat::module_projectile::ProjectileAnchor,
        spec: &vera20k_wasm_ext_abi::decide::ProjectileSpec,
        source: Option<u64>,
        speed: i32,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> Option<u64> {
        use crate::sim::ext_modules::projectiles as module_data;
        let (bullet, range) = crate::sim::combat::module_projectile::launch(
            &self.substrate.entities,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            &mut self.native_unique_ids,
            rules,
            anchor,
            spec,
            source,
            speed,
        )?;
        let id = self.substrate.allocate_stable_id();
        let now = self.session.binary_frame();
        module_data::module_projectile_data(&mut self.ext_modules, now, id, spec.data);
        let admitted =
            crate::sim::combat::admit_fired_bullet(self, rules, range, id, bullet, false);
        self.apply_call_follow_ups(rules, frame_effects);
        if admitted && self.projectiles.get(id).is_some() {
            Some(id)
        } else {
            module_data::forget_module_projectile(&mut self.ext_modules, id);
            None
        }
    }

    pub fn admit_projectile(
        &mut self,
        stable_id: u64,
        spawn: crate::sim::projectile::ProjectileSpawn,
    ) -> u64 {
        admit_projectile(
            &mut self.substrate,
            &mut self.lifecycle_outputs,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            self.session.binary_frame(),
            stable_id,
            spawn,
        )
    }
}

pub fn admit_projectile(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    stable_id: u64,
    spawn: crate::sim::projectile::ProjectileSpawn,
) -> u64 {
    let location = crate::sim::projectile::bullet_unlimbo_coord(
        terrain,
        &effective_shared_cell_dummy(terrain, shared_cell_dummy),
        spawn.origin,
    );
    projectiles.spawn_at(stable_id, binary_frame, spawn, location);
    let registered = register_projectile(
        substrate,
        lifecycle_test_events,
        projectiles,
        stable_id,
        spawn.flat,
    );
    debug_assert!(registered);
    if let Some(style) = spawn.line_trail {
        lifecycle_outputs.emit(LifecycleOutput::LineTrailConstructed { stable_id, style });
    }
    stable_id
}

impl Simulation {
    /// `BulletClass::Construct @ 0x004664C0`, `0x00466519..0x0046653B`: a
    /// `FirersPalette=` BulletType (`+0x2A9`) whose Owner (`+0xB0`) exists
    /// keeps the Owner's House colour scheme at `+0x114`; every other bullet
    /// keeps -1. Runs after each admission and re-Construct.
    pub(crate) fn construct_bullet_scheme(
        interner: &StringInterner,
        substrate: &ObjectSubstrate,
        houses: &crate::sim::houses::Houses,
        projectiles: &mut ProjectileStore,
        bullet: u64,
        rules: &RuleSet,
    ) {
        let Some(projectile) = projectiles.get(bullet) else {
            return;
        };
        let source_id = projectile.source_id();
        let firers_palette = projectile
            .payload()
            .projectile_type()
            .and_then(|id| interner.projectile_type(id, rules))
            .is_some_and(|kind| kind.firers_palette);
        let house = firers_palette
            .then(|| substrate.entities.get(source_id))
            .flatten()
            .map(|owner| owner.owner());
        projectiles.set_firer_house(bullet, house);
        // `BulletExt::InitializeState` retains the Owner's House for every
        // bullet, not only a `FirersPalette=` one. A re-Construct with no live
        // owner keeps the saved value (native only writes inside
        // `if (pThis->Owner)`).
        let retained = substrate.entities.get(source_id).map(|owner| owner.owner());
        if retained.is_some() {
            projectiles.set_phobos_firer_house(bullet, retained);
        }
        if rules.phobos() {
            if let Some(multiplier) =
                crate::sim::combat::world_fire::bullet_init_firepower_multiplier(
                    interner, substrate, houses, rules, source_id,
                )
            {
                projectiles.set_phobos_firepower_multiplier_if_default(bullet, multiplier);
            }
        }
    }

    /// Admit the bullets a detonation spawned (`BulletClass::SpawnShrapnel
    /// @ 0x0046A310`), each [`Self::construct_bullet_scheme`]d as every
    /// constructed bullet is. SpawnShrapnel then Fires each one (vt+0x1F0,
    /// `0x0046A875`, `0x0046AD29`), whose Inviso arm (`0x004688B7..0x00468986`)
    /// stands an `Inviso=` child on its target's vt+0x58, the coordinate the
    /// spawn captured ([`ProjectileStore::fire_inviso`]); its OnBridge stays
    /// clear, as only FireAt copies one.
    ///
    /// RESIDUAL (without Ares; when Ares plays it gives the child its
    /// shrapnel weapon, [`Self::ares_shrapnel_flak_placement`]): a child has
    /// no WeaponType.
    /// The constructor zeroes `+0x130`
    /// (`0x00466401`) and only SetWeaponType (`0x0046B260`, called from
    /// `0x0044CAFF`, `0x006CDB7E`, `0x006E34E6`, `0x006FE573` and
    /// `0x0070D764`) writes it, so a `FlakScatter=` child would fault reading
    /// its `Range=` in Fire's flak placement (`0x004687E5`). VERA stands it on
    /// its target. Trigger: a shrapnel weapon whose projectile is `Inviso=`
    /// and `FlakScatter=`; the five retail shrapnel weapons' projectiles are
    /// `Inviso=` without it. Effect: native crashes.
    ///
    /// [`ProjectileStore::fire_inviso`]: crate::sim::projectile::ProjectileStore::fire_inviso
    pub(crate) fn admit_projectile_spawns(
        &mut self,
        spawns: impl IntoIterator<Item = crate::sim::projectile::ProjectileSpawn>,
        rules: &RuleSet,
    ) {
        for projectile in spawns {
            let stable_id = self.substrate.allocate_stable_id();
            let inviso = projectile
                .payload
                .projectile_type()
                .and_then(|id| self.interner.projectile_type(id, rules))
                .is_some_and(|kind| kind.inviso);
            let placement = projectile.initial_target_position;
            admit_projectile(
                &mut self.substrate,
                &mut self.lifecycle_outputs,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
                self.session.binary_frame(),
                stable_id,
                projectile,
            );
            announce_incoming(
                &mut self.substrate.call_follow_ups,
                &self.trigger_runtime,
                stable_id,
                projectile.target,
                projectile.source_id,
            );
            unlimbo_alpha_shape(
                &self.substrate.entities,
                &self.substrate.anims,
                &self.substrate.voxel_anims,
                &self.substrate.particle_systems,
                &self.interner,
                &self.terrain_objects,
                &self.projectiles,
                self.map.resolved_terrain.as_ref(),
                &mut self.alpha_shapes,
                stable_id,
                ObjectKind::Projectile,
                rules,
            );
            Self::construct_bullet_scheme(
                &self.interner,
                &self.substrate,
                &self.houses,
                &mut self.projectiles,
                stable_id,
                rules,
            );
            #[cfg(any(test, feature = "test-support"))]
            if let Some(fixture) = self.receiver_fixture.as_mut() {
                fixture
                    .admitted_spawns
                    .push((stable_id, inviso, projectile));
            }
            if inviso {
                let placement = if rules.ares() {
                    let placement = ares_shrapnel_flak_placement(
                        &self.interner,
                        &mut self.scenario_rng,
                        &self.projectiles,
                        stable_id,
                        placement,
                        rules,
                    );
                    // Ares 1001A940 (hook 0x4688BD): a firestorm wall on the
                    // way burns the child before the obstacle walk.
                    if ares_inviso_firestorm(
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &self.object_placement_scope,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.map,
                        &mut self.dirty_cells,
                        &self.ares_firestorm,
                        &mut self.alpha_shapes,
                        stable_id,
                        placement,
                        rules,
                    ) {
                        self.apply_call_follow_ups(rules, &mut FrameEffects::default());
                        continue;
                    }
                    let placement = ares_inviso_obstacle(
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        &self.interner,
                        &self.house_alliances,
                        &self.projectiles,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        stable_id,
                        placement,
                        rules,
                    );
                    placement
                } else {
                    placement
                };
                self.projectiles.fire_inviso(stable_id, placement, false);
            }
        }
    }

    pub fn admit_wave(&mut self, stable_id: u64, wave: crate::sim::wave::Wave) -> u64 {
        admit_wave(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            &mut self.waves,
            stable_id,
            wave,
        )
    }
}

pub fn admit_wave(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    lifecycle_test_events: &mut LifecycleTestEvents,
    waves: &mut WaveStore,
    stable_id: u64,
    wave: crate::sim::wave::Wave,
) -> u64 {
    waves.spawn(stable_id, wave);
    let registered = register_wave(substrate, lifecycle_test_events, waves, stable_id);
    debug_assert!(registered);
    stable_id
}

/// Debug-only checks for relationships that remain true while the native
/// lifecycle axes themselves are deliberately independent.
#[cfg(debug_assertions)]
pub(crate) fn debug_assert_lifecycle_consistent(
    substrate: &ObjectSubstrate,
    terrain: Option<&ResolvedTerrainGrid>,
) {
    let entities = &substrate.entities;
    for (entity, status) in entities.values_with_status() {
        if !status.is_object_alive() {
            debug_assert!(
                status.in_limbo(),
                "dead entity {} must have completed Conceal before alive clear",
                entity.stable_id()
            );
            debug_assert!(
                !status.cell_marked(),
                "dead entity {} must be unmarked before alive clear",
                entity.stable_id()
            );
            debug_assert!(
                !substrate.logic.contains(entity.stable_id()),
                "dead entity {} must leave LogicVector before alive clear",
                entity.stable_id()
            );
            debug_assert!(
                entity.seldom.kill_record.is_recorded(),
                "dead entity {} must close its kill record before alive clear",
                entity.stable_id()
            );
            debug_assert!(
                substrate
                    .pending_delete
                    .contains_object(&entity.stable_id()),
                "dead entity {} must remain pending until finalization",
                entity.stable_id()
            );
        }
        if !status.cell_marked()
            || entities
                .passenger_role(entity.stable_id())
                .is_inside_transport()
            // A death can take an object that is still marked off its list
            // (`OccupancyGrid::bypass_expired`).
            || entities
                .core_of(entity.stable_id())
                .is_some_and(|core| core.health().current() == 0)
            // A Jumpjet's hold and cruise (states 2 and 3) move it with
            // no Mark pair (0x0054D0FF..0x0054D134), so one flown onto a
            // cliff answers Ground with no list entry, in gamemd too.
            || entity
                .locomotor
                .as_ref()
                .and_then(|locomotor| locomotor.jumpjet_runtime())
                .is_some_and(|jumpjet| {
                    use crate::sim::movement::jumpjet_movement::jumpjet_flight::{
                        STATE_DESCEND, STATE_HOLD, STATE_TRANSLATE,
                    };
                    if matches!(jumpjet.phase(), STATE_HOLD | STATE_TRANSLATE) {
                        return true;
                    }
                    if jumpjet.phase() != STATE_DESCEND
                        || !entity.lift().swap_active()
                        || entity.lift().source().is_some()
                    {
                        return false;
                    }
                    // A drop crossing a deck changes its bridge flag
                    // after the cell update. The first descent step
                    // puts it back on the deck.
                    if status.on_bridge()
                        && entity.crash.is_crashing()
                        && entity.seldom.drop_credit.being_manipulated()
                        && crate::sim::movement::air_movement::current_fly_height(
                            entity, true, terrain,
                        ) < 0
                    {
                        return true;
                    }
                    // A lift released before takeoff can finish its short
                    // cruise below two levels. It changes to descent after
                    // the cruise step. The next flight step lists it again.
                    if !jumpjet.moving() || !entity.lift().may_end() {
                        return false;
                    }
                    let at = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                    let goal = jumpjet.destination();
                    at.x == goal.x && at.y == goal.y && at.z != goal.z
                })
        {
            continue;
        }
        // A marked Foot sits where its Mark put it: the Mark owner's own
        // list decision, which the Ground answer makes rules-independent.
        let listed = if entity.category().is_structure() {
            if crate::sim::occupancy::cell_list_layer_for_entity(entity, status, terrain).is_some()
            {
                crate::sim::occupancy::entity_occupancy_cells(entity)
            } else {
                Vec::new()
            }
        } else {
            foot_mark_cell(entities, terrain, entity.stable_id())
                .map(|(cell, _)| vec![cell])
                .unwrap_or_default()
        };
        for (rx, ry) in listed {
            debug_assert!(
                substrate
                    .occupancy
                    .contains_entity(rx, ry, entity.stable_id()),
                "cell-marked entity {} missing occupancy at ({rx}, {ry})",
                entity.stable_id()
            );
        }
    }
}

impl Simulation {
    /// The active order, verbatim. No sorted-ID fallback (was DRIFT).
    ///
    /// This is a point-in-time copy: a consumer iterating it CANNOT observe an
    /// object registered or unregistered during its own pass. For native
    /// same-pass membership semantics use [`next_live_object`].
    pub fn live_object_order_snapshot(&self) -> Vec<u64> {
        self.substrate.logic.snapshot()
    }
}

/// The next object of a forward pass over the active-object order
/// (`walk` holds where the pass stands), which RE-READS the live length
/// at each call.
///
/// Consequences (the native scheduler contract):
/// - An object the pass tail-appends via `register_live_object` comes
///   later in the SAME pass (the length grows before the cursor reaches it).
/// - A compacting `unregister_live_object` shifts successors left while the
///   cursor still advances by one, so the object pulled into the just-
///   processed slot is skipped this pass. There is no index repair.
/// - Each member is visited at most once per pass; the index only advances.
///
/// The pass must tolerate an id whose entity is absent: there is no item
/// guard here. `uninit` always conceals before freeing the store
/// slot, so the order never references a removed entity in practice.
#[inline]
pub(crate) fn next_live_object(
    logic_vector: &crate::sim::world::LogicVector,
    entities: &crate::sim::entity_store::EntityStore,
    walk: &mut LiveObjectWalk,
) -> Option<u64> {
    let logic = logic_vector.as_slice();
    let id = *logic.get(walk.next)?;
    // VERA-only (sim-scale, results unchanged): the records of a
    // large battle do not fit the cache, so ask for the one a few
    // slots on now and its turn finds it loaded (`util::prefetch`).
    if let Some(&ahead) = logic.get(walk.next + WARM_AHEAD) {
        entities.warm_with_slot_hint(None, ahead);
    }
    walk.next += 1;
    Some(id)
}

impl Simulation {
    /// A pass of [`next_live_object`] that runs `body` for each object.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn for_each_live_object<F: FnMut(&mut Simulation, u64)>(&mut self, mut body: F) {
        let mut walk = LiveObjectWalk::default();
        while let Some(id) =
            next_live_object(&self.substrate.logic, &self.substrate.entities, &mut walk)
        {
            let _draw_context = crate::sim::rng::observe_logic_object(id);
            body(self, id);
        }
    }
}

/// Where a forward pass over the active-object order stands
/// ([`next_live_object`]): the slot it visits next.
#[derive(Default)]
pub(crate) struct LiveObjectWalk {
    next: usize,
}

/// Debug-only P5b invariants on the now-authoritative registry (repurposed from the
/// P5a inversion-readiness assert — the legacy upfront charge it compared against is
/// retired, so the comparison is gone). Read-only; SURFACES divergence with
/// tick+owner+category; NEVER writes back.
#[cfg(debug_assertions)]
pub(crate) fn debug_assert_factory_invariants(production: &ProductionState, tick: u64) {
    production.debug_assert_invariants(tick);
}

impl Simulation {
    /// Install a complete fixture order with the same indexes as a loaded game.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_logic_order_for_test(&mut self, order: Vec<u64>) {
        self.substrate.logic.set_order_for_test(order);
        self.bind_turn_kinds();
    }
}

impl Simulation {
    /// Common VoxelAnim7493B0 constructor/admission for typed Techno and
    /// Bullet debris, trigger action 43 and meteor children. Create_ID74944E
    /// precedes the launch and Bounce4397E0 RNG; admission finishes before
    /// the next typed selector.
    /// `admit_inline=false` is the caller's existing no-callback numeric-fixture
    /// boundary: its packet retains both identities for later registration.
    pub fn emit_debris_voxel(
        &mut self,
        type_id: crate::rules::voxel_anim_type::VoxelAnimTypeId,
        voxel_type: &crate::rules::voxel_anim_type::VoxelAnimType,
        owner_house: Option<InternedId>,
        origin: glam::IVec3,
        admit_inline: bool,
        packets: &mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
        rules: &RuleSet,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        emit_debris_voxel(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &self.map.resolved_terrain,
            &mut self.alpha_shapes,
            type_id,
            voxel_type,
            owner_house,
            origin,
            admit_inline,
            packets,
            rules,
        )
    }
}

/// Common VoxelAnim7493B0 constructor/admission for typed Techno and
/// Bullet debris, trigger action 43 and meteor children. Create_ID74944E
/// precedes the launch and Bounce4397E0 RNG; admission finishes before
/// the next typed selector.
/// `admit_inline=false` is the caller's existing no-callback numeric-fixture
/// boundary: its packet retains both identities for later registration.
pub fn emit_debris_voxel(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    type_id: crate::rules::voxel_anim_type::VoxelAnimTypeId,
    voxel_type: &crate::rules::voxel_anim_type::VoxelAnimType,
    owner_house: Option<InternedId>,
    origin: glam::IVec3,
    admit_inline: bool,
    packets: &mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
    rules: &RuleSet,
) -> Result<(), crate::util::native_x87::NativeX87Error> {
    let stable_id = substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    let object = crate::sim::voxel_anim::spawn_debris_piece(
        stable_id,
        native_unique_id,
        type_id,
        voxel_type,
        owner_house,
        origin,
        &mut *rng,
    )?;
    let attached_system = voxel_type
        .attached_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name))
        .map(|system_type| (system_type, origin));
    let spawn = crate::sim::voxel_anim::VoxelDebrisSpawn {
        object,
        attached_system,
    };
    if admit_inline {
        admit_death_debris(
            substrate,
            interner,
            terrain_objects,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            resolved_terrain,
            alpha_shapes,
            std::iter::once(spawn),
            rules,
        );
    } else {
        packets.push(spawn);
    }
    Ok(())
}

/// Register already-constructed debris. This also delivers numeric-fixture
/// packets; neither stable nor native identity is allocated a second time.
pub(crate) fn admit_death_debris(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    spawns: impl IntoIterator<Item = crate::sim::voxel_anim::VoxelDebrisSpawn>,
    rules: &RuleSet,
) {
    for spawn in spawns {
        let stable_id = spawn.object.stable_id();
        substrate.voxel_anims.insert(spawn.object);
        if reveal_voxel_anim(substrate, lifecycle_test_events, stable_id) {
            unlimbo_alpha_shape(
                &substrate.entities,
                &substrate.anims,
                &substrate.voxel_anims,
                &substrate.particle_systems,
                interner,
                &*terrain_objects,
                &*projectiles,
                resolved_terrain.as_ref(),
                &mut *alpha_shapes,
                stable_id,
                ObjectKind::VoxelAnim,
                rules,
            );
        }
        // The constructor's tail (`0x00749864..0x007498BD`) builds the
        // type's AttachedSystem at the input location, aimed at the cell
        // there (Map565730), owned by the anim, with zero target coords
        // (`0x00B1D188`) and no House, and keeps the result at +0x108.
        // RESIDUAL: off the map, Map565730 gives the shared dummy cell to
        // aim at; VERA passes no target, so the target coords stay zero.
        if let Some((system_type, origin)) = spawn.attached_system {
            let target =
                crate::sim::world::Simulation::map_coord_cell(resolved_terrain, origin.x, origin.y)
                    .map(|(x, y)| crate::sim::combat::TargetKind::Cell(x, y));
            let system = spawn_particle_system(
                substrate,
                interner,
                terrain_objects,
                native_unique_ids_slot,
                lifecycle_test_events,
                projectiles,
                resolved_terrain.as_ref(),
                alpha_shapes,
                system_type,
                origin,
                target,
                Some(stable_id),
                glam::IVec3::ZERO,
                None,
                rules,
            );
            if let Some(piece) = substrate.voxel_anims.get_mut(stable_id) {
                piece.bind_attached_system(system);
            }
        }
    }
}
