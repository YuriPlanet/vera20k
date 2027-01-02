//! The per-frame AttachEffect update on the simulation: discard conditions,
//! the AI walk with expiry and animations, firing and damage records, owner
//! change and limbo handling.

use crate::rules::attach_effect::{AttachEffectType, DiscardOn, ExpireWeaponCondition};
use crate::rules::phobos_shields::AffectedHouse;
use crate::sim::world::Simulation;

use super::{
    AttachAnimState, AttachEffectInstance, AttachEffectWeaponShot, affects_house,
    attach_country_effects, attach_effect_duration_factors, attach_initial_effects,
    effect_admits_type, range_with_modifiers, scale_i32,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::destroy_anim_with_context;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::attach_effect::combat::attach_effect_weapon_detonation;
use crate::sim::bomb::BombList;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::combat::phobos_multiweapon::{
    WeaponSelectionWorld, select_weapon_against_with_world,
};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;

pub(crate) use vera20k_sim_world::sim::attach_effect::update_state::DiscardFacts;

/// One attach-effect instance's reads for this frame's update, kept at the
/// instance's own index.
#[derive(Clone, Copy, Default)]
struct InstanceFrame {
    /// Initialized before this frame's `AI()` tick.
    initialized_before: bool,
    /// `IsActiveIgnorePowered()` after the tick.
    active: bool,
    /// `IsActiveIgnorePowered() && ShouldBeDiscardedNow()` after the tick.
    discarded: bool,
    anim_state: AttachAnimState,
    can_show: bool,
    /// The one instance of a cumulative type that shows its animation.
    designated: bool,
}

/// Where an effect's animation lives: attached to `owner` at its world point,
/// drawn under `house`, and paused or running with the effect's state.
struct AttachEffectAnimTarget {
    owner: u64,
    house: crate::sim::intern::InternedId,
    world: crate::sim::anim_class::AnimWorldCoord,
    paused: bool,
    temporal: bool,
    /// `CumulativeAnimations.RestartOnChange`; true rebuilds the animation,
    /// false changes its type in place and keeps the progress percentage.
    restart_on_change: bool,
}

/// The owners one AttachEffect animation pass uses. The pass creates and
/// changes AnimClasses, so it needs the animation constructor's owners
/// together, not the whole simulation.
pub(crate) struct AttachEffectAnimOwners<'a> {
    pub(crate) object_placement_scope_depth: u32,
    pub(crate) substrate: &'a mut ObjectSubstrate,
    pub(crate) interner: &'a mut StringInterner,
    pub(crate) building_upgrade_art_names: &'a BuildingUpgradeArtNames,
    pub(crate) terrain_objects: &'a mut TerrainObjectStore,
    pub(crate) ore_growth_config: &'a OreGrowthConfig,
    pub(crate) ore_growth_state: &'a mut OreGrowthState,
    pub(crate) houses: &'a Houses,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) rng: &'a mut SimRng,
    pub(crate) native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    pub(crate) fog: &'a mut FogState,
    pub(crate) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(crate) sounds: &'a mut FrameChannel<SimSoundEvent>,
    pub(crate) projectiles: &'a mut ProjectileStore,
    pub(crate) waves: &'a mut WaveStore,
    pub(crate) expiry_listeners: &'a mut ExpiryListeners,
    pub(crate) resolved_terrain: &'a mut Option<ResolvedTerrainGrid>,
    pub(crate) shared_cell_dummy: &'a SharedCellDummy,
    pub(crate) overlay_grid: &'a mut Option<OverlayGrid>,
    pub(crate) smudge_grid_slot: &'a mut Option<SmudgeGrid>,
    pub(crate) dirty_cells: &'a mut DirtyCells,
    pub(crate) power_states: &'a PowerStates,
    pub(crate) alpha_shapes: &'a mut AlphaShapes,
}

