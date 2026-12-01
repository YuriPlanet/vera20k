//! World effects of Aircraft Mission_Attack417FE0 that run in the aircraft's
//! dispatch, in live actor order: states 0/1/3's fire-location search,
//! approach steering and destination transactions, and state 10's exit
//! (`aircraft::attack_mission::exit_visit`). State 1 consumes Scenario RNG;
//! state 3 returns a one-tick delay. States 4..9 run through the receiver
//! (`combat::aircraft_release`), in the same dispatch.
use super::{CallFollowUp, FrameEffects, Simulation};
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::attack_mission;
use crate::sim::combat::TargetKind;
use crate::sim::combat::{combat_weapon, fire_coord};
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::terrain_object::TerrainObjectStore;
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
        entities
            .get(id)
            .expect("aircraft dispatch")
            .attack_target
            .target(),
        entities,
        terrain_objects,
    );
    (if present { 1 } else { 10 }, 1)
}

impl Simulation {
    ///418031..41809C, after enter_attack_state consumes pending ammo/clears
    /// readiness, up to its destination setter, which is left for the world
    /// caller ([`CallFollowUp::AircraftDestination`]): whether it was.
    /// [`Self::aircraft_reengage_state`] is the rest. A refused void
    /// destination setter can retain the OLD NavCom; neither
    /// FindFireLocation's result nor Fly MoveTo's adapter bool decides
    /// whether state3 is entered. Executable corpus: aircraft_reengagement.*.
    pub(crate) fn aircraft_reengage(&mut self, id: u64, rules: &RuleSet) -> bool {
        let entity = self.substrate.entities.get(id).expect("aircraft dispatch");
        let target = entity
            .attack_target
            .target()
            .filter(|&target| {
                crate::sim::combat::target_present(
                    Some(target),
                    &self.substrate.entities,
                    &self.terrain_objects,
                )
            })
            .map(NavTargetRef::from);
        let ammo = entity.ammo().map_or(-1, |a| a.current());
        if target.is_none() || ammo == 0 {
            return false;
        }
        let destination = aircraft_find_fire_location(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &mut self.scenario_rng,
            &self.fog,
            self.resolved_terrain.as_ref(),
            id,
            target,
            rules,
        );
        self.substrate
            .call_follow_ups
            .push(CallFollowUp::AircraftDestination {
                id,
                target: destination,
            });
        true
    }

