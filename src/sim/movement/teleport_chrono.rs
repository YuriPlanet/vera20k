//! The Teleport's Chronosphere states: `TeleportLocomotionClass::Process @
//! 0x007192F0` once a Chrono Warp (`superweapon::chronosphere`, case 4)
//! latched its owner (Techno `+0x27C`, `0x00719351`) or its state (`+0x38`)
//! is past 0 (`0x0071935F`), with TimerCheck (`0x00719BF0`), Update_Position
//! (`0x00718260`) and PostWarpValidation (`0x007187A0`).
//!
//! One call of the Process runs one state:
//! - 0: BeingWarpedOut (`+0x270`) and a 60-frame timer; -> 1
//!   (`0x007197D0..0x007197F4`).
//! - 1 and 6: [TimerCheck](Simulation::teleport_timer_check); its expiry
//!   advances the state.
//! - 2: `[General] WarpOut=` at the Location, Mark(UP), ChronoOut, WarpingIn
//!   (`+0x271`) up, the latch, BeingWarpedOut and OnBridge (`+0x8C`) down,
//!   then [Update_Position](chrono_update_position) on the
//!   destination: -> 4 when it lands, -> 3 when the cell is blocked
//!   (`0x00719827..0x00719936`).
//! - 3: Update_Position again, on the nearby cell the blocked search chose
//!   (-> 4 when it lands), and `+0x284` takes `[General] ChronoDelay=`
//!   (`0x00719948..0x00719983`), or the Phobos type override when enabled.
//! - 4: [Update_Position](chrono_place) moves the occupation and
//!   the Marked coordinate, then SetLocation there, SetHeight(0) and
//!   Mark(DOWN); -> 5 (`0x00719998..0x007199E9`).
//! - 5: SetLocation, SetHeight(0) and Mark(DOWN) again, ChronoIn, the
//!   playfield byte (`+0x3D5`), [PostWarpValidation](
//!   Simulation::chrono_post_warp_validation); a survivor then takes
//!   PerCell(2), the Teleport's Stop_Moving, the house (`+0x42C`) and archive
//!   target cleared, a NULL destination, the timer at `+0x284` and WarpOut
//!   again; -> 6 (`0x00719A01..0x00719B85`).
//! - 7: WarpingIn down, the archive target cleared, a NULL destination,
//!   Is_Moving down; -> 0 (`0x00719BB4..0x00719BDF`), after which the next
//!   IPiggyback END ends the piggyback (`Simulation::try_end_piggyback`):
//!   an idle entry's (`0x004D831A`) or the Foot AI tail's.
//!
//! FootClass::AI's Process call runs it, and so does each class AI's prologue
//! while the object is warping in, or warped out with the latch
//! (`Simulation::temporal_ai_prologue`): state 1 freezes the object, and the
//! warp itself (states 2 to 4) takes both calls of one frame.
//! Reinforcement65EC30 instead starts with WarpingIn and pending state3
//! (+0x280): one Process transfers it, state3 rewrites the delay, pending
//! skips state5's PostWarpValidation, and state7 clears it. Executed controls:
//! tools/spatial_oracle/trigger_chrono_reinforcement.json, two supplied-visit
//! histories including TimerCheck's NULL-target draw. These controls do not
//! certify complete class-AI cadence or caller-side End_Piggyback.
//!
//! Techno `+0x284` is written on a blocked landing (state 3), so an
//! unblocked landing warps in after the object's previous blocked landing's
//! delay, 0 for the first. With Phobos the type's `ChronoDelay=`, else
//! `[General] ChronoDelay=`, supplies that value.
//!
//! Scenario draws: TimerCheck's scan when no target is held (`RandomRanged(0,
//! 2)` in Retaliate_And_Scan, the ShortenPassiveScanTimer draw) and the
//! idle-mode selection it may reach; the kills and sinks draw through their
//! receivers. Timer writes: the Teleport timer (states 0 and 5), the passive
//! scan timer (TimerCheck). Detach calls: none of its own.
//!
//! Evidence: instruction reading of the addresses cited here.
//!
//! Landed Aircraft sent onto water join the shared retained sinking owner:
//! AircraftAI414DB6 follows FootAI, lowers raw Z, emits jittered wakes and
//! records the terminal kill/UnInit below height -400, like UnitAI7364A1.
//!
//! RESIDUALS:
//! - A destination given while warping in (states 2 to 7, the latch down)
//!   runs the Unit setter's Teleporter arm, whose Drive suspends the warp's
//!   Teleport (`locomotor_owner::begin_drive_for_teleporter`), refuses the
//!   destination while its owner warps (`0x004AFD40`) and ends at the Foot
//!   AI tail. The NavCom it published stays, so state 5's NULL destination,
//!   which the prologue runs, installs another Drive: FootClass::AI's
//!   Process runs that Drive. Natively the prologue also runs a Drive active
//!   at its call (`0x007362A7..0x007362F5`); VERA skips that visit. Bounded
//!   native A/B histories observe earlier NavCom, timer, speed and turn writes,
//!   but no TimerCheck draw or warp-END frame shift. A player-visible effect
//!   through intervening Techno/mission work remains unestablished.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::movement::teleport_movement::teleport_warp_anim;
use crate::sim::movement::teleport_movement::{ChronoWarp, TeleportStepPlan, WarpSound};
use crate::sim::movement::track_host::force_track;
use crate::sim::movement::walk_head::foot_force_immediate_destination;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::has_powered_center;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::WorldMap;
use crate::sim::world::begin_living_ship_sinking;
use crate::sim::world::cell_objects;
use crate::sim::world::gated::LifecycleTestEvents;

use crate::sim::world::next_cell_object;
use crate::sim::world::{FrameAdvanceError, FrameEffects, ObjectAiCtx, Simulation};

/// State 0's timer (`0x007197DF`, `MOV ECX,0x3C`).
const CHRONO_WARP_OUT_FRAMES: i32 = 0x3C;
/// CellClass `+0x140`: a bridge over the cell, and the bit Update_Position
/// requires with it (`0x00718452..0x0071846E`).
const CELL_FLAG_BRIDGE: u32 = 0x100;
const CELL_FLAG_BRIDGE_DECK: u32 = 0x200;

