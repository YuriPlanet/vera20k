//! World effects of Aircraft Mission_Attack417FE0 that run in the aircraft's
//! dispatch, in live actor order: states 0/1/3's fire-location search,
//! approach steering and destination transactions, and state 10's exit
//! (`aircraft::attack_mission::exit_visit`). State 1 consumes Scenario RNG;
//! state 3 returns a one-tick delay. States 4..9 run through the receiver
//! (`combat::aircraft_release`), in the same dispatch.
use super::{CallFollowUp, FrameEffects, Simulation};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::attack_mission;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::combat::{combat_weapon, fire_coord};
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::aircraft_fire_location::aircraft_find_fire_location;
use crate::sim::world::aircraft_fire_location::fire_location_center;
use crate::sim::world::edge_cell::Edge;
use crate::sim::world::fly_orders::aircraft_edge_cell;
use crate::sim::world::fly_orders::aircraft_house_waypoint_edge;
use crate::sim::world::sim_house_ownership::owner_is_human;
use std::ops::ControlFlow;

///418006..418030: raw Target presence chooses1/10, preserving pending ammo.
/// The caller already cleared readiness. Search belongs to the next visit.
/// Each visit returns Mission+0xBC and the frames it returns.
pub(crate) fn aircraft_begin_attack(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    id: u64,
) -> (u8, i32) {
    let present = crate::sim::combat::target_present(
        entities.attack_target_of(id),
        entities,
        terrain_objects,
    );
    (if present { 1 } else { 10 }, 1)
}

///418031..41809C, after enter_attack_state consumes pending ammo/clears
/// readiness, up to its destination setter, which is left for the world
/// caller ([`CallFollowUp::AircraftDestination`]): whether it was.
/// [`aircraft_reengage_state`] is the rest. A refused void
/// destination setter can retain the OLD NavCom; neither
/// FindFireLocation's result nor Fly MoveTo's adapter bool decides
/// whether state3 is entered. Executable corpus: aircraft_reengagement.*.
pub(crate) fn aircraft_reengage(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let entity = entities.get(id).expect("aircraft dispatch");
    let target = entities
        .attack_target_of(id)
        .filter(|&target| {
            crate::sim::combat::target_present(Some(target), entities, terrain_objects)
        })
        .map(NavTargetRef::from);
    let ammo = entity.ammo().map_or(-1, |a| a.current());
    if target.is_none() || ammo == 0 {
        return false;
    }
    let destination = aircraft_find_fire_location(
        playfield_bounds,
        occupancy,
        entities,
        spawn_managers,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        &mut *rng,
        fog,
        terrain,
        id,
        target,
        rules,
    );
    call_follow_ups.push(CallFollowUp::AircraftDestination {
        id,
        target: destination,
    });
    true
}

/// The rest of the re-engagement after its destination setter
/// ([`aircraft_reengage`] answers whether it ran): state 3 while a
/// NavCom stands, else 10, and the visit's epilogue.
pub(crate) fn aircraft_reengage_state(
    entities: &EntityStore,
    rng: &mut SimRng,
    id: u64,
    set: bool,
    rules: &RuleSet,
) -> (u8, i32) {
    let state = if set
        && entities
            .get(id)
            .expect("aircraft dispatch")
            .navigation
            .nav_com()
            .is_some()
    {
        3
    } else {
        10
    };
    //418D1D: the Attack dispatch reads MissionControl Rate, then draws even
    // when there was no target/ammo or when the destination was refused.
    (
        state,
        crate::sim::mission::authority::rate_epilogue(rules, MissionType::Attack, &mut *rng),
    )
}

