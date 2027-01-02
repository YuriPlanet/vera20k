//! World-owned synchronous receiver execution.
//!
//! Gameplay authorities stay in Simulation across nested receiver/lifecycle
//! calls. Local contexts retain call arguments, recursion guards and ordered
//! publication receipts; they never own competing gameplay state.

use super::world_fire::object_get_coords;
use super::*;
use crate::rules::ruleset::SoundName;
use crate::sim::combat::combat_aoe::AreaDamageReceiver;
use crate::sim::credit_income;
use crate::sim::ext_modules::modifiers::Immunity::Radiation;
use crate::sim::ext_modules::{ModuleEvent, ModuleShot};
use crate::sim::movement::{DamageRetaliation, ScatterFlags};
use crate::sim::world::cell_grid;
use crate::sim::world::entity_object_type;
use crate::sim::world::owner_is_human;
use crate::sim::world::{FrameEffects, Simulation};

#[path = "area_rocker.rs"]
mod area_rocker;

mod detonation_phases;
mod entity_phases;
mod receiver_entry_stages;
mod receiver_tail_stages;

#[path = "building_hit_fire.rs"]
mod building_hit_fire;

#[path = "web_burst.rs"]
mod web_burst;

#[path = "receiver_radiation.rs"]
mod receiver_radiation;
pub(crate) use receiver_radiation::foot_radiation_globally_possible;

#[path = "receiver_death.rs"]
mod receiver_death;

#[path = "receiver_fixture_gates.rs"]
mod receiver_fixture_gates;

#[path = "receiver_helpers.rs"]
mod receiver_helpers;
use receiver_helpers::detonation_source_house;
pub(super) use receiver_helpers::kratos_bullet_anim_identity;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::ares_firestorm::ares_firestorm_absorbs_damage;
use crate::sim::ares_garrison::ares_eval_raid_status;
use crate::sim::ares_tiberium::ares_area_damage_chain_reaction;
use crate::sim::attach_effect::apply_unkillable_clamp;
use crate::sim::attach_effect::attach_effect_armor_multiplier;
use crate::sim::bomb::ares_ivan_bomb_detonation;
use crate::sim::bomb::bomb_attach;
use crate::sim::building_art::refresh_building_damage_state;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cloak_disguise::disguise_as;
use crate::sim::combat::ares_warhead_effects::ares_perma_mc_detonation_target;
use crate::sim::combat::destruction_effects::unit_sinks_on_death;
use crate::sim::combat::parasite::{
    ParasiteHit, ParasiteRelease, drop_target, foot_damage_parasite_prefix,
};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::apply_ares_attach_effect_detonation;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::refresh_spatial_threat;
use crate::sim::houses::Houses;
use crate::sim::infantry::infantry_take_web;
use crate::sim::limpet::clear_limpets;
use crate::sim::movement::receive_damage_scatter;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_in_system;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::passenger::remove_gunner;
use crate::sim::power_system::PowerStates;
use crate::sim::production::unit_war_factory_contact;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_fire::terrain_catch_fire;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::StableIdCursor;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::commit_smudge_request_inline;
use crate::sim::world::defer_unit_death;
use crate::sim::world::dispatch_unit_lost_events;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::emit_debris_voxel;
use crate::sim::world::explosion_ice;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::gated::WarheadAnimRuntime;
use crate::sim::world::house_is_human_player;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::logic_objects::begin_terrain_crumbling;
use crate::sim::world::remove_exploding_overlay;
use crate::sim::world::roll_terrain_deformation;
pub(crate) use receiver_death::handle_death;
#[cfg(any(test, feature = "test-support"))]
use receiver_fixture_gates::append_fixture_tiberium;
use receiver_fixture_gates::receiver_tick;
pub(super) use receiver_fixture_gates::{
    callbacks_enabled, fog_enabled_in, radiation_enabled, sound_enabled_in,
};
pub(crate) use receiver_radiation::radiation_reaches_building;
pub(crate) use receiver_radiation::{
    apply_radiation, building_radiation_dose, foot_radiation_dose,
};
pub(crate) use receiver_radiation::{radiation_hazard, radiation_names, radiation_reaches_foot};

impl Simulation {
    /// `commit_entity`'s call of [`respond_to_base_attack`] (the Building
    /// prelude's and the protected Techno's sites), out of line: its owners
    /// would widen `commit_entity`'s frame, which the 2 MB Tag chain test
    /// bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn respond_to_base_attack(
        &mut self,
        rules: &RuleSet,
        site: BaseDefenseResponseCallSite,
        victim_id: u64,
        attacker_id: u64,
    ) {
        respond_to_base_attack(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.bombs,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.receiver_fixture,
            &self.active_wave_links,
            &mut *self.team_script_vm,
            &self.houses,
            &self.map,
            &self.power_states,
            &mut self.trigger_runtime,
            &self.ext_modules,
            rules,
            site,
            victim_id,
            attacker_id,
        );
    }
}

fn respond_to_base_attack(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    receiver_fixture: &mut ReceiverFixture,
    active_wave_links: &ActiveWaveLinks,
    teams: &mut dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    triggers: &mut TriggerRuntime,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    rules: &RuleSet,
    _site: BaseDefenseResponseCallSite,
    victim_id: u64,
    attacker_id: u64,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = receiver_fixture;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(fixture) = receiver_fixture.as_mut() {
        let (victim, core) = entities
            .get_with_core(victim_id)
            .expect("response victim represented");
        let last_attacker_house_index = houses.get(&victim.owner()).map_or(-1, |house| {
            house
                .strategy_emergency()
                .last_attacker_house_index_for_test()
        });
        fixture
            .trace
            .entries
            .push(super::receiver_fixture::BaseDefenseResponseTraceEntry {
                site: _site,
                victim_id,
                health: core.health().current(),
                last_attacker_house_index,
            });
        return;
    }
    base_defense_response::respond_to_base_attack(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        entities,
        spawn_managers,
        bombs,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        object_placement_scope,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        map,
        power_states,
        triggers,
        ext_modules,
        rules,
        victim_id,
        attacker_id,
    );
}

/// Apply_area_damage's bridge flag (`0x00489E9F`, `sete` on the warhead
/// being `IonCannonWarhead`), which its four bridge tests (`0x00489FD8`,
/// `0x0048A15D`, `0x0048A229`, `0x0048A283`) read. Ares
/// DamageArea_BridgeAbsoluteDestroyer (10053880..10053920) stores the
/// warhead's `BridgeAbsoluteDestroyer=`, defaulting to that identity.
fn bridge_absolute_destroyer(
    warhead: &WarheadType,
    is_ion_cannon_warhead: bool,
    ares: bool,
) -> bool {
    if ares && let Some(combat) = warhead.ares_combat() {
        return combat.bridge_absolute_destroyer(is_ion_cannon_warhead);
    }
    is_ion_cannon_warhead
}

pub(crate) fn collect_area(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
    damage: i32,
    warhead: &WarheadType,
    affects_tiberium: bool,
    origin: (u64, Option<InternedId>, InternedId),
    air_impact: Option<combat_aoe::AoEAirImpact>,
    impact_z: i32,
    effects: &mut FrameEffects<'_>,
) -> combat_aoe::AoEDamageResult {
    #[cfg(not(test))]
    let include_terrain_objects = true;
    #[cfg(test)]
    let include_terrain_objects = world
        .receiver_fixture
        .as_ref()
        .is_none_or(|fixture| fixture.terrain_collection);
    let playfield_bounds = world.playfield_bounds();
    let rule_handles = world.resolved_rule_handles();
    let Some(mut collector) = combat_aoe::AoECollector::begin(
        &world.substrate.entities,
        cell.0,
        cell.1,
        damage,
        warhead,
        rules,
        &world.interner,
        rule_handles,
        origin.into(),
        &combat_aoe::AoEReadContext {
            occupancy: Some(&world.substrate.occupancy),
            terrain: world.map.resolved_terrain.as_ref(),
            air_impact,
            impact_z,
        },
        world.session.no_damage(),
        receiver_tick(&world.receiver_fixture, world.session.binary_frame()) as u32,
        world.session.truce_harvester_types(rules, &world.interner),
    ) else {
        return combat_aoe::AoEDamageResult::default();
    };
    // Ares 3.0 DamageArea_DestroyCliff (1005BE20, hook 0x489562): after the
    // airborne receivers and before the cell spread walk, the impact cell's
    // destroyable cliff spends one Scenario draw against CollapseChance. The
    // ground/deck list choice `begin` made is unaffected: a cliff cell has
    // no bridge deck.
    if rules.ares() {
        let mut cliff_effects = crate::sim::combat::DeathEffects::default();
        world.roll_cliff_collapse(
            cell.0,
            cell.1,
            rules,
            overlay_registry,
            effects,
            &mut cliff_effects,
        );
        #[cfg(any(test, feature = "test-support"))]
        collector
            .result
            .cell_target_detaches
            .append(&mut cliff_effects.cell_target_detaches);
    }
    for (dx, dy) in cell_spread::area_damage_cells(warhead.cell_spread_f64, rules.ares()) {
        // Ares 3.0 DamageArea_ChainReaction (10051000, hook 0x48964F): the
        // cell's CellChainReact precedes its Reduce_Tiberium (the prelude).
        if rules.ares() {
            ares_area_damage_chain_reaction(
                &mut world.substrate.call_follow_ups,
                &world.map,
                cell,
                (dx, dy),
                warhead,
                affects_tiberium,
                overlay_registry,
            );
            world.apply_call_follow_ups(rules, effects);
        }
        let (spread_cell, detached_cell) = {
            let mut prelude = crate::sim::world::simulation_area_damage_cell_prelude(
                rules,
                warhead,
                damage,
                affects_tiberium,
                world.session.no_damage(),
                &mut world.ore_growth_state,
                world.terrain_objects.spawning_cells(),
                world.terrain_objects.cell_index(),
                world.session.binary_frame(),
                world.ore_growth_config.spreads(),
                &mut world.dirty_cells,
                &mut world.map.zone_grid,
                &mut world.map.path_grid,
                world.map.bridge_state.as_ref(),
                playfield_bounds,
            );
            #[cfg(any(test, feature = "test-support"))]
            let mut deferred_prelude = world.receiver_fixture.as_mut().map(|fixture| {
                super::receiver_fixture::DeferredCellPrelude {
                    amount: (!world.session.no_damage())
                        .then(|| tiberium_reduction_amount(damage, affects_tiberium, warhead))
                        .flatten(),
                    deferred: &mut fixture.deferred_tiberium,
                }
            });
            #[cfg(any(test, feature = "test-support"))]
            let prelude: &mut dyn combat_aoe::AoECellPrelude = match deferred_prelude.as_mut() {
                Some(deferred) => deferred,
                None => &mut prelude,
            };
            #[cfg(not(any(test, feature = "test-support")))]
            let prelude: &mut dyn combat_aoe::AoECellPrelude = &mut prelude;
            let mut context = combat_aoe::AoELayerContext {
                occupancy: Some(&world.substrate.occupancy),
                terrain: world.map.resolved_terrain.as_mut(),
                overlay_grid: world.map.overlay_grid.as_mut(),
                overlay_registry,
                scenario_rng: Some(&mut world.scenario_rng),
                #[cfg(any(test, feature = "test-support"))]
                air_impact,
                #[cfg(any(test, feature = "test-support"))]
                impact_z,
            };
            let buildings = world.substrate.wall_buildings(&world.interner, rules);
            let spread_cell = collector.prepare_cell(
                dx,
                dy,
                warhead,
                Some(buildings),
                &mut context,
                &mut Some(prelude),
            );
            let detached_cell = spread_cell.detached_cell(&context);
            (spread_cell, detached_cell)
        };
        // AreaDamage4896BA explicitly calls70D4A0 AFTER recursive480CB0 and
        // BEFORE4896BF captures this cell's residents. Concrete Restore4D8F80
        // runs its destination setter synchronously with all world authorities.
        // Fix Original Gameplay Bugs: the walls this cell's damage removed
        // beyond it (cardinal chain, isolated cleanup) owe the same sweep,
        // which DestroyOverlay and PostDestructionWallCleanup never make
        // (Phobos 0x480EF6, 0x4808A9).
        let beyond = rules
            .detaches_destroyed_wall_targets()
            .then(|| spread_cell.destroyed_walls_beyond(detached_cell));
        for (rx, ry) in detached_cell
            .into_iter()
            .chain(beyond.into_iter().flatten())
        {
            let _receipt =
                world.stop_all_targeting_target(TargetKind::Cell(rx, ry), rules, effects);
            #[cfg(any(test, feature = "test-support"))]
            collector
                .result
                .cell_target_detaches
                .extend(_receipt.cell_detaches);
        }
        collector.capture_cell(
            &spread_cell,
            &world.substrate.entities,
            &combat_aoe::AoEReadContext {
                occupancy: Some(&world.substrate.occupancy),
                terrain: world.map.resolved_terrain.as_ref(),
                air_impact,
                impact_z,
            },
            include_terrain_objects.then_some(combat_aoe::TerrainCollectionView {
                store: &world.terrain_objects,
            }),
        );
    }
    let mut result = collector.finish(
        &world.substrate.entities,
        &combat_aoe::AoEReadContext {
            occupancy: Some(&world.substrate.occupancy),
            terrain: world.map.resolved_terrain.as_ref(),
            air_impact,
            impact_z,
        },
        warhead,
    );
    if warhead.affects_underground {
        append_underground_area_receivers(
            &mut result,
            &world.substrate.entities,
            &world.session,
            world.map.resolved_terrain.as_ref(),
            cell,
            air_impact,
            impact_z,
            damage,
            warhead,
            origin,
        );
    }
    if warhead
        .merge_building_damage
        .unwrap_or_else(|| rules.crit_globals().merge_building_damage())
    {
        merge_building_area_receivers(
            &mut result,
            &world.substrate.entities,
            &world.interner,
            warhead,
            rules,
        );
    }
    result
}

/// Phobos `DamageArea_DamageBuilding_CauseMergeBuildingDamage` (hook
/// `0x4899DA`, `Ext/WarheadType/Hooks.cpp:426..493`): each building receives
/// one packet equal to `baseDamage` times the sum of its records' linear
/// CellSpread multipliers, at distance 0, when the warhead/global key is on.
fn merge_building_area_receivers(
    result: &mut combat_aoe::AoEDamageResult,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    warhead: &WarheadType,
    rules: &RuleSet,
) {
    use std::collections::{HashMap, HashSet};
    let cell_spread = (warhead.cell_spread_f64 * 256.0) as i32;
    let percent_difference = 1.0 - warhead.percent_at_max_f64;
    let mut base_damage = HashMap::<u64, i32>::new();
    let mut merged = HashMap::<u64, f64>::new();
    for receiver in &result.receivers {
        let combat_aoe::AreaDamageReceiver::Entity(event) = receiver else {
            continue;
        };
        let Some((entity, core)) = entities.get_with_core(event.target_id) else {
            continue;
        };
        if !entity.category().is_structure() || !core.status().is_object_alive() {
            continue;
        }
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            continue;
        };
        if object.invisible_in_game {
            continue;
        }
        base_damage.entry(event.target_id).or_insert(event.damage);
        if event.distance_leptons > cell_spread {
            continue;
        }
        let multiplier = if cell_spread != 0 && percent_difference != 0.0 {
            1.0 - percent_difference * f64::from(event.distance_leptons) / f64::from(cell_spread)
        } else {
            1.0
        };
        if multiplier > 0.0 {
            *merged.entry(event.target_id).or_insert(0.0) += multiplier;
        }
    }
    let mut emitted = HashSet::new();
    let mut receivers = Vec::with_capacity(result.receivers.len());
    for receiver in std::mem::take(&mut result.receivers) {
        let combat_aoe::AreaDamageReceiver::Entity(mut event) = receiver else {
            receivers.push(receiver);
            continue;
        };
        let Some((entity, _)) = entities.get_with_core(event.target_id) else {
            receivers.push(combat_aoe::AreaDamageReceiver::Entity(event));
            continue;
        };
        let building = entity.category().is_structure();
        if !building {
            receivers.push(combat_aoe::AreaDamageReceiver::Entity(event));
            continue;
        }
        let invisible = interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.invisible_in_game);
        if invisible || !emitted.insert(event.target_id) {
            continue;
        }
        let Some(&sum) = merged.get(&event.target_id) else {
            continue;
        };
        let base = base_damage
            .get(&event.target_id)
            .copied()
            .unwrap_or(event.damage);
        let mut receive_damage = (f64::from(base) * sum) as i32;
        if receive_damage == 0 && base != 0 {
            receive_damage = base.signum();
        }
        event.damage = receive_damage;
        event.distance_leptons = 0;
        receivers.push(combat_aoe::AreaDamageReceiver::Entity(event));
    }
    result.receivers = receivers;
}

/// Phobos `MapClass_DamageArea_DamageUnderGround` (`0x4899DA`, hook
/// `Ext/Bullet/Hooks.DetonateLogics.cpp:986..1033`): after the normal area
/// records, add every live underground techno inside the spread that is not
/// Iron Curtained, using the same base damage with its distance.
#[allow(clippy::too_many_arguments)]
fn append_underground_area_receivers(
    result: &mut combat_aoe::AoEDamageResult,
    entities: &crate::sim::entity_store::EntityStore,
    session: &crate::sim::scenario_session::ScenarioSession,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    cell: (u16, u16),
    air_impact: Option<combat_aoe::AoEAirImpact>,
    impact_z: i32,
    damage: i32,
    warhead: &WarheadType,
    origin: (u64, Option<InternedId>, InternedId),
) {
    let impact = air_impact.or_else(|| {
        combat_aoe::air_impact_from_layer_z(
            terrain,
            cell.0,
            cell.1,
            crate::util::lepton::CELL_CENTER_LEPTON,
            crate::util::lepton::CELL_CENTER_LEPTON,
            impact_z,
        )
    });
    let Some(impact) = impact else {
        return;
    };
    let impact_point = impact.world_point(cell.0, cell.1);
    let spread_leptons = super::cell_spread::splash_threshold_leptons(warhead.cell_spread_f64);
    let frame = session.binary_frame() as i32;
    let (source_id, source_house, warhead_ref) = origin;
    for (_, entity, core) in entities.iter_with_core() {
        if entity.movement_layer_or_ground() != crate::sim::sim_geo::MovementLayer::Underground {
            continue;
        }
        let status = core.status();
        if status.in_limbo()
            || !status.is_object_alive()
            || core.health().current() <= 0
            || status.is_dying()
            || entity.sinking().is_active()
        {
            continue;
        }
        if entities
            .invulnerability(entity.stable_id())
            .is_some_and(|state| state.is_active(frame))
        {
            continue;
        }
        let target =
            crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), terrain);
        let distance = if warhead.cell_spread_cylinder {
            crate::util::native_x87::distance_3d_leptons(
                [impact_point.x, impact_point.y, 0],
                [target.x, target.y, 0],
            )
        } else {
            crate::util::native_x87::distance_3d_leptons(
                [impact_point.x, impact_point.y, impact_point.z],
                [target.x, target.y, target.z],
            )
        };
        if i64::from(distance) > spread_leptons {
            continue;
        }
        result.push_entity(EntityDamageEvent::area(
            entity.stable_id(),
            damage,
            distance,
            source_id,
            source_house,
            warhead_ref,
        ));
    }
}

mod area_damage;
pub use area_damage::{AreaDamageKind, apply_area_damage};

/// What one [`apply_area_damage`] or [`apply_area_damage_in_run`] changed
/// besides its receivers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AreaDamageApply {
    /// Phobos `WarheadTypeExt::Crit_Active`: a damage-animation selection that
    /// follows the area damage reads it for the `Crit.AnimList` swap.
    pub(crate) crit_active: bool,
    /// The native `AreaDamage` receipt: the water-unit gate and the Iron
    /// Curtain animation substitution read it.
    pub(crate) area_result: AreaDamageResult,
}

