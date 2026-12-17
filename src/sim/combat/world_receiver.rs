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
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::modifiers::Immunity::Radiation;
use crate::sim::movement::{DamageRetaliation, ScatterFlags};
use crate::sim::world::cell_grid;
use crate::sim::world::entity_object_type;
use crate::sim::world::owner_is_human;
use crate::sim::world::{FrameEffects, Simulation};

#[path = "area_rocker.rs"]
mod area_rocker;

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
use receiver_helpers::{
    detonation_source_house, kratos_bullet_anim_identity, start_uncloaking_for_damage,
};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::ares_firestorm::ares_firestorm_absorbs_damage;
use crate::sim::ares_garrison::ares_eval_raid_status;
use crate::sim::ares_tiberium::ares_area_damage_chain_reaction;
use crate::sim::attach_effect::apply_unkillable_clamp;
use crate::sim::attach_effect::attach_effect_armor_multiplier;
use crate::sim::attach_effect::record_phobos_attach_damage;
use crate::sim::bomb::ares_ivan_bomb_detonation;
use crate::sim::bomb::bomb_attach;
use crate::sim::building_art::refresh_building_damage_state;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cheats::debug_damage_event;
use crate::sim::cloak_disguise::disguise_as;
use crate::sim::combat::ares_warhead_effects::ares_perma_mc_detonation_target;
use crate::sim::combat::destruction_effects::aircraft_death_explosion;
use crate::sim::combat::destruction_effects::emit_debris_anim;
use crate::sim::combat::destruction_effects::unit_dropped_bomb_water_splash;
use crate::sim::combat::destruction_effects::unit_sinks_on_death;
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
use crate::sim::vehicle_theft::ares_driver_kill_aftermath;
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
use crate::sim::world::building_c4_alarm;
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
use crate::sim::world::submit_under_attack_warning;
pub(crate) use receiver_death::handle_death;
#[cfg(any(test, feature = "test-support"))]
use receiver_fixture_gates::append_fixture_tiberium;
use receiver_fixture_gates::receiver_tick;
pub(super) use receiver_fixture_gates::{
    callbacks_enabled, fog_enabled_in, radiation_enabled, sound_enabled_in,
};
pub(crate) use receiver_radiation::apply_building_radiation;
pub(crate) use receiver_radiation::apply_foot_radiation;
pub(crate) use receiver_radiation::foot_radiation_could_apply;
pub(crate) use receiver_radiation::radiation_reaches_building;
pub(crate) use receiver_radiation::radiation_reaches_foot;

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
        if let Some((rx, ry)) = detached_cell {
            let _receipt =
                world.stop_all_targeting_target(TargetKind::Cell(rx, ry), rules, effects);
            #[cfg(any(test, feature = "test-support"))]
            collector
                .result
                .cell_target_detaches
                .extend(_receipt.cell_detaches);
        }
        // Fix Original Gameplay Bugs: the walls this cell's damage removed
        // beyond it (cardinal chain, isolated cleanup) owe the same sweep,
        // which DestroyOverlay and PostDestructionWallCleanup never make
        // (Phobos 0x480EF6, 0x4808A9).
        if rules.detaches_destroyed_wall_targets() {
            for (rx, ry) in spread_cell.destroyed_walls_beyond(detached_cell) {
                let _receipt =
                    world.stop_all_targeting_target(TargetKind::Cell(rx, ry), rules, effects);
                #[cfg(any(test, feature = "test-support"))]
                collector
                    .result
                    .cell_target_detaches
                    .extend(_receipt.cell_detaches);
            }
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
    collector.finish(
        &world.substrate.entities,
        &combat_aoe::AoEReadContext {
            occupancy: Some(&world.substrate.occupancy),
            terrain: world.map.resolved_terrain.as_ref(),
            air_impact,
            impact_z,
        },
        warhead,
    )
}

mod area_damage;
pub use area_damage::apply_area_damage;

/// What one [`apply_area_damage`] or [`apply_area_damage_in_run`] changed
/// besides its receivers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AreaDamageApply {
    pub(crate) bridge_state_changed: bool,
    /// Phobos `WarheadTypeExt::Crit_Active`: a damage-animation selection that
    /// follows the area damage reads it for the `Crit.AnimList` swap.
    pub(crate) crit_active: bool,
    /// The native `AreaDamage` receipt: the water-unit gate and the Iron
    /// Curtain animation substitution read it.
    pub(crate) area_result: AreaDamageResult,
}

impl AreaDamageApply {
    /// Whether the damage changed a bridge's state: the trigger runtime's
    /// `BridgeStateChanged` is the caller's to publish.
    pub(crate) const fn bridge_state_changed(&self) -> bool {
        self.bridge_state_changed
    }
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
    let mut area = collect_area_at(
        world,
        rules,
        overlay_registry,
        impact,
        damage,
        warhead,
        affects_tiberium,
        origin,
        None,
        run.effects(),
    );
    let mut effects = DeathEffects::default();
    #[cfg(any(test, feature = "test-support"))]
    append_fixture_tiberium(
        &mut world.receiver_fixture,
        &mut effects.tiberium_reduction_requests,
    );
    #[cfg(any(test, feature = "test-support"))]
    effects.wall_mutations.extend(area.aoe.wall_mutations);
    #[cfg(any(test, feature = "test-support"))]
    effects
        .cell_target_detaches
        .extend(area.aoe.cell_target_detaches);
    // `DamageAreaWithTarget` stores the intended target for the no-`CellSpread`
    // per-target pass. Whether or not the Phobos switch runs the per-target
    // crit/AE pass, the target must not be dropped when the area collector
    // cannot see it (a zero-spread impact at its exact point).
    ensure_area_target_receiver(&mut area.aoe.receivers, area_target, damage, origin);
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
            Some(&area.aoe.receivers),
            &mut effects,
        )
    } else {
        false
    };
    let area_result = commit_area_with_dispatch_into(
        world,
        run,
        &area.aoe.receivers,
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
        area.continuation,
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
    /// The entry gate precedes every receiver callback. A nested effect must
    /// not replace this call's arguments or its admitted/selected-layer state.
    entered: bool,
}

struct AreaAtImpact<'r> {
    continuation: AreaDamageContinuation<'r>,
    aoe: combat_aoe::AoEDamageResult,
}

