//! Aircraft Mission_Attack's strike states 4..9 (`0x00417FE0`), run by the
//! receiver where VERA's FireAt lives, inside the aircraft's own AI visit:
//! the host [`aircraft::attack_mission`]'s [`strike_visit`] asks for
//! GetFireError, IsClose, the facings, the state-4 burst and the single shots
//! of states 5..9. Each shot is
//! [`aircraft::fire_at`], whose TechnoClass::FireAt is the receiver's
//! emission.
//!
//! [`aircraft::attack_mission`]: crate::sim::aircraft::attack_mission
//! [`aircraft::fire_at`]: crate::sim::aircraft::fire_at

use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::aircraft::attack_mission::{StrikeFacts, StrikeHost, strike_visit};
use crate::sim::aircraft::fire_at::{AircraftShot, FireAtHost};
use crate::sim::combat::combat_weapon::SelectedWeapon;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::movement::scatter_target_cell_from;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileVelocity;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::HumanPlayerClients;
use crate::sim::world::human_player_client_set;
use crate::sim::world::sight_height_grid;
use crate::sim::world::sight_reveal_config;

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
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &'r RuleSet,
    id: u64,
) -> Option<(i32, Option<SelectedWeapon<'r>>)> {
    let (slot, entity) = entities.get_in_hot_slot(id)?;
    let obj = interner.object_type(entity.type_ref(), rules)?;
    let target = entities.attack_target_at(slot).target();
    combat_weapon::select_weapon_against(
        rules,
        entity,
        obj,
        &combat_weapon::attacker_facts(entity, entities.mission_at(slot), obj),
        target.as_ref(),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        resolved_terrain,
        Some(alliances),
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
        obj,
        selected,
        target_coords,
        target_type_ref,
        is_garrison: false,
    });
    Some(LiveShot {
        burst,
        weapon_index,
        shot,
    })
}

/// One strike visit (states 4..9), inside the aircraft's own dispatch. Its
/// Mission+0xBC write is `AircraftClass::Mission_Attack`'s own
/// (`0x00417FE0`, stores at `0x0041801B..0x00418D17`).
pub(super) fn visit(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    id: u64,
    out: &mut CombatEmit,
    under_attack_events: &mut Vec<UnderAttackEvent>,
) {
    let Some((slot, entity)) = world.substrate.entities.get_in_hot_slot(id) else {
        return;
    };
    let Some(state) =
        crate::sim::aircraft::attack_state(entity, world.substrate.entities.mission_at(slot))
            .filter(|state| (4..=9).contains(state))
    else {
        return;
    };
    let Some(obj) = world.interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let binary_frame = world.session.binary_frame();
    let weapon0 = combat_weapon::primary_for_tier(obj, entity.veterancy.rank())
        .and_then(|name| rules.weapon(name));
    let facts = StrikeFacts {
        state,
        target: crate::sim::combat::target_present(
            world.substrate.entities.attack_target_at(slot).target(),
            &world.substrate.entities,
            &world.terrain_objects,
        ),
        ammo: entity.ammo().map_or(-1, |ammo| ammo.current()),
        strafe: combat_weapon::aircraft_strafes(rules, obj, entity.veterancy.rank()),
        fighter: obj.fighter,
        curley_shuffle: rules.curley_shuffle_for(obj),
        weapon0_rof: weapon0.map_or(0, |weapon| weapon.rof),
        weapon0_range: weapon0.map_or(0, |weapon| weapon.range_leptons),
        speed: crate::util::fixed_math::ra2_speed_to_leptons_per_frame(obj.speed),
        charge_follow_up: rules.charges_follow_up_aircraft_shot(),
    };
    let mut host = CombatStrike {
        fog_enabled: fog_enabled_in(&world.receiver_fixture),
        world: &mut *world,
        run,
        rules,
        binary_frame,
        out,
        under_attack_events,
        obj,
        id,
        firing_force_scatter: rules.firing_force_scatter_for(obj),
    };
    let visit = strike_visit(&facts, &mut host);
    let (entity, mission) = world.substrate.entities.get_mut_with_mission(id).unwrap();
    mission.set_handler_state(u32::from(visit.state));
    if let Some(latch) = visit.latch
        && entity.mission_leaf.as_aircraft().is_some()
    {
        entity.mission_leaf.set_aircraft_action_latch(latch);
    }
    mission.write_dispatch_epilogue(binary_frame as i32, visit.delay);
}

