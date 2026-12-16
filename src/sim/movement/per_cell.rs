//! `Per_Cell_Process`, vtable slot `+0x18C`: what an object runs on reaching a
//! cell. Every native arrival pushes reason 2: Drive (`0x004B1CFD`,
//! `0x004B220F`), Ship (`0x006A1340`, `0x006A1852`), Walk (`0x0075BE3C`),
//! Hover (`0x005146CA`, `0x00515A1C`), the Unit and Infantry tube exits
//! (`0x0073603F`, `0x0051BA9B`), Jumpjet touchdown (`0x0054C8F0`), a
//! parachute landing in `ObjectClass::AI` (`0x005F3F8D`) and Teleport
//! relocation (`0x0071971C`, `0x00719ADE`). Drive and Ship turn completion
//! pass another reason.
//!
//! The class overrides (`UnitClass` `0x00739EC0`, `InfantryClass`
//! `0x00519630`) run their own work, then `FootClass` `0x004D85D0`, which
//! ends in the Techno tail `0x006F5090`. An ordinary Fly arrival caller
//! has not been established; parachute landing is a separate Object caller.

use super::ground_pose::position_world_coord;
use super::locomotor::MovementLayer;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::aircraft_may_leave_map;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::ares_tunnel::ares_can_enter_tunnel;
use crate::sim::ares_tunnel::ares_tunnel_type;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::spatial_threat_at_per_cell;
use crate::sim::houses::Houses;
use crate::sim::hunter_seeker::ares_hunter_seeker_parting_strike;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::foot_range_stop::foot_per_cell_range_stop;
use crate::sim::movement::infantry_scatter::set_infantry_null_destination;
use crate::sim::movement::locomotion::power::locomotor_power_off;
use crate::sim::movement::scatter::scatter_cell_objects;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::track_path::set_unit_null_destination;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::powered_unit_arrival;
use crate::sim::radio::{self, RadioMessage, RadioPayload};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::refresh_unit_sensor_at_per_cell;
use crate::sim::slave_manager::begin_slave_hunt;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::visceroid::ares_visceroid_merge;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::apply_wall_damage;
use crate::sim::world::cell_overlay;
use crate::sim::world::client_world;
use crate::sim::world::deselect_over_player_shroud;
use crate::sim::world::each_represented_player_map;
use crate::sim::world::entity_object_type;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_return_cell;
use crate::sim::world::lifecycle::drop_as_bomb;
use crate::sim::world::lifecycle::leave_techno_discovery;
use crate::sim::world::promote_entity_playfield_membership_after_move;
use crate::sim::world::refresh_object_sight;
use crate::sim::world::refresh_object_sight_border;
use crate::sim::world::represented_player_maps;
use crate::sim::world::techno_discovered_by_viewer;
use crate::sim::world::unit_arrival_ice_start;
use crate::sim::world::world_orders::house_is_human_player;
use crate::sim::world::{
    FrameAdvanceError, FrameEffects, SimSoundEvent, Simulation, UninitContext,
};

/// NavCom (`+0x5A4`) compared by pointer with `object`.
fn nav_com_is(entity: &crate::sim::game_entity::GameEntity, object: u64) -> bool {
    entity.navigation.nav_com() == Some(NavTargetRef::object(object))
}

/// The reason a `Per_Cell_Process` call passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerCellReason {
    /// Reason 1: the common Unit/Foot tail without an arrival's cell entry,
    /// tiberium or mine arms, and without the MCV deploy retry
    /// (`0x00739EDF..0x00739EEA` admits only reasons 2 and 0). Phobos'
    /// landing hook calls `UnitClass::UpdatePosition(PCPType::During)` with it.
    During,
    /// Drive/Ship turn completion: the Foot body and Techno tail skip it
    /// (`0x004D85DE`, `0x006F509D`).
    TurnComplete,
    /// Reason 2, every cell arrival.
    Arrival,
}

/// FootClass::IsLeavingMap at 0x004DC790..4DC803 in retail gamemd.exe.
/// Stored membership precedes the Team6EC300 gate; an IsTrain type
/// still heading to an on-playfield NavCom must remain. The existing Map
/// query owner retains its Dummy writes; the predicate draws nothing.
fn foot_is_leaving_map(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return false;
    };
    if !status.in_playfield()
        || teams.team_for_member(id).is_some()
            && !teams.member_team_is_moving_outside_playfield(
                playfield_bounds,
                session,
                terrain,
                id,
            )
    {
        return false;
    }
    let is_train = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.is_train);
    let Some(destination) = entity.navigation.nav_com().filter(|_| is_train) else {
        return true;
    };
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    super::ground_pose::target_get_coords(
        destination.into(),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )
    .is_none_or(|coord| {
        !crate::sim::cell_rect::cell_is_in_playfield_leptons(
            (coord.x, coord.y, coord.z),
            playfield_bounds,
            terrain,
        )
    })
}

impl Simulation {
    /// The virtual call: the Unit or Infantry override, else the Foot body.
    /// Returns whether the Infantry override changed a bridge.
    pub fn per_cell_process(
        &mut self,
        id: u64,
        reason: PerCellReason,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        let category = self
            .substrate
            .entities
            .get(id)
            .map(|entity| entity.category());
        #[cfg(feature = "unit-ai-split")]
        if category.is_some() && reason == PerCellReason::Arrival {
            crate::sim::world::per_cell_profile::count_arrival();
        }
        match category {
            Some(EntityCategory::Unit) => {
                #[cfg(feature = "unit-ai-split")]
                let _unit_guard = crate::sim::world::per_cell_profile::Guard::new(
                    crate::sim::world::per_cell_profile::UNIT,
                );
                self.unit_per_cell_process(id, reason, rules, registry, effects);
                Ok(false)
            }
            Some(EntityCategory::Infantry) => {
                #[cfg(feature = "unit-ai-split")]
                let _infantry_guard = crate::sim::world::per_cell_profile::Guard::new(
                    crate::sim::world::per_cell_profile::INFANTRY,
                );
                self.infantry_per_cell_process(id, reason, rules, registry, effects)
            }
            Some(_) => {
                #[cfg(feature = "unit-ai-split")]
                let _foot_guard = crate::sim::world::per_cell_profile::Guard::new(
                    crate::sim::world::per_cell_profile::FOOT,
                );
                self.foot_per_cell_process(id, reason, rules, registry, effects);
                Ok(false)
            }
            None => Ok(false),
        }
    }

    /// Unit739EC0 dock arrival arms73A31F..A5EA. Returns whether the
    /// object-destination arm ran its early Foot tail and completed the call.
    /// Native controls: tools/spatial_oracle/refinery_dock.json.
    pub(crate) fn unit_dock_now(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        // 73A31F..A547: an Enter7/Patrol25 object destination at its
        // GetDockCoord cell runs Foot's tail once, sends DOCK_NOW, powers
        // off the locomotor and returns before Unit Ready/crush/tail.
        let object_dock = self
            .substrate
            .entities
            .get_with_hot(id)
            .and_then(|(unit, unit_hot)| {
                let unit_status = unit_hot.status();
                if !matches!(
                    unit_hot.mission().effective().known(),
                    Some(MissionType::Enter | MissionType::Patrol)
                ) {
                    return None;
                }
                let contact = unit.seldom.radio_contacts.slot(0)?;
                let building = self.substrate.entities.get(contact)?;
                if building.category() != EntityCategory::Structure {
                    return None;
                }
                let at = super::ground_pose::object_get_coords(
                    unit,
                    unit_status.on_bridge(),
                    self.map.resolved_terrain.as_ref(),
                );
            let cell = ((at.x /256) as u16, (at.y /256) as u16);
            let dock = super::building_dock_cell(&self.substrate.entities, contact, Some(id),
                self.map.resolved_terrain.as_ref(), rules, &self.interner)?;
            if cell != dock { return None; }
            let restore = self.object_type(building.type_ref(), rules).is_some_and(|object| object.unit_repair)
                // Literal GUID7E9A40 is Hover (4A582742), not Drive
                // (4A582741 at7E9A30). Native ctor/GetClassID controls pin it.
                && unit.locomotor.as_ref().is_some_and(|locomotor| locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Hover)
                && unit.navigation.nav_com().is_none();
            let aimed = unit.navigation.nav_com() == Some(NavTargetRef::object(contact));
            (restore || aimed).then_some((contact, restore))
        });
        if let Some((contact, restore)) = object_dock {
            if restore && let Some(unit) = self.substrate.entities.get_mut(id) {
                // Unit73A4E9 restores only the raw NavCom; unlike the Foot
                // setter this does not clear NavComAux or change movement.
                let note = unit.note_names();
                unit.navigation.store_nav_com(
                    Some(crate::sim::components::NavTargetRef::object(contact)),
                    note,
                );
            }
            self.foot_per_cell_process(id, PerCellReason::Arrival, rules, registry, effects);
            crate::sim::radio::transmit_to_contact(
                self,
                id,
                crate::sim::radio::RadioMessage::DockNow,
                rules,
                effects,
            );
            // `0x0073A52B`: ILoco+0x5C, Hover's override included.
            locomotor_power_off(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.scenario_rng,
                &mut self.lifecycle_test_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                self.map.path_grid.as_deref(),
                &self.map.resolved_terrain,
                self.map.overlay_grid.as_ref(),
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            return true;
        }
        let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) else {
            return false;
        };
        if entity.seldom.tether.partner().is_none()
            || hot.mission().effective()
                != crate::sim::mission::MissionId::from_known(MissionType::Enter)
        {
            return false;
        }
        let Some(contact) = entity.seldom.radio_contacts.slot(0) else {
            return false;
        };
        let (x, y) = (entity.position.rx(), entity.position.ry());
        let north = self.substrate.occupancy.first_building_on_layer(
            x,
            (y as i16).wrapping_sub(1) as u16,
            MovementLayer::Ground,
        );
        if north != Some(contact) {
            return false;
        }
        let reply = radio::transmit(
            self,
            id,
            contact,
            RadioMessage::DockNow,
            RadioPayload::default(),
            rules,
            effects,
        );
        // 0x0073A5CE..0x0073A5E4: an answer other than 1 or 5 Scatters the
        // Unit, vt+0x174(&0xB1CFE8, 1, 0). Only a Building gets DOCK_NOW
        // here, and no Building answers 5: any Building in its Selling
        // mission answers NEGATORY (`0x0043C6F6`, ahead of the dock cases)
        // and one that is no dock answers 0 (the Techno fallback). This
        // Scatter does nothing while the unit still has a NavCom
        // (`0x00743B1D..0x00743B2D`), as it does after a Drive arrival.
        if reply != crate::sim::radio::RadioResponse::Roger {
            let _ = self.scatter(
                id,
                None,
                super::scatter::ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            );
        }
        false
    }

