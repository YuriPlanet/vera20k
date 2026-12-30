//! Ares `Type=Protect` (`src/Misc/SWTypes/Protect.cpp`): an Iron Curtain
//! over a rectangle or range with its own duration, sounds and blackout.
//!
//! Installed Ares: Activate `0x10074750`, Initialize `0x10074B60` (Iron
//! Curtain EVA lines, AnimHeight 5, AITargeting IronCurtain, the IronCurtain
//! cursor), LoadFromINI `0x10074C20` (`Protect.Duration`, `.PowerOutage`,
//! `.PlayFadeSoundTime`), GetRange `0x10074AD0` (the type's `SW.Range`, else
//! a 3x3 rectangle) and GetAnim `0x10074A90` (`SW.Animation`, else
//! `IronCurtainInvokeAnim=`, built by the common Launch). The Protect handler
//! also handles the stock Iron Curtain (`HandlesType 0x10074B40`). It is
//! never the Force Shield arm here: Protect_IsForceShield is set only for a
//! redirected `Type=ForceShield`, whose stock owner VERA keeps. That one takes
//! its buildings from [`area_technos`] when Ares is on.
//!
//! Activate on a charged Super, at the target cell's GetCoords: the type's
//! `StartSound=`, then (with a `SpecialSound=`) the fade countdown of
//! duration less `Protect.PlayFadeSoundTime` (default 0), a positive
//! `Protect.PowerOutage` blackout of the owner, then each Techno on the
//! area's cells (`CellClass::GetContent`) once, in UniqueID order
//! (DistinctCollector), skipping an immobilized (`+0x27C`) or warping-out
//! (`+0x270`) one and those `SW.AffectsHouse`/`SW.AffectsTarget` exclude,
//! gets IronCurtain (vt+0x154) with the duration, the owner and force 0.
//! It reports activation even when uncharged.
//!
//! Ledger: the invoke anim's and each curtain receiver's own RNG draws; timer
//! writes of each curtain, the Super's fade countdown and the owner's
//! blackout; the curtain receivers' detach calls (a parasite's ExitUnit).
//! Each curtain's duration scales by the type's `IronCurtain.Modifier` in
//! the Techno curtain (hook 70E2B0, 1004A880; `invulnerability`).

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_targeting::{HouseMask, TargetMask};
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::native_cell_content;

/// Prepared SW_Protect::Activate (`0x10074750`) walk for [`step_target`].
#[must_use = "curtain each target with step_target + apply_call_follow_ups"]
pub(super) struct ProtectLaunch {
    owner: InternedId,
    duration: i32,
    affects_house: HouseMask,
    affects_target: TargetMask,
    targets: Vec<u64>,
}

impl ProtectLaunch {
    pub(super) fn targets(&self) -> &[u64] {
        &self.targets
    }
}

/// SW_Protect::Activate `0x10074750` opening for `owner`'s Super of `sw_type`:
/// checks charge, plays StartSound, arms fade, starts blackout, and collects
/// the UniqueID-ordered candidates for [`step_target`].
pub(super) fn begin_launch(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    super_weapons: &mut SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
    (rx, ry): (u16, u16),
) -> Option<ProtectLaunch> {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return None;
    }
    let metadata = rules.super_weapon_metadata(&sw.id)?;
    let launch = metadata.launch();
    let targeting = metadata.targeting();
    let duration = launch
        .protect_duration()
        .unwrap_or(rules.general.iron_curtain_duration);
    let coords @ [x, y, z] = super::deck_coords(map.resolved_terrain.as_ref(), (rx, ry));
    // 1007479B: StartSound (+0xC4) through VocClass::PlayAt.
    if sw.start_sound.is_some() {
        sounds.emit(SimSoundEvent::SuperWeaponActivation {
            sw_type,
            world: crate::sim::anim_class::AnimWorldCoord { x, y, z },
        });
    }
    // The SpecialSound countdown and its location (Super+0x50/+0x54).
    if sw.special_sound.is_some()
        && let Some(instance) = super_weapons.instance_mut(&owner, &sw_type)
    {
        let fade = launch.protect_fade_sound_time().unwrap_or(0);
        instance.arm_fade(duration.wrapping_sub(fade), coords);
    }
    // HouseClass::CreatePowerOutage (0x0050BC90) for a positive blackout.
    let outage = launch.protect_power_outage().unwrap_or(0);
    if outage > 0 && houses.contains_key(&owner) {
        let frame = binary_frame;
        power_states.house_mut(owner).start_blackout(frame, outage);
    }
    // GetRange10074AD0: the type's SW.Range, else a 3x3 rectangle.
    let range = match launch.range() {
        (width, height) if width < 0.0 && height < 0 => (3.0, 3),
        range => range,
    };
    let targets = area_technos(
        occupancy,
        entities,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        range,
        (rx, ry),
    );
    Some(ProtectLaunch {
        owner,
        duration,
        affects_house: targeting.affects_house(),
        affects_target: targeting.affects_target(),
        targets,
    })
}

