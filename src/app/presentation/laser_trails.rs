//! Presentation-only Phobos LaserTrail runtime.
//!
//! Evidence: Phobos `src/New/Entity/LaserTrailClass.{h,cpp}` (trail history,
//! segment spacing, IgnoreVertical, Laser/EBolt/RadBeam births),
//! `Ext/Techno/Body.Update.cpp` and `Ext/Techno/Hooks.cpp` (per-tick FLH,
//! cloaking and transport reset), `Ext/Foot/Body.cpp` (type rebuild and native
//! tube enter/exit), `New/Entity/AttachEffectClass.cpp` (non-intrinsic trails
//! per live instance), `Ext/Bullet/{Body,Hooks}.cpp` (pre-move sample plus
//! velocity and type replacement), `Ext/VoxelAnim/{Body,Hooks}.cpp`
//! (visibility and owner house), `Ext/House/Hooks.cpp` (owner colour change)
//! and `New/Type/Affiliated/DropPodTypeClass.cpp` (landing cleanup).
//!
//! The history lives here, in the app presentation state: it never enters
//! `Simulation`, the simulation hash or the simulation Main RNG: it only reads
//! the live objects each logic frame (projectiles through the pre-move sample
//! stream emitted by the live-object turn pass) and submits ordinary
//! `LaserDraw`/`EBolt`/`RadBeam` effects to the existing presentation owners.
//! EBolt phases draw one `ranged(0, 256)` from the app process Main per
//! created trail bolt, matching native `EBoltClass::Init` (`0x4C2AA3`). That
//! cell is separate from the simulation Main and shared with other process
//! consumers (audio/UI/compositing), so the local draw sequence matches an
//! isolated `MainRng` stream but not native's one global Main value-for-value
//! across threads/modules; same-frame owner scan order is also a residual.
//! `IsHideable` reads the client-global `[Phobos] HideLaserTrailEffects` switch
//! loaded at startup, and `DropPodOnly` trails are physically removed on
//! landing. The saved Phobos `LaserTrailClass` fields are frozen into the
//! snapshot's neutral `saved_laser_trails` field (outside the simulation hash)
//! and restored after load.

/// Saved trail coordinates beyond any playable map coordinate are treated as
/// damaged external state: the last point is discarded instead of drawing a
/// segment across the world, and FLH offsets are clamped to the same bound.
/// Real map coordinates are far inside this range (map cells are at most
/// 16-bit, 256 leptons each, well below 2^26).
const SAVED_TRAIL_COORD_LIMIT: i32 = 1 << 26;

fn saved_trail_coord_valid(coord: [i32; 3]) -> bool {
    coord
        .iter()
        .all(|&axis| (-SAVED_TRAIL_COORD_LIMIT..=SAVED_TRAIL_COORD_LIMIT).contains(&axis))
}

fn saved_trail_flh(flh: [i32; 3]) -> [i32; 3] {
    flh.map(|axis| axis.clamp(-SAVED_TRAIL_COORD_LIMIT, SAVED_TRAIL_COORD_LIMIT))
}

use std::collections::BTreeMap;