/// [`apply_area_damage`] inside a damage transaction (a TerrainClass death's
/// C4 at `0x0071BABF`, a dying carrier's bomb at `0x0070267F`): the receivers
/// commit in `run`, then area rocking and bridge damage. Their effects go
/// back to the receiver that set the area off, their pings onto `pings` in
/// order. `area_target` is Phobos `WarheadTypeExt::DamageAreaWithTarget`'s
/// `DamageAreaTarget` (`WarheadType/Body.cpp:137..146`): the target the
/// per-target pass of a warhead without `CellSpread` visits. Stock never
/// reads it.
/// `DamageAreaWithTarget` keeps the intended target for the no-`CellSpread`
/// per-target pass. Add its receiver only when collection omitted it, so a
/// normal zero-spread cell hit is not damaged twice.
fn ensure_area_target_receiver(
    receivers: &mut Vec<AreaDamageReceiver>,
    area_target: Option<u64>,
    damage: i32,
    origin: (u64, Option<InternedId>, InternedId),
) {
    let Some(target) = area_target else {
        return;
    };
    if receivers.iter().any(|receiver| {
        matches!(
            receiver,
            AreaDamageReceiver::Entity(event) if event.target_id == target
        )
    }) {
        return;
    }
    receivers.insert(
        0,
        AreaDamageReceiver::Entity(EntityDamageEvent::direct_receiver(
            target,
            damage,
            0,
            origin.0,
            origin.1,
            origin.2,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: true,
            },
        )),
    );
}

pub(crate) fn apply_area_damage_in_run(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    impact: ProjectileCoord,
    damage: i32,
    warhead: &WarheadType,
    affects_tiberium: bool,
    origin: (u64, Option<InternedId>, InternedId),
    area_target: Option<u64>,
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, bool, AreaDamageResult) {
    let mut context = detonation_phases::enter_area_damage(
        &mut world.houses,
        &world.map,
        overlay_registry,
        world.session.no_damage(),
        rules,
        impact,
        damage,
        warhead,
        origin,
    );
    // Kratos `MapClass_DamageArea` (hook `0x489280`): `FindAndAttachEffect`
    // runs at the same entry, after `ShowMeTheMoney` and before the area
    // damage early-out.
    if rules.kratos() && !warhead.kratos_attach_effect.is_empty() {
        crate::sim::kratos_attach_effect::trigger_warhead_attach(
            world, rules, origin.2, impact, damage, origin.0, origin.1,
        );
    }
    // Observe the shared entry, including Bullet and nested receiver calls;
    // an external-only wrapper misses those paths and must not double-count.
    #[cfg(any(test, feature = "test-support"))]
    super::receiver_fixture::observe_area_visit(
        world,
        impact,
        damage,
        warhead,
        affects_tiberium,
        origin,
    );
    let air_impact = context.air_impact();
    let mut aoe = collect_area(
        world,
        rules,
        overlay_registry,
        context.cell,
        damage,
        warhead,
        affects_tiberium,
        origin,
        Some(air_impact),
        air_impact.z_leptons.div_euclid(LEPTONS_PER_LEVEL as i32),
        run.effects(),
    );
    context.retain_collection(&aoe);
    let mut effects = DeathEffects::default();
    #[cfg(any(test, feature = "test-support"))]
    append_fixture_tiberium(
        &mut world.receiver_fixture,
        &mut effects.tiberium_reduction_requests,
    );
    #[cfg(any(test, feature = "test-support"))]
    effects.wall_mutations.extend(aoe.wall_mutations);
    #[cfg(any(test, feature = "test-support"))]
    effects
        .cell_target_detaches
        .extend(aoe.cell_target_detaches);
    // `DamageAreaWithTarget` stores the intended target for the no-`CellSpread`
    // per-target pass. Whether or not the Phobos switch runs the per-target
    // crit/AE pass, the target must not be dropped when the area collector
    // cannot see it (a zero-spread impact at its exact point).
    ensure_area_target_receiver(&mut aoe.receivers, area_target, damage, origin);
    // Phobos `MapClass_DamageArea @ 0x489286`: a direct `DamageArea` caller's
    // per-target pass runs before the native area damage, exactly like the
    // bullet path.
    let crit_active = if rules.phobos() {
        super::crit::detonate(
            world,
            run,
            rules,
            overlay_registry,
            warhead,
            origin.2,
            origin.0,
            origin.1,
            impact,
            area_target,
            0,
            &mut effects,
            false,
            None,
            None,
        )
    } else {
        false
    };
    let area_result = commit_area_with_dispatch_into(
        world,
        run,
        &aoe.receivers,
        Some(context.isolation_armed),
        rules,
        overlay_registry,
        &mut effects,
        pings,
    );
    let tail = continue_area_damage(
        world,
        run,
        rules,
        overlay_registry,
        context,
        area_result,
        pings,
    );
    effects.append(tail);
    (effects, crit_active, area_result)
}

/// Original AreaDamage call arguments and the layer selected at489357..48958D,
/// retained across synchronous receiver callbacks. The source is the original
/// argument, even if a callback clears the owning Bullet's Owner pointer.
#[derive(Clone, Copy)]
struct AreaDamageContinuation<'r> {
    cell: (u16, u16),
    impact: ProjectileCoord,
    damage: i32,
    source_id: u64,
    source_house: Option<InternedId>,
    warhead: &'r WarheadType,
    warhead_ref: InternedId,
    object_list_layer: crate::sim::map::bridge_topology::ListLayer,
    routed_wall: bool,
    isolation_armed: bool,
    /// The entry gate precedes every receiver callback. A nested effect must
    /// not replace this call's arguments or its admitted/selected-layer state.
    entered: bool,
}

impl AreaDamageContinuation<'_> {
    fn retain_collection(&mut self, area: &combat_aoe::AoEDamageResult) {
        self.object_list_layer = area.object_list_layer;
        self.isolation_armed = area.isolation_armed;
    }

    fn air_impact(&self) -> combat_aoe::AoEAirImpact {
        let (_, _, sub_x, sub_y, z_leptons) = projectile_impact_cell(self.impact);
        combat_aoe::AoEAirImpact {
            sub_x,
            sub_y,
            z_leptons,
        }
    }
}

/// Commit `requests`' smudges in order, or, while a receiver test fixture
/// records callbacks, keep them in `deferred`. Each smudge's UnInit
/// (`0x005F65F0`) is left for the caller, which applies them right after
/// the call. Sim-scale deviation (native retires each smudge in its
/// constructor `0x006B4A50`, before the next request): the UnInit draws no
/// number, takes no ID and writes no cell, and no later request reads what
/// it writes (the smudge object's alive byte and the pointer walk).
pub(super) fn commit_smudges(
    next_stable_object_id: &mut StableIdCursor,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    receiver_fixture: &ReceiverFixture,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    binary_frame: u32,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    requests: Vec<SmudgeSpawnRequest>,
    deferred: &mut Vec<SmudgeSpawnRequest>,
) {
    if !callbacks_enabled(receiver_fixture) {
        deferred.extend(requests);
        return;
    }
    for request in requests {
        commit_smudge_request_inline(
            object_placement_scope.depth(),
            &mut *next_stable_object_id,
            occupancy,
            raw_occupation,
            entities,
            &mut *call_follow_ups,
            terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut map.resolved_terrain,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            binary_frame,
            rules,
            overlay_registry,
            request,
        );
    }
}

#[derive(Default)]
pub struct ReceiverRun<'a> {
    pub(crate) handled_deaths: Vec<u64>,
    pub(super) finalizing_terrain: BTreeSet<u64>,
    pub(crate) navigation_changed_cells: Vec<(u16, u16)>,
    /// Units the human player had selected when their receiver was last
    /// entered: `UnitClass::ReceiveDamage` reads it first
    /// (`0x00737C98..0x00737CB6`: IsSelected `+0x83` and
    /// `HouseClass::IsHumanPlayer @ 0x0050B6F0`), before the kill's Destroy
    /// callback deselects the unit, and a dying one hands it to its
    /// passengers and crewman.
    pub(crate) selected_units: Vec<u64>,
    /// Phobos `WarheadTypeExt::InApplyCrit`: the warhead types whose crit is
    /// currently applying, so a nested detonation of the same warhead cannot
    /// re-enter. Transaction-local and never saved.
    pub(crate) crit_warheads: Vec<InternedId>,
    /// The projectile whose detonation is being committed, for Wasm module
    /// events only ([`ModuleEvent::hits`]).
    shot: Option<ModuleShot>,
    /// Test-only hook: deliver one nested receiver's under-attack warning.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) injected_under_attack_ping: Option<(u64, UnderAttackEvent)>,
    effects: FrameEffects<'a>,
}

impl<'a> ReceiverRun<'a> {
    pub(crate) fn with_effects(mut self, effects: &'a mut FrameEffects<'_>) -> Self {
        self.effects = effects.reborrow();
        self
    }

    pub(crate) fn effects(&mut self) -> &mut FrameEffects<'a> {
        &mut self.effects
    }

    pub(crate) fn finish(self) -> Vec<(u16, u16)> {
        debug_assert!(self.finalizing_terrain.is_empty());
        self.navigation_changed_cells
    }
}

/// For tests: [`commit_area_with_dispatch_into`]'s death effects.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn commit_area(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    receivers: &[combat_aoe::AreaDamageReceiver],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> DeathEffects {
    commit_area_with_dispatch(world, run, receivers, rules, overlay_registry, pings).0
}

/// Apply_area_damage48935C initializes its receiver flag to zero, sets it
/// after each dispatched virtual ReceiveDamage489ABC (including ReturnZero),
/// and returns its inverse at48A47E. Keep this receipt transaction-local;
/// nested areas must not overwrite their parent's dispatched status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AreaDamageResult {
    ReceiverDispatched = 0,
    #[default]
    NoReceiver = 1,
    IronCurtain = 2,
}

/// For tests: [`commit_area_with_dispatch_into`] with its effects apart.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn commit_area_with_dispatch(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    receivers: &[combat_aoe::AreaDamageReceiver],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, AreaDamageResult) {
    let mut effects = DeathEffects::default();
    let result = commit_area_with_dispatch_into(
        world,
        run,
        receivers,
        None,
        rules,
        overlay_registry,
        &mut effects,
        pings,
    );
    (effects, result)
}

/// Dispatch an area's receivers in order. Their pings go onto the caller's
/// `pings` as each receiver raises them, the order the House dispatcher
/// later reads; their other effects go straight into the caller's `effects`.
/// A collected blast keeps its own isolation decision through callbacks.
/// Direct batches only supply records, so they still use the live pre-scan.
pub(crate) fn commit_area_with_dispatch_into(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    receivers: &[combat_aoe::AreaDamageReceiver],
    collected_isolation: Option<bool>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut DeathEffects,
    pings: &mut Vec<UnderAttackEvent>,
) -> AreaDamageResult {
    let frame = ReceiverFrame::capture(&world.session, &world.debug_tools, &world.receiver_fixture);
    let current_tick = frame.tick;
    let isolation_armed = collected_isolation.unwrap_or_else(|| {
        area_near_center_ic_isolation_armed(receivers, &world.substrate.entities, current_tick)
    });
    let mut dispatched = false;

    for receiver in receivers {
        match *receiver {
            combat_aoe::AreaDamageReceiver::Entity(event) => {
                world.substrate.entities.focus(event.target_id);
                if !area_record_dispatches(
                    &world.substrate.entities,
                    &world.interner,
                    rules,
                    &event,
                ) || !area_isolation_dispatches(
                    &world.substrate.entities,
                    &event,
                    isolation_armed,
                    current_tick,
                ) {
                    continue;
                }
                dispatched = true;
                commit_entity(
                    world,
                    run,
                    &event,
                    frame,
                    rules,
                    overlay_registry,
                    effects,
                    pings,
                );
            }
            combat_aoe::AreaDamageReceiver::Terrain(event) => {
                if (isolation_armed && event.near_center_ic_isolation_eligible)
                    || !world
                        .terrain_objects
                        .get(event.stable_id)
                        .is_some_and(|terrain| terrain.is_live() && terrain.health() > 0)
                {
                    continue;
                }
                dispatched = true;
                let (nested, _) = commit_terrain(world, run, event, rules, overlay_registry, pings);
                effects.append(nested);
            }
        }
    }

    if isolation_armed {
        AreaDamageResult::IronCurtain
    } else if dispatched {
        AreaDamageResult::ReceiverDispatched
    } else {
        AreaDamageResult::NoReceiver
    }
}

fn area_isolation_dispatches(
    entities: &EntityStore,
    event: &EntityDamageEvent,
    isolation_armed: bool,
    current_tick: u64,
) -> bool {
    !isolation_armed
        || !event.near_center_ic_isolation_eligible
        || entities.get(event.target_id).is_some_and(|_| {
            // 0x00489A4F: vt+0x160 IsIronCurtained (0x0041BF40).
            crate::sim::superweapon::invulnerability::is_invulnerable(
                entities.invulnerability(event.target_id).as_ref(),
                current_tick as u32,
            )
        })
}

/// `Apply_area_damage @ 0x00489280`'s per-record dispatch gates
/// (`0x004899F1..0x00489A95`), read live when the record's turn comes: an
/// earlier record's receiver (a death weapon, an Ivan bomb, a C4 cascade) can
/// kill, remove or limbo a later record's object before it is reached. The
/// object must be alive (`+0x90`), not an `InvisibleInGame=` building
/// (BuildingType `+0x1701`, `0x00489A1B`), have Health above zero (`+0x6C`,
/// `0x00489A79`), be marked on the map (`+0x74`, `0x00489A80`) and be out of
/// limbo (`+0x81`, `0x00489A87`). The distance bound (`0x00489A91`) and the
/// airborne-aircraft halving (`0x00489A59..0x00489A77`) are fixed at
/// collection; the near-centre Iron Curtain filter is `area_isolation_dispatches`.
fn area_record_dispatches(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    event: &EntityDamageEvent,
) -> bool {
    entities
        .get_with_core(event.target_id)
        .is_some_and(|(target, core)| {
            core.status().is_live_on_map(core.is_alive())
                && !(target.category().is_structure()
                    && interner
                        .object_type(target.type_ref(), rules)
                        .is_some_and(|object| object.invisible_in_game))
        })
}

/// Dispatch one concrete receiver. Wave75F42C reuses the returned damage in
/// this cell; Apply_area_damage489ABC gives each admitted record its own word.
pub(crate) fn commit_receiver(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    receiver: combat_aoe::AreaDamageReceiver,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, i32) {
    match receiver {
        combat_aoe::AreaDamageReceiver::Entity(event) => {
            #[cfg(any(test, feature = "test-support"))]
            if run
                .injected_under_attack_ping
                .as_ref()
                .is_some_and(|(target, _)| *target == event.target_id)
                && let Some((_, injected)) = run.injected_under_attack_ping.take()
            {
                pings.push(injected);
            }
            let frame =
                ReceiverFrame::capture(&world.session, &world.debug_tools, &world.receiver_fixture);
            let mut death = DeathEffects::default();
            let damage = commit_entity(
                world,
                run,
                &event,
                frame,
                rules,
                overlay_registry,
                &mut death,
                pings,
            );
            (death, damage)
        }
        combat_aoe::AreaDamageReceiver::Terrain(event) => {
            commit_terrain(world, run, event, rules, overlay_registry, pings)
        }
    }
}

/// Complete one TerrainClass receiver, including its nested C4 and removal.
/// Direct bridge calls set the event's `ignore_defenses`; ordinary area calls
/// retain their damage kernel and perform the area-wide IC gate before entering
/// here.
pub(crate) fn commit_terrain(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    event: TerrainDamageEvent,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, i32) {
    let mut effects = DeathEffects::default();
    let mut caller_damage =
        super::receiver_call::ReceiverDamage::new(event.damage, event.damage_writeback);
    let Some(warhead) = world.interner.warhead_type(event.warhead_ref, rules) else {
        return (effects, caller_damage.read(&world.voxel_type_damage, rules));
    };
    let mut packet = event.damage;
    let receive = world.terrain_objects.receive_damage(
        &mut run.finalizing_terrain,
        event.stable_id,
        (event.rx, event.ry),
        &mut packet,
        event.distance_leptons,
        warhead,
        rules,
        &world.interner,
        world.session.no_damage(),
        event.ignore_defenses,
    );
    caller_damage.write(&mut world.voxel_type_damage, rules, packet);
    // Ares 3.0 TerrainClass_ReceiveDamage_ForestFire (1004F4E0, hook
    // 0x71B99E): after ObjectClass::ReceiveDamage, a positive `Sparky=` hit
    // on a tree not yet burning calls Catch_Fire (vt+0x178), lethal or not.
    let ignites = rules.ares()
        && !matches!(receive, TerrainAreaReceiveResult::Ignored)
        && packet > 0
        && warhead.sparky
        && world
            .terrain_objects
            .get(event.stable_id)
            .is_some_and(|terrain| !terrain.on_fire());
    let lethal = match receive {
        TerrainAreaReceiveResult::Lethal(lethal) => Some(lethal),
        _ => None,
    };
    // ObjectReceiveDamage5F57AF calls DetachAll before returning lethal4
    // to Terrain71B920. Its observers run before Terrain's nested C4 and
    // the three later DetachAll/UnInit/Limbo announcements.
    if let Some(lethal) = &lethal {
        world.notify_pointer_expired(
            lethal.stable_id,
            crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
        );
    }
    if ignites {
        terrain_catch_fire(
            world.object_placement_scope_depth(),
            &mut world.substrate,
            &mut world.interner,
            &mut world.terrain_objects,
            &world.ore_growth_config,
            &mut world.ore_growth_state,
            &world.session,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.sound_events,
            &mut world.projectiles,
            &mut world.map.resolved_terrain,
            &world.map.shared_cell_dummy,
            &mut world.map.overlay_grid,
            &mut world.map.smudge_grid,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            event.stable_id,
            rules,
            Some(&world.houses),
        );
    }
    let Some(lethal) = lethal else {
        return (effects, caller_damage.read(&world.voxel_type_damage, rules));
    };
    // Take_Damage71BAE0: the lethal arm of a burning ordinary tree
    // clears its owned anims' loops (ClearLoopsForOwner 0x00422B80)
    // instead of starting the crumble.
    if rules.ares()
        && !lethal.spawns_tiberium
        && world
            .terrain_objects
            .get(lethal.stable_id)
            .is_some_and(|terrain| terrain.on_fire())
    {
        world
            .substrate
            .anims
            .clear_loops_for_terrain_owner(lethal.stable_id);
    }

    if lethal.spawns_tiberium
        && let Some(c4_warhead) = rules.warhead(&rules.bridge_warheads.c4_name)
    {
        let c4_id = world.interner.intern(&c4_warhead.id);
        // Terrain71BABF passes its retained Object Location, not a fresh
        // sample of the ground/deck after nested callbacks.
        let impact = world.terrain_objects.objects()[&lethal.stable_id].world_coord();
        // TerrainClass::Take_Damage71BA2E..71BA85 selects with the raw
        // cell LandType and damage100, then constructs the ordinary combat
        // Anim (2600h/-15) BEFORE its nested C4. Original gamemd.exe
        // instructions; use the shared selector and constructor so Start,
        // sound, RNG, persistence and deferred cleanup keep their owners.
        let land = detonation_anim::land_at(
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            impact,
        );
        if let Some(effect) = detonation_anim::explosion_effect(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            rules,
            c4_warhead,
            100,
            land,
            impact,
            impact,
            false,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.houses,
                &world.effect_anims,
                &mut world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                &mut world.map.overlay_grid,
                &mut world.map.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                effect,
            );
        }
        let (nested, _crit_active, _area_result) = apply_area_damage_in_run(
            world,
            run,
            rules,
            overlay_registry,
            impact,
            100,
            c4_warhead,
            true,
            (RAD_NO_ATTACKER, None, c4_id),
            None,
            pings,
        );
        effects.append(nested);
        // The following CellChainReaction request (71BAD5) on the terrain's
        // cell calls 489270, whose active-YR body is RET. Ares 3.0 fills it
        // with CellChainReact (10050DD0).
        if rules.ares()
            && let Some(terrain_cell) = world
                .terrain_objects
                .objects()
                .get(&lethal.stable_id)
                .map(|terrain| terrain.cell())
        {
            world.ares_cell_chain_react(terrain_cell, rules, overlay_registry, run.effects());
        }
    }

    // Phobos `TerrainClass_TakeDamage_NowDead_Add` (0x71BB2C): with
    // `IsCrumbling` and `HasCrumblingFrames`, the object stays represented,
    // joins Logic and plays its collapse instead of the ordinary UnInit tail.
    if lethal.crumbles {
        // A failed admission (an object already disappearing, or a full Logic
        // slot) must not strand the zero-health receiver in its cell. Fall back
        // to the stock finalizer when the collapse cannot be represented.
        if begin_terrain_crumbling(
            &world.session,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.substrate,
            &mut world.lifecycle_test_events,
            &mut world.sound_events,
            rules,
            lethal.stable_id,
        ) {
            run.finalizing_terrain.remove(&lethal.stable_id);
            return (effects, caller_damage.read(&world.voxel_type_damage, rules));
        }
    }

    world.terrain_lethal_uninit(
        lethal,
        &mut run.finalizing_terrain,
        crate::sim::world::UninitContext::new(rules).with_effects(&mut run.effects),
    );
    (effects, caller_damage.read(&world.voxel_type_damage, rules))
}