    /// `UnitClass::Per_Cell_Process`'s own-cell arm (`0x0073AE1B..0x0073AFD3`),
    /// reason 2 only, after the rearm timer. It takes the cell at the unit's
    /// Location (`0x0073AE3B`, `0x00565730`) and acts when the locomotor is
    /// not moving (Is_Moving, `0x0073AE65`), the unit's own Can_Enter_Cell
    /// refuses that cell with 7 (`0x0073AE7E`, called with (cell, -1, -1,
    /// NULL, 1)), it is not on a bridge over a cell with flag 0x100
    /// (`0x0073AE8D..0x0073AEA0`) and it is not sinking (`+0x3CD`).
    /// - On Enter (`+0xAC` is 7) it Scatters, vt+0x174(&0xB1CFE8, 1, 1)
    ///   (`0x0073AFC0..0x0073AFCE`), and the crush and Foot tail follow.
    /// - Otherwise it blows itself up with C4Warhead (Rules `+0xFA8`) for its
    ///   strength (`+0x6C`): the `SelectAnim @ 0x0048A4F0` animation for the
    ///   cell's LandType (`+0xEC`) at its Location (`0x0073AEC1..0x0073AF47`),
    ///   the `0x0048A620` flash at its GetCoords (`0x0073AF4C..0x0073AF8B`),
    ///   then ReceiveDamage(&strength, 0, C4Warhead, NULL, 1, 0, NULL)
    ///   (`0x0073AF90..0x0073AFB0`), and returns true: the call ends before
    ///   the crush and the Foot body. A null C4Warhead leaves the flash and
    ///   the damage inert, and the call still ends.
    ///
    /// Residual: native allocates the anim before SelectAnim (`0x0073AEC1`),
    /// so a null pick (0 strength, or no C4Warhead) still runs AnimClass's
    /// constructor (`0x00421EA0`) on a null type; VERA constructs nothing.
    /// Retail C4Warhead is Super, which lists `AnimList=`, so only a unit at 0
    /// strength gets there. Rare; the constructor's own writes are the risk.
    ///
    /// A miner on its refinery's pad never gets here: the pad is the east
    /// column of a `Bib=` foundation, which Can_Enter_Cell admits whatever
    /// the radio contact (`0x0073F7D3..0x0073F821`). Nor does a warp
    /// arrival: Teleport Process calls this Per_Cell_Process (`0x0071971C`)
    /// before its own Stop_Moving (`0x00719725`), so Is_Moving is still set.
    fn unit_per_cell_own_cell_refusal(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return false;
        };
        let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) else {
            return false;
        };
        if super::motion_query::is_moving(entity) != Some(false) {
            return false;
        }
        let status = hot.status();
        let location =
            super::ground_pose::object_location(entity, status.on_bridge(), Some(terrain));
        let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
            .lookup_world(location.x, location.y);
        let refused = foot_can_enter(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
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
            cell,
            crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
            rules,
        ) == Ok(7);
        if !refused
            || status.on_bridge()
                && crate::sim::cell_rect::get_cellclass_fallback_leptons(
                    Some(terrain),
                    location.x,
                    location.y,
                )
                .bridge_flags_0x1180()
                    & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                    != 0
            || entity.sinking().is_active()
        {
            return false;
        }
        if hot.mission().current() == MissionId::from_known(MissionType::Enter) {
            let _ = self.scatter(
                id,
                None,
                super::scatter::ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            );
            return false;
        }
        let strength = hot.health().current();
        let center =
            super::ground_pose::object_get_coords(entity, status.on_bridge(), Some(terrain));
        let Some(warhead) = rules.warhead(&rules.bridge_warheads.c4_name) else {
            return true;
        };
        let warhead_ref = self.interner.intern(&warhead.id);
        let at = crate::sim::projectile::ProjectileCoord::new(location.x, location.y, location.z);
        let land = crate::sim::combat::detonation_anim::land_at(
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            at,
        );
        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut self.interner,
            &mut self.scenario_rng,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            &self.lightning_storm,
            rules,
            warhead,
            strength,
            land,
            at,
            at,
            false,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &self.effect_anims,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                effect,
            );
        }
        let chance_warhead = rules.warhead(self.interner.resolve(warhead_ref));
        if crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
            rules.phobos(),
            chance_warhead,
            &mut self.main_rng,
        ) {
            self.combat_light_requests
                .emit(crate::sim::combat::CombatLightRequest::Impact {
                    target_id: None,
                    damage: strength,
                    warhead_ref,
                    coord: crate::sim::projectile::ProjectileCoord::new(
                        center.x, center.y, center.z,
                    ),
                    force_create: false,
                    flags: 0,
                });
        }
        self.commit_direct_damage_receiver(
            rules,
            registry,
            crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                strength,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead_ref,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            ),
            effects,
        );
        true
    }

    /// `UnitClass::Per_Cell_Process @ 0x00739EC0`: the Unit's own arrival
    /// work, then the Foot body (`0x0073A4FB`, `0x0073B0A0`).
    pub(super) fn unit_per_cell_process(
        &mut self,
        id: u64,
        reason: PerCellReason,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        // 739ED3..739EE2: +1B8 (41BEA0) samples physical packed XY once,
        // before MCV/arrival callbacks. This is not the navigation/head cell.
        let Some((entry_cell, mcv_pending, mut pre_snapshot)) = self
            .substrate
            .entities
            .get_with_hot(id)
            .map(|(entity, hot)| {
                let status = hot.status();
                let entry_cell =
                    super::foot_path::coord_cell(position_world_coord(&entity.position));
                let mcv_pending =
                    !status.is_dying() && entity.seldom.mcv_deploy_pending.is_pending();
                let survives =
                    status.is_object_alive() && !status.in_limbo() && !entity.is_falling_down();
                let mission = hot.mission().effective().known();
                let has_contact = entity.seldom.radio_contacts.slot(0).is_some();
                let has_tether = entity.seldom.tether.partner().is_some();
                let type_ref = entity.type_ref();
                (
                    entry_cell,
                    mcv_pending,
                    (survives, mission, has_contact, has_tether, type_ref),
                )
            })
        else {
            return;
        };
        // Unit739EC0 invokes the MCV receiver before normal crush/Foot tail,
        // for reasons 2 and 0 only (`0x00739EDF..0x00739EEA`).
        if reason != PerCellReason::During && mcv_pending {
            crate::sim::mcv_deploy::per_cell_process(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                id,
                registry,
            );
            if !self.substrate.call_follow_ups.is_empty() {
                self.apply_call_follow_ups(rules, effects);
            }
            let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) else {
                return;
            };
            let status = hot.status();
            let survives =
                status.is_object_alive() && !status.in_limbo() && !entity.is_falling_down();
            if !survives {
                return;
            }
            pre_snapshot = (
                survives,
                hot.mission().effective().known(),
                entity.seldom.radio_contacts.slot(0).is_some(),
                entity.seldom.tether.partner().is_some(),
                entity.type_ref(),
            );
        } else if !pre_snapshot.0 {
            return;
        }
        let (_, mut mission, mut has_contact, mut has_tether, type_ref) = pre_snapshot;
        let ares = rules.ares_form();
        let mut pre_sight_mutated = false;
        // 0x0073A31F..0x0073A5EA, before the Ready/Commence below: a tethered
        // unit on Enter arriving north-adjacent to its dock sends DOCK_NOW.
        if reason == PerCellReason::Arrival {
            // Ares 3.0 1004C530 (hook 0x739F21): a small visceroid arriving
            // on the one it seeks merges into it and ends here.
            if ares {
                if ares_visceroid_merge(
                    &mut self.substrate,
                    &mut self.interner,
                    &self.house_alliances,
                    &mut self.houses,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    rules,
                ) {
                    if !self.substrate.call_follow_ups.is_empty() {
                        self.apply_call_follow_ups(rules, effects);
                    }
                    return;
                }
                if let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) {
                    mission = hot.mission().effective().known();
                    has_contact = entity.seldom.radio_contacts.slot(0).is_some();
                    has_tether = entity.seldom.tether.partner().is_some();
                } else {
                    return;
                }
            }
            // 0x00739F21..0x00739F59 come first: a `PoweredUnit=` type whose
            // house has no powered center goes offline off a building.
            if self
                .interner
                .object_type(type_ref, rules)
                .is_some_and(|object| object.powered_unit)
            {
                powered_unit_arrival(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.houses,
                    id,
                    rules,
                );
                if !self.substrate.call_follow_ups.is_empty() {
                    self.apply_call_follow_ups(rules, effects);
                    pre_sight_mutated = true;
                    if let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) {
                        mission = hot.mission().effective().known();
                        has_contact = entity.seldom.radio_contacts.slot(0).is_some();
                        has_tether = entity.seldom.tether.partner().is_some();
                    } else {
                        return;
                    }
                }
            }
            //739F7D..73A234: Eaten consumes the unit before docking, boarding
            //and the Foot sight/mission tail.
            if mission == Some(MissionType::Eaten)
                && self.foot_per_cell_eaten(id, rules, registry, effects)
            {
                return;
            }
            if mission == Some(MissionType::Enter)
                && self.unit_per_cell_absorber(id, rules, registry, effects)
            {
                return;
            }
            // The object-destination docking arm73A31F..A547 completes
            // Foot's tail and returns before the later factory clearance.
            if has_contact && matches!(mission, Some(MissionType::Enter | MissionType::Patrol)) {
                pre_sight_mutated = true;
                if self.unit_dock_now(id, rules, registry, effects) {
                    return;
                }
                if let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) {
                    mission = hot.mission().effective().known();
                    has_contact = entity.seldom.radio_contacts.slot(0).is_some();
                    has_tether = entity.seldom.tether.partner().is_some();
                } else {
                    return;
                }
            }
            // Unit73A5EA..73A7CF attaches at PerCell2, before clearance,
            // sight, Ready and Foot's tail. Drive4B20CD..4B2115 retires its
            // track before this callback.
            if mission == Some(MissionType::Enter)
                && has_contact
                && let Some(transport) = unit_per_cell_transport(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.interner,
                    id,
                    rules,
                )
            {
                self.unit_per_cell_board(
                    id,
                    transport,
                    crate::sim::passenger::BoardingArm::UnitTransport,
                    rules,
                    registry,
                    effects,
                );
                return;
            }
            if has_tether {
                pre_sight_mutated = true;
                self.unit_per_cell_factory_clearance(id, rules, registry, effects);
            }
        }
        // 0x0073AC52..0x0073ACAE: ReReveal then UpdateReveal and the
        // current-XYZ/cached-radius+3 Map567DA0 border, after clearance and
        // before Ready/Commence. Evidence: shroud_frontier_moving.json.
        // Not ported: Guard's map exit (`0x0073ABD6..0x0073AC4F`) returns
        // before them for a unit on Guard whose coordinates fail
        // `0x00568350` with +0x3D5 set (Team+0x82 latch, vt+0x3A0, UnInit).
        // UNREACHABLE: `0x00568350` tests the Size diamond (+0xF4/+0xF8)
        // that `MapClass::Resize` (`0x00565C10`) allocates cells over, so no
        // arrival in a real cell fails it.
        if reason == PerCellReason::Arrival
            && (!pre_sight_mutated || per_cell_owner_alive(&self.substrate.entities, id))
        {
            refresh_object_sight(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &self.reveal_viewers,
                &self.map.path_grid,
                self.map.resolved_terrain.as_ref(),
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                rules,
                0,
                effects,
            );
            refresh_object_sight_border(
                &self.substrate.entities,
                &self.session,
                &mut self.fog,
                &self.houses,
                &self.reveal_viewers,
                &self.map.resolved_terrain,
                id,
                UninitContext::new(rules),
            );
        }
        // Unit PerCell2 739EC0: after MCV retry, +6D1==0 admits
        // Ready(+200)73ACC2 -> Commence(+1EC)73ACD1, BEFORE full-cell
        // crush73B089 and Foot sensor/playfield tail73B0A0. The existing
        // miner.unload_active owns +6D1 (ctor7353FE, unload73DFDA).
        // This promotes only: it does not dispatch a mission handler or
        // repeat the object AI prefix. mission_host_promote retains its
        // documented unavailable locomotor/height fallback for other inputs.
        if reason == PerCellReason::Arrival {
            let post_sight = self.substrate.entities.get_with_hot(id).map(|(unit, hot)| {
                let queued = hot.mission().queued() != MissionId::NONE;
                let has_contact = unit.seldom.radio_contacts.slot(0).is_some();
                let stopped = super::motion_query::is_moving(unit) == Some(false);
                let is_miner = self
                    .interner
                    .object_type(unit.type_ref(), rules)
                    .is_some_and(|object| object.harvester || object.weeder);
                (queued, has_contact, stopped, is_miner)
            });
            let (mut post_mutated, mut has_contact, mut stopped, is_miner) = match post_sight {
                Some((queued, has_contact, stopped, is_miner)) => {
                    let mut mutated = false;
                    if queued
                        && !self
                            .substrate
                            .miners
                            .get(id)
                            .is_some_and(|miner| miner.unload_active())
                    {
                        self.mission_host_promote(id, self.session.binary_frame(), rules);
                        mutated = true;
                    }
                    (mutated, has_contact, stopped, is_miner)
                }
                None => (true, false, false, false),
            };
            // Firestorm 2.0 UnitClass::Per_Cell_Process 0x651890..0x651975 runs
            // the ice chain after its promotion: a heavy unit cracks or breaks
            // the ice it arrives on (docs/en/ts-ice.md).
            // Test composite: `Simulation::unit_arrival_ice`.
            if self
                .map
                .resolved_terrain
                .as_ref()
                .is_some_and(|terrain| terrain.ice_tiles().is_some())
                && let Some(ice) = unit_arrival_ice_start(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &mut self.scenario_rng,
                    &mut self.sound_events,
                    &mut self.map,
                    self.session.binary_frame(),
                    id,
                    rules,
                )
            {
                post_mutated = true;
                self.apply_call_follow_ups(rules, effects);
                if ice.broke() {
                    crate::sim::world::begin_ice_sinking(
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        id,
                    );
                    self.apply_call_follow_ups(rules, effects);
                }
                self.finish_explosion_ice(ice, rules, registry);
            }
            if post_mutated && let Some(unit) = self.substrate.entities.get(id) {
                has_contact = unit.seldom.radio_contacts.slot(0).is_some();
                stopped = super::motion_query::is_moving(unit) == Some(false);
            }
            // 0x0073ACD7..0x0073ADC4: a harvester (or weeder) off Enter/Unload
            // drops a refinery (weeder) contact at every track end.
            if is_miner && has_contact {
                crate::sim::miner::per_cell_release_dock_contact(
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    &self.ares_tunnels,
                    self.session.binary_frame(),
                    rules,
                    id,
                );
                stopped = self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|unit| super::motion_query::is_moving(unit) == Some(false));
            }
            // `0x0073AE1B..0x0073AFD3`: a stopped unit its own cell refuses
            // scatters on Enter; otherwise it blows itself up and returns before
            // the crush and the Foot body.
            if stopped && self.unit_per_cell_own_cell_refusal(id, rules, registry, effects) {
                return;
            }
        }
        // 73AFD4..73B06E is common to reasons0/2 and precedes the fresh
        // +1B8/full-cell crush query73B074 and the Foot continuation.
        if let Some(registry) = registry
            && let Some(terrain) = self.map.resolved_terrain.as_ref()
        {
            let needs_overlay_crush = if terrain
                .native_fixed_cell_index(entry_cell.0, entry_cell.1)
                .is_some()
            {
                let native = terrain.native_cell_identity(entry_cell);
                cell_overlay(Some(terrain), self.map.overlay_grid.as_ref(), native)
                    .overlay_id
                    .is_some()
            } else {
                true
            };
            if needs_overlay_crush {
                let crushed_walls = unit_per_cell_overlay_crush(
                    self.playfield_bounds(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.houses,
                    &mut self.map.zone_grid,
                    &mut self.map.path_grid,
                    &mut self.map.resolved_terrain,
                    self.map.bridge_state.as_ref(),
                    &mut self.map.overlay_grid,
                    &mut self.dirty_cells,
                    &self.super_weapons,
                    id,
                    entry_cell,
                    rules,
                    registry,
                    effects,
                );
                // Fix Original Gameplay Bugs: the crush (480CB0 at 73B056) has
                // no detach sweep, so whoever force-fires a crushed wall keeps
                // firing at the ground (Phobos 0x480EF6, 0x4808A9).
                if rules.detaches_destroyed_wall_targets() {
                    for (rx, ry) in crushed_walls {
                        self.stop_all_targeting_target(
                            crate::sim::combat::TargetKind::Cell(rx, ry),
                            rules,
                            effects,
                        );
                    }
                }
            }
        }
        let Some((crusher_slot, entity)) = self.substrate.entities.get_in_hot_slot(id) else {
            return;
        };
        let status = self.substrate.entities.status_at(crusher_slot);
        let at = (entity.position.rx(), entity.position.ry());
        // Crush_Or_Prescatter_Cell 0x7416A0(own cell, 0) (0x73B077..0x73B089)
        // reads the deck list when the cell has flag 0x100 and the Unit is
        // OnBridge (0x7416C1..0x741733; its four-levels-above test cannot hold
        // for the own cell). RESIDUAL: this follows OnBridge alone. Trigger: an
        // OnBridge Unit whose own cell lacks 0x100, which every bridge deck
        // cell carries; effect: deck occupants are crushed instead of ground
        // ones. No path that leaves OnBridge set off a deck cell is known.
        let layer = if status.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let mut alive_after_crush = status.is_object_alive();
        let initial_facts = self.substrate.entities.mover_facts_at(crusher_slot);
        let can_crush = super::bump_crush::CrushCapability::new(
            initial_facts.regular_crusher(),
            initial_facts.omni_crusher(),
        )
        .can_crush_units();
        let mut cursor = if can_crush || cfg!(feature = "unit-ai-split") {
            self.substrate
                .occupancy
                .get(at.0, at.1)
                .and_then(|list| list.first_on_layer(layer))
        } else {
            None
        };
        let mut crushed_unit = false;
        let mut ran_crush_kill = false;
        while let Some(victim) = cursor {
            // Save successor BEFORE lifecycle can remove the current object.
            cursor = self
                .substrate
                .occupancy
                .get(at.0, at.1)
                .and_then(|list| list.next_on_layer(layer, victim));
            if victim == id {
                continue;
            }
            let Some((crusher_slot, crusher)) = self.substrate.entities.get_in_hot_slot(id) else {
                return;
            };
            let crusher_mover_facts = self.substrate.entities.mover_facts_at(crusher_slot);
            let crusher_status = self.substrate.entities.status_at(crusher_slot);
            let coord = position_world_coord(&crusher.position);
            let capability = super::bump_crush::CrushCapability::new(
                crusher_mover_facts.regular_crusher(),
                crusher_mover_facts.omni_crusher(),
            );
            #[cfg(feature = "unit-ai-split")]
            crate::sim::world::per_cell_profile::count_crush_test();
            if !super::bump_crush::crushes(
                victim,
                &self.substrate.entities,
                id,
                &self.house_alliances,
                &self.interner,
                (coord.x, coord.y),
                capability,
                self.session.binary_frame(),
            ) {
                continue;
            }
            // `0x007418AA..0x007418DC`: the CrushSound plays at the
            // crusher's Location `[EDI+0x9C..0xA4]`.
            let crusher_location = super::ground_pose::object_location(
                crusher,
                crusher_status.on_bridge(),
                self.map.resolved_terrain.as_ref(),
            );
            // Wasm module `CrushAllowed` (veto): a refused victim stays, as
            // one `crushes` refuses does (`ext_modules::control`).
            if crate::sim::ext_modules::crush_allowed_ask(&self.trigger_runtime, id, victim)
                .is_some_and(|ask| self.decide(rules, ask).refuses())
            {
                continue;
            }
            ran_crush_kill = true;
            if ares {
                ares_crush_damage(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    id,
                    victim,
                    rules,
                );
                if !self.substrate.call_follow_ups.is_empty() {
                    self.apply_call_follow_ups(rules, effects);
                }
            }
            if let Some(entity) = self.substrate.entities.get(victim) {
                super::bump_crush::emit_crush_kill_sounds_at(
                    entity,
                    crusher_location,
                    rules,
                    &mut self.interner,
                    &mut self.sound_events,
                );
            }
            // The victim's vtable `+0x170` (`0x007418E5`): a Unit's
            // `0x00746D60` runs Death_Explosion (`0x00738680`), then
            // FreeAllMindControlCaptures (`0x00710460`), which is all the
            // other classes run. Releases finish before RecordKill can
            // dispatch the victim's Tags; later Foot UnInit finds no nodes.
            if self
                .substrate
                .entities
                .get(victim)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit)
            {
                crushed_unit = true;
                self.unit_death_explosion(rules, victim, &mut Vec::new(), registry, effects);
            }
            self.free_all_captures(victim, rules, registry, effects);
            // Wasm module `Crushed` on the victim, before its kill.
            self.raise_module_event(rules, effects, ModuleEvent::crushed(victim, id));
            // `UnitClass::Crush_Or_Prescatter_Cell @ 0x007416A0`: the
            // victim records its kill by the crusher (vtable `+0xE0`,
            // `0x007418F0`) and is UnInit (vtable `+0xF8`, `0x00741910`),
            // with no Health store.
            self.record_the_kill(
                victim,
                crate::sim::combat::KillSource::Techno(Some(id)),
                crate::sim::combat::KillCallback::Terminal,
                UninitContext::new(rules).with_effects(effects),
            );
            self.uninit_with_context(victim, UninitContext::new(rules).with_effects(effects));
        }
        // The loop's tail (`0x00741925..0x00741954`): any crush uncloaks the
        // crusher (vtable `+0x45C`, argument 0; no stock crusher cloaks),
        // and crushing a Unit tilts a level crusher forwards.
        let unit_tilt = if crushed_unit {
            let object = self
                .substrate
                .entities
                .get(id)
                .and_then(|crusher| self.interner.object_type(crusher.type_ref(), rules));
            match object {
                Some(object) => {
                    let rate = crate::util::native_x87::NativeF32Bits::from_bits(
                        object
                            .crush_forward_tilt_per_frame(rules, false, false)
                            .to_bits(),
                    );
                    if rules.phobos() {
                        //741941's Phobos gate replaces the stock conditional
                        //with an unconditional rate write; a false key skips
                        //the tail entirely.
                        object
                            .tilts_when_crushes_vehicles(rules)
                            .then_some((rate, true))
                    } else {
                        //Without Phobos the tail is the stock FCOMP: it writes
                        //only from zero/NaN, independent of TiltsWhenCrushes.
                        Some((rate, false))
                    }
                }
                //No type means no Phobos key; keep the stock tail.
                None if !rules.phobos() => Some((
                    crate::util::native_x87::NativeF32Bits::from_bits(0xbd4c_cccd),
                    false,
                )),
                None => None,
            }
        } else {
            None
        };
        if let Some((rate, force)) = unit_tilt
            && let Some(crusher) = self.substrate.entities.get_mut(id)
        {
            crusher.rocking_mut().tilt_after_unit_crush(rate, force);
        }
        if ran_crush_kill {
            alive_after_crush = per_cell_owner_alive(&self.substrate.entities, id);
        }
        // 0x0073B08F tests only IsAlive (`+0x90`) before the Foot body.
        if alive_after_crush {
            self.foot_per_cell_process(id, reason, rules, registry, effects);
        }
    }
}

