//! Ares 3.0 `Type=EMPulse` (`src/Misc/SWTypes/EMPulse.cpp`): the owner's
//! EMP cannons fire at the target cell, or each detonates its weapon on
//! itself.
//!
//! Installed Ares: Activate `0x100711C0`, GetLaunchSiteRange `0x10071380`
//! and IsLaunchSite `0x10071490` (`targeting::launch_sites`), Initialize
//! `0x10071440` and LoadFromINI `0x10071510` (the Rules owners). A fired
//! cannon runs gamemd's Mission_Missile EMP arm
//! (`world::techno_ai::building_missile`), with Ares hooks 44CCE7 and 44CE46.
//!
//! Ledger: no RNG draws here (the cannon's report sound draws Main later);
//! the House's EMPTarget (`+0x5780`) and each cannon's FiringSWType
//! (`+0x5F8`) and TechnoExt SuperWeapon/SuperTarget are written; Commence
//! (`0x005B3570`) restarts the cannon's mission clock through the mission
//! owner. No detach calls.
//!
//! RESIDUALS:
//! - Activate walks `Owner->Buildings` live; a `TargetSelf` detonation that
//!   removes a building there shifts the vector under the walk, so native
//!   skips the building after it. VERA walks the list as it stood and skips
//!   only buildings no longer eligible. Trigger: a self-detonating cannon
//!   that kills another of the House's buildings; rare.

use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::houses::Houses;
use crate::sim::hunter_seeker::AttachedSuper;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::emp_cannon_detonate_self;

/// Cursor for `SW_EMPulse::Activate` (`0x100711C0`) over `owner`'s buildings
/// ([`begin_launch`], [`step_launch`]).
#[must_use = "drive with step_launch + apply_call_follow_ups"]
pub(super) struct EmpPulseLaunch {
    owner: InternedId,
    sw_type_id: InternedId,
    count: usize,
    ignore_range: bool,
    target_self: bool,
    target: (i32, i32),
    super_target: Option<(u16, u16)>,
    firing_type: i32,
    overlays_present: bool,
    buildings: Vec<u64>,
    next_index: usize,
    fired: usize,
}

/// SW_EMPulse::Activate (`0x100711C0`) opening for `owner`'s Super of `sw` at
/// `cell`: aims cannons and snapshots `Owner->Buildings` for [`step_launch`].
pub(super) fn begin_launch(
    houses: &mut Houses,
    map: &WorldMap,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    overlays_present: bool,
) -> Option<EmpPulseLaunch> {
    let emp = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch().emp_pulse())?;
    if let Some(house) = houses.get_mut(&owner) {
        house.aim_emp_cannons(cell);
    }
    let count = usize::try_from(emp.max_count).unwrap_or(usize::MAX);
    let ignore_range = emp.linked || emp.target_self;
    let target = (i32::from(cell.0), i32::from(cell.1));
    let super_target = map
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .map(|_| cell);
    let firing_type = rules
        .super_weapon_index(&sw.id)
        .map_or(-1, |index| index as i32);
    // A copy, as the launch began: a cannon that fires at itself detonates
    // through the whole simulation, which can destroy listed buildings.
    let buildings = houses
        .get(&owner)
        .map(|house| house.base_projection().buildings().to_vec())
        .unwrap_or_default();
    Some(EmpPulseLaunch {
        owner,
        sw_type_id,
        count,
        ignore_range,
        target_self: emp.target_self,
        target,
        super_target,
        firing_type,
        overlays_present,
        buildings,
        next_index: 0,
        fired: 0,
    })
}

/// Advance `walk` through the remaining buildings, pausing (`true`) after each
/// `EMPulse.TargetSelf` blast so the caller drains follow-ups before checking
/// the next building. Returns `false` once done.
pub(super) fn step_launch(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    walk: &mut EmpPulseLaunch,
    rules: &RuleSet,
    sw: &SuperWeaponType,
) -> bool {
    while walk.fired < walk.count {
        let Some(&id) = walk.buildings.get(walk.next_index) else {
            return false;
        };
        walk.next_index += 1;
        // The walk asks each building as it reaches it.
        let Some(site) = super::targeting::launch_site(
            &substrate.entities,
            interner,
            session,
            houses,
            map.resolved_terrain.as_ref(),
            power_states,
            super_weapons,
            rules,
            walk.owner,
            sw,
            id,
        ) else {
            continue;
        };
        let eligible = if walk.ignore_range {
            site.eligible
        } else {
            site.admits(walk.target, (-1.0, -1.0))
        };
        if !eligible {
            continue;
        }
        walk.fired += 1;
        if walk.target_self {
            // Each blast lands before the walk asks the next building.
            emp_cannon_detonate_self(
                &substrate.entities,
                &mut substrate.call_follow_ups,
                interner,
                map,
                id,
                rules,
                walk.overlays_present,
            );
            return true;
        }
        if let Some((building, rare_links)) =
            substrate.entities.get_mut_with_rare_links(id)
        {
            // One hand-out for both writes, as the old `get_mut` did:
            // the rare-links row through `DerefMut` (the weapon is
            // `Some`, so storage is needed) and the firing leaf.
            rare_links.ares_super_weapon = Some(AttachedSuper {
                owner: walk.owner,
                sw_type: walk.sw_type_id,
            });
            rare_links.ares_super_target = walk.super_target;
            building
                .mission_leaf
                .set_building_firing_super_weapon(walk.firing_type);
        }
        crate::sim::world::queue_and_commence(
            substrate,
            interner,
            houses,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            MissionType::Missile,
            rules,
        );
    }
    false
}
