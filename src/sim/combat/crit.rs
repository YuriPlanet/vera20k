//! Phobos warhead critical hits and the per-target warhead pass that carries
//! them.
//!
//! Native identity: `WarheadTypeExt::Detonate`'s per-target prefix and pass
//! (`src/Ext/WarheadType/Detonate.cpp:156..199`), `DetonateOnOneUnit`
//! (`201..275`), `GetCritChance`/`ApplyCrit` (`525..608`, `735..778`), called
//! from the `BulletClass_Detonate @ 0x46920B` and `MapClass_DamageArea
//! @ 0x489286` hooks. The pass runs before the native area damage, so a hit
//! it kills is already gone when the main warhead dispatches.
//!
//! RESIDUALS:
//! - Of `PossibleCellSpreadDetonate`'s members VERA reads the AttachEffect
//!   lists, shield modifiers, `RemoveMindControl`, `RemoveDisguise`,
//!   `CanKill`, `RemoveParasite`, `CellSpread.Cylinder`, `ChangeOwner`,
//!   building sell/undeploy (including `BuildingUndeploy.Leave`'s threat
//!   search), `Taunt`, `ReverseEngineer`, `ReturnWarhead`,
//!   `PenetratesTransport` and `ConvertN`.
//! - `DetonateOnAllMapObjects` is implemented in
//!   `world_receiver::plan_detonate_on_all_map_objects`; `UnlimboDetonate`
//!   is planned by `world_receiver::plan_unlimbo_detonate` with the
//!   limbo-launch owner attach in `world_fire`. `Detonate`'s earlier
//!   `CreateGap` arm is planned in `shroud_refresh`; `InterceptBullets`
//!   is still not ported. `Reveal`, `TransactMoney`, `SpawnsCrate`, `LaunchSW`
//!   and their display keys are.
//! - `UnlimboDetonate.KeepSelected` keeps its hidden limbo-launcher selection
//!   in the per-unit `FootParasite` link memo; `MapClass::UnselectAll` clears
//!   that memo with the ordinary selection.
//! - `Crit.SuppressWhenIntercepted` is read but VERA tracks no intercepted
//!   bullet, so the bullet's `false` value never suppresses.

use super::effects::DeathEffects;
use super::receiver_call::EntityDamageEvent;
use super::world_receiver::{
    ReceiverRun, apply_area_damage_in_run, commit_projectiles, commit_receiver,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::phobos_crit::{AffectedTarget, PhobosAbilityFlags};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::combat::veterancy::{VeterancyRank, has_weapon_ability};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::production;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::gated::LifecycleTestEvents;

/// The per-detonation crit state `WarheadTypeExt::Detonate` sets before its
/// per-target pass: the firer's chance once, and the dice buffer the whole
/// detonation shares unless `Crit.ApplyChancePerTarget` is set.
pub(crate) struct CritRoll {
    chance: f64,
    buffer: f64,
    per_target: bool,
    /// `ReturnWarhead_RandomBuffer`: `Some` when the per-detonation draw
    /// happened; per-target chance reads draw fresh values instead.
    return_buffer: Option<f64>,
}

impl CritRoll {
    /// The detonation's draws, in order: the crit buffer, the
    /// `ReturnWarhead` buffer and the `Crit.ActiveChanceAnims` pick.
    fn draw<'r>(
        rng: &mut SimRng,
        rules: &RuleSet,
        warhead: &'r WarheadType,
        chance: f64,
    ) -> (Self, Option<&'r str>) {
        let crit = &warhead.crit;
        let globals = rules.crit_globals();
        let mut roll = Self {
            chance,
            buffer: 0.0,
            per_target: true,
            return_buffer: None,
        };
        if !at_impact(rules, warhead) {
            return (roll, None);
        }
        roll.per_target = crit.apply_chance_per_target(globals);
        if !roll.per_target {
            roll.buffer = rng.random_double();
        }
        // `ReturnWarhead_RandomBuffer`: shared by every target unless the
        // warhead asks for a fresh chance per target.
        if !crit.return_warhead_apply_chance_per_target(globals) {
            roll.return_buffer = Some(rng.random_double());
        }
        // One random pick per detonation, even when every target later fails a
        // gate: `CreateRandomAnim` draws before it constructs.
        let anims = crit.active_chance_anims();
        let anim = (!anims.is_empty() && chance > 0.0).then(|| random_anim(rng, anims));
        (roll, anim)
    }
}

/// `AnimExt::CreateRandomAnim`'s pick (`Ext/Anim/Body.cpp:407..432`).
fn random_anim<'r>(rng: &mut SimRng, anims: &'r [String]) -> &'r str {
    let last = i32::try_from(anims.len() - 1).expect("native anim count fits i32");
    &anims[rng.next_range_i32_inclusive(0, last) as usize]
}

pub(super) fn at_impact(rules: &RuleSet, warhead: &WarheadType) -> bool {
    warhead
        .apply_per_target_effects_on_detonate
        .unwrap_or_else(|| rules.crit_globals().apply_per_target_effects_on_detonate())
}

/// Phobos `WarheadTypeExt::ApplyBuildingUndeploy` (`Detonate.cpp:287..377`):
/// `BuildingSell` has priority; otherwise `BuildingUndeploy` starts the same
/// `Sell(1)` (`SellOrder::Computer`) path after setting the building's archive
/// target. With `BuildingUndeploy.Leave=yes`, the target is chosen by the
/// threat-weighted retreat search ([`building_undeploy_leave_cell`]); otherwise
/// it stays on the building cell (offset by one cell for wide/tall
/// foundations).
enum BuildingAction {
    None,
    Sell,
    Undeploy { archive_target: Option<(u16, u16)> },
}

struct BuildingActionCtx<'a> {
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    houses: &'a Houses,
    house_alliances: &'a HouseAlliances,
    ares_firestorm: &'a crate::sim::ares_firestorm::FirestormHouses,
    rules: &'a RuleSet,
    session: &'a crate::sim::scenario_session::ScenarioSession,
    map: &'a crate::sim::world::WorldMap,
    terrain_objects: &'a crate::sim::terrain_object::TerrainObjectStore,
    occupancy: &'a crate::sim::occupancy::OccupancyGrid,
    raw_cell_occupation: &'a crate::sim::occupancy::RawCellOccupationGrid,
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    rng: &'a mut SimRng,
    warhead: &'a WarheadType,
}

/// Phobos `WarheadTypeExt::ApplyBuildingUndeploy` (`Detonate.cpp:287..377`):
/// `BuildingSell` has priority; otherwise `BuildingUndeploy` starts the same
/// `Sell(1)` (`SellOrder::Computer`) path after setting the building's archive
/// target. With `BuildingUndeploy.Leave=yes`, the target is chosen by the
/// threat-weighted retreat search ([`building_undeploy_leave_cell`]); otherwise
/// it stays on the building cell (offset by one cell for wide/tall
/// foundations).
fn plan_building_action(ctx: &mut BuildingActionCtx<'_>, target_id: u64) -> BuildingAction {
    let Some(entity) = ctx.entities.get(target_id) else {
        return BuildingAction::None;
    };
    if !entity.category().is_structure() {
        return BuildingAction::None;
    }
    let type_ref = entity.type_ref();
    let Some(object) = ctx.interner.object_type(type_ref, ctx.rules) else {
        return BuildingAction::None;
    };
    let is_strange = object.is_1x1_with_undeploy();
    let undeploys = object.undeploys_into.is_some();
    let construction_yard = object.construction_yard;
    let (width, height) = object.foundation.dimensions();
    let width = i32::from(width);
    let height = i32::from(height);
    let mission = ctx
        .entities
        .get_with_hot(target_id)
        .and_then(|(_, hot)| hot.mission().effective().known());

    if ctx.warhead.building_sell {
        if (production::can_sell_building(
            ctx.entities,
            ctx.interner,
            ctx.ares_firestorm,
            ctx.rules,
            target_id,
        ) && !is_strange)
            || ctx.warhead.building_sell_ignore_unsellable
        {
            return BuildingAction::Sell;
        }
        return BuildingAction::None;
    }
    if !ctx.warhead.building_undeploy
        || !undeploys
        || matches!(
            mission,
            Some(crate::sim::mission::MissionType::Construction)
                | Some(crate::sim::mission::MissionType::Selling)
        )
        || (construction_yard && !ctx.session.game_options().mcv_redeploy)
    {
        return BuildingAction::None;
    }
    let cell = crate::sim::deploy::building_own_map_cell(
        ctx.entities
            .get(target_id)
            .expect("building was read above"),
        ctx.map.resolved_terrain.as_ref(),
    );
    let mut archive_target = None;
    if let Some((rx, ry)) = cell {
        let mut cx = i32::from(rx);
        let mut cy = i32::from(ry);
        if width > 2 || height > 2 {
            cx = cx.saturating_add(1);
            cy = cy.saturating_add(1);
        }
        if ctx.warhead.building_undeploy_leave
            && let Some((leave_x, leave_y)) =
                building_undeploy_leave_cell(ctx, target_id, width, height, cx, cy)
        {
            cx = i32::from(leave_x);
            cy = i32::from(leave_y);
        }
        if let (Ok(cx), Ok(cy)) = (u16::try_from(cx), u16::try_from(cy)) {
            archive_target = Some((cx, cy));
        }
    }
    BuildingAction::Undeploy { archive_target }
}

