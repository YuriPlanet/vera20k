//! Pure snapshot planning for one Jumpjet translation frame.
//!
//! A translation frame has no tracker, air-slot or ownership callbacks. A
//! same-cell step only updates the Jumpjet runtime, position, body facing and
//! speed fraction; a cell crossing also records whether its cell-change tail
//! (pick-up, playfield promotion, sensor refresh) writes and the deferred
//! commit replays that shared tail after the Location write. Anything else
//! falls back to the ordered loop.

use std::cell::Cell;

use super::EntryReadContext;
use super::{FrameEffects, Simulation};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::movement::air_movement::current_fly_height;
use crate::sim::movement::ground_pose::{
    foot_set_location, ground_surface_z_at, object_world_z_leptons, position_world_xy,
};
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::jumpjet_movement::JumpjetRuntime;
use crate::sim::movement::jumpjet_movement::jumpjet_flight::{
    self, FlightOwnerKind, JumpjetBridgeDeck, JumpjetFlightHost, STATE_ASCEND, STATE_DESCEND,
    STATE_GROUND, STATE_HOLD, STATE_TRANSLATE,
};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{AirSlotGrid, RawCellKey};
use crate::util::lepton::{
    BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS, ground_height_leptons,
    lepton_to_cell_packed,
};
use crate::util::retail_trig::TrigTable;

/// The host-owned writes a pure Jumpjet translation plan may publish.
#[derive(Debug, Clone)]
pub(crate) struct JumpjetStepPlan {
    pub(crate) runtime: JumpjetRuntime,
    pub(crate) location: DriveCoord,
    pub(crate) facing: Option<u16>,
    pub(crate) speed_fraction: Option<u64>,
    pub(crate) tracker_cell: Option<(i16, i16)>,
    /// Set when the tracker cell crosses its 20x20 bucket, which appends with
    /// the shared `next_air_tracker_order` counter at commit.
    pub(crate) tracker_bucket: Option<u16>,
    /// State 0 adds an untracked landed Jumpjet to the tracker on take-off.
    pub(crate) tracker_add: bool,
    /// The visibility tail needs its shroud deselect or discovery pass after
    /// the runtime and position commit.
    pub(crate) visibility_tail: bool,
    /// A cell crossing needs its pick-up, playfield promotion or airborne
    /// sensor refresh after the runtime and position commit.
    pub(crate) cell_tail: bool,
    /// A collision-free arrival into STATE_DESCEND queues its planning
    /// notify after the runtime, position and tracker commit.
    pub(crate) arrival_notify: bool,
    /// A Hold arrival releases the current cell's air slot before notifying;
    /// a Translate arrival with a target claims its cell's slot before
    /// marking off; reopening the cruise can release the cached tracker slot
    /// as well. The deferred commit replays each release in recorded order.
    pub(crate) claim_air_slot: Option<(i16, i16)>,
    pub(crate) release_air_slots: Vec<(i16, i16)>,
    /// The location step moves OpenTopped riders or a parasite follower, so
    /// the deferred commit replays `foot_set_location` after the fields commit.
    pub(crate) follows_tail: bool,
    /// A lifted phase takes the owner off the cell lists before its Location
    /// write and puts it back afterwards (Update's Mark pair).
    pub(crate) mark_remove: bool,
    pub(crate) mark_put: bool,
    /// State 1's same-cell gate transition removes the owner from the cell
    /// lists again after Update's Mark pair and restores the status byte.
    pub(crate) tail_mark_remove: bool,
    /// The status byte the serial host leaves after its Mark calls and direct
    /// `replace_marked_byte` restores; applied after the Mark pair.
    pub(crate) final_cell_marked: bool,
}

impl JumpjetStepPlan {
    pub(crate) fn has_ordered_effects(&self) -> bool {
        self.visibility_tail
            || self.cell_tail
            || self.arrival_notify
            || self.tracker_add
            || !self.release_air_slots.is_empty()
            || self.claim_air_slot.is_some()
            || self.follows_tail
            || self.mark_remove
            || self.mark_put
            || self.tail_mark_remove
    }
}

