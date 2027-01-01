//! A nuclear silo's launch: `BuildingClass::Mission_Missile @ 0x0044C980`,
//! the mission `SuperClass::Launch` queues on a `NukeSilo=` building
//! (`superweapon::nuke`).
//!
//! The warning anim's visibility (`AnimClass::AI 0x00423B29` rewrites
//! `+0x19D` from `0x0043B4C0`, a test of the local player) is the
//! presentation's, through [`Simulation::psi_warning_detected_by`].
//!
//! The handler's other arm (`0x0044CCDE..0x0044D584`, [`emp_cannon`]) is
//! Tiberian Sun's EMP cannon. Stock YR reaches it with no retail data: only
//! SuperClass::Launch's MultiMissile case queues Missile (`0x006CDDA5`, the
//! one `PUSH 0x16` before a Queue_Mission call), on a `NukeSilo=` building,
//! and no retail type sets `EMPulseCannon=`. Ares's `Type=EMPulse`
//! (`superweapon::emp_pulse`) is its live caller.
//!
//! RESIDUALS:
//! - A refused missile (`BulletClass::Fire` false, `0x0044CC40`: the bullet
//!   is deleted, which also removes the warning anim, and no take-off anim
//!   plays): VERA admits every bullet, and the silo's coordinate is on the
//!   map.
//!
//! The missile's `Trailer=` smoke (`[NKMSLUP] Trailer=NUKEPUFF`) comes from
//! the shared Bullet AI's trailer (`0x00466826..0x004668B8`,
//! `ProjectileStore::trailer`), not from this handler.
//!
//! EVIDENCE BOUNDS: `tools.superweapon_oracle` supplies GetFLH (`vt+0xB0`)
//! and the silo's coordinate, so the missile's origin rests on the shared
//! FLH owner (`combat::fire_coord`), and its one fixture cell stands 104
//! leptons a level with no ramp. No native run times the flight from launch
//! to impact; the bullets move on the shared projectile owner's cadence.

use super::ObjectAiCtx;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::flh::Flh;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::building_construction::BuildingBodyMode;
use crate::sim::combat::fire_coord::{self, FireSource, fire_coordinate};
use crate::sim::combat::{FiredBullet, TargetKind};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{
    ProjectileCoord, ProjectilePayload, ProjectileTarget, cell_ground_coord,
};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::NativeF64Bits;

/// `PSIWARN`, the warning anim's type (`0x0081907C`, found by name at
/// `0x0044C9FA`).
const WARNING_ANIM: &str = crate::rules::effect_asset_catalog::PSI_WARNING_ANIM;
/// The missile's Construct speed, pushed as an immediate (`0x0044CAC8`).
const MISSILE_SPEED: i32 = 0xFF;
/// `[0x007E44A8]` = 10.0, the missile's launch velocity scale.
const MISSILE_VELOCITY_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x4024_0000_0000_0000);
/// The take-off anim's ZAdjust, written after its constructor
/// (`0x0044CC9D`).
const TAKE_OFF_Z_ADJUST: i32 = -100;
/// Draw flags of both anims (`0x0044CA40`, `0x0044CC7D`).
const ANIM_DRAW_FLAGS: u32 = 0x600;

/// Mission_Missile for a `NukeSilo=` type (`+0x16BA`) by its status
/// (`+0xBC`, jump table `0x0044D5A4`):
/// - 0 (`0x0044C9BC`): the ready byte (`+0x6DD`) clears, Begin_Mode(Active),
///   status 1, and the warning anim stands on the owner's NukeTarget
///   ([`spawn_warning`]); falls into 1.
/// - 1 (`0x0044CA7A`): with the ready byte set, Begin_Mode(Aux1) and status
///   2; falls into 2 either way.
/// - 2 (`0x0044CA97`): the missile ([`launch_missile`]); returns 1.
/// - 3 (`0x0044CCBE`): Begin_Mode(Aux2), status 4; returns 6.
/// - 4 (`0x0044D53C`): Begin_Mode(Idle) and Guard queued, not commenced;
///   returns 60.
///
/// So the missile leaves on the first visit and the silo is back on Guard
/// 67 frames later. Any other building, or a silo past status 4, takes the
/// other arm ([`emp_cannon`]).
pub(super) fn mission_missile(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) -> i32 {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let silo = sim
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.nuke_silo);
    let status = sim
        .substrate
        .entities
        .mission(id)
        .unwrap_or_default()
        .handler_state();
    if !silo || status > 4 {
        return emp_cannon(sim, id, rules, ctx, bridge_state_changed);
    }
    let now = sim.session.binary_frame() as i32;
    let mut warning = None;
    if status == 0 {
        if let Some((entity, mut hot)) = sim.substrate.entities.hot_slot_mut(id) {
            let (stage, mission) = hot.stage_and_mission_mut();
            entity.mission_leaf.set_building_ready_latch(0);
            entity.begin_building_body(stage, *mission, BuildingBodyMode::Active, now);
            mission.set_handler_state(1);
        }
        warning = spawn_warning(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            id,
        );
    }
    match status {
        0..=2 => {
            if status <= 1
                && let Some((entity, mut hot)) = sim.substrate.entities.hot_slot_mut(id)
                && entity.building_ready_latch() != 0
            {
                let (stage, mission) = hot.stage_and_mission_mut();
                entity.begin_building_body(stage, *mission, BuildingBodyMode::Aux1, now);
                mission.set_handler_state(2);
            }
            if let Some(origin) = launch_missile(
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &mut sim.native_unique_ids,
                &sim.houses,
                &sim.map,
                sim.session.binary_frame(),
                rules,
                id,
                warning,
            ) {
                // The missile's Fire goes before the take-off anim.
                sim.apply_call_follow_ups(rules, &mut ctx.effects);
                missile_take_off(
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.object_placement_scope,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    id,
                    origin,
                );
            }
            1
        }
        3 => {
            if let Some((entity, mut hot)) = sim.substrate.entities.hot_slot_mut(id) {
                let (stage, mission) = hot.stage_and_mission_mut();
                entity.begin_building_body(stage, *mission, BuildingBodyMode::Aux2, now);
                mission.set_handler_state(4);
            }
            6
        }
        _ => park(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.miners,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            rules,
        ),
    }
}

