//! Retained DiskLaserClass shots, independently of their copied LaserDraws.
//!
//! Active YR: ctor4A7A30, Fire4A71A0, AI4A7340, Detach4A7900,
//! scalar destructor4A7C90 (equivalent body4A7B00). Logic55B5A1 visits
//! vector8A0208 backwards before LaserUpdate and the live object walk.
//! Native instructions and executable controls: tools/spatial_oracle/disk_laser.md.
//! No Logic/Display registration, native Create_ID or private deletion queue.

use super::{FrameEffects, SimSoundEvent, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::combat::TargetKind;
use crate::sim::combat::fire_coord::{FireSource, effect_target_coordinate, fire_coordinate};
use crate::sim::combat::laser::{LaserColor, construct};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::{object_get_coords, target_get_coords};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::DeferredDeleteQueue;
use crate::sim::world::LogicVector;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::display_layers::DisplayLayers;
use crate::util::native_x87::NativeF32Bits;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

/// Original4A6CF0 initializes8A0180 via its literal angles and retail trig.
/// The final two angles are235/257 degrees: this is not a regular16-gon.
/// Consumed original table controls are in disk_laser.json:ring_init.
const RING: [[i32; 2]; 16] = [
    [0, -240],
    [89, -222],
    [169, -169],
    [220, -93],
    [240, 0],
    [222, 89],
    [169, 169],
    [93, 220],
    [0, 240],
    [-89, 222],
    [-169, 169],
    [-220, 93],
    [-240, 0],
    [-222, -89],
    [-137, -196],
    [-54, -233],
];

/// Phobos `Cos16Sects`/`Sin16Sects` (`Ext/WeaponType/Hooks.DiskLaserRadius.cpp`).
const RING_COS: [f64; 16] = [
    0.0,
    0.37460659341591196,
    0.7071067811865474,
    0.9205048534524403,
    1.0,
    0.9271838545667874,
    0.7071067811865476,
    0.3907311284892737,
    0.0,
    -0.37460659341591207,
    -0.7071067811865475,
    -0.9205048534524404,
    -1.0,
    -0.9271838545667874,
    -0.5735764363510464,
    -0.22495105434386525,
];
const RING_SIN: [f64; 16] = [
    -1.0,
    -0.9271838545667874,
    -0.7071067811865477,
    -0.3907311284892739,
    0.0,
    0.374606593415912,
    0.7071067811865476,
    0.9205048534524404,
    1.0,
    0.9271838545667874,
    0.7071067811865476,
    0.39073112848927377,
    0.0,
    -0.374606593415912,
    -0.8191520442889916,
    -0.9743700647852351,
];

/// Phobos `DiskLaser_Circle` (`Ext/WeaponType/Hooks.DiskLaserRadius.cpp`, hook
/// `0x4A757B`): a weapon whose `DiskLaser.Radius=` differs from 240.0 rebuilds
/// all 16 ring points with `(int)(constant * radius)` from Phobos' tables,
/// truncating toward zero. RESIDUAL: Phobos keeps one ring for the whole game
/// (`WeaponTypeExt::OldRadius`), so once a custom-radius weapon has drawn, a
/// 240.0 shot rebuilds its ring from those tables and its index-15 point moves
/// from -54 to -53 (1 px); here each shot uses its own radius.
pub(super) fn disk_laser_ring(radius: f64) -> [[i32; 2]; 16] {
    if radius == 240.0 {
        return RING;
    }
    let trunc = |value: f64| -> i32 {
        if value.is_nan() {
            0
        } else {
            value.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
        }
    };
    std::array::from_fn(|index| {
        [
            trunc(RING_COS[index] * radius),
            trunc(RING_SIN[index] * radius),
        ]
    })
}

#[derive(Debug, Clone, Copy, Default, Hash, Serialize, Deserialize)]
struct DiskLaser {
    source: Option<u64>,
    target: Option<TargetKind>,
    weapon: Option<InternedId>,
    countdown: i32,
    start: u8,
    step: i32,
    damage: i32,
}

/// Shared stable IDs are strictly increasing. Thus key order is the original
/// vector's birth order; removal is stable without a second ordered registry.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct DiskLasers {
    shots: BTreeMap<u64, DiskLaser>,
}

impl DiskLasers {
    pub(super) fn hash_state(&self, hasher: &mut impl Hasher) {
        // Empty ownership introduces no fold into existing unrelated scenes.
        if !self.shots.is_empty() {
            b"DiskLaserClass4A7340".hash(hasher);
            self.shots.len().hash(hasher);
            for (id, shot) in &self.shots {
                id.hash(hasher);
                shot.hash(hasher);
            }
        }
    }
}

