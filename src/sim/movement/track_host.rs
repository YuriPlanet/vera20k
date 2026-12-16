//! Drive4B0F20/Ship6A0980 world execution for every retained track. The retained cursor belongs
//! to the locomotor; TrackProcess owns just this call's paid budget and raw
//! descriptor. Every world receiver ends the entity borrow before continuing.
//!
//! Native boundaries and executable scalar witnesses are documented by
//! track_process.rs. PerCell currently admits MCV, ordered crush, sensor and
//! playfield receivers. Discovery/tag4, crates and the refinery radio branch
//! remain explicit receiver gaps; this host does not replay object AI for them.

use super::ground_pose::position_world_coord;
use super::locomotor::MovementLayer;
use super::track_process::{TrackFamily, TrackInvocation, TrackPayment, TrackProcess};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, TrackProgress};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::mega_mission::foot_refresh_mega_mission;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::cell_contact::uncloak_contacts_at_cell;
use crate::sim::movement::foot_approach::object_crushable_by_unit;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::locomotor_owner::try_end_piggyback;
use crate::sim::movement::nav_list::handle_navigation_list;
use crate::sim::movement::track_fresh::scatter_blocked_track_list;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::tube_movement::track_tube_head;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_objects;
use crate::sim::world::cell_overlay;
use crate::sim::world::entity_object_type;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::next_cell_object;
use crate::sim::world::{FrameEffects, Simulation};
use std::sync::Arc;

#[path = "track_merge.rs"]
mod track_merge;

pub(super) fn at_merge_fork(raw: u8, cursor: i32) -> bool {
    track_merge::at_fork(raw, cursor)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackWorldEvent {
    MarkRemove,
    SetCoords,
    MarkPut,
    PerCell,
    Arrival,
}

/// One Process_Track call: its paid placements and the native AL. AL is
/// true only from the terminal tail (Drive 0x4B2283 / 0x4B22A1): after the
/// terminal PerCell a null, dead, limbo or falling owner (0x4B2218), a true
/// Enter_Idle_Mode (0x4B2273) or a true vt+504 (0x4B2291). The outer Process
/// then returns at once (0x4B057D / 0x69FC8D).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TrackPass {
    pub moved: u32,
    pub aborted: bool,
    pub bridge_state_changed: bool,
}

impl TrackPass {
    fn abort(mut self) -> Self {
        self.aborted = true;
        self
    }
}

/// The Drive/Ship locomotor's track selector and cursor (`+0x58`/`+0x5C`).
fn progress(entity: &GameEntity, family: TrackFamily) -> Option<TrackProgress> {
    entity.locomotor.as_ref()?.track_progress(family)
}

/// The Drive/Ship locomotor's HeadToCoord (`+0x40`), null when absent.
fn head(entity: &GameEntity, family: TrackFamily) -> DriveCoord {
    entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.track_head(family))
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 })
}

fn head_or_null(entity: Option<&GameEntity>, family: TrackFamily) -> DriveCoord {
    entity
        .map(|entity| head(entity, family))
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 })
}

/// Stores the Drive/Ship locomotor's HeadToCoord (`+0x40`).
fn set_head(entity: &mut GameEntity, family: TrackFamily, value: Option<DriveCoord>) {
    if let Some(loco) = entity.locomotor.as_mut() {
        loco.store_track_head(family, value);
    }
}

/// Stores the Drive/Ship locomotor's `+0x63`, which Process_Drive_Track's
/// admission reads (Drive `0x004B0F2C`, Ship `0x006A05FC`).
fn set_track_valid(entity: &mut GameEntity, family: TrackFamily, value: bool) {
    if let Some(loco) = entity.locomotor.as_mut() {
        loco.store_track_valid(family, value);
    }
}

fn cell(coord: DriveCoord) -> (u16, u16) {
    ((coord.x / 256) as u16, (coord.y / 256) as u16)
}

impl Simulation {
    /// `CellClass::PickupCrate @ 0x00481A00` for the Foot `id` committing to
    /// `cell`, as the movement hosts the world reaches call it; its AL.
    /// Without the OverlayType table the cell answers as one without a
    /// crate, native's `0x00481A39` return: a Rust availability gate with no
    /// native counterpart. The frame's movement hosts bind both; the pickups
    /// a head commit leaves for the world
    /// ([`crate::sim::world::CallFollowUp::PickupCrate`]) take the
    /// rules' table when the world applies them.
    pub(crate) fn pickup_crate_at(
        &mut self,
        id: u64,
        cell: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        match registry {
            Some(registry) => {
                crate::sim::crates::pickup_crate(self, rules, registry, cell, id, effects)
            }
            None => true,
        }
    }
}

/// [`Self::pickup_crate_at`] for a head commit the world no longer
/// reaches: a cell holding a crate ([`crate::sim::crates::crate_pickup_due`])
/// leaves the pickup for the world
/// ([`CallFollowUp::PickupCrate`](crate::sim::world::CallFollowUp::PickupCrate),
/// sim-scale deviation), and the host goes on as on a true answer.
pub(crate) fn leave_crate_pickup(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    call_follow_ups: &mut CallFollowUps,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    cell: (i16, i16),
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(registry) = registry else {
        return;
    };
    if crate::sim::crates::crate_pickup_due(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlays,
        registry,
        cell,
    ) {
        call_follow_ups.push(crate::sim::world::CallFollowUp::PickupCrate { id, cell });
    }
}

/// The active locomotor's Force_Track, on the ILoco interface (+4
/// receiver): Drive `0x004B0C40` and its twin Ship `0x006A0310`, whose
/// bodies differ only in their null coordinate and their occupation
/// callee (`0x004B0AD0`, `0x006A01A0`). Every other class has the base's
/// empty body (`0x0055AC10`). Selector/cursor publication precedes the
/// null-coordinate return. Head, destination, residual and owner speed
/// have independent lifetimes.
pub(crate) fn force_track(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    selector: i32,
    supplied: DriveCoord,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    use crate::rules::locomotor_type::LocomotorKind;
    let ares = rules.ares_form();
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    let Some(family) = entity
        .locomotor
        .as_ref()
        .and_then(|loco| match loco.active_kind() {
            LocomotorKind::Drive => Some(TrackFamily::Drive),
            LocomotorKind::Ship => Some(TrackFamily::Ship),
            _ => None,
        })
    else {
        return false;
    };
    let loco = entity.locomotor.as_mut().unwrap();
    loco.ensure_installed_track_state();
    let mut progress = loco.track_progress(family).unwrap();
    progress.select_forced(selector);
    loco.store_track_progress(family, progress);
    if supplied == (DriveCoord { x: 0, y: 0, z: 0 }) {
        return false;
    }
    loco.store_track_head(family, Some(supplied));
    loco.store_track_valid(family, true);
    //4B0D14/4B0D1B (Ship 6A03E4/6A03EB): address the supplied cell, then
    // the crate pickup, left for the world (sim-scale deviation: native's
    // false answer at 4B0D22 dropped the head like a limbo owner's).
    leave_crate_pickup(
        playfield_bounds,
        playfield_size_height,
        &mut substrate.call_follow_ups,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        overlays,
        id,
        super::foot_path::coord_cell(supplied),
        registry,
    );
    let survives = substrate
        .entities
        .status(id)
        .is_some_and(|status| !status.in_limbo());
    if !survives {
        if let Some((entity, status)) = substrate.entities.get_mut_with_status(id)
            && status.is_object_alive()
            && let Some(loco) = entity.locomotor.as_mut()
        {
            loco.store_track_head(family, None);
            loco.store_track_valid(family, false);
        }
        return false;
    }
    Simulation::track_apply_occupation_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        family,
        supplied,
        true,
        ares,
    );
    let Some(loco) = substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .filter(|loco| loco.has_track_state(family))
    else {
        return false;
    };
    loco.store_track_destination(family, Some(supplied));
    loco.store_track_target_fraction_native(family, crate::util::native_x87::NativeF64Bits::ONE);
    true
}

