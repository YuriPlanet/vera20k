//! Batched path searches: a frame's waiting Find_Path requests search side
//! by side.
//!
//! Two requests wait. A Foot with no path queue makes a no-queue request
//! (Walk 0x75AFC5, Drive 0x4B28A3, Ship 0x6A1EF3) whenever its movement timer
//! has run out: its first request after a new destination and each one after
//! a route runs out. A Foot whose next cell holds a moving friendly
//! (Can_Enter_Cell code 2) re-paths from its code-2 ladder (Drive/Ship
//! 0x4B3607..0x4B3A94, Walk 0x0075B8A9..0x0075B9F9) whenever that timer has
//! run out. With batching on, either registers the Foot and takes the
//! timer-still-running branch instead. At the start of the next frame's live
//! object pass the registrations are searched side by side against the
//! world as it stands, up to a cap (below), and the Foot's request then runs
//! its Find_Path with the answer.
//!
//! Sim-scale deviation from native order (update order and
//! same-frame effects), pending side-by-side play: a Foot's path search runs
//! a frame later (more under the cap below), from the world at the start of
//! the pass rather than at its own turn, so a Foot starts along a new route
//! that much later, and its movement timer (PathDelay) is armed that much
//! later, which shifts its later requests too. A Foot that stops repeating
//! its request does not search at all: a blocked Foot whose blocker moved on
//! keeps its route; a no-queue request whose destination cleared is dropped; a
//! Drive/Ship code-2 ladder whose destination its own Find_Path redirect
//! stopped (a Chrono Miner bound for its refinery, #1672) waits, its request
//! gets no answer and Process_Movement then returns on the null destination,
//! so the NULL destination native sets in that call is not set, and the
//! redirect's NavCom stays for the queued Enter mission. Two
//! visible cases: Infantry Scatter's immediate Process (0x51D478) waits, so
//! scattered infantry leave a frame later; a Drive/Ship Foot whose track
//! ends with no path left loses that frame's movement where native's timer
//! had run out. Through these requests, apart from those below that never
//! wait, a Foot searches at most once a frame, and only when the pass
//! answered it: its first request that frame takes the answer, or searches
//! for itself when none fits, and any other waits. That includes a code-2
//! re-path right after a found route, whose timer Find_Path left run out, so
//! a Foot whose new route is blocked at its first step by a moving friendly
//! re-paths a frame later.
//!
//! A refused step's recursion also waits for the next frame's batch (except
//! when heading for the Foot's own cell, below): Walk's admission retry
//! (`Process(0)` at 0x75B716, 0x75BABB, 0x75BC04), Drive/Ship's retries
//! (`Process_Movement(0, 0)` at Drive 0x4B397F, 0x4B4480, 0x4B4552; Ship
//! 0x6A2FCE, 0x6A3AAC, 0x6A3B7E), and their second stage's code-4/5 re-entry
//! (Drive 0x4B41B3..0x4B41F7, Ship 0x6A37DF..0x6A3823). Each registers as
//! that recursion, and the request that takes its answer resumes with the
//! recursion's arguments, as the recursion runs:
//! - A retry's recursion ([`WaitingRequest::RetryRecursion`]) resumes with
//!   the retry spent: a step refused again takes the argument-0 arms, such
//!   as code 6's stop within CloseEnough of the destination (Walk
//!   0x75B725..0x75B836, Drive 0x4B3742..0x4B38A1) or Drive's code-7 stop
//!   (0x4B3C26), instead of retrying every frame.
//! - The code-4/5 re-entry ([`WaitingRequest::StraightReentry`]) resumes
//!   with argument 3 = 1, so the new route's first track runs straight
//!   (Drive 0x4B3F7D..0x4B3F93, Ship 0x6A35CC..0x6A35E2) instead of turning
//!   into the same refusal.
//!
//! A recursion a capped pass leaves out stays one through the Foot's
//! registrations, as a left-out code-2 re-path keeps its urgency.
//! Hover's own timer-gated Find_Path is not batched.
//! The batch draws no random numbers; later draws follow the changed
//! movement. Each search reads only that frame-start world, so no result
//! depends on the thread count. Simulations start without batching; real
//! matches and sim-bench turn it on ([`Simulation::batch_path_searches`]).
//!
//! A request that heads for the Foot's own cell never waits, even when the
//! pass did not answer the Foot or the Foot searched already that frame: it
//! runs in native order, in the same call. It seldom searches at all, since
//! AStar returns no route for a goal in its start cell and height
//! (0x429BF3..0x429C0A), and its Find_Path failure is what stops the Foot:
//! PathDelay, then Stop_Driver (0x4D4044; the Unit's is 0x4D55C0), whose
//! Drive Stop_Moving clears the destination (0x4AFEA7..0x4AFEC0). Waiting
//! could strand the Foot. A Drive/Ship Foot whose track ends exactly on its
//! destination with no NavCom, as a Tank Bunker's install Force_Track does,
//! makes that request in the same Process (Drive 0x4B0647, Ship 0x69FCEE).
//! Had it waited, a Guard Foot's next Process would take the at-destination
//! stop (Drive 0x4B06D5..0x4B0772, Ship 0x69FD7F..0x69FE1C) before
//! Process_Movement repeats the request, and that stop's
//! SetDestination(NULL, 1) does nothing without a NavCom (Unit
//! 0x741A80..0x741A90). The Foot would stay moving on the spot (Drive
//! Is_Moving 0x4AFB80), so the bunker, which waits for it to stop
//! (`BuildingClass::UpdateBunker` 0x458E50 at 0x45920B), would never raise
//! its walls (#2448).
//!
//! A second sim-scale deviation (update order), pending side-by-side
//! play, caps the work: a pass answers at most [`SEARCHES_PER_PASS`]
//! registrations besides its code-2 re-paths (below), taking them in
//! ascending Foot id from where the last capped pass stopped and wrapping
//! round. The others have no answer, so
//! their requests that frame register again, as any Foot's without one do,
//! and they wait another frame, standing as they do while their timer runs.
//! The cap binds only when more Foots than that wait in one frame, as after
//! an order given to that many at once. Then the last of N waiting Foots
//! waits about N / [`SEARCHES_PER_PASS`] frames, one sweep of the turn; Foots
//! start their routes in bands of ascending id; and the cap is shared, so
//! one House's mass order delays every House's requests.
//!
//! A third sim-scale deviation (update order), pending side-by-side
//! play, bounds each pass's work in three lanes: the code-2 re-paths that
//! Foots a moving friendly blocks ask, at urgency 2 for a way round every
//! moving friendly and at urgency 1 for one past the traffic, and the fresh
//! requests, the no-queue requests and the recursions that repeat them.
//! Each lane takes its own turn round the Foot ids, as the cap's turn does:
//! a pass takes at most [`SEARCHES_PER_PASS`] of its registrations in
//! ascending Foot id from the first one a pass left out, wrapping round. It
//! starts the urgency-2 lane first and the fresh lane last, and once a
//! lane's expansions reach its budget ([`REPATH_STEPS_PER_PASS`] for the
//! re-paths, [`FRESH_STEPS_PER_PASS`] for the fresh requests) it answers
//! none after them in that lane; the one that reaches it keeps its answer.
//! The first [`FRESH_FLOOR`] fresh requests are answered whatever the
//! budget, and their expansions count toward it, so a new order's first
//! routes start whatever the jams around them. The rest have no answer, so
//! their requests that frame register again, a re-path still at its urgency
//! and a recursion still as that recursion, and the next pass starts the
//! lane's turn at the first of them. Which searches a pass answers depends
//! on their expansions alone, not on the thread count, and a Foot that asks
//! at every pass waits at most one sweep of its lane's turn: about as many
//! passes as the expansions of those ahead of it fill budgets. A search's
//! expansions are those of all its cell searches, the retries after a
//! failed zone route (at most two for a batched search; see `zone_search`)
//! and a redirect's search (below) included. A Foot a budget leaves out
//! stands where it is, as one the cap leaves out does, and a blocked one
//! whose blocker moves on meanwhile carries on along its route and asks no
//! re-path. A search past its budget does not start, or stops searching,
//! once the ones before it in its lane have made the budget's expansions.
//! The fresh searches within the floor start with the longest trips, so
//! the longest searches do not trail the pass; the rest start in the order
//! their cut takes them in. Corridor re-paths queue behind moving friendlies
//! more than a positioning radius ahead instead of routing round them.
//!
//! A fourth sim-scale deviation (update order and route), pending
//! side-by-side play, limits each batched search ([`SEARCH_STEPS`]): an
//! urgency-2 re-path to 2,048 expansions, an urgency-1 one to 4,096 and a
//! fresh request to 8,192, or to 16,384 for a Move Together leader's, whose
//! search plans the group's whole trip ([`LEADER_SEARCH_STEPS`]). A cell
//! search asks every 1,024 expansions whether to go on, and a search whose
//! expansions reach its limit at an ask stops there, where native searches
//! on, up to A*'s limit of 65,527 a cell search. A corridor search stopped
//! there answers with the stretch to the cell nearest the goal it has
//! expanded on its coarse route, on the ground, when that cell is at least
//! four cells nearer the goal than the start and the stretch's first queue
//! of directions heads for the goal; of equally near cells the cheapest
//! wins, then the first expanded. Its Foot drives that stretch and asks
//! again as it runs out, as after a refined window. Without such a stretch
//! a re-path ends with no answer and no PathDelay, as a left-out one does,
//! unlike a search that fails at A*'s own limit, which answers
//! CellSearchExhausted and arms PathDelay, and its Foot stands that frame.
//! After an urgency-2 re-path the Foot's blockage timer starts again, which
//! native does only when a blockage begins and at a new destination: for
//! BlockagePathDelay frames its ladder asks urgency 1, as a newly blocked
//! Foot's does, and the pass that reaches it looks for a way past the
//! traffic instead of round it. After an urgency-1 re-path the timer runs
//! on, so the ladder still turns to urgency 2 once it runs out. A fresh
//! request stopped without a stretch gets an empty answer: its Foot
//! searches for itself at its turn, with no limit, as for any request the
//! batch cannot answer, so it still finds the route native finds. Which
//! searches a limit stops depends on their own expansions alone. One with
//! retries can pass its limit by less than 1,024 expansions a cell search,
//! and keeps an answer it finds before its next ask. A stopped search's
//! expansions count toward its lane's budget.
//!
//! A code-2 re-path searches at the urgency its ladder asked when the Foot
//! registered it, the frame native searched: 2 once the Foot's latched
//! blockage timer had run out, else 1. A Foot a pass leaves out keeps that
//! urgency while it registers the re-path again every frame, so a wait past
//! its blockage timer does not raise it
//! ([`Simulation::batched_code2_urgency`]). A Foot that skips a frame, or
//! registers another request, starts afresh.
//!
//! The batch runs Find_Path's own steps up to its redirect
//! ([`Simulation::find_path_target_answer`]) and the core search, without
//! their effects. A redirect (0x4D3A92..0x4D3E0A) retargets the Foot's
//! NavCom and destination before its search, which then heads for the
//! redirect's cell, and the batch searches toward that cell too. It leaves
//! two redirects to the Foot's own Find_Path: one whose Foot's search reads
//! NavCom (below), which would read the redirect's, and one to the zero cell
//! a code-7 redirect falls back to, the shared Dummy on retail maps, which
//! the redirect stamps. That Find_Path still runs at the Foot's turn, in
//! native order, redirect included, and takes the answer in place of its
//! core search only when the request and the Foot's own search inputs are
//! the ones the answer was computed for ([`FootSearchKey`]); otherwise it
//! searches as usual. A redirect to another cell by then has another goal,
//! and a redirect's new NavCom refuses the answer where the search reads
//! it. The key holds the search's start and goal cells,
//! urgency and layer, the Foot's cell, and each fact of the Foot the search
//! reads: its type, House, rank, mission (current, else queued), playfield
//! state, threat coefficient and so on. A fact read only under a condition
//! the key's other facts decide is kept only under it: the coordinate for a
//! Unit or a train; the 8-way direction of the body facing, not the facing
//! itself, for those and for an urgency-1 or -2 search; NavCom for an
//! infantryman whose mission tests targets and for a Unit that enters or is
//! eaten, and Target for that infantryman alone; ArchiveTarget for an
//! AreaGuard escort. So a Foot keeps its answer when only what its search
//! does not read changes.
//!
//! The batch searches before Mark0 lifts the Foot off its cell; see
//! [`MoverLift::Emulated`] for what the search emulates and drops. The
//! blocker plane needs an overlay grid, through which movers reach it by
//! their Foot+55C counters, which Mark0 leaves alone. Lookups off the map
//! stamp the shared Dummy, so each search detaches it
//! (`SharedCellDummy::detached`). The searches share each real cell's and
//! blocker's Can_Enter_Cell facts and each cell's code-2 chain, kept from
//! their first read in a batch ([`crate::sim::world::EntryFacts`]); the Dummy
//! is read at each use.
//!
//! Residuals: batched searches don't stamp the shared Dummy's coordinate, so
//! a later read that doesn't stamp first sees the last serial stamp. Mark0's
//! recalculation of the Foot's cell normally re-derives the same attributes;
//! the code-2 chain reads that cell's bridge bit and level before it. A
//! terrain object's multi-cell foundation test sees the Foot still in its
//! cell when the foundation covers it.