/// Apply IronCurtain (vt+0x154) to one collected candidate `id` if still
/// eligible; returns `true` when `curtain_object` ran and the caller must
/// drain follow-ups before checking the next candidate.
pub(super) fn step_target(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    alliances: &HouseAlliances,
    map: &WorldMap,
    binary_frame: u32,
    launch: &ProtectLaunch,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return false;
    };
    if entity.chrono_warp_latch() || status.is_warped_out() {
        return false;
    }
    let relation = ares_house_relation(interner, alliances, launch.owner, entity.owner());
    if !launch.affects_house.intersects(relation)
        || !techno_affected(
            map.resolved_terrain.as_ref(),
            entity,
            status.on_bridge(),
            launch.affects_target,
        )
    {
        return false;
    }
    let category = entity.category();
    super::iron_curtain::curtain_object(
        substrate,
        interner,
        binary_frame,
        rules,
        id,
        category,
        Some(launch.owner),
        launch.duration,
    );
    true
}

/// Helpers::Alex::for_each_in_rect_or_range over an SWRange, collected by a
/// DistinctCollector: the Technos in the cells' GetContent lists, each once,
/// in UniqueID order. An SWRange that is neither a rectangle nor a radius
/// covers nothing.
pub(super) fn area_technos(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    range: (f32, i32),
    center: (u16, u16),
) -> Vec<u64> {
    area_technos_with(
        occupancy,
        entities,
        terrain_objects,
        terrain,
        range,
        center,
        false,
    )
}

/// Helpers::Alex::for_each_in_rect_or_spread (the Dominator's,
/// `10037840`): the same rectangle, else for a height of 0 or less the
/// CellSpread of `max(int(width), 0)` when positive.
pub(super) fn area_technos_in_spread(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    range: (f32, i32),
    center: (u16, u16),
) -> Vec<u64> {
    area_technos_with(
        occupancy,
        entities,
        terrain_objects,
        terrain,
        range,
        center,
        true,
    )
}

fn area_technos_with(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    (width, height): (f32, i32),
    center: (u16, u16),
    spread: bool,
) -> Vec<u64> {
    let (cx, cy) = (i32::from(center.0 as i16), i32::from(center.1 as i16));
    let mut cells = Vec::new();
    if spread && !(height > 0 && (width as i32) > 0) {
        if height <= 0 && (width as i32) > 0 {
            for &(dx, dy) in crate::sim::combat::cell_spread::sweep(width as i32 as usize) {
                cells.push((cx + i32::from(dx), cy + i32::from(dy)));
            }
        }
    } else if height > 0 && (width as i32) > 0 {
        // for_each_in_rect: width x height cells from center - size/2.
        let width = width as i32;
        let (left, top) = (cx - width / 2, cy - height / 2);
        for y in top..top + height {
            for x in left..left + width {
                cells.push((x, y));
            }
        }
    } else if height <= 0 && width >= 0.0 {
        // CellRangeEnumerator: LTRB of range = 2*floor(r+0.99)+1 from
        // center - range/2 to left/top + range (inclusive), kept within the
        // squared cell distance.
        let radius = f64::from(width);
        let range = ((radius + 0.99).floor() as i32) * 2 + 1;
        let (left, top) = (cx - range / 2, cy - range / 2);
        for y in top..=top + range {
            for x in left..=left + range {
                let (dx, dy) = (f64::from(x - cx), f64::from(y - cy));
                if dx * dx + dy * dy <= radius * radius {
                    cells.push((x, y));
                }
            }
        }
    }
    let terrain = resolved_terrain;
    let mut found = std::collections::BTreeMap::new();
    for (x, y) in cells {
        // MapClass::TryGetCellAt: only real cells.
        let crate::sim::cell_rect::CellRef::Real(real) =
            crate::sim::cell_rect::get_cellclass_fallback(terrain, x, y)
        else {
            continue;
        };
        for member in native_cell_content(
            occupancy,
            terrain_objects,
            resolved_terrain,
            (real.rx, real.ry),
        ) {
            let CellObjectMember::Entity(id) = member else {
                continue;
            };
            if let Some(entity) = entities.get(id) {
                found.entry(entity.native_unique_id()).or_insert(id);
            }
        }
    }
    found.into_values().collect()
}

/// SWTypeExt::IsTechnoAffected: the Techno's cell must match the land/water
/// bits and its kind the content bits of `SW.AffectsTarget`, each only when
/// the mask names any of them.
pub(super) fn techno_affected(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    allowed: TargetMask,
) -> bool {
    if allowed.intersects(TargetMask::ALL_CELLS) {
        let coords = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            on_bridge,
            resolved_terrain,
        );
        let water = resolved_terrain
            .and_then(|terrain| terrain.cell((coords.x / 256) as u16, (coords.y / 256) as u16))
            .is_some_and(|cell| {
                cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
            });
        let needed = if water {
            TargetMask::WATER
        } else {
            TargetMask::LAND
        };
        if !allowed.intersects(needed) {
            return false;
        }
    }
    if allowed.intersects(TargetMask::ALL_CONTENTS) {
        let kind = match entity.category() {
            EntityCategory::Infantry => TargetMask::INFANTRY,
            EntityCategory::Unit | EntityCategory::Aircraft => TargetMask::UNIT,
            EntityCategory::Structure => TargetMask::BUILDING,
        };
        return allowed.intersects(kind);
    }
    true
}