use crate::app::presentation::electric_bolts::ElectricBolts;
use crate::app::presentation::lasers::Lasers;
use crate::app::presentation::radiation_beams::RadiationBeams;
use crate::rules::laser_trail_type::{
    LaserTrailAttachment, LaserTrailDrawType, LaserTrailRegistry, LaserTrailType,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::electric_bolt::ElectricBoltBirth;
use crate::sim::combat::fire_coord::{FireSource, laser_trail_coordinate};
use crate::sim::combat::laser::{LaserBirth, LaserColor};
use crate::sim::combat::radiation_beam::{BeamHouseColor, RadiationBeamBirth};
use crate::sim::intern::InternedId;
use crate::sim::projectile::{ProjectileCoord, ProjectileVelocity};
use crate::sim::rng::MainRngDraws;
use crate::sim::snapshot::saved_laser_trails::{
    SavedLaserTrail, SavedLaserTrailOrigin, SavedLaserTrailOwner, SavedLaserTrailOwnerKey,
    SavedLaserTrailOwnerKind, SavedLaserTrails,
};
use crate::sim::world::{ProjectileLaserTrailSample, Simulation};
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TrailOwnerKey {
    Techno(u64),
    Projectile(u64),
    VoxelAnim(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrailOrigin {
    /// A trail listed by the TechnoType's ART `LaserTrailN.*` slots.
    Intrinsic,
    /// A `LaserTrail.Type` attached by an active Phobos AttachEffect
    /// (`AttachEffectClass.cpp:93`); `attach_type_index` keeps multiple
    /// instances of the same type distinct.
    AttachEffect { attach_type_index: usize },
}

#[derive(Debug, Clone)]
pub(crate) struct TrailRuntime {
    type_index: u32,
    origin: TrailOrigin,
    flh: [i32; 3],
    on_turret: bool,
    last_location: Option<ProjectileCoord>,
    visible: bool,
    cloaked: bool,
    current_color: [u8; 3],
}

impl TrailRuntime {
    fn new(type_index: u32, color: [u8; 3], flh: [i32; 3], on_turret: bool) -> Self {
        Self::new_with_origin(type_index, color, flh, on_turret, TrailOrigin::Intrinsic)
    }

    fn new_with_origin(
        type_index: u32,
        color: [u8; 3],
        flh: [i32; 3],
        on_turret: bool,
        origin: TrailOrigin,
    ) -> Self {
        Self {
            type_index,
            origin,
            flh,
            on_turret,
            last_location: None,
            visible: true,
            cloaked: false,
            current_color: color,
        }
    }
}

#[derive(Debug, Clone)]
struct OwnerTrails {
    last_seen: u64,
    /// TechnoType key (`ObjectType` interned ID) so a type conversion rebuilds
    /// the intrinsic trails and drops the old FLH/IsOnTurret layout
    /// (`Ext/Foot/Body.cpp::UpdateTypeData`).
    object_type: Option<InternedId>,
    /// Bullet type key (`ProjectileType` interned ID) so a projectile type
    /// replacement rebuilds its trails (`Ext/Bullet/Body.cpp` `ClearLaserTrails`
    /// path).
    projectile_type: Option<InternedId>,
    owner_house: Option<InternedId>,
    /// Phobos `FootExt::IsInTunnelState`, fed by the `FootClass::TunnelAI`
    /// hooks. Those hooks (`UnitClass` `0x735A26`/`0x736005`, `InfantryClass`
    /// `0x51B389`/`0x51BA94`) sit in the native map-tube movement VERA models
    /// through `EntityStore::active_tube()`; VERA's separate `TunnelRuntime`
    /// locomotor is the subterranean Tunnel locomotor and is not this state.
    in_tunnel: bool,
    /// Whether this owner was on a DropPod in the previous logic frame, so a
    /// true→false edge is the landing that erases its `DropPodOnly` trails.
    on_drop_pod: bool,
    /// A landing removed intrinsic `DropPodOnly` slots; a later drop re-enters
    /// a fresh pod and restores those slots from its type attachments.
    droppod_intrinsics_removed: bool,
    /// DroppodOnly AttachEffect trails erased on landing. Phobos only creates
    /// one when its AttachEffect instance is constructed, so they never come
    /// back while that same instance stays attached.
    suppressed_attach_droppod: Vec<(usize, u32)>,
    trails: Vec<TrailRuntime>,
}

/// One trail segment ready to be submitted to a presentation effect owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrailSegment {
    type_index: u32,
    from: ProjectileCoord,
    to: ProjectileCoord,
    color: [u8; 3],
}

/// Phobos LaserTrail state for one match presentation.
#[derive(Debug, Clone, Default)]
pub struct LaserTrails {
    owners: BTreeMap<TrailOwnerKey, OwnerTrails>,
    tick_serial: u64,
}

impl LaserTrails {
    pub fn clear(&mut self) {
        self.owners.clear();
    }

    /// Clear every owner before the restored presentation installs the saved
    /// Phobos trail state ([`Self::restore_saved`]). An older save has no
    /// trail payload, so the first post-load update rebuilds it from live
    /// objects instead.
    pub fn clear_on_load(&mut self) {
        self.clear();
    }

    /// Snapshot the saved Phobos `LaserTrailClass` fields for every live
    /// presentation owner. Phobos stores these beside the Techno, Bullet or
    /// VoxelAnim object itself, so an object that is not live contributes no
    /// record; an empty map writes `None` like a save without trails.
    pub fn saved_state(&self) -> Option<SavedLaserTrails> {
        if self.owners.is_empty() {
            return None;
        }
        let owners = self
            .owners
            .iter()
            .map(|(key, owner)| {
                let key = match *key {
                    TrailOwnerKey::Techno(id) => SavedLaserTrailOwnerKey {
                        kind: SavedLaserTrailOwnerKind::Techno,
                        id,
                    },
                    TrailOwnerKey::Projectile(id) => SavedLaserTrailOwnerKey {
                        kind: SavedLaserTrailOwnerKind::Projectile,
                        id,
                    },
                    TrailOwnerKey::VoxelAnim(id) => SavedLaserTrailOwnerKey {
                        kind: SavedLaserTrailOwnerKind::VoxelAnim,
                        id,
                    },
                };
                let trails = owner
                    .trails
                    .iter()
                    .map(|trail| SavedLaserTrail {
                        type_index: trail.type_index,
                        origin: match trail.origin {
                            TrailOrigin::Intrinsic => SavedLaserTrailOrigin::Intrinsic,
                            TrailOrigin::AttachEffect { attach_type_index } => {
                                SavedLaserTrailOrigin::AttachEffect {
                                    attach_type_index: u32::try_from(attach_type_index)
                                        .unwrap_or(u32::MAX),
                                }
                            }
                        },
                        flh: trail.flh,
                        on_turret: trail.on_turret,
                        last_location: trail
                            .last_location
                            .map(|location| [location.x, location.y, location.z]),
                        visible: trail.visible,
                        cloaked: trail.cloaked,
                        current_color: trail.current_color,
                    })
                    .collect();
                let suppressed_attach_droppod = owner
                    .suppressed_attach_droppod
                    .iter()
                    .filter_map(|&(attach_type_index, type_index)| {
                        Some((u32::try_from(attach_type_index).ok()?, type_index))
                    })
                    .collect();
                SavedLaserTrailOwner {
                    key,
                    object_type: owner.object_type,
                    projectile_type: owner.projectile_type,
                    owner_house: owner.owner_house,
                    in_tunnel: owner.in_tunnel,
                    on_drop_pod: owner.on_drop_pod,
                    droppod_intrinsics_removed: owner.droppod_intrinsics_removed,
                    suppressed_attach_droppod,
                    trails,
                }
            })
            .collect();
        Some(SavedLaserTrails { owners })
    }

    /// Restore the saved Phobos trail state after the live world is installed.
    /// Phobos `TechnoExt`/`BulletExt`/`VoxelAnimExt` serialize their
    /// `LaserTrailClass` vectors and player load does not re-run the construct
    /// or `Unlimbo` hooks, so `LastLocation`, visibility, colour and the
    /// remaining trail set come back as saved; the first post-load update
    /// retires owners whose object is gone and records new positions.
    pub fn restore_saved(&mut self, saved: &SavedLaserTrails, sim: &Simulation, rules: &RuleSet) {
        self.owners.clear();
        self.tick_serial = 0;
        if !rules.phobos() {
            return;
        }
        let registry = rules.art().laser_trails();
        let interned = sim.interner().len();
        let validate_id = |id: Option<InternedId>| -> Option<Option<InternedId>> {
            match id {
                None => Some(None),
                Some(id) if (id.index() as usize) < interned => Some(Some(id)),
                Some(_) => None,
            }
        };
        for owner in &saved.owners {
            let key = match owner.key.kind {
                SavedLaserTrailOwnerKind::Techno => TrailOwnerKey::Techno(owner.key.id),
                SavedLaserTrailOwnerKind::Projectile => TrailOwnerKey::Projectile(owner.key.id),
                SavedLaserTrailOwnerKind::VoxelAnim => TrailOwnerKey::VoxelAnim(owner.key.id),
            };
            let Some(object_type) = validate_id(owner.object_type) else {
                continue;
            };
            let Some(projectile_type) = validate_id(owner.projectile_type) else {
                continue;
            };
            let Some(owner_house) = validate_id(owner.owner_house) else {
                continue;
            };
            let trails = owner
                .trails
                .iter()
                .filter(|trail| registry.get(trail.type_index).is_some())
                .map(|trail| TrailRuntime {
                    type_index: trail.type_index,
                    origin: match trail.origin {
                        SavedLaserTrailOrigin::Intrinsic => TrailOrigin::Intrinsic,
                        SavedLaserTrailOrigin::AttachEffect { attach_type_index } => {
                            TrailOrigin::AttachEffect {
                                attach_type_index: usize::try_from(attach_type_index)
                                    .unwrap_or(usize::MAX),
                            }
                        }
                    },
                    flh: saved_trail_flh(trail.flh),
                    on_turret: trail.on_turret,
                    last_location: trail
                        .last_location
                        .filter(|coord| saved_trail_coord_valid(*coord))
                        .map(|[x, y, z]| ProjectileCoord::new(x, y, z)),
                    visible: trail.visible,
                    cloaked: trail.cloaked,
                    current_color: trail.current_color,
                })
                .collect();
            let suppressed_attach_droppod = owner
                .suppressed_attach_droppod
                .iter()
                .map(|&(attach_type_index, type_index)| {
                    (
                        usize::try_from(attach_type_index).unwrap_or(usize::MAX),
                        type_index,
                    )
                })
                .collect();
            self.owners.insert(
                key,
                OwnerTrails {
                    last_seen: 0,
                    object_type,
                    projectile_type,
                    owner_house,
                    in_tunnel: owner.in_tunnel,
                    on_drop_pod: owner.on_drop_pod,
                    droppod_intrinsics_removed: owner.droppod_intrinsics_removed,
                    suppressed_attach_droppod,
                    trails,
                },
            );
        }
    }

    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }

    /// Advance every live Techno, Projectile and VoxelAnim trail for one
    /// logic frame and submit spawned segments to the existing effect stores.
    #[allow(clippy::too_many_arguments)]
    pub fn update_from_sim(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        frame: i32,
        house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
        projectile_samples: &BTreeMap<u64, ProjectileLaserTrailSample>,
        lasers: &mut Lasers,
        electric_bolts: &mut ElectricBolts,
        radiation_beams: &mut RadiationBeams,
        main: &MainRngDraws,
        hide_laser_trail_effects: bool,
    ) {
        if !rules.phobos() || rules.art().laser_trails().is_empty() {
            self.owners.clear();
            return;
        }
        self.tick_serial = self.tick_serial.wrapping_add(1);
        let tick = self.tick_serial;
        let registry = rules.art().laser_trails();
        let default_rad_color = [
            rules.radiation.color.0,
            rules.radiation.color.1,
            rules.radiation.color.2,
        ];
        let viewer = self.viewer(sim);
        let mut spawned = Vec::new();

        self.update_technos(
            sim,
            rules,
            tick,
            registry,
            viewer,
            house_laser_rgb,
            &mut spawned,
            hide_laser_trail_effects,
        );
        self.update_projectiles(
            sim,
            rules,
            tick,
            registry,
            projectile_samples,
            house_laser_rgb,
            &mut spawned,
            hide_laser_trail_effects,
        );
        self.update_voxel_anims(
            sim,
            rules,
            tick,
            registry,
            house_laser_rgb,
            &mut spawned,
            hide_laser_trail_effects,
        );

        self.owners.retain(|_, owner| owner.last_seen == tick);

        for segment in spawned {
            let Some(trail_type) = registry.get(segment.type_index) else {
                continue;
            };
            // Native EBoltClass::Init (`0x4C2AA3`) draws its initial phase from
            // process Main as `next_range_i32_inclusive(0, 256)` once per
            // created bolt. VERA's simulation Main is a separate cell, so the
            // presentation consumes the app's process Main (`MainRngDraws`).
            // It matches an isolated MainRng's draw sequence, not native's
            // one global stream value-for-value across threads/modules; the
            // same-frame owner order is a documented residual.
            let phase = if trail_type.draw_type == LaserTrailDrawType::EBolt {
                main.ranged(0, 256)
            } else {
                0
            };
            spawn_segment(
                trail_type,
                segment,
                frame,
                phase,
                &default_rad_color,
                lasers,
                electric_bolts,
                radiation_beams,
                house_laser_rgb,
            );
        }
    }

    /// The local viewer facts Phobos `CloakVisible.DetectedOnly` reads:
    /// observer, current house, and whether that house is allied to the owner.
    fn viewer(&self, sim: &Simulation) -> Viewer {
        let session = sim.session();
        let house = session.current_house();
        Viewer {
            observer: session.is_observer_view() || house.is_none(),
            house,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update_technos(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        tick: u64,
        registry: &LaserTrailRegistry,
        viewer: Viewer,
        house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
        spawned: &mut Vec<TrailSegment>,
        hide_laser_trail_effects: bool,
    ) {
        let art = rules.art();
        let entities = sim.entities();
        let terrain = sim.resolved_terrain();
        let terrain_objects = sim.terrain_objects();
        let frame_u32 = sim.session().binary_frame() as u32;
        let attach_types = rules.attach_effect_types();

        for slot in entities.live_slots() {
            let Some(entity) = slot.entity() else {
                continue;
            };
            let Some(obj) = sim.interner().object_type(entity.type_ref(), rules) else {
                continue;
            };
            let key = TrailOwnerKey::Techno(slot.id());
            if slot.status().in_limbo() {
                if let Some(owner) = self.owners.get_mut(&key) {
                    owner.last_seen = tick;
                    owner.in_tunnel = false;
                    for trail in &mut owner.trails {
                        // EnterTransport: Visible=false, LastLocation unset.
                        trail.visible = false;
                        trail.last_location = None;
                    }
                }
                continue;
            }

            let art_entry = art.get(&obj.image).or_else(|| art.get(&obj.id));
            let intrinsic_attachments = art_entry
                .map(|entry| entry.laser_trail_attachments.as_slice())
                .unwrap_or(&[]);
            let mut desired_attach: Vec<(usize, u32)> = Vec::new();
            for instance in entity.phobos_attach_effects().instances() {
                let attach_type_index = instance.type_index();
                let Some(attach_type) = attach_types.types().get(attach_type_index) else {
                    continue;
                };
                let Some(name) = attach_type.laser_trail_type.as_deref() else {
                    continue;
                };
                let Some(trail_type_index) = registry.find(name) else {
                    continue;
                };
                desired_attach.push((attach_type_index, trail_type_index));
            }
            if intrinsic_attachments.is_empty() && desired_attach.is_empty() {
                self.owners.remove(&key);
                continue;
            }

            let owner_id = slot.owner();
            let current_type = entity.type_ref();
            let is_drop_pod = entity.ares_drop_pod().is_some();
            let owner = self.owners.entry(key).or_insert_with(|| OwnerTrails {
                last_seen: tick,
                object_type: Some(current_type),
                projectile_type: None,
                owner_house: Some(owner_id),
                in_tunnel: false,
                on_drop_pod: is_drop_pod,
                droppod_intrinsics_removed: false,
                suppressed_attach_droppod: Vec::new(),
                trails: build_techno_trails(
                    intrinsic_attachments,
                    registry,
                    Some(owner_id),
                    house_laser_rgb,
                ),
            });
            owner.last_seen = tick;

            if owner.object_type != Some(current_type) {
                let old = std::mem::take(&mut owner.trails);
                let mut rebuilt = build_techno_trails(
                    intrinsic_attachments,
                    registry,
                    Some(owner_id),
                    house_laser_rgb,
                );
                // FootExt::UpdateTypeData rebuilds only the type's trails and
                // preserves non-intrinsic AttachEffect trails after them.
                rebuilt.extend(
                    old.into_iter()
                        .filter(|trail| matches!(trail.origin, TrailOrigin::AttachEffect { .. })),
                );
                owner.trails = rebuilt;
                owner.object_type = Some(current_type);
                // UpdateTypeData recreates the new type's intrinsic slots,
                // including any DropPodOnly slots that a landing had erased.
                owner.droppod_intrinsics_removed = false;
            }
            if owner.owner_house != Some(owner_id) {
                owner.owner_house = Some(owner_id);
                refresh_house_colors(&mut owner.trails, registry, Some(owner_id), house_laser_rgb);
            }
            // A suppressed AttachEffect trail stays gone until that effect instance is
            // gone for a frame and later re-applied (a fresh constructor in Phobos).
            owner
                .suppressed_attach_droppod
                .retain(|pair| desired_attach.contains(pair));
            let desired_attach: Vec<(usize, u32)> = desired_attach
                .into_iter()
                .filter(|pair| !owner.suppressed_attach_droppod.contains(pair))
                .collect();
            reconcile_attach_effect_trails(
                &mut owner.trails,
                &desired_attach,
                registry,
                Some(owner_id),
                house_laser_rgb,
            );
            if owner.on_drop_pod && !is_drop_pod {
                // DropPodTypeClass.cpp:155-157 erases every trail whose type is
                // DropPodOnly (intrinsic or AttachEffect) on landing.
                let mut removed_intrinsic = false;
                let mut suppressed = Vec::new();
                for trail in &owner.trails {
                    let Some(trail_type) = registry.get(trail.type_index) else {
                        continue;
                    };
                    if !trail_type.drop_pod_only {
                        continue;
                    }
                    match trail.origin {
                        TrailOrigin::Intrinsic => removed_intrinsic = true,
                        TrailOrigin::AttachEffect { attach_type_index } => {
                            suppressed.push((attach_type_index, trail.type_index));
                        }
                    }
                }
                for pair in suppressed {
                    if !owner.suppressed_attach_droppod.contains(&pair) {
                        owner.suppressed_attach_droppod.push(pair);
                    }
                }
                owner.trails.retain(|trail| {
                    !registry
                        .get(trail.type_index)
                        .is_some_and(|trail_type| trail_type.drop_pod_only)
                });
                owner.droppod_intrinsics_removed |= removed_intrinsic;
            } else if !owner.on_drop_pod && is_drop_pod && owner.droppod_intrinsics_removed {
                // VERA reuses one entity across Ares DropPod launches where
                // Phobos initializes trails for a freshly created unit: restore
                // the type's intrinsic DropPodOnly slots when a new drop
                // begins, so it starts at the new drop location.
                owner.trails = rebuild_droppod_intrinsics(
                    std::mem::take(&mut owner.trails),
                    intrinsic_attachments,
                    registry,
                    Some(owner_id),
                    house_laser_rgb,
                );
                owner.droppod_intrinsics_removed = false;
            }
            owner.on_drop_pod = is_drop_pod;

            let source =
                FireSource::of_entity(entity, slot.body_facing(), slot.attack_target().target());
            let cloak_state = entities
                .cloak(entity.stable_id())
                .map(|cloak| cloak.state())
                .unwrap_or(0);
            let rx = entity.position.rx();
            let ry = entity.position.ry();
            // FootClass::TunnelAI enter/exit (Phobos `FootExt::IsInTunnelState`)
            // at the native map-tube movement hooks, not the custom Tunnel
            // locomotor (`TunnelRuntime`).
            let in_tunnel = entities.active_tube(slot.id()).is_some();
            if in_tunnel && !owner.in_tunnel {
                // UpdateOnTunnelEnter: Visible=false, LastLocation unset.
                for trail in &mut owner.trails {
                    trail.visible = false;
                    trail.last_location = None;
                }
            } else if !in_tunnel && owner.in_tunnel {
                // Phobos only clears LastLocation on entry; an object can exit
                // a tube far from its last tunnel-side sample, which would
                // otherwise draw one segment across the map. Start the first
                // outside sample fresh instead.
                for trail in &mut owner.trails {
                    trail.last_location = None;
                }
            }
            owner.in_tunnel = in_tunnel;

            for trail in &mut owner.trails {
                let Some(trail_type) = registry.get(trail.type_index) else {
                    continue;
                };
                if trail_type.drop_pod_only
                    && slot.category() != crate::map::entities::EntityCategory::Structure
                    && !is_drop_pod
                {
                    // Phobos UpdateLaserTrails skips a DropPodOnly trail while
                    // the Foot is not on the DropPod locomotor; its history
                    // stays untouched (and landing already erased it).
                    continue;
                }
                trail.cloaked = false;
                if cloak_state == 2 {
                    // CloakState::Cloaked.
                    if trail_type.cloak_visible && trail_type.cloak_visible_detected_only {
                        if let Some(viewer_house) = viewer.house
                            && !viewer.observer
                            && !sim.house_alliances().is_allied(
                                sim.interner(),
                                owner_id,
                                viewer_house,
                            )
                        {
                            trail.cloaked = !sim.fog().has_sensor_for_house(viewer_house, rx, ry);
                        }
                    } else if !trail_type.cloak_visible {
                        trail.cloaked = true;
                    }
                }

                let trail_loc = laser_trail_coordinate(
                    entities,
                    sim.interner(),
                    terrain_objects,
                    terrain,
                    frame_u32,
                    rules,
                    &source,
                    obj,
                    trail.flh,
                    trail.on_turret,
                );
                // CloakState::Uncloaking with !CloakVisible resets the history
                // to the current location instead of drawing a segment.
                if cloak_state == 3 && !trail_type.cloak_visible {
                    trail.last_location = Some(trail_loc);
                    trail.visible = !in_tunnel;
                    continue;
                }
                trail.visible = !in_tunnel;
                // Phobos LaserTrailClass::Update returns before touching
                // LastLocation when HideLaserTrailEffects is on and the type is
                // IsHideable; Uncloaking's reset above bypasses Update like
                // the native caller does.
                if hide_laser_trail_effects && trail_type.is_hideable {
                    continue;
                }
                if let Some(segment) = advance_trail(trail, trail_loc, trail_type) {
                    spawned.push(segment);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update_projectiles(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        tick: u64,
        registry: &LaserTrailRegistry,
        samples: &BTreeMap<u64, ProjectileLaserTrailSample>,
        house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
        spawned: &mut Vec<TrailSegment>,
        hide_laser_trail_effects: bool,
    ) {
        let art = rules.art();
        for sample in samples.values() {
            let id = sample.id;
            let key = TrailOwnerKey::Projectile(id);
            let Some(type_id) = sample.projectile_type else {
                self.owners.remove(&key);
                continue;
            };
            let type_name = sim.interner().resolve(type_id);
            let Some(projectile_type) = rules.projectile(type_name) else {
                self.owners.remove(&key);
                continue;
            };
            if projectile_type.inviso {
                // BulletClass::Construct only initializes trails when
                // !Type->Inviso; a type replacement to an Inviso bullet
                // clears them (`ClearLaserTrails`).
                self.owners.remove(&key);
                continue;
            }
            let art_entry = projectile_type
                .image
                .as_deref()
                .and_then(|image| art.get(image))
                .or_else(|| art.get(type_name));
            let type_indices: Vec<u32> = art_entry
                .map(|entry| entry.laser_trail_types.clone())
                .unwrap_or_default();
            let owner_house = sample.owner;
            let owner = self.owners.entry(key).or_insert_with(|| OwnerTrails {
                last_seen: tick,
                object_type: None,
                projectile_type: Some(type_id),
                owner_house,
                in_tunnel: false,
                on_drop_pod: false,
                droppod_intrinsics_removed: false,
                suppressed_attach_droppod: Vec::new(),
                trails: build_type_index_trails(
                    &type_indices,
                    registry,
                    owner_house,
                    house_laser_rgb,
                ),
            });
            owner.last_seen = tick;
            if owner.projectile_type != Some(type_id) {
                owner.projectile_type = Some(type_id);
                owner.trails =
                    build_type_index_trails(&type_indices, registry, owner_house, house_laser_rgb);
            }
            if owner.owner_house != owner_house {
                owner.owner_house = owner_house;
                refresh_house_colors(&mut owner.trails, registry, owner_house, house_laser_rgb);
            }

            // The sample is taken at the start of Phase 4a, before bullet AI
            // moves it: `location` is BulletClass::AI's pre-move coordinate
            // and `add_velocity` is its `drawnCoords = location + Velocity`.
            let location = sample.position;
            let drawn = add_velocity(location, sample.velocity);
            for trail in &mut owner.trails {
                let Some(trail_type) = registry.get(trail.type_index) else {
                    continue;
                };
                if trail.last_location.is_none() {
                    // Bullet AI initializes LastLocation to GetCoords before
                    // calling Update on the pre-drawn coordinate.
                    trail.last_location = Some(location);
                }
                trail.visible = true;
                trail.cloaked = false;
                if hide_laser_trail_effects && trail_type.is_hideable {
                    continue;
                }
                if let Some(segment) = advance_trail(trail, drawn, trail_type) {
                    spawned.push(segment);
                }
            }
        }
    }

    fn update_voxel_anims(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        tick: u64,
        registry: &LaserTrailRegistry,
        house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
        spawned: &mut Vec<TrailSegment>,
        hide_laser_trail_effects: bool,
    ) {
        let art = rules.art();
        for (&id, piece) in sim.voxel_anims().iter() {
            let key = TrailOwnerKey::VoxelAnim(id);
            let kind = rules.voxel_anim_type(piece.type_id());
            let art_entry = art.get(&kind.image).or_else(|| art.get(&kind.name));
            let type_indices: Vec<u32> = match art_entry {
                Some(entry) if !entry.laser_trail_types.is_empty() => {
                    entry.laser_trail_types.clone()
                }
                // Phobos reads `VoxelAnimType LaserTrail.Types`; keep that as
                // the fallback when the ART section does not override it.
                _ => registry.resolve_names(kind.laser_trail_types.iter().map(String::as_str)),
            };
            if type_indices.is_empty() {
                self.owners.remove(&key);
                continue;
            }
            let owner_house = piece.owner_house();
            let owner = self.owners.entry(key).or_insert_with(|| OwnerTrails {
                last_seen: tick,
                object_type: None,
                projectile_type: None,
                owner_house,
                in_tunnel: false,
                on_drop_pod: false,
                droppod_intrinsics_removed: false,
                suppressed_attach_droppod: Vec::new(),
                trails: build_type_index_trails(
                    &type_indices,
                    registry,
                    owner_house,
                    house_laser_rgb,
                ),
            });
            owner.last_seen = tick;
            let lifecycle = piece.lifecycle();
            let visible =
                lifecycle.object_alive() && !lifecycle.in_limbo() && !piece.marked_for_deletion();
            let location = ProjectileCoord::new(
                piece.world_coord().x,
                piece.world_coord().y,
                piece.world_coord().z,
            );
            for trail in &mut owner.trails {
                let Some(trail_type) = registry.get(trail.type_index) else {
                    continue;
                };
                trail.visible = visible;
                trail.cloaked = false;
                if trail.last_location.is_none() {
                    // VoxelAnimExt's update hook seeds LastLocation before
                    // LaserTrailClass::Update, so a hidden trail keeps the
                    // current sample as its restart point.
                    trail.last_location = Some(location);
                }
                if hide_laser_trail_effects && trail_type.is_hideable {
                    continue;
                }
                if let Some(segment) = advance_trail(trail, location, trail_type) {
                    spawned.push(segment);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Viewer {
    observer: bool,
    house: Option<InternedId>,
}

fn refresh_house_colors(
    trails: &mut [TrailRuntime],
    registry: &LaserTrailRegistry,
    owner: Option<InternedId>,
    house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
) {
    let Some(owner) = owner else {
        return;
    };
    let color = house_laser_rgb(owner);
    for trail in trails {
        if let Some(trail_type) = registry.get(trail.type_index)
            && trail_type.is_house_color
        {
            // HouseClass::ChangeOwnership updates CurrentColor for
            // IsHouseColor trails (`Ext/House/Hooks.cpp:297-301`).
            trail.current_color = color;
        }
    }
}

/// AttachEffectClass's constructor adds one non-intrinsic trail per attached
/// effect and its destructor erases exactly that trail. Instances are matched
/// in active-list order so cumulative duplicates keep separate histories and
/// refresh/removal changes only the affected entries.
fn reconcile_attach_effect_trails(
    trails: &mut Vec<TrailRuntime>,
    desired: &[(usize, u32)],
    registry: &LaserTrailRegistry,
    owner: Option<InternedId>,
    house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
) {
    let old = std::mem::take(trails);
    let mut intrinsic = Vec::with_capacity(old.len());
    let mut old_attach = Vec::new();
    for trail in old {
        match trail.origin {
            TrailOrigin::Intrinsic => intrinsic.push(trail),
            TrailOrigin::AttachEffect { .. } => old_attach.push(trail),
        }
    }
    let mut attach = Vec::with_capacity(desired.len());
    for &(attach_type_index, trail_type_index) in desired {
        let origin = TrailOrigin::AttachEffect { attach_type_index };
        if let Some(position) = old_attach
            .iter()
            .position(|trail| trail.origin == origin && trail.type_index == trail_type_index)
        {
            attach.push(old_attach.remove(position));
        } else if let Some(trail_type) = registry.get(trail_type_index) {
            attach.push(TrailRuntime::new_with_origin(
                trail_type_index,
                trail_color(trail_type, owner, house_laser_rgb),
                [0, 0, 0],
                false,
                origin,
            ));
        }
    }
    intrinsic.extend(attach);
    *trails = intrinsic;
}

/// Restore the type's intrinsic `DropPodOnly` slots before a new drop while
/// keeping every other intrinsic trail (and its history) and the
/// AttachEffect trails in place. Slot order follows the type's attachments.
fn rebuild_droppod_intrinsics(
    trails: Vec<TrailRuntime>,
    attachments: &[LaserTrailAttachment],
    registry: &LaserTrailRegistry,
    owner: Option<InternedId>,
    house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
) -> Vec<TrailRuntime> {
    let mut old_intrinsic = Vec::new();
    let mut attach = Vec::new();
    for trail in trails {
        match trail.origin {
            TrailOrigin::Intrinsic => old_intrinsic.push(trail),
            TrailOrigin::AttachEffect { .. } => attach.push(trail),
        }
    }
    let mut old_intrinsic = old_intrinsic.into_iter();
    let mut rebuilt = Vec::with_capacity(attachments.len() + attach.len());
    for attachment in attachments {
        let Some(trail_type) = registry.get(attachment.type_index) else {
            continue;
        };
        if trail_type.drop_pod_only {
            rebuilt.push(TrailRuntime::new(
                attachment.type_index,
                trail_color(trail_type, owner, house_laser_rgb),
                attachment.flh,
                attachment.on_turret,
            ));
        } else if let Some(trail) = old_intrinsic.next() {
            rebuilt.push(trail);
        }
    }
    rebuilt.extend(old_intrinsic);
    rebuilt.extend(attach);
    rebuilt
}

fn build_techno_trails(
    attachments: &[LaserTrailAttachment],
    registry: &LaserTrailRegistry,
    owner: Option<InternedId>,
    house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
) -> Vec<TrailRuntime> {
    attachments
        .iter()
        .filter_map(|attachment| {
            let trail_type = registry.get(attachment.type_index)?;
            Some(TrailRuntime::new(
                attachment.type_index,
                trail_color(trail_type, owner, house_laser_rgb),
                attachment.flh,
                attachment.on_turret,
            ))
        })
        .collect()
}

fn build_type_index_trails(
    type_indices: &[u32],
    registry: &LaserTrailRegistry,
    owner: Option<InternedId>,
    house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
) -> Vec<TrailRuntime> {
    type_indices
        .iter()
        .filter_map(|&type_index| {
            let trail_type = registry.get(type_index)?;
            Some(TrailRuntime::new(
                type_index,
                trail_color(trail_type, owner, house_laser_rgb),
                [0, 0, 0],
                false,
            ))
        })
        .collect()
}

/// Phobos `LaserTrailClass` constructor: an is-house-color type resolves the
/// owner house's laser colour once; with no owner it keeps the type colour.
fn trail_color(
    trail_type: &LaserTrailType,
    owner: Option<InternedId>,
    house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
) -> [u8; 3] {
    if trail_type.is_house_color
        && let Some(owner) = owner
    {
        house_laser_rgb(owner)
    } else {
        trail_type.color
    }
}

fn add_velocity(location: ProjectileCoord, velocity: ProjectileVelocity) -> ProjectileCoord {
    // Bullet AI's `drawnCoords = location + Velocity` in native double
    // precision, truncated by the CoordStruct copy.
    let x =
        i32::try_from((f64::from(location.x) + f64::from_bits(velocity.x.bits())).trunc() as i64)
            .unwrap_or(location.x);
    let y =
        i32::try_from((f64::from(location.y) + f64::from_bits(velocity.y.bits())).trunc() as i64)
            .unwrap_or(location.y);
    let z =
        i32::try_from((f64::from(location.z) + f64::from_bits(velocity.z.bits())).trunc() as i64)
            .unwrap_or(location.z);
    ProjectileCoord::new(x, y, z)
}

/// Phobos `LaserTrailClass::Update`: spacing is strictly greater than
/// `SegmentLength^2`; the `LastLocation` updates once that distance is spent
/// even when the trail is hidden or only moved vertically under
/// `IgnoreVertical`.
fn advance_trail(
    trail: &mut TrailRuntime,
    location: ProjectileCoord,
    trail_type: &LaserTrailType,
) -> Option<TrailSegment> {
    let Some(previous) = trail.last_location else {
        trail.last_location = Some(location);
        return None;
    };
    // i128 keeps the squared distance exact for every i32 coordinate pair:
    // the largest difference is 2^32 - 1, whose squared sum across three axes
    // fits without overflow. The previous i64 sum could wrap for damaged save
    // points or teleported coordinates (debug panic, release miscompare).
    let dx = i128::from(location.x) - i128::from(previous.x);
    let dy = i128::from(location.y) - i128::from(previous.y);
    let dz = i128::from(location.z) - i128::from(previous.z);
    let distance_squared = dx * dx + dy * dy + dz * dz;
    let limit = i128::from(trail_type.segment_length);
    if distance_squared <= limit * limit {
        return None;
    }
    let vertical_only_ignored = trail_type.ignore_vertical && dx.abs() <= 16 && dy.abs() <= 16;
    let emission =
        (trail.visible && !trail.cloaked && !vertical_only_ignored).then_some(TrailSegment {
            type_index: trail.type_index,
            from: previous,
            to: location,
            color: trail.current_color,
        });
    trail.last_location = Some(location);
    emission
}

fn laser_trail_birth(trail_type: &LaserTrailType, segment: TrailSegment, frame: i32) -> LaserBirth {
    LaserBirth {
        frame,
        from: segment.from,
        to: segment.to,
        z_adjust: 0,
        duration: trail_type.fade_duration(64),
        width: trail_type.thickness,
        supported: trail_type.is_intense,
        color: LaserColor::SingleColor(segment.color),
        fade_start: NativeF32Bits::ONE,
        fade_end: NativeF32Bits::POSITIVE_ZERO,
        follow: None,
    }
}

fn electric_bolt_trail_birth(
    trail_type: &LaserTrailType,
    segment: TrailSegment,
    frame: i32,
    phase: i32,
) -> ElectricBoltBirth {
    let lifetime = 1i32 << (trail_type.fade_duration(17).clamp(1, 31) - 1);
    ElectricBoltBirth {
        frame,
        from: segment.from,
        to: segment.to,
        z_adjust: trail_type.bolt_z_adjust,
        phase,
        alternate_color: trail_type.is_alternate_color,
        colors: trail_type.bolt_colors,
        disable: trail_type.bolt_disable,
        arcs: trail_type.bolt_arcs,
        lifetime,
        one_owner_per_techno: false,
        owner: None,
    }
}

fn radiation_beam_trail_birth(
    trail_type: &LaserTrailType,
    segment: TrailSegment,
    frame: i32,
    default_rad_color: &[u8; 3],
) -> RadiationBeamBirth {
    RadiationBeamBirth {
        frame,
        from: segment.from,
        to: segment.to,
        z_adjust: 0,
        color: trail_type.beam_color.unwrap_or(*default_rad_color),
        house: None,
        house_color: BeamHouseColor::None,
        duration: trail_type.fade_duration(15),
        amplitude: NativeF64Bits::from_bits(trail_type.beam_amplitude.to_bits()),
        eruption: false,
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_segment(
    trail_type: &LaserTrailType,
    segment: TrailSegment,
    frame: i32,
    phase: i32,
    default_rad_color: &[u8; 3],
    lasers: &mut Lasers,
    electric_bolts: &mut ElectricBolts,
    radiation_beams: &mut RadiationBeams,
    house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
) {
    match trail_type.draw_type {
        LaserTrailDrawType::Laser => {
            lasers.create(laser_trail_birth(trail_type, segment, frame), |owner| {
                house_laser_rgb(owner)
            });
        }
        LaserTrailDrawType::EBolt => {
            electric_bolts.create(electric_bolt_trail_birth(trail_type, segment, frame, phase));
        }
        LaserTrailDrawType::RadBeam => {
            radiation_beams.create(
                radiation_beam_trail_birth(trail_type, segment, frame, default_rad_color),
                |_, _| [0, 0, 0],
            );
        }
    }
}

#[cfg(all(test, tests_app_presentation))]
#[path = "laser_trails_tests.rs"]
mod tests;

/// Helpers for rendering/geometry tests without a live simulation.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_support {
    use super::*;

    pub(crate) fn new_trail(
        type_index: u32,
        color: [u8; 3],
        flh: [i32; 3],
        on_turret: bool,
    ) -> TrailRuntime {
        TrailRuntime::new(type_index, color, flh, on_turret)
    }

    pub(crate) fn set_last_location(trail: &mut TrailRuntime, location: Option<ProjectileCoord>) {
        trail.last_location = location;
    }

    pub(crate) fn last_location(trail: &TrailRuntime) -> Option<ProjectileCoord> {
        trail.last_location
    }

    pub(crate) fn set_visibility(trail: &mut TrailRuntime, visible: bool, cloaked: bool) {
        trail.visible = visible;
        trail.cloaked = cloaked;
    }

    pub(crate) fn advance(
        trail: &mut TrailRuntime,
        location: ProjectileCoord,
        trail_type: &LaserTrailType,
    ) -> Option<TrailSegment> {
        advance_trail(trail, location, trail_type)
    }

    pub(crate) fn segment_parts(
        segment: TrailSegment,
    ) -> (u32, ProjectileCoord, ProjectileCoord, [u8; 3]) {
        (segment.type_index, segment.from, segment.to, segment.color)
    }

    pub(crate) fn techno_runtime_for_test(
        attachments: &[LaserTrailAttachment],
        registry: &LaserTrailRegistry,
        owner: Option<InternedId>,
        house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
    ) -> Vec<(u32, [u8; 3], [i32; 3], bool)> {
        build_techno_trails(attachments, registry, owner, house_laser_rgb)
            .into_iter()
            .map(|t| (t.type_index, t.current_color, t.flh, t.on_turret))
            .collect()
    }

    pub(crate) fn type_runtime_for_test(
        indices: &[u32],
        registry: &LaserTrailRegistry,
        owner: Option<InternedId>,
        house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
    ) -> Vec<(u32, [u8; 3], [i32; 3], bool)> {
        build_type_index_trails(indices, registry, owner, house_laser_rgb)
            .into_iter()
            .map(|t| (t.type_index, t.current_color, t.flh, t.on_turret))
            .collect()
    }

    pub(crate) fn trail_color_for_test(
        trail_type: &LaserTrailType,
        owner: Option<InternedId>,
        house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
    ) -> [u8; 3] {
        trail_color(trail_type, owner, house_laser_rgb)
    }

    pub(crate) fn laser_birth_for_test(
        trail_type: &LaserTrailType,
        segment: TrailSegment,
        frame: i32,
    ) -> LaserBirth {
        laser_trail_birth(trail_type, segment, frame)
    }

    pub(crate) fn ebolt_birth_for_test(
        trail_type: &LaserTrailType,
        segment: TrailSegment,
        frame: i32,
        phase: i32,
    ) -> ElectricBoltBirth {
        electric_bolt_trail_birth(trail_type, segment, frame, phase)
    }

    pub(crate) fn radbeam_birth_for_test(
        trail_type: &LaserTrailType,
        segment: TrailSegment,
        frame: i32,
        default_rad_color: &[u8; 3],
    ) -> RadiationBeamBirth {
        radiation_beam_trail_birth(trail_type, segment, frame, default_rad_color)
    }

    pub(crate) fn spawn_for_test(
        trail_type: &LaserTrailType,
        segment: TrailSegment,
        frame: i32,
        phase: i32,
        default_rad_color: &[u8; 3],
        lasers: &mut Lasers,
        electric_bolts: &mut ElectricBolts,
        radiation_beams: &mut RadiationBeams,
    ) {
        spawn_segment(
            trail_type,
            segment,
            frame,
            phase,
            default_rad_color,
            lasers,
            electric_bolts,
            radiation_beams,
            &|_| [0, 0, 0],
        );
    }

    pub(crate) fn add_velocity_for_test(
        location: ProjectileCoord,
        velocity: ProjectileVelocity,
    ) -> ProjectileCoord {
        add_velocity(location, velocity)
    }

    pub(crate) fn make_segment(
        type_index: u32,
        from: ProjectileCoord,
        to: ProjectileCoord,
        color: [u8; 3],
    ) -> TrailSegment {
        TrailSegment {
            type_index,
            from,
            to,
            color,
        }
    }
}