use crate::util::direction_tables::dir_from_facing16;
use crate::util::lookup_hash::LookupMap;
use crate::util::time::{Duration, Instant};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use super::foot_path::MoverLift;
use super::movement_path::MovePathFailure;
use super::movement_tick::FootPathRequest;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::cell_center;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::foot_path::find_path_redirect;
use crate::sim::movement::foot_path::find_path_target_answer;
use crate::sim::movement::foot_path::foot_allows_outside_playfield;
use crate::sim::movement::foot_path::foot_core_search;
use crate::sim::movement::foot_path::foot_path_threat_coefficient;
use crate::sim::movement::foot_path::foot_search_allows_hierarchy;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::pathfinding::zone_search::PathSearchFailure;
use crate::sim::pathfinding::{BlockerNeighborCounts, PathGrid, search_steps};
use crate::sim::radio::Contacts;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::{EntryFacts, Simulation, infantry_mission_tests_targets};

/// The most registrations one turn of a live object pass takes: the turn of
/// no-queue requests, and each code-2 re-path turn; see the
/// module docs. Ordinary battles stay under it, and a turn of this many
/// searches leaves most of a frame's budget for the rest of the frame at the
/// contract's scale.
const SEARCHES_PER_PASS: usize = 256;

/// A pass's lanes, in the order it starts them: urgency-2 re-paths, then
/// urgency-1 re-paths, then fresh requests (no-queue requests and the
/// recursions that repeat them).
const LANES: usize = 3;

/// The lane of fresh requests.
const FRESH: usize = 2;

/// The expansions one search may make in each lane, summed over all its
/// cell searches, a redirect's included; see the module docs. Multiples of
/// the stride between a cell search's asks, so a search of one cell search
/// stops at exactly its limit.
const SEARCH_STEPS: [u64; LANES] = [2_048, 4_096, 8_192];

/// The expansions a fresh request of a Move Together leader may make. Its
/// search plans the group's whole trip and has no partial route to fall
/// back on.
const LEADER_SEARCH_STEPS: u64 = 16_384;

/// The expansions a pass's code-2 re-paths make at each urgency, urgency 2's
/// then urgency 1's, before it starts no more of them; see the module docs.
const REPATH_STEPS_PER_PASS: [u64; 2] = [8_192, 16_384];

/// The expansions a pass's fresh requests make before it starts no more of
/// them, past the first [`FRESH_FLOOR`]; see the module docs.
const FRESH_STEPS_PER_PASS: u64 = 65_536;

/// The fresh requests a pass searches whatever their lane's budget, so a
/// new order always gets its first routes.
const FRESH_FLOOR: usize = 32;

/// What a pass's searches may expand: one search, by lane, and each lane's
/// searches together. It bounded the re-path turns alone at first, hence
/// its name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RepathBounds {
    /// The expansions one search makes before the pass stops it, by lane.
    search: [u64; LANES],
    /// The same for a Move Together leader's fresh request.
    leader_search: u64,
    /// The expansions a lane's searches make before it starts no more of
    /// them.
    pass: [u64; LANES],
    /// The first fresh requests the pass searches whatever their budget.
    fresh_floor: usize,
}

impl RepathBounds {
    /// The bounds of every pass.
    pub(crate) const PASS: Self = Self {
        search: SEARCH_STEPS,
        leader_search: LEADER_SEARCH_STEPS,
        pass: [
            REPATH_STEPS_PER_PASS[0],
            REPATH_STEPS_PER_PASS[1],
            FRESH_STEPS_PER_PASS,
        ],
        fresh_floor: FRESH_FLOOR,
    };

    /// The limit of one search in `lane`, for a Foot that `leads` a Move
    /// Together group or not.
    fn limit(self, lane: usize, leads: bool) -> u64 {
        if lane == FRESH && leads {
            self.leader_search
        } else {
            self.search[lane]
        }
    }

    /// The budget the searches before the one at `position` in `lane` must
    /// stay under for it to be answered: none within the fresh floor.
    fn budget(self, lane: usize, position: usize) -> u64 {
        if lane == FRESH && position < self.fresh_floor {
            u64::MAX
        } else {
            self.pass[lane]
        }
    }
}

/// Passes whose durations the batch keeps for its mean and peak.
const PASS_WINDOW: usize = 64;

/// What the latest path batch pass did: the dashboard's pathfinding line.
///
/// Every count is one the pass already makes for its own caps, and the
/// durations are its own wall clock. Nothing in the simulation reads any of
/// this, and it is neither persisted nor state-hashed, so it moves no order
/// and no hash.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PathBatchStats {
    /// Registrations waiting when the latest pass started.
    pub waiting: u32,
    /// Registrations the latest pass searched: after the per-pass cap, before
    /// the lanes' budgets' cuts drop answers.
    pub searched: u32,
    /// Registrations it answered, whether or not the Foot took the answer.
    pub answered: u32,
    /// Registrations it left with no answer, so they register again next
    /// frame: the cap, a lane's budget or a re-path's limit cut them out.
    pub left_out: u32,
    /// Of those, the re-paths it stopped at their limit with no route.
    /// Urgency 2's start their Foots' blockage timers again.
    #[serde(default)]
    pub capped: u32,
    /// Searches it stopped at their limit that answered with the stretch of
    /// corridor route they had found, counted among those it answered.
    #[serde(default)]
    pub partial: u32,
    /// Fresh requests it stopped at their limit with no route, which it
    /// left to their Foots' own searches, counted among those it answered.
    #[serde(default)]
    pub handed_back: u32,
    /// Cells every search of the latest pass expanded.
    pub steps: u64,
    /// Of those, the urgency-2 re-paths' expansions.
    pub urgency2_steps: u64,
    /// Of those, the urgency-1 re-paths' expansions.
    #[serde(default)]
    pub urgency1_steps: u64,
    /// The most cells one search of the latest pass expanded.
    #[serde(default)]
    pub largest_search: u64,
    /// Milliseconds the latest pass took, with what it answered beside its
    /// searches, and the mean and slowest over the kept window.
    pub last_ms: f64,
    pub mean_ms: f64,
    pub peak_ms: f64,
    /// Passes the window holds.
    pub samples: u32,
}

/// The batch's own observation of its passes; see [`PathBatchStats`].
#[derive(Clone, Debug)]
struct PassWindow {
    waiting: u32,
    searched: u32,
    answered: u32,
    capped: u32,
    partial: u32,
    handed_back: u32,
    steps: u64,
    urgency2_steps: u64,
    urgency1_steps: u64,
    largest_search: u64,
    last_ns: u64,
    ns: [u64; PASS_WINDOW],
    next: usize,
    filled: usize,
}

impl Default for PassWindow {
    fn default() -> Self {
        Self {
            waiting: 0,
            searched: 0,
            answered: 0,
            capped: 0,
            partial: 0,
            handed_back: 0,
            steps: 0,
            urgency2_steps: 0,
            urgency1_steps: 0,
            largest_search: 0,
            last_ns: 0,
            ns: [0; PASS_WINDOW],
            next: 0,
            filled: 0,
        }
    }
}

/// How a pass's searches that reached their limit ended; see
/// [`PathBatchStats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LimitCounts {
    /// Re-paths with no route.
    capped: usize,
    /// Searches that answered with a partial corridor route.
    partial: usize,
    /// Fresh requests with no route, left to their Foots' own searches.
    handed_back: usize,
}

impl PassWindow {
    fn finish(
        &mut self,
        took: Duration,
        waiting: usize,
        searched: usize,
        answered: usize,
        limits: LimitCounts,
        steps: u64,
        [urgency2_steps, urgency1_steps]: [u64; 2],
        largest_search: u64,
    ) {
        let cast = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        self.waiting = cast(waiting);
        self.searched = cast(searched);
        self.answered = cast(answered);
        self.capped = cast(limits.capped);
        self.partial = cast(limits.partial);
        self.handed_back = cast(limits.handed_back);
        self.steps = steps;
        self.urgency2_steps = urgency2_steps;
        self.urgency1_steps = urgency1_steps;
        self.largest_search = largest_search;
        self.last_ns = u64::try_from(took.as_nanos()).unwrap_or(u64::MAX);
        self.ns[self.next] = self.last_ns;
        self.next = (self.next + 1) % PASS_WINDOW;
        if self.filled < PASS_WINDOW {
            self.filled += 1;
        }
    }

    fn stats(&self) -> PathBatchStats {
        let ms = |ns: u64| ns as f64 / 1.0e6;
        let window = &self.ns[..self.filled];
        let total_ns: u64 = window.iter().sum();
        PathBatchStats {
            waiting: self.waiting,
            searched: self.searched,
            answered: self.answered,
            left_out: self.waiting.saturating_sub(self.answered),
            capped: self.capped,
            partial: self.partial,
            handed_back: self.handed_back,
            steps: self.steps,
            urgency2_steps: self.urgency2_steps,
            urgency1_steps: self.urgency1_steps,
            largest_search: self.largest_search,
            last_ms: ms(self.last_ns),
            mean_ms: if window.is_empty() {
                0.0
            } else {
                ms(total_ns) / window.len() as f64
            },
            peak_ms: ms(window.iter().max().copied().unwrap_or(0)),
            samples: self.filled as u32,
        }
    }
}

#[path = "formation_arrival.rs"]
pub(super) mod formation_arrival;
/// Order-local hints for one path search. Read them at the same time for a
/// batched search and its serial fallback. Neither hint creates a reservation.
#[derive(Default)]
pub(super) struct GroupRoute {
    pub(super) departing: bool,
    pub(super) file: Option<crate::sim::pathfinding::FileApproach>,
}

impl GroupRoute {
    pub(super) fn for_unit(batch: Option<&PathBatch>, id: u64) -> Self {
        Self {
            departing: group_pace::departing(batch, id),
            file: batch
                .and_then(|batch| batch.files.get(&id))
                .map(|entry| entry.files),
        }
    }
}

#[path = "group_pace.rs"]
pub(crate) mod group_pace;
#[allow(
    dead_code,
    reason = "retained for path_batch_tests comparison and Turn/locate helpers"
)]
#[path = "path_schedule.rs"]
mod path_schedule;
#[path = "vehicle_files.rs"]
mod vehicle_files;

/// Tracks whether `PathBatch::pending_slots` still matches `EntityStore`
/// without needing a full per-entry verification pass.
#[derive(Debug, Default)]
struct SlotValidity {
    version: Option<u64>,
    all_slotted: bool,
}