/// Phobos `TechnoExt::UpdateAttachEffects`
/// (`src/Ext/Techno/Body.Update.cpp:895..975`, reached from the
/// `TechnoClass_AI_0x6F9E50` early update): every effect runs one `AI()`
/// phase, expired effects are removed, and each surviving effect
/// reconciles its `AnimClass` with `CanShowAnim`.
///
/// RESIDUALS: native `IsImmobilized` is approximated by the chrono-warp and
/// transport-interior gates VERA models; `CloakCheck` and the tunnel
/// animation state are not ported.
/// `ShouldBeDiscardedNow`'s target facts for one entity, read once per
/// frame before the AI walk. `needs_range` skips the weapon selection
/// when no effect on the object reads inrange/outofrange.
fn phobos_discard_facts(
    entities: &EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    needs_range: bool,
) -> DiscardFacts {
    let blocks_landing = entities.flight_attitude(id).blocks_landing();
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return DiscardFacts::default();
    };
    use crate::map::entities::EntityCategory;
    let category = entity.category();
    let is_foot = matches!(
        category,
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    );
    let is_building = category.is_structure();
    let frame = session.binary_frame();
    let (is_moving, is_really_moving) = if is_foot {
        let body_facing = hot.body_facing();
        (
            crate::sim::movement::motion_query::is_moving(entity, blocks_landing).unwrap_or(false),
            crate::sim::movement::motion_query::is_really_moving_now(
                entity,
                body_facing,
                crate::sim::movement::SpeedRules::new(rules, interner, houses),
                frame,
            ),
        )
    } else {
        (false, false)
    };
    // `InfantryClass::SequenceAnim` follows the current Doing; VERA maps
    // the stored action id through the shared sequence table.
    let sequence = (category.is_infantry())
        .then(|| {
            entity
                .mission_leaf
                .as_infantry()
                .and_then(|leaf| crate::rules::infantry_sequence::action_kind(leaf.doing()))
        })
        .flatten();
    let target = if needs_range {
        entities.attack_target_of(id).and_then(|target| {
            let target_coords = match target {
                crate::sim::combat::TargetKind::Entity(id) => {
                    let target = entities.get(id)?;
                    let coord =
                        crate::sim::movement::ground_pose::position_world_coord(&target.position);
                    [coord.x, coord.y, coord.z]
                }
                crate::sim::combat::TargetKind::Cell(rx, ry) => {
                    let floor_z = resolved_terrain
                        .and_then(|terrain| terrain.cell(rx, ry))
                        .map_or(0, |cell| {
                            i32::from(cell.level as i8)
                                .wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
                        });
                    let centre = crate::sim::cell_kernel::cell_center(
                        crate::sim::cell_kernel::CellCoordinate {
                            x: i32::from(rx),
                            y: i32::from(ry),
                        },
                        floor_z,
                    );
                    [centre.x, centre.y, centre.z]
                }
            };
            let source = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let distance = crate::util::native_x87::distance_3d_leptons(
                [source.x, source.y, source.z],
                target_coords,
            );
            let object = interner.object_type(entity.type_ref(), rules)?;
            let world = WeaponSelectionWorld {
                houses,
                bombs,
                occupancy: Some(occupancy),
            };
            let (_, selected) = select_weapon_against_with_world(
                rules,
                entity,
                object,
                &crate::sim::combat::combat_weapon::attacker_facts_with_gattling_stage(
                    entity, hot.mission(), object,
                    entities.gattling(id).stage(),
                ),
                Some(&target),
                entities,
                terrain_objects,
                overlays,
                session.binary_frame(),
                interner,
                resolved_terrain,
                Some(alliances),
                Some(&world),
            )?;
            let range = selected.map_or(-1, |selected| {
                range_with_modifiers(
                    entity,
                    &selected.weapon.id,
                    selected.weapon.range_leptons,
                    rules,
                    Some(entities),
                    interner,
                )
            });
            Some((distance, range))
        })
    } else {
        None
    };
    let land_type = resolved_terrain.and_then(|terrain| {
        terrain
            .cell(entity.position.rx(), entity.position.ry())
            .and_then(|cell| crate::rules::terrain_rules::LandType::from_index(cell.land_type))
    });
    let mission = hot.mission().current().known();
    let harvesting = is_foot
        && (miners.get(id).is_some_and(|miner| miner.is_harvesting())
            || hot.animation().is_some_and(|animation| {
                animation.sequence() == crate::rules::animation_sequence::SequenceKind::Shovel
            }));
    let mission_harvest_on_tiberium = mission
        == Some(crate::rules::mission_data::MissionType::Harvest)
        && land_type == Some(crate::rules::terrain_rules::LandType::Tiberium);
    let selling = is_building && mission == Some(crate::rules::mission_data::MissionType::Selling);
    let strength = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| object.strength);
    let health = hot.health().current();
    DiscardFacts {
        is_foot,
        is_building,
        is_moving,
        is_really_moving,
        harvesting,
        mission_harvest_on_tiberium,
        selling,
        undeploying: selling && entity.archive_target().is_some(),
        // `TechnoClass+0x1D0 DrainingMe`, the Floating Disc victim side
        // owned by [`crate::sim::credit_income::Drain`].
        draining: entity.drain.draining_me().is_some(),
        ammo: entity.ammo().map_or(0, |ammo| ammo.current()),
        health,
        strength,
        land_type,
        mission,
        sequence,
        target,
        // `HouseClass::IsControlledByHuman @ 0x0050B730`, the predicate
        // the mission list reads.
        owner_human: houses
            .get(&entity.owner())
            .is_some_and(|house| house.is_controlled_by_human(session.rule_policy())),
    }
}

/// Phobos `TechnoClass_FireAt_BeforeTruelyFire` (`0x6FDDC0`, 6 bytes
/// replaced): every admitted shot counts towards `DiscardOn.Firing.Count`,
/// including spawner, drain and suicide weapons that launch no bullet.
pub(crate) fn record_phobos_attach_firing(
    entities: &mut EntityStore,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if !rules.phobos() {
        return;
    }
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.phobos_attach_effects().is_empty() {
        return;
    }
    let effects = rules.attach_effect_types().types();
    let mut list = entities
        .get_mut(id)
        .expect("the gated firer still exists")
        .take_phobos_attach_effects();
    for instance in list.instances_mut() {
        let Some(effect) = effects.get(instance.type_index()) else {
            continue;
        };
        if !effect.discard_on.contains(DiscardOn::FIRING) {
            continue;
        }
        instance.count_firing(effect.discard_firing_count);
    }
    entities
        .get_mut(id)
        .expect("the gated firer still exists")
        .set_phobos_attach_effects(list);
}

/// Phobos' ReceiveDamage wrapper: a hit whose source house passes
/// `DiscardOn.ReceivedDamage.AffectsHouse` counts towards the type's
/// `DiscardOn.ReceivedDamage.Count`.
pub(crate) fn record_phobos_attach_damage(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    id: u64,
    source_house: Option<crate::sim::intern::InternedId>,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if !rules.phobos() {
        return;
    }
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.phobos_attach_effects().is_empty() {
        return;
    }
    let owner = entity.owner();
    let effects = rules.attach_effect_types().types();
    let mut list = entities
        .get_mut(id)
        .expect("the gated target still exists")
        .take_phobos_attach_effects();
    for instance in list.instances_mut() {
        let Some(effect) = effects.get(instance.type_index()) else {
            continue;
        };
        if !effect.discard_on.contains(DiscardOn::RECEIVED_DAMAGE) {
            continue;
        }
        // `CanTargetHouse(flags, pThis->Owner, pSourceHouse)`: the target's
        // owner is the "owner" argument and the source house the target.
        let gated = match source_house {
            Some(source) => affects_house(
                effect.discard_received_damage_affects_house,
                Some(owner),
                source,
                houses,
                alliances,
                interner,
            ),
            None => effect
                .discard_received_damage_affects_house
                .contains(AffectedHouse::ENEMIES),
        };
        if !gated {
            continue;
        }
        instance.count_received_damage(effect.discard_received_damage_count);
    }
    entities
        .get_mut(id)
        .expect("the gated target still exists")
        .set_phobos_attach_effects(list);
}