struct JumpjetPlanHost<'a> {
    entry: EntryReadContext<'a>,
    air_slots: &'a AirSlotGrid,
    playfield_size_height: Option<i32>,
    id: u64,
    frame: u32,
    lifted_update: bool,
    location: [i32; 3],
    height: i32,
    marked: bool,
    failed: Cell<bool>,
    facing: Option<u16>,
    speed_fraction: Option<u64>,
    planned_tracker_cell: Option<(i16, i16)>,
    planned_tracker_bucket: Option<u16>,
    tracker_add: bool,
    visibility_writes: bool,
    arrival_notify: bool,
    claim_air_slot: Option<(i16, i16)>,
    release_air_slots: Vec<(i16, i16)>,
    mark_remove: bool,
    mark_put: bool,
    tail_mark_remove: bool,
}

impl JumpjetPlanHost<'_> {
    fn entity(&self) -> Option<&crate::sim::game_entity::GameEntity> {
        self.entry.entities.get(self.id)
    }

    fn terrain(&self) -> Option<&ResolvedTerrainGrid> {
        self.entry.terrain
    }

    fn cell_of_xy(&self, xy: [i32; 2]) -> (i16, i16) {
        (lepton_to_cell_packed(xy[0]), lepton_to_cell_packed(xy[1]))
    }

    fn on_bridge(&self) -> bool {
        self.entry
            .entities
            .get_with_status(self.id)
            .is_some_and(|(_, status)| status.on_bridge())
    }

    fn object_type(&self) -> Option<&crate::rules::object_type::ObjectType> {
        self.entity().and_then(|owner| {
            self.entry
                .interner
                .object_type(owner.type_ref(), self.entry.rules)
        })
    }

    fn cell_terrain(&self, xy: [i32; 2]) -> (u8, u8) {
        let Some(terrain) = self.terrain() else {
            return (0, 0);
        };
        match terrain.native_cell_identity(self.cell_of_xy(xy)) {
            NativeCellIdentity::Real(index) => {
                let cell = &terrain.cells()[index];
                (cell.level, cell.slope_type)
            }
            NativeCellIdentity::Dummy => {
                let dummy = terrain.shared_cell_dummy().snapshot();
                (dummy.level as u8, dummy.slope_type)
            }
        }
    }

    fn cell_building_height(&self, xy: [i32; 2]) -> Option<i32> {
        let (cx, cy) = self.cell_of_xy(xy);
        if cx < 0 || cy < 0 {
            return None;
        }
        let id = self.entry.occupancy.first_building_on_layer(
            cx as u16,
            cy as u16,
            MovementLayer::Ground,
        )?;
        let height = self
            .entry
            .entities
            .get(id)
            .and_then(|building| {
                self.entry
                    .interner
                    .object_type(building.type_ref(), self.entry.rules)
                    .map(|object| self.entry.rules.building_dimensions(object)[2])
            })
            .unwrap_or(0);
        Some(height)
    }
}

