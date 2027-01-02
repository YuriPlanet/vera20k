//! Phobos `FireSuperWeaponExt` (`src/Ext/SWType/FireSuperWeapon.cpp`), run at
//! the common `SuperClass::Launch` tail for every superweapon while
//! `RuleSet::phobos()` is on.
//!
//! Ledger: LimboDelivery random rolls, SW.Next rolls and SW.Link rolls draw
//! ScenarioClass::Random (`scenario_rng.random_double`) in that order. The
//! virtual-building list, suspended EMPulse map and per-house timers live in
//! `HouseState`; effect bodies that only mutate the world go through the
//! existing owners (combat receiver, conversion, superweapon launch).

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::{SuperWeaponKind, SuperWeaponType};
use crate::sim::combat::{RAD_NO_ATTACKER, world_receiver::apply_area_damage};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::targeting;
use crate::sim::world::{
    FrameEffects, InPlaceDetonation, ObjectSubstrate, SimSoundEvent, Simulation,
};

const MAX_RECURSIVE_LAUNCH_DEPTH: u32 = 16;

/// Phobos `SWTypeExt::FireSuperWeaponExt`: applies every configured effect of
/// the firing type in source order. Called once per accepted superweapon
/// launch after its stock/Ares payload. `launch_depth` is explicit so nested
/// `SW.Next` launches cannot recurse without bound from cyclic external data.
#[allow(clippy::too_many_arguments)]
pub(super) fn fire_super_weapon_ext(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    route: super::fire::LaunchRoute,
    launch_depth: u32,
) {
    if !rules.phobos() || launch_depth >= MAX_RECURSIVE_LAUNCH_DEPTH {
        return;
    }
    let Some(metadata) = rules.phobos_super_weapon_metadata(&sw.id) else {
        return;
    };

    if !metadata.limbo_delivery.types.is_empty() {
        apply_limbo_delivery(
            &sim.interner,
            &mut sim.houses,
            &mut sim.scenario_rng,
            rules,
            owner,
            &metadata.limbo_delivery,
        );
    }
    if !metadata.limbo_kill.ids.is_empty() {
        apply_limbo_kill(
            &sim.interner,
            &sim.house_alliances,
            &mut sim.houses,
            rules,
            owner,
            &metadata.limbo_kill,
        );
    }
    if metadata.detonate.weapon.is_some() || metadata.detonate.warhead.is_some() {
        apply_detonation(
            sim,
            rules,
            owner,
            sw,
            &metadata.detonate,
            cell,
            overlay_registry,
            frame_effects,
        );
    }
    if !metadata.next.next.is_empty() {
        apply_sw_next(
            sim,
            rules,
            owner,
            &metadata.next,
            cell,
            overlay_registry,
            frame_effects,
            launch_depth,
        );
    }
    if !metadata.convert.is_empty() {
        apply_type_conversion(sim, rules, owner, &metadata.convert, frame_effects);
    }
    if !metadata.link.link.is_empty() {
        apply_linked_sw(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &mut sim.houses,
            &mut sim.scenario_rng,
            &mut sim.sound_events,
            &mut sim.super_weapons,
            rules,
            owner,
            sw_type_id,
            &metadata,
        );
    }
    if sw.kind == SuperWeaponKind::EMPulse {
        handle_empulse_launch(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            &mut sim.super_weapons,
            rules,
            owner,
            sw,
            cell,
        );
    }
    emit_activated_presentation(
        &mut sim.sound_events,
        owner,
        sw_type_id,
        &metadata.activated,
    );
    if let Some(house) = sim.houses.get_mut(&owner) {
        house.record_phobos_shot(sw_type_id);
    }
    // `FireSuperWeaponExt` raises House Tag events 77 then 75 for every
    // accepted launch when the owner has tags. The Ares route already raises
    // them in `dispatch_launch` after `Activate`; the stock route gets the
    // same Phobos tail here (dispatch_launch drains the follow-ups).
    if route == super::fire::LaunchRoute::Engine {
        super::raise_ares_activation_events(
            &mut sim.substrate.call_follow_ups,
            owner,
            sw_type_id,
            cell,
        );
    }
}