/// The receiver's side of a strike visit.
struct CombatStrike<'w, 'r, 'f> {
    world: &'w mut Simulation,
    run: &'w mut ReceiverRun<'f>,
    rules: &'r RuleSet,
    /// GetFireError reads the live fog when the scenario has it.
    fog_enabled: bool,
    binary_frame: u32,
    out: &'w mut CombatEmit,
    under_attack_events: &'w mut Vec<UnderAttackEvent>,
    obj: &'r ObjectType,
    id: u64,
    /// Phobos `FiringForceScatter`: false skips the target-cell Scatter after
    /// every strike shot (hook sites `0x0041847E`, `0x004186DD`,
    /// `0x0041882C`, `0x0041893B`, `0x00418A4A`, `0x00418B46`).
    firing_force_scatter: bool,
}

impl CombatStrike<'_, '_, '_> {
    fn id(&self) -> u64 {
        self.id
    }

    /// Target (`+0x2B4`), read live as `AircraftClass::Mission_Attack`
    /// (`0x00417FE0`)'s strike states read it.
    fn target(&self) -> Option<TargetKind> {
        self.world.substrate.entities.attack_target_of(self.id())
    }

    /// `vt+0x2E4` SelectWeapon(Target) with the live target, and the question
    /// `ask` puts to GetFireError's owner with that slot.
    fn with_subject<T>(
        &self,
        ask: impl FnOnce(&fire_error_world::FireSubject<'_>) -> T,
    ) -> Option<T> {
        let world = &*self.world;
        let (slot, firer) = world.substrate.entities.get_in_hot_slot(self.id())?;
        let target = self.target()?;
        let cells = world
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let weapon_index = combat_weapon::select_weapon_index_against_in_query(
            self.rules,
            firer,
            self.obj,
            &combat_weapon::attacker_facts(
                firer,
                world.substrate.entities.mission_at(slot),
                self.obj,
            ),
            Some(&target),
            &world.substrate.entities,
            &world.terrain_objects,
            world.map.overlay_grid.as_ref(),
            world.session.binary_frame(),
            &world.interner,
            cells.as_ref(),
            Some(&world.house_alliances),
        )?;
        Some(ask(&fire_error_world::FireSubject {
            occupancy: &world.substrate.occupancy,
            entities: &world.substrate.entities,
            spawn_managers: &world.substrate.spawn_managers,
            capture_managers: &world.substrate.capture_managers,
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
            rules: self.rules,
            fog: self
                .fog_enabled
                .then(|| world.fog.fire_view(&world.house_alliances)),
            firer,
            obj: self.obj,
            target: Some(target),
            weapon_index,
        }))
    }

    /// `vt+0x3CC FireAt(Target, SelectWeapon(Target))` once:
    /// `AircraftClass::Fire_At @ 0x00415EE0`. The selection is read once here
    /// and its weapon index handed to both `Fire_At`'s `0x415EEE` passenger
    /// check and its emission.
    fn shoot(&mut self) {
        let live = live_shot(
            &self.world.substrate.entities,
            &self.world.interner,
            &self.world.terrain_objects,
            &self.world.house_alliances,
            self.world.map.resolved_terrain.as_ref(),
            self.world.map.overlay_grid.as_ref(),
            self.world.session.binary_frame(),
            self.rules,
            self.id(),
        );
        let target = self.target();
        let weapon_index = live.as_ref().map(|live| live.weapon_index);
        crate::sim::aircraft::fire_at::fire_at(
            &mut AircraftFireAt {
                strike: self,
                target,
                live,
                bullet: None,
            },
            weapon_index,
        );
    }
}