/// Phobos `BuildingUndeploy.Leave` (`Detonate.cpp:314..370`): scan armed,
/// non-allied items within 20 cells, record their cost in 16 directions,
/// pick the direction with the largest weighted threat (or one uniformly at
/// random when none), move 14 cells opposite the threat and snap to a
/// passable footprint of `width + 2` by `height + 2` cells.
fn building_undeploy_leave_cell(
    ctx: &mut BuildingActionCtx<'_>,
    target_id: u64,
    width: i32,
    height: i32,
    own_x: i32,
    own_y: i32,
) -> Option<(u16, u16)> {
    use crate::util::direction_tables::facing16_from_delta;
    let (building_owner, building_coord, dest_speed_type, dest_movement_zone) = {
        let (building, status) = ctx.entities.get_with_status(target_id)?;
        let object = ctx.interner.object_type(building.type_ref(), ctx.rules)?;
        let coord = crate::sim::movement::ground_pose::object_location(
            building,
            status.on_bridge(),
            ctx.map.resolved_terrain.as_ref(),
        );
        let destination = object
            .undeploys_into
            .as_deref()
            .and_then(|name| ctx.rules.object(name))?;
        (
            building.owner(),
            coord,
            destination.speed_type,
            destination.movement_zone,
        )
    };
    let mut record = [0_i32; 16];
    let terrain = ctx.map.resolved_terrain.as_ref();
    let scan_radius = 20 * 256_i32;
    for (_, entity, core) in ctx.entities.iter_with_core() {
        if entity.stable_id() == target_id {
            continue;
        }
        let status = core.status();
        if !status.is_object_alive()
            || status.in_limbo()
            || core.health().current() <= 0
            || status.is_dying()
            || entity.sinking().is_active()
        {
            continue;
        }
        if ctx
            .house_alliances
            .is_allied(ctx.interner, building_owner, entity.owner())
        {
            continue;
        }
        let Some(item_type) = ctx.interner.object_type(entity.type_ref(), ctx.rules) else {
            continue;
        };
        if !item_type
            .weapon_list
            .iter()
            .chain(item_type.elite_weapon_list.iter())
            .any(Option::is_some)
        {
            continue;
        }
        let coord =
            crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), terrain);
        if i64::from(crate::util::native_x87::distance_3d_leptons(
            [building_coord.x, building_coord.y, building_coord.z],
            [coord.x, coord.y, coord.z],
        )) > i64::from(scan_radius)
        {
            continue;
        }
        let facing = facing16_from_delta(
            coord.x.wrapping_sub(building_coord.x),
            coord.y.wrapping_sub(building_coord.y),
        );
        let direction = (facing >> 12) as usize & 15;
        record[direction] = record[direction].wrapping_add(item_type.cost);
    }
    let mut costs = 0_i32;
    let mut dir = 0_i32;
    for i in 16_i32..32 {
        let mut new_costs = 0_i32;
        for j in -7_i32..8 {
            let index = ((i + j) & 15) as usize;
            new_costs = new_costs.wrapping_add((8 - j.abs()) * record[index]);
        }
        if new_costs > costs {
            dir = i - 16;
            costs = new_costs;
        }
    }
    if costs == 0 {
        dir = ctx.rng.next_range_i32_inclusive(0, 15);
    }
    let radian = -(((dir - 4) as f64 / 16.0) * std::f64::consts::TAU);
    let dx = (14.0 * libm::cos(radian)) as i16 as i32;
    let dy = (14.0 * libm::sin(radian)) as i16 as i32;
    let seed = (own_x.wrapping_sub(dx), own_y.wrapping_add(dy));
    let query = crate::sim::find_nearby_cell::NearbyArgs::plain(
        crate::sim::find_nearby_cell::PassabilityArgs {
            speed_type: dest_speed_type,
            required_zone_id: None,
            movement_zone: dest_movement_zone,
            bridge_aware_zone: false,
        },
        crate::sim::find_nearby_cell::NearbyFootprint::new(width + 2, height + 2),
    );
    let found = crate::sim::find_nearby_cell::nearby_passable_cell(
        ctx.playfield_bounds,
        ctx.playfield_size_height,
        ctx.occupancy,
        ctx.raw_cell_occupation,
        ctx.entities,
        ctx.terrain_objects,
        ctx.map.zone_grid.as_ref(),
        ctx.map.path_grid.as_deref(),
        terrain,
        ctx.map.overlay_grid.as_ref(),
        ctx.session.binary_frame(),
        seed,
        query,
    );
    // Native `TryGetCellAt(cell)`: a nearby-search miss keeps the 14-cell
    // seed, but an out-of-map cell leaves the archive target unset.
    found.or_else(|| {
        (seed.0 >= 0
            && seed.1 >= 0
            && seed.0 <= i32::from(i16::MAX)
            && seed.1 <= i32::from(i16::MAX)
            && crate::sim::world::map_cell_in_bounds(
                ctx.playfield_bounds,
                ctx.playfield_size_height,
                (seed.0 as i16, seed.1 as i16),
            ))
        .then(|| (seed.0 as u16, seed.1 as u16))
    })
}
/// Phobos `WarheadTypeExt::Detonate` (`Detonate.cpp:156..199`): `Crit_CurrentChance = GetCritChance(owner)`;
/// when the warhead has a per-target effect or a chance, the crit and
/// `ReturnWarhead` buffers and `Crit.ActiveChanceAnims`; then
/// `DetonateOnOneUnit` on every Techno in the CellSpread (collected in native
/// UniqueID order, including the firer), or on `intended_target` (the bullet's
/// target, or `DamageAreaTarget`) within 64 leptons of `impact`. `source_house`
/// is the hook's house; a direct `DamageArea` without one takes the owner's
/// (`0x489286`). Returns `Crit_Active`, which the damage-animation selection
/// reads.
///
/// `receiver_hook` is Phobos `TechnoClass_ReceiveDamage_Shield`
/// (`Ext/Techno/Hooks.ReceiveDamage.cpp:40..46`): with
/// `ApplyPerTargetEffectsOnDetonate=no`, the per-target pass runs from
/// `ReceiveDamage` for the damaged target alone, with `coords = {0,0,0}`,
/// fresh crit/return dice, and no detonation-level prefix.
#[allow(clippy::too_many_arguments)]
pub(crate) fn detonate(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_id: u64,
    source_house: Option<InternedId>,
    impact: ProjectileCoord,
    intended_target: Option<u64>,
    source_damage: i32,
    effects: &mut DeathEffects,
    receiver_hook: bool,
    bullet_firepower_multiplier: Option<crate::util::native_x87::NativeF64Bits>,
    distance_leptons: Option<i32>,
) -> bool {
    if !rules.phobos() {
        return false;
    }
    let house = source_house.or_else(|| {
        world
            .substrate
            .entities
            .get(source_id)
            .map(|source| source.owner())
    });
    if !receiver_hook {
        if let Some(firing_house) = house
            && warhead.create_gap != 0
        {
            match crate::sim::world::shroud_refresh::plan_warhead_create_gap(
                &world.session,
                &world.houses,
                &world.house_alliances,
                &world.interner,
                firing_house,
                impact,
                warhead.create_gap,
            ) {
                crate::sim::world::shroud_refresh::WarheadCreateGapAction::None => {}
                crate::sim::world::shroud_refresh::WarheadCreateGapAction::Clear {
                    current,
                    center,
                    radius,
                } => {
                    world.fog.apply_create_gap_circle(current, center, radius);
                }
                crate::sim::world::shroud_refresh::WarheadCreateGapAction::Reshroud(targets) => {
                    for other in targets {
                        world.house_maps().reshroud(Some(other), rules);
                    }
                }
            }
        }
        if let Some(firing_house) = house
            && warhead.reveal != 0
        {
            if warhead.reveal < 0 {
                let context =
                    crate::sim::world::UninitContext::new(rules).with_effects(run.effects());
                world.reveal_entire_map(Some(firing_house), context);
            } else {
                let cell = (
                    crate::util::lepton::lepton_to_cell(impact.x).clamp(0, i32::from(u16::MAX))
                        as u16,
                    crate::util::lepton::lepton_to_cell(impact.y).clamp(0, i32::from(u16::MAX))
                        as u16,
                );
                let radius = warhead.reveal.clamp(0, i32::from(u16::MAX)) as u16;
                let scope_depth = world.object_placement_scope_depth();
                let playfield_bounds = world.playfield_bounds();
                let playfield_size_height = world.playfield_size_height();
                crate::sim::world::shroud_refresh::reveal_warhead_around(
                    scope_depth,
                    &world.substrate.occupancy,
                    &mut world.substrate.entities,
                    &mut world.substrate.discovery_follow_ups,
                    &world.interner,
                    &world.session,
                    &mut world.fog,
                    &mut world.houses,
                    world.map.resolved_terrain.as_ref(),
                    &mut world.dirty_cells,
                    &mut world.power_states,
                    &world.trigger_runtime,
                    &world.house_alliances,
                    &world.reveal_viewers,
                    playfield_bounds,
                    playfield_size_height,
                    firing_house,
                    cell,
                    radius,
                    rules,
                    run.effects(),
                );
            }
        }
        // Phobos `WarheadTypeExt::Detonate`'s per-house prefix (`Detonate.cpp:49..154`):
        // these run once per detonation, independent of
        // `ApplyPerTargetEffectsOnDetonate`.
        if let Some(firing_house) = house
            && warhead.transact_money != 0
        {
            world.add_credits(firing_house, warhead.transact_money);
            if warhead.transact_money_display {
                let (anchor_id, coord) = if warhead.transact_money_display_at_firer
                    && let Some(source) = world.substrate.entities.get(source_id)
                {
                    let coord =
                        crate::sim::movement::ground_pose::position_world_coord(&source.position);
                    (
                        source_id,
                        ProjectileCoord {
                            x: coord.x,
                            y: coord.y,
                            z: coord.z,
                        },
                    )
                } else {
                    (intended_target.unwrap_or(source_id), impact)
                };
                if world.substrate.entities.get(anchor_id).is_some() {
                    let text = crate::sim::bounty::BountyText {
                        entity_id: anchor_id,
                        amount: warhead.transact_money,
                        coord,
                        z_offset: 0,
                        display_to: Some(warhead.transact_money_display_houses),
                        display_owner: Some(firing_house),
                        pixel_offset: warhead.transact_money_display_offset,
                    };
                    run.effects().emit_bounty_text(
                        crate::sim::world::client_world(
                            &world.session,
                            &world.interner,
                            &world.houses,
                            &world.house_alliances,
                            &world.fog,
                            world.map.resolved_terrain.as_ref(),
                            &world.substrate.entities,
                            &world.sound_events,
                            &world.super_weapons,
                        ),
                        rules,
                        text,
                    );
                }
            }
        }
        if !warhead.spawns_crate_types.is_empty()
            && let Some(registry) = overlay_registry
        {
            let dice = world.scenario_rng.random_double();
            let mut sum = 0.0_f32;
            for weight in &warhead.spawns_crate_weights {
                sum += *weight as f32;
            }
            let mut sum2 = 0.0_f32;
            let mut chosen = None;
            for (index, weight) in warhead.spawns_crate_weights.iter().enumerate() {
                sum2 += *weight as f32;
                if dice < f64::from(sum2 / sum) {
                    chosen = Some(index);
                    break;
                }
            }
            if let Some(index) = chosen
                && let Some(&powerup) = warhead.spawns_crate_types.get(index)
            {
                let cell = (
                    crate::util::lepton::lepton_to_cell(impact.x)
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    crate::util::lepton::lepton_to_cell(impact.y)
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                );
                let playfield_bounds = world.playfield_bounds();
                let playfield_size_height = world.playfield_size_height();
                crate::sim::crates::place_warhead_spawn_crate(
                    playfield_bounds,
                    playfield_size_height,
                    &mut world.substrate,
                    &mut world.interner,
                    &mut world.terrain_objects,
                    &world.ore_growth_config,
                    &mut world.ore_growth_state,
                    &world.session,
                    &world.debug_tools,
                    &mut world.object_placement_scope,
                    &mut world.scenario_rng,
                    &mut world.native_unique_ids,
                    &mut world.load_objects,
                    &mut world.lifecycle_test_events,
                    &mut world.sound_events,
                    &mut world.lighting_sources,
                    &mut world.projectiles,
                    &world.houses,
                    &mut world.map,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    registry,
                    cell,
                    powerup,
                );
            }
        }
        if let Some(firing_house) = house
            && !warhead.launch_sw.is_empty()
        {
            let cell = (
                crate::util::lepton::lepton_to_cell(impact.x).clamp(0, i32::from(u16::MAX)) as u16,
                crate::util::lepton::lepton_to_cell(impact.y).clamp(0, i32::from(u16::MAX)) as u16,
            );
            crate::sim::superweapon::phobos_launch::apply_warhead_launch_sw(
                world,
                rules,
                firing_house,
                warhead,
                cell,
                intended_target.unwrap_or(source_id),
                impact,
                overlay_registry,
                run.effects(),
            );
        }
    }
    if !receiver_hook && !at_impact(rules, warhead) {
        return false;
    }
    let chance = get_crit_chance(
        &world.substrate.entities,
        &world.interner,
        rules,
        warhead,
        source_id,
    );
    // `PossibleCellSpreadDetonate` (`WarheadType/Body.cpp:495..516`), of which
    // VERA reads the AttachEffect lists, the PenetratesTransport level and the
    // shield attach/remove/break/respawn/self-healing members.
    let attach = !warhead.attach_effect.is_empty();
    let shield_modifiers = warhead.shield.has_per_target_modifier();
    let removes_mind_control = warhead.remove_mind_control;
    let removes_disguise = warhead.remove_disguise;
    let changes_owner = warhead.change_owner;
    let building_action = warhead.building_sell || warhead.building_undeploy;
    let taunt = warhead.taunt;
    let reverse_engineer = warhead.reverse_engineer;
    let return_warhead_enabled = warhead.return_warhead.is_some();
    let penetrates_transport = warhead.penetrates_transport_level > 0;
    let converts = !warhead.convert_pairs.is_empty();
    if !(attach
        || chance > 0.0
        || shield_modifiers
        || removes_mind_control
        || removes_disguise
        || changes_owner
        || building_action
        || taunt
        || reverse_engineer
        || converts
        || return_warhead_enabled
        || penetrates_transport)
    {
        return false;
    }
    let (roll, active_chance_anim) =
        CritRoll::draw(&mut world.scenario_rng, rules, warhead, chance);
    if let Some(name) = active_chance_anim {
        // Constructed at the coordinates, owned by the firing house.
        spawn_anim_at_coord(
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
            rules,
            name,
            world_coord(impact),
            source_id,
            house,
            None,
        );
    }
    let invoker = (source_id != 0).then_some(source_id);
    let mut active = false;
    // Phobos `WarheadTypeExt::Detonate` collects its own CellSpread set in
    // `getCellSpreadItemsExt` order, independent of the native damage
    // receivers (which exclude the firer when `AllowDamageOnSelf=no`).
    let targets = if receiver_hook {
        intended_target.into_iter().collect::<Vec<_>>()
    } else if warhead.cell_spread_f64 > 0.0 {
        super::phobos_airburst::cell_spread_technos(
            &world.substrate.occupancy,
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &world.session,
            world.map.resolved_terrain.as_ref(),
            rules,
            impact,
            warhead.cell_spread_f64,
            warhead.cell_spread_cylinder,
        )
    } else {
        detonation_targets(
            &world.substrate.entities,
            world.map.resolved_terrain.as_ref(),
            impact,
            intended_target,
        )
    };
    for target_id in targets {
        if !can_detonate_on(
            &world.substrate.entities,
            &world.interner,
            &world.session,
            &world.house_alliances,
            &world.houses,
            world.map.resolved_terrain.as_ref(),
            rules,
            warhead,
            house,
            target_id,
            invoker,
        ) {
            continue;
        }
        // Phobos `DetonateOnOneUnit`: RemoveMindControl and RemoveDisguise run
        // ahead of the shield, AttachEffect and Crit blocks. Freeing a normal
        // controller restores the victim's house, which later effects use.
        let mut target_house = house;
        if removes_mind_control {
            let controller = world
                .substrate
                .entities
                .get(target_id)
                .and_then(|target| target.seldom.mind_control.controller());
            if let Some(controller) = controller {
                let silent = warhead
                    .remove_mind_control_silent
                    .unwrap_or(rules.mind_control.remove_mind_control_silent);
                world.free_unit_with_silent(
                    controller,
                    target_id,
                    rules,
                    overlay_registry,
                    run.effects(),
                    silent,
                );
                target_house = world
                    .substrate
                    .entities
                    .get(target_id)
                    .map(|target| target.owner())
                    .or(target_house);
            }
        }
        if changes_owner && let Some(firing_house) = house {
            let immune = world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| {
                    target.seldom.mind_control.is_mind_controlled()
                        || (warhead.change_owner_set_as_mind_control
                            && world
                                .object_type(target.type_ref(), rules)
                                .is_some_and(|object| object.immune_to_psionics))
                });
            if !immune {
                if warhead.change_owner_set_as_mind_control {
                    world.change_owner_by_mind_control(
                        target_id,
                        firing_house,
                        rules,
                        overlay_registry,
                        run.effects(),
                    );
                    if let Some(target) = world.substrate.entities.get_mut(target_id) {
                        target.seldom.mind_control.mark_unit_mind_controlled();
                    }
                    if let Some(anim) = warhead.change_owner_mind_control_anim.as_deref() {
                        let scope_depth = world.object_placement_scope_depth();
                        crate::sim::capture_manager::attach_control_ring(
                            scope_depth,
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
                            target_id,
                            anim,
                            rules,
                            Some(&world.houses),
                        );
                    }
                } else {
                    world.change_owner_with_rules(
                        target_id,
                        firing_house,
                        rules,
                        overlay_registry,
                        run.effects(),
                    );
                }
            }
        }
        if !warhead.convert_pairs.is_empty()
            && let Some(target) = world.substrate.entities.get(target_id)
        {
            let target_owner = target.owner();
            let target_category = target.category();
            let target_type_ref = target.type_ref();
            if matches!(
                target_category,
                crate::map::entities::EntityCategory::Infantry
                    | crate::map::entities::EntityCategory::Unit
                    | crate::map::entities::EntityCategory::Aircraft
            ) && let Some(target_object) = world.interner.object_type(target_type_ref, rules)
            {
                let target_type_id = target_object.id.clone();
                let chosen = warhead
                    .convert_pairs
                    .iter()
                    .find(|pair| {
                        let house_ok = house.is_none_or(|owner| {
                            crate::sim::combat::can_target_house(
                                pair.affects_house,
                                owner,
                                target_owner,
                                &world.houses,
                                &world.house_alliances,
                                &world.interner,
                            )
                        });
                        let type_ok = pair.from_types.is_empty()
                            || pair
                                .from_types
                                .iter()
                                .any(|from| from.eq_ignore_ascii_case(&target_type_id));
                        house_ok && type_ok
                    })
                    .cloned();
                if let Some(pair) = chosen {
                    let destination = crate::rules::superweapon_type::DeliveryType {
                        category: crate::rules::object_type::ObjectCategory::from(target_category),
                        id: pair.to_type,
                    };
                    world.convert_techno_type(target_id, &destination, rules, run.effects());
                }
            }
        }
        if building_action {
            let playfield_bounds = world.playfield_bounds();
            let playfield_size_height = world.playfield_size_height();
            let action = plan_building_action(
                &mut BuildingActionCtx {
                    entities: &world.substrate.entities,
                    interner: &world.interner,
                    houses: &world.houses,
                    house_alliances: &world.house_alliances,
                    ares_firestorm: &world.ares_firestorm,
                    rules,
                    session: &world.session,
                    map: &world.map,
                    terrain_objects: &world.terrain_objects,
                    occupancy: &world.substrate.occupancy,
                    raw_cell_occupation: &world.substrate.raw_cell_occupation,
                    playfield_bounds,
                    playfield_size_height,
                    rng: &mut world.scenario_rng,
                    warhead,
                },
                target_id,
            );
            match action {
                BuildingAction::None => {}
                BuildingAction::Sell => {
                    if let Some(entity) = world.substrate.entities.get_mut(target_id) {
                        entity.set_archive_target(None);
                    }
                    production::sell_back(
                        world,
                        rules,
                        target_id,
                        production::SellOrder::Computer,
                        overlay_registry,
                        run.effects(),
                    );
                }
                BuildingAction::Undeploy { archive_target } => {
                    if let Some((cx, cy)) = archive_target
                        && let Some(entity) = world.substrate.entities.get_mut(target_id)
                    {
                        entity
                            .set_archive_target(Some(crate::sim::combat::TargetKind::Cell(cx, cy)));
                    }
                    production::sell_back(
                        world,
                        rules,
                        target_id,
                        production::SellOrder::Computer,
                        overlay_registry,
                        run.effects(),
                    );
                }
            }
        }
        if removes_disguise {
            crate::sim::cloak_disguise::clear_disguise(&mut world.substrate.entities, target_id);
        }
        if reverse_engineer && let Some(firing_house) = house {
            let target_type = world
                .substrate
                .entities
                .get(target_id)
                .map(|target| target.type_ref());
            if let Some(target_type) = target_type {
                crate::sim::reverse_engineering::warhead_reverse_engineer(
                    &world.substrate.entities,
                    &world.interner,
                    &world.type_tech_levels,
                    &world.production,
                    &world.session,
                    &world.debug_tools,
                    &mut world.houses,
                    &world.trigger_runtime,
                    &world.ext_modules,
                    firing_house,
                    target_type,
                    rules,
                );
            }
        }
        // Phobos `ApplyReturnWarhead` (`Detonate.cpp:234..235`, `620..654`):
        // sends a return warhead hit back to the firer with the victim's
        // owner as firing house.
        if return_warhead_enabled {
            let per_target_return = warhead
                .crit
                .return_warhead_apply_chance_per_target(rules.crit_globals())
                || !at_impact(rules, warhead);
            let dice = if per_target_return {
                world.scenario_rng.random_double()
            } else {
                roll.return_buffer.unwrap_or(0.0)
            };
            let action = plan_return_warhead(
                ReturnWarheadCtx {
                    entities: &world.substrate.entities,
                    interner: &mut world.interner,
                    houses: &world.houses,
                    house_alliances: &world.house_alliances,
                    terrain: world.map.resolved_terrain.as_ref(),
                    rules,
                    warhead,
                },
                source_id,
                target_house,
                target_id,
                dice,
            );
            match action {
                ReturnWarheadAction::None => {}
                ReturnWarheadAction::Detonation(detonation) => {
                    let commit =
                        commit_projectiles(world, run, &[detonation], rules, overlay_registry);
                    effects.append(commit.effects);
                    effects
                        .under_attack_events
                        .extend(commit.under_attack_events);
                }
                ReturnWarheadAction::Receiver(event) => {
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
                    effects.append(nested);
                    effects.under_attack_events.append(&mut pings);
                }
            }
        }
        // Phobos `ApplyPenetratesTransport` (`Detonate.cpp:237..238`,
        // `792..933`): after ReturnWarhead and before Taunt.
        if penetrates_transport
            && source_damage != 0
            && let Some(plan) = plan_penetrates_transport(
                &world.substrate.entities,
                &world.interner,
                world.map.resolved_terrain.as_ref(),
                &mut world.scenario_rng,
                rules,
                warhead,
                target_id,
                impact,
                source_damage,
                distance_leptons,
            )
        {
            let global_level = rules.crit_globals().penetrates_transport_level;
            let single = plan.single_index;
            let mut aborted = false;
            let mut gunner_removed = false;
            for index in 0..plan.passengers.len() {
                if single.is_some_and(|single| single != index) {
                    continue;
                }
                let pax_id = plan.passengers[index];
                let Some((pax_strength, pax_level)) =
                    world.substrate.entities.get(pax_id).and_then(|pax| {
                        world
                            .interner
                            .object_type(pax.type_ref(), rules)
                            .map(|object| {
                                (
                                    object.strength,
                                    object.penetrates_transport_level.unwrap_or(global_level),
                                )
                            })
                    })
                else {
                    if single.is_some() {
                        aborted = true;
                        break;
                    }
                    continue;
                };
                if warhead.penetrates_transport_level <= pax_level {
                    if single.is_some() {
                        aborted = true;
                        break;
                    }
                    continue;
                }
                let raw_damage = if plan.fatal {
                    pax_strength
                } else {
                    plan.adjusted_damage
                };
                crate::sim::movement::ground_pose::foot_set_location(
                    &mut world.substrate.entities,
                    pax_id,
                    plan.target_coord,
                    rules,
                    &world.interner,
                );
                let event = EntityDamageEvent::direct_receiver(
                    pax_id,
                    raw_damage,
                    plan.distance,
                    source_id,
                    target_house,
                    warhead_ref,
                    super::receiver_call::ReceiverCallFlags {
                        ignore_defenses: plan.fatal,
                        arg6: true,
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
                effects.append(nested);
                effects.under_attack_events.append(&mut pings);
                let dead = world
                    .substrate
                    .entities
                    .health(pax_id)
                    .is_none_or(|health| health.current() <= 0);
                if dead && index == 0 && plan.target_is_gunner && plan.target_is_foot {
                    gunner_removed = true;
                }
            }
            if !aborted {
                let remaining_head = world
                    .substrate
                    .entities
                    .get(target_id)
                    .and_then(|target| target.passenger_role().cargo())
                    .and_then(|cargo| cargo.passengers().first().copied());
                if let Some(first_passenger) = remaining_head {
                    if gunner_removed && plan.target_is_gunner && plan.target_is_foot {
                        crate::sim::passenger::receive_gunner(
                            &world.interner,
                            &world.session,
                            &mut world.scenario_rng,
                            &mut world.substrate,
                            &world.houses,
                            rules,
                            target_id,
                            first_passenger,
                        );
                    }
                } else if let Some(sound) = plan.clean_sound {
                    world
                        .sound_events
                        .emit(crate::sim::world::SimSoundEvent::VocAtCoord {
                            sound_id: rules.sound_name(sound),
                            coordinate: plan.target_coord,
                            flags: 0,
                        });
                }
            }
        }
        // Phobos `Taunt` (`Detonate.cpp:240`): override the surviving target's
        // mission to Attack its attacker, except for an Ares driver-killed
        // vehicle.
        if taunt
            && invoker.is_some()
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| !target.driver_killed())
        {
            world.override_mission_on_damage_response(target_id, source_id, rules);
        }
        // `DetonateOnOneUnit`'s `ApplyShieldModifiers(pTarget)`
        // (`Detonate.cpp:240`): after the PenetratesTransport arm and before
        // the attach-effect and crit blocks, so the receiver's damage hits
        // the removed, replaced or reconfigured shield.
        let shield_shots = {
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
            crate::sim::shield::apply_shield_modifiers(&mut shield_world, rules, warhead, target_id)
        };
        if !shield_shots.is_empty() {
            // `FireWeaponAtSelf`'s `WeaponTypeExt::DetonateAt` shot: the break
            // weapon detonates on the shield owner inside the per-target pass,
            // committed through this run.
            let detonations = crate::sim::shield::shield_break_detonations(
                &mut world.interner,
                shield_shots,
                rules,
            );
            let commit = commit_projectiles(world, run, &detonations, rules, overlay_registry);
            effects.append(commit.effects);
            effects
                .under_attack_events
                .extend(commit.under_attack_events);
        }
        if attach {
            let detonations = crate::sim::attach_effect::apply_warhead_attach_effects(
                target_id,
                warhead_ref,
                invoker,
                target_house,
                rules,
                &mut crate::sim::attach_effect::AttachEffectAnimOwners {
                    object_placement_scope_depth: world.object_placement_scope_depth(),
                    substrate: &mut world.substrate,
                    interner: &mut world.interner,
                    building_upgrade_art_names: &world.building_upgrade_art_names,
                    terrain_objects: &mut world.terrain_objects,
                    ore_growth_config: &world.ore_growth_config,
                    ore_growth_state: &mut world.ore_growth_state,
                    houses: &world.houses,
                    session: &world.session,
                    rng: &mut world.scenario_rng,
                    native_unique_ids: &mut world.native_unique_ids,
                    fog: &mut world.fog,
                    lifecycle_test_events: &mut world.lifecycle_test_events,
                    sounds: &mut world.sound_events,
                    projectiles: &mut world.projectiles,
                    waves: &mut world.waves,
                    expiry_listeners: &mut world.expiry_listeners,
                    resolved_terrain: &mut world.map.resolved_terrain,
                    shared_cell_dummy: &world.map.shared_cell_dummy,
                    overlay_grid: &mut world.map.overlay_grid,
                    smudge_grid_slot: &mut world.map.smudge_grid,
                    dirty_cells: &mut world.dirty_cells,
                    power_states: &world.power_states,
                    alpha_shapes: &mut world.alpha_shapes,
                },
            );
            world.commit_projectile_detonations(
                rules,
                overlay_registry,
                &detonations,
                run.effects(),
            );
        }
        if chance > 0.0
            && crit_admits(
                &mut world.scenario_rng,
                &world.substrate.entities,
                &world.interner,
                &world.houses,
                &world.house_alliances,
                world.map.resolved_terrain.as_ref(),
                &run.crit_warheads,
                rules,
                warhead,
                warhead_ref,
                target_house,
                &roll,
                target_id,
            )
        {
            // `InApplyCrit` is set while the crit applies.
            run.crit_warheads.push(warhead_ref);
            let applied = crit_effects(
                world,
                run,
                rules,
                overlay_registry,
                warhead,
                warhead_ref,
                source_id,
                target_house,
                target_id,
                effects,
                bullet_firepower_multiplier,
            );
            run.crit_warheads.pop();
            if applied {
                active = true;
            }
        }
    }
    active
}

