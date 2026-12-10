//! Named operations and reads on the world for the areas above it, so an
//! area names no world field. An operation calls one owner-taking function
//! with the owners it takes; a read answers one value or one part.
//!
//! ## Dependency rules
//! - The rule lives with the function an operation calls, not here.

use super::FrameEffects;
use super::Simulation;
use super::house_defeat::PlayerOutcomeRequest;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::ScanMission;
use crate::sim::combat::TargetKind;
use crate::sim::components::DriveCoord;
use crate::sim::house_state::HouseOutcomeKind;
use crate::sim::intern::InternedId;
use crate::sim::radio::RadioMessage;
use crate::sim::radio::RadioResponse;

impl Simulation {
    /// [`crate::sim::radio::transmit_object_message_to_contact`] over this world.
    pub fn transmit_object_message_to_contact(
        &mut self,
        sender_sid: u64,
        msg: RadioMessage,
        rules: &RuleSet,
    ) -> RadioResponse {
        crate::sim::radio::transmit_object_message_to_contact(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            sender_sid,
            msg,
            rules,
        )
    }

    /// [`crate::sim::movement::foot_mark::foot_mark_remove`] over this world.
    pub fn foot_mark_remove(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> bool {
        crate::sim::movement::foot_mark::foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            id,
            rules,
            registry,
        )
    }

    /// [`crate::sim::passenger::add_cargo_members`] over this world.
    pub fn add_cargo_members(&mut self, transport_id: u64, head_first: &[(u64, f64)]) -> bool {
        crate::sim::passenger::add_cargo_members(
            &mut self.substrate.entities,
            transport_id,
            head_first,
        )
    }

    /// [`crate::sim::trigger_runtime::trace_placement_refused`] over this world.
    pub fn trace_placement_refused(&mut self, cell: (i16, i16)) {
        crate::sim::trigger_runtime::trace_placement_refused(
            &mut self.trigger_runtime,
            self.session.binary_frame(),
            cell,
        )
    }

    /// [`crate::sim::find_nearby_cell::nearby_shrouded_cell`] over this world.
    pub fn nearby_shrouded_cell(
        &mut self,
        origin: crate::sim::combat::TargetKind,
        viewer: crate::sim::intern::InternedId,
    ) -> Option<crate::sim::components::NavTargetRef> {
        crate::sim::find_nearby_cell::nearby_shrouded_cell(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            &mut self.scenario_rng,
            &self.fog,
            self.map.resolved_terrain.as_ref(),
            origin,
            viewer,
        )
    }

    /// Flags the player's win or loss (`HouseClass::Flag_To_Win @ 0x004FC9E0`,
    /// `HouseClass::Flag_To_Lose @ 0x004FCBD0`) through
    /// [`crate::sim::world::house_defeat::request_player_outcome`].
    pub fn flag_player_outcome(
        &mut self,
        kind: HouseOutcomeKind,
        skip_timer: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        crate::sim::world::house_defeat::request_player_outcome(
            &self.substrate.entities,
            &self.interner,
            &mut self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.super_weapons,
            PlayerOutcomeRequest::Flag { kind, skip_timer },
            rules,
            effects,
        )
    }

    /// [`crate::sim::movement::infantry_action::foot_play_idle_animation`] over this world.
    pub fn foot_play_idle_animation(&mut self, id: u64, variant: i32, rules: &RuleSet) {
        crate::sim::movement::infantry_action::foot_play_idle_animation(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            variant,
            rules,
        )
    }