/// A batch of direct receivers. Production sends each through
/// [`commit_receiver`].
#[cfg(any(test, feature = "test-support"))]
pub fn commit_entities(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    damage_events: &[EntityDamageEvent],
    near_center_ic_isolation_override: Option<bool>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> DeathEffects {
    let frame = ReceiverFrame::capture(&world.session, &world.debug_tools, &world.receiver_fixture);

    let mut death = DeathEffects::default();
    // Apply_area_damage finishes collecting its fixed target/distance records
    // before dispatch. A qualifying near-center Iron Curtain therefore
    // isolates the entire eligible transaction, including records collected
    // before the arming record. The per-record check below remains live so an
    // earlier receiver or nested death effect can change later protection.
    let near_center_ic_isolation = near_center_ic_isolation_override.unwrap_or_else(|| {
        near_center_ic_isolation_armed(damage_events, &world.substrate.entities, frame.tick)
    });

    for event in damage_events {
        if !area_isolation_dispatches(
            &world.substrate.entities,
            event,
            near_center_ic_isolation,
            frame.tick,
        ) {
            continue;
        }
        commit_entity(
            world,
            run,
            event,
            frame,
            rules,
            overlay_registry,
            &mut death,
            pings,
        );
    }
    death
}

#[derive(Clone, Copy)]
struct ReceiverFrame {
    tick: u64,
    scenario_no_damage: bool,
    sound_enabled: bool,
    debug_damage_active: bool,
}

impl ReceiverFrame {
    fn capture(
        session: &ScenarioSession,
        debug_tools: &crate::sim::world::gated::DebugTools,
        receiver_fixture: &ReceiverFixture,
    ) -> Self {
        let flags = crate::sim::cheats::cheat_flags(debug_tools);
        let debug_damage_active = crate::sim::cheats::trainer_owner(debug_tools).is_some()
            && (flags.invincible || flags.damage_scale > 1);
        Self {
            tick: receiver_tick(receiver_fixture, session.binary_frame()),
            scenario_no_damage: session.no_damage(),
            sound_enabled: sound_enabled_in(receiver_fixture),
            debug_damage_active,
        }
    }
}

fn commit_entity(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    event: &EntityDamageEvent,
    frame: ReceiverFrame,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    death: &mut DeathEffects,
    under_attack_events: &mut Vec<UnderAttackEvent>,
) -> i32 {
    // Queued damage can outlive its target within a frame. Reject it
    // before changing health or invoking any death or trigger callbacks.
    if !world.substrate.entities.is_object_alive(event.target_id) {
        return 0;
    }
    let ReceiverFrame {
        tick: current_tick,
        scenario_no_damage,
        sound_enabled,
        debug_damage_active,
    } = frame;
    world.substrate.entities.focus(event.target_id);
    let mut caller_damage =
        super::receiver_call::ReceiverDamage::new(event.damage, event.damage_writeback);
    let mut kratos_immune_zero = false;
    let mut kratos_stand_zero = false;
    let mut kratos_reaction_zero = false;
    // The returned result and entry frame of a building whose art the receiver
    // refreshes last, also after a hit that only heals.
    let mut building_art_refresh: Option<(damage::DamageState, i32)> = None;
    'receiver: {
        let mut debug_event = if debug_damage_active {
            let Some(adjusted) = crate::sim::cheats::debug_damage_event(
                &world.substrate.entities,
                &world.session,
                &world.debug_tools,
                &world.houses,
                *event,
            ) else {
                break 'receiver;
            };
            adjusted
        } else {
            *event
        };
        // Kratos `Stand.cpp:71..124`: `Stand::OnReceiveDamage_Stand` splits
        // damage between a stand and its master before other receive hooks.
        if rules.kratos() && !debug_event.receiver_flags.ignore_defenses && debug_event.damage != 0
        {
            let warhead_ignores_share = world
                .interner
                .warhead_type(debug_event.warhead_ref, rules)
                .is_some_and(|warhead| warhead.kratos_attach_effect.ignore_stand_share_damage);
            if !warhead_ignores_share {
                let before = debug_event.damage;
                let (remaining, shares) =
                    crate::sim::kratos_attach_effect::kratos_stand_damage_shares(
                        &world.substrate.entities,
                        rules,
                        debug_event.target_id,
                        debug_event.damage,
                    );
                if remaining != before {
                    debug_event.damage = remaining;
                    caller_damage.write(&mut world.voxel_type_damage, rules, remaining);
                    if remaining == 0 && before != 0 {
                        kratos_stand_zero = true;
                    }
                }
                for (share_target, share_damage) in shares {
                    let nested = EntityDamageEvent::direct_receiver(
                        share_target,
                        share_damage,
                        debug_event.distance_leptons,
                        debug_event.attacker_id,
                        debug_event.source_house,
                        debug_event.warhead_ref,
                        debug_event.receiver_flags,
                    );
                    let _ = commit_entity(
                        world,
                        run,
                        &nested,
                        frame,
                        rules,
                        overlay_registry,
                        death,
                        under_attack_events,
                    );
                }
            }
        }
        // Kratos `ImmuneEffect::OnReceiveDamage` zeroes positive damage for
        // warheads on the target's `Immune.AntiWarheads=` list (or off an
        // `Immune.AcceptWarheads=` list) and for the radiation / psychic /
        // poison warhead flags.
        if debug_event.damage > 0
            && let Some(warhead) = world.interner.warhead_type(debug_event.warhead_ref, rules)
            && let Some(immune) = world
                .substrate
                .entities
                .get(debug_event.target_id)
                .and_then(|target| target.kratos_attach_effects().stats.immune.as_ref())
            && (immune.ceases_fire(&warhead.id)
                || (warhead.radiation && immune.radiation)
                || (warhead.psychic_damage && immune.psionic_weapons)
                || (warhead.poison && immune.poison))
        {
            debug_event.damage = 0;
            caller_damage.write(&mut world.voxel_type_damage, rules, 0);
            // Kratos `TechnoExtHook.cpp:236..249`: damage zeroed at the
            // `0x701900` entry skips the native At_Least1 floor.
            kratos_immune_zero = true;
        }
        let Some(target) = receiver_entry_stages::resolve_receiver_target(
            &world.substrate.entities,
            &world.session,
            &world.debug_tools,
            &world.houses,
            &world.interner,
            &mut run.selected_units,
            debug_event,
            false,
            rules,
        ) else {
            break 'receiver;
        };
        match receiver_entry_stages::building_prelude(
            &world.substrate.entities,
            &world.interner,
            &world.house_alliances,
            &mut world.houses,
            &target,
            rules,
            current_tick,
        ) {
            receiver_entry_stages::BuildingPreludeOutcome::ReturnZero => break 'receiver,
            receiver_entry_stages::BuildingPreludeOutcome::Respond => {
                world.respond_to_base_attack(
                    rules,
                    BaseDefenseResponseCallSite::BuildingPrelude,
                    target.target_id,
                    target.attacker_id,
                );
                if !world.substrate.call_follow_ups.is_empty() {
                    world.apply_call_follow_ups(rules, run.effects());
                }
            }
            receiver_entry_stages::BuildingPreludeOutcome::Continue => {}
        }
        let callbacks = callbacks_enabled(&world.receiver_fixture);
        let Some(entry) = receiver_entry_stages::enter_target(
            &world.substrate.occupancy,
            &world.substrate.entities,
            &world.interner,
            &mut world.super_weapons,
            &world.ares_firestorm,
            world.session.binary_frame(),
            &target,
            rules,
            callbacks,
        ) else {
            break 'receiver;
        };
        let prepared_event = {
            let ctx = receiver_entry_stages::InfantryWebCtx {
                playfield_bounds: world.playfield_bounds(),
                playfield_size_height: world.playfield_size_height(),
                object_placement_scope_depth: world.object_placement_scope_depth(),
                substrate: &mut world.substrate,
                interner: &mut world.interner,
                terrain_objects: &world.terrain_objects,
                session: &world.session,
                debug_tools: &world.debug_tools,
                scenario_rng: &mut world.scenario_rng,
                fog: &world.fog,
                house_alliances: &world.house_alliances,
                lifecycle_test_events: &mut world.lifecycle_test_events,
                sound_events: &mut world.sound_events,
                team_script_vm: &*world.team_script_vm,
                houses: &world.houses,
                map: &world.map,
                ares_firestorm: &world.ares_firestorm,
                trigger_runtime: &world.trigger_runtime,
            };
            receiver_entry_stages::prepare_infantry_web(ctx, &target, rules)
        };
        let prepared_event = match prepared_event {
            receiver_entry_stages::InfantryWebOutcome::Continue {
                event,
                drain_follow_ups,
            } => {
                if drain_follow_ups && !world.substrate.call_follow_ups.is_empty() {
                    world.apply_call_follow_ups(rules, run.effects());
                }
                event
            }
            receiver_entry_stages::InfantryWebOutcome::Webbed => {
                if !world.substrate.call_follow_ups.is_empty() {
                    world.apply_call_follow_ups(rules, run.effects());
                }
                caller_damage.write(&mut world.voxel_type_damage, rules, 0);
                break 'receiver;
            }
            receiver_entry_stages::InfantryWebOutcome::ZeroDamage => {
                if !world.substrate.call_follow_ups.is_empty() {
                    world.apply_call_follow_ups(rules, run.effects());
                }
                break 'receiver;
            }
        };
        let parasite_outcome = {
            let mut ctx = receiver_entry_stages::ParasiteCtx {
                substrate: &mut world.substrate,
                interner: &world.interner,
                binary_frame: world.session.binary_frame(),
                voxel_type_damage: &mut world.voxel_type_damage,
            };
            receiver_entry_stages::parasite_prefix(
                &mut ctx,
                &prepared_event,
                target.target_category,
                rules,
                &mut caller_damage,
            )
        };
        match parasite_outcome {
            receiver_entry_stages::ParasiteOutcome::None => {}
            receiver_entry_stages::ParasiteOutcome::Healed => {
                world.apply_call_follow_ups(rules, run.effects());
            }
            receiver_entry_stages::ParasiteOutcome::Sonic { eater } => {
                world.parasite_release(eater, ParasiteRelease::Exit, rules, run.effects());
                if target.attacker_id != RAD_NO_ATTACKER {
                    let (event, assigned) = drop_target(
                        &mut world.substrate.entities,
                        &world.trigger_runtime,
                        target.attacker_id,
                        false,
                        rules,
                    );
                    if assigned {
                        crate::sim::combat::gattling::apply_rate_down_target_reset(
                            &mut world.substrate.entities,
                            &world.interner,
                            &world.session,
                            &world.fog,
                            &world.house_alliances,
                            &mut world.sound_events,
                            &world.houses,
                            world.map.resolved_terrain.as_ref(),
                            &world.super_weapons,
                            &world.terrain_objects,
                            target.attacker_id,
                            rules,
                            run.effects(),
                        );
                    }
                    if let Some(event) = event {
                        world.raise_module_event(rules, run.effects(), event);
                    }
                }
            }
        }
        let mut receiver_event = receiver_entry_stages::read_parasite_event(
            &prepared_event,
            &caller_damage,
            &world.voxel_type_damage,
            rules,
        );
        let receive_trigger_refused = receiver_entry_stages::apply_receive_trigger_refusal(
            &world.substrate.entities,
            &world.houses,
            &world.interner,
            rules,
            target.receiver_warhead,
            target.target_id,
            target.attacker_id,
            &mut receiver_event,
        );
        // Kratos `DamageReaction` / `DamageControl` (`OnReceiveDamage`):
        // rewrite `args->Damage` before armor/verses and the shield stage.
        if rules.kratos() && receiver_event.damage != 0 {
            let before = receiver_event.damage;
            let warhead_id = target
                .receiver_warhead
                .map(|warhead| warhead.id.as_str())
                .unwrap_or("");
            let (after, reaction_anims) =
                crate::sim::kratos_attach_effect::apply_incoming_damage_reaction(
                    &mut world.substrate.entities,
                    &world.interner,
                    &mut world.scenario_rng,
                    rules,
                    target.target_id,
                    before,
                    warhead_id,
                    target.receiver_warhead,
                    receiver_event.distance_leptons,
                    world.session.no_damage(),
                    target.attacker_id,
                    receiver_event.source_house,
                    receiver_event.receiver_flags.ignore_defenses,
                    current_tick,
                    crate::sim::kratos_attach_effect::KratosAeGate {
                        houses: Some(&world.houses),
                        frame: current_tick.min(i32::MAX as u64) as i32,
                    },
                );
            if !reaction_anims.is_empty() {
                world.play_kratos_damage_reaction_anims(target.target_id, &reaction_anims, rules);
            }
            if after != before {
                receiver_event.damage = after;
                caller_damage.write(&mut world.voxel_type_damage, rules, after);
                if after == 0 && before != 0 {
                    kratos_reaction_zero = true;
                }
            }
        }
        // Phobos `TechnoClass_ReceiveDamage_Shield` (`0x701900`,
        // `Ext/Techno/Hooks.ReceiveDamage.cpp:16..46`): the trigger checks
        // reject a target before the hook body, and the per-target pass runs
        // before the native defense math.
        if rules.phobos()
            && receiver_event.damage != 0
            && let Some(warhead) = world
                .interner
                .warhead_type(receiver_event.warhead_ref, rules)
            && !warhead
                .apply_per_target_effects_on_detonate
                .unwrap_or_else(|| rules.crit_globals().apply_per_target_effects_on_detonate())
        {
            let source_house = world
                .substrate
                .entities
                .get(receiver_event.attacker_id)
                .map(|attacker| attacker.owner())
                .or(receiver_event.source_house);
            super::crit::detonate(
                world,
                run,
                rules,
                overlay_registry,
                warhead,
                receiver_event.warhead_ref,
                receiver_event.attacker_id,
                source_house,
                ProjectileCoord::new(0, 0, 0),
                Some(receiver_event.target_id),
                receiver_event.damage,
                death,
                true,
                None,
                Some(receiver_event.distance_leptons),
            );
        }
        {
            let mut ctx = receiver_entry_stages::HealLimpetCtx {
                playfield_bounds: world.playfield_bounds(),
                playfield_size_height: world.playfield_size_height(),
                object_placement_scope_depth: world.object_placement_scope_depth(),
                substrate: &mut world.substrate,
                interner: &world.interner,
                session: &world.session,
                fog: &mut world.fog,
                house_alliances: &world.house_alliances,
                houses: &mut world.houses,
                reveal_viewers: &world.reveal_viewers,
                path_grid: &world.map.path_grid,
                resolved_terrain: world.map.resolved_terrain.as_ref(),
                dirty_cells: &mut world.dirty_cells,
                power_states: &mut world.power_states,
                trigger_runtime: &world.trigger_runtime,
            };
            receiver_entry_stages::clear_limpets_on_heal(&mut ctx, run, &receiver_event, rules);
        }
        let event = &receiver_event;
        let shield = {
            let mut ctx = receiver_entry_stages::ShieldCtx {
                object_placement_scope_depth: world.object_placement_scope_depth(),
                substrate: &mut world.substrate,
                interner: &mut world.interner,
                terrain_objects: &mut world.terrain_objects,
                ore_growth_config: &world.ore_growth_config,
                ore_growth_state: &mut world.ore_growth_state,
                houses: &world.houses,
                house_alliances: &world.house_alliances,
                session: &world.session,
                scenario_rng: &mut world.scenario_rng,
                native_unique_ids: &mut world.native_unique_ids,
                lifecycle_test_events: &mut world.lifecycle_test_events,
                sound_events: &mut world.sound_events,
                projectiles: &mut world.projectiles,
                map: &mut world.map,
                dirty_cells: &mut world.dirty_cells,
                alpha_shapes: &mut world.alpha_shapes,
                fog: &mut world.fog,
                expiry_listeners: &mut world.expiry_listeners,
                power_states: &world.power_states,
                combat_light_requests: &mut world.combat_light_requests,
                voxel_type_damage: &mut world.voxel_type_damage,
            };
            receiver_entry_stages::apply_shield(
                &mut ctx,
                event,
                target.receiver_warhead,
                receive_trigger_refused,
                current_tick,
                sound_enabled,
                rules,
                &mut caller_damage,
            )
        };
        // Native `ShieldClass::ResponseAttack` runs inside the shield branch
        // before `Decloak`/`BreakShield`, so the response notice precedes any
        // warning raised by the break detonation and survives its target death.
        if shield.response_attack
            && let Some(ping) = receiver_entry_stages::shield_response_attack(
                &world.substrate.entities,
                &world.interner,
                &world.substrate.voxel_anims,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                &world.houses,
                rules,
                event.target_id,
            )
        {
            under_attack_events.push(ping);
        }
        if let Some(detonations) = shield.break_detonations.as_deref() {
            let commit = commit_projectiles(world, run, detonations, rules, overlay_registry);
            death.append(commit.effects);
            under_attack_events.extend(commit.under_attack_events);
            if !world.substrate.entities.is_object_alive(event.target_id) {
                break 'receiver;
            }
        }
        if shield.raise_shield_broken {
            let context = crate::sim::world::UninitContext::new(rules).with_effects(run.effects());
            world.dispatch_object_tag_event(
                event.target_id,
                600,
                Some(event.target_id),
                None,
                context,
            );
        }
        // Wasm module `DamageIncoming` (RFC 0001 appendix 4.5, preview):
        // after the infantry head, Foot's parasite prefix and the Phobos
        // shield, before the Unkillable arm (death prevention), the subject
        // armor divides and their minimum of 1.
        let incoming_ask = crate::sim::combat::damage_incoming::damage_incoming_ask(
            &world.substrate.entities,
            &world.interner,
            &world.house_alliances,
            &world.houses,
            &world.trigger_runtime,
            rules,
            event,
            shield.incoming,
            scenario_no_damage,
            current_tick,
        );
        let decided_incoming = incoming_ask
            .and_then(|ask| world.decide(rules, ask).answer)
            .and_then(|answer| i32::try_from(answer).ok());
        let receiver_outcome = {
            let mut ctx = receiver_entry_stages::DefensesCtx {
                object_placement_scope_depth: world.object_placement_scope_depth(),
                substrate: &mut world.substrate,
                interner: &mut world.interner,
                terrain_objects: &mut world.terrain_objects,
                ore_growth_config: &world.ore_growth_config,
                ore_growth_state: &mut world.ore_growth_state,
                session: &world.session,
                scenario_rng: &mut world.scenario_rng,
                native_unique_ids: &mut world.native_unique_ids,
                house_alliances: &world.house_alliances,
                lifecycle_test_events: &mut world.lifecycle_test_events,
                sound_events: &mut world.sound_events,
                projectiles: &mut world.projectiles,
                houses: &world.houses,
                map: &mut world.map,
                dirty_cells: &mut world.dirty_cells,
                alpha_shapes: &mut world.alpha_shapes,
                voxel_type_damage: &mut world.voxel_type_damage,
                main_rng: &mut world.main_rng,
            };
            receiver_entry_stages::resolve_defenses(
                &mut ctx,
                death,
                event,
                target.receiver_warhead,
                receive_trigger_refused,
                scenario_no_damage,
                current_tick,
                shield.incoming,
                decided_incoming,
                shield.remaining_zero,
                kratos_immune_zero || kratos_stand_zero || kratos_reaction_zero,
                rules,
                &mut caller_damage,
            )
        };
        let (psychedelic_transition, starts_berserk) = {
            let mut ctx = receiver_entry_stages::PsychedelicCtx {
                object_placement_scope_depth: world.object_placement_scope_depth(),
                substrate: &mut world.substrate,
                interner: &world.interner,
                session: &world.session,
                team_script_vm: &mut *world.team_script_vm,
                houses: &world.houses,
                trigger_runtime: &mut world.trigger_runtime,
            };
            receiver_entry_stages::psychedelic_onset_and_exit(
                &mut ctx,
                event,
                receiver_outcome,
                rules,
            )
        };
        if starts_berserk {
            world.apply_call_follow_ups(rules, run.effects());
        }
        let shot = run.shot;
        let Some(mut health) = receiver_health::commit_receiver_health(
            event,
            &mut caller_damage,
            world,
            rules,
            receiver_outcome,
            psychedelic_transition,
            run.effects(),
            shot,
            true,
        ) else {
            break 'receiver;
        };
        {
            let ctx = receiver_tail_stages::DamageTextCtx {
                session: &world.session,
                interner: &world.interner,
                houses: &world.houses,
                house_alliances: &world.house_alliances,
                fog: &world.fog,
                resolved_terrain: world.map.resolved_terrain.as_ref(),
                entities: &world.substrate.entities,
                sound_events: &world.sound_events,
                super_weapons: &world.super_weapons,
            };
            receiver_tail_stages::damage_text(
                ctx,
                run,
                event,
                &health,
                target.receiver_warhead,
                current_tick,
                rules,
            );
        }
        if rules.phobos()
            && event.attacker_id != RAD_NO_ATTACKER
            && let Some(damage) = health.object_packet
            && damage > 0
        {
            world.apply_attach_effect_reflect_damage(
                event.target_id,
                event.attacker_id,
                event.source_house,
                event.warhead_ref,
                damage,
                rules,
                overlay_registry,
                run.effects(),
            );
            let mut ctx = receiver_tail_stages::ReflectBookkeepingCtx {
                entities: &mut world.substrate.entities,
                interner: &world.interner,
                house_alliances: &world.house_alliances,
                houses: &world.houses,
            };
            receiver_tail_stages::record_reflected_attach_damage(
                &mut ctx,
                event,
                event.target_id,
                rules,
            );
        }
        {
            let mut ctx = receiver_tail_stages::AngerPostMortemCtx {
                houses: &mut world.houses,
                house_alliances: &world.house_alliances,
                interner: &world.interner,
                session: &world.session,
                resolved_terrain: world.map.resolved_terrain.as_ref(),
                entities: &mut world.substrate.entities,
            };
            receiver_tail_stages::apply_house_threat_update(
                &mut ctx,
                death,
                &mut health,
                event.target_id,
                rules,
            );
        }
        // Object Tags, Kill and Destroy have already returned, followed by
        // the immediate live-owner House anger update at Techno701E68.
        if rules.kratos() {
            world.apply_kratos_ae_hit(event.target_id, rules);
            if health.entered_techno_death && health.postmortem_candidate.is_none() {
                world.apply_kratos_ae_death(event.target_id, rules, run.effects());
            }
        }
        let survived_postmortem = {
            let mut ctx = receiver_tail_stages::AngerPostMortemCtx {
                houses: &mut world.houses,
                house_alliances: &world.house_alliances,
                interner: &world.interner,
                session: &world.session,
                resolved_terrain: world.map.resolved_terrain.as_ref(),
                entities: &mut world.substrate.entities,
            };
            receiver_tail_stages::restore_postmortem(
                &mut ctx,
                death,
                &mut health,
                event.target_id,
                current_tick,
            )
        };
        if !survived_postmortem {
            break 'receiver;
        }
        building_art_refresh = health
            .building_entry_frame
            .map(|frame| (health.state, frame));
        if starts_berserk {
            // The class setter: Infantry's (`0x0051B1F0`) also resets its
            // action and path head.
            let _ = world.assign_target_represented(target.target_id, None, rules, run.effects());
            let mission = if rules.phobos() {
                // Phobos replaces the stock six-byte push Hunt / QueueMission
                // at `0x701DAE` (`Ext/Techno/Hooks.ReceiveDamage.cpp:543-553`)
                // with `SetDestination(NULL, false)` (vt+0x480 mode 0, which
                // keeps the NavQueue) and `QueueMission(BerzerkMission, false)`.
                let _ = world.assign_destination_keeping_queue(
                    target.target_id,
                    None,
                    rules,
                    run.effects(),
                );
                rules.phobos_globals.berzerk_mission
            } else {
                MissionType::Hunt
            };
            let _ = world.mission_queue_exact(
                target.target_id,
                MissionId::from_known(mission),
                0,
                world.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
        let protected_techno_response = {
            let mut ctx = receiver_tail_stages::DamageFeedbackCtx {
                entities: &world.substrate.entities,
                interner: &world.interner,
                session: &world.session,
                houses: &world.houses,
                house_alliances: &world.house_alliances,
                fog: &world.fog,
                resolved_terrain: world.map.resolved_terrain.as_ref(),
                sound_events: &mut world.sound_events,
                super_weapons: &world.super_weapons,
                main_rng: &mut world.main_rng,
            };
            receiver_tail_stages::damage_feedback_and_protected_response(
                &mut ctx,
                run,
                event,
                &health,
                target.nonprovocative,
                sound_enabled,
                rules,
            )
        };
        if protected_techno_response {
            world.respond_to_base_attack(
                rules,
                BaseDefenseResponseCallSite::ProtectedTechno,
                event.target_id,
                event.attacker_id,
            );
            if !world.substrate.call_follow_ups.is_empty() {
                world.apply_call_follow_ups(rules, run.effects());
            }
        }
        if rules.ares() {
            let current_damage = caller_damage.read(&world.voxel_type_damage, rules);
            {
                let mut ctx = receiver_tail_stages::AresAftermathCtx {
                    substrate: &mut world.substrate,
                    interner: &world.interner,
                    session: &world.session,
                    scenario_rng: &mut world.scenario_rng,
                    fog: &world.fog,
                    house_alliances: &world.house_alliances,
                    houses: &world.houses,
                    map: &world.map,
                };
                receiver_tail_stages::ares_aftermath(
                    &mut ctx,
                    event,
                    health.state,
                    shield.ares_initially_positive,
                    current_damage,
                    rules,
                    overlay_registry.is_some(),
                );
            }
            world.apply_call_follow_ups(rules, run.effects());
        }
        {
            let mut ctx = receiver_tail_stages::UncloakLatchCtx {
                substrate: &mut world.substrate,
                interner: &world.interner,
                sound_events: &mut world.sound_events,
            };
            receiver_tail_stages::uncloak_and_latch(
                &mut ctx,
                event,
                &health,
                target.receiver_warhead,
                current_tick,
                sound_enabled,
                rules,
            );
        }
        {
            let mut ctx = receiver_tail_stages::DamageSmokeCtx {
                receiver_fixture: &world.receiver_fixture,
                substrate: &mut world.substrate,
                interner: &mut world.interner,
                terrain_objects: &mut world.terrain_objects,
                scenario_rng: &mut world.scenario_rng,
                native_unique_ids: &mut world.native_unique_ids,
                lifecycle_test_events: &mut world.lifecycle_test_events,
                projectiles: &mut world.projectiles,
                effect_anims: &world.effect_anims,
                map: &world.map,
                alpha_shapes: &mut world.alpha_shapes,
            };
            receiver_tail_stages::maintain_damage_smoke(&mut ctx, event, &health, rules);
        }
        if health.healing_only {
            break 'receiver;
        }
        if health.synchronous_retaliation {
            let request = {
                let ctx = receiver_tail_stages::RetaliationAskCtx {
                    substrate: &world.substrate,
                    bombs: &world.bombs,
                    interner: &world.interner,
                    terrain_objects: &world.terrain_objects,
                    session: &world.session,
                    fog: &world.fog,
                    house_alliances: &world.house_alliances,
                    active_wave_links: &world.active_wave_links,
                    team_script_vm: &*world.team_script_vm,
                    houses: &world.houses,
                    map: &world.map,
                    power_states: &world.power_states,
                    trigger_runtime: &world.trigger_runtime,
                };
                receiver_tail_stages::retaliation_request(
                    &ctx,
                    death,
                    event,
                    target.attacker_id,
                    target.nonprovocative,
                    rules,
                )
            };
            let mut wasm_retaliate = None;
            let retaliates = request.attacker_id != RAD_NO_ATTACKER && {
                wasm_retaliate = request.ask.and_then(|ask| world.decide(rules, ask).answer);
                wasm_retaliate.map_or(request.native, |answer| answer == 1)
            };
            let action = {
                let mut ctx = receiver_tail_stages::RetaliationActionCtx {
                    substrate: &mut world.substrate,
                    bombs: &world.bombs,
                    interner: &world.interner,
                    terrain_objects: &world.terrain_objects,
                    session: &world.session,
                    fog: &world.fog,
                    house_alliances: &world.house_alliances,
                    active_wave_links: &world.active_wave_links,
                    houses: &world.houses,
                    map: &world.map,
                    power_states: &world.power_states,
                };
                receiver_tail_stages::resolve_retaliation_action(
                    &mut ctx,
                    event.target_id,
                    request.attacker_id,
                    retaliates,
                    wasm_retaliate == Some(0),
                    rules,
                )
            };
            match action {
                crate::sim::combat::combat_targeting::RetaliationAction::None => {}
                crate::sim::combat::combat_targeting::RetaliationAction::OverrideMission => {
                    world.override_mission_on_damage_response(
                        event.target_id,
                        request.attacker_id,
                        rules,
                    );
                    world.apply_call_follow_ups(rules, run.effects());
                }
                crate::sim::combat::combat_targeting::RetaliationAction::SlaveMinerTargetQueued => {
                    world.apply_call_follow_ups(rules, run.effects());
                    crate::sim::combat::combat_targeting::mark_slave_miner_return_fire_acquired(
                        &mut world.substrate.entities,
                        event.target_id,
                        request.attacker_id,
                    );
                }
            }
            let retaliation = if retaliates {
                DamageRetaliation::Accepted
            } else {
                DamageRetaliation::Refused
            };
            // The scatter's own admission only reads.
            if !entity_phases::prevents_scatter(rules, target.receiver_warhead) {
                {
                    let mut ctx = receiver_tail_stages::ScatterCtx {
                        substrate: &mut world.substrate,
                        interner: &world.interner,
                        session: &world.session,
                        houses: &world.houses,
                    };
                    receiver_tail_stages::receive_damage_scatter_stage(
                        &mut ctx,
                        event.target_id,
                        retaliation,
                        rules,
                    );
                }
                world.apply_call_follow_ups(rules, run.effects());
            }
        }
        let foot_already_lost = rules.phobos()
            && world
                .substrate
                .entities
                .get(event.target_id)
                .is_some_and(entity_phases::foot_already_lost);
        if rules.phobos()
            && health.object_packet.is_some()
            && let Some(warhead) = world.interner.warhead_type(event.warhead_ref, rules)
        {
            let spec = KillWeaponSpec {
                target_weapon: warhead.kill_weapon.clone(),
                on_firer_weapon: warhead.kill_weapon_on_firer.clone(),
                target_house: warhead.kill_weapon_affects_house,
                on_firer_house: warhead.kill_weapon_on_firer_affects_house,
                target_allowed: warhead.kill_weapon_affects_target,
                on_firer_allowed: warhead.kill_weapon_on_firer_affects_target,
            };
            if spec.target_weapon.is_some() || spec.on_firer_weapon.is_some() {
                let shots = plan_kill_weapon_shots(
                    &world.substrate.entities,
                    &world.interner,
                    &world.houses,
                    &world.house_alliances,
                    world.map.resolved_terrain.as_ref(),
                    event,
                    &spec,
                    rules,
                );
                for shot in shots {
                    let cell = (
                        crate::util::lepton::lepton_to_cell(shot.impact.x)
                            .clamp(i32::from(i16::MIN), i32::from(i16::MAX))
                            as i16,
                        crate::util::lepton::lepton_to_cell(shot.impact.y)
                            .clamp(i32::from(i16::MIN), i32::from(i16::MAX))
                            as i16,
                    );
                    world.detonate_weapon_at_cell(
                        rules,
                        overlay_registry,
                        crate::sim::world::InPlaceDetonation {
                            weapon: Some(shot.weapon),
                            warhead: None,
                            cell,
                            target: Some(shot.target_id),
                            source: shot.source_id,
                            firing_house: shot.firing_house,
                            damage: None,
                            impact: Some(shot.impact),
                        },
                        run.effects(),
                    );
                }
            }
        }
        if health.entered_techno_death {
            let fatal_category = health.fatal_category;
            let c4_alarm_ran = {
                let mut ctx = receiver_tail_stages::C4AlarmCtx {
                    substrate: &mut world.substrate,
                    interner: &mut world.interner,
                    terrain_objects: &world.terrain_objects,
                    session: &world.session,
                    fog: &world.fog,
                    house_alliances: &world.house_alliances,
                    sound_events: &mut world.sound_events,
                    houses: &world.houses,
                    resolved_terrain: world.map.resolved_terrain.as_ref(),
                    super_weapons: &world.super_weapons,
                };
                receiver_tail_stages::building_c4_alarm_stage(&mut ctx, run, event, &health, rules)
            };
            if c4_alarm_ran {
                world.apply_call_follow_ups(rules, run.effects());
            }
            if !foot_already_lost {
                let mut ctx = receiver_tail_stages::BunkerReleaseCtx {
                    object_placement_scope_depth: world.object_placement_scope_depth(),
                    substrate: &mut world.substrate,
                    interner: &mut world.interner,
                    building_upgrade_art_names: &world.building_upgrade_art_names,
                    terrain_objects: &mut world.terrain_objects,
                    ore_growth_config: &world.ore_growth_config,
                    ore_growth_state: &mut world.ore_growth_state,
                    session: &world.session,
                    scenario_rng: &mut world.scenario_rng,
                    native_unique_ids: &mut world.native_unique_ids,
                    fog: &mut world.fog,
                    house_alliances: &world.house_alliances,
                    lifecycle_test_events: &mut world.lifecycle_test_events,
                    sound_events: &mut world.sound_events,
                    projectiles: &mut world.projectiles,
                    waves: &mut world.waves,
                    bunker_wall_events: &mut world.bunker_wall_events,
                    houses: &world.houses,
                    expiry_listeners: &mut world.expiry_listeners,
                    map: &mut world.map,
                    dirty_cells: &mut world.dirty_cells,
                    power_states: &world.power_states,
                    ares_tunnels: &world.ares_tunnels,
                    alpha_shapes: &mut world.alpha_shapes,
                };
                receiver_tail_stages::bunker_release_on_death(
                    &mut ctx,
                    event,
                    fatal_category,
                    rules,
                );
            }
            let mut nested = handle_death(
                world,
                run,
                &[event.target_id],
                std::slice::from_ref(event),
                rules,
                overlay_registry,
                entry.building_contacts.as_deref(),
                foot_already_lost,
            );
            under_attack_events.append(&mut nested.under_attack_events);
            if foot_already_lost {
                death.append(nested);
                break 'receiver;
            }
            let postlude_plan = {
                let ctx = receiver_tail_stages::DeathPostludeCtx {
                    entities: &world.substrate.entities,
                    session: &world.session,
                    receiver_fixture: &world.receiver_fixture,
                };
                receiver_tail_stages::death_postlude_plan(&ctx, event.target_id, fatal_category)
            };
            if postlude_plan.apply_fatal {
                world.apply_fatal_lifecycle_stage(
                    rules,
                    FatalLifecycleStage::AfterDeathEffects,
                    event.target_id,
                    fatal_category,
                    crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
                );
            }
            if postlude_plan.retain_dead {
                nested
                    .immediate_uninit_ids
                    .retain(|&dead_id| dead_id != event.target_id);
            }
            death.append(nested);
        }
        if foot_already_lost {
            break 'receiver;
        }
        {
            let mut ctx = receiver_tail_stages::BuildingHitFeedbackCtx {
                playfield_bounds: world.playfield_bounds(),
                playfield_size_height: world.playfield_size_height(),
                object_placement_scope_depth: world.object_placement_scope_depth(),
                substrate: &mut world.substrate,
                interner: &mut world.interner,
                terrain_objects: &mut world.terrain_objects,
                ore_growth_config: &world.ore_growth_config,
                ore_growth_state: &mut world.ore_growth_state,
                session: &world.session,
                scenario_rng: &mut world.scenario_rng,
                native_unique_ids: &mut world.native_unique_ids,
                lifecycle_test_events: &mut world.lifecycle_test_events,
                sound_events: &mut world.sound_events,
                projectiles: &mut world.projectiles,
                map: &mut world.map,
                dirty_cells: &mut world.dirty_cells,
                alpha_shapes: &mut world.alpha_shapes,
                houses: &world.houses,
                fog: &world.fog,
                house_alliances: &world.house_alliances,
                super_weapons: &world.super_weapons,
            };
            receiver_tail_stages::building_hit_feedback(
                &mut ctx,
                run,
                event,
                health.state,
                sound_enabled,
                entry.building_foundation.as_ref(),
                rules,
            );
        }
        {
            let ctx = receiver_tail_stages::TeamDamageCtx {
                team_script_vm: &*world.team_script_vm,
                entities: &world.substrate.entities,
            };
            if receiver_tail_stages::should_report_team_damage(
                &ctx,
                event,
                health.state,
                target.nonprovocative,
            ) {
                world.team_took_damage(
                    event.target_id,
                    Some(event.attacker_id),
                    rules,
                    overlay_registry,
                );
            }
        }
        let foot_start = {
            let ctx = receiver_tail_stages::FootTailStartCtx {
                entities: &world.substrate.entities,
                team_script_vm: &*world.team_script_vm,
            };
            receiver_tail_stages::foot_tail_start(&ctx, event, &health, event.attacker_id, rules)
        };
        if let Some(start) = foot_start {
            if start.enter_idle {
                crate::sim::world::enter_idle_mode(
                    world,
                    event.target_id,
                    rules,
                    overlay_registry,
                    run.effects(),
                );
            }
            let decision = {
                let mut ctx = receiver_tail_stages::FootTailMidCtx {
                    entities: &mut world.substrate.entities,
                    interner: &world.interner,
                    session: &world.session,
                    houses: &world.houses,
                };
                receiver_tail_stages::foot_tail_after_idle(&mut ctx, event, &start, rules)
            };
            if let Some(source) = decision.scatter_source
                && let Err(cause) = world.infantry_scatter_from(
                    event.target_id,
                    source,
                    ScatterFlags::new(false, false),
                    rules,
                    overlay_registry,
                    run.effects(),
                )
            {
                log::debug!(
                    "damaged infantry {} did not scatter from its source: {cause}",
                    event.target_id
                );
            }
            {
                let mut ctx = receiver_tail_stages::FootTailPostCtx {
                    entities: &mut world.substrate.entities,
                    interner: &world.interner,
                    session: &world.session,
                    fog: &world.fog,
                    house_alliances: &world.house_alliances,
                    sound_events: &mut world.sound_events,
                    houses: &world.houses,
                    resolved_terrain: world.map.resolved_terrain.as_ref(),
                    super_weapons: &world.super_weapons,
                };
                receiver_tail_stages::foot_tail_after_scatter(
                    &mut ctx,
                    run,
                    event,
                    &start,
                    &decision,
                    target.receiver_warhead,
                    target.nonprovocative,
                    rules,
                );
            }
        }
        let unit_damage_response_ran = {
            let mut ctx = receiver_tail_stages::UnitDamageResponseCtx {
                playfield_bounds: world.playfield_bounds(),
                playfield_size_height: world.playfield_size_height(),
                substrate: &mut world.substrate,
                interner: &world.interner,
                production: &world.production,
                terrain_objects: &world.terrain_objects,
                session: &world.session,
                fog: &world.fog,
                house_alliances: &world.house_alliances,
                lifecycle_test_events: &mut world.lifecycle_test_events,
                team_script_vm: &*world.team_script_vm,
                houses: &world.houses,
                map: &world.map,
                ares_tunnels: &world.ares_tunnels,
            };
            receiver_tail_stages::computer_unit_damage_response(&mut ctx, event, &health, rules)
        };
        if unit_damage_response_ran && !world.substrate.call_follow_ups.is_empty() {
            world.apply_call_follow_ups(rules, run.effects());
        }
        let will_run_building_response = {
            let ctx = receiver_tail_stages::BuildingResponseCtx {
                entities: &world.substrate.entities,
            };
            receiver_tail_stages::should_run_building_hit_response(&ctx, event, &health)
        };
        if will_run_building_response {
            let _ = world.building_hit_response(
                event.target_id,
                (event.attacker_id != RAD_NO_ATTACKER).then_some(event.attacker_id),
                health.state,
                entity_phases::hit_is_malicious(rules, target.receiver_warhead),
                !target.nonprovocative,
                rules,
                run.effects(),
            );
            if !world.substrate.call_follow_ups.is_empty() {
                world.apply_call_follow_ups(rules, run.effects());
            }
        }
    }
    if let Some((receive_state, entry_frame)) = building_art_refresh {
        finish_building_art_receiver(
            world.object_placement_scope_depth(),
            &mut world.substrate,
            &mut world.interner,
            &world.type_tech_levels,
            &world.building_upgrade_art_names,
            &mut world.terrain_objects,
            &world.ore_growth_config,
            &mut world.ore_growth_state,
            &world.session,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            &mut world.fog,
            &mut world.lifecycle_test_events,
            &mut world.sound_events,
            &mut world.projectiles,
            &mut world.waves,
            &mut world.expiry_listeners,
            &mut world.map.resolved_terrain,
            &world.map.shared_cell_dummy,
            &mut world.map.overlay_grid,
            &mut world.map.smudge_grid,
            &mut world.dirty_cells,
            &world.power_states,
            &mut world.alpha_shapes,
            event.target_id,
            receive_state,
            entry_frame,
            rules,
        );
    }

    caller_damage.read(&world.voxel_type_damage, rules)
}

/// Building442A95 refreshes for nonzero returned result;442B37 independently
/// refreshes if current body frame differs from the entry value. Result5 and
/// cleared ObjectAlive leave before either arm. In particular healing result0
/// must not unconditionally synchronize the retained animation flag.
fn finish_building_art_receiver(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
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
    target_id: u64,
    state: damage::DamageState,
    entry_frame: i32,
    rules: &RuleSet,
) {
    if state == damage::DamageState::AlreadyDead {
        return;
    }
    let Some((target, hot)) = substrate.entities.get_with_hot(target_id) else {
        return;
    };
    if !hot.status().is_object_alive() {
        return;
    }
    let Some(object) = interner.object_type(target.type_ref(), rules) else {
        return;
    };
    if state != damage::DamageState::Unaffected
        || crate::sim::building_art::receiver_body_frame(
            target,
            hot.health(),
            hot.mission(),
            object,
            rules,
            type_tech_levels.get(object),
        ) != entry_frame
    {
        refresh_building_damage_state(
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
            target_id,
            rules,
        );
    }
}

/// The killing ReceiveDamage call's attacker (its fourth argument), when it
/// names an object.
pub(super) fn killing_attacker(
    entities: &EntityStore,
    damage_events: &[EntityDamageEvent],
    dead_id: u64,
) -> Option<u64> {
    damage_events
        .iter()
        .rfind(|event| event.target_id == dead_id)
        .map(|event| event.attacker_id)
        .filter(|&attacker| {
            attacker != crate::sim::combat::RAD_NO_ATTACKER && entities.contains(attacker)
        })
}

/// What a special arm of `BulletClass::DetonateAtCoord` reads as its target:
/// the bullet's `+0x10C`, which is an object, a cell (a real one or the dummy
/// cell) or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpecialArmTarget {
    Object(u64),
    Cell,
    None,
}

/// The special arm of `BulletClass::DetonateAtCoord @ 0x004690B0`
/// (`0x0046920B..0x00469A3D`) the warhead's flags selected, for both
/// deliveries: visible and `Inviso=` bullets both enter when their AI
/// admits detonation; Inviso placement does not bypass the Arm-gated fuse.
///
/// Whatever the arm does, it claims the impact: every arm, its internal
/// refusals included, leaves by `JMP 0x00469AA4`, and `Apply_area_damage`
/// (`0x00469A83`) and `SpawnShrapnel` are reachable only from the final else
/// at `0x00469A3F`. So the caller runs neither, and runs the shared tail below
/// `LAB_00469AA4` after this returns. `owner` is the bullet's `+0xB0`.
///
/// DirectRocker (`0x0046978E`) remains unported; its admitted arm claims the
/// impact without an effect. Airstrike delegates to the manager lifecycle.
fn run_special_detonation_arm(
    world: &mut Simulation,
    rules: &RuleSet,
    action: SpecialDetonationAction,
    detonation: &ProjectileDetonation,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let owner = detonation.source_id;
    let target = match detonation.target {
        ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => {
            SpecialArmTarget::Object(id)
        }
        ProjectileTarget::Cell { .. } | ProjectileTarget::DummyCell => SpecialArmTarget::Cell,
        ProjectileTarget::None => SpecialArmTarget::None,
    };
    let object = match target {
        SpecialArmTarget::Object(id) => Some(id),
        SpecialArmTarget::Cell | SpecialArmTarget::None => None,
    };
    match action {
        SpecialDetonationAction::OrdinaryDamage => {
            debug_assert!(false, "the ordinary arm is its caller's");
        }
        SpecialDetonationAction::Parasite => {
            // 0x004693DD..0x0046941E: no bullet Owner (+0xB0) -> nothing;
            // otherwise Owner->ParasiteImUsing->AttachTo(Target if FootClass).
            // The impact point is not consulted.
            if world.substrate.entities.is_object_alive(owner) {
                let victim = object.filter(|&id| {
                    world
                        .substrate
                        .entities
                        .get_if_object_alive(id)
                        .is_some_and(|target| {
                            matches!(
                                target.category(),
                                EntityCategory::Unit
                                    | EntityCategory::Infantry
                                    | EntityCategory::Aircraft
                            )
                        })
                });
                world.parasite_attach(owner, victim, rules, effects);
            }
        }
        SpecialDetonationAction::MindControl => {
            world.mind_control_detonation(*detonation, rules, overlay_registry, effects);
        }
        SpecialDetonationAction::Temporal => {
            let target = match target {
                SpecialArmTarget::Object(id) => {
                    crate::sim::temporal::TemporalShotTarget::Object(id)
                }
                SpecialArmTarget::Cell => crate::sim::temporal::TemporalShotTarget::Cell,
                SpecialArmTarget::None => crate::sim::temporal::TemporalShotTarget::None,
            };
            world.temporal_detonation(owner, target, rules, overlay_registry, effects);
        }
        SpecialDetonationAction::IvanBomb => {
            // Only an explicit ice target plants on the sheet. Object shots
            // keep their carrier, including a tank standing on the ice.
            if let ProjectileTarget::Cell { rx, ry } = detonation.target
                && detonation.payload.ice_charge_cell() == Some((rx, ry))
                && crate::sim::world::ice::plant_ice_charge(
                    &mut world.map,
                    &world.substrate.entities,
                    &world.interner,
                    &mut world.sound_events,
                    world.session.binary_frame(),
                    owner,
                    (rx, ry),
                    detonation.payload.installed_weapon(),
                    rules,
                )
            {
                return;
            }
            // Ares replaces the arm (hook 0x46934D, Ares.dll 10056AF0).
            if rules.ares() {
                ares_ivan_bomb_detonation(
                    &mut world.substrate,
                    &world.interner,
                    &world.houses,
                    &world.terrain_objects,
                    &world.house_alliances,
                    &mut world.sound_events,
                    world.map.resolved_terrain.as_ref(),
                    &mut world.bombs,
                    world.session.binary_frame(),
                    detonation,
                    rules,
                );
            } else {
                // 0x00469343..0x00469375: the bullet's owner plants on a Techno.
                bomb_attach(
                    &mut world.substrate,
                    &world.interner,
                    &world.houses,
                    &world.house_alliances,
                    &mut world.sound_events,
                    world.map.resolved_terrain.as_ref(),
                    &mut world.bombs,
                    world.session.binary_frame(),
                    owner,
                    object,
                    None,
                    rules,
                );
            }
        }
        SpecialDetonationAction::BombDisarm => {
            // 0x004699C4..0x004699FE: a bombed Object target is defused.
            if let Some(id) = object {
                world.bombs.defuse(&mut world.sound_events, id);
            }
        }
        SpecialDetonationAction::NukeMaker => {
            nuke_maker(
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &mut world.native_unique_ids,
                &world.projectiles,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                rules,
                detonation,
            );
            world.apply_call_follow_ups(rules, effects);
        }
        SpecialDetonationAction::MakesDisguise => {
            // 0x00469A03..0x00469A2A: no bullet Owner (+0xB0) -> nothing;
            // otherwise Owner->DisguiseAs(Target) through vt+0x46C.
            if world.substrate.entities.is_object_alive(owner) {
                disguise_as(
                    &mut world.substrate.entities,
                    &world.interner,
                    &world.session,
                    &world.houses,
                    owner,
                    object,
                    !matches!(target, SpecialArmTarget::None),
                    rules,
                );
            }
        }
        SpecialDetonationAction::Locomotor => {
            // 0x004694CB..0x00469700: the bullet's strength (+0x6C) and the
            // warhead's Locomotor= class (+0x15C).
            let Some(warhead) = world
                .interner
                .warhead_type(detonation.payload.warhead, rules)
            else {
                return;
            };
            let target = match target {
                SpecialArmTarget::Object(id) => {
                    crate::sim::locomotor_lift::LocomotorShotTarget::Object(id)
                }
                SpecialArmTarget::Cell => crate::sim::locomotor_lift::LocomotorShotTarget::Cell,
                SpecialArmTarget::None => crate::sim::locomotor_lift::LocomotorShotTarget::None,
            };
            let jumpjet_override = warhead.jumpjet_override;
            world.locomotor_detonation(
                owner,
                target,
                detonation.payload.base_damage,
                warhead.locomotor,
                &jumpjet_override,
                rules,
                overlay_registry,
                effects,
            );
        }
        SpecialDetonationAction::ElectricAssault => {
            world
                .substrate
                .electric_assault_detonation(owner, object, rules.ares());
        }
        SpecialDetonationAction::Airstrike => {
            world.airstrike_detonation(owner, object, rules, effects);
        }
        SpecialDetonationAction::DirectRocker => {
            log::debug!(
                "special detonation {action:?} from {owner} claimed with its body unported; \
                 shrapnel and area damage suppressed, the shared tail still runs"
            );
        }
    }
}

/// `BulletClass::NukeMaker @ 0x0046B310` (Ghidra `SpawnDownwardNuke`), the
/// arm of a `NukeMaker=` warhead (`0x00469A2C`): the nuclear missile's
/// falling warhead. A bullet of the `NukePayload` weapon (the literal at
/// `0x0081AFA0`, `0x0046B371`) is built with that weapon's BulletType,
/// damage, warhead and speed (`BulletClass::Construct @ 0x004664C0`), the
/// detonating bullet's target and owner, bright, and given the weapon
/// (`+0x130`). It falls from the GetCoords of the cell under the target's
/// GetCoords (`0x0046B32E..0x0046B36C`), raised by the detonating weapon's
/// BulletType's `DetonationAltitude=` (`+0x2BC`, `0x0046B459`), straight
/// down ([`missile_launch_velocity`] at -1.0).
///
/// Native dereferences a missing target, NukePayload weapon or warhead; VERA
/// drops nothing then.
///
/// [`missile_launch_velocity`]: crate::sim::projectile::launch::missile_launch_velocity
fn nuke_maker(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    projectiles: &ProjectileStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
) {
    /// `[0x007E4900]` = -1.0.
    const FALL_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0xbff0_0000_0000_0000);
    let terrain = resolved_terrain;
    let target_coords = match detonation.target {
        ProjectileTarget::Entity(id) => object_get_coords(
            &substrate.entities,
            &substrate.voxel_anims,
            &*terrain_objects,
            resolved_terrain,
            id,
        ),
        ProjectileTarget::Terrain(id) => terrain_objects
            .objects()
            .get(&id)
            .map(|tree| tree.world_coord()),
        ProjectileTarget::Cell { rx, ry } => {
            Some(crate::sim::projectile::cell_ground_coord(terrain, rx, ry))
        }
        ProjectileTarget::DummyCell => Some(crate::sim::projectile::dummy_cell_ground_coord(
            &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
        )),
        ProjectileTarget::None => None,
    };
    let altitude = detonation
        .payload
        .installed_weapon()
        .and_then(|weapon| interner.weapon_type(weapon, rules))
        .and_then(|weapon| rules.weapon_projectile(weapon))
        .map_or(0, |projectile| projectile.detonation_altitude);
    let weapon = rules.weapon(NUKE_PAYLOAD_WEAPON);
    let warhead = weapon.and_then(|weapon| rules.weapon_warhead(weapon));
    let damage = weapon.map_or(0, |weapon| weapon.damage);
    // Ares hook 46B371 (10036880): a superweapon's falling nuke takes that
    // type's `Nuke.Payload` (its speed and BulletType) with its GetDamage
    // and GetWarhead; without a payload it logs and keeps NukePayload.
    let nuke_sw = rules.ares().then(|| {
        projectiles
            .get(detonation.projectile_id)
            .and_then(|bullet| bullet.ares_nuke_sw())
    });
    let (weapon, warhead, damage) = match nuke_sw
        .flatten()
        .and_then(|sw| rules.super_weapon(interner.resolve(sw)))
        .and_then(|sw| crate::sim::superweapon::nuke::ares_payload_hit(rules, sw))
    {
        Some((payload, payload_warhead, payload_damage)) => {
            (Some(payload), payload_warhead, payload_damage)
        }
        None => (weapon, warhead, damage),
    };
    let (Some(target_coords), Some(weapon), Some(warhead)) = (target_coords, weapon, warhead)
    else {
        return;
    };
    let (rx, ry) = (
        (target_coords.x / 256) as u16,
        (target_coords.y / 256) as u16,
    );
    let ground = crate::sim::projectile::cell_ground_coord(terrain, rx, ry);
    let origin = ProjectileCoord::new(ground.x, ground.y, ground.z.wrapping_add(altitude));
    let bullet_id = substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    let velocity = crate::sim::projectile::launch::missile_launch_velocity(FALL_SCALE);
    let payload = ProjectilePayload::new(
        damage,
        interner.intern(&warhead.id),
        weapon
            .projectile
            .as_deref()
            .map(|name| interner.intern(name)),
        true,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    if let Some(bullet) = super::FiredBullet::launched(
        &substrate.entities,
        &*interner,
        &*terrain_objects,
        resolved_terrain,
        shared_cell_dummy,
        rules,
        native_unique_id,
        detonation.source_id,
        detonation.target,
        payload,
        weapon.speed,
        origin,
        velocity,
    ) {
        // Hook 46B423 (10036930): the falling nuke keeps the superweapon
        // type, from before its Fire. The Fire is left for the world caller.
        let bullet = bullet.with_ares_nuke_sw(nuke_sw.flatten());
        substrate
            .call_follow_ups
            .admit_bullet(&mut *interner, weapon, bullet_id, bullet);
    }
}

/// The weapon NukeMaker drops, named by the literal `0x0081AFA0`.
pub(crate) const NUKE_PAYLOAD_WEAPON: &str = "NukePayload";

/// Snapshot the native primary-cell wall branch before its receiver collection
/// mutates the overlay. Its return skips the bridge tail even if the wall dies.
pub(crate) fn area_routes_to_wall(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
    warhead: &WarheadType,
) -> bool {
    let (Some(grid), Some(registry)) = (overlays, overlay_registry) else {
        return false;
    };
    let overlay_id = if let Some(terrain) = resolved_terrain {
        //489342 retains the primary CellClass, including fixed512 aliases
        //and the live Dummy. Its overlay, not a rectangular requested key,
        //decides whether this call skips its later bridge continuation.
        let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let identity = query.lookup((cell.0 as i16, cell.1 as i16));
        match identity {
            crate::map::cell_index::NativeCellIdentity::Real(_) => {
                let (rx, ry) = query.coord(identity);
                grid.cell(rx as u16, ry as u16).overlay_id
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => {
                crate::rules::overlay_types::OverlayId::try_from(query.dummy_overlay_identity())
                    .ok()
            }
        }
    } else {
        // Mapless focused hosts have only their supplied rectangular grid.
        grid.cell(cell.0, cell.1).overlay_id
    };
    overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.wall && super::combat_aoe::warhead_damages_wall(warhead, flags))
}

/// Apply_area_damage489B49..48A479 (original gamemd.exe). After synchronous
/// receivers: rocker, bridge, Overlay.Explodes, then ordinary WH.Particle.
/// The original arguments and selected layer survive every nested callback.
fn continue_area_damage(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    context: AreaDamageContinuation<'_>,
    area_result: AreaDamageResult,
    pings: &mut Vec<UnderAttackEvent>,
) -> DeathEffects {
    let mut death = DeathEffects::default();
    if !context.entered || area_result == AreaDamageResult::IronCurtain {
        return death;
    }
    area_rocker::apply(
        &world.substrate.occupancy,
        &mut world.substrate.entities,
        &world.interner,
        world.map.resolved_terrain.as_ref(),
        &world.map.shared_cell_dummy,
        world.session.binary_frame(),
        rules,
        context.warhead,
        area_rocker::AreaRockerInput {
            impact: context.impact,
            cell: context.cell,
            damage: context.damage,
            source_id: context.source_id,
            list_layer: context.object_list_layer,
        },
    );
    //489EA4 re-looks up the decoded packed impact Cell, before the bridge
    //callbacks. Retain this allocation, including the shared Dummy; do not
    //replace it with the earlier489342 Cell or a post-bridge lookup.
    let cell = world.map.resolved_terrain.as_ref().map(|terrain| {
        terrain.native_cell_identity((context.cell.0 as i16, context.cell.1 as i16))
    });
    if !context.routed_wall && context.warhead.wall {
        let event = detonation_phases::area_bridge_event(
            &context,
            context.warhead_ref == world.rule_handles().ion_cannon,
            rules.ares(),
        );
        crate::sim::world::bridge_orchestrator::apply_bridge_damage_events_with_overlay_registry(
            &mut world.substrate.call_follow_ups,
            &world.map,
            std::slice::from_ref(&event),
        );
        // The bridge callbacks run before the Explodes overlay is read.
        world.apply_call_follow_ups(rules, run.effects());
    }
    let coord = crate::sim::anim_class::AnimWorldCoord {
        x: context.impact.x,
        y: context.impact.y,
        z: context.impact.z,
    };
    let position = glam::IVec3::new(coord.x, coord.y, coord.z);
    // Ares 3.0 1002C8E0 (hook 0x48A2D9): an Explodes= overlay also needs the
    // call's damage at or above [General] OverlayExplodeThreshold.
    let threshold_met = !rules.ares()
        || rules
            .ares_tiberium_globals()
            .overlay_explodes(context.damage);
    if let (Some(cell), Some(registry)) = (cell, overlay_registry)
        && threshold_met
        && let Some((rx, ry)) = remove_exploding_overlay(
            world.playfield_bounds(),
            &world.substrate.entities,
            &world.interner,
            &mut world.map,
            &mut world.dirty_cells,
            cell,
            rules,
            registry,
        )
    {
        //AreaDamage48A2C4..48A319 ends with the cleared cell's detach sweep
        //(70D4A0), after remove_exploding_overlay's Recalc and AssignOrphaned.
        world.stop_all_targeting_target(TargetKind::Cell(rx, ry), rules, run.effects());
        //48A34D: loop1/600h/z0/delay0 at the unchanged impact. The shared
        //nullable constructor preserves identity and constructor RNG order.
        if let Err(error) = world.death_animations(rules).debris_anim(
            &mut death.explosion_effects,
            rules.general.barrel_explode.as_deref(),
            coord,
            None,
            None,
            None,
        ) {
            log::warn!("barrel explosion animation did not construct: {error}");
        }
        //48A371: null source, ORIGINAL outer sourceHouse, C4 and affectTib1.
        //Keep the same receiver run across this recursive gameplay chain.
        if let Some(c4) = rules.warhead(&rules.bridge_warheads.c4_name) {
            let reference = world.interner.intern(&c4.id);
            let (nested, _crit_active, _area_result) = apply_area_damage_in_run(
                world,
                run,
                rules,
                overlay_registry,
                context.impact,
                rules.combat_damage.ammo_crate_damage,
                c4,
                true,
                (RAD_NO_ATTACKER, context.source_house, reference),
                None,
                pings,
            );
            death.append(nested);
        }
        //48A38A..48A3D8: ordered trials stop after the FIRST success. The
        //selected Voxel constructor finishes its RNG before the particle trial.
        for name in &rules.general.barrel_debris {
            if world.scenario_rng.next_range_u32_inclusive(0, 99) >= 15 {
                continue;
            }
            if let Some(type_id) = rules.voxel_anim_type_id_by_name(name) {
                let voxel_type = rules.voxel_anim_type(type_id);
                let inline = callbacks_enabled(&world.receiver_fixture);
                if let Err(error) = emit_debris_voxel(
                    &mut world.substrate,
                    &world.interner,
                    &mut world.terrain_objects,
                    &mut world.scenario_rng,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.projectiles,
                    &world.map.resolved_terrain,
                    &mut world.alpha_shapes,
                    type_id,
                    voxel_type,
                    None,
                    position,
                    inline,
                    &mut death.voxel_debris,
                    rules,
                ) {
                    log::warn!("barrel debris did not construct: {error}");
                }
            }
            break;
        }
        //48A3E3..48A41F is separate, even with an empty debris list.
        if world.scenario_rng.next_range_u32_inclusive(0, 99) < 25 {
            detonation_phases::spawn_area_particles(
                &mut world.substrate,
                &world.interner,
                &mut world.terrain_objects,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.projectiles,
                world.map.resolved_terrain.as_ref(),
                &mut world.alpha_shapes,
                rules.general.barrel_particle.as_deref(),
                position,
                None,
                rules,
            );
        }
    }
    // VERA terrain deformation: Firestorm rolled its dent after the Explodes
    // branch (Firestorm 2.0 0x46006B).
    roll_terrain_deformation(
        world.playfield_bounds(),
        world.playfield_size_height(),
        world.object_placement_scope_depth(),
        &mut world.substrate,
        &world.interner,
        &world.building_upgrade_art_names,
        &world.terrain_objects,
        &world.session,
        &mut world.scenario_rng,
        &world.fog,
        &mut world.lifecycle_test_events,
        &mut world.lighting_sources,
        &mut world.houses,
        &mut world.map,
        &mut world.dirty_cells,
        &mut world.power_states,
        &world.trigger_runtime,
        rules,
        context.warhead,
        context.impact,
        context.cell,
        context.damage,
        run.effects(),
    );
    //48A437..48A479 follows both the bridge and Explodes branches. WH.Particle
    //uses the outer sourceHouse and also constructs one immediate child.
    detonation_phases::spawn_area_particles(
        &mut world.substrate,
        &world.interner,
        &mut world.terrain_objects,
        &mut world.scenario_rng,
        &mut world.native_unique_ids,
        &mut world.lifecycle_test_events,
        &mut world.projectiles,
        world.map.resolved_terrain.as_ref(),
        &mut world.alpha_shapes,
        context.warhead.particle_system.as_deref(),
        position,
        context.source_house,
        rules,
    );
    // Firestorm ice: TS Explosion_Damage cracked ice after its particle
    // system (Firestorm 2.0 0x4601b4..0x46024f, docs/en/ts-ice.md). Break_Ice's
    // occupant passes go before Recalc_Ice.
    let ice = explosion_ice(
        &world.substrate.entities,
        &mut world.substrate.call_follow_ups,
        &mut world.scenario_rng,
        &mut world.sound_events,
        &mut world.map,
        world.session.binary_frame(),
        rules,
        context.warhead,
        context.impact,
        context.cell,
    );
    world.apply_call_follow_ups(rules, run.effects());
    if let Some(ice) = ice {
        world.finish_explosion_ice(ice, rules, overlay_registry);
    }
    death
}

/// Installed46920B ->100536E0's local extension-effect coordinate. The
/// original receiver still consumes its unchanged impact argument. Kept here
/// with the single pre-effect owner, using the shared5F6440 distance port.
pub(crate) fn ares_warhead_effect_coordinate(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    detonation: &ProjectileDetonation,
) -> ProjectileCoord {
    //100536E0/10053738..70: the extension effects use a local coordinate.
    //Ares10053660 jumps to the existing planar5F6440 Distance_To, including
    //the target Building's foundation discount. Strict<64 snaps to+48,
    //not Building+A4/TargetCoordOffset. Original damage retains its impact.
    ares_snapped_target(entities, terrain_objects, projectiles, terrain, detonation)
        .and_then(|target| {
            let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            crate::sim::movement::ground_pose::target_get_coords(
                target,
                entities,
                voxel_anims,
                terrain_objects,
                cells.as_ref(),
            )
        })
        .map_or(detonation.impact, |coord| {
            ProjectileCoord::new(coord.x, coord.y, coord.z)
        })
}

/// 100536E0's snap: the bullet's target when it is within 64 leptons of it
/// (`DistanceFrom < 64`), which also gates the abduction and occupant
/// damage there.
fn ares_snapped_target(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    detonation: &ProjectileDetonation,
) -> Option<TargetKind> {
    let target = match detonation.target {
        ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => {
            Some(TargetKind::Entity(id))
        }
        ProjectileTarget::Cell { rx, ry } => Some(TargetKind::Cell(rx, ry)),
        ProjectileTarget::None | ProjectileTarget::DummyCell => None,
    };
    target.filter(|target| {
        object_distance_to(
            detonation.projectile_id,
            target,
            entities,
            terrain_objects,
            projectiles,
            terrain,
        )
        .is_some_and(|distance| distance < 64)
    })
}

/// The warhead trigger refusal shared by the bullet `0x4690D4` gate: health
/// and veterancy thresholds, the neutral filter and `IsInvokerAllowed`.
fn warhead_trigger_refuses(
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    warhead: &WarheadType,
    target: &crate::sim::game_entity::GameEntity,
    target_health: super::Health,
    invoker: Option<u64>,
) -> bool {
    let object = interner.object_type(target.type_ref(), rules);
    if !super::warhead_triggers_allow(
        warhead,
        target,
        target_health,
        object,
        invoker,
        rules.phobos_globals.ignore_invoker_state,
    ) {
        return true;
    }
    !warhead.affects_neutral
        && houses
            .get(&target.owner())
            .is_some_and(|house| house.multiplay_passive())
}

/// Phobos `BulletClass_Logics_NewChecks` (`0x4690D4`,
/// `Ext/Bullet/Hooks.DetonateLogics.cpp:9-41`): a bullet whose type (else the
/// `[CombatDamage]` global, default yes) obeys warhead trigger conditions
/// applies the health, veterancy, neutral and invoker tests to a Techno
/// target; failing any sends the detonation to the impact extras
/// (`GoToExtras 0x469AA4`) without the shake draws or the warhead body.
fn warhead_trigger_skips(
    interner: &crate::sim::intern::StringInterner,
    entities: &EntityStore,
    houses: &Houses,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    warhead: &WarheadType,
) -> bool {
    let obey = detonation
        .payload
        .projectile_type()
        .and_then(|projectile| rules.projectile(interner.resolve(projectile)))
        .and_then(|kind| kind.shrapnel_obey_warhead_trigger_conditions)
        .unwrap_or(
            rules
                .phobos_globals
                .shrapnel_obey_warhead_trigger_conditions,
        );
    if !obey {
        return false;
    }
    let ProjectileTarget::Entity(target_id) = detonation.target else {
        return false;
    };
    let Some((target, core)) = entities.get_with_core(target_id) else {
        return false;
    };
    warhead_trigger_refuses(
        interner,
        houses,
        rules,
        warhead,
        target,
        core.health(),
        (detonation.source_id != 0).then_some(detonation.source_id),
    )
}

/// `BulletClass::DetonateAtCoord @ 0x004690B0` up to its receivers: the
/// radiation site, then the special-warhead chain or, in its final else, the
/// shrapnel (`0x00469A51`) and `Apply_area_damage` (`0x00489280`) records,
/// then its shared continuation. Returns the ordinary area's frozen context, or
/// None for a special arm without Apply_area_damage. The receivers and bridge
/// continuation commit before the anim tail
/// ([`emit_detonation_anim`]), as native's area damage returns before
/// `LAB_00469AA4`.
///
/// The area damage's house (`0x00469A5C..0x00469A75`) is the live bullet
/// owner's current house; with Phobos or Kratos enabled, a bullet whose firer
/// has expired falls back to the retained source house instead of no house.
#[allow(clippy::too_many_arguments)]
fn emit_detonation_receivers<'r>(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    detonation: &ProjectileDetonation,
    warhead: &'r WarheadType,
    trigger_skip: bool,
    out: &mut CombatEmit,
    pings: &mut Vec<UnderAttackEvent>,
) -> (Option<AreaDamageContinuation<'r>>, bool) {
    // Phobos `BulletClass_Logics_NewChecks` (`0x4690D4`) jumps past the whole
    // warhead body—radiation, interceptors, the per-target pass and area
    // damage—straight to the extras (`0x469AA4`).
    if rules.phobos() && trigger_skip {
        return (None, false);
    }
    // Named location: `BulletClass::Detonate @ 0x004690b0`. Radiation is
    // outside and before the exclusive special-effect chain.
    out.effects
        .rad_detonations
        .extend(detonation_phases::radiation_detonation(
            &world.substrate.entities,
            &world.interner,
            &world.projectiles,
            rules,
            detonation,
        ));

    // Installed Ares46920B ->100536E0/10052870 runs after radiation,
    // before the exclusive special/ordinary damage arms (including Damage=0).
    if rules.ares() {
        let coordinate = ares_warhead_effect_coordinate(
            &world.substrate.entities,
            &world.substrate.voxel_anims,
            &world.terrain_objects,
            &world.projectiles,
            world.map.resolved_terrain.as_ref(),
            detonation,
        );
        // 100536E0 raises the ripple first, whatever happens to the target.
        world.ares_apply_ripples([coordinate.x, coordinate.y, coordinate.z], warhead);
        // Parent100536E0 captures OwnerHouse before EMP/tag callbacks. Phobos
        // `WarheadTypeExt::Detonate` uses the live owner's house first and
        // substitutes `FirerHouse` only when the owner is gone; Kratos's
        // 0x469A75 hook likewise falls back to its saved source house only
        // when the live owner house is null. The shared resolver keeps
        // `projectile_id == 0` out of the decision: synthetic animation weapon
        // detonations carry the AnimId here.
        let source_house = detonation_source_house(
            &world.substrate.entities,
            &world.projectiles,
            detonation,
            rules,
        );
        let weapon = detonation
            .payload
            .installed_weapon()
            .and_then(|weapon| world.interner.weapon_type(weapon, rules));
        // The abduction of a snapped bullet whose weapon is not
        // `Abductor.Temporal` (`sim::abduction`): taken, the bullet is
        // neutered and the effects below give way to applyPermaMC.
        let abduction = detonation_phases::abduction_target(
            ares_snapped_target(
                &world.substrate.entities,
                &world.terrain_objects,
                &world.projectiles,
                world.map.resolved_terrain.as_ref(),
                detonation,
            ),
            weapon,
        );
        let abducted = abduction.is_some_and(|(target, weapon)| {
            world.ares_conduct_abduction(
                detonation.source_id,
                target,
                weapon,
                rules,
                overlay_registry,
                run.effects(),
            )
        });
        if abducted {
            world.projectiles.neuter(detonation.projectile_id);
        } else {
            //100536E0 passes the Bullet's WeaponType (+0x130) Damage (+0xA4)
            // to applyIronCurtain, 0 without a WeaponType.
            let weapon_damage = weapon.map_or(0, |weapon| weapon.damage);
            world.apply_ares_iron_curtain_detonation(
                run,
                coordinate,
                source_house,
                warhead,
                weapon_damage,
                rules,
                overlay_registry,
                &mut out.effects,
            );
            world.apply_ares_emp_detonation(
                coordinate,
                Some(detonation.source_id),
                source_house,
                warhead,
                rules,
                run.effects(),
            );
            apply_ares_attach_effect_detonation(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.building_upgrade_art_names,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.expiry_listeners,
                &mut world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                &mut world.map.overlay_grid,
                &mut world.map.smudge_grid,
                &mut world.dirty_cells,
                &world.power_states,
                &mut world.alpha_shapes,
                coordinate,
                source_house,
                warhead,
                rules,
            );
            // applyOccupantDamage, snapped bullets only: a shot that passes
            // through to a garrison's occupant is neutered.
            if ares_snapped_target(
                &world.substrate.entities,
                &world.terrain_objects,
                &world.projectiles,
                world.map.resolved_terrain.as_ref(),
                detonation,
            )
            .is_some()
                && let Some(hit) = detonation_phases::occupant_hit(
                    &mut world.substrate.entities,
                    &world.interner,
                    &world.projectiles,
                    &mut world.scenario_rng,
                    rules,
                    detonation,
                )
            {
                if let Some(event) = hit.damage {
                    // The pings follow the receiver's effects in `effects`, so
                    // they gather apart first.
                    let mut pings = Vec::new();
                    let (death, _) = commit_receiver(
                        world,
                        run,
                        event.into(),
                        rules,
                        overlay_registry,
                        &mut pings,
                    );
                    out.effects.append(death);
                    out.effects.under_attack_events.append(&mut pings);
                } else {
                    detonation_phases::announce_dead_occupant(
                        &world.substrate.entities,
                        &mut world.interner,
                        &world.session,
                        &mut world.sound_events,
                        &world.houses,
                        rules,
                        hit.victim,
                    );
                    // Wasm module exit events (garrison form) before the UnInit.
                    for event in ModuleEvent::garrison_left(hit.building_id, hit.victim, hit.inside)
                    {
                        world.raise_module_event(rules, run.effects(), event);
                    }
                    crate::sim::passenger::garrison_eject::uninit_garrison_passenger_without_exit(
                        &mut world.substrate.entities,
                        &mut world.substrate.call_follow_ups,
                        hit.victim,
                    );
                    world.apply_call_follow_ups(rules, run.effects());
                    refresh_spatial_threat(
                        &mut world.substrate,
                        &world.interner,
                        &world.house_alliances,
                        &mut world.houses,
                        world.map.resolved_terrain.as_ref(),
                        hit.building_id,
                        rules,
                    );
                }
                detonation_phases::settle_hit_garrison(
                    &mut world.substrate.entities,
                    &mut world.substrate.call_follow_ups,
                    &world.houses,
                    hit.building_id,
                );
                world.apply_call_follow_ups(rules, run.effects());
                world.projectiles.neuter(detonation.projectile_id);
            }
        }
        //10053851 reads the Bullet's live Target (+0x10C) after the effects;
        // a permanent capture (TechnoExt::ApplyPermaMC answering true) returns
        // 0x469AA4 past every vanilla arm.
        let target = match world.projectiles.current_detonation(*detonation).target {
            ProjectileTarget::Entity(id) => Some(id),
            _ => None,
        };
        if let Some((target, house)) = ares_perma_mc_detonation_target(
            &world.substrate.entities,
            target,
            source_house,
            warhead,
        ) {
            let silent = warhead
                .remove_mind_control_silent
                .unwrap_or(rules.mind_control.mind_control_permanent_replace_silent);
            if world.ares_apply_perma_mc(
                target,
                house,
                silent,
                rules,
                overlay_registry,
                run.effects(),
            ) {
                return (None, false);
            }
        }
    }

    let special_action = projectile_special_detonation_action(
        SpecialDetonationFlags::of(warhead),
        detonation_phases::special_detonation_target(&world.substrate.entities, detonation.target),
    );

    // Native ownership: only the final else at `0x00469a3f` runs
    // `BulletClass::SpawnShrapnel @ 0x0046a310` and
    // `Apply_area_damage @ 0x00489280`, so an arm that claims the impact
    // shadows both — including an arm whose effect body VERA has not ported,
    // because native's own bail-outs (e.g. `0x00469235`) shadow them too.
    // What an arm never shadows is the shared tail below `LAB_00469AA4`: every
    // arm reaches the explosion anim and its smudge. The RESIDUAL list for the
    // unported effect bodies lives on `SpecialDetonationAction`.
    match special_action {
        SpecialDetonationAction::OrdinaryDamage => {
            emit_projectile_shrapnel(
                world,
                rules,
                detonation,
                bullet_location(&world.projectiles, detonation).0,
            );

            let current = world.projectiles.current_detonation(*detonation);
            let detonation = &current;

            // Firestorm 2.0 `BulletClass::Detonate` 0x004465B0: a Webby
            // warhead webs the cells around it instead of calling
            // `Explosion_Damage` (0x00446632..0x0044663A); the anim tail
            // (0x00446856) still follows.
            if let Some(web) = warhead.webby() {
                web_burst::commit_web_burst(
                    world,
                    run,
                    rules,
                    overlay_registry,
                    detonation,
                    warhead,
                    web,
                    out,
                    pings,
                );
                return (None, false);
            }

            // `0x00469A69..0x00469A75`: the bullet's live Owner's current
            // house; Phobos keeps `BulletExt::FirerHouse` only once the owner
            // is gone, and Kratos's `0x469A75` hook falls back to its saved
            // source house only when the live owner house is null.
            let source_house = detonation_source_house(
                &world.substrate.entities,
                &world.projectiles,
                detonation,
                rules,
            );
            let damage = detonation.payload.area_damage();
            let origin = (
                detonation.source_id,
                source_house,
                detonation.payload.warhead,
            );
            let mut context = detonation_phases::enter_area_damage(
                &mut world.houses,
                &world.map,
                overlay_registry,
                world.session.no_damage(),
                rules,
                detonation.impact,
                damage,
                warhead,
                origin,
            );
            // Kratos `MapClass_DamageArea` (hook `0x489280`): `FindAndAttachEffect`
            // runs at the same entry, after `ShowMeTheMoney` and before the area
            // damage early-out.
            if rules.kratos() && !warhead.kratos_attach_effect.is_empty() {
                crate::sim::kratos_attach_effect::trigger_warhead_attach(
                    world,
                    rules,
                    origin.2,
                    detonation.impact,
                    damage,
                    origin.0,
                    origin.1,
                );
            }
            // Observe the shared entry, including Bullet and nested receiver calls;
            // an external-only wrapper misses those paths and must not double-count.
            #[cfg(any(test, feature = "test-support"))]
            super::receiver_fixture::observe_area_visit(
                world,
                detonation.impact,
                damage,
                warhead,
                true,
                origin,
            );
            let air_impact = context.air_impact();
            let aoe = collect_area(
                world,
                rules,
                overlay_registry,
                context.cell,
                damage,
                warhead,
                true,
                origin,
                Some(air_impact),
                air_impact.z_leptons.div_euclid(LEPTONS_PER_LEVEL as i32),
                run.effects(),
            );
            context.retain_collection(&aoe);
            #[cfg(any(test, feature = "test-support"))]
            append_fixture_tiberium(
                &mut world.receiver_fixture,
                &mut out.effects.tiberium_reduction_requests,
            );
            #[cfg(any(test, feature = "test-support"))]
            out.effects.wall_mutations.extend(aoe.wall_mutations);

            #[cfg(any(test, feature = "test-support"))]
            out.effects
                .cell_target_detaches
                .extend(aoe.cell_target_detaches);
            // Phobos `BulletClass_Detonate @ 0x46920B`: the warhead's
            // per-target pass (AttachEffect lists, crit) runs before the
            // native area damage, so a target it kills is skipped by the
            // dispatch gates below.
            let bullet_firepower = world
                .projectiles
                .get(detonation.projectile_id)
                .is_some()
                .then_some(detonation.payload.firepower_multiplier());
            let crit_active = super::crit::detonate(
                world,
                run,
                rules,
                overlay_registry,
                warhead,
                detonation.payload.warhead,
                detonation.source_id,
                source_house,
                detonation.impact,
                match detonation.target {
                    ProjectileTarget::Entity(id) => Some(id),
                    _ => None,
                },
                detonation.payload.base_damage,
                &mut out.effects,
                false,
                bullet_firepower,
                None,
            );
            out.damage_events.extend(aoe.receivers);

            (Some(context), crit_active)
        }
        claimed => {
            let mut current = *detonation;
            let mut crit_active = false;
            if rules.phobos() && super::crit::at_impact(rules, warhead) {
                // Special actions skip ordinary damage. Their effects run
                // against the live target or the objects around the impact.
                current = world.projectiles.current_detonation(current);
                // Immediate effect shots have no projectile listening for
                // expiry. Only clear references retired during this pass.
                let immediate = world
                    .projectiles
                    .get(current.projectile_id)
                    .is_none()
                    .then(|| {
                        detonation_phases::ImmediateShotReferences::before(
                            &world.substrate.entities,
                            &current,
                        )
                    });
                let source_house = detonation_source_house(
                    &world.substrate.entities,
                    &world.projectiles,
                    &current,
                    rules,
                );
                let bullet_firepower = world
                    .projectiles
                    .get(current.projectile_id)
                    .is_some()
                    .then_some(current.payload.firepower_multiplier());
                crit_active = super::crit::detonate(
                    world,
                    run,
                    rules,
                    overlay_registry,
                    warhead,
                    current.payload.warhead,
                    current.source_id,
                    source_house,
                    current.impact,
                    match current.target {
                        ProjectileTarget::Entity(id) => Some(id),
                        _ => None,
                    },
                    current.payload.base_damage,
                    &mut out.effects,
                    false,
                    bullet_firepower,
                    None,
                );
                if let Some(references) = immediate {
                    references.clear_retired(&world.substrate.entities, &mut current);
                } else {
                    // Stored projectiles may now point to a replacement cell.
                    current = world.projectiles.current_detonation(current);
                }
            }
            run_special_detonation_arm(
                world,
                rules,
                claimed,
                &current,
                overlay_registry,
                run.effects(),
            );
            (None, crit_active)
        }
    }
}

