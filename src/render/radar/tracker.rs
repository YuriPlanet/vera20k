//! Retained live-radar object tracker.
//!
//! This is presentation state, deliberately not simulation state. Active YR's
//! registered byte (`TechnoClass+0x423`) and discovery/visibility decisions are
//! local-client facts: they read `g_PlayerPtr` and that client's shroud. The
//! tracker is also recreated by `FUN_00655990` and on load. Its dots are
//! drawn by `RadarClass::RenderCellPixel @ 0x00655C50` (RefreshRadar
//! `0x00657D77`, Update `0x006574C3`/`0x00657520`). `RenderTrackedObjects @
//! 0x00656150`, which draws every tracked pixel without RenderCellPixel's
//! eligibility tests, is RefreshRadar's windowless branch (`g_hWnd` null,
//! `0x00657D30`) and does not run in a windowed game. Serializing or
//! world-hashing it would therefore make a local view cache part of lockstep.
//!
//! `RadarClass::MarkPixelDirty @ 0x006562D0` queues one pixel for Update's
//! RenderCellPixel pass; this owner recomputes every dot on each minimap
//! update instead, so its callers' requests are subsumed.
//!
//! Sim-scale deviation, the maintainer's choice: the tracker syncs once per
//! drawn picture, not once per Logic frame (`TechnoClass+0x4A0`,
//! `0x0070D990`), so that no per-tick pass runs over every unit. When several
//! frames pass between pictures, objects sharing one exact pixel can take
//! another order there: only which of them colours that pixel or answers a
//! click on it differs.

use crate::map::houses::HouseColorMap;
use crate::render::snapshot::SnapshotObject;
use crate::rules::house_colors::HouseColorRamps;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::vision::FogState;
use crate::sim::world::ControlProjection;
use crate::util::lookup_hash::{LookupMap, LookupSet};

use super::geometry::NativeRadarSurfaceGeometry;
use super::helpers::owner_dot_color;
use super::visibility::{RadarRegistrationVisibilityFacts, radar_cell_shrouded};