/// The shared first half of Apply_area_damage489280: wall routing and
/// receiver collection, including the air query at the exact impact.
/// `prepared` holds receivers a worker gathered ahead for this detonation;
/// they replace the collection only while it would still change nothing on
/// the map and every input it was gathered for still matches.
fn collect_area_at<'r>(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    impact: ProjectileCoord,
    damage: i32,
    warhead: &'r WarheadType,
    affects_tiberium: bool,
    origin: (u64, Option<InternedId>, InternedId),
    prepared: Option<combat_aoe::PreparedArea>,
    effects: &mut FrameEffects<'_>,
) -> AreaAtImpact<'r> {
    // Kratos `MapClass_DamageArea` (hook `0x489280`): one `TransactMoney` per entry.
    if rules.kratos()
        && warhead.show_me_the_money != 0
        && let Some(house) = origin.1
    {
        credit_income::transact_money(&mut world.houses, house, warhead.show_me_the_money);
    }
    // Kratos `MapClass_DamageArea` (hook `0x489280`): `FindAndAttachEffect`
    // runs at the same entry, after `ShowMeTheMoney` and before the area
    // damage early-out.
    if rules.kratos() && !warhead.kratos_attach_effect.is_empty() {
        crate::sim::kratos_attach_effect::trigger_warhead_attach(
            world, rules, origin.2, impact, origin.0, origin.1,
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
    let (rx, ry, sub_x, sub_y, z_leptons) = projectile_impact_cell(impact);
    let entered =
        combat_aoe::area_damage_enters(damage, warhead, world.session.no_damage(), rules.ares());
    let routed_wall = entered
        && area_routes_to_wall(
            world.map.resolved_terrain.as_ref(),
            world.map.overlay_grid.as_ref(),
            overlay_registry,
            (rx, ry),
            warhead,
        );
    let air_impact = combat_aoe::AoEAirImpact {
        sub_x,
        sub_y,
        z_leptons,
    };
    // Receiver test fixtures intercept the collection itself.
    #[cfg(any(test, feature = "test-support"))]
    let prepared = prepared.filter(|_| world.receiver_fixture.is_none());
    let prepared = prepared.filter(|prepared| {
        let key = combat_aoe::AreaDamageKey {
            cell: (rx, ry),
            air_impact,
            damage,
            origin: origin.into(),
            scenario_no_damage: world.session.no_damage(),
            harvester_immune: world.session.harvester_immune(),
        };
        prepared.key == key
            && world.map.resolved_terrain.as_ref().is_some_and(|terrain| {
                combat_aoe::area_collection_reads_only(
                    terrain,
                    world.map.overlay_grid.as_ref(),
                    overlay_registry,
                    (rx, ry),
                    damage,
                    warhead,
                    affects_tiberium,
                    key.scenario_no_damage,
                    rules.ares(),
                )
            })
    });
    let aoe = match prepared {
        Some(prepared) => prepared.result,
        None => collect_area(
            world,
            rules,
            overlay_registry,
            (rx, ry),
            damage,
            warhead,
            affects_tiberium,
            origin,
            Some(air_impact),
            z_leptons.div_euclid(LEPTONS_PER_LEVEL as i32),
            effects,
        ),
    };
    AreaAtImpact {
        continuation: AreaDamageContinuation {
            cell: (rx, ry),
            impact,
            damage,
            source_id: origin.0,
            source_house: origin.1,
            warhead,
            warhead_ref: origin.2,
            object_list_layer: aoe.object_list_layer,
            routed_wall,
            entered,
        },
        aoe,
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
    /// Units the local player had selected when their receiver was last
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

/// For tests: [`commit_area_with_dispatch`]'s death effects.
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

/// Dispatch an area's receivers in order. Their pings go onto the caller's
/// `pings` as each receiver raises them, the order the House dispatcher
/// later reads; their other effects come back.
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
        rules,
        overlay_registry,
        &mut effects,
        pings,
    );
    (effects, result)
}

/// Dispatch area receivers directly into an existing `effects` accumulator,
/// avoiding intermediate per-receiver and per-detonation effect buffers.
pub(crate) fn commit_area_with_dispatch_into(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    receivers: &[combat_aoe::AreaDamageReceiver],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut DeathEffects,
    pings: &mut Vec<UnderAttackEvent>,
) -> AreaDamageResult {
    let frame = ReceiverFrame::capture(&world.session, &world.debug_tools, &world.receiver_fixture);
    let current_tick = frame.tick;

    let isolation_armed =
        area_near_center_ic_isolation_armed(receivers, &world.substrate.entities, current_tick);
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
                let (nested, _) =
                    commit_terrain(world, run, event, false, rules, overlay_registry, pings);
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
        || entities
            .get(event.target_id)
            // 0x00489A4F: vt+0x160 IsIronCurtained (0x0041BF40).
            .is_some_and(|target| {
                crate::sim::superweapon::invulnerability::is_invulnerable(
                    target.invulnerability(),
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
                && !(target.category() == EntityCategory::Structure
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
            commit_terrain(world, run, event, false, rules, overlay_registry, pings)
        }
    }
}

/// Complete one TerrainClass receiver, including its nested C4 and removal.
/// Direct bridge calls use ignore_defenses=true; ordinary area calls retain
/// their damage kernel and perform the area-wide IC gate before entering here.
pub(crate) fn commit_terrain(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    event: TerrainDamageEvent,
    ignore_defenses: bool,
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
        ignore_defenses,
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
    let TerrainAreaReceiveResult::Lethal(lethal) = receive else {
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
                &mut world.waves,
                &mut world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                &mut world.map.overlay_grid,
                &mut world.map.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                event.stable_id,
                rules,
            );
        }
        return (effects, caller_damage.read(&world.voxel_type_damage, rules));
    };

    // ObjectReceiveDamage5F57AF calls DetachAll before returning lethal4
    // to Terrain71B920. Its observers run before Terrain's nested C4 and
    // the three later DetachAll/UnInit/Limbo announcements.
    world.notify_pointer_expired(
        lethal.stable_id,
        crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
    );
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
            &mut world.waves,
            &mut world.map.resolved_terrain,
            &world.map.shared_cell_dummy,
            &mut world.map.overlay_grid,
            &mut world.map.smudge_grid,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            lethal.stable_id,
            rules,
        );
    }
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
                &mut world.waves,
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
            &mut world.projectiles,
            &mut world.waves,
            world.map.smudge_grid.as_ref(),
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
    'receiver: {
        let mut debug_event = if debug_damage_active {
            let Some(adjusted) = debug_damage_event(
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

        let event = &debug_event;
        let target_id = event.target_id;
        let attacker_id = event.attacker_id;
        let target_category = world.substrate.entities.category_of(target_id);
        let target_is_structure = target_category == Some(EntityCategory::Structure);
        // Every copy of the event below keeps this warhead (the heads only
        // rewrite its damage), and the rules entry a name resolves to never
        // changes during the call, so the call resolves it once.
        let receiver_warhead = world.interner.warhead_type(event.warhead_ref, rules);
        if !run.selected_units.is_empty() {
            run.selected_units.retain(|&id| id != target_id);
        }
        // Only the local player's own selected units are remembered: without
        // a local house nothing qualifies, and the category column answers
        // for every non-unit before the record is read.
        if let Some(viewer) = world.session.current_house()
            && target_category == Some(EntityCategory::Unit)
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| {
                    target.owner() == viewer && target.seldom.selection.is_selected()
                })
        {
            run.selected_units.push(target_id);
        }
        if target_is_structure {
            match apply_building_receive_prelude(
                event,
                &world.substrate.entities,
                rules,
                &world.interner,
                &world.house_alliances,
                &mut world.houses,
                current_tick,
            ) {
                BuildingReceivePrelude::ReturnZero => break 'receiver,
                BuildingReceivePrelude::Respond => {
                    if let Some(victim_owner) = world
                        .substrate
                        .entities
                        .get(event.target_id)
                        .map(|victim| victim.owner())
                    {
                        let attacker_house_index = world
                            .substrate
                            .entities
                            .get(event.attacker_id)
                            .and_then(|attacker| {
                                world
                                    .houses
                                    .order()
                                    .iter()
                                    .position(|owner| *owner == attacker.owner())
                            })
                            .map_or(-1, |index| index as i32);
                        if let Some(owner) = world.houses.get_mut(&victim_owner) {
                            owner
                                .strategy_emergency_mut()
                                .note_building_attacker(attacker_house_index);
                        }
                    }
                    {
                        world.respond_to_base_attack(
                            rules,
                            BaseDefenseResponseCallSite::BuildingPrelude,
                            event.target_id,
                            event.attacker_id,
                        );
                        if !world.substrate.call_follow_ups.is_empty() {
                            world.apply_call_follow_ups(rules, run.effects());
                        }
                    }
                }
                BuildingReceivePrelude::Continue => {}
            }
        }
        // Capture building footprint before the complete receiver in case
        // callbacks change the type; defer cell allocation until hit-fire.
        let building_foundation = target_is_structure
            .then(|| world.substrate.entities.get(target_id))
            .flatten()
            .and_then(|target| world.interner.object_type(target.type_ref(), rules))
            .map(|kind| kind.foundation.clone());
        // A unit still inside its war factory takes no damage unless defenses
        // are ignored (with Ares excluding naval yards).
        if !event.receiver_flags.ignore_defenses
            && target_category == Some(EntityCategory::Unit)
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|unit| unit.seldom.radio_contacts.slot(0).is_some())
            && unit_war_factory_contact(
                &world.substrate.occupancy,
                &world.substrate.entities,
                &world.interner,
                target_id,
                rules,
            )
            .is_some_and(|factory| {
                !rules.ares()
                    || !world
                        .substrate
                        .entities
                        .get(factory)
                        .and_then(|building| world.object_type(building.type_ref(), rules))
                        .is_some_and(|object| object.naval)
            })
        {
            break 'receiver;
        }
        // Ares active firestorm wall sections absorb damage and shorten drain.
        if rules.ares()
            && target_is_structure
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| {
                    !super::receiver_call::building_type_gate_returns_zero(
                        world.interner.object_type(target.type_ref(), rules),
                        event.receiver_flags,
                    )
                })
            && ares_firestorm_absorbs_damage(
                &world.substrate.entities,
                &world.interner,
                &mut world.super_weapons,
                &world.ares_firestorm,
                world.session.binary_frame(),
                target_id,
                event.damage,
                rules,
            )
        {
            break 'receiver;
        }
        // Snapshot building radio contacts before health callbacks can clear them.
        let building_contacts = if target_is_structure && callbacks_enabled(&world.receiver_fixture)
        {
            world
                .substrate
                .entities
                .get(target_id)
                .map(|target| target.seldom.radio_contacts.iter_live().collect::<Vec<_>>())
        } else {
            None
        };
        let prepared_event = if target_category == Some(EntityCategory::Infantry) {
            super::receiver_call::prepare_infantry_receiver(
                event,
                &world.substrate.entities,
                rules,
                &world.interner,
                world.map.resolved_terrain.as_ref(),
            )
        } else {
            *event
        };
        // Webby warheads web infantry and zero damage before defenses.
        if let Some(web) = receiver_warhead
            .and_then(|warhead| warhead.webby())
            .copied()
        {
            let webbed = infantry_take_web(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &world.session,
                &world.debug_tools,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &*world.team_script_vm,
                &world.houses,
                world.map.zone_grid.as_ref(),
                &world.map.path_grid,
                &world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                world.map.overlay_grid.as_ref(),
                &world.ares_firestorm,
                &world.trigger_runtime,
                target_id,
                &web,
                rules,
            );
            if !world.substrate.call_follow_ups.is_empty() {
                world.apply_call_follow_ups(rules, run.effects());
            }
            if webbed {
                caller_damage.write(&mut world.voxel_type_damage, rules, 0);
                break 'receiver;
            }
            if prepared_event.damage == 0 {
                break 'receiver;
            }
        }
        let event = &prepared_event;
        caller_damage.write(&mut world.voxel_type_damage, rules, event.damage);
        // Parasite prefix only acts when the foot victim currently has an eater.
        if target_category.is_some_and(EntityCategory::is_foot)
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| target.parasite().eater().is_some())
        {
            world.foot_receive_damage_parasite_prefix(
                target_id,
                (attacker_id != RAD_NO_ATTACKER).then_some(attacker_id),
                event.damage,
                event.warhead_ref,
                rules,
                run.effects(),
            );
        }
        // Foot's synchronous parasite exit can re-enter damage and mutate the
        // same caller-owned field. Techno reads its current pointed value.
        let mut receiver_event = *event;
        receiver_event.damage = caller_damage.read(&world.voxel_type_damage, rules);
        // Phobos `TechnoClass_ReceiveDamage_Shield` (`0x701900`,
        // `Ext/Techno/Hooks.ReceiveDamage.cpp:16..34`): every direct
        // ReceiveDamage checks the warhead triggers before its body. A refusal
        // zeroes `args->Damage` and returns from the hook, so the shield block
        // is skipped and native's `0x7019D8` floor still applies one point
        // unless IgnoreDefenses skips that path.
        let receive_trigger_refused = rules.phobos()
            && receiver_warhead.is_some_and(|warhead| {
                world
                    .substrate
                    .entities
                    .get_with_core(target_id)
                    .is_some_and(|(target, core)| {
                        warhead_trigger_refuses(
                            &world.interner,
                            &world.houses,
                            rules,
                            warhead,
                            target,
                            core.health(),
                            (attacker_id != 0).then_some(attacker_id),
                        )
                    })
            });
        if receive_trigger_refused {
            receiver_event.damage = 0;
        }
        // Kratos `DamageReaction` / `DamageControl` (`OnReceiveDamage`):
        // rewrite `args->Damage` before armor/verses and the shield stage.
        if rules.kratos() && receiver_event.damage != 0 {
            let before = receiver_event.damage;
            let warhead_id = receiver_warhead
                .map(|warhead| warhead.id.as_str())
                .unwrap_or("");
            let (after, reaction_anims) =
                crate::sim::kratos_attach_effect::apply_incoming_damage_reaction(
                &mut world.substrate.entities,
                &world.interner,
                &mut world.main_rng,
                rules,
                target_id,
                before,
                warhead_id,
                receiver_warhead,
                receiver_event.distance_leptons,
                world.session.no_damage(),
                attacker_id,
                receiver_event.source_house,
                receiver_event.receiver_flags.ignore_defenses,
                current_tick,
                crate::sim::kratos_attach_effect::KratosAeGate {
                    houses: Some(&world.houses),
                    frame: current_tick.min(i32::MAX as u64) as i32,
                },
            );
            if !reaction_anims.is_empty() {
                world.play_kratos_damage_reaction_anims(target_id, &reaction_anims, rules);
            }
            if after != before {
                receiver_event.damage = after;
                caller_damage.write(&mut world.voxel_type_damage, rules, after);
                if after == 0 && before != 0 {
                    kratos_reaction_zero = true;
                }
            }
        }
        // Firestorm 2.0 `TechnoClass::Take_Damage @ 0x006325A0` opens with a
        // heal taking every Tiberian Sun limpet off (`sim::limpet`).
        if receiver_event.damage < 0 {
            clear_limpets(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &world.substrate.occupancy,
                &mut world.substrate.entities,
                &mut world.substrate.discovery_follow_ups,
                &world.interner,
                &world.session,
                &mut world.fog,
                &world.house_alliances,
                &mut world.houses,
                &world.reveal_viewers,
                &world.map.path_grid,
                world.map.resolved_terrain.as_ref(),
                &mut world.dirty_cells,
                &mut world.power_states,
                &world.trigger_runtime,
                target_id,
                rules,
                run.effects(),
            );
        }
        let event = &receiver_event;
        // Phobos `TechnoClass_ReceiveDamage @ 0x701900+0x6` runs the shield
        // before gamemd's receiver body and replaces `args->Damage` with the
        // surviving damage. The stage owns the mutation here, before the
        // otherwise-immutable resolver is entered.
        let mut shield_receipt = if receive_trigger_refused || event.receiver_flags.ignore_defenses
        {
            None
        } else {
            match world.substrate.entities.get(target_id) {
                Some(target) if target.seldom.shield.is_some() => {
                    if receiver_warhead.is_some() {
                        let target_type = world.interner.object_type(target.type_ref(), rules);
                        let divisors = super::receiver_divisors(
                            target,
                            target_type,
                            rules,
                            &world.interner,
                            &world.houses,
                            target.phobos_armor_multiplier(),
                        );
                        let input = event.damage;
                        let scope_depth = world.object_placement_scope_depth();
                        let mut shield_world = crate::sim::shield::ShieldWorld {
                            object_placement_scope_depth: scope_depth,
                            substrate: &mut world.substrate,
                            interner: &mut world.interner,
                            terrain_objects: &mut world.terrain_objects,
                            ore_growth_config: &world.ore_growth_config,
                            ore_growth_state: &mut world.ore_growth_state,
                            houses: &world.houses,
                            house_alliances: &world.house_alliances,
                            session: &world.session,
                            rng: &mut world.scenario_rng,
                            native_unique_ids: &mut world.native_unique_ids,
                            lifecycle_test_events: &mut world.lifecycle_test_events,
                            sounds: &mut world.sound_events,
                            projectiles: &mut world.projectiles,
                            waves: &mut world.waves,
                            resolved_terrain: &mut world.map.resolved_terrain,
                            shared_cell_dummy: &world.map.shared_cell_dummy,
                            overlay_grid: &mut world.map.overlay_grid,
                            smudge_grid_slot: &mut world.map.smudge_grid,
                            dirty_cells: &mut world.dirty_cells,
                            alpha_shapes: &mut world.alpha_shapes,
                            fog: &mut world.fog,
                            expiry_listeners: &mut world.expiry_listeners,
                            power_states: &world.power_states,
                        };
                        crate::sim::shield::pre_receive_damage(
                            &mut shield_world,
                            &mut world.combat_light_requests,
                            rules,
                            event,
                            input,
                            &divisors,
                        )
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };
        if let Some(receipt) = &shield_receipt {
            caller_damage.write(&mut world.voxel_type_damage, rules, receipt.remaining);
        }
        if shield_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.shield_damage_positive)
            && rules.phobos()
            && receiver_warhead.is_some_and(|warhead| rules.decloak_damaged_targets_for(warhead))
        {
            // Phobos `ShieldClass::ReceiveDamage` (`ShieldClass.cpp:249..255`)
            // uncloaks the target before the native receiver body runs, so a
            // shield absorbed hit still surfaces it. The later native-slot
            // call rejects the already-uncloaking state.
            start_uncloaking_for_damage(
                &mut world.substrate,
                &world.interner,
                &mut world.sound_events,
                target_id,
                rules,
                current_tick,
                sound_enabled,
            );
        }

        if shield_receipt
            .as_ref()
            .is_some_and(|receipt| !receipt.break_shots.is_empty())
        {
            // `BreakShield`'s `TechnoExt::FireWeaponAtSelf`
            // (`ShieldClass.cpp:858..859` -> `WeaponTypeExt::DetonateAt`):
            // the break weapon detonates on the shield owner inside the
            // receive stage, before the native receiver body. Commit through
            // this run; a break weapon that hits its own carrier re-enters
            // the shield stage on the already-broken state.
            let shots = std::mem::take(
                &mut shield_receipt
                    .as_mut()
                    .expect("the outer test holds a receipt")
                    .break_shots,
            );
            let detonations =
                crate::sim::shield::shield_break_detonations(&mut world.interner, shots, rules);
            let commit = commit_projectiles(world, run, &detonations, rules, overlay_registry);
            death.append(commit.effects);
            under_attack_events.extend(commit.under_attack_events);
        }

        let ares_initially_positive = shield_receipt
            .as_ref()
            .map_or(event.damage > 0, |receipt| receipt.remaining > 0);
        // Wasm module `DamageIncoming` (RFC 0001 appendix 4.5, preview):
        // after the infantry head, Foot's parasite prefix and the Phobos
        // shield, before the Unkillable arm (death prevention), the subject
        // armor divides and their minimum of 1. Without Phobos this is the
        // same point: the receiver body's entry.
        let incoming = shield_receipt
            .as_ref()
            .map_or(event.damage, |receipt| receipt.remaining);
        let decided_incoming = super::damage_incoming::damage_incoming_ask(
            &world.substrate.entities,
            &world.interner,
            &world.house_alliances,
            &world.houses,
            &world.trigger_runtime,
            rules,
            event,
            incoming,
            scenario_no_damage,
            current_tick,
        )
        .and_then(|ask| world.decide(rules, ask).answer)
        .and_then(|answer| i32::try_from(answer).ok());
        if let Some(decided) = decided_incoming {
            caller_damage.write(&mut world.voxel_type_damage, rules, decided);
        }
        let post_shield_input = decided_incoming.unwrap_or(incoming);
        // Phobos Unkillable clamp runs after the shield and before defenses.
        let unkillable_clamp = rules.phobos()
            && apply_unkillable_clamp(
                &mut world.substrate.entities,
                &world.interner,
                &world.session,
                &world.house_alliances,
                &world.houses,
                target_id,
                event,
                post_shield_input,
                rules,
            );
        if unkillable_clamp {
            caller_damage.write(&mut world.voxel_type_damage, rules, 0);
        }
        // Phobos attach-effect armor multipliers apply to positive defended hits.
        let receiver_ae_armor = if !receive_trigger_refused
            && !event.receiver_flags.ignore_defenses
            && post_shield_input >= 0
            && receiver_warhead.is_some()
        {
            if rules.phobos() {
                let source_house = event.source_house.or_else(|| {
                    world
                        .substrate
                        .entities
                        .get(event.attacker_id)
                        .map(|attacker| attacker.owner())
                });
                Some(attach_effect_armor_multiplier(
                    world.object_placement_scope_depth(),
                    &mut world.substrate,
                    &mut world.interner,
                    &mut world.terrain_objects,
                    &world.ore_growth_config,
                    &mut world.ore_growth_state,
                    &world.session,
                    &mut world.scenario_rng,
                    &mut world.native_unique_ids,
                    &world.house_alliances,
                    &mut world.lifecycle_test_events,
                    &mut world.sound_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    &world.houses,
                    &mut world.map.resolved_terrain,
                    &mut world.map.shared_cell_dummy,
                    &mut world.map.overlay_grid,
                    &mut world.map.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    target_id,
                    Some(event.warhead_ref),
                    source_house,
                    rules,
                ))
            } else {
                Some(1.0)
            }
        } else {
            None
        };
        let receiver_input = if unkillable_clamp {
            0
        } else {
            post_shield_input
        };
        // A module's 0 suppresses the minimum as the shield's does.
        let skip_low_damage_check = unkillable_clamp
            || kratos_immune_zero
            || kratos_stand_zero
            || kratos_reaction_zero
            || decided_incoming == Some(0)
            || shield_receipt
                .as_ref()
                .is_some_and(|receipt| receipt.remaining == 0);
        let mut receiver_outcome = resolve_receive_damage_with_input(
            event,
            &world.substrate.entities,
            rules,
            &world.interner,
            &world.houses,
            &world.house_alliances,
            scenario_no_damage,
            current_tick,
            world.map.resolved_terrain.as_ref(),
            receiver_input,
            skip_low_damage_check,
            receiver_ae_armor,
        );
        // Kratos `CounterEffect` / `AmmoEffect` `OnReceiveDamageReal` hook
        // (`TechnoExtHook.cpp` 0x701DFF, resumes 0x5F546A): the real damage
        // packet is rewritten on `Shield` after consuming the pool.
        if rules.kratos()
            && let Some(warhead) = receiver_warhead
            && let Some(resolved) = receiver_outcome.as_mut()
            && resolved.outcome.apply_object_damage
            && resolved.outcome.hp_delta != 0
        {
            let before = resolved.outcome.hp_delta;
            let after = crate::sim::kratos_attach_effect::apply_damage_reaction(
                &mut world.substrate.entities,
                &world.interner,
                rules,
                target_id,
                before,
                &warhead.id,
            );
            if after != before {
                resolved.outcome.hp_delta = after;
                resolved.outcome.post_object_damage = Some(after);
            }
        }
        // Kratos `Revenge`: real-damage allocation/reflection and triggered AE
        // attachments, queued reflection hits go through the direct damage
        // follow-up path without a source attacker.
        let mut revenge_followups: Vec<crate::sim::kratos_attach_effect::RevengeReflection> =
            Vec::new();
        let mut revenge_shots: Vec<crate::sim::kratos_attach_effect::RevengeShot> = Vec::new();
        if rules.kratos()
            && let Some(warhead) = receiver_warhead
            && let Some(resolved) = receiver_outcome.as_mut()
            && resolved.outcome.apply_object_damage
            && resolved.outcome.hp_delta > 0
        {
            let before = resolved.outcome.hp_delta;
            let health_now = world
                .substrate
                .entities
                .health(target_id)
                .map(|health| health.current())
                .unwrap_or(0);
            let lethal = before >= health_now;
            let (after, reflections, shots) =
                crate::sim::kratos_attach_effect::apply_revenge_on_damage(
                &mut world.substrate.entities,
                &world.interner,
                &mut world.main_rng,
                rules,
                target_id,
                before,
                &warhead.id,
                event.attacker_id,
                event.receiver_flags.ignore_defenses,
                lethal,
                current_tick,
                &world.houses,
                &world.house_alliances,
                world.map.resolved_terrain.as_ref(),
                crate::sim::kratos_attach_effect::KratosAeGate {
                    houses: Some(&world.houses),
                    frame: current_tick.min(i32::MAX as u64) as i32,
                },
            );
            if after != before {
                resolved.outcome.hp_delta = after;
                resolved.outcome.post_object_damage = Some(after);
            }
            revenge_followups = reflections;
            revenge_shots = shots;
        }
        for reflection in revenge_followups {
            if reflection.damage <= 0 {
                continue;
            }
            let crewed = world
                .substrate
                .entities
                .get(reflection.target_id)
                .and_then(|entity| world.interner.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.crewed);
            let warhead_ref = world.interner.intern(&rules.bridge_warheads.c4_name);
            let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                reflection.target_id,
                reflection.damage,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                reflection.source_house,
                warhead_ref,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: crewed,
                },
            );
            world
                .substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::Damage(
                    crate::sim::world::DamageNote::Object(event),
                ));
        }
        for shot in revenge_shots {
            world
                .substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::KratosRevengeFire {
                    shooter: shot.shooter_id,
                    target: shot.target_id,
                    weapon_index: shot.weapon_index,
                    custom_weapon: shot.custom_weapon.clone(),
                });
        }
        // Kratos `Vampire` (`OnReceiveDamageEnd`): heals the attacker from the
        // real damage packet after the receiver's damage reaction rewrites it.
        if rules.kratos()
            && let Some(real_damage) = receiver_outcome.as_ref().and_then(|resolved| {
                (resolved.outcome.apply_object_damage && resolved.outcome.hp_delta > 0)
                    .then_some(resolved.outcome.hp_delta)
            })
        {
            crate::sim::kratos_attach_effect::apply_vampire_on_damage(
                &mut world.substrate.entities,
                &world.interner,
                rules,
                event.attacker_id,
                target_id,
                real_damage,
                &mut world.main_rng,
                &world.houses,
                &world.house_alliances,
                world.map.resolved_terrain.as_ref(),
            );
        } // Techno701ADB..701B62 precedes bunker/warhead/Object gates, even
        // when those gates suppress the HP write. It also runs for healing
        // and IgnoreDefenses; only the earlier receiver exits skip it.
        if let Some(damage) =
            receiver_outcome.and_then(|resolved| resolved.outcome.readiness_damage)
            && let Some(target) = world.substrate.entities.get_mut(target_id)
            && let Some(object) = world.interner.object_type(target.type_ref(), rules)
        {
            target.reduce_ammo_for_damage(object, damage, world.session.binary_frame() as i32);
        }
        // Techno70196C..701D69 writes its defended/gated/kernel value before
        // team removal and Object's synchronous Tag/Kill/Destroy callbacks.
        if let Some(value) =
            receiver_outcome.and_then(|resolved| resolved.outcome.post_object_damage)
        {
            caller_damage.write(&mut world.voxel_type_damage, rules, value);
        }
        if let Some(effect) = receiver_outcome.and_then(|resolved| resolved.invulnerability_impact)
            && CombatLightRequest::phobos_flash_chance_passes(
                rules.phobos(),
                receiver_warhead,
                &mut world.main_rng,
            )
        {
            death.combat_light_requests.push(effect);
        }
        // `0x00701D71..0x00701DB4`: a Psychedelic hit that turns its target
        // berserk takes it out of its team, with its idle order
        // (`0x006EA870`), clears its target (`vt+0x3C8(0)`) and queues Hunt
        // (`vt+0x1E8(0xF, 0)`). The removal runs here, before the receiver's
        // timer and flag writes, which it does not read; the other two follow
        // them, as natively.
        let starts_berserk = receiver_outcome
            .and_then(|resolved| resolved.outcome.psychedelic_value)
            .is_some()
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| !target.berserk().is_active());
        if starts_berserk {
            let placement_scope_depth = world.object_placement_scope_depth();
            crate::sim::teams::leave_team(
                placement_scope_depth,
                &mut world.substrate.entities,
                &mut world.substrate.call_follow_ups,
                &world.session,
                &mut *world.team_script_vm,
                &world.houses,
                &mut world.trigger_runtime,
                target_id,
                false,
            );
            world.apply_call_follow_ups(rules, run.effects());
        }
        let Some(receiver_health::ReceiverHealthCommit {
            building_entry_frame,
            state: receive_state,
            entered_techno_death,
            #[cfg(any(test, feature = "test-support"))]
                reached_exact_zero: _,
            postmortem_candidate,
            fatal_category,
            positive_postlude,
            synchronous_retaliation,
            smoke_maintenance,
            healing_only,
            latch_hostile_hit,
            uncloak_after_damage,
            house_threat_delta,
            psychedelic,
            object_packet,
        }) = receiver_health::commit_receiver_health(
            event,
            &mut caller_damage,
            world,
            rules,
            receiver_outcome,
            run.effects(),
            true,
        )
        else {
            break 'receiver;
        };
        // Object Tags, Kill and Destroy have already returned, followed by
        // the immediate live-owner House anger update at Techno701E68.
        let _ = house_threat_delta;
        if rules.kratos() {
            world.apply_kratos_ae_hit(target_id, rules);
            if entered_techno_death && postmortem_candidate.is_none() {
                world.apply_kratos_ae_death(target_id, rules, run.effects());
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(delta) = house_threat_delta {
            death
                .receiver_stage_trace
                .push(ReceiverStageTrace::HouseThreat { target_id, delta });
        }
        // Phobos `TechnoClass_ReceiveDamage_ReflectDamage` (`0x701E18`): after
        // Object's body (`0x00701DF8`), only with an attacker
        // (`0x00701DFF..0x00701E0C`) and a positive `*pDamage`, the hit is
        // reflected to its source and counted for `DiscardOn=ReceivedDamage`
        // against the call's source house, IgnoreDefenses included. It runs
        // here after the additive anger update at `0x00701E68`. A null source
        // house would fault in the count's `IsNeutral`; VERA reads the
        // attacker's owner instead.
        if rules.phobos()
            && attacker_id != RAD_NO_ATTACKER
            && let Some(damage) = object_packet
            && damage > 0
        {
            world.apply_attach_effect_reflect_damage(
                target_id,
                attacker_id,
                event.source_house,
                event.warhead_ref,
                damage,
                rules,
                overlay_registry,
                run.effects(),
            );
            let source_house = event.source_house.or_else(|| {
                world
                    .substrate
                    .entities
                    .get(attacker_id)
                    .map(|attacker| attacker.owner())
            });
            record_phobos_attach_damage(
                &mut world.substrate.entities,
                &world.interner,
                &world.house_alliances,
                &world.houses,
                target_id,
                source_house,
                rules,
            );
        }
        if let Some(duration_frames) = postmortem_candidate {
            let current_frame = current_tick as u32 as i32;
            let (target, mut hot) = world
                .substrate
                .entities
                .hot_slot_mut(target_id)
                .expect("PostMortem exact-zero callbacks retain the represented target");
            // RecordKill already consumed this exact-zero attribution in the
            // shared RecordTheKill receiver before the PostMortem Destroy hook. Native retains no killer on the
            // restored object: a fresh null-source timer expiry must stay
            // uncredited, while a later sourced lethal hit captures anew.
            target.seldom.kill_record.clear();
            target
                .building
                .pending_c4_detonation
                .arm_post_mortem(current_frame, duration_frames);
            // PostMortem's restore (`0x00701F60`, `0x00701F67`).
            let (status, health) = hot.status_and_health_mut();
            status.lifecycle_mut().restore_alive();
            health.set(1);
            status.death_mut().restore();
            #[cfg(any(test, feature = "test-support"))]
            death
                .receiver_stage_trace
                .push(ReceiverStageTrace::PostMortem { target_id });
            break 'receiver;
        }
        if starts_berserk {
            // The class setter: Infantry's (`0x0051B1F0`) also resets its
            // action and path head.
            let _ = world.assign_target_represented(target_id, None, rules, run.effects());
            let _ = world.mission_queue_exact(
                target_id,
                MissionId::from_known(MissionType::Hunt),
                0,
                world.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }

        // Techno701900 result1 (switch table702D24 entry 1) selects
        // 702713..7027A9: two distinct Voc750E20 retained-coordinate requests
        // at direct Location+9C. The arm's own tail7027AE (only reached from
        // 702775) holds the protected-Techno call7027E9 before common7027F7.
        // Each request reaches the existing synchronous sound boundary before
        // later receiver consequences can spend Main.
        // The exact-zero override70202E takes the death arm instead, and the
        // Psychedelic arm returns its result 1 before this tail.
        let result_one_arm =
            receive_state == damage::DamageState::Damaged && !entered_techno_death && !psychedelic;
        let mut protected_techno_response = false;
        if result_one_arm
            && let Some(target) = world.substrate.entities.get(target_id)
            && let Some(object) = world.interner.object_type(target.type_ref(), rules)
        {
            protected_techno_response = attacker_id != RAD_NO_ATTACKER
                && object.to_protect
                && world.houses.contains_key(&target.owner())
                && !owner_is_human(&world.session, &world.houses, target.owner());
            if sound_enabled
                && !(rules.phobos() && object.disable_damage_sound())
                && let Some(sound_id) = object.damage_sound()
            {
                let coordinate =
                    crate::sim::movement::ground_pose::position_world_coord(&target.position);
                let sound_name = rules.sound_name(sound_id);
                for _ in 0..2 {
                    world.sound_events.emit(SimSoundEvent::VocAtCoord {
                        sound_id: sound_name.clone(),
                        coordinate,
                        flags: 0,
                    });
                    run.effects().flush_sound(|| world.client_world(), rules);
                }
            }
        }

        // Yellow-damage feedback voice chance on human-owned units.
        if receive_state == damage::DamageState::Yellow
            && let Some((target, target_status)) =
                world.substrate.entities.get_with_status(target_id)
            && let Some(object) = world.interner.object_type(target.type_ref(), rules)
            && !object.voice_feedback.is_empty()
            && world.main_rng.next_range_i32_inclusive(0, 99) < 0x1E
            && house_is_human_player(&world.session, &world.houses, target.owner())
        {
            let index = (world.main_rng.next_u32() % object.voice_feedback.len() as u32) as usize;
            let coord = crate::sim::movement::ground_pose::object_get_coords(
                target,
                target_status.on_bridge(),
                world.map.resolved_terrain.as_ref(),
            );
            let mut position = target.position;
            position.put_location(coord);
            if sound_enabled {
                world.sound_events.emit(SimSoundEvent::voc_at(
                    rules.sound_name(&object.voice_feedback[index]),
                    &position,
                ));
            }
        }

        if protected_techno_response {
            world.respond_to_base_attack(
                rules,
                BaseDefenseResponseCallSite::ProtectedTechno,
                target_id,
                attacker_id,
            );
            if !world.substrate.call_follow_ups.is_empty() {
                world.apply_call_follow_ups(rules, run.effects());
            }
        }

        // Installed Ares702819 ->1004AB50 is a receiver aftermath, after
        // protected responses and before Uncloak. The early701914 hook
        // records the sign before defenses; callbacks may alter a pointed
        // damage field before the aftermath reads it again.
        if rules.ares() {
            let current_damage = caller_damage.read(&world.voxel_type_damage, rules);
            ares_driver_kill_aftermath(
                &mut world.substrate,
                &world.interner,
                &world.session,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &world.houses,
                &world.map,
                event,
                receive_state,
                ares_initially_positive,
                current_damage,
                rules,
                overlay_registry.is_some(),
            );
            world.apply_call_follow_ups(rules, run.effects());
        }

        //1004AB68..1004AB88 returns702823 for result0, skipping Uncloak
        //even when no extension effect is configured or admitted.
        let uncloak_after_damage = uncloak_after_damage
            && (!rules.ares() || receive_state != damage::DamageState::Unaffected);

        // Phobos `TechnoClass_ReceiveDamage_Decloak @ 0x00702819` replaces the
        // retail call with a per-warhead switch: only an admitting warhead
        // reaches `Uncloak(false)`, and a missing extension skips it. The hook
        // is installed only while the game's Phobos switch is on; with it off
        // the retail rule applies, apart from Ares's unaffected skip above.
        let uncloak_after_damage = uncloak_after_damage
            && (!rules.phobos()
                || receiver_warhead
                    .is_some_and(|warhead| rules.decloak_damaged_targets_for(warhead)));

        // `0x0070281D`, in its native slot: after the `ToProtect` response
        // (`0x007027E9`); Object's Kill/Destroy have already returned. The
        // `StartUncloaking(0)` argument is zero, so it owns one positional
        // `[AudioVisual] CloakSound`.
        if uncloak_after_damage
            && world
                .substrate
                .cloak(target_id)
                .is_some_and(|cloak| matches!(cloak.state(), 1 | 2))
        {
            start_uncloaking_for_damage(
                &mut world.substrate,
                &world.interner,
                &mut world.sound_events,
                target_id,
                rules,
                current_tick,
                sound_enabled,
            );
        }

        if latch_hostile_hit
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| !target.seldom.ai_sell_repair.was_attacked_by_enemy())
            && let Some(target) = world.substrate.entities.get_mut(target_id)
        {
            target.seldom.ai_sell_repair.hit_by_enemy();
        }

        if let Some((category, state)) = smoke_maintenance
            && callbacks_enabled(&world.receiver_fixture)
            && (matches!(
                state,
                damage::DamageState::Yellow | damage::DamageState::Red
            ) || world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| {
                    target.seldom.damage_smoke_system_id.system().is_some()
                        || world
                            .substrate
                            .particle_systems
                            .presented_damage_smoke(target_id)
                            .is_some()
                }))
        {
            world.apply_fatal_lifecycle_stage(
                rules,
                FatalLifecycleStage::MaintainDamageSmoke { state },
                target_id,
                category,
                crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
            );
        };
        if healing_only {
            if building_entry_frame.is_some() {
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
                    target_id,
                    receive_state,
                    building_entry_frame,
                    rules,
                );
            }
            break 'receiver;
        }

        // TechnoClass::ReceiveDamage's retaliation tail. `ShouldRetaliate`
        // (`0x007087C0`, called at `0x00702A43`) answers 0 for a null source.
        // An accepted source within reach takes `Override_Mission`
        // (`vt+0x1F4`, `0x00702B41`); either answer then reaches the scatter
        // tail (`0x00702B47..0x00702D0B`), whose Scatter can run its locomotor
        // Process at once.
        if synchronous_retaliation {
            // Ares 3.0 TechnoClass_ReceiveDamage_OpenTopped (1004AD10, hook
            // 0x702A38): a source riding an open-topped transport (+0x82,
            // +0x11C) hands the whole retaliation decision to that transport.
            let attacker_id = if rules.ares() {
                world
                    .substrate
                    .entities
                    .get(attacker_id)
                    .filter(|source| source.passenger_role().in_open_transport())
                    .and_then(|source| source.passenger_role().transporter())
                    .unwrap_or(attacker_id)
            } else {
                attacker_id
            };
            let mut wasm_retaliate = None;
            let retaliates = attacker_id != RAD_NO_ATTACKER && {
                #[cfg(any(test, feature = "test-support"))]
                death
                    .receiver_stage_trace
                    .push(ReceiverStageTrace::ShouldRetaliate { target_id });
                let native = combat_targeting::should_retaliate_from_substrate(
                    &world.substrate,
                    &world.bombs,
                    &world.interner,
                    &world.terrain_objects,
                    &world.session,
                    &world.fog,
                    &world.house_alliances,
                    &world.active_wave_links,
                    &*world.team_script_vm,
                    &world.houses,
                    &world.map,
                    &world.power_states,
                    rules,
                    target_id,
                    attacker_id,
                );
                // Wasm module `Retaliate` (`ext_modules::control`).
                wasm_retaliate = crate::sim::ext_modules::retaliate_ask(
                    &world.trigger_runtime,
                    &world.interner,
                    rules,
                    target_id,
                    attacker_id,
                    event.warhead_ref,
                    native,
                )
                .and_then(|ask| world.decide(rules, ask).answer);
                wasm_retaliate.map_or(native, |answer| answer == 1)
            };
            match combat_targeting::resolve_retaliation_action(
                &mut world.substrate,
                &world.bombs,
                &world.interner,
                &world.terrain_objects,
                &world.session,
                &world.fog,
                &world.house_alliances,
                &world.active_wave_links,
                &world.houses,
                &world.map,
                &world.power_states,
                rules,
                target_id,
                attacker_id,
                retaliates,
                wasm_retaliate == Some(0),
            ) {
                combat_targeting::RetaliationAction::None => {}
                combat_targeting::RetaliationAction::OverrideMission => {
                    world.override_mission_on_damage_response(target_id, attacker_id, rules);
                    world.apply_call_follow_ups(rules, run.effects());
                }
                combat_targeting::RetaliationAction::SlaveMinerTargetQueued => {
                    world.apply_call_follow_ups(rules, run.effects());
                    combat_targeting::mark_slave_miner_return_fire_acquired(
                        &mut world.substrate.entities,
                        target_id,
                        attacker_id,
                    );
                }
            }
            let retaliation = if retaliates {
                DamageRetaliation::Accepted
            } else {
                DamageRetaliation::Refused
            };
            // Ares TechnoClass_ReceiveDamage_PreventScatter (hook 0x702CFE)
            // replaces the Scatter call itself: a `PreventScatter=yes`
            // warhead leaves the admitted object in place. The admission
            // before it only reads.
            let prevent_scatter = rules.ares()
                && receiver_warhead
                    .and_then(WarheadType::ares_combat)
                    .is_some_and(|combat| combat.prevent_scatter());
            if !prevent_scatter {
                if let Err(cause) = receive_damage_scatter(
                    &world.substrate.entities,
                    &mut world.substrate.call_follow_ups,
                    &world.interner,
                    &world.session,
                    &world.houses,
                    target_id,
                    retaliation,
                    rules,
                ) {
                    log::debug!("damaged {target_id} did not scatter: {cause}");
                }
                world.apply_call_follow_ups(rules, run.effects());
            }
        }

        // NPatch (NPExt item 81, #2939): a C4 packet is one fatal forced
        // hit, so the surviving-building response above never runs. Warn
        // before the death postlude removes the building.
        if entered_techno_death
            && rules.npatch_fixes()
            && fatal_category == EntityCategory::Structure
            && event.warhead_ref == world.interner.intern(&rules.bridge_warheads.c4_name)
        {
            building_c4_alarm(
                &world.substrate.entities,
                &mut world.substrate.call_follow_ups,
                &world.interner,
                &world.terrain_objects,
                &world.session,
                &world.fog,
                &world.house_alliances,
                &mut world.sound_events,
                &world.houses,
                world.map.resolved_terrain.as_ref(),
                &world.super_weapons,
                target_id,
                rules,
                run.effects(),
            );
            world.apply_call_follow_ups(rules, run.effects());
        }
        if entered_techno_death {
            // 0x00737D97: the dying unit's own bunker link (`+0x2E4`) names a
            // building — `BuildingClass::ClearBunker @ 0x00459470` at the
            // kill instant, ahead of the death-explosion gates
            // (`0x00737DA7`) and the kill-site Death_Announcement calls. The
            // despawn safety net clears the links later but leaves the walls
            // up.
            if fatal_category == EntityCategory::Unit
                && let Some(bunker) = world
                    .substrate
                    .entities
                    .get(target_id)
                    .and_then(|entity| entity.bunker.link().installed_in())
                && world
                    .substrate
                    .entities
                    .get(bunker)
                    .is_some_and(|building| building.category() == EntityCategory::Structure)
            {
                crate::sim::docking::bunker_link::clear_bunker(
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
                    &mut world.bunker_wall_events,
                    &world.houses,
                    &mut world.expiry_listeners,
                    &mut world.map,
                    &mut world.dirty_cells,
                    &world.power_states,
                    &world.ares_tunnels,
                    &mut world.alpha_shapes,
                    bunker,
                    rules,
                );
            }
            let mut nested = handle_death(
                world,
                run,
                &[target_id],
                std::slice::from_ref(event),
                rules,
                overlay_registry,
                building_contacts.as_deref(),
            );
            under_attack_events.append(&mut nested.under_attack_events);
            if matches!(
                fatal_category,
                EntityCategory::Unit | EntityCategory::Structure
            ) {
                // Case 4 UnInits a building, and runs AfterDestruction
                // (`0x0044269A`, `0x004426A2`), only while its death fuse has
                // time left (`0x0044266B..0x00442690`). One that outlives the
                // blow stays alive at Health 0 until its Update retires it
                // (`0x00440072..0x004400F1`). Its bunker was already released
                // ahead of the saved-contact loop in `handle_death`.
                let frame = world.session.binary_frame() as i32;
                let outlives = fatal_category == EntityCategory::Structure
                    && world
                        .substrate
                        .entities
                        .get(target_id)
                        .is_some_and(|building| {
                            !building.building.pending_c4_detonation.has_time_left(frame)
                        });
                if callbacks_enabled(&world.receiver_fixture) && !outlives {
                    world.apply_fatal_lifecycle_stage(
                        rules,
                        FatalLifecycleStage::AfterDeathEffects,
                        target_id,
                        fatal_category,
                        crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
                    );
                }
                if callbacks_enabled(&world.receiver_fixture) {
                    nested
                        .immediate_uninit_ids
                        .retain(|&dead_id| dead_id != target_id);
                }
            }
            death.append(nested);
        }

        // Building442425 has returned from the complete Techno receiver,
        // including its retaliation tail, before this live dispatch:
        // alive44242C, results2/3 at442476 and resolved type+538==-1 at4426D2.
        // The global Rules+714 request442706 uses direct Location+9C, not
        // virtual+48/GetCoords. Read here instead of latching admission and
        // coordinates before callbacks. Flush before Building's own response.
        // Result 2 (NowYellow) enters at 0x004426AC, ahead of this gate: a set
        // NaturalParticleSystem= link (+0x30C) has its spawn timer (+0xE8)
        // multiplied by 1.5. Result 3 enters after it, at 0x004426C8.
        if receive_state == damage::DamageState::Yellow
            && let Some(system) = world
                .substrate
                .entities
                .get_with_status(target_id)
                .filter(|&(target, status)| {
                    target.category() == EntityCategory::Structure && status.is_object_alive()
                })
                .and_then(|(target, _)| target.building.natural_particle_system.system())
            && let Some(sys) = world.substrate.particle_systems.get_mut(system)
        {
            sys.slow_spawning_at_yellow();
        }
        if matches!(
            receive_state,
            damage::DamageState::Yellow | damage::DamageState::Red
        ) && let Some((target, status)) = world.substrate.entities.get_with_status(target_id)
            && target.category() == EntityCategory::Structure
            && status.is_object_alive()
        {
            if sound_enabled
                && world
                    .interner
                    .object_type(target.type_ref(), rules)
                    // Phobos `DisableDamageSound` also skips the global request
                    // this block issues (`Ext/BuildingType/Hooks.cpp:389-411`,
                    // hook `0x4426DB` returns `0x44270B`).
                    .is_some_and(|object| {
                        !(rules.phobos() && object.disable_damage_sound())
                            && object.damage_sound().is_none()
                    })
                && let Some(sound_id) = rules.general.building_damage_sound()
            {
                let coordinate =
                    crate::sim::movement::ground_pose::position_world_coord(&target.position);
                world.sound_events.emit(SimSoundEvent::VocAtCoord {
                    sound_id: rules.sound_name(sound_id),
                    coordinate,
                    //4426E1 PUSH0 before750E20 at442706 (same executed owner).
                    flags: 0,
                });
                run.effects().flush_sound(|| world.client_world(), rules);
            }
            if let Some(foundation) = building_foundation.as_ref() {
                building_hit_fire::spawn(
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
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.sound_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    world.map.path_grid.as_deref(),
                    &mut world.map.resolved_terrain,
                    &world.map.shared_cell_dummy,
                    &mut world.map.overlay_grid,
                    &mut world.map.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    target_id,
                    event.warhead_ref,
                    foundation,
                );
            }
        }

        // `BuildingClass::ReceiveDamage`'s retaliation block
        // (`0x00442942..0x00442A90`, [`Simulation::building_hit_response`])
        // runs after the IsAlive re-test (`0x00442905`; `+0x90` is
        // `object_alive`); result 5 returned at `0x0044247D`. Case 4 calls
        // `DestructionEffects` (slot `+0x4EC` = `0x004415F0`, which never
        // writes `+0x90`) and then, for a fuse with time left (`+0x530` = 8),
        // `ObjectClass::UnInit` (`0x005F65F0`, clears `+0x90` at `0x005F6625`),
        // so a killing blow skips the block. The zero fuse of an `Explodes=`
        // type (TechnoType `+0xD15`: stock GAYARD, NAYARD, YAYARD, NANRCT,
        // AMMOCRAT, CAOILD, CAMISC01/02, YAPPPT) or a building dying while
        // Selling leaves `+0x90` set and the block live on its killing blow.
        // `FootClass::ReceiveDamage @ 0x004D7442..0x004D7453`: a team member
        // whose hit returned other than none (0) or gone (5) reports it to
        // its team; a killed member has already left it.
        if attacker_id != RAD_NO_ATTACKER
            && !matches!(
                receive_state,
                damage::DamageState::Unaffected | damage::DamageState::AlreadyDead
            )
            && world.team_script_vm.team_of(target_id).is_some()
            && world
                .substrate
                .entities
                .category_of(target_id)
                .is_some_and(|category| category != EntityCategory::Structure)
        {
            world.team_took_damage(target_id, Some(attacker_id), rules, overlay_registry);
        }
        // FootClass::ReceiveDamage's own tail, then the concrete Foot
        // receivers once it returns (`0x00518042`, `0x00737D52`), all after
        // the retaliation and scatter tail and the team report above. Both
        // concrete receivers return on 5 and take 4 to their death arms;
        // Infantry returns on 0 (`0x0051805B`) and Unit skips its ping on 0
        // (`0x007384BB`), so what follows runs for 1..=3.
        if let Some((damage, survivor_tail, _hostile_source)) = positive_postlude
            && survivor_tail
            && matches!(
                receive_state,
                damage::DamageState::Damaged
                    | damage::DamageState::Yellow
                    | damage::DamageState::Red
            )
        {
            // The source's Location, read after the Techno tail; a source no
            // longer represented is a null source.
            let attacker_coord = (attacker_id != RAD_NO_ATTACKER)
                .then(|| world.substrate.entities.get(attacker_id))
                .flatten()
                .map(|attacker| {
                    let [x, y] =
                        crate::sim::movement::ground_pose::position_world_xy(&attacker.position);
                    (x, y)
                });
            // FootClass (`0x004D746D..0x004D74C7`): a teamless Foot hit by a
            // source, whose current mission's MissionControl sets `NoThreat=`
            // and clears `Zombie=` (`0x005B3A00` +4, +5), takes
            // `Enter_Idle_Mode(0, 1)` (vt+0x484). Retail `[Harmless]` is such
            // a mission.
            if attacker_coord.is_some()
                && world
                    .substrate
                    .entities
                    .get_with_hot(target_id)
                    .is_some_and(|(target, hot)| {
                        matches!(
                            target.category(),
                            EntityCategory::Infantry
                                | EntityCategory::Unit
                                | EntityCategory::Aircraft
                        ) && crate::sim::mission::control::current_control(rules, &hot.mission())
                            .is_some_and(|entry| entry.no_threat && !entry.zombie)
                    })
                && world.team_script_vm.team_of(target_id).is_none()
            {
                crate::sim::world::enter_idle_mode(
                    world,
                    target_id,
                    rules,
                    overlay_registry,
                    run.effects(),
                );
            }
            let (is_infantry, has_locomotor) =
                world
                    .substrate
                    .entities
                    .get(target_id)
                    .map_or((false, false), |target| {
                        (
                            target.category() == EntityCategory::Infantry,
                            target.locomotor.is_some(),
                        )
                    });
            // InfantryClass (`0x00518BF2..0x00518C3F`): a computer's
            // `Engineer=` man whose Get_Mission (vt+0x184) is Guard or
            // Area_Guard queues Hunt, with or without a source.
            let engineer_hunts = is_infantry
                && world
                    .substrate
                    .entities
                    .get_with_hot(target_id)
                    .is_some_and(|(target, hot)| {
                        !owner_is_human(&world.session, &world.houses, target.owner())
                            && world
                                .interner
                                .object_type(target.type_ref(), rules)
                                .is_some_and(|obj| obj.engineer)
                            && matches!(
                                hot.mission().effective().known(),
                                Some(MissionType::Guard | MissionType::AreaGuard)
                            )
                    });
            if engineer_hunts
                && let Some((target, mission)) =
                    world.substrate.entities.get_mut_with_mission(target_id)
            {
                queue_entity_mission_deferred(
                    target,
                    mission,
                    MissionId::from_known(MissionType::Hunt),
                );
            }
            // Then, only with a source, `Scatter(source Location, 0, 0)`
            // (`0x00518C56`) before the fear latch; a null source jumps to the
            // fear ladder (`0x00518C47`). A locomotor-less man is refused, as
            // in `Simulation::receive_damage_scatter`.
            if is_infantry
                && has_locomotor
                && let Some(source) = attacker_coord
                && let Err(cause) = world.infantry_scatter_from(
                    target_id,
                    source,
                    ScatterFlags::new(false, false),
                    rules,
                    overlay_registry,
                    run.effects(),
                )
            {
                log::debug!(
                    "damaged infantry {target_id} did not scatter from its source: {cause}"
                );
            }
            if is_infantry
                && let Some((target, health)) =
                    world.substrate.entities.get_mut_with_health(target_id)
                && let Some(obj) = world.interner.object_type(target.type_ref(), rules)
            {
                let health = *health;
                infantry::apply_fear_from_damage(
                    obj,
                    target,
                    health,
                    damage,
                    attacker_coord.is_some(),
                    rules.general.condition_red,
                    rules.general.condition_yellow,
                );
            }
            // Submit ore-miner under-attack warnings for malicious warheads.
            if !is_infantry
                && let Some(target) = world.substrate.entities.get(target_id)
                && target.category() == EntityCategory::Unit
                && world
                    .interner
                    .object_type(target.type_ref(), rules)
                    .is_some_and(|obj| obj.harvester)
                && (!rules.ares()
                    || receiver_warhead
                        .and_then(WarheadType::ares_combat)
                        .is_none_or(|combat| combat.malicious()))
            {
                let event = UnderAttackEvent {
                    rx: target.position.rx(),
                    ry: target.position.ry(),
                    owner: target.owner(),
                    victim_type: target.type_ref(),
                    own_alert: true,
                    line: crate::sim::combat::UnderAttackLine::OreMiner,
                };
                submit_under_attack_warning(
                    &world.substrate.entities,
                    &world.interner,
                    &world.session,
                    &world.fog,
                    &world.house_alliances,
                    &mut world.sound_events,
                    &world.houses,
                    world.map.resolved_terrain.as_ref(),
                    &world.super_weapons,
                    event,
                    rules,
                    run.effects(),
                );
            }
        }
        // Computer-controlled non-team vehicles may charge crushable attackers
        // or return damaged harvesters to dock.
        if !entered_techno_death
            && attacker_id != RAD_NO_ATTACKER
            && matches!(
                receive_state,
                damage::DamageState::Unaffected
                    | damage::DamageState::Damaged
                    | damage::DamageState::Yellow
                    | damage::DamageState::Red
            )
            && world.substrate.entities.category_of(target_id) == Some(EntityCategory::Unit)
            && world.team_script_vm.team_of(target_id).is_none()
        {
            crate::sim::combat::unit_damage_response::unit_damage_response(
                world.playfield_bounds(),
                world.playfield_size_height(),
                &mut world.substrate,
                &world.interner,
                &world.production,
                &world.terrain_objects,
                &world.session,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &*world.team_script_vm,
                &world.houses,
                world.map.zone_grid.as_ref(),
                world.map.resolved_terrain.as_ref(),
                &world.ares_tunnels,
                target_id,
                Some(attacker_id),
                rules,
            );
            if !world.substrate.call_follow_ups.is_empty() {
                world.apply_call_follow_ups(rules, run.effects());
            }
        }
        if receive_state != damage::DamageState::AlreadyDead
            && world.substrate.entities.category_of(target_id) == Some(EntityCategory::Structure)
            && world.substrate.entities.is_object_alive(target_id)
        {
            let _ = world.building_hit_response(
                target_id,
                (attacker_id != RAD_NO_ATTACKER).then_some(attacker_id),
                receive_state,
                !rules.ares()
                    || receiver_warhead
                        .and_then(WarheadType::ares_combat)
                        .is_none_or(|combat| combat.malicious()),
                rules,
                run.effects(),
            );
            if !world.substrate.call_follow_ups.is_empty() {
                world.apply_call_follow_ups(rules, run.effects());
            }
        }
        if building_entry_frame.is_some() {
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
                target_id,
                receive_state,
                building_entry_frame,
                rules,
            );
        }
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
    entry_frame: Option<i32>,
    rules: &RuleSet,
) {
    let Some(entry_frame) = entry_frame else {
        return;
    };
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
            if world.substrate.entities.contains(owner) {
                let victim = object.filter(|&id| {
                    world.substrate.entities.get(id).is_some_and(|target| {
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
            // Ares replaces the arm (hook 0x46934D, Ares.dll 10056AF0).
            if rules.ares() {
                ares_ivan_bomb_detonation(
                    &mut world.substrate,
                    &world.interner,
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
                Simulation::bomb_defuse(&mut world.bombs, &mut world.sound_events, id);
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
            if world.substrate.entities.contains(owner) {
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
            #[cfg(feature = "phobos")]
            let jumpjet_override = warhead.jumpjet_override;
            #[cfg(not(feature = "phobos"))]
            let jumpjet_override = crate::rules::jumpjet_params::JumpjetOverride::default();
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
const NUKE_PAYLOAD_WEAPON: &str = "NukePayload";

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
        let event = BridgeDamageEvent {
            rx: context.cell.0,
            ry: context.cell.1,
            damage: context.damage,
            warhead_ref: context.warhead_ref,
            is_ion_cannon: bridge_absolute_destroyer(
                context.warhead,
                context.warhead_ref == world.rule_handles().ion_cannon,
                rules.ares(),
            ),
            impact_z_leptons: context.impact.z,
        };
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
        if let Err(error) = emit_debris_anim(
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
            &world.receiver_fixture,
            &mut world.sound_events,
            &mut world.projectiles,
            &mut world.waves,
            &mut world.houses,
            &world.effect_anims,
            &mut world.map.resolved_terrain,
            &world.map.shared_cell_dummy,
            &mut world.map.overlay_grid,
            &mut world.map.smudge_grid,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            rules,
            rules.general.barrel_explode.as_deref(),
            coord,
            None,
            &mut death.explosion_effects,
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
                    &mut world.waves,
                    &world.map.resolved_terrain,
                    world.map.smudge_grid.as_ref(),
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
        //48A3E3..48A41F is separate, even with an empty debris list. The
        //system freezes zero target coords; its explicit child receives the
        //impact for BOTH source and target, not that frozen system target.
        if world.scenario_rng.next_range_u32_inclusive(0, 99) < 25
            && let Some(type_id) = rules
                .general
                .barrel_particle
                .as_deref()
                .and_then(|name| rules.ps_type_id_by_name(name))
            && let Some(system) = spawn_particle_system(
                &mut world.substrate,
                &world.interner,
                &mut world.terrain_objects,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.projectiles,
                &mut world.waves,
                world.map.resolved_terrain.as_ref(),
                world.map.smudge_grid.as_ref(),
                &mut world.alpha_shapes,
                type_id,
                position,
                None,
                None,
                glam::IVec3::ZERO,
                None,
                rules,
            )
        {
            spawn_particle_in_system(
                &mut world.substrate,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                world.map.resolved_terrain.as_ref(),
                &mut world.alpha_shapes,
                system,
                position,
                position,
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
    if let Some(type_id) = context
        .warhead
        .particle_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name))
        && let Some(system) = spawn_particle_system(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            world.map.resolved_terrain.as_ref(),
            world.map.smudge_grid.as_ref(),
            &mut world.alpha_shapes,
            type_id,
            position,
            None,
            None,
            glam::IVec3::ZERO,
            context.source_house,
            rules,
        )
    {
        spawn_particle_in_system(
            &mut world.substrate,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            world.map.resolved_terrain.as_ref(),
            &mut world.alpha_shapes,
            system,
            position,
            position,
            rules,
        );
    }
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

/// `BulletExt::ExtData::DamageOccupants @ 10019AC0`: a shot at a garrisoned
/// building whose type has a positive `UC.PassThrough` passes through to one
/// occupant, unless its projectile is `SubjectToTrenches=` (default) and a
/// Scenario `RandomDouble` is at least the pass-through rate. The occupant
/// is `RandomRanged(0, n - 1)`; when `UC.FatalRate` is positive and another
/// `RandomDouble` is below it he is taken out of the list, announced
/// (`Destroyed`, the Death_Announcement slot) and UnInit, with no kill
/// recorded; otherwise he receives `ceil(Health * UC.DamageMultiplier)`
/// of the bullet's warhead from its owner (not ignoring defences, no
/// passenger escape). The firing index is fixed up and the raid status
/// evaluated. True when the shot passed through.
fn ares_damage_occupants(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    detonation: &ProjectileDetonation,
    effects: &mut DeathEffects,
) -> bool {
    let current = world.projectiles.current_detonation(*detonation);
    let ProjectileTarget::Entity(building_id) = current.target else {
        return false;
    };
    let Some(building) = world
        .substrate
        .entities
        .get(building_id)
        .filter(|building| building.category() == EntityCategory::Structure)
    else {
        return false;
    };
    let Some(object) = world.object_type(building.type_ref(), rules) else {
        return false;
    };
    let ext = object.building_type_ext();
    let occupant_count = building.passenger_role().occupants().ids().len();
    let pass_through = f64::from_bits(ext.uc_pass_through.bits());
    if occupant_count == 0 || pass_through <= 0.0 {
        return false;
    }
    let subject_to_trenches = current
        .payload
        .projectile_type()
        .and_then(|id| world.interner.projectile_type(id, rules))
        .is_none_or(|projectile| projectile.bullet_type_ext.subject_to_trenches);
    if subject_to_trenches && world.scenario_rng.random_double() >= pass_through {
        return false;
    }
    let last = occupant_count as i32 - 1;
    let pick = world.scenario_rng.next_range_i32_inclusive(0, last) as usize;
    // Nothing since the count changed the occupants: the draws above read
    // only the Scenario stream and the projectile's type.
    let Some(victim) = world
        .substrate
        .entities
        .get(building_id)
        .and_then(|building| {
            building
                .passenger_role()
                .occupants()
                .ids()
                .get(pick)
                .copied()
        })
    else {
        return false;
    };
    let fatal_rate = f64::from_bits(ext.uc_fatal_rate.bits());
    let multiplier = f64::from_bits(ext.uc_damage_multiplier.bits());
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(run.effects());
    if fatal_rate > 0.0 && world.scenario_rng.random_double() < fatal_rate {
        if let Some(building) = world.substrate.entities.get_mut(building_id) {
            building
                .passenger_role_mut()
                .occupants_mut()
                .remove_expired(victim);
        }
        if let Some(event) = world.substrate.entities.get(victim).and_then(|entity| {
            death_announcement_event(
                world.object_type(entity.type_ref(), rules)?,
                entity.type_ref(),
                entity.category(),
                entity.position.rx(),
                entity.position.ry(),
                entity.owner(),
                rules.ares_form(),
            )
        }) {
            dispatch_unit_lost_events(
                &mut world.interner,
                &world.session,
                &mut world.sound_events,
                &world.houses,
                &[event],
            );
        }
        // Wasm module exit events (garrison form) before the UnInit.
        let inside = world
            .substrate
            .entities
            .get(building_id)
            .map_or(0, |building| {
                building.passenger_role().occupants().ids().len() as i32
            });
        for event in ModuleEvent::garrison_left(building_id, victim, inside) {
            world.raise_module_event(rules, context.effects(), event);
        }
        crate::sim::passenger::garrison_eject::uninit_garrison_passenger_without_exit(
            &mut world.substrate.entities,
            &mut world.substrate.call_follow_ups,
            victim,
        );
        world.apply_call_follow_ups(rules, context.effects());
        refresh_spatial_threat(
            &mut world.substrate,
            &world.interner,
            &world.house_alliances,
            &mut world.houses,
            world.map.resolved_terrain.as_ref(),
            building_id,
            rules,
            None,
        );
    } else {
        // `static_cast<int>(std::ceil(Health * multiplier))`; Health is the
        // bullet's undivided damage.
        let damage = (f64::from(current.payload.base_damage) * multiplier).ceil() as i32;
        let event = EntityDamageEvent::direct_receiver(
            victim,
            damage,
            0,
            current.source_id,
            detonation_source_house(
                &world.substrate.entities,
                &world.projectiles,
                &current,
                rules,
            ),
            current.payload.warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: true,
            },
        );
        // The pings follow the receiver's effects in `effects`, so they
        // gather apart first.
        let mut pings = Vec::new();
        let death = commit_entities(
            world,
            run,
            &[event],
            None,
            rules,
            overlay_registry,
            &mut pings,
        );
        effects.append(death);
        effects.under_attack_events.append(&mut pings);
    }
    if let Some(building) = world.substrate.entities.get_mut(building_id) {
        building
            .passenger_role_mut()
            .occupants_mut()
            .repair_fire_index();
    }
    ares_eval_raid_status(
        &world.substrate.entities,
        &mut world.substrate.call_follow_ups,
        &world.houses,
        building_id,
    );
    world.apply_call_follow_ups(rules, run.effects());
    true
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
/// owner's: a bullet whose firer has expired (`BulletClass::PointerExpired
/// @ 0x004684E0` nulled `+0xB0`) damages with no house.
#[allow(clippy::too_many_arguments)]
fn emit_detonation_receivers<'r>(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    detonation: &ProjectileDetonation,
    warhead: &'r WarheadType,
    trigger_skip: bool,
    prepared: Option<combat_aoe::PreparedArea>,
    out: &mut CombatEmit,
    pings: &mut Vec<UnderAttackEvent>,
) -> (Option<AreaDamageContinuation<'r>>, bool) {
    // Phobos `BulletClass_Logics_NewChecks` (`0x4690D4`) jumps past the whole
    // warhead body—radiation, interceptors, the per-target pass and area
    // damage—straight to the extras (`0x469AA4`).
    if rules.phobos() && trigger_skip {
        return (None, false);
    }
    let (impact_rx, impact_ry, ..) = projectile_impact_cell(detonation.impact);

    // Named location: `BulletClass::Detonate @ 0x004690b0`. Radiation is
    // outside and before the exclusive special-effect chain.
    if let Some(weapon) = detonation
        .payload
        .installed_weapon()
        .and_then(|weapon| world.interner.weapon_type(weapon, rules))
        && weapon.rad_level > 0
        && let Some(rad_warhead) = rules.weapon_warhead(weapon)
    {
        out.effects
            .rad_detonations
            .push(crate::sim::radiation::RadDetonation {
                rx: impact_rx,
                ry: impact_ry,
                rad_level: weapon.rad_level,
                // 46917A/469180 read Weapon+AC -> Warhead+124, which
                // need not be the Bullet's independently constructed warhead.
                spread: super::cell_spread::whole_cells(rad_warhead.cell_spread_f64),
                // Phobos `WeaponTypeExt::RadType` binds the field's type.
                rad_type: weapon.rad_type.clone(),
                // Phobos `CreateInstance(owner, invoker)`: the round's house
                // and firer, kept only when the bound type asks for them.
                // `BulletExt::FirerHouse` / the simulated detonation's
                // `pFiringHouse` stand in after the source Techno expires.
                firing_house: detonation_source_house(
                    &world.substrate.entities,
                    &world.projectiles,
                    detonation,
                    rules,
                ),
                invoker: world
                    .substrate
                    .entities
                    .get(detonation.source_id)
                    .is_some()
                    .then_some(detonation.source_id),
            });
    }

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
        // substitutes `FirerHouse` only in its own `WarheadTypeExt::Detonate`.
        let source_house = world
            .substrate
            .entities
            .get(detonation.source_id)
            .map(|source| source.owner())
            .or_else(|| {
                (detonation.projectile_id == 0 && rules.phobos())
                    .then(|| detonation.payload.source_house())
                    .flatten()
            });
        let weapon = detonation
            .payload
            .installed_weapon()
            .and_then(|weapon| world.interner.weapon_type(weapon, rules));
        // The abduction of a snapped bullet whose weapon is not
        // `Abductor.Temporal` (`sim::abduction`): taken, the bullet is
        // neutered and the effects below give way to applyPermaMC.
        let abducted = match (
            ares_snapped_target(
                &world.substrate.entities,
                &world.terrain_objects,
                &world.projectiles,
                world.map.resolved_terrain.as_ref(),
                detonation,
            ),
            weapon,
        ) {
            (Some(TargetKind::Entity(target)), Some(weapon)) if !weapon.ares_abductor.temporal => {
                world.ares_conduct_abduction(
                    detonation.source_id,
                    target,
                    weapon,
                    rules,
                    overlay_registry,
                    run.effects(),
                )
            }
            _ => false,
        };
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
                && ares_damage_occupants(
                    world,
                    run,
                    rules,
                    overlay_registry,
                    detonation,
                    &mut out.effects,
                )
            {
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
        ) && world.ares_apply_perma_mc(target, house, rules, overlay_registry, run.effects())
        {
            return (None, false);
        }
    }

    // `BulletClass::DetonateAtCoord @ 0x0046978e` is the chain's only
    // conditional arm and the only one that consults the target: it reads the
    // bullet's raw `+0x10c` and calls `What_Am_I` through vtable `+0x2c`,
    // claiming the impact only for RTTI 1 (`UnitClass::What_Am_I
    // @ 0x00746e20`). A cell, dummy-cell or null target is never a UnitClass.
    let special_target = SpecialDetonationTarget {
        is_unit: match detonation.target {
            ProjectileTarget::Entity(id) => world
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit),
            ProjectileTarget::Cell { .. }
            | ProjectileTarget::Terrain(_)
            | ProjectileTarget::None
            | ProjectileTarget::DummyCell => false,
        },
    };
    let special_action =
        projectile_special_detonation_action(SpecialDetonationFlags::of(warhead), special_target);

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

            // `0x00469A69..0x00469A75`: the bullet's live Owner's house;
            // Phobos keeps `BulletExt::FirerHouse` once the owner is gone;
            // Kratos' `0x469A75` hook does the same with its saved source
            // house.
            let source_house = detonation_source_house(
                &world.substrate.entities,
                &world.projectiles,
                detonation,
                rules,
            );
            let area = collect_area_at(
                world,
                rules,
                overlay_registry,
                detonation.impact,
                detonation.payload.area_damage(),
                warhead,
                true,
                (
                    detonation.source_id,
                    source_house,
                    detonation.payload.warhead,
                ),
                prepared,
                run.effects(),
            );
            #[cfg(any(test, feature = "test-support"))]
            append_fixture_tiberium(
                &mut world.receiver_fixture,
                &mut out.effects.tiberium_reduction_requests,
            );
            #[cfg(any(test, feature = "test-support"))]
            out.effects.wall_mutations.extend(area.aoe.wall_mutations);

            #[cfg(any(test, feature = "test-support"))]
            out.effects
                .cell_target_detaches
                .extend(area.aoe.cell_target_detaches);
            // Phobos `BulletClass_Detonate @ 0x46920B`: the warhead's
            // per-target pass (AttachEffect lists, crit) runs before the
            // native area damage, so a target it kills is skipped by the
            // dispatch gates below.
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
                Some(&area.aoe.receivers),
                &mut out.effects,
            );
            out.damage_events.extend(area.aoe.receivers);

            (Some(area.continuation), crit_active)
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
                let immediate = world.projectiles.get(current.projectile_id).is_none();
                // A destroyed building can keep its object until the
                // explosion finishes, even though its health reached zero.
                let live = |entities: &EntityStore, id| {
                    entities
                        .get_with_core(id)
                        .is_some_and(|(_, core)| core.status().is_object_alive() && core.is_alive())
                };
                let source_live = immediate && live(&world.substrate.entities, current.source_id);
                let target_live = immediate
                    && matches!(current.target, ProjectileTarget::Entity(id) if live(&world.substrate.entities, id));
                let source_house = detonation_source_house(
                    &world.substrate.entities,
                    &world.projectiles,
                    &current,
                    rules,
                );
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
                    None,
                    &mut out.effects,
                );
                if immediate {
                    if source_live && !live(&world.substrate.entities, current.source_id) {
                        current.source_id = RAD_NO_ATTACKER;
                    }
                    if target_live
                        && let ProjectileTarget::Entity(id) = current.target
                        && !live(&world.substrate.entities, id)
                    {
                        current.target = ProjectileTarget::None;
                    }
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

/// The house an ordinary bullet detonation's area damage carries, for a
/// worker that gathers the area's receivers ahead of the commit.
pub(crate) fn planned_detonation_house(
    entities: &EntityStore,
    projectiles: &ProjectileStore,
    detonation: &ProjectileDetonation,
    rules: &RuleSet,
) -> Option<InternedId> {
    detonation_source_house(entities, projectiles, detonation, rules)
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
fn bullet_location(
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

/// Bullet469D06..469EBA: one budget, then the typed VoxelAnim arm or the
/// MetallicDebris SHP fallback. Both finish constructors synchronously before
/// the outer cluster successor. Stock Smashing/TRexWH use the empty-list arm;
/// an authored Smashing TIRE list uses the same typed selector as Techno deaths.
fn emit_warhead_debris(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    warhead: &WarheadType,
    source_house: Option<InternedId>,
    out: &mut CombatEmit,
) {
    use crate::sim::voxel_anim::{
        ShpDebrisSource, debris_budget, debris_budget_phobos, kratos_play_expand_debris,
        throw_shp_debris, throw_typed_debris, throw_typed_debris_phobos, typed_debris_count,
    };

    let phobos = rules.phobos();
    let budget = if phobos {
        // Stock `0x469D12` tests the warhead's MaxDebris before Phobos' hook
        // at `0x469D1A`, so a non-positive cap skips everything including the
        // water check and the budget draw.
        if warhead.max_debris <= 0 {
            return;
        }
        if rules.debris_conventional_for(warhead) {
            // Phobos `Hooks.DetonateLogics.cpp:227`: `pThis->GetCell()` is the
            // live Bullet cell, tested before the budget draw.
            let location = bullet_location(&*projectiles, detonation).0;
            if super::detonation_anim::land_at(
                resolved_terrain.as_ref(),
                shared_cell_dummy,
                location,
            ) == i32::from(crate::rules::terrain_rules::LandType::Water.as_index())
            {
                return;
            }
        }
        let budget = debris_budget_phobos(warhead.min_debris, warhead.max_debris, &mut *rng);
        if budget <= 0 {
            return;
        }
        budget
    } else {
        let budget = debris_budget(warhead.min_debris, warhead.max_debris, &mut *rng);
        if budget <= 0 {
            return;
        }
        budget
    };
    let phobos_owner = phobos
        .then(|| detonation_source_house(&substrate.entities, &*projectiles, detonation, rules))
        .flatten();
    let phobos_typed =
        phobos && typed_debris_count(warhead.debris_types.len(), warhead.debris_maximums.len()) > 0;
    let mut custom_debris_anims: Option<Vec<String>> = None;
    let mut shp_source = ShpDebrisSource::RulesMetallicDebris;
    let mut shp_count = rules.general.metallic_debris.len();
    let mut follow_up = None;
    if phobos && !phobos_typed {
        if let Some(raw) = warhead.debris_anims() {
            // `NullableVector<AnimTypeClass*>` resolves each token with
            // `AnimTypeClass::Find`: unknown names are dropped, so a list with
            // no existing animation has `maxIndex < 0` and does nothing.
            let resolved: Vec<String> = raw
                .iter()
                .filter(|name| rules.has_anim_type(name))
                .cloned()
                .collect();
            if resolved.is_empty() {
                return;
            }
            shp_source = ShpDebrisSource::WarheadDebrisAnims;
            shp_count = resolved.len();
            custom_debris_anims = Some(resolved);
        } else if shp_count == 0 {
            // The fallback `[General] MetallicDebris` arm also does nothing
            // when it is empty.
            return;
        }
        follow_up = Some(
            super::destruction_effects::DeathAnimFollowUp::SetAnimOwnerHouseKind(phobos_owner),
        );
    }
    let mut host = WarheadDebrisHost {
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
        receiver_fixture,
        sounds: &mut *sounds,
        projectiles: &mut *projectiles,
        waves: &mut *waves,
        houses: &mut *houses,
        effect_anims,
        resolved_terrain: &mut *resolved_terrain,
        shared_cell_dummy,
        overlay_grid: &mut *overlay_grid,
        smudge_grid_slot: &mut *smudge_grid_slot,
        dirty_cells: &mut *dirty_cells,
        alpha_shapes: &mut *alpha_shapes,
        rules,
        detonation: *detonation,
        anims: &mut out.effects.explosion_effects,
        voxels: &mut out.effects.voxel_debris,
        custom_debris_anims,
        follow_up,
        shp_z_lift: if phobos { 0 } else { 20 },
    };
    // Kratos' `0x469D5C` hook sits inside the stock debris block that Phobos'
    // `0x469D1A` hook skips, so Phobos owns this path while it is enabled.
    let kratos_voxel = rules.kratos_debris.voxel_debris_enabled(rules.kratos())
        && !phobos
        && !warhead.debris_types.is_empty();
    let result = if kratos_voxel {
        let types = rules.warhead_debris_types(warhead);
        kratos_play_expand_debris(
            budget,
            &types,
            &warhead.debris_maximums,
            rules.general.metallic_debris.len(),
            source_house,
            &mut host,
        )
    } else if phobos {
        if phobos_typed {
            let types = rules.warhead_debris_types(warhead);
            let count =
                typed_debris_count(warhead.debris_types.len(), warhead.debris_maximums.len());
            let limit = warhead.debris_types_limit().unwrap_or(count > 1);
            throw_typed_debris_phobos(
                budget,
                &types,
                &warhead.debris_maximums,
                warhead.debris_minimums(),
                limit,
                phobos_owner,
                &mut host,
            )
            .map(|_| ())
        } else {
            throw_shp_debris(budget, shp_source, shp_count, &mut host)
        }
    } else if warhead.debris_types.is_empty() {
        throw_shp_debris(
            budget,
            ShpDebrisSource::RulesMetallicDebris,
            rules.general.metallic_debris.len(),
            &mut host,
        )
    } else {
        let types = rules.warhead_debris_types(warhead);
        // Stock warhead debris keeps the stock cycling selector.
        throw_typed_debris(budget, &types, &warhead.debris_maximums, None, &mut host).map(|_| ())
    };
    if let Err(error) = result {
        // Preserve earlier synchronous births on unsupported authored launch
        // arithmetic, as the existing Techno debris entry does.
        log::debug!("warhead debris stopped outside verified numeric domain: {error}");
    }
}

struct WarheadDebrisHost<'w, 'r> {
    object_placement_scope_depth: u32,
    substrate: &'w mut ObjectSubstrate,
    interner: &'w mut crate::sim::intern::StringInterner,
    terrain_objects: &'w mut TerrainObjectStore,
    ore_growth_config: &'w OreGrowthConfig,
    ore_growth_state: &'w mut OreGrowthState,
    session: &'w ScenarioSession,
    rng: &'w mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &'w mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &'w mut LifecycleTestEvents,
    receiver_fixture: &'w ReceiverFixture,
    sounds: &'w mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &'w mut ProjectileStore,
    waves: &'w mut WaveStore,
    houses: &'w mut Houses,
    effect_anims: &'w EffectAnims,
    resolved_terrain: &'w mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &'w SharedCellDummy,
    overlay_grid: &'w mut Option<OverlayGrid>,
    smudge_grid_slot: &'w mut Option<SmudgeGrid>,
    dirty_cells: &'w mut DirtyCells,
    alpha_shapes: &'w mut AlphaShapes,
    rules: &'r RuleSet,
    detonation: ProjectileDetonation,
    anims: &'w mut Vec<ExplosionEffect>,
    voxels: &'w mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
    custom_debris_anims: Option<Vec<String>>,
    follow_up: Option<super::destruction_effects::DeathAnimFollowUp>,
    /// Stock `0x469E65` lifts SHP debris by 20 leptons after `GetCoords`;
    /// Phobos' hook passes raw `GetCoords()` to both debris arms.
    shp_z_lift: i32,
}

impl crate::sim::voxel_anim::ShpDebrisHost for WarheadDebrisHost<'_, '_> {
    fn rng(&mut self) -> &mut SimRng {
        &mut *self.rng
    }

    fn construct_anim(
        &mut self,
        source: crate::sim::voxel_anim::ShpDebrisSource,
        index: usize,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let name = match source {
            crate::sim::voxel_anim::ShpDebrisSource::RulesMetallicDebris => {
                self.rules.general.metallic_debris.get(index)
            }
            crate::sim::voxel_anim::ShpDebrisSource::WarheadDebrisAnims => self
                .custom_debris_anims
                .as_ref()
                .and_then(|names| names.get(index)),
            crate::sim::voxel_anim::ShpDebrisSource::TypeDebrisAnims => None,
        };
        // Stock 469E50 reads live GetCoords per piece, independently of the
        // impact argument and Inviso-scattered explosion placement, then adds
        // 20 at 469E65. Phobos' replacement keeps raw GetCoords() for both
        // arms (Hooks.DetonateLogics.cpp:239,287).
        let location = bullet_location(&*self.projectiles, &self.detonation).0;
        let coord = crate::sim::anim_class::AnimWorldCoord {
            x: location.x,
            y: location.y,
            z: location.z.wrapping_add(self.shp_z_lift),
        };
        let (kratos_owner_house, kratos_creator) = if self.rules.kratos() {
            kratos_bullet_anim_identity(
                &self.substrate.entities,
                &*self.projectiles,
                &self.detonation,
            )
        } else {
            (None, None)
        };
        emit_debris_anim(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            self.receiver_fixture,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut *self.houses,
            self.effect_anims,
            &mut *self.resolved_terrain,
            self.shared_cell_dummy,
            &mut *self.overlay_grid,
            &mut *self.smudge_grid_slot,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            self.rules,
            name.map(String::as_str),
            coord,
            self.follow_up,
            self.anims,
            kratos_owner_house,
            kratos_creator,
        )
    }

    fn construct_kratos_metallic(
        &mut self,
        index: usize,
        owner_house: Option<InternedId>,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        // Kratos `0x469D5C` takes `pBullet->GetCoords()` once and passes it to
        // `PlayExpandDebirs`; its metallic GameCreate keeps the raw coordinate
        // (no SHP 20-lepton lift) and assigns the firing house as owner.
        let location = bullet_location(&*self.projectiles, &self.detonation).0;
        let coord = crate::sim::anim_class::AnimWorldCoord {
            x: location.x,
            y: location.y,
            z: location.z,
        };
        emit_debris_anim(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            self.receiver_fixture,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut *self.houses,
            self.effect_anims,
            &mut *self.resolved_terrain,
            self.shared_cell_dummy,
            &mut *self.overlay_grid,
            &mut *self.smudge_grid_slot,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            self.rules,
            self.rules
                .general
                .metallic_debris
                .get(index)
                .map(String::as_str),
            coord,
            owner_house.map(super::destruction_effects::DeathAnimFollowUp::Owner),
            self.anims,
            owner_house,
            None,
        )
    }
}

impl crate::sim::voxel_anim::VoxelDebrisHost for WarheadDebrisHost<'_, '_> {
    fn voxel_origin(&self) -> glam::IVec3 {
        // 469DC3..469DCF queries the live Bullet per constructor. Unlike
        // SHP469E50 it adds no 20; VoxelAnim74950C owns its own 10-lepton lift.
        let coord = bullet_location(&*self.projectiles, &self.detonation).0;
        glam::IVec3::new(coord.x, coord.y, coord.z)
    }

    fn construct_voxel(
        &mut self,
        type_id: crate::rules::voxel_anim_type::VoxelAnimTypeId,
        owner_house: Option<InternedId>,
        origin: glam::IVec3,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let admit_inline = callbacks_enabled(self.receiver_fixture);
        emit_debris_voxel(
            &mut *self.substrate,
            &*self.interner,
            &mut *self.terrain_objects,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            &mut *self.projectiles,
            &mut *self.waves,
            &*self.resolved_terrain,
            self.smudge_grid_slot.as_ref(),
            &mut *self.alpha_shapes,
            type_id,
            self.rules.voxel_anim_type(type_id),
            owner_house,
            origin,
            admit_inline,
            self.voxels,
            self.rules,
        )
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
    waves: &mut WaveStore,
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
                    &mut *waves,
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
                ProjectileTarget::Entity(id) => {
                    substrate.entities.get(id).map(|target| target.owner())
                }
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
                waves: &mut *waves,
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
/// weapon's bare `DetonateAtCoord` (`ProjectileDetonationReason::DeathWeapon`)
/// and (VERA-internal, never in retail) a weapon that names no BulletType.
///
/// The selected animation constructs synchronously inside the tail, so its
/// common identity and constructor RNG precede the next cluster's draws.
///
/// `prepared_areas` holds, per detonation in order, area receivers a worker
/// gathered ahead for its first cluster; a missing entry collects as usual.
pub(crate) fn commit_projectile_detonations_inline(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    projectile_detonations: &[ProjectileDetonation],
    prepared_areas: Vec<Option<combat_aoe::PreparedArea>>,
    emit: &mut CombatEmit,
    under_attack_events: &mut Vec<UnderAttackEvent>,
) {
    let mut prepared_areas = prepared_areas.into_iter();
    for request in projectile_detonations {
        // Taken before any early exit, so each request keeps its own entry.
        let mut prepared = prepared_areas.next().flatten();
        let current = world.projectiles.current_detonation(*request);
        let detonation = &current;
        let Some(warhead) = world
            .interner
            .warhead_type(detonation.payload.warhead, rules)
        else {
            log::warn!(
                "Projectile {} dropped: missing serialized warhead {}",
                detonation.projectile_id,
                detonation.payload.warhead
            );
            continue;
        };
        let projectile_type = detonation
            .payload
            .projectile_type()
            .and_then(|projectile| world.interner.projectile_type(projectile, rules));
        // A death weapon and a Phobos instant AttachEffect shot both skip the
        // BulletClass cluster loop and its draws. A grinder weapon's
        // `FireWeaponAtSelf` detonation does the same.
        let single_detonation = matches!(
            detonation.reason,
            crate::sim::projectile::ProjectileDetonationReason::DeathWeapon
                | crate::sim::projectile::ProjectileDetonationReason::AttachEffectShot
                | crate::sim::projectile::ProjectileDetonationReason::GrindingWeapon
        );
        // Phobos `BulletClass_Explodes_AirburstCheck1/2` and Ares
        // BulletClass_Fire_SplitsB (1001A810, hook 0x468FFA) make `Splits`
        // take the airburst arm: one detonation and no outer cluster draws.
        let (clusters, cluster_draws) = match projectile_type {
            Some(projectile) if !projectile.airburst_arm(rules.phobos()) && !single_detonation => {
                (projectile.cluster.max(0), true)
            }
            _ => (1, false),
        };
        let mut coordinate = detonation.impact;
        // Production impacts retain their Bullet until this transaction ends.
        // Bare death weapons and explicit component fixtures may supply only
        // the temporary Bullet packet; do not invent a second alive flag.
        let represented_bullet = world.projectiles.get(detonation.projectile_id).is_some();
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
            // Phobos `BulletClass_Logics_NewChecks` (`0x4690D4`): when
            // `ShakeIsLocal` resolves true and `TacticalClass::CoordsToClient`
            // reports the detonation outside the current view, the hook
            // returns `SkipShaking` (`0x469130`). That skips only the axis
            // pair draws below and still runs the detonation body.
            let local_shake_visible = !rules.shake_is_local_for(warhead)
                || world.local_tactical_view.is_none_or(|view| {
                    let point = crate::util::lepton::absolute_leptons_to_screen(
                        clustered.impact.x,
                        clustered.impact.y,
                        clustered.impact.z,
                    );
                    view.contains_world_point(point)
                });
            // BulletClass::DetonateAtCoord prologue @0x004690B0 reads each
            // axis pair before its special/damage chain (0x004690CE..0x0046912B).
            // The native tests either bound for nonzero, then calls the shared
            // RandomRanged @0x0065C7E0 on g_MainRng @0x00886B88, X before Y.
            let shake_x = (!trigger_skip
                && local_shake_visible
                && (warhead.shake_x_lo != 0 || warhead.shake_x_hi != 0))
                .then(|| {
                    world
                        .main_rng
                        .next_range_i32_inclusive(warhead.shake_x_lo, warhead.shake_x_hi)
                });
            let shake_y = (!trigger_skip
                && local_shake_visible
                && (warhead.shake_y_lo != 0 || warhead.shake_y_hi != 0))
                .then(|| {
                    world
                        .main_rng
                        .next_range_i32_inclusive(warhead.shake_y_lo, warhead.shake_y_hi)
                });
            if shake_x.is_some() || shake_y.is_some() {
                world
                    .screen_shake_updates
                    .emit(crate::sim::combat::ScreenShakeUpdate {
                        x: shake_x,
                        y: shake_y,
                    });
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
                prepared.take(),
                emit,
                under_attack_events,
            );
            let outer_explosion_effects = emit.effects.explosion_effects.split_off(explosion_start);
            let outer_anim_requests = emit.effects.smudge_spawn_requests.split_off(smudge_start);
            let area_result = commit_area_with_dispatch_into(
                world,
                run,
                &emit.damage_events[damage_start..],
                rules,
                overlay_registry,
                &mut emit.effects,
                under_attack_events,
            );
            if let Some(context) = area_continuation {
                let tail = continue_area_damage(
                    world,
                    run,
                    rules,
                    overlay_registry,
                    context,
                    area_result,
                    under_attack_events,
                );
                emit.effects.append(tail);
            }
            emit.effects
                .explosion_effects
                .extend(outer_explosion_effects);
            //469A88..469A94: ordinary AreaDamage may synchronously remove
            // its Bullet. Return before Inviso/selection/debris; the outer
            //469038 alive gate also skips all remaining cluster draws.
            if area_continuation.is_some()
                && represented_bullet
                && (world.projectiles.get(detonation.projectile_id).is_none()
                    || world
                        .substrate
                        .pending_delete
                        .contains_object(&detonation.projectile_id))
            {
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
                    outer_anim_requests,
                    &mut emit.effects.smudge_spawn_requests,
                );
                world.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
                break;
            }
            let anim_start = emit.effects.smudge_spawn_requests.len();
            let live_tail = world.projectiles.current_detonation(clustered);
            let inviso = live_tail
                .payload
                .projectile_type()
                .and_then(|id| world.interner.projectile_type(id, rules))
                .is_some_and(|kind| kind.inviso);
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
                &mut world.waves,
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
                emit,
            );
            let mut anim_requests = outer_anim_requests;
            anim_requests.extend(emit.effects.smudge_spawn_requests.split_off(anim_start));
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
            //46A2A1..46A2FB returns immediately after the nullify Anim.
            // The ordinary outer cluster successor still follows that return.
            if area_continuation.is_none() || area_result != AreaDamageResult::IronCurtain {
                let source_house = receiver_helpers::detonation_source_house(
                    &world.substrate.entities,
                    &world.projectiles,
                    &live_tail,
                    rules,
                );
                emit_warhead_debris(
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
                    &world.receiver_fixture,
                    &mut world.sound_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    &mut world.houses,
                    &world.effect_anims,
                    &mut world.map.resolved_terrain,
                    &world.map.shared_cell_dummy,
                    &mut world.map.overlay_grid,
                    &mut world.map.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    &live_tail,
                    warhead,
                    source_house,
                    emit,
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
                    world.apply_call_follow_ups(
                        rules,
                        &mut crate::sim::world::FrameEffects::empty(),
                    );
                }
            }
            if cluster_draws {
                let (scatter_min, scatter_max) = if rules.phobos() {
                    (
                        projectile_type
                            .map(|projectile| projectile.cluster_scatter_min)
                            .unwrap_or(0x100),
                        projectile_type
                            .map(|projectile| projectile.cluster_scatter_max)
                            .unwrap_or(0x200),
                    )
                } else {
                    (0x100, 0x200)
                };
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
        // Wasm module `Detonated` (RFC 0001 appendix 4.3) once the whole
        // detonation is done, only for a projectile that was fired.
        if represented_bullet
            && let Some(event) =
                ModuleEvent::detonated(&world.trigger_runtime, &world.interner, rules, detonation)
        {
            world.raise_module_event(rules, run.effects(), event);
        }
    }
}

pub(crate) fn commit_projectiles(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    detonations: &[ProjectileDetonation],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> LogicProjectileCommit {
    commit_projectiles_with_areas(world, run, detonations, Vec::new(), rules, overlay_registry)
}

/// [`commit_projectiles`] with area receivers a worker gathered ahead: one
/// entry per detonation, in order (see [`commit_projectile_detonations_inline`]).
pub(crate) fn commit_projectiles_with_areas(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    detonations: &[ProjectileDetonation],
    prepared_areas: Vec<Option<combat_aoe::PreparedArea>>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> LogicProjectileCommit {
    let mut emit = CombatEmit::default();
    let mut under_attack_events = Vec::new();
    commit_projectile_detonations_inline(
        world,
        run,
        rules,
        overlay_registry,
        detonations,
        prepared_areas,
        &mut emit,
        &mut under_attack_events,
    );

    debug_assert!(emit.remove_attack.is_empty());
    debug_assert!(emit.fire_events.is_empty());
    debug_assert!(emit.spawn_target_updates.is_empty());

    LogicProjectileCommit {
        effects: emit.effects,
        under_attack_events,
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "ifv_area_receipt_tests.rs"]
mod ifv_area_receipt_tests;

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