/// Use the same point for alignment, descent and release, including on
/// buildings whose foundation extends well past the centre of the target.
pub(super) fn bomb_aim(
    target: TargetKind,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<[i32; 2]> {
    let (rx, ry, sx, sy) =
        crate::sim::combat::resolve_target_coords(&target, entities, terrain_objects, terrain)?;
    Some([
        i32::from(rx) * 256 + sx.to_num::<i32>(),
        i32::from(ry) * 256 + sy.to_num::<i32>(),
    ])
}

///4180A1..4182A2 after the shared entry prefix, up to the strafe
/// re-target, which is left for the world caller
/// ([`CallFollowUp::AircraftDestination`]): the visit's state, or the
/// Target [`aircraft_approach_face`] faces after it. Strafe
/// classification wins over Fighter. Other aircraft approach their
/// retained firing position, not a freshly substituted target cell.
/// Corpus: aircraft_approach.*.
pub(crate) fn aircraft_approach(
    bomb_ready: Option<bool>,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> ControlFlow<u8, TargetKind> {
    let entity = entities.get(id).expect("aircraft approach owner");
    let Some(target) = entities.attack_target_of(id).filter(|&target| {
        crate::sim::combat::target_present(Some(target), entities, terrain_objects)
    }) else {
        return ControlFlow::Break(10);
    };
    if entity.ammo().is_some_and(|a| a.current() == 0) {
        return ControlFlow::Break(10);
    }
    let object = interner
        .object_type(entity.type_ref(), rules)
        .expect("aircraft type");
    if combat_weapon::aircraft_strafes(rules, object, entity) {
        let weapon =
            combat_weapon::own_primary(entity, object, rules).expect("strafe classifier's weapon");
        let in_position = if let Some(ready) = bomb_ready {
            ready
        } else if object
            .flight_weapons
            .as_ref()
            .is_some_and(|weapons| weapon.id.eq_ignore_ascii_case(&weapons[1]))
        {
            // Loadout-only modules retain the overhead approach.
            let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
            bomb_aim(target, entities, terrain_objects, terrain).is_some_and(|[tx, ty]| {
                crate::sim::cell_kernel::native_xy_distance(tx - x, ty - y) < 160
            })
        } else {
            crate::sim::combat::object_distance_to(
                entity.stable_id(),
                &target,
                entities,
                terrain_objects,
                projectiles,
                terrain,
            )
            .is_some_and(|distance| distance < weapon.range_leptons)
        };
        if in_position {
            return ControlFlow::Break(4);
        }
        call_follow_ups.push(CallFollowUp::AircraftDestination {
            id,
            target: Some(target.into()),
        });
    } else if object.fighter
        || !crate::sim::movement::motion_query::is_moving_now(
            entity,
            entities.body_facing(id).unwrap_or_default(),
            crate::sim::movement::SpeedRules::new(rules, interner, houses),
            binary_frame,
        )
    {
        // The locomotor's Is_Moving_Now: Fly `0x004CCAC0` reads the speed
        // at +48, not the +34 request.
        return ControlFlow::Break(4);
    }
    ControlFlow::Continue(target)
}

/// The rest of the approach after its strafe re-target
/// ([`aircraft_approach`]): the barrel turns toward `target`, or
/// toward the NavCom from the muzzle beyond 512 leptons, and within 16
/// leptons of the NavCom the destination is cleared, which is left for
/// the world caller ([`CallFollowUp::AircraftDestination`]).
pub(crate) fn aircraft_approach_face(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    target: TargetKind,
    rules: &RuleSet,
) -> u8 {
    let entity = entities.get(id).expect("aircraft approach owner");
    let Some(nav) = entity.navigation.nav_com() else {
        return 1;
    };
    let distance = crate::sim::combat::object_distance_to(
        entity.stable_id(),
        &TargetKind::from(nav),
        &*entities,
        terrain_objects,
        projectiles,
        terrain,
    )
    .expect("live aircraft NavCom");
    let facing = if distance < 512 {
        crate::sim::movement::turret::facing_toward_target(
            entity,
            &target,
            &*entities,
            terrain_objects,
            terrain,
        )
        .expect("live approach Target")
    } else {
        let object = interner.object_type(entity.type_ref(), rules).unwrap();
        let slot = entities.slot_of(id).expect("aircraft approach owner");
        let body_facing = entities.body_facing_at(slot);
        let mission = entities.mission_at(slot);
        let snap =
            crate::sim::combat::build_attacker_snapshot(entity, body_facing, mission, target, None);
        let origin = fire_coord::fire_coordinate(
            &*entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            &fire_coord::FireSource::from(&snap),
            object,
            0,
            entity.seldom.weapon_burst.index(),
            crate::rules::flh::Flh::default(),
        )
        .coord;
        //4181F6..41828E: Nav+48 and GetFLH(weapon0, additive zero XYZ).
        // Reuse the muzzle owner, including its documented tilt residual.
        let destination =
            fire_location_center(&*entities, voxel_anims, terrain_objects, terrain, nav)
                .expect("live approach NavCom");
        crate::util::direction_tables::facing16_between(
            [origin.x, origin.y],
            [destination.x, destination.y],
        )
    };
    let (entity, body_facing) = entities.get_mut_with_body_facing(id).unwrap();
    entity.ensure_fly_secondary_facing(*body_facing);
    entity
        .barrel_facing
        .as_mut()
        .unwrap()
        .set(facing, binary_frame);
    if distance < 16 {
        call_follow_ups.push(CallFollowUp::AircraftDestination { id, target: None });
        4
    } else {
        3
    }
}

impl Simulation {
    /// State 10 (`0x00418BEC`) after the entry prefix.
    pub(crate) fn aircraft_exit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> (u8, i32) {
        let entity = self.substrate.entities.get(id).expect("aircraft dispatch");
        let facts = attack_mission::ExitFacts {
            ammo: entity.ammo().map_or(-1, |a| a.current()),
            target: crate::sim::combat::target_present(
                self.substrate.entities.attack_target_of(id),
                &self.substrate.entities,
                &self.terrain_objects,
            ),
            leaves_map: entity.is_mission_only(),
            human: owner_is_human(&self.session, &self.houses, entity.owner()),
            airstrike: entity.airstrike_link().is_some(),
            extended: self
                .interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| {
                    object.extended_aircraft_missions(rules.general.extended_aircraft_missions)
                }),
            team: self.team_script_vm.team_of(id).is_some(),
            loaner: entity.is_mission_only(),
            attack_move_destination: entity
                .seldom
                .mega_mission
                .attack_move_destination()
                .is_some(),
            spawn_owner: rules.phobos() && entity.seldom.spawn_owner_id.owner().is_some(),
        };
        let visit = attack_mission::exit_visit(
            &facts,
            &mut WorldExit {
                sim: self,
                id,
                rules,
                effects: effects.reborrow(),
            },
        );
        if let Some(latch) = visit.latch
            && let Some(entity) = self.substrate.entities.get_mut(id)
            && entity.mission_leaf.as_aircraft().is_some()
        {
            entity.mission_leaf.set_aircraft_action_latch(latch);
        }
        (visit.state, visit.delay)
    }
}

/// State 10's world: the target, the own-edge destination and the idle exit.
struct WorldExit<'a> {
    sim: &'a mut Simulation,
    id: u64,
    rules: &'a RuleSet,
    effects: FrameEffects<'a>,
}