impl Simulation {
    /// Foot4DF7F0 / Infantry522FE0, virtual508. Source: unchanged active-YR
    /// bodies, Steam gamemd (tools.native_inspect). Reuses the single
    /// Teleport/piggyback warp owner; no action-specific position/state copy.
    /// No own RNG/timer/detach: class destination and Walk sub-cell consumers
    /// retain theirs, and subsequent Teleport Process owns warp timers.
    pub(crate) fn foot_chrono_warp_to(
        &mut self,
        id: u64,
        mut coord: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let (actor, status) = self
            .substrate
            .entities
            .get_with_status(id)
            .ok_or("ChronoWarpTo missing actor")?;
        if super::air_movement::is_high_flying(
            actor,
            status,
            self.map.resolved_terrain.as_ref(),
            Some((rules, &self.interner)),
        ) || crate::sim::superweapon::invulnerability::is_invulnerable(
            actor.invulnerability(),
            self.session.binary_frame(),
        ) || actor.chrono_warp_latch()
            || status.is_warped_out()
            || actor.is_warping_in()
        {
            return Ok(false);
        }
        let category = actor.category();
        let infantry = category == EntityCategory::Infantry;
        if actor.locomotor.is_none() {
            return Err("ChronoWarpTo actor has no locomotor".into());
        }
        let mut cell = super::coord_cell(coord);
        //Infantry prepares its old Walk head before creating the Teleport;
        //Foot adjusts the bridge first, then prepares Unit Force_Track.
        // RESIDUAL: for an infantryman warped in Limbo (action 128's garrison
        // occupants and cargo riders), Walk 0x0075CA30 and Teleport
        // 0x0071A090 still clear the bit at his retained head; VERA's release
        // skips Limbo. His Limbo cleared it already, so this only matters if
        // another infantryman took that spot: a later placement may stack.
        if infantry {
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                id,
                false,
                rules.ares_form(),
            );
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                id,
                coord,
                false,
                rules.ares_form(),
            );
            if !self.substrate.entities.contains(id) {
                return Ok(false);
            }
            self.substrate.entities.resume_foot_occupation(id);
            self.assign_destination_represented(
                id,
                Some(crate::sim::components::NavTargetRef::cell(
                    cell.0 as u16,
                    cell.1 as u16,
                )),
                rules,
                effects,
            )
            .map_err(|error| error.to_string())?;
            let forced = foot_force_immediate_destination(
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
                &self.trigger_runtime,
                id,
                Some(coord),
                rules,
                registry,
            );
            // Sim-scale deviation (notes wait for the world caller): a crate
            // at the forced spot is picked up after the Teleport is armed below (the
            // crate deviation of `foot_force_immediate_destination`).
            forced?;
        }
        let terrain = self
            .map
            .resolved_terrain
            .as_ref()
            .ok_or("ChronoWarpTo needs map cells")?;
        let cells = NativeCellQuery::canonical(terrain);
        let cell_at_coord = cells.lookup_world(coord.x, coord.y);
        if cells.flags(cell_at_coord) & CELL_FLAG_BRIDGE != 0 {
            coord.z = super::ground_pose::deck_surface_z(&cells, cell_at_coord, coord.z);
        }
        if category == EntityCategory::Unit {
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                id,
                false,
                rules.ares_form(),
            );
            force_track(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                id,
                -1,
                coord,
                rules,
                registry,
            );
            // Sim-scale deviation (notes wait for the world caller): Force_Track's
            // crate pickup (0x004B0D1B) comes after the raw REMOVE and the setters
            // below.
            Self::object_raw_receiver_at(
                &mut self.substrate,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                id,
                coord,
                false,
                rules.ares_form(),
            );
            if !self.substrate.entities.contains(id) {
                return Ok(false);
            }
            self.substrate.entities.resume_foot_occupation(id);
            self.assign_destination_represented(
                id,
                Some(crate::sim::components::NavTargetRef::cell(
                    cell.0 as u16,
                    cell.1 as u16,
                )),
                rules,
                effects,
            )
            .map_err(|error| error.to_string())?;
            self.assign_destination_represented(id, None, rules, effects)
                .map_err(|error| error.to_string())?;
        }
        let frame = self.session.binary_frame();
        let Some(loco) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|actor| actor.locomotor.as_mut())
        else {
            return Ok(false);
        };
        loco.begin_piggyback(crate::rules::locomotor_type::LocomotorKind::Teleport, frame);
        loco.teleport_runtime_mut()
            .ok_or("ChronoWarpTo Teleport construction failed")?
            .arm_chrono(ChronoWarp::new(coord, frame));
        cell = super::coord_cell(coord);
        self.assign_destination_represented(
            id,
            Some(crate::sim::components::NavTargetRef::cell(
                cell.0 as u16,
                cell.1 as u16,
            )),
            rules,
            effects,
        )
        .map_err(|error| error.to_string())?;
        if infantry {
            locomotor_mark_all_occupation_bits(
                &mut self.substrate,
                &mut self.lifecycle_test_events,
                &self.map.path_grid,
                &self.map.resolved_terrain,
                id,
                false,
                rules.ares_form(),
            );
        }
        Ok(true)
    }
}

fn foot(category: EntityCategory) -> bool {
    matches!(
        category,
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    )
}