/// The shared tail (`0x0044D53C`, again at `0x0044D560`): Begin_Mode(Idle)
/// and Guard queued, not commenced; returns 60.
fn park(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let now = binary_frame;
    entities.begin_building_body(id, BuildingBodyMode::Idle, now as i32);
    queue_guard(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        rules,
    );
    60
}

/// `Queue_Mission(Guard, false)` (vt+0x1E8, `0x0044CD12`, `0x0044D54D`).
fn queue_guard(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let frame = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(MissionType::Guard),
        0,
        frame,
        &LiveReadyInputProvider { rules },
    );
}

/// `PULSBALL`, the pulse's anim type (`0x00819070`, found by index at
/// `0x0044CE66`; Ares hook 44CE46 looks it up by name, 10036790).
const PULSE_BALL_ANIM: &str = "PULSBALL";
/// The pulse ball's wait before the shot (`0x0044CEBD`).
const PULSE_BALL_DELAY: i32 = 0x20;
/// The fallback pitch when neither arc reaches the cell (`0x0044D2FA`).
const EMP_FALLBACK_PITCH: u16 = 0xFA00;

/// Mission_Missile's other arm (`0x0044CCDE..0x0044D584`). With a firing
/// type (`+0x5F8` not -1) the building first fires weapon 0 at
/// `Map[NukeTarget]` (vt+0x3CC, TechnoClass::FireAt `0x006FDD50`) and queues
/// Guard (`0x0044CCE7..0x0044CD12`). Then a type without `EMPulseCannon=`
/// (`+0x16C3`) waits the mission rate (`0x0044D584`); a cannon runs its
/// status (`+0xBC`, jump table `0x0044D5B8`; past 3 the mission rate):
/// - 0 (`0x0044CD42`): PrimaryFacing turns to its direction to
///   `Map[EMPTarget]` (vt+0x4E8), then BarrelFacing to the shell's pitch
///   ([`emp_barrel_pitch`], vt+0x2C8); each Set_Desired returns 1, and once
///   both stand there status 1; returns 1.
/// - 1 (`0x0044CE46`): the `PULSBALL` anim at GetFLH(0); status 2; returns 32.
/// - 2 (`0x0044CEEC`): the shot ([`emp_shot`]).
/// - 3 (`0x0044CECA`): BarrelFacing back to level (0x4000), then the tail.
///
/// Ares hook 44CCE7 (10036570) replaces the fire: a cannon only takes the
/// cell its Super aimed it at (TechnoExt::SuperTarget) as the House's
/// EMPTarget, and any other building fires weapon 0 at that cell (else
/// `Map[NukeTarget]`), queues Guard and returns 1. Hook 44CE46 (10036790)
/// takes the attached Super's `EMPulse.PulseBall` (else `PULSBALL`, none
/// allowed) and `EMPulse.PulseDelay` (else 32).
/// Resolve the Phobos EMP cannon's weapon slot. A configured nonnegative
/// `EMPulse.WeaponIndex` wins; a negative one runs `SelectWeapon` against the
/// cell content in the house's EMP target cell, or the cell itself when empty
/// (`BuildingClass_Mission_Missile_EMPulseSelectWeapon`, hook `0x44CEEC`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn emp_weapon_slot_for(
    entities: &EntityStore,
    occupancy: &OccupancyGrid,
    interner: &crate::sim::intern::StringInterner,
    house_alliances: &crate::sim::house_diplomacy::HouseAlliances,
    session: &crate::sim::scenario_session::ScenarioSession,
    overlay_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    rules: &RuleSet,
    id: u64,
    firing: i32,
    cell: (u16, u16),
) -> i32 {
    let configured = crate::sim::superweapon::phobos_launch::emp_weapon_index(rules, firing);
    if configured >= 0 || !rules.phobos() || firing < 0 {
        return configured.max(0);
    }
    let Some(terrain) = terrain else {
        return 0;
    };
    if terrain.cell(cell.0, cell.1).is_none() {
        return 0;
    }
    let target = match crate::sim::world::native_cell_content(
        occupancy,
        terrain_objects,
        Some(terrain),
        cell,
    )
    .next()
    {
        Some(crate::sim::occupancy::CellObjectMember::Entity(id))
        | Some(crate::sim::occupancy::CellObjectMember::Terrain(id)) => TargetKind::Entity(id),
        None => TargetKind::Cell(cell.0, cell.1),
    };
    let Some((slot, entity)) = entities.get_in_hot_slot(id) else {
        return 0;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let facts = crate::sim::combat::combat_weapon::attacker_facts_with_gattling_stage(
        entity,
        entities.mission_at(slot),
        object,
        entities.gattling_at(slot).stage(),
    );
    crate::sim::combat::combat_weapon::select_weapon_against(
        rules,
        entity,
        object,
        &facts,
        Some(&target),
        entities,
        terrain_objects,
        overlay_grid,
        session.binary_frame(),
        interner,
        Some(terrain),
        Some(house_alliances),
    )
    .map_or(0, |(index, _)| index)
}

fn emp_cannon(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) -> i32 {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return 1;
    };
    let cannon = object.emp_pulse_cannon;
    let owner = entity.owner();
    let firing = entity
        .mission_leaf
        .as_building()
        .map_or(-1, |leaf| leaf.firing_super_weapon());
    if firing != -1 {
        if rules.ares() {
            let super_target = sim.substrate.entities.rare_links(id).ares_super_target;
            if cannon {
                if let Some(cell) = super_target
                    && let Some(house) = sim.houses.get_mut(&owner)
                {
                    house.aim_emp_cannons(cell);
                }
            } else {
                let Some(target) =
                    super_target.or_else(|| nuke_target(&sim.substrate.entities, &sim.houses, id))
                else {
                    return 1;
                };
                *bridge_state_changed |= sim
                    .commit_fire_visit(
                        weapon_zero_shot(id, target),
                        rules,
                        ctx.overlay_registry,
                        &mut ctx.effects,
                    )
                    .bridge_state_changed;
                queue_guard(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &sim.substrate.miners,
                    &sim.interner,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    id,
                    rules,
                );
                return 1;
            }
        } else if let Some(target) = nuke_target(&sim.substrate.entities, &sim.houses, id) {
            *bridge_state_changed |= sim
                .commit_fire_visit(
                    weapon_zero_shot(id, target),
                    rules,
                    ctx.overlay_registry,
                    &mut ctx.effects,
                )
                .bridge_state_changed;
            queue_guard(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            );
        }
    }
    let Some(entity) = sim.substrate.entities.get(id) else {
        return 1;
    };
    let status = sim
        .substrate
        .entities
        .mission(id)
        .unwrap_or_default()
        .handler_state();
    if !cannon || status > 3 {
        return rules.mission_control.rate_frames(MissionType::Missile);
    }
    let Some(cell) = sim.houses.get(&owner).map(|house| house.emp_target()) else {
        return 1;
    };
    let now = sim.session.binary_frame();
    let emp_slot = emp_weapon_slot_for(
        &sim.substrate.entities,
        &sim.substrate.occupancy,
        &sim.interner,
        &sim.house_alliances,
        &sim.session,
        sim.map.overlay_grid.as_ref(),
        sim.map.resolved_terrain.as_ref(),
        &sim.terrain_objects,
        rules,
        id,
        firing,
        cell,
    );
    match status {
        0 => {
            let Some(body) = fire_coord::building_direction_to(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                rules,
                entity,
                TargetKind::Cell(cell.0, cell.1),
            ) else {
                return 1;
            };
            let barrel = emp_barrel_pitch(
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                sim.map.resolved_terrain.as_ref(),
                rules,
                id,
                cell,
            );
            let Some((entity, mut hot)) = sim.substrate.entities.hot_slot_mut(id) else {
                return 1;
            };
            if hot.body_facing().current(now) != body {
                hot.body_facing_mut().set(body, now);
            } else if let Some(barrel) = barrel
                && entity.barrel_elevation().current(now) != barrel
            {
                entity.set_barrel_elevation(barrel, now);
            } else {
                hot.mission_mut().set_handler_state(1);
            }
            1
        }
        1 => {
            let (ball, delay) = if rules.ares() {
                match sim
                    .substrate
                    .entities
                    .rare_links(id)
                    .ares_super_weapon
                    .and_then(|attached| {
                        rules.super_weapon_metadata(sim.interner.resolve(attached.sw_type))
                    })
                    .map(|metadata| metadata.launch().emp_pulse())
                {
                    Some(emp) => (
                        emp.pulse_ball
                            .clone()
                            .unwrap_or_else(|| Some(PULSE_BALL_ANIM.to_owned())),
                        emp.pulse_delay,
                    ),
                    None => (Some(PULSE_BALL_ANIM.to_owned()), PULSE_BALL_DELAY),
                }
            } else {
                (Some(PULSE_BALL_ANIM.to_owned()), PULSE_BALL_DELAY)
            };
            let hot = sim.substrate.entities.hot_of(id).unwrap_or_default();
            let flh = fire_coordinate(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                rules,
                &FireSource::of_entity(entity, hot.body_facing(), hot.attack_target().target()),
                object,
                emp_slot,
                0,
                Flh::default(),
            )
            .coord;
            if let Some(ball) = ball {
                spawn_anim(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    &ball,
                    flh,
                    false,
                );
            }
            if let Some(mission) = sim.substrate.entities.mission_mut(id) {
                mission.set_handler_state(2);
            }
            delay
        }
        2 => {
            if firing != -1 && rules.phobos() {
                crate::sim::superweapon::phobos_launch::restore_emp_suspended(
                    &mut sim.houses,
                    &mut sim.super_weapons,
                    &sim.interner,
                    rules,
                    owner,
                    firing,
                );
            }
            let shot = emp_shot(
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.native_unique_ids,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                rules,
                id,
                cell,
                emp_slot,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            match shot {
                EmpShot::Parked(delay) => delay,
                EmpShot::Fired(report) => emp_shot_report(
                    &mut sim.substrate.entities,
                    &mut sim.main_rng,
                    &mut sim.sound_events,
                    rules,
                    id,
                    report,
                ),
            }
        }
        _ => {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.set_barrel_elevation(crate::sim::game_entity::BARREL_LEVEL, now);
            }
            park(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            )
        }
    }
}