const TRACKER_BUCKET_COUNT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadarTrackerEntry {
    pub stable_id: u64,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct RadarProjectionFacts {
    pub native_surface: Option<NativeRadarSurfaceGeometry>,
    pub world_origin_x: f32,
    pub world_origin_y: f32,
    pub world_width: f32,
    pub world_height: f32,
    pub map_offset_x: f32,
    pub map_offset_y: f32,
    pub map_pixel_w: f32,
    pub map_pixel_h: f32,
}

impl RadarProjectionFacts {
    pub fn cell_axis_scale(self) -> f32 {
        if let Some(surface) = self.native_surface {
            return surface.zoom();
        }
        // Mapless/headless adapter retained for tests without MapClass data.
        let x_scale =
            self.map_pixel_w / self.world_width.max(1.0) * (crate::map::terrain::TILE_WIDTH * 0.5);
        let y_scale = self.map_pixel_h / self.world_height.max(1.0)
            * (crate::map::terrain::TILE_HEIGHT * 0.5);
        x_scale.abs().min(y_scale.abs()).max(f32::EPSILON)
    }

    /// The mapless fallback's cell under pixel `(x, y)`. A generated surface
    /// answers from its own table
    /// ([`super::terrain::NativeRadarTerrainSurface::visibility_cell`]).
    pub fn mapless_pixel_to_cell(self, x: i32, y: i32) -> Option<(u16, u16)> {
        debug_assert!(self.native_surface.is_none());
        let normalized_x = (x as f32 - self.map_offset_x) / self.map_pixel_w.max(1.0);
        let normalized_y = (y as f32 - self.map_offset_y) / self.map_pixel_h.max(1.0);
        let screen_x = self.world_origin_x + normalized_x * self.world_width;
        let screen_y = self.world_origin_y + normalized_y * self.world_height;
        // Inverse of iso_to_screen: sx=(rx-ry)*TILE_WIDTH/2 and
        // sy=(rx+ry)*TILE_HEIGHT/2.
        let rx = screen_x / crate::map::terrain::TILE_WIDTH
            + screen_y / crate::map::terrain::TILE_HEIGHT;
        let ry = screen_y / crate::map::terrain::TILE_HEIGHT
            - screen_x / crate::map::terrain::TILE_WIDTH;
        let rx = rx.round() as i32;
        let ry = ry.round() as i32;
        (rx >= 0 && ry >= 0 && rx <= i32::from(u16::MAX) && ry <= i32::from(u16::MAX))
            .then_some((rx as u16, ry as u16))
    }
}

pub fn radar_entity_owner_color(
    entity: &impl crate::render::snapshot::SnapshotObject,
    interner: Option<&crate::sim::intern::StringInterner>,
    house_colors: &HouseColorMap,
    ramps: &HouseColorRamps,
    owner_allied_with_observer: bool,
) -> [u8; 4] {
    // Radar655F48 asks the class's +D0(0) only when +C4 says disguised.
    let color_owner = if entity.disguise().is_some_and(|d| d.is_disguised()) {
        // `GameEntity::disguise_house(false, observer, ..)`, captured for
        // the frame's local player, the observer.
        entity.radar().disguise_house[usize::from(owner_allied_with_observer)]
    } else {
        Some(entity.owner())
    };
    let Some(color_owner) = color_owner else {
        // 655FD6..655FE5 finds literal LightGrey but copies ColorScheme+330
        // directly. Constructor68C769..68C7DC writes palette index16 there;
        // the admitted pixel suffix stores WORD0010, not that scheme's RGB.
        // Executed source/pixel controls: spatial_oracle/mirage_disguise.json.
        let rgb = crate::render::native_surface_format::RGB565.unpack_rgb8(16);
        return crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
            .quantize_rgba8([rgb[0], rgb[1], rgb[2], 255]);
    };
    let owner_str = interner.map_or("", |interner| interner.resolve(color_owner));
    // Building and mobile tracker entries share RenderCellPixel's owner/remap
    // path. Khaki is terrain-only.
    owner_dot_color(owner_str, house_colors, ramps)
}

/// RenderCellPixel's combat flash (`0x00655FEB..0x00656042`): while an
/// object of the current player has frames `r > 0` left on its radar combat
/// flash (`TechnoClass+0x174`), its pixel word is inverted whenever
/// `(r - 1) / FlashFrameTime` is odd. TechnoClass+0x4A0's matching redraw
/// request at each period boundary (`0x0070DBCC..0x0070DC37`) is subsumed:
/// every dot is recomputed on each minimap update.
///
/// Deliberate differences:
/// - `FlashFrameTime=0` divides by zero natively (`0x0070DC29`); here it
///   never flashes, as outside data never stops the game.
/// - The maintainer's choice, with the per-update recompute above: a re-hit
///   while the dot is inverted restarts the flash, and natively the request
///   at the restart's first boundary (`r % FlashFrameTime == 0`,
///   `0x0070DC29..0x0070DC37`) is missed when the hit lands after the
///   victim's own update that frame, leaving the dot inverted about six
///   frames longer with retail 49/7; here the new phase shows at once.
pub(super) fn radar_combat_flash_inverts(
    entity: &impl crate::render::snapshot::SnapshotObject,
    current_player: Option<InternedId>,
    rules: Option<&RuleSet>,
) -> bool {
    let Some(period) = rules
        .map(|rules| rules.general.flash_frame_time)
        .filter(|&period| period != 0)
    else {
        return false;
    };
    // Captured at the frame's committed binary frame.
    let remaining = entity.radar().combat_flash_remaining;
    remaining > 0 && (remaining - 1) / period % 2 == 1 && current_player == Some(entity.owner())
}

/// RenderCellPixel's test of one tracker entry. `pixel_cell` is the cell its
/// inverse (`0x00655CB8..0x00655D03`) names for the entry's pixel.
pub fn radar_pixel_candidate_eligible(
    entry: RadarTrackerEntry,
    frame: &impl crate::render::snapshot::SnapshotObjects,
    houses: &crate::sim::houses::Houses,
    local_owner: Option<InternedId>,
    fog: &FogState,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    full_visibility: bool,
    control: &ControlProjection<'_>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    pixel_cell: Option<(u16, u16)>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    let Some(entity) = frame.object(entry.stable_id) else {
        return false;
    };
    let object = rules
        .zip(interner)
        .and_then(|(rules, interner)| interner.object_type(entity.type_ref(), rules));

    if let Some(local_owner) = local_owner {
        if !full_visibility {
            let (rx, ry) = pixel_cell.unwrap_or((entity.position().rx(), entity.position().ry()));
            let owner_is_human = control.native_player_on(entity.owner(), Some(local_owner));
            if radar_cell_shrouded(fog, cells, local_owner, (rx, ry)) && !owner_is_human {
                return false;
            }
        }
        // RenderCellPixel @ 0x00655DFF tests RadarInvisible before the later
        // Insignificant/RadarVisible branch. RadarVisible cannot rescue a
        // hostile RadarInvisible object.
        // `PlayerPtr->Is_Ally_ByObject(object)` (`0x00655E09`), asked only of
        // a RadarInvisible object: nothing else in this test reads it.
        // Phobos replaces that two-way ally test with its
        // `RadarInvisibleToHouse`/`CanTargetHouse` buckets.
        if let Some(object_type) = object.filter(|object| object.radar_invisible) {
            let hides = if rules.is_some_and(|rules| rules.phobos()) {
                let viewer_is_neutral = houses
                    .get(&local_owner)
                    .is_some_and(|house| house.multiplay_passive());
                radar_invisible_to_house_hides(
                    object_type.radar_invisible_to_house,
                    entity.owner(),
                    local_owner,
                    viewer_is_neutral,
                    interner,
                    alliances,
                )
            } else {
                entity.owner() != local_owner
                    && !interner.is_some_and(|interner| {
                        alliances.is_allied(interner, local_owner, entity.owner())
                    })
            };
            if hides {
                return false;
            }
        }
    }

    if object.is_some_and(|object| object.insignificant && !object.radar_visible)
        && !houses
            .get(&entity.owner())
            .is_some_and(|house| !house.multiplay_passive())
    {
        return false;
    }

    // Negative native evidence: this live pixel gate does not read gap cover,
    // current cloak state, Invisible=, or sensor state.
    true
}

