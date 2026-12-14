//! Batched target scans: the scans a live object pass's targeting slots and
//! Area Guard and Hunt handlers, and the team step's patrolling leaders, are
//! due to run are answered side by side when the pass or the step begins.
//!
//! Three callers of `Retaliate_And_Scan` are batched:
//! - `TechnoClass::AI_Update`'s targeting slot (`0x006FA65A..0x006FA6EE`)
//!   scans with mask 1 around the object's own coordinate once its targeting
//!   timer has run out: the passive block's Passive_Target_Acquire or, for an
//!   attack-mover, Arrival_Target_Handler (`0x004DF3A0`).
//! - `FootClass::Mission_AreaGuard` (`0x004D6AA0`) scans with mask 2 around
//!   its post once its handler runs with no target held, it can acquire one
//!   and its targeting timer has run out.
//! - `FootClass::Mission_Hunt` (`0x004D5350`) scans with mask 0 around the
//!   object's own coordinate at every handler run with no target held.
//!
//! With batching on, the live object pass first finds the objects whose turn
//! reaches Greatest_Threat this frame as the world stands, and with which
//! mask and coordinate ([`Simulation::scan_ahead`]: the Area Guard or Hunt
//! handler's scan, which runs first in a turn, else the targeting slot's),
//! and runs their Greatest_Threat (`0x006F8DF0`, through the `+0x3C4` override)
//! side by side, on the worker threads and the simulation's own, against that
//! frame-start world. At the object's turn a scan with
//! that mask and coordinate takes the answer in place of its own
//! Greatest_Threat when the object still stands as it did ([`ScannerKey`])
//! and the pick still stands as the scan saw it
//! ([`Simulation::take_batched_scan`]); otherwise it scans as usual. An
//! answer is for one call ([`ScanCall`]): any other Greatest_Threat of the
//! object, such as the deploy shim's in-place rescan (`0x0051F330`) with the
//! slot's mask and coordinate, scans live.
//!
//! Phase 1's plan (`world::parallel_ai`) reads whether a steady object's
//! passive block answer picked nothing ([`turn_scan_finds_nothing`]). Its
//! commit then takes the answer at the object's turn, as the block would
//! (`target_scan::PassiveScanWorld::take`).
//!
//! The team step batches one direct call: a patrolling team's leader
//! (`TeamClass::Script_Patrol_To_Waypoint`, `0x006ECDDF..0x006ECE06`) scans
//! with mask 1 around a copy of its Location when its team's scan is due.
//! With batching on, the step first finds the leaders whose scan is due as
//! the teams stand (`Simulation::due_patrol_leaders`) and answers their scans
//! ([`Simulation::plan_team_patrols`]); the direct call
//! (`direct_greatest_threat`, [`ScanCall::Direct`]) takes its answer under
//! the same rules, and the step drops the rest when it ends, before the
//! object pass begins. The step's other direct calls, actions 0 and 57's,
//! ask their quarry's mask, so they find none.
//!
//! An answer's pick is held across the turns before the scanner's, as a
//! TarCom is, so what releases a TarCom releases the pick too
//! ([`Simulation::release_batched_scan_pick`]): the pointer-expiry broadcast
//! (`0x007258D0`; a kill's or a cloak's Detach_All, limbo) and the detach
//! targeting sweep (`0x0070D4A0`; an owner change, a sale). A pick whose
//! owner changed, or whose owner the scanner's house now allies or no longer
//! allies, or that GetFireError now refuses is not taken either: ILLEGAL or
//! CANT, and for a mask-1 scan RANGE (with CanFireAt asked directly whenever
//! pre-T61 Rearm, Ammo, Cloaked or Busy returns ahead of T61 InRange). The
//! slot's next drop step would drop a passive pick that left weapon range, and
//! a type without `GuardRange=` takes a mask-1 pick only in it (InRange); a
//! `GuardRange=` type's mask-1 walk admits by distance alone (`0x006F8178`), so
//! its pick beyond weapon range is refused once it moves and it scans live.
//! Area Guard and Hunt pick beyond weapon range by design, so their check skips
//! the range test and reaches the class tests after it.
//!
//! Sim-scale deviation from native order (update order and same-frame
//! effects), kept so target scans are answered side by side at 20,000 units:
//! an answered scan sees the world as it stood when the pass began, not as
//! the scanner's turn finds it. A target that an earlier turn in the same
//! pass admits (for a campaign player's scanner, discovers: the target's own
//! vt+0x4A0 prelude or a reveal, read by the `0x006F81BE` gate), brings into
//! reach or makes better is seen one scan later:
//! the targeting slot's `[General] NormalTargetingDelay=` frames later, plus
//! the 0..2 draw; Area Guard's at its next handler run with the timer run
//! out; Hunt's at its next handler run. An estimate another scan debited
//! during those turns does not lower this scan's scores (`VHPScan=`, retail
//! `[NASAM]` only). The scan's own effects
//! stay at the object's turn in native order: the scan frame stamp, the
//! RandomRanged(0, 2) draw, the timer, the drop step, the assignment, the
//! estimate debit and Foot+688's write. Greatest_Threat draws only for a
//! computer's disguise detection (`0x006F851C`) of a blinking candidate: an
//! answer that drew is dropped, and so is one that refused a disguised
//! candidate for want of a blink once a shot starts a blink during the pass
//! ([`Simulation::note_disguise_blink_started`]); their objects scan live.
//! Residual: a candidate that disguises or comes into reach during the pass
//! is not seen by an answer, and neither is its roll. In the same way a
//! patrolling leader's answer sees the world as the team step began, not as
//! its team's update finds it, a sim-scale deviation pending side-by-side
//! play: what the step's earlier updates change, such as an order another
//! team gives its members, is seen by the team's next scan, a period later
//! (`[AI] PatrolScan=`); the teams' scans also spread over that period
//! (`team_action_patrol_waypoint`). Each answer reads only the world its
//! pass or step began with, and its copy of the Dummy (below) starts
//! from the shared word on whichever thread it runs, so no result depends on
//! the thread count. Simulations start without batching; real matches,
//! replay reconstruction and sim-bench turn it on
//! ([`Simulation::batch_target_scans`]). A save carries the setting, so a
//! save made without batching resumes scanning in native order.
//!
//! Lookups off the map stamp the shared Dummy, so each answer works on its
//! own copy of the Dummy's coordinate (`SharedCellDummy::detached_stamps`),
//! and an answer whose lookups changed that copy at any point is dropped and
//! its object scans live, stamping as native. Residuals: an answer whose
//! lookups stamped only the coordinate the Dummy held when the pass began is
//! kept, so its stamps never reach the shared Dummy, and a later read that
//! does not stamp first sees the last serial stamp; the turn's GetFireError
//! on the pick runs InRange's line query, whose lookups can stamp where the
//! serial scan's did not. A `DistributedFire=` scanner (retail `[AEGIS]`)
//! keeps the candidates its walk collects, so it always scans live. Aircraft
//! guard areas and hunt through their own missions (`aircraft_guard`,
//! `aircraft::hunt_mission`), patrolling Foot scan through `foot_patrol`'s
//! own call, deployed infantry guard areas through the deploy shim
//! (`0x00521320`), and a computer house's deployed infantryman undeploys in
//! Hunt, so none of those is foreseen.