/// SW_EMPulse::Activate's `EMPulse.TargetSelf` arm (Ares 3.0
/// `0x100712B4..0x1007134A`): BulletTypeExt::CreateBullet of building
/// `id`'s weapon 0 (GetWeapon vt+0x3F8), the building its target and
/// owner, given the weapon, Removed, detonated at the building's
/// GetCoords (vt+0x48, `0x1007132B`) and Released. That is
/// Fire_Death_Weapon's bare `DetonateAtCoord`
/// (`ProjectileDetonationReason::DeathWeapon`), as its last act
/// ([`crate::sim::world::CallFollowUp::LogicDetonation`]), which the
/// caller applies right after the call. Nothing without a weapon.
/// `registry`: whether the caller passed the overlay types.
pub(crate) fn emp_cannon_detonate_self(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
    registry: bool,
) {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    let Some(weapon) = weapon_zero(entities, interner, rules, entity) else {
        return;
    };
    let Some(warhead) = weapon.warhead.as_deref() else {
        return;
    };
    let impact = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        map.resolved_terrain.as_ref(),
    );
    let payload = ProjectilePayload::new(
        weapon.damage,
        interner.intern(warhead),
        weapon.projectile.as_deref().map(|id| interner.intern(id)),
        weapon.bright,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: id,
        source_id: id,
        target: ProjectileTarget::Entity(id),
        impact: ProjectileCoord::new(impact.x, impact.y, impact.z),
        payload,
        reason: crate::sim::projectile::ProjectileDetonationReason::DeathWeapon,
    };
    call_follow_ups.push(crate::sim::world::CallFollowUp::LogicDetonation {
        detonation,
        registry,
    });
}

/// `TechnoClass::FireAt @ 0x006FDD50` with weapon 0 at the cell (vt+0x3CC
/// at `0x0044CD04`; Ares 10036570's `Fire(pTarget, 0)`), with no fire-error
/// question: the shot its caller makes.
fn weapon_zero_shot(id: u64, (rx, ry): (u16, u16)) -> crate::sim::combat::world_fire::FireVisit {
    crate::sim::combat::world_fire::FireVisit::Direct {
        id,
        target: TargetKind::Cell(rx, ry),
        weapon_index: 0,
    }
}