impl Clone for SlotValidity {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// Lean slot-indexed scheduler for the three round-robin path lanes.
///
/// Matches `path_schedule::Dispatch` bit-for-bit on every turn selection,
/// cursor update, left-out recursion set, held code-2 urgency, hash, and
/// save layout, while avoiding per-tick `IdBuckets` allocations, full-lane
/// copies of all ~27k waiting entries, and random reads back into `pending`.
#[derive(Default)]
struct FastDispatch {
    /// Held (or released this pass) code-2 re-paths in ascending id order.
    held_ids: Vec<u64>,
    /// Each entry's urgency while held; `None` once released.
    held_urgency: Vec<Option<u8>>,
    /// Number of currently held code-2 re-paths.
    held: usize,
    /// One-based index into `held_ids` by entity slot; `0` means absent.
    by_slot: Vec<u32>,
    /// Dirty slot span in `by_slot` to zero on the next pass.
    by_slot_dirty: std::ops::Range<usize>,
    work: Option<Box<FastDispatchWork>>,
}

impl Clone for FastDispatch {
    fn clone(&self) -> Self {
        Self {
            held_ids: self.held_ids.clone(),
            held_urgency: self.held_urgency.clone(),
            held: self.held,
            by_slot: self.by_slot.clone(),
            by_slot_dirty: self.by_slot_dirty.clone(),
            work: None,
        }
    }
}

impl std::fmt::Debug for FastDispatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

struct FastDispatchWork {
    /// Bitset of slots that received at least one registration this pass.
    seen: Vec<u64>,
    /// Dirty word range of `seen` touched this pass.
    seen_dirty: std::ops::Range<usize>,
    /// Entity id for each seen slot (sequentially scanned in slot order).
    slot_id: Vec<u64>,
    /// Last registered request for each seen slot (2 bytes per slot).
    slot_req: Vec<WaitingRequest>,
    /// Registrations lacking a store slot, keyed by id.
    strays: BTreeMap<u64, WaitingRequest>,
    /// Bounded ring selection per lane: first `limit + 1` entries with `id < cursor`.
    low: [Vec<(u64, WaitingRequest, u32)>; LANES],
    /// Bounded ring selection per lane: first `limit + 1` entries with `id >= cursor`.
    high: [Vec<(u64, WaitingRequest, u32)>; LANES],
    /// Fresh recursion registrations seen this pass (empty on most ticks).
    recursions: Vec<(u64, WaitingRequest)>,
}

impl Default for FastDispatchWork {
    fn default() -> Self {
        Self {
            seen: Vec::new(),
            seen_dirty: usize::MAX..0,
            slot_id: Vec::new(),
            slot_req: Vec::new(),
            strays: BTreeMap::new(),
            low: Default::default(),
            high: Default::default(),
            recursions: Vec::new(),
        }
    }
}

impl Clone for FastDispatchWork {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl FastDispatch {
    fn take(
        &mut self,
        pending: &mut Vec<(u64, WaitingRequest)>,
        slots: &mut Vec<u32>,
        next_repath: &mut [u64; 2],
        next_turn: &mut u64,
        retries: &mut BTreeMap<u64, WaitingRequest>,
        limit: usize,
    ) -> (path_schedule::Turn, Vec<u32>) {
        let Self {
            held_ids,
            held_urgency,
            held,
            by_slot,
            by_slot_dirty,
            work,
        } = self;
        let FastDispatchWork {
            seen,
            seen_dirty,
            slot_id,
            slot_req,
            strays,
            low,
            high,
            recursions,
        } = &mut **work.get_or_insert_with(Default::default);

        if by_slot_dirty.start < by_slot_dirty.end {
            let end = by_slot_dirty.end.min(by_slot.len());
            by_slot[by_slot_dirty.start.min(end)..end].fill(0);
            *by_slot_dirty = usize::MAX..0;
        }
        held_ids.clear();
        held_urgency.clear();
        strays.clear();
        recursions.clear();
        for lane in 0..LANES {
            low[lane].clear();
            high[lane].clear();
        }
        *seen_dirty = usize::MAX..0;

        let mut max_slot = 0usize;
        let mut any_slotted = false;
        for (at, &(id, request)) in pending.iter().enumerate() {
            let slot = slots.get(at).copied().unwrap_or(path_schedule::NO_SLOT);
            if slot == path_schedule::NO_SLOT {
                strays.insert(id, request);
                continue;
            }
            let s = slot as usize;
            any_slotted = true;
            if s > max_slot {
                max_slot = s;
            }
            let word = s >> 6;
            if seen.len() <= word {
                seen.resize(word + 1, 0);
            }
            if slot_id.len() <= s {
                slot_id.resize(s + 1, 0);
                slot_req.resize(s + 1, WaitingRequest::NoQueue);
            }
            let bit = 1u64 << (s & 63);
            debug_assert!(
                seen[word] & bit == 0 || slot_id[s] == id,
                "two ids registered at slot {s}"
            );
            seen[word] |= bit;
            seen_dirty.start = seen_dirty.start.min(word);
            seen_dirty.end = seen_dirty.end.max(word + 1);
            slot_id[s] = id;
            slot_req[s] = request;
            if !strays.is_empty() {
                // A later slotted registration supersedes any earlier stray for `id`.
                strays.remove(&id);
            }
        }
        if any_slotted && by_slot.len() <= max_slot {
            by_slot.resize(max_slot + 1, 0);
        }

        let cursors = [next_repath[0], next_repath[1], *next_turn];
        let cap = limit.saturating_add(1);
        let mut waiting = 0usize;
        let mut previous = None;
        let mut emit = |id: u64, request: WaitingRequest, slot: u32| {
            debug_assert!(previous < Some(id), "slot order is ascending id order");
            previous = Some(id);
            waiting += 1;
            let lane = request.repath_turn().unwrap_or(FRESH);
            if id < cursors[lane] {
                if low[lane].len() < cap {
                    low[lane].push((id, request, slot));
                }
            } else if high[lane].len() < cap {
                high[lane].push((id, request, slot));
            }
            if lane == FRESH {
                if request.is_recursion() {
                    recursions.push((id, request));
                }
                return;
            }
            let Some((_, urgency)) = code2_urgency(&(id, request)) else {
                unreachable!("only re-paths enter the first two lanes");
            };
            if slot != path_schedule::NO_SLOT {
                let index = slot as usize;
                if by_slot.len() <= index {
                    by_slot.resize(index + 1, 0);
                }
                by_slot[index] = held_ids.len() as u32 + 1;
                by_slot_dirty.start = by_slot_dirty.start.min(index);
                by_slot_dirty.end = by_slot_dirty.end.max(index + 1);
            }
            held_ids.push(id);
            held_urgency.push(Some(urgency));
        };

        let mut by_id = std::mem::take(strays).into_iter().peekable();
        if seen_dirty.start < seen_dirty.end {
            let start_word = seen_dirty.start;
            let end_word = seen_dirty.end.min(seen.len());
            for (offset, bits_slot) in seen[start_word..end_word].iter_mut().enumerate() {
                let mut bits = std::mem::take(bits_slot);
                let base_slot = (start_word + offset) << 6;
                while bits != 0 {
                    let s = base_slot + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let id = slot_id[s];
                    let mut req = slot_req[s];
                    while let Some((stray, stray_req)) = by_id.next_if(|&(stray, _)| stray <= id) {
                        if stray == id {
                            // Any surviving stray with `stray == id` was pushed
                            // after the slotted entry (earlier ones were removed).
                            req = stray_req;
                        } else {
                            emit(stray, stray_req, path_schedule::NO_SLOT);
                        }
                    }
                    emit(id, req, s as u32);
                }
            }
        }
        for (stray, req) in by_id {
            emit(stray, req, path_schedule::NO_SLOT);
        }

        pending.clear();
        slots.clear();
        *held = held_ids.len();

        let mut requests = Vec::with_capacity(waiting.min(LANES.saturating_mul(limit)));
        let mut request_slots = Vec::with_capacity(requests.capacity());
        let mut select_lane = |lane: usize, next: &mut u64| -> (usize, usize) {
            let mut order = high[lane].iter().chain(low[lane].iter());
            let before = requests.len();
            let mut taken_high = 0usize;
            for &(id, req, slot) in order.by_ref().take(limit) {
                requests.push((id, req));
                request_slots.push(slot);
                if id >= cursors[lane] {
                    taken_high += 1;
                }
            }
            if let Some(&(next_id, _, _)) = order.next() {
                *next = next_id;
            }
            (taken_high, requests.len() - before)
        };
        let repaths = [
            select_lane(0, &mut next_repath[0]).1,
            select_lane(1, &mut next_repath[1]).1,
        ];
        let (taken_high, taken_fresh) = select_lane(FRESH, next_turn);
        let taken_low = taken_fresh - taken_high;

        retries.clear();
        if !recursions.is_empty() {
            let high_last = (taken_high > 0).then(|| high[FRESH][taken_high - 1].0);
            let low_last = (taken_low > 0).then(|| low[FRESH][taken_low - 1].0);
            for &(id, req) in recursions.iter() {
                let was_taken = if id >= cursors[FRESH] {
                    high_last.is_some_and(|last| id <= last)
                } else {
                    low_last.is_some_and(|last| id <= last)
                };
                if !was_taken {
                    retries.insert(id, req);
                }
            }
        }

        (
            path_schedule::Turn {
                requests,
                repaths,
                waiting,
            },
            request_slots,
        )
    }

    /// Release a code-2 re-path consumed or capped by the pass. Uses the saved
    /// slot for O(1) lookup, falling back to binary search when unslotted.
    fn release(&mut self, slot_hint: u32, id: u64, lane: usize) {
        let at = if slot_hint != path_schedule::NO_SLOT {
            self.by_slot
                .get(slot_hint as usize)
                .and_then(|&mark| (mark as usize).checked_sub(1))
                .filter(|&at| self.held_ids.get(at) == Some(&id))
        } else {
            None
        }
        .or_else(|| self.held_ids.binary_search(&id).ok())
        .expect("the pass holds each re-path it takes");
        let urgency = self.held_urgency[at].take();
        debug_assert_eq!(
            urgency.and_then(|urgency| WaitingRequest::Code2Ladder { urgency }.repath_turn()),
            Some(lane),
            "{id} is held in lane {lane}"
        );
        if urgency.is_some() {
            self.held -= 1;
        }
    }

    #[inline]
    fn urgency(&self, hint: Option<EntitySlot>, id: u64) -> Option<u8> {
        if self.held == 0 {
            return None;
        }
        let at = hint
            .and_then(|slot| self.by_slot.get(slot.index()))
            .and_then(|&mark| (mark as usize).checked_sub(1))
            .filter(|&at| self.held_ids.get(at) == Some(&id))
            .or_else(|| self.held_ids.binary_search(&id).ok())?;
        self.held_urgency[at]
    }

    #[inline]
    fn len(&self) -> usize {
        self.held
    }

    fn iter(&self) -> impl Iterator<Item = (u64, u8)> + '_ {
        self.held_ids
            .iter()
            .zip(&self.held_urgency)
            .filter_map(|(&id, &urgency)| Some((id, urgency?)))
    }
}

impl serde::Serialize for FastDispatch {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.held))?;
        for (id, urgency) in self.iter() {
            map.serialize_entry(&id, &urgency)?;
        }
        map.end()
    }
}

impl<'de> serde::Deserialize<'de> for FastDispatch {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let held = BTreeMap::<u64, u8>::deserialize(deserializer)?;
        let held_ids: Vec<u64> = held.keys().copied().collect();
        Ok(Self {
            held_urgency: held.values().map(|&urgency| Some(urgency)).collect(),
            held: held_ids.len(),
            held_ids,
            by_slot: Vec::new(),
            by_slot_dirty: usize::MAX..0,
            work: None,
        })
    }
}

/// The path searches waiting for the next frame, and this frame's answers.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct PathBatch {
    #[serde(default)]
    arrivals: BTreeMap<u64, formation_arrival::Arrival>,
    /// Persistent voluntary pacing, scoped to the current move order.
    #[serde(default)]
    paced: BTreeMap<u64, group_pace::PaceMember>,
    /// Ordering for groups approaching a barrier. Unlike a ready
    /// answer, the order must survive across ticks and save/load.
    #[serde(default)]
    files: BTreeMap<u64, vehicle_files::Entry>,
    /// Foots whose request waited this frame, and which request each repeats.
    pending: Vec<(u64, WaitingRequest)>,
    /// The slot each of `pending`'s Foots held when it registered, for the
    /// pass to sort by; the pass checks each against the store when the store's
    /// slot layout changed. Never saved or hashed.
    #[serde(skip)]
    pending_slots: Vec<u32>,
    /// Tracks whether `pending_slots` still matches `EntityStore` without
    /// rescanning all entries on ticks with no compaction. Never saved or hashed.
    #[serde(skip)]
    slot_validity: SlotValidity,
    /// The urgency of each code-2 re-path the last pass left out, which the
    /// Foot's registrations this frame keep.
    #[serde(rename = "left_out_code2")]
    dispatch: FastDispatch,
    /// The recursions the last pass left out, by Foot, which the Foot's
    /// no-queue registrations this frame repeat.
    #[serde(default)]
    left_out_recursions: BTreeMap<u64, WaitingRequest>,
    /// The lowest Foot id the next capped pass answers first; see
    /// [`path_schedule::Dispatch::take`].
    next_turn: u64,
    /// The lowest Foot id each re-path turn, urgency 2's then urgency 1's,
    /// takes first at the next pass: the first re-path a pass left out.
    next_repath: [u64; 2],
    /// This live object pass's answers by Foot. Empty outside the pass, so a
    /// request made between passes waits whether or not the game was saved
    /// in between.
    #[serde(skip)]
    ready: ReadyAnswers,
    /// The kept cell and blocker entry facts of the last pass, or of the
    /// last search a Foot ran at its own turn, and the code-2 chains of the
    /// last pass, each emptied before the next
    /// ([`Simulation::empty_entry_facts`]).
    #[serde(skip)]
    entry_facts: EntryFacts,
    /// Reconstructible movement decisions. Registrations and their
    /// urgency live in the regular queue, including after reload.
    #[serde(skip)]
    waits: super::parallel_pass::queued::TrafficWaits,
    /// Answers Find_Path used, by [`WaitingRequest`].
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    used: [usize; 2],
    /// The Foots the latest pass answered.
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    answered: Vec<u64>,
    /// The latest pass's own counts and durations, for the dashboard. Neither
    /// persisted nor state-hashed: no simulation code reads it.
    #[serde(skip)]
    stats: PassWindow,
}

impl std::hash::Hash for PathBatch {
    /// The registrations, the left-out re-paths' urgencies and recursions,
    /// and where the turns start next, which carry into the next frame;
    /// answers live within one.
    /// A cap or budget that never bound leaves no re-path out and the turns
    /// at zero, which fold nothing.
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        (self.pending.len() as u64).hash(hasher);
        for &(id, request) in &self.pending {
            id.hash(hasher);
            request.hash_bytes().hash(hasher);
        }
        if self.dispatch.len() != 0 {
            (self.dispatch.len() as u64).hash(hasher);
            for (id, urgency) in self.dispatch.iter() {
                id.hash(hasher);
                urgency.hash(hasher);
            }
        }
        if !self.left_out_recursions.is_empty() {
            (self.left_out_recursions.len() as u64).hash(hasher);
            for (&id, &request) in &self.left_out_recursions {
                id.hash(hasher);
                request.hash_bytes().hash(hasher);
            }
        }
        if self.next_turn != 0 {
            self.next_turn.hash(hasher);
        }
        if self.next_repath != [0; 2] {
            self.next_repath.hash(hasher);
        }
        if !self.files.is_empty() {
            b"vehicle-files".hash(hasher);
            self.files.hash(hasher);
        }
        if !self.paced.is_empty() {
            b"move-together".hash(hasher);
            self.paced.hash(hasher);
        }
        if !self.arrivals.is_empty() {
            b"formation-arrivals".hash(hasher);
            self.arrivals.hash(hasher);
        }
    }
}

/// The Find_Path request a waiting Foot repeats at its next frame's turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum WaitingRequest {
    /// The no-queue request, `Find_Path(cell, 0, 0)` toward Walk's
    /// destination or Drive/Ship's track destination.
    NoQueue,
    /// A code-2 ladder's re-path, at the urgency the ladder asked; see the
    /// module docs.
    Code2Ladder { urgency: u8 },
    /// The no-queue request of a refused-step retry recursion: Walk's
    /// (`WalkLocomotionClass::Process(0)` at 0x75B716, 0x75BABB and
    /// 0x75BC04) or Drive/Ship's (`Process_Movement(0, 0)` at 0x4B397F,
    /// 0x4B4480 and 0x4B4552; Ship 0x6A2FCE, 0x6A3AAC and 0x6A3B7E): the
    /// request waits for the next frame's batch and resumes with the retry
    /// spent; see the module docs.
    RetryRecursion,
    /// The no-queue request of Drive/Ship's second-stage code-4/5 re-entry,
    /// `Process_Movement(allow_retry, 1)` once it cleared the path (Drive
    /// 0x4B41B3..0x4B41F7, Ship 0x6A37DF..0x6A3823): the request waits for the
    /// next frame's batch and resumes with those arguments; see the module
    /// docs.
    StraightReentry { allow_retry: bool },
}