struct PenetratesPlan<'a> {
    passengers: Vec<u64>,
    target_is_foot: bool,
    target_is_gunner: bool,
    target_coord: crate::sim::components::DriveCoord,
    adjusted_damage: i32,
    fatal: bool,
    distance: i32,
    single_index: Option<usize>,
    clean_sound: Option<&'a str>,
}

/// Phobos `WarheadTypeExt::ApplyPenetratesTransport` (`Detonate.cpp:792..933`):
/// damage the passengers of a transport target. The transport's own type
/// level (or `[CombatDamage] PenetratesTransport.Level`) and the passenger
/// type level gate each hit; `PassThrough` and `FatalRate` are rolled once
/// per target, `DamageAll` hits every eligible passenger in cargo order, and
/// otherwise one passenger is chosen uniformly. A fatal hit removes a first-
/// position gunner from a `Gunner=yes` foot transport and hands the gunner
/// slot to the remaining head passenger; an emptied hold plays `CleanSound`.
#[allow(clippy::too_many_arguments)]
fn plan_penetrates_transport<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    rng: &mut SimRng,
    rules: &RuleSet,
    warhead: &'a WarheadType,
    target_id: u64,
    impact: ProjectileCoord,
    source_damage: i32,
    distance_leptons: Option<i32>,
) -> Option<PenetratesPlan<'a>> {
    let global_level = rules.crit_globals().penetrates_transport_level;
    let (target, target_status) = entities.get_with_status(target_id)?;
    let target_object = interner.object_type(target.type_ref(), rules)?;
    let passengers: Vec<u64> = target
        .passenger_role()
        .cargo()
        .map(|cargo| cargo.passengers().to_vec())
        .unwrap_or_default();
    if passengers.is_empty() {
        return None;
    }
    let target_level = target_object
        .penetrates_transport_level
        .unwrap_or(global_level);
    if warhead.penetrates_transport_level <= target_level {
        return None;
    }
    let target_is_foot = !target.category().is_structure();
    let target_is_gunner = target_object.gunner;
    let target_coord = crate::sim::movement::ground_pose::object_get_coords(
        target,
        target_status.on_bridge(),
        terrain,
    );
    let pass_through_multiplier = target_object.penetrates_transport_pass_through_multiplier;
    let fatal_rate_multiplier = target_object.penetrates_transport_fatal_rate_multiplier;
    let damage_multiplier = target_object.penetrates_transport_damage_multiplier;
    let pass_through = warhead.penetrates_transport_pass_through * pass_through_multiplier;
    if pass_through < 1.0 && rng.random_double() > pass_through {
        return None;
    }
    let fatal_rate = warhead.penetrates_transport_fatal_rate * fatal_rate_multiplier;
    let fatal = fatal_rate > 0.0 && rng.random_double() <= fatal_rate;
    let distance = distance_leptons
        .filter(|&distance| distance >= 0)
        .unwrap_or_else(|| {
            crate::util::native_x87::distance_3d_leptons(
                [impact.x, impact.y, impact.z],
                [target_coord.x, target_coord.y, target_coord.z],
            )
        });
    let adjusted_damage = (f64::from(source_damage)
        * warhead.penetrates_transport_damage_multiplier
        * damage_multiplier)
        .ceil() as i32;
    let single_index = if warhead.penetrates_transport_damage_all {
        None
    } else {
        Some(rng.next_range_i32_inclusive(0, passengers.len() as i32 - 1) as usize)
    };
    Some(PenetratesPlan {
        passengers,
        target_is_foot,
        target_is_gunner,
        target_coord,
        adjusted_damage,
        fatal,
        distance,
        single_index,
        clean_sound: warhead.penetrates_transport_clean_sound.as_deref(),
    })
}