/// Plan one Jumpjet Process frame without touching the world. Same-cell pure
/// translation, side-effect-free cell crossings, Hold transitions whose
/// air-slot release is deferred, mid-air climbing/descending frames whose
/// lifted Mark pair and Location write are deferred, and an unlatched descent
/// under the Enter mission, which skips landing admission and its
/// raw-receiver callback, are accepted. Arrivals, callbacks, tracker/visibility
/// writes and any other cell-change tail write reject the plan.
pub(crate) fn plan_jumpjet_step(
    view: &crate::sim::movement::parallel_pass::ParallelMoveView<'_>,
    id: u64,
    runtime: &JumpjetRuntime,
) -> Option<JumpjetStepPlan> {
    let (entity, status) = view.entry.entities.get_with_status(id)?;
    let initial_phase = runtime.phase();
    let enters = crate::sim::movement::jumpjet_movement::owner_mission_is_enter(
        view.entry.entities.mission(id).unwrap_or_default(),
    );
    let phase_runs = match initial_phase {
        STATE_GROUND => runtime.moving(),
        STATE_ASCEND => runtime.moving() && runtime.is_moving_now(),
        STATE_TRANSLATE => runtime.moving() && runtime.is_moving_now(),
        STATE_HOLD => runtime.moving(),
        STATE_DESCEND => runtime.moving() && (runtime.landing_latched() || enters),
        _ => false,
    };
    if !phase_runs {
        return None;
    }
    if !view.entry.entities.is_object_alive(id) || entity.crash.is_crashing() {
        return None;
    }
    if entity.lift().swap_active() || entity.lift().source().is_some() {
        return None;
    }
    let loco = entity.locomotor.as_ref()?;
    if loco.active_kind() != LocomotorKind::Jumpjet || loco.jumpjet_runtime().is_none() {
        return None;
    }
    let has_followers = (view.entry.rules.parasite_follows_set_location()
        && entity.parasite().eater().is_some())
        || entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty());
    // VERA's LandNearby search reads other Jumpjets' claims and can retarget.
    if view.entry.rules.general.jumpjet_land_nearby > 0 {
        return None;
    }
    let on_bridge = status.on_bridge();
    let terrain = view.entry.terrain;
    let height = current_fly_height(entity, on_bridge, terrain);
    if height <= 0 && initial_phase != STATE_GROUND {
        return None;
    }
    let xy = position_world_xy(&entity.position);
    let z = object_world_z_leptons(entity, on_bridge, terrain);
    let frame = view.entry.session.binary_frame();
    let marked = view
        .entry
        .entities
        .status(id)
        .is_some_and(|status| status.cell_marked());
    let mut host = JumpjetPlanHost {
        entry: view.entry,
        air_slots: view.air_slots,
        playfield_size_height: view.playfield_size_height,
        id,
        frame,
        lifted_update: !matches!(initial_phase, STATE_HOLD | STATE_TRANSLATE),
        location: [xy[0], xy[1], z],
        height,
        marked,
        failed: Cell::new(false),
        facing: None,
        speed_fraction: None,
        planned_tracker_cell: None,
        planned_tracker_bucket: None,
        tracker_add: false,
        visibility_writes: false,
        arrival_notify: false,
        claim_air_slot: None,
        release_air_slots: Vec::new(),
        mark_remove: false,
        mark_put: false,
        tail_mark_remove: false,
    };
    let mut next = runtime.clone();
    let state = jumpjet_flight::process(&mut next, &mut host);
    let arrival =
        initial_phase != STATE_DESCEND && state == STATE_DESCEND && next.phase() == STATE_DESCEND;
    let state_allowed = match initial_phase {
        STATE_GROUND => state == STATE_ASCEND,
        STATE_ASCEND => state == STATE_ASCEND || state == STATE_TRANSLATE || state == STATE_HOLD,
        STATE_TRANSLATE => state == STATE_TRANSLATE || state == STATE_HOLD || arrival,
        STATE_HOLD => state == STATE_HOLD || state == STATE_TRANSLATE || arrival,
        STATE_DESCEND => state == STATE_DESCEND || state == STATE_HOLD,
        _ => false,
    };
    if host.failed.get()
        || state != next.phase()
        || !state_allowed
        || (arrival && !host.arrival_notify)
    {
        return None;
    }
    // A cell crossing updates Location and runs the Jumpjet cruise cell-change
    // tail: foot pick-up when this cell lists the owner, playfield promotion,
    // and airborne sensor refresh. The cruise clears +0x74 around the step and
    // restores it after, so a marked owner still crosses; the plan records
    // whether any of those tails writes and the deferred commit replays the
    // shared tail after the Location write.
    let start_cell = host.cell_of_xy([xy[0], xy[1]]);
    let end_cell = host.cell_of_xy([host.location[0], host.location[1]]);
    let mut cell_tail = false;
    if start_cell != end_cell {
        let here = (entity.position.rx(), entity.position.ry());
        cell_tail = view.entry.occupancy.contains_entity(here.0, here.1, id)
            || !crate::sim::sensor_lifecycle::airborne_sensor_refresh_is_noop(
                view.entry.entities,
                view.entry.interner,
                view.entry.fog,
                id,
                view.entry.rules,
                end_cell,
            )
            || (view.entry.rules.jumpjet_flight_enters_playfield()
                && !loco.balloon_hover()
                && !entity.lift().swap_active()
                && !status.in_playfield());
    }
    Some(JumpjetStepPlan {
        runtime: next,
        location: DriveCoord {
            x: host.location[0],
            y: host.location[1],
            z: host.location[2],
        },
        facing: host.facing,
        speed_fraction: host.speed_fraction,
        tracker_cell: host.planned_tracker_cell,
        tracker_bucket: host.planned_tracker_bucket,
        tracker_add: host.tracker_add,
        visibility_tail: host.visibility_writes,
        cell_tail,
        arrival_notify: host.arrival_notify,
        claim_air_slot: host.claim_air_slot,
        release_air_slots: host.release_air_slots,
        follows_tail: has_followers && host.location != [xy[0], xy[1], z],
        mark_remove: host.mark_remove,
        mark_put: host.mark_put,
        tail_mark_remove: host.tail_mark_remove,
        final_cell_marked: host.marked,
    })
}

