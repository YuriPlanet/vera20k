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
//! mask and coordinate ([`scan_ahead`]: the Area Guard or Hunt
//! handler's scan, which runs first in a turn, else the targeting slot's),
//! and runs their Greatest_Threat (`0x006F8DF0`, through the `+0x3C4` override)
//! side by side, on the worker threads and the simulation's own, against that
//! frame-start world. At the object's turn a scan with
//! that mask and coordinate takes the answer in place of its own
//! Greatest_Threat when the object still stands as it did ([`ScannerKey`])
//! and the pick still stands as the scan saw it
//! ([`take_batched_scan`]); otherwise it scans as usual. An
//! answer is for one call ([`ScanCall`]): any other Greatest_Threat of the
//! object, such as the deploy shim's in-place rescan (`0x0051F330`) with the
//! slot's mask and coordinate, scans live.
//!
//! Phase 1's plan (`world::parallel_ai`) reads whether a steady object's
//! passive block answer picked nothing ([`turn_scan_finds_nothing_details`]). Its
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

use super::target_scan::{TargetingSlot, passive_scan_allowed};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon::{
    AttackerFacts, attacker_facts_with_gattling_stage, is_ally_by_object, weapon_range,
};
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::greatest_threat::{RetargetAfterStop, ScanWorld, ThreatScanOutcome};
use crate::sim::combat::{ScanMission, TargetKind};
use crate::sim::entity_store::{EntitySlot, EntityStore, HotStatus};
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
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::Simulation;
use crate::sim::world::parallel_ai::ActorView;
use crate::sim::world::techno_ai::target_scan::{direct_scan_coord, select_weapon, threat_scan};
use crate::sim::world::world_spawn::entity_object_type;
use crate::util::fixed_math::SimFixed;

/// This live object pass's or team step's answered scans. Every field is
/// serde-skipped: saves encode `Option<ScanBatch>` as the setting alone, the
/// same bytes the retired empty struct wrote.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ScanBatch {
    /// Each answered scanner has one turn to take it. Never iterate
    /// the lookup table for play order.
    #[serde(skip)]
    index: crate::util::lookup_hash::LookupMap<u64, usize>,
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

/// An object's id and the answer to its scan returned from a worker before
/// installation into [`ScanBatch`]'s flat slab.
pub(in crate::sim::world) type ScanAnswer = (u64, BatchedScan);

/// The call an answer is made for; no other scan takes it
/// ([`take_batched_scan`]).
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
    /// The worker's answer to the final target and range check, reusable
    /// while the scanner key, target and surrounding conditions still hold.
    checked: Option<bool>,
}

/// Identity, orders and threat preferences of the scanner at selection.
/// Fire eligibility belongs to the chosen pair. A changed scanner or
/// target needs a live fire check before the pick can be accepted.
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
    ranges: [i32; 2],
    status: HotStatus,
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
}

impl ScannerKey {
    fn of(
        gate: &TargetGate<'_>,
        teams: &dyn TeamRoster,
        entity: &GameEntity,
        obj: &ObjectType,
        slot: EntitySlot,
    ) -> Self {
        let TargetGate {
            entities,
            houses,
            interner,
            rules,
            ..
        } = *gate;
        let position = &entity.position;
        let house = houses.get(&entity.owner());
        let entity_mission = entities.mission_at(slot);
        let facts = attacker_facts_with_gattling_stage(
            entities,
            entity,
            entity_mission,
            obj,
            entities.gattling_at(slot).stage(),
        );
        Self {
            owner: entity.owner(),
            type_ref: entity.type_ref(),
            cell: (position.rx(), position.ry(), position.z()),
            exact_z: position.exact_z_leptons(),
            sub_cell: (position.sub_x(), position.sub_y()),
            status: entities.status_at(slot),
            body_facing: entities.body_facing_at(slot),
            barrel_facing: entity.barrel_facing,
            mission: entity_mission.current(),
            retarget_after_stop: entity.seldom.foot_retarget_after_stop,
            berserk: entities.berserk_is_active_at(slot),
            facts,
            ranges: [0, 1].map(|index| weapon_range(entity, obj, index, entities, rules, interner)),
            team: teams.team_for_member(entity.stable_id()),
            lost_building: house.and_then(|house| house.lost_building()),
            enemy: house.map_or((None, false), |house| {
                (
                    house.enemy_house(),
                    house.strategy_emergency().all_to_hunt_bias(),
                )
            }),
        }
    }
}