impl attack_mission::ExitHost for WorldExit<'_> {
    fn clear_target(&mut self) {
        self.sim
            .assign_target_represented(self.id, None, self.rules, &mut FrameEffects::default())
            .expect("aircraft dispatch");
    }

    fn assign_edge_destination(&mut self) {
        if self.sim.flight_panel(self.id, self.rules).is_some() {
            return;
        }
        let edge = Edge::own_edge(aircraft_house_waypoint_edge(
            &self.sim.substrate.entities,
            &self.sim.houses,
            self.id,
        ));
        if let Some((rx, ry)) = aircraft_edge_cell(
            self.sim.playfield_bounds(),
            &mut self.sim.scenario_rng,
            self.sim.map.resolved_terrain.as_ref(),
            edge,
        ) {
            self.sim.assign_aircraft_destination(
                self.id,
                Some(NavTargetRef::cell(rx, ry)),
                self.rules,
                &mut self.effects,
            );
        }
    }

    /// 418CAD..418CB4: a linked plane with ammunition retreats when its
    /// designated target has gone away. The manager link remains until removal.
    fn retreat(&mut self) {
        let (entity, mission) = self
            .sim
            .substrate
            .entities
            .get_mut_with_mission(self.id)
            .unwrap();
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            mission,
            MissionId::from_known(MissionType::Retreat),
        );
    }

    fn enter_idle_mode(&mut self) {
        // Mission_Attack state 10 clears Aircraft +0x6D5 before the idle
        // call (0x00418C9B) and restores it afterwards (0x00418D00).
        if let Some(entity) = self.sim.substrate.entities.get_mut(self.id) {
            entity
                .mission_leaf
                .set_aircraft_returning_from_attack_run(false);
        }
        crate::sim::aircraft::enter_idle_mode_with(
            self.sim,
            self.id,
            self.rules,
            &mut self.effects,
            crate::sim::aircraft::IdleEntry::AfterAttack,
        );
        if let Some(entity) = self.sim.substrate.entities.get_mut(self.id) {
            entity
                .mission_leaf
                .set_aircraft_returning_from_attack_run(true);
        }
    }

    fn try_next_planning_node(&mut self) -> bool {
        self.sim.planning_start_actor(self.id, self.rules)
    }

    fn return_to_spawn_owner(&mut self) -> bool {
        let Some(owner) = self
            .sim
            .substrate
            .entities
            .get(self.id)
            .and_then(|entity| entity.seldom.spawn_owner_id.owner())
        else {
            return false;
        };
        // Phobos `0x418CF3`: SetDestination(SpawnOwner, true), then
        // QueueMission(Move, false), skipping Enter_Idle_Mode / planning.
        self.sim.assign_aircraft_destination(
            self.id,
            Some(NavTargetRef::object(owner)),
            self.rules,
            &mut self.effects,
        );
        if let Some((entity, mission)) = self.sim.substrate.entities.get_mut_with_mission(self.id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                mission,
                MissionId::from_known(MissionType::Move),
            );
        }
        true
    }

    fn resume_attack_move(&mut self) -> bool {
        let Some(destination) = self
            .sim
            .substrate
            .entities
            .get(self.id)
            .and_then(|entity| entity.seldom.mega_mission.attack_move_destination())
        else {
            return false;
        };
        // Phobos `0x418CD1`: SetArchiveTarget(nullptr), then
        // SetDestination(MegaDestination, false), QueueMission(Move, false),
        // HaveAttackMoveTarget = false.
        if let Some(entity) = self.sim.substrate.entities.get_mut(self.id) {
            entity.set_archive_target(None);
        }
        self.sim.assign_aircraft_destination(
            self.id,
            Some(destination.into()),
            self.rules,
            &mut self.effects,
        );
        let Some((entity, mission)) = self.sim.substrate.entities.get_mut_with_mission(self.id)
        else {
            return false;
        };
        let queued = crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            mission,
            MissionId::from_known(MissionType::Move),
        );
        entity.seldom.mega_mission.clear_attack_move_target();
        queued
    }

    fn return_to_archive_guard(&mut self) -> bool {
        let Some(archive) = self
            .sim
            .substrate
            .entities
            .get(self.id)
            .and_then(|entity| entity.archive_target())
        else {
            return false;
        };
        self.sim.assign_aircraft_destination(
            self.id,
            Some(archive.into()),
            self.rules,
            &mut self.effects,
        );
        let Some((entity, mission)) = self.sim.substrate.entities.get_mut_with_mission(self.id)
        else {
            return false;
        };
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            mission,
            MissionId::from_known(MissionType::AreaGuard),
        )
    }
}