/// The State 0 Chronosphere pre-delay in frames: the type's Phobos
/// `ChronoSpherePreDelay` when present, otherwise the global key under Phobos
/// or the stock 60-frame timer.
pub(crate) fn chrono_warp_out_pre_delay(
    rules: &RuleSet,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> i32 {
    object
        .map(|object| object.chrono_sphere_pre_delay(rules))
        .unwrap_or(if rules.phobos() {
            rules.general.phobos_chrono_sphere_pre_delay
        } else {
            CHRONO_WARP_OUT_FRAMES
        })
}

/// Object `+0x90`.
fn chrono_owner_alive(entities: &EntityStore, id: u64) -> bool {
    entities.is_active(id)
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_chrono_warp_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        self.process_chrono_warp(id, rules, ctx)
    }

    /// The Teleport Process of an owner whose Teleport holds a Chronosphere
    /// warp: the state it is in (module docs). Answers whether state 5's
    /// `Per_Cell_Process(2)` changed a bridge's state. Each state is
    /// `TeleportLocomotionClass::Process @ 0x007192F0`'s own
    /// (`0x007197CC..0x00719BE2`), which stores the warp's state (`+0x38`),
    /// its timer and the Techno bytes.
    pub(crate) fn process_chrono_warp(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> Result<bool, FrameAdvanceError> {
        let registry = ctx.overlay_registry;
        let mut bridge_state_changed = false;
        // The warp as this visit read it: the arms below write the live one
        // (`chrono_warp_mut`, the timer check) through `&mut self`.
        let Some(warp) = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.chrono_warp())
            .copied()
        else {
            return Ok(bridge_state_changed);
        };
        let frame = self.session.binary_frame();
        // Reinforcement starts at a pending state 3 and never runs state 0's
        // Chronosphere pre-delay, so Phobos' `IsBeingChronoSphered` never
        // turns on for it and state 7 leaves `LastWarpInDelay` alone.
        let reinforcement = warp.pending_state() != 0;
        // Original719304..719342 precedes both the ordinary movement and
        // Chronosphere arms. Reinforcement's pending3 transfers on one visit;
        // the next visit runs state3. WarpingIn alone instead runs TimerCheck.
        if warp.state() == 0 && warp.warping_in() && warp.pending_state() == 0 {
            self.teleport_timer_check(id, rules, ctx);
            return Ok(false);
        }
        if warp.state() == 0 && warp.pending_state() != 0 {
            if let Some(active) = self.substrate.chrono_warp_mut(id) {
                active.set_state(warp.pending_state());
            }
            return Ok(false);
        }
        match warp.state() {
            0 => {
                // 7197E4: Phobos replaces the stock 60-frame ECX with the
                // type's ChronoSpherePreDelay (global when the type is unset).
                let pre_delay = {
                    let object = self
                        .substrate
                        .entities
                        .get(id)
                        .and_then(|entity| self.interner.object_type(entity.type_ref(), rules));
                    chrono_warp_out_pre_delay(rules, object)
                };
                if let Some((entity, status)) = self.substrate.entities.get_mut_with_status(id) {
                    status.enter_warp_out(); // 7197D0
                    if let Some(warp) = entity.chrono_warp_mut() {
                        warp.set_bytes(true, false);
                        warp.start_timer(frame, pre_delay);
                        warp.set_state(1);
                    }
                }
            }
            1 | 6 => {
                self.teleport_timer_check(id, rules, ctx);
            }
            2 => {
                teleport_warp_anim(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    id,
                    false,
                    true,
                    rules,
                    Some(&self.houses),
                );
                self.foot_mark_remove(id, rules, registry);
                Self::teleport_warp_sound(
                    &mut self.interner,
                    &self.substrate,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.sound_events,
                    id,
                    WarpSound::Out,
                    rules,
                );
                if let Some((entity, status)) = self.substrate.entities.get_mut_with_status(id) {
                    status.exit_warp_out(); // 7198EE, even when an erase head remains
                    if let Some(warp) = entity.chrono_warp_mut() {
                        warp.set_bytes(false, true);
                    }
                    // The warp-out's OnBridge clear (`0x007198FA`).
                    status.on_bridge_mut().store(false);
                    if let Some(locomotor) = entity.locomotor.as_mut() {
                        locomotor.store_ground_layer(false);
                    }
                }
                chrono_update_position(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.map,
                    self.session.binary_frame(),
                    id,
                    warp.destination(),
                    ChronoAnswer::WarpOut,
                    rules,
                );
                self.apply_call_follow_ups(rules, &mut ctx.effects);
            }
            3 => {
                chrono_update_position(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.map,
                    self.session.binary_frame(),
                    id,
                    warp.destination(),
                    ChronoAnswer::Retry,
                    rules,
                );
                self.apply_call_follow_ups(rules, &mut ctx.effects);
            }
            4 => {
                chrono_place(
                    &mut self.substrate,
                    &self.map,
                    id,
                    warp.destination(),
                    rules,
                );
                chrono_settle(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.building_upgrade_art_names,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.houses,
                    &mut self.map.zone_grid,
                    &mut self.map.path_grid,
                    &mut self.map.structure_navigation_cells,
                    &mut self.map.resolved_terrain,
                    self.map.bridge_state.as_ref(),
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    id,
                    rules,
                    registry,
                    &mut ctx.effects,
                );
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.set_state(5);
                }
            }
            5 => {
                let marked = chrono_settle(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.building_upgrade_art_names,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.houses,
                    &mut self.map.zone_grid,
                    &mut self.map.path_grid,
                    &mut self.map.structure_navigation_cells,
                    &mut self.map.resolved_terrain,
                    self.map.bridge_state.as_ref(),
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    id,
                    rules,
                    registry,
                    &mut ctx.effects,
                );
                Self::teleport_warp_sound(
                    &mut self.interner,
                    &self.substrate,
                    self.map.resolved_terrain.as_ref(),
                    &mut self.sound_events,
                    id,
                    WarpSound::In,
                    rules,
                );
                chrono_playfield_check(
                    self.playfield_bounds(),
                    &mut self.substrate.entities,
                    self.map.resolved_terrain.as_ref(),
                    id,
                );
                //719AA3..719AC9: a newly reinforced member skips the
                //Chronosphere's terrain kill/sink/transform validation.
                if warp.pending_state() == 0 {
                    self.chrono_post_warp_validation(id, marked, rules, registry, &mut ctx.effects);
                }
                if !chrono_owner_alive(&self.substrate.entities, id) {
                    return Ok(bridge_state_changed);
                }
                bridge_state_changed |= self.per_cell_process(
                    id,
                    super::PerCellReason::Arrival,
                    rules,
                    registry,
                    &mut ctx.effects,
                )?;
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    super::teleport_movement::teleport_stop_moving(entity);
                    // `0x00719AEE`/`0x00719AF7`: the drop and warp credits go.
                    entity.seldom.drop_credit.forget();
                    entity.set_archive_target(None);
                }
                self.assign_null_destination(id, rules);
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                let delay = self
                    .substrate
                    .entities
                    .get(id)
                    .map_or(0, |entity| entity.chrono_warp_delay());
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.start_timer(frame, delay);
                }
                teleport_warp_anim(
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
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    id,
                    true,
                    true,
                    rules,
                    Some(&self.houses),
                );
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.set_state(6);
                }
            }
            7 => {
                let object = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules));
                let post_delay = chrono_sphere_post_delay(object, rules, reinforcement);
                if let Some(warp) = self.substrate.chrono_warp_mut(id) {
                    warp.set_warping_in(false);
                }
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.seldom.warp_in_extra_delay.keep_until(post_delay);
                    entity.set_archive_target(None);
                }
                self.assign_null_destination(id, rules);
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                if let Some(runtime) = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .and_then(|entity| entity.locomotor.as_mut())
                    .and_then(|locomotor| locomotor.warp_teleport_mut())
                {
                    runtime.end_chrono();
                }
            }
            _ => {}
        }
        Ok(bridge_state_changed)
    }

    /// Publish an active Chronosphere warp step whose serial body only writes
    /// the owner's status and warp fields or waits on a live timer; an empty
    /// target's expired timer runs the serial `teleport_timer_check` passive
    /// scan, and State 7 replays the serial NULL destination callback and its
    /// follow-ups at the deferred commit.
    pub(crate) fn apply_planned_chrono_warp_step(
        &mut self,
        id: u64,
        plan: &TeleportStepPlan,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> bool {
        match plan {
            TeleportStepPlan::ChronoStart { pre_delay } => {
                let frame = self.session.binary_frame();
                let Some((entity, status)) = self.substrate.entities.get_mut_with_status(id) else {
                    return false;
                };
                if entity.chrono_warp().is_none() {
                    return false;
                }
                status.enter_warp_out();
                let Some(warp) = entity.chrono_warp_mut() else {
                    return false;
                };
                warp.set_bytes(true, false);
                warp.start_timer(frame, *pre_delay);
                warp.set_state(1);
                true
            }
            TeleportStepPlan::ChronoPending { next_state } => {
                let Some(warp) = self.substrate.chrono_warp_mut(id) else {
                    return false;
                };
                warp.set_state(*next_state);
                true
            }
            TeleportStepPlan::ChronoWait => true,
            TeleportStepPlan::ChronoAdvance { next_state } => {
                let Some(warp) = self.substrate.chrono_warp_mut(id) else {
                    return false;
                };
                warp.set_warping_in(false);
                warp.set_state(*next_state);
                true
            }
            TeleportStepPlan::ChronoExpireReacquire => self.teleport_timer_check(id, rules, ctx),
            TeleportStepPlan::ChronoFinish { post_delay } => {
                {
                    let Some(entity) = self.substrate.entities.get_mut(id) else {
                        return false;
                    };
                    if let Some(warp) = entity.chrono_warp_mut() {
                        warp.set_warping_in(false);
                    }
                    entity.seldom.warp_in_extra_delay.keep_until(*post_delay);
                    entity.set_archive_target(None);
                }
                // Serial State 7 ends with `Set_Destination(NULL)` and the
                // wrapper's call follow-ups before `End_Chrono`; replay the
                // same calls at the ordered commit so every owner category
                // (deployed Unit stop, BalloonHover mission, Infantry refusal,
                // NavCom clear) matches without duplicating their rules here.
                self.assign_null_destination(id, rules);
                self.apply_call_follow_ups(rules, &mut ctx.effects);
                if let Some(runtime) = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .and_then(|entity| entity.locomotor.as_mut())
                    .and_then(|locomotor| locomotor.warp_teleport_mut())
                {
                    runtime.end_chrono();
                }
                true
            }
            _ => false,
        }
    }
}