/// Copied diagnostics of the one authoritative shot body. Reading these facts
/// does not advance its AI, query coordinates or change RNG/deletion state.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct DiskLaserObservation {
    pub id: u64,
    pub source: Option<u64>,
    pub target: Option<TargetKind>,
    pub weapon: Option<InternedId>,
    pub countdown: i32,
    pub start: u8,
    pub step: i32,
    pub damage: i32,
}

impl Simulation {
    pub fn disk_laser_observations(
        &self,
    ) -> impl DoubleEndedIterator<Item = DiskLaserObservation> + '_ {
        disk_laser_observations(&self.disk_lasers)
    }
}

pub fn disk_laser_observations(
    disk_lasers: &crate::sim::world::disk_laser::DiskLasers,
) -> impl DoubleEndedIterator<Item = DiskLaserObservation> + '_ {
    disk_lasers
        .shots
        .iter()
        .map(|(&id, shot)| DiskLaserObservation {
            id,
            source: shot.source,
            target: shot.target,
            weapon: shot.weapon,
            countdown: shot.countdown,
            start: shot.start,
            step: shot.step,
            damage: shot.damage,
        })
}

impl Simulation {
    pub(crate) fn has_disk_laser(&self, id: u64) -> bool {
        has_disk_laser(&self.disk_lasers, id)
    }
}

pub(crate) fn has_disk_laser(
    disk_lasers: &crate::sim::world::disk_laser::DiskLasers,
    id: u64,
) -> bool {
    disk_lasers.shots.contains_key(&id)
}

impl Simulation {
    /// Ctor4A7A30 calls Abstract410170, which leaves UniqueID=-1. It never
    /// calls Create_ID410230/68BCB0 or spends Scenario+214. Reserve only the
    /// independent Rust handle, before FireAt's GetROF continuation.
    pub(crate) fn construct_disk_laser(&mut self) -> u64 {
        construct_disk_laser(&mut self.substrate, &mut self.disk_lasers)
    }
}

/// Ctor4A7A30 calls Abstract410170, which leaves UniqueID=-1. It never
/// calls Create_ID410230/68BCB0 or spends Scenario+214. Reserve only the
/// independent Rust handle, before FireAt's GetROF continuation.
pub(crate) fn construct_disk_laser(
    substrate: &mut ObjectSubstrate,
    disk_lasers: &mut crate::sim::world::disk_laser::DiskLasers,
) -> u64 {
    let id = substrate.allocate_stable_id();
    assert!(disk_lasers.shots.insert(id, DiskLaser::default()).is_none());
    id
}

impl Simulation {
    /// Fire4A71A0. NULL input queues the unchanged constructor body; valid
    /// pointers retain current raw GetCoords and initialize the ring cursor.
    pub(crate) fn fire_disk_laser(
        &mut self,
        id: u64,
        source: Option<u64>,
        target: Option<TargetKind>,
        weapon: Option<InternedId>,
        damage: i32,
    ) {
        fire_disk_laser(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &mut self.substrate.pending_delete,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &mut self.disk_lasers,
            id,
            source,
            target,
            weapon,
            damage,
        )
    }
}

/// Fire4A71A0. NULL input queues the unchanged constructor body; valid
/// pointers retain current raw GetCoords and initialize the ring cursor.
pub(crate) fn fire_disk_laser(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    pending_delete: &mut DeferredDeleteQueue,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    disk_lasers: &mut crate::sim::world::disk_laser::DiskLasers,
    id: u64,
    source: Option<u64>,
    target: Option<TargetKind>,
    weapon: Option<InternedId>,
    damage: i32,
) {
    let (Some(source), Some(target), Some(weapon)) = (source, target, weapon) else {
        disk_lasers
            .shots
            .get_mut(&id)
            .expect("constructed DiskLaser")
            .countdown = -1;
        pending_delete.queue_disk_laser(id);
        return;
    };
    let cells = terrain.map(NativeCellQuery::canonical);
    let target_coord = target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )
    .expect("retained Disk target");
    let (source_entity, source_status) = entities
        .get_with_status(source)
        .expect("retained Disk source");
    let source_coord = object_get_coords(source_entity, source_status.on_bridge(), terrain);
    let facing = crate::util::direction_tables::facing16_between(
        [source_coord.x, source_coord.y],
        [target_coord.x, target_coord.y],
    );
    let start = (((((u32::from(facing) >> 11) + 1) >> 1) & 15) + 8) & 15;
    *disk_lasers
        .shots
        .get_mut(&id)
        .expect("constructed DiskLaser") = DiskLaser {
        source: Some(source),
        target: Some(target),
        weapon: Some(weapon),
        countdown: 0,
        start: start as u8,
        step: 0,
        damage,
    };
}