    /// The rest of the re-engagement after its destination setter
    /// ([`Self::aircraft_reengage`] answers whether it ran): state 3 while a
    /// NavCom stands, else 10, and the visit's epilogue.
    pub(crate) fn aircraft_reengage_state(
        &mut self,
        id: u64,
        set: bool,
        rules: &RuleSet,
    ) -> (u8, i32) {
        let state = if set
            && self
                .substrate
                .entities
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
            crate::sim::mission::authority::rate_epilogue(
                rules,
                MissionType::Attack,
                &mut self.scenario_rng,
            ),
        )
    }

    ///4180A1..4182A2 after the shared entry prefix, up to the strafe
    /// re-target, which is left for the world caller
    /// ([`CallFollowUp::AircraftDestination`]): the visit's state, or the
    /// Target [`Self::aircraft_approach_face`] faces after it. Strafe
    /// classification wins over Fighter. Other aircraft approach their
    /// retained firing position, not a freshly substituted target cell.
    /// Corpus: aircraft_approach.*.
    pub(crate) fn aircraft_approach(
        &mut self,
        id: u64,
        rules: &RuleSet,
    ) -> ControlFlow<u8, TargetKind> {
        let entity = self
            .substrate
            .entities
            .get(id)
            .expect("aircraft approach owner");
        let Some(target) = entity.attack_target.target().filter(|&target| {
            crate::sim::combat::target_present(
                Some(target),
                &self.substrate.entities,
                &self.terrain_objects,
            )
        }) else {
            return ControlFlow::Break(10);
        };
        if entity.ammo().is_some_and(|a| a.current() == 0) {
            return ControlFlow::Break(10);
        }
        let object = self
            .interner
            .object_type(entity.type_ref(), rules)
            .expect("aircraft type");
        if combat_weapon::aircraft_strafes(rules, object, entity.veterancy.rank()) {
            let weapon = combat_weapon::primary_for_tier(object, entity.veterancy.rank())
                .and_then(|name| rules.weapon(name))
                .expect("strafe classifier's weapon");
            let distance = crate::sim::combat::object_distance_to(
                entity.stable_id(),
                &target,
                &self.substrate.entities,
                &self.terrain_objects,
                &self.projectiles,
                self.resolved_terrain.as_ref(),
            )
            .expect("live aircraft Target");
            if distance < weapon.range_leptons {
                return ControlFlow::Break(4);
            }
            self.substrate
                .call_follow_ups
                .push(CallFollowUp::AircraftDestination {
                    id,
                    target: Some(target.into()),
                });
        } else if object.fighter
            || !crate::sim::movement::motion_query::is_moving_now(
                entity,
                crate::sim::movement::SpeedRules::new(rules, &self.interner, &self.houses),
                self.session.binary_frame(),
            )
        {
            // The locomotor's Is_Moving_Now: Fly `0x004CCAC0` reads the speed
            // at +48, not the +34 request.
            return ControlFlow::Break(4);
        }
        ControlFlow::Continue(target)
    }

    /// The rest of the approach after its strafe re-target
    /// ([`Self::aircraft_approach`]): the barrel turns toward `target`, or
    /// toward the NavCom from the muzzle beyond 512 leptons, and within 16
    /// leptons of the NavCom the destination is cleared, which is left for
    /// the world caller ([`CallFollowUp::AircraftDestination`]).
    pub(crate) fn aircraft_approach_face(
        &mut self,
        id: u64,
        target: TargetKind,
        rules: &RuleSet,
    ) -> u8 {
        let entity = self
            .substrate
            .entities
            .get(id)
            .expect("aircraft approach owner");
        let Some(nav) = entity.navigation.nav_com() else {
            return 1;
        };
        let distance = crate::sim::combat::object_distance_to(
            entity.stable_id(),
            &TargetKind::from(nav),
            &self.substrate.entities,
            &self.terrain_objects,
            &self.projectiles,
            self.resolved_terrain.as_ref(),
        )
        .expect("live aircraft NavCom");
        let facing = if distance < 512 {
            crate::sim::movement::turret::facing_toward_target(
                entity,
                &target,
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
            )
            .expect("live approach Target")
        } else {
            let object = self.interner.object_type(entity.type_ref(), rules).unwrap();
            let snap = crate::sim::combat::build_attacker_snapshot(entity, target, None);
            let origin = fire_coord::fire_coordinate(
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                rules,
                &fire_coord::FireSource::from(&snap),
                object,
                0,
                entity.seldom.weapon_burst.index() as u8,
                crate::rules::flh::Flh::default(),
            )
            .coord;
            //4181F6..41828E: Nav+48 and GetFLH(weapon0, additive zero XYZ).
            // Reuse the muzzle owner, including its documented tilt residual.
            let destination = fire_location_center(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                nav,
            )
            .expect("live approach NavCom");
            crate::util::direction_tables::facing16_between(
                [origin.x, origin.y],
                [destination.x, destination.y],
            )
        };
        let entity = self.substrate.entities.get_mut(id).unwrap();
        entity.ensure_fly_secondary_facing();
        entity
            .barrel_facing
            .as_mut()
            .unwrap()
            .set(facing, self.session.binary_frame());
        if distance < 16 {
            self.substrate
                .call_follow_ups
                .push(CallFollowUp::AircraftDestination { id, target: None });
            4
        } else {
            3
        }
    }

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
                entity.attack_target.target(),
                &self.substrate.entities,
                &self.terrain_objects,
            ),
            leaves_map: entity.is_mission_only(),
            human: owner_is_human(&self.session, &self.houses, entity.owner()),
            airstrike: entity.airstrike_link().is_some(),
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
        let edge = Edge::own_edge(aircraft_house_waypoint_edge(
            &self.sim.substrate.entities,
            &self.sim.houses,
            self.id,
        ));
        if let Some((rx, ry)) = aircraft_edge_cell(
            self.sim.playfield_bounds(),
            &mut self.sim.scenario_rng,
            self.sim.resolved_terrain.as_ref(),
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
        let entity = self.sim.substrate.entities.get_mut(self.id).unwrap();
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            MissionId::from_known(MissionType::Retreat),
        );
    }

    fn enter_idle_mode(&mut self) {
        crate::sim::aircraft::enter_idle_mode_after_attack(
            self.sim,
            self.id,
            self.rules,
            &mut self.effects,
        );
    }
}