fn apply_limbo_delivery(
    interner: &StringInterner,
    houses: &mut Houses,
    scenario_rng: &mut SimRng,
    rules: &RuleSet,
    owner: InternedId,
    delivery: &crate::rules::phobos_superweapon::PhobosLimboDeliveryRules,
) {
    let item_count = delivery.types.len();
    let indices = if delivery.rolls.is_random() {
        delivery
            .rolls
            .rolled_indices(item_count, || scenario_rng.random_double())
    } else {
        (0..item_count).collect()
    };
    let mut limbo_id = -1i32;
    for result in indices {
        let Some(reference) = delivery.types.get(result) else {
            continue;
        };
        if delivery.rolls.is_random() {
            if let Some(&id) = delivery.ids.get(result) {
                limbo_id = id;
            }
        } else if let Some(&id) = delivery.ids.get(result) {
            limbo_id = id;
        }
        limbo_create(interner, houses, rules, owner, reference, limbo_id);
    }
}

fn limbo_create(
    interner: &StringInterner,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    reference: &crate::rules::superweapon_type::TechnoTypeReference,
    limbo_id: i32,
) {
    let Some(object) = rules.object_in_category(ObjectCategory::Building, &reference.id) else {
        return;
    };
    let Some(type_id) = interner.get(&object.id) else {
        return;
    };
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if object.build_limit > 0 {
        let mut owned = house
            .tracking()
            .owned_count(crate::map::entities::EntityCategory::Structure, type_id)
            .saturating_add(house.phobos_limbo_building_count(type_id));
        if let Some(deploy) = object.undeploys_into.as_deref()
            && let Some(deploy_id) = interner.get(deploy)
        {
            owned = owned.saturating_add(
                house
                    .tracking()
                    .owned_count(crate::map::entities::EntityCategory::Unit, deploy_id),
            );
        }
        if owned >= object.build_limit {
            return;
        }
    }
    let insignificant = object.insignificant;
    let dont_score = object.dont_score;
    if let Some(house) = houses.get_mut(&owner) {
        house.push_phobos_limbo_building(type_id, limbo_id, object, rules.phobos());
        if !insignificant && !dont_score {
            house.add_limbo_delivered_tracking(
                crate::map::entities::EntityCategory::Structure,
                type_id,
            );
        }
    }
    houses.request_house_tech_tree_recheck(owner);
}