mod target_gate;
use target_gate::TargetGate;

use std::collections::BTreeSet;

use super::target_scan::{TargetingSlot, passive_acquire_gate};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::combat_weapon::{
    AttackerFacts, attacker_facts, controlled_transport_house, is_ally_by_object, weapon_range,
};
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::fire_error_world::{FireSubject, FirerPart};
use crate::sim::combat::greatest_threat::{RetargetAfterStop, ThreatScanOutcome};
use crate::sim::combat::{ScanMission, TargetKind};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::mission::mega_mission::ArrivalStep;
use crate::sim::mission::mega_mission::foot_arrival_step;
use crate::sim::movement::FacingClass;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::LogicVector;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::techno_ai::target_scan::{direct_scan_coord, select_weapon, threat_scan};
use crate::sim::world::world_spawn::entity_object_type;
use crate::util::fixed_math::SimFixed;

/// This live object pass's or team step's answered scans. Every field is
/// serde-skipped: saves encode `Option<ScanBatch>` as the setting alone, the
/// same bytes the retired empty struct wrote.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ScanBatch {
    /// Sorted `(object_id, payload_index)` index (`u32::MAX` once taken).
    /// Sort only these small entries. The answers stay in worker output order.
    #[serde(skip)]
    index: Vec<(u64, u32)>,
    #[serde(skip)]
    payloads: Vec<ScanAnswer>,
    /// `EntityStore::current_pass()` and `Houses::writes()` captured when this
    /// batch was installed, enabling O(1) unwritten-scanner fast validation.
    #[serde(skip)]
    entity_pass: u16,
    #[serde(skip)]
    houses_writes: u64,
    #[serde(skip)]
    binary_frame: u32,
    /// Geometry checked by the selected target's range query.
    #[serde(skip)]
    surface: ScanSurface,
    /// The picks a release reached during the pass or step.
    #[serde(skip)]
    released: BTreeSet<u64>,
    /// A shot started a disguise blink during the pass or step
    /// ([`Simulation::note_disguise_blink_started`]).
    #[serde(skip)]
    blink_started: bool,
    /// Entity IDs whose estimated health was debited by a scan during a
    /// recovery frame (`binary_frame & 4 != 0`), so parallel Phase 1 clock
    /// commits scheduled after the scanner can still apply same-frame recovery.
    #[serde(skip)]
    debited_targets: Vec<u64>,
    /// Reusable patrol-leader scan slots retained across team passes.
    #[serde(skip)]
    patrol_scans: PatrolScans,
    /// Answers scans took.
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    used: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ScanSurface {
    terrain: Option<(u64, u64)>,
    overlays: Option<u64>,
}

impl ScanSurface {
    fn read(terrain: Option<&ResolvedTerrainGrid>, overlays: Option<&OverlayGrid>) -> Self {
        Self {
            terrain: terrain.map(|map| (map.mutation_epoch(), map.cells_writes())),
            overlays: overlays.map(OverlayGrid::cell_writes),
        }
    }
}

const TAKEN_PAYLOAD: u32 = u32::MAX;

/// An object's id and the answer to its scan returned from a worker before
/// installation into [`ScanBatch`]'s flat slab.
pub(in crate::sim::world) type ScanAnswer = (u64, BatchedScan);

/// The call an answer is made for; no other scan takes it
/// ([`Simulation::take_batched_scan`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScanCall {
    /// A live object pass turn's `Retaliate_And_Scan` (`WorldScan`): the
    /// targeting slot's, Area Guard's or Hunt's.
    Turn,
    /// A direct call around the object's Location (`direct_greatest_threat`),
    /// which the team step answers for its patrolling leaders.
    Direct,
}

#[derive(Clone, Debug)]
pub(in crate::sim::world) struct BatchedScan {
    /// The scan the answer is for.
    call: ScanCall,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
    key: ScannerKey,
    outcome: ThreatScanOutcome,
    /// The pick's owner, and whether the scanner's house allied it, when the
    /// scan ran.
    pick_house: Option<(InternedId, bool)>,
    /// The pick's world coordinate `[x, y, z]` when the scan ran, so an
    /// unmoved `GuardRange=` pick beyond weapon range is not falsely rejected
    /// by `FireError::Range`.
    pick_coord: Option<[i32; 3]>,
    /// True when the scanner's [`ScannerKey`] depends on no external entity
    /// (transport, tether contact, open-topped passengers, garrison occupants,
    /// active wave link, or Ares prism/temporal turret weapon), so an
    /// unwritten scanner in the same pass skips rebuilding `ScannerKey::of`.
    fast_key_ok: bool,
    /// The worker's answer to the final target and range check, reusable
    /// while the scanner key, target and surrounding conditions still hold.
    checked: Option<bool>,
}

/// What Greatest_Threat reads of its own object that can change between the
/// pass's or step's start and the scan; an answer applies only while all of
/// it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScannerKey {
    owner: InternedId,
    type_ref: InternedId,
    cell: (u16, u16, u8),
    exact_z: Option<i32>,
    sub_cell: (SimFixed, SimFixed),
    body_facing: FacingClass,
    barrel_facing: Option<FacingClass>,
    mission: MissionId,
    retarget_after_stop: RetargetAfterStop,
    berserk: bool,
    /// The selection ladder's facts (`attacker_facts`): veterancy, weapon,
    /// gattling stage, deployment, transport and garrison, drain, Unload.
    facts: AttackerFacts,
    /// Its two weapons' ranges (`weapon_range`), which other objects can
    /// change during the pass: an open-topped transport's passengers cap
    /// them, and a garrison's firing occupant, an upgrade or an AttachEffect
    /// modifier sets them. Residual: a weapon replaced at the same range is
    /// not keyed, so that scan scores with the old one.
    ranges: [i32; 2],
    /// The house controlling the open-topped transport it rides.
    transport_controller: Option<InternedId>,
    /// Its team, and whether that team defends a base.
    team: Option<(u64, bool)>,
    /// Its house's last lost building (`House+0x54E0`).
    lost_building: Option<u64>,
    /// Its house's current enemy (`House+0x5600`), whose objects
    /// `Calculate_Threat_Score @ 0x0070CD10` favours with
    /// `EnemyHouseThreatBonus=`, and its All-To-Hunt latch (`House+0x249`).
    /// A hit during the pass can move the enemy (ReceiveDamage `0x00701E68`
    /// -> `HouseClass::UpdateAngerNodes @ 0x00504790`).
    enemy: (Option<InternedId>, bool),
    /// GetFireError's firer half (`FireSubject::firer_part`), which the
    /// scan's candidate probes read: NavCom, speed, sequence, links and the
    /// rest.
    fire: FirerPart,
    /// Lazy `FireQuery` facts guarded here so `ScannerKey` retains full
    /// invalidation parity even though `FirerPart` skips computing them eagerly.
    wave_live: bool,
    prism_breaks_support: bool,
    temporal_gunner_weapon: bool,
}