/// Phobos' House owner-change hook: every effect with
/// `DiscardOn=ownerchange` is flagged when the human/computer direction
/// and the two per-type switches admit it, except a revert driven by a
/// transport exit (`Passengers.SyncOwner_RevertOnExit` sets the latch that
/// the exit's owner change consumes here).
pub(crate) fn phobos_attach_effects_on_owner_change(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    id: u64,
    old_owner: crate::sim::intern::InternedId,
    new_owner: crate::sim::intern::InternedId,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if !rules.phobos() {
        return;
    }
    let country_name = houses
        .get(&new_owner)
        .and_then(|house| house.country())
        .map(|country| interner.resolve(country).to_owned());
    let attach_country = country_name.as_deref().is_some_and(|country| {
        rules
            .country_attach_effect_attach_on_owner_change(country)
            .unwrap_or(rules.attach_effect_globals().attach_on_owner_change)
    });
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.phobos_attach_effects().is_empty() && !attach_country {
        return;
    }
    let category = entity.category();
    let type_ref = entity.type_ref();
    let invulnerability = entities.invulnerability(id);
    let old_human = houses
        .get(&old_owner)
        .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));
    let new_human = houses
        .get(&new_owner)
        .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));
    let human_and_computer = old_human != new_human;
    let has_transporter = entity.passenger_role().transporter().is_some();
    let ignore_revert = entity.seldom.phobos_revert_on_exit_latch.is_held();
    let effects = rules.attach_effect_types().types();
    let object = interner.object_type(type_ref, rules);
    let existing_factors: Vec<_> = entity
        .phobos_attach_effects()
        .instances()
        .iter()
        .map(|instance| {
            attach_effect_duration_factors(
                &*entities,
                interner,
                houses,
                id,
                instance.source().and_then(|held| held.invoker),
                rules,
            )
        })
        .collect();
    let incoming_factors =
        attach_effect_duration_factors(&*entities, interner, houses, id, None, rules);
    let mut list = entities
        .get_mut(id)
        .expect("the gated entity still exists")
        .take_phobos_attach_effects();
    for instance in list.instances_mut() {
        let Some(effect) = effects.get(instance.type_index()) else {
            continue;
        };
        if !effect.discard_on.contains(DiscardOn::OWNER_CHANGE) {
            continue;
        }
        let human_to_computer = effect.discard_owner_change_human_to_computer;
        let computer_to_human = effect.discard_owner_change_computer_to_human;
        // A boarded passenger keeps its effects on capture. An exit
        // revert asks each effect whether to keep it. Either exemption
        // also cancels a discard still pending from an earlier event.
        let keep = if ignore_revert {
            effect.discard_owner_change_ignore_revert_on_exit
        } else {
            has_transporter
        };
        let matches_direction = if old_human {
            human_to_computer
        } else {
            computer_to_human
        };
        if keep {
            instance.clear_discarded();
        } else if (human_to_computer && computer_to_human)
            || (human_and_computer && matches_direction)
        {
            instance.mark_discarded();
        }
    }
    if attach_country
        && let Some(country) = country_name.as_deref()
        && let Some(object) = object
    {
        attach_country_effects(
            &mut list,
            category.into(),
            invulnerability.as_ref(),
            object,
            rules,
            session.binary_frame(),
            country,
            &existing_factors,
            incoming_factors,
        );
    }
    let entity = entities.get_mut(id).expect("the gated entity still exists");
    entity.set_phobos_attach_effects(list);
    entity.recalculate_phobos_stat_multipliers(effects);
}