/// Ares UnitClass_CrushCell_CrushDamage (Ares.dll 1004BCE0, hook
/// 0x7418AA), ahead of the CrushSound: the crusher receives the victim
/// type's `CrushDamage` for the victim's rank with its
/// `CrushDamage.Warhead`, else `[CombatDamage] C4Warhead`, as
/// `ReceiveDamage(&damage, 0, warhead, null, false, false, null)`, left for
/// the world caller ([`DamageNote`]). A zero damage or a null warhead deals
/// none.
fn ares_crush_damage(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    crusher: u64,
    victim: u64,
    rules: &RuleSet,
) {
    use crate::sim::combat::veterancy::VeterancyRank;
    let Some(entity) = entities.get(victim) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let rank = match entity.veterancy.rank_kind() {
        VeterancyRank::Rookie => 0,
        VeterancyRank::Veteran => 1,
        VeterancyRank::Elite => 2,
    };
    let (damage, warhead) = object.techno_combat().combat().crush_damage(rank);
    let warhead = warhead.unwrap_or(Some(rules.bridge_warheads.c4_name.as_str()));
    let Some(warhead) = warhead.filter(|name| !name.is_empty() && damage != 0) else {
        return;
    };
    let warhead_ref = interner.intern(warhead);
    let receiver = crate::sim::combat::EntityDamageEvent::direct_receiver(
        crusher,
        damage,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        warhead_ref,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    call_follow_ups.damage(DamageNote::Object(receiver));
}

/// Unit73AFD4..73B06E. The Cell is selected from the entry sample;
/// Sound73B04D separately samples the actor's current raw XYZ (+48).
/// Controls: unit_per_cell_overlay.json and anytown_damage/fence_driveover.json.
/// Returns the wall cells the crush destroyed.
fn unit_per_cell_overlay_crush(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    dirty_cells: &mut DirtyCells,
    super_weapons: &SuperWeapons,
    id: u64,
    entry_cell: (i16, i16),
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    effects: &mut FrameEffects<'_>,
) -> Vec<(u16, u16)> {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::overlay_grid::WallPointerTarget;

    let Some(terrain) = resolved_terrain.as_ref() else {
        return Vec::new();
    };
    let cell = terrain.native_cell_identity(entry_cell);
    let Some(actor) = entities.get(id) else {
        return Vec::new();
    };
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return Vec::new();
    };
    if !crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), object) {
        return Vec::new();
    }
    let Some(flags) = cell_overlay(resolved_terrain.as_ref(), overlay_grid.as_ref(), cell)
        .overlay_id
        .and_then(|id| registry.flags(id))
    else {
        return Vec::new();
    };
    if !(flags.crushable || (flags.wall && object.movement_zone == MovementZone::CrusherAll)) {
        return Vec::new();
    }
    let target = WallPointerTarget::from_cell(terrain, cell);
    if let Some(sound) = flags.crush_sound.as_ref() {
        sounds.emit(crate::sim::world::SimSoundEvent::wall_crushed(
            rules.sound_name(sound),
            &actor.position,
        ));
        //7509E0 completes before480CB0. The existing process owner may
        //draw Main RNG during cue admission/playback; queuing alone would
        //defer it across this native boundary.
        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    resolved_terrain.as_ref(),
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
    let destroyed = apply_wall_damage(
        playfield_bounds,
        crate::sim::cell_kernel::WallBuildings {
            occupancy,
            entities,
            interner,
            rules,
        },
        &mut *rng,
        &mut *zone_grid_slot,
        &mut *path_grid_slot,
        &mut *resolved_terrain,
        bridge_state,
        &mut *overlay_grid,
        &mut *dirty_cells,
        target,
        -1,
        registry,
    );
    //73B05B adds the extra unconditionally in stock; Phobos lets
    //TiltsWhenCrushes.Overlays suppress it. The base 4B19F7/6A108D write is
    //gated by the same key in track_host, before this per-cell tail.
    let overlay_extra_enabled = !rules.phobos() || object.tilts_when_crushes_overlays(rules);
    let overlay_extra = crate::util::native_x87::NativeF32Bits::from_bits(
        object.crush_overlay_extra_forward_tilt(rules).to_bits(),
    );
    if let Some(actor) = entities.get_mut(id) {
        if overlay_extra_enabled {
            actor
                .rocking_mut()
                .recoil_after_overlay_crush(overlay_extra);
        }
        //73B067 clears Foot+6B5 after the damage call, even when the
        //Cell refuses a non-Wall overlay. TiltsWhenCrushes is not a gate.
        actor.foot_speed.clear_crush_slowdown();
    }
    destroyed
}

