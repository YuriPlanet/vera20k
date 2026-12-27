//! Production host for `RocketLocomotionClass` (`movement::rocket_movement`):
//! Move_To from the Foot destination setter, Process from the object turn,
//! and Detonate's shared effects at their native call sites.
//!
//! The rocket's private fields stay in its locomotor; Process runs on a copy
//! that is written back afterwards, so owner callbacks that reach the
//! locomotor (Mark, UnInit) see the frame's starting fields. Location, Mark,
//! display, AircraftTracker, facing, anims, sound, light and area damage use
//! their existing owners.

use super::Simulation;
use super::lifecycle::UninitContext;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntitySlot;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::movement::rocket_movement::{self, RocketHost, RocketRuntime};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::lifecycle::logic_objects::destroy_unfired_projectile;
use crate::sim::world::sim_map_services::map_cell_in_bounds;
use crate::sim::world::sim_object_admission::construct_projectile;
use crate::util::retail_trig::TrigTable;

struct RocketProcessHost<'a> {
    sim: &'a mut Simulation,
    rules: &'a RuleSet,
    trig: &'a TrigTable,
    id: u64,
    frame: u32,
    bridge_state_changed: bool,
    frame_effects: FrameEffects<'a>,
}

fn rocket_spawn_owner_is_elite(
    entities: &crate::sim::entity_store::EntityStore,
    entity: &GameEntity,
) -> bool {
    entity
        .seldom
        .spawn_owner_id
        .owner()
        .and_then(|spawner| entities.get(spawner))
        .is_some_and(crate::sim::combat::gattling::is_elite)
}

fn rocket_type_speed(interner: &StringInterner, rules: &RuleSet, owner: &GameEntity) -> i32 {
    let speed = interner
        .object_type(owner.type_ref(), rules)
        .map_or(0, |object| {
            crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed)
        });
    // VERA: a Wasm module `SpeedMultiplier` scales the type speed
    // (`ext_modules::modifiers`); none leaves the native value.
    owner.module_scaled_speed(speed)
}

fn rocket_structural_bridge_floor_and_deck(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    location: [i32; 3],
) -> Option<(i32, i32)> {
    let terrain = terrain?;
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup_world(location[0], location[1]);
    if cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL == 0 {
        return None;
    }
    let (_, _, z) = crate::sim::cell_kernel::native_cell_own_coords(cell, &cells)?;
    let ground = z as i32;
    let deck = crate::sim::movement::ground_pose::deck_surface_z(&cells, cell, ground);
    Some((ground, deck))
}

/// A world side effect a pure Rocket plan records for ordered commit instead
/// of touching the world while workers plan.
#[derive(Debug, Clone)]
pub(crate) enum RocketEffect {
    Anim {
        name: String,
        coord: [i32; 3],
        delay: i32,
        z_adjust: i32,
    },
    AuxSound {
        sound: crate::rules::ruleset::SoundName,
    },
    Mark {
        put: bool,
    },
    SubmitDisplay,
    TrackerRemove,
    Explosion {
        damage: i32,
        warhead: String,
        coord: [i32; 3],
    },
    CombatLight {
        damage: i32,
        warhead: String,
        coord: [i32; 3],
    },
    AreaDamage {
        coord: [i32; 3],
        damage: i32,
        warhead: String,
    },
    WeaponDetonation {
        weapon: String,
        coord: [i32; 3],
    },
    Uninit,
}

/// The ordered host writes a pure Rocket Process plan may publish: the
/// runtime, one `FootClass::SetLocation`, one body facing, one AircraftTracker
/// cell update (within-bucket retention, or a bucket append committed with the
/// shared order counter), and the effect list. Animations, aux sounds, foot
/// marks, display resubmissions, tracker removal, detonation explosion/light/
/// area damage/weapon detonation and UnInit are recorded in `effects` and
/// replayed in slot order around the planned `SetLocation` by the deferred
/// turn. A detonation plan is accepted only when no earlier mover was deferred
/// and no call follow-up is pending.
#[derive(Debug, Clone)]
pub(crate) struct RocketStepPlan {
    pub(crate) runtime: RocketRuntime,
    pub(crate) location: Option<DriveCoord>,
    pub(crate) facing: Option<u16>,
    pub(crate) tracker_cell: Option<(i16, i16)>,
    /// Set when the tracker cell crosses its 20x20 bucket, which appends with
    /// the shared `next_air_tracker_order` counter at commit.
    pub(crate) tracker_bucket: Option<u16>,
    pub(crate) effects: Vec<RocketEffect>,
    /// Number of `effects` emitted before `location` was planned, so replay
    /// can put `SetLocation` in the same place in the frame's ordered writes.
    pub(crate) effects_before_location: usize,
    /// The location write is a marked or follower-carrying owner's
    /// `FootClass::SetLocation`, so it needs the deferred replay.
    pub(crate) location_tail: bool,
}