impl ScannerKey {
    fn of(
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
        bombs: &crate::sim::bomb::BombList,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        alliances: &HouseAlliances,
        active_wave_links: &ActiveWaveLinks,
        teams: &dyn TeamRoster,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        power_states: &PowerStates,
        entity: &GameEntity,
        obj: &ObjectType,
        rules: &RuleSet,
    ) -> Self {
        let position = &entity.position;
        let house = houses.get(&entity.owner());
        let slot = entities.slot_of(entity.stable_id());
        let entity_mission = slot
            .map(|slot| entities.mission_at(slot))
            .unwrap_or_default();
        Self {
            owner: entity.owner(),
            type_ref: entity.type_ref(),
            cell: (position.rx(), position.ry(), position.z()),
            exact_z: position.exact_z_leptons(),
            sub_cell: (position.sub_x(), position.sub_y()),
            body_facing: slot
                .map(|slot| entities.body_facing_at(slot))
                .unwrap_or_default(),
            barrel_facing: entity.barrel_facing,
            mission: entity_mission.current(),
            retarget_after_stop: entity.seldom.foot_retarget_after_stop,
            berserk: entity.berserk().is_active(),
            facts: attacker_facts(entity, entity_mission, obj),
            ranges: [0, 1].map(|index| weapon_range(entity, obj, index, entities, rules, interner)),
            transport_controller: controlled_transport_house(entities, rules, interner, entity),
            team: teams.team_for_member(entity.stable_id()),
            lost_building: house.and_then(|house| house.lost_building()),
            enemy: house.map_or((None, false), |house| {
                (
                    house.enemy_house(),
                    house.strategy_emergency().all_to_hunt_bias(),
                )
            }),
            fire: FireSubject {
                occupancy,
                entities,
                spawn_managers,
                bombs,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                alliances,
                active_wave_links,
                houses,
                terrain,
                overlays,
                power_states,
                rules,
                fog: None,
                firer: entity,
                obj,
                target: None,
                weapon_index: 0,
            }
            .firer_part(),
            wave_live: !active_wave_links.is_empty()
                && active_wave_links.wave_of(entity.stable_id()).is_some(),
            prism_breaks_support: rules.ares()
                && entity.building.pending_building_fire.remaining_ticks() > 0
                && crate::sim::world::ares_prism_breaks_support(
                    entities,
                    interner,
                    entity.stable_id(),
                    rules,
                ),
            temporal_gunner_weapon: rules.ares()
                && entity.navigation.nav_com().is_some()
                && obj.turret_count > 0
                && !obj.is_gattling
                && {
                    let slot = crate::sim::combat::combat_weapon::what_weapon_should_i_use(
                        rules,
                        obj,
                        &attacker_facts(entity, entity_mission, obj),
                        None,
                        |slot| {
                            crate::sim::combat::combat_weapon::get_weapon(
                                entity, obj, slot, entities, rules, interner,
                            )
                        },
                    );
                    crate::sim::combat::combat_weapon::get_weapon(
                        entity, obj, slot, entities, rules, interner,
                    )
                    .and_then(|weapon| rules.weapon_warhead(weapon))
                    .is_some_and(|warhead| warhead.temporal)
                },
        }
    }
}

/// What the answers to a live object pass's or team step's scans share
/// ([`Simulation::batched_scans`]). It borrows nothing of the world, so the
/// pass can ready its path searches before it answers.
pub(in crate::sim::world) struct PassScans<'a> {
    rules: &'a RuleSet,
    overlay_registry: Option<&'a OverlayTypeRegistry>,
    dummy: SharedCellDummy,
    now: u32,
}

/// One read-only scan view for the turn list. A scan has no path
/// schedule, mutable entity store or event callbacks to synchronize.
pub(in crate::sim::world) struct TurnScanInputs<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    logic: &'a LogicVector,
    display: &'a DisplayLayers,
    occupancy: &'a OccupancyGrid,
    raw_occupation: &'a RawCellOccupationGrid,
    entities: &'a EntityStore,
    spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    miners: &'a crate::sim::miner::MinerStore,
    bombs: &'a crate::sim::bomb::BombList,
    voxel_anims: &'a VoxelAnimStore,
    interner: &'a StringInterner,
    type_tech_levels: &'a TypeTechLevels,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    rng: &'a SimRng,
    fog: &'a FogState,
    alliances: &'a HouseAlliances,
    active_wave_links: &'a ActiveWaveLinks,
    teams: &'a dyn TeamRoster,
    houses: &'a Houses,
    zone_grid: Option<&'a ZoneGrid>,
    path_grid: Option<&'a PathGrid>,
    terrain: Option<&'a ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    power_states: &'a PowerStates,
    planning: &'a PlanningState,
}

#[allow(clippy::too_many_arguments)]
fn turn_scan_inputs<'a>(
    objects: &'a crate::sim::world::ObjectSubstrate,
    map: &'a crate::sim::world::WorldMap,
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    bombs: &'a crate::sim::bomb::BombList,
    interner: &'a StringInterner,
    type_tech_levels: &'a TypeTechLevels,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    rng: &'a SimRng,
    fog: &'a FogState,
    alliances: &'a HouseAlliances,
    active_wave_links: &'a ActiveWaveLinks,
    teams: &'a dyn TeamRoster,
    houses: &'a Houses,
    power_states: &'a PowerStates,
    planning: &'a PlanningState,
) -> TurnScanInputs<'a> {
    TurnScanInputs {
        playfield_bounds,
        playfield_size_height,
        logic: &objects.logic,
        display: &objects.display,
        occupancy: &objects.occupancy,
        raw_occupation: &objects.raw_cell_occupation,
        entities: &objects.entities,
        spawn_managers: &objects.spawn_managers,
        miners: &objects.miners,
        bombs,
        voxel_anims: &objects.voxel_anims,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        zone_grid: map.zone_grid.as_ref(),
        path_grid: map.path_grid.as_deref(),
        terrain: map.resolved_terrain.as_ref(),
        overlays: map.overlay_grid.as_ref(),
        power_states,
        planning,
    }
}