/// The receiver's side of one `AircraftClass::Fire_At`.
struct AircraftFireAt<'s, 'w, 'r, 'f> {
    strike: &'s mut CombatStrike<'w, 'r, 'f>,
    /// Fire_At's target, Mission_Attack's Target as the shot read it.
    target: Option<TargetKind>,
    /// The shot's one `SelectWeapon(Target)` answer.
    live: Option<LiveShot<'r>>,
    /// The bullet TechnoClass::FireAt answered.
    bullet: Option<u64>,
}

impl AircraftFireAt<'_, '_, '_, '_> {
    fn entity(&self) -> Option<&GameEntity> {
        self.strike.world.substrate.entities.get(self.strike.id())
    }
}

impl FireAtHost for AircraftFireAt<'_, '_, '_, '_> {
    /// The first passenger (`+0x118`) `AircraftClass::Fire_At` (`0x00415EE0`)
    /// reads at `0x00415EEE`.
    fn carries_passenger(&mut self) -> bool {
        self.entity()
            .and_then(|entity| entity.passenger_role().cargo())
            .is_some_and(|cargo| !cargo.is_empty())
    }

    /// Phobos hook `0x415EEE` (`Ext/Aircraft/Hooks.cpp:455-473`): read
    /// `GetWeapon(weaponIdx)->WeaponType` for `weapon_index`, the Fire_At
    /// weapon index (`SelectWeapon(Target)`) this shot's emission also uses. A
    /// missing selection or an unresolvable weapon keeps the stock drop; a
    /// weapon's `KickOutPassengers=` falls back to `[General]
    /// AircraftWeapon.KickOutPassengers`.
    fn kicks_out_passengers(&mut self, weapon_index: Option<i32>) -> bool {
        let strike = &*self.strike;
        let rules = strike.rules;
        let Some(index) = weapon_index else {
            return true;
        };
        let Some(entity) = self.entity() else {
            return true;
        };
        let Some(weapon) =
            combat_weapon::weapon_for_index(strike.obj, entity.veterancy.rank(), index)
                .and_then(|record| record.weapon(rules))
        else {
            return true;
        };
        weapon.kick_out_passengers(
            rules.phobos(),
            rules.general.aircraft_weapon_kick_out_passengers,
        )
    }

    fn drop_payload(&mut self) {
        let strike = &mut *self.strike;
        crate::sim::aircraft::drop_payload::drop_payload(
            strike.world,
            strike.id,
            strike.rules,
            strike.run.effects(),
        );
    }

    /// The shared emission, its inline damage committed after the shot.
    fn techno_fire_at(&mut self) -> Option<AircraftShot> {
        let strike = &mut *self.strike;
        let boundary = FireCommitBoundary::capture(strike.out);
        let mut fired = None;
        if let Some(LiveShot {
            shot: Some(shot), ..
        }) = self.live.take()
        {
            let rot = bullet_type(shot.selected.weapon, strike.rules).rot;
            fired = emit_admitted_fire(
                strike.world,
                strike.rules,
                shot,
                strike.binary_frame,
                strike.out,
                Some(strike.rules.overlay_registry()),
                strike.run.effects(),
            )
            .map(|bullet| (bullet, rot));
        }
        boundary.commit(
            strike.world,
            strike.run,
            strike.rules,
            Some(strike.rules.overlay_registry()),
            strike.out,
            strike.under_attack_events,
        );
        let (bullet, rot) = fired?;
        self.bullet = Some(bullet);
        let velocity = strike
            .world
            .projectiles
            .get(bullet)
            .map_or(ProjectileVelocity::new(0, 0, 0), |bullet| bullet.velocity());
        Some(AircraftShot::new(rot, velocity))
    }