impl WaitingRequest {
    /// The re-path turn this registration takes, in the order a pass starts
    /// them: 0 for a code-2 re-path at urgency 2, which routes round every
    /// moving friendly, 1 for one at urgency 1; none for the rest.
    fn repath_turn(self) -> Option<usize> {
        match self {
            Self::Code2Ladder { urgency: 2 } => Some(0),
            Self::Code2Ladder { .. } => Some(1),
            Self::NoQueue | Self::RetryRecursion | Self::StraightReentry { .. } => None,
        }
    }

    /// Whether this is a recursion's no-queue request, which the request
    /// that takes its answer resumes as.
    fn is_recursion(self) -> bool {
        matches!(self, Self::RetryRecursion | Self::StraightReentry { .. })
    }

    /// Which request this is: 0 no-queue (a recursion's included), 1 code-2
    /// re-path.
    #[cfg(any(test, feature = "test-support"))]
    fn kind(self) -> usize {
        match self {
            Self::NoQueue | Self::RetryRecursion | Self::StraightReentry { .. } => 0,
            Self::Code2Ladder { .. } => 1,
        }
    }

    /// The bytes the batch's hash folds.
    fn hash_bytes(self) -> [u8; 2] {
        match self {
            Self::NoQueue => [0, 0],
            Self::Code2Ladder { urgency } => [1, urgency],
            Self::RetryRecursion => [2, 0],
            Self::StraightReentry { allow_retry } => [3, u8::from(allow_retry)],
        }
    }
}

/// The urgency of a code-2 re-path; `None` for a no-queue request.
fn code2_urgency(&(id, request): &(u64, WaitingRequest)) -> Option<(u64, u8)> {
    match request {
        WaitingRequest::Code2Ladder { urgency } => Some((id, urgency)),
        WaitingRequest::NoQueue
        | WaitingRequest::RetryRecursion
        | WaitingRequest::StraightReentry { .. } => None,
    }
}

/// Keep independent searches in flight while an expensive detour works
/// toward its expansion budget. Issuing all urgent detours first lets
/// several workers start searches that the earliest detours will exclude.
/// Each re-path queue stays in service order. The fresh requests within
/// `floor`, which run whatever their lane's budget, start with the longest
/// `trips` (one per fresh request, in service order), so the longest
/// searches do not trail the pass; equal trips keep service order. The
/// other fresh requests follow in service order, the order the cut takes
/// them in, so none starts before one its cut depends on. Returned indices
/// address the original turn, which still determines eligibility, cuts and
/// commit order.
fn search_order(total: usize, repaths: [usize; 2], trips: &[u16], floor: usize) -> Vec<usize> {
    let mut urgent = 0..repaths[0];
    let mut normal = repaths[0]..repaths[0] + repaths[1];
    let first = normal.end;
    let floored = first + floor.min(total.saturating_sub(first));
    let trip = |index: usize| trips.get(index - first).copied().unwrap_or(0);
    let mut longest: Vec<usize> = (first..floored).collect();
    longest.sort_by_key(|&index| std::cmp::Reverse(trip(index)));
    let mut fresh = longest.into_iter().chain(floored..total);
    let mut order = Vec::with_capacity(total);
    while order.len() < total {
        order.extend(urgent.by_ref().take(1));
        order.extend(normal.by_ref().take(4));
        order.extend(fresh.by_ref().take(5));
    }
    order
}

/// Whether a search falls past its lane's cut whatever it makes: the
/// counts of the searches `before` it in its lane reach `budget`. Each count
/// is one its search has reached, never more than it makes in all, so their
/// sum is at most the one the cut adds up.
fn past_cut(before: &[AtomicU64], budget: u64) -> bool {
    before
        .iter()
        .map(|made| made.load(Ordering::Relaxed))
        .sum::<u64>()
        >= budget
}

/// What a pass did with a registration it took.
enum Turn {
    /// It searched: the answer, `None` when the batch had nothing to answer
    /// or left the search to the Foot.
    Searched(Option<BatchedSearch>),
    /// Its re-path reached its limit with no route and stopped. An
    /// urgency-2 one starts its Foot's blockage timer again.
    Capped { restart: bool },
    /// Its lane's budget ran out before it.
    OverBudget,
}

/// Where a search ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchEnd {
    /// It searched to its end.
    Done,
    /// The searches before it in its lane reached the lane's budget.
    PastCut,
    /// It reached its limit.
    AtLimit,
}

/// What the pass reads of a fresh request's Foot before it searches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FreshFacts {
    /// The straight distance in cells from the Foot's cell to its
    /// destination's, which orders the searches' starts and nothing else.
    trip: u16,
    /// Whether the Foot leads a Move Together group, whose search plans the
    /// group's whole trip.
    leads: bool,
}

impl FreshFacts {
    /// `id`'s facts, all clear for a Foot that has gone or has no
    /// destination.
    fn of(entities: &EntityStore, id: u64) -> Self {
        let Some(foot) = entities.get(id) else {
            return Self::default();
        };
        let trip = no_queue_destination(foot).map_or(0, |destination| {
            let goal = ((destination.x / 256) as u16, (destination.y / 256) as u16);
            let (x, y) = (foot.position.rx(), foot.position.ry());
            x.abs_diff(goal.0).max(y.abs_diff(goal.1))
        });
        Self {
            trip,
            leads: foot.unit_follower().is_some(),
        }
    }
}

/// A Foot's entry in this pass's answers.
#[derive(Clone, Debug, PartialEq)]
struct ReadySlot {
    /// Whether one of the Foot's requests this frame went on to Find_Path;
    /// any later one waits for the next batch.
    claimed: bool,
    /// The registration the pass answered.
    request: WaitingRequest,
    /// The search, until Find_Path takes it; `None` when the batch had
    /// nothing to answer.
    answer: Option<BatchedSearch>,
}

/// How many of an id's low bits [`ReadyAnswers`]'s filter tells apart.
const READY_FILTER_BITS: u32 = 16;

/// This pass's answers by Foot. Most Foots that look have none, so a filter
/// over the ids' low bits turns most lookups away before they hash.
#[derive(Clone, Default)]
struct ReadyAnswers {
    answers: LookupMap<u64, ReadySlot>,
    /// One bit for each value of an id's low [`READY_FILTER_BITS`] bits, set
    /// while an answered id has that value; empty before the first answer.
    filter: Vec<u64>,
}

impl ReadyAnswers {
    /// The filter word and bit of `id`.
    fn filter_bit(id: u64) -> (usize, u64) {
        let low = (id & ((1 << READY_FILTER_BITS) - 1)) as usize;
        (low / 64, 1 << (low % 64))
    }

    /// False when `id` has no answer.
    fn may_hold(&self, id: u64) -> bool {
        let (word, bit) = Self::filter_bit(id);
        self.filter.get(word).is_some_and(|&bits| bits & bit != 0)
    }

    fn get(&self, id: &u64) -> Option<&ReadySlot> {
        if !self.may_hold(*id) {
            return None;
        }
        self.answers.get(id)
    }

    fn get_mut(&mut self, id: &u64) -> Option<&mut ReadySlot> {
        if !self.may_hold(*id) {
            return None;
        }
        self.answers.get_mut(id)
    }

    fn insert(&mut self, id: u64, slot: ReadySlot) {
        if self.filter.is_empty() {
            self.filter = vec![0; (1 << READY_FILTER_BITS) / 64];
        }
        let (word, bit) = Self::filter_bit(id);
        self.filter[word] |= bit;
        self.answers.insert(id, slot);
    }

    /// Drops every answer, and with them every bit of the filter.
    fn clear(&mut self) {
        for &id in self.answers.keys() {
            let (word, bit) = Self::filter_bit(id);
            self.filter[word] &= !bit;
        }
        self.answers.clear();
    }

    fn len(&self) -> usize {
        self.answers.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    fn keys(&self) -> impl Iterator<Item = &u64> {
        self.answers.keys()
    }

    #[cfg(all(test, tests_sim_movement))]
    fn is_empty(&self) -> bool {
        self.answers.is_empty()
    }
}

#[cfg(all(test, tests_sim_movement))]
impl std::ops::Index<&u64> for ReadyAnswers {
    type Output = ReadySlot;

    fn index(&self, id: &u64) -> &ReadySlot {
        self.get(id).expect("the pass answered this Foot")
    }
}

impl std::fmt::Debug for ReadyAnswers {
    /// The answers alone: the filter only repeats their ids.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.answers, f)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct BatchedSearch {
    key: FootSearchKey,
    found: Result<Vec<i32>, MovePathFailure>,
    files: Option<crate::sim::pathfinding::FileApproach>,
}

/// What a core search reads from its request and its mover besides the
/// rest of the world: an answer serves only a request with the same key.
/// A fact the search reads only under a condition is kept only under it,
/// and `None` (or false) otherwise; each condition is decided by the key's
/// other facts, so equal keys read equal facts.
///
/// The search reads its mover in these places, and any mover fact read
/// there needs its place here:
/// - [`foot_core_search`]: the cell, facing, layer, type and urgency the
///   bridge markers read (`path_markers::build_bridge_passability_search`),
///   the cell the batch lifts the Foot off, the train pose, the Passive
///   test, the threat coefficient and allowHS
///   ([`foot_search_allows_hierarchy`]);
/// - `FootPathRequest::search`: the start and goal cells
///   (`movement_tick::core_search_cells`), the layer and the snapshot's
///   MovementZone;
/// - Can_Enter_Cell in `world::object_entry`: `EntryMover::new` (rank,
///   weapon 0 and crusher), `plain_entry` (the tether), and
///   `full_foot_entry` with what it calls, among them
///   `infantry_target_admission` (mission, NavCom and Target), `head_on`
///   (direction and coordinate) and `unit_post_walk_tail` (House, crusher,
///   train and weapon 0).
#[derive(Clone, Debug, PartialEq, Eq)]
struct FootSearchKey {
    /// The search's start and goal cells.
    start: (u16, u16),
    goal: (u16, u16),
    urgency: u8,
    on_bridge: bool,
    /// The Foot's own cell: the one Mark0 lifts it off, as a batched search
    /// emulates, and the bridge markers' origin.
    cell: (u16, u16),
    /// The Foot's coordinate, which a Unit's head-on and Grinding tests and
    /// a train's pose read.
    location: Option<(i32, i32, i32)>,
    /// The 8-way direction of the body facing, which a Unit's head-on test,
    /// a train's pose and the bridge markers of an urgency-1 or -2 search
    /// read.
    direction: Option<u8>,
    category: EntityCategory,
    type_ref: InternedId,
    movement_zone: MovementZone,
    /// The mover's half of AStar's allowHS.
    allow_zone_hierarchy: bool,
    /// A newly attached follower needs the route's final direction.
    corridor_allowed: bool,
    threat_coefficient: u64,
    owner: InternedId,
    veterancy: u16,
    in_playfield: bool,
    /// Foot+0x320 as Can_Enter_Cell's playfield test asks it.
    outside_playfield: bool,
    /// `MissionClass::Get_Mission @ 0x005B3040`: the current mission, else
    /// the queued one.
    mission: MissionId,
    /// NavCom, which an infantryman whose mission tests targets and a Unit
    /// that enters or is eaten read.
    nav_com: Option<NavTargetRef>,
    /// The object Target names, which only an infantryman whose mission
    /// tests targets reads.
    attack_target: Option<u64>,
    /// The object ArchiveTarget names, which only an AreaGuard escort reads.
    archive_target: Option<u64>,
    /// A Unit's radio contacts.
    radio_contacts: Option<ContactsKey>,
    /// An infantryman's tether latch, which native keeps as a bool.
    tethered: bool,
    /// An infantryman's SlaveOwner.
    slave_owner: Option<u64>,
    /// A parasite's victim.
    parasite_victim: Option<u64>,
    /// The gunner slot (CurrentWeaponNumber) of a `TurretCount>0` type,
    /// which Is_Armed and the weapon damage value read.
    current_weapon: Option<i32>,
    /// The weapon a Unit picks against a terrain object
    /// (`TechnoClass::What_Weapon_Should_I_Use @ 0x006F3330`), which its
    /// deploy state, gunner slot, transport, ammo, Gattling stage and
    /// mission decide.
    terrain_weapon: Option<i32>,
}

/// A mover's radio contacts as [`FootSearchKey`] compares them: a one-slot
/// list, which every object but a building with several docks has, inline,
/// and any other as a copy. Two keys are equal exactly when the two slot
/// lists are.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ContactsKey {
    One(Option<u64>),
    Slots(Contacts),
}

impl ContactsKey {
    fn of(contacts: &Contacts) -> Self {
        if contacts.capacity() == 1 {
            Self::One(contacts.slot(0))
        } else {
            Self::Slots(contacts.clone())
        }
    }
}

/// The destination a code-2 ladder searches toward: Walk's destination or
/// Drive/Ship's track destination, the null coordinate (0,0,0) without one.
/// No ladder tests it (Walk `0x0075B8A9..`, Drive `0x004B39D3`, Ship
/// `0x006A3022`), so a destination cleared earlier in the same call searches
/// cell (0,0), which Find_Path's precheck refuses (#1672).
pub(super) fn code2_ladder_destination(actor: &GameEntity) -> Option<DriveCoord> {
    let loco = actor.locomotor.as_ref()?;
    match loco.active_kind() {
        LocomotorKind::Walk | LocomotorKind::Mech => Some(
            loco.walk_destination()
                .unwrap_or(super::foot_coordinate::NULL_COORD),
        ),
        LocomotorKind::Drive | LocomotorKind::Ship => {
            Some(super::track_path::track_destination_or_null(actor))
        }
        _ => None,
    }
}

