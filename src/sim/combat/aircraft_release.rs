//! Aircraft Mission_Attack's strike states 4..9 (`0x00417FE0`), run by the
//! receiver where VERA's FireAt lives, inside the aircraft's own AI visit:
//! [`visit`] answers what [`aircraft::attack_mission`]'s strike asks
//! (GetFireError, IsClose) and does what it names, the facings, the state-4
//! burst and the single shots of states 5..9. Each [`shoot`] is
//! [`aircraft::fire_at`], whose TechnoClass::FireAt is the receiver's
//! emission.
//!
//! [`aircraft::attack_mission`]: crate::sim::aircraft::attack_mission
//! [`aircraft::fire_at`]: crate::sim::aircraft::fire_at

use super::*;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::sim::aircraft::attack_mission::{
    StrikeAct, StrikeFacts, StrikeSeen, Visit, strike_acts, strike_aims, strike_asks_close,
    strike_leaves, strike_visit,
};
use crate::sim::aircraft::fire_at::{
    FireAtAct, ShroudedClient, drops_payload, fire_at_acts, shrouded_client,
};
use crate::sim::bomb::BombList;
use crate::sim::combat::combat_weapon::SelectedWeapon;
use crate::sim::combat::phobos_multiweapon::{
    WeaponSelectionWorld, select_weapon_against_with_world,
    select_weapon_index_against_in_query_with_world,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::scatter_target_cell_from;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::launch::{AircraftBulletCourse, aircraft_bullet_velocity};
use crate::sim::projectile::{ProjectileStore, ProjectileVelocity};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::{FogState, VisionConfig};
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::{
    HumanPlayerClients, UninitContext, human_player_client_set, seat_map_walk, sight_height_grid,
    sight_reveal_config,
};

#[cfg(all(test, any(tests_sim_combat_a_c, tests_sim_combat_d_z)))]
#[path = "aircraft_release_tests.rs"]
mod tests;

/// `SelectWeapon(Target)` as the aircraft's strike loop and `Fire_At`'s
/// `weaponIdx` argument read it: the chosen weapon array index and its
/// resolved shot when a warhead/projectile pair exists.
#[allow(clippy::too_many_arguments)]
fn select_shot_against<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &'r RuleSet,
    id: u64,
) -> Option<(i32, Option<SelectedWeapon<'r>>)> {
    let (slot, entity) = entities.get_in_hot_slot(id)?;
    let obj = interner.object_type(entity.type_ref(), rules)?;
    let target = entities.attack_target_at(slot).target();
    let world = WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: Some(occupancy),
    };
    select_weapon_against_with_world(
        rules,
        entity,
        obj,
        &combat_weapon::attacker_facts_with_gattling_stage(
            entity,
            entities.mission_at(slot),
            obj,
            entities.gattling_at(slot).stage(),
        ),
        target.as_ref(),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        resolved_terrain,
        Some(alliances),
        Some(&world),
    )
}

/// One live `SelectWeapon(Target)` answer: the burst bound, the weapon-array
/// index (`Fire_At`'s `wpIdx`), and the shot the target coordinates resolved
/// to.
struct LiveShot<'r> {
    burst: i32,
    weapon_index: i32,
    shot: Option<AdmittedFire<'r>>,
}