impl Simulation {
    /// Rebuild the skipped AttachEffect stat cache from each restored
    /// instance list before the first update can read a multiplier.
    pub(crate) fn rebuild_phobos_stat_multipliers(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        if !rules.phobos() {
            return;
        }
        let ids: Vec<u64> = self
            .substrate
            .entities
            .iter_sorted()
            .map(|(id, _)| id)
            .collect();
        let effects = rules.attach_effect_types().types();
        for id in ids {
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                entity.recalculate_phobos_stat_multipliers(effects);
            }
        }
    }

    /// Phobos `TechnoExt::UpdateSelfOwnedAttachEffects`
    /// (`Ext/Techno/Body.Update.cpp:1027`), for object `id` just converted
    /// from `source` into `destination`.
    ///
    /// An effect leaves when it does not admit the new type, or when it may
    /// not carry across (`AllowTransfer.Convert`, then `AllowTransfer`, then
    /// yes for one attached from outside and no for the old type's own) and
    /// the new type does not attach it too. Its expire weapon then fires,
    /// after the new type's own list is attached and the stats rebuilt. A
    /// removed effect never re-creates itself here.
    pub(crate) fn convert_phobos_attach_effects(
        &mut self,
        id: u64,
        source: &crate::rules::object_type::ObjectType,
        destination: &crate::rules::object_type::ObjectType,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        if !rules.phobos() {
            return;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if entity.phobos_attach_effects().is_empty()
            && destination.attach_effect_attach_types().is_empty()
        {
            return;
        }
        let category = entity.category();
        let owner_house = entity.owner();
        let invulnerability = self.substrate.entities.invulnerability(id);
        let catalog = rules.attach_effect_types();
        let effects = catalog.types();
        let attaches = |object: &crate::rules::object_type::ObjectType, type_index: usize| {
            object
                .attach_effect_attach_types()
                .iter()
                .any(|name| catalog.index_of(name) == Some(type_index))
        };
        let country_effects = self
            .houses
            .get(&owner_house)
            .and_then(|house| house.country())
            .map_or(&[][..], |country| {
                rules.country_attach_effect_types(self.interner.resolve(country))
            });
        let mut list = self
            .substrate
            .entities
            .get_mut(id)
            .expect("the gated entity still exists")
            .take_phobos_attach_effects();
        let mut expire_shots = Vec::new();
        let mut anims = Vec::new();
        let mut index = 0;
        while index < list.len() {
            let instance = &list.instances()[index];
            let type_index = instance.type_index();
            let Some(effect) = effects.get(type_index) else {
                index += 1;
                continue;
            };
            // A country's effect also has no source, but Phobos attaches it
            // as not self-owned. The type's list attaches first, so an effect
            // on both lists is the type's.
            let self_owned = instance.is_self_owned()
                && (attaches(source, type_index)
                    || !country_effects
                        .iter()
                        .any(|name| catalog.index_of(name) == Some(type_index)));
            let stays = effect_admits_type(category.into(), destination, effect)
                && (effect.allows_transfer(self_owned, true) || attaches(destination, type_index));
            if stays {
                index += 1;
                continue;
            }
            expire_shots.extend(instance.expire_weapon_shot(
                effect,
                ExpireWeaponCondition::EXPIRE,
                id,
                owner_house,
                list.active_count(type_index),
                false,
                &self.substrate.entities,
            ));
            anims.extend(list.remove(index).take_anim());
        }
        let entity = self
            .substrate
            .entities
            .get_mut(id)
            .expect("the gated entity still exists");
        entity.set_phobos_attach_effects(list);
        entity.recalculate_phobos_stat_multipliers(effects);
        let factors_of = |invoker: Option<u64>| {
            attach_effect_duration_factors(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                id,
                invoker,
                rules,
            )
        };
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let existing_factors: Vec<_> = entity
            .phobos_attach_effects()
            .instances()
            .iter()
            .map(|instance| factors_of(instance.source().and_then(|held| held.invoker)))
            .collect();
        let incoming = factors_of(None);
        let frame = self.session.binary_frame();
        let entity = self
            .substrate
            .entities
            .get_mut(id)
            .expect("the entity was just read");
        let mut list = entity.take_phobos_attach_effects();
        let listed = attach_initial_effects(
            &mut list,
            category.into(),
            invulnerability.as_ref(),
            destination,
            rules,
            frame,
            None,
            &existing_factors,
            incoming,
        );
        // `RefreshDuration` restarts the animation of an effect the new type
        // attaches again.
        for index in listed.refreshed {
            let instance = list.instance_mut(index).expect("a refreshed instance");
            if effects
                .get(instance.type_index())
                .is_some_and(|effect| effect.animation_reset_on_reapply)
            {
                anims.extend(instance.take_anim());
            }
        }
        // The added effects work at once: the expire weapons below meet them,
        // and an object in a transport, which gets no `AI()`, has them too.
        let mut rof_multiplier = 1.0;
        let added = list.len() - listed.attached;
        for instance in list.instances_mut().skip(added) {
            if instance.initialize_undelayed()
                && let Some(effect) = effects.get(instance.type_index())
                && effect.rof_multiplier > 0.0
                && effect.rof_multiplier_apply_on_current_timer
            {
                rof_multiplier *= effect.rof_multiplier;
            }
        }
        entity.set_phobos_attach_effects(list);
        entity.recalculate_phobos_stat_multipliers(effects);
        if rof_multiplier != 1.0
            && let Some(rearm_timer) = self.substrate.entities.rearm_timer_mut(id)
        {
            let remaining = rearm_timer.remaining(frame as i32);
            if remaining > 0 {
                rearm_timer.start(frame as i32, scale_i32(remaining, rof_multiplier));
            }
        }
        for anim in anims {
            destroy_anim_with_context(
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
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                anim,
                rules,
            );
        }

        if !expire_shots.is_empty() {
            let detonations: Vec<_> = expire_shots
                .iter()
                .filter_map(|shot| {
                    attach_effect_weapon_detonation(
                        &self.substrate.entities,
                        &mut self.interner,
                        self.map.resolved_terrain.as_ref(),
                        shot,
                        id,
                        rules,
                    )
                })
                .collect();
            self.commit_projectile_detonations(
                rules,
                Some(rules.overlay_registry()),
                &detonations,
                frame_effects,
            );
        }
    }

    /// Phobos `TechnoClass_Limbo_Wrapper` (`Ext/Techno/Hooks.cpp:400..472`,
    /// call/vtable replacements): every effect with `DiscardOn=Entry` is reset
    /// or removed when the object enters limbo, except on an undeploying
    /// building (`UndeploysInto=` while its mission is Selling at status 2).
    /// A removed effect queues its `Discard` expire weapon; the stat
    /// multipliers are recalculated, then the weapons detonate at the
    /// object's coordinates before the original Limbo body. A reset effect
    /// keeps its `ShouldBeDiscarded` flag, as native does.
    pub(crate) fn limbo_phobos_attach_effects(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        if !rules.phobos() {
            return;
        }
        let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) else {
            return;
        };
        if entity.phobos_attach_effects().is_empty() {
            return;
        }
        if entity.category().is_structure() {
            let undeploying = self
                .interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.undeploys_into.is_some())
                && hot.mission().current().known()
                    == Some(crate::rules::mission_data::MissionType::Selling)
                && hot.mission().handler_state() == 2;
            if undeploying {
                return;
            }
        }
        let owner_house = entity.owner();
        let effects = rules.attach_effect_types().types();
        let mut list = self
            .substrate
            .entities
            .get_mut(id)
            .expect("the gated entity still exists")
            .take_phobos_attach_effects();
        let mut expire_shots = Vec::new();
        let mut index = 0;
        while index < list.len() {
            let type_index = list.instances()[index].type_index();
            let Some(effect) = effects
                .get(type_index)
                .filter(|effect| effect.discard_on.contains(DiscardOn::ENTRY))
            else {
                index += 1;
                continue;
            };
            if let Some(anim) = list.instance_mut(index).expect("in range").take_anim() {
                destroy_anim_with_context(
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
                    &mut self.expiry_listeners,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &self.power_states,
                    &mut self.alpha_shapes,
                    anim,
                    rules,
                );
            }
            if list
                .instance_mut(index)
                .expect("in range")
                .reset_if_recreatable()
            {
                index += 1;
                continue;
            }
            let active_count = list.active_count(type_index);
            if let Some(shot) = list.instances()[index].expire_weapon_shot(
                effect,
                ExpireWeaponCondition::DISCARD,
                id,
                owner_house,
                active_count,
                false,
                &self.substrate.entities,
            ) {
                expire_shots.push(shot);
            }
            list.remove(index);
        }
        let entity = self
            .substrate
            .entities
            .get_mut(id)
            .expect("the gated entity still exists");
        entity.set_phobos_attach_effects(list);
        entity.recalculate_phobos_stat_multipliers(effects);
        if !expire_shots.is_empty() {
            let detonations: Vec<_> = expire_shots
                .iter()
                .filter_map(|shot| {
                    attach_effect_weapon_detonation(
                        &self.substrate.entities,
                        &mut self.interner,
                        self.map.resolved_terrain.as_ref(),
                        shot,
                        id,
                        rules,
                    )
                })
                .collect();
            self.commit_projectile_detonations(
                rules,
                overlay_registry,
                &detonations,
                frame_effects,
            );
        }
    }

    /// [`Self::update_phobos_attach_effects_with`] without a caller frame
    /// boundary: fixtures that observe the list directly.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn update_phobos_attach_effects(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        self.update_phobos_attach_effects_with(
            id,
            rules,
            &mut crate::sim::world::FrameEffects::empty(),
            None,
        );
    }

    pub(crate) fn update_phobos_attach_effects_with(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) {
        if !rules.phobos() {
            return;
        }
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return;
        };
        // `InLimbo || IsImmobilized`: an object that cannot act keeps its
        // effects untouched. Chrono warp and transport interior stand in for
        // the native immobilised states VERA models.
        if status.in_limbo()
            || entity.chrono_warp_latch()
            || entity.passenger_role().inside_transport_id().is_some()
            || entity.phobos_attach_effects().is_empty()
        {
            return;
        }
        // `OnlineCheck`: Deactivated, EMP, and a building's power-online latch.
        let owner_active = !status.is_offline()
            && entity.emp_remaining() <= 0
            && (!entity.category().is_structure()
                || entity.building_online());
        let owner_house = entity.owner();
        let under_temporal = entity.temporal().is_warped();
        let mut list = self
            .substrate
            .entities
            .get_mut(id)
            .expect("the gated entity still exists")
            .take_phobos_attach_effects();
        let effects = rules.attach_effect_types().types();
        let globals = *rules.attach_effect_globals();
        let needs_range = list.instances().iter().any(|instance| {
            effects.get(instance.type_index()).is_some_and(|effect| {
                effect.discard_on.contains(DiscardOn::IN_RANGE)
                    || effect.discard_on.contains(DiscardOn::OUT_OF_RANGE)
            })
        });
        let facts = phobos_discard_facts(
            &self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.bombs,
            &self.substrate.occupancy,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            rules,
            needs_range,
        );
        list.online_check_all(effects, owner_active);
        // `PointerGotInvalid` flags an `InvokerDie` effect whose invoker is
        // gone. VERA checks the store each frame instead of the native
        // pointer-expiry broadcast, so a target that ran earlier in the
        // invoker's death frame sees it one frame later.
        for instance in list.instances_mut() {
            let Some(effect) = effects.get(instance.type_index()) else {
                continue;
            };
            if effect.discard_on.contains(DiscardOn::INVOKER_DIE)
                && let Some(invoker) = instance.source().and_then(|source| source.invoker)
                && self.substrate.entities.get(invoker).is_none()
            {
                instance.mark_discarded();
            }
        }
        // One record per instance, at the instance's index; the removal below
        // drops both together so they stay aligned. A list beside the
        // instances, not fields on them: the cumulative pass reads every
        // other instance's `can_show`, after the removal, so the reads cannot
        // be taken one instance at a time; and the instances and their list
        // derive their hash and equality, so a frame's reads held on them
        // would enter the saved and hashed state. Only an object that holds
        // effects builds one.
        let mut records: Vec<InstanceFrame> = list
            .instances()
            .iter()
            .map(|instance| InstanceFrame {
                initialized_before: instance.has_initialized(),
                ..InstanceFrame::default()
            })
            .collect();
        // `AI()` reads `ShouldBeDiscardedNow()` at its delay and expiry
        // branches after initialization, so the tick evaluates it lazily
        // there instead of taking a value cached before the frame.
        let duration_factors: Vec<_> = list
            .instances()
            .iter()
            .map(|instance| {
                attach_effect_duration_factors(
                    &self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    id,
                    instance.source().and_then(|source| source.invoker),
                    rules,
                )
            })
            .collect();
        let refreshed = list.tick_all(effects, &duration_factors, |_, instance, effect| {
            instance.should_be_discarded_now(effect, &facts, &globals)
        });
        for index in refreshed {
            let Some(effect) = effects.get(list.instances()[index].type_index()) else {
                continue;
            };
            if effect.animation_reset_on_reapply
                && let Some(anim) = list.instance_mut(index).expect("in range").take_anim()
            {
                self.destroy_anim_with_context(anim, rules);
            }
        }
        // `IsActiveIgnorePowered() && ShouldBeDiscardedNow()`
        // (`Body.Update.cpp:940`) runs after `AI()`; the per-frame native
        // LastDiscardCheckFrame cache makes this value equal to the tick's.
        for (record, instance) in records.iter_mut().zip(list.instances()) {
            record.active = instance.is_active_ignoring_power(instance.is_self_owned());
            record.discarded = record.active
                && effects.get(instance.type_index()).is_some_and(|effect| {
                    instance.should_be_discarded_now(effect, &facts, &globals)
                });
        }
        // `LastSequenceCheck` advances only when the frame reached the
        // sequence block: an earlier condition returned first.
        for (record, instance) in records.iter().zip(list.instances_mut()) {
            if !record.active || record.discarded {
                continue;
            }
            let Some(effect) = effects.get(instance.type_index()) else {
                continue;
            };
            if !effect.discard_on.contains(DiscardOn::SEQUENCE) {
                continue;
            }
            match facts.sequence {
                Some(current) => {
                    if !effect.discard_sequences.is_empty()
                        && !effect
                            .discard_sequences_immediate
                            .unwrap_or(globals.discard_sequences_immediate)
                    {
                        instance.check_sequence(Some(current));
                    }
                }
                None => instance.check_sequence(None),
            }
        }
        // `AI()`'s initialization block: `ROFMultiplier.ApplyOnCurrentTimer`
        // scales the timer already running when the effect first activates.
        let frame = self.session.binary_frame() as i32;
        for (record, instance) in records.iter().zip(list.instances()) {
            if record.initialized_before || !instance.has_initialized() {
                continue;
            }
            let Some(effect) = effects.get(instance.type_index()) else {
                continue;
            };
            if effect.rof_multiplier <= 0.0 || !effect.rof_multiplier_apply_on_current_timer {
                continue;
            }
            let Some(rearm_timer) = self.substrate.entities.rearm_timer_mut(id) else {
                continue;
            };
            let remaining = rearm_timer.remaining(frame);
            if remaining > 0 {
                rearm_timer.start(frame, scale_i32(remaining, effect.rof_multiplier));
            }
        }
        // `HasExpired || (IsActiveIgnorePowered && ShouldBeDiscardedNow)`:
        // a discardable effect behind a recreation delay is reset instead of
        // erased; the destructor unlinks the animation either way.
        // Reverse order keeps the records aligned with the shifting list.
        let mut expire_shots: Vec<AttachEffectWeaponShot> = Vec::new();
        for index in (0..list.len()).rev() {
            let expired = list.instances()[index].has_expired();
            let discard = records[index].discarded;
            if !(expired || discard) {
                continue;
            }
            // `AddExpireWeaponParams` runs before the reset/erase, and its
            // cumulative check reads the count at this moment.
            let type_index = list.instances()[index].type_index();
            if let Some(effect) = effects.get(type_index) {
                let condition = if expired {
                    ExpireWeaponCondition::EXPIRE
                } else {
                    ExpireWeaponCondition::DISCARD
                };
                let active_count = list.active_count(type_index);
                if let Some(shot) = list.instances()[index].expire_weapon_shot(
                    effect,
                    condition,
                    id,
                    owner_house,
                    active_count,
                    false,
                    &self.substrate.entities,
                ) {
                    expire_shots.push(shot);
                }
            }
            if discard {
                list.instance_mut(index)
                    .expect("in range")
                    .clear_discarded();
                if list
                    .instance_mut(index)
                    .expect("in range")
                    .reset_if_recreatable()
                {
                    if let Some(anim) = list.instance_mut(index).expect("in range").take_anim() {
                        destroy_anim_with_context(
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
                            &mut self.expiry_listeners,
                            &mut self.map.resolved_terrain,
                            &self.map.shared_cell_dummy,
                            &mut self.map.overlay_grid,
                            &mut self.map.smudge_grid,
                            &mut self.dirty_cells,
                            &self.power_states,
                            &mut self.alpha_shapes,
                            anim,
                            rules,
                        );
                    }
                    continue;
                }
            }
            if let Some(anim) = list.instance_mut(index).expect("in range").take_anim() {
                destroy_anim_with_context(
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
                    &mut self.expiry_listeners,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &self.power_states,
                    &mut self.alpha_shapes,
                    anim,
                    rules,
                );
            }
            list.remove(index);
            records.remove(index);
        }
        // The removal walks backwards; the shots keep native's attach order.
        expire_shots.reverse();
        let scope_depth = self.object_placement_scope_depth();
        update_phobos_attach_animations(
            id,
            rules,
            &mut list,
            effects,
            &mut records,
            under_temporal,
            &mut AttachEffectAnimOwners {
                object_placement_scope_depth: scope_depth,
                substrate: &mut self.substrate,
                interner: &mut self.interner,
                building_upgrade_art_names: &self.building_upgrade_art_names,
                terrain_objects: &mut self.terrain_objects,
                ore_growth_config: &self.ore_growth_config,
                ore_growth_state: &mut self.ore_growth_state,
                houses: &self.houses,
                session: &self.session,
                rng: &mut self.scenario_rng,
                native_unique_ids: &mut self.native_unique_ids,
                fog: &mut self.fog,
                lifecycle_test_events: &mut self.lifecycle_test_events,
                sounds: &mut self.sound_events,
                projectiles: &mut self.projectiles,
                waves: &mut self.waves,
                expiry_listeners: &mut self.expiry_listeners,
                resolved_terrain: &mut self.map.resolved_terrain,
                shared_cell_dummy: &self.map.shared_cell_dummy,
                overlay_grid: &mut self.map.overlay_grid,
                smudge_grid_slot: &mut self.map.smudge_grid,
                dirty_cells: &mut self.dirty_cells,
                power_states: &self.power_states,
                alpha_shapes: &mut self.alpha_shapes,
            },
        );
        let entity = self
            .substrate
            .entities
            .get_mut(id)
            .expect("the gated entity still exists");
        entity.set_phobos_attach_effects(list);
        entity.recalculate_phobos_stat_multipliers(effects);
        // `UpdateAttachEffects` fires one weapon per expired/discarded effect
        // at the object's own coordinates, after stats and animations.
        if !expire_shots.is_empty() {
            let detonations: Vec<_> = expire_shots
                .iter()
                .filter_map(|shot| {
                    attach_effect_weapon_detonation(
                        &self.substrate.entities,
                        &mut self.interner,
                        self.map.resolved_terrain.as_ref(),
                        shot,
                        id,
                        rules,
                    )
                })
                .collect();
            self.commit_projectile_detonations(
                rules,
                overlay_registry,
                &detonations,
                frame_effects,
            );
        }
    }
}