/// Publish the entity fields of a planned Jumpjet translation frame. Shared by
/// the direct pure commit and the deferred ordered commit.
pub(crate) fn commit_jumpjet_step_fields(
    entities: &mut EntityStore,
    slot: EntitySlot,
    id: u64,
    step: &JumpjetStepPlan,
    binary_frame: u32,
) -> bool {
    let mut applied = false;
    let Some(()) = entities.edit_movement(slot, id, true, |entity, mut hot| {
        if let Some(loco) = entity.locomotor.as_mut()
            && let Some(installed) = loco.jumpjet_runtime_mut()
        {
            *installed = step.runtime.clone();
            applied = true;
        }
        if !step.follows_tail {
            entity.position.put_location(step.location);
        }
        if let Some(bits) = step.speed_fraction {
            entity.foot_speed.set_speed_fraction_native_bits(bits);
        }
        if let Some(facing) = step.facing {
            hot.body_facing_mut().snap(facing, binary_frame);
        }
        if let Some(cell) = step.tracker_cell {
            entity.retain_air_tracker_cell(cell);
        }
    }) else {
        return false;
    };
    applied
}

/// Publish a planned Jumpjet step and, when its cruise cell-change visibility
/// tail writes, run the shared shroud deselection and discovery pass after
/// the runtime and position commit.
pub(crate) fn apply_planned_jumpjet_step(
    sim: &mut Simulation,
    id: u64,
    slot: EntitySlot,
    step: &JumpjetStepPlan,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let binary_frame = sim.session.binary_frame();
    let layer_before = super::entity_display_layer(
        &sim.substrate.entities,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        id,
        rules,
    );
    let old_cell = sim
        .substrate
        .entities
        .get(id)
        .map(|entity| (entity.position.rx(), entity.position.ry()));
    let saved_marked = sim
        .substrate
        .entities
        .status(id)
        .is_some_and(|status| status.cell_marked());
    let new_cell = (
        lepton_to_cell_packed(step.location.x),
        lepton_to_cell_packed(step.location.y),
    );
    let cell_changed = old_cell.is_some_and(|(x, y)| {
        (i32::from(x), i32::from(y)) != (i32::from(new_cell.0), i32::from(new_cell.1))
    });
    if let Some(cell) = step.claim_air_slot {
        sim.substrate.set_cell_air_slot(cell, Some(id));
    }
    if step.mark_remove {
        sim.foot_mark_remove(id, rules, Some(rules.overlay_registry()));
    }
    // The cruise clears +0x74 before writing Location and the cell-change
    // tail queries the display layer with that byte clear, so a marked owner
    // still leaves the old cell's ground list through Pick_Up.
    let cleared_marked_for_crossing = cell_changed && saved_marked && !step.mark_remove;
    if cleared_marked_for_crossing {
        sim.substrate.replace_foot_marked_byte(id, false);
    }
    if cell_changed && let Some(old_cell) = old_cell {
        sim.jumpjet_pick_up_before_cell_change(id, old_cell, rules);
    }
    if !commit_jumpjet_step_fields(&mut sim.substrate.entities, slot, id, step, binary_frame) {
        if step.mark_remove && step.mark_put {
            sim.foot_mark_put(id, rules, Some(rules.overlay_registry()));
        }
        if cleared_marked_for_crossing
            && sim
                .substrate
                .entities
                .status(id)
                .is_some_and(|status| status.cell_marked() != saved_marked)
        {
            sim.substrate.replace_foot_marked_byte(id, saved_marked);
        }
        return false;
    }
    if step.follows_tail {
        foot_set_location(
            &mut sim.substrate.entities,
            id,
            step.location,
            rules,
            &sim.interner,
        );
    }
    if cell_changed {
        sim.jumpjet_after_cell_change(id, rules);
    }
    if step.mark_put {
        sim.foot_mark_put(id, rules, Some(rules.overlay_registry()));
    }
    if step.tail_mark_remove {
        sim.foot_mark_remove(id, rules, Some(rules.overlay_registry()));
    }
    let byte_needs_set = sim
        .substrate
        .entities
        .status(id)
        .is_some_and(|status| status.cell_marked() != step.final_cell_marked);
    if byte_needs_set {
        sim.substrate
            .replace_foot_marked_byte(id, step.final_cell_marked);
    }
    if step.tracker_add {
        Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, id);
    }
    if let Some(bucket) = step.tracker_bucket {
        let order = sim.substrate.next_air_tracker_order.next();
        sim.substrate
            .entities
            .set_air_membership(id, Some(bucket), order);
    }
    for cell in &step.release_air_slots {
        sim.substrate.set_cell_air_slot(*cell, None);
    }
    if step.arrival_notify {
        sim.planning_start_actor(id, rules);
    }
    if step.visibility_tail {
        let mut runtime = step.runtime.clone();
        sim.run_jumpjet_visibility_tail(id, &mut runtime, rules, effects);
        if let Some(installed) = sim
            .substrate
            .entities
            .get_mut(id)
            .and_then(|entity| entity.locomotor.as_mut())
            .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
        {
            *installed = runtime;
        }
    }
    if let Some(before) = layer_before {
        Simulation::complete_jumpjet_display_process(
            &sim.interner,
            &mut sim.substrate,
            &sim.map.resolved_terrain,
            id,
            before,
            rules,
        );
    }
    true
}