/// Re-read Target, selection facts and weapon tier after each synchronous shot.
/// A detached/null target still participates in SelectWeapon and the loop bound,
/// but Techno FireAt6FDDAE returns without emitting or rearming.
fn live_shot<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &'r RuleSet,
    id: u64,
) -> Option<LiveShot<'r>> {
    let (weapon_index, selected) = select_shot_against(
        entities,
        interner,
        terrain_objects,
        alliances,
        houses,
        bombs,
        occupancy,
        resolved_terrain,
        overlays,
        binary_frame,
        rules,
        id,
    )?;
    let (slot, entity) = entities.get_in_hot_slot(id)?;
    let obj = interner.object_type(entity.type_ref(), rules)?;
    let target = entities.attack_target_at(slot).target();
    let selected = selected?;
    let burst = selected.weapon.burst;
    let coordinates = match target {
        Some(TargetKind::Entity(id)) => entities
            .get(id)
            .map(|target| (target_coords(target), target.type_ref()))
            .or_else(|| {
                let terrain = terrain_objects.objects().get(&id)?;
                Some((
                    resolve_target_coords(
                        &TargetKind::Entity(id),
                        entities,
                        terrain_objects,
                        resolved_terrain,
                    )?,
                    terrain.type_ref(),
                ))
            }),
        Some(target @ TargetKind::Cell(..)) => {
            resolve_target_coords(&target, entities, terrain_objects, resolved_terrain)
                .map(|coords| (coords, entity.type_ref()))
        }
        None => None,
    };
    let shot = coordinates.map(|(target_coords, target_type_ref)| AdmittedFire {
        prepared: None,
        snap: build_attacker_snapshot(
            entity,
            entities.body_facing_at(slot),
            entities.mission_at(slot),
            target.unwrap(),
            None,
        ),
        attacker_override: None,
        obj,
        selected,
        target_coords,
        target_type_ref,
        is_garrison: false,
        force_full_rearm: false,
    });
    Some(LiveShot {
        burst,
        weapon_index,
        shot,
    })
}

/// The facts of an aircraft's strike visit, with its type. `None` when the
/// aircraft is not in a strike state (4..9).
fn strike_facts<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rules: &'r RuleSet,
    id: u64,
) -> Option<(StrikeFacts, &'r ObjectType)> {
    let (slot, entity) = entities.get_in_hot_slot(id)?;
    let state = crate::sim::aircraft::attack_state(entity, entities.mission_at(slot))
        .filter(|state| (4..=9).contains(state))?;
    let obj = interner.object_type(entity.type_ref(), rules)?;
    let weapon0 = combat_weapon::own_primary(entity, obj, rules);
    let facts = StrikeFacts {
        state,
        target: crate::sim::combat::target_present(
            entities.attack_target_at(slot).target(),
            entities,
            terrain_objects,
        ),
        ammo: live_ammo(entities, id),
        strafe: combat_weapon::aircraft_strafes(rules, obj, entity),
        fighter: obj.fighter,
        curley_shuffle: rules.curley_shuffle_for(obj),
        weapon0_rof: weapon0.map_or(0, |weapon| weapon.rof),
        weapon0_range: weapon0.map_or(0, |weapon| weapon.range_leptons),
        speed: crate::util::fixed_math::ra2_speed_to_leptons_per_frame(obj.speed),
        charge_follow_up: rules.charges_follow_up_aircraft_shot(),
    };
    Some((facts, obj))
}

/// Ammo `+0x2FC` as it stands now; -1 is unlimited.
fn live_ammo(entities: &EntityStore, id: u64) -> i32 {
    entities
        .get(id)
        .and_then(|entity| entity.ammo())
        .map_or(-1, |ammo| ammo.current())
}

/// State4 setters4182D3..41830C and state 5's `0x004185AC..0x004185DF`;
/// Set does not snap.
fn face_target(
    entities: &mut EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    frame: u32,
) {
    let Some(target) = entities.attack_target_of(id) else {
        return;
    };
    let Some(desired) = entities.get(id).and_then(|entity| {
        crate::sim::movement::turret::facing_toward_target(
            entity,
            &target,
            entities,
            terrain_objects,
            terrain,
        )
    }) else {
        return;
    };
    if let Some((entity, body_facing)) = entities.get_mut_with_body_facing(id) {
        entity.ensure_fly_secondary_facing(*body_facing);
        body_facing.set(desired, frame);
        if let Some(secondary) = entity.barrel_facing.as_mut() {
            secondary.set(desired, frame);
        }
    }
}