/// The track Process entry's admission and scalar prefix: answers the
/// paid loop's fresh budget, which the caller pays
/// ([`Simulation::try_run_track_points_observed`]), or `None` when Process
/// returns before the loop.
pub(crate) fn track_process_prefix(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    map: &mut WorldMap,
    invocation: TrackInvocation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<Option<i32>, String> {
    let (object, mover_facts, on_bridge) = match substrate
        .entities
        .get_in_hot_slot(invocation.entity_id)
    {
        Some((slot, e)) => (
            interner.object_type(e.type_ref(), rules),
            substrate.entities.mover_facts_at(slot),
            substrate.entities.status_at(slot).on_bridge(),
        ),
        None => return Ok(None),
    };
    let Some(entity) = substrate.entities.get_mut(invocation.entity_id) else {
        return Ok(None);
    };
    if !super::track_turn::admit_track_entry(entity, object.is_some_and(|o| o.has_turret)) {
        return Ok(None);
    }
    // One native entry owns admission, scalar prefix and paid loop, in that
    // order. No scalar speed update crosses the world receiver handoff.
    // The prefix also runs for `retry`, whose budget masks its speed.
    let current_grid = map.path_grid.as_deref();
    let (fresh_budget, first_car) = super::track_speed::advance(
        entity,
        on_bridge,
        mover_facts,
        object,
        rules,
        houses,
        map.resolved_terrain.as_ref(),
        current_grid,
    );
    if let Some(first) = first_car {
        let bits = entity.foot_speed.native_applied_fraction().bits();
        let mut cars = super::navcom::TrackFollowers::new(invocation.entity_id, first);
        while let Some(id) = cars.next(&substrate.entities) {
            if let Some(car) = substrate.entities.get_mut(id) {
                car.foot_speed.set_speed_fraction_native_bits(bits);
            }
        }
    }
    // Drive4B1297 / Ship6A095F: a tube word with no selected track enters
    // the tube instead of the paid loop.
    if track_tube_head(
        playfield_bounds,
        substrate,
        interner,
        lifecycle_test_events,
        &mut map.zone_grid,
        &mut map.path_grid,
        &map.structure_navigation_cells,
        &mut map.resolved_terrain,
        &mut map.overlay_grid,
        invocation.entity_id,
        invocation.family,
        rules,
        registry,
    )? {
        return Ok(None);
    }
    Ok(Some(fresh_budget))
}

impl Simulation {
    /// Geometry/receiver fixtures explicitly supply the paid budget; they do
    /// not certify the native entry or scalar prefix. Production enters above.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn run_track_points(
        &mut self,
        invocation: TrackInvocation,
        fresh_budget: i32,
        rules: Option<&RuleSet>,
        registry: Option<&OverlayTypeRegistry>,
    ) -> u32 {
        self.run_track_points_observed(invocation, fresh_budget, rules, registry, &mut |_, _, _| {})
    }
}

pub(super) fn track_survives(entities: &EntityStore, id: u64) -> bool {
    entities.get_with_status(id).is_some_and(|(entity, status)| {
        status.is_object_alive() && !status.in_limbo() && !entity.is_falling_down()
    })
}

impl Simulation {
    /// The track (`+0x58`/`+0x5C`), HeadToCoord (`+0x40`) and owner Location (`+0x9C`)
    /// that Process_Drive_Track (Drive `0x004B0F20`, Ship `0x006A05F0`) reads.
    fn track_state(
        substrate: &ObjectSubstrate,
        id: u64,
        family: TrackFamily,
    ) -> Option<(TrackProgress, DriveCoord, DriveCoord)> {
        let entity = substrate.entities.get(id)?;
        Some((
            progress(entity, family)?,
            head(entity, family),
            position_world_coord(&entity.position),
        ))
    }