/// Admission reuses the turn's targeting reads and only borrows its
/// additional owners for the lifetime of the worker view.
#[allow(clippy::too_many_arguments)]
pub(in crate::sim::world) fn admission_view<'a>(
    scans: TurnScanInputs<'a>,
    hidden_occupation: &'a crate::sim::occupancy::HiddenOccupationGrid,
    slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    object_custom_sounds: &'a std::collections::BTreeMap<
        u64,
        crate::rules::sound_ini::SoundReference,
    >,
    receiver_fixture: &'a crate::sim::world::gated::ReceiverFixture,
    radiation: &'a crate::sim::radiation::RadiationState,
    ares_firestorm: &'a crate::sim::ares_firestorm::FirestormHouses,
    ext_modules: &'a crate::sim::ext_modules::ExtModules,
    module_mission_step_active: bool,
    overlay_registry: Option<&'a OverlayTypeRegistry>,
    idle_sleep: &'a crate::sim::world::idle_sleep::IdleSleep,
    scan_batch: Option<&'a ScanBatch>,
    check_gattling_sound: bool,
    rules: &'a RuleSet,
    dummy: &'a SharedCellDummy,
) -> crate::sim::world::parallel_ai::PreMoveView<'a> {
    crate::sim::world::parallel_ai::PreMoveView {
        playfield_bounds: scans.playfield_bounds,
        playfield_size_height: scans.playfield_size_height,
        occupancy: scans.occupancy,
        hidden_occupation,
        entities: scans.entities,
        spawn_managers: scans.spawn_managers,
        slave_managers,
        miners: scans.miners,
        bombs: scans.bombs,
        voxel_anims: scans.voxel_anims,
        interner: scans.interner,
        type_tech_levels: scans.type_tech_levels,
        terrain_objects: scans.terrain_objects,
        session: scans.session,
        fog: scans.fog,
        alliances: scans.alliances,
        object_custom_sounds,
        active_wave_links: scans.active_wave_links,
        teams: scans.teams,
        houses: scans.houses,
        zone_grid: scans.zone_grid,
        resolved_terrain: scans.terrain,
        overlay_grid: scans.overlays,
        power_states: scans.power_states,
        planning: scans.planning,
        receiver_fixture,
        radiation,
        ares_firestorm,
        ext_modules,
        module_mission_step_active,
        overlay_registry,
        idle_sleep,
        scan_batch,
        check_gattling_sound,
        rules,
        dummy,
    }
}

impl Simulation {
    pub(in crate::sim::world) fn turn_scan_inputs(&self) -> TurnScanInputs<'_> {
        turn_scan_inputs(
            &self.substrate,
            &self.map,
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.bombs,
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
            &self.power_states,
            &self.planning,
        )
    }
}

impl PassScans<'_> {
    /// The id of the `index`th object to take a turn in `world`, as the pass
    /// finds it, and the answer to the scan that turn is due to run; `None`
    /// when it runs none or the answer cannot be kept. The pass asks for
    /// every index below [`Simulation::batched_scan_objects`], side by side
    /// on any threads.
    pub(in crate::sim::world) fn answer(
        &self,
        reads: &TurnScanInputs<'_>,
        index: usize,
    ) -> Option<ScanAnswer> {
        let &TurnScanInputs {
            playfield_bounds,
            playfield_size_height,
            logic,
            display,
            occupancy,
            raw_occupation,
            entities,
            spawn_managers,
            miners,
            bombs,
            voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            planning,
        } = reads;
        // Only the Logic list's objects take a turn.
        let id = *logic.as_slice().get(index)?;
        let slot = entities.resolve_slot(logic.entity_slots().get(index).copied().flatten(), id)?;
        if entities
            .sleeps_until_at(slot)
            .is_some_and(|(wake_at, _)| self.now < wake_at)
        {
            return None;
        }
        let passive_scan = entities.passive_scan_at(slot);
        let category = entities.category_at(slot);
        if !matches!(category, EntityCategory::Unit | EntityCategory::Infantry)
            && !passive_scan.timer().due(self.now)
        {
            return None;
        }
        if entities.is_steady_at(slot) {
            let summary = entities.steady_summary_at(slot);
            if summary.is_valid() {
                let handler_due =
                    summary.handler_scans() && summary.dispatch_timer().due(self.now);
                let slot_due = passive_scan.timer().due(self.now)
                    && (summary.is_attack_move()
                        || (!summary.has_target() && summary.passive_acquire_mission()));
                if !handler_due && !slot_due {
                    #[cfg(debug_assertions)]
                    if let Some(entity) = entities.get_slot(slot) {
                        debug_assert!(
                            !scan_may_be_due(
                                entity,
                                entities.core_at(slot),
                                entities.mission_at(slot),
                                passive_scan,
                                self.now,
                            ),
                            "SteadySummary missed due scan for {id}"
                        );
                    }
                    return None;
                }
            }
        }
        let entity = entities.get_slot(slot)?;
        let core = entities.core_at(slot);
        let status = core.status();
        let mission = entities.mission_at(slot);
        let quiet = entities.is_quiet_at(slot);
        if !scan_may_be_due(entity, core, mission, passive_scan, self.now) {
            return None;
        }
        self.scan(
            playfield_bounds,
            playfield_size_height,
            display,
            occupancy,
            raw_occupation,
            entities,
            spawn_managers,
            bombs,
            voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            id,
            entity,
            ScanCall::Turn,
            || {
                scan_ahead(
                    occupancy,
                    entities,
                    spawn_managers,
                    miners,
                    bombs,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    fog,
                    alliances,
                    active_wave_links,
                    teams,
                    houses,
                    terrain,
                    overlays,
                    power_states,
                    planning,
                    id,
                    entity,
                    status,
                    mission,
                    passive_scan,
                    quiet,
                    self.rules,
                    self.overlay_registry,
                )
            },
        )
    }

    /// The answer to `id`'s scan by `call` with the mask and coordinate
    /// (`None`: its own) that `foresee` names, made on its own copy of the
    /// Dummy; `None` when it names none or the answer cannot be kept.
    fn scan(
        &self,
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        display: &DisplayLayers,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        entities: &EntityStore,
        spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
        bombs: &crate::sim::bomb::BombList,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        rng: &SimRng,
        fog: &FogState,
        alliances: &HouseAlliances,
        active_wave_links: &ActiveWaveLinks,
        teams: &dyn TeamRoster,
        houses: &Houses,
        zone_grid: Option<&ZoneGrid>,
        path_grid: Option<&PathGrid>,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        power_states: &PowerStates,
        id: u64,
        entity: &GameEntity,
        call: ScanCall,
        foresee: impl FnOnce() -> Option<(ScanMission, Option<[i32; 3]>)>,
    ) -> Option<ScanAnswer> {
        let Self {
            rules,
            overlay_registry,
            ..
        } = *self;
        let (answer, stamped) = self.dummy.detached_stamps(|| {
            let obj = entity_object_type(interner, entity, rules)?;
            if obj.distributed_fire {
                return None;
            }
            let (mask, scan_coord) = foresee()?;
            let outcome = threat_scan(
                playfield_bounds,
                playfield_size_height,
                display,
                occupancy,
                raw_occupation,
                entities,
                spawn_managers,
                bombs,
                voxel_anims,
                interner,
                type_tech_levels,
                terrain_objects,
                session,
                rng,
                fog,
                alliances,
                active_wave_links,
                teams,
                houses,
                zone_grid,
                path_grid,
                terrain,
                overlays,
                // Batched masks never include PhobosAttack or PhobosMove;
                // those masks take the live path so they can read the bridge
                // records and their own candidate rules.
                None,
                power_states,
                rules,
                overlay_registry,
                id,
                mask,
                scan_coord,
            );
            let (pick_house, pick_coord) = outcome
                .object()
                .and_then(|pick| entities.get(pick))
                .map(|pick| {
                    let c = crate::sim::movement::ground_pose::position_world_coord(&pick.position);
                    (
                        Some((
                            pick.owner(),
                            scanner_allies(interner, alliances, entity, pick.owner()),
                        )),
                        Some([c.x, c.y, c.z]),
                    )
                })
                .unwrap_or((None, None));
            let fast_key_ok = TargetGate::independent(spawn_managers, entity)
                && active_wave_links.is_empty()
                && (!rules.ares()
                    || (entity.building.pending_building_fire.remaining_ticks() == 0
                        && !(obj.turret_count > 0 && !obj.is_gattling)));
            let key = ScannerKey::of(
                occupancy,
                entities,
                spawn_managers,
                bombs,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                alliances,
                active_wave_links,
                teams,
                houses,
                terrain,
                overlays,
                power_states,
                entity,
                obj,
                rules,
            );
            let checked = if fast_key_ok && let Some(pick) = outcome.object() {
                let gate = TargetGate {
                    occupancy,
                    entities,
                    spawn_managers,
                    bombs,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    fog,
                    alliances,
                    active_wave_links,
                    houses,
                    terrain,
                    overlays,
                    power_states,
                    rules,
                };
                let check_range = mask == ScanMission::Guard
                    && !obj.guard_range.is_some_and(|range| range.to_bits() > 0);
                let (answer, _, touched) = self.dummy.detached_touches(|| {
                    gate.accepts(entity, pick, check_range, Some((obj, &key.fire)))
                });
                answer.filter(|_| !touched)
            } else {
                None
            };
            Some(BatchedScan {
                call,
                mask,
                scan_coord,
                key,
                outcome,
                pick_house,
                pick_coord,
                checked,
                fast_key_ok,
            })
        });
        // A wall Cell pick (the ring walk's fallback, `0x006F8C10`) is
        // never kept: an earlier turn may destroy or rebuild the wall.
        answer
            .filter(|answer| {
                !stamped
                    && !answer.outcome.drew_scenario_rng()
                    && !matches!(answer.outcome.target(), Some(TargetKind::Cell(..)))
            })
            .map(|answer| (id, answer))
    }
}