impl RocketStepPlan {
    pub(crate) fn has_ordered_effects(&self) -> bool {
        !self.effects.is_empty() || self.location_tail
    }
}

struct RocketPlanHost<'a> {
    entry: crate::sim::world::EntryReadContext<'a>,
    playfield_size_height: Option<i32>,
    id: u64,
    frame: u32,
    location: [i32; 3],
    facing: u16,
    failed: std::cell::Cell<bool>,
    planned_location: Option<DriveCoord>,
    planned_facing: Option<u16>,
    planned_tracker_cell: Option<(i16, i16)>,
    planned_tracker_bucket: Option<u16>,
    effects: Vec<RocketEffect>,
    effects_before_location: usize,
    marked: bool,
    location_tail: bool,
}

impl RocketPlanHost<'_> {
    fn entity(&self) -> Option<&GameEntity> {
        self.entry.entities.get(self.id)
    }

    fn on_bridge(&self) -> bool {
        self.entry
            .entities
            .get_with_status(self.id)
            .is_some_and(|(_, status)| status.on_bridge())
    }
}

impl RocketHost for RocketPlanHost<'_> {
    fn binary_frame(&self) -> u32 {
        self.frame
    }

    fn trig(&self) -> &TrigTable {
        TrigTable::embedded()
    }

    fn vera_only_map(&self) -> bool {
        self.entry.session.map_exceeds_original_size()
    }

    fn fix_dreadnought_overshoot(&self) -> bool {
        self.entry.rules.general.fix_original_bugs
            && self.entity().is_some_and(|entity| {
                self.entry
                    .interner
                    .resolve(entity.type_ref())
                    .eq_ignore_ascii_case(&self.entry.rules.missile_spawn.dmisl.type_name)
            })
    }

    fn spawn_owner_is_elite(&self) -> bool {
        self.entity()
            .is_some_and(|entity| rocket_spawn_owner_is_elite(self.entry.entities, entity))
    }

    fn location(&self) -> [i32; 3] {
        self.location
    }

    fn set_location(&mut self, coord: [i32; 3]) {
        if self.failed.get() {
            return;
        }
        if self.planned_location.is_some() {
            self.failed.set(true);
            return;
        }
        let Some(entity) = self.entity() else {
            self.failed.set(true);
            return;
        };
        let has_passengers = entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty());
        let follows =
            self.entry.rules.parasite_follows_set_location() && entity.parasite().eater().is_some();
        self.location_tail = self.marked || has_passengers || follows;
        self.effects_before_location = self.effects.len();
        self.planned_location = Some(DriveCoord {
            x: coord[0],
            y: coord[1],
            z: coord[2],
        });
        self.location = coord;
    }

    fn height(&self) -> i32 {
        self.entity().map_or(0, |owner| {
            crate::sim::movement::air_movement::current_fly_height(
                owner,
                self.on_bridge(),
                self.entry.terrain,
            )
        })
    }

    fn type_speed(&self) -> i32 {
        self.entity().map_or(0, |owner| {
            rocket_type_speed(self.entry.interner, self.entry.rules, owner)
        })
    }

    fn in_bounds(&self, cell: (i16, i16)) -> bool {
        map_cell_in_bounds(
            self.entry.playfield_bounds,
            self.playfield_size_height,
            cell,
        )
    }

    fn mark(&mut self, put: bool) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::Mark { put });
        let in_limbo = self
            .entry
            .entities
            .status(self.id)
            .is_some_and(|status| status.in_limbo());
        if !in_limbo {
            self.marked = put;
        }
    }

    fn submit_display(&mut self) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::SubmitDisplay);
    }

    fn tracker_cell(&self) -> (i16, i16) {
        if let Some(cell) = self.planned_tracker_cell {
            return cell;
        }
        self.entity()
            .map_or((0, 0), |entity| entity.air_tracker_cell())
    }

    fn tracker_add(&mut self) {
        if self.failed.get() {
            return;
        }
        let Some(entity) = self.entity() else {
            self.failed.set(true);
            return;
        };
        // AircraftTracker::Add4134A0 returns without touching the tracker when
        // the owner already has a bucket.
        if self
            .planned_tracker_bucket
            .or_else(|| entity.air_spatial_bucket())
            .is_some()
        {
            return;
        }
        if self.planned_tracker_cell.is_some() {
            self.failed.set(true);
            return;
        }
        let cell = (
            crate::util::lepton::lepton_to_cell_packed(self.location[0]),
            crate::util::lepton::lepton_to_cell_packed(self.location[1]),
        );
        let bucket = crate::sim::occupancy::air_spatial_bucket_index(
            cell.0 as u16,
            cell.1 as u16,
            self.entry.session.map_width(),
            self.entry.session.map_height(),
        );
        self.planned_tracker_cell = Some(cell);
        self.planned_tracker_bucket = Some(bucket);
    }

    fn tracker_update(&mut self, cell: (i16, i16)) {
        if self.failed.get() || self.planned_tracker_cell.is_some() {
            self.failed.set(true);
            return;
        }
        let Some(entity) = self.entity() else {
            self.failed.set(true);
            return;
        };
        let bucket = crate::sim::occupancy::air_spatial_bucket_index(
            cell.0 as u16,
            cell.1 as u16,
            self.entry.session.map_width(),
            self.entry.session.map_height(),
        );
        // AircraftTracker::Update4138C0 (0x004138C0) rewrites the retained
        // cell, and when the 20x20 bucket changes appends at the tail using the
        // shared order counter. The commit consumes that counter only when no
        // earlier mover was deferred.
        if entity.air_spatial_bucket() != Some(bucket) {
            self.planned_tracker_bucket = Some(bucket);
        }
        self.planned_tracker_cell = Some(cell);
    }

    fn tracker_remove(&mut self) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::TrackerRemove);
    }

    fn is_alive(&self) -> bool {
        self.entry.entities.is_object_alive(self.id)
    }

    fn health(&self) -> i32 {
        self.entry
            .entities
            .health(self.id)
            .map_or(0, |health| health.current())
    }

    fn facing(&self) -> u16 {
        self.facing
    }

    fn set_facing(&mut self, facing: u16) {
        if self.failed.get() {
            return;
        }
        self.facing = facing;
        self.planned_facing = Some(facing);
    }

    fn anim(&mut self, name: &str, coord: [i32; 3], delay: i32, z_adjust: i32) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::Anim {
            name: name.to_owned(),
            coord,
            delay,
            z_adjust,
        });
    }

    fn aux_sound(&mut self, _coord: [i32; 3]) {
        if self.failed.get() {
            return;
        }
        let sound = self.entity().and_then(|entity| {
            self.entry
                .interner
                .object_type(entity.type_ref(), self.entry.rules)
                .and_then(|object| object.aux_sound1.as_deref())
                .map(|sound| self.entry.rules.sound_name(sound))
        });
        if let Some(sound) = sound {
            self.effects.push(RocketEffect::AuxSound { sound });
        }
    }

    fn structural_bridge_floor_and_deck(&self) -> Option<(i32, i32)> {
        rocket_structural_bridge_floor_and_deck(self.entry.terrain, self.location)
    }

    fn explosion(&mut self, damage: i32, warhead: &str, coord: [i32; 3]) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::Explosion {
            damage,
            warhead: warhead.to_owned(),
            coord,
        });
    }

    fn combat_light(&mut self, damage: i32, warhead: &str, coord: [i32; 3]) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::CombatLight {
            damage,
            warhead: warhead.to_owned(),
            coord,
        });
    }

    fn area_damage(&mut self, coord: [i32; 3], damage: i32, warhead: &str) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::AreaDamage {
            coord,
            damage,
            warhead: warhead.to_owned(),
        });
    }

    fn weapon_detonation(&mut self, weapon: &str, coord: [i32; 3]) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::WeaponDetonation {
            weapon: weapon.to_owned(),
            coord,
        });
    }

    fn uninit(&mut self) {
        if self.failed.get() {
            return;
        }
        self.effects.push(RocketEffect::Uninit);
    }
}

