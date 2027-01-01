//! World observations for the ra2-mono target-preflight port. No mutable
//! gameplay state is duplicated here: occupancy, power, alliances and fog
//! stay with their existing VERA owners.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_targeting::HouseMask;
use crate::rules::superweapon_targeting::TargetReject;
use crate::rules::superweapon_targeting::{
    LaunchSite, TargetContent, TargetMask, TargetPreflightInput, evaluate_target,
};
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::world::Simulation;
use crate::sim::world::building_operational_state;

/// One read-only TargetingData observation (Ares1006D1E0). The owning
/// command/AI attempt drops it; entity positions, power and alliances remain
/// authoritative. AI prepares it once, rather than rescanning for every cell.
pub(super) struct TargetingData {
    sites: Vec<LaunchSite>,
    needs_designator: bool,
    designators: Vec<RangedSite>,
    inhibitors: Vec<RangedSite>,
}

impl TargetingData {
    fn check_influences(&self, cell: (u16, u16)) -> Result<(), TargetReject> {
        // NewSWType::CanFireAt1006CE5F..1006CF31: after the type and
        // launch-site checks, require a designator and exclude inhibitors.
        if self.needs_designator && !self.designators.iter().any(|site| site.contains(cell)) {
            return Err(TargetReject::NoEligibleDesignator);
        }
        if self.inhibitors.iter().any(|site| site.contains(cell)) {
            return Err(TargetReject::InhibitorInRange);
        }
        Ok(())
    }
}

struct RangedSite {
    center: (i16, i16),
    range_squared: i32,
}

impl RangedSite {
    fn contains(&self, cell: (u16, u16)) -> bool {
        //1006CE80..1006CF16 squares the signed-word differences in x87;
        // their sum is an exact integer below2^34. i64 preserves it without
        // FP. The separately IMUL'd range-square1006D440 wraps as an i32.
        let dx = i64::from(cell.0 as i16) - i64::from(self.center.0);
        let dy = i64::from(cell.1 as i16) - i64::from(self.center.1);
        dx * dx + dy * dy <= i64::from(self.range_squared)
    }
}

pub(super) fn prepare(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
) -> TargetingData {
    let mut data = TargetingData {
        sites: if rules.super_weapon_target_policy(&sw.id).is_some() {
            launch_sites(
                entities,
                interner,
                session,
                houses,
                terrain,
                power_states,
                super_weapons,
                rules,
                owner,
                sw,
            )
            .into_iter()
            .map(|(_, site)| site)
            .collect()
        } else {
            Vec::new()
        },
        needs_designator: false,
        designators: Vec::new(),
        inhibitors: Vec::new(),
    };
    let has_policy = rules.super_weapon_target_policy(&sw.id).is_some();
    if !has_policy && !rules.phobos() {
        return data;
    }
    // Ares + Phobos share the two lists, but each extension reads its own
    // keys. When Phobos plays its metadata is the authoritative projection
    // of `SW.Designators`/`SW.Inhibitors`; Ares metadata covers a type whose
    // Ares block was read without Phobos.
    let influence = if rules.phobos() {
        rules
            .phobos_super_weapon_metadata(&sw.id)
            .map(|metadata| &metadata.influence)
            .or_else(|| {
                rules
                    .super_weapon_metadata(&sw.id)
                    .map(|metadata| metadata.influence())
            })
    } else {
        rules
            .super_weapon_metadata(&sw.id)
            .map(|metadata| metadata.influence())
    };
    let Some(influence) = influence else {
        return data;
    };
    data.needs_designator = influence.any_designator || !influence.designators.is_empty();
    if !data.needs_designator && !influence.any_inhibitor && influence.inhibitors.is_empty() {
        return data;
    }
    // Predicates1006D880/1006D900: exact owner for designation, hostile
    // owner for inhibition, alive/nonzero HP/nonlimbo/not deactivated for
    // both, plus Building IsPowerOnline4555D0 for inhibitors only.
    // Query XY is pure; coalescing the two scans draws no RNG and writes no
    // timer, detach, fog or cell state.
    for (_, entity, core) in entities.iter_with_core() {
        let status = core.status();
        if !status.is_object_alive()
            || core.health().current() == 0
            || status.in_limbo()
            || status.is_offline()
        {
            continue;
        }
        let Some(ty) = interner.object_type(entity.type_ref(), rules) else {
            continue;
        };
        let matches = |types: &[crate::rules::superweapon_type::TechnoTypeReference]| {
            types
                .iter()
                .any(|reference| reference.category == ty.category && reference.id == ty.id)
        };
        let designator = entity.owner() == owner
            && (influence.any_designator || matches(&influence.designators));
        let inhibitor = entity.owner() != owner
            && !alliances.is_allied(interner, owner, entity.owner())
            && (influence.any_inhibitor || matches(&influence.inhibitors))
            && (!entity.category().is_structure()
                || building_operational_state(
                    entities,
                    interner,
                    power_states,
                    session.binary_frame(),
                    entity.stable_id(),
                    rules,
                ) == Some(true));
        if !designator && !inhibitor {
            continue;
        }
        let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
        let center = ((x / 256) as i16, (y / 256) as i16);
        if designator {
            let range = ty.designator_range().unwrap_or(ty.sight);
            if range > 0 {
                data.designators.push(RangedSite {
                    center,
                    range_squared: range.wrapping_mul(range),
                });
            }
        }
        if inhibitor {
            let range = ty.inhibitor_range().unwrap_or(ty.sight);
            if range > 0 {
                data.inhibitors.push(RangedSite {
                    center,
                    range_squared: range.wrapping_mul(range),
                });
            }
        }
    }
    data
}