/// The shell's launch speed from the cannon to `cell` (`0x0043EBED..
/// 0x0043EC00`, `0x0044D06A..0x0044D085`): `Ballistic_Launch_Speed` of
/// `ObjectClass::Distance` (`0x005F6360`) under weapon 0's projectile
/// gravity. Phobos hooks `0x0044D074`, the FILD at `0x0044D06A`, and passes
/// `GetAdjustedGravity(weapon 0's Projectile)`; unset `Gravity=` keeps
/// `[AudioVisual] Gravity=`.
fn emp_launch_speed(
    entities: &EntityStore,
    interner: &StringInterner,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
    cell: (u16, u16),
) -> i32 {
    let distance = object_distance_to(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        id,
        TargetKind::Cell(cell.0, cell.1),
    )
    .unwrap_or(0);
    crate::util::native_ballistics::ballistic_launch_speed(
        distance,
        crate::util::native_ballistics::BallisticGravity::Value(weapon_zero_gravity(
            entities, interner, rules, id,
        )),
        false,
    )
}

/// `BulletTypeExt::GetAdjustedGravity` for weapon 0's projectile, or the
/// `[AudioVisual] Gravity=` Rules value when there is no weapon or projectile.
/// `0x0044D264` and `0x0044D2AE` load the same value in the pitch solves.
fn weapon_zero_gravity(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> crate::util::native_x87::NativeF64Bits {
    let rules_gravity =
        || crate::sim::projectile::projectile_gravity(rules.general.gravity, None, false);
    let Some(entity) = entities.get(id) else {
        return rules_gravity();
    };
    let Some(weapon) = weapon_zero(entities, interner, rules, entity) else {
        return rules_gravity();
    };
    let Some(projectile) = rules.weapon_projectile(weapon) else {
        return rules_gravity();
    };
    crate::sim::projectile::projectile_gravity(
        rules.general.gravity,
        projectile.gravity(rules.phobos()),
        projectile.floater,
    )
}

/// The shell's pitch from `source` (vt+0x300 with weapon 0) to the cell's
/// GetCoords at `speed` (`0x0043EC18..0x0043ED02`, `0x0044D1F9..0x0044D2F8`):
/// the planar distance of the integer `dy·dy + dx·dx` through
/// `Sqrt_Approx` and ftol, the height `dz`, and
/// `Ballistics::SolveLaunchDirection` with ShouldUseHighTrajectory
/// (`0x0070D590`), retried at `speed * 10 / 8`. Both solves use weapon 0's
/// projectile gravity; Phobos hooks the `0x0044D264` and `0x0044D2AE` loads.
fn emp_arc_pitch(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
    source: ProjectileCoord,
    cell: (u16, u16),
    speed: i32,
) -> Option<u16> {
    let (entity, status) = entities.get_with_status(id)?;
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let to = crate::sim::movement::ground_pose::target_get_coords(
        TargetKind::Cell(cell.0, cell.1),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )?;
    let target = ProjectileCoord::new(to.x, to.y, to.z);
    let range = crate::sim::projectile::launch::fireat_launch_distance(
        source,
        target,
        session.map_exceeds_original_size(),
    );
    let height = target.z.wrapping_sub(source.z);
    // 0x0070D590 with weapon 0: no WeaponType is a high arc; else Lobber=,
    // or a TarCom above the Location higher than its planar distance.
    let high_root = match weapon_zero(entities, interner, rules, entity) {
        None => true,
        Some(weapon) => {
            let location = crate::sim::movement::ground_pose::object_location(
                entity,
                status.on_bridge(),
                terrain,
            );
            let tar_com = entities
                .attack_target_of(entity.stable_id())
                .and_then(|target| {
                    crate::sim::movement::ground_pose::target_get_coords(
                        target,
                        entities,
                        voxel_anims,
                        terrain_objects,
                        cells.as_ref(),
                    )
                });
            crate::sim::projectile::launch::high_arc_root(
                weapon.lobber,
                ProjectileCoord::new(location.x, location.y, location.z),
                tar_com.map(|coord| ProjectileCoord::new(coord.x, coord.y, coord.z)),
            )
        }
    };
    let gravity = weapon_zero_gravity(entities, interner, rules, id);
    let solve = |speed| {
        crate::sim::projectile::launch::solve_launch_direction(
            range, height, speed, gravity, high_root,
        )
    };
    solve(speed).or_else(|| solve(speed.wrapping_mul(10) / 8))
}

/// GetWeapon(0)'s WeaponType (vt+0x3F8, `0x004526F0`).
fn weapon_zero<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &'r RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    let object = interner.object_type(entity.type_ref(), rules)?;
    crate::sim::combat::combat_weapon::get_weapon(entity, object, 0, entities, rules, interner)
}

/// BuildingClass vt+0x2C8 (`0x0043E940`) for an EMP cannon whose weapon 0 is
/// not `IsLaser=` (`+0x149`; `0x0043EB58..0x0043ED11`): the pitch
/// [`emp_arc_pitch`] gives from vt+0x300 at the launch speed. The target's
/// two ground-height reads and the FLH heading are discarded
/// (`0x0043EB6D`, `0x0043EBEB`). `None` where neither arc reaches the cell:
/// native then returns an uninitialized stack word (`0x0043ED05`).
fn emp_barrel_pitch(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
    cell: (u16, u16),
) -> Option<u16> {
    let speed = emp_launch_speed(
        entities,
        interner,
        voxel_anims,
        terrain_objects,
        terrain,
        rules,
        id,
        cell,
    );
    let entity = entities.get(id)?;
    let source = fire_coord::turret_pivot_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        entity,
        0,
    )?;
    emp_arc_pitch(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        terrain,
        rules,
        id,
        source,
        cell,
        speed,
    )
}