    /// Shared paid-loop body. The observer tests synchronous receiver effects;
    /// the caller has already completed admission and the scalar prefix.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn run_track_points_observed(
        &mut self,
        invocation: TrackInvocation,
        fresh_budget: i32,
        rules: Option<&RuleSet>,
        registry: Option<&OverlayTypeRegistry>,
        observe: &mut impl FnMut(&mut Simulation, u64, TrackWorldEvent),
    ) -> u32 {
        self.try_run_track_points_observed(
            invocation,
            fresh_budget,
            rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
            registry,
            observe,
            &mut FrameEffects::default(),
        )
        .expect("track fixture must provide every coordinate receiver")
        .moved
    }

    pub(crate) fn try_run_track_points_observed(
        &mut self,
        invocation: TrackInvocation,
        fresh_budget: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        observe: &mut impl FnMut(&mut Simulation, u64, TrackWorldEvent),
        effects: &mut FrameEffects<'_>,
    ) -> Result<TrackPass, String> {
        let TrackInvocation {
            entity_id: id,
            family,
            retry,
            ..
        } = invocation;
        let Some((state, _, _)) = Self::track_state(&self.substrate, id, family) else {
            return Ok(TrackPass::default());
        };
        let mut call = TrackProcess::begin(family, &state, fresh_budget, retry);
        let mut pass = TrackPass::default();
        let candidate_direction = self.substrate.entities.get(id).and_then(|entity| {
            entity
                .navigation
                .path_replay()
                .remaining_directions()
                .first()
                .copied()
        });
        let mut chain_allowed = candidate_direction
            .zip(call.chain_target_facing())
            .is_some_and(|(direction, facing)| {
                direction < 8 && crate::util::direction::direction_from_facing(facing) != direction
            });
        loop {
            let Some((state, stored_head, current)) =
                Self::track_state(&self.substrate, id, family)
            else {
                return Ok(pass);
            };
            let Some(payment) = call.pay_current(&state) else {
                return Ok(pass);
            };
            let TrackPayment::Sample(sample) = payment else {
                break;
            };
            if sample.terminal {
                call.adjust_terminal_budget(current, stored_head);
                // Drive4B1FEF/Ship6A1632 restore the Foot occupation enable
                // before terminal coordinates/Mark, then retire the selector.
                self.substrate.entities.resume_foot_occupation(id);
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.navigation.path_runtime_mut().clear_blockage();
                }
                self.track_place(
                    id,
                    stored_head,
                    cell(current),
                    true,
                    None,
                    rules,
                    registry,
                    observe,
                    effects,
                );
                pass.moved = pass.moved.saturating_add(1);
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    set_head(entity, family, None);
                    // Drive4B2104 / Ship6A1747 clear the active class's +63
                    // before selector retirement and the terminal PerCell.
                    set_track_valid(entity, family, false);
                    if let Some(mut state) = progress(entity, family) {
                        state.clear_selector();
                        entity
                            .locomotor
                            .as_mut()
                            .unwrap()
                            .store_track_progress(family, state);
                    }
                }
                // Native clears Head_To and selector before target+4C, then
                // queries the owner's physical cell and fresh +4C height.
                let reached = track_reached_destination(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    &self.house_alliances,
                    self.session.binary_frame(),
                    id,
                    family,
                    rules,
                )?;
                if let Some(entity) = self.substrate.entities.get_mut(id)
                    && reached
                    && let Some(loco) = entity.locomotor.as_mut()
                {
                    loco.store_track_destination(family, None);
                }
                pass.bridge_state_changed |= self
                    .per_cell_process(
                        id,
                        super::per_cell::PerCellReason::Arrival,
                        rules,
                        registry,
                        effects,
                    )
                    .map_err(|error| error.cause)?;
                observe(self, id, TrackWorldEvent::PerCell);
                if !track_survives(&self.substrate.entities, id) {
                    return Ok(pass.abort());
                }
                if reached {
                    let (entity, hot) = self.substrate.entities.hot_slot_mut(id).unwrap();
                    let mission = hot.mission();
                    entity.navigation.stop_moving();
                    entity.navigation.path_replay_mut().clear_live_head();
                    entity.navigation.settle_destination_setter();
                    // Drive 0x004B2259 / Ship 0x006A1898: Get_Mission
                    // (0x005B3040) reads the queued mission when current is NONE.
                    if mission.effective().known() == Some(MissionType::Move) {
                        let returns = crate::sim::world::enter_idle_mode(
                            self,
                            id,
                            rules,
                            Some(rules.overlay_registry()),
                            effects,
                        );
                        observe(self, id, TrackWorldEvent::Arrival);
                        if returns {
                            return Ok(pass.abort());
                        }
                    }
                }
                if track_navigation_idles(&self.substrate.entities, id)
                    && crate::sim::world::enter_idle_mode(
                        self,
                        id,
                        rules,
                        Some(rules.overlay_registry()),
                        effects,
                    )
                {
                    return Ok(pass.abort());
                }
                if !self.substrate.entities.is_object_alive(id) {
                    return Ok(pass);
                }
                // +504 false/alive admits the residual tail directly. It must
                // never restart the paid loop with a newly selected curve.
                break;
            }

            if track_occupation_enabled(&self.substrate.entities, id) {
                Self::track_raw_mark(
                    &mut self.substrate,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    id,
                    false,
                    rules.ares_form(),
                );
                // The first paid point drops the enable (Drive `0x004B161A`,
                // Ship `0x006A0CDA`).
                self.substrate.entities.suspend_foot_occupation(id);
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.navigation.path_runtime_mut().clear_blockage();
                }
            }
            let Some((live, live_head, actual)) = Self::track_state(&self.substrate, id, family)
            else {
                return Ok(pass);
            };
            let previous = if live.cursor() == 0 {
                cell(actual)
            } else {
                call.previous_sample(live.cursor())
                    .and_then(|point| point.transform(family, &live, live_head))
                    .map(|(xy, _)| {
                        cell(DriveCoord {
                            x: xy[0],
                            y: xy[1],
                            z: actual.z,
                        })
                    })
                    .unwrap_or_else(|| cell(actual))
            };
            // The point XY was paid earlier; facing independently reloads the
            // live cursor BEFORE placement, then survives Mark callbacks.
            let Some((xy, _)) = sample.transform(family, &live, live_head) else {
                return Ok(pass);
            };
            let paid_facing = call
                .live_facing_sample(live.cursor())
                .and_then(|point| point.transform(family, &live, live_head))
                .map(|(_, facing)| facing);
            self.track_place(
                id,
                DriveCoord {
                    x: xy[0],
                    y: xy[1],
                    z: if family == TrackFamily::Ship {
                        0
                    } else {
                        actual.z
                    },
                },
                previous,
                false,
                Some(family),
                rules,
                registry,
                observe,
                effects,
            );
            pass.moved = pass.moved.saturating_add(1);
            if !self.substrate.entities.is_object_alive(id) {
                return Ok(pass);
            }
            // A live object's SetHeight(0) runs with Marked cleared (Drive
            // `0x004B1A8B`/`0x004B1AA8`, Ship `0x006A10CD`/`0x006A10E7`).
            let marked = self.substrate.replace_foot_marked_byte(id, false);
            if let Some((entity, status)) = self.substrate.entities.get_mut_with_status(id) {
                let on_bridge = status.on_bridge();
                entity.position.set_height(
                    on_bridge,
                    0,
                    self.map.resolved_terrain.as_ref(),
                    self.map.path_grid.as_deref(),
                );
            }
            self.substrate.replace_foot_marked_byte(id, marked);
            if let Some(facing) = paid_facing
                && let Some(body_facing) = self.substrate.entities.body_facing_mut(id)
            {
                body_facing.snap(u16::from(facing) << 8, self.session.binary_frame());
            }
            let Some((live, _, _)) = Self::track_state(&self.substrate, id, family) else {
                return Ok(pass);
            };
            if call.is_at_occupation_handoff(&live) {
                Self::track_raw_mark(
                    &mut self.substrate,
                    &self.map.path_grid,
                    &self.map.resolved_terrain,
                    id,
                    false,
                    rules.ares_form(),
                );
            }
            let Some((live, _, _)) = Self::track_state(&self.substrate, id, family) else {
                return Ok(pass);
            };
            if chain_allowed
                && family == TrackFamily::Drive
                && track_merge::at_fork(sample.raw_index, sample.cursor)
                && rules.general.astar_corridor
                && let Some(direction) = candidate_direction
                && track_merge::try_file_merge(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.map,
                    self.path_batch.as_ref(),
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.fog,
                    &self.house_alliances,
                    &*self.team_script_vm,
                    &self.houses,
                    &self.ares_firestorm,
                    id,
                    &mut call,
                    live,
                    direction,
                    xy,
                    paid_facing,
                    rules,
                )?
            {
                chain_allowed = false;
            }
            if chain_allowed
                && call.is_at_chain_cursor(&live)
                && self.track_try_chain(
                    id,
                    family,
                    &mut call,
                    candidate_direction.unwrap(),
                    rules,
                    registry,
                    observe,
                    effects,
                    &mut pass.bridge_state_changed,
                )?
            {
                chain_allowed = false;
                if !track_survives(&self.substrate.entities, id) {
                    return Ok(pass);
                }
            }
            let Some(entity) = self.substrate.entities.get_mut(id) else {
                return Ok(pass);
            };
            let Some(mut state) = progress(entity, family) else {
                return Ok(pass);
            };
            call.finish_surviving_point(&mut state);
            entity
                .locomotor
                .as_mut()
                .unwrap()
                .store_track_progress(family, state);
        }
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return Ok(pass);
        };
        let Some(mut state) = progress(entity, family) else {
            return Ok(pass);
        };
        call.store_residual(&mut state);
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_progress(family, state);
        let Some((live, stored_head, current)) = Self::track_state(&self.substrate, id, family)
        else {
            return Ok(pass);
        };
        if let Some(step) =
            super::track_process::residual_step(&live, family, current, stored_head)
        {
            let identity = |coord: DriveCoord| {
                self.map.resolved_terrain.as_ref().map(|terrain| {
                    terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16))
                })
            };
            let matches = |left, right| {
                if self.map.resolved_terrain.is_some() {
                    identity(left) == identity(right)
                } else {
                    cell(left) == cell(right)
                }
            };
            let chosen = step.choose(
                matches(step.interpolated, step.current),
                matches(step.interpolated, step.full),
                live.residual(),
            );
            self.track_place(
                id,
                chosen,
                cell(current),
                false,
                None,
                rules,
                registry,
                observe,
                effects,
            );
        }
        Ok(pass)
    }
}

fn track_occupation_enabled(entities: &EntityStore, id: u64) -> bool {
    entities.foot_occupation_enabled(id)
}

impl Simulation {
    /// Unit7441B0/744210 select the raw plane from exact live XYZ; REMOVE
    /// deliberately does not require a surviving structural bridge flag.
    pub(super) fn track_raw_mark(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        put: bool,
        ares: bool,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let coord = position_world_coord(&entity.position);
        Self::track_raw_mark_at(substrate, path_grid, resolved_terrain, id, coord, put, ares);
    }

    /// The Unit `id`'s vt+0xF0 (PUT, `0x007441B0`) or vt+0xF4 (REMOVE,
    /// `0x00744210`) on `coord`: bit 0x20 on the plane
    /// [`raw_occupation_plane`](super::foot_mark::raw_occupation_plane)
    /// selects.
    ///
    /// Ares 3.0 UnitClass_MarkOccupationBits `1004BFF0` (hook `0x007441B6`)
    /// records on the Unit which plane PUT marked, and
    /// UnitClass_UnmarkOccupationBits `1004C3E0` (hook `0x00744216`) clears
    /// that plane as well, once, in REMOVE's Cell. PUT needs the structural
    /// bridge bit and REMOVE only the height, so without it a deck-high Unit
    /// over a Cell without that bit marks the ground and clears the deck.
    /// `ares` is the game's `RuleSet::ares_form`; without it the Unit's Ares
    /// part is not touched.
    pub(super) fn track_raw_mark_at(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        coord: DriveCoord,
        put: bool,
        ares: bool,
    ) {
        use crate::sim::occupancy::VEHICLE_OCCUPATION_BIT;
        let (at, layer) = super::foot_mark::raw_occupation_plane(
            coord,
            put,
            resolved_terrain.as_ref(),
            path_grid.as_deref(),
        );
        let on_deck = layer == MovementLayer::Bridge;
        if put {
            if ares && let Some(entity) = substrate.entities.get_mut(id) {
                entity.mark_ares_alt_occupation(on_deck);
            }
            let raw = &mut substrate.raw_cell_occupation;
            if on_deck {
                raw.mark_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
            } else {
                raw.mark_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
            }
            return;
        }
        let (mut deck, mut ground) = (on_deck, !on_deck);
        if ares
            && let Some(last) = substrate
                .entities
                .get_mut(id)
                .and_then(|entity| entity.take_ares_alt_occupation())
        {
            deck |= last;
            ground |= !last;
        }
        let raw = &mut substrate.raw_cell_occupation;
        if deck {
            raw.clear_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
        }
        if ground {
            raw.clear_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
        }
    }