/// DispatchPointerExpired725977..725993 calls Detach4A7900 in reverse
/// birth order. Matching either pointer marks -1 and appends, including
/// duplicates. Fields and previously created LaserDraws remain intact.
pub(super) fn detach_disk_lasers(
    pending_delete: &mut DeferredDeleteQueue,
    disk_lasers: &mut crate::sim::world::disk_laser::DiskLasers,
    expired_id: u64,
) {
    for (&id, shot) in disk_lasers.shots.iter_mut().rev() {
        if shot.source == Some(expired_id) || shot.target == Some(TargetKind::Entity(expired_id)) {
            shot.countdown = -1;
            pending_delete.queue_disk_laser(id);
        }
    }
}

/// The scalar destructor4A7C90 stable-removes8A0208 and calls4101F0,
/// whose whole body only resets four interfaces. No Object UnInit,
/// pointer-expiry broadcast, Logic/Display removal or LaserDraw deletion.
pub(super) fn destroy_disk_laser(
    disk_lasers: &mut crate::sim::world::disk_laser::DiskLasers,
    id: u64,
) {
    disk_lasers.shots.remove(&id).expect("queued DiskLaser");
}

impl Simulation {
    /// Whole selected AI4A7340. Countdowns precede all pointer queries.
    /// Native55B5A1 captures the reverse walk before newborn object-AI shots;
    /// an increasing-ID birth during a nested receiver also waits next pass.
    pub(super) fn tick_disk_lasers(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut cursor = None;
        let mut bridge_changed = false;
        loop {
            let next = match cursor {
                None => self.disk_lasers.shots.last_key_value(),
                Some(id) => self.disk_lasers.shots.range(..id).next_back(),
            };
            let Some((&id, &shot)) = next else { break };
            cursor = Some(id);
            if shot.countdown < 0 {
                self.disk_lasers.shots.get_mut(&id).unwrap().countdown = -1;
                self.substrate.pending_delete.queue_disk_laser(id);
                continue;
            }
            if shot.countdown > 0 {
                self.disk_lasers.shots.get_mut(&id).unwrap().countdown -= 1;
                continue;
            }
            let source_id = shot.source.expect("armed Disk source");
            let target = shot.target.expect("armed Disk target");
            let weapon_id = shot.weapon.expect("armed Disk weapon");
            let weapon = rules
                .weapon(self.interner.resolve(weapon_id))
                .expect("retained Disk weapon");
            let (source, source_status) = self
                .substrate
                .entities
                .get_with_status(source_id)
                .expect("live Disk source before Detach");
            let mut from = object_get_coords(
                source,
                source_status.on_bridge(),
                self.map.resolved_terrain.as_ref(),
            );
            let cells = self
                .map
                .resolved_terrain
                .as_ref()
                .map(NativeCellQuery::canonical);
            let to = target_get_coords(
                target,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                cells.as_ref(),
            )
            .expect("live Disk target before Detach");
            if crate::sim::movement::air_movement::is_high_flying(
                source,
                source_status,
                self.map.resolved_terrain.as_ref(),
                Some((rules, &self.interner)),
            ) {
                from.z = to.z;
            }
            let mut distance = crate::util::native_x87::distance_3d_leptons(
                [from.x, from.y, from.z],
                [to.x, to.y, to.z],
            );
            if let TargetKind::Entity(target_id) = target
                && let Some(building) = self.substrate.entities.get(target_id)
                && building.category() == EntityCategory::Structure
            {
                let (width, height) = building.seldom.type_facts.foundation().dimensions();
                distance = distance
                    .wrapping_sub((i32::from(width) + i32::from(height)) * 64)
                    .max(0);
            }
            if distance > weapon.range_leptons || source.crash.is_crashing() {
                self.disk_lasers.shots.get_mut(&id).unwrap().countdown = -1;
                self.substrate.pending_delete.queue_disk_laser(id);
                continue;
            }
            let obj = self
                .interner
                .object_type(source.type_ref(), rules)
                .expect("Disk source type");
            let source_hot = self
                .substrate
                .entities
                .hot_of(source.stable_id())
                .unwrap_or_default();
            let muzzle = fire_coordinate(
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                rules,
                &FireSource::of_entity(
                    source,
                    source_hot.body_facing(),
                    source_hot.attack_target().target(),
                ),
                obj,
                0,
                source.seldom.weapon_burst.index(),
                Default::default(),
            )
            .coord;
            let color = if weapon.is_house_color {
                LaserColor::HouseWithHalfOuter {
                    owner: source.owner(),
                    spread: weapon.laser_outer_spread,
                }
            } else {
                LaserColor::Explicit {
                    inner: weapon.laser_inner_color,
                    outer: weapon.laser_outer_color,
                    spread: weapon.laser_outer_spread,
                }
            };
            let a = (i32::from(shot.start) + shot.step) & 15;
            let b = (i32::from(shot.start) - shot.step + 16) & 15;
            let ring = disk_laser_ring(weapon.disk_laser_radius(rules.phobos()));
            let point = |index: i32| {
                let [x, y] = ring[(index & 15) as usize];
                ProjectileCoord::new(muzzle.x.wrapping_add(x), muzzle.y.wrapping_add(y), muzzle.z)
            };
            let first = point(a);
            if a == b && shot.step != 0 {
                let impact = effect_target_coordinate(
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    &self.map.shared_cell_dummy,
                    rules,
                    crate::sim::combat::target_projectile_target(
                        target,
                        &self.terrain_objects,
                        self.map.resolved_terrain.as_ref(),
                    ),
                )
                .expect("Disk effect target");
                let birth = construct(
                    &self.session,
                    &mut self.lifecycle_outputs,
                    first,
                    impact,
                    0,
                    weapon.laser_duration,
                    color,
                    NativeF32Bits::POSITIVE_ZERO,
                );
                // Phobos hook 0x4A7696 tracks the activated main beam against
                // the disk's owner and target; the rotating segment beams are
                // not tracked. `Source == Target` is the native early return.
                if first != impact
                    && let Some(source) = shot.source
                {
                    birth.follow = crate::sim::combat::laser::follow_for_entity(
                        &self.substrate.entities,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        self.map.resolved_terrain.as_ref(),
                        rules,
                        source,
                        crate::sim::combat::target_projectile_target(
                            target,
                            &self.terrain_objects,
                            self.map.resolved_terrain.as_ref(),
                        ),
                        0,
                        weapon,
                        first,
                        false,
                    );
                }
                let warhead_name = weapon.warhead.as_deref().expect("Disk damage warhead");
                let warhead = rules.weapon_warhead(weapon).expect("Disk damage warhead");
                let warhead_id = self.interner.intern(warhead_name);
                let receipt = crate::sim::combat::world_receiver::apply_area_damage(
                    self,
                    rules,
                    registry,
                    impact,
                    shot.damage,
                    warhead,
                    true,
                    (source_id, None, warhead_id),
                    effects,
                );
                bridge_changed |= receipt.bridge_state_changed;
                if let Some(source) = self.substrate.entities.get(source_id)
                    && let Some(report) = crate::sim::combat::world_fire::per_shot_report(
                        weapon,
                        false,
                        source.techno_ctor_random_word(),
                    )
                {
                    self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                        rules.sound_name(report),
                        AnimWorldCoord {
                            x: first.x,
                            y: first.y,
                            z: first.z,
                        },
                    ));
                    effects.flush_sound(|| self.client_world(), rules);
                }
                // Ares DiskLaserClass_Update_Anim (1004CFF0, hook 0x4A76ED):
                // with DiskLaserAnimEnabled, the warhead's damage animation
                // over Clear land (AnimClass(type, coords, 0, 1, 0x600, 0)),
                // then always the warhead's flash at the hit.
                if rules.ares() {
                    if rules.ares_general().disk_laser_anim_enabled()
                        && let Some(anim) = crate::sim::combat::detonation_anim::select(
                            &mut self.interner,
                            &mut self.scenario_rng,
                            self.map.resolved_terrain.as_ref(),
                            &self.map.shared_cell_dummy,
                            &self.lightning_storm,
                            rules,
                            warhead,
                            shot.damage,
                            0,
                            impact,
                            receipt.crit_active,
                        )
                    {
                        let coord = AnimWorldCoord {
                            x: impact.x,
                            y: impact.y,
                            z: impact.z,
                        };
                        let (rx, ry, sub_x, sub_y, level) = coord.to_cell_sub_z();
                        let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
                            delay: 0,
                            loop_count: 1,
                            draw_flags: 0x600,
                            z_adjust: 0,
                            reverse: false,
                            ..crate::sim::components::AnimClassSpawnDescriptor::new(
                                anim, rx, ry, sub_x, sub_y, level,
                            )
                        };
                        if let Err(error) = spawn_anim_at_world(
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
                            descriptor,
                            coord,
                        ) {
                            log::debug!("disk laser anim did not construct: {error}");
                        }
                    }
                    let chance_warhead = rules.warhead(self.interner.resolve(warhead_id));
                    if crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
                        rules.phobos(),
                        chance_warhead,
                        &mut self.main_rng,
                    ) {
                        self.combat_light_requests.emit(
                            crate::sim::combat::CombatLightRequest::Impact {
                                target_id: None,
                                damage: shot.damage,
                                warhead_ref: warhead_id,
                                coord: impact,
                                force_create: false,
                                flags: 0,
                            },
                        );
                    }
                }
                self.disk_lasers.shots.get_mut(&id).unwrap().countdown = -1;
            } else {
                if shot.step == 0
                    && let Some(sound) = rules.general.disk_laser_charge_up()
                {
                    self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                        rules.sound_name(sound),
                        AnimWorldCoord {
                            x: first.x,
                            y: first.y,
                            z: first.z,
                        },
                    ));
                    effects.flush_sound(|| self.client_world(), rules);
                }
                let duration = 8 - shot.step;
                construct(
                    &self.session,
                    &mut self.lifecycle_outputs,
                    first,
                    point(a + 1),
                    0,
                    duration,
                    color,
                    NativeF32Bits::from_bits(0x3F000000),
                );
                construct(
                    &self.session,
                    &mut self.lifecycle_outputs,
                    point(b),
                    point(b - 1),
                    0,
                    duration,
                    color,
                    NativeF32Bits::from_bits(0x3F000000),
                );
                let retained = self.disk_lasers.shots.get_mut(&id).unwrap();
                retained.countdown = 1;
                retained.step += 1;
            }
        }
        bridge_changed
    }

    /// Save4A7C10 persists the40-byte native body; Load4A7B90 swizzles its
    /// pointers. Validate through the owner without exposing mutable storage.
    /// Negative countdown never dereferences stale post-Detach pointers.
    pub(crate) fn validate_disk_lasers_after_restore(
        &self,
        rules: &RuleSet,
    ) -> Result<(), (u64, &'static str)> {
        validate_disk_lasers_after_restore(
            &self.substrate.logic,
            &self.substrate.display,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.disk_lasers,
            rules,
        )
    }
}

