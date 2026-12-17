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
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::movement::rocket_movement::{self, RocketHost};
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

impl<'a> RocketProcessHost<'a> {
    fn owner(&self) -> &GameEntity {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .expect("Rocket Process owner exists until its UnInit returns")
    }

    fn warhead(&self, name: &str) -> Option<&'a crate::rules::warhead_type::WarheadType> {
        let rules: &'a RuleSet = self.rules;
        let warhead = rules.warhead(name);
        if warhead.is_none() {
            log::warn!("rocket {} detonates with unknown warhead [{name}]", self.id);
        }
        warhead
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
    fn spawn_owner_is_elite(&self) -> bool {
        self.owner()
            .seldom
            .spawn_owner_id
            .owner()
            .and_then(|spawner| self.sim.substrate.entities.get(spawner))
            .is_some_and(crate::sim::combat::gattling::is_elite)
    }
    fn location(&self) -> [i32; 3] {
        let location = position_world_coord(&self.owner().position);
        [location.x, location.y, location.z]
    }
    fn set_location(&mut self, coord: [i32; 3]) {
        // A marked rocket takes 0x004DB810's Mark(UP)/Mark(DOWN) pair.
        let [x, y, z] = coord;
        foot_set_location_marked(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.session,
            &self.sim.fog,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.houses,
            &mut self.sim.map.zone_grid,
            &mut self.sim.map.path_grid,
            &self.sim.map.structure_navigation_cells,
            &mut self.sim.map.resolved_terrain,
            &mut self.sim.map.overlay_grid,
            &mut self.sim.power_states,
            &self.sim.trigger_runtime,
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
        let owner = self.owner();
        let speed = self
            .sim
            .interner
            .object_type(owner.type_ref(), self.rules)
            .map_or(0, |object| {
                crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed)
            });
        // VERA: a Wasm module `SpeedMultiplier` scales the type speed
        // (`ext_modules::modifiers`); none leaves the native value.
        owner.module_scaled_speed(speed)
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
            foot_mark_put(
                self.sim.playfield_bounds(),
                self.sim.object_placement_scope_depth(),
                &mut self.sim.substrate,
                &self.sim.interner,
                &self.sim.session,
                &self.sim.fog,
                &mut self.sim.lifecycle_test_events,
                &mut self.sim.houses,
                &mut self.sim.map.zone_grid,
                &mut self.sim.map.path_grid,
                &self.sim.map.structure_navigation_cells,
                &mut self.sim.map.resolved_terrain,
                &mut self.sim.map.overlay_grid,
                &mut self.sim.power_states,
                &self.sim.trigger_runtime,
                self.id,
                self.rules,
                Some(self.rules.overlay_registry()),
            );
        } else {
            foot_mark_remove(
                self.sim.playfield_bounds(),
                &mut self.sim.substrate,
                &self.sim.interner,
                &mut self.sim.lifecycle_test_events,
                &mut self.sim.map.zone_grid,
                &mut self.sim.map.path_grid,
                &self.sim.map.structure_navigation_cells,
                &mut self.sim.map.resolved_terrain,
                &mut self.sim.map.overlay_grid,
                self.id,
                self.rules,
                Some(self.rules.overlay_registry()),
            );
        }
    }
    fn submit_display(&mut self) {
        Simulation::submit_entity_display(
            &self.sim.interner,
            &mut self.sim.substrate,
            &self.sim.map.resolved_terrain,
            self.id,
            self.rules,
            None,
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
        self.sim.substrate.aircraft_tracker_remove(self.id);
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
            &mut self.sim.waves,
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
        let terrain = self.sim.map.resolved_terrain.as_ref()?;
        let cells = NativeCellQuery::canonical(terrain);
        let [x, y, _] = self.location();
        let cell = cells.lookup_world(x, y);
        if cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL == 0 {
            return None;
        }
        let (_, _, z) = crate::sim::cell_kernel::native_cell_own_coords(cell, &cells)?;
        let ground = z as i32;
        let deck = crate::sim::movement::ground_pose::deck_surface_z(&cells, cell, ground);
        Some((ground, deck))
    }
    fn explosion(&mut self, damage: i32, warhead: &str, coord: [i32; 3]) {
        let Some(warhead) = self.warhead(warhead) else {
            return;
        };
        let coordinate = ProjectileCoord::new(coord[0], coord[1], coord[2]);
        let land = crate::sim::combat::detonation_anim::land_at(
            self.sim.map.resolved_terrain.as_ref(),
            &self.sim.map.shared_cell_dummy,
            coordinate,
        );
        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut self.sim.interner,
            &mut self.sim.scenario_rng,
            self.sim.map.resolved_terrain.as_ref(),
            &self.sim.map.shared_cell_dummy,
            &self.sim.lightning_storm,
            self.rules,
            warhead,
            damage,
            land,
            coordinate,
            coordinate,
            false,
        ) {
            super::damage_consequences::admit_explosion_effect(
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
                &mut self.sim.waves,
                &mut self.sim.houses,
                &self.sim.effect_anims,
                &mut self.sim.map.resolved_terrain,
                &self.sim.map.shared_cell_dummy,
                &mut self.sim.map.overlay_grid,
                &mut self.sim.map.smudge_grid,
                &mut self.sim.dirty_cells,
                &mut self.sim.alpha_shapes,
                self.rules,
                effect,
            );
        }
    }
    fn combat_light(&mut self, damage: i32, warhead: &str, coord: [i32; 3]) {
        let rules = self.rules;
        let Some(warhead_type) = rules.warhead(warhead) else {
            return;
        };
        if !crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
            rules.phobos(),
            Some(warhead_type),
            &mut self.sim.main_rng,
        ) {
            return;
        }
        let warhead_ref = self.sim.interner.intern(warhead);
        self.sim
            .combat_light_requests
            .emit(crate::sim::combat::CombatLightRequest::Impact {
                target_id: None,
                damage,
                warhead_ref,
                coord: ProjectileCoord::new(coord[0], coord[1], coord[2]),
                force_create: false,
                flags: 0,
            });
    }
    fn area_damage(&mut self, coord: [i32; 3], damage: i32, warhead: &str) {
        let Some(warhead_type) = self.warhead(warhead) else {
            return;
        };
        let warhead_ref = self.sim.interner.intern(warhead);
        self.bridge_state_changed |= crate::sim::combat::world_receiver::apply_area_damage(
            self.sim,
            self.rules,
            Some(self.rules.overlay_registry()),
            ProjectileCoord::new(coord[0], coord[1], coord[2]),
            damage,
            warhead_type,
            true,
            (self.id, None, warhead_ref),
            &mut self.frame_effects,
        )
        .bridge_state_changed;
    }
    fn weapon_detonation(&mut self, weapon: &str, coord: [i32; 3]) {
        use crate::sim::projectile::{
            ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload, ProjectileTarget,
        };
        let rules = self.rules;
        let Some(kind) = rules.weapon(weapon) else {
            return;
        };
        let Some(warhead) = kind.warhead.as_deref() else {
            return;
        };
        let interner = &mut self.sim.interner;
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
            &mut self.sim.substrate,
            &self.sim.interner,
            &mut self.sim.native_unique_ids,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.projectiles,
            &self.sim.houses,
            self.sim.session.binary_frame(),
            self.id,
            ProjectileTarget::Entity(self.id),
            payload,
            self.rules,
        );
        let bullet = self
            .sim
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
        self.bridge_state_changed |= self.sim.commit_logic_projectile_detonations(
            self.rules,
            Some(self.rules.overlay_registry()),
            &[detonation],
            &mut self.frame_effects,
        );
        // UnInit (vtable +0xF8) of the never-Fired Bullet.
        destroy_unfired_projectile(
            &self.sim.substrate.display,
            &mut self.sim.substrate.call_follow_ups,
            &mut self.sim.substrate.pending_delete,
            &self.sim.projectiles,
            bullet_id,
        );
        self.sim
            .apply_call_follow_ups(self.rules, &mut self.frame_effects);
    }
    fn rocket_explosion(&mut self) {
        self.sim.kratos_on_rocket_explosion(self.id, self.rules);
    }
    fn uninit(&mut self) {
        self.sim.uninit_with_context(
            self.id,
            UninitContext::new(self.rules).with_effects(&mut self.frame_effects),
        );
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