impl Simulation {
    /// Unit739EC0's tethered arrival chapter73A7D2..73ABD0, before its
    /// Ready/Commence checkpoint. A computer House's unit from a war factory
    /// takes its post ([`unit_factory_post`]); the other continuation
    /// calls the existing archive destination, FootStop4DF0D0 and
    /// UnitScatter743A50 owners. Every arm ends in the building Scatter tail
    /// ([`Self::unit_per_cell_building_scatter`]).
    /// Source: anytown_damage/unit_unlimbo radio receipt and original Unit
    /// listing; the composed factory-Unload control binds the null-NavCom arm.
    fn unit_per_cell_factory_clearance(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some((unit, hot)) = self.substrate.entities.get_with_hot(id) else {
            return;
        };
        if unit.seldom.tether.partner().is_none() {
            return;
        }
        let nav_com = unit.navigation.nav_com();
        let nav_techno = match nav_com {
            Some(NavTargetRef::Object { id }) => {
                crate::sim::radio::as_techno(&self.substrate.entities, id)
            }
            _ => None,
        };
        let mission = hot.mission().effective().known();
        if mission == Some(MissionType::Enter)
            && (nav_techno.is_none() || nav_techno == unit.seldom.radio_contacts.slot(0))
        {
            return;
        }
        if mission == Some(MissionType::Unload) {
            return;
        }
        let position = position_world_coord(&unit.position);
        //73A859..73A889 uses signed truncation toward zero, then compares
        // the packed Cell words. Navigation's route/final goal is not read.
        let cell = (
            (position.x / 256) as i16 as u16,
            (position.y / 256) as i16 as u16,
        );
        let at_destination =
            nav_com.is_none() || nav_com == Some(NavTargetRef::cell(cell.0, cell.1));
        //Map565730 -> Cell47C520 walks only the first ground Building.
        // RESIDUAL: ScenarioActiveA8E9A0=false loading/termination and shared
        // Dummy Cell identities have no full active-map boundary here. This
        // receiver covers the ordinary retained real Cell in an active frame.
        let building =
            self.substrate
                .occupancy
                .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground);
        if building.is_some() && !at_destination {
            return;
        }
        //73A8CF saves Contact0 before the synchronous transmit73A93D. The
        // radio8 owner can clear the live slot and both tether bytes inside it.
        let contact = unit.seldom.radio_contacts.slot(0);
        if !at_destination
            && contact.is_some_and(|contact| self.is_weapons_factory(contact, rules))
            && self.substrate.occupancy.first_building_on_layer(
                cell.0,
                cell.1,
                MovementLayer::Ground,
            ) == contact
        {
            return;
        }
        let reply = crate::sim::radio::transmit_to_contact(
            self,
            id,
            crate::sim::radio::RadioMessage::RequestClearance,
            rules,
            effects,
        );
        if reply != crate::sim::radio::RadioResponse::Queued {
            // `0x0073AAF7..0x0073AB66` takes every other reply, including 0
            // with no contact. Only a refinery and a non-naval war factory
            // tether a Unit (radio 0x18, `0x0043CACE`, `0x004445E3`); the war
            // factory answers 0x17, the refinery 1 (`0x0043CE18`'s
            // fallthrough, after Techno `0x006F4C29` untethered the miner).
            // Reply 0xA and every other Unit reach only the building tail.
            // Type, archive (+0x218) and NavCom are re-read after radio 8.
            if reply != crate::sim::radio::RadioResponse::Negatory
                && let Some(unit) = self.substrate.entities.get(id)
                && self
                    .object_type(unit.type_ref(), rules)
                    .is_some_and(|object| object.harvester || object.weeder)
            {
                if let Some(archive) = unit.archive_target() {
                    // The ore Cell archived when the miner filled up
                    // (`0x0073E9E4..0x0073EA7B`): Queue_Mission(Harvest, 0)
                    // (vt+0x1E8, `0x0073AB29`), Set_Destination(archive, 1)
                    // (vt+0x480, `0x0073AB3D`), Set_ArchiveTarget(NULL)
                    // (`0x0070C610`, `0x0073AB47`).
                    let _ = self.mission_queue_exact(
                        id,
                        MissionId::from_known(MissionType::Harvest),
                        0,
                        self.session.binary_frame(),
                        &LiveReadyInputProvider { rules },
                    );
                    self.set_unit_destination(
                        id,
                        NavTargetRef::from(archive),
                        rules,
                        true,
                        effects,
                    );
                    if let Some(unit) = self.substrate.entities.get_mut(id) {
                        unit.set_archive_target(None);
                    }
                } else if unit.navigation.nav_com().is_none() {
                    // `0x0073AB4E..0x0073AB66`: vt+0x174(&0xB1CFE8, 1, 0).
                    let _ = self.scatter(
                        id,
                        None,
                        super::scatter::ScatterFlags::new(true, false),
                        rules,
                        registry,
                        effects,
                    );
                }
            }
            unit_per_cell_building_scatter(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                id,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        }
        let Some(unit) = self.substrate.entities.get(id) else {
            return;
        };
        let nav_com = unit.navigation.nav_com();
        if nav_com.is_some() && nav_com != Some(NavTargetRef::cell(cell.0, cell.1)) {
            //73A94C..73A987 re-reads NavCom after synchronous clearance.
            // Abstract+14 mask1 is Techno: ask that object to dock, ignore
            // its reply, then reach the shared building Scatter tail.
            if let Some(NavTargetRef::Object { id: target }) = nav_com
                && let Some(target) = crate::sim::radio::as_techno(&self.substrate.entities, target)
            {
                crate::sim::radio::transmit(
                    self,
                    id,
                    target,
                    crate::sim::radio::RadioMessage::CanDock,
                    crate::sim::radio::RadioPayload::default(),
                    rules,
                    effects,
                );
            }
            unit_per_cell_building_scatter(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                id,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        }
        let Some(object) = self.object_type(unit.type_ref(), rules) else {
            return;
        };
        if object.harvester || object.weeder {
            // Type+E0E/E0F at73A9AE/73A9C2 select73AAE6. PUSH1/PUSH0xA
            // at73AAE9/73AAEB calls Queue_Mission(+1E8) at73AAEF, after
            // radio8's reciprocal cleanup and before the later Ready call.
            // Live readiness owns whether this queues or Commences Harvest;
            // the existing miner mission handler owns subsequent resource work.
            let _ = self.mission_queue_exact(
                id,
                MissionId::from_known(MissionType::Harvest),
                1,
                self.session.binary_frame(),
                &LiveReadyInputProvider { rules },
            );
        } else if self.substrate.slave_managers.get(id).is_some() {
            //73A9CA..73A9D9: a Slave Miner's manager (+2D8) starts its hunt
            // (6B0CC0) in place of the rally or post.
            begin_slave_hunt(&mut self.substrate, id);
            self.apply_call_follow_ups(rules, effects);
        } else {
            // A missing House cannot stand in for Human50B730.
            let Some(human) = self
                .houses
                .get(&unit.owner())
                .map(|house| house.is_controlled_by_human(self.session.rule_policy()))
            else {
                return;
            };
            if !human && contact.is_some_and(|contact| self.is_weapons_factory(contact, rules)) {
                let owner = unit.owner();
                unit_factory_post(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.scenario_rng,
                    &self.houses,
                    self.map.zone_grid.as_ref(),
                    self.map.path_grid.as_deref(),
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    id,
                    owner,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            } else if let Some(archive) = unit.archive_target().filter(|archive| {
                Some(*archive) != nav_com.map(crate::sim::combat::TargetKind::from)
            }) {
                self.set_unit_destination(id, NavTargetRef::from(archive), rules, true, effects);
            } else {
                if let Some(unit) = self.substrate.entities.get_mut(id) {
                    unit.navigation.stop_moving();
                }
                //73AAC8..73AADB: no QueueMission, Process or EnterIdle. Unit's
                // null Scatter receiver cannot produce the Infantry error path.
                let _ = self.scatter(
                    id,
                    None,
                    super::scatter::ScatterFlags::new(true, false),
                    rules,
                    registry,
                    effects,
                );
            }
        }
        unit_per_cell_building_scatter(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            id,
        );
        self.apply_call_follow_ups(rules, effects);
    }
}

/// `0x0073AB6C..0x0073ABD0`, where every arm of the clearance above
/// ends: a Unit still on a Building (Map565730 -> Cell47C520, the first
/// ground Building of its Location's Cell) with no NavCom, an empty
/// navigation list (`+0x5BC`) and an empty NavQueue (`+0x598`) scatters
/// (vt+0x174(NULL, 1, 1)).
///
/// A war factory clears its product on its own foundation (location
/// +(4,1), where the exit track ends) with a null NavCom. So a harvester
/// or Slave Miner leaving it scatters here, and so does a computer
/// product whose post is the zero Cell. A post or a rally sets a NavCom,
/// and an order given during the exit is listed
/// ([`crate::sim::movement::track_path::unit_factory_exit_arm`]); either
/// skips this call. A human product without a rally has already scattered
/// (NULL, 1, 0), so this call, with no-kidding set, only retries when that
/// one set no NavCom. The Scatter is the clearance's last act: left for
/// its caller ([`crate::sim::world::CallFollowUp::Scatter`]), which makes
/// it when its call returns.
fn unit_per_cell_building_scatter(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
) {
    let Some(unit) = entities.get(id) else {
        return;
    };
    let position = position_world_coord(&unit.position);
    let cell = (
        (position.x / 256) as i16 as u16,
        (position.y / 256) as i16 as u16,
    );
    let on_building = occupancy
        .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
        .is_some();
    if on_building
        && unit.navigation.nav_com().is_none()
        && unit.navigation.nav_list().is_empty()
        && unit.navigation.nav_queue().is_empty()
    {
        call_follow_ups.scatter(id, None, super::scatter::ScatterFlags::new(true, true));
    }
}

/// `0x0073AA0D..0x0073AA9C`: a computer House's unit cleared by its war
/// factory takes a post near its base, House500200 (`0x0073AA19`,
/// [`house_return_cell`], two Scenario draws). The post queues Move
/// (`0x0073AA48`), becomes the destination (vt+0x480, `0x0073AA65`), the
/// mission Commences (vt+0x1EC, `0x0073AA70`), the post is archived
/// (`0x0070C610`, `0x0073AA88`) and AreaGuard is queued (`0x0073AA96`).
/// With no post (the packed zero Cell at `0x00B1CFB8`, which only the
/// static initializer `0x00735320` writes) the archive clears
/// (`0x0073AB43`). The destination, Commence, archive and AreaGuard
/// queue are left for the caller in that order
/// ([`crate::sim::world::CallFollowUp::UnitDestination`],
/// [`crate::sim::world::CallFollowUp::Commence`],
/// [`crate::sim::world::CallFollowUp::ArchiveTarget`],
/// [`crate::sim::world::CallFollowUp::QueueMission`]), which makes them
/// when its call returns.
///
/// A product reaches this on the factory's Move with nothing queued, so
/// the Queue and Commence of Move change nothing. The Ready/Commence that
/// follows (`0x0073ACC2`, `0x0073ACD1`) then commences AreaGuard at once:
/// Drive emptied HeadTo before this arrival call (`0x004B21ED..
/// 0x004B2204`) and Move_To writes only the destination, so the unit is
/// not moving (native trace: `spatial_oracle/anytown_damage/
/// unit_unlimbo.json`, `factory_unload_rows[0]`, Ready 1 at `0x0073ACC2`).
/// Whether a Hover or Jumpjet product is moving at its arrival call is
/// not established; if it is, Is_Ready_To_Commence's moving defer
/// (`0x007442C2..0x00744327`) holds the AreaGuard until it stops.
fn unit_factory_post(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    let Some(post) = house_return_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &*entities,
        terrain_objects,
        &mut *rng,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        owner,
        id,
        rules.ra2(),
    ) else {
        if let Some(unit) = entities.get_mut(id) {
            unit.set_archive_target(None);
        }
        return;
    };
    let now = binary_frame;
    let readiness = LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        occupancy,
        &mut *entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(MissionType::Move),
        0,
        now,
        &readiness,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::UnitDestination {
        id,
        target: NavTargetRef::cell(post.0, post.1),
        clear_queue: true,
    });
    call_follow_ups.push(crate::sim::world::CallFollowUp::Commence { id });
    call_follow_ups.push(crate::sim::world::CallFollowUp::ArchiveTarget {
        id,
        target: Some(crate::sim::combat::TargetKind::Cell(post.0, post.1)),
    });
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission: MissionType::AreaGuard,
        commence: false,
    });
}