    /// Fly's Apparent_Speed (`0x004CFE20`). RESIDUAL: another Locomotor
    /// answers its own speed natively and 0 here; no aircraft that fires
    /// flies one (the Rocket missiles carry no weapon).
    fn apparent_speed(&mut self) -> i32 {
        let fraction = self
            .entity()
            .and_then(|entity| entity.locomotor.as_ref())
            .and_then(|locomotor| locomotor.fly_runtime())
            .map_or(
                crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO,
                |fly| fly.current_speed(),
            );
        crate::sim::movement::air_movement::current_fly_speed(
            crate::util::fixed_math::ra2_speed_to_leptons_per_frame(self.strike.obj.speed),
            fraction,
        )
    }

    /// An aircraft's SecondaryFacing is its `barrel_facing`, which every
    /// aircraft gets at construction (`world_spawn::construction`); a
    /// fixture without one stands in with its body.
    fn facing(&mut self) -> u16 {
        let frame = self.strike.binary_frame;
        let id = self.strike.id();
        self.strike
            .world
            .substrate
            .entities
            .get_in_hot_slot(id)
            .map_or(0, |(slot, entity)| {
                entity.barrel_facing.map_or_else(
                    || {
                        self.strike
                            .world
                            .substrate
                            .entities
                            .body_facing_current_at(slot, frame)
                    },
                    |barrel| barrel.current(frame),
                )
            })
    }

    fn coords(&mut self) -> ProjectileCoord {
        object_get_coords(
            &self.strike.world.substrate.entities,
            &self.strike.world.substrate.voxel_anims,
            &self.strike.world.terrain_objects,
            self.strike.world.map.resolved_terrain.as_ref(),
            self.strike.id(),
        )
        .unwrap_or(ProjectileCoord::new(0, 0, 0))
    }

    fn target_coords(&mut self) -> ProjectileCoord {
        let world = &*self.strike.world;
        let cells = world
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        self.target
            .and_then(|target| {
                crate::sim::movement::ground_pose::target_get_coords(
                    target,
                    &world.substrate.entities,
                    &world.substrate.voxel_anims,
                    &world.terrain_objects,
                    cells.as_ref(),
                )
            })
            .map_or(ProjectileCoord::new(0, 0, 0), |coord| {
                ProjectileCoord::new(coord.x, coord.y, coord.z)
            })
    }

    /// GetWeapon(0) at the aircraft's rank, whatever slot fired. A type
    /// without one faults natively (`0x004162ED` reads its NULL type); VERA
    /// scales to 0.
    fn weapon0_speed(&mut self) -> i32 {
        let strike = &*self.strike;
        self.entity()
            .and_then(|entity| combat_weapon::primary_for_tier(strike.obj, entity.veterancy.rank()))
            .and_then(|name| strike.rules.weapon(name))
            .map_or(0, |weapon| weapon.speed)
    }

    fn set_velocity(&mut self, velocity: ProjectileVelocity) {
        if let Some(bullet) = self.bullet {
            self.strike.world.projectiles.redirect(bullet, velocity);
        }
    }

    /// [`Simulation::human_player_client_set`] of the owner: each human
    /// house's map takes what its own client would, and in a campaign a
    /// `PlayerControl=` house's shot asks the player's map too.
    fn player_clients(&mut self) -> HumanPlayerClients {
        self.entity().map_or(HumanPlayerClients::None, |entity| {
            human_player_client_set(
                &self.strike.world.session,
                &self.strike.world.houses,
                &self.strike.world.reveal_viewers,
                entity.owner(),
            )
        })
    }

    fn seat_map_walk(
        &mut self,
        client: InternedId,
    ) -> Option<crate::map::resolved_terrain::DetachedRun> {
        let world = &*self.strike.world;
        crate::sim::world::seat_map_walk(
            &world.session,
            &world.houses,
            world.map.resolved_terrain.as_ref(),
            client,
        )
    }

