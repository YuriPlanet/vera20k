// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Capture the world needed between consecutive simulation ticks.
//! Only the previous picture gives up storage. Gameplay keeps ownership
//! of its object store, schedules and pathfinding state throughout.

use super::{ObjectSubstrate, Simulation, WorldMap};
use crate::sim::intern::InternedId;
use crate::sim::parallel::{alongside, drop_on_pool};
use crate::sim::trigger_runtime::TriggerRuntime;
use std::mem::take;

impl Simulation {
    /// A map picture never advances a tick. Keep the final visual result
    /// of startup, including live overlays, cell occupation and shroud.
    pub fn freeze_picture_terrain(&mut self) {
        if let Some(grid) = self.map.resolved_terrain.as_mut() {
            grid.freeze_map_picture();
        }
        self.ore_growth_state = crate::sim::ore_growth::OreGrowthState::new(0, 0);
        self.path_batch = None;
        self.scan_batch = None;
    }

    /// The picture's frame now owns the actor records and display order.
    /// As in a lent frame, its backing world only serves presentation queries.
    pub fn discard_picture_gameplay(&mut self) {
        self.substrate.discard_picture_gameplay();
        self.trigger_runtime = TriggerRuntime::detached();
        self.expiry_listeners = super::expiry_listeners::ExpiryListeners::detached();
        self.team_script_vm = Default::default();
        self.movement_pass_cache = Default::default();
    }