/// The detonating bullet's Location (`+0x9C`) and OnBridge, which
/// SpawnShrapnel and the anim tail read. The impact ladder
/// (`ResolveImpactCoordAndDetonate @ 0x00468D80`) hands DetonateAtCoord a
/// resolved coordinate but never moves the bullet. A death weapon's bullet is
/// never placed: Fire_Death_Weapon creates it, Limbos it and detonates it at
/// its firer's GetCoords (`0x0070D756..0x0070D782`), so its Location is still
/// the constructor's zero coordinate (`0x005F3993` copies `0x00AC1380`, which
/// `0x005F38A0` zeroes), off any bridge. A detonation with no live bullet (a
/// test fixture) stands at its own coordinate.
pub(super) fn bullet_location(
    projectiles: &ProjectileStore,
    detonation: &ProjectileDetonation,
) -> (ProjectileCoord, bool) {
    match projectiles.get(detonation.projectile_id) {
        Some(bullet) => (bullet.position(), bullet.on_bridge()),
        None if detonation.reason
            == crate::sim::projectile::ProjectileDetonationReason::DeathWeapon =>
        {
            (ProjectileCoord::new(0, 0, 0), false)
        }
        None => (detonation.impact, false),
    }
}

/// `LAB_00469AA4`, reached by the ordinary arm and every special arm after
/// their receivers: an `Inviso=` bullet first scatters the anim coordinate
/// by one raw Scenario draw (`0x0049F420`, radius 0x20; the damage keeps the
/// impact), then the AnimList anim and its smudge.
fn emit_detonation_anim(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    main_rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    warhead_anim_runtime: &mut WarheadAnimRuntime,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    warhead: &WarheadType,
    inviso: bool,
    bright: bool,
    area_result: Option<AreaDamageResult>,
    crit_active: bool,
    out: &mut CombatEmit,
) {
    //469AA4 retains the raw coordinate before49F420; packing first would
    // change negative edges and coordinates beyond the signed cell word.
    // Phobos jumps over this scatter (`DEFINE_JUMP(LJMP, 0x469AC1,
    // 0x469AF0)`): the light and the Iron Curtain anim keep the raw impact,
    // and its `0x469C46` tail scatters each animation itself. With the Phobos
    // switch off the stock scatter runs here.
    let (x, y) = if inviso && !rules.phobos() {
        inviso_scatter::random_direction_coord(
            cell_grid(
                playfield_bounds,
                playfield_size_height,
                map.resolved_terrain.as_ref(),
            ),
            &mut *rng,
            detonation.impact.x,
            detonation.impact.y,
            0x20,
            inviso_scatter::RandomDirectionSnap::Preserve,
        )
    } else {
        (detonation.impact.x, detonation.impact.y)
    };
    let placement = ProjectileCoord::new(x, y, detonation.impact.z);
    // 469AF0..469BCF reads the still-live Bullet, not the damage/animation
    // coordinate copied at469AA4. The terrain here includes the synchronous
    // bridge continuation, so a collapsed deck can now select SplashList.
    let (selection_coordinate, on_bridge) = bullet_location(&*projectiles, detonation);
    let ignore_water_units = rules.phobos()
        && warhead
            .phobos_anim
            .conventional_ignore_units(&rules.phobos_warhead_anim);
    let land = detonation_anim::bullet_land(
        &substrate.occupancy,
        &substrate.entities,
        &*interner,
        &*terrain_objects,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        rules,
        selection_coordinate,
        on_bridge,
        area_result == Some(AreaDamageResult::ReceiverDispatched),
        ignore_water_units,
    );
    // Selection still runs for an isolated Iron Curtain impact, including
    // EMEffect RNG. Only afterward469BEA replaces its constructor type.
    let selection = detonation_anim::select_with_context(
        &mut *interner,
        &mut *rng,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        lightning_storm,
        rules,
        warhead,
        detonation.payload.base_damage,
        land,
        selection_coordinate,
        crit_active,
    );
    // `0x00469BD6..0x00469C41`: a Bright bullet (`+0xE0`, the weapon's
    // `Bright=`) lights the anim coordinate with its damage (`+0x6C`),
    // force 1, and the warhead's CLDisable channels. AreaDamage result2
    // skips the light and selected ordinary animation after selection RNG.
    if bright
        && area_result != Some(AreaDamageResult::IronCurtain)
        && CombatLightRequest::phobos_flash_chance_passes(rules.phobos(), Some(warhead), main_rng)
    {
        let flags = (u32::from(warhead.cl_disable_red) << 1)
            | (u32::from(warhead.cl_disable_green) << 2)
            | (u32::from(warhead.cl_disable_blue) << 3);
        out.effects
            .combat_light_requests
            .push(CombatLightRequest::Impact {
                target_id: None,
                damage: detonation.payload.base_damage,
                warhead_ref: detonation.payload.warhead,
                coord: placement,
                force_create: true,
                flags,
            });
    }
    {
        if area_result == Some(AreaDamageResult::IronCurtain) {
            if !rules.general.weapon_nullify_anim.is_empty() {
                let type_id = interner.intern(&rules.general.weapon_nullify_anim);
                // 46A2A1..46A301 uses the same placement and constructor row
                // as the ordinary impact, then returns before the ordinary tail.
                let effect = detonation_anim::placed_effect(type_id, placement);
                crate::sim::world::damage_consequences::admit_explosion_effect(
                    object_placement_scope_depth,
                    &mut *substrate,
                    &mut *interner,
                    &mut *terrain_objects,
                    ore_growth_config,
                    &mut *ore_growth_state,
                    session,
                    &mut *rng,
                    &mut *native_unique_ids_slot,
                    &mut *lifecycle_test_events,
                    &mut *sounds,
                    &mut *projectiles,
                    &mut *houses,
                    effect_anims,
                    &mut map.resolved_terrain,
                    &map.shared_cell_dummy,
                    &mut map.overlay_grid,
                    &mut map.smudge_grid,
                    &mut *dirty_cells,
                    &mut *alpha_shapes,
                    rules,
                    effect,
                );
            }
        } else if let Some(selection) = selection {
            let invoker_house =
                detonation_source_house(&substrate.entities, &*projectiles, detonation, rules);
            let (kratos_owner_house, kratos_creator) = if rules.kratos() {
                kratos_bullet_anim_identity(&substrate.entities, &*projectiles, detonation)
            } else {
                (None, None)
            };
            let victim_house = match detonation.target {
                ProjectileTarget::Entity(id) => substrate
                    .entities
                    .get_if_object_alive(id)
                    .map(|target| target.owner()),
                ProjectileTarget::Terrain(_)
                | ProjectileTarget::Cell { .. }
                | ProjectileTarget::DummyCell
                | ProjectileTarget::None => None,
            };
            let mut admission = crate::sim::world::damage_consequences::ExplosionAdmissionContext {
                object_placement_scope_depth,
                substrate: &mut *substrate,
                interner: &mut *interner,
                terrain_objects: &mut *terrain_objects,
                ore_growth_config,
                ore_growth_state: &mut *ore_growth_state,
                session,
                rng: &mut *rng,
                native_unique_ids_slot: &mut *native_unique_ids_slot,
                lifecycle_test_events: &mut *lifecycle_test_events,
                sounds: &mut *sounds,
                projectiles: &mut *projectiles,
                warhead_anim_runtime: &mut *warhead_anim_runtime,
                houses: &mut *houses,
                effect_anims,
                resolved_terrain: &mut map.resolved_terrain,
                shared_cell_dummy: &map.shared_cell_dummy,
                overlay_grid: &mut map.overlay_grid,
                smudge_grid_slot: &mut map.smudge_grid,
                dirty_cells: &mut *dirty_cells,
                alpha_shapes: &mut *alpha_shapes,
                rules,
                kratos_owner_house,
                kratos_creator,
            };
            let _ = detonation_anim::bullet_effects(
                playfield_bounds,
                playfield_size_height,
                &mut admission,
                rules,
                warhead,
                detonation.payload.warhead,
                selection,
                inviso,
                placement,
                detonation.source_id,
                crit_active,
                invoker_house,
                victim_house,
            );
        }
    }
}