/// Phobos `HasInhibitor`/`HasDesignator` pair (`SWHelpers.cpp`) used by
/// `SW.Next`: the two lists are tested independently and the caller's ignore
/// switches skip each. No policy or launch-site requirement is added.
#[allow(clippy::too_many_arguments)]
pub(super) fn phobos_influence_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    ignore_inhibitors: bool,
    ignore_designators: bool,
) -> bool {
    let data = prepare(
        entities,
        interner,
        session,
        alliances,
        houses,
        terrain,
        power_states,
        super_weapons,
        rules,
        owner,
        sw,
    );
    if data.needs_designator && !ignore_designators {
        if !data.designators.iter().any(|site| site.contains(cell)) {
            return false;
        }
    }
    if !ignore_inhibitors && data.inhibitors.iter().any(|site| site.contains(cell)) {
        return false;
    }
    true
}

/// Shared optional-SW target/placement bound, using the terrain owner.
pub(super) fn on_map(
    playfield_bounds: Option<PlayfieldBounds>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> bool {
    resolved_terrain
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .is_some()
        && crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
            (i32::from(cell.0), i32::from(cell.1)),
            playfield_bounds,
            resolved_terrain,
            None,
        )
}

impl Simulation {
    /// Shared extension target gate, suitable for cursor preview and the final
    /// command transaction. Stock types retain their existing dispatch gates.
    /// A preview uses an isolated native-cell query, so even a projected fog
    /// lookup outside the grid cannot mutate the authoritative Dummy cell.
    pub fn super_weapon_target_check(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        sw_type: InternedId,
        cell: (u16, u16),
        automatic: bool,
    ) -> Result<(), TargetReject> {
        super_weapon_target_check(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.power_states,
            &self.super_weapons,
            rules,
            owner,
            sw_type,
            cell,
            automatic,
        )
    }
}

/// Shared extension target gate, suitable for cursor preview and the final
/// command transaction. Stock types retain their existing dispatch gates.
/// A preview uses an isolated native-cell query, so even a projected fog
/// lookup outside the grid cannot mutate the authoritative Dummy cell.
pub fn super_weapon_target_check(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    cell: (u16, u16),
    automatic: bool,
) -> Result<(), TargetReject> {
    let sw = rules
        .super_weapon(interner.resolve(sw_type))
        .ok_or(TargetReject::InstanceNotFound)?;
    check(
        occupancy,
        entities,
        interner,
        session,
        fog,
        alliances,
        houses,
        terrain,
        power_states,
        super_weapons,
        rules,
        owner,
        sw,
        cell,
        automatic,
    )
}

pub(super) fn check(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    automatic: bool,
) -> Result<(), TargetReject> {
    if !rules.ares_form() {
        if !rules.phobos() {
            return if sw.kind.is_extension() {
                Err(TargetReject::InvalidPayload)
            } else {
                Ok(())
            };
        }
        if sw.kind.is_extension() {
            return Err(TargetReject::InvalidPayload);
        }
        // Stock types keep their retail dispatch gates, but Phobos's own
        // designator/inhibitor lists still restrict where they may aim.
        let data = prepare(
            entities,
            interner,
            session,
            alliances,
            houses,
            terrain,
            power_states,
            super_weapons,
            rules,
            owner,
            sw,
        );
        return data.check_influences(cell);
    }
    // A new type without an action launches without a target: the
    // sidebar sends SPECIAL_PLACE at (0,0) (6AAF10) and Activate never asks
    // CanFireAt (HunterSeeker10072850, Battery1006EBD0, a whole-map
    // SonarPulse100753A0). Selected automatic cells still follow their
    // shared CanFireAt path.
    if !automatic && sw.action.is_none() {
        return Ok(());
    }
    let data = prepare(
        entities,
        interner,
        session,
        alliances,
        houses,
        terrain,
        power_states,
        super_weapons,
        rules,
        owner,
        sw,
    );
    check_with_data(
        occupancy, entities, interner, fog, alliances, terrain, rules, owner, sw, cell, automatic,
        &data,
    )
}