    fn location(&mut self) -> ProjectileCoord {
        let world = &*self.strike.world;
        world
            .substrate
            .entities
            .get_with_status(self.strike.id)
            .map_or(ProjectileCoord::new(0, 0, 0), |(entity, status)| {
                let location = crate::sim::movement::ground_pose::object_location(
                    entity,
                    status.on_bridge(),
                    world.map.resolved_terrain.as_ref(),
                );
                ProjectileCoord::new(location.x, location.y, location.z)
            })
    }

    /// On `client`'s map. A world without a map (a fixture) has nothing to
    /// ask.
    fn is_shrouded(&mut self, client: InternedId, point: ProjectileCoord) -> bool {
        let world = &*self.strike.world;
        let Some(terrain) = world.map.resolved_terrain.as_ref() else {
            return false;
        };
        crate::sim::vision::point_is_shrouded(
            &world.fog,
            &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
            client,
            crate::sim::components::DriveCoord {
                x: point.x,
                y: point.y,
                z: point.z,
            },
        )
    }

    /// On `client`'s map, when RevealArea's house gate
    /// (`0x00567AB0..0x00567B12`, [`crate::sim::vision::reveal_admits`])
    /// admits the owner there: the owner's own map, or an ally's under
    /// `AllyReveal=`.
    /// RESIDUAL: a negative `AttackingAircraftSightRange=` indexes before
    /// RevealArea's count table natively; VERA reveals nothing. Retail is 2.
    fn reveal_area(&mut self, client: InternedId, final_pass: bool) {
        let strike = &mut *self.strike;
        let world = &mut *strike.world;
        let Some((entity, status)) = world.substrate.entities.get_with_status(strike.id) else {
            return;
        };
        let owner = entity.owner();
        let location = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            world.map.resolved_terrain.as_ref(),
        );
        let radius = strike
            .rules
            .general
            .attacking_aircraft_sight_range
            .clamp(0, i32::from(u16::MAX)) as u16;
        let config = sight_reveal_config(
            world.playfield_bounds(),
            world.playfield_size_height(),
            &world.houses,
            strike.rules,
        );
        if !crate::sim::vision::reveal_admits(
            &world.house_alliances,
            owner,
            client,
            &config,
            &world.interner,
        ) {
            return;
        }
        let heights = sight_height_grid(
            &world.fog,
            &world.map.path_grid,
            world.map.resolved_terrain.as_ref(),
            &config,
        );
        let _ = world.reveal_area(
            &[client],
            (
                location.x.div_euclid(256) as u16,
                location.y.div_euclid(256) as u16,
            ),
            location.z,
            radius,
            Some(&heights),
            final_pass,
            &config,
            crate::sim::world::UninitContext::new(strike.rules).with_effects(strike.run.effects()),
            crate::sim::vision::MapRevealProjection::Transient,
            world.session.current_house(),
        );
    }

    /// The kamikaze tracker's membership stands for `+0x6CA`.
    fn destroy_after_firing(&mut self) -> bool {
        self.strike.world.kamikaze.contains(self.strike.id())
    }

    fn uninit(&mut self) {
        let strike = &mut *self.strike;
        strike.world.uninit_with_context(
            strike.id,
            crate::sim::world::UninitContext::new(strike.rules).with_effects(strike.run.effects()),
        );
    }
}