enum ReturnWarheadAction {
    None,
    Detonation(ProjectileDetonation),
    Receiver(EntityDamageEvent),
}

struct ReturnWarheadCtx<'a> {
    entities: &'a EntityStore,
    interner: &'a mut StringInterner,
    houses: &'a Houses,
    house_alliances: &'a HouseAlliances,
    terrain: Option<&'a ResolvedTerrainGrid>,
    rules: &'a RuleSet,
    warhead: &'a WarheadType,
}

/// Phobos `WarheadTypeExt::ApplyReturnWarhead` (`Ext/WarheadType/Detonate.cpp:620..654`).
#[allow(clippy::too_many_arguments)]
fn plan_return_warhead(
    ctx: ReturnWarheadCtx<'_>,
    source_id: u64,
    firing_house: Option<InternedId>,
    target_id: u64,
    dice: f64,
) -> ReturnWarheadAction {
    let Some(name) = ctx.warhead.return_warhead.as_deref() else {
        return ReturnWarheadAction::None;
    };
    if ctx.warhead.return_warhead_chance < dice {
        return ReturnWarheadAction::None;
    }
    let Some(target) = ctx.entities.get(target_id) else {
        return ReturnWarheadAction::None;
    };
    let target_owner = target.owner();
    let target_category = target.category();
    let target_type_ref = target.type_ref();
    let target_is_strange = target_category.is_structure()
        && ctx
            .interner
            .object_type(target_type_ref, ctx.rules)
            .is_some_and(|object| object.is_1x1_with_undeploy());
    let land = ctx.terrain.and_then(|terrain| {
        terrain
            .cell(target.position.rx(), target.position.ry())
            .and_then(|cell| LandType::from_index(cell.land_type))
    });
    if let Some(owner) = firing_house
        && !crate::sim::combat::can_target_house(
            ctx.warhead.return_warhead_affects_house,
            owner,
            target_owner,
            ctx.houses,
            ctx.house_alliances,
            ctx.interner,
        )
    {
        return ReturnWarheadAction::None;
    }
    if !cell_eligible(land, ctx.warhead.return_warhead_affects_target, None, false)
        || !techno_eligible(
            target_category,
            target_is_strange,
            ctx.warhead.return_warhead_affects_target,
        )
    {
        return ReturnWarheadAction::None;
    }
    let Some(return_warhead) = ctx.rules.warhead(name) else {
        return ReturnWarheadAction::None;
    };
    let return_warhead_ref = ctx.interner.intern(name);
    if ctx.warhead.return_warhead_full_detonation {
        let Some((source, source_status)) = ctx.entities.get_with_status(source_id) else {
            return ReturnWarheadAction::None;
        };
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            source,
            source_status.on_bridge(),
            ctx.terrain,
        );
        return ReturnWarheadAction::Detonation(ProjectileDetonation {
            projectile_id: source_id,
            source_id: target_id,
            target: ProjectileTarget::Entity(source_id),
            impact: ProjectileCoord::new(coord.x, coord.y, coord.z),
            payload: ProjectilePayload::new(
                ctx.warhead.return_warhead_damage,
                return_warhead_ref,
                None,
                return_warhead.bright,
            ),
            reason: ProjectileDetonationReason::AttachEffectShot,
        });
    }
    ReturnWarheadAction::Receiver(EntityDamageEvent::area(
        source_id,
        ctx.warhead.return_warhead_damage,
        0,
        target_id,
        Some(target_owner),
        return_warhead_ref,
    ))
}