/// Plan one Rocket Process frame without touching the world. Returns `None`
/// when the frame wants any side effect the pure commit cannot publish.
pub(crate) fn plan_rocket_step(
    view: &crate::sim::movement::parallel_pass::ParallelMoveView<'_>,
    id: u64,
    runtime: &RocketRuntime,
) -> Option<RocketStepPlan> {
    let (entity, status) = view.entry.entities.get_with_status(id)?;
    let frame = view.entry.session.binary_frame();
    let owner_location = position_world_coord(&entity.position);
    let location = [owner_location.x, owner_location.y, owner_location.z];
    let facing = view
        .entry
        .entities
        .body_facing_current(id, frame)
        .unwrap_or(0);
    let type_name = view.entry.interner.resolve(entity.type_ref());
    let (block, cmisl) = view.entry.rules.rocket_block(type_name);
    let ext = view.entry.rules.rocket_type_ext(type_name);
    let mut host = RocketPlanHost {
        entry: view.entry,
        playfield_size_height: view.playfield_size_height,
        id,
        frame,
        location,
        facing,
        failed: std::cell::Cell::new(false),
        planned_location: None,
        planned_facing: None,
        planned_tracker_cell: None,
        planned_tracker_bucket: None,
        effects: Vec::new(),
        effects_before_location: 0,
        marked: status.cell_marked(),
        location_tail: false,
    };
    let mut next = runtime.clone();
    rocket_movement::process(&mut next, block, cmisl, &ext, &mut host);
    if host.failed.get() {
        return None;
    }
    Some(RocketStepPlan {
        runtime: next,
        location: host.planned_location,
        facing: host.planned_facing,
        tracker_cell: host.planned_tracker_cell,
        tracker_bucket: host.planned_tracker_bucket,
        effects: host.effects,
        effects_before_location: host.effects_before_location,
        location_tail: host.location_tail,
    })
}