impl JumpjetFlightHost for JumpjetPlanHost<'_> {
    fn smooth_facing(&self) -> bool {
        self.entry.rules.general.jumpjet_smooth_facing
    }
    fn land_nearby_range(&self) -> i32 {
        self.entry.rules.general.jumpjet_land_nearby
    }
    fn owner_id(&self) -> u64 {
        self.id
    }
    fn landing_cell_claimed_by(&self, _cell: (i16, i16)) -> Option<u64> {
        None
    }
    fn speed_factor(&self) -> f64 {
        self.entity()
            .map_or(1.0, |owner| owner.module_speed_factor())
    }
    fn binary_frame(&self) -> u32 {
        self.frame
    }
    fn trig(&self) -> &TrigTable {
        TrigTable::embedded()
    }
    fn owner_kind(&self) -> FlightOwnerKind {
        self.entity().map_or(FlightOwnerKind::Unit, |owner| {
            FlightOwnerKind::of(owner.category())
        })
    }
    fn has_installed_jumpjet(&self) -> bool {
        self.entity().is_some_and(|entity| {
            entity.locomotor.as_ref().is_some_and(|locomotor| {
                locomotor.active_kind() == LocomotorKind::Jumpjet
                    && locomotor.jumpjet_runtime().is_some()
            })
        })
    }
    fn is_object_alive(&self) -> bool {
        self.entry.entities.is_object_alive(self.id)
    }
    fn visibility_tail(&mut self, _runtime: &mut JumpjetRuntime) {
        let Some((entity, _)) = self.entry.entities.get_with_status(self.id) else {
            return;
        };
        let owner = entity.owner();
        let location = DriveCoord {
            x: self.location[0],
            y: self.location[1],
            z: self.location[2],
        };
        let Some(terrain) = self.entry.terrain else {
            return;
        };
        if self.entry.entities.is_selected(self.id)
            && let Some(player) = self.entry.session.current_house()
            && player != owner
        {
            let cells = NativeCellQuery::for_local_input(
                terrain,
                self.entry.session.execution_topology().is_lockstep(),
            );
            if crate::sim::vision::point_is_shrouded(self.entry.fog, &cells, player, location) {
                self.visibility_writes = true;
            }
        }
        let cells = NativeCellQuery::canonical(terrain);
        for player in super::shroud_refresh::each_represented_player_map(
            self.entry.session,
            self.entry.houses,
        ) {
            if !super::lifecycle::techno_discovered_by_viewer(
                self.entry.entities,
                self.entry.session,
                self.entry.houses,
                self.id,
                player,
            ) && owner != player
                && !crate::sim::vision::point_is_shrouded(self.entry.fog, &cells, player, location)
            {
                self.visibility_writes = true;
            }
        }
    }
    fn marked(&self) -> bool {
        self.marked
    }
    fn replace_marked_byte(&mut self, marked: bool) -> bool {
        let previous = self.marked;
        self.marked = marked;
        previous
    }
    fn location(&self) -> [i32; 3] {
        self.location
    }
    fn set_location(&mut self, coord: [i32; 3]) {
        self.location = coord;
    }
    fn set_z(&mut self, z: i32) {
        if self.marked {
            self.failed.set(true);
            return;
        }
        let old = self.location[2];
        self.location[2] = z;
        self.height = self.height.wrapping_add(z.wrapping_sub(old));
    }
    fn height_above_ground(&self) -> i32 {
        self.height
    }
    fn on_bridge(&self) -> bool {
        self.on_bridge()
    }
    fn grounded_reset(&mut self) {
        self.failed.set(true);
    }
    fn floor_height(&self, xy: [i32; 2]) -> i32 {
        ground_surface_z_at(xy, false, self.terrain(), None).unwrap_or(0)
    }
    fn cell_high_bridge(&self, xy: [i32; 2]) -> bool {
        self.high_bridge_deck(xy).is_some()
    }
    fn high_bridge_deck(&self, xy: [i32; 2]) -> Option<JumpjetBridgeDeck> {
        let terrain = self.terrain()?;
        let cell = terrain.native_cell_identity(self.cell_of_xy(xy));
        if terrain.native_cell_flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL == 0 {
            return None;
        }
        Some(
            crate::sim::movement::ground_pose::corrected_deck_z(terrain, cell)
                .map_or(JumpjetBridgeDeck::Legacy, JumpjetBridgeDeck::Fixed),
        )
    }
    fn cell_occupy_height(&self, xy: [i32; 2]) -> i32 {
        if let Some(height) = self.cell_building_height(xy) {
            return height;
        }
        let (cx, cy) = self.cell_of_xy(xy);
        if cx < 0 || cy < 0 {
            return 0;
        }
        let mut height = 0;
        if self
            .entry
            .occupancy
            .get(cx as u16, cy as u16)
            .is_some_and(|cell| cell.iter_layer(MovementLayer::Ground).next().is_some())
        {
            height = jumpjet_flight::CELL_OBJECT_LIFT;
        }
        if self.high_bridge_deck(xy).is_some() {
            height = height.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS);
        }
        height
    }
    fn cell_top_height(&self, xy: [i32; 2]) -> i32 {
        let (level, slope) = self.cell_terrain(xy);
        let centre = ground_height_leptons(level, slope, 128, 128).unwrap_or(0);
        let (cx, cy) = self.cell_of_xy(xy);
        if cx < 0 || cy < 0 {
            return jumpjet_flight::cell_top_height(centre, None, false);
        }
        let any_techno = self
            .entry
            .occupancy
            .get(cx as u16, cy as u16)
            .is_some_and(|cell| cell.iter_layer(MovementLayer::Ground).next().is_some());
        jumpjet_flight::cell_top_height(centre, self.cell_building_height(xy), any_techno)
    }
    fn climb_predict_height(&self) -> bool {
        self.entry.rules.phobos() && self.entry.rules.general.jumpjet_climb_predict_height
    }
    fn climb_without_cutout(&self) -> bool {
        self.entry.rules.phobos() && self.entry.rules.general.jumpjet_climb_without_cutout
    }
    fn phobos(&self) -> bool {
        self.entry.rules.phobos()
    }
    fn cell_side_height(&self, xy: [i32; 2], ignore_building: bool) -> i32 {
        let (level, _) = self.cell_terrain(xy);
        let level_height = i32::from(level).wrapping_mul(GROUND_LEVEL_HEIGHT_LEPTONS);
        if ignore_building {
            return level_height;
        }
        level_height.wrapping_add(self.cell_occupy_height(xy))
    }
    fn cell_land_type(&self, xy: [i32; 2]) -> u8 {
        self.terrain().map_or(0, |terrain| {
            match terrain.native_cell_identity(self.cell_of_xy(xy)) {
                NativeCellIdentity::Real(index) => terrain.cells()[index].land_type,
                NativeCellIdentity::Dummy => 0,
            }
        })
    }
    fn balloon_hover(&self) -> bool {
        self.entity()
            .and_then(|entity| entity.locomotor.as_ref())
            .is_some_and(|locomotor| locomotor.balloon_hover())
    }
    fn has_target(&self) -> bool {
        self.entry.entities.attack_target_of(self.id).is_some()
    }
    fn piggyback_active(&self) -> bool {
        self.entity()
            .is_some_and(|entity| entity.lift().swap_active())
    }
    fn locomotor_source(&self) -> bool {
        self.entity()
            .is_some_and(|entity| entity.lift().source().is_some())
    }
    fn piggyback_arrival(&mut self, _runtime: &mut JumpjetRuntime) {
        self.failed.set(true);
    }
    fn simple_deployer(&self) -> bool {
        self.object_type()
            .is_some_and(|object| object.is_simple_deployer)
    }
    fn type_flag_6ad(&self) -> bool {
        self.object_type()
            .is_some_and(|object| object.deploy_to_land)
    }
    fn set_speed_fraction(&mut self, fraction_bits: u64) {
        self.speed_fraction = Some(fraction_bits);
    }
    fn arrival_notify(&mut self) {
        self.arrival_notify = true;
    }
    fn snap_body_facing(&mut self, facing: u16) {
        self.facing = Some(facing);
    }
    fn hold_target_facing(&self) -> Option<u16> {
        let owner = self.entity()?;
        self.object_type().filter(|object| object.jumpjet_turn)?;
        crate::sim::movement::turret::facing_toward_target(
            owner,
            &self.entry.entities.attack_target_of(self.id)?,
            self.entry.entities,
            self.entry.terrain_objects,
            self.entry.terrain,
        )
    }
    fn cell_of(&self, xy: [i32; 2]) -> (i16, i16) {
        self.cell_of_xy(xy)
    }
    fn body_facing(&self) -> u16 {
        self.facing
            .or_else(|| self.entry.entities.body_facing_current(self.id, self.frame))
            .unwrap_or(0)
    }
    fn random_direction(&mut self) -> u32 {
        self.failed.set(true);
        0
    }
    fn air_slot_taken_at(&mut self, cell: (i16, i16)) -> bool {
        self.air_slots
            .holder(cell.0 as u16, cell.1 as u16)
            .is_some_and(|held| held != self.id)
    }
    fn holds_air_slot_at(&self, cell: (i16, i16)) -> bool {
        self.air_slots.holder(cell.0 as u16, cell.1 as u16) == Some(self.id)
    }
    fn air_slot_empty_at(&self, cell: (i16, i16)) -> bool {
        self.air_slots
            .holder(cell.0 as u16, cell.1 as u16)
            .is_none()
    }
    fn tracker_cell(&self) -> (i16, i16) {
        self.entity()
            .map_or((0, 0), |entity| entity.air_tracker_cell())
    }
    fn tracker_add(&mut self) {
        if self.failed.get() || self.tracker_add {
            self.failed.set(true);
            return;
        }
        self.tracker_add = true;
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
        if entity.air_spatial_bucket() != Some(bucket) {
            self.planned_tracker_bucket = Some(bucket);
        }
        self.planned_tracker_cell = Some(cell);
    }
    fn claim_air_slot_at(&mut self, cell: (i16, i16)) {
        if self.failed.get() || self.claim_air_slot.is_some() {
            self.failed.set(true);
            return;
        }
        self.claim_air_slot = Some(cell);
    }
    fn release_air_slot_at(&mut self, cell: (i16, i16)) {
        if self.failed.get() {
            return;
        }
        self.release_air_slots.push(cell);
    }
    fn set_destination_cell(&mut self, _cell: (i16, i16), _runtime: &mut JumpjetRuntime) {
        self.failed.set(true);
    }
    fn can_enter_cell(&self, cell: (i16, i16)) -> i32 {
        let answer = self.entry.mover_can_enter(
            self.id,
            cell,
            InfantryEntryArgs::REPAIR,
            crate::sim::movement::infantry_entry::EntryQueryMode::CheckLocomotor,
        );
        answer.map_or_else(|_| 0, i32::from)
    }
    fn sub_cell_free(&self, cell: (i16, i16), sub_cell: i32, bridge: bool) -> bool {
        if cell.0 < 0 || cell.1 < 0 || !(0..8).contains(&sub_cell) {
            return true;
        }
        let key = RawCellKey::Real(cell.0 as u16, cell.1 as u16);
        let layer = if bridge {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        self.entry.raw_occupation.bits_at(key, layer) & (1u8 << sub_cell) == 0
    }
    fn mission_is_seven(&self) -> bool {
        let mission = self.entry.entities.mission(self.id).unwrap_or_default();
        crate::sim::movement::jumpjet_movement::owner_mission_is_enter(mission)
    }
    fn stop_moving(&mut self, runtime: &mut JumpjetRuntime) -> i32 {
        self.failed.set(true);
        runtime.phase()
    }
    fn factory_contact_notify(&mut self, _runtime: &mut JumpjetRuntime) {
        let factory_contact = self
            .entity()
            .and_then(|owner| owner.seldom.radio_contacts.slot(0))
            .and_then(|contact| self.entry.entities.get(contact))
            .filter(|contact| contact.category() == crate::map::entities::EntityCategory::Structure)
            .and_then(|contact| {
                self.entry
                    .interner
                    .object_type(contact.type_ref(), self.entry.rules)
            })
            .is_some_and(|contact| {
                super::jumpjet_cruise::factory_contact_notifies(self.entry.rules, contact)
            });
        if factory_contact {
            self.failed.set(true);
        }
    }
    fn cell_high_bridge_at(&self, cell: (i16, i16)) -> bool {
        self.terrain().is_some_and(|terrain| {
            terrain.native_cell_flags(terrain.native_cell_identity(cell)) & 0x100 != 0
        })
    }
    fn begin_landing(&mut self, _destination: [i32; 3]) {
        self.failed.set(true);
    }
    fn deploy_latched(&self) -> bool {
        self.entity()
            .is_some_and(|entity| entity.landing_for_deploy())
    }
    fn deploy_facing(&self) -> Option<u16> {
        if self.entry.rules.ares() {
            let object = self.object_type()?;
            object.deploying_anim.as_ref()?;
            if let Some(dir) = object.techno_combat().movement().deploy_dir() {
                return Some(u16::from(dir) << 13);
            }
        }
        Some(u16::from(self.entry.rules.general.deploy_dir as u8) << 8)
    }
    fn touchdown(&mut self, _runtime: &mut JumpjetRuntime) -> bool {
        self.failed.set(true);
        false
    }
    fn finish_touchdown(&mut self, _runtime: &mut JumpjetRuntime) {
        self.failed.set(true);
    }
    fn crashing(&self) -> bool {
        self.entity()
            .is_some_and(|entity| entity.crash.is_crashing())
    }
    fn in_bounds(&self, cell: (i16, i16)) -> bool {
        super::sim_map_services::map_size_diamond(
            self.entry.playfield_bounds,
            self.playfield_size_height,
        )
        .is_some_and(|(width, height)| {
            crate::map::playfield::size_diamond_contains(width, height, cell)
        })
    }
    fn crash_relocate(&mut self, _coord: [i32; 3]) {
        self.failed.set(true);
    }
    fn mark(&mut self, put: bool) {
        if self.failed.get() {
            return;
        }
        let in_limbo = self
            .entry
            .entities
            .status(self.id)
            .is_some_and(|status| status.in_limbo());
        if in_limbo {
            return;
        }
        if put {
            if self.marked {
                return;
            }
            if !self.lifted_update || self.mark_put {
                self.failed.set(true);
                return;
            }
            self.marked = true;
            self.mark_put = true;
        } else {
            if !self.marked {
                return;
            }
            if !self.lifted_update {
                if self.tail_mark_remove {
                    self.failed.set(true);
                    return;
                }
                self.marked = false;
                self.tail_mark_remove = true;
                return;
            }
            if self.mark_put {
                if self.tail_mark_remove {
                    self.failed.set(true);
                    return;
                }
                self.marked = false;
                self.tail_mark_remove = true;
                return;
            }
            if self.mark_remove {
                self.failed.set(true);
                return;
            }
            self.marked = false;
            self.mark_remove = true;
        }
    }
    fn crash_impact(&mut self) {
        self.failed.set(true);
    }
    fn crash_latched(&mut self) {
        self.failed.set(true);
    }
    fn cell_coords(&self, cell: (i16, i16)) -> [i32; 3] {
        let coord = crate::sim::movement::target_cell_coord(
            cell.0 as u16,
            cell.1 as u16,
            self.terrain().map(NativeCellQuery::canonical).as_ref(),
        );
        [coord.x, coord.y, coord.z]
    }
    fn dropped(&self) -> bool {
        self.entity()
            .is_some_and(|entity| entity.seldom.drop_credit.being_manipulated())
    }
    fn crush_below(&mut self, _runtime: &mut JumpjetRuntime) -> bool {
        self.failed.set(true);
        false
    }
    fn jumpjet_type(&self) -> bool {
        self.object_type().is_some_and(|object| object.jumpjet)
    }
    fn wheel_clear(&self, _cell: (i16, i16)) -> bool {
        self.failed.set(true);
        false
    }
    fn sink(&mut self, _runtime: &mut JumpjetRuntime) {
        self.failed.set(true);
    }
    fn null_destination(&mut self, _runtime: &mut JumpjetRuntime) {
        self.failed.set(true);
    }
    fn clear_drop_credit(&mut self) {
        self.failed.set(true);
    }
    fn set_on_bridge(&mut self) {
        self.failed.set(true);
    }
}