/// AI prepares the launcher observation once per SW, not once per candidate.
/// This is a borrowed query input, never a persistent cache or new authority.
pub(super) fn check_with_data(
    occupancy_grid: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    fog: &FogState,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    automatic: bool,
    data: &TargetingData,
) -> Result<(), TargetReject> {
    let Some(policy) = rules.super_weapon_target_policy(&sw.id) else {
        return if rules.phobos() {
            data.check_influences(cell)
        } else {
            Ok(())
        };
    };
    if sw.generic_warhead.is_some()
        && !super::generic_warhead::can_launch(resolved_terrain, rules, sw, cell)
    {
        return Err(
            if resolved_terrain.is_some_and(|terrain| terrain.cell(cell.0, cell.1).is_some()) {
                TargetReject::InvalidPayload
            } else {
                TargetReject::TargetOutOfBounds
            },
        );
    }
    let requirements = if automatic {
        policy.automatic()
    } else {
        policy.manual()
    };
    let terrain = resolved_terrain.ok_or(TargetReject::TargetOutOfBounds)?;
    let target = terrain
        .cell(cell.0, cell.1)
        .ok_or(TargetReject::TargetOutOfBounds)?;
    let layer =
        if target.bridge_facts.raw_flags & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
    let contents: Vec<_> = occupancy_grid
        .get(cell.0, cell.1)
        .into_iter()
        .flat_map(|occupancy| occupancy.iter_layer(layer))
        .filter_map(|occupant| entities.get_with_status(occupant.entity_id))
        .filter(|&(_, status)| status.is_object_alive() && !status.in_limbo())
        .map(|(entity, _)| TargetContent {
            kind: match entity.category() {
                EntityCategory::Infantry => TargetMask::INFANTRY,
                EntityCategory::Structure => TargetMask::BUILDING,
                EntityCategory::Unit | EntityCategory::Aircraft => TargetMask::UNIT,
            },
            relation: ares_house_relation(interner, alliances, owner, entity.owner()),
        })
        .collect();
    // Ares tests `SW.FireIntoShroud=` only in the player's cursor,
    // `SWTypeExt::ExtData::WhatAction` (Ares.dll `0x10033EB0`), on the
    // client's own map; the AI's `CanFireAt` path has no shroud test.
    let shrouded = (!automatic && !policy.fire_into_shroud()).then(|| {
        crate::sim::vision::cell_is_shrouded(fog, &NativeCellQuery::isolated(terrain), owner, cell)
    });
    evaluate_target(&TargetPreflightInput {
        target_cell: Some((i32::from(cell.0), i32::from(cell.1))),
        requires_target_cell: true,
        requirements: &requirements,
        contents: &contents,
        target_in_bounds: true,
        terrain_is_water: Some(
            target.land_type == crate::rules::terrain_rules::LandType::Water.as_index(),
        ),
        fire_into_shroud: policy.fire_into_shroud(),
        shrouded,
        range: launch_site_range(rules, sw),
        requires_launch_site: false,
        launch_sites: &data.sites,
    })?;
    data.check_influences(cell)
}

/// ra2-mono ResolveSuperweaponLaunchSites adaptation: VERA's retained House
/// building order and operational-state owner replace OOP/ECS bridge lookups.
/// The House's buildings that are launch sites of the type ([`launch_site`]).
pub(super) fn launch_sites(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
) -> Vec<(u64, LaunchSite)> {
    houses
        .get(&owner)
        .into_iter()
        .flat_map(|house| house.base_projection().buildings())
        .filter_map(|&id| {
            launch_site(
                entities,
                interner,
                session,
                houses,
                terrain,
                power_states,
                super_weapons,
                rules,
                owner,
                sw,
                id,
            )
            .map(|site| (id, site))
        })
        .collect()
}