/// Phobos `EnumFunctions::CanTargetHouse(RadarInvisibleToHouse.Get(Enemies),
/// pTechno->Owner, HouseClass::CurrentPlayer)` (`src/Utilities/EnumFunctions.cpp`)
/// at hook `0x655DDD`: the object owner's bucket against the viewing player.
/// `owner` first asks `Owner`; a neutral viewer asks `Neutral` before the
/// alliance test (`HouseClass::IsNeutral` is the house's `MultiplayPassive`);
/// an ally asks `Allies`; anyone else `Enemies`.
fn radar_invisible_to_house_hides(
    flags: crate::rules::phobos_shields::AffectedHouse,
    owner: InternedId,
    viewer: InternedId,
    viewer_is_neutral: bool,
    interner: Option<&crate::sim::intern::StringInterner>,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
) -> bool {
    use crate::rules::phobos_shields::AffectedHouse;
    if owner == viewer {
        return flags.contains(AffectedHouse::OWNER);
    }
    if viewer_is_neutral {
        return flags.contains(AffectedHouse::NEUTRAL);
    }
    let allied = interner.is_some_and(|interner| alliances.is_allied(interner, owner, viewer));
    if allied {
        flags.contains(AffectedHouse::ALLIES)
    } else {
        flags.contains(AffectedHouse::ENEMIES)
    }
}

#[derive(Debug, Clone)]
struct RadarObjectCache {
    cached_x: i32,
    cached_y: i32,
    registered: bool,
    discovered: bool,
    owner: InternedId,
    local_front: bool,
    pixels: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarObjectUpdate {
    pub stable_id: u64,
    pub owner: InternedId,
    pub origin: (i32, i32),
    pub event_source_cell: Option<(u16, u16)>,
    pub enemy_sensed_prefilter: bool,
    /// Ares `SensorArray.Warn=`: TechnoClass_RadarTrackingUpdate_
    /// AnnounceDetected10016E60 (hook70DA95) skips the type-5 event of a
    /// type that does not warn. True unless the game's Ares switch read the
    /// key.
    pub sensor_array_warn: bool,
    pub foundation: Option<(u32, u32)>,
    pub radar_scale: f32,
    pub discovery_observed: bool,
    pub visibility: RadarRegistrationVisibilityFacts,
    pub local_front: bool,
    /// Present with the native radar surface ([`RadarSurfaceEdge`]).
    pub surface_edge: Option<RadarSurfaceEdge>,
}

/// TechnoClass+0x4A0's off-surface step (`0x0070DADC..0x0070DB64`): the
/// generated surface's size (`pRadarSurface` GetRect, vt+0x78) and, when the
/// object's cell (GetCell, vt+0x1C4) is in the playfield
/// (`MapClass::Is_Cell_In_Playfield @ 0x00578540`, mode 1), its Location
/// re-projected with clamping (`FUN_006557F0`, clamp 1). Builders fill it when
/// the fresh pixel lies off the surface, and always for Buildings, whose
/// cached pixel the tracker may test instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadarSurfaceEdge {
    pub size: (i32, i32),
    pub in_playfield_origin: Option<(i32, i32)>,
}