impl Simulation {
    /// `InfantryClass::Per_Cell_Process @ 0x00519630`: for reason 2 its
    /// occupier arm (`0x00519675..0x00519739`,
    /// [`Self::infantry_per_cell_occupy`]), building receiver (an Engineer's,
    /// or a spy's infiltration, `0x00519948..0x0051A06E`), Enter arm
    /// (`0x0051A0D4..0x0051A4BF`, [`Self::infantry_per_cell_enter`]), C4 plant
    /// (`0x0051A4BF..0x0051A664`, [`Self::infantry_per_cell_c4`]) or C4 cell
    /// arm (`0x0051A667..0x0051A7F2`), tethered
    /// radio8 release and full-cell scatter (`0x0051A7F8..0x0051A886`), the
    /// idle entry and Commence (`0x0051A88B..0x0051A8C5`,
    /// [`infantry_per_cell_idle_commence`]), then the Foot body for a
    /// live owner (`0x0051A9EB` tests only IsAlive, `+0x90`). Each arm asks
    /// for its own missions, so their order among themselves is native.
    ///
    /// The Enter arm runs before C4 and the Teleport caller's NULL
    /// destination, despite warp-in.
    /// Eaten51973C runs after the occupier arm and before ordinary Capture.
    /// RESIDUALS:
    /// - the NavCom arm of Capture, Area Guard and Patrol (`0x00519979..
    ///   0x00519B14`) is not dispatched from here. It admits only a NavCom
    ///   Building whose vt+0x80 (`0x00457620`) answers
    ///   `BuildingTypeClass::Is1x1WithUndeploy` (`0x00465D40`:
    ///   `UndeploysInto=` and a 1x1 foundation). DORMANT: retail sets
    ///   `UndeploysInto=` only on the 4x4 Construction Yards and the 2x2
    ///   YAREFN, so the arm falls through to the building receiver. With such
    ///   a type, an infantryman in its cell would take it over (tag event,
    ///   Detach_All, ChangeOwner `0x00519A27` with announce=1, so
    ///   `announce_building_capture`, Techno `+0x338`, GotHijacked)
    ///   and one stopped short would re-issue Set_Destination(NavCom)
    ///   (`0x00519AFA`), with early returns that skip the reveal
    ///   (`0x0051A8D7`).
    fn infantry_per_cell_process(
        &mut self,
        id: u64,
        reason: PerCellReason,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        // 0x0051965F: the cell of Location at entry, which the full-cell
        // scatter below reads after every earlier arm.
        let Some((entry_cell, effective_mission, current_mission, mut has_tether)) = self
            .substrate
            .entities
            .get_with_hot(id)
            .map(|(entity, hot)| {
                let at = position_world_coord(&entity.position);
                let cell = ((at.x / 256) as i16 as u16, (at.y / 256) as i16 as u16);
                (
                    cell,
                    hot.mission().effective().known(),
                    hot.mission().current().known(),
                    entity.seldom.tether.partner().is_some(),
                )
            })
        else {
            return Ok(false);
        };
        let entry_cell = Some(entry_cell);
        if rules.ares_form()
            && reason == PerCellReason::Arrival
            && current_mission == Some(MissionType::Capture)
        {
            //519675 ->10049820: Capture only; exact NavCom equality with
            //the first Unit, then Aircraft, then vehicle-like Building.
            let capture_target =
                self.substrate
                    .entities
                    .get_with_hot(id)
                    .and_then(|(actor, actor_hot)| {
                        let actor_status = actor_hot.status();
                        if actor_hot.mission().current().known() != Some(MissionType::Capture) {
                            return None;
                        }
                        let NavTargetRef::Object { id: target } = actor.navigation.nav_com()?
                        else {
                            return None;
                        };
                        let layer = if actor_status.on_bridge() {
                            MovementLayer::Bridge
                        } else {
                            MovementLayer::Ground
                        };
                        let candidate = enter_candidate(
                            &self.substrate.occupancy,
                            &self.substrate.entities,
                            entry_cell?,
                            layer,
                            true,
                        )?;
                        if candidate != target {
                            return None;
                        }
                        let entity = self.substrate.entities.get(candidate)?;
                        if entity.category() == EntityCategory::Structure
                            && !entity_object_type(&self.interner, entity, rules)
                                .is_some_and(|ty| ty.is_1x1_with_undeploy())
                        {
                            return None;
                        }
                        Some(target)
                    });
            if let Some(target) = capture_target {
                let outcome = self
                    .ares_capture_vehicle(id, target, rules, registry, effects)
                    .map_err(|cause| {
                        FrameAdvanceError::new(
                            self.session.tick(),
                            self.session.binary_frame(),
                            id,
                            cause,
                        )
                    })?;
                if outcome.consumed {
                    //True joins ORIGINAL51A010: the actor's own event48 then
                    //UnInit. The separate AI hook raises no actor event48.
                    let mut context = UninitContext::new(rules).with_effects(effects);
                    self.dispatch_object_tag_event(id, 48, Some(id), None, context.reborrow());
                    self.uninit_with_context(id, context);
                }
                return Ok(outcome.bridge_state_changed);
            }
        }
        let mut special_arm_ran = false;
        if reason == PerCellReason::Arrival && effective_mission == Some(MissionType::Capture) {
            special_arm_ran = true;
            if self.infantry_per_cell_occupy(id, rules, registry, effects)? {
                return Ok(false);
            }
        }
        if reason == PerCellReason::Arrival
            && (special_arm_ran || effective_mission == Some(MissionType::Eaten))
        {
            special_arm_ran = true;
            if self.foot_per_cell_eaten(id, rules, registry, effects) {
                return Ok(false);
            }
        }
        let entry = if reason == PerCellReason::Arrival
            && (special_arm_ran
                || matches!(
                    effective_mission,
                    Some(MissionType::Capture | MissionType::AreaGuard | MissionType::Patrol)
                )) {
            special_arm_ran = true;
            self.infantry_per_cell_building_entry(id, rules, registry, effects)?
        } else {
            Default::default()
        };
        if !entry.return_before_foot {
            // Teleport71971C calls here after setting warp-in, before its
            // NULL destination.
            if reason == PerCellReason::Arrival
                && (special_arm_ran || effective_mission == Some(MissionType::Enter))
            {
                special_arm_ran = true;
                if let Some(changed) = self.infantry_per_cell_enter(id, rules, registry, effects)? {
                    return Ok(entry.bridge_state_changed || changed);
                }
            }
            //51A4BF follows the Enter arm and precedes radio8 release.
            let c4 = if reason == PerCellReason::Arrival
                && (special_arm_ran || effective_mission == Some(MissionType::Sabotage))
            {
                special_arm_ran = true;
                self.infantry_per_cell_c4(id, rules, registry, effects)?
            } else {
                Default::default()
            };
            let bridge_state_changed = entry.bridge_state_changed || c4.bridge_state_changed;
            if c4.returns {
                return Ok(bridge_state_changed);
            }
            if special_arm_ran {
                has_tether = self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|entity| entity.seldom.tether.partner().is_some());
            }
            //51A7F8 reads the live Techno+418 after earlier arrival receivers;
            //51A80C sends literal8 through Contacts[0], not DOCK_NOW0x15.
            //No new alive gate precedes it;51A9EB gates only the Foot tail.
            //P2 human GAPILE output observes the original nested25/3 release,
            //with all three RNG streams unchanged by this transaction.
            if reason == PerCellReason::Arrival && has_tether {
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
                    id,
                    RadioMessage::RequestClearance,
                    rules,
                );
                // 0x0051A812..0x0051A84A: a type with two or more
                // VoiceComment sounds plays the second at the arrival's
                // Location (PlayAt7509E0, no owner gate or draw).
                if let Some(event) =
                    self.substrate
                        .entities
                        .get_with_status(id)
                        .and_then(|(actor, status)| {
                            let object = self.object_type(actor.type_ref(), rules)?;
                            Some(SimSoundEvent::voc_at_location(
                                rules.sound_name(object.voice_comment.get(1)?),
                                actor,
                                status.on_bridge(),
                                self.map.resolved_terrain.as_ref(),
                            ))
                        })
                {
                    self.sound_events.emit(event);
                    effects.flush_sound(|| self.client_world(), rules);
                }
                if let Some(cell) = entry_cell {
                    infantry_full_cell_scatter(
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        id,
                        cell,
                        rules,
                    );
                    if !self.substrate.call_follow_ups.is_empty() {
                        self.apply_call_follow_ups(rules, effects);
                    }
                }
            }
            if reason == PerCellReason::Arrival {
                infantry_per_cell_idle_commence(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    self.session.binary_frame(),
                    id,
                );
                if !self.substrate.call_follow_ups.is_empty() {
                    self.apply_call_follow_ups(rules, effects);
                }
            }
            // 0x0051A8CB..0x0051A925: ReReveal, UpdateReveal and the
            // current-XYZ/cached-radius+3 Map567DA0 border, before the water
            // and rock check.
            if reason == PerCellReason::Arrival
                && per_cell_owner_alive(&self.substrate.entities, id)
            {
                refresh_object_sight(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.houses,
                    &self.reveal_viewers,
                    &self.map.path_grid,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    id,
                    rules,
                    0,
                    effects,
                );
                refresh_object_sight_border(
                    &self.substrate.entities,
                    &self.session,
                    &mut self.fog,
                    &self.houses,
                    &self.reveal_viewers,
                    &self.map.resolved_terrain,
                    id,
                    UninitContext::new(rules),
                );
            }
            let mut alive_for_foot = true;
            if reason == PerCellReason::Arrival {
                let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
                    return Ok(bridge_state_changed);
                };
                if !status.is_object_alive() {
                    return Ok(bridge_state_changed);
                }
                if super::motion_query::is_moving(entity) != Some(true)
                    && infantry_arrival_drowns(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        self.map.resolved_terrain.as_ref(),
                        id,
                        rules,
                    )
                {
                    if !self.substrate.call_follow_ups.is_empty() {
                        self.apply_call_follow_ups(rules, effects);
                    }
                    return Ok(bridge_state_changed);
                }
            } else {
                alive_for_foot = per_cell_owner_alive(&self.substrate.entities, id);
            }
            if alive_for_foot {
                self.foot_per_cell_process(id, reason, rules, registry, effects);
            }
            return Ok(bridge_state_changed);
        }
        Ok(entry.bridge_state_changed)
    }
}

