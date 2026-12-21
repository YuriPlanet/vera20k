//! Per-object AI dispatch host (TechnoClass/FootClass spine).
//!
//! Walks the substrate's live-object order and dispatches each live object
//! through a per-`EntityCategory` shell. Since the Mission authority flip the
//! shell owns the native per-object Mission work: the `+0xC4` AI counter and
//! the owner-local queued-mission promotion (Ready→Commence) that every
//! per-category AI update performs. The mission handler *bodies* remain the
//! legacy per-system state machines (movement, combat, miner, aircraft, …)
//! running in their existing phases — absorbing them into this walk is the
//! remaining per-arm work.
//!
//! Depends on: `world::Simulation` (substrate live order + entity store).
//! Must NOT depend on render/ui/audio/net (sim invariant #1).
//! Dispatch is `match category` only — no trait object / dyn / vtable
//! (invariant #2).

mod aircraft_guard;
mod building_missile;
pub mod building_missions;
mod building_retaliation;
pub mod common_body;
mod foot_patrol;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use building_missions::PendingBuildingFire;
pub(crate) use building_missions::queue_and_commence;
pub(crate) use building_missions::scatter_exit_bib_neighbour;
pub use building_missions::{BuildingDelayedFire, DelayedFire};
pub(crate) use common_body::ai_alive;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::berserk_step;
use common_body::clear_passive_target_off_mission;
use common_body::drop_airborne_target_step;
use common_body::drop_unsensed_cloaked_target_step;
use common_body::mission_counter_step;
#[cfg(all(test, tests_sim_world_techno))]
use common_body::self_heal_step;
use common_body::target_reach_step;
use common_body::techno_after_acquisition;
use common_body::techno_common_post;
use common_body::techno_common_steps;
use common_body::unit_techno_bracket;
pub(super) use common_body::{
    Healing, TargetWatch, behind_indicator_cell, behind_indicator_coord, behind_indicator_may_act,
    charge_turret_step, combat_damage_heals, house_heal_frame, house_heals,
    illegal_target_drop_frame, illegal_target_drops, off_mission_clear_drops, retained_target,
    stage_step, target_reach_acts, target_reach_asks,
};
mod mission_handlers;
mod scan_batch;
mod target_scan;
pub(in crate::sim::world) use mission_handlers::SteadyHandler;
pub(in crate::sim::world) use mission_handlers::area_guard_rate_epilogue;
pub(crate) use mission_handlers::dispatch_foot_mission;
pub use mission_handlers::enter_idle_mode;
pub(crate) use mission_handlers::foot_enter_idle_mode_selection;
pub(in crate::sim::world) use mission_handlers::steady_due_handler;
pub use mission_handlers::techno_unlimbo_idle_mode;
#[cfg(any(test, feature = "test-support"))]
use mission_handlers::*;
pub(in crate::sim::world) use scan_batch::ScanAnswer;
pub(crate) use scan_batch::ScanBatch;
pub(super) use target_scan::PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES;
pub use target_scan::PassiveScan;
pub(crate) use target_scan::direct_greatest_threat;
pub(super) use target_scan::passive_block_acts;
pub(crate) use target_scan::passive_target_acquire;
pub(crate) use target_scan::scan as retaliate_and_scan;
pub(super) use target_scan::{PlannedPassiveScan, commit_planned_passive_scan, plan_passive_scan};
pub(crate) use target_scan::{can_fire_at, weapon_at_index};

pub use target_scan::passive_acquire_step;

use super::{FrameAdvanceError, techno_ai_cloak, turret_rotate_sound};
use super::{FrameEffects, ObjectKind, ObjectSubstrate, Simulation, bounce_terrain};
use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::SimSoundEvent;

/// Non-rules world context the mission handler bodies dispatched from the
/// host need (overlay types and frame effects; handlers read navigation
/// and Terrain state from the Simulation). Empty in
/// barebones fixtures — handlers that need an absent piece degrade the same
/// way the legacy global phases did with `None` arguments.
/// It holds the frame's effects handle by value; callers lend it as
/// `&mut ObjectAiCtx`.
#[derive(Default)]
pub struct ObjectAiCtx<'a> {
    pub effects: super::FrameEffects<'a>,
    pub overlay_registry: Option<&'a OverlayTypeRegistry>,
}

impl ObjectAiCtx<'_> {
    /// The same context for a holder that keeps it by value for one call.
    pub(crate) fn reborrow(&mut self) -> ObjectAiCtx<'_> {
        ObjectAiCtx {
            effects: self.effects.reborrow(),
            overlay_registry: self.overlay_registry,
        }
    }
}

/// Ephemeral outputs of a single live AI visit, forwarded to the frame result.
#[derive(Default)]
pub(super) struct ObjectAiOutcome {
    #[cfg(any(test, feature = "test-support"))]
    pub(super) visited: bool,
    pub(super) bridge_state_changed: bool,
    pub(super) destroyed_structure: bool,
    ownership_changed: bool,
    pub(super) landed: bool,
    pub(super) frame_error: Option<super::FrameAdvanceError>,
}

impl ObjectAiOutcome {
    pub(super) fn visited() -> Self {
        Self {
            #[cfg(any(test, feature = "test-support"))]
            visited: true,
            ..Default::default()
        }
    }

    pub(super) fn ownership_changed(&self) -> bool {
        self.ownership_changed
    }
}

impl Simulation {
    /// The existing Techno+324 link, including its native dying/deferred
    /// interval. Readers must not reconstruct it from the Wave registry.
    pub fn active_wave_id(&self, owner_id: u64) -> Option<u64> {
        self.active_wave_links.wave_of(owner_id)
    }
}

/// `overlay_registry` reaches the range query an Ares Magnetron asks.
pub(crate) fn wave_update_context(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    wave: &crate::sim::wave::Wave,
    rules: &RuleSet,
) -> crate::sim::wave::WaveUpdateContext {
    use crate::sim::combat::TargetKind;
    use crate::sim::projectile::ProjectileCoord;
    let ares_weapon = if rules.ares() {
        ares_wave_weapon(interner, wave, rules)
    } else {
        None
    };
    // Ares WaveClass_Update_Beam (Ares.dll 10057290) asks GetFLH for the
    // owner's wave slot (TechnoExt+8), not index 0. NPatch item 14 (#2944)
    // asks for the emitting FireAt slot instead.
    let flh_index = |entity: &crate::sim::game_entity::GameEntity| {
        if rules.waves_follow_emitting_weapon()
            && let Some(index) = wave.emitting_weapon_index()
        {
            return index;
        }
        ares_weapon.map_or(0, |_| i32::from(entity.ares_wave_weapon_slot()))
    };

    // WaveClass keeps raw owner/target pointers through the represented
    // dying interval. Only PointerExpired makes either identity null.
    let owner_with_status = wave
        .owner_id()
        .and_then(|owner_id| entities.get_with_status(owner_id));
    let owner = owner_with_status.map(|(entity, _)| entity);
    // The tracking distance reads Location (`0x00762BB4`), independently
    // of the GetFLH(0, null) geometry call (`0x00762AF0`).
    let owner_position = owner_with_status.map(|(entity, status)| {
        let location =
            crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), terrain);
        ProjectileCoord::new(location.x, location.y, location.z)
    });
    let owner_current_target = wave
        .owner_id()
        .and_then(|owner_id| entities.attack_target_of(owner_id));
    let owner_fire_coordinate = owner.and_then(|entity| {
        let object = interner.object_type(entity.type_ref(), rules)?;
        // GetFLH(0, null) still mirrors by the owner's current burst
        // parity (+0x3B8, `0x006F3C82`), as FireAt's own call does; the full
        // burst index also selects a Phobos extra turret.
        let burst_index = entity.seldom.weapon_burst.index();
        let body_facing = entities.body_facing(entity.stable_id())?;
        Some(
            crate::sim::combat::fire_coord::fire_coordinate(
                entities,
                interner,
                terrain_objects,
                terrain,
                session.binary_frame(),
                rules,
                &crate::sim::combat::fire_coord::FireSource::of_entity(
                    entity,
                    body_facing,
                    owner_current_target,
                ),
                object,
                flh_index(entity),
                burst_index,
                crate::rules::flh::Flh::default(),
            )
            .coord,
        )
    });
    // The target's vt+0x58 (`0x00762BD1`, `0x00762D2C`), which an object
    // forwards to its GetCoords (`0x00410540`).
    let target_position = match wave.target_ref() {
        Some(target @ TargetKind::Entity(_)) => {
            crate::sim::movement::ground_pose::target_get_target_coords(
                target,
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
            )
            .map(|coords| ProjectileCoord::new(coords.x, coords.y, coords.z))
        }
        Some(TargetKind::Cell(rx, ry)) => Some(wave_cell_target_position(
            terrain,
            shared_cell_dummy,
            rx,
            ry,
        )),
        None => None,
    };
    let target_is_unit = match wave.target_ref() {
        Some(TargetKind::Entity(id)) => entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Unit),
        _ => false,
    };
    let ares = ares_weapon.map(|weapon| {
        use crate::rules::ares_weapon::WaveReverseTarget;
        let target_class = match wave.target_ref() {
            Some(TargetKind::Entity(id)) => {
                entities.get(id).map(|entity| match entity.category() {
                    EntityCategory::Unit => WaveReverseTarget::Vehicle,
                    EntityCategory::Aircraft => WaveReverseTarget::Aircraft,
                    EntityCategory::Structure => WaveReverseTarget::Building,
                    EntityCategory::Infantry => WaveReverseTarget::Infantry,
                })
            }
            _ => None,
        };
        let in_range = match (owner, wave.target_ref(), target_position) {
            (Some(entity), Some(target), Some(target_position)) => {
                if wave.wave_type() == 3 {
                    target_scan::can_fire_at(
                        occupancy,
                        entities,
                        spawn_managers,
                        bombs,
                        voxel_anims,
                        interner,
                        terrain_objects,
                        session,
                        fog,
                        alliances,
                        active_wave_links,
                        houses,
                        terrain,
                        overlays,
                        power_states,
                        rules,
                        entity.stable_id(),
                        target,
                        i32::from(entity.ares_wave_weapon_slot()),
                    )
                } else {
                    // Owner GetCoords (vt+0x48) to the target's vt+0x58:
                    // Range >= sqrt(dx²+dy²+dz²) / sqrt(2), compared
                    // exactly as 2*Range² >= d² (x87 ulp ties aside).
                    crate::sim::movement::ground_pose::target_get_coords(
                        TargetKind::Entity(entity.stable_id()),
                        entities,
                        voxel_anims,
                        terrain_objects,
                        terrain
                            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                            .as_ref(),
                    )
                    .is_some_and(|owner| {
                        let squared = [
                            owner.x - target_position.x,
                            owner.y - target_position.y,
                            owner.z - target_position.z,
                        ]
                        .map(|axis| i64::from(axis).pow(2))
                        .iter()
                        .sum::<i64>();
                        let range = i64::from(weapon.range_leptons);
                        range >= 0 && 2 * range * range >= squared
                    })
                }
            }
            _ => false,
        };
        crate::sim::wave::AresWaveTracking {
            in_range,
            reversed: weapon
                .ares_visuals
                .wave_reversed_against(target_class.unwrap_or(WaveReverseTarget::Other)),
        }
    });
    // NPATCH (NPExt bug-fix changelog item 85, issue #2986): the magnetic
    // wave's tracking bound is the owner's weapon 0 range, the slot the
    // wave code reads (GetWeapon(0) at `0x0075F330`).
    let magnetic_range_leptons = (rules.bounds_magnetic_wave_tracking() && wave.wave_type() == 3)
        .then(|| {
            let entity = owner?;
            let object = interner.object_type(entity.type_ref(), rules)?;
            crate::sim::combat::combat_weapon::get_weapon(
                entity, object, 0, entities, rules, interner,
            )
            .map(|weapon| weapon.range_leptons)
        })
        .flatten();
    crate::sim::wave::WaveUpdateContext {
        owner_position,
        owner_fire_coordinate,
        owner_current_target,
        target_position,
        target_is_unit,
        magnetic_range_leptons,
        ares,
    }
}