/// Publish a Rocket step whose host effects were recorded during planning.
/// Pose, tracker cell and the effects before `SetLocation` commit first; the
/// planned location and tracker bucket then publish; the remaining effects
/// (including detonation and UnInit) replay in native order, and the working
/// runtime copy is written back only when the owner survives as a Rocket.
/// Returns `None` before touching pose, tracker or effects when the planned
/// owner is pending deletion or no longer a Rocket; otherwise returns whether
/// the rocket ended this frame.
pub(crate) fn apply_planned_rocket_step(
    sim: &mut Simulation,
    id: u64,
    slot: EntitySlot,
    plan: &RocketStepPlan,
    rules: &RuleSet,
    bridge_state_changed: &mut bool,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<bool> {
    let frame = sim.session.binary_frame();
    if sim.object_is_pending_delete(id) {
        return None;
    }
    let mut applied = false;
    let Some(()) = sim
        .substrate
        .entities
        .edit_movement(slot, id, true, |entity, mut hot| {
            applied = entity
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| locomotor.rocket_runtime().is_some());
            if !applied {
                return;
            }
            if let Some(facing) = plan.facing {
                hot.body_facing_mut().set(facing, frame);
            }
            if let Some(cell) = plan.tracker_cell {
                entity.retain_air_tracker_cell(cell);
            }
        })
    else {
        return None;
    };
    if !applied {
        return None;
    }
    let split = plan.effects_before_location.min(plan.effects.len());
    for effect in &plan.effects[..split] {
        *bridge_state_changed |= apply_rocket_effect(sim, id, rules, effect, frame_effects);
    }
    if let Some(location) = plan.location {
        if plan.location_tail {
            if sim.substrate.entities.get(id).is_none() {
                return None;
            }
            sim.foot_set_location_marked(id, location, rules, Some(rules.overlay_registry()));
        } else {
            let Some(()) = sim
                .substrate
                .entities
                .edit_movement(slot, id, true, |entity, _hot| {
                    entity.position.put_location(location);
                })
            else {
                return None;
            };
        }
    }
    if let Some(bucket) = plan.tracker_bucket {
        let order = sim.substrate.next_air_tracker_order.next();
        sim.substrate
            .entities
            .set_air_membership(id, Some(bucket), order);
    }
    for effect in &plan.effects[split..] {
        *bridge_state_changed |= apply_rocket_effect(sim, id, rules, effect, frame_effects);
    }
    // Match process_rocket's write-back: it happens after every host callback,
    // and skips a rocket UnInit removed or one whose locomotor was replaced.
    if let Some(installed) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.rocket_runtime_mut())
    {
        *installed = plan.runtime.clone();
    }
    Some(!sim.substrate.entities.is_object_alive(id))
}