/// `UpdateConditionalAnimDrawingLogic` and `AnimCheck`: evaluate every
/// instance against the object and keep exactly one desired animation.
fn update_phobos_attach_animations(
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    list: &mut super::AttachEffectList,
    effects: &[AttachEffectType],
    records: &mut [InstanceFrame],
    under_temporal: bool,
    owners: &mut AttachEffectAnimOwners<'_>,
) {
    let Some(entity) = owners.substrate.entities.get(id) else {
        return;
    };
    let owner_house = entity.owner();
    let position = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let world = crate::sim::anim_class::AnimWorldCoord {
        x: position.x,
        y: position.y,
        z: position.z,
    };
    for (record, instance) in records.iter_mut().zip(list.instances()) {
        let Some(effect) = effects.get(instance.type_index()) else {
            continue;
        };
        record.anim_state = instance.animation_state(effect, under_temporal);
        let hidden = list.has_active_type(&effect.animation_hide_if_attached_with, effects, false);
        record.can_show = instance.animation_phase() && record.anim_state.show && !hidden;
    }
    // One cumulative type shows one animation no matter how many layers it
    // has. `UpdateCumulativeAttachEffects` (`Body.Update.cpp:1086`) leaves it on
    // the instance that holds it and picks another only when none does: the
    // longest duration in list order, where a negative one replaces any
    // earlier pick and a later positive one replaces it again.
    // Residual: the holder is the instance with a live anim, not Phobos's
    // sticky `HasCumulativeAnim`, so a holder that waits in a delay or loses
    // its anim to `ResetOnReapply` can pass it to another layer.
    for index in 0..records.len() {
        let type_index = list.instances()[index].type_index();
        if !records[index].can_show
            || !effects
                .get(type_index)
                .is_some_and(|effect| effect.cumulative && !effect.cumulative_animations.is_empty())
        {
            continue;
        }
        let mut best = None;
        let mut duration = 0;
        for (other_index, other) in list.instances().iter().enumerate() {
            if other.type_index() != type_index || !records[other_index].can_show {
                continue;
            }
            if other.anim().is_some() {
                best = Some(other_index);
                break;
            }
            let current = other.remaining();
            if current < 0 || current > duration {
                best = Some(other_index);
                duration = current;
            }
        }
        records[index].designated = best == Some(index);
    }
    for instance_index in 0..list.len() {
        let type_index = list.instances()[instance_index].type_index();
        let Some(effect) = effects.get(type_index) else {
            continue;
        };
        let record = records[instance_index];
        let desired = if record.can_show {
            if effect.cumulative && !effect.cumulative_animations.is_empty() {
                let count = list
                    .instances()
                    .iter()
                    .filter(|other| other.type_index() == type_index)
                    .filter(|other| other.is_active(other.is_self_owned()))
                    .count() as i32;
                if record.designated {
                    effect.cumulative_animation(count)
                } else {
                    None
                }
            } else {
                effect.animation.as_deref()
            }
        } else {
            None
        };
        let house = if effect.animation_use_invoker_as_owner {
            list.instances()[instance_index]
                .source()
                .and_then(|source| source.invoker)
                .and_then(|invoker| owners.substrate.entities.get(invoker).map(|e| e.owner()))
                .unwrap_or(owner_house)
        } else {
            owner_house
        };
        maintain_phobos_attach_effect_anim(
            owners.object_placement_scope_depth,
            owners.substrate,
            owners.interner,
            owners.building_upgrade_art_names,
            owners.terrain_objects,
            owners.ore_growth_config,
            owners.ore_growth_state,
            owners.session,
            owners.rng,
            owners.native_unique_ids,
            owners.fog,
            owners.lifecycle_test_events,
            owners.sounds,
            owners.projectiles,
            owners.waves,
            owners.expiry_listeners,
            owners.resolved_terrain,
            owners.shared_cell_dummy,
            owners.overlay_grid,
            owners.smudge_grid_slot,
            owners.dirty_cells,
            owners.power_states,
            owners.alpha_shapes,
            list.instance_mut(instance_index).expect("in range"),
            desired,
            AttachEffectAnimTarget {
                owner: id,
                house,
                world,
                paused: record.anim_state.paused,
                temporal: record.anim_state.temporal,
                restart_on_change: !effect.cumulative
                    || effect.cumulative_animations.is_empty()
                    || effect.cumulative_animations_restart_on_change,
            },
            rules,
            None,
        );
    }
}