/// `DetonateOnOneUnit`'s target gate (`Detonate.cpp:203..207`): a live,
/// placed, non-sinking target not being warped out, then
/// `WarheadTypeExt::CanTargetHouse` and `CanAffectTarget`.
fn can_detonate_on(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    warhead: &WarheadType,
    house: Option<InternedId>,
    target_id: u64,
    invoker: Option<u64>,
) -> bool {
    let Some((target, core)) = entities.get_with_core(target_id) else {
        return false;
    };
    let status = core.status();
    if status.in_limbo()
        || !status.is_object_alive()
        || !core.is_alive()
        || target.sinking().is_active()
        || status.is_warped_out()
    {
        return false;
    }
    if !crate::sim::shield::can_target_house(
        warhead,
        house,
        target.owner(),
        interner,
        alliances,
        houses,
    ) {
        return false;
    }
    if !super::warhead_triggers_allow(
        warhead,
        target,
        core.health(),
        interner.object_type(target.type_ref(), rules),
        invoker,
        rules.phobos_globals.ignore_invoker_state,
    ) {
        return false;
    }
    can_affect_target(interner, session, terrain, rules, warhead, target, status)
}

/// `WarheadTypeExt::CanAffectTarget` (`WarheadType/Body.cpp:37..57`) past
/// the trigger checks. With `EffectsRequireVerses`, the
/// `AffectsAir`/`AffectsGround` split on `IsInAir` (`0x005F6B90`) and a
/// non-zero `GetWarheadVersusArmor`. Under Ares that is the raw Verses;
/// without it `GetTotalDamage(100, WH, armor, 0) / 100`.
fn can_affect_target(
    interner: &StringInterner,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    warhead: &WarheadType,
    target: &crate::sim::game_entity::GameEntity,
    target_status: crate::sim::entity_store::HotStatus,
) -> bool {
    if !warhead.effects_require_verses {
        return true;
    }
    let in_air = crate::sim::movement::air_movement::is_high_flying(
        target,
        target_status,
        terrain,
        Some((rules, interner)),
    );
    if (in_air && !warhead.affects_air) || (!in_air && !warhead.affects_ground) {
        return false;
    }
    let Some(target_type) = interner.object_type(target.type_ref(), rules) else {
        return false;
    };
    let armor = crate::sim::shield::warhead_versus_armor(target, rules, warhead, target_type);
    let verses = warhead.interaction(armor).multiplier();
    if rules.ares() {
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
    }
}