/// Status 2 (`0x0044CEEC..0x0044D535`). Over the cell (0, 0) the cannon parks
/// (`0x0044CF3B..0x0044CF5D`). Otherwise the barrel turns to its pitch
/// (`0x0044CF7A`) and a bullet of weapon 0's BulletType, damage, warhead and
/// Bright, at three quarters of the launch speed (`0x0044D09A..0x0044D0BE`),
/// targets the cell from vt+0x300: its velocity
/// ([`crate::sim::projectile::launch::emp_cannon_launch_velocity`]) heads
/// along the FLH-to-cell-centre direction (`atan2` at `0x0044D04F`) at the
/// full speed, pitched to the arc (or 0xFA00). A refused shot is deleted
/// and the cannon parks. The bullet's Fire is left for the world caller
/// ([`CallFollowUp::AdmitBullet`](crate::sim::world::CallFollowUp::AdmitBullet)),
/// which then runs what follows the Fire ([`emp_shot_report`]).
fn emp_shot<'r>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &'r RuleSet,
    id: u64,
    cell: (u16, u16),
    weapon_slot: i32,
) -> EmpShot<'r> {
    let Some(entity) = substrate.entities.get(id) else {
        return EmpShot::Parked(1);
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    let Some(weapon) = crate::sim::combat::combat_weapon::get_weapon(
        entity,
        object,
        weapon_slot,
        &substrate.entities,
        rules,
        &*interner,
    ) else {
        // Native dereferences the missing WeaponType (`0x0044D08A`).
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    if cell == (0, 0) {
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    }
    let now = session.binary_frame();
    if let Some(barrel) = emp_barrel_pitch(
        &substrate.entities,
        &substrate.voxel_anims,
        &*interner,
        terrain_objects,
        session,
        terrain,
        rules,
        id,
        cell,
    ) && let Some(entity) = substrate.entities.get_mut(id)
    {
        entity.set_barrel_elevation(barrel, now);
    }
    let Some((slot, entity)) = substrate.entities.get_in_hot_slot(id) else {
        return EmpShot::Parked(1);
    };
    let hot = substrate.entities.hot_at(slot);
    let flh = fire_coordinate(
        &substrate.entities,
        &*interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        &FireSource::of_entity(entity, hot.body_facing(), hot.attack_target().target()),
        object,
        weapon_slot,
        0,
        Flh::default(),
    )
    .coord;
    let centre = (
        i32::from(cell.0 as i16) * 256 + 128,
        i32::from(cell.1 as i16) * 256 + 128,
    );
    let speed = emp_launch_speed(
        &substrate.entities,
        &*interner,
        &substrate.voxel_anims,
        terrain_objects,
        terrain,
        rules,
        id,
        cell,
    );
    let Some(source) = fire_coord::turret_pivot_coordinate(
        &substrate.entities,
        &*interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        entity,
        0,
    ) else {
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    let pitch = emp_arc_pitch(
        &substrate.entities,
        &substrate.voxel_anims,
        &*interner,
        terrain_objects,
        session,
        terrain,
        rules,
        id,
        source,
        cell,
        speed,
    )
    .unwrap_or(EMP_FALLBACK_PITCH);
    let velocity = crate::sim::projectile::launch::emp_cannon_launch_velocity(
        crate::sim::projectile::launch::emp_cannon_heading(flh, centre),
        speed,
        pitch,
    );
    let Some(warhead) = weapon
        .warhead
        .as_deref()
        .and_then(|name| rules.warhead(name))
    else {
        // Native constructs the bullet with a null warhead.
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    let bullet_id = substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    let payload = ProjectilePayload::new(
        weapon.damage,
        interner.intern(&warhead.id),
        weapon.projectile.as_deref().map(|id| interner.intern(id)),
        weapon.bright,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    let target = ProjectileTarget::looked_up_cell(terrain, cell.0, cell.1);
    let Some(bullet) = FiredBullet::launched(
        &substrate.entities,
        &*interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        native_unique_id,
        id,
        target,
        payload,
        speed.wrapping_mul(3) / 4,
        source,
        velocity,
    ) else {
        return EmpShot::Parked(park(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            rules,
        ));
    };
    substrate
        .call_follow_ups
        .admit_bullet(&mut *interner, weapon, bullet_id, bullet);
    EmpShot::Fired(EmpShotReport {
        weapon,
        has_turret: object.has_turret,
        is_gattling: object.is_gattling,
        flh,
    })
}

/// Status 2's shot ([`emp_shot`]): parked, with the delay the cannon
/// returns, or fired, with what [`emp_shot_report`] reads after the Fire.
enum EmpShot<'r> {
    Parked(i32),
    Fired(EmpShotReport<'r>),
}

/// Weapon 0's `Report=` list, the type's `Turret=` and `IsGattling=`
/// (`+0xCD5`), and GetFLH(0), where the Report plays.
struct EmpShotReport<'r> {
    weapon: &'r crate::rules::weapon_type::WeaponType,
    has_turret: bool,
    is_gattling: bool,
    flh: ProjectileCoord,
}

/// What status 2 does once its shell is fired: a `Turret=` type's recoil
/// arms (`0x0044D48C..0x0044D4BB`) and, unless `IsGattling=`, one Main draw
/// picks a `Report=` sound at GetFLH(0) (`0x0044D4D4..0x0044D51A`); status
/// 3, returns 1.
fn emp_shot_report(
    entities: &mut EntityStore,
    main_rng: &mut SimRng,
    sounds: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    id: u64,
    report: EmpShotReport<'_>,
) -> i32 {
    // This direct arm (`0x0044D48C..0x0044D4BB`) is not the FireAt tail
    // Phobos hooks, so Phobos itself leaves it alone; VERA still applies
    // `TurretRecoil.Suppress` here so a suppressing EMP weapon stays at
    // rest, matching the key's documented per-weapon meaning. The store
    // arm wakes unconditionally, then gates on `has_turret` and presence.
    if !report.weapon.turret_recoil_suppressed(rules.phobos()) {
        entities.fire_voxel_recoil(id, report.has_turret);
    } else {
        // The old `get_mut` woke before the Suppress check; keep that.
        entities.wake_voxel_recoil(id);
    }
    // Native divides by a zero Report count; Ares hook 44D4CA (10014130)
    // skips the sound then.
    let count = report.weapon.report_count();
    if !report.is_gattling && count > 0 {
        let pick = main_rng.next_u32() % count as u32;
        if let Some(sound) = report.weapon.report_item(pick as usize) {
            sounds.emit(SimSoundEvent::voc_at_world_coord(
                rules.sound_name(sound),
                crate::sim::anim_class::AnimWorldCoord {
                    x: report.flh.x,
                    y: report.flh.y,
                    z: report.flh.z,
                },
            ));
        }
    }
    if let Some(mission) = entities.mission_mut(id) {
        mission.set_handler_state(3);
    }
    1
}

/// Status 0's warning (`0x0044C9DC..0x0044CA74`): a PSIWARN anim at the
/// owner's NukeTarget cell (its GetCoords, vt+0x48), constructed with
/// (delay 0, loop 1, flags 0x600, ZAdjust 0, not reversed), its bullet
/// (`+0x17C`, `0x00424C90`) none, its house (`+0x180`, `0x00424CA0`) the
/// silo's owner and hidden (`+0x19D`). The silo holds it at `+0x54C`
/// (`0x0044CA74`) until status 2 hands it to the missile and clears the field
/// (`0x0044CB04..0x0044CB14`); both run in one visit, so VERA passes it on.
fn spawn_warning(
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
    houses: &Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
) -> Option<crate::sim::anim_class::AnimId> {
    let owner = substrate.entities.get(id)?.owner();
    let (rx, ry) = nuke_target(&substrate.entities, houses, id)?;
    let coord = cell_ground_coord(resolved_terrain.as_ref(), rx, ry);
    // Ares hook 44C9FF (10036750): the firing type's `Nuke.PsiWarning`;
    // none skips the warning (0x0044CA7A).
    let warning = if rules.ares() {
        firing_nuke(&substrate.entities, rules, id)?
            .psi_warning
            .clone()?
    } else {
        WARNING_ANIM.to_owned()
    };
    let anim = spawn_anim(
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
        &warning,
        coord,
        true,
    )?;
    substrate.set_anim_owner_house(anim, owner);
    Some(anim)
}

/// The cell silo `id` strikes: its owner's NukeTarget (HouseClass, which
/// `SuperClass::Launch` writes), or with VERA's Superweapon Limit the silo's
/// own ([`crate::sim::mission::leaf::BuildingMissionLeaf::own_nuke_target`]).
fn nuke_target(entities: &EntityStore, houses: &Houses, id: u64) -> Option<(u16, u16)> {
    let entity = entities.get(id)?;
    entity
        .mission_leaf
        .as_building()
        .and_then(|leaf| leaf.own_nuke_target())
        .or_else(|| houses.get(&entity.owner()).map(|house| house.nuke_target()))
}

/// Status 2 (`0x0044CA97..0x0044CCB6`): the missile, a bullet of the firing
/// type's `WeaponType=` (SuperWeaponType `+0x9C`, the type at the silo's
/// `+0x5F8`) built by `CreateBullet @ 0x0046B050` with the weapon's
/// BulletType, damage and warhead, the NukeTarget cell as target, the silo as
/// owner and speed 255, given the weapon (`SetWeaponType @ 0x0046B260`) and
/// handed to the warning anim (`0x0044CB0F`). It leaves the silo's weapon-0
/// fire coordinate with no offset (GetFLH, vt+0xB0) straight up
/// ([`crate::sim::projectile::launch::missile_launch_velocity`] at 10.0).
/// Its Fire waits for the caller as a [`CallFollowUp::AdmitBullet`] note;
/// the answer is the launch point, where the caller then plays the take-off
/// ([`missile_take_off`]). `None` ends the status with no take-off (returns
/// 1), where native dereferences a missing type.
///
/// [`CallFollowUp::AdmitBullet`]: crate::sim::world::CallFollowUp::AdmitBullet
fn launch_missile(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &Houses,
    map: &WorldMap,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    warning: Option<crate::sim::anim_class::AnimId>,
) -> Option<ProjectileCoord> {
    let (slot, entity) = substrate.entities.get_in_hot_slot(id)?;
    let hot = substrate.entities.hot_at(slot);
    let firing = entity
        .mission_leaf
        .as_building()
        .map_or(-1, |leaf| leaf.firing_super_weapon());
    let weapon = usize::try_from(firing)
        .ok()
        .and_then(|index| rules.super_weapon_order.get(index))
        .and_then(|name| rules.super_weapon(name))
        .and_then(|sw| sw.weapon_type.as_deref())
        .and_then(|name| rules.weapon(name));
    let warhead = weapon.and_then(|weapon| rules.weapon_warhead(weapon));
    let (Some(weapon), Some(warhead), Some(object)) = (
        weapon,
        warhead,
        interner.object_type(entity.type_ref(), rules),
    ) else {
        // Native dereferences the missing WeaponType or warhead.
        return None;
    };
    let (rx, ry) = nuke_target(&substrate.entities, houses, id)?;
    let origin = fire_coordinate(
        &substrate.entities,
        &*interner,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        binary_frame,
        rules,
        &FireSource::of_entity(entity, hot.body_facing(), hot.attack_target().target()),
        object,
        0,
        0,
        Flh::default(),
    )
    .coord;
    let bullet_id = substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    if let Some(warning) = warning {
        substrate.set_anim_attached_bullet(warning, Some(bullet_id));
    }
    // Ares hook 44CB4C (10036660) replaces the vanilla velocity with (0, 0,
    // 10) for a `Vertical=` BulletType, else (0, 0, 100).
    let velocity = if rules.ares() {
        crate::sim::projectile::ProjectileVelocity::new(
            0,
            0,
            if weapon
                .projectile
                .as_deref()
                .and_then(|name| rules.projectile(name))
                .is_some_and(|projectile| projectile.vertical)
            {
                10
            } else {
                100
            },
        )
    } else {
        crate::sim::projectile::launch::missile_launch_velocity(MISSILE_VELOCITY_SCALE)
    };
    // The target is the CellClass `Map[NukeTarget]` gives (`0x0044CAB0..0x0044CAB5`,
    // then CreateBullet at `0x0044CAED`): the shared dummy for a cell off the map.
    let target = ProjectileTarget::looked_up_cell(map.resolved_terrain.as_ref(), rx, ry);
    let payload = ProjectilePayload::new(
        weapon.damage,
        interner.intern(&warhead.id),
        weapon.projectile.as_deref().map(|id| interner.intern(id)),
        weapon.bright,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    // The hook also remembers the firing type on the missile (BulletExt
    // NukeSW), which the bullet carries into its Fire.
    let firing_type = if rules.ares() {
        usize::try_from(firing)
            .ok()
            .and_then(|index| rules.super_weapon_order.get(index))
            .map(|name| interner.intern(name))
    } else {
        None
    };
    if let Some(bullet) = FiredBullet::launched(
        &substrate.entities,
        &*interner,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        rules,
        native_unique_id,
        id,
        target,
        payload,
        MISSILE_SPEED,
        origin,
        velocity,
    ) {
        let bullet = bullet.with_ares_nuke_sw(firing_type);
        substrate
            .call_follow_ups
            .admit_bullet(&mut *interner, weapon, bullet_id, bullet);
    }
    Some(origin)
}

/// The rest of status 2 after the missile's Fire (`0x0044CB6A..0x0044CCB6`):
/// the take-off anim (`[General] NukeTakeOff=`, `Rules+0x98`) plays at the
/// launch point `origin` with ZAdjust -100. Status 3.
fn missile_take_off(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
    origin: ProjectileCoord,
) {
    // It takes the type's `Nuke.TakeOff`, else `[General] NukeTakeOff=`,
    // whose ZAdjust becomes -100 only while still 0.
    let take_off = if rules.ares() {
        firing_nuke(&substrate.entities, rules, id)
            .and_then(|nuke| nuke.take_off.clone())
            .unwrap_or_else(|| Some(rules.general.nuke_take_off.clone()))
    } else {
        Some(rules.general.nuke_take_off.clone())
    };
    if let Some(anim) = take_off.and_then(|name| {
        spawn_anim(
            object_placement_scope.depth(),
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
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            &name,
            origin,
            false,
        )
    }) {
        let unset = if rules.ares() {
            substrate
                .anims
                .get(anim)
                .is_some_and(|anim| anim.z_adjust() == 0)
        } else {
            true
        };
        if unset {
            substrate.set_anim_z_adjust(anim, TAKE_OFF_Z_ADJUST);
        }
    }
    if let Some(mission) = substrate.entities.mission_mut(id) {
        mission.set_handler_state(3);
    }
}

/// The SWTypeExt Nuke fields of the type the silo fires (`+0x5F8`, the
/// type's `[SuperWeaponTypes]` index SW_NuclearMissile::Activate stores).
fn firing_nuke<'r>(
    entities: &EntityStore,
    rules: &'r RuleSet,
    id: u64,
) -> Option<&'r crate::rules::superweapon_type::AresNukeRules> {
    let firing = entities
        .get(id)?
        .mission_leaf
        .as_building()?
        .firing_super_weapon();
    let name = rules
        .super_weapon_order
        .get(usize::try_from(firing).ok()?)?;
    Some(rules.super_weapon_metadata(name)?.launch().nuke())
}

/// `AnimClass::AnimClass @ 0x00421EA0` with (delay 0, loop 1, flags 0x600,
/// ZAdjust 0, not reversed) at `coord`; `hidden` is the producer's `+0x19D`.
fn spawn_anim(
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
    coord: ProjectileCoord,
    hidden: bool,
) -> Option<crate::sim::anim_class::AnimId> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let world = crate::sim::anim_class::AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    };
    let type_name = interner.intern(&name.to_ascii_uppercase());
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        draw_runtime: crate::sim::anim_class::AnimDrawRuntime {
            hidden,
            ..Default::default()
        },
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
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
        None,
    ) {
        Ok(anim) => Some(anim),
        Err(error) => {
            log::debug!("nuclear silo anim [{name}] did not construct: {error}");
            None
        }
    }
}