/// What the visit's questions answer: GetFireError
/// (`vt+0x3C0(Target, vt+0x2E4 SelectWeapon(Target), 1)`), then IsClose
/// (`vt+0x3AC`) where the strike asks it. Each reads its own SelectWeapon
/// with the live target, `subject`'s, and puts that slot in `subject`;
/// without a weapon the shot is illegal and the target not close.
fn strike_answers(
    facts: &StrikeFacts,
    mut subject: fire_error_world::FireSubject<'_>,
) -> (fire_error::FireError, bool) {
    let cells = subject.terrain.map(NativeCellQuery::canonical);
    let select_weapon = |subject: &fire_error_world::FireSubject<'_>| {
        let (slot, _) = subject
            .entities
            .get_in_hot_slot(subject.firer.stable_id())?;
        let world = WeaponSelectionWorld {
            houses: subject.houses,
            bombs: subject.bombs,
            occupancy: Some(subject.occupancy),
        };
        select_weapon_index_against_in_query_with_world(
            subject.rules,
            subject.firer,
            subject.obj,
            &combat_weapon::attacker_facts_with_gattling_stage(
                subject.firer,
                subject.entities.mission_at(slot),
                subject.obj,
                subject.entities.gattling_at(slot).stage(),
            ),
            subject.target.as_ref(),
            subject.entities,
            subject.terrain_objects,
            subject.overlays,
            subject.session.binary_frame(),
            subject.interner,
            cells.as_ref(),
            Some(subject.alliances),
            Some(&world),
        )
    };
    let mut code = fire_error::FireError::Illegal;
    if let Some(weapon_index) = select_weapon(&subject) {
        subject.weapon_index = weapon_index;
        code = subject.fire_error(true);
    }
    let close = strike_asks_close(facts, code)
        && select_weapon(&subject).is_some_and(|weapon_index| {
            subject.weapon_index = weapon_index;
            subject.in_range()
        });
    (code, close)
}