impl Simulation {
    /// From now on, answer the targeting slots', Area Guard and Hunt
    /// handlers' and patrolling teams' leaders' scans side by side (see the
    /// module docs), spread the patrol scans over their period
    /// (`Simulation::patrol_scan_due`) and update each team on its own turns
    /// (`Simulation::run_team_ai_pass`).
    pub fn batch_target_scans(&mut self) {
        batch_target_scans(&mut self.scan_batch)
    }
}

/// From now on, answer the targeting slots', Area Guard and Hunt
/// handlers' and patrolling teams' leaders' scans side by side (see the
/// module docs), spread the patrol scans over their period
/// (`Simulation::patrol_scan_due`) and update each team on its own turns
/// (`Simulation::run_team_ai_pass`).
pub fn batch_target_scans(scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>) {
    scan_batch_slot.get_or_insert_with(ScanBatch::default);
}

impl Simulation {
    /// Whether target scans are batched ([`Self::batch_target_scans`]).
    pub fn target_scans_batched(&self) -> bool {
        self.scan_batch.is_some()
    }
}

/// What this pass's or step's scan answers share ([`PassScans::answer`]);
/// `None` while scans are not batched.
pub(in crate::sim::world) fn batched_scans<'a>(
    scan_batch: Option<&crate::sim::world::techno_ai::ScanBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &'a RuleSet,
    overlay_registry: Option<&'a OverlayTypeRegistry>,
) -> Option<PassScans<'a>> {
    let (Some(terrain), Some(_)) = (resolved_terrain, scan_batch) else {
        return None;
    };
    Some(PassScans {
        rules,
        overlay_registry,
        dummy: terrain.shared_cell_dummy(),
        now: binary_frame,
    })
}

/// How many objects take a turn this pass: [`PassScans::answer`] takes
/// an index below it.
pub(in crate::sim::world) fn batched_scan_objects(logic: &LogicVector) -> usize {
    logic.as_slice().len()
}

/// Keep the pass's or step's answered scans inside `ScanBatch`'s existing
/// slab without dropping and reallocating its buffers each tick.
pub(in crate::sim::world) fn install_scan_answers(
    scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>,
    fill: impl FnOnce(&mut Vec<ScanAnswer>),
    entity_pass: u16,
    houses_writes: u64,
    binary_frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
) {
    if let Some(batch) = scan_batch_slot.as_mut() {
        batch.payloads.clear();
        fill(&mut batch.payloads);
        batch.index.clear();
        batch.index.reserve(batch.payloads.len());
        for (slot, (id, _)) in batch.payloads.iter().enumerate() {
            debug_assert!(slot < TAKEN_PAYLOAD as usize);
            batch.index.push((*id, slot as u32));
        }
        batch.index.sort_unstable_by_key(|&(id, _)| id);
        batch.entity_pass = entity_pass;
        batch.houses_writes = houses_writes;
        batch.binary_frame = binary_frame;
        batch.surface = ScanSurface::read(terrain, overlays);
        batch.debited_targets.clear();
    }
}

/// The team scheduler only supplies leader IDs. The targeting system
/// owns both the read dependencies and the temporary answers.
pub struct PatrolReads<'a> {
    scans: PassScans<'a>,
    world: TurnScanInputs<'a>,
}

/// One reusable patrol-leader scan slot, owned by the targeting system so
/// team workers write answers in place without allocating per leader.
#[derive(Debug, Default)]
pub struct PatrolScanSlot {
    leader: u64,
    answer: Option<ScanAnswer>,
}

/// Reusable direct patrol scans in team order. Only the targeting system can
/// create or consume an individual answer; cloned worlds start empty.
#[derive(Debug, Default)]
pub struct PatrolScans {
    slots: Vec<PatrolScanSlot>,
    active: usize,
}

impl Clone for PatrolScans {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PatrolScans {
    pub fn clear(&mut self) {
        for slot in &mut self.slots[..self.active] {
            slot.answer = None;
        }
        self.active = 0;
    }

    pub fn prepare(&mut self, leaders: &[u64]) {
        self.clear();
        if self.slots.len() < leaders.len() {
            self.slots.resize_with(leaders.len(), PatrolScanSlot::default);
        }
        for (slot, &leader) in self.slots.iter_mut().zip(leaders.iter()) {
            slot.leader = leader;
            slot.answer = None;
        }
        self.active = leaders.len();
    }

