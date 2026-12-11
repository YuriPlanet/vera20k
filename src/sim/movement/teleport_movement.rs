//! Teleport (chrono) locomotor — instant relocation with chrono delay.
//!
//! Implements the Teleport state machine for chrono-style movement:
//! Relocate (instant, one frame) → ChronoDelay (global-frame timer) → Idle.
//!
//! Self-teleport relocates the unit in a single frame (Phase 0), then the unit
//! sits at the destination 50% translucent for `chrono_delay` frames until fully
//! materialized.
//!
//! Units with `Locomotor=Teleport` use this. A `Teleporter=` unit (the Chrono
//! Miner, whose primary locomotor is this one) drives instead wherever the
//! Unit setter's Teleporter arm (`0x007423CD`, `movement/track_path.rs`)
//! installs a Drive piggyback: every destination except a cell MOVE_HERE
//! while radio slot 0 is a `DockUnload=` building.
//!
//! No pathfinding — the unit is relocated instantly. The object turn runs the
//! rest of the warp around the relocation in native order (detach sweep,
//! departure WarpOut, parasite eject, Mark(UP), then after it Mark(DOWN),
//! `Per_Cell_Process(2)`, the NULL assign and the arrival WarpOut).
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/game_entity, sim/entity_store, sim/locomotor.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::GeneralRules;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_coordinate::foot_should_be_on_bridge;
use crate::sim::movement::infantry_scatter::infantry_destination_inputs_available;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::infantry_can_enter;
use crate::sim::world::mover_can_enter;
use std::sync::Arc;

const TELEPORT_WARP_DRAW_FLAGS: u32 = 0x600;

/// The warp's two VocClass::PlayAt calls at the owner's Location: ChronoOut
/// (the ordinary warp `0x0071962C`, the Chronosphere's state 2 `0x007198CE`)
/// and ChronoIn (`0x00719710`, state 5 `0x00719A70`).
#[derive(Clone, Copy)]
pub(crate) enum WarpSound {
    Out,
    In,
}

impl crate::sim::world::Simulation {
    /// One warp sound at the owner's current Location: the type's
    /// ChronoOutSound/ChronoInSound (TechnoType+0x578/+0x574), else
    /// `[AudioVisual]` (Rules+0x21C/+0x218), else silence. Out plays at the
    /// departure point (`0x0071960A..0x0071962C`, state 2 `0x007198CE`), In at
    /// the arrival point after SetHeight(0) and Mark(DOWN)
    /// (`0x007196EE..0x00719710`, state 5 `0x00719A70`).
    pub(crate) fn teleport_warp_sound(
        interner: &mut StringInterner,
        substrate: &ObjectSubstrate,
        terrain: Option<&ResolvedTerrainGrid>,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        sound: WarpSound,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let world = super::ground_pose::object_location(entity, terrain).into();
        let object = interner.object_type(entity.type_ref(), rules);
        let name = match sound {
            WarpSound::Out => object
                .and_then(|object| object.chrono_out_sound.clone())
                .or_else(|| rules.general.chrono_out_sound.clone()),
            WarpSound::In => object
                .and_then(|object| object.chrono_in_sound.clone())
                .or_else(|| rules.general.chrono_in_sound.clone()),
        };
        if let Some(name) = name {
            let sound_id = interner.intern(&name);
            sound_events.emit(crate::sim::world::SimSoundEvent::ChronoTeleport { sound_id, world });
        }
    }
}

/// `AnimClass([General] WarpOut=, Location, 0, 1, 0x600, 0, 0)` at the
/// owner's exact Location (`+0x9C`), constructed inside the mover's own
/// turn: the ordinary warp's departure and arrival (`0x00719442`,
/// `0x00719791`) and the Chronosphere's states 2 and 5 (`0x00719873`,
/// `0x00719B7C`).
pub(crate) fn teleport_warp_out(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let location = super::ground_pose::object_location(entity, resolved_terrain.as_ref());
    let world = crate::sim::anim_class::AnimWorldCoord {
        x: location.x,
        y: location.y,
        z: location.z,
    };
    let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
    let type_id = interner.intern(&rules.general.warp_out.name);
    let descriptor = AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: TELEPORT_WARP_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    if let Err(error) = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        world,
    ) {
        // An art type that never bound draws nothing natively either; see
        // `spawn_combat_explosion_anim`.
        log::debug!(
            "teleport warp [{}] did not construct: {error}",
            rules.general.warp_out.name
        );
    }
}

/// Phase within the teleport state machine.
///
/// Phase 0 relocates instantly in one frame, then the chrono delay timer
/// runs against global frames while the unit materializes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TeleportPhase {
    /// Instant relocation between the owner's Mark(UP) and Mark(DOWN). Executes in
    /// one frame, then transitions to ChronoDelay.
    Relocate,
    /// Post-warp chrono delay: unit sits at destination 50% translucent,
    /// The global-frame timer expires even while the owner is hidden in
    /// cargo; the class AI prologue's extra Process retires warp-in.
    ChronoDelay,
}

/// State for an in-progress teleport.
///
/// Set by `teleport_move_to()` and cleared when the chrono delay
/// expires. Presentation reads the owned warp-in flag to apply translucency.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TeleportState {
    phase: TeleportPhase,
    /// Armed XYZ (+1C in the complete native object), independently nullable
    /// from the retained resolver coordinate. No cell-centre mirror is stored.
    destination: Option<DriveCoord>,
    /// Teleport+3C's global-frame timer. Hidden cargo keeps this epoch;
    /// it does not pause merely because the infantry has no active AI turn.
    /// Native7194B1..719573 starts it;719BF0 checks globalFrame-start.
    delay_timer: crate::sim::timer::CdTimer,
}