impl RadarSurfaceEdge {
    pub fn contains(self, pixel: (i32, i32)) -> bool {
        (0..self.size.0).contains(&pixel.0) && (0..self.size.1).contains(&pixel.1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadarSensedPresentationEvent {
    pub stable_id: u64,
    pub out_code: u8,
    pub cell: (u16, u16),
}

/// Client-local equivalent of RadarClass+0x1258 plus the per-object cached
/// `+0x208/+0x20C`, registered `+0x423`, and discovery facts needed to update
/// it. Bucket order is observable because `RenderCellPixel @ 0x00655C50`
/// selects the first eligible exact-coordinate entry.
#[derive(Debug, Clone)]
pub struct RetainedRadarTracker {
    buckets: Vec<Vec<RadarTrackerEntry>>,
    /// By stable id. Its order reaches nothing: stale objects' entries leave
    /// the same buckets in whatever order they are removed.
    objects: LookupMap<u64, RadarObjectCache>,
    action40_building_tail_pending: bool,
    dirty_pixels: Vec<(i32, i32)>,
}

/// `RadarClass::CreateTracker @ 0x006558D0` (its sole caller is the random
/// map generator, `0x0059A51A`) allocates the same 256 empty buckets. Its
/// teardown, `FreeBuffers @ 0x00655A90` from the destructor `0x00652C00`, is
/// this value's drop.
impl Default for RetainedRadarTracker {
    fn default() -> Self {
        Self {
            buckets: vec![Vec::new(); TRACKER_BUCKET_COUNT],
            objects: LookupMap::default(),
            action40_building_tail_pending: false,
            dirty_pixels: Vec::new(),
        }
    }
}

impl RetainedRadarTracker {
    /// `FUN_00655990` recreates tracker storage and clears every Techno's
    /// `+0x423`, but does not clear discovery. The action's immediate forced
    /// tail repopulates Buildings in reverse BuildingClass array order; mobiles
    /// remain clear until their later ordinary `TechnoClass+0x4A0` visit.
    pub fn reset_for_action40(&mut self) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        for cache in self.objects.values_mut() {
            cache.registered = false;
            cache.pixels.clear();
        }
        self.dirty_pixels.clear();
        self.action40_building_tail_pending = true;
    }

    /// Load/view replacement reconstructs all local presentation facts from
    /// the restored world and fog, matching radar-storage recreation.
    pub fn reset_for_load_or_view(&mut self) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        self.objects.clear();
        self.dirty_pixels.clear();
        self.action40_building_tail_pending = false;
    }

    pub fn take_action40_building_tail_pending(&mut self) -> bool {
        std::mem::take(&mut self.action40_building_tail_pending)
    }

    pub fn take_dirty_pixels(&mut self) -> Vec<(i32, i32)> {
        std::mem::take(&mut self.dirty_pixels)
    }

    /// Remove objects which no longer exist or have reached an unregistering
    /// lifecycle state. Objects merely absent from LogicClass are retained:
    /// native radar registration is independent of LogicVector membership.
    pub fn remove_absent_or_ineligible(
        &mut self,
        frame: &impl crate::render::snapshot::SnapshotObjects,
    ) {
        let stale: Vec<u64> = self
            .objects
            .keys()
            .copied()
            .filter(|&stable_id| {
                frame.object(stable_id).is_none_or(|entity| {
                    entity.lifecycle().in_limbo() || !entity.lifecycle().object_alive()
                })
            })
            .collect();
        for stable_id in stale {
            self.unregister(stable_id);
            self.objects.remove(&stable_id);
        }
    }

    /// Presentation-frame equivalent of `TechnoClass+0x4A0 @ 0x0070D990`.
    /// The exact native order is remove OLD, write cached coordinates, then add
    /// NEW. Buildings retain their old cached coordinate on ordinary param=0;
    /// action 40 passes param=1 and therefore forces recomputation.
    pub fn update_object(
        &mut self,
        update: RadarObjectUpdate,
        force_building_coord: bool,
    ) -> Option<RadarSensedPresentationEvent> {
        let existing = self.objects.get(&update.stable_id);
        let old_origin = existing.map(|cache| (cache.cached_x, cache.cached_y));
        let origin = if update.foundation.is_some() && !force_building_coord {
            old_origin.unwrap_or(update.origin)
        } else {
            update.origin
        };
        let was_registered = existing.is_some_and(|cache| cache.registered);
        let was_discovered = existing.is_some_and(|cache| cache.discovered);
        let discovered = was_discovered || update.discovery_observed;
        let visibility = update.visibility.evaluate(discovered);
        // A visible object whose pixel lies off the generated surface is
        // drawn on its edge, re-projected from its Location with clamping
        // (`0x0070DB27..0x0070DB64`), while its cell is in the playfield;
        // otherwise it is radar-invisible (`0x0070DB0A..0x0070DB25`).
        let (origin, visible) = match update.surface_edge {
            Some(edge) if visibility.visible && !edge.contains(origin) => {
                match edge.in_playfield_origin {
                    Some(clamped) => (clamped, true),
                    None => (origin, false),
                }
            }
            _ => (origin, visibility.visible),
        };
        // An unseen mobile has no persistent state until discovery or a
        // radar contact. Its next turn computes a fresh origin. Buildings
        // retain their first pixel even while hidden. A previously detected
        // mobile still needs its removal and its discovery history.
        if existing.is_none()
            && !discovered
            && !visible
            && visibility.out_code == 0
            && update.foundation.is_none()
        {
            return None;
        }
        let registration_identity_changed = existing.is_some_and(|cache| {
            cache.owner != update.owner || cache.local_front != update.local_front
        });

        let remove = was_registered
            && (old_origin != Some(origin) || !visible || registration_identity_changed);
        if remove {
            self.unregister(update.stable_id);
        }

        let registered_after_remove = was_registered && !remove;
        if old_origin != Some(origin)
            || registration_identity_changed
            || was_discovered != discovered
        {
            self.objects
                .entry(update.stable_id)
                .and_modify(|cache| {
                    cache.cached_x = origin.0;
                    cache.cached_y = origin.1;
                    cache.discovered = discovered;
                    cache.owner = update.owner;
                    cache.local_front = update.local_front;
                })
                .or_insert(RadarObjectCache {
                    cached_x: origin.0,
                    cached_y: origin.1,
                    registered: false,
                    discovered,
                    owner: update.owner,
                    local_front: update.local_front,
                    pixels: Vec::new(),
                });
        }

        if visible && !registered_after_remove {
            if let Some((width, height)) = update.foundation {
                let mut pixels = radar_foundation_brush(width, height, update.radar_scale);
                for (x, y) in &mut pixels {
                    *x = origin.0.wrapping_add(*x);
                    *y = origin.1.wrapping_add(*y);
                }
                self.register(update.stable_id, &pixels, update.local_front);
            } else {
                self.register(update.stable_id, &[origin], update.local_front);
            }
        }
        if visibility.out_code != 0 && update.enemy_sensed_prefilter && update.sensor_array_warn {
            update
                .event_source_cell
                .map(|cell| RadarSensedPresentationEvent {
                    stable_id: update.stable_id,
                    out_code: visibility.out_code,
                    cell,
                })
        } else {
            None
        }
    }

    /// AddObjectToTracker @ 0x00655560: reject an exact duplicate, insert the
    /// local player's object at bucket front, append every non-local object.
    fn add(&mut self, entry: RadarTrackerEntry, local_front: bool) -> bool {
        let bucket = &mut self.buckets[tracker_bucket(entry.x, entry.y)];
        if bucket.contains(&entry) {
            return false;
        }
        if local_front {
            bucket.insert(0, entry);
        } else {
            bucket.push(entry);
        }
        true
    }

    fn register(&mut self, stable_id: u64, pixels: &[(i32, i32)], local_front: bool) {
        // Registration follows removal. Reuse its pixel storage, including
        // the one-pixel case used by every moving vehicle and infantryman.
        let mut inserted = self
            .objects
            .get_mut(&stable_id)
            .map(|cache| std::mem::take(&mut cache.pixels))
            .unwrap_or_default();
        for &(x, y) in pixels {
            let entry = RadarTrackerEntry { stable_id, x, y };
            if self.add(entry, local_front) {
                self.dirty_pixels.push((x, y));
                inserted.push((x, y));
            }
        }
        if let Some(cache) = self.objects.get_mut(&stable_id) {
            cache.registered = true;
            cache.pixels = inserted;
        }
    }

    /// RemoveObjectFromTracker @ 0x00655740 shifts the remaining vector over
    /// the removed entry. `Vec::remove` preserves that exact relative order.
    fn unregister(&mut self, stable_id: u64) {
        let Some(cache) = self.objects.get_mut(&stable_id) else {
            return;
        };
        for &(x, y) in &cache.pixels {
            let bucket = &mut self.buckets[tracker_bucket(x, y)];
            if let Some(index) = bucket
                .iter()
                .position(|entry| entry.stable_id == stable_id && entry.x == x && entry.y == y)
            {
                bucket.remove(index);
                self.dirty_pixels.push((x, y));
            }
        }
        cache.registered = false;
        cache.pixels.clear();
    }

    /// RenderCellPixel's forward bucket scan, once for each occupied exact
    /// coordinate. An ineligible earlier entry does not block a later one.
    pub fn visible_winners(
        &self,
        mut eligible: impl FnMut(RadarTrackerEntry) -> bool,
    ) -> Vec<RadarTrackerEntry> {
        let mut chosen = LookupSet::default();
        let mut winners = Vec::new();
        for bucket in &self.buckets {
            for &entry in bucket {
                let coordinate = u64::from(entry.x as u32) | u64::from(entry.y as u32) << 32;
                if chosen.contains(&coordinate) || !eligible(entry) {
                    continue;
                }
                chosen.insert(coordinate);
                winners.push(entry);
            }
        }
        winners
    }

    /// `RadarClass::GetObjectAtRadarPixel @ 0x00656750` scans the selected
    /// bucket from back to front and returns the first exact-coordinate object.
    /// This is deliberately the reverse of `RenderCellPixel`'s forward scan.
    pub fn object_at_pixel(&self, x: i32, y: i32) -> Option<u64> {
        self.buckets[tracker_bucket(x, y)]
            .iter()
            .rev()
            .find(|entry| entry.x == x && entry.y == y)
            .map(|entry| entry.stable_id)
    }

    /// An installed pixel whose reverse hit still selects this object. A
    /// covered or retired entry cannot supply an ordinary input target. The caller
    /// admits only pixels represented by its current screen geometry.
    pub fn clickable_pixel(
        &self,
        stable_id: u64,
        mut usable: impl FnMut((i32, i32)) -> bool,
    ) -> Option<(i32, i32)> {
        let cache = self.objects.get(&stable_id)?;
        if !cache.registered {
            return None;
        }
        cache
            .pixels
            .iter()
            .copied()
            .find(|&(x, y)| self.object_at_pixel(x, y) == Some(stable_id) && usable((x, y)))
    }

    #[cfg(test)]
    pub(super) fn is_registered(&self, stable_id: u64) -> bool {
        self.objects
            .get(&stable_id)
            .is_some_and(|cache| cache.registered)
    }

    #[cfg(test)]
    pub(super) fn entries_at(&self, x: i32, y: i32) -> Vec<u64> {
        self.buckets[tracker_bucket(x, y)]
            .iter()
            .filter(|entry| entry.x == x && entry.y == y)
            .map(|entry| entry.stable_id)
            .collect()
    }
}

fn tracker_bucket(x: i32, y: i32) -> usize {
    x.wrapping_sub(y.wrapping_mul(5)) as u32 as usize & 0xff
}

/// Building radar brush constructor @ 0x006563B0. Native scales the foundation
/// width/height by radar zoom, rounds with +0.5, applies the 1-vs-2 minimum,
/// then emits this ordered isometric diamond rather than an occupancy square.
/// Native builds it once per Foundation index from the foundation size
/// tables; `RadarClass::GetFoundationPixels @ 0x00656580` returns the entry
/// for a building's type. Computing it from the same width and height here
/// gives the same pixels. Ares 3.0 builds a custom foundation's shape by the
/// same rows from its width and height (UpdateFoundationRadarShape 1000F510,
/// called for every type by 10015580, hook `0x006563B0`) and returns it for
/// a Foundation past the 22 stock ones (10015540, hook `0x00656584`).
pub(super) fn radar_foundation_brush(
    foundation_width: u32,
    foundation_height: u32,
    radar_scale: f32,
) -> Vec<(i32, i32)> {
    // `0x006563E2..0x00656446`: FILD the cell count, FMUL the f32 zoom, FADD
    // 0.5, raise to 1.0 for one cell (the multiply skipped) or 2.0 otherwise,
    // then `ftol`, all at x87 precision; f32 arithmetic rounds 5 x 0.7 up to
    // 3.5 and gives a cell too many.
    let scaled_dimension = |cells: u32| {
        use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53, X87Ordering};
        let constant = |value: f64| X87Chop53::load_f64(NativeF64Bits::from_bits(value.to_bits()));
        let minimum = if cells == 1 { 1 } else { 2 };
        let (Ok(scale), Ok(half), Ok(floor)) = (
            X87Chop53::load_f32(NativeF32Bits::from_bits(radar_scale.to_bits())),
            constant(0.5),
            constant(f64::from(minimum)),
        ) else {
            return minimum;
        };
        let scaled = if cells == 1 {
            scale
        } else {
            X87Chop53::mul(X87Chop53::load_i32(cells as i32), scale)
        };
        let value = X87Chop53::add(scaled, half);
        let value = if X87Chop53::compare(floor, value) == X87Ordering::Greater {
            floor
        } else {
            value
        };
        X87Chop53::ftol_i32_low_masked(value)
    };
    let width = scaled_dimension(foundation_width);
    let height = scaled_dimension(foundation_height);
    let mut pixels = Vec::new();
    for row in 0..width.wrapping_add(height).wrapping_sub(1) {
        let start = if row < height {
            -row
        } else {
            row.wrapping_sub(height.wrapping_mul(2)).wrapping_add(2)
        };
        let end = if row < width {
            row
        } else {
            width.wrapping_mul(2).wrapping_sub(row).wrapping_sub(2)
        };
        for x in start..=end {
            pixels.push((x, row));
        }
    }
    pixels
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::render::radar::visibility::RadarMobileVisibilityFacts;
    use crate::sim::intern::test_intern;