    /// The train smash of Process_Drive_Track's crossing paid point, after
    /// the bridge predicate and before Mark(DOWN): Drive
    /// `0x004B1851..0x004B197E`, Ship `0x006A0EDD..0x006A100A`. An `IsTrain=`
    /// (Type+0xC94) Unit that is not a follower car (Unit+0x6D0) walks the
    /// entered cell's object list: the deck list (+0xE8) when it is OnBridge
    /// or its Location Z is not below the deck surface there, else the ground
    /// list (+0xE4). Without a fixed deck, the surface is the floor there
    /// (`0x00578080`) plus the native deck height. The successor is read
    /// before each object (`0x004B190B`). Every object that
    /// `Is_Crushable_By @ 0x005F6CD0` refuses takes
    /// ReceiveDamage(&10000, 0, C4Warhead, NULL, 1, 1, NULL) (`0x004B191A..
    /// 0x004B1941`) and the train takes (&20, 0, C4Warhead, NULL, 1, 0, NULL)
    /// (`0x004B1947..0x004B196E`). There is no alliance or class test.
    ///
    /// Terrain objects in the list are hit like any other. The block draws
    /// no RNG, writes no timer and detaches nothing outside the two
    /// ReceiveDamage calls and what a death does.
    ///
    /// Residual: a null C4Warhead is passed to ReceiveDamage natively and is
    /// inert here (retail names Super). Only an authored `IsTrain=` type.
    fn track_train_smash(
        &mut self,
        id: u64,
        entered: (u16, u16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some((train, status)) = self.substrate.entities.get_with_status(id) else {
            return;
        };
        if train.is_unit_follower()
            || !self
                .interner
                .object_type(train.type_ref(), rules)
                .is_some_and(|object| object.is_train)
        {
            return;
        }
        let Some(warhead) = rules.warhead(&rules.bridge_warheads.c4_name) else {
            return;
        };
        let warhead_ref = self.interner.intern(&warhead.id);
        let terrain = self.map.resolved_terrain.as_ref();
        let location = super::ground_pose::object_location(train, status.on_bridge(), terrain);
        let layer = if status.on_bridge()
            || location.z
                >= super::ground_pose::ground_surface_z_at(
                    [location.x, location.y],
                    true,
                    terrain,
                    self.map.path_grid.as_deref(),
                )
                .unwrap_or(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        use crate::sim::combat::combat_aoe::AreaDamageReceiver;
        use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags, TerrainDamageEvent};
        use crate::sim::occupancy::CellObjectMember;
        let hit = |target: u64, damage: i32, arg6: bool| {
            EntityDamageEvent::direct_receiver(
                target,
                damage,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead_ref,
                ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6,
                },
            )
        };
        let mut cursor = cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            entered,
            layer,
        )
        .next();
        while let Some(member) = cursor {
            cursor = next_cell_object(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                member,
            );
            match member {
                CellObjectMember::Entity(victim) => {
                    if victim == id
                        || self.substrate.entities.get(victim).is_none()
                        || object_crushable_by_unit(
                            &self.substrate.entities,
                            &self.interner,
                            &self.house_alliances,
                            self.session.binary_frame(),
                            id,
                            victim,
                            rules,
                        )
                    {
                        continue;
                    }
                    self.commit_direct_damage_receiver(
                        rules,
                        registry,
                        hit(victim, 10000, true),
                        effects,
                    );
                }
                // A Terrain object is no Techno: Is_Crushable_By refuses it.
                CellObjectMember::Terrain(tree) => {
                    let Some(tree) = self.terrain_objects.objects().get(&tree) else {
                        continue;
                    };
                    let tree = AreaDamageReceiver::Terrain(TerrainDamageEvent {
                        damage_writeback: None,
                        stable_id: tree.stable_id(),
                        rx: tree.cell().0,
                        ry: tree.cell().1,
                        damage: 10000,
                        distance_leptons: 0,
                        warhead_ref,
                        near_center_ic_isolation_eligible: false,
                    });
                    self.commit_noncombat_aoe_receivers(rules, registry, &[tree], effects);
                }
            }
            if self.substrate.entities.get(id).is_some() {
                self.commit_direct_damage_receiver(rules, registry, hit(id, 20, false), effects);
            }
        }
    }

    fn track_place(
        &mut self,
        id: u64,
        coord: DriveCoord,
        previous_track_cell: (u16, u16),
        terminal: bool,
        paid: Option<TrackFamily>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        observe: &mut impl FnMut(&mut Simulation, u64, TrackWorldEvent),
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let old = (entity.position.rx(), entity.position.ry());
        let selected_cell = cell(coord);
        let crossing = old != selected_cell;
        if crossing {
            foot_mark_remove(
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
            );
            observe(self, id, TrackWorldEvent::MarkRemove);
        }
        // A same-cell SetLocation runs with Marked cleared: the paid point
        // (Drive `0x004B1A5D`/`0x004B1A74`, Ship `0x006A109F`/`0x006A10B6`),
        // the residual step (`0x004B25C9`/`0x004B25E3`, Ship
        // `0x006A1C1A`/`0x006A1C34`) and the terminal point with its
        // SetHeight(0) (`0x004B20A2`/`0x004B20CA`, Ship
        // `0x006A16E5`/`0x006A170D`).
        let saved_marked = (!crossing).then(|| self.substrate.replace_foot_marked_byte(id, false));
        super::ground_pose::foot_set_location(
            &mut self.substrate.entities,
            id,
            coord,
            rules,
            &self.interner,
        );
        observe(self, id, TrackWorldEvent::SetCoords);
        // Drive4B17DC SetLocation precedes the selected Cell lookup4B1800.
        // Keep that identity across Mark(DOWN), which may stamp the shared
        // Dummy again. Only a crossing paid Drive point reaches4B1999;
        // terminal/residual placements and same-cell points skip this arm.
        let pre_entry_cell = if crossing && paid == Some(TrackFamily::Drive) {
            self.map.resolved_terrain.as_ref().map(|terrain| {
                crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
                    .lookup((selected_cell.0 as i16, selected_cell.1 as i16))
            })
        } else {
            None
        };
        let grid = self.map.path_grid.as_deref();
        if crossing && let Some((entity, status)) = self.substrate.entities.get_mut_with_status(id) {
            if !terminal {
                // Crossing uses actual current cell; this predicate instead
                // uses the previous transformed cached point (or current at
                // cursor0). The resolver also stores the entered cell's level.
                let on_bridge = status.on_bridge();
                let update = super::movement_bridge::resolve_cell_transition_bridge_state(
                    &mut entity.position,
                    grid,
                    self.map.resolved_terrain.as_ref(),
                    previous_track_cell,
                    selected_cell,
                    on_bridge,
                );
                super::movement_bridge::apply_bridge_layer_state(
                    &mut entity.locomotor,
                    status.on_bridge_mut(),
                    update,
                );
            } else if let Some(entered) =
                grid.and_then(|grid| grid.cell(selected_cell.0, selected_cell.1))
            {
                // The terminal point skips the bridge predicate but still
                // enters a new cell.
                let deck =
                    self.map.resolved_terrain.as_ref().and_then(|terrain| {
                        terrain.corrected_high_bridge_deck_level(selected_cell)
                    });
                entity.position.store_cell_level_on_deck(
                    entered.ground_level,
                    status.on_bridge(),
                    deck,
                );
            }
        }
        if crossing && paid.is_some() {
            self.track_train_smash(id, selected_cell, rules, registry, effects);
            // Drive4B197E/Ship6A100A: a train its own smash killed leaves
            // before Mark(DOWN).
            if !self.substrate.entities.is_object_alive(id) {
                return;
            }
        }
        if terminal && let Some((entity, status)) = self.substrate.entities.get_mut_with_status(id) {
            let on_bridge = status.on_bridge();
            entity.position.set_height(
                on_bridge,
                0,
                self.map.resolved_terrain.as_ref(),
                self.map.path_grid.as_deref(),
            );
        }
        if let Some(marked) = saved_marked {
            self.substrate.replace_foot_marked_byte(id, marked);
        }
        if crossing
            && foot_mark_put(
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
        {
            observe(self, id, TrackWorldEvent::MarkPut);
        }
        if let Some(target) = pre_entry_cell {
            // Drive4B1999..4B1A58, after Mark(DOWN)4B1993 and before
            // SetHeight/track continuation. Type+D2B is TiltsWhenCrushes;
            // target+44/+2A8 is the live overlay/Wall, not a navigation head.
            let wall = cell_overlay(
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                target,
            )
            .overlay_id
            .and_then(|overlay| registry?.flags(overlay))
            .is_some_and(|flags| flags.wall);
            let Some(entity) = self.substrate.entities.get(id) else {
                return;
            };
            if entity
                .locomotor
                .as_ref()
                .and_then(|loco| loco.drive_straight())
                != Some(true)
            {
                return;
            }
            let Some(object) = self.interner.object_type(entity.type_ref(), rules) else {
                return;
            };
            //4B1A0F GetUnit(false) selects Ground and does not exclude self
            //or filter health. Mark(DOWN) has already returned. This host
            //models active gameplay (native GameActive=true); the separate
            //loader/teardown query gate is not represented here.
            //Original histories: unit_per_cell_overlay.drive_crush.json.
            let slowdown = object.movement_zone
                == crate::rules::locomotor_type::MovementZone::CrusherAll
                && match target {
                    crate::map::cell_index::NativeCellIdentity::Real(index) => {
                        let cell = &self.map.resolved_terrain.as_ref().unwrap().cells()[index];
                        self.substrate
                            .occupancy
                            .first_category_on_layer(
                                cell.rx,
                                cell.ry,
                                MovementLayer::Ground,
                                EntityCategory::Unit,
                                &self.substrate.entities,
                            )
                            .is_some()
                    }
                    crate::map::cell_index::NativeCellIdentity::Dummy => false,
                };
            let crusher_on_wall = wall
                && crate::sim::combat::veterancy::is_crusher(entity.veterancy.rank_kind(), object);
            let vehicle_tilt = slowdown && object.tilts_when_crushes_vehicles(rules);
            //The keys decide the whole scenario; VERA applies them to the Drive
            //4B19F7 base write as well as the 73B05B extra, so false means the
            //documented "does not tilt" answer in both places. The Ship base
            //arm 6A108D is not connected yet (see the docs residual).
            let overlay_tilt = crusher_on_wall && object.tilts_when_crushes_overlays(rules);
            let tilt_rate = if vehicle_tilt {
                Some(object.crush_forward_tilt_per_frame(rules, false, false))
            } else if overlay_tilt {
                Some(object.crush_forward_tilt_per_frame(rules, true, false))
            } else {
                None
            };
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                // A failed gate retains the flag; there is no per-frame clear.
                if slowdown {
                    entity.foot_speed.arm_crush_slowdown();
                }
                if let Some(rate) = tilt_rate {
                    entity.rocking_mut().set_vel_forwards_native(
                        crate::util::native_x87::NativeF32Bits::from_bits(rate.to_bits()),
                    );
                }
            }
        }
    }

    /// Apply_Track_Occupation_Mode(0/1), Drive4B0AD0 / Ship6A01A0:
    /// direct raw handoff then full supplied head, with no Foot+6B6 gate.
    pub(super) fn track_apply_occupation(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        family: TrackFamily,
        put: bool,
        ares: bool,
    ) {
        let supplied = head_or_null(substrate.entities.get(id), family);
        Self::track_apply_occupation_at(
            substrate,
            path_grid,
            resolved_terrain,
            id,
            family,
            supplied,
            put,
            ares,
        );
    }

    fn track_apply_occupation_at(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        family: TrackFamily,
        supplied: DriveCoord,
        put: bool,
        ares: bool,
    ) {
        for coord in Self::track_occupation_coords(substrate, id, family, supplied)
            .into_iter()
            .flatten()
        {
            Self::track_raw_mark_at(substrate, path_grid, resolved_terrain, id, coord, put, ares);
        }
    }
}