fn apply_rocket_effect(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effect: &RocketEffect,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    match effect {
        RocketEffect::Anim {
            name,
            coord,
            delay,
            z_adjust,
        } => {
            let [x, y, z] = *coord;
            spawn_named_anim(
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
                name,
                AnimWorldCoord { x, y, z },
                *delay as u16,
                rocket_movement::PUFF_DRAW_FLAGS,
                *z_adjust,
            );
            false
        }
        RocketEffect::AuxSound { sound } => {
            let Some(position) = sim.substrate.entities.get(id).map(|owner| owner.position) else {
                return false;
            };
            let event = super::SimSoundEvent::voc_at(sound.clone(), &position);
            sim.sound_events.emit(event);
            false
        }
        RocketEffect::Mark { put } => {
            if *put {
                sim.foot_mark_put(id, rules, Some(rules.overlay_registry()));
            } else {
                sim.foot_mark_remove(id, rules, Some(rules.overlay_registry()));
            }
            false
        }
        RocketEffect::SubmitDisplay => {
            Simulation::submit_entity_display(
                &sim.interner,
                &mut sim.substrate,
                &sim.map.resolved_terrain,
                id,
                rules,
            );
            false
        }
        RocketEffect::TrackerRemove => {
            rocket_tracker_remove(sim, id);
            false
        }
        RocketEffect::Explosion {
            damage,
            warhead,
            coord,
        } => {
            rocket_explosion(sim, rules, id, *damage, warhead, *coord);
            false
        }
        RocketEffect::CombatLight {
            damage,
            warhead,
            coord,
        } => {
            rocket_combat_light(sim, rules, *damage, warhead, *coord);
            false
        }
        RocketEffect::AreaDamage {
            coord,
            damage,
            warhead,
        } => rocket_area_damage(sim, rules, id, *coord, *damage, warhead, frame_effects),
        RocketEffect::WeaponDetonation { weapon, coord } => {
            rocket_weapon_detonation(sim, rules, id, weapon, *coord, frame_effects)
        }
        RocketEffect::Uninit => {
            rocket_uninit(sim, rules, id, frame_effects);
            false
        }
    }
}

fn rocket_warhead<'a>(
    rules: &'a RuleSet,
    id: u64,
    name: &str,
) -> Option<&'a crate::rules::warhead_type::WarheadType> {
    let warhead = rules.warhead(name);
    if warhead.is_none() {
        log::warn!("rocket {} detonates with unknown warhead [{name}]", id);
    }
    warhead
}

fn rocket_tracker_remove(sim: &mut Simulation, id: u64) {
    sim.substrate.aircraft_tracker_remove(id);
}

fn rocket_explosion(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    damage: i32,
    warhead: &str,
    coord: [i32; 3],
) {
    let Some(warhead_type) = rocket_warhead(rules, id, warhead) else {
        return;
    };
    let coordinate = ProjectileCoord::new(coord[0], coord[1], coord[2]);
    let land = crate::sim::combat::detonation_anim::land_at(
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        coordinate,
    );
    if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
        &mut sim.interner,
        &mut sim.scenario_rng,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &sim.lightning_storm,
        rules,
        warhead_type,
        damage,
        land,
        coordinate,
        coordinate,
        false,
    ) {
        super::damage_consequences::admit_explosion_effect(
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
            &mut sim.houses,
            &sim.effect_anims,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            effect,
        );
    }
}