/// One strike visit (states 4..9), inside the aircraft's own dispatch. Its
/// Mission+0xBC write is `AircraftClass::Mission_Attack`'s own
/// (`0x00417FE0`, stores at `0x0041801B..0x00418D17`). Target (`+0x2B4`) is
/// read live at each step, as the original reads it.
pub(super) fn visit(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    id: u64,
    out: &mut CombatEmit,
    under_attack_events: &mut Vec<UnderAttackEvent>,
) {
    let Some((facts, obj)) = strike_facts(
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        rules,
        id,
    ) else {
        return;
    };
    let binary_frame = world.session.binary_frame();
    let visit = if strike_leaves(facts.state, facts.target, facts.ammo) {
        Visit::to(10, 1)
    } else {
        if strike_aims(&facts) {
            face_target(
                &mut world.substrate.entities,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                id,
                binary_frame,
            );
        }
        let mut seen = StrikeSeen::default();
        let entities = &world.substrate.entities;
        let mut code = fire_error::FireError::Illegal;
        if let Some(firer) = entities.get(id)
            && let Some(target) = entities.attack_target_of(id)
        {
            (code, seen.close) = strike_answers(
                &facts,
                fire_error_world::FireSubject {
                    occupancy: &world.substrate.occupancy,
                    entities,
                    spawn_managers: &world.substrate.spawn_managers,
                    bombs: &world.bombs,
                    voxel_anims: &world.substrate.voxel_anims,
                    interner: &world.interner,
                    terrain_objects: &world.terrain_objects,
                    session: &world.session,
                    alliances: &world.house_alliances,
                    active_wave_links: &world.active_wave_links,
                    houses: &world.houses,
                    terrain: world.map.resolved_terrain.as_ref(),
                    overlays: world.map.overlay_grid.as_ref(),
                    power_states: &world.power_states,
                    rules,
                    // GetFireError reads the live fog when the scenario has it.
                    fog: fog_enabled_in(&world.receiver_fixture)
                        .then(|| world.fog.fire_view(&world.house_alliances)),
                    firer,
                    obj,
                    target: Some(target),
                    weapon_index: 0,
                },
            );
        }
        for act in strike_acts(&facts, code) {
            match act {
                StrikeAct::Uncloak => uncloak_to_fire(
                    &world.session,
                    &mut world.substrate,
                    &mut world.sound_events,
                    rules,
                    obj,
                    id,
                    sound_enabled_in(&world.receiver_fixture),
                ),
                // Pending ammo first (`0x0041840E`, before the first
                // SelectWeapon and the signed Burst test), then the burst,
                // each shot re-reading SelectWeapon's Burst.
                StrikeAct::Release => {
                    if let Some(ammo) = world
                        .substrate
                        .entities
                        .get_mut(id)
                        .and_then(|entity| entity.ammo_mut())
                    {
                        ammo.begin_release();
                    }
                    let mut count = 0i32;
                    while let Some(live) = live_shot(
                        &world.substrate.entities,
                        &world.interner,
                        &world.terrain_objects,
                        &world.house_alliances,
                        &world.houses,
                        &world.bombs,
                        &world.substrate.occupancy,
                        world.map.resolved_terrain.as_ref(),
                        world.map.overlay_grid.as_ref(),
                        binary_frame,
                        rules,
                        id,
                    ) {
                        if count >= live.burst {
                            break;
                        }
                        shoot(world, run, rules, obj, id, out, under_attack_events);
                        count = count.wrapping_add(1);
                    }
                }
                // An object without ammo has no round to charge, so it
                // answers as if one were pending.
                StrikeAct::MarkRelease => {
                    seen.pending = world
                        .substrate
                        .entities
                        .get_mut(id)
                        .and_then(|entity| entity.ammo_mut())
                        .is_none_or(|ammo| ammo.mark_release());
                }
                StrikeAct::FireAt => shoot(world, run, rules, obj, id, out, under_attack_events),
                // `0x00418478..0x004184BD` and the later shots' copies, away
                // from the aircraft. Phobos `FiringForceScatter` false skips
                // it after every strike shot: its hooks at those calls
                // (`0x0041847E`, `0x004186DD`, `0x0041882C`, `0x0041893B`,
                // `0x00418A4A`, `0x00418B46`) return to the instruction after
                // the call. Native reads the Target unchecked (`0x004184A5`);
                // VERA skips a missing one.
                StrikeAct::Scatter => {
                    if rules.firing_force_scatter_for(obj)
                        && let Some(target) = world.substrate.entities.attack_target_of(id)
                    {
                        scatter_target_cell_from(
                            &world.substrate.occupancy,
                            &world.substrate.entities,
                            &mut world.substrate.call_follow_ups,
                            &world.substrate.voxel_anims,
                            &world.interner,
                            &world.terrain_objects,
                            &world.houses,
                            world.session.rule_policy(),
                            &world.map.resolved_terrain,
                            id,
                            target,
                            rules,
                        );
                        world.apply_call_follow_ups(rules, run.effects());
                    }
                }
                StrikeAct::AssignTarget => {
                    if let Some(target) = world.substrate.entities.attack_target_of(id) {
                        world.assign_aircraft_destination(
                            id,
                            Some(target.into()),
                            rules,
                            run.effects(),
                        );
                    }
                }
                StrikeAct::Epilogue => {
                    seen.epilogue = crate::sim::mission::authority::rate_epilogue(
                        rules,
                        MissionType::Attack,
                        &mut world.scenario_rng,
                    );
                }
            }
        }
        seen.ammo = live_ammo(&world.substrate.entities, id);
        if facts.state == 4
            && code == fire_error::FireError::Ok
            && facts.strafe
            && obj.flight_weapons.is_some()
            && world
                .flight_panel(id, rules)
                .is_some_and(|p| p.loaded == crate::sim::world::FlightLoad::Bomb)
        {
            // Complete the release and spend its round without the extra
            // four drops of a strafing run.
            Visit::to(10, 1)
        } else {
            strike_visit(&facts, code, &seen)
        }
    };
    let (entity, mission) = world.substrate.entities.get_mut_with_mission(id).unwrap();
    mission.set_handler_state(u32::from(visit.state));
    if let Some(latch) = visit.latch
        && entity.mission_leaf.as_aircraft().is_some()
    {
        entity.mission_leaf.set_aircraft_action_latch(latch);
    }
    mission.write_dispatch_epilogue(binary_frame as i32, visit.delay);
}