    pub fn active_slots_mut(&mut self) -> &mut [PatrolScanSlot] {
        &mut self.slots[..self.active]
    }

    fn drain_into(&mut self, out: &mut Vec<ScanAnswer>) {
        let count = self.slots[..self.active]
            .iter()
            .filter(|slot| slot.answer.is_some())
            .count();
        out.reserve(count);
        for slot in &mut self.slots[..self.active] {
            if let Some(answer) = slot.answer.take() {
                out.push(answer);
            }
        }
        self.active = 0;
    }

    #[cfg(all(test, tests_sim_world_techno))]
    pub(super) fn push_answer_for_test(&mut self, answer: Option<ScanAnswer>) {
        if let Some(answer) = answer {
            let leader = answer.0;
            if self.active == self.slots.len() {
                self.slots.push(PatrolScanSlot::default());
            }
            let slot = &mut self.slots[self.active];
            slot.leader = leader;
            slot.answer = Some(answer);
            self.active += 1;
        }
    }
}

impl PatrolReads<'_> {
    #[inline]
    pub fn guard_slot(&self, slot: &mut PatrolScanSlot) {
        slot.answer = self.direct(slot.leader, ScanMission::Guard);
    }

    fn direct(&self, id: u64, mask: ScanMission) -> Option<ScanAnswer> {
        let w = &self.world;
        let (entity, status) = w.entities.get_with_status(id)?;
        self.scans.scan(
            w.playfield_bounds,
            w.playfield_size_height,
            w.display,
            w.occupancy,
            w.raw_occupation,
            w.entities,
            w.spawn_managers,
            w.bombs,
            w.voxel_anims,
            w.interner,
            w.type_tech_levels,
            w.terrain_objects,
            w.session,
            w.rng,
            w.fog,
            w.alliances,
            w.active_wave_links,
            w.teams,
            w.houses,
            w.zone_grid,
            w.path_grid,
            w.terrain,
            w.overlays,
            w.power_states,
            id,
            entity,
            ScanCall::Direct,
            || Some((mask, Some(direct_scan_coord(w.terrain, entity, status.on_bridge())))),
        )
    }
}