/// `0x0051A84F..0x0051A886`, inside the tether gate after radio 8: when
/// all three infantry spots of the entry `cell` are taken (the deck byte
/// `+0x128` on a bridge, else the ground byte `+0x124`; `& 0x1C ==
/// 0x1C`), `CellClass::Scatter_Objects(null, 1, 1, OnBridge)`
/// (`0x00481670`, [`Self::scatter_cell_objects`]) scatters that list. A
/// Walk arriver's raw spot counts (FindSubCellDest re-marks it,
/// `0x0075BE18`), but he is lifted from the list until his Mark after
/// this call, so only the men already there scatter. A barracks product
/// is tethered until its first arrival, so the third man reaching a door
/// cell clears it. Each admitted infantryman takes his own Scenario draw
/// in Scatter's null arm. The Scatters are left for the caller, which
/// makes them when its call returns.
fn infantry_full_cell_scatter(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell: (u16, u16),
    rules: &RuleSet,
) {
    let Some(status) = entities.status(id) else {
        return;
    };
    let layer = if status.on_bridge() {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let key = resolved_terrain.map_or(
        crate::sim::occupancy::RawCellKey::Real(cell.0, cell.1),
        |terrain| {
            crate::sim::occupancy::RawCellKey::from_native(
                terrain,
                terrain.native_cell_identity((cell.0 as i16, cell.1 as i16)),
            )
        },
    );
    if raw_occupation.bits_at(key, layer) & 0x1C != 0x1C {
        return;
    }
    scatter_cell_objects(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        cell,
        layer,
        None,
        super::ScatterFlags::new(true, true),
        rules,
    );
}

/// `0x0051A88B..0x0051A8C5`, for every arrival that reaches it: with no
/// queued mission (`+0xB4`), NavCom, Target or radio contact
/// (`RadioClass::In_Radio_Contact @ 0x0065AE30`), `Enter_Idle_Mode(0, 1)`
/// ([`Simulation::infantry_enter_idle_mode`], whose second argument only
/// gates the Formation arm); then `MissionClass::Commence @ 0x005B3570`
/// (vt+0x1EC) with no Ready_To_Commence, so whatever is queued becomes
/// current at the arrival, before the next AI's Ready check
/// (`0x0051BC51`). An idle entry is left for the caller with the Commence
/// behind it ([`crate::sim::world::CallFollowUp::Idle`],
/// [`crate::sim::world::CallFollowUp::Commence`]), which makes them when its
/// call returns; without one, the Commence is made here.
fn infantry_per_cell_idle_commence(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    binary_frame: u32,
    id: u64,
) {
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return;
    };
    let queued = hot.mission().queued();
    let idle = queued == MissionId::NONE
        && entity.navigation.nav_com().is_none()
        && hot.attack_target().target().is_none()
        && entity.seldom.radio_contacts.is_empty();
    if idle {
        call_follow_ups.idle(id);
        call_follow_ups.push(crate::sim::world::CallFollowUp::Commence { id });
    } else if queued != MissionId::NONE
        && let Some((entity, mut hot)) = entities.hot_slot_mut(id)
    {
        let _ = crate::sim::mission::authority::commence_entity_mission(
            entity,
            hot.mission_mut(),
            binary_frame,
        );
    }
}

/// What an Enter arrival finds in a cell: the first Building of its
/// ground list (`0x0047C520`), else the first Aircraft (`0x0047EBF0`) or
/// Unit (`0x0047EBA0`) of `layer`'s list, in that order; a
/// `VehicleThief=` infantryman looks for the Unit first and the Building
/// last (Infantry `0x0051A0D4..0x0051A184` and `0x0051A1BB..0x0051A219`,
/// Unit `0x0073A5EA..0x0073A63A`).
fn enter_candidate(
    occupancy_grid: &OccupancyGrid,
    entity_store: &EntityStore,
    (rx, ry): (u16, u16),
    layer: MovementLayer,
    vehicle_thief: bool,
) -> Option<u64> {
    let occupancy = occupancy_grid;
    let entities = entity_store;
    let building = || occupancy.first_building_on_layer(rx, ry, MovementLayer::Ground);
    let aircraft =
        || occupancy.first_category_on_layer(rx, ry, layer, EntityCategory::Aircraft, entities);
    let unit = || occupancy.first_category_on_layer(rx, ry, layer, EntityCategory::Unit, entities);
    if vehicle_thief {
        unit().or_else(aircraft).or_else(building)
    } else {
        building().or_else(aircraft).or_else(unit)
    }
}

impl Simulation {
    /// The Enter arm of `InfantryClass::Per_Cell_Process`
    /// (`0x0051A0D4..0x0051A4BF`). On Enter (Get_Mission), what he finds in
    /// his own cell ([`Self::enter_candidate`], his OnBridge `+0x8C` naming
    /// the list) is entered when it is his NavCom or his Target (`+0x2B4`),
    /// or what a Cell NavCom holds, looked up on the bridge lists
    /// (`0x0051A186..0x0051A252`). Its Tag hears event 1 with him
    /// (`0x0051A258..0x0051A26A`). Then:
    /// - a Building that is also the first Building of his cell is sent
    ///   DOCK_NOW through his first contact, and ROGER takes him in
    ///   (`0x0051A27F..0x0051A39D`);
    /// - anything else that shares his cell (GetMapCoords, vt+0x1B8) and is
    ///   his NavCom is asked CAN_LOAD: ROGER takes him aboard
    ///   (`0x0051A3A0..0x0051A485`); any other answer drops his destination,
    ///   queues Guard and scatters him (`0x0051A488..0x0051A4BC`).
    ///
    /// Answers `Some(bridge changed)` when the arm returned before C4 and
    /// Foot's tail, `None` when the visit carries on. The Tag event can run
    /// trigger actions; nothing here draws RNG but the refusal's Scatter.
    fn infantry_per_cell_enter(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<Option<bool>, FrameAdvanceError> {
        use crate::sim::passenger::{BoardingArm, board_passenger};
        use crate::sim::radio::RadioResponse;
        let Some((infantry, hot)) = self.substrate.entities.get_with_hot(id) else {
            return Ok(None);
        };
        let status = hot.status();
        if hot.mission().effective() != MissionId::from_known(MissionType::Enter) {
            return Ok(None);
        }
        let vehicle_thief = self
            .object_type(infantry.type_ref(), rules)
            .is_some_and(|object| object.vehicle_thief);
        let layer = if status.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let cell = (infantry.position.rx(), infantry.position.ry());
        let Some(candidate) = enter_candidate(
            &self.substrate.occupancy,
            &self.substrate.entities,
            cell,
            layer,
            vehicle_thief,
        ) else {
            return Ok(None);
        };
        let nav_cell = match infantry.navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => Some((rx, ry)),
            _ => None,
        };
        let targeted = matches!(
            self.substrate.entities.attack_target_of(id),
            Some(crate::sim::combat::TargetKind::Entity(target)) if target == candidate
        );
        if !nav_com_is(infantry, candidate)
            && !targeted
            && nav_cell.and_then(|cell| {
                enter_candidate(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    cell,
                    MovementLayer::Bridge,
                    vehicle_thief,
                )
            }) != Some(candidate)
        {
            return Ok(None);
        }
        let context = UninitContext::new(rules).with_effects(effects);
        self.dispatch_object_tag_event(candidate, 1, Some(id), None, context);
        let (Some(infantry), Some(carrier)) = (
            self.substrate.entities.get(id),
            self.substrate.entities.get(candidate),
        ) else {
            return Ok(None);
        };
        let cell = (infantry.position.rx(), infantry.position.ry());
        if carrier.category() == EntityCategory::Structure {
            if self.substrate.occupancy.first_building_on_layer(
                cell.0,
                cell.1,
                MovementLayer::Ground,
            ) != Some(candidate)
                || radio::transmit_to_contact(self, id, RadioMessage::DockNow, rules, effects)
                    != RadioResponse::Roger
            {
                return Ok(None);
            }
            // Ares 3.0 10017760 (hook 0x51A2AD): a `Tunnel=` building takes
            // him into its owner's network (`sim::ares_tunnel`) instead,
            // through CAN_LOAD; a refusal takes the transport arm's refusal
            // (`0x0051A488`).
            if rules.ares_form()
                && let Some(tunnel) =
                    ares_tunnel_type(&self.substrate.entities, &self.interner, candidate, rules)
            {
                let house = self
                    .substrate
                    .entities
                    .get(candidate)
                    .map(|building| building.owner());
                if let Some(house) = house
                    && ares_can_enter_tunnel(
                        &mut self.substrate,
                        &self.interner,
                        &self.terrain_objects,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &self.houses,
                        &self.map,
                        &self.ares_tunnels,
                        self.session.binary_frame(),
                        id,
                        candidate,
                        rules,
                    )
                    && self
                        .ares_enter_tunnel(id, candidate, house, tunnel, rules, registry, effects)
                {
                    return Ok(Some(false));
                }
                return self.infantry_per_cell_enter_refused(id, rules, registry, effects);
            }
            board_passenger(
                self,
                rules,
                id,
                candidate,
                BoardingArm::InfantryBuilding,
                registry,
                effects,
            );
            return Ok(Some(false));
        }
        if (carrier.position.rx(), carrier.position.ry()) != cell
            || !nav_com_is(infantry, candidate)
        {
            return Ok(None);
        }
        if radio::transmit(
            self,
            id,
            candidate,
            RadioMessage::CanEnter,
            RadioPayload::default(),
            rules,
            effects,
        ) == RadioResponse::Roger
        {
            board_passenger(
                self,
                rules,
                id,
                candidate,
                BoardingArm::InfantryTransport,
                registry,
                effects,
            );
            return Ok(Some(false));
        }
        self.infantry_per_cell_enter_refused(id, rules, registry, effects)
    }

    /// The Infantry Enter arm's refusal (`0x0051A488..0x0051A4BC`): the NULL
    /// destination, Guard queued and a Scatter from no coordinate.
    fn infantry_per_cell_enter_refused(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<Option<bool>, FrameAdvanceError> {
        assign_null_destination(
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
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some((entity, mut hot)) = self.substrate.entities.hot_slot_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                hot.mission_mut(),
                MissionId::from_known(MissionType::Guard),
            );
        }
        let changed = self
            .infantry_scatter_null(
                id,
                super::ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            )
            .map_err(|cause| FrameAdvanceError {
                tick: self.session.tick(),
                binary_frame: self.session.binary_frame(),
                entity_id: id,
                cause,
            })?;
        Ok(Some(changed))
    }

    /// `UnitClass::Per_Cell_Process`'s `UnitAbsorb=` arm
    /// (`0x0073A237..0x0073A31C`): on Enter, with the first Building of its
    /// cell (`0x0047C520`) as NavCom and that building `UnitAbsorb=`, the unit
    /// asks it CAN_LOAD. ROGER takes it in; any other answer runs
    /// [`Self::unit_per_cell_enter_refused`]. Either returns before the rest
    /// of the visit.
    fn unit_per_cell_absorber(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((unit, hot)) = self.substrate.entities.get_with_hot(id) else {
            return false;
        };
        let unit_mission = hot.mission();
        if unit_mission.effective() != MissionId::from_known(MissionType::Enter) {
            return false;
        }
        let Some(building) = self.substrate.occupancy.first_building_on_layer(
            unit.position.rx(),
            unit.position.ry(),
            MovementLayer::Ground,
        ) else {
            return false;
        };
        // Ares 3.0 10017870 (hook 0x73A23F), before the `UnitAbsorb=` test:
        // on Enter with a `Tunnel=` building as its NavCom, the unit asks it
        // CAN_LOAD and enters its own House's network (`sim::ares_tunnel`);
        // a refusal takes the refusal below (`0x0073A796`).
        if rules.ares_form()
            && let Some(tunnel) =
                ares_tunnel_type(&self.substrate.entities, &self.interner, building, rules)
            && unit_mission.effective() == MissionId::from_known(MissionType::Enter)
            && nav_com_is(unit, building)
        {
            let house = unit.owner();
            let entered = ares_can_enter_tunnel(
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &self.houses,
                &self.map,
                &self.ares_tunnels,
                self.session.binary_frame(),
                id,
                building,
                rules,
            ) && self
                .ares_enter_tunnel(id, building, house, tunnel, rules, registry, effects);
            if !entered {
                self.unit_per_cell_enter_refused(id, rules, registry, effects);
            }
            return true;
        }
        if !self
            .substrate
            .entities
            .get(building)
            .and_then(|building| self.object_type(building.type_ref(), rules))
            .is_some_and(|object| object.unit_absorb)
            || unit_mission.effective() != MissionId::from_known(MissionType::Enter)
            || !nav_com_is(unit, building)
        {
            return false;
        }
        self.unit_per_cell_board(
            id,
            building,
            crate::sim::passenger::BoardingArm::UnitAbsorber,
            rules,
            registry,
            effects,
        );
        true
    }
}