/// States 4 and 5's `SetLocation(Marked)` (FootClass vt+0x1B4),
/// `SetHeight(0)` (vt+0x1CC) and `Mark(DOWN)` (vt+0x124(1)). Answers the
/// Marked coordinate (Teleport `+0x28`).
fn chrono_settle(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> DriveCoord {
    let marked = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .and_then(|locomotor| locomotor.teleport_runtime())
        .and_then(|runtime| runtime.resolved_destination())
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    foot_set_location_marked(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        &*structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        marked,
        rules,
        registry,
    );
    set_object_height(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        triggers,
        id,
        0,
        rules,
        effects,
    );
    foot_mark_put(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        &*structure_navigation_cells,
        resolved_terrain,
        overlay_grid,
        power_states,
        triggers,
        id,
        rules,
        registry,
    );
    marked
}

/// State 5's playfield test (`0x00719A75..0x00719A99`): the cell of the
/// Location (vt+0x1B8) outside `MapClass::IsCellInPlayfield(cell, 1)`
/// clears `+0x3D5`; inside, the byte stays as it was.
fn chrono_playfield_check(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    let Some(cell) = entities.get(id).map(|entity| {
        (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        )
    }) else {
        return;
    };
    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(cell, playfield_bounds, terrain)
        && let Some(status) = entities.status_mut(id)
    {
        status.in_playfield_mut().leave();
    }
}

/// What the Chronosphere state that called Update_Position does with its
/// answer ([`chrono_answer`]), in `TeleportLocomotionClass::Process @
/// 0x007192F0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChronoAnswer {
    /// State 2's call (`0x0071991D`): -> 4 when the owner landed, else -> 3.
    WarpOut,
    /// State 3's call (`0x00719967`): -> 4 when the owner landed; then
    /// `+0x284` takes the Phobos type override, else `[General] ChronoDelay=`,
    /// landed or not.
    Retry,
}

/// Update_Position's walk of the destination cell
/// ([`chrono_update_position`]) while a kill's notes apply
/// ([`CallFollowUp::ChronoWalk`](crate::sim::world::CallFollowUp::ChronoWalk)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChronoWalk {
    /// The owner.
    pub(crate) id: u64,
    /// The destination, Update_Position's own copy of `+0x288`.
    coord: DriveCoord,
    /// The object the walk goes on at.
    member: Option<CellObjectMember>,
    /// Whether `member` is the object last tested, whose live successor
    /// (`+0x30`, read after its kill at `0x0071842F`) comes next, rather
    /// than the next object to test (Ares read its link before the kill).
    after: bool,
    /// The owner is an infantryman.
    owner_infantry: bool,
    /// An object so far blocks the cell.
    blocked: bool,
    answer: ChronoAnswer,
}

/// Phobos `ChronoSphereDelay` at state 7's latch: a reinforcement did not
/// enter through state 0, so it takes no post-warp freeze. The type value,
/// else the Phobos global, supplies the frames.
pub(crate) fn chrono_sphere_post_delay(
    object: Option<&crate::rules::object_type::ObjectType>,
    rules: &RuleSet,
    reinforcement: bool,
) -> i32 {
    if reinforcement {
        return 0;
    }
    object
        .map(|object| object.chrono_sphere_delay(rules))
        .unwrap_or(if rules.phobos() {
            rules.general.phobos_chrono_sphere_delay
        } else {
            0
        })
}