    fn visible_mobile_facts() -> RadarMobileVisibilityFacts {
        RadarMobileVisibilityFacts {
            type_invisible: false,
            sinking: false,
            object_alive: true,
            in_limbo: false,
            owner_is_human_player: false,
            fresh_in_playfield: true,
            shrouded: false,
            cloak_state: 0,
            has_sensor: false,
            allied_with_current_player: false,
            height_leptons: 0,
            veteran_radar_invisible: false,
        }
    }

    fn update(stable_id: u64, local_front: bool) -> RadarObjectUpdate {
        RadarObjectUpdate {
            stable_id,
            owner: test_intern(if local_front { "Local" } else { "Enemy" }),
            origin: (40, 60),
            event_source_cell: Some((10, 20)),
            enemy_sensed_prefilter: true,
            sensor_array_warn: true,
            foundation: None,
            radar_scale: 1.0,
            discovery_observed: true,
            visibility: RadarRegistrationVisibilityFacts::Mobile(visible_mobile_facts()),
            local_front,
            surface_edge: None,
        }
    }

    #[test]
    fn radar_tracker_duplicate_insert_is_rejected_and_removal_preserves_order() {
        let mut tracker = RetainedRadarTracker::default();
        tracker.update_object(update(1, false), false);
        tracker.register(1, &[(40, 60)], false);
        tracker.update_object(update(2, false), false);
        tracker.update_object(update(3, false), false);
        assert_eq!(tracker.entries_at(40, 60), vec![1, 2, 3]);
        tracker.unregister(2);
        assert_eq!(tracker.entries_at(40, 60), vec![1, 3]);
    }