/// Phobos `AttachEffectClass::AI_Temporal`: a warped target visits every
/// effect's `AnimCheck` and applies `Animation.TemporalAction`, without
/// advancing durations or discard conditions. `TemporalClass::Update`
/// calls this after the shield's temporal arm.
pub(crate) fn update_phobos_attach_effects_temporal(
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    owners: &mut AttachEffectAnimOwners<'_>,
) {
    if !rules.phobos() {
        return;
    }
    let Some((entity, status)) = owners.substrate.entities.get_with_status(id) else {
        return;
    };
    if entity.phobos_attach_effects().is_empty() {
        return;
    }
    let owner_active = !status.is_offline()
        && entity.emp_remaining() <= 0
        && (!entity.category().is_structure()
            || entity.building_online());
    let effects = rules.attach_effect_types().types();
    let mut list = owners
        .substrate
        .entities
        .get_mut(id)
        .expect("the gated entity still exists")
        .take_phobos_attach_effects();
    list.online_check_all(effects, owner_active);
    let mut records: Vec<InstanceFrame> = list
        .instances()
        .iter()
        .map(|instance| InstanceFrame {
            active: instance.is_active_ignoring_power(instance.is_self_owned()),
            ..InstanceFrame::default()
        })
        .collect();
    update_phobos_attach_animations(id, rules, &mut list, effects, &mut records, true, owners);
    owners
        .substrate
        .entities
        .get_mut(id)
        .expect("the gated entity still exists")
        .set_phobos_attach_effects(list);
}