/// The raw (Cell, plane) pairs whose vehicle bit
/// [`Self::track_apply_occupation`]`(id, family, false)` clears, read
/// without clearing them.
pub(super) fn track_occupation_cleared(
    substrate: &ObjectSubstrate,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    family: TrackFamily,
) -> Vec<((u16, u16), MovementLayer)> {
    let supplied = head_or_null(substrate.entities.get(id), family);
    Simulation::track_occupation_coords(substrate, id, family, supplied)
        .into_iter()
        .flatten()
        .map(|coord| super::foot_mark::raw_occupation_plane(coord, false, terrain, path_grid))
        .collect()
}

/// Pure RawTrack occupation handoff coordinate for a non-reversed turning track
/// whose cursor has not yet passed `occupation_handoff_point_index`.
pub(super) fn track_handoff_coord(
    family: TrackFamily,
    state: &TrackProgress,
    retained_head: DriveCoord,
    current_z: i32,
) -> Option<DriveCoord> {
    if state.reversed() || state.turn_index() == -1 {
        return None;
    }
    let index = usize::try_from(state.turn_index()).ok()?;
    if family == TrackFamily::Ship && index >= 64 {
        return None;
    }
    let turn = super::drive_track::turn_track_at(index)?;
    if turn.normal_track == 0 {
        return None;
    }
    let raw = super::drive_track::raw_track_meta(turn.normal_track)?;
    if raw.occupation_handoff_point_index < 0
        || state.cursor() >= i32::from(raw.occupation_handoff_point_index)
    {
        return None;
    }
    let point = super::drive_track::raw_track_points(turn.normal_track)
        .get(raw.occupation_handoff_point_index as usize)?;
    let (x, y, _) =
        super::drive_track::transform_track_point(point.x, point.y, point.facing, turn.flags);
    Some(DriveCoord {
        // Transform4B47E2/E5 reloads class head after the crate
        // receiver; Apply's final mark still uses supplied XYZ.
        x: retained_head.x.wrapping_add(i32::from(x)),
        y: retained_head.y.wrapping_add(i32::from(y)),
        z: current_z,
    })
}

impl Simulation {
    /// The coordinates Apply_Track_Occupation_Mode marks or clears for
    /// `supplied`, in its order: the RawTrack handoff point while the turn
    /// has not passed it, then `supplied`. Neither without a track or for a
    /// null `supplied`.
    fn track_occupation_coords(
        substrate: &ObjectSubstrate,
        id: u64,
        family: TrackFamily,
        supplied: DriveCoord,
    ) -> [Option<DriveCoord>; 2] {
        let Some((state, retained_head, current)) = Self::track_state(substrate, id, family) else {
            return [None, None];
        };
        if supplied == (DriveCoord { x: 0, y: 0, z: 0 }) {
            return [None, None];
        }
        let handoff = track_handoff_coord(family, &state, retained_head, current.z);
        [handoff, Some(supplied)]
    }