impl Simulation {
    /// The weapon CreateWave (Ares.dll 10055160) registered in WaveExt for
    /// `wave`; every hooked wave reads it. `None` for a wave without one.
    pub fn ares_wave_weapon<'r>(
        &self,
        wave: &crate::sim::wave::Wave,
        rules: &'r RuleSet,
    ) -> Option<&'r crate::rules::weapon_type::WeaponType> {
        ares_wave_weapon(&self.interner, wave, rules)
    }
}

/// The weapon CreateWave (Ares.dll 10055160) registered in WaveExt for
/// `wave`; every hooked wave reads it. `None` for a wave without one.
pub fn ares_wave_weapon<'r>(
    interner: &StringInterner,
    wave: &crate::sim::wave::Wave,
    rules: &'r RuleSet,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    rules.weapon(interner.resolve(wave.ares_weapon()?))
}

impl Simulation {
    /// Object-AI stage: the authoritative per-object Mission host.
    ///
    /// Walks the live LogicVector order via `for_each_live_object` — the same
    /// re-read contract the native scheduler uses. Every present slot receives
    /// its owner-local visit: Terrain, Bullet, Wave, Anim, and ParticleSystem
    /// leaves dispatch in that slot, while ordinary Techno objects enter
    /// `techno_ai_shell` for the `+0xC4`
    /// AI-counter increment and queued-mission promotion at the verified
    /// per-category AI position (see `Simulation::mission_host_promote`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn object_ai_stage(&mut self, rules: Option<&RuleSet>) {
        self.object_ai_stage_with(rules, &mut ObjectAiCtx::default());
    }
}

/// The post-movement Ready-to-Commence checkpoint for one object, called
/// immediately after that object's own locomotion. This is the second
/// checkpoint for Unit/Infantry and the sole checkpoint for Aircraft.
///
/// `InfantryClass::AI` and `UnitClass::AI` each gate twice per tick, once on
/// either side of the object's own locomotion, and both checkpoints are the
/// same pair of virtuals — the readiness predicate at self-vtable `+0x200`
/// followed by `Commence` at `+0x1ec` when it returns true. Our object-AI
/// stage is the first checkpoint (it runs immediately before the object's
/// own ground movement); this is the second.
///
/// Without it a unit that came to rest during its own movement step could
/// not commence until the next tick, so every mission commencement that
/// depends on having stopped was one tick late. That compounds through
/// chained handoffs — harvest dock/unload/exit, guard→attack — at one extra
/// tick per stage.
///
/// Aircraft reach it as their sole checkpoint: `AircraftClass::AI @ 0x00414BB0`
/// calls `FootClass::AI` (which processes the locomotor) at `0x00414DA3`, then
/// calls ReadyToCommence/Commence at `0x0041504A`/`0x00415058`. Buildings
/// gate inside their own update, which is not this movement bracket.
///
/// The AI counter is NOT ticked here. Native increments it once per AI pass,
/// and the pre-movement mission step already did so for every category.
pub(crate) fn object_ai_post_movement_promote_one(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    if status.is_dying()
        || !matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        )
    {
        return;
    }
    mission_host_promote(
        &substrate.occupancy,
        &mut substrate.entities,
        &substrate.miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        binary_frame,
        rules,
    );
    substrate.aircraft_ammo_after_commence(id);
}

/// `BounceClass::Update @ 0x00439B00` for an `AnimClass` chunk's body over
/// the live terrain. A body that leaves the verified x87 domain lands.
pub(crate) fn anim_bounce_update(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    body: &mut crate::sim::bounce::BounceState,
    rules: &RuleSet,
) -> crate::sim::bounce::BounceOutcome {
    let terrain = bounce_terrain::ResolvedBounceTerrain {
        occupancy,
        entities,
        interner,
        terrain: resolved_terrain,
        overlays,
        rules,
    };
    body.update(&terrain).unwrap_or_else(|error| {
        log::warn!("bouncing anim left the verified x87 domain: {error}");
        crate::sim::bounce::BounceOutcome::Stopped
    })
}

/// The water test a landing chunk makes: the cell's LandType is Water
/// (`CellClass+0xEC == 2`, `AnimClass::AI 0x00423C75`).
pub(crate) fn bounce_cell_is_water(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    coord: glam::IVec3,
    rules: &RuleSet,
) -> bool {
    use crate::sim::bounce::BounceTerrain;
    bounce_terrain::ResolvedBounceTerrain {
        occupancy,
        entities,
        interner,
        terrain,
        overlays,
        rules,
    }
    .is_water(coord)
}