    /// Client state for drawing while the live world ticks elsewhere.
    /// The frame owns actor draw records. Gameplay-only actors, scheduling,
    /// pathfinding, AI observations and trigger indexes stay in the simulation.
    ///
    /// Reuse the last picture's grids, terrain objects and interner, updating
    /// only changed entries. The viewer has a private fog plane, fallback
    /// cell and random stream. See docs/en/sim-thread.md.
    pub fn presentation_copy(&mut self, viewer: Option<InternedId>, reuse: Option<Self>) -> Self {
        let (old_fog, mut interner, mut terrain_objects, map, cells) =
            reuse.map_or_else(Default::default, |mut old| {
                let storage = (
                    take(&mut old.fog),
                    take(&mut old.interner),
                    take(&mut old.terrain_objects),
                    old.map.take_picture_grids(),
                    old.substrate.take_picture_cells(),
                );
                drop_on_pool(old);
                storage
            });

        // Fork the caller's query identity here, before delegating cell sync.
        let dummy = self.map.shared_cell_dummy.fork_query_identity();
        let objects = || self.substrate.presentation_copy(cells);
        let terrain = || self.map.presentation_copy(map, dummy);
        let stores = || {
            self.interner.sync_into(&mut interner);
            self.terrain_objects.sync_into(&mut terrain_objects);
            (
                self.houses.presentation_copy(),
                self.production.clone(),
                self.fog.presentation_copy(viewer, old_fog),
            )
        };
        // Build directly in the caller's frame. Explicit fields make a
        // new simulation subsystem choose whether the client needs it.
        let mut picture = None;
        let capture = || {
            picture = Some(Self {
                session_spatial: None,
                spatial_compute_evidence: Default::default(),
                interner: Default::default(),
                type_tech_levels: self.type_tech_levels.clone(),
                building_upgrade_art_names: self.building_upgrade_art_names.clone(),
                voxel_type_damage: self.voxel_type_damage.clone(),
                rule_handles: self.rule_handles,
                production: Default::default(),
                terrain_objects: Default::default(),
                ore_growth_config: self.ore_growth_config.clone(),
                ore_growth_state: self.ore_growth_state.clone(),
                session: self.session.clone(),
                debug_tools: self.debug_tools.clone(),
                frame_profiling: self.frame_profiling,
                frame_profile: self.frame_profile.clone(),
                local_tactical_view: self.local_tactical_view,
                object_placement_scope: self.object_placement_scope.clone(),
                buildup_bypass: self.buildup_bypass,
                reflected_warhead: self.reflected_warhead.clone(),
                ares_made_up_rules: self.ares_made_up_rules.clone(),
                scenario_rng: self.scenario_rng.clone(),
                main_rng: self.main_rng.clone(),
                mapgen_rng: self.mapgen_rng.clone(),
                native_unique_ids: self.native_unique_ids.clone(),
                authored_tiberium_value_total: self.authored_tiberium_value_total,
                post_load_particle_system_constructed: self
                    .post_load_particle_system_constructed
                    .clone(),
                native_map_tubes: self.native_map_tubes.clone(),
                load_objects: self.load_objects.clone(),
                fog: Default::default(),
                house_alliances: Default::default(),
                substrate: ObjectSubstrate::new(),
                lifecycle_outputs: self.lifecycle_outputs.clone(),
                unit_voice_visit_interest: self.unit_voice_visit_interest.clone(),
                mission_spawned_entities: self.mission_spawned_entities,
                navigation_requests: self.navigation_requests.clone(),
                ownership_changed_since_output: self.ownership_changed_since_output,
                frame_overlay_updates: self.frame_overlay_updates.clone(),
                frame_overlay_removals: self.frame_overlay_removals.clone(),
                terminal_score_snapshot: self.terminal_score_snapshot.clone(),
                lifecycle_test_events: Default::default(),
                receiver_fixture: self.receiver_fixture.clone(),
                trigger_effects: self.trigger_effects.clone(),
                revision: self.revision,
                frame_step_trace: Default::default(),
                house_ai_activation_order_test_trace: Default::default(),
                sound_events: self.sound_events.clone(),
                lighting_sources: self.lighting_sources.clone(),
                fire_events: self.fire_events.clone(),
                combat_light_requests: self.combat_light_requests.clone(),
                screen_shake_updates: self.screen_shake_updates.clone(),
                projectiles: self.projectiles.clone(),
                warhead_anim_runtime: self.warhead_anim_runtime.clone(),
                waves: self.waves.clone(),
                active_wave_links: self.active_wave_links.clone(),
                object_custom_sounds: self.object_custom_sounds.clone(),
                bale_events: self.bale_events.clone(),
                bunker_wall_events: self.bunker_wall_events.clone(),
                team_script_vm: Default::default(),
                auto_death_objects: self.auto_death_objects.clone(),
                houses: Default::default(),
                movement_pass_cache: Default::default(),
                reveal_viewers: Default::default(),
                civilian_house_memo: self.civilian_house_memo.clone(),
                approach_threat_memos: self.approach_threat_memos.clone(),
                approach_batch: self.approach_batch.clone(),
                pass_scratch: self.pass_scratch.clone(),
                fire_answers: self.fire_answers.clone(),
                commander_profiles: self.commander_profiles.clone(),
                commander_driver: self.commander_driver.clone(),
                computer_inputs: Default::default(),
                team_driver: self.team_driver,
                ext_driver: self.ext_driver.clone(),
                expiry_listeners: super::expiry_listeners::ExpiryListeners::detached(),
                path_batch: None,
                idle_sleep: self.idle_sleep.clone(),
                scan_batch: None,
                effect_anims: self.effect_anims.clone(),
                turn_streams: self.turn_streams,
                map: WorldMap::new(),
                radiation: self.radiation.clone(),
                bombs: self.bombs.clone(),
                kamikaze: self.kamikaze.clone(),
                disk_lasers: self.disk_lasers.clone(),
                playfield_bounds: self.playfield_bounds,
                playfield_size_height: self.playfield_size_height,
                playfield_revision: self.playfield_revision,
                bridge_explosions: self.bridge_explosions.clone(),
                metallic_debris: self.metallic_debris.clone(),
                dirty_cells: self.dirty_cells.clone(),
                power_states: self.power_states.clone(),
                super_weapons: self.super_weapons.clone(),
                lightning_storm: self.lightning_storm.clone(),
                psychic_dominator: self.psychic_dominator.clone(),
                unit_deliveries: self.unit_deliveries.clone(),
                ares_chrono_warps: self.ares_chrono_warps.clone(),
                ares_firestorm: self.ares_firestorm.clone(),
                ares_tunnels: self.ares_tunnels.clone(),
                ion_blasts: self.ion_blasts.clone(),
                alpha_shapes: self.alpha_shapes.clone(),
                terrain_speed_config: self.terrain_speed_config.clone(),
                input_delay_ticks: self.input_delay_ticks,
                quit_requested: self.quit_requested,
                executed_exit_owner: self.executed_exit_owner,
                departed_senders: self.departed_senders.clone(),
                connection_lost: self.connection_lost,
                frame_sync_checksum: self.frame_sync_checksum.clone(),
                state_hash_interval: self.state_hash_interval,
                pending_commands: self.pending_commands.clone(),
                local_commands: self.local_commands.clone(),
                dispatch_reserved_slots: self.dispatch_reserved_slots.clone(),
                frame_command_admissions: self.frame_command_admissions.clone(),
                frame_continuation: self.frame_continuation.clone(),
                planning: self.planning.clone(),
                replaying_recorded_commands: self.replaying_recorded_commands,
                trigger_runtime: TriggerRuntime::detached(),
                ext_modules: self.ext_modules.clone(),
            })
        };

        let (substrate, (map, ((houses, production, fog), ()))) = alongside(objects, || {
            alongside(terrain, || alongside(stores, capture))
        });
        let mut picture = picture.expect("the caller built the frame");
        picture.substrate = substrate;
        picture.map = map;
        picture.houses = houses;
        picture.production = production;
        picture.fog = fog;
        picture.house_alliances = self.house_alliances.detached(&self.interner, &interner);
        picture.interner = interner;
        picture.terrain_objects = terrain_objects;
        picture
    }
}