    fn track_try_chain(
        &mut self,
        id: u64,
        family: TrackFamily,
        call: &mut TrackProcess,
        direction: u8,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        observe: &mut impl FnMut(&mut Simulation, u64, TrackWorldEvent),
        effects: &mut FrameEffects<'_>,
        bridge_state_changed: &mut bool,
    ) -> Result<bool, String> {
        let Some((entity, status)) = self.substrate.entities.get_with_status(id) else {
            return Ok(false);
        };
        let Some(from) = call.chain_target_facing() else {
            return Ok(false);
        };
        if direction >= 8 || crate::util::direction::direction_from_facing(from) == direction {
            return Ok(false);
        }
        let Some(selection) = super::drive_track::select_drive_track(from, direction * 32, false)
        else {
            return Ok(false);
        };
        if selection.entry_index == 0 {
            return Ok(false);
        }
        // A component fixture without map cells cannot ask the native
        // predicate; production always has them. It takes no chain.
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return Ok(false);
        };
        let head_cell = super::foot_path::coord_cell(head(entity, family));
        let candidate = super::track_head::offset_head(head(entity, family), direction);
        let saved_speed = entity.foot_speed.native_applied_fraction();
        //4B1BA1..4B1C3E: Unit+1AC(cell(head + delta), dir, Object 0x5F5F00,
        //0, 1), with no Mark bracket.
        let target = super::foot_path::coord_cell(candidate);
        let (height, native) = {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let height = super::ground_pose::query_object_cell_height(
                &cells,
                position_world_coord(&entity.position),
                status.on_bridge(),
            );
            (height, cells.lookup(target))
        };
        let code = foot_can_enter(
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
            native,
            super::infantry_entry::InfantryEntryArgs {
                direction: i32::from(direction),
                height,
                previous_cell: None,
            },
            rules,
        )?;
        //4B1C44..4B1C4D: the jump table 0x4B2608 over codes 0..6.
        match code {
            0 | 2 => {}
            //4B1E52..4B1E68: ground-list+FC contact callbacks, no chain.
            1 => {
                uncloak_contacts_at_cell(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &self.interner,
                    &self.terrain_objects,
                    &mut self.sound_events,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    target,
                    rules,
                )?;
                return Ok(false);
            }
            //4B1E6D..4B1EBB: the gate question, answer discarded.
            3 => {
                let _ = crate::sim::gate_runtime::request_gate_open_for_cell(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    (target.0 as u16, target.1 as u16),
                    id,
                    rules,
                );
                return Ok(false);
            }
            //4B1EC0..4B1F43 (Ship 6A1503..6A1586): the deck flag comes from
            //the candidate's Cell, but Scatter_Objects runs on Map[ESI], still
            //&HeadTo from 4B1BA4. The fresh-step arms scatter the candidate.
            6 => {
                scatter_blocked_track_list(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    id,
                    target,
                    head_cell,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                return Ok(false);
            }
            _ => return Ok(false),
        }
        // Actual Unit+2C dispatch746E20 returns1; the next test reads
        // UnitType Passive+E0C. Stock absent Passive defaults false.
        if !self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.passive)
        {
            return Ok(false);
        }
        let entity = self.substrate.entities.get_mut(id).unwrap();
        let Some(mut state) = progress(entity, family) else {
            return Ok(false);
        };
        let accepted = call.accept_chain(&mut state, selection.turn_track_index as i32);
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .store_track_progress(family, state);
        if !accepted {
            return Ok(false);
        }
        set_head(entity, family, None);
        // Drive4B1CF5 / Ship6A1338 publish +63 for the PerCell receiver.
        set_track_valid(entity, family, true);
        *bridge_state_changed |= self
            .per_cell_process(
                id,
                super::per_cell::PerCellReason::Arrival,
                rules,
                registry,
                effects,
            )
            .map_err(|error| error.cause)?;
        observe(self, id, TrackWorldEvent::PerCell);
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            // Drive4B1D06 / Ship6A1349 clear it before the survival ladder.
            set_track_valid(entity, family, false);
        }
        if !track_survives(&self.substrate.entities, id) {
            return Ok(true);
        }
        let entity = self.substrate.entities.get_mut(id).unwrap();
        // Callback writes to the head are cleared before candidate install.
        set_head(entity, family, None);
        // Drive4B1DA5 / Ship6A13E8 restore +63 before candidate head stores,
        // after the transient PerCell corridor.
        set_track_valid(entity, family, true);
        set_head(entity, family, Some(candidate));
        // Drive4B1DBE / Ship6A1401: the crate question on the new head. A
        // true answer outside limbo (4B1DC3..4B1DD2) applies Apply1, the saved
        // owner fraction and the live queue shift; otherwise a live owner
        // drops the head to the dummy and clears +63 (4B1E1F..4B1E4D).
        let picked = self.pickup_crate_at(
            id,
            super::foot_path::coord_cell(candidate),
            rules,
            registry,
            effects,
        );
        let Some((entity, status)) = self.substrate.entities.get_mut_with_status(id) else {
            return Ok(true);
        };
        if !(picked && !status.in_limbo()) {
            if status.is_object_alive() {
                set_head(entity, family, None);
                set_track_valid(entity, family, false);
            }
            return Ok(true);
        }
        Self::track_apply_occupation(
            &mut self.substrate,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            id,
            family,
            true,
            rules.ares_form(),
        );
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity
                .foot_speed
                .set_speed_fraction_native_bits(saved_speed.bits());
            entity.navigation.path_replay_mut().consume(1);
        }
        Ok(true)
    }
}

fn track_reached_destination(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    frame: u32,
    id: u64,
    family: TrackFamily,
    rules: &RuleSet,
) -> Result<bool, String> {
    let Some(entity) = entities.get(id) else {
        return Ok(false);
    };
    let Some(target) = entity.navigation.nav_com() else {
        return Ok(false);
    };
    let coord = super::navcom::nav_target_coordinate(
        target,
        Some(id),
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        Some((rules, interner)),
    )?;
    let coord = if family == TrackFamily::Drive {
        super::track_continuation::crush_pursuit_coordinate(
            entities, interner, alliances, frame, entity, target, coord, rules,
        )
    } else {
        coord
    };
    let destination = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.track_destination(family));
    let Some(destination) = destination else {
        return Ok(false);
    };
    // Drive4B2180..2194 / Ship6A17C3..17D7 query OWNER +4C for Z.
    // The cleared head makes ordinary +4C resolve to the placed owner;
    // NavCom contributes only the horizontal cell test.
    if cell(coord) != cell(position_world_coord(&entity.position)) {
        return Ok(false);
    }
    let owner = foot_navigation_coordinate(entities, terrain, id)?;
    Ok(owner.z.wrapping_sub(destination.z).wrapping_abs()
        < 2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
}

impl Simulation {
    /// Shared Foot EnterIdle4D82B0 base, reused by class receivers.
    /// Executed native latch/END/NavQueue controls: foot_enter_idle.json.
    /// Actual-GI Archive consumer: basic-factory-output-prerequisites packet.
    /// The class tail runs even when this base returns false for the latch.
    /// Scatter+687 and Formation+520 remain named
    /// sibling residuals; fresh factory E1 has their constructor-empty state.
    pub(crate) fn foot_enter_idle_base(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.foot_enter_idle_base_with(id, rules, registry, effects, true)
    }