fn rocket_combat_light(
    sim: &mut Simulation,
    rules: &RuleSet,
    damage: i32,
    warhead: &str,
    coord: [i32; 3],
) {
    let Some(warhead_type) = rules.warhead(warhead) else {
        return;
    };
    if !crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
        rules.phobos(),
        Some(warhead_type),
        &mut sim.main_rng,
    ) {
        return;
    }
    let warhead_ref = sim.interner.intern(warhead);
    sim.combat_light_requests
        .emit(crate::sim::combat::CombatLightRequest::Impact {
            target_id: None,
            damage,
            warhead_ref,
            coord: ProjectileCoord::new(coord[0], coord[1], coord[2]),
            force_create: false,
            flags: 0,
        });
}

fn rocket_area_damage(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    coord: [i32; 3],
    damage: i32,
    warhead: &str,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(warhead_type) = rocket_warhead(rules, id, warhead) else {
        return false;
    };
    let warhead_ref = sim.interner.intern(warhead);
    crate::sim::combat::world_receiver::apply_area_damage(
        sim,
        rules,
        Some(rules.overlay_registry()),
        ProjectileCoord::new(coord[0], coord[1], coord[2]),
        damage,
        warhead_type,
        true,
        (id, None, warhead_ref),
        frame_effects,
    )
    .bridge_state_changed
}

fn rocket_weapon_detonation(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    weapon: &str,
    coord: [i32; 3],
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    use crate::sim::projectile::{
        ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload, ProjectileTarget,
    };
    let Some(kind) = rules.weapon(weapon) else {
        return false;
    };
    let Some(warhead) = kind.warhead.as_deref() else {
        return false;
    };
    let interner = &mut sim.interner;
    let payload = ProjectilePayload::new(
        kind.damage,
        interner.intern(warhead),
        kind.projectile.as_deref().map(|name| interner.intern(name)),
        kind.bright,
    )
    .with_installed_weapon(Some(interner.intern(&kind.id)));
    // CreateBullet(owner, owner, ...) without Fire, then Remove: the
    // Bullet stays at its constructor coordinate and detonates once at
    // the impact, without the cluster loop.
    let bullet_id = construct_projectile(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.projectiles,
        &sim.houses,
        sim.session.binary_frame(),
        id,
        ProjectileTarget::Entity(id),
        payload,
        rules,
    );
    let bullet = sim
        .projectiles
        .get(bullet_id)
        .expect("constructed Missile.Weapon Bullet");
    let detonation = ProjectileDetonation {
        projectile_id: bullet_id,
        source_id: bullet.source_id(),
        target: bullet.target(),
        impact: ProjectileCoord::new(coord[0], coord[1], coord[2]),
        payload: bullet.payload(),
        reason: ProjectileDetonationReason::DeathWeapon,
    };
    let changed = sim.commit_projectile_detonations(
        rules,
        Some(rules.overlay_registry()),
        &[detonation],
        frame_effects,
    );
    // UnInit (vtable +0xF8) of the never-Fired Bullet.
    destroy_unfired_projectile(&mut sim.substrate, &sim.projectiles, bullet_id);
    sim.apply_call_follow_ups(rules, frame_effects);
    changed
}

fn rocket_uninit(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    sim.uninit_with_context(id, UninitContext::new(rules).with_effects(frame_effects));
}

impl<'a> RocketProcessHost<'a> {
    fn owner(&self) -> &GameEntity {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .expect("Rocket Process owner exists until its UnInit returns")
    }
}