/// `UnitClass::Per_Cell_Process`'s transport arm
/// (`0x0073A5EA..0x0073A7CF`): what the unit finds in its cell
/// ([`enter_candidate`]; the object after itself in its cell list
/// when that is itself), on Enter, sharing its GetMapCoords, in radio
/// contact with it (`0x0065AD50`) and of a type with `Passengers=` above
/// 0, is asked CAN_LOAD. ROGER takes it aboard; any other answer runs
/// [`Simulation::unit_per_cell_enter_refused`]. Either returns before the rest
/// of the visit. Answers that transport, which the caller asks
/// ([`Simulation::unit_per_cell_board`]).
#[must_use = "board it (unit_per_cell_board)"]
fn unit_per_cell_transport(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let (unit, hot) = entities.get_with_hot(id)?;
    if hot.mission().effective() != MissionId::from_known(MissionType::Enter)
        || unit.seldom.radio_contacts.is_empty()
    {
        return None;
    }
    let status = hot.status();
    let cell = (unit.position.rx(), unit.position.ry());
    let layer = if status.on_bridge() {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let mut candidate = enter_candidate(occupancy, entities, cell, layer, false);
    if candidate == Some(id) {
        // `0x0073A640`: As_Techno of its own next object (`+0x30`).
        candidate = occupancy
            .get(cell.0, cell.1)
            .and_then(|list| list.next_on_layer(layer, id));
    }
    let transport = candidate
        .filter(|&candidate| candidate != id)
        .and_then(|candidate| entities.get(candidate))?;
    if (transport.position.rx(), transport.position.ry()) != cell
        || !unit.seldom.radio_contacts.contains(transport.stable_id())
        || interner
            .object_type(transport.type_ref(), rules)
            .is_none_or(|object| object.passengers <= 0)
    {
        return None;
    }
    Some(transport.stable_id())
}

impl Simulation {
    /// The Unit arms' CAN_LOAD (`0x0073A273`, `0x0073A6D1`): ROGER boards
    /// through [`crate::sim::passenger::board_passenger`], anything else runs
    /// [`Self::unit_per_cell_enter_refused`].
    fn unit_per_cell_board(
        &mut self,
        id: u64,
        carrier: u64,
        arm: crate::sim::passenger::BoardingArm,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if crate::sim::radio::transmit_object_message(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            id,
            carrier,
            RadioMessage::CanEnter,
            RadioPayload::default(),
            rules,
        ) == crate::sim::radio::RadioResponse::Roger
        {
            crate::sim::passenger::board_passenger(
                self, rules, id, carrier, arm, registry, effects,
            );
        } else {
            self.unit_per_cell_enter_refused(id, rules, registry, effects);
        }
    }

    /// The Unit Enter arms' refusal (`0x0073A796..0x0073A7CF`): the NULL
    /// destination (vt+0x480(0, 1)), Guard queued (vt+0x1E8(5, 0)) and a
    /// forced Scatter from no coordinate (vt+0x174(null, 1, 1)).
    fn unit_per_cell_enter_refused(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        assign_null_destination(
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
            self.map.zone_grid.as_ref(),
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if let Some((entity, mut hot)) = self.substrate.entities.hot_slot_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                hot.mission_mut(),
                MissionId::from_known(MissionType::Guard),
            );
        }
        let _ = self.scatter(
            id,
            None,
            super::ScatterFlags::new(true, true),
            rules,
            registry,
            effects,
        );
    }

    /// The occupier arm (`0x00519675..0x00519739`): an `Occupier=` or
    /// `Assaulter=` infantryman on Capture (vt+0x184) whose NavCom is the
    /// first ground building of the cell it reached (`0x0047C520`) asks
    /// that building `CanBeOccupiedBy`. Refused, it drops its destination
    /// (vt+0x480(0, 1)) and scatters from the building's coordinate
    /// (vt+0x174(coord, 1, 1)); admitted, the building's Tag hears event 1
    /// ("entered by", `0x00519710..0x00519725`) with him as the actor, and
    /// he goes in, or an assaulter clears it
    /// ([`crate::sim::passenger::add_garrison_occupant`], `0x0051972D`), with
    /// no recheck. Either way the call returns before the
    /// Foot body. Answers whether the arm ran.
    fn infantry_per_cell_occupy(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        let Some((infantry, hot)) = self.substrate.entities.get_with_hot(id) else {
            return Ok(false);
        };
        if hot.mission().effective().known() != Some(MissionType::Capture)
            || !self
                .object_type(infantry.type_ref(), rules)
                .is_some_and(|object| object.occupier || object.assaulter)
        {
            return Ok(false);
        }
        let Some(building) = infantry
            .navigation
            .nav_com()
            .and_then(NavTargetRef::object_id)
            .filter(|&building| {
                self.substrate
                    .entities
                    .get(building)
                    .is_some_and(|entity| entity.category() == EntityCategory::Structure)
            })
        else {
            return Ok(false);
        };
        let (rx, ry) = (infantry.position.rx(), infantry.position.ry());
        if self
            .substrate
            .occupancy
            .first_building_on_layer(rx, ry, MovementLayer::Ground)
            != Some(building)
        {
            return Ok(false);
        }
        if crate::sim::passenger::building_can_be_occupied_by(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &self.type_tech_levels,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            rules,
            building,
            id,
        ) {
            let context = UninitContext::new(rules).with_effects(effects);
            self.dispatch_object_tag_event(building, 1, Some(id), None, context);
            crate::sim::passenger::add_garrison_occupant(
                self, rules, id, building, registry, effects,
            )?;
            return Ok(true);
        }
        self.turn_away_from_building(id, building, rules, registry, effects)?;
        Ok(true)
    }
}

/// Infantry Per_Cell_Process's last check (`0x0051A92A..0x0051A9E8`): a
/// stationary infantryman (Is_Moving) who holds no C4, on Water or Rock
/// (`CellClass+0xEC`) and not on a bridge over it, takes his current
/// Health as `C4Warhead=` damage, ignoring defenses, and the visit ends
/// before the Foot body. A Walk or Teleport arrival is still moving; the
/// routes here are a DropAsBomb faller from a lost deck (`0x005F402B`)
/// and a Rocketeer on an Enter mission touching down on Water or Rock
/// (`0x0054C8F0`). No draw or timer of its own. The damage is left for the
/// world caller ([`DamageNote`]).
fn infantry_arrival_drowns(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::rules::terrain_rules::LandType;

    // A dead owner's ReceiveDamage has nothing left to do.
    if !per_cell_owner_alive(entities, id) {
        return false;
    }
    let Some((entity, core)) = entities.get_with_core(id) else {
        return false;
    };
    let status = core.status();
    if super::motion_query::is_moving(entity) == Some(true)
        || interner
            .object_type(entity.type_ref(), rules)
            .is_none_or(|object| {
                crate::sim::combat::veterancy::holds_c4(entity.veterancy.rank_kind(), object)
            })
    {
        return false;
    }
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let at = position_world_coord(&entity.position);
    let cell = cells.lookup_world(at.x, at.y);
    let land = cells.land_type(cell);
    if (land != LandType::Water as i32 && land != LandType::Rock as i32)
        || (status.on_bridge() && cells.flags(cell) & 0x100 != 0)
    {
        return false;
    }
    let damage = core.health().current();
    let warhead = interner.intern(&rules.bridge_warheads.c4_name);
    call_follow_ups.damage(DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            damage,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
    ));
    true
}

fn per_cell_owner_alive(entities: &EntityStore, id: u64) -> bool {
    entities.is_object_alive(id)
}