    /// [`Self::foot_enter_idle_base`] with an Aircraft's `+0x6D5` as
    /// `planning_arrival` ([`Self::planning_enter_idle`]).
    pub(crate) fn foot_enter_idle_base_with(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
        planning_arrival: bool,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        if entity.mission_leaf.foot_idle_entry_latch() != 0 {
            return false;
        }
        entity.mission_leaf.set_foot_idle_entry_latch(1);
        // Foot4D82D9 -> Techno709A54 lets a held Temporal target go first,
        // then asks RefreshMegaMission (vt+0x4D0, Techno709A5D) whether an
        // attack-move resumes. Its false answer asks the active PlanMgr
        // path (Techno+0x430=705D50 ->6385C0).
        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            id,
            rules.refreshes_temporal_factories(),
        );
        let refreshed = foot_refresh_mega_mission(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.map,
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        if !refreshed {
            self.planning_enter_idle(id, rules, planning_arrival);
        }
        // Foot4D831A..8376 asks the active IPiggyback, whatever its class,
        // and ends it before NavQueue when its Is_Ok_To_End allows.
        // Unit saves the base return but still executes its own receiver tail.
        let ended = try_end_piggyback(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        );
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        // Foot4D8382..83E2 takes NavQueue even with an existing NavCom.
        // Preserve its saved return independently from the resulting NavCom.
        //4D8395 forwards the actual Abstract pointer, including an Object
        // target appended by the burrowing planner. Other class END arms
        // remain bounded; no whole mission tick substitutes for them.
        let queued_target = entity.navigation.nav_queue().first().copied();
        // 4D838E..83CA: vt+0x480(queue[0], 0) through the one dispatcher,
        // which keeps its own NavCom fallback for a receiver no class setter
        // represents, then the queue shift.
        if let Some(target) = queued_target {
            if let Err(cause) =
                self.assign_destination_keeping_queue(id, Some(target), rules, effects)
            {
                log::debug!("Foot {id} NavQueue destination: {cause:?}");
            }
            if let Some(entity) = self.substrate.entities.get_mut(id)
                && !entity.navigation.nav_queue().is_empty()
            {
                entity.navigation.pop_nav_queue_front();
            }
        }
        // A consumed NavQueue or ended piggyback returns true before
        // the Infantry Archive arm and final zero-speed setter.
        if ended || queued_target.is_some() {
            return true;
        }
        // Foot4D8472..852A: Archive belongs to Techno, and +2DC is
        // SlaveOwner, not Team (+5D4). The same-cell comparison calls
        // virtual+48 on both owners and truncates signed leptons /256.
        let archived = self
            .substrate
            .entities
            .get_with_hot(id)
            .and_then(|(entity, hot)| {
                let status = hot.status();
                if entity.category() != EntityCategory::Infantry
                    || entity.seldom.slave.owner().is_some()
                {
                    return None;
                }
                let target = entity.archive_target()?;
                let here = super::ground_pose::object_get_coords(
                    entity,
                    status.on_bridge(),
                    self.map.resolved_terrain.as_ref(),
                );
            let there = super::ground_pose::target_get_coords(
                target,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.map
                    .resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            )?;
            let cell = |coord: DriveCoord| ((coord.x / 256) as i16, (coord.y / 256) as i16);
            (cell(here) != cell(there)).then_some((
                target,
                hot.mission().current().known() == Some(MissionType::AreaGuard),
            ))
        });
        if let Some((target, area_guard)) = archived {
            if !area_guard {
                let _ = self.mission_queue_exact(
                    id,
                    MissionId::from_known(MissionType::Move),
                    0,
                    self.session.binary_frame(),
                    &crate::sim::mission::authority::LiveReadyInputProvider { rules },
                );
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.set_archive_target(None);
                }
            }
            let destination = crate::sim::components::NavTargetRef::from(target);
            if let Err(cause) =
                self.assign_infantry_destination(id, destination, rules, registry, effects)
            {
                log::debug!("Infantry {id} idle Archive destination: {cause}");
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity
                .foot_speed
                .set_speed_fraction(crate::util::fixed_math::SIM_ZERO);
        }
        false
    }

    /// Unit EnterIdle738970(first_arg,1), shared by mission exits, initial
    /// placement, and locomotor/radio callers. The first argument skips the
    /// human harvester land check when nonzero. Native executable controls:
    /// tools/spatial_oracle/harvest_attack_return.json, track_destination.json
    /// and foot_enter_idle.json. The Foot Formation path remains a separate
    /// residual.
    pub(crate) fn unit_enter_idle_mode(
        &mut self,
        id: u64,
        rules: &RuleSet,
        skip_human_land_check: bool,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let saved_base_return =
            self.foot_enter_idle_base(id, rules, Some(rules.overlay_registry()), effects);
        let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) else {
            return saved_base_return;
        };
        //738990..7389AB: a resumed attack-move (HaveMegaMission, vt+0x4AC)
        // or Wait28 suppresses the Unit tail after Foot.
        if entity.seldom.mega_mission.is_attack_move()
            || hot.mission().effective().known() == Some(MissionType::Deliberate)
        {
            return saved_base_return;
        }
        // 0x007389B1..0x007389BF: a Magnetron lets go of what it holds.
        if entity.lift().target().is_some() {
            self.release_locomotor(id, true, rules, Some(rules.overlay_registry()), effects);
        }
        // 0x007389C4..0x00738A27: a Unit on Move (vt+0x184) with no NavCom,
        // standing exactly on its Cell's (vt+0x1B8) centre at height 0,
        // breaks its radio link (OVER_OUT to contact 0, vt+0x274(3)).
        if let Some((entity, hot)) = self.substrate.entities.get_with_hot(id)
            && hot.mission().effective().known() == Some(MissionType::Move)
            && entity.navigation.nav_com().is_none()
        {
            let location = position_world_coord(&entity.position);
            let centre = |lepton: i32| i32::from((lepton / 256) as i16) * 256 + 128;
            if location.x == centre(location.x)
                && location.y == centre(location.y)
                && location.z == 0
            {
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
                    crate::sim::radio::RadioMessage::Break,
                    rules,
                );
            }
        }
        // `0x00738A2F`: the navigation list may send it on.
        handle_navigation_list(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.map,
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) else {
            return saved_base_return;
        };
        let has_destination = entity.navigation.nav_com().is_some();
        let current = hot.mission().current().known();
        let effective = hot.mission().effective().known();
        let category = entity.category();
        let unit_type = self.interner.object_type_in_category(
            entity.type_ref(),
            entity.category().into(),
            rules,
        );
        let miner = unit_type.is_some_and(|object| object.harvester || object.weeder);
        // Unit738A6E calls the existing IsArmed701120 owner only after the
        // Harvester/Weeder gates. Armed idle keeps TarCom and burst; the
        // unarmed branch clears them before the final mission queue gate.
        // Original executable controls: harvest_attack_return.json plain_idle_*.
        let armed = !miner
            && unit_type.is_some_and(|object| {
                crate::sim::combat::combat_weapon::is_armed(
                    entity,
                    object,
                    &self.substrate.entities,
                    rules,
                    &self.interner,
                )
            });
        let deploys_into = unit_type
            .and_then(|object| object.deploys_into.as_deref())
            .and_then(|name| {
                rules.object_in_category(crate::rules::object_type::ObjectCategory::Building, name)
            })
            .is_some();
        // 0x00738A7C..0x00738AAF: an unarmed mission-only Unit (`+0x3D4`) of
        // a `Passengers=` type (`+0x5E0`) carrying a first passenger
        // (`+0x118`), outside a team (`+0x5D4`), selects Unload, skipping the
        // gates and setters below.
        let unloads = !has_destination
            && !miner
            && !armed
            && entity.is_mission_only()
            && unit_type.is_some_and(|object| object.passengers > 0)
            && entity
                .passenger_role()
                .cargo()
                .is_some_and(|cargo| !cargo.is_empty())
            && self.team_script_vm.team_for_member(id).is_none();
        if !has_destination
            && !miner
            && !armed
            && !unloads
            && (entity.seldom.mcv_deploy_pending.is_pending()
                || current == Some(MissionType::AreaGuard)
                || (current == Some(MissionType::Unload) && deploys_into))
        {
            // Unarmed738AB4..738AE4 returns before either setter for pending
            // deployment, AreaGuard, or Unload with resolved DeploysInto.
            return saved_base_return;
        }
        let selection = if has_destination {
            Some(MissionType::Move)
        } else if unloads {
            Some(MissionType::Unload)
        } else if miner {
            harvester_idle_selection(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                id,
                rules,
                skip_human_land_check,
            )
        } else if armed {
            crate::sim::world::foot_enter_idle_mode_selection(
                rules,
                category,
                current,
                false,
                false,
                effective,
                unit_idle_guard_pick(
                    &self.substrate.entities,
                    &self.substrate.slave_managers,
                    &self.interner,
                    &*self.team_script_vm,
                    &self.houses,
                    id,
                    rules,
                ),
            )
            .queued_mission()
        } else {
            // Unarmed738AEA..738B09 selects Guard and performs its setters
            // even on Patrol, Guard or a frozen mission. The armed early
            // selector gates do not apply to this branch.
            Some(MissionType::Guard)
        };
        if selection.is_some() && !has_destination && !unloads && (miner || !armed) {
            // Unit738AF5/738C75 calls Target(NULL) then Destination(NULL,1)
            // before its queue gate. Use the shared concrete setter owners,
            // including retained burst, movement, and Teleporter side effects.
            let _ = self.assign_target_represented(id, None, rules, effects);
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
        }
        // 0x00738C9D..0x00738CF8: a Unit on Enter (`+0xAC`) whose radio
        // contact 0 is a `Bunker=` building (`+0x16AB`) other than the first
        // ground Building of its own Cell (vt+0x1BC, `0x0047C520`), so one it
        // is still approaching, queues nothing.
        let approaching_bunker = self
            .substrate
            .entities
            .get_with_hot(id)
            .is_some_and(|(actor, hot)| {
                let position = position_world_coord(&actor.position);
                let cell = (
                    (position.x / 256) as i16 as u16,
                    (position.y / 256) as i16 as u16,
                );
                hot.mission().current().raw() == 7
                    && actor.seldom.radio_contacts.slot(0).is_some_and(|contact| {
                        self.substrate
                            .entities
                            .get(contact)
                            .is_some_and(|building| {
                                building.category() == EntityCategory::Structure
                                    && entity_object_type(&self.interner, building, rules)
                                        .is_some_and(|object| object.bunker)
                            })
                            && self.substrate.occupancy.first_building_on_layer(
                                cell.0,
                                cell.1,
                                MovementLayer::Ground,
                            ) != Some(contact)
                    })
            });
        // Unit738CFA..D12 suppresses assignment only after preceding writes.
        let selection = selection.filter(|_| {
            !approaching_bunker
                && !matches!(
                    self.substrate
                        .entities
                        .mission(id)
                        .and_then(|mission| mission.current().known()),
                    Some(
                        MissionType::Patrol
                            | MissionType::AreaGuard
                            | MissionType::Unload
                            | MissionType::Eaten
                    )
                )
        });
        // Wasm module `IdleMission` (`ext_modules::unit_ai`).
        let selection = selection.and_then(|selection| {
            let answer = crate::sim::ext_modules::idle_mission_ask(
                &self.trigger_runtime,
                id,
                Some(selection),
            )
            .and_then(|ask| self.decide(rules, ask).answer);
            crate::sim::ext_modules::idle_mission_answer(Some(selection), answer)
        });
        if let Some(selection) = selection {
            let _ = self.mission_queue_exact(
                id,
                MissionId::from_known(selection),
                0,
                self.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }
        saved_base_return
    }
}