/// The calling state's use of Update_Position's answer `landed`
/// ([`ChronoAnswer`]): states 2 and 3 of `TeleportLocomotionClass::Process`
/// after their calls (`0x0071991D`, `0x00719967`).
fn chrono_answer(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    id: u64,
    answer: ChronoAnswer,
    landed: bool,
    chrono_delay: i32,
) {
    match answer {
        ChronoAnswer::WarpOut => {
            if let Some(warp) = substrate.chrono_warp_mut(id) {
                warp.set_state(if landed { 4 } else { 3 });
            }
        }
        ChronoAnswer::Retry => {
            if landed && let Some(warp) = substrate.chrono_warp_mut(id) {
                warp.set_state(4);
            }
            if let Some(entity) = substrate.entities.get_mut(id) {
                entity.seldom.chrono_warp_delay.store(chrono_delay);
            }
        }
    }
}

/// The owner's Location and its Teleport's Marked coordinate (`+0x28`, the
/// Location while Marked is the null coordinate).
fn chrono_location_and_marked(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    terrain: Option<&ResolvedTerrainGrid>,
) -> (DriveCoord, DriveCoord) {
    let location = super::ground_pose::object_location(entity, on_bridge, terrain);
    let marked = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.teleport_runtime())
        .and_then(|runtime| runtime.resolved_destination())
        .unwrap_or(location);
    (location, marked)
}

/// `TeleportLocomotionClass::Update_Position @ 0x00718260` with its
/// placing flag, state 4's call (`0x007199B8`; `0x0071865B..0x00718792`):
/// the owner's raw occupation leaves the Marked coordinate (Teleport
/// `+0x28`, the Location while it is the null coordinate; vt+0xF4),
/// Marked becomes `coord` (`+0x288`) with the ground height there
/// (`0x00578080`), raised by the bridge height with OnBridge set when the
/// cell has a bridge and the owner was not on one, otherwise OnBridge
/// cleared; then two raw PUTs there (vt+0xF0). It answers true, which
/// state 4 does not read.
pub(crate) fn chrono_place(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    map: &WorldMap,
    id: u64,
    coord: DriveCoord,
    rules: &RuleSet,
) {
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return;
    };
    let (_, marked) =
        chrono_location_and_marked(entity, status.on_bridge(), map.resolved_terrain.as_ref());
    Simulation::object_raw_receiver_at(
        &mut *substrate,
        &map.path_grid,
        &map.resolved_terrain,
        id,
        marked,
        false,
        rules.ares_form(),
    );
    let (ground, deck) = map.resolved_terrain.as_ref().map_or((0, None), |terrain| {
        let cells = NativeCellQuery::canonical(terrain);
        let ground = super::ground_pose::query_ground_height(&cells, coord).unwrap_or(0);
        let cell = cells.lookup_world(coord.x, coord.y);
        let deck = (cells.flags(cell) & CELL_FLAG_BRIDGE != 0)
            .then(|| super::ground_pose::deck_surface_z(&cells, cell, ground));
        (ground, deck)
    });
    let Some((entity, status)) = substrate.entities.get_mut_with_status(id) else {
        return;
    };
    let deck = if status.on_bridge() { None } else { deck };
    let on_bridge = deck.is_some();
    status.on_bridge_mut().store(on_bridge);
    let z = deck.unwrap_or(ground);
    let marked = DriveCoord {
        x: coord.x,
        y: coord.y,
        z,
    };
    if let Some(locomotor) = entity.locomotor.as_mut() {
        locomotor.store_ground_layer(on_bridge);
        if let Some(runtime) = locomotor.teleport_runtime_mut() {
            runtime.set_resolved_destination(marked);
        }
    }
    Simulation::object_raw_receiver_at(
        &mut *substrate,
        &map.path_grid,
        &map.resolved_terrain,
        id,
        marked,
        true,
        rules.ares_form(),
    );
    Simulation::object_raw_receiver_at(
        &mut *substrate,
        &map.path_grid,
        &map.resolved_terrain,
        id,
        marked,
        true,
        rules.ares_form(),
    );
}

/// `TeleportLocomotionClass::Update_Position @ 0x00718260` on `coord`
/// (the owner's `+0x288`) without its placing flag
/// (`0x00718275..0x00718658`; placing is [`chrono_place`]): each
/// object on the coordinate's cell list (the bridge list where the cell
/// has a bridge) is tested:
/// - an infantryman, not under the Iron Curtain, when the owner is one
///   too: killed when his coordinate is exactly `coord`, otherwise left;
/// - any other Foot not under the Iron Curtain: killed;
/// - anything under the Iron Curtain: the owner is killed;
/// - anything else (a building, a tree): the cell is blocked.
///
/// The kills take the victim's authored Strength as `C4Warhead=` damage
/// with no attacker or house, ignoring defenses. Vanilla reads each
/// object's successor after its test (`0x0071842F`); a killed Foot's
/// UnInit has cleared it, which ends the walk. Ares's walk (`1004B980`,
/// [`ares_chrono_make_room`]) reads it before. Then the tail
/// ([`chrono_walk_tail`]) answers whether the owner landed.
///
/// Then the calling state does what `answer` names with the answer
/// ([`chrono_answer`]). A kill's notes, which gamemd makes inside the
/// call, make the rest of the walk, the tail and that answer wait behind
/// them as
/// [`CallFollowUp::ChronoWalk`](crate::sim::world::CallFollowUp::ChronoWalk).
/// The caller applies the notes right after the call either way.
pub(crate) fn chrono_update_position(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    binary_frame: u32,
    id: u64,
    coord: DriveCoord,
    answer: ChronoAnswer,
    rules: &RuleSet,
) {
    let Some(owner) = substrate.entities.get(id) else {
        return;
    };
    let owner_infantry = owner.category() == EntityCategory::Infantry;
    let target = (coord.x / 256, coord.y / 256);
    let member = crate::sim::superweapon::cell_grid::selected_cell_list(
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        target.0 as i16,
        target.1 as i16,
    )
    .and_then(|(cell, layer)| {
        cell_objects(&substrate.occupancy, terrain_objects, cell, layer).next()
    });
    chrono_walk_resume(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        map,
        binary_frame,
        ChronoWalk {
            id,
            coord,
            member,
            after: false,
            owner_infantry,
            blocked: false,
            answer,
        },
        rules,
    )
}

impl Simulation {
    /// The applier's call of [`chrono_walk_resume`]
    /// ([`CallFollowUp::ChronoWalk`](crate::sim::world::CallFollowUp::ChronoWalk)),
    /// out of line: its owners would widen the applier's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn chrono_walk_resume(&mut self, walk: ChronoWalk, rules: &RuleSet) {
        chrono_walk_resume(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.map,
            self.session.binary_frame(),
            walk,
            rules,
        )
    }
}