/// The first passenger (`+0x118`) `AircraftClass::Fire_At` (`0x00415EE0`)
/// reads at `0x00415EEE`.
fn carries_passenger(aircraft: Option<&GameEntity>) -> bool {
    aircraft
        .and_then(|entity| entity.passenger_role().cargo())
        .is_some_and(|cargo| !cargo.is_empty())
}

/// Phobos hook `0x415EEE` (`Ext/Aircraft/Hooks.cpp:455-473`): read
/// `GetWeapon(weaponIdx)->WeaponType` for `weapon_index`, the Fire_At
/// weapon index (`SelectWeapon(Target)`) this shot's emission also uses. A
/// missing selection or an unresolvable weapon keeps the stock drop; a
/// weapon's `KickOutPassengers=` falls back to `[General]
/// AircraftWeapon.KickOutPassengers`.
fn kicks_out_passengers(
    rules: &RuleSet,
    obj: &ObjectType,
    aircraft: Option<&GameEntity>,
    weapon_index: Option<i32>,
) -> bool {
    let Some((index, entity)) = weapon_index.zip(aircraft) else {
        return true;
    };
    let Some(weapon) = combat_weapon::own_weapon(entity, obj, index, rules)
        .and_then(|record| record.weapon(rules))
    else {
        return true;
    };
    weapon.kick_out_passengers(
        rules.phobos(),
        rules.general.aircraft_weapon_kick_out_passengers,
    )
}

/// `ROT=0`'s course: Fly's Apparent_Speed (`0x004CFE20`) along
/// SecondaryFacing. RESIDUAL: another Locomotor answers its own speed
/// natively and 0 here; no aircraft that fires flies one (the Rocket missiles
/// carry no weapon). Phobos `AircraftClass_FireAt_SpeedModifiers` (hook
/// `0x415F5C`) applies the speed bonuses the aircraft flies with.
///
/// An aircraft's SecondaryFacing is its `barrel_facing`, which every
/// aircraft gets at construction (`world_spawn::construction`); a
/// fixture without one stands in with its body.
fn level_course(
    entities: &EntityStore,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    obj: &ObjectType,
    id: u64,
    frame: u32,
) -> AircraftBulletCourse {
    let aircraft = entities.get_in_hot_slot(id);
    AircraftBulletCourse::Level {
        apparent_speed: aircraft.map_or(0, |(_, entity)| {
            crate::sim::world::fly_process::paid_fly_speed(houses, entity, Some(obj), rules)
        }),
        facing: aircraft.map_or(0, |(slot, entity)| {
            entity.barrel_facing.map_or_else(
                || entities.body_facing_current_at(slot, frame),
                |barrel| barrel.current(frame),
            )
        }),
    }
}

/// The GetCoords (vt+0x48) of the target Fire_At was given.
fn strike_target_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: Option<TargetKind>,
) -> ProjectileCoord {
    let cells = terrain.map(NativeCellQuery::canonical);
    target
        .and_then(|target| {
            crate::sim::movement::ground_pose::target_get_coords(
                target,
                entities,
                voxel_anims,
                terrain_objects,
                cells.as_ref(),
            )
        })
        .map_or(ProjectileCoord::new(0, 0, 0), |coord| {
            ProjectileCoord::new(coord.x, coord.y, coord.z)
        })
}

/// GetWeapon(0)'s `Speed=` at the aircraft's rank, whatever slot fired. A
/// type without one faults natively (`0x004162ED` reads its NULL type); VERA
/// scales to 0.
fn weapon0_speed(rules: &RuleSet, obj: &ObjectType, aircraft: Option<&GameEntity>) -> i32 {
    aircraft
        .and_then(|entity| combat_weapon::own_primary(entity, obj, rules))
        .map_or(0, |weapon| weapon.speed)
}

/// Sends the bullet on `course` from FireAt's velocity.
fn set_course(projectiles: &mut ProjectileStore, bullet: u64, course: AircraftBulletCourse) {
    let velocity = projectiles
        .get(bullet)
        .map_or(ProjectileVelocity::new(0, 0, 0), |bullet| bullet.velocity());
    projectiles.redirect(bullet, aircraft_bullet_velocity(velocity, course));
}