/// One bullet's detonation, `BulletClass::DetonateAtCoord` then its cluster
/// loop (`0x00469020..0x00469091`): per cluster the receivers commit, the anim
/// tail runs, and every cluster (the last included) draws its successor
/// around the impact, `RandomRanged(0x100, 0x200)` plus one raw draw. An
/// `Airburst=` bullet detonates once and draws nothing, as does a death
/// weapon's bare `DetonateAtCoord` (`crate::sim::projectile::ProjectileDetonationReason::DeathWeapon`)
/// and (VERA-internal, never in retail) a weapon that names no BulletType.
///
/// The selected animation constructs synchronously inside the tail, so its
/// common identity and constructor RNG precede the next cluster's draws.
pub(crate) fn commit_projectiles(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    detonations: &[ProjectileDetonation],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> LogicProjectileCommit {
    let mut emit = CombatEmit::default();
    let mut under_attack_events = Vec::new();
    for request in detonations {
        let current = world.projectiles.current_detonation(*request);
        let detonation = &current;
        let Some(warhead) = world
            .interner
            .warhead_type(detonation.payload.warhead, rules)
        else {
            // A module's `CreateProjectile` without a weapon carries no
            // warhead: it only raises `Detonated`.
            if world
                .interner
                .resolve(detonation.payload.warhead)
                .is_empty()
            {
                let (triggers, interner) = (&world.trigger_runtime, &world.interner);
                if let Some(event) = ModuleEvent::detonated(triggers, interner, rules, detonation) {
                    world.raise_module_event(rules, run.effects(), event);
                }
                continue;
            }
            log::warn!(
                "Projectile {} dropped: missing serialized warhead {}",
                detonation.projectile_id,
                detonation.payload.warhead
            );
            continue;
        };
        let payload_projectile = detonation.payload.projectile_type();
        let projectile_type = payload_projectile
            .and_then(|projectile| world.interner.projectile_type(projectile, rules))
            .or_else(|| {
                (payload_projectile.is_none()
                    && matches!(
                        detonation.reason,
                        crate::sim::projectile::ProjectileDetonationReason::CritWarhead
                            | crate::sim::projectile::ProjectileDetonationReason::AttachEffectShot
                    ))
                .then(|| rules.default_projectile_type())
            });
        let (clusters, cluster_draws) = detonation_phases::detonation_clusters(
            projectile_type,
            detonation.reason,
            rules.phobos(),
        );
        let mut coordinate = detonation.impact;
        // Production impacts retain their Bullet until this transaction ends.
        // Bare death weapons and explicit component fixtures may supply only
        // the temporary Bullet packet; do not invent a second alive flag.
        let represented_bullet = world.projectiles.get(detonation.projectile_id).is_some();
        // A hit may detonate in turn (a death weapon, a crit), so the shot
        // under way comes back once this one is done.
        let outer_shot = run
            .shot
            .replace(ModuleShot::of(detonation, represented_bullet));
        // Phobos `BulletClass_Logics_DetonateOnAllMapObjects` (hook
        // `0x4690C1`, `Ext/Bullet/Hooks.DetonateLogics.cpp:80..214`): a real
        // bullet with this warhead detonates on every eligible map object and
        // returns without its ordinary cluster body.
        if represented_bullet
            && rules.phobos()
            && warhead.detonate_on_all_map_objects
            && warhead.detonate_on_all_map_objects_affects_target
                != crate::rules::phobos_crit::AffectedTarget::NONE
            && warhead.detonate_on_all_map_objects_affects_house
                != crate::rules::phobos_shields::AffectedHouse::NONE
            && matches!(
                detonation.reason,
                crate::sim::projectile::ProjectileDetonationReason::ReachedTarget
                    | crate::sim::projectile::ProjectileDetonationReason::Fuse
                    | crate::sim::projectile::ProjectileDetonationReason::Collision
                    | crate::sim::projectile::ProjectileDetonationReason::TargetExpired
            )
        {
            let targets = plan_detonate_on_all_map_objects(
                &world.substrate.entities,
                &world.projectiles,
                &world.interner,
                &world.houses,
                &world.house_alliances,
                &world.session,
                world.map.resolved_terrain.as_ref(),
                rules,
                detonation,
                warhead,
            );
            let source_house = receiver_helpers::detonation_source_house(
                &world.substrate.entities,
                &world.projectiles,
                detonation,
                rules,
            );
            for (target_id, coord) in targets {
                if warhead.detonate_on_all_map_objects_full {
                    let nested = ProjectileDetonation {
                        projectile_id: target_id,
                        source_id: detonation.source_id,
                        target: ProjectileTarget::Entity(target_id),
                        impact: ProjectileCoord::new(coord.x, coord.y, coord.z),
                        payload: detonation.payload,
                        reason: crate::sim::projectile::ProjectileDetonationReason::CritWarhead,
                    };
                    let commit = commit_projectiles(world, run, &[nested], rules, overlay_registry);
                    #[cfg(any(test, feature = "test-support"))]
                    emit.damage_events.extend(commit.damage_events);
                    emit.effects.append(commit.effects);
                    under_attack_events.extend(commit.under_attack_events);
                } else {
                    // Phobos `DetonateOnAllMapObjects.Full=no` calls
                    // `DamageAreaWithTarget(target coords, (Health * DamageMultiplier) >> 8,
                    // Owner, WH, true, pOwner, target)`.
                    let (nested_effects, _, _) = apply_area_damage_in_run(
                        world,
                        run,
                        rules,
                        overlay_registry,
                        ProjectileCoord::new(coord.x, coord.y, coord.z),
                        detonation.payload.area_damage(),
                        warhead,
                        true,
                        (
                            detonation.source_id,
                            source_house,
                            detonation.payload.warhead,
                        ),
                        Some(target_id),
                        &mut under_attack_events,
                    );
                    emit.effects.append(nested_effects);
                }
            }
            run.shot = outer_shot;
            if represented_bullet
                && let Some(event) = ModuleEvent::detonated(
                    &world.trigger_runtime,
                    &world.interner,
                    rules,
                    detonation,
                )
            {
                world.raise_module_event(rules, run.effects(), event);
            }
            continue;
        }
        for _ in 0..clusters {
            let clustered = world.projectiles.current_detonation(ProjectileDetonation {
                impact: coordinate,
                ..*detonation
            });
            // Phobos `BulletClass_Logics_NewChecks` (`0x4690D4`): a target
            // failing the warhead's trigger conditions lands at the extras
            // (`0x469AA4`) without the shake draws or the whole body.
            let trigger_skip = rules.phobos()
                && warhead_trigger_skips(
                    &world.interner,
                    &world.substrate.entities,
                    &world.houses,
                    rules,
                    &clustered,
                    warhead,
                );
            let shake = (!trigger_skip)
                .then(|| {
                    detonation_phases::roll_screen_shake(
                        &mut world.main_rng,
                        world.local_tactical_view,
                        rules,
                        warhead,
                        clustered.impact,
                    )
                })
                .flatten();
            if let Some(shake) = shake {
                world.screen_shake_updates.emit(shake);
            }
            let damage_start = emit.damage_events.len();
            let explosion_start = emit.effects.explosion_effects.len();
            let smudge_start = emit.effects.smudge_spawn_requests.len();
            let (area_continuation, crit_active) = emit_detonation_receivers(
                world,
                run,
                rules,
                overlay_registry,
                &clustered,
                warhead,
                trigger_skip,
                &mut emit,
                &mut under_attack_events,
            );
            let outer_explosion_effects = emit.effects.explosion_effects.split_off(explosion_start);
            let outer_anim_requests = emit.effects.smudge_spawn_requests.split_off(smudge_start);
            let area_result = commit_area_with_dispatch_into(
                world,
                run,
                &emit.damage_events[damage_start..],
                area_continuation.map(|area| area.isolation_armed),
                rules,
                overlay_registry,
                &mut emit.effects,
                &mut under_attack_events,
            );
            if let Some(context) = area_continuation {
                let tail = continue_area_damage(
                    world,
                    run,
                    rules,
                    overlay_registry,
                    context,
                    area_result,
                    &mut under_attack_events,
                );
                emit.effects.append(tail);
            }
            emit.effects
                .explosion_effects
                .extend(outer_explosion_effects);
            //469A88..469A94: ordinary AreaDamage may synchronously remove
            // its Bullet. Return before Inviso/selection/debris; the outer
            //469038 alive gate also skips all remaining cluster draws.
            let bullet_gone = area_continuation.is_some()
                && represented_bullet
                && (world.projectiles.get(detonation.projectile_id).is_none()
                    || world
                        .substrate
                        .pending_delete
                        .contains_object(&detonation.projectile_id));
            let live_tail = world.projectiles.current_detonation(clustered);
            let mut anim_requests = outer_anim_requests;
            if !bullet_gone {
                let anim_start = emit.effects.smudge_spawn_requests.len();
                let inviso = projectile_type.is_some_and(|kind| kind.inviso);
                emit_detonation_anim(
                    world.playfield_bounds(),
                    world.playfield_size_height(),
                    world.object_placement_scope_depth(),
                    &mut world.substrate,
                    &mut world.interner,
                    &mut world.terrain_objects,
                    &world.ore_growth_config,
                    &mut world.ore_growth_state,
                    &world.session,
                    &mut world.scenario_rng,
                    &mut world.main_rng,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.sound_events,
                    &mut world.projectiles,
                    &mut world.warhead_anim_runtime,
                    &mut world.houses,
                    &world.effect_anims,
                    &mut world.map,
                    &mut world.dirty_cells,
                    &world.lightning_storm,
                    &mut world.alpha_shapes,
                    rules,
                    &live_tail,
                    warhead,
                    inviso,
                    live_tail.payload.bright(),
                    area_continuation.map(|_| area_result),
                    crit_active,
                    &mut emit,
                );
                anim_requests.extend(emit.effects.smudge_spawn_requests.split_off(anim_start));
            }
            commit_smudges(
                &mut world.substrate.next_stable_object_id,
                &world.substrate.occupancy,
                &world.substrate.raw_cell_occupation,
                &world.substrate.entities,
                &mut world.substrate.call_follow_ups,
                &world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.object_placement_scope,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &world.receiver_fixture,
                &mut world.map,
                &mut world.dirty_cells,
                world.session.binary_frame(),
                rules,
                overlay_registry,
                anim_requests,
                &mut emit.effects.smudge_spawn_requests,
            );
            world.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
            if bullet_gone {
                break;
            }
            //46A2A1..46A2FB returns immediately after the nullify Anim.
            // The ordinary outer cluster successor still follows that return.
            if area_continuation.is_none() || area_result != AreaDamageResult::IronCurtain {
                let source_house = receiver_helpers::detonation_source_house(
                    &world.substrate.entities,
                    &world.projectiles,
                    &live_tail,
                    rules,
                );
                world.death_animations(rules).warhead_debris(
                    &live_tail,
                    warhead,
                    source_house,
                    &mut emit.effects,
                );
                if rules.phobos() {
                    super::phobos_airburst::emit(world, rules, &live_tail);
                } else {
                    super::airburst::emit(
                        &mut world.substrate,
                        &mut world.interner,
                        &world.terrain_objects,
                        &mut world.scenario_rng,
                        &mut world.native_unique_ids,
                        &world.house_alliances,
                        &world.projectiles,
                        &world.map,
                        rules,
                        &live_tail,
                    );
                }
                world.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::empty());
            }
            if cluster_draws {
                let (scatter_min, scatter_max) =
                    detonation_phases::cluster_scatter(projectile_type, rules.phobos());
                coordinate = projectile_next_cluster_coord(
                    cell_grid(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        world.map.resolved_terrain.as_ref(),
                    ),
                    detonation.impact,
                    scatter_min,
                    scatter_max,
                    &mut world.scenario_rng,
                );
            }
        }
        if represented_bullet
            && rules.phobos()
            && warhead.unlimbo_detonate
            && !warhead.parasite
            && matches!(
                detonation.reason,
                crate::sim::projectile::ProjectileDetonationReason::ReachedTarget
                    | crate::sim::projectile::ProjectileDetonationReason::Fuse
                    | crate::sim::projectile::ProjectileDetonationReason::Collision
                    | crate::sim::projectile::ProjectileDetonationReason::TargetExpired
            )
        {
            if let Some(plan) = plan_unlimbo_detonate(UnlimboPlanCtx {
                substrate: &world.substrate,
                interner: &world.interner,
                terrain_objects: &world.terrain_objects,
                map: &world.map,
                session: &world.session,
                playfield_bounds: world.playfield_bounds(),
                playfield_size_height: world.playfield_size_height(),
                rules,
                warhead,
                detonation,
            }) {
                if let Some((entity, status)) =
                    world.substrate.entities.get_mut_with_status(plan.owner_id)
                {
                    status.on_bridge_mut().store(plan.on_bridge);
                    if let Some(locomotor) = entity.locomotor.as_mut() {
                        locomotor.store_ground_layer(plan.on_bridge);
                    }
                }
                let placed = plan.placement_coord.is_some()
                    && world
                        .reveal_constructed_object_at_coord_with_overlay_context(
                            plan.owner_id,
                            plan.coord,
                            plan.facing,
                            crate::sim::world::lifecycle::PlacementEvidence::EvaluateMark,
                            rules,
                            overlay_registry,
                            run.effects(),
                        )
                        .is_some();
                if placed {
                    if plan.is_in_air
                        && let Some(entity) = world.substrate.entities.get_mut(plan.owner_id)
                    {
                        entity.begin_free_fall();
                        entity.mark_on_parachuted();
                    }
                    let requested = if warhead.unlimbo_detonate_keep_target {
                        match detonation.target {
                            ProjectileTarget::Entity(target_id) => {
                                Some(crate::sim::combat::TargetKind::Entity(target_id))
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let _ = world.assign_target_represented(
                        plan.owner_id,
                        requested,
                        rules,
                        run.effects(),
                    );
                    if let Some(owner) = world.substrate.entities.parasite_mut(plan.owner_id) {
                        owner.set_limbo_selected(false);
                    }
                    if plan.hidden_selected {
                        world
                            .substrate
                            .entities
                            .set_selected_without_waking(plan.owner_id, true);
                    }
                } else {
                    if let Some(owner) = world.substrate.entities.parasite_mut(plan.owner_id) {
                        owner.set_limbo_selected(false);
                    }
                    crate::sim::movement::ground_pose::foot_set_location(
                        &mut world.substrate.entities,
                        plan.owner_id,
                        plan.coord,
                        rules,
                        &world.interner,
                    );
                    let health = world
                        .substrate
                        .entities
                        .health(plan.owner_id)
                        .map_or(0, |health| health.current());
                    if health > 0 {
                        let c4_ref = world.interner.intern(&rules.bridge_warheads.c4_name);
                        let event = EntityDamageEvent::direct_receiver(
                            plan.owner_id,
                            health,
                            0,
                            crate::sim::combat::RAD_NO_ATTACKER,
                            Some(plan.owner_owner),
                            c4_ref,
                            super::receiver_call::ReceiverCallFlags {
                                ignore_defenses: true,
                                arg6: false,
                            },
                        );
                        let mut pings = Vec::new();
                        let nested = commit_receiver(
                            world,
                            run,
                            event.into(),
                            rules,
                            overlay_registry,
                            &mut pings,
                        )
                        .0;
                        emit.effects.append(nested);
                        emit.effects.under_attack_events.append(&mut pings);
                    }
                }
            }
        }
        run.shot = outer_shot;
        // Wasm module `Detonated` (RFC 0001 appendix 4.3) once the whole
        // detonation is done, only for a projectile that was fired.
        if represented_bullet
            && let Some(event) =
                ModuleEvent::detonated(&world.trigger_runtime, &world.interner, rules, detonation)
        {
            world.raise_module_event(rules, run.effects(), event);
        }
    }

    debug_assert!(emit.remove_attack.is_empty());
    debug_assert!(emit.fire_events.is_empty());
    debug_assert!(emit.spawn_target_updates.is_empty());

    LogicProjectileCommit {
        effects: emit.effects,
        #[cfg(any(test, feature = "test-support"))]
        damage_events: emit.damage_events,
        under_attack_events,
    }
}

struct UnlimboPlanCtx<'a> {
    substrate: &'a crate::sim::world::ObjectSubstrate,
    interner: &'a crate::sim::intern::StringInterner,
    terrain_objects: &'a crate::sim::terrain_object::TerrainObjectStore,
    map: &'a crate::sim::world::WorldMap,
    session: &'a crate::sim::scenario_session::ScenarioSession,
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    rules: &'a RuleSet,
    warhead: &'a WarheadType,
    detonation: &'a ProjectileDetonation,
}

struct UnlimboPlan {
    owner_id: u64,
    owner_owner: InternedId,
    is_in_air: bool,
    placement_coord: Option<crate::sim::components::DriveCoord>,
    coord: crate::sim::components::DriveCoord,
    on_bridge: bool,
    hidden_selected: bool,
    facing: u8,
}

/// Phobos `BulletClass_Logics_Extras` `UnlimboDetonate`
/// (`Ext/Bullet/Hooks.DetonateLogics.cpp:553..643`): a limboed bullet owner
/// unlimbos at the detonation point (or a nearby passable cell unless
/// `ForceLocation`), keeping or clearing its target, falling from the air for
/// an airborne target, or dying to C4 damage when placement is refused.
fn plan_unlimbo_detonate(ctx: UnlimboPlanCtx<'_>) -> Option<UnlimboPlan> {
    let owner_id = ctx.detonation.source_id;
    if owner_id == 0 {
        return None;
    }
    let (owner_type_ref, owner_owner, owner_in_limbo, owner_health) = ctx
        .substrate
        .entities
        .get_with_core(owner_id)
        .map(|(entity, core)| {
            (
                entity.type_ref(),
                entity.owner(),
                core.status().in_limbo(),
                core.health().current(),
            )
        })?;
    if !owner_in_limbo || owner_health <= 0 {
        return None;
    }
    let owner_object = ctx.interner.object_type(owner_type_ref, ctx.rules)?;
    let speed_type = owner_object.speed_type;
    let movement_zone = owner_object.movement_zone;
    let is_in_air = match ctx.detonation.target {
        ProjectileTarget::Entity(target_id) => ctx
            .substrate
            .entities
            .get_with_status(target_id)
            .is_some_and(|(target, status)| {
                target.category().is_foot()
                    && crate::sim::movement::air_movement::is_high_flying(
                        target,
                        status,
                        ctx.map.resolved_terrain.as_ref(),
                        Some((ctx.rules, ctx.interner)),
                    )
            }),
        _ => false,
    };
    let impact_coord = crate::sim::components::DriveCoord {
        x: ctx.detonation.impact.x,
        y: ctx.detonation.impact.y,
        z: ctx.detonation.impact.z,
    };
    let terrain = ctx.map.resolved_terrain.as_ref();
    let mut on_bridge = false;
    let mut placement_coord = None;
    if ctx.warhead.unlimbo_detonate_force_location {
        let center = (
            crate::util::lepton::lepton_to_cell(ctx.detonation.impact.x),
            crate::util::lepton::lepton_to_cell(ctx.detonation.impact.y),
        );
        if let (Ok(rx), Ok(ry)) = (u16::try_from(center.0), u16::try_from(center.1)) {
            on_bridge = crate::sim::world::cell_has_bridge_head(terrain, (rx, ry));
        }
        placement_coord = Some(impact_coord);
    } else {
        let center = (
            crate::util::lepton::lepton_to_cell(ctx.detonation.impact.x),
            crate::util::lepton::lepton_to_cell(ctx.detonation.impact.y),
        );
        let query = crate::sim::find_nearby_cell::NearbyArgs::plain(
            crate::sim::find_nearby_cell::PassabilityArgs {
                speed_type,
                required_zone_id: None,
                movement_zone,
                bridge_aware_zone: false,
            },
            crate::sim::find_nearby_cell::NearbyFootprint::new(1, 1),
        );
        let found = crate::sim::find_nearby_cell::nearby_passable_cell(
            ctx.playfield_bounds,
            ctx.playfield_size_height,
            &ctx.substrate.occupancy,
            &ctx.substrate.raw_cell_occupation,
            &ctx.substrate.entities,
            ctx.terrain_objects,
            ctx.map.zone_grid.as_ref(),
            ctx.map.path_grid.as_deref(),
            terrain,
            ctx.map.overlay_grid.as_ref(),
            ctx.session.binary_frame(),
            center,
            query,
        );
        if let Some(cell) = found {
            on_bridge = crate::sim::world::cell_has_bridge_head(terrain, cell);
            let deck = crate::sim::projectile::cell_target_coord(terrain, cell.0, cell.1);
            placement_coord = Some(crate::sim::components::DriveCoord {
                x: deck.x,
                y: deck.y,
                z: if is_in_air {
                    ctx.detonation.impact.z
                } else {
                    deck.z
                },
            });
        }
    }
    let coord = placement_coord.unwrap_or(impact_coord);
    let hidden_selected = ctx.substrate.entities.parasite(owner_id).limbo_selected();
    let facing = ctx
        .substrate
        .entities
        .body_facing_dir(owner_id, ctx.session.binary_frame())
        .unwrap_or(0);
    Some(UnlimboPlan {
        owner_id,
        owner_owner,
        is_in_air,
        placement_coord,
        coord,
        on_bridge,
        hidden_selected,
        facing,
    })
}

/// Phobos `DetonateOnAllMapObjects` (`Ext/Bullet/Hooks.DetonateLogics.cpp:80..214`):
/// run one nested in-place detonation of the bullet's warhead on every
/// eligible map object. Eligible types follow the native category order
/// (Aircraft, Building, Infantry, Unit), or the `AffectTypes` list's order;
/// `IgnoreTypes`, `RequireVerses`, `AffectsHouse` and `Full` are honored.
#[allow(clippy::too_many_arguments)]
fn plan_detonate_on_all_map_objects(
    entities: &crate::sim::entity_store::EntityStore,
    projectiles: &crate::sim::projectile::ProjectileStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &crate::sim::houses::Houses,
    house_alliances: &crate::sim::house_diplomacy::HouseAlliances,
    session: &crate::sim::scenario_session::ScenarioSession,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    warhead: &WarheadType,
) -> Vec<(u64, crate::sim::components::DriveCoord)> {
    use crate::map::entities::EntityCategory;
    use crate::rules::phobos_crit::AffectedTarget;
    let source_house =
        receiver_helpers::detonation_source_house(entities, projectiles, detonation, rules);
    let affects_target = warhead.detonate_on_all_map_objects_affects_target;
    let category_allowed = |category: EntityCategory| match category {
        EntityCategory::Aircraft => affects_target.contains(AffectedTarget::AIRCRAFT),
        EntityCategory::Structure => affects_target.contains(AffectedTarget::BUILDING),
        EntityCategory::Infantry => affects_target.contains(AffectedTarget::INFANTRY),
        EntityCategory::Unit => affects_target.contains(AffectedTarget::UNIT),
    };
    let mut targets: Vec<u64> = Vec::new();
    if !warhead.detonate_on_all_map_objects_affect_types.is_empty() {
        for type_name in &warhead.detonate_on_all_map_objects_affect_types {
            for (_, entity, _) in entities.iter_with_core() {
                if !category_allowed(entity.category()) {
                    continue;
                }
                let matches = interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.id.eq_ignore_ascii_case(type_name));
                if matches && !targets.contains(&entity.stable_id()) {
                    targets.push(entity.stable_id());
                }
            }
        }
    } else {
        for category in [
            EntityCategory::Aircraft,
            EntityCategory::Structure,
            EntityCategory::Infantry,
            EntityCategory::Unit,
        ] {
            if !category_allowed(category) {
                continue;
            }
            for (_, entity, _) in entities.iter_with_core() {
                if entity.category() == category {
                    targets.push(entity.stable_id());
                }
            }
        }
    }
    let mut selected = Vec::new();
    for target_id in targets {
        let Some((entity, status)) = entities.get_with_status(target_id) else {
            continue;
        };
        let core_alive = entities.is_live_on_map(target_id);
        if !core_alive
            || status.in_limbo()
            || !status.is_object_alive()
            || entity.sinking().is_active()
        {
            continue;
        }
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            continue;
        };
        if warhead
            .detonate_on_all_map_objects_ignore_types
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&object.id))
        {
            continue;
        }
        if let Some(house) = source_house
            && !crate::sim::combat::can_target_house(
                warhead.detonate_on_all_map_objects_affects_house,
                house,
                entity.owner(),
                houses,
                house_alliances,
                interner,
            )
        {
            continue;
        }
        if warhead.detonate_on_all_map_objects_require_verses {
            let armor = crate::sim::shield::warhead_versus_armor(entity, rules, warhead, object);
            let verses = warhead.interaction(armor).multiplier();
            let nonzero = if rules.ares() {
                f64::from_bits(verses.bits()) != 0.0
            } else {
                super::damage::kernel::apply_warhead_damage(
                    100,
                    warhead.cell_spread_f64,
                    warhead.percent_at_max_f64,
                    verses,
                    0,
                    session.no_damage(),
                    rules.combat_damage.max_damage,
                ) != 0
            };
            if !nonzero {
                continue;
            }
        }
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            terrain,
        );
        selected.push((target_id, coord));
    }
    selected
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "ifv_area_receipt_tests.rs"]
mod ifv_area_receipt_tests;