impl RocketHost for RocketProcessHost<'_> {
    fn binary_frame(&self) -> u32 {
        self.frame
    }
    fn trig(&self) -> &TrigTable {
        self.trig
    }
    fn vera_only_map(&self) -> bool {
        self.sim.session.map_exceeds_original_size()
    }
    fn fix_dreadnought_overshoot(&self) -> bool {
        self.rules.general.fix_original_bugs
            && self
                .sim
                .interner
                .resolve(self.owner().type_ref())
                .eq_ignore_ascii_case(&self.rules.missile_spawn.dmisl.type_name)
    }
    fn spawn_owner_is_elite(&self) -> bool {
        rocket_spawn_owner_is_elite(&self.sim.substrate.entities, self.owner())
    }
    fn location(&self) -> [i32; 3] {
        let location = position_world_coord(&self.owner().position);
        [location.x, location.y, location.z]
    }
    fn set_location(&mut self, coord: [i32; 3]) {
        // A marked rocket takes 0x004DB810's Mark(UP)/Mark(DOWN) pair.
        let [x, y, z] = coord;
        self.sim.foot_set_location_marked(
            self.id,
            DriveCoord { x, y, z },
            self.rules,
            Some(self.rules.overlay_registry()),
        );
    }
    fn height(&self) -> i32 {
        let (owner, status) = self
            .sim
            .substrate
            .entities
            .get_with_status(self.id)
            .expect("rocket owner");
        crate::sim::movement::air_movement::current_fly_height(
            owner,
            status.on_bridge(),
            self.sim.map.resolved_terrain.as_ref(),
        )
    }
    fn type_speed(&self) -> i32 {
        rocket_type_speed(&self.sim.interner, self.rules, self.owner())
    }
    fn in_bounds(&self, cell: (i16, i16)) -> bool {
        map_cell_in_bounds(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            cell,
        )
    }
    fn mark(&mut self, put: bool) {
        if put {
            self.sim
                .foot_mark_put(self.id, self.rules, Some(self.rules.overlay_registry()));
        } else {
            self.sim
                .foot_mark_remove(self.id, self.rules, Some(self.rules.overlay_registry()));
        }
    }
    fn submit_display(&mut self) {
        Simulation::submit_entity_display(
            &self.sim.interner,
            &mut self.sim.substrate,
            &self.sim.map.resolved_terrain,
            self.id,
            self.rules,
        );
    }
    fn tracker_cell(&self) -> (i16, i16) {
        self.owner().air_tracker_cell()
    }
    fn tracker_add(&mut self) {
        Simulation::aircraft_tracker_add(&self.sim.session, &mut self.sim.substrate, self.id);
    }
    fn tracker_update(&mut self, cell: (i16, i16)) {
        Simulation::aircraft_tracker_update_cell(
            &self.sim.session,
            &mut self.sim.substrate,
            self.id,
            cell,
        );
    }
    fn tracker_remove(&mut self) {
        rocket_tracker_remove(self.sim, self.id);
    }
    fn is_alive(&self) -> bool {
        self.sim.substrate.entities.is_object_alive(self.id)
    }
    fn health(&self) -> i32 {
        self.sim
            .substrate
            .entities
            .health(self.id)
            .map_or(0, |h| h.current())
    }
    fn facing(&self) -> u16 {
        self.sim
            .substrate
            .entities
            .body_facing_current(self.id, self.frame)
            .unwrap_or(0)
    }
    fn set_facing(&mut self, facing: u16) {
        let frame = self.frame;
        self.sim
            .substrate
            .entities
            .body_facing_mut(self.id)
            .unwrap()
            .set(facing, frame);
    }
    fn anim(&mut self, name: &str, coord: [i32; 3], delay: i32, z_adjust: i32) {
        let [x, y, z] = coord;
        spawn_named_anim(
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &mut self.sim.terrain_objects,
            &self.sim.ore_growth_config,
            &mut self.sim.ore_growth_state,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &mut self.sim.native_unique_ids,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.sound_events,
            &mut self.sim.projectiles,
            &mut self.sim.map.resolved_terrain,
            &self.sim.map.shared_cell_dummy,
            &mut self.sim.map.overlay_grid,
            &mut self.sim.map.smudge_grid,
            &mut self.sim.dirty_cells,
            &mut self.sim.alpha_shapes,
            self.rules,
            name,
            AnimWorldCoord { x, y, z },
            delay as u16,
            rocket_movement::PUFF_DRAW_FLAGS,
            z_adjust,
        );
    }
    fn aux_sound(&mut self, coord: [i32; 3]) {
        // Both callers pass the owner's Location, which the event records.
        debug_assert_eq!(coord, self.location());
        let owner = self.owner();
        let Some(sound) = self
            .sim
            .interner
            .object_type(owner.type_ref(), self.rules)
            .and_then(|object| object.aux_sound1.as_deref())
        else {
            return;
        };
        let event = super::SimSoundEvent::voc_at(self.rules.sound_name(sound), &owner.position);
        self.sim.sound_events.emit(event);
    }
    fn structural_bridge_floor_and_deck(&self) -> Option<(i32, i32)> {
        rocket_structural_bridge_floor_and_deck(
            self.sim.map.resolved_terrain.as_ref(),
            self.location(),
        )
    }
    fn explosion(&mut self, damage: i32, warhead: &str, coord: [i32; 3]) {
        rocket_explosion(self.sim, self.rules, self.id, damage, warhead, coord);
    }
    fn combat_light(&mut self, damage: i32, warhead: &str, coord: [i32; 3]) {
        rocket_combat_light(self.sim, self.rules, damage, warhead, coord);
    }
    fn area_damage(&mut self, coord: [i32; 3], damage: i32, warhead: &str) {
        self.bridge_state_changed |= rocket_area_damage(
            self.sim,
            self.rules,
            self.id,
            coord,
            damage,
            warhead,
            &mut self.frame_effects,
        );
    }
    fn weapon_detonation(&mut self, weapon: &str, coord: [i32; 3]) {
        self.bridge_state_changed |= rocket_weapon_detonation(
            self.sim,
            self.rules,
            self.id,
            weapon,
            coord,
            &mut self.frame_effects,
        );
    }
    fn uninit(&mut self) {
        rocket_uninit(self.sim, self.rules, self.id, &mut self.frame_effects);
    }
}