/// Building `id` as a launch site of the type, `None` when it is not one
/// (IsLaunchSite 1006D9D0: it provides the type). SW_EMPulse's (10071490)
/// takes the `EMPulse.Cannons` types whatever they provide, else the
/// providing `EMPulseCannon=` ones, and gives each its own range
/// ([`emp_pulse_site_range`]).
pub(super) fn launch_site(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    id: u64,
) -> Option<LaunchSite> {
    let emp_pulse = (sw.kind == crate::rules::superweapon_type::SuperWeaponKind::EMPulse)
        .then(|| rules.super_weapon_metadata(&sw.id))
        .flatten();
    let (entity, status) = entities.get_with_status(id)?;
    let provides = || {
        super::building_has_super_weapon(
            entities,
            interner,
            session,
            houses,
            super_weapons,
            rules,
            entity,
            &sw.id,
        )
    };
    let site = match emp_pulse {
        Some(metadata) => {
            let cannons = &metadata.launch().emp_pulse().cannons;
            let object = interner.object_type(entity.type_ref(), rules)?;
            if cannons.is_empty() {
                object.emp_pulse_cannon && provides()
            } else {
                cannons.iter().any(|id| id.eq_ignore_ascii_case(&object.id))
            }
        }
        None => provides(),
    };
    if !site {
        return None;
    }
    let coord =
        crate::sim::movement::ground_pose::object_get_coords(entity, status.on_bridge(), terrain);
    let range =
        emp_pulse.map(|metadata| emp_pulse_site_range(entities, interner, rules, metadata, entity));
    Some(LaunchSite {
        center: (coord.x / 256, coord.y / 256),
        eligible: entity.owner() == owner
            && status.is_object_alive()
            && !status.in_limbo()
            && building_operational_state(
                entities,
                interner,
                power_states,
                session.binary_frame(),
                id,
                rules,
            ) == Some(true),
        range_minimum_override: range.map(|range| range.0),
        range_maximum_override: range.map(|range| range.1),
    })
}

/// GetLaunchSiteRange without a building: NewSWType's (1006D180) is
/// `SW.RangeMinimum`/`.RangeMaximum`; SW_EMPulse's (10071380) is (-1, -1)
/// under `EMPulse.TargetSelf`, else (0, 0), so its sites are always asked.
pub(super) fn launch_site_range(rules: &RuleSet, sw: &SuperWeaponType) -> (f64, f64) {
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return (-1.0, -1.0);
    };
    if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::EMPulse {
        if metadata.launch().emp_pulse().target_self {
            (-1.0, -1.0)
        } else {
            (0.0, 0.0)
        }
    } else {
        metadata.targeting().range()
    }
}

/// SW_EMPulse::GetLaunchSiteRange (10071380) for a building: (-1, -1) under
/// `EMPulse.TargetSelf`; with a weapon 0 (GetWeapon vt+0x3F8), a negative
/// `SW.RangeMaximum` takes its `Range=` and a negative `SW.RangeMinimum` its
/// `MinimumRange=` in whole cells (`>> 8` unsigned, `0x100713D9`/`0x100713FB`);
/// without one, NewSWType's type range.
fn emp_pulse_site_range(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    metadata: &crate::rules::superweapon_type::AresSuperWeaponMetadata,
    building: &crate::sim::game_entity::GameEntity,
) -> (f64, f64) {
    if metadata.launch().emp_pulse().target_self {
        return (-1.0, -1.0);
    }
    let (minimum, maximum) = metadata.targeting().range();
    let weapon = interner
        .object_type(building.type_ref(), rules)
        .and_then(|object| {
            crate::sim::combat::combat_weapon::get_weapon(
                building, object, 0, entities, rules, interner,
            )
        });
    let Some(weapon) = weapon else {
        return (minimum, maximum);
    };
    let cells = |leptons: i32| f64::from((leptons as u32) >> 8);
    (
        if minimum < 0.0 {
            cells(weapon.minimum_range_leptons)
        } else {
            minimum
        },
        if maximum < 0.0 {
            cells(weapon.range_leptons)
        } else {
            maximum
        },
    )
}

/// Ares's house relation (10021440): the same house is the owner, then
/// the owner's directed IsAlliedWith(other) makes an ally; any other
/// house, including an absent one, is an enemy.
pub fn ares_house_relation(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    owner: InternedId,
    other: InternedId,
) -> HouseMask {
    if owner == other {
        HouseMask::OWNER
    } else if alliances.is_allied(interner, owner, other) {
        HouseMask::ALLIES
    } else {
        HouseMask::ENEMIES
    }
}