/// `WarheadTypeExt::GetCritChance` (`Detonate.cpp:745..791`): zero for a
/// warhead that cannot crit, else its `Crit.Chance`, the `CRITCHANCE` rank
/// ability's `VeteranCritChance` and the AttachEffect fold. The owner's
/// Wasm module `CritMultiplier` and `CritExtraChance` modifiers
/// (`ext_modules::modifiers`) join that fold as one more effect for every
/// warhead: the multiplier on the chance, the extra beside the effects'.
fn get_crit_chance(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    warhead: &WarheadType,
    owner_id: u64,
) -> f64 {
    if !warhead.crit.can_crit() {
        return 0.0;
    }
    let mut chance = warhead.crit.chance();
    if owner_id == 0 {
        return chance;
    }
    let Some(owner) = entities.get(owner_id) else {
        return chance;
    };
    let Some(object) = interner.object_type(owner.type_ref(), rules) else {
        return chance;
    };
    let rank = owner.veterancy.rank_kind();
    if has_phobos_ability(rank, object, PhobosAbilityFlags::CRIT_CHANCE) {
        let veteran = object
            .veteran_crit_chance()
            .unwrap_or(rules.crit_globals().veteran_crit_chance());
        chance *= veteran.max(0.0);
    }
    // Phobos `GetCritChance`'s AttachEffect fold: every active effect whose
    // block is more than the identity multiplies the chance and adds its
    // extra chance, gated by the Allow/Disallow warhead lists.
    let module = owner.module_crit_terms();
    if !owner.phobos_stat_multipliers().has_crit_modifiers {
        return match module {
            None => chance,
            Some((multiplier, extra)) => chance * multiplier + extra,
        };
    }
    let effects = rules.attach_effect_types().types();
    let mut extra_chance = 0.0;
    for (_, effect) in owner.phobos_attach_effects().active_effects(effects) {
        if !effect.has_crit_modifiers() {
            continue;
        }
        if !effect.crit_allow_warheads.is_empty()
            && !effect
                .crit_allow_warheads
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&warhead.id))
        {
            continue;
        }
        if effect
            .crit_disallow_warheads
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&warhead.id))
        {
            continue;
        }
        chance *= effect.crit_multiplier.max(0.0);
        extra_chance += effect.crit_extra_chance;
    }
    match module {
        None => chance + extra_chance,
        Some((multiplier, extra)) => chance * multiplier + (extra_chance + extra),
    }
}