/// Another object's cargo, wave or support order can change the
/// available weapon without touching the scanner. Those linked units
/// acquire on their own turn with the live state.
fn independent_scanner(
    entities: &EntityStore,
    slot: crate::sim::entity_store::EntitySlot,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    entity: &GameEntity,
    obj: &ObjectType,
    waves: &ActiveWaveLinks,
    rules: &RuleSet,
) -> bool {
    !obj.distributed_fire
        && TargetGate::independent(entities, slot, spawn_managers, entity)
        && (waves.is_empty() || waves.wave_of(entity.stable_id()).is_none())
        && (!rules.ares()
            || (entity.building.pending_building_fire.remaining_ticks() == 0
                && !(obj.turret_count > 0 && !obj.is_gattling)))
}

impl ActorView<'_> {
    /// A due scan for the actor resolved by this page. The slot stays
    /// valid for the duration of the read pass.
    pub(in crate::sim::world) fn scan_answer(&self, slot: EntitySlot) -> Option<ScanAnswer> {
        let entities = self.world.entities;
        let now = self.world.session.binary_frame();
        if entities
            .sleeps_until_at(slot)
            .is_some_and(|(wake_at, _)| now < wake_at)
        {
            return None;
        }
        let passive_scan = entities.passive_scan_at(slot);
        let mission = entities.mission_at(slot);
        // Acquisition and a mission handler are the only reasons to scan.
        // Leave the eligibility rules in scan_may_be_due.
        if !passive_scan.timer().due(now) && !mission.dispatch_timer().due(now) {
            return None;
        }
        let entity = entities.get_slot(slot)?;
        let core = entities.core_at(slot);
        let quiet = entities.is_quiet_at(slot);
        if !scan_may_be_due(entity, core, mission, passive_scan, now) {
            return None;
        }
        self.scan(slot, entity, ScanCall::Turn, || {
            scan_ahead(self, entity, core, mission, passive_scan, quiet)
        })
    }

    fn scan(
        &self,
        slot: EntitySlot,
        entity: &GameEntity,
        call: ScanCall,
        foresee: impl FnOnce() -> Option<(ScanMission, Option<[i32; 3]>)>,
    ) -> Option<ScanAnswer> {
        let Self {
            rules,
            overlay_registry,
            ..
        } = *self;
        let id = entity.stable_id();
        let fog = self.fog;
        let ScanWorld {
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
            ..
        } = self.world;
        let (answer, stamped) = self.dummy.detached_stamps(|| {
            let obj = entity_object_type(interner, entity, rules)?;
            if !independent_scanner(entities, slot, spawn_managers, entity, obj, active_wave_links, rules) {
                return None;
            }
            let (mask, scan_coord) = foresee()?;
            let outcome = threat_scan(
                self.world,
                fog,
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
            let key = ScannerKey::of(&gate, teams, entity, obj, slot);
            let checked = if let Some(pick) = outcome.object() {
                let check_range = mask == ScanMission::Guard
                    && !obj.guard_range.is_some_and(|range| range.to_bits() > 0);
                let (answer, _, touched) = self
                    .dummy
                    .detached_touches(|| gate.accepts(entity, pick, check_range, true));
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
        batch.index.extend(
            batch
                .payloads
                .iter()
                .enumerate()
                .map(|(slot, &(id, _))| (id, slot)),
        );
        batch.entity_pass = entity_pass;
        batch.houses_writes = houses_writes;
        batch.binary_frame = binary_frame;
        batch.surface = ScanSurface::read(terrain, overlays);
    }
}

/// The team scheduler only supplies leader IDs. The targeting system
/// owns both the read dependencies and the temporary answers.
pub struct PatrolReads<'a>(ActorView<'a>);

/// The answers of a chunk of teams, in the order of the patrols.
/// The targeting system alone creates and consumes individual answers.
#[derive(Debug, Default)]
pub struct PatrolScans(Vec<ScanAnswer>);

impl PatrolScans {
    pub fn guard(&mut self, reads: &PatrolReads<'_>, leader: u64) {
        if let Some(answer) = reads.direct(leader, ScanMission::Guard) {
            self.0.push(answer);
        }
    }

    pub fn append(&mut self, other: &mut Self) {
        self.0.append(&mut other.0);
    }

    #[cfg(all(test, tests_sim_world_techno))]
    pub(super) fn push_answer_for_test(&mut self, answer: Option<ScanAnswer>) {
        self.0.extend(answer);
    }
}

impl PatrolReads<'_> {
    fn direct(&self, id: u64, mask: ScanMission) -> Option<ScanAnswer> {
        let (slot, entity) = self.0.world.entities.get_in_hot_slot(id)?;
        let status = self.0.world.entities.status_at(slot);
        self.0.scan(slot, entity, ScanCall::Direct, || {
            Some((
                mask,
                Some(direct_scan_coord(
                    self.0.world.terrain,
                    entity,
                    status.on_bridge(),
                )),
            ))
        })
    }
}

impl Simulation {
    /// Share a frozen targeting index with the team planning workers.
    /// No worker changes the scanner, an order, a timer or the live RNG.
    /// Publish all patrol answers in team order before the first update.
    pub fn plan_team_patrols<T>(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        prepare: impl FnOnce(&Self, Option<&PatrolReads<'_>>, &mut PatrolScans) -> T,
    ) -> T {
        if self.scan_batch.is_some() {
            self.substrate.entities.begin_pass();
        }
        let (Some(batch), Some(terrain)) =
            (self.scan_batch.as_mut(), self.map.resolved_terrain.as_ref())
        else {
            return prepare(self, None, &mut PatrolScans::default());
        };
        let dummy = terrain.shared_cell_dummy();
        let mut patrol_scans = PatrolScans(std::mem::take(&mut batch.payloads));
        patrol_scans.0.clear();
        self.substrate
            .occupancy
            .prepare_target_grid(&self.substrate.entities, self.map.resolved_terrain.as_ref());
        let prepared = prepare(
            self,
            Some(&PatrolReads(
                self.actor_view(rules, &dummy, registry, false),
            )),
            &mut patrol_scans,
        );
        self.substrate.occupancy.finish_target_grid();
        install_scan_answers(
            &mut self.scan_batch,
            |payloads| *payloads = patrol_scans.0,
            self.substrate.entities.current_pass(),
            self.houses.writes(),
            self.session.binary_frame(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
        );
        prepared
    }

    /// Answer a known list of leaders independently of team scheduling.
    #[cfg(any(test, feature = "test-support"))]
    pub fn answer_team_patrol_scans(
        &mut self,
        leaders: &[u64],
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        self.plan_team_patrols(rules, registry, |_, reads, patrol_scans| {
            if let Some(reads) = reads {
                for &leader in leaders {
                    patrol_scans.guard(reads, leader);
                }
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
    reads: &ActorView<'_>,
    entity: &GameEntity,
    core: crate::sim::entity_store::HotCore,
    mission: crate::sim::mission::MissionCom,
    passive_scan: crate::sim::world::PassiveScan,
    quiet: bool,
) -> Option<(ScanMission, Option<[i32; 3]>)> {
    let id = entity.stable_id();
    let status = core.status();
    let in_tube = reads.world.entities.active_tube(id).is_some();
    let ScanWorld {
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
        ..
    } = reads.world;
    let ActorView {
        fog,
        miners,
        rules,
        overlay_registry,
        ..
    } = *reads;
    if !quiet
        && (entity.ai_frozen(status)
            || (matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            ) && in_tube))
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
    let unheld = core.attack_target().target().is_none();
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
            unheld && passive_scan_allowed(reads, entity, mission, None)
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
    let slot = *batch.index.get(&id)?;
    let answer = &mut batch.payloads[slot].1;
    if (answer.call, answer.mask, answer.scan_coord) != (call, mask, scan_coord) {
        return None;
    }
    // The answer is checked where it lies and only a kept answer's outcome
    // moves out; the scan takes it either way.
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
            && (active_wave_links.is_empty() || active_wave_links.wave_of(id).is_none())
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
                    ScannerKey::of(&gate, teams, scanner, obj, scanner_slot),
                    answer.key,
                    "fast_unchanged ScannerKey check disagreed for scanner {id}"
                );
            }
            None
        } else {
            let Some(obj) = entity_object_type(interner, scanner, rules) else {
                break 'holds false;
            };
            if !independent_scanner(entities, scanner_slot, spawn_managers, scanner, obj, active_wave_links, rules)
                || ScannerKey::of(&gate, teams, scanner, obj, scanner_slot) != answer.key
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
                gate.accepts(scanner, pick, check_range, false)
                    .unwrap_or(false)
            };
            let checked = answer.checked.filter(|_| {
                // Recheck legality after either side changes. A matching
                // search still need not imply the same firing decision.
                fast_unchanged
                    && houses.writes() == batch.houses_writes
                    && batch.surface == ScanSurface::read(terrain, overlays)
                    && !pick_moved
                    && entities.unchanged_in_pass(pick)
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
    batch.index.remove(&id);
    #[cfg(any(test, feature = "test-support"))]
    {
        if outcome.is_some() {
            scan_batch_slot.as_mut().unwrap().used += 1;
        }
    }
    outcome
}

/// Pre-evaluated metadata from an empty batched turn scan (`target().is_none()`),
/// allowing Phase 1 commit to apply the scan's writes directly without re-running
/// the passive acquisition gate or taking from `ScanBatch` on the main thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EmptyBatchedScan {
    pub(super) foot_wrapper_entered: bool,
    pub(super) met_idle_disguise: bool,
}

/// Whether this pass answered `id`'s turn scan by `mask` around `scan_coord`
/// (`None`: its own coordinate) and the answer picked nothing, returning its
/// metadata for fast commit.
pub(super) fn turn_scan_finds_nothing_details(
    scan: Option<&ScanAnswer>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> Option<EmptyBatchedScan> {
    let (_, answer) = scan.filter(|(scanner, _)| *scanner == id)?;
    if (answer.call, answer.mask, answer.scan_coord) == (ScanCall::Turn, mask, scan_coord)
        && answer.outcome.target().is_none()
        && !answer.outcome.drew_scenario_rng()
    {
        Some(EmptyBatchedScan {
            foot_wrapper_entered: answer.outcome.foot_wrapper_entered(),
            met_idle_disguise: answer.outcome.met_idle_disguise(),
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

    /// Record a batched empty passive scan committed via the Phase 1 fast path.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub(in crate::sim::world) fn note_fast_used(&mut self) {
        self.used += 1;
    }

    #[cfg(test)]
    pub(in crate::sim::world) fn answer_record(&self, id: u64) -> Option<&ScanAnswer> {
        self.payloads.get(*self.index.get(&id)?)
    }

    #[cfg(test)]
    pub(super) fn answer_for(&self, id: u64) -> Option<&BatchedScan> {
        Some(&self.answer_record(id)?.1)
    }
}

/// Whether `entity`'s turn can reach Greatest_Threat at `now` at all, from its
/// own record: its Area Guard or Hunt handler runs with no target held
/// ([`GameEntity::mission_handler_due`]), or its targeting slot runs
/// ([`targeting_slot`](super::target_scan::targeting_slot)) and, for
/// Passive_Target_Acquire, it holds no target. Every scan
/// [`scan_ahead`] foresees needs one of these, so the pass skips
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