#[cfg(all(test, tests_sim_world_techno))]
mod tests {
    //! Native comparisons (`tools/superweapon_oracle.py` section
    //! `mission_missile`; `--check` regenerates it).

    use super::*;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, test_flat_cell, test_grid};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;

    /// Only the superweapon names `NukeCarrier`, as in a rules file
    /// without retail's `[WEEDGUY] Primary=NukeCarrier`.
    const RULES: &str = "[General]\nNukeTakeOff=NUKETO\n\
        [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
        [BuildingTypes]\n0=NAMISL\n1=GAPILE\n\
        [SuperWeaponTypes]\n0=NukeSpecial\n\
        [NukeSpecial]\nType=MultiMissile\nWeaponType=NukeCarrier\n\
        [NAMISL]\nStrength=1000\nNukeSilo=yes\nSuperWeapon=NukeSpecial\n\
        [GAPILE]\nStrength=1000\n\
        [NukeCarrier]\nDamage=1000\nProjectile=GiantNukeUp\nSpeed=100\nWarhead=NukeMaker\n\
        [GiantNukeUp]\nArm=2\nAcceleration=1\nVertical=yes\nDetonationAltitude=20000\n\
        [Warheads]\n0=NukeMaker\n\
        [NukeMaker]\nNukeMaker=yes\n\
        [Animations]\n0=PSIWARN\n1=NUKETO\n\
        [Missile]\nRate=1\n";
    const ART: &str = "[NAMISL]\nFoundation=1x1\n[GAPILE]\nFoundation=1x1\n\
        [PSIWARN]\n[NUKETO]\n";

    fn rules() -> RuleSet {
        let art = IniFile::from_str(ART);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(RULES),
            &art,
        )
        .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    }

    /// `RULES` with weapon 0 on the silo and a Phobos-enabled projectile whose
    /// authored `Gravity=` is `gravity` (none leaves the key unset).
    fn emp_rules(gravity: Option<&str>) -> RuleSet {
        let art = IniFile::from_str(ART);
        let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
        let mut patch = String::from(
            "[General]\nPhobos=yes\n[AudioVisual]\nGravity=3\n\
             [Projectiles]\n0=EMPShell\n[NAMISL]\nPrimary=EMPWeapon\n\
             [EMPWeapon]\nDamage=100\nProjectile=EMPShell\nSpeed=100\nWarhead=NukeMaker\n\
             [EMPShell]\nROT=0\nFloater=no\n",
        );
        if let Some(gravity) = gravity {
            patch.push_str(&format!("Gravity={gravity}\n"));
        }
        ini.merge(&IniFile::from_str(&patch));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    }

    /// A silo (or a building that is not one) at (20, 30) whose owner's
    /// NukeTarget is `target`, on ground raised `target_level` there.
    fn world(
        rules: &RuleSet,
        kind: &str,
        target: (u16, u16),
        target_level: u8,
    ) -> (Simulation, u64) {
        let mut sim = Simulation::with_seed(5);
        crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, rules);
        crate::sim::world::sim_construction::resolve_type_handles(
            &mut sim.interner,
            &mut sim.rule_handles,
            rules,
        );
        let owner = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(owner, 1, None, true, 0, 10));
        sim.map.resolved_terrain = Some(test_grid(80, 220, |x, y| ResolvedTerrainCell {
            level: if (x, y) == target { target_level } else { 0 },
            ..test_flat_cell(x, y)
        }));
        crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, (target, target_level));
        let silo = sim
            .spawn_object_at_height(kind, "Russians", 20, 30, 0, 0, rules)
            .unwrap();
        sim.houses.get_mut(&owner).unwrap().set_nuke_target(target);
        sim.substrate
            .entities
            .get_mut(silo)
            .unwrap()
            .mission_leaf
            .set_building_firing_super_weapon(0);
        (sim, silo)
    }

    /// Ares hooks 44C9FF (10036750) and 44CB4C (10036660): the firing
    /// type's `Nuke.PsiWarning=none` skips the warning, its `Nuke.TakeOff`
    /// plays at the launch point, and the missile remembers the type.
    #[test]
    fn ares_silo_missile_takes_the_firing_types_anims() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let art = IniFile::from_str(&format!("{ART}[FLAME]\n"));
        let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
        ini.merge(&IniFile::from_str(
            "[NukeSpecial]\nNuke.PsiWarning=none\nNuke.TakeOff=FLAME\n\
             [Animations]\n0=PSIWARN\n1=NUKETO\n2=FLAME\n",
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let (mut sim, silo) = world(&rules, "NAMISL", (50, 60), 0);
        sim.substrate
            .entities
            .mission_mut_for_test(silo)
            .unwrap()
            .set_handler_state(0);
        mission_missile(
            &mut sim,
            silo,
            &rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
        let names: Vec<_> = sim
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
            .collect();
        assert_eq!(names, ["FLAME"]);
        let (_, bullet) = sim.projectiles.iter().next().unwrap();
        assert_eq!(
            bullet.ares_nuke_sw().map(|id| sim.interner.resolve(id)),
            Some("NukeSpecial")
        );
    }

    /// `BulletClass::Fire` keeps the target cell's vt+0x58 (`0x00468707`):
    /// over a structural bridge deck, 416 leptons above its ground.
    #[test]
    fn the_missile_aims_at_the_bridge_deck_of_its_target_cell() {
        let rules = rules();
        let target = (50, 60);
        let (mut sim, silo) = world(&rules, "NAMISL", target, 0);
        let grid = sim.map.resolved_terrain.as_mut().unwrap();
        grid.cell_mut_for_test(target.0, target.1)
            .unwrap()
            .bridge_facts
            .raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        sim.substrate
            .entities
            .mission_mut_for_test(silo)
            .unwrap()
            .set_handler_state(2);
        mission_missile(
            &mut sim,
            silo,
            &rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
        let (_, bullet) = sim.projectiles.iter().next().unwrap();
        let ground = cell_ground_coord(sim.map.resolved_terrain.as_ref(), target.0, target.1);
        assert_eq!(
            [
                bullet.launch_target().x,
                bullet.launch_target().y,
                bullet.launch_target().z
            ],
            [ground.x, ground.y, ground.z + 416]
        );
    }

    /// Phobos `BuildingClass_Mission_Missile_ApplyGravity` (`0x0044D074`,
    /// `0x0044D264`, `0x0044D2AE`): weapon 0's projectile gravity feeds both
    /// the launch speed and the arc pitch. Unset `Gravity=` keeps the retail
    /// `[AudioVisual] Gravity=`.
    #[test]
    fn emp_cannon_uses_weapon_zero_projectile_gravity() {
        use crate::util::native_ballistics::{BallisticGravity, ballistic_launch_speed};
        use crate::util::native_x87::NativeF64Bits;

        let target = (50, 60);
        let source = ProjectileCoord::new(20 * 256 + 128, 30 * 256 + 128, 0);

        let stock_rules = emp_rules(None);
        let (stock_sim, stock_id) = world(&stock_rules, "NAMISL", target, 0);
        let stock_distance = object_distance_to(
            &stock_sim.substrate.entities,
            &stock_sim.substrate.voxel_anims,
            &stock_sim.terrain_objects,
            stock_sim.map.resolved_terrain.as_ref(),
            stock_id,
            TargetKind::Cell(target.0, target.1),
        )
        .unwrap_or(0);
        let stock_speed = emp_launch_speed(
            &stock_sim.substrate.entities,
            &stock_sim.interner,
            &stock_sim.substrate.voxel_anims,
            &stock_sim.terrain_objects,
            stock_sim.map.resolved_terrain.as_ref(),
            &stock_rules,
            stock_id,
            target,
        );
        assert_eq!(
            stock_speed,
            ballistic_launch_speed(stock_distance, BallisticGravity::Rules(3), false)
        );
        let stock_pitch = emp_arc_pitch(
            &stock_sim.substrate.entities,
            &stock_sim.substrate.voxel_anims,
            &stock_sim.interner,
            &stock_sim.terrain_objects,
            &stock_sim.session,
            stock_sim.map.resolved_terrain.as_ref(),
            &stock_rules,
            stock_id,
            source,
            target,
            stock_speed,
        )
        .expect("the stock arc reaches the target cell");

        let phobos_rules = emp_rules(Some("48"));
        let (phobos_sim, phobos_id) = world(&phobos_rules, "NAMISL", target, 0);
        let phobos_distance = object_distance_to(
            &phobos_sim.substrate.entities,
            &phobos_sim.substrate.voxel_anims,
            &phobos_sim.terrain_objects,
            phobos_sim.map.resolved_terrain.as_ref(),
            phobos_id,
            TargetKind::Cell(target.0, target.1),
        )
        .unwrap_or(0);
        let phobos_speed = emp_launch_speed(
            &phobos_sim.substrate.entities,
            &phobos_sim.interner,
            &phobos_sim.substrate.voxel_anims,
            &phobos_sim.terrain_objects,
            phobos_sim.map.resolved_terrain.as_ref(),
            &phobos_rules,
            phobos_id,
            target,
        );
        assert_eq!(
            phobos_speed,
            ballistic_launch_speed(
                phobos_distance,
                BallisticGravity::Value(NativeF64Bits::from_bits(48.0f64.to_bits())),
                false
            )
        );
        assert_ne!(phobos_speed, stock_speed);

        let phobos_pitch = emp_arc_pitch(
            &phobos_sim.substrate.entities,
            &phobos_sim.substrate.voxel_anims,
            &phobos_sim.interner,
            &phobos_sim.terrain_objects,
            &phobos_sim.session,
            phobos_sim.map.resolved_terrain.as_ref(),
            &phobos_rules,
            phobos_id,
            source,
            target,
            phobos_speed,
        )
        .expect("the heavier arc reaches the target cell");
        assert_ne!(phobos_pitch, stock_pitch);
    }
}