/// Update_Position's walk from `walk.member` and the calling state's use
/// of the answer: from the first object for [`chrono_update_position`],
/// after a kill's notes for
/// [`CallFollowUp::ChronoWalk`](crate::sim::world::CallFollowUp::ChronoWalk).
pub(crate) fn chrono_walk_resume(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    binary_frame: u32,
    walk: ChronoWalk,
    rules: &RuleSet,
) {
    if let Some(landed) = chrono_walk(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        map,
        binary_frame,
        walk,
        rules,
    ) {
        let chrono_delay = substrate
            .entities
            .get(walk.id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .map(|object| object.chrono_delay(rules))
            .unwrap_or(rules.general.chrono_delay);
        chrono_answer(&mut *substrate, walk.id, walk.answer, landed, chrono_delay);
    }
}

/// Update_Position's walk from `walk.member`, then its tail: `None` when
/// an object's kill left notes, after which the walk waits behind them.
fn chrono_walk(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    binary_frame: u32,
    mut walk: ChronoWalk,
    rules: &RuleSet,
) -> Option<bool> {
    let mut next = chrono_walk_next(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.entities,
        terrain_objects,
        map,
        &walk,
    );
    while let Some(member) = next {
        let left = substrate.call_follow_ups.len();
        if rules.ares() {
            // Ares 3.0 1004B980 (hook 0x718275) replaces the walk: it
            // reads each object's link before the object's kill.
            walk.member = next_cell_object(
                playfield_bounds,
                playfield_size_height,
                &substrate.occupancy,
                &substrate.entities,
                terrain_objects,
                map.resolved_terrain.as_ref(),
                member,
            );
            walk.after = false;
            ares_chrono_make_room(
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &mut *interner,
                map.resolved_terrain.as_ref(),
                binary_frame,
                walk.id,
                walk.owner_infantry,
                member,
                walk.coord,
                &mut walk.blocked,
                rules,
            );
        } else {
            walk.member = Some(member);
            walk.after = true;
            chrono_telefrag(
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &mut *interner,
                map.resolved_terrain.as_ref(),
                binary_frame,
                walk.id,
                walk.owner_infantry,
                member,
                walk.coord,
                &mut walk.blocked,
                rules,
            );
        }
        if substrate.call_follow_ups.len() > left {
            substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::ChronoWalk(walk));
            return None;
        }
        next = chrono_walk_next(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.entities,
            terrain_objects,
            map,
            &walk,
        );
    }
    Some(chrono_walk_tail(
        playfield_bounds,
        playfield_size_height,
        substrate,
        &*interner,
        terrain_objects,
        map,
        binary_frame,
        &walk,
        rules,
    ))
}

/// The object `walk` tests next: `walk.member`'s live successor when
/// it was the last one tested, otherwise `walk.member`.
fn chrono_walk_next(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    walk: &ChronoWalk,
) -> Option<CellObjectMember> {
    let member = walk.member?;
    if !walk.after {
        return Some(member);
    }
    next_cell_object(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        entities,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        member,
    )
}

/// Update_Position's tail after the walk (`0x0071843A..0x00718658`,
/// Ares's own bridge test at `1004BB28`): a bridge cell without
/// `+0x140 & 0x200` is blocked too. A blocked cell moves `+0x288` to the
/// nearby passable cell (Track, the MovementZone with Fly and Destroyer
/// read as Normal and AmphibiousDestroyer as Amphibious, the zone of the
/// owner's own cell, read now (`0x00718473`), with the bridge test on, the
/// target cell's bridge bit), keeping its offset from the cell's
/// coordinate, and answers false. Otherwise one raw PUT at the Marked
/// coordinate, read now (`0x0071872C`), and true; under
/// [`RuleSet::chrono_walk_skips_dead_owner_mark`] not for an owner that is
/// dead, in Limbo or sinking. (The cell `+0x44` table test at `0x007184CE`
/// cannot block: its other operand is a function address, always nonzero.)
fn chrono_walk_tail(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    binary_frame: u32,
    walk: &ChronoWalk,
    rules: &RuleSet,
) -> bool {
    let (id, coord) = (walk.id, walk.coord);
    let mut blocked = walk.blocked;
    if let Some(terrain) = map.resolved_terrain.as_ref() {
        let cells = NativeCellQuery::canonical(terrain);
        let flags = cells.flags(cells.lookup_world(coord.x, coord.y));
        if flags & CELL_FLAG_BRIDGE != 0 && flags & CELL_FLAG_BRIDGE_DECK == 0 {
            blocked = true;
        }
    }
    let Some((entity, status)) = substrate.entities.get_with_status(id) else {
        return !blocked;
    };
    let (location, marked) =
        chrono_location_and_marked(entity, status.on_bridge(), map.resolved_terrain.as_ref());
    if blocked {
        chrono_retarget_blocked(
            playfield_bounds,
            playfield_size_height,
            &mut *substrate,
            interner,
            terrain_objects,
            map.zone_grid.as_ref(),
            map.path_grid.as_deref(),
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            binary_frame,
            id,
            coord,
            location,
            rules,
        );
        return false;
    }
    // Fix Original Gameplay Bugs (Phobos's
    // TeleportLocomotionClass_MakeRoom_OccupationFix, hook 0x71872C): an
    // owner the walk killed, or one in Limbo or sinking, leaves the put out.
    // The original puts it anyway, and nothing ever takes it off again: an
    // invisible obstacle where the dead owner was marked.
    if rules.chrono_walk_skips_dead_owner_mark()
        && !substrate
            .entities
            .get_with_hot(id)
            .is_some_and(|(entity, hot)| {
                hot.status().is_object_alive()
                    && !hot.status().in_limbo()
                    && hot.health().current() > 0
                    && !entity.sinking().is_active()
            })
    {
        return true;
    }
    Simulation::object_raw_receiver_at(
        &mut *substrate,
        &map.path_grid,
        &map.resolved_terrain,
        id,
        marked,
        true,
        rules.ares_form(),
    );
    true
}