/// `CreateAnim` / `KillAnim`: keep exactly `desired` alive on the effect.
/// Phobos creates the animation at the owner's location, attaches it with
/// `SetOwnerObject`, and holds its loops.
fn maintain_phobos_attach_effect_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    instance: &mut AttachEffectInstance,
    desired: Option<&str>,
    target: AttachEffectAnimTarget,
    rules: &crate::rules::ruleset::RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let AttachEffectAnimTarget {
        owner,
        house,
        world,
        paused,
        temporal,
        restart_on_change,
    } = target;
    if let Some(anim) = instance.anim() {
        let keeps = desired.is_some_and(|name| {
            substrate
                .anims
                .get(anim)
                .is_some_and(|live| interner.resolve(live.type_id()).eq_ignore_ascii_case(name))
        });
        if !keeps {
            let mut changed_in_place = false;
            // Phobos `ChangeAnimType(..., restart = !RestartOnChange)`: a
            // cumulative list that opts out keeps one live animation and only
            // swaps its type, percentage of `End`, rate and direction.
            if !restart_on_change
                && let Some(name) = desired
                && let Some(config) = rules.art().anim_runtime_config(name)
                && let Some((effective_end, effective_loop_end)) =
                    crate::sim::anim_class::spawn::effective_bounds(config)
            {
                let rate_reload =
                    crate::sim::world::Simulation::choose_anim_rate(session, &mut *rng, config);
                let frame_timer = crate::sim::timer::CdTimer::started(
                    session.binary_frame() as i32,
                    i32::from(rate_reload),
                );
                substrate.anims.note_look(anim);
                if let Some(live) = substrate.anims.get_mut(anim) {
                    let type_id = interner.intern(name);
                    live.change_type_preserving_progress(
                        type_id,
                        effective_end,
                        effective_loop_end,
                        rate_reload,
                        frame_timer,
                        config.reverse,
                        if rules.phobos() {
                            config.phobos_attached_anim_position
                        } else {
                            crate::rules::art_data::AttachedAnimPosition::Default
                        },
                    );
                    changed_in_place = true;
                }
            }
            if !changed_in_place {
                destroy_anim_with_context(
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    building_upgrade_art_names,
                    terrain_objects,
                    ore_growth_config,
                    ore_growth_state,
                    session,
                    rng,
                    native_unique_ids_slot,
                    fog,
                    lifecycle_test_events,
                    sounds,
                    projectiles,
                    waves,
                    expiry_listeners,
                    resolved_terrain,
                    shared_cell_dummy,
                    overlay_grid,
                    smudge_grid_slot,
                    dirty_cells,
                    power_states,
                    alpha_shapes,
                    anim,
                    rules,
                );
                instance.take_anim();
            }
        }
    }
    if instance.anim().is_none()
        && let Some(name) = desired
    {
        let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
        let type_name = interner.intern(name);
        let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
            draw_flags: 0x600,
            owner: Some(owner),
            ..crate::sim::components::AnimClassSpawnDescriptor::new(
                type_name, rx, ry, sub_x, sub_y, z,
            )
        };
        match spawn_anim_at_world(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            descriptor,
            world,
            houses,
        ) {
            Ok(anim) => {
                substrate
                    .anims
                    .get_mut(anim)
                    .expect("the new effect animation")
                    .hold_loops();
                substrate.set_anim_owner_house(anim, house);
                instance.hold_anim(anim);
            }
            Err(error) => log::debug!(
                "attach effect animation [{name}] on {owner} did not construct: {error}"
            ),
        }
    }
    if let Some(anim) = instance.anim()
        && let Some(live) = substrate.anims.get_mut(anim)
    {
        if paused {
            live.pause();
        } else {
            live.resume();
        }
        if temporal {
            live.pause_attach_effect_anim_for_temporal();
        } else {
            live.clear_attach_effect_anim_temporal();
        }
    }
}