fn has_phobos_ability(rank: VeterancyRank, object: &ObjectType, slot: usize) -> bool {
    match rank {
        VeterancyRank::Rookie => false,
        VeterancyRank::Veteran => object.phobos_abilities().has(slot, false),
        VeterancyRank::Elite => object.phobos_abilities().has(slot, true),
    }
}

/// Whether one `ApplyCrit` goes through: dice, then the
/// immunity/health/house/cell/techno gates in native order. The caller
/// applies an admitted crit's animations and damage ([`crit_effects`]) with
/// `warhead_ref` among `applying`, the warheads whose crit is being applied.
fn crit_admits(
    rng: &mut SimRng,
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    applying: &[InternedId],
    rules: &RuleSet,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_house: Option<InternedId>,
    roll: &CritRoll,
    target_id: u64,
) -> bool {
    // `InApplyCrit`: a crit whose own damage detonates this same warhead
    // cannot crit again while the outer apply is running.
    if applying.contains(&warhead_ref) {
        return false;
    }
    let crit = &warhead.crit;
    // `ApplyChancePerTarget || !ApplyPerTargetEffectsOnDetonate` picks a fresh
    // draw; the shared buffer otherwise.
    let dice = if roll.per_target {
        rng.random_double()
    } else {
        roll.buffer
    };
    if roll.chance < dice {
        return false;
    }
    let Some((target, target_core)) = entities.get_with_core(target_id) else {
        return false;
    };
    let target_object = interner.object_type(target.type_ref(), rules);
    if target_object.is_some_and(|object| object.immune_to_crit()) {
        return false;
    }
    if target_object.is_some_and(|object| {
        has_phobos_ability(
            target.veterancy.rank_kind(),
            object,
            PhobosAbilityFlags::CRIT_IMMUNE,
        )
    }) {
        return false;
    }
    if target.seldom.shield.as_ref().is_some_and(|state| {
        state.is_active()
            && rules
                .shield_type(state.type_name())
                .is_some_and(|ty| ty.immune_to_crit())
    }) {
        return false;
    }
    let strength = target_object.map_or(0, |object| object.strength);
    if !super::health_in_threshold(
        target_core.health().current(),
        strength,
        crit.affects_above_percent(),
        crit.affects_below_percent(),
    ) {
        return false;
    }
    if let Some(source) = source_house {
        let target_owner = target.owner();
        if !super::can_target_house(
            crit.affects_house(),
            source,
            target_owner,
            houses,
            alliances,
            interner,
        ) {
            return false;
        }
    }
    let land = terrain.and_then(|terrain| {
        terrain
            .cell(target.position.rx(), target.position.ry())
            .and_then(|cell| LandType::from_index(cell.land_type))
    });
    // `explicitEmptyCells = false`, no bridge consideration.
    if !cell_eligible(land, crit.affects_target(), None, false) {
        return false;
    }
    let is_strange_building = target.category().is_structure()
        && target_object.is_some_and(|object| object.is_1x1_with_undeploy());
    techno_eligible(
        target.category(),
        is_strange_building,
        crit.affects_target(),
    )
}

/// The `Crit.AnimList` entries an admitted crit shows at its target; the
/// detonation's damage animation only takes the list when
/// `Crit.AnimOnAffectedTargets` is off.
fn crit_anims<'r>(rng: &mut SimRng, rules: &RuleSet, warhead: &'r WarheadType) -> Vec<&'r str> {
    let crit = &warhead.crit;
    let list = crit.anim_list();
    if list.is_empty() || !crit.anim_on_affected_targets(rules.crit_globals()) {
        Vec::new()
    } else if crit.anim_list_create_all() {
        list.iter().map(String::as_str).collect()
    } else if warhead.em_effect || crit.anim_list_pick_random() {
        // `EMEffect || Crit_AnimList_PickRandom` selects a random entry;
        // otherwise index 0.
        vec![random_anim(rng, list)]
    } else {
        vec![&list[0]]
    }
}

/// How an admitted crit's damage reaches its target.
enum CritHit<'r> {
    /// `Crit.Warhead` with `Crit.Warhead.FullDetonation`.
    Detonation(ProjectileDetonation),
    /// `DamageAreaWithTarget(coords, damage, owner, Crit.Warhead, true,
    /// house, target)`: `MapClass::DamageArea` with the crit warhead and
    /// affectsTiberium set; the target is the nested pass's
    /// `DamageAreaTarget` when the crit warhead does not spread.
    Area {
        warhead: &'r WarheadType,
        warhead_ref: InternedId,
        impact: ProjectileCoord,
        damage: i32,
    },
    /// `pTarget->ReceiveDamage(&damage, 0, warhead, owner, false,
    /// false, house)` with the ORIGINAL warhead's id.
    Receiver(EntityDamageEvent),
}

impl<'r> CritHit<'r> {
    /// `None` for a `Crit.Warhead` the rules do not hold.
    fn of(
        entities: &EntityStore,
        interner: &mut StringInterner,
        houses: &Houses,
        rules: &'r RuleSet,
        warhead: &WarheadType,
        warhead_ref: InternedId,
        source_id: u64,
        source_house: Option<InternedId>,
        target_id: u64,
        impact: ProjectileCoord,
        bullet_firepower_multiplier: Option<crate::util::native_x87::NativeF64Bits>,
    ) -> Option<Self> {
        let crit = &warhead.crit;
        let mut damage = crit.extra_damage();
        if crit.extra_damage_apply_firepower_mult(rules.crit_globals()) {
            let firepower = bullet_firepower_multiplier
                .map(|bits| f64::from_bits(bits.bits()))
                .or_else(|| {
                    entities.get(source_id).map(|owner| {
                        current_firepower_multiplier(entities, interner, houses, rules, owner)
                    })
                });
            if let Some(firepower) = firepower {
                damage = crate::sim::attach_effect::scale_i32(damage, firepower);
            }
        }
        let Some(name) = crit.warhead() else {
            return Some(Self::Receiver(EntityDamageEvent::area(
                target_id,
                damage,
                0,
                source_id,
                source_house,
                warhead_ref,
            )));
        };
        let warhead = rules.warhead(name)?;
        let warhead_ref = interner.intern(name);
        Some(if crit.warhead_full_detonation() {
            Self::Detonation(ProjectileDetonation {
                projectile_id: target_id,
                source_id,
                target: ProjectileTarget::Entity(target_id),
                impact,
                payload: ProjectilePayload::new(damage, warhead_ref, None, warhead.bright),
                reason: ProjectileDetonationReason::CritWarhead,
            })
        } else {
            Self::Area {
                warhead,
                warhead_ref,
                impact,
                damage,
            }
        })
    }
}