/// Save4A7C10 persists the40-byte native body; Load4A7B90 swizzles its
/// pointers. Validate through the owner without exposing mutable storage.
/// Negative countdown never dereferences stale post-Detach pointers.
pub(crate) fn validate_disk_lasers_after_restore(
    logic: &LogicVector,
    display: &DisplayLayers,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    disk_lasers: &crate::sim::world::disk_laser::DiskLasers,
    rules: &RuleSet,
) -> Result<(), (u64, &'static str)> {
    if disk_lasers.shots.is_empty() {
        return Ok(());
    }
    let logic_ids: BTreeSet<_> = logic.iter().collect();
    for (&id, shot) in &disk_lasers.shots {
        if logic_ids.contains(&id) || display.layer_of(id).is_some() {
            return Err((id, "DiskLaser registered in Logic or Display"));
        }
        if shot.start > 15 || !(0..=8).contains(&shot.step) || shot.countdown > 1 {
            return Err((id, "invalid ring cursor or countdown"));
        }
        if let Some(weapon) = shot.weapon {
            let Some(name) = interner.try_resolve(weapon) else {
                return Err((id, "missing weapon identity"));
            };
            if rules.weapon(name).is_none() {
                return Err((id, "missing retained weapon"));
            }
        }
        if shot.countdown >= 0 {
            if !shot
                .source
                .is_some_and(|source| entities.get(source).is_some())
            {
                return Err((id, "missing active source"));
            }
            if !shot.target.is_some_and(|target| match target {
                TargetKind::Entity(target) => {
                    entities.get(target).is_some()
                        || terrain_objects.objects().contains_key(&target)
                }
                TargetKind::Cell(_, _) => true,
            }) {
                return Err((id, "missing active target"));
            }
            if shot.weapon.is_none() {
                return Err((id, "missing active weapon"));
            }
        }
    }
    Ok(())
}