/// The destination a no-queue request searches toward: Walk's destination
/// or Drive/Ship's track destination.
fn no_queue_destination(actor: &GameEntity) -> Option<DriveCoord> {
    let loco = actor.locomotor.as_ref()?;
    match loco.active_kind() {
        LocomotorKind::Walk | LocomotorKind::Mech => loco.walk_destination(),
        LocomotorKind::Drive | LocomotorKind::Ship => super::track_path::track_destination(actor),
        _ => None,
    }
}

/// Whether `foot`'s `request` heads for the cell the Foot stands in: its
/// core search would start in its goal cell. Such a request never waits;
/// see the module docs.
fn heads_for_own_cell(
    foot: &GameEntity,
    request: WaitingRequest,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let destination = match request {
        WaitingRequest::Code2Ladder { .. } => code2_ladder_destination(foot),
        WaitingRequest::NoQueue
        | WaitingRequest::RetryRecursion
        | WaitingRequest::StraightReentry { .. } => no_queue_destination(foot),
    };
    destination.is_some_and(|destination| {
        let (start, goal) = super::movement_tick::core_search_cells(foot, destination, terrain);
        start == goal
    })
}

impl Simulation {
    /// Batch the path searches from now on; see the module docs.
    pub fn batch_path_searches(&mut self) {
        batch_path_searches(&mut self.path_batch)
    }
}

/// Batch the path searches from now on; see the module docs.
pub fn batch_path_searches(
    path_batch_slot: &mut Option<crate::sim::movement::path_batch::PathBatch>,
) {
    path_batch_slot.get_or_insert_with(PathBatch::default);
}

impl Simulation {
    /// Whether `id`'s `request` waits for the next frame's batch, as if its
    /// movement timer still ran. It does, and registers, when batching is
    /// on, the batch can search this map, `id` has no unclaimed answer this
    /// frame, and the request heads for a cell other than the Foot's own
    /// (see the module docs); otherwise it does not wait, and claims the
    /// unclaimed answer if there is one. A code-2 re-path the last pass left
    /// out registers at the urgency it had, and a no-queue request of a Foot
    /// whose recursion it left out registers as that recursion.
    pub(super) fn defer_path_search(
        path_batch: &mut Option<PathBatch>,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        overlay_grid: &Option<OverlayGrid>,
        entities: &EntityStore,
        id: u64,
        request: WaitingRequest,
    ) -> bool {
        defer_path_search_in(
            path_batch,
            resolved_terrain.as_ref(),
            overlay_grid.as_ref(),
            entities,
            id,
            request,
        )
    }
}

/// Narrow-component registration into `path_batch.pending` matching
/// [`Simulation::defer_path_search`], callable without `Simulation`.
pub(super) fn defer_path_search_in(
    path_batch: &mut Option<PathBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    entities: &EntityStore,
    id: u64,
    request: WaitingRequest,
) -> bool {
    if overlay_grid.is_none() || resolved_terrain.is_none() {
        return false;
    }
    let Some(batch) = path_batch.as_mut() else {
        return false;
    };
    if let Some(slot) = batch.ready.get_mut(&id)
        && !slot.claimed
    {
        slot.claimed = true;
        return false;
    }
    let foot = entities.get_in_hot_slot(id);
    if foot.is_some_and(|(_, foot)| heads_for_own_cell(foot, request, resolved_terrain)) {
        return false;
    }
    let slot = foot.map(|(slot, _)| slot);
    let request = batch.registered_request(slot, id, request);
    batch.register(slot, id, request);
    true
}

/// The first search pass precedes the driver's mission promotion. A
/// plain ground move queued on an idle guard has the same entry rules
/// as the move itself. Include that pending order when forming files
/// without changing mission timing or admitting a step.
pub(super) fn corridor_move(entities: &EntityStore, actor: &GameEntity) -> bool {
    let Some(mission) = entities.mission(actor.stable_id()) else {
        return false;
    };
    mission.effective().known() == Some(MissionType::Move)
        || (mission.current().known() == Some(MissionType::Guard)
            && mission.queued().known() == Some(MissionType::Move)
            && actor.category() == EntityCategory::Unit
            && matches!(actor.navigation.nav_com(), Some(NavTargetRef::Cell { .. }))
            && entities.attack_target_of(actor.stable_id()).is_none()
            && actor.navigation.nav_queue().is_empty()
            && actor
                .locomotor
                .as_ref()
                .is_some_and(|l| l.active_kind() == LocomotorKind::Drive))
}

impl PathBatch {
    pub(super) fn traffic_waits(&self) -> &super::parallel_pass::queued::TrafficWaits {
        &self.waits
    }

    pub(crate) fn traffic_waits_mut(&mut self) -> &mut super::parallel_pass::queued::TrafficWaits {
        &mut self.waits
    }

    /// A cell move is committed before the next live pass. Enrol a
    /// stationary driver in that pass instead of spending its first
    /// turn asking for a route. The ordinary budget, live search key,
    /// heading and cell checks still decide whether the route is used.
    pub(crate) fn prepare_move(
        &mut self,
        entities: &EntityStore,
        actor: &GameEntity,
        terrain: Option<&ResolvedTerrainGrid>,
        frame: u32,
        interner: &StringInterner,
        rules: &RuleSet,
    ) {
        let Some(loco) = actor.locomotor.as_ref() else {
            return;
        };
        if loco.active_kind() != LocomotorKind::Drive
            || entities.on_bridge(actor.stable_id())
            || actor.unit_follower().is_some()
            || !entities.is_live_on_map(actor.stable_id())
            || actor.active_tube().is_some()
            || actor.seldom.tether.partner().is_some()
            || !actor.navigation.nav_queue().is_empty()
        {
            return;
        }
        let Some(NavTargetRef::Cell { rx, ry }) = actor.navigation.nav_com() else {
            return;
        };
        let Some(dest) = no_queue_destination(actor) else {
            return;
        };
        let (start, goal) = super::movement_tick::core_search_cells(actor, dest, terrain);
        if start != goal && goal == (rx, ry) {
            // A redirect replaces the slot immediately, even when the
            // driver must finish a track before it can request a route.
            // That track's head still belongs to the previous order.
            let moving = actor.navigation.path_replay().first_direction().is_some()
                || loco
                    .track_progress(super::track_process::TrackFamily::Drive)
                    .is_some_and(|p| p.turn_index() >= 0);
            let start = if moving {
                (actor.position.rx(), actor.position.ry())
            } else {
                start
            };
            let distance = u32::from(start.0.abs_diff(rx).max(start.1.abs_diff(ry)));
            let window = crate::sim::components::FIND_PATH_WINDOW_WORDS as u32;
            if distance > window
                && let Some(obj) = interner.object_type(actor.type_ref(), rules)
                && !obj.is_train
            {
                let speed = crate::util::fixed_math::ra2_speed_to_leptons_per_frame(obj.speed);
                if speed > 0 {
                    let travel = (distance + 2 * window).max(4 * window);
                    let timeout = (travel * 256).div_ceil(speed as u32);
                    self.arrivals.insert(
                        actor.stable_id(),
                        formation_arrival::Arrival::new(actor.owner(), goal, frame, timeout),
                    );
                }
            }
            if !moving {
                let slot = entities.slot_of(actor.stable_id());
                self.register(slot, actor.stable_id(), WaitingRequest::NoQueue);
            }
        }
    }

    /// Queue `id`'s `request` for the next pass, with the slot its Foot holds
    /// now if the caller has it.
    fn register(&mut self, slot: Option<EntitySlot>, id: u64, request: WaitingRequest) {
        if slot.is_none() || self.pending_slots.len() != self.pending.len() {
            self.slot_validity.all_slotted = false;
            self.pending_slots
                .resize(self.pending.len(), path_schedule::NO_SLOT);
        }
        self.pending.push((id, request));
        self.pending_slots
            .push(slot.map_or(path_schedule::NO_SLOT, path_schedule::slot_number));
    }

    /// Pre-allocate capacity for a batch of pure-pass deferred path registrations.
    pub(super) fn reserve_pending(&mut self, extra: usize) {
        if extra > 0 {
            self.pending.reserve(extra);
            self.pending_slots.reserve(extra);
        }
    }

    /// The code-2 re-path `id`'s Foot waits with while the last pass holds
    /// it, unless the pass answered it.
    pub(super) fn held_request(&self, id: u64) -> Option<WaitingRequest> {
        self.held_request_with_slot_hint(None, id)
    }

    /// [`Self::held_request`] for a caller that has the Foot's slot, `hint`,
    /// which finds the held re-path without its id.
    pub(super) fn held_request_with_slot_hint(
        &self,
        hint: Option<EntitySlot>,
        id: u64,
    ) -> Option<WaitingRequest> {
        let urgency = self.dispatch.urgency(hint, id)?;
        if self.ready.get(&id).is_some_and(|answer| !answer.claimed) {
            return None;
        }
        Some(WaitingRequest::Code2Ladder { urgency })
    }

    /// The request `id`'s `request` registers as: a code-2 re-path the last
    /// pass left out keeps the urgency it had, and a no-queue request of a
    /// Foot whose recursion it left out registers as that recursion. Asking
    /// again with the answer gives the same answer. `hint` is the slot of
    /// `id`'s Foot, if the caller has it.
    fn registered_request(
        &self,
        hint: Option<EntitySlot>,
        id: u64,
        request: WaitingRequest,
    ) -> WaitingRequest {
        match request {
            WaitingRequest::Code2Ladder { .. } => self
                .dispatch
                .urgency(hint, id)
                .map_or(request, |urgency| WaitingRequest::Code2Ladder { urgency }),
            WaitingRequest::NoQueue => self
                .left_out_recursions
                .get(&id)
                .copied()
                .unwrap_or(request),
            _ => request,
        }
    }
}

/// Read-only check matching [`Simulation::defer_path_search`] for parallel
/// movement workers: the request registering `(id, request)` pushes to
/// `path_batch.pending`, or none when it would take a ready answer or run
/// inline instead. The serial commit pushes it with
/// [`register_deferred_path_search_at`]. `slot` is `entity`'s slot, if the
/// worker has it.
pub(super) fn deferred_path_request(
    path_batch: Option<&PathBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    entity: &GameEntity,
    slot: Option<EntitySlot>,
    id: u64,
    request: WaitingRequest,
) -> Option<WaitingRequest> {
    if overlay_grid.is_none() || resolved_terrain.is_none() {
        return None;
    }
    let batch = path_batch?;
    if batch.ready.get(&id).is_some_and(|answer| !answer.claimed) {
        return None;
    }
    (!heads_for_own_cell(entity, request, resolved_terrain))
        .then(|| batch.registered_request(slot, id, request))
}

/// Like [`deferred_path_request`], for a follow-up request made by a Foot in
/// the same tick after claiming its ready batched route (so the ready slot is
/// about to be marked claimed).
pub(super) fn deferred_path_request_after_claim(
    path_batch: Option<&PathBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    entity: &GameEntity,
    slot: Option<EntitySlot>,
    id: u64,
    request: WaitingRequest,
) -> Option<WaitingRequest> {
    if overlay_grid.is_none() || resolved_terrain.is_none() {
        return None;
    }
    let batch = path_batch?;
    (!heads_for_own_cell(entity, request, resolved_terrain))
        .then(|| batch.registered_request(slot, id, request))
}

/// Push a request [`deferred_path_request`] answered, as
/// [`defer_path_search_in`] would have, with `slot`, the slot of `id`'s
/// Foot. The answer still holds: ready answers are added, unclaimed, only
/// when the pass starts and are then only claimed (by their own Foot's
/// registration), so a Foot the worker found without an unclaimed answer
/// still has none; the left-out maps change only when the pass starts; and
/// nothing a commit writes before the push is read by
/// [`heads_for_own_cell`].
pub(super) fn register_deferred_path_search_at(
    path_batch: &mut Option<PathBatch>,
    slot: EntitySlot,
    id: u64,
    request: WaitingRequest,
) {
    if let Some(batch) = path_batch.as_mut() {
        batch.register(Some(slot), id, request);
    }
}

/// [`register_deferred_path_search_at`] without the slot, which the pass
/// then finds.
#[cfg(all(test, tests_sim_movement))]
pub(super) fn register_deferred_path_search(
    path_batch: &mut Option<PathBatch>,
    id: u64,
    request: WaitingRequest,
) {
    if let Some(batch) = path_batch.as_mut() {
        batch.register(None, id, request);
    }
}

/// The recursion whose answer `id`'s next request this frame takes, if
/// the pass answered one: that request resumes as the recursion runs.
pub(super) fn answered_recursion(
    path_batch: Option<&crate::sim::movement::path_batch::PathBatch>,
    id: u64,
) -> Option<WaitingRequest> {
    path_batch?
        .ready
        .get(&id)
        .filter(|slot| !slot.claimed && slot.request.is_recursion())
        .map(|slot| slot.request)
}

/// The urgency `id`'s code-2 ladder searches at, given `now`, the
/// urgency it asks this frame: the urgency of the re-path this pass
/// answered, if it answered one; see the module docs.
pub(super) fn batched_code2_urgency(
    path_batch: Option<&crate::sim::movement::path_batch::PathBatch>,
    id: u64,
    now: u8,
) -> u8 {
    match path_batch
        .and_then(|batch| batch.ready.get(&id))
        .map(|slot| slot.request)
    {
        Some(WaitingRequest::Code2Ladder { urgency }) => urgency,
        _ => now,
    }
}