impl Simulation {
    /// Share a frozen targeting index with the team planning workers.
    /// No worker changes the scanner, an order, a timer or the live RNG.
    /// The caller fills the reused `PatrolScans` slots in team order before
    /// the first team update.
    pub fn plan_team_patrols<T>(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        prepare: impl FnOnce(&Self, Option<&PatrolReads<'_>>, &mut PatrolScans) -> T,
    ) -> T {
        let Some(scan_batch) = self.scan_batch.as_mut() else {
            let mut empty = PatrolScans::default();
            return prepare(self, None, &mut empty);
        };
        let mut patrol_scans = std::mem::take(&mut scan_batch.patrol_scans);
        patrol_scans.clear();
        self.substrate.entities.begin_pass();
        let Some(scans) = batched_scans(
            self.scan_batch.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            rules,
            registry,
        ) else {
            let out = prepare(self, None, &mut patrol_scans);
            if let Some(scan_batch) = self.scan_batch.as_mut() {
                scan_batch.patrol_scans = patrol_scans;
            }
            return out;
        };
        self.substrate.occupancy.prepare_target_grid(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
        );
        let prepared = prepare(
            self,
            Some(&PatrolReads {
                scans,
                world: self.turn_scan_inputs(),
            }),
            &mut patrol_scans,
        );
        self.substrate.occupancy.finish_target_grid();
        install_scan_answers(
            &mut self.scan_batch,
            |payloads| patrol_scans.drain_into(payloads),
            self.substrate.entities.current_pass(),
            self.houses.writes(),
            self.session.binary_frame(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
        );
        patrol_scans.clear();
        if let Some(scan_batch) = self.scan_batch.as_mut() {
            scan_batch.patrol_scans = patrol_scans;
        }
        prepared
    }

    /// Answer a known list of leaders independently of team scheduling.
    pub fn answer_team_patrol_scans(
        &mut self,
        leaders: &[u64],
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        self.plan_team_patrols(rules, registry, |_, reads, patrol_scans| {
            if let Some(reads) = reads {
                patrol_scans.prepare(leaders);
                crate::sim::parallel::for_each_mut(patrol_scans.active_slots_mut(), |slot| {
                    reads.guard_slot(slot);
                });
            }
        });
    }
}

/// The pass or step is over: drop the answers no scan took.
pub(crate) fn finish_batched_scans(
    scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>,
) {
    if let Some(batch) = scan_batch_slot.as_mut() {
        batch.index.clear();
        batch.payloads.clear();
        batch.entity_pass = 0;
        batch.released.clear();
        batch.blink_started = false;
        batch.debited_targets.clear();
    }
}

/// A shot started a disguise blink (`UnitClass::Fire_At @ 0x0074143E`):
/// no answer that refused a disguised candidate only for want of a blink
/// is taken this pass or step, so its scan runs live and rolls as native
/// does.
pub(crate) fn note_disguise_blink_started(
    scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>,
) {
    if let Some(batch) = scan_batch_slot.as_mut()
        && !batch.index.is_empty()
    {
        batch.blink_started = true;
    }
}

/// A release reached `pick` (see the module docs): no answer that picked
/// it is taken this pass or step.
pub(in crate::sim::world) fn release_batched_scan_pick(
    scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>,
    pick: u64,
) {
    if let Some(batch) = scan_batch_slot.as_mut()
        && !batch.index.is_empty()
    {
        batch.released.insert(pick);
    }
}

/// The first Greatest_Threat `id`'s turn reaches this frame as the world
/// stands, as its mask and coordinate (`None`: its own): the Area Guard
/// or Hunt handler's (`mission_handlers::foot_area_guard_scan_ahead`,
/// `foot_hunt_scans_ahead`), which runs before the targeting slot, else
/// the targeting slot's (mask 1). A frozen object's turn returns at its
/// Temporal test and a Unit's or Infantry's in a tube before its Foot
/// body (`techno_ai`'s visit), so neither scans.
/// The slot scans when it runs (`target_scan::targeting_slot`) and
/// Arrival_Target_Handler scans
/// ([`crate::sim::mission::mega_mission::foot_arrival_step`]) with
/// no target left, or Passive_Target_Acquire's gate passes with none
/// held. A held target the drop step would drop is not foreseen: its
/// object scans live. A `quiet` unit is neither frozen nor in a tube
/// (`world::quiet_units`).
fn scan_ahead(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    miners: &crate::sim::miner::MinerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    id: u64,
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    mission: crate::sim::mission::MissionCom,
    passive_scan: crate::sim::world::PassiveScan,
    quiet: bool,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<(ScanMission, Option<[i32; 3]>)> {
    if !quiet
        && (entity.ai_frozen(status)
            || (matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            ) && entity.active_tube().is_some()))
    {
        return None;
    }
    if let Some(post) = super::mission_handlers::foot_area_guard_scan_ahead(
        entities,
        miners,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        id,
        rules,
    ) {
        return Some((ScanMission::AreaGuard, Some(post)));
    }
    if super::mission_handlers::foot_hunt_scans_ahead(
        entities, interner, session, houses, id, rules,
    ) {
        return Some((ScanMission::Hunt, None));
    }
    let unheld = entities.attack_target_of(id).is_none();
    let scans = match super::target_scan::targeting_slot(
        entity,
        mission,
        passive_scan,
        session.binary_frame(),
    ) {
        TargetingSlot::Skip => false,
        TargetingSlot::ArrivalHandler => matches!(
            foot_arrival_step(occupancy, entities, spawn_managers, bombs, voxel_anims, interner, terrain_objects, session, fog, alliances, active_wave_links, houses, terrain, overlays, power_states, id, rules, overlay_registry),
            Some(ArrivalStep::Scan { drop_tarcom, .. }) if drop_tarcom || unheld
        ),
        TargetingSlot::PassiveAcquire => {
            unheld
                && passive_acquire_gate(
                    occupancy,
                    entities,
                    spawn_managers,
                    bombs,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    fog,
                    alliances,
                    active_wave_links,
                    teams,
                    houses,
                    terrain,
                    overlays,
                    power_states,
                    planning,
                    id,
                    rules,
                    GameEntity::passive_acquire_mission(mission),
                )
        }
    };
    scans.then_some((ScanMission::Guard, None))
}

/// Whether `scanner`'s house allies `owner`, as the scan asks it
/// (`HouseClass::Is_Ally_ByObject @ 0x004F9A90`).
fn scanner_allies(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    scanner: &GameEntity,
    owner: InternedId,
) -> bool {
    is_ally_by_object(Some(alliances), interner, scanner.owner(), owner)
}

/// The answer to `id`'s Greatest_Threat by `call` with `mask` around
/// `scan_coord` (`None`: its own coordinate) through the `+0x3C4`
/// override, when this pass or step made one for that scan, the object
/// still stands as it did, and its pick, if any, is unreleased, has the
/// owner and the standing with the scanner's house it had, and
/// GetFireError (vt+0x3C0 for SelectWeapon's weapon) refuses it neither
/// ILLEGAL nor CANT. A mask-1 scan (the slot's and a patrolling leader's)
/// also checks RANGE (asking CanFireAt directly when pre-T61 Rearm, Ammo,
/// Cloaked or Busy returns before T61 InRange) when the scanner has no
/// `GuardRange=` or the picked object moved, since without `GuardRange=` a
/// mask-1 scan picks only in weapon range; a `GuardRange=` type's pick may
/// lawfully lie beyond weapon range, so it stays valid while the picked
/// object's coordinate is unchanged (the slot's next drop step
/// `0x007098B9..0x00709912` handles approaching it). A scan takes it once.
pub(super) fn take_batched_scan(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    scan_batch_slot: &mut Option<crate::sim::world::ScanBatch>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    call: ScanCall,
    rules: &RuleSet,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> Option<ThreatScanOutcome> {
    let batch = scan_batch_slot.as_mut()?;
    let index = batch
        .index
        .binary_search_by_key(&id, |&(scanner, _)| scanner)
        .ok()?;
    let payload_idx = batch.index[index].1;
    if payload_idx == TAKEN_PAYLOAD {
        return None;
    }
    let answer = &mut batch.payloads[payload_idx as usize].1;
    // Another scan of the object leaves the answer for its own.
    if (answer.call, answer.mask, answer.scan_coord) != (call, mask, scan_coord) {
        return None;
    }
    // The answer is checked where it lies and only a kept answer's outcome
    // moves out; the scan takes it either way.
    let holds = 'holds: {
        let released = answer
            .outcome
            .object()
            .is_some_and(|pick| batch.released.contains(&pick))
            || (batch.blink_started && answer.outcome.met_idle_disguise());
        if released {
            break 'holds false;
        }
        let Some(scanner_slot) = entities.slot_of(id) else {
            break 'holds false;
        };
        let Some(scanner) = entities.get_slot(scanner_slot) else {
            break 'holds false;
        };
        let fast_unchanged = batch.entity_pass != 0
            && batch.binary_frame == session.binary_frame()
            && entities.current_pass() == batch.entity_pass
            && !entities.written_this_pass_at(scanner_slot)
            && answer.fast_key_ok
            && active_wave_links.is_empty()
            && teams.team_for_member(id) == answer.key.team
            && (houses.writes() == batch.houses_writes || {
                let house = houses.get(&scanner.owner());
                house.and_then(|h| h.lost_building()) == answer.key.lost_building
                    && house.map_or((None, false), |h| {
                        (h.enemy_house(), h.strategy_emergency().all_to_hunt_bias())
                    }) == answer.key.enemy
            });
        let obj = if fast_unchanged {
            #[cfg(debug_assertions)]
            if let Some(obj) = entity_object_type(interner, scanner, rules) {
                debug_assert_eq!(
                    ScannerKey::of(
                        occupancy,
                        entities,
                        spawn_managers,
                        bombs,
                        voxel_anims,
                        interner,
                        terrain_objects,
                        session,
                        alliances,
                        active_wave_links,
                        teams,
                        houses,
                        terrain,
                        overlays,
                        power_states,
                        scanner,
                        obj,
                        rules,
                    ),
                    answer.key,
                    "fast_unchanged ScannerKey check disagreed for scanner {id}"
                );
            }
            None
        } else {
            let Some(obj) = entity_object_type(interner, scanner, rules) else {
                break 'holds false;
            };
            if ScannerKey::of(
                occupancy,
                entities,
                spawn_managers,
                bombs,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                alliances,
                active_wave_links,
                teams,
                houses,
                terrain,
                overlays,
                power_states,
                scanner,
                obj,
                rules,
            ) != answer.key
            {
                break 'holds false;
            }
            Some(obj)
        };
        if let Some(pick) = answer.outcome.object() {
            let Some(obj) = obj.or_else(|| entity_object_type(interner, scanner, rules)) else {
                break 'holds false;
            };
            let pick_state = entities.get(pick).map(|pick| {
                let c = crate::sim::movement::ground_pose::position_world_coord(&pick.position);
                (
                    (
                        pick.owner(),
                        scanner_allies(interner, alliances, scanner, pick.owner()),
                    ),
                    [c.x, c.y, c.z],
                )
            });
            let Some((pick_house, pick_coord)) = pick_state else {
                break 'holds false;
            };
            if Some(pick_house) != answer.pick_house {
                break 'holds false;
            }
            // A `GuardRange=` type's mask-1 scan admits targets by guard range
            // (which often exceeds weapon range). When neither the scanner
            // (`ScannerKey` matches) nor the pick moved, the distance is
            // identical to when the batched scan ran, so skip `FireError::Range`
            // rejection while still verifying `Illegal`/`Cant`.
            let has_guard_range = obj.guard_range.is_some_and(|range| range.to_bits() > 0);
            let pick_moved = Some(pick_coord) != answer.pick_coord;
            let check_range = mask == ScanMission::Guard && (!has_guard_range || pick_moved);
            let live = || {
                let gate = TargetGate {
                    occupancy,
                    entities,
                    spawn_managers,
                    bombs,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    fog,
                    alliances,
                    active_wave_links,
                    houses,
                    terrain,
                    overlays,
                    power_states,
                    rules,
                };
                gate.accepts(scanner, pick, check_range, None)
                    .unwrap_or(false)
            };
            let checked = answer.checked.filter(|_| {
                // A turn has often counted its own AI visit by this point.
                // A changed scanner got a complete ScannerKey check above,
                // including its firing facts, ranges and weapon selection.
                batch.entity_pass != 0
                    && batch.binary_frame == session.binary_frame()
                    && entities.current_pass() == batch.entity_pass
                    && houses.writes() == batch.houses_writes
                    && batch.surface == ScanSurface::read(terrain, overlays)
                    && !pick_moved
                    && entities.unchanged_in_pass(pick)
                    && (fast_unchanged
                        || (active_wave_links.is_empty()
                            && TargetGate::independent(spawn_managers, scanner)))
            });
            if let Some(valid) = checked {
                debug_assert_eq!(valid, live(), "scan validity changed for {id} and {pick}");
            }
            if !checked.unwrap_or_else(live) {
                break 'holds false;
            }
        }
        true
    };
    let outcome = holds.then(|| std::mem::take(&mut answer.outcome));
    batch.index[index].1 = TAKEN_PAYLOAD;
    #[cfg(any(test, feature = "test-support"))]
    {
        if outcome.is_some() {
            scan_batch_slot.as_mut().unwrap().used += 1;
        }
    }
    outcome
}

/// A worker has just scanned this actor, or the published answers are
/// being checked again after a path timer change. A missing fresh answer
/// must never fall back to an older batch.
#[derive(Clone, Copy)]
pub(in crate::sim::world) enum AdmissionScan<'a> {
    Fresh(Option<&'a ScanAnswer>),
    Installed(Option<&'a ScanBatch>),
}

/// Pre-evaluated metadata from an empty batched turn scan (`target().is_none()`),
/// allowing Phase 1 commit to apply the scan's writes directly without re-running
/// the passive acquisition gate or taking from `ScanBatch` on the main thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EmptyBatchedScan {
    pub(super) foot_wrapper_entered: bool,
    pub(super) met_idle_disguise: bool,
    pub(super) fast_key_ok: bool,
}

/// Whether this pass answered `id`'s turn scan by `mask` around `scan_coord`
/// (`None`: its own coordinate) and the answer picked nothing, returning its
/// metadata for fast commit.
pub(super) fn turn_scan_finds_nothing_details(
    scan: AdmissionScan<'_>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> Option<EmptyBatchedScan> {
    let answer = match scan {
        AdmissionScan::Fresh(answer) => answer
            .filter(|(scanner, _)| *scanner == id)
            .map(|(_, answer)| answer),
        AdmissionScan::Installed(batch) => batch.and_then(|batch| batch.answer_for(id)),
    }?;
    if (answer.call, answer.mask, answer.scan_coord) == (ScanCall::Turn, mask, scan_coord)
        && answer.outcome.target().is_none()
        && !answer.outcome.drew_scenario_rng()
    {
        Some(EmptyBatchedScan {
            foot_wrapper_entered: answer.outcome.foot_wrapper_entered(),
            met_idle_disguise: answer.outcome.met_idle_disguise(),
            fast_key_ok: answer.fast_key_ok,
        })
    } else {
        None
    }
}

/// Answers scans took.
#[cfg(any(test, feature = "test-support"))]
pub fn batched_scans_used(scan_batch: Option<&crate::sim::world::techno_ai::ScanBatch>) -> usize {
    scan_batch.map_or(0, |batch| batch.used)
}

impl ScanBatch {
    #[cfg(test)]
    pub(super) fn has_answers(&self) -> bool {
        !self.index.is_empty()
    }

    /// True when any shot started a disguise blink during the current pass.
    #[inline]
    pub(in crate::sim::world) const fn blink_started(&self) -> bool {
        self.blink_started
    }

    /// Record an entity whose estimated health was debited on a recovery frame.
    #[inline]
    pub(in crate::sim::world) fn note_debited_target(&mut self, id: u64) {
        self.debited_targets.push(id);
    }

    /// Whether any scan debits are queued for recovery-frame sync.
    #[inline]
    pub(in crate::sim::world) fn has_debited_targets(&self) -> bool {
        !self.debited_targets.is_empty()
    }

    /// Drain queued scan-debited entity IDs.
    #[inline]
    pub(in crate::sim::world) fn drain_debited_targets(&mut self) -> std::vec::Drain<'_, u64> {
        self.debited_targets.drain(..)
    }

    /// Record a batched empty passive scan committed via the Phase 1 fast path.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub(in crate::sim::world) fn note_fast_used(&mut self) {
        self.used += 1;
    }