/// A server-authorized draw row. These records have no gameplay membership:
/// they exist solely to use the native client art and PresentationFrame capture.
/// Never install the resulting scene in a ticking runtime.
pub struct SpatialDrawActor<'a> {
    pub id: u64,
    pub owner_key: &'a str,
    pub owned: bool,
    pub type_name: &'a str,
    pub category: crate::map::entities::EntityCategory,
    pub cell: (u16, u16),
    pub world: [i32; 3],
    pub level: u8,
    pub facing: u16,
    pub health: i32,
}

impl Simulation {
    /// Replace only the draw substrate. Stage all rows before publication; an
    /// unknown local type/house or colliding ID must not yield a half-picture.
    /// No gameplay spawn, LogicVector registration, or occupancy admission.
    pub fn replace_spatial_draw_actors(
        &mut self,
        rows: &[SpatialDrawActor<'_>],
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<(), &'static str> {
        use crate::sim::game_entity::{ActorInit, GameEntity};
        use crate::sim::entity_store::HotStatus;
        use vera20k_sim_world::sim::world::{world_spawn_state::SpawnIdentity, lifecycle_state::ObjectLifecycle, playfield_membership_state::PlayfieldMembership};
        let viewer = self.session.current_house();
        let mut next = ObjectSubstrate::new();
        for (layer, id) in self.substrate.display.members_in_order() {
            if self.terrain_objects.objects().contains_key(&id) {
                Self::submit_object_display(&mut next, id, layer);
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        // Staging interner keeps failed rows from changing the published scene.
        let mut interner = self.interner.clone();
        for row in rows {
            if row.id == 0 || !seen.insert(row.id) || self.terrain_objects.objects().contains_key(&row.id)
                || row.health <= 0 {
                return Err("invalid or colliding spatial draw identity");
            }
            let viewer = viewer.ok_or("missing local preview house")?;
            let owner = if row.owned { viewer } else {
                let id = self.interner.get(row.owner_key).ok_or("unknown spatial draw house")?;
                if id == viewer || self.houses.get(&id).is_none() {
                    return Err("invalid spatial draw house");
                }
                id
            };
            let handle = rules.type_handle(row.type_name).ok_or("unknown spatial draw type")?;
            let ty = rules.object_by_handle(handle);
            if crate::map::entities::EntityCategory::from(ty.category) != row.category {
                return Err("spatial draw category mismatch");
            }
            let type_ref = interner.intern(row.type_name);
            let (mut entity, mut hot) = GameEntity::construct(ActorInit {
                identity: SpawnIdentity::issue(row.id, 0, 0), cell: row.cell,
                z: row.level, facing: (row.facing >> 8) as u8, owner, type_ref,
                category: row.category, health: crate::sim::combat::Health::new(row.health),
                veterancy: 0, vision_range: 0, is_voxel: rules.object_has_loaded_voxel(handle),
                frame: self.session.binary_frame(),
            });
            hot.body_facing_mut().hold(row.facing, self.session.binary_frame());
            entity.position.put_location(crate::sim::components::DriveCoord {
                x: row.world[0], y: row.world[1], z: row.world[2],
            });
            if (entity.position.rx(), entity.position.ry()) != row.cell {
                return Err("spatial draw position mismatch");
            }
            let mut life = ObjectLifecycle::default();
            life.leave_limbo();
            life.admit_mark_down();
            let mut membership = PlayfieldMembership::default();
            membership.enter();
            *hot.status_mut() = HotStatus::from_parts(life, Default::default(), membership,
                Default::default(), Default::default(), false);
            next.entities.insert_with_hot(entity, hot);
            Self::submit_entity_display(&interner, &mut next, &self.map.resolved_terrain, row.id, rules);
        }
        self.interner = interner;
        self.substrate = next;
        self.production = Default::default();
        Ok(())
    }

    /// Preview visibility is not native sight simulation. Keep no bootstrap
    /// knowledge and show only revealed cells in the latest bounded view.
    pub fn reset_spatial_draw_fog(&mut self) {
        if let Some(viewer) = self.session.current_house() {
            self.fog.reset_spatial_picture(viewer);
        }
    }

    pub fn update_spatial_draw_fog(&mut self, old: &[(u16, u16, bool)], new: &[(u16, u16, bool)]) {
        if let Some(viewer) = self.session.current_house() {
            self.fog.update_spatial_picture(viewer, old, new);
        }
    }

    /// Replace draw-only actors' selected bits without a gameplay command.
    /// Native selection and eligibility queries read these flags; no logic,
    /// production, or simulation tick is woken by this client presentation write.
    pub fn select_spatial_draw_actors(&mut self, ids: &[u64]) -> bool {
        if ids.iter().any(|&id| self.substrate.entities.get(id).is_none()) { return false; }
        self.substrate.entities.clear_selection_without_waking();
        for &id in ids {
            let _ = self.substrate.entities.set_selected_without_waking(id, true);
        }
        true
    }
}