impl Simulation {
    /// `FootClass::Per_Cell_Process @ 0x004D85D0` for reason 2, ending in the
    /// Techno tail `0x006F5090`; both return at once for any other reason.
    ///
    /// Ported, in native order: the sensor deposit move (`0x004D8611`,
    /// `0x004D8621`), the neighbour history (`0x004D8627..0x004D8759`), the
    /// `Sensors=` uncloak scan (`0x004D8760..0x004D882F`), the range stop
    /// (`0x004D882F..0x004D896E`) and the Techno tail's Temporal release
    /// (`0x006F50A3..0x006F50B4`) and playfield promote (`0x006F511A`).
    ///
    /// Cell-attached 1/59 run in their original `0x004D8978..0x004D8A14`
    /// slot, followed by Map line 25/26 at `0x004D8A70..0x004D8B66`.
    /// Ordinary Fly ingress remains unproven.
    /// Agent Infantry53 then54 follow1/59 at4D8A14..4D8A6B. Map zone24
    /// follows line25/26 at4D8B66..4D8CA5 through the
    /// same Tag funnel. Planning-waypoint upkeep (`0x004D8DFF..0x004D8F1D`) is
    /// skipped while Foot+0x520 is -1, which a fresh YR game never changes
    /// (`world::planning`).
    ///
    /// The off-playfield exit at 0x004D8D67..0x004D8DA4 asks the class IsLeavingMap
    /// after Map578460(cell,1), then UnInit and returns before the tail.
    /// Foot uses 0x004DC790; Aircraft retains its separate 0x0041B890 override.
    ///
    /// The Techno tail ends with the open-ground discovery
    /// ([`discover_on_open_ground_after_cell_entry`]) and the Cell's
    /// ActivateVeins (`0x00486920`), which acts only on the veins overlay
    /// (index 0x7E) that retail maps never place: dormant, not run.
    pub(super) fn foot_per_cell_process(
        &mut self,
        id: u64,
        reason: PerCellReason,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if reason != PerCellReason::Arrival {
            return;
        }
        #[cfg(feature = "unit-ai-split")]
        let _foot_body_guard = crate::sim::world::per_cell_profile::Guard::new(
            crate::sim::world::per_cell_profile::FOOT_BODY,
        );
        // Ares 3.0 10049280 (hook 0x4D85E4): tiberium damage first; a Foot it
        // kills leaves the whole call (0x4D8F29), Techno tail included.
        let ares = rules.ares_form();
        if ares && self.ares_foot_tiberium_damage(id, rules, registry, effects) {
            return;
        }
        let Some((slot, entity)) = self.substrate.entities.get_in_hot_slot(id) else {
            return;
        };
        let category = entity.category();
        let old_neighbor = entity.navigation.neighbor_state().cell();
        let cur_cell = (entity.position.rx(), entity.position.ry());
        let has_sensors = self
            .interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.sensors_sight > 0);
        let mut fully_cloaked = entity.cloak().is_some_and(|c| c.is_fully_cloaked());
        let mut has_attack_target = self
            .substrate
            .entities
            .movement_columns()
            .has_attack_target(slot);
        let mut sensor_mutated = false;
        if has_sensors {
            refresh_unit_sensor_at_per_cell(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.lifecycle_outputs,
                &self.houses,
                id,
                rules,
                registry,
            );
            if !self.substrate.call_follow_ups.is_empty() {
                self.apply_call_follow_ups(rules, &mut FrameEffects::default());
                sensor_mutated = true;
            }
        }
        //4D8657..4D868D compares the two coarse threat buckets and migrates
        //the cached contribution BEFORE4D870E replaces retained Foot+55C.
        let threat_bucket_changed = sensor_mutated
            || (old_neighbor != (0, 0)
                && category != EntityCategory::Structure
                && (ares
                    || !(0..512).contains(&old_neighbor.0)
                    || !(0..512).contains(&old_neighbor.1)
                    || cur_cell.0 >= 512
                    || cur_cell.1 >= 512
                    || (old_neighbor.0 >> 2) != ((cur_cell.0 as i16) >> 2)
                    || (old_neighbor.1 >> 2) != ((cur_cell.1 as i16) >> 2)));
        if threat_bucket_changed {
            spatial_threat_at_per_cell(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &mut self.houses,
                self.map.resolved_terrain.as_ref(),
                id,
                rules,
            );
        }
        if sensor_mutated || old_neighbor != (0, 0) {
            Self::foot_neighbors_at_per_cell(
                &mut self.substrate,
                &self.map.resolved_terrain,
                &mut self.map.overlay_grid,
                id,
            );
        }
        if sensor_mutated {
            let Some((slot, entity)) = self.substrate.entities.get_in_hot_slot(id) else {
                return;
            };
            fully_cloaked = entity.cloak().is_some_and(|c| c.is_fully_cloaked());
            has_attack_target = self
                .substrate
                .entities
                .movement_columns()
                .has_attack_target(slot);
        }
        if fully_cloaked {
            crate::sim::world::techno_ai_cloak::uncloak_on_sensor_neighbour_after_cell_entry(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &mut self.sound_events,
                self.map.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                id,
                rules,
            );
            has_attack_target = self.substrate.entities.attack_target_of(id).is_some();
        }
        if has_attack_target {
            per_cell_range_stop(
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
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
                registry,
            );
            if !self.substrate.call_follow_ups.is_empty() {
                self.apply_call_follow_ups(rules, effects);
            }
        }
        self.dispatch_foot_cell_tag_events(
            id,
            crate::sim::world::UninitContext::new(rules).with_effects(effects),
        );
        // Foot4D8D31..4D8D53: a Foot whose structural deck disappeared
        // takes the same DropAsBomb as BlowUpBridge's deck traversal.
        let Some((post_slot, entity)) = self.substrate.entities.get_in_hot_slot(id) else {
            return;
        };
        let post_status = self.substrate.entities.status_at(post_slot);
        let deck_gone = post_status.on_bridge()
            && self.map.resolved_terrain.as_ref().is_some_and(|terrain| {
                let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                let at = position_world_coord(&entity.position);
                cells.flags(cells.lookup_world(at.x, at.y)) & 0x100 == 0
            });
        let (
            alive,
            category,
            coord_cell_xy,
            cell,
            is_selected,
            has_temporal,
            fully_cloaked,
            in_playfield,
        ) = if deck_gone {
            drop_as_bomb(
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
                crate::sim::world::UninitContext::new(rules).with_effects(effects),
            );
            let Some((slot, entity)) = self.substrate.entities.get_in_hot_slot(id) else {
                return;
            };
            let status = self.substrate.entities.status_at(slot);
            (
                status.is_object_alive(),
                entity.category(),
                super::foot_path::coord_cell(position_world_coord(&entity.position)),
                (entity.position.rx(), entity.position.ry()),
                entity.seldom.selection.is_selected(),
                entity.temporal_is_stored(),
                entity.cloak().is_some_and(|c| c.state() == 2),
                status.in_playfield(),
            )
        } else {
            (
                post_status.is_object_alive(),
                entity.category(),
                super::foot_path::coord_cell(position_world_coord(&entity.position)),
                (entity.position.rx(), entity.position.ry()),
                entity.seldom.selection.is_selected(),
                entity.temporal_is_stored(),
                entity.cloak().is_some_and(|c| c.state() == 2),
                post_status.in_playfield(),
            )
        };
        // Foot4D8D59: an object that died in the Foot body skips the whole
        // Techno tail.
        if !alive {
            return;
        }
        // Retail Foot4D8D67..4D8DA4: physical packed Cell, mode1 Map
        // lookup, virtual IsLeavingMap, then the shared UnInit owner.
        // Partial worlds without a configured Map cannot admit an exit.
        if let Some(bounds) = self.playfield_bounds()
            && !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(coord_cell_xy.0), i32::from(coord_cell_xy.1)),
                Some(bounds),
                self.map.resolved_terrain.as_ref(),
            )
            && match category {
                EntityCategory::Aircraft => aircraft_may_leave_map(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.terrain_objects,
                    &self.session,
                    &*self.team_script_vm,
                    self.map.resolved_terrain.as_ref(),
                    id,
                ),
                EntityCategory::Unit | EntityCategory::Infantry => foot_is_leaving_map(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &*self.team_script_vm,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    rules,
                ),
                EntityCategory::Structure => false,
            }
        {
            // Ares 3.0 FootClass_UpdatePosition_HunterSeeker (1004E050, hook
            // 0x4D8D95): a hunter leaving the map hits its Target first.
            if ares {
                ares_hunter_seeker_parting_strike(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    id,
                    rules,
                );
                if !self.substrate.call_follow_ups.is_empty() {
                    self.apply_call_follow_ups(rules, effects);
                }
            }
            self.uninit_with_context(id, UninitContext::new(rules).with_effects(effects));
            return;
        }
        // 0x004D8DA7..0x004D8DF5: another house's object arriving over the
        // player's shroud leaves the selection.
        if is_selected {
            deselect_over_player_shroud(
                &mut self.substrate.entities,
                &self.session,
                &self.fog,
                &mut self.lifecycle_outputs,
                self.map.resolved_terrain.as_ref(),
                id,
                |_, session, _, _, _, owner| house_is_human_player(session, &self.houses, owner),
            );
        }
        if has_temporal {
            Self::temporal_release_if_warping(
                &mut self.substrate,
                &mut self.houses,
                &mut self.power_states,
                id,
                rules.refreshes_temporal_factories(),
            );
        }
        //6F50FA calls the existing cloak/sensor owner before Tag34: its
        //Deselect arm is live, its cloak-field arm dormant without a
        //CloakGenerator field.
        if fully_cloaked || !self.fog.cloaked_by_houses().is_empty() {
            crate::sim::world::techno_ai_cloak::sensor_reevaluate_stock_cloak(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &self.fog,
                &mut self.lifecycle_outputs,
                &self.houses,
                id,
                registry,
            );
            if !self.substrate.call_follow_ups.is_empty() {
                self.apply_call_follow_ups(rules, effects);
            }
        }
        //6F5100..6F5115: attached Tag, actor=this, zero cell/source. This
        //follows earlier cell/line callbacks and precedes playfield promotion.
        let mut tag34_ran = false;
        if self.trigger_runtime.object_event_listened(id, 34) {
            tag34_ran = true;
            self.dispatch_object_tag_event(
                id,
                34,
                Some(id),
                None,
                UninitContext::new(rules).with_effects(effects),
            );
        }
        if !in_playfield || tag34_ran {
            promote_entity_playfield_membership_after_move(
                self.playfield_bounds(),
                &mut self.substrate.entities,
                self.map.resolved_terrain.as_ref(),
                id,
            );
        }
        discover_on_open_ground_after_cell_entry(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.houses,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            cell,
            UninitContext::new(rules).with_effects(effects),
        );
        if reason == PerCellReason::Arrival && rules.general.vein_attack.is_some() {
            let mut vein_world = crate::sim::veinhole::VeinWorld {
                placement_scope_depth: self.object_placement_scope.depth(),
                substrate: &mut self.substrate,
                interner: &mut self.interner,
                terrain_objects: &mut self.terrain_objects,
                ore_growth_config: &self.ore_growth_config,
                ore_growth_state: &mut self.ore_growth_state,
                session: &self.session,
                scenario_rng: &mut self.scenario_rng,
                native_unique_ids: &mut self.native_unique_ids,
                lifecycle_test_events: &mut self.lifecycle_test_events,
                sound_events: &mut self.sound_events,
                projectiles: &mut self.projectiles,
                waves: &mut self.waves,
                map: &mut self.map,
                dirty_cells: &mut self.dirty_cells,
                alpha_shapes: &mut self.alpha_shapes,
            };
            crate::sim::veinhole::trigger_veins_at(&mut vein_world, rules, cell);
        }
    }
}

/// The Techno tail's discovery (`0x006F5140..0x006F516C`): an object the
/// current house (`0x00A83D4C`) has not discovered (`+0x41B`) that enters
/// a Cell whose ground it has open (`CellClass+0x12C` bit `0x10`, the Cell
/// of its GetCoords) is DiscoveredBy that house (vt+0x198). VERA's
/// shroud-refresh discovery covers Cells being revealed; this covers an
/// object walking into ground already open.
fn discover_on_open_ground_after_cell_entry(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &crate::sim::vision::FogState,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    (rx, ry): (u16, u16),
    context: UninitContext<'_>,
) {
    //6F5140..6F516C runs for PlayerPtr on every native client. Use
    //each represented human's retained admission and own ground plane.
    let due = |entities: &EntityStore,
               session: &ScenarioSession,
               fog: &crate::sim::vision::FogState,
               houses: &Houses,
               viewer| {
        !techno_discovered_by_viewer(entities, session, houses, id, viewer)
            && fog.is_ground_open(viewer, rx, ry)
    };
    // Usually no map is due; only a discovery can change the answer for
    // a later map, so the lists the loop needs are taken only then.
    if !each_represented_player_map(session, &*houses)
        .any(|viewer| due(&*entities, session, fog, &*houses, viewer))
    {
        return;
    }
    for viewer in represented_player_maps(session, &*houses) {
        if due(&*entities, session, fog, &*houses, viewer) {
            leave_techno_discovery(
                object_placement_scope_depth,
                entities,
                discovery_follow_ups,
                interner,
                session,
                houses,
                power_states,
                triggers,
                id,
                viewer,
                context.rules(),
                0,
            );
        }
    }
}

/// The range stop (`0x004D882F..0x004D896E`): the class
/// `Set_Destination(NULL, 1)` (vt `+0x480`), then `+0x5E0 = -1`, which
/// runs even when the class refuses. See
/// tools/spatial_oracle/walk_percell_stop.{py,json,meta.json}.
///
/// A Unit takes it from its locomotor's PerCell, a Jumpjet from its
/// descent; every infantryman takes Infantry `0x0051AA40`, a Rocketeer
/// touching down in range included.
fn per_cell_range_stop(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(category) = substrate.entities.get(id).map(|entity| entity.category()) else {
        return;
    };
    if !foot_per_cell_range_stop(
        &substrate.occupancy,
        &substrate.entities,
        &*interner,
        terrain_objects,
        alliances,
        resolved_terrain.as_ref(),
        overlays,
        session.binary_frame(),
        id,
        rules,
        registry,
    ) {
        return;
    }
    match category {
        EntityCategory::Unit => {
            set_unit_null_destination(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                session,
                debug_tools,
                rng,
                fog,
                alliances,
                lifecycle_test_events,
                sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                ares_tunnels,
                triggers,
                id,
                rules,
            );
        }
        EntityCategory::Infantry => {
            // With no head and no destination left, the next Walk
            // Process takes its idle tail.
            set_infantry_null_destination(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                &mut *interner,
                terrain_objects,
                session,
                debug_tools,
                &mut *rng,
                fog,
                alliances,
                &mut *lifecycle_test_events,
                &mut *sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                triggers,
                id,
                rules,
            );
        }
        _ => {}
    }
    if let Some(entity) = substrate.entities.get_mut(id) {
        // Keep the backing suffix/cursor/reference; this is one DWORD.
        entity.navigation.path_replay_mut().clear_live_head();
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "per_cell_exit_tests.rs"]
mod exit_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "per_cell_crush_tests.rs"]
mod crush_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "per_cell_infantry_tail_tests.rs"]
mod infantry_tail_tests;

#[cfg(all(test, tests_sim_movement))]
mod discovery_tests {
    use super::*;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;

    /// The Techno per-cell tail's discovery (`0x006F5140..0x006F516C`): an
    /// enemy arriving on ground the current house has open is discovered;
    /// over shrouded ground, with no current house, or once dead in the Foot
    /// body (`0x004D8D59`), it is not.
    #[test]
    fn an_enemy_arriving_on_open_ground_is_discovered_by_the_current_house() {
        let mut sim = Simulation::new();
        let player = sim.interner.intern("Americans");
        let enemy = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(player, 0, None, true, 0, 10));
        sim.houses
            .register(HouseState::new(enemy, 1, None, false, 0, 10));
        sim.fog = crate::sim::vision::FogState::new(32, 32);
        let type_ref = sim.interner.intern("TEST");
        sim.substrate
            .entities
            .insert_pair(GameEntity::new_at_frame_zero_for_test(
                1,
                5,
                5,
                0,
                0,
                enemy,
                Health::new(100),
                type_ref,
                EntityCategory::Unit,
                0,
                5,
                true,
            ));
        let arrive = |sim: &mut Simulation| {
            sim.foot_per_cell_process(
                1,
                PerCellReason::Arrival,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                None,
                &mut FrameEffects::default(),
            );
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .discovery
                .discovered_by_current_house()
        };
        sim.fog.set_ground_bits_for_test(player, 5, 5, 0x18);
        assert!(!arrive(&mut sim), "no current house");
        sim.session.set_current_house_for_test(Some(player));
        sim.fog.set_ground_bits_for_test(player, 5, 5, 0x08);
        assert!(!arrive(&mut sim), "visible but not open");
        sim.fog.set_ground_bits_for_test(player, 5, 5, 0x18);
        sim.substrate
            .entities
            .status_mut_for_test(1)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(false);
        assert!(!arrive(&mut sim), "a dead object skips the tail");
        sim.substrate
            .entities
            .status_mut_for_test(1)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        assert!(arrive(&mut sim));
    }
}