impl StrikeHost for CombatStrike<'_, '_, '_> {
    fn fire_error(&mut self) -> fire_error::FireError {
        self.with_subject(|subject| subject.fire_error(true))
            .unwrap_or(fire_error::FireError::Illegal)
    }

    fn is_close(&mut self) -> bool {
        self.with_subject(|subject| subject.in_range())
            .unwrap_or(false)
    }

    /// State4 setters4182D3..41830C and state 5's `0x004185AC..0x004185DF`;
    /// Set does not snap.
    fn face_target(&mut self) {
        let id = self.id();
        let Some(target) = self.target() else {
            return;
        };
        let world = &mut *self.world;
        let Some(desired) = world.substrate.entities.get(id).and_then(|entity| {
            crate::sim::movement::turret::facing_toward_target(
                entity,
                &target,
                &world.substrate.entities,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
            )
        }) else {
            return;
        };
        let frame = self.binary_frame;
        if let Some((entity, body_facing)) = world.substrate.entities.get_mut_with_body_facing(id) {
            entity.ensure_fly_secondary_facing(*body_facing);
            body_facing.set(desired, frame);
            if let Some(secondary) = entity.barrel_facing.as_mut() {
                secondary.set(desired, frame);
            }
        }
    }

    /// `0x00418403..0x004184BD`: pending ammo first (`0x0041840E`, before the
    /// first SelectWeapon and the signed Burst test), then the burst, each
    /// shot re-reading SelectWeapon's Burst; then the Scatter.
    fn release(&mut self) {
        let id = self.id();
        if let Some(ammo) = self
            .world
            .substrate
            .entities
            .get_mut(id)
            .and_then(|e| e.ammo_mut())
        {
            ammo.begin_release();
        }
        let mut count = 0i32;
        while let Some(live) = live_shot(
            &self.world.substrate.entities,
            &self.world.interner,
            &self.world.terrain_objects,
            &self.world.house_alliances,
            self.world.map.resolved_terrain.as_ref(),
            self.world.map.overlay_grid.as_ref(),
            self.world.session.binary_frame(),
            self.rules,
            id,
        ) {
            if count >= live.burst {
                break;
            }
            self.shoot();
            count = count.wrapping_add(1);
        }
        self.scatter();
    }

    /// An object without ammo has no round to charge, so it answers as if
    /// one were pending.
    fn mark_release(&mut self) -> bool {
        let id = self.id();
        self.world
            .substrate
            .entities
            .get_mut(id)
            .and_then(|e| e.ammo_mut())
            .is_none_or(|ammo| ammo.mark_release())
    }

    fn fire_at(&mut self) {
        self.shoot();
    }

    /// `0x00418478..0x004184BD` and the later shots' copies:
    /// [`Simulation::scatter_target_cell_from`] away from the aircraft. The
    /// Phobos hooks at those calls return to the instruction after the call
    /// when `FiringForceScatter` is false, so no Scatter runs. Native reads the
    /// Target unchecked (`0x004184A5`); VERA skips a missing one.
    fn scatter(&mut self) {
        if !self.firing_force_scatter {
            return;
        }
        let id = self.id();
        let Some(target) = self.target() else {
            return;
        };
        scatter_target_cell_from(
            &self.world.substrate.occupancy,
            &self.world.substrate.entities,
            &mut self.world.substrate.call_follow_ups,
            &self.world.substrate.voxel_anims,
            &self.world.interner,
            &self.world.terrain_objects,
            &self.world.houses,
            &self.world.map.resolved_terrain,
            id,
            target,
            self.rules,
        );
        self.world
            .apply_call_follow_ups(self.rules, self.run.effects());
    }

    fn assign_target_destination(&mut self) {
        let id = self.id();
        if let Some(target) = self.target() {
            let destination = target.into();
            self.world.assign_aircraft_destination(
                id,
                Some(destination),
                self.rules,
                self.run.effects(),
            );
        }
    }

    fn uncloak(&mut self) {
        let sound = sound_enabled_in(&self.world.receiver_fixture);
        let id = self.id();
        uncloak_to_fire(
            &self.world.session,
            &mut self.world.substrate,
            &mut self.world.sound_events,
            self.rules,
            self.obj,
            id,
            sound,
        );
    }

    fn epilogue(&mut self) -> i32 {
        crate::sim::mission::authority::rate_epilogue(
            self.rules,
            crate::sim::mission::MissionType::Attack,
            &mut self.world.scenario_rng,
        )
    }

    fn ammo(&mut self) -> i32 {
        self.world
            .substrate
            .entities
            .get(self.id)
            .and_then(|entity| entity.ammo())
            .map_or(-1, |ammo| ammo.current())
    }
}