fn apply_limbo_kill(
    interner: &StringInterner,
    house_alliances: &HouseAlliances,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    kill: &crate::rules::phobos_superweapon::PhobosLimboKillRules,
) {
    let targets: Vec<InternedId> = houses
        .order()
        .iter()
        .copied()
        .filter(|&target| {
            // `CanTargetHouse(LimboKill.AffectsHouse, owner, target)`: the
            // firing house is only included when the mask carries OWNER.
            targeting::ares_house_relation(interner, house_alliances, owner, target)
                .intersects(kill.affects_house)
        })
        .collect();
    for target in targets {
        let removed = houses
            .get_mut(&target)
            .map(|house| house.remove_phobos_limbo_buildings(&kill.ids, &kill.counts))
            .unwrap_or_default();
        let had_removed = !removed.is_empty();
        for building in removed {
            let name = interner.try_resolve(building.type_id);
            let object =
                name.and_then(|name| rules.object_in_category(ObjectCategory::Building, name));
            let tracked = object.is_some_and(|object| !object.insignificant && !object.dont_score);
            if tracked && let Some(house) = houses.get_mut(&target) {
                house.remove_limbo_delivered_tracking(
                    crate::map::entities::EntityCategory::Structure,
                    building.type_id,
                );
            }
        }
        if had_removed {
            houses.request_house_tech_tree_recheck(target);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_detonation(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    detonate_meta: &crate::rules::phobos_superweapon::PhobosDetonateRules,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let range = rules
        .super_weapon_metadata(&sw.id)
        .map_or((-1.0, -1.0), |metadata| metadata.targeting().range());
    let mut firer: Option<u64> = None;
    let buildings = sim
        .houses
        .get(&owner)
        .map(|house| house.base_projection().buildings().to_vec())
        .unwrap_or_default();
    for id in buildings {
        let Some(site) = targeting::launch_site(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.power_states,
            &sim.super_weapons,
            rules,
            owner,
            sw,
            id,
        ) else {
            continue;
        };
        if site.admits((i32::from(cell.0), i32::from(cell.1)), range) {
            firer = Some(id);
            break;
        }
    }
    let (impact_cell, impact) = {
        let terrain = sim.map.resolved_terrain.as_ref();
        let Some(terrain) = terrain else {
            return;
        };
        if detonate_meta.at_firer {
            match firer {
                Some(id) => {
                    let Some((entity, status)) = sim.substrate.entities.get_with_status(id) else {
                        return;
                    };
                    let coord = crate::sim::movement::ground_pose::object_get_coords(
                        entity,
                        status.on_bridge(),
                        Some(terrain),
                    );
                    let Some((rx, ry)) = u16::try_from(coord.x >> 8)
                        .ok()
                        .zip(u16::try_from(coord.y >> 8).ok())
                    else {
                        return;
                    };
                    if terrain.cell(rx, ry).is_none() {
                        return;
                    }
                    ((rx, ry), ProjectileCoord::new(coord.x, coord.y, coord.z))
                }
                None => {
                    // Phobos `ApplyDetonation`: no eligible firer leaves
                    // `coords = CoordStruct::Empty`, then still detonates if
                    // the map admits that coordinate.
                    if terrain.cell(0, 0).is_none() {
                        return;
                    }
                    let [x, y, z] = super::deck_coords(Some(terrain), (0, 0));
                    ((0, 0), ProjectileCoord::new(x, y, z))
                }
            }
        } else {
            if terrain.cell(cell.0, cell.1).is_none() {
                return;
            }
            let [x, y, z] = super::deck_coords(Some(terrain), cell);
            (cell, ProjectileCoord::new(x, y, z))
        }
    };
    let impact_cell_i16 = (impact_cell.0 as i16, impact_cell.1 as i16);
    // Phobos resolves `Detonate.Weapon` while reading the rules; an unknown
    // name leaves `Detonate_Weapon` null and falls through to
    // `Detonate.Warhead` (`SWTypeExt::ApplyDetonation`, FireSuperWeapon.cpp:267).
    if let Some(weapon) = detonate_meta
        .weapon
        .as_deref()
        .and_then(|weapon_name| rules.weapon(weapon_name))
    {
        let Some(warhead) = weapon.warhead.as_deref().and_then(|id| rules.warhead(id)) else {
            return;
        };
        let _ = sim.detonate_weapon_at_cell(
            rules,
            overlay_registry,
            InPlaceDetonation {
                weapon: Some(weapon),
                warhead: Some(warhead),
                cell: impact_cell_i16,
                source: firer,
                firing_house: Some(owner),
                damage: detonate_meta.damage,
                impact: Some(impact),
                ..Default::default()
            },
            frame_effects,
        );
        return;
    }
    let Some(warhead) = detonate_meta
        .warhead
        .as_ref()
        .and_then(|value| value.as_deref())
        .and_then(|name| rules.warhead(name))
    else {
        return;
    };
    let damage = detonate_meta.damage.unwrap_or(0);
    if detonate_meta.warhead_full {
        let _ = sim.detonate_weapon_at_cell(
            rules,
            overlay_registry,
            InPlaceDetonation {
                warhead: Some(warhead),
                cell: impact_cell_i16,
                source: firer,
                firing_house: Some(owner),
                damage: Some(damage),
                impact: Some(impact),
                ..Default::default()
            },
            frame_effects,
        );
    } else {
        let warhead_ref = sim.interner.intern(&warhead.id);
        let _ = apply_area_damage(
            sim,
            rules,
            overlay_registry,
            impact,
            damage,
            warhead,
            true,
            (firer.unwrap_or(RAD_NO_ATTACKER), Some(owner), warhead_ref),
            frame_effects,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_warhead_launch_sw(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    warhead: &crate::rules::warhead_type::WarheadType,
    cell: (u16, u16),
    anchor_id: u64,
    impact: ProjectileCoord,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    for &raw_index in &warhead.launch_sw {
        let Ok(index) = usize::try_from(raw_index) else {
            continue;
        };
        let Some(name) = rules.super_weapon_order.get(index) else {
            continue;
        };
        let Some(sw_id) = sim.interner.get(name) else {
            continue;
        };
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        let Some(instance_exists) = sim
            .super_weapons
            .get(&owner)
            .and_then(|weapons| weapons.get(&sw_id))
            .map(|instance| {
                (!warhead.launch_sw_real_launch
                    || (instance.is_active() && instance.is_ready() && !instance.is_suspended()))
            })
        else {
            continue;
        };
        if !instance_exists || !super::money::can_transact(&sim.houses, owner, sw.money_amount) {
            continue;
        }
        if !warhead.launch_sw_ignore_inhibitors || !warhead.launch_sw_ignore_designators {
            let admitted = targeting::phobos_influence_admits(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.power_states,
                &sim.super_weapons,
                rules,
                owner,
                sw,
                cell,
                warhead.launch_sw_ignore_inhibitors,
                warhead.launch_sw_ignore_designators,
            );
            if !admitted {
                continue;
            }
        }
        if warhead.launch_sw_display_money && sw.money_amount != 0 {
            if sim.substrate.entities.get(anchor_id).is_some() {
                let text = crate::sim::bounty::BountyText {
                    entity_id: anchor_id,
                    amount: sw.money_amount,
                    coord: impact,
                    z_offset: 0,
                    display_to: Some(warhead.launch_sw_display_money_houses),
                    display_owner: Some(owner),
                    pixel_offset: warhead.launch_sw_display_money_offset,
                };
                frame_effects.emit_bounty_text(
                    crate::sim::world::client_world(
                        &sim.session,
                        &sim.interner,
                        &sim.houses,
                        &sim.house_alliances,
                        &sim.fog,
                        sim.map.resolved_terrain.as_ref(),
                        &sim.substrate.entities,
                        &sim.sound_events,
                        &sim.super_weapons,
                    ),
                    rules,
                    text,
                );
            }
        }
        let frame = sim.session.binary_frame();
        let saved_timer = if warhead.launch_sw_real_launch {
            None
        } else {
            sim.super_weapons
                .get(&owner)
                .and_then(|weapons| weapons.get(&sw_id))
                .map(|instance| instance.charge_timer())
        };
        let Some(instance) = sim.super_weapons.instance_mut(&owner, &sw_id) else {
            continue;
        };
        instance.set_charged_for_phobos_launch(sw, frame);
        super::fire::dispatch_launch(
            sim,
            rules,
            owner,
            sw_id,
            sw,
            cell,
            overlay_registry,
            frame_effects,
            Some((sw_id, sw)),
            true,
            0,
        );
        if let Some(instance) = sim.super_weapons.instance_mut(&owner, &sw_id) {
            instance.reset(sw, frame);
            if let Some(timer) = saved_timer {
                instance.store_charge_timer(timer);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_sw_next(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    next: &crate::rules::phobos_superweapon::PhobosSuperWeaponNext,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    launch_depth: u32,
) {
    let indices = next
        .rolls
        .rolled_indices(next.next.len(), || sim.scenario_rng.random_double());
    for index in indices {
        let Some(name) = next.next.get(index) else {
            continue;
        };
        let Some(next_id) = sim.interner.get(name) else {
            continue;
        };
        let Some(next_sw) = rules.super_weapon(name) else {
            continue;
        };
        let state_ok = if next.real_launch {
            super::money::can_transact(&sim.houses, owner, next_sw.money_amount)
                && sim
                    .super_weapons
                    .get(&owner)
                    .and_then(|weapons| weapons.get(&next_id))
                    .is_some_and(|instance| {
                        instance.is_active() && instance.is_ready() && !instance.is_suspended()
                    })
        } else {
            sim.super_weapons
                .get(&owner)
                .and_then(|weapons| weapons.get(&next_id))
                .is_some()
        };
        if !state_ok {
            continue;
        }
        if !next.ignore_inhibitors || !next.ignore_designators {
            let admitted = targeting::phobos_influence_admits(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.power_states,
                &sim.super_weapons,
                rules,
                owner,
                next_sw,
                cell,
                next.ignore_inhibitors,
                next.ignore_designators,
            );
            if !admitted {
                continue;
            }
        }
        let frame = sim.session.binary_frame();
        let saved_timer = if next.real_launch {
            None
        } else {
            // `FireSuperWeaponExt::ApplySWNext` saves only the recharge
            // timer's StartTime/TimeLeft; Reset clears readiness and every
            // other launch side effect stays.
            sim.super_weapons
                .get(&owner)
                .and_then(|weapons| weapons.get(&next_id))
                .map(|instance| instance.charge_timer())
        };
        let Some(instance) = sim.super_weapons.instance_mut(&owner, &next_id) else {
            continue;
        };
        if next.real_launch {
            instance.set_charged(next_sw, frame);
        } else {
            instance.set_charged_for_phobos_launch(next_sw, frame);
        }
        // Phobos calls the native/Ares `Launch` entry directly; route it
        // through the shared dispatcher so Ares' post-Activate money
        // settlement and launch presentation stay attached to the chain.
        super::fire::dispatch_launch(
            sim,
            rules,
            owner,
            next_id,
            next_sw,
            cell,
            overlay_registry,
            frame_effects,
            Some((next_id, next_sw)),
            true,
            launch_depth.saturating_add(1),
        );
        if let Some(instance) = sim.super_weapons.instance_mut(&owner, &next_id) {
            instance.reset(next_sw, frame);
            if let Some(timer) = saved_timer {
                instance.store_charge_timer(timer);
            }
        }
    }
}

fn apply_type_conversion(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    rules_list: &[crate::rules::phobos_superweapon::PhobosConvertRule],
    frame_effects: &mut FrameEffects<'_>,
) {
    let ids: Vec<u64> = sim
        .substrate
        .entities
        .iter_sorted()
        .filter(|(_, entity)| {
            matches!(
                entity.category(),
                crate::map::entities::EntityCategory::Infantry
                    | crate::map::entities::EntityCategory::Unit
                    | crate::map::entities::EntityCategory::Aircraft
            )
        })
        .map(|(id, _)| id)
        .collect();
    // `TypeConvertGroup::ConvertSW` walks the groups in order outside the
    // object loop, so an object converted by an earlier `From -> To` group
    // can be converted again by a later group that matches its new type.
    // A group with no `From` instead runs `Convert(foot, all_groups)` for
    // every foot class, which picks the first matching group for each.
    for rule in rules_list {
        let Some(to) = rule.to.as_ref() else {
            continue;
        };
        if !rule.from.is_empty() {
            for &id in &ids {
                let Some(entity) = sim.substrate.entities.get(id) else {
                    continue;
                };
                let entity_owner = entity.owner();
                let relation = targeting::ares_house_relation(
                    &sim.interner,
                    &sim.house_alliances,
                    owner,
                    entity_owner,
                );
                if !relation.intersects(rule.affects_house) {
                    continue;
                }
                let entity_type = sim
                    .interner
                    .object_type(entity.type_ref(), rules)
                    .map(|object| (object.category, object.id.clone()));
                let Some((entity_category, entity_id)) = entity_type else {
                    continue;
                };
                if rule
                    .from
                    .iter()
                    .any(|from| from.category == entity_category && from.id == entity_id)
                {
                    let _ = sim.convert_techno_type(id, to, rules, frame_effects);
                }
            }
        } else {
            for &id in &ids {
                let target = {
                    let Some(entity) = sim.substrate.entities.get(id) else {
                        continue;
                    };
                    let entity_owner = entity.owner();
                    let relation = targeting::ares_house_relation(
                        &sim.interner,
                        &sim.house_alliances,
                        owner,
                        entity_owner,
                    );
                    let entity_type = sim
                        .interner
                        .object_type(entity.type_ref(), rules)
                        .map(|object| (object.category, object.id.clone()));
                    let Some((entity_category, entity_id)) = entity_type else {
                        continue;
                    };
                    rules_list.iter().find_map(|candidate| {
                        let to = candidate.to.as_ref()?;
                        if !relation.intersects(candidate.affects_house) {
                            return None;
                        }
                        if !candidate.from.is_empty()
                            && !candidate.from.iter().any(|from| {
                                from.category == entity_category && from.id == entity_id
                            })
                        {
                            return None;
                        }
                        Some(to)
                    })
                };
                if let Some(to) = target {
                    let _ = sim.convert_techno_type(id, to, rules, frame_effects);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_linked_sw(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    scenario_rng: &mut SimRng,
    sound_events: &mut crate::sim::world::FrameChannel<SimSoundEvent>,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    metadata: &crate::rules::phobos_superweapon::PhobosSuperWeaponMetadata,
) {
    let link = &metadata.link;
    // `FW::ApplyLinkedSW`: defeated houses and the current observer do not
    // draw rolls or send the acquired notification.
    if houses.get(&owner).is_none_or(|house| house.is_defeated())
        || session.is_observer_house(owner)
    {
        return;
    }
    let indices = link
        .rolls
        .rolled_indices(link.link.len(), || scenario_rng.random_double());
    let mut any_active = false;
    let frame = session.binary_frame();
    for index in indices {
        let Some(name) = link.link.get(index) else {
            continue;
        };
        let Some(linked_id) = interner.get(name) else {
            continue;
        };
        let Some(linked_sw) = rules.super_weapon(name) else {
            continue;
        };
        let present = super_weapons
            .get(&owner)
            .and_then(|weapons| weapons.get(&linked_id))
            .is_some_and(|instance| instance.is_active());
        let granted = link.grant
            && !present
            && super::grant_super(
                interner,
                session,
                substrate,
                houses,
                super_weapons,
                rules,
                owner,
                linked_id,
                true,
                false,
            );
        let is_present = present || granted;
        if !is_present {
            continue;
        }
        let initial_ready = rules
            .phobos_super_weapon_metadata(&linked_sw.id)
            .is_some_and(|metadata| metadata.initial_ready)
            || rules
                .super_weapon_metadata(&linked_sw.id)
                .is_some_and(|metadata| metadata.charge().initial_ready);
        let Some(instance) = super_weapons.instance_mut(&owner, &linked_id) else {
            continue;
        };
        if link.reset {
            instance.reset(linked_sw, frame);
            instance.is_active = true;
            any_active = true;
        } else if link.ready || (granted && initial_ready) {
            instance.is_active = true;
            instance.set_charged(linked_sw, frame);
            any_active = true;
        } else if granted {
            instance.reset(linked_sw, frame);
            instance.is_active = true;
            any_active = true;
        }
        // An already-present target with no Grant/Reset/Ready action leaves
        // `isActive` false upstream, so it must not raise LinkedSWAcquired.
    }
    if any_active {
        sound_events.emit(
            crate::sim::world::SimSoundEvent::PhobosSuperWeaponLinkedAcquired {
                owner,
                sw_type: sw_type_id,
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_empulse_launch(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) {
    let Some(metadata) = rules.phobos_super_weapon_metadata(&sw.id) else {
        return;
    };
    if !metadata.empulse_suspend_others {
        return;
    }
    let (target_self, ignore_range, max_count, firing_cannons) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| {
            let emp = metadata.launch().emp_pulse();
            (
                emp.target_self,
                // `SW_EMPulse::Begin_Launch` makes `Linked` an EMPulse that
                // ignores its targeting range, same as `TargetSelf`.
                emp.linked || emp.target_self,
                emp.max_count,
                emp.cannons.clone(),
            )
        })
        .unwrap_or((false, false, -1, Vec::new()));
    if target_self {
        return;
    }
    // VERA's Ares EMPulse launch walk fires no cannon at `MaxCount=0`; a
    // suspension recorded without a firing cannon would never be released.
    if max_count == 0 {
        return;
    }
    let Some(firing_index) = rules.super_weapon_index(&sw.id) else {
        return;
    };
    let firing_index = firing_index as i32;
    let target = (i32::from(cell.0), i32::from(cell.1));
    let range = rules
        .super_weapon_metadata(&sw.id)
        .map_or((-1.0, -1.0), |metadata| metadata.targeting().range());
    let buildings = houses
        .get(&owner)
        .map(|house| house.base_projection().buildings().to_vec())
        .unwrap_or_default();
    let mut eligible = 0i32;
    for id in buildings {
        let Some(site) = targeting::launch_site(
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
        ) else {
            continue;
        };
        let admitted = if ignore_range {
            site.eligible
        } else {
            site.admits(target, range)
        };
        if admitted {
            eligible += 1;
            if max_count >= 0 && eligible >= max_count {
                break;
            }
        }
    }
    if eligible == 0 {
        return;
    }
    let mut suspended = Vec::new();
    let names: Vec<String> = rules.super_weapon_order.clone();
    for (index, other_name) in names.iter().enumerate() {
        let Some(other) = rules.super_weapon(other_name) else {
            continue;
        };
        if other.kind != SuperWeaponKind::EMPulse || other.id == sw.id {
            continue;
        }
        let other_cannons = rules
            .super_weapon_metadata(other_name)
            .map(|metadata| metadata.launch().emp_pulse().cannons.clone())
            .unwrap_or_default();
        let related = (firing_cannons.is_empty() && other_cannons.is_empty())
            || firing_cannons.iter().any(|cannon| {
                other_cannons
                    .iter()
                    .any(|other| other.eq_ignore_ascii_case(cannon))
            });
        if !related {
            continue;
        }
        let Some(other_id) = interner.get(other_name) else {
            continue;
        };
        if let Some(instance) = super_weapons.instance_mut(&owner, &other_id) {
            instance.is_suspended = true;
            suspended.push(index as i32);
        }
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.add_phobos_suspended_empulse(firing_index, suspended);
    }
}

/// `BuildingClass_Mission_Missile_EMPulseSelectWeapon` (Phobos hook
/// `0x44CEEC`): after the firing superweapon's EMP cannon selects its weapon,
/// release every superweapon that this EMPulse type suspended.
pub(crate) fn restore_emp_suspended(
    houses: &mut Houses,
    super_weapons: &mut SuperWeapons,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    firing_index: i32,
) {
    if !rules.phobos() || firing_index < 0 {
        return;
    }
    let Some(name) = rules.super_weapon_order.get(firing_index as usize) else {
        return;
    };
    let Some(metadata) = rules.phobos_super_weapon_metadata(name) else {
        return;
    };
    if !metadata.empulse_suspend_others {
        return;
    }
    let suspended = houses
        .get_mut(&owner)
        .map(|house| house.take_phobos_suspended_empulse(firing_index))
        .unwrap_or_default();
    for index in suspended {
        let Some(type_name) = rules.super_weapon_order.get(index as usize) else {
            continue;
        };
        let Some(type_id) = interner.get(type_name) else {
            continue;
        };
        if let Some(instance) = super_weapons.instance_mut(&owner, &type_id) {
            instance.is_suspended = false;
        }
    }
}

/// Phobos EMP cannon configured weapon slot (`EMPulse.WeaponIndex`, default
/// 0). A negative value is returned unchanged for `SelectWeapon(target)`.
pub(crate) fn emp_weapon_index(rules: &RuleSet, firing_index: i32) -> i32 {
    if !rules.phobos() || firing_index < 0 {
        return 0;
    }
    rules
        .super_weapon_order
        .get(firing_index as usize)
        .and_then(|name| rules.phobos_super_weapon_metadata(name))
        .map_or(0, |metadata| metadata.empulse_weapon_index)
}

fn emit_activated_presentation(
    sound_events: &mut crate::sim::world::FrameChannel<SimSoundEvent>,
    owner: InternedId,
    sw_type: InternedId,
    activated: &crate::rules::phobos_superweapon::PhobosActivatedPresentation,
) {
    if activated.message_owner.is_empty()
        && activated.message_allies.is_empty()
        && activated.message_enemies.is_empty()
        && activated.eva_owner.is_none()
        && activated.eva_allies.is_none()
        && activated.eva_enemies.is_none()
    {
        return;
    }
    sound_events.emit(SimSoundEvent::PhobosSuperWeaponActivated { owner, sw_type });
}