struct KillWeaponSpec {
    target_weapon: Option<String>,
    on_firer_weapon: Option<String>,
    target_house: crate::rules::phobos_shields::AffectedHouse,
    on_firer_house: crate::rules::phobos_shields::AffectedHouse,
    target_allowed: crate::rules::phobos_crit::AffectedTarget,
    on_firer_allowed: crate::rules::phobos_crit::AffectedTarget,
}

/// Phobos `TechnoExt::ApplyKillWeapon` (`Ext/Techno/WeaponHelpers.cpp:232..254`,
/// hook `0x702672`): detonate `KillWeapon` at the damaged target and
/// `KillWeapon.OnFirer` at its attacker, honoring house/target filters and the
/// victim type's `SuppressKillWeapons` list.
struct KillWeaponShot<'a> {
    weapon: &'a crate::rules::weapon_type::WeaponType,
    target_id: u64,
    source_id: Option<u64>,
    firing_house: Option<InternedId>,
    impact: ProjectileCoord,
}

/// Phobos `TechnoExt::ApplyKillWeapon` (`Ext/Techno/WeaponHelpers.cpp:232..254`,
/// hook `0x702672`): decide the `KillWeapon` shots at the damaged target and
/// `KillWeapon.OnFirer` at its attacker, honoring house/target filters and the
/// victim type's `SuppressKillWeapons` list.
#[allow(clippy::too_many_arguments)]
fn plan_kill_weapon_shots<'a>(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &crate::sim::houses::Houses,
    house_alliances: &crate::sim::house_diplomacy::HouseAlliances,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    event: &EntityDamageEvent,
    spec: &KillWeaponSpec,
    rules: &'a RuleSet,
) -> Vec<KillWeaponShot<'a>> {
    let target_id = event.target_id;
    let source_id = (event.attacker_id != RAD_NO_ATTACKER
        && entities.get(event.attacker_id).is_some())
    .then_some(event.attacker_id);
    let Some((
        target_owner,
        target_category,
        target_is_strange,
        target_coord,
        suppress,
        has_filters,
        filter_names,
        source_owner,
        source_coord,
    )) = entities
        .get_with_status(target_id)
        .map(|(target, target_status)| {
            let target_type = interner.object_type(target.type_ref(), rules);
            let target_category = target.category();
            let target_is_strange = target_category.is_structure()
                && target_type.is_some_and(|object| object.is_1x1_with_undeploy());
            let target_coord = crate::sim::movement::ground_pose::object_get_coords(
                target,
                target_status.on_bridge(),
                terrain,
            );
            let suppress = target_type.is_some_and(|object| object.suppress_kill_weapons);
            let filter_names = target_type
                .map(|object| object.suppress_kill_weapon_types.clone())
                .unwrap_or_default();
            let has_filters = !filter_names.is_empty();
            let source_owner =
                source_id.and_then(|id| entities.get(id).map(|source| source.owner()));
            let source_coord = source_id.and_then(|id| {
                entities.get_with_status(id).map(|(source, source_status)| {
                    crate::sim::movement::ground_pose::object_get_coords(
                        source,
                        source_status.on_bridge(),
                        terrain,
                    )
                })
            });
            (
                target.owner(),
                target_category,
                target_is_strange,
                target_coord,
                suppress,
                has_filters,
                filter_names,
                source_owner,
                source_coord,
            )
        })
    else {
        return Vec::new();
    };
    let source_house = source_owner.or(event.source_house);
    let suppressed = |name: &str| {
        suppress
            && (!has_filters
                || filter_names
                    .iter()
                    .any(|filter| filter.eq_ignore_ascii_case(name)))
    };
    let mut shots = Vec::new();
    if let Some(name) = spec.target_weapon.as_deref()
        && let Some(weapon) = rules.weapon(name)
        && !suppressed(name)
        && source_house.is_none_or(|house| {
            crate::sim::combat::can_target_house(
                spec.target_house,
                house,
                target_owner,
                houses,
                house_alliances,
                interner,
            )
        })
        && super::crit::techno_eligible(target_category, target_is_strange, spec.target_allowed)
    {
        shots.push(KillWeaponShot {
            weapon,
            target_id,
            source_id,
            firing_house: source_house,
            impact: ProjectileCoord::new(target_coord.x, target_coord.y, target_coord.z),
        });
    }
    if let Some(name) = spec.on_firer_weapon.as_deref()
        && let Some(weapon) = rules.weapon(name)
        && let Some(source_id) = source_id
        && let Some(source_owner) = source_owner
        && let Some(source_coord) = source_coord
        && !suppressed(name)
        && crate::sim::combat::can_target_house(
            spec.on_firer_house,
            source_owner,
            target_owner,
            houses,
            house_alliances,
            interner,
        )
        && super::crit::techno_eligible(target_category, target_is_strange, spec.on_firer_allowed)
    {
        shots.push(KillWeaponShot {
            weapon,
            target_id: source_id,
            source_id: Some(source_id),
            firing_house: None,
            impact: ProjectileCoord::new(source_coord.x, source_coord.y, source_coord.z),
        });
    }
    shots
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "nuke_maker_tests.rs"]
mod nuke_maker_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "building_hit_fire_tests.rs"]
mod building_hit_fire_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "phobos_bullet_init_tests.rs"]
mod phobos_bullet_init_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "phobos_warhead_debris_tests.rs"]
mod phobos_warhead_debris_tests;