/// Foot vt+0x504 (0x004DB9B0) calls the owner's vt+0x484 at 0x004DBA15
/// when NavCom and TarCom are both null: true then, and the caller enters
/// idle mode ([`crate::sim::world::enter_idle_mode`]).
#[must_use = "enter idle mode when true (enter_idle_mode)"]
fn track_navigation_idles(entities: &EntityStore, id: u64) -> bool {
    // Enter with a UnitRepair building contact passes (0,0) instead of
    // (0,1). The second flag only controls a legacy waypoint path
    // (Foot+0x520, 0x004D83F8..0x004D8440). Fresh scenarios cannot
    // populate the player's legacy path table; see aircraft::move_mission.
    entities.get(id).is_some_and(|entity| {
        entity.navigation.nav_com().is_none() && entities.attack_target_of(id).is_none()
    })
}

impl Simulation {
    /// For tests: the gate as the track loop runs it, answering vt+0x484's AL.
    #[cfg(all(test, tests_sim_movement))]
    fn track_navigation_gate(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        track_navigation_idles(&self.substrate.entities, id)
            && crate::sim::world::enter_idle_mode(
                self,
                id,
                rules,
                Some(rules.overlay_registry()),
                effects,
            )
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_host_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "track_force_tests.rs"]
mod force_tests;

/// `UnitClass::Enter_Idle_Mode`'s armed guard pick (`0x00738B67..
/// 0x00738C98`), reached with no NavCom and an effective mission that is
/// neither Guard nor Area Guard nor frozen: Area Guard when the owner's IQ
/// (`+0x24C`) reaches `[IQ] GuardArea=` (`Rules+0x1440`), the Unit has the
/// veteran GUARD_AREA ability (`0x0070D0D0`, 0x10) or its type is
/// `DefaultToGuardArea=` (`+0xD39`), unless it is in a team (`+0x5D4`), a
/// slave (`+0x2DC`), a slave master (`+0x2D8`) or in a tank bunker
/// (`+0x2E4`); otherwise Guard. Unlike Infantry's pick, a human's House
/// takes the IQ test too.
fn unit_idle_guard_pick(
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    teams: &dyn TeamRoster,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> MissionType {
    let Some(entity) = entities.get(id) else {
        return MissionType::Guard;
    };
    let wide = houses
        .get(&entity.owner())
        .is_some_and(|house| house.current_iq() >= rules.general.iq_guard_area)
        || entity_object_type(interner, entity, rules).is_some_and(|object| {
            crate::sim::combat::veterancy::has_weapon_ability(
                entity.veterancy.rank_kind(),
                object,
                crate::rules::object_type::Ability::GuardArea,
            ) || object.default_to_guard_area
        });
    if wide
        && teams.team_for_member(id).is_none()
        && entity.seldom.slave.owner().is_none()
        && slave_managers.get(id).is_none()
        && entity.bunker.link().installed_in().is_none()
    {
        MissionType::AreaGuard
    } else {
        MissionType::Guard
    }
}

/// The no-destination harvester selector of `UnitClass::Enter_Idle_Mode @
/// 0x00738970`, for a unit whose `Harvester=`/`Weeder=` flag
/// (`UnitType+0xE0E`/`+0xE0F`) is set. Returns the mission the body commits
/// through `Queue_Mission(selector, 0)` (`+0x1E8` = 0x005B35E0), or `None`
/// on one of the harvester arm's early returns (nothing assigned).
///
/// Body, decompiled 2026-09-06:
/// - `RadioClass::In_Radio_Contact` ⇒ return (nothing assigned);
/// - current (`+0xAC`) or queued (`+0xB4`) == Harvest(10) ⇒ return;
/// - selector = Harvest; when the FIRST explicit argument is 0 AND the OWNER passes
///   `HouseClass::IsControlledByHuman @ 0x0050B730`: the cell under the unit
///   (`MapClass::Get_CellClass_At_Coord`) has `LandType` (`CellClass+0xEC`)
///   ≠ 5 (Tiberium; 0xB Weeds for a Weeder) ⇒ selector = Guard(5). An AI
///   house always takes Harvest; so does every caller passing first explicit argument 1
///   (`TechnoClass::Unlimbo @ 0x006F6E2A` calls `+0x484(1, 1)`, which is why
///   a freshly built miner always leaves the factory on Harvest);
/// - `Assign_Target(0)` (`+0x3C8`), `Assign_Destination(0, 1)` (`+0x480`) —
///   the callers own those writes;
/// - the concrete Unit receiver clears target and destination before its tail
///   gate on current {Patrol25, AreaGuard11, Unload16, Eaten9}.
///
/// The concrete receiver is `Simulation::unit_enter_idle_mode`; callers use
/// it for the Foot base, installed destination, setter and queue effects. This
/// pure selector stays local to that receiver.
///
/// `skip_human_land_check` is the FIRST explicit argument != 0.
/// Original738970 loads caller arg1 into BL; miner gate738C0A tests BL.
/// Decompiler parameter numbering included implicit this. Terminal +484(0,1)
/// therefore retains the human land check.
fn harvester_idle_selection(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    skip_human_land_check: bool,
) -> Option<MissionType> {
    let (entity, hot) = entities.get_with_hot(id)?;
    if !entity.seldom.radio_contacts.is_empty() {
        return None;
    }
    let current = hot.mission().current().known();
    if current == Some(MissionType::Harvest)
        || hot.mission().queued() == MissionId::from_known(MissionType::Harvest)
    {
        return None;
    }
    let human = !skip_human_land_check
        && houses
            .get(&entity.owner())
            .is_none_or(|house| house.is_controlled_by_human(session.rule_policy()));
    let weeder =
        entity_object_type(interner, entity, rules).is_some_and(|obj| !obj.harvester && obj.weeder);
    let wanted_land = if weeder {
        crate::rules::terrain_rules::LandType::Weeds
    } else {
        crate::rules::terrain_rules::LandType::Tiberium
    };
    let land_matches = cell_land_type_is(
        terrain,
        entity.position.rx(),
        entity.position.ry(),
        wanted_land,
    );
    Some(if human && !land_matches {
        MissionType::Guard
    } else {
        MissionType::Harvest
    })
}

/// `CellClass+0xEC` (`LandType`) of one cell: the resolved terrain's land
/// type, which the overlay recompute keeps current when ore is placed or
/// removed. Without resolved terrain no cell has a land type.
fn cell_land_type_is(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
    wanted: crate::rules::terrain_rules::LandType,
) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        terrain
            .cell(rx, ry)
            .is_some_and(|cell| cell.land_type == wanted.as_index())
    })
}