/// The batched answer for `request`'s core search toward `goal`, if one
/// was computed for this request.
pub(super) fn take_batched_search(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    path_batch_slot: &mut Option<crate::sim::movement::path_batch::PathBatch>,
    terrain: Option<&ResolvedTerrainGrid>,
    request: &FootPathRequest,
    goal: DriveCoord,
    rules: &RuleSet,
) -> Option<Result<Vec<i32>, MovePathFailure>> {
    // Only ordinary zero-prefix requests register with the batch. A
    // train extending its last queued step has a different search origin.
    if request.retain_head {
        return None;
    }
    let id = request.entity_id;
    if !path_batch_slot
        .as_ref()?
        .ready
        .get(&id)
        .is_some_and(|slot| slot.answer.is_some())
    {
        return None;
    }
    let key = foot_search_key(
        playfield_bounds,
        entities,
        interner,
        session,
        teams,
        terrain,
        request,
        goal,
        rules,
    )?;
    let batch = path_batch_slot.as_mut()?;
    let slot = batch.ready.get_mut(&id)?;
    if slot.answer.as_ref()?.key != key {
        return None;
    }
    let answer = slot.answer.take()?;
    #[cfg(any(test, feature = "test-support"))]
    {
        batch.used[slot.request.kind()] += 1;
    }
    Some(answer.found)
}

/// Read-only check for parallel movement workers: if `request`'s Foot has an
/// unclaimed ready batched route (`Ok(directions)`, non-empty) whose search key
/// still matches the live world toward `goal`, returns `(waiting_request, directions)`.
pub(super) fn peek_ready_batched_route<'a>(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    path_batch: Option<&'a PathBatch>,
    terrain: Option<&ResolvedTerrainGrid>,
    request: &FootPathRequest,
    goal: DriveCoord,
    rules: &RuleSet,
) -> Option<(WaitingRequest, &'a [i32])> {
    if request.retain_head {
        return None;
    }
    let batch = path_batch?;
    let slot = batch.ready.get(&request.entity_id)?;
    if slot.claimed {
        return None;
    }
    let answer = slot.answer.as_ref()?;
    let Ok(directions) = answer.found.as_ref() else {
        return None;
    };
    if directions.is_empty() {
        return None;
    }
    let key = foot_search_key(
        playfield_bounds,
        entities,
        interner,
        session,
        teams,
        terrain,
        request,
        goal,
        rules,
    )?;
    (answer.key == key).then_some((slot.request, directions.as_slice()))
}

/// Deterministically claim and take the ready batched route verified by
/// [`peek_ready_batched_route`].
pub(super) fn claim_and_take_ready_batched_route(
    path_batch: &mut Option<PathBatch>,
    id: u64,
) -> Option<Vec<i32>> {
    let batch = path_batch.as_mut()?;
    let slot = batch.ready.get_mut(&id)?;
    if slot.claimed {
        return None;
    }
    slot.claimed = true;
    let answer = slot.answer.take()?;
    #[cfg(any(test, feature = "test-support"))]
    {
        batch.used[slot.request.kind()] += 1;
    }
    answer.found.ok()
}

/// Frozen service order. Scheduling may overlap map preparation, while
/// publication of results is always in this order on the simulation thread.
pub(crate) struct PathTurn {
    started: Instant,
    selection: path_schedule::Turn,
    /// Entity slot for each entry in `selection.requests`, if known.
    request_slots: Vec<u32>,
    /// Pre-collected `FreshFacts` for the fresh lane (empty in synthetic tests).
    fresh: Vec<FreshFacts>,
}

#[derive(Default)]
pub(crate) struct PathAnswers {
    turns: Vec<Turn>,
    expanded: u64,
    repaths_made: [u64; 2],
    largest_search: u64,
    /// The partial routes and hand-backs among `turns`, for the stats.
    limits: LimitCounts,
}

impl PathAnswers {
    /// Capping an urgency-2 re-path restarts its mover's blockage timer.
    /// This is the only result that writes an actor before the first AI
    /// visit.
    pub(crate) fn restarting(&self, turn: &PathTurn) -> impl Iterator<Item = u64> {
        turn.selection
            .requests
            .iter()
            .zip(&self.turns)
            .filter_map(|(&(id, _), result)| {
                matches!(result, Turn::Capped { restart: true }).then_some(id)
            })
    }
}

/// Finish corridor changes before scheduling requests and rebuilding the
/// read-only map in parallel. The two jobs have disjoint write sets.
#[allow(clippy::too_many_arguments)]
fn prepare_path_turn(
    playfield_bounds: Option<PlayfieldBounds>,
    frame: u32,
    paths: &mut Option<PathBatch>,
    entities: &mut EntityStore,
    occupancy: &mut OccupancyGrid,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    movement_pass_cache: &mut super::movement_tick::MovementPassCache,
    approach_threat_memos: &mut super::ApproachThreatMemoCache,
    map: &crate::sim::world::WorldMap,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &Houses,
    teams: &dyn TeamRoster,
    rules: &RuleSet,
) -> Option<PathTurn> {
    let batch = paths.as_mut()?;
    let started = Instant::now();
    batch.ready.clear();
    batch.pace_orders(
        entities,
        interner,
        houses,
        map.path_grid.as_deref(),
        frame,
        rules,
    );
    if !batch.files.is_empty() {
        let grid = map.path_grid.as_deref();
        batch.files.retain(|&id, entry| {
            if !rules.general.astar_corridor {
                return false;
            }
            if entry.active(entities, id, grid, frame) {
                return true;
            }
            if let Some(grid) = grid
                && let Some(actor) = entities.get(id)
                && let Some(keep) = entry.reroute_after(entities, actor, grid)
                && let Some(actor) = entities.get_mut(id)
            {
                // The track already in motion and the order survive.
                // End only the pending queue before the closed lane.
                let queue = actor.navigation.path_replay_mut();
                queue.terminate_at(usize::from(queue.cursor()) + keep);
            }
            false
        });
    }
    #[cfg(any(test, feature = "test-support"))]
    batch.answered.clear();
    let mut selection = None;
    let has_requests = !batch.pending.is_empty();
    let split = batch.pending.len() >= 1024;
    // Skip re-verifying all waiting slots when every registration carried a
    // live slot and `EntityStore` has not compacted or shifted slots since the
    // previous pass.
    let layout_version = entities.slot_layout_version();
    let slots_current = batch.slot_validity.version == Some(layout_version)
        && batch.slot_validity.all_slotted
        && batch.pending_slots.len() == batch.pending.len();
    if !slots_current {
        path_schedule::locate(
            &batch.pending,
            &mut batch.pending_slots,
            entities.slot_ids(),
        );
    } else {
        debug_assert!(
            batch
                .pending
                .iter()
                .zip(&batch.pending_slots)
                .all(|(&(id, _), &slot)| entities.slot_ids().get(slot as usize) == Some(&id)),
            "cached pending_slots diverged from EntityStore while slot_layout_version was unchanged"
        );
    }
    let mut dispatch = || {
        selection = Some(batch.dispatch.take(
            &mut batch.pending,
            &mut batch.pending_slots,
            &mut batch.next_repath,
            &mut batch.next_turn,
            &mut batch.left_out_recursions,
            SEARCHES_PER_PASS,
        ));
    };
    let terrain = map.resolved_terrain.as_ref();
    let overlays = map.overlay_grid.as_ref();
    let grid = map.path_grid.as_deref();
    if let (true, Some(grid), Some(terrain), Some(overlays)) =
        (has_requests, grid, terrain, overlays)
    {
        let mut sync_map = || {
            movement_pass_cache.blocker_plane(
                entities,
                grid,
                Some(terrain),
                terrain_objects,
                Some(overlays),
                interner,
                rules,
            );
            batch.entry_facts.sync_for_pass(
                entities,
                occupancy,
                raw_cell_occupation,
                terrain_objects,
                terrain,
                Some(overlays),
                playfield_bounds,
                frame,
                rules,
            );
            batch.entry_facts.reset_chains(terrain.cells().len());
        };
        if split {
            crate::sim::parallel::alongside(dispatch, sync_map);
        } else {
            dispatch();
            sync_map();
        }
    } else {
        dispatch();
    }
    batch.slot_validity = SlotValidity {
        version: Some(entities.slot_layout_version()),
        all_slotted: true,
    };
    let (selection, request_slots) = selection.expect("path scheduling ran");
    if !has_requests {
        batch.stats.finish(
            started.elapsed(),
            0,
            0,
            0,
            LimitCounts::default(),
            0,
            [0; 2],
            0,
        );
        return None;
    }
    let mut work = PathTurn {
        started,
        selection,
        request_slots,
        fresh: Vec::new(),
    };
    if grid.is_none() || terrain.is_none() || overlays.is_none() {
        commit_path_turn(
            batch,
            entities,
            interner,
            grid,
            frame,
            rules,
            work,
            PathAnswers::default(),
        );
        return None;
    }
    let turn = &work.selection.requests;
    let fresh_start = work.selection.repaths[0] + work.selection.repaths[1];
    work.fresh = Vec::with_capacity(turn.len().saturating_sub(fresh_start));
    // Single pass over selected requests: collect active threat memo keys and
    // precompute `FreshFacts` for the fresh lane using cached slot indices.
    let zones = map.zone_grid.as_ref();
    let mut memo_keys = Vec::new();
    for (index, &(id, _)) in turn.iter().enumerate() {
        let slot_raw = work
            .request_slots
            .get(index)
            .copied()
            .unwrap_or(path_schedule::NO_SLOT);
        let actor = if slot_raw != path_schedule::NO_SLOT
            && let Some((slot, live_id)) = entities.live_slot_at(slot_raw as usize)
            && live_id == id
        {
            entities.get_slot(slot)
        } else {
            entities.get(id)
        };
        if index >= fresh_start {
            let facts = actor.map_or_else(FreshFacts::default, |foot| {
                let trip = no_queue_destination(foot).map_or(0, |destination| {
                    let goal = ((destination.x / 256) as u16, (destination.y / 256) as u16);
                    let (x, y) = (foot.position.rx(), foot.position.ry());
                    x.abs_diff(goal.0).max(y.abs_diff(goal.1))
                });
                FreshFacts {
                    trip,
                    leads: foot.unit_follower().is_some(),
                }
            });
            work.fresh.push(facts);
        }
        if zones.is_some()
            && let Some(actor) = actor
        {
            let coeff = actor
                .navigation
                .path_threat_coefficient_for_team(teams.member_avoids_threats(id));
            if crate::sim::pathfinding::zone_hierarchy::is_active_threat_coefficient(coeff) {
                let owner = actor.owner();
                let threat_gen = houses
                    .get(&owner)
                    .map_or(0, |h| h.spatial_threat_generation());
                let mz = actor
                    .locomotor
                    .as_ref()
                    .map_or(MovementZone::Normal, |l| l.movement_zone());
                let key = (owner, threat_gen, mz, coeff.bits());
                if !memo_keys.contains(&key) {
                    memo_keys.push(key);
                }
            }
        }
    }
    if let Some(zones) = zones {
        approach_threat_memos.prepare_keys(zones.hierarchy_generation(), memo_keys);
    }
    Some(work)
}

