//! Ares `Type=SonarPulse` (`src/Misc/SWTypes/SonarPulse.cpp`): decloak the
//! affected Technos and keep them from cloaking for `SonarPulse.Delay`.
//!
//! Installed Ares: Activate `0x100753A0`, Initialize `0x100756D0` (no radar
//! event, delay 60, AITargeting Stealth, enemies on water for every mask),
//! LoadFromINI `0x10075710` (`SonarPulse.Delay` via ReadInteger; Action None
//! for a whole-map pulse), GetRange `0x10075680` (the type's `SW.Range`,
//! else radius 10) and Flags `0x100708C0` (NoEvent: the common Launch makes
//! no radar event).
//!
//! Activate: with a negative WidthOrRange every Techno of TechnoClass::Array,
//! otherwise those on the area's cells ([`super::protect::area_technos`]),
//! each passing `SW.AffectsHouse`/`SW.AffectsTarget`, restarts its SonarTimer
//! (TechnoExt+0x44) with the longer of its time left and the delay, and an
//! object not uncloaked starts uncloaking silently (vt+0x45C with 1). A ranged
//! pulse then raises a type-13 radar event while `SW.CreateRadarEvent` holds.
//! Always activates. The SonarTimer keeps CloakDisallowed refusing cloak
//! (`sim::world::techno_ai_cloak`).
//!
//! Ledger: no RNG draws; timer writes of each SonarTimer and each started
//! uncloak; no detach calls.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;

/// SW_SonarPulse::Activate `0x100753A0` for `owner`'s Super at `cell`.
pub(super) fn launch(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) {
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return;
    };
    let launch = metadata.launch();
    let targeting = metadata.targeting();
    let range = launch.range_or_radius(10);
    let technos: Vec<u64> = if range.0 < 0.0 {
        let entities = &substrate.entities;
        (0..entities.techno_registry_len())
            .filter_map(|index| entities.techno_registry_at(index))
            .collect()
    } else {
        super::protect::area_technos(
            &substrate.occupancy,
            &substrate.entities,
            terrain_objects,
            terrain,
            range,
            cell,
        )
    };
    let frame = binary_frame as i32;
    for id in technos {
        let Some((entity, status)) = substrate.entities.get_with_status(id) else {
            continue;
        };
        let relation = ares_house_relation(interner, alliances, owner, entity.owner());
        if !targeting.affects_house().intersects(relation)
            || !super::protect::techno_affected(
                terrain,
                entity,
                status.on_bridge(),
                targeting.affects_target(),
            )
        {
            continue;
        }
        let object = interner.object_type(entity.type_ref(), rules);
        let speed = object.map_or(0, |object| object.cloaking_speed);
        let stages = object.map_or(rules.general.cloaking_stages, |object| {
            object.cloaking_stages(rules.general.cloaking_stages)
        });
        if let Some(entity) = substrate.entities.get_mut(id) {
            let left = entity.seldom.ares.sonar_timer.remaining(frame);
            entity
                .seldom
                .ares
                .sonar_timer
                .start(frame, left.max(launch.sonar_delay()));
        }
        substrate.update_cloak(id, |cloak| {
            if cloak.state() != 0 {
                cloak.start_uncloaking(frame, speed, stages, true);
            }
        });
    }
    if range.0 >= 0.0 && launch.radar_event() {
        sounds.emit(SimSoundEvent::RadarEvent {
            radar: crate::sim::radar::RadarEventRequest::new(
                crate::sim::radar::RadarEventType::ImpactSilent,
                cell.0,
                cell.1,
            ),
        });
    }
}