impl TeleportState {
    pub fn phase(&self) -> TeleportPhase {
        self.phase
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn chrono_delay_ticks(&self) -> u32 {
        self.delay_timer.duration().max(0) as u32
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn destination(&self) -> Option<DriveCoord> {
        self.destination
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn target_cell(&self) -> Option<(u16, u16)> {
        self.destination
            .map(|coord| ((coord.x / 256) as u16, (coord.y / 256) as u16))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(phase: TeleportPhase, rx: u16, ry: u16, ticks: u32) -> Self {
        Self {
            phase,
            destination: Some(DriveCoord::cell(rx, ry, 0)),
            delay_timer: crate::sim::timer::CdTimer::started(0, ticks as i32),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_destination_for_test(&mut self, destination: DriveCoord) {
        self.destination = Some(destination);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_ticks_for_test(&mut self, ticks: u32) {
        self.delay_timer =
            crate::sim::timer::CdTimer::from_raw(self.delay_timer.start_frame(), ticks as i32);
    }

    /// The warp-in byte (`TechnoClass+0x271`) of the ordinary teleport:
    /// written 1 by the arrival (`0x00719579`), cleared by TimerCheck
    /// (`0x00719BF0`). The ordinary teleport never writes `+0x270`.
    pub fn warp_in_active(&self) -> bool {
        self.phase == TeleportPhase::ChronoDelay && self.delay_timer.duration() > 0
    }
}

/// Techno `+0x284`, the frames the Chronosphere's warp-in waits
/// (`0x00719B23`). The Techno constructor clears it (`0x006F2DDE`); a blocked
/// landing stores `[General] ChronoDelay=` (state 3, `0x00719983`), which
/// stays for every later warp of the object. Chrono reinforcement65F212 also
/// stores ChronoReinfDelay here before Process state3 overwrites it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct ChronoWarpDelay(i32);

impl ChronoWarpDelay {
    /// The stored frames.
    pub(crate) const fn get(self) -> i32 {
        self.0
    }

    /// State3's ChronoDelay719983 and reinforcement's ChronoReinfDelay65F212.
    pub(crate) fn store(&mut self, frames: i32) {
        self.0 = frames;
    }
}

/// The Chronosphere's warp on the Teleport a Chrono Warp piggybacks over a
/// Foot's locomotor (`SuperClass::Launch 0x006CC989..0x006CCB6A`): Teleport
/// Process's states (`+0x38`, `0x007197CC..0x00719BE2`, run by
/// `movement::teleport_chrono`), its timer, latch and warp-in. Temporal also
/// writes the Techno's +270 byte, which outlives this piggyback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChronoWarp {
    /// Teleport `+0x38`.
    state: u8,
    /// Techno `+0x280`: reinforcement65F29F requests state3. Process719338
    /// transfers it into +38; it remains nonzero until state7 clears it.
    pending_state: u8,
    /// Teleport `+0x3C..+0x44`.
    timer: crate::sim::timer::CdTimer,
    /// Techno `+0x288` ChronoDestCoords.
    destination: DriveCoord,
    /// Techno `+0x27C`: set by case 4, cleared by state 2.
    latched: bool,
    /// Pre-overlap saves kept Teleport's last +270 write here. The entity
    /// store consumes it when converting one of those saves.
    #[serde(rename = "warped_out")]
    legacy_warped_out: bool,
    /// Techno `+0x271` WarpingIn: set by state 2, cleared by TimerCheck's
    /// expiry and state 7.
    warping_in: bool,
}

impl std::hash::Hash for ChronoWarp {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.state.hash(state);
        self.timer.hash(state);
        self.destination.hash(state);
        self.latched.hash(state);
        self.is_departing().hash(state); // retain the historical Teleport hash
        self.warping_in.hash(state);
        // Existing Chronosphere warps have native pending0. Its absence and
        // zero have identical consumers; preserve their established hash fold.
        if self.pending_state != 0 {
            b"chrono-pending-v376".hash(state);
            self.pending_state.hash(state);
        }
    }
}

impl ChronoWarp {
    /// Case 4's arming of a fresh Teleport, whose constructor starts its
    /// timer at the current frame with no duration (`0x0071804C..0x00718058`),
    /// with the latch (`0x006CCC3D`) and the destination (`0x006CCC48`). The
    /// Super's owner goes to the object's `warped_by_house` (Techno `+0x42C`,
    /// `0x006CCC67`), which a Magnetron's drop also writes.
    pub(crate) fn new(destination: DriveCoord, frame: u32) -> Self {
        Self {
            state: 0,
            pending_state: 0,
            timer: crate::sim::timer::CdTimer::started(frame as i32, 0),
            destination,
            latched: true,
            legacy_warped_out: false,
            warping_in: false,
        }
    }

    /// Chrono reinforcement65F208: the newly placed member starts
    /// warping in without the Chronosphere's warp-out latch or 60-frame wait.
    /// The success-list pass publishes pending3 separately, after Mark0.
    pub(crate) fn reinforcement(destination: DriveCoord, frame: u32) -> Self {
        Self {
            latched: false,
            warping_in: true,
            ..Self::new(destination, frame)
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pending_state_for_test(&self) -> u8 {
        self.pending_state()
    }

    pub(crate) fn pending_state(&self) -> u8 {
        self.pending_state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_pending_state_for_test(&mut self, state: u8) {
        self.set_pending_state(state)
    }

    /// Reinforcement65F29F publishes Techno+280 after removing occupation.
    pub(crate) fn set_pending_state(&mut self, state: u8) {
        self.pending_state = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn state_for_test(&self) -> u8 {
        self.state()
    }

    pub(crate) fn state(&self) -> u8 {
        self.state
    }

    /// Teleport `+0x38`, which the Process's warp states
    /// (`0x007197CC..0x00719BE2`) and TimerCheck's expiry (`0x00719BF0`)
    /// store.
    pub(crate) fn set_state(&mut self, state: u8) {
        self.state = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn timer_for_test(&self) -> crate::sim::timer::CdTimer {
        self.timer()
    }

    pub(crate) fn timer(&self) -> crate::sim::timer::CdTimer {
        self.timer
    }

    pub(crate) fn start_timer(&mut self, frame: u32, duration: i32) {
        self.timer.start(frame as i32, duration);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn destination_for_test(&self) -> DriveCoord {
        self.destination()
    }

    pub(crate) fn destination(&self) -> DriveCoord {
        self.destination
    }

    /// Techno `+0x288`, moved by the Process's blocked-landing search.
    pub(crate) fn set_destination(&mut self, destination: DriveCoord) {
        self.destination = destination;
    }

    /// Techno `+0x27C`.
    pub(crate) fn latched(&self) -> bool {
        self.latched
    }

    pub(crate) fn take_legacy_warp_out(&mut self) -> bool {
        std::mem::take(&mut self.legacy_warped_out)
    }

    /// Only states 1 and 2 follow the departure timer's start at 7197DF
    /// and precede the state-2 clear. Used for historical hash continuity.
    pub(crate) fn is_departing(&self) -> bool {
        self.latched && matches!(self.state, 1 | 2)
    }

    /// Techno `+0x271`.
    pub(crate) fn warping_in(&self) -> bool {
        self.warping_in
    }

    /// Techno `+0x27C` and `+0x271`, on this Chronosphere warp.
    pub(crate) fn set_bytes(&mut self, latched: bool, warping_in: bool) {
        self.latched = latched;
        self.warping_in = warping_in;
    }

    /// Techno `+0x271`, cleared by TimerCheck's expiry and state 7.
    pub(crate) fn set_warping_in(&mut self, warping_in: bool) {
        self.warping_in = warping_in;
    }
}

/// Teleport718000 owns both the armed destination and resolver718B70's
/// persistent +28 XYZ. Stop718230 clears the request/armed XYZ but retains
/// +28; the next resolver releases that reservation before selecting another.
/// This complete payload travels with BEGIN/END and snapshot persistence.
/// Original Cell-request controls: infantry_scatter_destination --teleport-cell
/// (Infantry) and tools/spatial_oracle/cmin_dock (Unit).
#[derive(Debug, Default, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TeleportRuntime {
    resolved: Option<DriveCoord>,
    requested: bool,
    warp: Option<TeleportState>,
    #[serde(default)]
    chrono: Option<ChronoWarp>,
}

impl TeleportRuntime {
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_moving_for_test(&self) -> bool {
        self.is_moving()
    }

    /// Original718080 reads class+34 ==1, independently of the warp adapter.
    pub(crate) fn is_moving(&self) -> bool {
        self.requested
    }

    pub(crate) fn warp(&self) -> Option<&TeleportState> {
        self.warp.as_ref()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resolved_destination_for_test(&self) -> Option<DriveCoord> {
        self.resolved_destination()
    }

    pub(crate) fn resolved_destination(&self) -> Option<DriveCoord> {
        self.resolved
    }

    /// Teleport::Destination7180A0 copies complete-object+1C while moving.
    /// The armed request belongs to the ordinary warp adapter, independently
    /// of the resolver's +28 reservation and ChronoWarp's Techno+288 target.
    pub(crate) fn armed_destination(&self) -> Option<DriveCoord> {
        self.warp.as_ref().and_then(|warp| warp.destination)
    }

    pub(crate) fn chrono(&self) -> Option<&ChronoWarp> {
        self.chrono.as_ref()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn chrono_mut_for_test(&mut self) -> Option<&mut ChronoWarp> {
        self.chrono_mut()
    }

    pub(crate) fn chrono_mut(&mut self) -> Option<&mut ChronoWarp> {
        self.chrono.as_mut()
    }

    /// Case 4's arming of a fresh Teleport (`0x006CCC3D..0x006CCC67`).
    pub(crate) fn arm_chrono(&mut self, warp: ChronoWarp) {
        // Both adapters represent the same native Process state/timer. Once
        // a chrono warp owns it, an ordinary Move_To adapter cannot outlive it.
        self.warp = None;
        self.chrono = Some(warp);
    }

    /// State 7's return to state 0 (`0x00719BB4..0x00719BDF`): with every
    /// byte clear the warp is over. It also drops Is_Moving (`+0x34`).
    pub(crate) fn end_chrono(&mut self) {
        self.chrono = None;
        self.requested = false;
    }

    /// Update_Position's `+0x28` Marked coordinate (`0x007186B9..0x007186E4`).
    pub(crate) fn set_resolved_destination(&mut self, coord: DriveCoord) {
        self.resolved = Some(coord);
    }

    /// Ares 3.0 InfantryClass_Remove_Teleport (1005CD50, hook 0x51DF27):
    /// Limbo resets `+0x28` to the null coordinate, so the next REMOVE leaves
    /// the Location's occupation instead of the old Marked one.
    pub(crate) fn forget_resolved_destination(&mut self) {
        self.resolved = None;
    }

    pub(super) fn stop(&mut self) {
        self.requested = false;
        if let Some(warp) = self.warp.as_mut() {
            warp.destination = None;
            if warp.phase == TeleportPhase::Relocate {
                self.warp = None;
            }
        }
    }
}

impl crate::sim::game_entity::GameEntity {
    #[cfg(any(test, feature = "test-support"))]
    pub fn chrono_warp_for_test(&self) -> Option<&ChronoWarp> {
        self.chrono_warp()
    }

    /// The Chronosphere warp, on the active Teleport or one a Drive suspended:
    /// it holds the owner's `+0x271` and `+0x27C` whichever locomotor is active.
    pub(crate) fn chrono_warp(&self) -> Option<&ChronoWarp> {
        self.locomotor.as_ref()?.warp_teleport()?.chrono()
    }

    pub(crate) fn chrono_warp_mut(&mut self) -> Option<&mut ChronoWarp> {
        self.locomotor.as_mut()?.warp_teleport_mut()?.chrono_mut()
    }

    /// The warp on the active Teleport, whose Process runs its states: this
    /// Teleport's own state (`+0x38`, `0x0071935F`) or the owner's latch
    /// (`0x00719351`), which only the active warp Teleport holds.
    pub(crate) fn active_chrono_warp(&self) -> Option<&ChronoWarp> {
        self.locomotor.as_ref()?.teleport_runtime()?.chrono()
    }

    /// Techno `+0x27C`, the Chronosphere's warp latch.
    pub fn chrono_warp_latch(&self) -> bool {
        self.chrono_warp().is_some_and(ChronoWarp::latched)
    }

    /// View of the owned Teleport effect, including a suspended instance.
    /// Active locomotor queries and Process use only the active payload.
    pub fn teleport_state(&self) -> Option<&TeleportState> {
        self.locomotor.as_ref()?.teleport_effect_state()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_teleport_state_for_test(&mut self, state: Option<TeleportState>) {
        use super::locomotor::LocomotorState;
        if self
            .locomotor
            .as_ref()
            .is_none_or(|l| !l.has_teleport_instance())
        {
            if state.is_none() {
                return;
            }
            let teleport = LocomotorState::for_test_kind(LocomotorKind::Teleport);
            if let Some(active) = self.locomotor.take() {
                // Supplied Foot warp flags must not reclassify an already
                // active Walk/Drive fixture or discard its paid state. Keep
                // the effect in the same suspended-instance view used above.
                self.locomotor = Some(super::locomotion::piggyback::suspend_effect_for_test(
                    active, teleport,
                ));
            } else {
                self.locomotor = Some(teleport);
            }
        }
        let runtime = self
            .locomotor
            .as_mut()
            .unwrap()
            .teleport_instance_for_test_mut()
            .unwrap();
        runtime.resolved = state.as_ref().and_then(|state| state.destination);
        runtime.requested = state
            .as_ref()
            .is_some_and(|state| state.phase == TeleportPhase::Relocate);
        runtime.warp = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn teleport_state_for_test_mut(&mut self) -> Option<&mut TeleportState> {
        self.locomotor
            .as_mut()?
            .teleport_instance_for_test_mut()?
            .warp
            .as_mut()
    }
}

/// Compute the chrono warp delay in native gameplay frames from distance.
///
/// When `ChronoTrigger=yes`, delay scales linearly with distance in leptons,
/// divided by `ChronoDistanceFactor` (default 48), clamped to at least
/// `ChronoMinimumDelay` (default 16). Short distances below `ChronoRangeMinimum`
/// are forced to the minimum.
pub fn compute_chrono_delay(rules: &GeneralRules, distance_leptons: i32) -> u32 {
    if !rules.chrono_trigger {
        return rules.chrono_minimum_delay.max(0) as u32;
    }
    let mut delay = if rules.chrono_distance_factor > 0 {
        distance_leptons / rules.chrono_distance_factor
    } else {
        0
    };
    if delay < rules.chrono_minimum_delay {
        delay = rules.chrono_minimum_delay;
    }
    if distance_leptons < rules.chrono_range_minimum {
        delay = rules.chrono_minimum_delay;
    }
    delay.max(0) as u32
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
impl crate::sim::world::Simulation {
    #[cfg(test)]
    pub(crate) fn teleport_move_to(
        &mut self,
        id: u64,
        requested: DriveCoord,
        rules: &crate::rules::ruleset::RuleSet,
        is_harvester: bool,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> Result<bool, String> {
        teleport_move_to(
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
            requested,
            rules,
            is_harvester,
            registry,
        )
    }
}

pub(crate) fn teleport_move_to(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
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
    requested: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
    is_harvester: bool,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Result<bool, String> {
    use crate::map::entities::EntityCategory;
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::movement::infantry_entry::InfantryEntryArgs;
    use crate::sim::movement::locomotor::MovementLayer;

    let target = ((requested.x / 256) as u16, (requested.y / 256) as u16);
    let actor = substrate
        .entities
        .get(id)
        .ok_or("Teleport MoveTo lost owner")?;
    if actor
        .locomotor
        .as_ref()
        .and_then(|l| l.teleport_runtime())
        .is_none()
    {
        return Ok(false);
    }
    // Ares 3.0 TeleportLocomotionClass_ILocomotion_MoveTo_Deactivated
    // (1005D3E0, hook 0x71810D), first: a deactivated owner, or one whose
    // locomotor is powered off, refuses too. Then the owner's vt+0x37C
    // (`0x0071810D`), its vt+0x380 and the warp bytes.
    let ares_refuses = rules.ares_form()
        && (actor.deactivated.is_offline()
            || !actor
                .locomotor
                .as_ref()
                .is_some_and(|locomotor| locomotor.is_powered()));
    if ares_refuses
        || actor.is_under_emp(
            substrate
                .entities
                .unit_death_counter(id)
                .unwrap_or_default(),
        )
        || actor.parasite.is_paralyzed(session.binary_frame())
        || actor.is_warped_out()
        || actor.is_warping_in()
    {
        // The refusal's NavCom store (`0x00718213`).
        let entity = substrate.entities.get_mut(id).unwrap();
        let note = entity.note_names();
        entity.navigation.store_nav_com(None, note);
        return Ok(false);
    }
    let infantry = actor.category() == EntityCategory::Infantry;
    let latched = actor.chrono_warp_latch();
    let physical = super::ground_pose::position_world_coord(&actor.position);
    let marked = actor
        .locomotor
        .as_ref()
        .unwrap()
        .teleport_runtime()
        .unwrap()
        .resolved_destination();
    let previous = marked.unwrap_or(physical);
    // 0x00718B9F..0x00718BCF, 0x0071908D..0x007190A3: a latched owner
    // other than Infantry skips the resolution. After the resolver's
    // REMOVE at Marked-or-Location it PUTs at Marked as it stands (the
    // null coordinate's cell (0,0) without one); the tail
    // (0x00719249..0x007192BB) PUTs at Marked and accepts, or PUTs back at
    // Location and refuses, and Move_To takes the class NULL arm
    // (0x007181F9). The Chrono Warp's fresh Teleport has no Marked
    // coordinate, so its Unit drops the destination it was given.
    if latched && !infantry {
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            previous,
            false,
            rules.ares_form(),
        );
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            marked.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 }),
            true,
            rules.ares_form(),
        );
        if let Some(marked) = marked {
            crate::sim::world::Simulation::object_raw_receiver_at(
                &mut *substrate,
                path_grid_slot,
                resolved_terrain,
                id,
                marked,
                true,
                rules.ares_form(),
            );
            if let Some(runtime) = substrate
                .entities
                .get_mut(id)
                .and_then(|actor| actor.locomotor.as_mut())
                .and_then(|locomotor| locomotor.teleport_runtime_mut())
            {
                runtime.requested = true;
            }
            return Ok(true);
        }
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            physical,
            true,
            rules.ares_form(),
        );
        assign_null_destination(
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
        return Ok(false);
    }
    if infantry
        && !infantry_destination_inputs_available(
            &substrate.entities,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            session,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            id,
            actor
                .navigation
                .nav_com()
                .unwrap_or_else(|| crate::sim::components::NavTargetRef::cell(target.0, target.1)),
            rules,
            registry,
        )
    {
        return Err("Teleport Infantry resolution requires available class inputs".into());
    }
    // Dependency availability belongs to the destination transaction.
    // A direct call also refuses missing map inputs before its first write.
    if resolved_terrain.as_ref().is_none() {
        return Err("Teleport resolution requires map cells".into());
    }
    let resolution = (|| -> Result<Option<DriveCoord>, String> {
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            previous,
            false,
            rules.ares_form(),
        );
        let terrain = resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);
        let cell = cells.lookup_world(requested.x, requested.y);
        // Original718C23: strict signed comparison, independently of
        // OnBridge. The structural gate precedes the ground query.
        // Original717EC0 startup establishes B0EC38=104.
        let deck = cells.flags(cell) & 0x100 != 0
            && physical.z
                > super::ground_pose::query_ground_height(&cells, requested)?
                    .wrapping_add(3 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS);
        // 0x00718C7A..0x00718C80: every class but Infantry takes the Unit
        // arm; the latched one returned above.
        if !infantry {
            return teleport_unit_marked(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                &*interner,
                terrain_objects,
                session,
                debug_tools,
                fog,
                alliances,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                overlays,
                ares_firestorm,
                id,
                requested,
                deck,
                marked,
                rules,
            );
        }
        // Original718C90 Ready ->718C9F Commence follows the release and
        // deck lookup, before effective-mission reads/Cell481180. Use the
        // existing Mission authority; a queued Attack can become current
        // here after51AA40's earlier current-mission Stop decision.
        if mission_ready_to_commence(
            &substrate.occupancy,
            &substrate.entities,
            &substrate.miners,
            &*interner,
            houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            rules,
        ) {
            substrate
                .mission_commence_exact(id, session.binary_frame())
                .map_err(|error| format!("Teleport resolver Commence: {error}"))?;
        }
        // 718CA0..718DE3: Enter/Eaten/Capture/Patrol permit preferred
        // placement into their live object target. Pure Cell NavCom
        // has no RTTI receiver and keeps priority0. Original executed
        // object controls: infantry_teleport_destination transport_rows.
        let priority = substrate.entities.get(id).is_some_and(|actor| {
            if !matches!(
                actor.mission.effective().known(),
                Some(
                    crate::sim::mission::MissionType::Enter
                        | crate::sim::mission::MissionType::Eaten
                        | crate::sim::mission::MissionType::Capture
                        | crate::sim::mission::MissionType::Patrol
                )
            ) {
                return false;
            }
            let Some(reference) = actor.navigation.nav_com() else {
                return false;
            };
            let target_id = match reference {
                crate::sim::components::NavTargetRef::Object { id } => id,
                crate::sim::components::NavTargetRef::Cell { .. } => return false,
            };
            let Some(target) = substrate.entities.get(target_id) else {
                return false;
            };
            let cell = ((requested.x / 256) as u16, (requested.y / 256) as u16);
            match target.category() {
                EntityCategory::Unit | EntityCategory::Aircraft => {
                    (target.position.rx(), target.position.ry()) == cell
                }
                EntityCategory::Structure => {
                    substrate.occupancy.first_building_on_layer(
                        cell.0,
                        cell.1,
                        MovementLayer::Ground,
                    ) == Some(target_id)
                }
                EntityCategory::Infantry => false,
            }
        });
        let resolved = teleport_place_infantry(
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &*interner,
            &mut *rng,
            resolved_terrain.as_ref(),
            cell,
            requested,
            priority,
            deck,
            rules,
        )?;
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap()
            .teleport_runtime_mut()
            .unwrap()
            .resolved = resolved;
        let point = resolved.unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        let cell = NativeCellQuery::canonical(resolved_terrain.as_ref().unwrap())
            .lookup_world(point.x, point.y);
        let answer = infantry_can_enter(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.slave_managers,
            &*interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            ares_firestorm,
            id,
            cell,
            InfantryEntryArgs {
                direction: -1,
                height: -1,
                previous_cell: None,
            },
            rules,
        )?;
        let resolved = if answer.is_nonzero() { None } else { resolved };
        if resolved.is_some() {
            return Ok(resolved);
        }
        teleport_infantry_object_fallback(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            &mut *rng,
            zone_grid,
            path_grid_slot.as_deref(),
            resolved_terrain.as_ref(),
            overlays,
            session.binary_frame(),
            id,
            priority,
            deck,
            rules,
        )
    })();
    let resolved = resolution.unwrap_or_else(|error| {
        // A missing retained input is not a native admission code.
        // It must nevertheless leave the raw receiver consistent
        // and let Foot finish its ordinary refused-request tail.
        log::debug!("Teleport resolution {id} refused: {error}");
        None
    });
    substrate
        .entities
        .get_mut(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .teleport_runtime_mut()
        .unwrap()
        .resolved = resolved;
    let Some(resolved) = resolved else {
        // Original719286..7192AE restores the physical raw receiver
        // before returning false;7181F9 then calls the class NULL arm.
        crate::sim::world::Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            physical,
            true,
            rules.ares_form(),
        );
        assign_null_destination(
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
        return Ok(false);
    };
    // 0x00719270..0x00719276: the tail PUTs at Marked; Move_To arms it
    // (0x007181DB).
    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        resolved,
        true,
        rules.ares_form(),
    );
    Ok(arm_teleport(
        substrate.entities.get_mut(id).unwrap(),
        resolved,
        resolved_terrain.as_ref(),
        &rules.general,
        is_harvester,
    ))
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
/// `CellClass::PlaceInfantryInCell @ 0x00481180` as ResolveDestination
/// calls it (`0x00718E25`, `0x00719071`). The floor is sampled at the
/// input after the selection; a failed selection returns NULL without
/// that successful tail. The input's Z is not read.
fn teleport_place_infantry(
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: crate::map::cell_index::NativeCellIdentity,
    input: DriveCoord,
    priority: bool,
    deck: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::sim::movement::locomotor::MovementLayer;

    let terrain = resolved_terrain.ok_or("Teleport placement requires map cells")?;
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let Some(slot) = super::bump_crush::place_infantry_in_native_cell(
        raw_occupation,
        crate::sim::occupancy::RawCellKey::from_native(terrain, cell),
        if deck {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        },
        input,
        priority,
        super::bump_crush::GroundGate::Live {
            occupancy,
            entities,
            rules,
            interner,
        },
        &mut *rng,
    ) else {
        return Ok(None);
    };
    let floor = super::ground_pose::query_ground_height(&cells, input)?;
    Ok(Some(super::walk_head::selected_head(
        input, slot, floor, deck,
    )))
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
/// ResolveDestination's Infantry fallback (`0x00718ECB..0x00719088`), run
/// with Marked null: the placement refused, or Can_Enter_Cell did
/// (`0x00718E95`). A NavCom that is an Object (`+0x14 & 2`) gets
/// Find_Nearby_Passable_Cell (`0x0071900D`) from the cell of its own
/// vt+0x4C, with a null requester; a Cell NavCom, or none, stays refused.
/// The search takes the type's raw SpeedType (`+0x67C`) and MovementZone
/// (`+0x5B4`), the `GetZoneID` of the Foot's own vt+0x4C cell on its
/// ShouldBeOnBridge (`0x00718FE7`), the seed Cell's bridge bit, one cell,
/// the height gate and no preferred cell. A cell other than (0, 0) places
/// the infantry at that Cell's centre (vt+0x48) with the first placement's
/// priority and deck byte (`0x00719071`); no Can_Enter_Cell judges it.
/// Reach: a Chrono Legionnaire following a friendly vehicle past
/// GuardModeStray (Mission_AreaGuard `0x004D6AA0`) or sent to an object
/// by a team script. No RNG draw of its own beyond the placement's.
fn teleport_infantry_object_fallback(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut SimRng,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    priority: bool,
    deck: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::components::NavTargetRef;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};

    let actor = entities
        .get(id)
        .ok_or("Teleport resolution lost its owner")?;
    let Some(target @ NavTargetRef::Object { .. }) = actor.navigation.nav_com() else {
        return Ok(None);
    };
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Teleport resolution requires its type")?;
    let (speed_type, movement_zone) = (object.speed_type, object.movement_zone);
    let seed = navigation_target_coordinate(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        resolved_terrain,
        target,
        None,
        rules,
    )?;
    let seed = ((seed.x / 256) as i16, (seed.y / 256) as i16);
    let source = foot_navigation_coordinate(entities, resolved_terrain, id)?;
    let on_bridge = foot_should_be_on_bridge(entities, resolved_terrain, id)?;
    let terrain = resolved_terrain.ok_or("Teleport resolution requires map cells")?;
    let bridge_aware_zone = {
        let cells = NativeCellQuery::canonical(terrain);
        cells.flags(cells.lookup(seed)) & 0x100 != 0
    };
    let required_zone_id = zone_grid
        .ok_or("Teleport resolution requires zone topology")?
        .get_zone_id_native(
            terrain,
            (((source.x / 256) as u16), ((source.y / 256) as u16)),
            movement_zone,
            on_bridge,
        );
    let Some(found) = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        (i32::from(seed.0), i32::from(seed.1)),
        NearbyArgs {
            check_height: true,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type,
                    required_zone_id,
                    movement_zone,
                    bridge_aware_zone,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|cell| *cell != (0, 0)) else {
        return Ok(None);
    };
    let terrain = resolved_terrain.ok_or("Teleport resolution requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let cell = cells.lookup((found.0 as i16, found.1 as i16));
    let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(cell, &cells);
    teleport_place_infantry(
        occupancy,
        raw_occupation,
        entities,
        interner,
        rng,
        resolved_terrain,
        cell,
        DriveCoord { x, y, z: 0 },
        priority,
        deck,
        rules,
    )
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
/// ResolveDestination's Unit arm (`0x007190A8..0x00719235`), after the
/// shared REMOVE and deck byte; `marked` is Marked (`+0x28`) as the
/// request found it. Unless the request lies in the null cell (0, 0)
/// (`0x007190B6..0x007190F7`), the Unit's own
/// `Can_Enter_Cell(cell, -1, -1, NULL, 1)` (`0x0071911D`) judges its cell;
/// a nonzero answer searches Find_Nearby_Passable_Cell (`0x00719185`)
/// from it in NearbyLocation's shape, but with the type's raw SpeedType
/// (`+0x67C`), its MovementZone (`+0x5B4`) and the cell's `GetZoneID` on
/// the deck byte (`0x00719137`). A cell other than (0, 0) becomes Marked
/// (`0x007191AF..0x0071922F`): REMOVE at Marked as it stands (the null
/// coordinate's cell without one), Marked = the cell's own centre with Z
/// on its ground (`0x00578080`), PUT. Otherwise Marked keeps what it
/// held, which the tail PUTs and Move_To arms (`0x00719249..0x0071927F`):
/// a mover that has one warps back to it. Without one, Move_To takes the
/// class NULL arm (`0x007181F9`) and the order is dropped; a `Teleporter=`
/// Unit's NULL arm also installs a stopped Drive. Aircraft take this arm
/// too (`0x00718C7D` tests only for Infantry). No RNG draw, timer write
/// or detach.
///
/// Residual: without a Marked, the REMOVE at the null coordinate goes
/// `0x00744210` -> `0x00565730`, which on a retail map, where (0, 0) is
/// not allocated, clears the shared Dummy's occupation bit and sets the
/// Dummy's cell (`0x00ABDC74`) to (0, 0). VERA clears cell (0, 0)'s raw
/// entry and leaves the Dummy's cell as it was. Trigger: a mover's first
/// Teleport Move_To to a cell (each Chrono Miner's first warp, a chrono
/// reinforcement). Neither place holds the bit, so only the Dummy's cell
/// differs, which only the caller of a later off-map lookup could read.
fn teleport_unit_marked(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    requested: DriveCoord,
    deck: bool,
    marked: Option<DriveCoord>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<Option<DriveCoord>, String> {
    use crate::map::resolved_terrain::NativeCellQuery;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};

    // 0x007190B6..0x007190E1: each axis toward zero, as CellStruct words.
    let mut cell = ((requested.x / 256) as i16, (requested.y / 256) as i16);
    if cell != (0, 0) {
        let code = mover_can_enter(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.slave_managers,
            interner,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            teams,
            houses,
            resolved_terrain.as_ref(),
            overlays,
            ares_firestorm,
            id,
            cell,
            InfantryEntryArgs {
                direction: -1,
                height: -1,
                previous_cell: None,
            },
            EntryQueryMode::CheckLocomotor,
            rules,
        )?;
        if code != 0 {
            let object = substrate
                .entities
                .get(id)
                .and_then(|actor| interner.object_type(actor.type_ref(), rules))
                .ok_or("Teleport Unit resolution requires its type")?;
            let (speed_type, movement_zone) = (object.speed_type, object.movement_zone);
            let zone = zone_grid
                .zip(resolved_terrain.as_ref())
                .and_then(|(zones, terrain)| {
                    zones.get_zone_id_native(
                        terrain,
                        (cell.0 as u16, cell.1 as u16),
                        movement_zone,
                        deck,
                    )
                });
            cell = nearby_passable_cell(
                playfield_bounds,
                playfield_size_height,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                terrain_objects,
                zone_grid,
                path_grid_slot.as_deref(),
                resolved_terrain.as_ref(),
                overlays,
                session.binary_frame(),
                (i32::from(cell.0), i32::from(cell.1)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type,
                        required_zone_id: zone,
                        movement_zone,
                        bridge_aware_zone: deck,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
            .map_or((0, 0), |(x, y)| (x as i16, y as i16));
        }
    }
    // 0x00719190..0x007191A9
    if cell == (0, 0) {
        return Ok(marked);
    }
    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        marked.unwrap_or(super::foot_coordinate::NULL_COORD),
        false,
        rules.ares_form(),
    );
    let cells = NativeCellQuery::canonical(
        resolved_terrain
            .as_ref()
            .ok_or("Teleport resolution requires map cells")?,
    );
    // 0x007191BB..0x0071921E: the cell's own coordinate (vt+0x48) back to
    // its cell, toward zero, then that cell's centre.
    let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(cells.lookup(cell), &cells);
    let own_cell = ((x / 256) as i16, (y / 256) as i16);
    let mut resolved = DriveCoord::from(crate::sim::cell_kernel::cell_center(own_cell.into(), 0));
    resolved.z = super::ground_pose::query_ground_height(&cells, resolved)?;
    crate::sim::world::Simulation::object_raw_receiver_at(
        &mut *substrate,
        path_grid_slot,
        resolved_terrain,
        id,
        resolved,
        true,
        rules.ares_form(),
    );
    Ok(Some(resolved))
}

/// `TeleportLocomotionClass::Move_To @ 0x00718100`, reached by the
/// Unit/Infantry Foot tail, with its ResolveDestination (`0x00718B70`). Both
/// arms REMOVE at Marked (`+0x28`, or at the Location without one) first and
/// PUT at the new Marked last, on the canonical raw receiver; Marked survives
/// Stop and is released before the next selection. An Infantry Cell request
/// resolves through 718B70 -> 481180 -> 51BF90, a Unit's through its own
/// Can_Enter_Cell and Find_Nearby_Passable_Cell
/// ([`teleport_unit_marked`]). Original controls live in
/// infantry_scatter_destination --teleport-cell and
/// tools/spatial_oracle/cmin_dock (`assign_destination`).
///
/// Not ported: the null-request arm (`0x00718BF3..0x00718C13`, `0x00719237`).
/// Native makes a request at exactly the null coordinate Marked and refuses
/// it; VERA resolves it like any other. No caller passes it: Cell requests
/// are cell centres and no object stands at the map origin.
///
/// Object placement priority is executed separately against the original
/// transport_rows. EMP/death admission and chrono timing are separate
/// residuals; this entry does not certify them. A warped-out or warping-in
/// owner (vt+0x1D4/+0x1D8, `0x0071812E..0x0071814E`) refuses the request and
/// loses its NavCom (`0x0071820F`).
/// `TeleportLocomotionClass::Stop_Moving @ 0x00718230` on the owner's active
/// Teleport: it nulls the armed destination (+0x18..+0x20) and clears the
/// +0x30/+0x32 request bytes. The post-warp delay is the owner's (+0x271),
/// so a warping-in owner keeps it.
pub(crate) fn teleport_stop_moving(entity: &mut crate::sim::game_entity::GameEntity) {
    if let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|l| l.teleport_runtime_mut())
    {
        runtime.stop();
    }
}

/// Whether the owner's Teleport Process runs this frame: Teleport is its
/// active locomotor. A Teleport stashed under a Drive piggyback runs nothing,
/// so a warp Teleport the Unit setter's Drive suspended waits for
/// End_Piggyback. The Foot's Locomotor (`+0x674`) is then the
/// `TeleportLocomotionClass` whose Process is `0x007192F0`.
pub(crate) fn teleport_process_active(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Teleport)
}

impl crate::sim::world::Simulation {
    /// Foot Limbo's first Limbo calls ILocomotion `+0x9C(0)` (`0x004DB324`).
    /// Teleport's (`0x0071A090`) calls the owner's vtable `+0xF4` at
    /// Head_To_Coord, which is the owner's Location (`0x0055ACA0`). For an
    /// infantryman that is what clears his sub-cell: Infantry Mark clears none
    /// (`0x0047EAFE`).
    pub(crate) fn release_teleport_occupation_before_foot_limbo(
        substrate: &mut ObjectSubstrate,
        path_grid: &Option<Arc<PathGrid>>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        ares: bool,
    ) {
        let Some(coord) = substrate.entities.get(id).and_then(|entity| {
            (!entity.lifecycle.in_limbo() && teleport_process_active(entity))
                .then(|| super::ground_pose::position_world_coord(&entity.position))
        }) else {
            return;
        };
        Self::object_raw_receiver_at(
            substrate,
            path_grid,
            resolved_terrain,
            id,
            coord,
            false,
            ares,
        );
    }
}

/// Process `0x00719375..0x007193C1`: an owner whose exact coordinate is
/// already the armed destination takes `vt+0x480(NULL, 1)` and Stop_Moving
/// instead of the warp (`0x007197AF`): no animation, sound or PerCell.
pub(crate) fn warp_destination_reached(
    entity: &crate::sim::game_entity::GameEntity,
    _terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    entity
        .locomotor
        .as_ref()
        .and_then(|l| l.teleport_runtime())
        .and_then(|runtime| runtime.warp())
        .filter(|state| state.phase == TeleportPhase::Relocate)
        .and_then(|state| state.destination)
        .is_some_and(|destination| {
            super::ground_pose::position_world_coord(&entity.position) == destination
        })
}

/// Arm the warp: the destination request (`0x007181DB`) and its chrono delay
/// (`compute_chrono_delay`). A harvester (the Chrono Miner) takes no delay, so
/// its Relocate finishes in one frame.
///
/// Process measures the delay's distance when the warp starts
/// (`0x00719447..0x007194AC`): the owner's GetCoords less the destination, as
/// `(dx² + dz²) + dy²` through `Sqrt_Approx` and `Math::ftol`. VERA arms it
/// at the request, from the same coordinates while the owner stays put.
fn arm_teleport(
    entity: &mut crate::sim::game_entity::GameEntity,
    destination: DriveCoord,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &GeneralRules,
    is_harvester: bool,
) -> bool {
    let owner = super::ground_pose::object_get_coords(entity, terrain);
    let distance_leptons = crate::util::native_x87::sqrt_approx_length([
        owner.x.wrapping_sub(destination.x),
        owner.z.wrapping_sub(destination.z),
        owner.y.wrapping_sub(destination.y),
    ]);
    let chrono_ticks = if is_harvester {
        0
    } else {
        compute_chrono_delay(rules, distance_leptons)
    };

    // Attach the teleport state machine — starts in Relocate (instant).
    let teleport_state = TeleportState {
        phase: TeleportPhase::Relocate,
        destination: Some(destination),
        // Duration is prepared here; native Process starts the timer on the
        // actual relocation frame, before reaching its PerCell callback.
        delay_timer: crate::sim::timer::CdTimer::from_raw(
            crate::sim::timer::PAUSED_START_FRAME,
            chrono_ticks as i32,
        ),
    };
    let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|l| l.teleport_runtime_mut())
    else {
        return false;
    };
    runtime.resolved = Some(destination);
    runtime.requested = true;
    runtime.warp = Some(teleport_state);

    true
}

impl crate::sim::world::Simulation {
    /// The single port of `TeleportLocomotionClass::TimerCheck @ 0x00719BF0`.
    /// Native719C15 clears warp-in before the no-target scan/idle callbacks;
    /// positive Chronosphere state advances only after those callbacks.
    /// Ordinary CLEG epoch/flag controls are in infantry_teleport_destination;
    /// superweapon_oracle's chrono_process controls pin callback order with
    /// their explicitly recorded scan/acquisition/idle seams.
    ///
    pub(crate) fn teleport_timer_check(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        ctx: &mut crate::sim::world::ObjectAiCtx<'_>,
    ) -> bool {
        let frame = self.session.binary_frame() as i32;
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let (timer, chrono) = if let Some(warp) = entity.chrono_warp() {
            (warp.timer(), true)
        } else {
            let Some(warp) = entity
                .locomotor
                .as_ref()
                .and_then(|locomotor| locomotor.teleport_runtime())
                .and_then(|runtime| runtime.warp.as_ref())
                .filter(|warp| warp.phase == TeleportPhase::ChronoDelay)
            else {
                return false;
            };
            (warp.delay_timer, false)
        };
        if !timer.expired(frame) {
            return false;
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            if chrono {
                if let Some(warp) = entity
                    .locomotor
                    .as_mut()
                    .and_then(|locomotor| locomotor.warp_teleport_mut())
                    .and_then(|runtime| runtime.chrono_mut())
                {
                    warp.set_warping_in(false);
                }
            } else if let Some(runtime) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.teleport_runtime_mut())
            {
                // The ordinary adapter's lifetime ends when its native
                // warp-in flag clears. Resolved +28/request stay owned.
                runtime.warp = None;
            }
        }
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.attack_target.target().is_none())
        {
            self.shorten_passive_scan_timer(id);
            if !crate::sim::world::passive_target_acquire(self, id, rules, ctx) {
                crate::sim::world::enter_idle_mode(
                    self,
                    id,
                    rules,
                    Some(rules.overlay_registry()),
                    &mut ctx.effects,
                );
            }
        }
        if chrono
            && let Some(warp) = self
                .substrate
                .entities
                .get_mut(id)
                .and_then(|entity| entity.locomotor.as_mut())
                .and_then(|locomotor| locomotor.warp_teleport_mut())
                .and_then(|runtime| runtime.chrono_mut())
            && warp.state() > 0
        {
            warp.set_state(warp.state() + 1);
        }
        true
    }
}

/// Teleport Process (`0x007192F0`)'s own state for one owner, which the
/// object turn admits with Teleport as its active locomotor: Relocate moves
/// the owner in one frame (`0x00719631..0x007196B2`); ChronoDelay then checks
/// its global-frame epoch until the teleport completes. Answers true for a
/// ChronoDelay warp, whose check
/// ([`crate::sim::world::Simulation::teleport_timer_check`]) the caller makes
/// next; false after a Relocate step and when the owner has no warp armed or
/// warping in.
#[must_use = "run TimerCheck when true (teleport_timer_check)"]
pub(crate) fn process_teleport(
    entities: &mut EntityStore,
    map: &WorldMap,
    binary_frame: u32,
    id: u64,
) -> bool {
    let Some(phase) = entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .and_then(|locomotor| locomotor.teleport_runtime())
        .and_then(|runtime| runtime.warp.as_ref())
        .map(|warp| warp.phase)
    else {
        return false;
    };
    if phase == TeleportPhase::ChronoDelay {
        return true;
    }
    let frame = binary_frame as i32;
    let terrain = map.resolved_terrain.as_ref();
    let reached = entities
        .get(id)
        .is_some_and(|entity| warp_destination_reached(entity, terrain));
    let Some(entity) = entities.get_mut(id) else {
        return false;
    };
    // Temporarily take the same owned warp while committing Object coordinates.
    // The persistent resolver coordinate remains in the complete payload.
    let Some(mut teleport) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
        .and_then(|runtime| runtime.warp.take())
    else {
        return false;
    };
    let mut finished = false;

    // Track phase before processing to detect transitions.
    let phase_before = teleport.phase;

    match teleport.phase {
        // 0x007197AF: Stop_Moving only; the caller runs the NULL assign.
        TeleportPhase::Relocate if reached => {
            finished = true;
        }
        TeleportPhase::Relocate => {
            teleport
                .delay_timer
                .start(frame, teleport.delay_timer.duration());
            // Instant relocation in one frame.
            let destination = teleport
                .destination
                .expect("armed Teleport has destination XYZ");
            entity.position.put_world_xy([destination.x, destination.y]);
            // Process719631..7196B2: SetCoords, resolve destination bridge,
            // then Object+1CC/5F5FA0 SetHeight(0). An old split altitude
            // must not reappear in the arrival XYZ.
            // RESIDUAL: native sets the Location through
            // FootClass::SetLocation (vt+0x1B4, 0x00719637 and again at
            // 0x00719684); the retained Process adapter applies SetHeight(0)
            // after its XY write and skips the OpenTopped rider tail. Trigger:
            // an OpenTopped Foot whose active locomotor is a Teleport taking an
            // ordinary Move_To. No retail Teleport type carries passengers. A
            // superweapon warp (0x006CC989..0x006CC999) sets the latch and runs
            // the Chronosphere states, whose SetLocation keeps the rider tail
            // (`teleport_chrono.rs`), so the only window is between that warp's
            // state 7 and its piggyback END, which the Foot AI tail normally
            // takes in the same frame. Effect: the riders stay at the
            // departure point.
            if let Some(terrain) = terrain {
                let cell = terrain.native_cell_identity((
                    (destination.x / 256) as i16,
                    (destination.y / 256) as i16,
                ));
                entity
                    .on_bridge
                    .store(terrain.native_cell_flags(cell) & 0x100 != 0);
                entity.position.store_cell_level_on_deck(
                    terrain.native_cell_ground_fields(cell).0,
                    entity.on_bridge(),
                    terrain.corrected_high_bridge_deck_at(cell),
                );
            }
            let on_bridge = entity.on_bridge();
            entity.position.set_height(on_bridge, 0, terrain, None);
            // The path layer follows the destination's OnBridge. The cell
            // lists move through the caller's Mark pair around this
            // relocation (`0x007195D4` UP, `0x007196B8` DOWN).
            if let Some(locomotor) = entity.locomotor.as_mut() {
                locomotor.store_ground_layer(on_bridge);
            }
            // Harvester instant-warp: when chrono delay is 0, finish in one
            // frame (cleanup runs at end of this frame) — no post-warp lock.
            if teleport.delay_timer.duration() == 0 {
                finished = true;
            } else {
                teleport.phase = TeleportPhase::ChronoDelay;
            }
        }
        TeleportPhase::ChronoDelay => unreachable!("delay handled by the shared TimerCheck"),
    }

    let Some(runtime) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
    else {
        return false;
    };
    if phase_before == TeleportPhase::Relocate && reached {
        // 0x007197BD: Stop_Moving retires the request of a warp already on
        // its destination. A relocation's Stop (`0x00719725`) follows the
        // arrival Per_Cell_Process, so the object turn makes it
        // ([`super::locomotor::LocomotorState::teleport_process_stop`]).
        runtime.requested = false;
    }
    runtime.warp = (!finished).then_some(teleport);
    false
}

#[cfg(all(test, tests_sim_movement))]
#[path = "teleport_cell_destination_tests.rs"]
mod cell_destination_tests;

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;

    /// An owner whose active locomotor is Teleport.
    fn teleport_owner(id: u64, name: &str, rx: u16, ry: u16) -> GameEntity {
        let mut entity = GameEntity::test_default(id, name, "Americans", rx, ry);
        entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
        entity
    }

    fn default_rules() -> GeneralRules {
        GeneralRules::default()
    }

    /// Process as the object turn runs it: a ChronoDelay warp's TimerCheck
    /// follows.
    fn process(sim: &mut crate::sim::world::Simulation, id: u64) {
        if process_teleport(
            &mut sim.substrate.entities,
            &sim.map,
            sim.session.binary_frame(),
            id,
        ) {
            sim.teleport_timer_check(
                id,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
        }
    }

    #[test]
    fn class_ai_prologue_retires_hidden_teleport_on_the_original_epoch() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/infantry_teleport_prologue.json",
        ))
        .unwrap();
        let rows = corpus["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 8);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n0=CLEG\n[CLEG]\nStrength=125\n",
            ))
            .unwrap();
        for row in rows {
            let input = &row["input"];
            let mut sim = crate::sim::world::Simulation::new();
            let mut actor = teleport_owner(1, "CLEG", 5, 5);
            actor.set_category_for_test(crate::map::entities::EntityCategory::Infantry);
            actor
                .lifecycle
                .set_in_limbo_for_test(input["in_limbo"].as_bool().unwrap());
            if input["in_open_transport"].as_bool().unwrap() {
                actor.set_passenger_role_for_test(
                    crate::sim::passenger::PassengerRole::inside_for_test(3, true),
                );
            }
            // Like the native control, a non-null TarCom avoids the separate
            // scan/idle callback path. Production boarding tests cover it.
            actor
                .attack_target
                .set_for_test(Some(crate::sim::combat::TargetKind::Entity(2)));
            actor.install_teleport_state_for_test(Some(TeleportState {
                phase: TeleportPhase::ChronoDelay,
                destination: Some(DriveCoord::cell(5, 5, 0)),
                delay_timer: crate::sim::timer::CdTimer::started(
                    input["timer_start"].as_i64().unwrap() as i32,
                    input["timer_duration"].as_i64().unwrap() as i32,
                ),
            }));
            sim.session
                .set_binary_frame_for_test(input["frame"].as_u64().unwrap() as u32);
            sim.substrate.entities.insert(actor);
            let mut bridge_changed = false;
            assert!(!sim.temporal_ai_prologue(
                1,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
                &mut bridge_changed,
            ));
            let actor = sim.substrate.entities.get(1).unwrap();
            assert_eq!(
                actor.is_warping_in(),
                row["output"]["warping_in"].as_bool().unwrap(),
                "{row}"
            );
            assert_eq!(
                actor.attack_target.target().unwrap(),
                crate::sim::combat::TargetKind::Entity(2)
            );
            assert_eq!((actor.position.rx(), actor.position.ry()), (5, 5));
            assert_eq!(
                actor.lifecycle.in_limbo(),
                input["in_limbo"].as_bool().unwrap()
            );
            assert!(!bridge_changed);
        }
    }

    #[test]
    fn stop_moving_drops_an_armed_warp_but_not_a_warp_in() {
        let mut sim = crate::sim::world::Simulation::new();
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CLEG", 5, 5));
        let rules = default_rules();
        let owner = sim.substrate.entities.get_mut(1).unwrap();
        assert!(arm_teleport(
            owner,
            DriveCoord::cell(20, 20, 0),
            None,
            &rules,
            false
        ));
        teleport_stop_moving(owner);
        assert!(owner.teleport_state().is_none());

        assert!(arm_teleport(
            owner,
            DriveCoord::cell(20, 20, 0),
            None,
            &rules,
            false
        ));
        process(&mut sim, 1);
        let owner = sim.substrate.entities.get_mut(1).unwrap();
        assert!(owner.is_warping_in());
        teleport_stop_moving(owner);
        assert!(owner.is_warping_in());
    }

    /// Process `0x00719454..0x007194AC` executed on each row's owner GetCoords
    /// and destination (`tools/spatial_oracle/sqrt_approx_distances.py`). A
    /// factor of one with no minimum arms the distance itself as the delay.
    #[test]
    fn chrono_distance_matches_original_rows() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/sqrt_approx_distances.json",
        ))
        .unwrap();
        let mut rules = default_rules();
        rules.chrono_trigger = true;
        rules.chrono_distance_factor = 1;
        rules.chrono_minimum_delay = 0;
        rules.chrono_range_minimum = 0;
        let rows = corpus["teleport"].as_array().unwrap();
        for row in rows {
            let [owner, destination] = [&row["owner"], &row["destination"]]
                .map(|v| serde_json::from_value::<[i32; 3]>(v.clone()).unwrap());
            let mut entity = teleport_owner(1, "CLEG", 0, 0);
            entity.position.put_world_xy([owner[0], owner[1]]);
            entity.position.set_exact_z_leptons_for_test(Some(owner[2]));
            let [x, y, z] = destination;
            assert!(arm_teleport(
                &mut entity,
                DriveCoord { x, y, z },
                None,
                &rules,
                false
            ));
            assert_eq!(
                i64::from(entity.teleport_state().unwrap().chrono_delay_ticks()),
                row["expected"].as_i64().unwrap(),
                "{}",
                row["name"]
            );
        }
        assert_eq!(rows.len(), 4);
    }

    /// With is_harvester=true, the Relocate phase finishes the teleport in a single
    /// tick (skipping ChronoDelay).
    #[test]
    fn test_harvester_relocate_cleans_up_in_one_tick() {
        let mut sim = crate::sim::world::Simulation::new();
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CMIN", 5, 5));
        let rules = default_rules();

        assert!(arm_teleport(
            sim.substrate.entities.get_mut(1).unwrap(),
            DriveCoord::cell(20, 20, 0),
            None,
            &rules,
            true
        ));

        // Single frame: position snaps, then cleanup runs because the configured delay is zero.
        process(&mut sim, 1);

        let entity = sim.substrate.entities.get(1).expect("should exist");
        assert_eq!(entity.position.rx(), 20);
        assert_eq!(entity.position.ry(), 20);
        assert!(
            entity.teleport_state().is_none(),
            "harvester teleport should clean up in one frame"
        );
    }

    /// Process (`0x00719631..0x007196B2`) resolves the destination's bridge
    /// before SetHeight(0): an arrival on a fixed high-bridge deck over a dip
    /// stores that deck as its level, not the dip's ground plus four.
    #[test]
    fn an_arrival_over_a_dip_stores_the_decks_level() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};

        let mut sim = crate::sim::world::Simulation::new();
        // The anchor at level 5 puts the deck at 9; its lane (10, 9) is a dip.
        let mut terrain = test_grid(32, 32, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = if (x, y) == (10, 9) { 0 } else { 5 };
            cell
        });
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new((10, 8), 0, true),
            BridgeStampFamily::Nesw,
        );
        sim.install_resolved_terrain_for_new_map(terrain);
        sim.substrate
            .entities
            .insert(teleport_owner(1, "CMIN", 20, 20));
        assert!(arm_teleport(
            sim.substrate.entities.get_mut(1).unwrap(),
            DriveCoord::cell(10, 9, 0),
            None,
            &default_rules(),
            true
        ));