impl Simulation {
    /// One Bullet LogicVector slot.
    fn visit_logic_bullet(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {
        let mut outcome = ObjectAiOutcome::visited();
        // BulletClass::AI opens with ObjectClass::AI, which Ares'
        // `ObjectClass_Update_AlphaLight` (`0x005F3E70`, `10047730`) heads.
        if rules.ares() {
            update_alpha_shape(
                &self.substrate.entities,
                &self.substrate.anims,
                &self.substrate.voxel_anims,
                &self.substrate.particle_systems,
                &self.interner,
                &self.terrain_objects,
                &self.projectiles,
                self.map.resolved_terrain.as_ref(),
                &self.power_states,
                &mut self.alpha_shapes,
                self.session.binary_frame(),
                id,
                ObjectKind::Projectile,
                rules,
            );
        }
        // Ares hook 46670F (1001AC10), at the wait test (0x0046670F).
        if rules.ares()
            && let Some(bullet) = self.projectiles.get(id)
            && let Some(anim) = bullet.awaited_anim().filter(|_| bullet.awaiting_anim())
            && self
                .interner
                .warhead_type(bullet.payload().warhead, rules)
                .and_then(|warhead| warhead.ares_rules())
                .is_some_and(|ares| ares.combat().pre_impact_anim_moves())
            && let Some(at) = anim_absolute_coord(
                &self.substrate.entities,
                &self.substrate.anims,
                self.map.resolved_terrain.as_ref(),
                anim,
            )
        {
            let target = crate::sim::projectile::ProjectileTarget::looked_up_cell(
                self.map.resolved_terrain.as_ref(),
                (at.x / 256) as u16,
                (at.y / 256) as u16,
            );
            self.projectiles.follow_awaited_anim(
                id,
                crate::sim::projectile::ProjectileCoord::new(at.x, at.y, at.z),
                target,
            );
        }
        let head = self
            .projectiles
            .begin_ai_visit(id)
            .expect("live Bullet has an AI prefix");
        // Bullet466826..4668B8 constructs at the old Location after its
        // visual update, before target/floor queries or flight. Registering
        // an Anim here also preserves the live Logic cursor on impact.
        let projectile_type = self
            .projectiles
            .get(id)
            .and_then(|projectile| projectile.payload().projectile_type())
            .and_then(|type_id| self.interner.projectile_type(type_id, rules));
        let trailer = projectile_type.and_then(|kind| {
            self.projectiles
                .trailer(&head, kind, self.session.binary_frame())
        });
        if let Some((name, position)) = trailer {
            spawn_named_anim(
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
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                name,
                crate::sim::anim_class::AnimWorldCoord {
                    x: position.x,
                    y: position.y,
                    z: position.z,
                },
                1,
                0x600,
                0,
            );
        }
        // Wasm module flight (RFC 0001 section 9): `ProjectileFrame` or a
        // `Launch` path, asked here, after the head, the Trailer, target
        // resolution and the frame fuse, before the candidate step. The
        // handler only reads, so nothing moves between this and the flight.
        let module_motion = if module_flight_active(&self.trigger_runtime, &self.ext_modules) {
            let shared_cell_dummy = effective_shared_cell_dummy(
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
            );
            let reaches = {
                let world = super::projectile_collision::ProjectileCollisionWorld {
                    terrain: self.map.resolved_terrain.as_ref(),
                    dummy: &shared_cell_dummy,
                    occupancy: &self.substrate.occupancy,
                    entities: &self.substrate.entities,
                    terrain_objects: self.terrain_objects.objects(),
                    interner: &self.interner,
                    alliances: &self.house_alliances,
                    overlays: self.map.overlay_grid.as_ref(),
                    rules,
                    map_size: map_size_diamond(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                    ),
                    ares_firestorm: &self.ares_firestorm,
                };
                self.projectiles
                    .reaches_candidate_step(&head, |target, query| {
                        world.target_coordinate(target, query)
                    })
            };
            if reaches {
                let now = self.session.binary_frame();
                let decided = crate::sim::ext_modules::projectiles::projectile_frame_ask(
                    &self.trigger_runtime,
                    &mut self.ext_modules,
                    &self.projectiles,
                    &self.interner,
                    now,
                    rules,
                    id,
                )
                .map(|ask| self.decide(rules, ask));
                crate::sim::ext_modules::projectiles::projectile_motion(
                    &mut self.ext_modules,
                    &self.projectiles,
                    now,
                    id,
                    decided,
                )
            } else {
                None
            }
        } else {
            None
        };
        let projectile = self
            .projectiles
            .get(id)
            .expect("Bullet remains registered across its Trailer constructor");
        // BulletClass::AI @ 0x00467C3C reads the live firer (+0xB0),
        // then its +0x84 TechnoType receiver and JumpJet (+0xD94).
        // Do not cache this on launch: PointerExpired can null the firer.
        let source_is_jumpjet = self
            .substrate
            .entities
            .get(projectile.source_id())
            .is_some_and(|source| {
                self.object_type(source.type_ref(), rules)
                    .is_some_and(|kind| kind.jumpjet)
            });
        // `BulletClass::AI 0x0046699D` reads the GLOBAL frame counter's
        // parity for the half-rate course-locked acceleration ramp, so the
        // Logic slot has to hand the flight loop the current frame.
        let target_is_aircraft = match projectile.target() {
            crate::sim::projectile::ProjectileTarget::Entity(target) => {
                self.substrate.entities.get(target).is_some_and(|entity| {
                    entity.category() == crate::map::entities::EntityCategory::Aircraft
                })
            }
            _ => false,
        };
        let binary_frame = self.session.binary_frame();
        let shared_cell_dummy = effective_shared_cell_dummy(
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
        );
        let terrain = self.map.resolved_terrain.as_ref();
        let overlay_grid = self.map.overlay_grid.as_ref();
        let occupancy = &self.substrate.occupancy;
        let entities = &self.substrate.entities;
        let interner = &self.interner;
        let house_alliances = &self.house_alliances;
        let collision_world = super::projectile_collision::ProjectileCollisionWorld {
            terrain,
            dummy: &shared_cell_dummy,
            occupancy,
            entities,
            terrain_objects: self.terrain_objects.objects(),
            interner,
            alliances: house_alliances,
            overlays: overlay_grid,
            rules,
            map_size: map_size_diamond(self.playfield_bounds(), self.playfield_size_height()),
            ares_firestorm: &self.ares_firestorm,
        };
        let nuke_ball_type = || crate::sim::superweapon::nuke::nuke_ball_type(rules);
        let ares_ball = |warhead, nuke_sw| {
            crate::sim::superweapon::nuke::ares_nuke_ball(rules, interner, warhead, nuke_sw)
        };
        let nuke = Some(crate::sim::projectile::NukeImpactContext::new(
            interner,
            &nuke_ball_type,
        ));
        let nuke = if rules.ares() {
            nuke.map(|nuke| nuke.with_ares(&ares_ball))
        } else {
            nuke
        };
        let result = self
            .projectiles
            .advance_after_head(
                head,
                binary_frame,
                |target, query| collision_world.target_coordinate(target, query),
                terrain,
                &shared_cell_dummy,
                rules.general.gravity,
                source_is_jumpjet,
                target_is_aircraft,
                rules.general.safety_altitude,
                projectile_type.is_some_and(|kind| kind.degenerates),
                |projectile, candidate, phase| {
                    collision_world.collide(projectile, candidate, phase)
                },
                nuke.as_ref(),
                module_motion,
            )
            .expect("projectile remained present for its Logic slot");
        let terminal = !result.expired.is_empty() || !result.detonations.is_empty();
        if rules.ares() && result.ares_firestormed {
            ares_burn_flying_bullet(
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
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                rules,
            );
        }
        // The rest of a `NUKE` impact precedes the slot's detonations.
        for &impact in result.nuke_impacts() {
            crate::sim::superweapon::nuke::impact(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &mut self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.lighting_sources,
                &mut self.projectiles,
                &self.houses,
                &self.effect_anims,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.lightning_storm,
                &self.psychic_dominator,
                &mut self.alpha_shapes,
                rules,
                impact,
            );
        }
        self.finish_logic_bullet(id, &result.detonations, terminal, rules, ctx, &mut outcome);
        outcome
    }

    /// The end of every Bullet slot once its flight is stepped: the
    /// detonations commit while the bullet is still registered, then a
    /// detonated or expired (`terminal`) bullet retires.
    fn finish_logic_bullet(
        &mut self,
        id: u64,
        detonations: &[crate::sim::projectile::ProjectileDetonation],
        terminal: bool,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
        outcome: &mut ObjectAiOutcome,
    ) {
        outcome.bridge_state_changed |= self.commit_projectile_detonations(
            rules,
            ctx.overlay_registry,
            detonations,
            &mut ctx.effects,
        );
        if terminal {
            let retired = self.retire_non_entity_object(
                id,
                super::UninitContext::new(rules).with_effects(&mut ctx.effects),
            );
            debug_assert!(retired);
        }
    }

    /// One Bullet slot whose flight a parallel worker already stepped to a
    /// detonation or expiry: store the stepped bullet, then end the slot as
    /// [`Self::visit_logic_bullet`] does, without flying the bullet again.
    /// The caller checks first that the stored bullet is still the one the
    /// worker read.
    pub(super) fn commit_prepared_logic_bullet(
        &mut self,
        id: u64,
        prepared: crate::sim::combat::parallel_bullets::PreparedBulletTurn,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {
        let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::BULLETS);
        let mut outcome = ObjectAiOutcome::visited();
        let (updated, detonations) = prepared.into_commit();
        self.projectiles.commit_pure_flight(id, updated);
        // A prepared turn always detonated or expired.
        self.finish_logic_bullet(id, &detonations, true, rules, ctx, &mut outcome);
        outcome
    }

    /// One Wave LogicVector slot.
    fn visit_logic_wave(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {
        // Ares WaveClass_Update (Ares.dll 100571A0, hook 0x760F50) replaces
        // WaveClass::AI: a wave whose weapon has AmbientDamage first damages
        // the cells of its previous update, whatever its type; the update and
        // lifecycle follow with the post-damage world.
        if rules.ares()
            && let Some(request) = ares_wave_weapon(
                &self.interner,
                self.waves.get(id).expect("represented Wave"),
                rules,
            )
            .filter(|weapon| weapon.ambient_damage != 0)
            .and_then(|_| self.waves.ares_damage_request(id))
        {
            self.commit_logic_wave_damage_request(
                rules,
                ctx.overlay_registry,
                &request,
                &mut ctx.effects,
            );
            self.waves.return_damage_cells(request);
        }
        let context = wave_update_context(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.bombs,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.power_states,
            self.waves.get(id).expect("represented Wave"),
            rules,
        );
        // NPatch (NPExt item 75, #2962): a wave that decays (a target switch
        // or a range end) must not leave its held victim aloft with no beam.
        let held_by_this_wave = rules
            .releases_lift_without_beam()
            .then(|| {
                let wave = self.waves.get(id)?;
                let owner = wave.owner_id()?;
                self.substrate
                    .entities
                    .get(owner)
                    .and_then(|entity| entity.lift().target())
                    .map(|target| (owner, target))
            })
            .flatten();
        let beam_was_active = self
            .waves
            .get(id)
            .is_some_and(|wave| wave.active_geometry());
        let terrain = self.map.resolved_terrain.as_ref();
        let (request, result) = self
            .waves
            .advance_one(id, context, terrain)
            .expect("wave remained present for its Logic slot");
        // A wave whose tracking failed (`active_geometry` cleared) stops
        // drawing its magnetic beam; under `RuleSet::releases_lift_without_beam`
        // its held victim goes too, without waiting for the fade's terminal UnInit.
        let beam_gone = result.uninitialized
            || (beam_was_active
                && self
                    .waves
                    .get(id)
                    .is_some_and(|wave| !wave.active_geometry()));
        if beam_gone {
            if let Some((owner, target)) = held_by_this_wave
                && self
                    .substrate
                    .entities
                    .get(owner)
                    .is_some_and(|entity| entity.lift().target() == Some(target))
            {
                self.release_locomotor(owner, true, rules, ctx.overlay_registry, &mut ctx.effects);
            }
        }
        // Fade-terminal UnInit dispatches exact pointer expiry before the
        // stale AI-20 cell vector is damaged on AI-21.
        if result.uninitialized {
            self.active_wave_links.clear_wave(id);
        }
        if let Some(request) = request {
            self.commit_logic_wave_damage_request(
                rules,
                ctx.overlay_registry,
                &request,
                &mut ctx.effects,
            );
            self.waves.return_damage_cells(request);
        }
        if !result.alive {
            let retired = self.retire_non_entity_object(
                id,
                super::UninitContext::new(rules).with_effects(&mut ctx.effects),
            );
            debug_assert!(retired);
        }
        ObjectAiOutcome::visited()
    }

    /// Dispatch one current LogicVector slot. A finishing death sequence calls
    /// UnInit synchronously here, so compacting removal is visible before the
    /// scheduler increments its cursor.
    pub(super) fn object_ai_visit_one_with_effects(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> ObjectAiOutcome {
        #[cfg(feature = "unit-ai-split")]
        let _visit_guard = crate::sim::world::unit_ai_profile::Guard::new(
            crate::sim::world::unit_ai_profile::VISIT,
        );
        let mut outcome = ObjectAiOutcome::visited();
        let kind = {
            #[cfg(feature = "unit-ai-split")]
            let _classify_guard = crate::sim::world::unit_ai_profile::Guard::new(
                crate::sim::world::unit_ai_profile::CLASSIFY,
            );
            self.substrate
                .object_stores(
                    &self.terrain_objects,
                    &self.projectiles,
                    &self.waves,
                    self.map.smudge_grid.as_ref(),
                )
                .kind_of(id)
        };
        // These kinds' whole turn is this dispatch.
        let _area = {
            use crate::sim::frame_profile::{area, phase};
            match kind {
                Some(ObjectKind::Projectile | ObjectKind::Wave) => Some(area(phase::BULLETS)),
                Some(
                    ObjectKind::Anim
                    | ObjectKind::VoxelAnim
                    | ObjectKind::Spotlight
                    | ObjectKind::ParticleSystem,
                ) => Some(area(phase::EFFECTS)),
                _ => None,
            }
        };
        match kind {
            Some(ObjectKind::Entity) => {}
            Some(ObjectKind::Anim) => {
                match self.visit_anim(id, rules, ctx.overlay_registry, &mut ctx.effects) {
                    Ok(changed) => outcome.bridge_state_changed = changed,
                    Err(error) => {
                        outcome.frame_error = Some(super::FrameAdvanceError::new(
                            self.session.tick(),
                            self.session.binary_frame(),
                            id,
                            error.to_string(),
                        ))
                    }
                }
                return outcome;
            }
            Some(ObjectKind::Spotlight) => {
                self.visit_spotlight(
                    id,
                    rules,
                    super::UninitContext::new(rules).with_effects(&mut ctx.effects),
                );
                return outcome;
            }
            Some(ObjectKind::VoxelAnim) => {
                match self.visit_voxel_anim(id, rules, &mut ctx.effects) {
                    Ok(changed) => outcome.bridge_state_changed = changed,
                    Err(error) => {
                        outcome.frame_error = Some(super::FrameAdvanceError::new(
                            self.session.tick(),
                            self.session.binary_frame(),
                            id,
                            error.to_string(),
                        ))
                    }
                }
                return outcome;
            }
            Some(ObjectKind::ParticleSystem) => {
                let _particles = crate::sim::frame_profile::particle_area();
                crate::sim::particles::system_ai::tick_particle_system(
                    self,
                    rules,
                    id,
                    super::UninitContext::new(rules).with_effects(&mut ctx.effects),
                );
                return outcome;
            }
            Some(ObjectKind::Terrain) => {
                // TerrainClass::AI @ 0x0071C730 calls ObjectClass::AI first
                // (`0x0071C738`), whose entry Ares hooks
                // (`ObjectClass_Update_AlphaLight`).
                if rules.ares() {
                    update_alpha_shape(
                        &self.substrate.entities,
                        &self.substrate.anims,
                        &self.substrate.voxel_anims,
                        &self.substrate.particle_systems,
                        &self.interner,
                        &self.terrain_objects,
                        &self.projectiles,
                        self.map.resolved_terrain.as_ref(),
                        &self.power_states,
                        &mut self.alpha_shapes,
                        self.session.binary_frame(),
                        id,
                        ObjectKind::Terrain,
                        rules,
                    );
                }
                object_ai_sounds(
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.object_custom_sounds,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    id,
                    rules,
                    &mut ctx.effects,
                );
                match crate::sim::terrain_spawn::tick_terrain_object_ai(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.load_objects,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &mut self.projectiles,
                    &self.houses,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    id,
                    rules,
                    ctx.overlay_registry,
                ) {
                    Ok(true) => {
                        // Phobos `TerrainClass_AI_Crumbling` reaches
                        // `Frames / 2`: the ordinary destroy effect and
                        // UnInit tail runs now, not in the lethal hit.
                        if let Some((cell, spawns_tiberium)) = self
                            .terrain_objects
                            .get(id)
                            .map(|terrain| (terrain.cell(), terrain.spawns_tiberium()))
                        {
                            let mut finalizing = std::collections::BTreeSet::from([id]);
                            self.terrain_lethal_uninit(
                                crate::sim::terrain_object::TerrainLethalDamage {
                                    stable_id: id,
                                    cell,
                                    spawns_tiberium,
                                    crumbles: true,
                                },
                                &mut finalizing,
                                crate::sim::world::UninitContext::new(rules)
                                    .with_effects(&mut ctx.effects),
                            );
                        }
                    }
                    Ok(false) => {}
                    Err(error) => {
                        outcome.frame_error = Some(super::FrameAdvanceError::new(
                            self.session.tick(),
                            self.session.binary_frame(),
                            id,
                            error.to_string(),
                        ));
                    }
                }
                return outcome;
            }
            Some(ObjectKind::Projectile) => return self.visit_logic_bullet(id, rules, ctx),
            Some(ObjectKind::Wave) => return self.visit_logic_wave(id, rules, ctx),
            // Neither joins Logic (`ObjectKind::joins_logic`).
            Some(ObjectKind::Smudge | ObjectKind::Particle) | None => {
                return ObjectAiOutcome::default();
            }
        }

        // The class blocks below read the category column once: nothing
        // before the building's dispatcher can remove the object, and a
        // removed object's blocks are skipped as before (VERA-only reads).
        let mut category = self.substrate.entities.category_of(id);
        // Building43FB20 samples its operational edge before delayed Health0
        // cleanup. A live dying-animation diversion must not skip that edge.
        // An edge runs the4549B0 dispatcher, then43FBEF stores the sample;
        // `Simulation::visit_building_operational_for_test` repeats this order
        // for the tests that visit one building. Any other class answers no
        // edge there.
        if category == Some(EntityCategory::Structure)
            && let Some(operational) = visit_building_operational(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                &self.map,
                &self.power_states,
                &self.super_weapons,
                id,
                rules,
                &mut ctx.effects,
            )
        {
            self.dispatch_building_operational(id, rules, ctx.overlay_registry, &mut ctx.effects);
            super::gap_generator::store_last_operational(
                &mut self.substrate.entities,
                id,
                operational,
            );
            // The dispatcher's callbacks may have removed the building.
            category = self.substrate.entities.category_of(id);
        }
        // `BuildingClass_AI_Radiation @ 0x43FB23` follows that edge sample and
        // runs for every live building each frame. The function keeps the
        // retail path inert while the game's Phobos switch is off.
        if category == Some(EntityCategory::Structure)
            && let Some(dose) = building_radiation_dose(
                &self.receiver_fixture,
                &self.substrate.entities,
                &self.interner,
                &self.radiation,
                self.session.binary_frame(),
                rules,
                id,
            )
            && let Some(receipt) = apply_radiation(
                self,
                rules,
                id,
                dose,
                ctx.overlay_registry,
                &mut ctx.effects,
            )
        {
            outcome.bridge_state_changed |= receipt.bridge_state_changed;
            outcome.destroyed_structure |= receipt.structure_destroyed;
        }
        // `UnitClass::AI` opens with an offline Unit's sparks
        // (`0x007360C9..0x007361A4`), ahead of its tube and Temporal tests.
        // A Unit took none of the building blocks above, so it still stands.
        if category == Some(EntityCategory::Unit) {
            deactivated_unit_sparks(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &mut self.alpha_shapes,
                self.session.binary_frame(),
                id,
                rules,
            );
            // `0x007361A9..0x00736204`, right after the sparks and ahead of
            // Temporal, the tube test and FootClass::AI: a draining Floating
            // Disc re-checks the building under it every 16th frame and drops
            // the link when it has drifted off, then removes a ray left with
            // no link. A quiet unit drains nothing (`world::quiet_units`).
            if !self.quiet(id) {
                crate::sim::credit_income::drain_unit_ai_step(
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
                    &self.houses,
                    &mut self.expiry_listeners,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &mut self.alpha_shapes,
                    id,
                    rules,
                );
            }
        }
        let Some((slot, entity)) = self.substrate.entities.get_in_hot_slot(id) else {
            return ObjectAiOutcome::default();
        };
        let status = self.substrate.entities.status_at(slot);
        let quiet = self.substrate.entities.is_quiet_at(slot);
        // A member past its UnInit (`+0x90` clear) that Logic still holds: a
        // rider killed inside an open-topped transport stays in the vector
        // until its destructor (`0x005F3D75`). `FootClass::AI @ 0x004DA530`
        // returns at its IsAlive test (`0x004DA53E`), as do the class bodies
        // after it (`0x0051BCA4`, `0x007365BB`, `0x00414DA8`).
        // Residual: `TechnoClass::AI @ 0x006F9E50` runs for it first, up to
        // its IsAlive test at `0x006FA735` (`0x006FA23C` for a voxel body):
        // the target-validity drops, the `+0xC4` counter, MissionClass::AI's
        // sound block, the Slave and Capture manager updates, and the passive
        // scan, which for a rider on Guard with its scan timer due writes
        // that timer and draws from the Scenario RNG (`0x00709820`). VERA
        // runs none of them. Trigger: a transport dies ahead of its rider's
        // Logic slot with that timer due; effect: the Scenario stream differs
        // from gamemd's by those draws, every other write lands on an object
        // freed at this frame's drain; rare; VERA peers stay in step.
        if !status.is_object_alive() {
            return outcome;
        }
        // An infantry corpse is no dying object: it keeps IsAlive at Health 0
        // and takes the ordinary visit below (`world::infantry_death`).
        if status.is_dying() {
            let sequence_set = self.interner.animation_sequence(entity.type_ref(), rules);
            let finished = crate::sim::animation::tick_dying_animation(
                self.substrate
                    .entities
                    .death_sprite_mut(id)
                    .and_then(|(_, anim)| anim),
                sequence_set,
                self.session.game_options(),
            );
            if finished {
                self.uninit_with_context(
                    id,
                    super::UninitContext::new(rules).with_effects(&mut ctx.effects),
                );
            }
            return outcome;
        }

        // Infantry traversing a map tunnel tube skip the temporal prologue and
        // ordinary mission body; vehicles still run temporal/death-frame checks
        // before deferring to the tunnel movement step later in the turn.
        if entity.category() == EntityCategory::Infantry && !quiet && entity.active_tube().is_some()
        {
            return outcome;
        }

        let category = entity.category();
        techno_ai_shell(self, id, category, quiet, rules, ctx, &mut outcome);
        outcome
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn object_ai_visit_one(
        &mut self,
        id: u64,
        rules: Option<&RuleSet>,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> bool {
        self.object_ai_visit_one_with_effects(
            id,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            ctx,
        )
        .visited
    }

    /// [`Simulation::object_ai_stage`] with the world context the dispatched
    /// mission handler bodies need (the production spine entry).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn object_ai_stage_with(
        &mut self,
        rules: Option<&RuleSet>,
        ctx: &mut ObjectAiCtx<'_>,
    ) {
        let visited = self.object_ai_walk(cfg!(debug_assertions), rules, ctx);

        #[cfg(debug_assertions)]
        debug_assert_eq!(
            visited
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            visited.len(),
            "object_ai_stage visited one live object more than once",
        );

        #[cfg(not(debug_assertions))]
        let _ = visited;
    }

    /// The walk: visit every live, present object slot once in live order.
    /// Objects on the SHP death sequence (the dying mark) retain their slot
    /// while it runs but do not enter the ordinary per-category shell; an
    /// infantry corpse does. When `record`, return the
    /// visited ids in order (debug/test observation); otherwise the returned
    /// `Vec` is empty and unallocated.
    #[cfg(any(test, feature = "test-support"))]
    fn object_ai_walk(
        &mut self,
        record: bool,
        rules: Option<&RuleSet>,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> Vec<u64> {
        let mut visited: Vec<u64> = Vec::new();
        self.for_each_live_object(|sim, id| {
            if sim.object_ai_visit_one(id, rules, ctx) && record {
                visited.push(id);
            }
        });
        visited
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// AircraftAI41505E..415085 consumes a pending release after Ready/Commence,
    /// using the resulting native Mission+AC, including when an order interrupts
    /// Attack. It neither reads nor clears the separate readiness latch+6D2.
    fn aircraft_ammo_after_commence(&mut self, id: u64) {
        let due = self.entities.slot_of(id).is_some_and(|slot| {
            self.entities.category_at(slot) == EntityCategory::Aircraft
                && self.entities.mission_at(slot).current().raw() != 1
        });
        if due && let Some(ammo) = self.entities.get_mut(id).and_then(GameEntity::ammo_mut) {
            ammo.consume_release(false);
        }
    }
}

/// Per-category AI dispatch shell.
///
/// Each category owns its turn order in one function, while the shared
/// Temporal, OnEarlyUpdate and Techno mission phases keep single owners.
/// `match category` — NO trait / dyn / vtable (invariant #2). The match is
/// exhaustive over the four real variants (no `_` arm), so a future
/// `EntityCategory` addition is a compile error, intentionally.
fn techno_ai_shell(
    sim: &mut Simulation,
    id: u64,
    category: EntityCategory,
    quiet: bool,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {
    match category {
        EntityCategory::Unit => unit_ai_turn(sim, id, quiet, rules, ctx, outcome),
        EntityCategory::Infantry => infantry_ai_turn(sim, id, quiet, rules, ctx, outcome),
        EntityCategory::Structure => structure_ai_turn(sim, id, quiet, rules, ctx, outcome),
        EntityCategory::Aircraft => aircraft_ai_turn(sim, id, quiet, rules, ctx, outcome),
    }
}

fn unit_ai_turn(
    sim: &mut Simulation,
    id: u64,
    quiet: bool,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {
    if techno_ai_temporally_frozen(sim, id, quiet, rules, ctx, outcome) {
        return;
    }
    if !unit_ai_header(sim, id, quiet, rules, ctx) {
        return;
    }
    if !techno_ai_early_update(sim, id, rules, ctx) {
        return;
    }
    unit_techno_bracket(sim, id, rules, ctx, outcome);
}

fn infantry_ai_turn(
    sim: &mut Simulation,
    id: u64,
    quiet: bool,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {
    if techno_ai_temporally_frozen(sim, id, quiet, rules, ctx, outcome) {
        return;
    }
    infantry_ai_header(sim, id, rules);
    if !techno_ai_early_update(sim, id, rules, ctx) {
        return;
    }
    infantry_ai_body(sim, id, rules, ctx, outcome);
}

fn structure_ai_turn(
    sim: &mut Simulation,
    id: u64,
    quiet: bool,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {
    let turret_rotate_sample = structure_ai_pre_temporal(sim, id, rules, ctx);
    if techno_ai_temporally_frozen(sim, id, quiet, rules, ctx, outcome) {
        return;
    }
    if !techno_ai_early_update(sim, id, rules, ctx) {
        return;
    }
    structure_ai_body(sim, id, rules, ctx, outcome, turret_rotate_sample);
}

fn aircraft_ai_turn(
    sim: &mut Simulation,
    id: u64,
    quiet: bool,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {
    aircraft_ai_head(sim, id);
    if techno_ai_temporally_frozen(sim, id, quiet, rules, ctx, outcome) {
        return;
    }
    if !techno_ai_early_update(sim, id, rules, ctx) {
        return;
    }
    aircraft_ai_body(sim, id, rules, ctx, outcome);
}

/// Each leaf runs its chain head's TemporalClass::Update first (Unit
/// 0x00736204, Infantry 0x0051BB6E, Aircraft 0x00414BDB; a Building after
/// its damage fire at 0x0043FC39, 0x0043FCF9) and a warped object returns
/// before the common Techno body. VERA's object turn then skips its
/// locomotor for the same reason.
fn techno_ai_temporally_frozen(
    sim: &mut Simulation,
    id: u64,
    quiet: bool,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) -> bool {
    // A quiet unit is neither warped nor warping (`world::quiet_units`).
    // `quiet` is the mark the caller read with the entity: only an Aircraft
    // or a Structure, neither ever quiet, is written between.
    !quiet && sim.temporal_ai_prologue(id, rules, ctx, &mut outcome.bridge_state_changed)
}

/// Unit gates between TemporalClass::Update and TechnoClass::AI_Update's
/// shared OnEarlyUpdate block, in native order:
/// Unit73635B..7363A3 (art death frames), Tube gate, firing counter
/// Unit7363C9..7363DE, Hunt queue 7363DE..73645B and Ready/Commence
/// 736465/736473.
fn unit_ai_header(
    sim: &mut Simulation,
    id: u64,
    quiet: bool,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> bool {
    // Unit73635B..7363A3: the art `DeathFrames=` count, which may end it.
    if sim.unit_death_count(id, rules, ctx.overlay_registry, &mut ctx.effects) {
        return false;
    }
    if !quiet
        && sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.active_tube().is_some())
    {
        return false;
    }
    // Unit7363C9..7363DE precedes Hunt/Ready/Foot AI, after the existing
    // Tube, death and Temporal entry gates. Limboed Units have no Logic visit.
    if let Some(counter) = sim
        .substrate
        .entities
        .unit_firing_counter_mut_if(id, |counter| counter.counting())
    {
        crate::sim::animation::tick_unit_firing_counter(counter);
    }
    // Unit736465/736473 and Infantry51BC1C/51BC51 run Ready/Commence
    // before Foot -> Techno AI. Commence clears+C4; Techno6FA646..655 then
    // increments it and dispatches. Native Anytown mission_order first visit
    // ends at counter1. Promoting at the dispatch point erased that increment
    // and let Techno's preceding readers observe the previous mission.
    // `UnitClass::AI`'s Hunt queue (`0x007363DE..0x0073645B`) comes right
    // before its Ready/Commence.
    crate::sim::mcv_deploy::ai_queue_hunt(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.substrate.miners,
        &sim.interner,
        &sim.session,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.ext_modules,
        id,
        rules,
    );
    sim.mission_host_promote(id, sim.session.binary_frame(), rules);
    true
}

fn infantry_ai_header(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    // InfantryClass::AI's Ready/Commence (51BC51) precedes its Health reset
    // at 51BC57 and FootClass::AI, which reaches the common Techno body.
    sim.mission_host_promote(id, sim.session.binary_frame(), rules);
    // `InfantryClass::AI`'s Health reset (`0x0051BC57`) precedes
    // `FootClass::AI`, and with it the Techno body below.
    sim.substrate.infantry_health_reset(id);
}

fn structure_ai_pre_temporal(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> bool {
    // Phobos BuildingClass_AI_PoweredKillSpawns (hook 0x0043FBEF), at the
    // start of BuildingClass::Update before its damage fire and Techno AI.
    crate::sim::spawn_manager::phobos_powered_kill_spawns(sim, rules, id, &mut ctx.effects);
    sim.building_update_world()
        .update_building_damage_fire(id, rules);
    // `BuildingClass::Update`'s turret-rotation sample
    // (reference/Steam `0x0043FCC7..0x0043FCF9`) is taken after damage fire,
    // before `TemporalClass::Update` and the `TechnoClass::AI_Update` call at
    // `0x0043FE56`, whose early block consumes it. Only a structure writes it.
    sample_building_turret_rotation(
        &sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame(),
        id,
        rules,
    )
}

/// Shared TechnoExt::OnEarlyUpdate block, after every category's own
/// Temporal/death/count/Ready header and before the category's Mission body.
/// Returns false when a death condition aborted the visit.
fn techno_ai_early_update(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> bool {
    // `TechnoClass_AI @ 0x6F9E50+0x5 -> TechnoExt::OnEarlyUpdate ->
    // ApplyMindControlRangeLimit`, after the leaf's own steps and before the
    // common Techno body's estimated-health recover.
    // Its shield, passenger and death steps below act only on an object with
    // a shield, a type that deletes passengers or a type with AutoDeath. One
    // read says which, as each step's own read would: the shield update
    // changes no type, and the death step's answer is read again after a
    // passenger deletion, which can.
    let (shielded, deletes_passengers, mut auto_dies) =
        sim.substrate
            .entities
            .get(id)
            .map_or((false, false, false), |entity| {
                let object = sim.interner.object_type(entity.type_ref(), rules);
                (
                    entity.shield().is_some(),
                    object.is_some_and(|object| object.phobos_passenger_deletion().is_some()),
                    object.is_some_and(|object| object.phobos_auto_death().behavior.is_some()),
                )
            });
    // OnEarlyUpdate runs UpdateShield first, after the leaf's freeze and
    // death returns. A thawed object can reach it with an erase head.
    if shielded {
        let scope_depth = sim.object_placement_scope_depth();
        let mut shield_world = crate::sim::shield::ShieldWorld {
            object_placement_scope_depth: scope_depth,
            substrate: &mut sim.substrate,
            interner: &mut sim.interner,
            terrain_objects: &mut sim.terrain_objects,
            ore_growth_config: &sim.ore_growth_config,
            ore_growth_state: &mut sim.ore_growth_state,
            houses: &sim.houses,
            house_alliances: &sim.house_alliances,
            session: &sim.session,
            rng: &mut sim.scenario_rng,
            native_unique_ids: &mut sim.native_unique_ids,
            lifecycle_test_events: &mut sim.lifecycle_test_events,
            sounds: &mut sim.sound_events,
            projectiles: &mut sim.projectiles,
            resolved_terrain: &mut sim.map.resolved_terrain,
            shared_cell_dummy: &sim.map.shared_cell_dummy,
            overlay_grid: &mut sim.map.overlay_grid,
            smudge_grid_slot: &mut sim.map.smudge_grid,
            dirty_cells: &mut sim.dirty_cells,
            alpha_shapes: &mut sim.alpha_shapes,
            fog: &mut sim.fog,
            expiry_listeners: &mut sim.expiry_listeners,
            power_states: &sim.power_states,
        };
        let shield_emissions = crate::sim::shield::tick(&mut shield_world, id, rules);
        drop(shield_world);
        let shield_detonations = crate::sim::shield::shield_break_detonations(
            &mut sim.interner,
            shield_emissions.into_shots(),
            rules,
        );
        sim.commit_projectile_detonations(
            rules,
            ctx.overlay_registry,
            &shield_detonations,
            &mut ctx.effects,
        );
    }
    // Phobos `TechnoExt::OnEarlyUpdate -> EatPassengers`
    // (`Ext/Techno/Body.Update.cpp:261`), after the shield update and before
    // the mind-control range limit. A deletion's notes apply at once, where
    // native's call ends.
    if deletes_passengers {
        sim.eat_passengers(rules, id, &mut ctx.effects);
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
        // A deletion's kill raises the module FatalDamage event, whose
        // trigger can convert this transport to or from an AutoDeath type.
        auto_dies = sim.substrate.entities.get(id).is_some_and(|entity| {
            sim.interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.phobos_auto_death().behavior.is_some())
        });
    }
    #[cfg(feature = "phobos")]
    sim.apply_mind_control_range_limit(id, rules, ctx.overlay_registry, &mut ctx.effects);
    // Phobos `TechnoExt::OnEarlyUpdate` (`Ext/Techno/Body.Update.cpp:26-29`):
    // `CheckDeathConditions` runs after the mind-control range limit; a true
    // answer aborts the visit before `ApplyInterceptor`, once its `KillSelf`
    // notes have applied.
    if auto_dies {
        let died = sim.check_auto_death(id, rules);
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
        if died {
            return false;
        }
    }
    // Techno6F9F6E..9F precedes veterancy promotion, missions and acquisition for every
    // Techno category. object_ai_visit_one excludes the entry-active Tube leaf
    // before this common owner. Actual health and this retained estimate differ.
    if sim
        .substrate
        .entities
        .recover_estimated_health(id, None, sim.session.binary_frame())
    {
        // A full visit also invalidates the actor's current turn plan.
        sim.substrate.entities.wake(id);
    }
    true
}

fn infantry_ai_body(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {
    // InfantryClass::AI promotes queued missions via Ready→Commence
    // (`0x0051BC51`/`0x0051BF03`); fear, fire and sequence run in
    // the later Infantry object-turn slots, through their shared owners.
    // Infantry reach the common Techno AI body through the same foot-leaf
    // call units do, so they run the same off-mission clear and passive
    // block in the same order. Idle infantry are the majority of on-map
    // objects; without this a squad holding a chokepoint does nothing until
    // something shoots it. A passenger inside a closed transport is gated
    // out by the mission read, an open-topped transport's rider scans from
    // the Guard its boarding gave it (`SetInOpenTransport 0x00710470`), and
    // a garrisoned occupant's weapon is fired by its building
    // (`BuildingClass::GetWeapon @ 0x004526F0`).
    // The supported Foot mission cadence branches run here as well.
    if !techno_common_steps(sim, id, rules, ctx.overlay_registry, &mut ctx.effects, None) {
        return;
    }
    clear_passive_target_off_mission(sim, id, rules);
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    if !mission_counter_step(sim, id, rules, ctx, outcome) {
        return;
    }
    match dispatch_foot_mission(sim, id, rules, ctx) {
        Ok(changed) => outcome.bridge_state_changed |= changed,
        Err(error) => {
            outcome.frame_error = Some(super::FrameAdvanceError::new(
                sim.session.tick(),
                sim.session.binary_frame(),
                id,
                error.to_string(),
            ));
            return;
        }
    }
    passive_acquire_step(sim, id, rules, ctx);
    if !techno_after_acquisition(sim, id, rules, ctx, outcome) {
        return;
    }
    target_reach_step(sim, id, rules, ctx.overlay_registry, &mut ctx.effects);
    techno_common_post(sim, id, rules, &mut ctx.effects);
}

fn structure_ai_body(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
    turret_rotate_sample: bool,
) {
    structure_ai_update_animation(sim, id, rules);
    // The ready check after UpdateAnimation (`0x0043FE27`).
    building_missions::ready_commence(&sim.session, &mut sim.substrate, id, true);
    if !techno_common_steps(
        sim,
        id,
        rules,
        ctx.overlay_registry,
        &mut ctx.effects,
        Some(turret_rotate_sample),
    ) {
        return;
    }
    // Buildings run the SAME common Techno AI body units do: the
    // off-mission clear, the `+0xC4` count, the mission dispatch and
    // then the passive block, which is how a defence on Guard picks
    // its targets. A building commences a queued mission only at
    // Update's ready checks, never here.
    clear_passive_target_off_mission(sim, id, rules);
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    if !mission_counter_step(sim, id, rules, ctx, outcome) {
        return;
    }
    building_missions::dispatch(sim, id, rules, ctx, &mut outcome.bridge_state_changed);
    if sim
        .substrate
        .entities
        .status(id)
        .is_none_or(crate::sim::entity_store::HotStatus::is_dying)
    {
        return;
    }
    passive_acquire_step(sim, id, rules, ctx);
    if !techno_after_acquisition(sim, id, rules, ctx, outcome) {
        return;
    }
    // The Gattling block after the Techno AI (`0x0043FE5B..0x0043FF8B`).
    techno_common_post(sim, id, rules, &mut ctx.effects);
    // Ares BuildingClass_Update_SensorArray10016E30 (hook43FE69),
    // after Update's IsAlive test.
    if rules.ares() && ai_alive(&sim.substrate, id) {
        sim.building_update_world()
            .update_ares_sensor_array(id, rules, ctx.overlay_registry);
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    }
    building_missions::gattling_idle(&sim.interner, &sim.session, &mut sim.substrate, id, rules);
    // The ready check after the Techno AI (`0x0043FF91`).
    building_missions::ready_commence(&sim.session, &mut sim.substrate, id, false);
    building_missions::apply_queued_body(&sim.session, &mut sim.substrate, id);
    // Building440042..440074 samples Health AFTER its queued body
    // and BEFORE delayed fire/paid repair. Engineer701410 itself
    // deliberately does not invalidate the House.
    Simulation::sample_building_health_for_house_update(
        &mut sim.substrate,
        &sim.houses,
        &mut sim.power_states,
        id,
    );
    structure_ai_tail(sim, id, rules, ctx, outcome);
}

/// BuildingClass::UpdateAnimation's pre-Techno work: ProduceCash
/// (`0x0043FD2C`), depot raise, absorb, storage, slot-anim light and the
/// StageClass step, all before the `0x0043FE56` TechnoClass::AI call.
fn structure_ai_update_animation(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    // Building43FC39 damage-fire (run above, before the warp
    // update) and43FD2C ProduceCash precede the shared Techno call
    // at43FE56. A yellow-crossing selfheal must not retire damage
    // fire one native frame early.
    let mut world = sim.building_update_world();
    world.produce_cash_step(id, rules);
    // UpdateAnimation's depot raise (`0x00450A86..0x00450B34`) runs
    // just before its InfantryAbsorb block (`0x00450B34`).
    world.update_depot_raise_anim(id, rules);
    world.update_building_absorb_anim(id, rules);
    world.update_building_storage_anims(id, rules);
    // UpdateAnimation's slot-anim light (`0x00450A47..0x00450A77`).
    world.relight_building_anims(id);
    world.update_animation(id, rules);
}

fn structure_ai_tail(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {
    if structure_ai_retire_zero_health(sim, id, rules, ctx) {
        return;
    }
    // ProcessDelayedFire (`0x004400F4`), then
    // BuildingClass::UpdateRepairAndPower (`0x004401B6`): the
    // computer's low-credit sale or auto-repair start, then the
    // repair step.
    building_missions::process_delayed_fire(sim, id, rules, ctx, &mut outcome.bridge_state_changed);
    Simulation::update_tesla_charge(
        &sim.interner,
        &mut sim.substrate,
        &sim.power_states,
        id,
        rules,
    );
    // Building4401A3..4401AF: allegiance belongs to this object's
    // AI tail, before repair/power and factory work. Earlier
    // native returns admit only a live, nonzero-health building.
    if sim
        .substrate
        .entities
        .get_with_core(id)
        .is_some_and(|(entity, core)| {
            let status = core.status();
            status.is_object_alive()
                && core.health().current() != 0
                && !status.is_warped_out()
                && !entity.is_warping_in()
        })
    {
        outcome.ownership_changed |=
            crate::sim::passenger::reconcile_civilian_garrison_owner_for_building(
                sim,
                rules,
                ctx.overlay_registry,
                id,
                &mut ctx.effects,
            );
    }
    sim.building_update_world()
        .update_repair_and_power(id, rules, ctx.overlay_registry);
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    // A `Factory=` type's own production (`0x004401BB..0x004401CD`).
    let has_factory = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| sim.object_type(entity.type_ref(), rules))
        .is_some_and(|ty| ty.has_factory());
    if has_factory {
        crate::sim::production::factory_ai(sim, rules, id, ctx.overlay_registry, &mut ctx.effects);
    }
    // BuildingClass::Update consumes the shared C4/PostMortem latch at
    // its late tail. Keep the forced receiver inline in this object's
    // LogicVector visit so nested death effects precede the next slot.
    sim.tick_pending_building_detonation(id, rules, ctx.overlay_registry, &mut ctx.effects);
    // Ares BuildingClass_Update_FirestormWall (10014B40, hook
    // 0x440378) ahead of the range drop: a `Firestorm.Wall` section's
    // flicker and victims (`UpdateFirewall(false)`).
    if rules.ares()
        && sim.substrate.entities.get(id).is_some_and(|entity| {
            sim.object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.building_type_ext().firestorm_wall)
        })
    {
        sim.ares_update_firewall(id, false, rules, ctx.overlay_registry, &mut ctx.effects);
    }
    // The range drop that ends the Update (`0x00440378`).
    sim.building_update_world().range_drop(id, rules);
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
}

/// Building440072..4400F1 retires a building at Health 0 once its shared
/// C4/death fuse has run out. Returns true when this turn ended there.
fn structure_ai_retire_zero_health(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> bool {
    if !sim
        .substrate
        .entities
        .health(id)
        .is_some_and(|health| health.current() == 0)
    {
        return false;
    }
    // One that outlived its killing blow (an `Explodes=` type or one dying
    // while Selling, whose DestructionEffects armed a zero fuse,
    // `0x00441C43`) and a zero-HP map building that never entered
    // ReceiveDamage (SOV01's collapsed CASANF10; its constructor's fuse has
    // duration0). An armed fuse with time left holds it. Then Limbo ->
    // SpawnSurvivors (a second round for the former, under the NoSurvivor
    // its killing blow left) -> UnInit -> AfterDestruction, without
    // inventing a fatal hit. Its Logic visit reaches here: Update leaves
    // earlier only for a warp (`0x0043FD14`, `0x0043FD26`) or a cleared
    // IsAlive (`0x0043FE63`), and Techno AI's self-heal skips Health 0
    // (`0x0070BE80`).
    // Steam gamemd control: object_health.py --building-zero-health and
    // building_zero_health.{json,meta.json}. This caller draws no RNG and
    // writes no timer. Anim retirement, Limbo/detach, survivor draws/smudges
    // and rubble stay with their existing owners.
    sim.clear_building_damage_fire_slots(id, rules);
    let ready = sim.substrate.entities.get(id).is_some_and(|entity| {
        entity
            .building
            .pending_c4_detonation
            .pending()
            .is_none_or(|pending| pending.timer().remaining(sim.session.binary_frame() as i32) == 0)
    });
    if ready {
        let mut context = super::UninitContext::new(rules).with_effects(&mut ctx.effects);
        sim.techno_limbo_with_context(id, context.reborrow());
        // `0x004400CB..0x004400D4`: SpawnSurvivors(C4AppliedBy).
        sim.spawn_building_survivors(
            rules,
            ctx.overlay_registry,
            id,
            |sim, (cell_rx, cell_ry)| {
                commit_building_survivor_smudge(sim, cell_rx, cell_ry, rules, ctx.overlay_registry);
            },
            context.effects(),
        );
        sim.apply_fatal_lifecycle_stage(
            rules,
            crate::sim::combat::FatalLifecycleStage::AfterDeathEffects,
            id,
            EntityCategory::Structure,
            context,
        );
    }
    true
}

fn commit_building_survivor_smudge(
    sim: &mut Simulation,
    cell_rx: u16,
    cell_ry: u16,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) {
    super::commit_smudge_request_inline(
        sim.object_placement_scope_depth(),
        &mut sim.substrate.next_stable_object_id,
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        sim.session.binary_frame(),
        rules,
        overlay_registry,
        crate::sim::combat::SmudgeSpawnRequest::BuildingSurvivor { cell_rx, cell_ry },
    );
    sim.apply_call_follow_ups(rules, &mut super::FrameEffects::default());
}

fn aircraft_ai_head(sim: &mut Simulation, id: u64) {
    // AircraftClass::AI's first act, ahead of its TemporalClass::Update
    // (`0x00414BB9..0x00414BD4`): the `+0x6D2` latch clear.
    if let Some((entity, mission)) = sim.substrate.entities.get_mut_with_mission(id) {
        crate::sim::aircraft::ai_head_latch_clear(entity, *mission);
    }
}

fn aircraft_ai_body(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    outcome: &mut ObjectAiOutcome,
) {
    // AircraftClass::AI reaches the shared Foot/mission work before its
    // locomotor, but promotes via Ready→Commence only after Foot returns
    // (`0x0041504A`/`0x00415058`). Keep the counter here; the sole promotion
    // is `object_ai_post_movement_promote_one`.
    //
    // AircraftClass::AI drops an airborne or unsensed cloaked Target, then
    // reaches the common Techno AI body through FootClass::AI (`0x00414DA3`), so the
    // off-mission clear, the counter, MissionClass::AI and the passive
    // block run in AI_Update's order (`0x006FA5E8..0x006FA6EE`). The
    // retail fixed-wing types are `CanPassiveAquire=no`, so the block's
    // gate refuses them except on Move in a computer house's
    // `Aggressive=yes`, `Suicide=no` team (Korea's Black Eagles). A scan
    // takes nothing for an aircraft: with no `+0x3C4` override its mask 1
    // gives a zero flags word, which the class gate (`0x006F821A`) refuses
    // for every candidate; the scan's Scenario draw and timer remain.
    // Ares 3.0 AACombat (1005C190, hook 0x414D36) jumps past the
    // airborne drop to the cloaked-target test: an aircraft keeps an
    // airborne Target.
    let dropped = !rules.ares()
        && drop_airborne_target_step(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            id,
            rules,
        );
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    if !dropped {
        drop_unsensed_cloaked_target_step(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    }
    let frame = sim.session.binary_frame();
    crate::sim::aircraft::kratos_attitude::on_update(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        rules,
        frame,
        id,
    );
    if !techno_common_steps(sim, id, rules, ctx.overlay_registry, &mut ctx.effects, None) {
        kratos_aircraft_update_end(sim, id, rules);
        return;
    }
    clear_passive_target_off_mission(sim, id, rules);
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    if !mission_counter_step(sim, id, rules, ctx, outcome) {
        kratos_aircraft_update_end(sim, id, rules);
        return;
    }
    // MissionClass::AI, inside this slot and before Fly Process
    // (FootClass::AI4DA530). A Mission_Attack strike fires here.
    if let Some(receipt) = crate::sim::aircraft::dispatch_mission(sim, id, rules, ctx) {
        outcome.bridge_state_changed |= receipt.bridge_state_changed;
        outcome.destroyed_structure |= receipt.structure_destroyed;
    }
    passive_acquire_step(sim, id, rules, ctx);
    if !techno_after_acquisition(sim, id, rules, ctx, outcome) {
        kratos_aircraft_update_end(sim, id, rules);
        return;
    }
    techno_common_post(sim, id, rules, &mut ctx.effects);
    if rules.phobos() {
        aircraft_guard::aircraft_unlandable_damage(sim, id, rules, ctx);
    }
    kratos_aircraft_update_end(sim, id, rules);
}

fn kratos_aircraft_update_end(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    let frame = sim.session.binary_frame();
    crate::sim::aircraft::kratos_attitude::on_update_end(
        &mut sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        rules,
        frame,
        id,
    );
}

/// Named owner view for the long building-update parameter lists. Every
/// field keeps its authoritative owner; methods only forward to those owners
/// with the exact reference order they take.
struct BuildingUpdateWorld<'a> {
    object_placement_scope_depth: u32,
    object_placement_scope: &'a ObjectPlacementScope,
    substrate: &'a mut ObjectSubstrate,
    interner: &'a mut StringInterner,
    building_upgrade_art_names: &'a BuildingUpgradeArtNames,
    terrain_objects: &'a mut TerrainObjectStore,
    ore_growth_config: &'a OreGrowthConfig,
    ore_growth_state: &'a mut OreGrowthState,
    session: &'a ScenarioSession,
    scenario_rng: &'a mut SimRng,
    native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    fog: &'a mut FogState,
    lifecycle_test_events: &'a mut LifecycleTestEvents,
    lifecycle_outputs: &'a mut FrameChannel<LifecycleOutput>,
    sound_events: &'a mut FrameChannel<SimSoundEvent>,
    projectiles: &'a mut ProjectileStore,
    waves: &'a mut WaveStore,
    bombs: &'a BombList,
    active_wave_links: &'a ActiveWaveLinks,
    house_alliances: &'a HouseAlliances,
    houses: &'a mut Houses,
    expiry_listeners: &'a mut ExpiryListeners,
    map: &'a mut WorldMap,
    dirty_cells: &'a mut DirtyCells,
    power_states: &'a PowerStates,
    super_weapons: &'a SuperWeapons,
    alpha_shapes: &'a mut AlphaShapes,
    trigger_runtime: &'a TriggerRuntime,
}

impl Simulation {
    fn building_update_world(&mut self) -> BuildingUpdateWorld<'_> {
        let object_placement_scope_depth = self.object_placement_scope_depth();
        BuildingUpdateWorld {
            object_placement_scope_depth,
            object_placement_scope: &self.object_placement_scope,
            substrate: &mut self.substrate,
            interner: &mut self.interner,
            building_upgrade_art_names: &self.building_upgrade_art_names,
            terrain_objects: &mut self.terrain_objects,
            ore_growth_config: &self.ore_growth_config,
            ore_growth_state: &mut self.ore_growth_state,
            session: &self.session,
            scenario_rng: &mut self.scenario_rng,
            native_unique_ids: &mut self.native_unique_ids,
            fog: &mut self.fog,
            lifecycle_test_events: &mut self.lifecycle_test_events,
            lifecycle_outputs: &mut self.lifecycle_outputs,
            sound_events: &mut self.sound_events,
            projectiles: &mut self.projectiles,
            waves: &mut self.waves,
            bombs: &self.bombs,
            active_wave_links: &self.active_wave_links,
            house_alliances: &self.house_alliances,
            houses: &mut self.houses,
            expiry_listeners: &mut self.expiry_listeners,
            map: &mut self.map,
            dirty_cells: &mut self.dirty_cells,
            power_states: &self.power_states,
            super_weapons: &self.super_weapons,
            alpha_shapes: &mut self.alpha_shapes,
            trigger_runtime: &self.trigger_runtime,
        }
    }
}

impl BuildingUpdateWorld<'_> {
    fn update_building_damage_fire(&mut self, id: u64, rules: &RuleSet) {
        update_building_damage_fire(
            self.object_placement_scope_depth,
            self.substrate,
            self.interner,
            self.building_upgrade_art_names,
            self.terrain_objects,
            self.ore_growth_config,
            self.ore_growth_state,
            self.session,
            self.scenario_rng,
            self.native_unique_ids,
            self.fog,
            self.lifecycle_test_events,
            self.sound_events,
            self.projectiles,
            self.waves,
            self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            self.dirty_cells,
            self.power_states,
            self.alpha_shapes,
            id,
            rules,
            Some(&*self.houses),
        );
    }

    fn produce_cash_step(&mut self, id: u64, rules: &RuleSet) {
        crate::sim::credit_income::produce_cash_step(
            &mut self.substrate,
            &mut self.interner,
            &mut self.houses,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        );
    }

    fn update_depot_raise_anim(&mut self, id: u64, rules: &RuleSet) {
        update_depot_raise_anim(
            self.object_placement_scope_depth,
            self.substrate,
            self.interner,
            self.building_upgrade_art_names,
            self.terrain_objects,
            self.ore_growth_config,
            self.ore_growth_state,
            self.session,
            self.scenario_rng,
            self.native_unique_ids,
            self.fog,
            self.lifecycle_test_events,
            self.sound_events,
            self.projectiles,
            self.waves,
            self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            self.dirty_cells,
            self.power_states,
            self.alpha_shapes,
            id,
            rules,
        );
    }

    fn update_building_absorb_anim(&mut self, id: u64, rules: &RuleSet) {
        update_building_absorb_anim(
            self.object_placement_scope_depth,
            self.substrate,
            self.interner,
            self.building_upgrade_art_names,
            self.terrain_objects,
            self.ore_growth_config,
            self.ore_growth_state,
            self.session,
            self.scenario_rng,
            self.native_unique_ids,
            self.fog,
            self.lifecycle_test_events,
            self.sound_events,
            self.projectiles,
            self.waves,
            self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            self.dirty_cells,
            self.power_states,
            self.alpha_shapes,
            id,
            rules,
        );
    }

    fn update_building_storage_anims(&mut self, id: u64, rules: &RuleSet) {
        update_building_storage_anims(
            self.object_placement_scope_depth,
            self.substrate,
            self.interner,
            self.building_upgrade_art_names,
            self.terrain_objects,
            self.ore_growth_config,
            self.ore_growth_state,
            self.session,
            self.scenario_rng,
            self.native_unique_ids,
            self.fog,
            self.lifecycle_test_events,
            self.sound_events,
            self.projectiles,
            self.waves,
            self.houses,
            self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            self.dirty_cells,
            self.power_states,
            self.alpha_shapes,
            id,
            rules,
        );
    }

    fn relight_building_anims(&mut self, id: u64) {
        let frame = self.session.binary_frame();
        self.substrate.relight_building_anims(id, frame);
    }

    fn update_animation(&mut self, id: u64, rules: &RuleSet) {
        building_missions::update_animation(
            self.object_placement_scope_depth,
            self.substrate,
            self.interner,
            self.building_upgrade_art_names,
            self.terrain_objects,
            self.ore_growth_config,
            self.ore_growth_state,
            self.session,
            self.scenario_rng,
            self.native_unique_ids,
            self.fog,
            self.lifecycle_test_events,
            self.sound_events,
            self.projectiles,
            self.waves,
            self.houses,
            self.expiry_listeners,
            self.map,
            self.dirty_cells,
            self.power_states,
            self.super_weapons,
            self.alpha_shapes,
            id,
            rules,
        );
    }

    fn update_ares_sensor_array(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
    ) {
        update_ares_sensor_array(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            self.interner,
            self.session,
            self.fog,
            self.lifecycle_outputs,
            self.houses,
            self.power_states,
            id,
            rules,
            overlay_registry,
        );
    }

    fn update_repair_and_power(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
    ) {
        crate::sim::production::update_repair_and_power(
            self.substrate,
            self.interner,
            self.building_upgrade_art_names,
            self.terrain_objects,
            self.ore_growth_config,
            self.ore_growth_state,
            self.session,
            self.object_placement_scope,
            self.scenario_rng,
            self.native_unique_ids,
            self.fog,
            self.lifecycle_test_events,
            self.sound_events,
            self.projectiles,
            self.waves,
            self.houses,
            self.expiry_listeners,
            self.map,
            self.dirty_cells,
            self.power_states,
            self.alpha_shapes,
            self.trigger_runtime,
            rules,
            id,
            overlay_registry,
        );
    }

    fn range_drop(&mut self, id: u64, rules: &RuleSet) {
        building_missions::range_drop(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            self.bombs,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            self.interner,
            self.terrain_objects,
            self.session,
            self.fog,
            self.house_alliances,
            self.active_wave_links,
            self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.power_states,
            id,
            rules,
        );
    }
}

#[cfg(all(test, tests_sim_world_techno))]
mod tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai_selfheal_oracle_tests.rs"]
mod selfheal_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/signed_health_tests.rs"]
mod signed_health_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/ares_self_heal_tests.rs"]
mod ares_self_heal_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/mirage_disguise_tests.rs"]
mod mirage_disguise_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/targeting_delay_tests.rs"]
mod targeting_delay_tests;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::anim_class::update_building_damage_fire;
use crate::sim::ares_firestorm::ares_burn_flying_bullet;
use crate::sim::bomb::BombList;
use crate::sim::building_art::update_building_absorb_anim;
use crate::sim::building_art::update_building_storage_anims;
use crate::sim::building_art::update_depot_raise_anim;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::combat::world_receiver::{apply_radiation, building_radiation_dose};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::projectiles::module_flight_active;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_host_promote;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::{OreGrowthConfig, OreGrowthState};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::deactivated_unit_sparks;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::update_ares_sensor_array;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::{ActiveWaveLinks, WaveStore};
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::LifecycleOutput;
use crate::sim::world::ObjectPlacementScope;
use crate::sim::world::WorldMap;
use crate::sim::world::alpha_shape::update_alpha_shape;
use crate::sim::world::gap_generator::visit_building_operational;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::object_sound::object_ai_sounds;
use crate::sim::world::sim_combat_commit::wave_cell_target_position;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::turret_rotate_sound::sample_building_turret_rotation;
pub(crate) use building_missile::emp_cannon_detonate_self;
pub(crate) use building_missions::ares_prism_breaks_support;
pub(crate) use building_missions::ares_prism_change_owner;
pub(crate) use building_missions::ares_prism_shot_damage_add;
pub(crate) use building_missions::building_admits_target;
pub(crate) use building_retaliation::building_c4_alarm;
pub(crate) use building_retaliation::building_hit_retaliation;
pub use common_body::object_seen_by;
pub(crate) use common_body::object_visible_on_known_cell;
#[cfg(any(test, feature = "test-support"))]
pub use mission_handlers::infantry_idle_guard_pick_for_test;
pub use scan_batch::batch_target_scans;
#[cfg(any(test, feature = "test-support"))]
pub use scan_batch::batched_scans_used;
pub(crate) use scan_batch::finish_batched_scans;
pub(in crate::sim::world) use scan_batch::install_scan_answers;
pub(crate) use scan_batch::note_disguise_blink_started;
pub(in crate::sim::world) use scan_batch::release_batched_scan_pick;
pub use scan_batch::{PatrolReads, PatrolScans};
pub use target_scan::engage_check;
pub(crate) use target_scan::greatest_threat_represented;
pub use target_scan::selected_weapon_fire_error;
pub use target_scan::target_check;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/kratos_ai_attack_friendlies_tests.rs"]
mod kratos_ai_attack_friendlies_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/module_allied_target_tests.rs"]
mod module_allied_target_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/promotion_sound_tests.rs"]
mod promotion_sound_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai/surface_conversion_tests.rs"]
mod surface_conversion_tests;