/// An admitted crit's animations and damage.
fn crit_effects(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_id: u64,
    source_house: Option<InternedId>,
    target_id: u64,
    effects: &mut DeathEffects,
    bullet_firepower_multiplier: Option<crate::util::native_x87::NativeF64Bits>,
) -> bool {
    let entities = &world.substrate.entities;
    let Some((target, target_status)) = entities.get_with_status(target_id) else {
        return false;
    };
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        target,
        target_status.on_bridge(),
        world.map.resolved_terrain.as_ref(),
    );
    let impact = ProjectileCoord::new(coord.x, coord.y, coord.z);
    let owner_house = source_house.or_else(|| entities.get(source_id).map(|source| source.owner()));
    for name in crit_anims(&mut world.scenario_rng, rules, warhead) {
        spawn_anim_at_coord(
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
            rules,
            name,
            world_coord(impact),
            source_id,
            owner_house,
            Some(&world.houses),
        );
    }
    let Some(hit) = CritHit::of(
        &world.substrate.entities,
        &mut world.interner,
        &world.houses,
        rules,
        warhead,
        warhead_ref,
        source_id,
        source_house,
        target_id,
        impact,
        bullet_firepower_multiplier,
    ) else {
        return true;
    };
    // The pings follow the hit's effects in `effects`, so they gather apart
    // first.
    let mut pings = Vec::new();
    let nested = match hit {
        CritHit::Detonation(detonation) => {
            let commit = commit_projectiles(world, run, &[detonation], rules, overlay_registry);
            pings = commit.under_attack_events;
            commit.effects
        }
        CritHit::Area {
            warhead,
            warhead_ref,
            impact,
            damage,
        } => {
            let (nested, _crit_active, _area_result) = apply_area_damage_in_run(
                world,
                run,
                rules,
                overlay_registry,
                impact,
                damage,
                warhead,
                true,
                (source_id, source_house, warhead_ref),
                Some(target_id),
                &mut pings,
            );
            nested
        }
        CritHit::Receiver(event) => {
            commit_receiver(
                world,
                run,
                event.into(),
                rules,
                overlay_registry,
                &mut pings,
            )
            .0
        }
    };
    effects.append(nested);
    effects.under_attack_events.append(&mut pings);
    true
}

/// Phobos open-topped damage factors for an open-topped passenger
/// (`InOpenToppedTransport`). `transport` is `Transporter`'s type
/// `OpenTopped.DamageMultiplier` (or the `[CombatDamage]` global),
/// `passenger` is the entity's own type `OpenTransport.DamageMultiplier`
/// (or its global), and `has_transporter` mirrors `Techno+0x11C != null`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OpenToppedDamageFactors {
    pub transport: f32,
    pub passenger: f32,
    pub has_transporter: bool,
}

/// Compute the Phobos `OpenTopped.DamageMultiplier` / `OpenTransport.DamageMultiplier`
/// factors. Returns `None` when Phobos is off or `entity` is not in an
/// open-topped transport; callers then keep the stock global stage.
pub(crate) fn open_topped_damage_factors(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    object: Option<&ObjectType>,
) -> Option<OpenToppedDamageFactors> {
    if !rules.phobos() || !entity.passenger_role().in_open_transport() {
        return None;
    }
    let global = &rules.garrison_rules;
    let transporter = entity.passenger_role().transporter();
    let transport_factor = transporter
        .and_then(|id| entities.get(id))
        .and_then(|transport| interner.object_type(transport.type_ref(), rules))
        .and_then(ObjectType::open_topped_damage_multiplier)
        .unwrap_or(global.open_topped_damage_multiplier);
    let passenger_factor = object
        .and_then(ObjectType::open_transport_damage_multiplier)
        .unwrap_or(global.open_transport_damage_multiplier);
    Some(OpenToppedDamageFactors {
        transport: transport_factor,
        passenger: passenger_factor,
        has_transporter: transporter.is_some(),
    })
}

/// `TechnoExt::GetCurrentFirepowerMultiplier` (`Body.cpp:195..223`):
/// `Techno+0x158`-adjacent `FirepowerMultiplier`, the house bias, the
/// AttachEffect firepower products (Phobos and Kratos), the FIREPOWER rank stage, then the Phobos
/// stage: an occupiable firing building's type `OccupyDamageMultiplier=`,
/// else a linked bunker's type `BunkerDamageMultiplier=`, else an open-topped
/// passenger's transport type `OpenTopped.DamageMultiplier=` and the
/// passenger type's `OpenTransport.DamageMultiplier=`. Each per-type key
/// falls back to its `[CombatDamage]` global.
pub(crate) fn current_firepower_multiplier(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
) -> f64 {
    use crate::rules::object_type::Ability;
    use crate::util::native_x87::NativeF64Bits;
    let f64_bits = |bits: NativeF64Bits| f64::from_bits(bits.bits());
    let mut multiplier = f64_bits(entity.firepower_multiplier());
    multiplier *= houses
        .get(&entity.owner())
        .map_or(1.0, |house| f64_bits(house.firepower_bias()));
    multiplier *= entity.phobos_stat_multipliers().firepower;
    multiplier *= entity.kratos_ae_stats().firepower;
    let object = interner.object_type(entity.type_ref(), rules);
    if let Some(object) = object {
        if has_weapon_ability(entity.veterancy.rank_kind(), object, Ability::Firepower) {
            multiplier *= rules.general.veteran_combat;
        }
    }
    if !rules.phobos() {
        return multiplier;
    }
    if entity.category().is_structure() {
        if let Some(object) = object
            && object.can_be_occupied
            && object.can_occupy_fire
            && object.max_number_occupants > 0
        {
            multiplier *= f64::from(
                object
                    .occupy_damage_multiplier()
                    .unwrap_or(rules.garrison_rules.occupy_damage_multiplier),
            );
        }
    } else if let Some(bunker_id) = entity.bunker.link().installed_in() {
        if let Some(bunker) = entities.get(bunker_id)
            && let Some(bunker_object) = interner.object_type(bunker.type_ref(), rules)
        {
            multiplier *= f64::from(
                bunker_object
                    .bunker_damage_multiplier()
                    .unwrap_or(rules.garrison_rules.bunker_damage_multiplier),
            );
        }
    } else if let Some(factors) =
        open_topped_damage_factors(entities, interner, rules, entity, object)
        && factors.has_transporter
    {
        multiplier *= f64::from(factors.transport);
        multiplier *= f64::from(factors.passenger);
    }
    multiplier
}

/// `EnumFunctions::IsCellEligible`: delegated to the pure selector owner in
/// [`super::combat_weapon::cell_eligible`].
pub(crate) fn cell_eligible(
    land: Option<LandType>,
    allowed: AffectedTarget,
    techno_content: Option<bool>,
    bridge_land: bool,
) -> bool {
    super::combat_weapon::cell_eligible(land, allowed, techno_content, bridge_land)
}

/// `EnumFunctions::IsTechnoEligible` with `considerAircraftSeparately =
/// false`: delegated to [`super::combat_weapon::techno_eligible`].
pub(crate) fn techno_eligible(
    category: EntityCategory,
    is_strange_building: bool,
    allowed: AffectedTarget,
) -> bool {
    super::combat_weapon::techno_eligible(category, is_strange_building, allowed)
}

fn world_coord(coord: ProjectileCoord) -> crate::sim::anim_class::AnimWorldCoord {
    crate::sim::anim_class::AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    }
}

fn spawn_anim_at_coord(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    name: &str,
    coord: crate::sim::anim_class::AnimWorldCoord,
    source_id: u64,
    owner_house: Option<InternedId>,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let type_name = interner.intern(name);
    let descriptor =
        crate::sim::components::AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z);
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
        coord,
        houses,
    ) {
        Ok(anim) => {
            if let Some(house) = owner_house {
                substrate.set_anim_owner_house(anim, house);
            }
            // Phobos `WarheadTypeExt::ApplyCrit` sets the critical animation's
            // invoker after the owner house: `SetInvoker(pOwner, pHouse)`.
            // `SetInvoker` retains `pHouse` even when the invoker is null.
            if rules.phobos() {
                let invoker = (source_id != crate::sim::combat::RAD_NO_ATTACKER
                    && substrate.entities.contains(source_id))
                .then_some(source_id);
                substrate.set_anim_invoker(anim, invoker, owner_house);
            }
        }
        Err(error) => log::debug!("crit animation [{name}] did not construct: {error}"),
    }
}

/// A non-cell-spread detonation affects `intended_target` only when it lies
/// within Phobos' 64-lepton direct-hit tolerance of the impact.
fn detonation_targets(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    impact: ProjectileCoord,
    intended_target: Option<u64>,
) -> Vec<u64> {
    intended_target
        .filter(|&id| {
            entities
                .get_with_status(id)
                .is_some_and(|(target, status)| {
                    let coords = crate::sim::movement::ground_pose::object_get_coords(
                        target,
                        status.on_bridge(),
                        terrain,
                    );
                    let dx = i64::from(impact.x) - i64::from(coords.x);
                    let dy = i64::from(impact.y) - i64::from(coords.y);
                    let dz = i64::from(impact.z) - i64::from(coords.z);
                    dx * dx + dy * dy + dz * dz <= 4096
                })
        })
        .into_iter()
        .collect()
}