    pub(super) fn answer_for(&self, id: u64) -> Option<&BatchedScan> {
        let pos = self.index.binary_search_by_key(&id, |&(s, _)| s).ok()?;
        let slot = self.index[pos].1;
        (slot != TAKEN_PAYLOAD).then(|| &self.payloads[slot as usize].1)
    }
}

/// Whether `entity`'s turn can reach Greatest_Threat at `now` at all, from its
/// own record: its Area Guard or Hunt handler runs with no target held
/// ([`GameEntity::mission_handler_due`]), or its targeting slot runs
/// ([`targeting_slot`](super::target_scan::targeting_slot)) and, for
/// Passive_Target_Acquire, it holds no target. Every scan
/// [`Simulation::scan_ahead`] foresees needs one of these, so the pass skips
/// an object that fails them before its type lookup and the handlers' own
/// lookups (VERA-only; the same answers).
fn scan_may_be_due(
    entity: &GameEntity,
    core: crate::sim::entity_store::HotCore,
    mission: crate::sim::mission::MissionCom,
    passive_scan: crate::sim::world::PassiveScan,
    now: u32,
) -> bool {
    use crate::sim::mission::MissionType;
    let unheld = core.attack_target().target().is_none();
    let handler_scans = unheld
        && matches!(
            mission.current().known(),
            Some(MissionType::AreaGuard | MissionType::Hunt)
        )
        && matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        )
        && core.status().is_active()
        && core.is_alive()
        && mission.dispatch_timer().due(now);
    handler_scans
        || match super::target_scan::targeting_slot(entity, mission, passive_scan, now) {
            TargetingSlot::Skip => false,
            TargetingSlot::ArrivalHandler => true,
            TargetingSlot::PassiveAcquire => unheld,
        }
}

#[cfg(all(test, tests_sim_world_techno))]
#[path = "scan_batch_tests.rs"]
mod tests;
