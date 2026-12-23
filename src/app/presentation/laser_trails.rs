//! Presentation-only Phobos LaserTrail runtime.
//!
//! Evidence: Phobos `src/New/Entity/LaserTrailClass.{h,cpp}` (trail history,
//! segment spacing, IgnoreVertical, Laser/EBolt/RadBeam births),
//! `Ext/Techno/Body.Update.cpp` and `Ext/Techno/Hooks.cpp` (per-tick FLH,
//! cloaking and transport reset), `Ext/Bullet/{Body,Hooks}.cpp` (position plus
//! velocity pre-draw and type replacement), `Ext/VoxelAnim/{Body,Hooks}.cpp`
//! (visibility and owner house).
//!
//! The history lives here, in the app presentation state, and never enters
//! `Simulation`, saves, hashes or RNG: it only reads the live objects each
//! logic frame and submits ordinary `LaserDraw`/`EBolt`/`RadBeam` effects to
//! the existing presentation owners. The only approximation is the EBolt
//! `phase`, derived from a presentation-only sequence instead of drawing the
//! process Main RNG (which is not simulation-owned and must not be perturbed
//! by this effect).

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
use crate::sim::world::Simulation;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

/// Phobos thick beams loop once per width line; cap authored values so a
/// malformed INI cannot stall a frame (normal values are 1–8).
const MAX_LASER_TRAIL_THICKNESS: i32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TrailOwnerKey {
    Techno(u64),
    Projectile(u64),
    VoxelAnim(u64),
}

#[derive(Debug, Clone)]
pub(crate) struct TrailRuntime {
    type_index: u32,
    flh: [i32; 3],
    on_turret: bool,
    last_location: Option<ProjectileCoord>,
    visible: bool,
    cloaked: bool,
    current_color: [u8; 3],
}

impl TrailRuntime {
    fn new(type_index: u32, color: [u8; 3], flh: [i32; 3], on_turret: bool) -> Self {
        Self {
            type_index,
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
    /// Bullet type key (`ProjectileType` interned ID) so a projectile type
    /// replacement rebuilds its trails (`Ext/Bullet/Body.cpp` `ClearLaserTrails`
    /// path).
    projectile_type: Option<InternedId>,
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
    segment_serial: u64,
}

impl LaserTrails {
    pub fn clear(&mut self) {
        self.owners.clear();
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
        lasers: &mut Lasers,
        electric_bolts: &mut ElectricBolts,
        radiation_beams: &mut RadiationBeams,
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
        );
        self.update_projectiles(sim, rules, tick, registry, house_laser_rgb, &mut spawned);
        self.update_voxel_anims(sim, rules, tick, registry, house_laser_rgb, &mut spawned);

        self.owners.retain(|_, owner| owner.last_seen == tick);

        for segment in spawned {
            let Some(trail_type) = registry.get(segment.type_index) else {
                continue;
            };
            self.segment_serial = self.segment_serial.wrapping_add(1);
            let phase = (((frame as u32).wrapping_mul(0x9E37_79B1) ^ self.segment_serial as u32)
                & 0xFF) as i32;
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
    ) {
        let art = rules.art();
        let entities = sim.entities();
        let terrain = sim.resolved_terrain();
        let terrain_objects = sim.terrain_objects();
        let frame_u32 = sim.session().binary_frame() as u32;

        for slot in entities.live_slots() {
            let Some(entity) = slot.entity() else {
                continue;
            };
            let Some(obj) = sim.interner().object_type(entity.type_ref(), rules) else {
                continue;
            };
            let Some(art_entry) = art.get(&obj.image).or_else(|| art.get(&obj.id)) else {
                continue;
            };
            if art_entry.laser_trail_attachments.is_empty() {
                continue;
            }
            let key = TrailOwnerKey::Techno(slot.id());
            if slot.status().in_limbo() {
                if let Some(owner) = self.owners.get_mut(&key) {
                    owner.last_seen = tick;
                    for trail in &mut owner.trails {
                        // EnterTransport: Visible=false, LastLocation unset.
                        trail.visible = false;
                        trail.last_location = None;
                    }
                }
                continue;
            }

            let owner_id = slot.owner();
            let owner = self.owners.entry(key).or_insert_with(|| OwnerTrails {
                last_seen: tick,
                projectile_type: None,
                trails: build_techno_trails(
                    &art_entry.laser_trail_attachments,
                    registry,
                    Some(owner_id),
                    house_laser_rgb,
                ),
            });
            owner.last_seen = tick;

            let source =
                FireSource::of_entity(entity, slot.body_facing(), slot.attack_target().target());
            let cloak_state = entity.cloak().map(|cloak| cloak.state()).unwrap_or(0);
            let rx = entity.position.rx();
            let ry = entity.position.ry();
            let is_drop_pod = entity.ares_drop_pod().is_some();

            for trail in &mut owner.trails {
                let Some(trail_type) = registry.get(trail.type_index) else {
                    continue;
                };
                if trail_type.drop_pod_only
                    && slot.category() != crate::map::entities::EntityCategory::Structure
                    && !is_drop_pod
                {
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
                    trail.visible = true;
                    continue;
                }
                trail.visible = true;
                if let Some(segment) = advance_trail(trail, trail_loc, trail_type) {
                    spawned.push(segment);
                }
            }
        }
    }

    fn update_projectiles(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        tick: u64,
        registry: &LaserTrailRegistry,
        house_laser_rgb: &impl Fn(InternedId) -> [u8; 3],
        spawned: &mut Vec<TrailSegment>,
    ) {
        let art = rules.art();
        for (&id, projectile) in sim.projectiles().iter() {
            let key = TrailOwnerKey::Projectile(id);
            let Some(type_id) = projectile.payload().projectile_type() else {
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
            let owner_house = sim
                .entities()
                .get(projectile.source_id())
                .map(|e| e.owner());
            let owner = self.owners.entry(key).or_insert_with(|| OwnerTrails {
                last_seen: tick,
                projectile_type: Some(type_id),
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

            let location = projectile.position();
            let drawn = add_velocity(location, projectile.velocity());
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
                projectile_type: None,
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
    let dx = i64::from(location.x) - i64::from(previous.x);
    let dy = i64::from(location.y) - i64::from(previous.y);
    let dz = i64::from(location.z) - i64::from(previous.z);
    let distance_squared = (dx * dx + dy * dy + dz * dz) as f64;
    let limit = f64::from(trail_type.segment_length);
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
        width: trail_type.thickness.clamp(0, MAX_LASER_TRAIL_THICKNESS),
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