        process(&mut sim, 1);

        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!((entity.position.rx(), entity.position.ry()), (10, 9));
        assert!(entity.on_bridge());
        assert_eq!(entity.position.z(), 9);
    }

    /// Regression: non-harvester (Chrono Legionnaire path) still goes through the
    /// full Relocate → ChronoDelay countdown.
    #[test]
    fn test_non_harvester_uses_full_chrono_delay() {
        let mut sim = crate::sim::world::Simulation::new();
        let e = teleport_owner(1, "CLEG", 5, 5);
        sim.substrate.entities.insert(e);
        let rules = default_rules();

        assert!(arm_teleport(
            sim.substrate.entities.get_mut(1).unwrap(),
            DriveCoord::cell(20, 20, 0),
            None,
            &rules,
            false
        ));
        let initial_ticks = sim
            .substrate
            .entities
            .get(1)
            .and_then(|e| e.teleport_state())
            .map(|t| t.chrono_delay_ticks())
            .expect("teleport_state");
        assert!(
            initial_ticks > 0,
            "non-harvester must keep the distance-based chrono lock"
        );

        // Frame 1: Relocate snaps position and transitions to ChronoDelay (NOT cleanup).
        process(&mut sim, 1);
        let ts = sim
            .substrate
            .entities
            .get(1)
            .and_then(|e| e.teleport_state())
            .expect("still warping after Relocate");
        assert_eq!(ts.phase(), TeleportPhase::ChronoDelay);
        assert_eq!(ts.chrono_delay_ticks(), initial_ticks);
    }
}