/// The aircraft's Location (`+0x9C`).
fn aircraft_location(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<ProjectileCoord> {
    let (entity, status) = entities.get_with_status(id)?;
    let location =
        crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), terrain);
    Some(ProjectileCoord::new(location.x, location.y, location.z))
}

/// `MapClass::IsShrouded` on `client`'s map. A world without a map (a
/// fixture) has nothing to ask.
fn is_shrouded(
    fog: &FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    client: InternedId,
    point: ProjectileCoord,
) -> bool {
    terrain.is_some_and(|terrain| {
        crate::sim::vision::point_is_shrouded(
            fog,
            &NativeCellQuery::canonical(terrain),
            client,
            crate::sim::components::DriveCoord {
                x: point.x,
                y: point.y,
                z: point.z,
            },
        )
    })
}

/// The cell and height `client`'s map is revealed around: the aircraft's
/// Location, when RevealArea's house gate (`0x00567AB0..0x00567B12`,
/// [`crate::sim::vision::reveal_admits`]) admits the owner on that map: the
/// owner's own, or an ally's under `AllyReveal=`.
fn reveal_center(
    entities: &EntityStore,
    alliances: &HouseAlliances,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    client: InternedId,
    config: &VisionConfig,
) -> Option<((u16, u16), i32)> {
    let owner = entities.get(id)?.owner();
    let location = aircraft_location(entities, terrain, id)?;
    crate::sim::vision::reveal_admits(alliances, owner, client, config, interner).then_some((
        (
            location.x.div_euclid(256) as u16,
            location.y.div_euclid(256) as u16,
        ),
        location.z,
    ))
}