/// What one Rocket Process did that its object turn reports on.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct RocketProcessOutcome {
    /// The impact's area damage changed a bridge.
    pub(crate) bridge_state_changed: bool,
}

impl Simulation {
    /// Rocket Move_To (`0x006632E0`) for the Foot destination setter's
    /// locomotor dispatch.
    pub(crate) fn rocket_move_to(
        interner: &StringInterner,
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        id: u64,
        to: DriveCoord,
        rules: &RuleSet,
    ) {
        let frame = session.binary_frame();
        let Some(entity) = substrate.entities.get_mut(id) else {
            return;
        };
        let (block, _) = rules.rocket_block(interner.resolve(entity.type_ref()));
        if let Some(rocket) = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.rocket_runtime_mut())
        {
            rocket_movement::move_to(rocket, block, to, frame);
        }
    }

    /// Rocket Process (`0x006622C0`) for one owner whose active locomotor is
    /// Rocket.
    pub(crate) fn process_rocket(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> RocketProcessOutcome {
        let Some(entity) = self.substrate.entities.get(id) else {
            return RocketProcessOutcome::default();
        };
        // A working copy, as Jumpjet keeps one: the host's callbacks run
        // through the whole simulation and read the installed instance
        // (motion queries, the collision and cell-neighbour paths) while the
        // flight steps, so it must not be taken out. The copy is written back
        // unless a callback removed the owner or replaced its locomotor.
        let Some(mut rocket) = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.rocket_runtime())
            .cloned()
        else {
            return RocketProcessOutcome::default();
        };
        let type_name = self.interner.resolve(entity.type_ref());
        let (block, cmisl) = rules.rocket_block(type_name);
        let ext = rules.rocket_type_ext(type_name);
        let trig = TrigTable::embedded();
        let frame = self.session.binary_frame();
        let mut host = RocketProcessHost {
            sim: self,
            rules,
            trig,
            id,
            frame,
            bridge_state_changed: false,
            frame_effects: frame_effects.reborrow(),
        };
        rocket_movement::process(&mut rocket, block, cmisl, &ext, &mut host);
        let outcome = RocketProcessOutcome {
            bridge_state_changed: host.bridge_state_changed,
        };
        if let Some(installed) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|entity| entity.locomotor.as_mut())
            .and_then(|locomotor| locomotor.rocket_runtime_mut())
        {
            *installed = rocket;
        }
        outcome
    }
}