    /// [`crate::sim::building_entry::foot_enter_nearest_occupiable`] over this world.
    pub fn foot_enter_nearest_occupiable(&mut self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::building_entry::foot_enter_nearest_occupiable(
            self.playfield_bounds(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.map,
            id,
            rules,
        )
    }

    /// [`crate::sim::superweapon::lightning_storm::request_end`] over this world.
    pub fn lightning_storm_request_end(&mut self) {
        crate::sim::superweapon::lightning_storm::request_end(&mut self.lightning_storm)
    }

    /// [`crate::sim::building_entry::foot_enter_grinder`] over this world.
    pub fn foot_enter_grinder(&mut self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::building_entry::foot_enter_grinder(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            rules,
        )
    }

    /// [`crate::sim::building_entry::foot_enter_bio_reactor`] over this world.
    pub fn foot_enter_bio_reactor(&mut self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::building_entry::foot_enter_bio_reactor(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_tunnels,
            id,
            rules,
        )
    }

    /// [`crate::sim::building_entry::foot_enter_battle_bunker`] over this world.
    pub fn foot_enter_battle_bunker(&mut self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::building_entry::foot_enter_battle_bunker(
            self.playfield_bounds(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            rules,
        )
    }

    /// [`crate::sim::game_entity::store_techno_type`] over this world.
    pub fn store_techno_type(&mut self, id: u64, destination: &ObjectType, rules: &RuleSet) {
        crate::sim::game_entity::store_techno_type(
            &mut self.substrate.entities,
            &mut self.interner,
            id,
            destination,
            rules,
        )
    }

    /// [`crate::sim::trigger_runtime::talk_bubble_set_object_and_frame`] over this world.
    pub fn talk_bubble_set_object_and_frame(
        &mut self,
        actor: Option<u64>,
        frame: i32,
        context: crate::sim::world::UninitContext<'_>,
    ) {
        crate::sim::trigger_runtime::talk_bubble_set_object_and_frame(
            self.playfield_bounds,
            self.playfield_size_height,
            self.object_placement_scope.depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &mut self.trigger_effects,
            &mut self.houses,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            actor,
            frame,
            context,
        )
    }

    /// [`crate::sim::world::direct_greatest_threat`] over this world.
    pub fn direct_greatest_threat(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        scanner: u64,
        mask: ScanMission,
    ) -> Option<TargetKind> {
        crate::sim::world::direct_greatest_threat(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.bombs,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &*self.team_script_vm,
            &self.houses,
            &mut self.scan_batch,
            self.map.zone_grid.as_ref(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.map.bridge_state.as_ref(),
            &self.power_states,
            rules,
            overlay_registry,
            scanner,
            mask,
        )
    }

    /// [`crate::sim::build_site::flush_for_placement`] over this world, for a
    /// caller that places nothing itself: allied units standing on the site
    /// are told to leave.
    pub fn flush_for_placement(
        &mut self,
        rules: &RuleSet,
        ty: &ObjectType,
        origin: (i16, i16),
        house: InternedId,
    ) {
        let _ = crate::sim::build_site::flush_for_placement(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            &self.houses,
            self.map.overlay_grid.as_ref(),
            rules,
            ty,
            origin,
            house,
        );
    }

    /// [`crate::sim::movement::foot_mark::foot_mark_put`] over this world.
    pub fn foot_mark_put(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> bool {
        crate::sim::movement::foot_mark::foot_mark_put(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            rules,
            registry,
        )
    }

    /// [`crate::sim::world::fly_orders::aircraft_edge_cell`] over this world.
    pub fn aircraft_edge_cell(&mut self, edge: super::edge_cell::Edge) -> Option<(u16, u16)> {
        crate::sim::world::fly_orders::aircraft_edge_cell(
            self.playfield_bounds(),
            &mut self.scenario_rng,
            self.map.resolved_terrain.as_ref(),
            edge,
        )
    }

    /// [`crate::sim::movement::tunnel_move_to`] over this world.
    pub fn tunnel_move_to(
        &mut self,
        id: u64,
        to: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        crate::sim::movement::tunnel_move_to(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            self.session.binary_frame(),
            id,
            to,
            rules,
            registry,
        )
    }

    /// The team pass's batched patrol scans: begins a pass of the object
    /// store and answers the Guard scans of `leaders`, the patrol leaders due
    /// this frame ([`crate::sim::world::answer_batched_direct_scans`]). The
    /// frame drops what no scan took when the team pass returns.
    pub fn answer_team_patrol_scans(
        &mut self,
        leaders: &[u64],
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
    ) {
        self.substrate.entities.begin_pass();
        crate::sim::world::answer_batched_direct_scans(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.display,
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.bombs,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &*self.team_script_vm,
            &self.houses,
            &mut self.scan_batch,
            self.map.zone_grid.as_ref(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.power_states,
            leaders,
            ScanMission::Guard,
            rules,
            overlay_registry,
        )
    }

    /// [`crate::sim::superweapon::lightning_storm::start`] over this world.
    pub fn lightning_storm_start(
        &mut self,
        rules: &RuleSet,
        duration: i32,
        deferment: i32,
        cell: (i16, i16),
        owner: Option<InternedId>,
    ) {
        crate::sim::superweapon::lightning_storm::start(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.interner,
            &mut self.session,
            &mut self.scenario_rng,
            &self.house_alliances,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.power_states,
            &mut self.lightning_storm,
            &self.psychic_dominator,
            rules,
            duration,
            deferment,
            cell,
            owner,
        )
    }

    /// [`Simulation::reduce_tiberium_in_radius`] over this world.
    pub fn reduce_tiberium_around(
        &mut self,
        cell: (u16, u16),
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
    ) -> Result<(), crate::rules::overlay_types::TiberiumImageError> {
        Self::reduce_tiberium_in_radius(
            &self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &self.substrate,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            &mut self.dirty_cells,
            cell,
            rules,
            overlay_registry,
        )
    }

    /// The team scripts in this world's box, for the team scripts' own
    /// code to change.
    pub fn team_script_vm_mut(&mut self) -> &mut dyn crate::sim::teams::TeamRoster {
        &mut *self.team_script_vm
    }

    /// Every slave manager, by its owner.
    pub fn slave_managers(&self) -> &crate::sim::slave_manager::SlaveManagerStore {
        &self.substrate.slave_managers
    }

    /// The houses whose Firestorm is raised.
    pub fn ares_firestorm(&self) -> &crate::sim::ares_firestorm::FirestormHouses {
        &self.ares_firestorm
    }

    /// Every house's superweapons.
    pub fn super_weapon_store(&self) -> &crate::sim::superweapon::SuperWeapons {
        &self.super_weapons
    }

    /// Whether calls an object made are still waiting for
    /// [`Self::apply_call_follow_ups`].
    pub fn has_call_follow_ups(&self) -> bool {
        !self.substrate.call_follow_ups.is_empty()
    }

    /// One draw of the scenario's random stream in `low..=high`.
    pub fn scenario_random_i32(&mut self, low: i32, high: i32) -> i32 {
        self.scenario_rng.next_range_i32_inclusive(low, high)
    }

    /// One draw of the scenario's random stream in `low..=high`.
    pub fn scenario_random_u32(&mut self, low: u32, high: u32) -> u32 {
        self.scenario_rng.next_range_u32_inclusive(low, high)
    }

    /// Opens an object placement scope
    /// ([`super::ObjectPlacementScope::open`]). The caller hands the bracket
    /// to [`Self::close_object_placement_scope`] on every path out.
    pub fn open_object_placement_scope(&mut self) -> super::lifecycle::PlacementBracket {
        self.object_placement_scope.open()
    }

    /// Closes the scope [`Self::open_object_placement_scope`] opened.
    pub fn close_object_placement_scope(&mut self, bracket: super::lifecycle::PlacementBracket) {
        self.object_placement_scope.close(bracket);
    }

    /// Queues one sound for this frame's listeners.
    pub fn emit_sound(&mut self, event: super::SimSoundEvent) {
        self.sound_events.emit(event);
    }

    /// [`crate::sim::anim_class::anim_owner_coords`] over this world.
    pub fn anim_owner_coords(
        &self,
        owner_id: u64,
    ) -> Option<crate::sim::anim_class::AnimWorldCoord> {
        crate::sim::anim_class::anim_owner_coords(
            &self.substrate.entities,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            owner_id,
        )
    }

    /// [`crate::sim::docking::building_dock::building_has_clear_foundation_exit`] over this world.
    pub fn building_has_clear_foundation_exit(&self, building_id: u64, rules: &RuleSet) -> bool {
        crate::sim::docking::building_dock::building_has_clear_foundation_exit(
            self.playfield_bounds,
            self.playfield_size_height,
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.map.zone_grid.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            building_id,
            rules,
        )
    }

    /// [`crate::sim::find_nearby_cell::foot_nearby_location`] over this world.
    pub fn foot_nearby_location(
        &self,
        id: u64,
        from: (i16, i16),
        target: (i16, i16),
        radii: std::ops::Range<i32>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<(i16, i16)> {
        crate::sim::find_nearby_cell::foot_nearby_location(
            self.playfield_bounds,
            self.object_placement_scope.depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            from,
            target,
            radii,
            rules,
        )
    }

    /// [`crate::sim::superweapon::paradrop::house_paradrop_plane`] over this world.
    pub fn house_paradrop_plane<'r>(&self, rules: &'r RuleSet, owner: InternedId) -> &'r str {
        crate::sim::superweapon::paradrop::house_paradrop_plane(
            &self.interner,
            &self.houses,
            rules,
            owner,
        )
    }

    /// [`crate::sim::movement::ground_pose::resolve_target_distance_endpoint`] over this world.
    pub fn resolve_target_distance_endpoint(
        &self,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        target: crate::sim::combat::TargetKind,
    ) -> Option<(DriveCoord, Option<(i32, i32)>)> {
        crate::sim::movement::ground_pose::resolve_target_distance_endpoint(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            terrain,
            target,
        )
    }

    /// [`crate::sim::world::CallFollowUps::team_add`] over this world.
    pub fn queue_team_add(&mut self, team: u64, id: u64) {
        self.substrate.call_follow_ups.team_add(team, id)
    }

    /// [`crate::sim::world::CallFollowUps::destroy_team`] over this world.
    pub fn queue_destroy_team(&mut self, team: u64) {
        self.substrate.call_follow_ups.destroy_team(team)
    }

    /// [`crate::sim::house_state::HouseState::set_force_only_target_house_enemy`]
    /// for house `owner`.
    pub fn set_house_force_only_target_house_enemy(
        &mut self,
        owner: InternedId,
        mode: Option<i32>,
        random_value: bool,
    ) {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.set_force_only_target_house_enemy(mode, random_value);
        }
    }

    /// Marks house `peer` as scouted by house `owner`
    /// ([`crate::sim::house_state::HouseState::mark_scouted_house`]).
    pub fn mark_house_scouted(&mut self, owner: InternedId, peer: InternedId) {
        if let Some((house, order)) = self.houses.get_mut_with_order(&owner) {
            house.mark_scouted_house(peer, order);
        }
    }

    /// Script action 29 for house `owner`: its strategy emergency goes to
    /// state 4.
    pub fn set_house_strategy_emergency_four(&mut self, owner: InternedId) {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.strategy_emergency_mut().set_state_four();
        }
    }

    /// [`crate::sim::house_state::HouseState::enable_scripted_production`]
    /// for house `owner`.
    pub fn enable_house_scripted_production(&mut self, owner: InternedId) {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.enable_scripted_production();
        }
    }

    /// Restarts house `owner`'s AI team creation timer at `frame` for
    /// `delay` frames.
    pub fn restart_house_team_creation(&mut self, owner: InternedId, frame: i32, delay: i32) {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.team_creation_mut().restart(frame, delay);
        }
    }
}