/// `vt+0x3CC FireAt(Target, SelectWeapon(Target))` once:
/// `AircraftClass::Fire_At @ 0x00415EE0`. The selection is read once here
/// and its weapon index handed to both `Fire_At`'s `0x415EEE` passenger
/// check and its emission.
fn shoot(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    obj: &ObjectType,
    id: u64,
    out: &mut CombatEmit,
    under_attack_events: &mut Vec<UnderAttackEvent>,
) {
    let binary_frame = world.session.binary_frame();
    let live = live_shot(
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        &world.house_alliances,
        &world.houses,
        &world.bombs,
        &world.substrate.occupancy,
        world.map.resolved_terrain.as_ref(),
        world.map.overlay_grid.as_ref(),
        binary_frame,
        rules,
        id,
    );
    // Fire_At's target, Mission_Attack's Target as the shot read it.
    let target = world.substrate.entities.attack_target_of(id);
    let aircraft = world.substrate.entities.get(id);
    if drops_payload(
        live.as_ref().map(|live| live.weapon_index),
        carries_passenger(aircraft),
        |weapon_index| kicks_out_passengers(rules, obj, aircraft, weapon_index),
    ) {
        crate::sim::aircraft::drop_payload::drop_payload(world, id, rules, run.effects());
        return;
    }
    // TechnoClass::FireAt: the shared emission, its inline damage committed
    // after the shot.
    let boundary = FireCommitBoundary::capture(out);
    let mut fired = None;
    if let Some(shot) = live.and_then(|live| live.shot) {
        let rot = bullet_type(shot.selected.weapon, rules).rot;
        fired = emit_admitted_fire(
            world,
            rules,
            shot,
            binary_frame,
            out,
            Some(rules.overlay_registry()),
            run.effects(),
            true,
        )
        .map(|bullet| (bullet, rot));
    }
    if let Some(shot) = boundary.split(out) {
        commit_shot(
            world,
            run,
            shot,
            rules,
            Some(rules.overlay_registry()),
            out,
            under_attack_events,
        );
    }
    for act in fire_at_acts(fired.map(|(_, rot)| rot)) {
        match act {
            FireAtAct::LevelCourse => {
                if let Some((bullet, _)) = fired {
                    if let Some(bomb) = world.flight_bomb_run(id, rules) {
                        world.projectiles.redirect(bullet, bomb.release_velocity());
                    } else {
                        let course = level_course(
                            &world.substrate.entities,
                            &world.houses,
                            rules,
                            obj,
                            id,
                            binary_frame,
                        );
                        set_course(&mut world.projectiles, bullet, course);
                    }
                }
            }
            FireAtAct::TargetCourse => {
                if let Some((bullet, _)) = fired {
                    let course = AircraftBulletCourse::AtTarget {
                        from: object_get_coords(
                            &world.substrate.entities,
                            &world.substrate.voxel_anims,
                            &world.terrain_objects,
                            world.map.resolved_terrain.as_ref(),
                            id,
                        )
                        .unwrap_or(ProjectileCoord::new(0, 0, 0)),
                        to: strike_target_coords(
                            &world.substrate.entities,
                            &world.substrate.voxel_anims,
                            &world.terrain_objects,
                            world.map.resolved_terrain.as_ref(),
                            target,
                        ),
                        speed: weapon0_speed(rules, obj, world.substrate.entities.get(id)),
                    };
                    set_course(&mut world.projectiles, bullet, course);
                }
            }
            // [`human_player_client_set`] of the owner: each human
            // house's map takes what its own client would, and in a campaign
            // a `PlayerControl=` house's shot asks the player's map too.
            FireAtAct::AskShroud => {
                let clients =
                    world
                        .substrate
                        .entities
                        .get(id)
                        .map_or(HumanPlayerClients::None, |entity| {
                            human_player_client_set(
                                &world.session,
                                &world.houses,
                                &world.reveal_viewers,
                                entity.owner(),
                            )
                        });
                for &client in clients.iter() {
                    let terrain = world.map.resolved_terrain.as_ref();
                    let Some(_client_map) = shrouded_client(
                        seat_map_walk(&world.session, &world.houses, terrain, client),
                        aircraft_location(&world.substrate.entities, terrain, id)
                            .unwrap_or(ProjectileCoord::new(0, 0, 0)),
                        || {
                            strike_target_coords(
                                &world.substrate.entities,
                                &world.substrate.voxel_anims,
                                &world.terrain_objects,
                                terrain,
                                target,
                            )
                        },
                        |point| is_shrouded(&world.fog, terrain, client, point),
                    ) else {
                        continue;
                    };
                    for final_pass in ShroudedClient::PASSES {
                        let config = sight_reveal_config(
                            world.playfield_bounds(),
                            world.playfield_size_height(),
                            &world.houses,
                            rules,
                        );
                        let Some((cell, z)) = reveal_center(
                            &world.substrate.entities,
                            &world.house_alliances,
                            &world.interner,
                            world.map.resolved_terrain.as_ref(),
                            id,
                            client,
                            &config,
                        ) else {
                            continue;
                        };
                        let heights = sight_height_grid(
                            &world.fog,
                            &world.map.path_grid,
                            world.map.resolved_terrain.as_ref(),
                            &config,
                        );
                        // RESIDUAL: a negative `AttackingAircraftSightRange=`
                        // indexes before RevealArea's count table natively;
                        // VERA reveals nothing. Retail is 2.
                        let radius = rules
                            .general
                            .attacking_aircraft_sight_range
                            .clamp(0, i32::from(u16::MAX))
                            as u16;
                        let _ = world.reveal_area(
                            &[client],
                            cell,
                            z,
                            radius,
                            Some(&heights),
                            final_pass,
                            &config,
                            UninitContext::new(rules).with_effects(run.effects()),
                            crate::sim::vision::MapRevealProjection::Transient,
                            world.session.current_house(),
                        );
                    }
                }
            }
            // The kamikaze tracker's membership stands for `+0x6CA`.
            FireAtAct::Expire => {
                if world.kamikaze.contains(id) {
                    world.uninit_with_context(
                        id,
                        UninitContext::new(rules).with_effects(run.effects()),
                    );
                }
            }
        }
    }
}