/// TeleportLocomotionClass_MakeRoom (Ares 3.0 `1004B980`, hook
/// `0x718275`, resuming at `0x7184CE`) for one object of the destination
/// cell's list: an object is protected while under the Iron Curtain or
/// when its TechnoTypeExt `Chronoshift.Crushable` is off. With RulesExt
/// `ChronoInfantryCrush=no` arriving infantry dies on anything but
/// infantry; infantry on infantry kills only the unprotected one at
/// exactly `coord`; a protected object kills the arriving one, an
/// unprotected Foot dies, and anything else sends the arrival to
/// another cell. Every kill is the victim's Strength as `C4Warhead=`,
/// ignoring defenses, with no attacker or house.
fn ares_chrono_make_room(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    owner_infantry: bool,
    member: CellObjectMember,
    coord: DriveCoord,
    blocked: &mut bool,
    rules: &RuleSet,
) {
    let crush_infantry = rules.ares_chrono_infantry_crush();
    // A TerrainClass is no infantry, no Techno and never curtained.
    let (other, object_infantry, protected, object_foot) = match member {
        CellObjectMember::Entity(other) => {
            let frame = binary_frame;
            let Some(entity) = entities.get(other) else {
                return;
            };
            let crushable = interner
                .object_type(entity.type_ref(), rules)
                .is_none_or(|object| object.ares_chronoshift().crushable);
            (
                Some(other),
                entity.category() == EntityCategory::Infantry,
                crate::sim::superweapon::invulnerability::is_invulnerable(
                    entity.invulnerability(),
                    frame,
                ) || !crushable,
                foot(entity.category()),
            )
        }
        _ => (None, false, false, false),
    };
    let victim = if !crush_infantry && owner_infantry && !object_infantry {
        Some(id)
    } else if !protected && object_infantry && owner_infantry {
        other.filter(|&other| {
            entities
                .get_with_status(other)
                .is_some_and(|(entity, status)| {
                    super::ground_pose::object_get_coords(entity, status.on_bridge(), terrain)
                        == coord
                })
        })
    } else if protected {
        Some(id)
    } else if object_foot {
        other
    } else {
        *blocked = true;
        None
    };
    if let Some(victim) = victim {
        chrono_c4_kill(entities, call_follow_ups, interner, victim, rules);
    }
}

/// One object of Update_Position's walk (`0x007182DC..0x0071842A`).
fn chrono_telefrag(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    owner_infantry: bool,
    member: CellObjectMember,
    coord: DriveCoord,
    blocked: &mut bool,
    rules: &RuleSet,
) {
    let CellObjectMember::Entity(other) = member else {
        // A TerrainClass is no Foot and never under the Iron Curtain.
        *blocked = true;
        return;
    };
    let frame = binary_frame;
    let Some((entity, status)) = entities.get_with_status(other) else {
        return;
    };
    let iron_curtained =
        crate::sim::superweapon::invulnerability::is_invulnerable(entity.invulnerability(), frame);
    if !iron_curtained && entity.category() == EntityCategory::Infantry && owner_infantry {
        let at = super::ground_pose::object_get_coords(entity, status.on_bridge(), terrain);
        if at == coord {
            chrono_c4_kill(entities, call_follow_ups, interner, other, rules);
        }
    } else if !iron_curtained && foot(entity.category()) {
        chrono_c4_kill(entities, call_follow_ups, interner, other, rules);
    } else if iron_curtained {
        chrono_c4_kill(entities, call_follow_ups, interner, id, rules);
    } else {
        *blocked = true;
    }
}

/// `ReceiveDamage(&Strength, 0, C4Warhead, NULL, true, false, NULL)` on
/// `victim`: Update_Position's kills (`0x0071836E`, `0x007183C8`,
/// `0x0071840F`) and PostWarpValidation's (`0x00718804`, `0x00718B53`),
/// left for the world caller ([`DamageNote`]), which commits it before
/// it reads on.
fn chrono_c4_kill(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    victim: u64,
    rules: &RuleSet,
) {
    let Some(strength) = entities
        .get(victim)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.strength)
    else {
        return;
    };
    let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
        victim,
        strength,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        interner.intern(&rules.bridge_warheads.c4_name),
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    call_follow_ups.damage(DamageNote::Object(event));
}

/// Update_Position's blocked arm (`0x007184FA..0x00718658`): `+0x288`
/// moves to the nearby passable cell, keeping `coord`'s offset from its
/// own cell's coordinate (CellClass vt+0x48). No cell found reads cell
/// (0, 0), as the search's miss cell (`0x00ABD480`) holds.
fn chrono_retarget_blocked(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    coord: DriveCoord,
    location: DriveCoord,
    rules: &RuleSet,
) {
    let Some(movement_zone) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| match object.movement_zone {
            MovementZone::Fly | MovementZone::Destroyer => MovementZone::Normal,
            MovementZone::AmphibiousDestroyer => MovementZone::Amphibious,
            zone => zone,
        })
    else {
        return;
    };
    let target = (coord.x / 256, coord.y / 256);
    let current = (location.x / 256, location.y / 256);
    let (zone, bridge) = resolved_terrain.map_or((None, false), |terrain| {
        let cells = NativeCellQuery::canonical(terrain);
        let bridge =
            cells.flags(cells.lookup((target.0 as i16, target.1 as i16))) & CELL_FLAG_BRIDGE != 0;
        let zone = zone_grid.and_then(|zones| {
            zones.get_zone_id_native(
                terrain,
                (current.0 as u16, current.1 as u16),
                movement_zone,
                true,
            )
        });
        (zone, bridge)
    });
    let found = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        target,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Track,
                required_zone_id: zone,
                movement_zone,
                bridge_aware_zone: bridge,
            },
            NearbyFootprint::SINGLE,
        ),
    )
    .unwrap_or((0, 0));
    let terrain = resolved_terrain;
    let from = crate::sim::projectile::cell_ground_coord(terrain, target.0 as u16, target.1 as u16);
    let to = crate::sim::projectile::cell_ground_coord(terrain, found.0, found.1);
    let destination = DriveCoord {
        x: to.x.wrapping_add(coord.x.wrapping_sub(from.x)),
        y: to.y.wrapping_add(coord.y.wrapping_sub(from.y)),
        z: to.z.wrapping_add(coord.z.wrapping_sub(from.z)),
    };
    if let Some(warp) = substrate.chrono_warp_mut(id) {
        warp.set_destination(destination);
    }
}