    #[test]
    fn unseen_mobiles_need_no_cache_until_the_first_contact() {
        let mut tracker = RetainedRadarTracker::default();
        let mut mobile = update(9, false);
        mobile.discovery_observed = false;
        mobile.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            shrouded: true,
            ..visible_mobile_facts()
        });
        for x in 0..100 {
            mobile.origin.0 = x;
            assert_eq!(tracker.update_object(mobile, false), None);
        }
        assert!(tracker.objects.is_empty());
        assert!(tracker.take_dirty_pixels().is_empty());
        mobile.visibility = RadarRegistrationVisibilityFacts::Mobile(visible_mobile_facts());
        tracker.update_object(mobile, false);
        assert!(tracker.is_registered(9));
        assert_eq!(tracker.take_dirty_pixels(), [mobile.origin]);
        tracker.update_object(mobile, false);
        assert!(tracker.take_dirty_pixels().is_empty());
        mobile.origin = (80, 90);
        tracker.update_object(mobile, false);
        assert_eq!(tracker.take_dirty_pixels(), [(99, 60), (80, 90)]);
        assert_eq!(tracker.entries_at(80, 90), vec![9]);
    }

    #[test]
    fn radar_tracker_move_hidden_and_newly_visible_follow_remove_write_add_order() {
        let mut tracker = RetainedRadarTracker::default();
        tracker.update_object(update(1, false), false);
        let mut moved = update(1, false);
        moved.origin = (41, 61);
        tracker.update_object(moved, false);
        assert!(tracker.entries_at(40, 60).is_empty());
        assert_eq!(tracker.entries_at(41, 61), vec![1]);

        moved.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            shrouded: true,
            ..visible_mobile_facts()
        });
        tracker.update_object(moved, false);
        assert!(!tracker.is_registered(1));
        moved.visibility = RadarRegistrationVisibilityFacts::Mobile(visible_mobile_facts());
        tracker.update_object(moved, false);
        assert!(tracker.is_registered(1));
        assert_eq!(tracker.entries_at(41, 61), vec![1]);
    }

    /// Off the generated surface, an object whose cell is outside the
    /// playfield is radar-invisible (`0x0070DB0A..0x0070DB25`); inside, its
    /// pixel is clamped onto the edge (`0x0070DB27..0x0070DB64`).
    #[test]
    fn radar_tracker_clamps_an_off_surface_pixel_only_inside_the_playfield() {
        let mut tracker = RetainedRadarTracker::default();
        let mut off = update(1, false);
        off.surface_edge = Some(RadarSurfaceEdge {
            size: (40, 100),
            in_playfield_origin: None,
        });
        tracker.update_object(off, false);
        assert!(!tracker.is_registered(1));
        off.surface_edge = Some(RadarSurfaceEdge {
            size: (40, 100),
            in_playfield_origin: Some((39, 60)),
        });
        tracker.update_object(off, false);
        assert_eq!(tracker.entries_at(39, 60), vec![1]);
    }

    #[test]
    fn radar_tracker_consumes_nonzero_visibility_outcode_as_local_event() {
        let mut tracker = RetainedRadarTracker::default();
        let mut sensed = update(1, false);
        sensed.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            cloak_state: 2,
            has_sensor: true,
            ..visible_mobile_facts()
        });
        assert_eq!(
            tracker.update_object(sensed, false),
            Some(RadarSensedPresentationEvent {
                stable_id: 1,
                out_code: 1,
                cell: (10, 20),
            })
        );
        sensed.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            cloak_state: 2,
            has_sensor: true,
            allied_with_current_player: true,
            ..visible_mobile_facts()
        });
        assert_eq!(tracker.update_object(sensed, false), None);
        sensed.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            cloak_state: 2,
            has_sensor: true,
            allied_with_current_player: false,
            ..visible_mobile_facts()
        });
        sensed.enemy_sensed_prefilter = false;
        assert_eq!(
            tracker.update_object(sensed, false),
            None,
            "native Foot/+0x684 prefilter rejects before CreateRadarEvent"
        );
    }

    /// `0x0065641F..0x00656446` scales at x87 precision: 5 cells at the zoom
    /// a 200-wide raw map gets (f32 0.7, just under) make 3.9999... and
    /// `ftol` gives 3, where f32 arithmetic rounds to 4.
    #[test]
    fn radar_brush_scales_foundations_at_x87_precision() {
        let zoom = 140.0_f32 / 200.0;
        let rows = |cells| radar_foundation_brush(cells, 1, zoom).last().unwrap().1 + 1;
        assert_eq!(rows(5), 3);
        assert_eq!(rows(2), 2);
    }

    #[test]
    fn radar_tracker_building_brush_is_native_irregular_diamond() {
        assert_eq!(
            radar_foundation_brush(3, 3, 1.0),
            vec![
                (0, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
                (-2, 2),
                (-1, 2),
                (0, 2),
                (1, 2),
                (2, 2),
                (-1, 3),
                (0, 3),
                (1, 3),
                (0, 4),
            ]
        );
    }

    #[test]
    fn radar_tracker_action40_building_tail_uses_reverse_creation_order() {
        let mut tracker = RetainedRadarTracker::default();
        let mut older = update(1, false);
        older.foundation = Some((1, 1));
        let mut newer = update(2, false);
        newer.foundation = Some((1, 1));
        tracker.reset_for_action40();
        assert!(tracker.take_action40_building_tail_pending());
        // BuildingClass array insertion follows monotonic Abstract stable
        // creation IDs in Rust; FUN_006E21E0 walks that array backward.
        tracker.update_object(newer, true);
        tracker.update_object(older, true);
        assert_eq!(tracker.entries_at(40, 60), vec![2, 1]);
    }
}