/// The only writer of search results and path budgets. A denied re-path
/// keeps its pending urgency until it receives a later turn.
#[allow(clippy::too_many_arguments)]
fn commit_path_turn(
    batch: &mut PathBatch,
    entities: &mut EntityStore,
    interner: &StringInterner,
    grid: Option<&PathGrid>,
    frame: u32,
    rules: &RuleSet,
    work: PathTurn,
    answers: PathAnswers,
) {
    let PathTurn {
        started,
        selection,
        request_slots,
        ..
    } = work;
    let path_schedule::Turn {
        requests: turn,
        waiting,
        ..
    } = selection;
    let PathAnswers {
        turns,
        expanded,
        repaths_made,
        largest_search,
        mut limits,
    } = answers;
    let searched = turn.len();
    let mut turns = turns.into_iter();
    let mut cut = [false; LANES];
    for (index, (id, request)) in turn.into_iter().enumerate() {
        let result = turns.next().unwrap_or(Turn::Searched(None));
        if !matches!(result, Turn::OverBudget)
            && let Some(lane) = request.repath_turn()
        {
            let slot_hint = request_slots
                .get(index)
                .copied()
                .unwrap_or(path_schedule::NO_SLOT);
            batch.dispatch.release(slot_hint, id, lane);
        }
        match result {
            Turn::Searched(answer) => {
                if request == WaitingRequest::NoQueue
                    && let Some(route) = &answer
                    && let Some(files) = route.files
                    && route.found.as_ref().is_ok_and(|steps| !steps.is_empty())
                    && let Some(entry) =
                        vehicle_files::Entry::new(files, &route.key, frame, interner, rules)
                    && entry.active(entities, id, grid, frame)
                {
                    batch.arrivals.entry(id).or_insert_with(|| entry.arrival());
                    batch.files.entry(id).or_insert(entry);
                }
                let slot = ReadySlot {
                    claimed: false,
                    request,
                    answer,
                };
                batch.ready.insert(id, slot);
            }
            // No slot: the Foot's requests register again at the urgency
            // its ladder asks then. After an urgency-2 re-path its blockage
            // timer starts again, so for BlockagePathDelay frames its
            // ladder asks urgency 1; see the module docs.
            Turn::Capped { restart } => {
                limits.capped += 1;
                if restart && let Some(foot) = entities.get_mut(id) {
                    foot.navigation
                        .path_runtime_mut()
                        .start_blocked(frame, rules.general.blockage_path_delay_ticks);
                }
            }
            // No slot: the Foot's requests this frame register again, a
            // re-path still at its urgency and a recursion still as that
            // recursion, and the first the budget cuts starts its lane's
            // turn at the next pass.
            Turn::OverBudget => {
                if request.is_recursion() {
                    batch.left_out_recursions.insert(id, request);
                }
                let repath = request.repath_turn();
                if !std::mem::replace(&mut cut[repath.unwrap_or(FRESH)], true) {
                    match repath {
                        Some(index) => batch.next_repath[index] = id,
                        None => batch.next_turn = id,
                    }
                }
            }
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    {
        batch.answered = batch.ready.keys().copied().collect();
        batch.answered.sort_unstable();
    }
    let answered = batch.ready.len();
    batch.stats.finish(
        started.elapsed(),
        waiting,
        searched,
        answered,
        limits,
        expanded,
        repaths_made,
        largest_search,
    );
}

impl Simulation {
    pub(crate) fn prepare_path_turn(&mut self, rules: &RuleSet) -> Option<PathTurn> {
        prepare_path_turn(
            self.playfield_bounds(),
            self.session.binary_frame(),
            &mut self.path_batch,
            &mut self.substrate.entities,
            &mut self.substrate.occupancy,
            &mut self.substrate.raw_cell_occupation,
            &mut self.movement_pass_cache,
            &mut self.approach_threat_memos,
            &self.map,
            &self.interner,
            &self.terrain_objects,
            &self.houses,
            &*self.team_script_vm,
            rules,
        )
    }

    pub(crate) fn commit_path_turn(
        &mut self,
        rules: &RuleSet,
        work: PathTurn,
        answers: PathAnswers,
    ) {
        commit_path_turn(
            self.path_batch.as_mut().expect("batching is on"),
            &mut self.substrate.entities,
            &self.interner,
            self.map.path_grid.as_deref(),
            self.session.binary_frame(),
            rules,
            work,
            answers,
        )
    }

    /// What the latest path batch pass did: its own counts and durations.
    /// `None` while the simulation searches serially, since then no pass runs.
    pub fn path_batch_stats(&self) -> Option<PathBatchStats> {
        path_batch_stats(self.path_batch.as_ref())
    }
}

/// What the latest path batch pass did: its own counts and durations.
/// `None` while the simulation searches serially, since then no pass runs.
pub fn path_batch_stats(
    path_batch: Option<&crate::sim::movement::path_batch::PathBatch>,
) -> Option<PathBatchStats> {
    Some(path_batch?.stats.stats())
}

/// A read-only view of movement decisions for the replay inspector.
/// No events are stored or collected during a normal match.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MovementWait {
    Merge,
    EmptyPath,
    Traffic { urgency: u8 },
    RefusedStep,
    Reentry,
}

impl Simulation {
    /// The last request of each waiting unit wins at the next search pass.
    /// Report a scheduled merge hold only while the original order is live.
    pub fn movement_waits(&self) -> impl Iterator<Item = (u64, MovementWait)> + '_ {
        self.path_batch.iter().flat_map(|batch| {
            let merging = batch.files.keys().copied().filter_map(|id| {
                let actor = self.substrate.entities.get(id)?;
                batch
                    .file_waiting(&self.substrate.entities, actor, self.session.binary_frame())
                    .then_some((id, MovementWait::Merge))
            });
            merging.chain(batch.pending.iter().map(|&(id, request)| {
                let reason = match request {
                    WaitingRequest::NoQueue => MovementWait::EmptyPath,
                    WaitingRequest::Code2Ladder { urgency } => MovementWait::Traffic { urgency },
                    WaitingRequest::RetryRecursion => MovementWait::RefusedStep,
                    WaitingRequest::StraightReentry { .. } => MovementWait::Reentry,
                };
                (id, reason)
            }))
        })
    }

    /// Actor ids whose requests are waiting for the next live object pass.
    /// A Foot can register more than once in a pass; callers needing a set
    /// deduplicate this read-only projection of the existing pending queue.
    pub fn pending_path_search_actor_ids(&self) -> impl Iterator<Item = u64> + '_ {
        pending_path_search_actor_ids(&self.path_batch)
    }
}

/// Actor ids whose requests are waiting for the next live object pass.
/// A Foot can register more than once in a pass; callers needing a set
/// deduplicate this read-only projection of the existing pending queue.
pub fn pending_path_search_actor_ids(
    path_batch_slot: &Option<crate::sim::movement::path_batch::PathBatch>,
) -> impl Iterator<Item = u64> + '_ {
    path_batch_slot
        .iter()
        .flat_map(|batch| batch.pending.iter().map(|&(id, _)| id))
}

/// Reconcile the batch's entry-fact tables ([`EntryFacts`]) incrementally
/// against mutations since the last batch or search, invalidating only
/// modified cells, touched entities, and (on frame advance) frame-sensitive
/// blockers. `chains` resets the code-2 chains, which only a batch's searches
/// share ([`EntryFacts::code2_chain`]). Nothing while batching is off.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_entry_facts(
    entities: &mut EntityStore,
    occupancy: &mut crate::sim::occupancy::OccupancyGrid,
    raw_occupation: &mut crate::sim::occupancy::RawCellOccupationGrid,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    path_batch_slot: &mut Option<crate::sim::movement::path_batch::PathBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    binary_frame: u32,
    rules: &RuleSet,
    chains: bool,
) {
    let (Some(terrain), Some(batch)) = (resolved_terrain, path_batch_slot.as_mut()) else {
        return;
    };
    batch.entry_facts.sync_for_pass(
        entities,
        occupancy,
        raw_occupation,
        terrain_objects,
        terrain,
        overlays,
        playfield_bounds,
        binary_frame,
        rules,
    );
    if chains {
        batch.entry_facts.reset_chains(terrain.cells().len());
    }
}

/// The tables a core search keeps its entry facts in, emptied by
/// [`Self::empty_entry_facts`] since the world last changed; `None`
/// while batching is off.
pub(crate) fn entry_facts(
    path_batch_slot: &Option<crate::sim::movement::path_batch::PathBatch>,
) -> Option<&EntryFacts> {
    Some(&path_batch_slot.as_ref()?.entry_facts)
}

/// The end of the live object pass: its answers expire.
pub(crate) fn finish_batched_path_searches(
    path_batch_slot: &mut Option<crate::sim::movement::path_batch::PathBatch>,
) {
    if let Some(batch) = path_batch_slot.as_mut() {
        batch.ready.clear();
    }
}

/// The immutable projection shared by every search in one pass. Each
/// job reads this projection and its own request. It cannot reach the
/// answer table, the request queue, or any of the random streams.
pub(crate) struct SearchInputs<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &'a OccupancyGrid,
    raw_occupation: &'a RawCellOccupationGrid,
    entities: &'a EntityStore,
    slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    interner: &'a StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    debug_tools: &'a DebugTools,
    fog: &'a FogState,
    alliances: &'a HouseAlliances,
    teams: &'a dyn TeamRoster,
    houses: &'a Houses,
    zone_grid: Option<&'a ZoneGrid>,
    terrain: Option<&'a ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    ares_firestorm: &'a FirestormHouses,
    rules: &'a RuleSet,
    grid: &'a PathGrid,
    counts: &'a BlockerNeighborCounts,
    facts: Option<&'a EntryFacts>,
    threat_memos: &'a super::ApproachThreatMemoCache,
}

#[allow(clippy::too_many_arguments)]
fn search_inputs<'a>(
    objects: &'a crate::sim::world::ObjectSubstrate,
    map: &'a crate::sim::world::WorldMap,
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    interner: &'a StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    debug_tools: &'a DebugTools,
    fog: &'a FogState,
    alliances: &'a HouseAlliances,
    teams: &'a dyn TeamRoster,
    houses: &'a Houses,
    ares_firestorm: &'a FirestormHouses,
    rules: &'a RuleSet,
    cache: &'a crate::sim::movement::movement_tick::MovementPassCache,
    facts: Option<&'a EntryFacts>,
    threat_memos: &'a super::ApproachThreatMemoCache,
) -> SearchInputs<'a> {
    SearchInputs {
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy: &objects.occupancy,
        raw_occupation: &objects.raw_cell_occupation,
        entities: &objects.entities,
        slave_managers: &objects.slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        zone_grid: map.zone_grid.as_ref(),
        terrain: map.resolved_terrain.as_ref(),
        overlays: map.overlay_grid.as_ref(),
        ares_firestorm,
        rules,
        grid: map.path_grid.as_deref().expect("prepared path grid"),
        counts: cache.current_blocker_plane(),
        facts,
        threat_memos,
    }
}

impl Simulation {
    pub(crate) fn search_inputs<'a>(
        &'a self,
        rules: &'a RuleSet,
        facts: Option<&'a EntryFacts>,
    ) -> SearchInputs<'a> {
        search_inputs(
            &self.substrate,
            &self.map,
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            &self.ares_firestorm,
            rules,
            &self.movement_pass_cache,
            facts,
            &self.approach_threat_memos,
        )
    }

    #[cfg(all(test, tests_sim_movement))]
    fn run_path_turn<B: Send>(
        &self,
        work: &PathTurn,
        rules: &RuleSet,
        bounds: RepathBounds,
        (beside_len, beside): (usize, impl Fn(usize) -> Option<B> + Sync),
    ) -> (PathAnswers, Vec<B>) {
        let rng =
            crate::sim::world::rng_state(&self.scenario_rng, &self.main_rng, &self.mapgen_rng);
        let mut slots: Vec<(usize, Option<B>)> = (0..beside_len).map(|i| (i, None)).collect();
        let answers = self
            .search_inputs(rules, entry_facts(&self.path_batch))
            .run_path_turn(self.path_batch.as_ref(), work, bounds, &mut slots, |slot| {
                slot.1 = beside(slot.0);
            });
        assert_eq!(
            rng,
            crate::sim::world::rng_state(&self.scenario_rng, &self.main_rng, &self.mapgen_rng)
        );
        (answers, slots.into_iter().filter_map(|(_, v)| v).collect())
    }
}

impl SearchInputs<'_> {
    /// Give the path executor only a read-only search and an independent
    /// stream of in-place actor work. Neither the executor nor its workers can
    /// apply results or advance the world's random streams.
    pub(crate) fn run_path_turn<B: Send>(
        &self,
        batch: Option<&PathBatch>,
        work: &PathTurn,
        bounds: RepathBounds,
        beside_out: &mut [B],
        beside: impl Fn(&mut B) + Sync,
    ) -> PathAnswers {
        let reads = self;
        let dummy = reads
            .terrain
            .expect("prepared path terrain")
            .shared_cell_dummy();
        let requests = &work.selection.requests;
        let [urgent, normal] = work.selection.repaths;
        let fresh_len = requests.len().saturating_sub(urgent + normal);
        let fallback_fresh;
        let fresh: &[FreshFacts] = if work.fresh.len() == fresh_len {
            &work.fresh
        } else {
            fallback_fresh = requests[urgent + normal..]
                .iter()
                .map(|&(id, _)| FreshFacts::of(reads.entities, id))
                .collect::<Vec<_>>();
            &fallback_fresh
        };
        execute_searches_in_place(
            requests,
            work.selection.repaths,
            fresh,
            bounds,
            |id, request, keep_searching| {
                let group = GroupRoute::for_unit(batch, id);
                dummy.detached(|| batched_search(reads, id, request, group, keep_searching))
            },
            beside_out,
            beside,
        )
    }
}

#[cfg(all(test, tests_sim_movement))]
fn execute_searches<B: Send>(
    turn: &[(u64, WaitingRequest)],
    repaths: [usize; 2],
    fresh: &[FreshFacts],
    bounds: RepathBounds,
    search_path: impl Fn(u64, WaitingRequest, Option<&dyn Fn(u32) -> bool>) -> Option<BatchedSearch>
    + Sync,
    (beside_len, beside): (usize, impl Fn(usize) -> Option<B> + Sync),
) -> (PathAnswers, Vec<B>) {
    let mut slots: Vec<(usize, Option<B>)> = (0..beside_len).map(|i| (i, None)).collect();
    let answers = execute_searches_in_place(
        turn,
        repaths,
        fresh,
        bounds,
        search_path,
        &mut slots,
        |slot| slot.1 = beside(slot.0),
    );
    (answers, slots.into_iter().filter_map(|(_, v)| v).collect())
}