impl Simulation {
    /// `TeleportLocomotionClass::PostWarpValidation @ 0x007187A0` on the
    /// Marked coordinate `coord`, at state 5:
    /// 1. anything under the Iron Curtain on the cell's ground list (`+0xE4`)
    ///    kills the owner, reading each successor after the call;
    /// 2. a Naval type is out of place on a bridge cell or a Road cell
    ///    (LandType 1, `+0xEC`); a Hover type (SpeedType 3) is at home on
    ///    water unless it is `PoweredUnit=` and its house has no powered
    ///    center (`0x00718864..0x007188AF`, `sim::powered_unit`);
    /// 3. on a Water cell (LandType 2) with no bridge, an object that is not
    ///    Hover, Naval or Infantry sinks, its slaves go free, and its kill is
    ///    booked for the warping house (`0x00718968..0x007189F4`);
    /// 4. otherwise, when its own `Can_Enter_Cell(cell, -1, -1, NULL, 1)`
    ///    answers 7, or a Naval type is out of place: on a water tile
    ///    (`0x004865D0`) a non-infantry object sinks and its slaves go free,
    ///    with no kill booked (`0x00718ABF..0x00718B1B`); anything else is
    ///    killed (`0x00718B53`).
    fn chrono_post_warp_validation(
        &mut self,
        id: u64,
        coord: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return;
        };
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup_world(coord.x, coord.y);
        let (cx, cy) = cells.coord(cell);
        let flags = cells.flags(cell);
        let land = cells.land_type(cell);
        let water_tile = terrain.native_cell_is_water_tile(cell);
        if matches!(cell, crate::map::cell_index::NativeCellIdentity::Real(_)) {
            let frame = self.session.binary_frame();
            let mut next = cell_objects(
                &self.substrate.occupancy,
                &self.terrain_objects,
                (cx as u16, cy as u16),
                MovementLayer::Ground,
            )
            .next();
            while let Some(member) = next {
                // Ares 3.0 TeleportLocomotionClass_Unwarp_PreventSelfCrush
                // (10037BC0, hook 0x7187DA) skips the warper itself.
                if let CellObjectMember::Entity(other) = member
                    && !(rules.ares() && other == id)
                    && self.substrate.entities.get(other).is_some_and(|entity| {
                        crate::sim::superweapon::invulnerability::is_invulnerable(
                            entity.invulnerability(),
                            frame,
                        )
                    })
                {
                    chrono_c4_kill(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                }
                next = next_cell_object(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    member,
                );
            }
        }
        let Some((category, naval, hover)) = self.substrate.entities.get(id).and_then(|entity| {
            self.object_type(entity.type_ref(), rules).map(|object| {
                (
                    entity.category(),
                    object.naval,
                    // Ares 3.0 TeleportLocomotionClass_UnfreezeObject_SinkOrSwim
                    // (1005D420, hook 0x718871): an Amphibious,
                    // AmphibiousCrusher, AmphibiousDestroyer or WaterBeach
                    // MovementZone floats too, powered or not.
                    rules.chrono_floats_amphibious()
                        && matches!(
                            object.movement_zone,
                            MovementZone::Amphibious
                                | MovementZone::AmphibiousCrusher
                                | MovementZone::AmphibiousDestroyer
                                | MovementZone::WaterBeach
                        )
                        || object.speed_type == SpeedType::Hover
                            && !(object.powered_unit
                                && !has_powered_center(&self.houses, entity.owner())),
                )
            })
        }) else {
            return;
        };
        // Ares 3.0 TeleportLocomotionClass_Unwarp_SinkJumpJets (10037BE0,
        // hook 0x7188F2): on a water tile (`0x004865D0`) a Unit offline for
        // want of power (`+0x1C8`) does not float, and a `SpeedType=Hover`
        // `JumpJet=` Unit goes straight to `0x00718A66`, whose water-tile,
        // non-infantry arm sinks it with no kill booked.
        let hover = if rules.ares() {
            let unit = (water_tile && category == EntityCategory::Unit)
                .then(|| {
                    let (entity, status) = self.substrate.entities.get_with_status(id)?;
                    let object = self.object_type(entity.type_ref(), rules)?;
                    Some((
                        status.is_offline(),
                        object.speed_type == SpeedType::Hover && object.jumpjet,
                    ))
                })
                .flatten();
            if unit.is_some_and(|(_, jumpjet)| jumpjet) {
                self.chrono_warp_sink(id, rules, registry, effects);
                return;
            }
            hover && !unit.is_some_and(|(offline, _)| offline)
        } else {
            hover
        };
        let road = land == LandType::Road.as_index() as i32;
        let bridge = flags & CELL_FLAG_BRIDGE != 0;
        let naval_out_of_place = naval && (bridge || road);
        let infantry = category == EntityCategory::Infantry;
        if land == LandType::Water.as_index() as i32 && !hover && !naval && !infantry && !bridge {
            self.chrono_warp_sink(id, rules, registry, effects);
            // `0x007189BE..0x007189F5`: the kill goes to the Magnetron that
            // dropped the object, else the warping house.
            self.record_manipulated_kill(
                id,
                id,
                crate::sim::world::UninitContext::new(rules).with_effects(effects),
            );
            return;
        }
        let code = self
            .entry_reads(rules)
            .mover_can_enter(
                id,
                (cx, cy),
                InfantryEntryArgs {
                    direction: -1,
                    height: -1,
                    previous_cell: None,
                },
                EntryQueryMode::CheckLocomotor,
            )
            .unwrap_or_else(|error| {
                log::debug!("chrono warp {id} entry at ({cx}, {cy}): {error}");
                0
            });
        if code != 7 && !naval_out_of_place {
            return;
        }
        if water_tile && !infantry {
            self.chrono_warp_sink(id, rules, registry, effects);
        } else {
            chrono_c4_kill(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &mut self.interner,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
    }

    /// PostWarpValidation's sink: `+0x3CD` and the Stun, then FreeSlaves with
    /// the dropping Magnetron (`+0x428`) and the warping house (`+0x42C`), and
    /// the slave manager deleted (`0x00718968..0x007189B4`).
    fn chrono_warp_sink(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        begin_living_ship_sinking(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            id,
            crate::sim::world::LivingSinkTrigger::PostWarpValidation,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let Some((killer, house)) = self.substrate.entities.get(id).map(|entity| {
            (
                entity.seldom.drop_credit.manipulated_by(),
                entity.seldom.drop_credit.warped_by_house(),
            )
        }) else {
            return;
        };
        self.free_slaves(id, killer, house, rules, registry, effects);
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// The warp on the active Teleport or one suspended by the Unit setter.
    fn chrono_warp_mut(&mut self, id: u64) -> Option<&mut ChronoWarp> {
        self.entities.get_mut(id)?.chrono_warp_mut()
    }
}