/// Keep long detours and independent scans in flight together. Each
/// worker writes its own pre-allocated output slot. Only the ordered prefix
/// sets the cut. `fresh` holds the facts of the turn's fresh requests, in turn
/// order.
fn execute_searches_in_place<B: Send>(
    turn: &[(u64, WaitingRequest)],
    repaths: [usize; 2],
    fresh: &[FreshFacts],
    bounds: RepathBounds,
    search_path: impl Fn(u64, WaitingRequest, Option<&dyn Fn(u32) -> bool>) -> Option<BatchedSearch>
    + Sync,
    beside_out: &mut [B],
    beside: impl Fn(&mut B) + Sync,
) -> PathAnswers {
    // Where each lane starts in the turn, then where the last one ends.
    let starts = [0, repaths[0], repaths[0] + repaths[1], turn.len()];
    let lane_of = |index: usize| starts[1..LANES].iter().filter(|&&at| at <= index).count();
    // A search depends only on its own request and the snapshot. `made`
    // holds each search's expansions so far, which it publishes as it
    // searches: one whose predecessors in its lane reach the budget falls
    // past the cut below whatever it makes, so it does not start, or
    // stops. One that reaches its limit stops there, at an ask its own
    // expansions decide. No search runs other pool work on its thread,
    // which would count there.
    let made: Vec<AtomicU64> = (0..turn.len()).map(|_| AtomicU64::new(0)).collect();
    let search_one = |index: usize, &(id, request): &(u64, WaitingRequest)| {
        let lane = lane_of(index);
        debug_assert_eq!(request.repath_turn().unwrap_or(FRESH), lane);
        let start = starts[lane];
        let leads = lane == FRESH && fresh.get(index - start).is_some_and(|facts| facts.leads);
        let (limit, budget) = (
            bounds.limit(lane, leads),
            bounds.budget(lane, index - start),
        );
        if past_cut(&made[start..index], budget) {
            return None;
        }
        let base = search_steps();
        let end = Cell::new(SearchEnd::Done);
        let keep_searching: &dyn Fn(u32) -> bool = &|expanded| {
            let made_so_far = search_steps() - base + u64::from(expanded);
            made[index].store(made_so_far, Ordering::Relaxed);
            if past_cut(&made[start..index], budget) {
                end.set(SearchEnd::PastCut);
            } else if made_so_far >= limit {
                end.set(SearchEnd::AtLimit);
            }
            end.get() == SearchEnd::Done
        };
        // A search that neither a limit nor a cut can stop runs as the
        // Foot's own does.
        let bounded = limit != u64::MAX || budget != u64::MAX;
        let answer = search_path(id, request, bounded.then_some(keep_searching));
        let steps = search_steps() - base;
        made[index].store(steps, Ordering::Relaxed);
        Some((answer, steps, end.get()))
    };
    let trips: Vec<u16> = fresh.iter().map(|facts| facts.trip).collect();
    let order = search_order(turn.len(), repaths, &trips, bounds.fresh_floor);
    let mut searched = crate::sim::parallel::map_in_order_then_for_each_mut(
        &order,
        |_, &index| search_one(index, &turn[index]),
        beside_out,
        beside,
    );
    let mut result_index = vec![0; turn.len()];
    for (result, &index) in order.iter().enumerate() {
        result_index[index] = result;
    }
    // Expansions the pass actually made, counted before the cut drops the
    // answers past the budget: that work was still done.
    let expanded: u64 = searched.iter().flatten().map(|entry| entry.1).sum();
    let largest = searched.iter().flatten().map(|entry| entry.1).max();
    // Each lane's cut, which depends on its searches' expansions alone: in
    // turn order a search is answered while the ones before it stay under
    // the budget, and one within the fresh floor always is.
    let mut lanes_made = [0; LANES];
    for (lane, lane_made) in lanes_made.iter_mut().enumerate() {
        let (start, end) = (starts[lane], starts[lane + 1]);
        *lane_made = made[start..end]
            .iter()
            .map(|made| made.load(Ordering::Relaxed))
            .sum();
        let mut steps = 0;
        for (position, &index) in result_index[start..end].iter().enumerate() {
            let searched = &mut searched[index];
            if steps < bounds.budget(lane, position) {
                let &(_, made, how) = searched
                    .as_ref()
                    .expect("a search before the cut was searched");
                assert_ne!(
                    how,
                    SearchEnd::PastCut,
                    "a search before the cut searched to its end or its limit"
                );
                steps += made;
            } else {
                *searched = None;
            }
        }
    }
    // A search stopped at its limit with a route answers with it. Without
    // one, a re-path ends with no answer, and a fresh request is left to
    // its Foot's own search, which nothing limits.
    let mut limits = LimitCounts::default();
    let turns = result_index
        .into_iter()
        .enumerate()
        .map(|(index, result)| match searched[result].take() {
            None => Turn::OverBudget,
            Some((Some(answer), _, SearchEnd::AtLimit)) => {
                limits.partial += 1;
                Turn::Searched(Some(answer))
            }
            Some((None, _, SearchEnd::AtLimit)) => match lane_of(index) {
                FRESH => {
                    limits.handed_back += 1;
                    Turn::Searched(None)
                }
                lane => Turn::Capped { restart: lane == 0 },
            },
            Some((answer, ..)) => Turn::Searched(answer),
        })
        .collect();
    PathAnswers {
        turns,
        expanded,
        repaths_made: [lanes_made[0], lanes_made[1]],
        largest_search: largest.unwrap_or(0),
        limits,
    }
}

/// `id`'s search as its `request`'s path request would run it now, without
/// effects, toward the redirect's cell if the request redirects, reading
/// the batch's kept entry `facts`; `None` when it has nothing to answer,
/// leaves the redirect to the Foot or `keep_searching` stopped it with no
/// route. `keep_searching` bounds a redirect's search as any other, so
/// every expansion counts toward the request's limit and its lane's budget.
fn batched_search(
    reads: &SearchInputs<'_>,
    id: u64,
    request: WaitingRequest,
    group: GroupRoute,
    keep_searching: Option<&dyn Fn(u32) -> bool>,
) -> Option<BatchedSearch> {
    let &SearchInputs {
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        zone_grid,
        terrain,
        overlays,
        ares_firestorm,
        rules,
        grid,
        counts,
        facts,
        threat_memos,
    } = reads;
    let path_grid = Some(grid);
    let request = match request {
        WaitingRequest::Code2Ladder { urgency } => {
            code2_ladder_request(playfield_bounds, entities, id, urgency)?
        }
        WaitingRequest::NoQueue
        | WaitingRequest::RetryRecursion
        | WaitingRequest::StraightReentry { .. } => {
            no_queue_request(playfield_bounds, entities, id)?
        }
    };
    let answer = find_path_target_answer(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        zone_grid,
        terrain,
        overlays,
        ares_firestorm,
        id,
        request.destination,
        rules,
    )
    .ok()??;
    let redirect = find_path_redirect(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        session.binary_frame(),
        id,
        request.destination,
        answer,
        rules,
    )
    .ok()?;
    // Resolve the actor's storage slot once and reuse it for both the
    // redirect-reads check and the threat-memo owner lookup below.
    let (actor_slot, actor) = entities.get_in_hot_slot(id)?;
    // A redirect's search heads for the redirect's cell, with the NavCom the
    // redirect installs; see the module docs for the ones left to the Foot.
    let goal = match redirect {
        None => request.destination,
        Some((0, 0)) => return None,
        Some(_)
            if search_reads(actor, entities.mission_at(actor_slot), interner, rules)?.nav_com =>
        {
            return None;
        }
        Some(near) => DriveCoord::from(cell_center(near.into(), 0)),
    };
    let threat_memo = zone_grid.and_then(|zones| {
        let coeff = actor
            .navigation
            .path_threat_coefficient_for_team(teams.member_avoids_threats(id));
        if !crate::sim::pathfinding::zone_hierarchy::is_active_threat_coefficient(coeff) {
            return None;
        }
        let owner = actor.owner();
        let threat_gen = houses
            .get(&owner)
            .map_or(0, |h| h.spatial_threat_generation());
        let key = (
            owner,
            threat_gen,
            request.snapshot().movement_zone,
            coeff.bits(),
        );
        threat_memos.get_prepared(zones.hierarchy_generation(), &key)
    });
    let (found, read_own_cell, files) = foot_core_search(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        zone_grid,
        terrain,
        overlays,
        ares_firestorm,
        &request,
        goal,
        rules,
        grid,
        counts,
        MoverLift::Emulated,
        group,
        facts,
        threat_memo,
        keep_searching,
    );
    if read_own_cell
        || matches!(
            found,
            Err(MovePathFailure::MissingGrid
                | MovePathFailure::Search(
                    PathSearchFailure::CellEntryUnavailable(_) | PathSearchFailure::Stopped
                ))
        )
    {
        return None;
    }
    Some(BatchedSearch {
        files,
        key: foot_search_key(
            playfield_bounds,
            entities,
            interner,
            session,
            teams,
            terrain,
            &request,
            goal,
            rules,
        )?,
        found,
    })
}

/// The no-queue request `id` makes now: Walk's toward its destination,
/// Drive/Ship's toward its track destination, at urgency 0. Its calls are
/// `FootClass::Find_Path` (`0x004D3920`) at Walk `0x0075AFC5`, Drive
/// `0x004B28A3` and Ship `0x006A1EF3`.
fn no_queue_request(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    id: u64,
) -> Option<FootPathRequest> {
    let destination = no_queue_destination(entities.get(id)?)?;
    FootPathRequest::track(entities, id, destination, 0, playfield_bounds)
}

/// The request `id`'s code-2 ladder makes now, at `urgency`. Drive's
/// ladder is `DriveLocomotionClass::Process_Movement` (`0x004B2630`)'s
/// `0x004B3607..0x004B3A94`; Walk's is `0x0075B8A9..0x0075B9F9`.
fn code2_ladder_request(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    id: u64,
    urgency: u8,
) -> Option<FootPathRequest> {
    let actor = entities.get(id)?;
    let destination = code2_ladder_destination(actor)?;
    FootPathRequest::track(entities, id, destination, urgency, playfield_bounds)
}

/// The key of `request`'s core search toward `goal` as the world stands.
/// VERA-only: matches a batched answer to its request; the live mover and
/// world are the source of truth, so an answer serves only an equal key.
/// Besides the Team test of Foot+0x320, which the search makes too, it looks
/// no cell up.
fn foot_search_key(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    terrain: Option<&ResolvedTerrainGrid>,
    request: &FootPathRequest,
    goal: DriveCoord,
    rules: &RuleSet,
) -> Option<FootSearchKey> {
    let id = request.entity_id;
    let (actor, hot) = entities.get_with_hot(id)?;
    let status = hot.status();
    let category = actor.category();
    let infantry = category == EntityCategory::Infantry;
    // Can_Enter_Cell reads the receiver's own class's type; the train and
    // passive tests read the one the type name finds.
    let entry = interner.object_type_in_category(actor.type_ref(), category.into(), rules)?;
    let is_train = interner.object_type(actor.type_ref(), rules)?.is_train;
    let mission = if rules.general.astar_corridor && !is_train && corridor_move(entities, actor) {
        MissionId::from_known(MissionType::Move)
    } else {
        hot.mission().effective()
    };
    let reads = search_reads(actor, hot.mission(), interner, rules)?;
    let (start, goal) = super::movement_tick::core_search_cells(actor, goal, terrain);
    Some(FootSearchKey {
        start,
        goal,
        urgency: request.urgency,
        on_bridge: status.on_bridge(),
        cell: (actor.position.rx(), actor.position.ry()),
        location: (!infantry || is_train).then(|| {
            let location = super::ground_pose::position_world_coord(&actor.position);
            (location.x, location.y, location.z)
        }),
        direction: (!infantry || is_train || request.urgency != 0).then(|| {
            dir_from_facing16(
                entities
                    .body_facing_current(id, session.binary_frame())
                    .unwrap_or(0),
            )
        }),
        category,
        type_ref: actor.type_ref(),
        movement_zone: request.snapshot().movement_zone,
        allow_zone_hierarchy: foot_search_allows_hierarchy(
            playfield_bounds,
            entities,
            session,
            teams,
            terrain,
            request,
            is_train,
        ),
        corridor_allowed: rules.general.astar_corridor && actor.unit_follower().is_none(),
        threat_coefficient: foot_path_threat_coefficient(entities, teams, id).bits(),
        owner: actor.owner(),
        veterancy: actor.veterancy.rank(),
        in_playfield: status.in_playfield(),
        outside_playfield: foot_allows_outside_playfield(
            playfield_bounds,
            entities,
            session,
            teams,
            terrain,
            id,
            entry.is_train,
        )
        .ok()?,
        mission,
        nav_com: actor.navigation.nav_com().filter(|_| reads.nav_com),
        attack_target: hot
            .attack_target()
            .target()
            .and_then(TargetKind::object_id)
            .filter(|_| reads.target),
        archive_target: actor
            .archive_target()
            .and_then(TargetKind::object_id)
            .filter(|_| mission.known() == Some(MissionType::AreaGuard)),
        radio_contacts: (!infantry).then(|| ContactsKey::of(&actor.seldom.radio_contacts)),
        tethered: infantry && actor.seldom.tether.partner().is_some(),
        slave_owner: actor.seldom.slave.owner().filter(|_| infantry),
        parasite_victim: actor.parasite().class().and_then(|state| state.victim()),
        current_weapon: (entry.turret_count > 0).then(|| actor.current_weapon_number()),
        terrain_weapon: (!infantry).then(|| {
            combat_weapon::what_weapon_should_i_use(
                rules,
                entry,
                &combat_weapon::attacker_facts(actor, hot.mission(), entry),
                Some(&combat_weapon::TargetFacts::Terrain),
                |index| combat_weapon::get_weapon(actor, entry, index, entities, rules, interner),
            )
        }),
    })
}

/// What of `actor`'s NavCom and Target its core search reads.
struct SearchReads {
    /// An infantryman's whose mission tests targets, any other Foot's that
    /// enters or is eaten.
    nav_com: bool,
    /// That infantryman's alone.
    target: bool,
}

/// [`SearchReads`] for `actor` as it stands: Can_Enter_Cell's list walk
/// compares each object with NavCom and Target (Infantry
/// `0x0051C2E1..0x0051C37D`) or NavCom (Unit `0x0073F5EF`).
fn search_reads(
    actor: &GameEntity,
    mission: crate::sim::mission::MissionCom,
    interner: &StringInterner,
    rules: &RuleSet,
) -> Option<SearchReads> {
    let category = actor.category();
    if category != EntityCategory::Infantry {
        let nav_com = matches!(
            mission.effective().known(),
            Some(MissionType::Enter | MissionType::Eaten)
        );
        return Some(SearchReads {
            nav_com,
            target: false,
        });
    }
    let entry = interner.object_type_in_category(actor.type_ref(), category.into(), rules)?;
    let tests_targets = infantry_mission_tests_targets(actor, mission, entry, rules.ares());
    Some(SearchReads {
        nav_com: tests_targets,
        target: tests_targets,
    })
}

#[cfg(all(test, tests_sim_movement))]
#[path = "path_batch_tests.rs"]
mod tests;
