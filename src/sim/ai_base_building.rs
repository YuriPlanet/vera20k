//! The computer's production choices, its building choice, the BasePlan
//! node it builds from and the Construction Yard's placement of the finished
//! building.
//!
//! Native owners: `HouseClass` holds the production mode (`+0x1E4`), the
//! BuildingType its Construction Yard makes next (`+0x564C`) and the naval
//! latch (`+0x1F0`); its update makes its choices every eight frames
//! (`HouseClass::Update @ 0x004F9038..0x004F9265`,
//! [`update_production_choices`]: `AI_Choose_Building @ 0x004FE3E0` and the
//! unit choosers of `sim::ai_unit_choice`, by mode) and the exit of a
//! produced object steps the mode (`EconomyStateMachine @ 0x00509700`). The
//! node lookup is `BaseClass`'s (`0x0042EB50` with `0x0042E780`,
//! `0x0042E820` and `0x0050CAD0`); a `-1` node walls in a
//! `ProtectWithWall=` building ([`build_walls`]) or becomes a base defense
//! (`sim::ai_base_defense`). The yard
//! (`production::factory_ai`) makes the choice (`Suggest_New_Object @
//! 0x004FBD80`), places it (`BuildingClass::Exit_Object @ 0x00443C60`'s
//! building case, with the site search in `sim::ai_base_site` and the site
//! clearing in `sim::build_site`) and records it (`Record_Last_Built @
//! 0x004FB6B0`, owned by `production::factory_lifecycle`, which also takes
//! the player's placements and every delivered unit).
//!
//! Evidence: instruction reading of the bodies named on each function; the
//! draws, the mode table and the walls are executed by
//! `tools/ai_base_building_oracle.py` (see the tests in
//! `ai_base_building_tests.rs`), whose chooser rows run the walls and answer
//! the defense choice with failure.
//!
//! The strategy tick's economic recovery (`AI_Manage_Build_Queue @
//! 0x004FDD10`, `sim::ai_build_need`) also writes the mode, clears the
//! choices, sells and splices nodes and makes the building choice.
//!
//! RESIDUALS:
//! - Native reads VERA defines: the wall percent is read unchecked at the
//!   House difficulty (VERA takes 0, no walls, past the vector's end, which
//!   retail's three values never reach).
//! - Authored perimeter scans whose selected wall/gate type is null fault
//!   natively (508720/5087DC/50892E/5089F9). VERA stops the scan before
//!   appending or committing bounds. Stock GADUMY gates admit Allied owners;
//!   a Soviet/Yuri authored -3 can reach this invalid native dereference.
//!   All fourteen stock campaign plans were read without a -3 node.
//! - The exit's `FirestormWall=` placement
//!   after Unlimbo (`0x00445355..0x004453AE`, `0x00588570`); retail
//!   `rulesmd.ini` sets the key on no type.
//! - `Record_Last_Built` and Building discovery retain class-local type indices
//!   through HouseState for built-type triggers19..22. The remaining `+0x246`
//!   notification restarts a90-frame House timer (`0x004F8DF6..0x004F8E21`);
//!   no gameplay consumer of that retained timer has been established.
//!   The shared production owner now requests the existing House+1FC recheck
//!   after accounting and the produced type's CreateSound/class fallback
//!   (4FB7CA..4FB804). General retained-cameo admission has its separate
//!   residual in production_tech; this does not close the whole House tail.
//! - Native crash or out-of-range reads that VERA defines: a node index past
//!   the BuildingType array or a negative control other than -1/-2/-3 reads
//!   memory past the array (`0x004FE537`, `0x004FE6F6`); a null power plant
//!   slot is dereferenced (`0x004FE8A9`, `0x00505368`). VERA makes no choice
//!   for such a node and splices nothing for a missing plant. Read the Ares way, a
//!   house whose country lists no plant and whose side has none (side 3 and
//!   later, or unset `[General]` plants) stops the game (`0x1001DEF6`, "did
//!   not find any powerplants it could construct"); VERA splices nothing.

use std::hash::{Hash, Hasher};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::AiBasePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_base_site::{SiteKey, find_base_building_site, reserved_near};
use crate::sim::ai_observation;
use crate::sim::ai_unit_choice::{self, UnitChoiceKind};
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell, unpack_base_plan_cell};
use crate::sim::build_site::{Flush, can_place_building_at, flush_for_placement};
use crate::sim::cell_rect::CellReservationGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_modules::module_claims;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::power_system::{PowerState, PowerStates};
use crate::sim::production::ProductionState;
use crate::sim::production::find_factory;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::slave_manager_hand_off;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cell_overlay;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::{PlacementEvidence, Simulation};

/// VERA: the most building types a computer keeps behind its current choice.
/// The player queue is bounded by `MaximumQueuedObjects`; this AI-only tail
/// is deliberately small so a base plan cannot flood one yard.
const AI_BUILDING_QUEUE_CAPACITY: usize = 4;

/// The computer's production state on its House.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HouseAiProduction {
    /// `HouseClass+0x1E4`, the mode `EconomyStateMachine` steps and the
    /// chooser block dispatches on.
    mode: i32,
    /// `HouseClass+0x564C`, the BuildingType index the yard's next factory
    /// makes (`Suggest_New_Object @ 0x004FBD80`, `0x004FBDDC`); -1 is none.
    building_choice: i32,
    /// `HouseClass+0x1F0`: while clear, the choice skips naval nodes. A naval
    /// building the yard could not place clears it (`0x00450219..0x00450220`);
    /// nothing sets it again (the other clearing writer, `0x005048A0`, has no
    /// caller).
    naval_allowed: bool,
    /// NPSE 2.0 House+160D4..160E4, zeroed at C31206..C3121E:
    /// aircraft, land vehicle, naval vehicle, infantry, building. These
    /// reservations survive failed starts and PointerExpired independently
    /// of any Factory's lifetime; this House production owner retains them.
    #[serde(default)]
    parallel_reservations: [i32; 5],
    /// Ares' or Phobos' HouseExt `Factory_BuildingType`/`Factory_InfantryType`/
    /// `Factory_VehicleType`/`Factory_NavyType`/`Factory_AircraftType`:
    /// the factory building the house currently uses for each category, in
    /// `AiFactorySlot` order. None is the null pointer.
    #[serde(default)]
    parallel_factories: [Option<u64>; 5],
    /// VERA: building types the computer's base planner keeps after its
    /// current choice while `[General] BuildingProductionQueue=` is on.
    /// Stock `Choose_Building` requests one at a time, so this is empty in
    /// a game without the switch.
    #[serde(default)]
    queued_buildings: [i32; AI_BUILDING_QUEUE_CAPACITY],
    #[serde(default)]
    queued_buildings_len: u8,
}

impl Default for HouseAiProduction {
    /// `HouseClass::Constructor`: mode 0 (`0x004F56DF`, EBX), choice -1
    /// (`0x004F5BC0`, ESI), naval 1 (`0x004F56FD`).
    fn default() -> Self {
        Self {
            mode: 0,
            building_choice: -1,
            naval_allowed: true,
            parallel_reservations: [0; 5],
            parallel_factories: [None; 5],
            queued_buildings: [0; AI_BUILDING_QUEUE_CAPACITY],
            queued_buildings_len: 0,
        }
    }
}

impl Hash for HouseAiProduction {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        // Preserve the previous hash when no extension reservation exists.
        self.mode.hash(hasher);
        self.building_choice.hash(hasher);
        self.naval_allowed.hash(hasher);
        if self.parallel_reservations != [0; 5] {
            b"npse-parallel-reservations-v1".hash(hasher);
            self.parallel_reservations.hash(hasher);
        }
        // Phobos extension state; keep the older hash while unset.
        if self.parallel_factories != [None; 5] {
            b"phobos-parallel-ai-factories-v1".hash(hasher);
            self.parallel_factories.hash(hasher);
        }
        if self.queued_buildings_len != 0 {
            b"vera-ai-building-queue-v1".hash(hasher);
            self.queued_buildings[..self.queued_len()].hash(hasher);
        }
    }
}

/// The per-house factory building pointers, one slot per producing building
/// category (`HouseExt::Factory_*Type`). Ares' serial queues and Phobos'
/// forbids each keep such a set; `AllowParallelAIQueues=` lets only one of
/// them act in a game, so both use this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AiFactorySlot {
    Building,
    Infantry,
    Vehicle,
    Navy,
    Aircraft,
}

impl AiFactorySlot {
    const fn index(self) -> usize {
        match self {
            Self::Building => 0,
            Self::Infantry => 1,
            Self::Vehicle => 2,
            Self::Navy => 3,
            Self::Aircraft => 4,
        }
    }

    /// The slot a producing building's `Factory=` RTTI and `Naval=` select
    /// (`pThis->Type->Factory`/`Naval` in `0x4502F4`).
    pub(crate) const fn for_producer(factory_rtti: i32, naval: bool) -> Option<Self> {
        match factory_rtti {
            7 => Some(Self::Building),
            16 => Some(Self::Infantry),
            40 => Some(if naval { Self::Navy } else { Self::Vehicle }),
            3 => Some(Self::Aircraft),
            _ => None,
        }
    }

    /// The slot a produced object's category and `Naval=` select.
    pub(crate) const fn for_product(category: ObjectCategory, naval: bool) -> Self {
        match category {
            ObjectCategory::Building => Self::Building,
            ObjectCategory::Infantry => Self::Infantry,
            ObjectCategory::Vehicle => {
                if naval {
                    Self::Navy
                } else {
                    Self::Vehicle
                }
            }
            ObjectCategory::Aircraft => Self::Aircraft,
        }
    }
}

impl HouseAiProduction {
    fn parallel_slot_mut(&mut self, category: ObjectCategory, naval: bool) -> &mut i32 {
        let index = match category {
            ObjectCategory::Aircraft => 0,
            ObjectCategory::Vehicle => {
                if naval {
                    2
                } else {
                    1
                }
            }
            ObjectCategory::Infantry => 3,
            ObjectCategory::Building => 4,
        };
        &mut self.parallel_reservations[index]
    }

    /// NPSE 2.0 Factory_AI C2F07C..C2F11F reserves before naval
    /// compatibility, allocation and StartProduction. Only vehicles split
    /// on Naval. Failure and PointerExpired do not compensate this write.
    pub(crate) fn reserve_parallel(&mut self, category: ObjectCategory, naval: bool) -> bool {
        let counter = self.parallel_slot_mut(category, naval);
        if *counter > 0 {
            return false;
        }
        *counter = counter.wrapping_add(1);
        true
    }

    /// NPSE 2.0 Exit_Object C2EF95/C3395E/C3397F/C2F184/C2F1A9
    /// and AbandonProduction C2EFB4..C2F06D decrement unconditionally,
    /// then clamp signed negatives to zero. Callers own the admission phase
    /// and House identity; no per-object reservation flag changes that rule.
    pub(crate) fn release_parallel(&mut self, category: ObjectCategory, naval: bool) {
        let counter = self.parallel_slot_mut(category, naval);
        *counter = counter.wrapping_sub(1).max(0);
    }
    /// `BuildingClass_Update_Factory` at `0x4502F4` (Ares `10024E00`, and
    /// Phobos' hook there) remembers the first factory building of a
    /// category; a second one consults it.
    pub(crate) fn parallel_factory(&self, slot: AiFactorySlot) -> Option<u64> {
        self.parallel_factories[slot.index()]
    }

    pub(crate) fn set_parallel_factory(&mut self, slot: AiFactorySlot, building: Option<u64>) {
        self.parallel_factories[slot.index()] = building;
    }

    /// Phobos' `BuildingClass_KickOutUnit_*` (`0x444119`, `0x444131`,
    /// `0x443CCA`) clear the pointer only while it still names the same
    /// factory building. Ares' hooks there and both
    /// `FactoryClass_AbandonProduction` hooks (`0x4CA07A`) have no such test
    /// and use [`Self::set_parallel_factory`] instead.
    pub(crate) fn clear_parallel_factory(&mut self, slot: AiFactorySlot, building: u64) {
        let entry = &mut self.parallel_factories[slot.index()];
        if *entry == Some(building) {
            *entry = None;
        }
    }

    /// Phobos `HouseExt::OnDetach` and Ares `HouseExt::InvalidatePointer`,
    /// which each extension's `AnnounceInvalidPointer` hook (`0x7258D0`) runs
    /// on every house for a removed building: each slot that names the
    /// building is cleared. Answers whether one did.
    pub(crate) fn forget_parallel_factory(&mut self, building: u64) -> bool {
        let mut named = false;
        for entry in &mut self.parallel_factories {
            if *entry == Some(building) {
                *entry = None;
                named = true;
            }
        }
        named
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn mode(&self) -> i32 {
        self.mode
    }

    pub(crate) fn select_recorded_buildings(&mut self, first: i32, rest: &[i32]) -> bool {
        if rest.len() > AI_BUILDING_QUEUE_CAPACITY {
            return false;
        }
        self.clear_building_choice();
        self.building_choice = first;
        rest.iter().all(|&ty| self.push_queued_building(ty))
    }

    pub const fn building_choice(&self) -> i32 {
        self.building_choice
    }

    /// A computer house's abandoned building (`FactoryClass::AbandonProduction`,
    /// `0x004CA0DD`) and any external reset. The building exit goes through
    /// [`Self::advance_building_choice`] instead, which may promote VERA's AI
    /// building tail. Dropping the choice also drops that tail, so an external
    /// reset cannot later promote a stale type.
    pub(crate) fn clear_building_choice(&mut self) {
        self.building_choice = -1;
        self.queued_buildings_len = 0;
    }

    /// VERA: complete the current choice and promote the next building the
    /// base planner queued under `BuildingProductionQueue=`. Without the
    /// option this is the stock clear.
    pub(crate) fn advance_building_choice(&mut self, queue_depth: bool) {
        let len = self.queued_len();
        if !queue_depth || len == 0 {
            self.clear_building_choice();
            return;
        }
        self.building_choice = self.queued_buildings[0];
        self.queued_buildings.copy_within(1..len, 0);
        self.queued_buildings[len - 1] = 0;
        self.queued_buildings_len = (len - 1) as u8;
    }

    /// VERA: append a planned building behind the current choice when the
    /// option is on. Returns false when the tail is full or already holds it.
    pub(crate) fn push_queued_building(&mut self, type_index: i32) -> bool {
        let len = self.queued_len();
        if len >= AI_BUILDING_QUEUE_CAPACITY || self.queued_buildings[..len].contains(&type_index) {
            return false;
        }
        self.queued_buildings[len] = type_index;
        self.queued_buildings_len = (len + 1) as u8;
        true
    }

    /// VERA: drop queued types whose plan node is no longer open. A base-plan
    /// edit, a filled node or a removed node can leave a type behind; the
    /// factory would otherwise build it without a plan node.
    pub(crate) fn retain_queued_buildings(&mut self, mut keep: impl FnMut(i32) -> bool) {
        let mut kept = [0; AI_BUILDING_QUEUE_CAPACITY];
        let mut kept_len = 0;
        for index in 0..self.queued_len() {
            let type_index = self.queued_buildings[index];
            if keep(type_index) {
                kept[kept_len] = type_index;
                kept_len += 1;
            }
        }
        self.queued_buildings = kept;
        self.queued_buildings_len = kept_len as u8;
    }

    /// VERA: drop queued entries from `len` onward, keeping the validated prefix.
    pub(crate) fn truncate_queued_buildings(&mut self, len: usize) {
        let keep = len.min(self.queued_len());
        self.queued_buildings[keep..AI_BUILDING_QUEUE_CAPACITY].fill(0);
        self.queued_buildings_len = keep as u8;
    }

    pub(crate) fn queued_buildings(&self) -> &[i32] {
        &self.queued_buildings[..self.queued_len()]
    }

    /// A save's `queued_buildings_len` is external data; clamp it before
    /// slicing or indexing the fixed tail.
    fn queued_len(&self) -> usize {
        usize::from(self.queued_buildings_len).min(AI_BUILDING_QUEUE_CAPACITY)
    }

    /// `BuildingClass::Factory_AI`'s refused naval building (`0x00450220`).
    /// Whether the house still chooses naval buildings.
    pub const fn naval_allowed(&self) -> bool {
        self.naval_allowed
    }

    pub(crate) fn forbid_naval(&mut self) {
        self.naval_allowed = false;
    }

    /// The house chooses naval buildings again, as VERA AI's commander lets
    /// it once a Construction Yard can place a Naval Yard.
    pub(crate) fn allow_naval(&mut self) {
        self.naval_allowed = true;
    }

    /// `AI_Manage_Build_Queue`'s mode: 2 for a harvester (`0x004FE109`), 1
    /// for a building (`0x004FE3AB`).
    pub(crate) fn set_mode(&mut self, mode: i32) {
        self.mode = mode;
    }

    /// VERA: chooses `building` itself, whatever the base planner would put
    /// first.
    pub(crate) fn choose_building(&mut self, building: i32) {
        self.building_choice = building;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, mode: i32, building_choice: i32, naval_allowed: bool) {
        self.mode = mode;
        self.building_choice = building_choice;
        self.naval_allowed = naval_allowed;
    }
}

/// `HouseClass::AI_EconomyStateMachine @ 0x00509700`, from a produced
/// object's exit: `building_exit` is the Building exit's kind 6
/// (`0x00444F34`); the unit and infantry exit passes the object's kind
/// (`0x00444102`), the aircraft exit 2 (`0x00443CBC`).
///
/// A house no human controls in a skirmish steps its mode against
/// `AIAlternateProductionCreditCutoff=`: below it, mode 0 moves to 2 for a
/// building and 1 otherwise, mode 1 moves to 2 for a building; mode 2 stays
/// only if it owns a barracks and a war factory, has enough power and draws
/// 1 from `RandomRanged(0,1)` (`0x00509863`), else a non-building exit moves
/// it to 1; at or above it, modes 1 and 2 return to 0, and mode 3 only above.
pub(crate) fn economy_state_machine(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    houses: &mut Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    building_exit: bool,
) {
    let policy = session.rule_policy();
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.is_controlled_by_human(policy) || !policy.uses_managed_ai_base() {
        return;
    }
    let mode = house.ai_production().mode;
    let money = crate::sim::credit_income::available_money(houses, owner);
    let cutoff = rules.general.ai_alternate_production_credit_cutoff;
    let next = match mode {
        0 => (money < cutoff).then_some(if building_exit { 2 } else { 1 }),
        1 if money >= cutoff => Some(0),
        1 => building_exit.then_some(2),
        2 if money >= cutoff => Some(0),
        2 => {
            // `0x005097A2..0x0050983A`: one owned (on-map, `+0x5550`) type
            // from each list.
            let owns_any = |types: &[String]| {
                types.iter().any(|name| {
                    interner.get(name).is_some_and(|id| {
                        house
                            .tracking()
                            .active_count(crate::map::entities::EntityCategory::Structure, id)
                            > 0
                    })
                })
            };
            let (output, drain) = power_states
                .get(&owner)
                .map_or((0, 0), |power| (power.total_output(), power.total_drain()));
            let may_stay = owns_any(&rules.build_barracks_types)
                && owns_any(&rules.build_weapons_types)
                && drain <= output;
            if may_stay && scenario_rng.next_range_i32_inclusive(0, 1) != 0 {
                None
            } else {
                (!building_exit).then_some(1)
            }
        }
        3 => (money > cutoff).then_some(0),
        // Modes above 3 (unsigned, `0x00509742`) change nothing.
        _ => None,
    };
    if let Some(next) = next
        && let Some(house) = houses.get_mut(&owner)
    {
        house.ai_production_mut().mode = next;
    }
}

/// Playback has a recorded seat in place of live planning state. Both
/// paths must accept the same production frames.
pub(crate) fn opening_production(
    session: &ScenarioSession,
    house: &crate::sim::house_state::HouseState,
    rules: &RuleSet,
) -> bool {
    session.battle_frame() < crate::sim::commander_bridge::OPENING_FRAMES
        && house.plays_commander()
        && house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen && t.smart_macro)
}

// A requested placement can outlast the fast opening chooser. House
// production runs before the commander, so the old request is still
// visible on that frame. Do not block units or later construction ticks.
fn request_just_placed(
    session: &ScenarioSession,
    house: &crate::sim::house_state::HouseState,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    rules: &RuleSet,
) -> bool {
    let Some(state) = house.vera_commander() else {
        return false;
    };
    let Some(index) = state.wanted_building else {
        return false;
    };
    state.next_think <= session.battle_frame()
        && house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen && t.smart_macro)
        && house.base_projection().buildings().iter().any(|&id| {
            substrate.entities.mission(id).is_some_and(|m| {
                m.is_construction() && m.mission_start_frame() == session.binary_frame()
            }) && substrate
                .entities
                .get(id)
                .and_then(|e| interner.object_type(e.type_ref(), rules))
                .is_some_and(|ty| ty.base_plan_type_index == index)
        })
}

/// `HouseClass::Update`'s chooser block (`0x004F9038..0x004F9265`): a house
/// no human controls, whose HouseType is not `MultiplayPassive=`, on every
/// eighth (signed) frame, by its production mode (`+0x1E4`):
/// - mode 0, and every mode in a campaign: the building choice, then the
///   Unit, Infantry and Aircraft choosers (`sim::ai_unit_choice`);
/// - mode 1: the building choice, then the three unit choosers unless it
///   holds a choice some factory of the house can build (`FindFactory`,
///   `vt+0x94`, with all three flags: [`find_factory`]);
/// - mode 2: the Unit chooser, then the Infantry and Aircraft choosers
///   unless the Unit choice is the house's harvester (the first `[General]
///   HarvesterUnit=` its country owns, `0x004F90F7..0x004F9194`); then the
///   building choice when all three choices are -1 or a chosen type has no
///   such factory (`0x004F91A4..0x004F9242`);
/// - other modes: nothing.
///
/// Original RA2 runs the block on every frame: `HouseClass::AI @
/// 0x004E4110` reaches its choosers (`0x004E4C23..0x004E4DE9`) without
/// gamemd's frame test (`0x004F9074..0x004F9085`).
pub(crate) fn update_production_choices(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
) {
    let policy = session.rule_policy();
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.is_controlled_by_human(policy) || house.multiplay_passive() {
        return;
    }
    // After a placement the commander takes an early turn. Let the
    // refreshed plan feed the next choice without waiting for tick 8.
    let opening = opening_production(session, house, rules);
    // House production runs before the commander. A newly placed
    // structure wakes it later this frame, so wait for the fresh plan.
    if opening
        && house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|t| t.think_frames > 1)
        && house
            .vera_commander()
            .is_some_and(|state| state.next_think <= session.battle_frame())
    {
        return;
    }
    if !opening && !rules.ra2() && (session.binary_frame() as i32) % 8 != 0 {
        return;
    }
    // VERA: a Wasm module that claimed `Production` chooses instead
    // (RFC 0001 6i, `sim::ext_modules::claims`).
    if module_claims(
        &*houses,
        ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
    ) {
        return;
    }
    let demand = ai_unit_choice::TeamDemand::new(teams, &substrate.entities, owner);
    let choose_units = |rng: &mut SimRng, houses: &mut Houses, kinds: &[UnitChoiceKind]| {
        let mut choose = |kind| {
            ai_unit_choice::choose(
                &demand,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                rng,
                houses,
                triggers,
                ext_modules,
                rules,
                kind,
            );
        };
        for &kind in kinds {
            choose(kind);
            // NPSE asks land, then naval. Mode 2 still checks only the
            // original three choices below.
            if rules.npatch() && kind == UnitChoiceKind::Unit {
                choose(UnitChoiceKind::NavalUnit);
            }
        }
    };
    let choose_building_choice = |rng: &mut SimRng, houses: &mut Houses| {
        if houses
            .get(&owner)
            .is_some_and(|h| request_just_placed(session, h, substrate, interner, rules))
        {
            return;
        }
        choose_building_inner(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            type_tech_levels,
            production,
            terrain_objects,
            session,
            debug_tools,
            rng,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            triggers,
            ext_modules,
            rules,
            owner,
            registry,
            alliances,
        );
    };
    let has_factory = |houses: &Houses, ty: &ObjectType| {
        find_factory(
            &substrate.entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            ty,
            true,
            true,
            true,
        )
        .is_some()
    };
    const ALL: [UnitChoiceKind; 3] = [
        UnitChoiceKind::Unit,
        UnitChoiceKind::Infantry,
        UnitChoiceKind::Aircraft,
    ];
    if house.commander_last_stand() {
        if let Some(house) = houses.get_mut(&owner) {
            house.ai_production_mut().clear_building_choice();
        }
        choose_units(rng, houses, &ALL);
        return;
    }
    // A campaign runs mode 0's choices (`0x004F9099..0x004F90A1`).
    let mode = if !opening && session.rule_policy().uses_managed_ai_base() {
        house.ai_production().mode
    } else {
        0
    };
    match mode {
        0 | 1 => {
            choose_building_choice(rng, houses);
            if mode == 0 {
                choose_units(rng, houses, &ALL);
                return;
            }
            let choice = houses
                .get(&owner)
                .map_or(-1, |house| house.ai_production().building_choice);
            let buildable = rules
                .building_type_at(choice)
                .is_some_and(|ty| has_factory(houses, ty));
            if !buildable {
                choose_units(rng, houses, &ALL);
            }
        }
        2 => {
            choose_units(rng, houses, &[UnitChoiceKind::Unit]);
            if !unit_choice_is_harvester(interner, &*houses, rules, owner) {
                choose_units(
                    rng,
                    houses,
                    &[UnitChoiceKind::Infantry, UnitChoiceKind::Aircraft],
                );
            }
            let Some(choices) = houses.get(&owner).map(|house| house.ai_unit_choices()) else {
                return;
            };
            let none_chosen = ALL.iter().all(|&kind| choices.get(kind) == -1);
            let unbuildable = ALL.iter().any(|&kind| {
                let index = choices.get(kind);
                index != -1
                    && !rules
                        .type_array_at(kind.category(), index)
                        .is_some_and(|ty| has_factory(houses, ty))
            });
            if none_chosen || unbuildable {
                choose_building_choice(rng, houses);
            }
        }
        _ => {}
    }
}

/// Whether the house's Unit choice is its first owner-compatible `[General]
/// HarvesterUnit=` type (`0x004F90F7..0x004F9194`, the type's array index
/// `+0xDF8`).
fn unit_choice_is_harvester(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    // VERA: a base its player may come back to that has no miner builds no
    // soldiers beside one. Yuri's Slave Miner is no `HarvesterUnit=`.
    let choice = house.ai_unit_choices().get(UnitChoiceKind::Unit);
    if house.player_may_return()
        && house.tracking().resource_gatherers() <= 0
        && rules
            .type_array_at(ObjectCategory::Vehicle, choice)
            .is_some_and(|unit| unit.resource_gatherer)
    {
        return true;
    }
    let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
    crate::sim::ai_buildable::first_owner_compatible_harvester(rules, country_bit)
        .and_then(|harvester| rules.type_array_index(ObjectCategory::Vehicle, &harvester.id))
        .is_some_and(|index| index == choice)
}

/// Whether `node` is an unplaced WallTower node that `choose_building` routes
/// through the defense/wall placement branch rather than direct construction.
fn is_unplaced_wall_tower(rules: &RuleSet, node: &BasePlanNode) -> bool {
    node.packed_cell == 0
        && rules
            .building_type_at(node.type_or_control)
            .is_some_and(|ty| {
                rules
                    .general
                    .building_types
                    .wall_tower
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id))
            })
}

/// The commander may already have replaced a destroyed lab or radar
/// through a second plan node. Keep both slots available after another loss.
pub(crate) fn redundant_tech(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    house: &crate::sim::house_state::HouseState,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> bool {
    if !house.plays_commander()
        || !house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen)
        || !(rules.is_build_tech(&ty.id)
            || rules
                .build_radar_types
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&ty.id)))
        || !crate::sim::ai_tech_sites::is_tech_building(ty)
        || ty.helipad
        || ty.number_of_docks > 1
        || ty.power > 0
        || ty.cloning
        || ty.ore_purifier
        || ty.factory_plant
        || ty.secret_lab().enabled()
        || ty.infantry_gain_self_heal != 0
        || ty.units_gain_self_heal != 0
        || ty.infantry_absorb
        || ty.unit_absorb
        || ty.sensors
        || ty.produce_cash_amount > 0
        || ty.super_weapon_per_building
        || ty.sensor_array
        || ty.psychic_detection_radius > 0
    {
        return false;
    }
    let Some(key) = interner.get(&ty.id) else {
        return false;
    };
    substrate
        .entities
        .owned_ids(owner, EntityCategory::Structure)
        .iter()
        .any(|&id| {
            substrate
                .entities
                .get_with_core(id)
                .is_some_and(|(e, core)| {
                    e.type_ref() == key && core.is_alive() && !core.status().in_limbo()
                })
        })
}

fn supplies_prerequisite(
    rules: &RuleSet,
    site: i32,
    entry: crate::rules::prerequisite::Prerequisite,
) -> bool {
    use crate::rules::prerequisite::Prerequisite;
    let center = Prerequisite::Building(site);
    if rules.ares_form()
        && let Some(group) = rules.ares_prerequisite_group(entry)
    {
        return group.members().contains(&center);
    }
    match entry {
        Prerequisite::Group(group) => rules.prerequisite_list(group).contains(&center),
        _ => entry == center,
    }
}

impl crate::sim::house_state::HouseState {
    /// Both planners see the same vehicle index. Match it to a center
    /// the yard actually intends to build, including an order in progress.
    pub fn planned_robot_center(
        &self,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        vehicle: &ObjectType,
    ) -> Option<i32> {
        let current = self.ai_production().building_choice();
        let planned = self
            .base_plan()
            .nodes()
            .iter()
            .filter(|node| node.retry_count < crate::sim::commander_state::FAILED_SITES)
            .map(|node| node.type_or_control);
        std::iter::once(current)
            .chain(planned)
            .filter_map(|index| rules.building_type_at(index))
            .filter(|ty| {
                ty.powers_unit
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case(&vehicle.id))
            })
            .filter(|ty| {
                crate::sim::production::owns_prerequisites(entities, interner, rules, self, ty)
            })
            .min_by_key(|ty| {
                // Prefer a site that unlocks production. A captured or
                // independently built vehicle can need power without it.
                let site = ty.base_plan_type_index;
                let unlocks = vehicle.ares_prerequisite_lists().any(|list| {
                    let provides = |entry| supplies_prerequisite(rules, site, entry);
                    list.iter().copied().any(provides)
                        && list.iter().all(|&entry| {
                            provides(entry)
                                || crate::sim::production::prerequisite_on_map(
                                    entities, interner, rules, self, entry,
                                )
                        })
                });
                (
                    site != current,
                    !unlocks,
                    rules.cost_of_with(ty, Some(self)),
                    site,
                )
            })
            .map(|ty| ty.base_plan_type_index)
    }
}

/// A dedicated control center waits until its amphibious tank is
/// planned, in production or already owned. Keep other base roles open.
fn defer_robot_center(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    house: &crate::sim::house_state::HouseState,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> bool {
    use crate::rules::locomotor_type::MovementZone;
    let Some(name) = ty.powers_unit.as_deref() else {
        return false;
    };
    if !house
        .ai_rules(rules)
        .vera_brain_tuning()
        .is_some_and(|t| t.next_gen)
        || !crate::sim::ai_tech_sites::is_tech_building(ty)
        || ty.power > 0
        || ty.radar
        || ty.spy_sat
        || ty.cloning
        || ty.factory_plant
        || ty.ore_purifier
        || ty.produce_cash_amount > 0
        || rules.is_build_tech(&ty.id)
        || crate::sim::superweapon::type_super_weapons(ty)
            .next()
            .is_some()
    {
        return false;
    }
    let Some(commander) = house.vera_commander() else {
        return false;
    };
    let Some(index) = rules.type_array_index(ObjectCategory::Vehicle, name) else {
        return false;
    };
    let Some(vehicle) = rules.type_array_at(ObjectCategory::Vehicle, index) else {
        return false;
    };
    if !vehicle.powered_unit
        || vehicle.naval
        || vehicle.harvester
        || vehicle.speed <= 0
        || vehicle.land_targeting == 1
        || ground_reach(rules, vehicle) == 0
        || !matches!(
            vehicle.movement_zone,
            MovementZone::Amphibious
                | MovementZone::AmphibiousCrusher
                | MovementZone::AmphibiousDestroyer
        )
    {
        return false;
    }
    // A lab needed by the tank may itself depend on the center.
    // Waiting for the tank order here would block both indefinitely.
    let supplies = |entry| supplies_prerequisite(rules, ty.base_plan_type_index, entry);
    if house.base_plan().nodes().iter().any(|node| {
        if node.type_or_control == ty.base_plan_type_index {
            return false;
        }
        let Some(other) = rules.building_type_at(node.type_or_control) else {
            return false;
        };
        other
            .ares_prerequisite_lists()
            .any(|list| list.iter().copied().any(supplies))
            && node_building(substrate, owner, node).is_none()
            && !crate::sim::production::owns_prerequisites(
                &substrate.entities,
                interner,
                rules,
                house,
                other,
            )
    }) {
        return false;
    }
    let needed = commander.plan().unit.contains(&index)
        || house.ai_unit_choices().get(UnitChoiceKind::Unit) == index
        || substrate
            .entities
            .owned_ids(owner, EntityCategory::Unit)
            .iter()
            .any(|&id| {
                substrate.entities.get(id).is_some_and(|unit| {
                    interner
                        .resolve(unit.type_ref())
                        .eq_ignore_ascii_case(&vehicle.id)
                })
            });
    !needed
        || house.planned_robot_center(&substrate.entities, interner, rules, vehicle)
            != Some(ty.base_plan_type_index)
}

/// A fixed upgrade order keeps its host address while the building is
/// absent. Recalculated skirmish plans have no addresses. For those, scan
/// the house's ordered building list without taking a host reserved by a
/// fixed order. Selection, queue admission and exit must agree on eligibility.
fn planned_upgrade_site(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
    ty: &ObjectType,
    alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
) -> Option<u32> {
    let house = houses.get(&owner)?;
    let plan = house.base_plan().nodes();
    let node = plan.get(index)?;
    let host_at = |packed| {
        let (x, y) = map_cell(packed)?;
        let id = crate::sim::world::building_upgrade_host_at(
            &substrate.occupancy,
            &substrate.entities,
            (x, y),
            true,
        )?;
        let host = substrate.entities.get(id)?;
        ((host.position.rx(), host.position.ry()) == (x, y)).then_some(id)
    };
    let ready = |id, upgrade: &ObjectType, position: usize| {
        let admitted = if let Some(alliances) = alliances {
            crate::sim::building_upgrades::can_install_building_upgrade_with_alliances(
                &substrate.entities,
                interner,
                id,
                upgrade,
                owner,
                rules,
                houses,
                alliances,
            )
        } else {
            crate::sim::building_upgrades::can_install_building_upgrade(
                &substrate.entities,
                interner,
                id,
                upgrade,
                owner,
                rules,
            )
        };
        if !admitted {
            return false;
        }
        let Some((host, status)) = substrate.entities.get_with_status(id) else {
            return false;
        };
        if !status.is_object_alive() || status.in_limbo() {
            return false;
        }
        // Ordinary placement consumes the product even when the host
        // cannot store it. Avoid ordering that same upgrade every cycle.
        let Some(host_ty) = interner.object_type(host.type_ref(), rules) else {
            return false;
        };
        if host_ty.building_upgrade().slots() <= 0
            && !rules
                .general
                .building_types
                .wall_tower
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(&host_ty.id))
        {
            return false;
        }
        // Discount matching slots already claimed by earlier orders
        // for the same upgrade at this cell.
        let installed = host
            .building_upgrades()
            .types()
            .iter()
            .flatten()
            .filter(|&&kind| interner.resolve(kind).eq_ignore_ascii_case(&upgrade.id))
            .count();
        if installed == 0 {
            return true;
        }
        let order = &plan[position];
        order.packed_cell != 0
            && plan[..position]
                .iter()
                .filter(|other| {
                    other.packed_cell == order.packed_cell
                        && other.type_or_control == order.type_or_control
                })
                .take(installed)
                .count()
                == installed
    };
    if node.packed_cell != 0 {
        return ready(host_at(node.packed_cell)?, ty, index).then_some(node.packed_cell);
    }
    let include_foreign =
        ty.building_upgrade().owner() != crate::rules::phobos_shields::AffectedHouse::OWNER;
    let mut candidates = house.base_projection().buildings().to_vec();
    if include_foreign {
        for slot in substrate.entities.live_slots() {
            if !slot.category().is_structure() {
                continue;
            }
            let Some(id) = slot.entity().map(|building| building.stable_id()) else {
                continue;
            };
            if !candidates.contains(&id) {
                candidates.push(id);
            }
        }
    }
    candidates.into_iter().find_map(|id| {
        let building = substrate.entities.get(id)?;
        if !ready(id, ty, index) {
            return None;
        }
        let cell = pack_base_plan_cell(
            i32::from(building.position.rx()),
            i32::from(building.position.ry()),
        );
        if cell == 0 || host_at(cell) != Some(id) {
            return None;
        }
        let reserved = plan.iter().enumerate().any(|(i, other)| {
            other.packed_cell == cell
                && rules
                    .building_type_at(other.type_or_control)
                    .is_some_and(|fixed| ready(id, fixed, i))
        });
        (!reserved).then_some(cell)
    })
}

fn planned_upgrade_ready(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
    node: &BasePlanNode,
    alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
) -> Option<bool> {
    let ty = rules.building_type_at(node.type_or_control)?;
    ty.building_upgrade().host()?;
    Some(
        planned_upgrade_site(
            substrate, interner, houses, rules, owner, index, ty, alliances,
        )
        .is_some(),
    )
}

/// Read-only counterpart of [`find_node`]'s open-node test (`wanted == -1`):
/// whether `node` is currently unsatisfied and eligible to be built or rebuilt.
fn node_is_open_in_plan(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
    node: &BasePlanNode,
    registry: Option<&OverlayTypeRegistry>,
    alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
) -> bool {
    if let Some(ty) = rules.building_type_at(node.type_or_control)
        && houses
            .get(&owner)
            .is_some_and(|house| redundant_tech(substrate, interner, house, rules, owner, ty))
    {
        return false;
    }
    if let Some(ready) = planned_upgrade_ready(
        substrate, interner, houses, rules, owner, index, node, alliances,
    ) {
        return ready;
    }
    if node_satisfied(substrate, overlays, rules, owner, node, registry) {
        return false;
    }
    if session.rule_policy().ai_base() == AiBasePolicy::RetainAuthoredNodes || !node.filled {
        return true;
    }
    let forbid_yard_node = rules.phobos()
        && rules.general.ai_forbid_con_yard
        && rules
            .building_type_at(node.type_or_control)
            .is_some_and(|ty| ty.construction_yard);
    !forbid_yard_node
        && node_may_replan(
            &substrate.occupancy,
            &substrate.entities,
            houses,
            session.binary_frame(),
            rules,
            owner,
            node,
        )
}

/// Whether choosing `ty` requires splicing a power plant first, given `power`
/// plus any pending drain (`extra_drain`) from already-chosen/queued structures.
pub(crate) fn building_needs_power_splice(
    power: &PowerState,
    rules: &RuleSet,
    session: &ScenarioSession,
    extra_drain: i64,
    ty: &ObjectType,
) -> bool {
    let drain = ty.power_drain();
    if drain <= 0 || ty.build_const_eligible() {
        return false;
    }
    if !rules.ra2()
        && (power.blackout_remaining(session.binary_frame()) > 0
            || power.has_drained_power_source())
    {
        return false;
    }
    let output = power
        .total_output()
        .wrapping_sub(power.power_surplus(rules));
    if extra_drain == 0 {
        power.total_drain().wrapping_add(drain) > output
    } else {
        i64::from(power.total_drain())
            .saturating_add(extra_drain)
            .saturating_add(i64::from(drain))
            > i64::from(output)
    }
}

/// VERA: the next concrete node a computer keeps behind its current building
/// when `[General] BuildingProductionQueue=` is on. The plan node stays open;
/// only its type joins the AI tail, which
/// [`HouseAiProduction::advance_building_choice`] promotes after the current
/// building leaves the yard.
///
/// The walk stays strictly in base-plan order: it never skips past a defense /
/// wall / perimeter control node, an unplaced wall tower, a destroyed building
/// awaiting rebuild, an unsatisfied prerequisite, or a building whose drain
/// would require splicing a power plant first. If live power or base-plan state
/// invalidates part of an existing tail, the tail is truncated to its valid
/// prefix so `choose_building` regains control in order.
fn queue_next_planned_building(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
) {
    if let Some(house) = houses.get_mut(&owner) {
        house.prune_ai_building_queue();
    }
    let Some(house) = houses.get(&owner) else {
        return;
    };
    let current = house.ai_production().building_choice;
    let queued = house.ai_production().queued_buildings();
    let naval_allowed = house.ai_production().naval_allowed;
    let unpowered = PowerState::default();
    let power = power_states.get(&owner).unwrap_or(&unpowered);
    // Count the current building's drain conservatively without assuming an
    // unplaced power plant's output is already online.
    let mut pending_drain: i64 = rules
        .building_type_at(current)
        .map_or(0, |ty| i64::from(ty.power_drain().max(0)));
    let mut seen_current = false;
    let mut matched_queued = 0usize;
    let mut next_candidate: Option<i32> = None;

    for (index, node) in house.base_plan().nodes().iter().enumerate() {
        if !node_is_open_in_plan(
            substrate, interner, session, houses, overlays, rules, owner, index, node, registry,
            alliances,
        ) {
            continue;
        }
        if node.type_or_control >= 0
            && !naval_allowed
            && rules
                .building_type_at(node.type_or_control)
                .is_some_and(|ty| ty.naval)
        {
            continue;
        }
        if node.type_or_control < 0 || is_unplaced_wall_tower(rules, node) {
            break;
        }
        let Some(ty) = rules.building_type_at(node.type_or_control) else {
            break;
        };
        if defer_robot_center(substrate, interner, house, rules, owner, ty) {
            continue;
        }
        if node.type_or_control == current {
            if !seen_current {
                seen_current = true;
                continue;
            }
            // A second open node of the same type cannot be pushed into the
            // deduplicated tail; stop here so later nodes do not jump ahead of it.
            break;
        }
        // Destroyed filled nodes are replanned by `find_node`, not pushed into
        // the unfilled-only tail; stop here so nothing queues past them.
        if node.filled {
            break;
        }
        if matched_queued < queued.len() && node.type_or_control == queued[matched_queued] {
            if !crate::sim::production::owns_prerequisites(
                &substrate.entities,
                interner,
                rules,
                house,
                ty,
            ) || building_needs_power_splice(power, rules, session, pending_drain, ty)
            {
                break;
            }
            pending_drain = pending_drain.saturating_add(i64::from(ty.power_drain().max(0)));
            matched_queued += 1;
            continue;
        }
        if !queued[..matched_queued].contains(&node.type_or_control)
            && crate::sim::production::owns_prerequisites(
                &substrate.entities,
                interner,
                rules,
                house,
                ty,
            )
            && !building_needs_power_splice(power, rules, session, pending_drain, ty)
        {
            next_candidate = Some(node.type_or_control);
        }
        break;
    }

    if let Some(house) = houses.get_mut(&owner) {
        house
            .ai_production_mut()
            .truncate_queued_buildings(matched_queued);
        if let Some(type_index) = next_candidate {
            house.ai_production_mut().push_queued_building(type_index);
        }
    }
}

/// Whether `exit_building` may immediately promote the head of the AI building
/// tail after the just-placed building is on the map, rather than clearing back
/// to `choose_building` to run wall/defense selection, power splicing, or
/// replanning.
fn can_promote_queued_building(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if house.commander_uses_player_rules(session.rule_policy()) {
        return false;
    }
    let Some(&next_type) = house.ai_production().queued_buildings().first() else {
        return false;
    };
    let Some(next_ty) = rules.building_type_at(next_type) else {
        return false;
    };
    let naval_allowed = house.ai_production().naval_allowed;
    if !naval_allowed && next_ty.naval {
        return false;
    }
    if !crate::sim::production::owns_prerequisites(
        &substrate.entities,
        interner,
        rules,
        house,
        next_ty,
    ) {
        return false;
    }
    let unpowered = PowerState::default();
    let power = power_states.get(&owner).unwrap_or(&unpowered);
    if building_needs_power_splice(power, rules, session, 0, next_ty) {
        return false;
    }
    for (index, node) in house.base_plan().nodes().iter().enumerate() {
        if !node_is_open_in_plan(
            substrate, interner, session, houses, overlays, rules, owner, index, node, registry,
            alliances,
        ) {
            continue;
        }
        if node.type_or_control >= 0
            && !naval_allowed
            && rules
                .building_type_at(node.type_or_control)
                .is_some_and(|ty| ty.naval)
        {
            continue;
        }
        if rules
            .building_type_at(node.type_or_control)
            .is_some_and(|ty| defer_robot_center(substrate, interner, house, rules, owner, ty))
        {
            continue;
        }
        return !node.filled
            && node.type_or_control >= 0
            && !is_unplaced_wall_tower(rules, node)
            && node.type_or_control == next_type;
    }
    false
}

/// `HouseClass::AI_Choose_Building @ 0x004FE3E0`.
pub(crate) fn choose_building(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
) {
    choose_building_inner(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        type_tech_levels,
        production,
        terrain_objects,
        session,
        debug_tools,
        rng,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        power_states,
        triggers,
        ext_modules,
        rules,
        owner,
        registry,
        None,
    );
}

/// Provider-cache reach for a candidate: the normal `Adjacent=` ring plus the
/// Phobos prohibited ring when it reaches farther.
fn build_area_provider_expansion(ty: &ObjectType) -> i32 {
    let prohibit = if ty.adjacent_disallowed_prohibit() {
        ty.adjacent_disallowed_prohibit_distance().max(0)
    } else {
        0
    };
    ty.adjacent.max(0).max(prohibit).saturating_add(1)
}

/// `HouseClass::AI_Choose_Building @ 0x004FE3E0` with the house relations
/// needed by Phobos `PowersUp.Owner=`.
pub(crate) fn choose_building_with_alliances(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
) {
    choose_building_inner(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        type_tech_levels,
        production,
        terrain_objects,
        session,
        debug_tools,
        rng,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        power_states,
        triggers,
        ext_modules,
        rules,
        owner,
        registry,
        Some(alliances),
    );
}

fn choose_building_inner(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
) {
    let Some(house) = houses.get(&owner) else {
        return;
    };
    let player_rules = house.commander_uses_player_rules(session.rule_policy());
    // `0x004FE3E9..0x004FE416`: a choice already waits, the house has no
    // Construction Yard (`+0x60`, the ConYards count), or no node is open.
    if house.ai_production().building_choice != -1 {
        // VERA: with `BuildingProductionQueue=`, keep the base planner
        // running behind the current choice. Stock still waits for the
        // yard's factory before choosing another node.
        if rules.general.building_production_queue && !player_rules {
            queue_next_planned_building(
                substrate,
                interner,
                session,
                houses,
                overlays,
                power_states,
                rules,
                owner,
                registry,
                alliances,
            );
        }
        return;
    }
    if house.build_const_order().is_empty() {
        ai_observation::record_transition(owner, "building", "no_construction_yard", None, 0, 0, 0);
        return;
    }
    let naval_allowed = house.ai_production().naval_allowed;
    // VERA improvement: a VERA AI house with money to spare plans another war
    // factory as its next building ([`vera_extra_factory`]).
    if let Some((at, factory)) = vera_extra_factory(
        substrate,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        &*houses,
        overlays,
        triggers,
        ext_modules,
        rules,
        owner,
        registry,
    ) {
        if let Some(house) = houses.get_mut(&owner) {
            house.base_plan_mut().insert(
                at,
                BasePlanNode {
                    type_or_control: factory,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
            );
        }
        ai_observation::record_transition(
            owner,
            "building",
            "extra_factory_selected",
            rules
                .building_type_at(factory)
                .and_then(|ty| interner.get(&ty.id)),
            i64::from(factory),
            at as i64,
            0,
        );
        return;
    }
    // VERA improvement (`TowerCaps=`): while no base defense fits its caps,
    // the generic defense nodes wait.
    let Some(mut index) = find_node_with(
        substrate,
        interner,
        session,
        &mut *houses,
        overlays,
        rules,
        owner,
        -1,
        registry,
        Some((type_tech_levels, power_states)),
        alliances,
    ) else {
        ai_observation::record_transition(owner, "building", "no_open_plan_node", None, 0, 0, 0);
        return;
    };
    // `0x004FE41C..0x004FE4A4`: a naval node while naval building is off is
    // removed, and the lookup runs once more.
    let node_type = plan_node(&*houses, owner, index).type_or_control;
    if !naval_allowed && rules.building_type_at(node_type).is_some_and(|ty| ty.naval) {
        remove_node(&mut *houses, owner, index);
        let Some(next) = find_node_with(
            substrate,
            interner,
            session,
            &mut *houses,
            overlays,
            rules,
            owner,
            -1,
            registry,
            Some((type_tech_levels, power_states)),
            alliances,
        ) else {
            ai_observation::record_transition(
                owner,
                "building",
                "no_open_plan_node",
                None,
                i64::from(node_type),
                0,
                0,
            );
            return;
        };
        ai_observation::record(
            owner,
            "building",
            "naval_node_removed",
            rules
                .building_type_at(node_type)
                .and_then(|ty| interner.get(&ty.id)),
            i64::from(node_type),
            0,
            0,
        );
        index = next;
    }
    let mut node = plan_node(&*houses, owner, index);
    // Original ChooseBuilding4FE4B0..4FE518 removes the control, calls
    // ScanBasePerimeter5082C0 and returns. New nodes wait for a later choice.
    if node.type_or_control == -3 {
        remove_node(&mut *houses, owner, index);
        scan_base_perimeter(
            playfield_bounds,
            &substrate.occupancy,
            interner,
            terrain_objects,
            session,
            &mut *houses,
            terrain,
            overlays,
            rules,
            owner,
        );
        ai_observation::record_transition(
            owner,
            "building",
            "perimeter_scan",
            None,
            index as i64,
            0,
            0,
        );
        return;
    }
    let wall_tower = rules.building_type_at(node.type_or_control).filter(|ty| {
        rules
            .general
            .building_types
            .wall_tower
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id))
    });
    if node.type_or_control == -1 || (wall_tower.is_some() && node.packed_cell == 0) {
        // `0x004FE58C..0x004FE5B8`: below the difficulty's
        // `AIPickWallDefensePercent=` the house first tries walls; when they
        // go in, the node (found again by value) goes.
        let draw = rng.next_range_i32_inclusive(0, 99);
        let percent = houses.get(&owner).map_or(0, |house| {
            if house.commander_skips_walls(rules) {
                0
            } else {
                house.difficulty_value(&rules.general.ai_pick_wall_defense_percent)
            }
        });
        if draw < percent && build_walls(interner, substrate, &mut *houses, rules, owner, index) {
            if let Some(house) = houses.get_mut(&owner) {
                house.base_plan_mut().remove_equal(node);
            }
            ai_observation::record_transition(
                owner,
                "building",
                "wall_defense_built",
                None,
                i64::from(draw),
                i64::from(percent),
                index as i64,
            );
            return;
        }
        if !crate::sim::ai_base_defense::choose_next_production(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.base_reservations,
            &substrate.entities,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            debug_tools,
            rng,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            rules,
            owner,
            index,
        ) {
            // `0x004FE640..0x004FE6D2`: a WallTower node goes first, then
            // the node at its index.
            if wall_tower.is_some() {
                remove_node(&mut *houses, owner, index);
            }
            remove_node(&mut *houses, owner, index);
            ai_observation::record_transition(
                owner,
                "building",
                "no_defense_chosen",
                None,
                i64::from(draw),
                i64::from(percent),
                index as i64,
            );
            return;
        }
        ai_observation::record_transition(
            owner,
            "building",
            "defense_planned",
            None,
            i64::from(draw),
            i64::from(percent),
            index as i64,
        );
        // `0x004FE6E1`: the node now holds the defense (or the WallTower its
        // cell) and takes the ordinary path.
        node = plan_node(&*houses, owner, index);
    }
    if node.type_or_control == -2 {
        ai_observation::record_transition(
            owner,
            "building",
            "control_returned",
            None,
            index as i64,
            0,
            0,
        );
        return;
    }
    let Some(ty) = rules.building_type_at(node.type_or_control) else {
        ai_observation::record_transition(
            owner,
            "building",
            "invalid_building_type",
            None,
            i64::from(node.type_or_control),
            index as i64,
            0,
        );
        return;
    };
    if let Some(plant) = power_plant_to_splice(
        &substrate.entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        &mut *rng,
        &*houses,
        power_states,
        triggers,
        ext_modules,
        rules,
        owner,
        ty,
    ) {
        // `0x004FE893..0x004FE943`: the plant takes the node's index, the
        // node and the rest shift up.
        if let Some(house) = houses.get_mut(&owner) {
            // A vetoed or capped plant stays in the plan for a later try.
            // Leave the drain building behind it so other work can proceed.
            if player_rules
                && house.base_plan().nodes().iter().any(|existing| {
                    existing.type_or_control == plant
                        && !node_satisfied(substrate, overlays, rules, owner, existing, registry)
                })
            {
                house.base_plan_mut().move_to_end(index);
                ai_observation::record_transition(
                    owner,
                    "building",
                    "power_plant_deferred",
                    rules
                        .building_type_at(plant)
                        .and_then(|ty| interner.get(&ty.id)),
                    i64::from(plant),
                    index as i64,
                    0,
                );
                return;
            }
            house.base_plan_mut().insert(
                index,
                BasePlanNode {
                    type_or_control: plant,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
            );
        }
        ai_observation::record_transition(
            owner,
            "building",
            "power_plant_spliced",
            rules
                .building_type_at(plant)
                .and_then(|ty| interner.get(&ty.id)),
            i64::from(plant),
            index as i64,
            0,
        );
        return;
    }
    // `0x004FEA3C..0x004FEA42`.
    if player_rules
        && crate::sim::production::player_factory_for_new_order(
            &substrate.entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            ty,
        )
        .is_none()
    {
        // Keep the node for a later tech unlock or a restored yard; let
        // another currently legal building run ahead of it.
        houses
            .get_mut(&owner)
            .expect("choosing house")
            .base_plan_mut()
            .move_to_end(index);
        ai_observation::record_transition(
            owner,
            "building",
            "player_rules_no_factory",
            interner.get(&ty.id),
            i64::from(node.type_or_control),
            index as i64,
            0,
        );
        return;
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.ai_production_mut().building_choice = node.type_or_control;
    }
    ai_observation::record_transition(
        owner,
        "building",
        "building_selected",
        interner.get(&ty.id),
        i64::from(node.type_or_control),
        index as i64,
        i64::from(node.retry_count),
    );
}

/// VERA improvement (docs/en/vera-ai.md): the war factory a house that plays
/// VERA AI plans as its next building, and the plan index it goes in at (the
/// first node not standing, after node 0, the Construction Yard's, and after
/// the war factories it plans). Each war
/// factory accelerates the house's vehicle production (`MultipleFactory=`).
/// Legacy computers can also run their factories in parallel. Money the
/// house cannot spend turns into units, as much as the map and the match give
/// it. It plans one while it holds `ExtraFactoryCredits=`, every war factory
/// in its plan stands, the plan holds fewer than `WarFactoryCounts=`, and it
/// may build one now. A computer house's CanBuild asks neither prerequisites
/// nor build limits, so this asks them itself, with CanBuild's own limit route
/// and, for legacy computers, Factory_AI's NPatch limit: a planned building the house may not build
/// stops its base building. One that finds no site waits at the end of the
/// plan ([`forget_failed_site`]). A destroyed war factory keeps its node and
/// is built again, as any planned building is.
fn vera_extra_factory(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    overlays: Option<&OverlayGrid>,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<(usize, i32)> {
    use crate::sim::production::{
        CanBuild, can_build, npatch_ai_limit_reached, owns_prerequisites,
    };
    let house = houses.get(&owner)?;
    let ai_rules = house.ai_rules(rules);
    let credits = house.difficulty_value(ai_rules.vera_extra_factory_credits()?);
    let most = island_factories(house, rules)
        .unwrap_or(i32::MAX)
        .min(house.difficulty_value(ai_rules.vera_war_factory_counts()?));
    if house.economy().available_money() < credits {
        return None;
    }
    let factory = crate::sim::ai_buildable::first_buildable_from_array(
        rules,
        &rules.build_weapons_types,
        interner.resolve(house.house_type_id()),
        house.side_index(),
        session.game_options().super_weapons,
    )?;
    let nodes = house.base_plan().nodes();
    let stands =
        |node: &BasePlanNode| node_satisfied(substrate, overlays, rules, owner, node, registry);
    let planned = || {
        nodes
            .iter()
            .filter(|node| node.type_or_control == factory.base_plan_type_index)
    };
    let count = planned().count() as i32;
    if count == 0 || count >= most || !planned().all(|node| stands(node)) {
        return None;
    }
    // The base planner can add capacity even without a commander request.
    // On a connected front require a fielded force before buying more speed.
    if count >= 2
        && house.plays_commander()
        && ai_rules
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen && t.smart_macro)
        && house
            .vera_commander()
            .is_some_and(|c| c.army.land_reach == Some(true))
    {
        let deployed = substrate
            .entities
            .owned_ids(owner, EntityCategory::Unit)
            .iter()
            .filter(|&&id| {
                substrate
                    .entities
                    .get_with_core(id)
                    .is_some_and(|(e, core)| {
                        core.is_alive()
                            && !core.status().in_limbo()
                            && interner.object_type(e.type_ref(), rules).is_some_and(|ty| {
                                !ty.harvester
                                    && !ty.naval
                                    && ty.speed > 0
                                    && (ty.open_topped
                                        || ty.weapon_list.iter().flatten().any(|name| {
                                            rules.weapon(name).is_some_and(|w| w.damage > 0)
                                        }))
                            })
                    })
            })
            .take(2 * count as usize)
            .count();
        if deployed < 2 * count as usize {
            return None;
        }
    }
    // Extra factories are inserted independently of commander priorities.
    // Leave the third slot for technology if this country has a lab path.
    if count >= 2
        && house.plays_commander()
        && ai_rules
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen && t.smart_macro)
        && crate::sim::ai_buildable::first_buildable_from_array(
            rules,
            &rules.build_tech_types,
            interner.resolve(house.house_type_id()),
            house.side_index(),
            session.game_options().super_weapons,
        )
        .is_some_and(|lab| {
            use crate::sim::production::{RequirementStatus, requirements_met};
            // The radar may still be missing. Ignore that prerequisite,
            // but respect disabled types, scenario bans and build limits.
            matches!(
                requirements_met(
                    &substrate.entities,
                    interner,
                    type_tech_levels,
                    session,
                    debug_tools,
                    houses,
                    rules,
                    owner,
                    house,
                    lab,
                ),
                RequirementStatus::Complete | RequirementStatus::Overridden
            ) && can_build(
                &substrate.entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                houses,
                triggers,
                ext_modules,
                rules,
                owner,
                lab,
                true,
                false,
            ) == CanBuild::Yes
                && find_factory(
                    &substrate.entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    houses,
                    triggers,
                    ext_modules,
                    rules,
                    owner,
                    lab,
                    false,
                    true,
                    false,
                )
                .is_some()
        })
        && !substrate
            .entities
            .owned_ids(owner, EntityCategory::Structure)
            .iter()
            .any(|&id| {
                substrate
                    .entities
                    .get_with_core(id)
                    .is_some_and(|(obj, core)| {
                        core.is_alive()
                            && !core.status().in_limbo()
                            && !core.status().is_dying()
                            && crate::sim::world::entity_object_type(interner, obj, rules)
                                .is_some_and(|ty| {
                                    rules
                                        .build_tech_types
                                        .iter()
                                        .any(|name| name.eq_ignore_ascii_case(&ty.id))
                                })
                    })
            })
    {
        return None;
    }
    // Without `skip_tech` CanBuild asks the technology and country gates and
    // answers a computer house Yes there; with it, only the build limit.
    let may_build = |skip_tech| {
        can_build(
            &substrate.entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            factory,
            skip_tech,
            false,
        ) == CanBuild::Yes
    };
    if !may_build(false)
        || !may_build(true)
        || !house.commander_uses_player_rules(session.rule_policy())
            && npatch_ai_limit_reached(interner, houses, rules, owner, factory)
        || !owns_prerequisites(&substrate.entities, interner, rules, house, factory)
    {
        return None;
    }
    // At the first node not standing, but after the war factories it plans,
    // so one that finds no site is known as the extra one
    // ([`vera_extra_factory_node`]) and waits at the end of the plan.
    let after_factories = planned_after(nodes, factory.base_plan_type_index);
    let at = nodes
        .iter()
        .position(|node| !stands(node))
        .unwrap_or(nodes.len())
        .max(1)
        .max(after_factories);
    Some((at, factory.base_plan_type_index))
}

/// VERA improvement (docs/en/vera-ai.md, `IslandFactories=`): the most war
/// factories a house VERA AI's commander plays plans in all while its land
/// army reaches no enemy; `None` while it does, before it knows, or with the
/// key off.
fn island_factories(house: &crate::sim::house_state::HouseState, rules: &RuleSet) -> Option<i32> {
    let most = house
        .ai_rules(rules)
        .vera_brain_tuning()
        .map_or(0, |tuning| tuning.island_factories);
    (most > 0
        && house
            .vera_commander()
            .is_some_and(|commander| commander.army.land_reach == Some(false)))
    .then_some(most)
}

/// The plan index after the last node of `type_index`, 0 without one.
fn planned_after(nodes: &[BasePlanNode], type_index: i32) -> usize {
    nodes
        .iter()
        .rposition(|node| node.type_or_control == type_index)
        .map_or(0, |index| index + 1)
}

/// VERA improvement: whether plan node `index` is an extra war factory of a
/// house whose `WarFactoryCounts=` plans more than one: a `BuildWeapons=`
/// type with a node of the same type before it.
fn vera_extra_factory_node(
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let counts = house.ai_rules(rules).vera_war_factory_counts();
    if counts.is_none_or(|counts| house.difficulty_value(counts) <= 1) {
        return false;
    }
    let nodes = house.base_plan().nodes();
    let Some(node) = nodes.get(index) else {
        return false;
    };
    rules
        .building_type_at(node.type_or_control)
        .is_some_and(|ty| {
            rules
                .build_weapons_types
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&ty.id))
        })
        && nodes[..index]
            .iter()
            .any(|earlier| earlier.type_or_control == node.type_or_control)
}

/// Original gamemd.exe HouseClass::AI_ScanBasePerimeter5082C0. Grow the
/// reservation rectangle, scan its four edges, then append all walls before
/// all gates. No RNG draw, timer write or detach belongs to this helper.
/// Native+5764 staging is raw-save-only (BaseSave42F070/Load42EE30); every
/// call overwrites it before use. Only the committed+5754 bounds are needed
/// after return, including for a later expansion after loading.
fn scan_base_perimeter(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &mut Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
) {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::map::resolved_terrain::NativeCellQuery;

    let (Some(house), Some(terrain)) = (houses.get(&owner), resolved_terrain) else {
        // Mapless component fixtures have no native CellClass receiver.
        return;
    };
    let country = interner.resolve(house.house_type_id());
    //5083EF..508443: ConcreteWalls, EWGates, NSGates. This is5051E0's
    // country/side predicate, not the different50C340 wall_type lookup.
    let [wall_type, ew_gate, ns_gate] = [
        &rules.concrete_wall_types,
        &rules.ew_gate_types,
        &rules.ns_gate_types,
    ]
    .map(|types| {
        crate::sim::ai_buildable::first_buildable_from_array(
            rules,
            types,
            country,
            house.side_index(),
            session.game_options().super_weapons,
        )
        .and_then(|ty| rules.building_type_index(&ty.id))
    });
    let (x, y, width, height) = house.base_reservation().bounds();
    let grown = (
        x.wrapping_sub(1),
        y.wrapping_sub(1),
        width.wrapping_add(2),
        height.wrapping_add(2),
    );
    let left = grown.0 as i16;
    let top = grown.1 as i16;
    let right = grown.0.wrapping_add(grown.2) as i16;
    let bottom = grown.1.wrapping_add(grown.3).wrapping_sub(1) as i16;
    let cells = NativeCellQuery::canonical(terrain);
    let center = house.base_plan_center();
    let center = cells.lookup((center.0 as i16, center.1 as i16));
    let center_level = i32::from(cells.ground_fields(center).0 as i8);
    let mut nodes = (Vec::new(), Vec::new());
    //508338..5083EB, tables7EA790/7EA7A0: corners occur on the horizontal
    // edges only. Native word additions wrap at every coordinate step.
    for (start, end, step, outside, gate_type) in [
        ((left, top), (right, top), (1, 0), (0, -1), ew_gate),
        ((left, bottom), (right, bottom), (1, 0), (0, 1), ew_gate),
        (
            (left, top.wrapping_add(1)),
            (left, bottom),
            (0, 1),
            (-1, 0),
            ns_gate,
        ),
        (
            (right.wrapping_sub(1), top.wrapping_add(1)),
            (right.wrapping_sub(1), bottom),
            (0, 1),
            (1, 0),
            ns_gate,
        ),
    ] {
        let mut cell = start;
        let mut run_start = start;
        let mut run_length = 0;
        let mut soft_breaks = 0;
        while cell != end {
            //5084E7..50860A evaluates every query before classifying the
            // break. Retain both identities across the shared-Dummy stamps.
            let current = cells.lookup(cell);
            let outer = cells.lookup((
                cell.0.wrapping_add(outside.0),
                cell.1.wrapping_add(outside.1),
            ));
            let height_clear =
                (i32::from(cells.ground_fields(current).0 as i8) - center_level).abs() <= 2;
            let lands = [cells.land_type(current), cells.land_type(outer)];
            let land_clear = lands.into_iter().all(|land| !matches!(land, 2 | 3 | 8));
            let overlay_clear = cell_overlay(resolved_terrain, overlays, current)
                .overlay_id
                .is_none();
            let building_clear = [current, outer].into_iter().all(|identity| {
                if let NativeCellIdentity::Real(_) = identity {
                    let (x, y) = cells.coord(identity);
                    occupancy
                        .first_building_on_layer(x as u16, y as u16, MovementLayer::Ground)
                        .is_none()
                } else {
                    true
                }
            });
            let terrain_clear = [current, outer].into_iter().all(|identity| {
                if let NativeCellIdentity::Real(_) = identity {
                    let (x, y) = cells.coord(identity);
                    terrain_objects.id_at((x as u16, y as u16)).is_none()
                } else {
                    true
                }
            });
            let slope_clear = cells.ground_fields(current).1 == 0;
            // Map578460 mode1 performs another lookup of the requested cell.
            let in_playfield = crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                (i32::from(cell.0), i32::from(cell.1)),
                playfield_bounds,
                Some(terrain),
                Some(&cells),
            );
            let hard_break =
                !height_clear || !land_clear || !building_clear || !terrain_clear || !in_playfield;
            if !hard_break && overlay_clear && slope_clear {
                if run_length == 0 {
                    run_start = cell;
                }
                run_length += 1;
            } else {
                //508672..5086E7: overlay/slope breaks flush short runs as
                // walls and suppress a gate at the following hard break.
                let gate_allowed = hard_break && soft_breaks == 0;
                if hard_break {
                    soft_breaks = 0;
                } else {
                    soft_breaks += 1;
                }
                if (run_length >= 5 || !gate_allowed)
                    && !append_perimeter_run(
                        &mut nodes,
                        run_start,
                        step,
                        run_length,
                        gate_allowed,
                        (wall_type, gate_type),
                    )
                {
                    return;
                }
                run_length = 0;
            }
            cell = (cell.0.wrapping_add(step.0), cell.1.wrapping_add(step.1));
        }
        //5088D8..508A96 always permits a gate in a long trailing run,
        // independently of the edge's earlier soft-break counter.
        if run_length >= 5
            && !append_perimeter_run(
                &mut nodes,
                run_start,
                step,
                run_length,
                true,
                (wall_type, gate_type),
            )
        {
            return;
        }
    }
    let house = houses.get_mut(&owner).expect("retained perimeter owner");
    //508ABA..508BA0 appends after every preexisting node, walls then gates.
    for node in nodes.0.into_iter().chain(nodes.1) {
        let plan = house.base_plan_mut();
        plan.insert(plan.nodes().len(), node);
    }
    house
        .base_reservation_mut()
        .commit_perimeter_expansion(grown);
}

/// Shared internal/trailing run emission of ScanBasePerimeter5086AD..508A90.
/// A gate begins at length/2-1 and consumes three cells. Native null Type
/// dereferences terminate execution; the caller drops the uncommitted scan.
fn append_perimeter_run(
    nodes: &mut (Vec<BasePlanNode>, Vec<BasePlanNode>),
    mut cell: (i16, i16),
    step: (i16, i16),
    length: i32,
    gate_allowed: bool,
    (wall_type, gate_type): (Option<i32>, Option<i32>),
) -> bool {
    let mut index = 0;
    while index < length {
        let is_gate = gate_allowed && index == length / 2 - 1;
        let Some(type_or_control) = (if is_gate { gate_type } else { wall_type }) else {
            return false;
        };
        let node = BasePlanNode {
            type_or_control,
            packed_cell: pack_base_plan_cell(i32::from(cell.0), i32::from(cell.1)),
            filled: false,
            retry_count: 0,
        };
        let advance = if is_gate {
            nodes.1.push(node);
            3
        } else {
            nodes.0.push(node);
            1
        };
        index += advance;
        cell = (
            cell.0.wrapping_add(step.0.wrapping_mul(advance as i16)),
            cell.1.wrapping_add(step.1.wrapping_mul(advance as i16)),
        );
    }
    true
}

/// The power splice gates of `AI_Choose_Building` (`0x004FE6F6..0x004FE8A6`):
/// the building's drain would exceed the house's output less its spare power
/// (`+0x160B4`, [`PowerState::power_surplus`]: zero unless Phobos'
/// `EnablePowerSurplus` is on), it is not a `BuildConst=` type,
/// it drains power, no blackout remains and no powered building is being
/// drained (`+0x577B`). Returns the plant's BuildingType index: the side 0
/// house's `GDIPowerPlant=`, the side 2 house's `ThirdPowerPlant=`, any other
/// side's `NodAdvancedPower=` when `0x00505360` admits it, else
/// `NodRegularPower=`. In a game read the Ares way, [`ares_power_plant`]
/// chooses instead. Original RA2 (game.exe `AI_Choose_Building @
/// 0x004E9660`, `0x004E9985..0x004E9A95`) has neither the blackout nor the
/// drained-building gate, and every side but 0 takes the Nod branch.
///
/// [`PowerState::power_surplus`]: crate::sim::power_system::PowerState::power_surplus
fn power_plant_to_splice(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &Houses,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> Option<i32> {
    let side = houses.get(&owner)?.side_index();
    let unpowered = PowerState::default();
    let power = power_states.get(&owner).unwrap_or(&unpowered);
    if !building_needs_power_splice(power, rules, session, 0, ty) {
        return None;
    }
    if rules.ares_form() {
        ares_power_plant(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            rng,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            side,
        )
    } else {
        let plants = &rules.general.building_types;
        let index = |name: Option<&str>| name.and_then(|name| rules.building_type_index(name));
        // A missing plant is dereferenced natively (module residual): no splice.
        match side {
            0 => index(plants.gdi_power_plant.as_deref()),
            2 if !rules.ra2() => index(plants.third_power_plant.as_deref()),
            // `0x004FE7A7..0x004FE85D`: the list handed to `0x00505360` holds
            // the house's BuildingClass objects (`+0x6C`, reversed) where the
            // helper compares BuildingTypes, so a prerequisite never matches
            // and the advanced plant passes only when it has no prerequisite
            // (`+0x648`, `0x00505368..0x00505379`). Retail NANRCT needs NATECH
            // and NACNST, so every such house splices NAPOWR. Fix Original
            // Gameplay Bugs hands it the types of those buildings
            // ([`RuleSet::fixes_original_ai_advanced_power`]).
            _ => index(plants.nod_advanced_power.as_deref())
                .filter(|&advanced| {
                    rules.building_type_at(advanced).is_some_and(|advanced| {
                        let commander = houses.get(&owner).filter(|house| {
                            house.plays_commander()
                                && house
                                    .ai_rules(rules)
                                    .vera_brain_tuning()
                                    .is_some_and(|t| t.power_margin)
                        });
                        if commander.is_some_and(|house| {
                            use crate::sim::ai_buildable::{CountryBuildMasks, candidate_allowed};
                            let country = interner.resolve(house.house_type_id());
                            advanced.power <= 0
                                || (advanced.naval && !house.ai_production().naval_allowed())
                                || !candidate_allowed(
                                    advanced,
                                    CountryBuildMasks::for_country(rules, country),
                                    side,
                                    session.game_options().super_weapons,
                                    rules,
                                )
                                || house.base_plan().nodes().iter().any(|node| {
                                    node.type_or_control == advanced.base_plan_type_index
                                        && node.retry_count
                                            >= crate::sim::commander_state::FAILED_SITES
                                })
                        }) {
                            return false;
                        }
                        if rules.fixes_original_ai_advanced_power() || commander.is_some() {
                            can_splice_advanced_power(
                                entities,
                                interner,
                                type_tech_levels,
                                production,
                                session,
                                debug_tools,
                                houses,
                                triggers,
                                ext_modules,
                                rules,
                                owner,
                                advanced,
                            )
                        } else {
                            advanced.prerequisite.is_empty()
                        }
                    })
                })
                .or_else(|| index(plants.nod_regular_power.as_deref())),
        }
    }
}

/// For a commander maintaining a power reserve or a game with the original
/// advanced power fix enabled, check whether house `owner`
/// owns every `Prerequisite=` of `advanced` ([`prerequisites_satisfied`]) and
/// can legally construct `advanced` (tech level, country/owner gates, build
/// limits, and NPatch limits), falling back to `NodRegularPower=` otherwise so
/// tech-locked or capped plants never stall base construction.
///
/// [`prerequisites_satisfied`]: crate::sim::base_plan_generation::prerequisites_satisfied
fn can_splice_advanced_power(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    advanced: &ObjectType,
) -> bool {
    use crate::sim::ai_buildable::{house_country_bit, owner_allows};
    use crate::sim::production::{
        CanBuild, can_build, npatch_ai_limit_reached, player_factory_for_new_order,
    };
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let owned: Vec<&ObjectType> = house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(|&id| {
            interner.object_type_in_category(
                entities.get(id)?.type_ref(),
                ObjectCategory::Building,
                rules,
            )
        })
        .collect();
    if !crate::sim::base_plan_generation::prerequisites_satisfied(advanced, &owned, rules) {
        return false;
    }
    if house.commander_uses_player_rules(session.rule_policy()) {
        return player_factory_for_new_order(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            advanced,
        )
        .is_some();
    }
    let country_bit = house_country_bit(rules, interner.resolve(house.house_type_id()));
    let may_build = |skip_tech| {
        can_build(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            advanced,
            skip_tech,
            true,
        ) == CanBuild::Yes
    };
    owner_allows(advanced, country_bit, rules)
        && may_build(false)
        && may_build(true)
        && !npatch_ai_limit_reached(interner, houses, rules, owner, advanced)
}

/// Ares 3.0 replaces the stock choice (`0x004FE782`, six bytes, resuming at
/// `0x004FE893` with the plant in EDI) for every house with its hook body
/// `0x1001DDC0`. The candidates are `GetPowerplants @ 0x1001BD20`
/// ([`RuleSet::ares_power_plants`]: the country's `AI.PowerPlants=`, else the
/// side's `[General]` plants). It keeps those CanBuild `0x10021B00(house,
/// type, 0, 1)` answers 1 and `0x10021CA0` admits (the house owns the type's
/// prerequisites, [`owns_prerequisites`]), in list order, and draws
/// `Randomizer(0, count-1)` on Scenario+0x218 (`0x1000AC70` ->
/// `0x0065C7E0`, which draws nothing for one) to pick one. When none passes
/// it takes the first candidate (`0x1001DEA2..0x1001DEC6`, logged "Fall back
/// to the first one").
///
/// [`owns_prerequisites`]: crate::sim::production::owns_prerequisites
fn ares_power_plant(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    side: i32,
) -> Option<i32> {
    use crate::sim::production::{CanBuild, can_build, owns_prerequisites};
    let house = houses.get(&owner)?;
    let candidates = rules.ares_power_plants(interner.resolve(house.house_type_id()), side);
    let buildable: Vec<i32> = candidates
        .iter()
        .copied()
        .filter(|&index| {
            rules.building_type_at(index).is_some_and(|plant| {
                can_build(
                    entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    houses,
                    triggers,
                    ext_modules,
                    rules,
                    owner,
                    plant,
                    false,
                    true,
                ) == CanBuild::Yes
                    && owns_prerequisites(entities, interner, rules, house, plant)
            })
        })
        .collect();
    if buildable.is_empty() {
        // No candidate at all is fatal natively (`0x1001DEF6`, a module
        // residual); VERA splices nothing.
        return candidates.first().copied();
    }
    let last = buildable.len() as i32 - 1;
    let picked = rng.next_range_i32_inclusive(0, last);
    buildable.get(picked as usize).copied()
}

/// What the Construction Yard's exit answers `Factory_AI`
/// (`BuildingClass::Exit_Object @ 0x00443C60`'s return value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildingExit {
    /// 0: nothing was placed; the yard abandons the object.
    Failed,
    /// 1: units were told to clear the site; the yard tries again later.
    TryLater,
    /// 2: the building stands, or its wall is stamped.
    Placed,
}

/// The building case of `BuildingClass::Exit_Object @ 0x00443C60`
/// (`0x00444F19..0x00445696`): yard `factory` places its finished building
/// `product`. The prelude that marks the product a playfield member
/// (`0x00443C81`) is the caller's (`production_queue::exit_produced_object`);
/// a placement's Unlimbo then sets it exactly.
///
/// A human's yard places nothing. Otherwise the exit steps the production
/// mode, forgets the building choice and looks up the product's open node
/// ([`find_node`]). The site is the node's cell while a reservation of the
/// house lies near it, else a new one that the node keeps ([`building_site`]).
/// Units in the way are told to leave (`Flush_For_Placement`): the yard tries
/// later and the node counts a failure. Anything else in the way, or a refused
/// placement, fails ([`forget_failed_site`]).
pub(crate) fn exit_building(
    sim: &mut Simulation,
    rules: &RuleSet,
    factory: u64,
    product: u64,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> BuildingExit {
    let Some(owner) = sim.substrate.entities.get(factory).map(|yard| yard.owner()) else {
        return BuildingExit::Failed;
    };
    let policy = sim.session.rule_policy();
    // `0x00444F19..0x00444F2A` (`0x0050B730`).
    if sim
        .houses
        .get(&owner)
        .is_none_or(|house| house.is_controlled_by_human(policy))
    {
        return BuildingExit::Failed;
    }
    let Some(ty) = sim
        .substrate
        .entities
        .get(product)
        .and_then(|object| sim.object_type(object.type_ref(), rules))
    else {
        return BuildingExit::Failed;
    };
    economy_state_machine(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &sim.power_states,
        rules,
        owner,
        true,
    );
    if !rules.general.building_production_queue
        && let Some(house) = sim.houses.get_mut(&owner)
    {
        house.ai_production_mut().clear_building_choice();
    }
    let result = exit_building_placement(sim, rules, owner, ty, product, registry, effects);
    if result == BuildingExit::Placed
        && let Some(house) = sim.houses.get_mut(&owner)
        && (opening_production(&sim.session, house, rules)
            || (house
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|t| t.next_gen && t.smart_macro)
                && house
                    .vera_commander()
                    .and_then(|state| state.wanted_building)
                    == Some(ty.base_plan_type_index)))
        && let Some(state) = house.vera_commander_mut()
    {
        state.next_think = sim.session.battle_frame();
    }
    if rules.general.building_production_queue {
        if let Some(house) = sim.houses.get_mut(&owner) {
            house.prune_ai_building_queue();
        }
        let promote = matches!(result, BuildingExit::Placed)
            && can_promote_queued_building(
                &sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.houses,
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                rules,
                owner,
                registry,
                Some(&sim.house_alliances),
            );
        if let Some(house) = sim.houses.get_mut(&owner) {
            house.ai_production_mut().advance_building_choice(promote);
        }
    }
    result
}

fn exit_building_placement(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    product: u64,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> BuildingExit {
    let policy = sim.session.rule_policy();
    // `0x0042EB20` with the product type's index (`+0xDF8`): the node or none.
    let node = rules.building_type_index(&ty.id).and_then(|index| {
        find_node_with(
            &sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            sim.map.overlay_grid.as_ref(),
            rules,
            owner,
            index,
            registry,
            None,
            Some(&sim.house_alliances),
        )
    });
    // Phobos `BuildingClass_KickOutUnit_CleanUpAIBuildingSpace @ 0x4451F8`:
    // `AIForbidConYard=yes` marks the node `Find_Node` returned and fails the
    // build before any site search; the `BuildFailed` path at `0x445696`
    // keeps the node. A null node is not marked.
    if rules.phobos() && rules.general.ai_forbid_con_yard && ty.construction_yard {
        if let Some(index) = node
            && let Some(house) = sim.houses.get_mut(&owner)
        {
            house.base_plan_mut().mark_placed(index);
        }
        return BuildingExit::Failed;
    }
    // An upgrade needs the occupied cell. Searching for an empty site or
    // clearing the foundation loses the planned host. The shared Unlimbo
    // path validates the live host, installs the upgrade and consumes the
    // product, so it has no construction mission or slave hand-off.
    if ty.building_upgrade().host().is_some() {
        let Some(index) = node else {
            return BuildingExit::Failed;
        };
        let order = plan_node(&sim.houses, owner, index);
        let Some(packed) = planned_upgrade_site(
            &sim.substrate,
            &sim.interner,
            &sim.houses,
            rules,
            owner,
            index,
            ty,
            Some(&sim.house_alliances),
        ) else {
            return BuildingExit::Failed;
        };
        let Some((x, y)) = map_cell(packed) else {
            return BuildingExit::Failed;
        };
        let z = terrain_cell_level(sim.map.resolved_terrain.as_ref(), x, y).unwrap_or(0);
        if sim
            .reveal_constructed_object_at_height(
                product,
                x,
                y,
                0,
                z,
                PlacementEvidence::EvaluateMark,
                rules,
                effects,
            )
            .is_none()
        {
            return BuildingExit::Failed;
        }
        // Bind a generated order only after installation. Leaving it
        // unbound would spread one upgrade to every future host.
        if order.packed_cell == 0
            && let Some(house) = sim.houses.get_mut(&owner)
        {
            house.base_plan_mut().assign_site(index, packed);
        }
        if rules.npatch()
            && let Some(house) = sim.houses.get_mut(&owner)
        {
            house
                .ai_production_mut()
                .release_parallel(ObjectCategory::Building, false);
        }
        return BuildingExit::Placed;
    }
    let house = &sim.houses[&owner];
    let commander = house.plays_commander();
    let player_rules = house.commander_uses_player_rules(policy);
    // A replay of recorded actions takes the site its commander chose.
    // Reserve an impossible site in the recorded decision for a placement
    // retry. Playback does not run the live commander.
    use crate::sim::computer_inputs::HOLD_SITE as HOLD;
    let Some(site) = sim.computer_site(rules, owner, product, |sim| {
        // A capture or another yard can finish the same technology after
        // production started. Record the refusal like any other failed site.
        if !module_claims(
            &sim.houses,
            &sim.ext_modules,
            owner,
            vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
        ) && redundant_tech(
            &sim.substrate,
            &sim.interner,
            &sim.houses[&owner],
            rules,
            owner,
            ty,
        ) {
            return None;
        }
        // VERA improvement (docs/en/vera-ai.md, `TechWalls=`): a wall built by a
        // `TechWalls=` house locks strictly to its planned ring cell beside a live
        // building of its own; otherwise it is abandoned instead of falling back to
        // the base search and scattering stray walls.
        let locked_wall_site = match crate::sim::ai_tech_sites::planned_tech_wall_site(
            &sim.substrate,
            &sim.houses,
            rules,
            owner,
            ty,
            node,
        ) {
            Some(Ok(cell))
                if !player_rules || sim.player_build_area_admits(rules, owner, ty, cell) =>
            {
                Some(cell)
            }
            Some(_) => {
                forget_failed_site(&mut sim.houses, rules, owner, node, (0, 0));
                return None;
            }
            None => None,
        };
        // VERA improvement (docs/en/vera-ai.md, `RefineryAtOre=`): a house VERA
        // AI's commander plays puts a refinery by the ore no refinery of it
        // serves yet ([`refinery_ore_site`]).
        let vera_site = if locked_wall_site.is_some() {
            None
        } else {
            let house = &sim.houses[&owner];
            let brain = house.vera_commander();
            let reservation = brain.and_then(|s| s.outpost_refinery).filter(|r| {
                crate::sim::commander_bridge::stationary_refinery(ty)
                    && r.product.is_none_or(|p| p == product)
                    && !module_claims(
                        &sim.houses,
                        &sim.ext_modules,
                        owner,
                        vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
                    )
            });
            let ore_site = refinery_ore_site(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.house_alliances,
                &sim.houses,
                &sim.map,
                rules,
                owner,
                ty,
                crate::sim::ai_ore_sites::SITE_MIN_VALUE,
                reservation.map(|r| r.goal),
            );
            if let Some(trip) = reservation
                && ore_site.is_none()
            {
                let blocked = !house.ai_production().queued_buildings().is_empty()
                    || brain
                        .and_then(|s| s.wanted_building)
                        .and_then(|i| rules.building_type_at(i))
                        .is_some_and(|t| !t.refinery);
                let age = sim.session.battle_frame().checked_sub(trip.since);
                if blocked || age.is_none_or(|frames| frames >= 1200) {
                    return None;
                }
                return Some(HOLD);
            }
            // VERA improvement (docs/en/vera-ai.md, `TechSiting=`): a house VERA
            // AI's commander plays puts a tech building where it is safest from what
            // it knows (`sim::ai_tech_sites`).
            ore_site.or_else(|| {
                let test = OpenSiteTest {
                    bounds: sim.playfield_bounds(),
                    placement_depth: sim.object_placement_scope_depth(),
                    substrate: &sim.substrate,
                    interner: &sim.interner,
                    terrain_objects: &sim.terrain_objects,
                    session: &sim.session,
                    debug_tools: &sim.debug_tools,
                    alliances: &sim.house_alliances,
                    houses: &sim.houses,
                    map: &sim.map,
                    terrain: sim.map.resolved_terrain.as_ref()?,
                    rules,
                    owner,
                    ty,
                };
                gap_site(&test, &sim.power_states, &sim.ext_modules).or_else(|| {
                    let control = !module_claims(
                        test.houses,
                        &sim.ext_modules,
                        owner,
                        vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
                    );
                    crate::sim::ai_tech_sites::tech_site(&test, control)
                })
            })
        };
        let vera_site = if player_rules
            && locked_wall_site.is_none()
            && vera_site.is_none()
            && (ty.naval
                || ty.power > 0
                    && ty.base_normal
                    && crate::sim::commander_bridge::safe_shore_power(rules, ty))
            && sim.houses[&owner]
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|t| t.next_gen)
        {
            sim.map.resolved_terrain.as_ref().and_then(|terrain| {
                let test = OpenSiteTest {
                    bounds: sim.playfield_bounds(),
                    placement_depth: sim.object_placement_scope_depth(),
                    substrate: &sim.substrate,
                    interner: &sim.interner,
                    terrain_objects: &sim.terrain_objects,
                    session: &sim.session,
                    debug_tools: &sim.debug_tools,
                    alliances: &sim.house_alliances,
                    houses: &sim.houses,
                    map: &sim.map,
                    terrain,
                    rules,
                    owner,
                    ty,
                };
                let memory = test.houses.get(&owner)?.vera_commander().map(|c| &c.memory);
                shore_yard_site(&test, false, memory).map(|choice| choice.0)
            })
        } else {
            vera_site
        };
        if let Some(open) = vera_site
            && let Some(index) = node
            && let Some(house) = sim.houses.get_mut(&owner)
        {
            house.base_plan_mut().assign_site(
                index,
                pack_base_plan_cell(i32::from(open.0), i32::from(open.1)),
            );
        }
        let site = locked_wall_site.or(vera_site).unwrap_or_else(|| {
            building_site(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.base_reservations,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules,
                owner,
                ty,
                node,
            )
        });
        // VERA improvement (docs/en/vera-ai.md): where the retail search finds no
        // site (or places a door/dock touching a tech wall), a house VERA AI's
        // commander plays takes an open one ([`open_site`]).
        let building_site_invalid =
            site == (0, 0) || player_rules && !sim.player_build_area_admits(rules, owner, ty, site);
        let touches_tech_wall = vera_site.is_none()
            && crate::sim::ai_tech_sites::door_touches_tech_wall(
                &sim.houses,
                &sim.map,
                rules,
                owner,
                ty,
                site,
            );
        let retry_shipyard = ty.naval
            && player_rules
            && node.is_some_and(|i| plan_node(&sim.houses, owner, i).retry_count > 0);
        let needs_open_site = locked_wall_site.is_none()
            && vera_site.is_none()
            && (building_site_invalid
                || touches_tech_wall
                || retry_shipyard
                || near_pending_refinery(
                    &sim.houses,
                    owner,
                    sim.session.battle_frame(),
                    rules,
                    ty,
                    site,
                ));
        let site = if commander && needs_open_site {
            match open_site(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.house_alliances,
                &sim.houses,
                &sim.map,
                rules,
                owner,
                ty,
            ) {
                Some(open) => {
                    if let Some(index) = node
                        && let Some(house) = sim.houses.get_mut(&owner)
                    {
                        house.base_plan_mut().assign_site(
                            index,
                            pack_base_plan_cell(i32::from(open.0), i32::from(open.1)),
                        );
                    }
                    open
                }
                None if player_rules && building_site_invalid => {
                    forget_failed_site(&mut sim.houses, rules, owner, node, site);
                    return None;
                }
                None => site,
            }
        } else {
            site
        };
        // VERA improvement (docs/en/vera-ai.md, `SafeFactorySites=`): a naval
        // yard or war factory that enemy ships it knows of would have under
        // their guns goes up where none reaches, if such a site is open
        // ([`safe_factory_site`]).
        let site = match safe_factory_site(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.house_alliances,
            &sim.houses,
            &sim.map,
            rules,
            owner,
            ty,
            site,
        ) {
            Some(safe) => {
                if let Some(index) = node
                    && let Some(house) = sim.houses.get_mut(&owner)
                {
                    house.base_plan_mut().assign_site(
                        index,
                        pack_base_plan_cell(i32::from(safe.0), i32::from(safe.1)),
                    );
                }
                safe
            }
            None => site,
        };
        Some(site)
    }) else {
        return BuildingExit::Failed;
    };
    if site == HOLD {
        return BuildingExit::TryLater;
    }
    // VERA improvement (docs/en/vera-ai.md, `TechWalls=`): a tech wall that
    // would stand, or fill, at the door or dock of a building that came
    // beside its ring first is dropped.
    if crate::sim::ai_tech_sites::wall_by_door(
        &sim.substrate,
        &sim.interner,
        &sim.houses,
        rules,
        owner,
        ty,
        site,
    ) || crate::sim::ai_tech_sites::fill_by_door(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.map,
        rules,
        registry,
        owner,
        ty,
        site,
    ) {
        forget_failed_site(&mut sim.houses, rules, owner, node, site);
        return BuildingExit::Failed;
    }
    // Phobos `AICleanWallNode=yes` (`0x4451F8`): a wall with no
    // `ProtectWithWall=` building among its eight neighbours is refused; the
    // `0x4454E6` failure path removes the wall node.
    if rules.phobos()
        && rules.general.ai_clean_wall_node
        && ty.wall
        && !wall_protected_by_neighbour(
            &sim.substrate.entities,
            &sim.interner,
            &sim.substrate.occupancy,
            rules,
            site,
        )
    {
        forget_failed_site(&mut sim.houses, rules, owner, node, site);
        return BuildingExit::Failed;
    }
    let flush = flush_for_placement(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        &sim.houses,
        sim.map.overlay_grid.as_ref(),
        rules,
        ty,
        site,
        owner,
    );
    sim.apply_call_follow_ups(rules, effects);
    match flush {
        Flush::Scattered => {
            // `0x00445237..0x004452C3`.
            if let Some(index) = node
                && let Some(house) = sim.houses.get_mut(&owner)
            {
                house.base_plan_mut().count_placement_failure(
                    index,
                    sim.session.rule_policy().ai_base(),
                    rules.general.maximum_building_placement_failures,
                );
            }
            BuildingExit::TryLater
        }
        Flush::Blocked => {
            forget_failed_site(&mut sim.houses, rules, owner, node, site);
            BuildingExit::Failed
        }
        Flush::Clear => {
            if !place_building(sim, rules, owner, ty, product, site, registry, effects) {
                forget_failed_site(&mut sim.houses, rules, owner, node, site);
                return BuildingExit::Failed;
            }
            carry_wall_tower_site(&mut sim.houses, rules, owner, ty, node, site);
            // VERA improvement (docs/en/vera-ai.md, `TechWalls=`).
            crate::sim::ai_tech_sites::plan_tech_walls(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.house_alliances,
                &mut sim.houses,
                &sim.map,
                rules,
                owner,
                ty,
                site,
                node,
                registry,
            );
            log::info!(
                "{} placed {} at ({}, {})",
                sim.house_display_name(owner),
                ty.id,
                site.0,
                site.1
            );
            BuildingExit::Placed
        }
    }
}

/// VERA improvement (docs/en/vera-ai.md): the cells out from its plan centre
/// that a house VERA AI's commander plays looks for an open site.
const OPEN_SITE_REACH: i32 = 20;

/// VERA improvement (docs/en/vera-ai.md): where the retail search found no site
/// for `ty`, the site nearest the plan centre, ring by ring out to
/// `OPEN_SITE_REACH` cells, where the house's player could place it by hand
/// (within its build area, `Simulation::is_within_build_area`, on ground that
/// takes it, `can_place_building_at`), with a ring of one cell round the
/// foundation free of buildings and terrain objects for units to pass, and
/// within two levels of the centre as the retail search keeps it. The retail
/// search also keeps its border clear of slopes, overlays and the cells the
/// base plan reserves, and tries only sites off the base's edge; this one
/// does not, so on a cramped or hilly base a big building still finds room.
/// A player-rules commander also searches its construction areas for a legal naval site.
fn open_site(
    bounds: Option<PlayfieldBounds>,
    placement_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &Houses,
    map: &crate::sim::world::WorldMap,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> Option<(i16, i16)> {
    let house = houses.get(&owner)?;
    if ty.naval && !house.commander_uses_player_rules(session.rule_policy()) {
        return None;
    }
    let center = match house.base_plan_center() {
        (0, 0) => house.base_origin(),
        center => center,
    };
    let test = OpenSiteTest {
        bounds,
        placement_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        alliances,
        houses,
        map,
        terrain: map.resolved_terrain.as_ref()?,
        rules,
        owner,
        ty,
    };
    let (width, height) = crate::sim::ai_base_site::foundation_size(ty);
    // Ordinary factories, utilities and defenses may use a remote
    // construction area if no home site fits. Leave protected tech to
    // its own safety search. The provider cache must include both areas.
    let remote = house
        .ai_rules(rules)
        .vera_brain_tuning()
        .is_some_and(|t| t.next_gen)
        && !ty.wall
        && !ty.gate
        && !ty.refinery
        && !ty.construction_yard
        && crate::sim::superweapon::type_super_weapons(ty)
            .next()
            .is_none()
        && !crate::sim::ai_tech_sites::is_tech_building(ty);
    let provider_bounds = (!ty.naval && !remote && center != (0, 0)).then(|| {
        let expansion = build_area_provider_expansion(ty);
        let cx = i32::from(center.0);
        let cy = i32::from(center.1);
        let min_x = cx
            .saturating_sub(OPEN_SITE_REACH)
            .saturating_sub(width / 2)
            .saturating_sub(expansion);
        let min_y = cy
            .saturating_sub(OPEN_SITE_REACH)
            .saturating_sub(height / 2)
            .saturating_sub(expansion);
        let max_x = cx
            .saturating_add(OPEN_SITE_REACH)
            .saturating_sub(width / 2)
            .saturating_add(width.saturating_sub(1))
            .saturating_add(expansion);
        let max_y = cy
            .saturating_add(OPEN_SITE_REACH)
            .saturating_sub(height / 2)
            .saturating_add(height.saturating_sub(1))
            .saturating_add(expansion);
        (min_x, min_y, max_x, max_y)
    });
    let providers = crate::sim::production::BuildAreaProviders::of_in_bounds(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        session,
        debug_tools,
        alliances,
        houses,
        rules,
        owner,
        provider_bounds,
    );
    let walls = crate::sim::ai_tech_sites::ring_walls(&test);
    // A legal coastal footprint can still fail at placement. Vary the next
    // attempt among legal alternatives, falling back if the shore is narrow.
    let retry = if ty.naval && house.commander_uses_player_rules(session.rule_policy()) {
        house
            .base_plan()
            .nodes()
            .iter()
            .filter(|n| n.type_or_control == ty.base_plan_type_index)
            .map(|n| n.retry_count)
            .max()
            .unwrap_or(0)
    } else {
        0
    };
    let search = |anchor: (u16, u16), max_reach: i32| {
        let mut alternatives = Vec::new();
        if anchor == (0, 0) {
            return None;
        }
        let center = (i32::from(anchor.0), i32::from(anchor.1));
        let center_level = test.level(center.0, center.1);
        for reach in 0..=max_reach {
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    if dx.abs().max(dy.abs()) != reach {
                        continue;
                    }
                    let (x, y) = (center.0 + dx - width / 2, center.1 + dy - height / 2);
                    if let Some(site) =
                        test.admits_cached(x, y, center_level, Some(&providers), walls.as_ref())
                    {
                        if retry <= 0 {
                            return Some(site);
                        }
                        alternatives.push(site);
                        if alternatives.len() == 12 {
                            return Some(alternatives[retry as usize % 12]);
                        }
                    }
                }
            }
        }
        (!alternatives.is_empty()).then(|| alternatives[retry as usize % alternatives.len()])
    };
    if let Some(site) = search(center, OPEN_SITE_REACH) {
        return Some(site);
    }
    if !ty.naval && !remote {
        return None;
    }
    // A distant expansion or an allied construction area may be the first
    // part of this house's build area to reach a usable shore.
    let has_mobile = rules.has_mobile_base_normal();
    substrate.entities.iter_sorted().find_map(|(id, provider)| {
        let status = substrate.entities.status(id)?;
        let category = provider.category();
        if status.in_limbo() || status.is_dying() || (!category.is_structure() && !has_mobile) {
            return None;
        }
        let provider_type = crate::sim::world::entity_object_type(interner, provider, rules)?;
        if !ty.naval && (provider.owner() != owner || !provider_type.needs_engineer) {
            return None;
        }
        if !crate::sim::production::entity_provides_build_area_for_owner(
            provider,
            status,
            provider_type,
            interner,
            session,
            alliances,
            rules,
            owner,
        ) {
            return None;
        }
        let anchor = (provider.position.rx(), provider.position.ry());
        if anchor == center {
            return None;
        }
        let (w, h) = if category.is_structure() {
            provider_type.foundation.dimensions()
        } else {
            (1, 1)
        };
        let reach = crate::sim::production::build_area_reach_cells(ty)
            .saturating_add(i32::from(w.max(h)))
            .clamp(0, OPEN_SITE_REACH);
        search(anchor, reach)
    })
}

/// Compare all permitted construction areas, including captured derricks.
/// Prefer safe sites that open a new sea before expanding an existing one.
pub(crate) fn shore_yard_site(
    test: &OpenSiteTest<'_>,
    capacity: bool,
    memory: Option<&crate::sim::commander_state::Memory>,
) -> Option<((i16, i16), bool)> {
    use crate::rules::locomotor_type::MovementZone;
    use std::collections::{BTreeMap, BTreeSet};
    let (owner, ty, rules) = (test.owner, test.ty, test.rules);
    let house = test.houses.get(&owner)?;
    let map = test.map.zone_grid.as_ref()?.map_for(MovementZone::Water)?;
    let zone = |x: i32, y: i32| {
        let z = map.zone_at(
            u16::try_from(x).ok()?,
            u16::try_from(y).ok()?,
            MovementLayer::Ground,
        );
        (z != 0).then_some(z)
    };
    let mut covered = BTreeSet::new();
    for (e, status) in test
        .substrate
        .entities
        .values_of_category_with_status(EntityCategory::Structure)
    {
        if e.owner() != owner || status.in_limbo() || status.is_dying() {
            continue;
        }
        if let Some(b) = test.interner.object_type(e.type_ref(), rules)
            && b.naval
            && b.factory_type() == Some(FactoryType::UnitType)
        {
            let (w, h) = crate::sim::ai_base_site::foundation_size(b);
            if let Some(z) = zone(
                i32::from(e.position.rx()) + w / 2,
                i32::from(e.position.ry()) + h / 2,
            ) {
                covered.insert(z);
            }
        }
    }
    // Extend along a shore only with a regular utility building, after
    // the first yard ran out of legal sites. Never expose a reactor.
    if !ty.naval
        && (!covered.is_empty()
            || !house.base_plan().nodes().iter().any(|n| {
                n.retry_count > 0
                    && rules
                        .building_type_at(n.type_or_control)
                        .is_some_and(|b| b.naval)
            }))
    {
        return None;
    }
    let size = crate::sim::ai_base_site::foundation_size(ty);
    let boxes = crate::sim::ai_tech_sites::build_area_provider_boxes(test, size);
    let mut targets = BTreeSet::new();
    let mut guns = Vec::new();
    if let Some(memory) = memory {
        for obj in memory.objects.values().filter(|o| !o.lost) {
            let Some(b) = test.interner.object_type(obj.type_id, rules) else {
                continue;
            };
            let (x, y) = (i32::from(obj.cell.0), i32::from(obj.cell.1));
            if b.naval || obj.building && !b.wall && !b.insignificant {
                let r = if b.naval { 2 } else { 14 };
                for i in -r..=r {
                    for j in -r..=r {
                        if i * i + j * j <= r * r
                            && let Some(z) = zone(x + i, y + j)
                        {
                            targets.insert(z);
                        }
                    }
                }
            }
            let range = ground_reach(rules, b);
            if range > 0 {
                guns.push((x, y, range.min(64) + 2));
            }
        }
    }
    let providers = crate::sim::production::BuildAreaProviders::of_in_bounds(
        &test.substrate.occupancy,
        &test.substrate.entities,
        test.interner,
        test.session,
        test.debug_tools,
        test.alliances,
        test.houses,
        rules,
        owner,
        None,
    );
    let walls = crate::sim::ai_tech_sites::ring_walls(test);
    let mut checked = BTreeSet::new();
    let mut choices = BTreeMap::new();
    let origin = house.base_origin();
    for (x0, x1, y0, y1) in boxes {
        for x in x0.max(1)..=x1.min(i32::from(test.terrain.width()) - 1) {
            for y in y0.max(1)..=y1.min(i32::from(test.terrain.height()) - 1) {
                if !checked.insert((x, y)) {
                    continue;
                }
                let (cx, cy) = (x + size.0 / 2, y + size.1 / 2);
                let sea = zone(cx, cy);
                if ty.naval != sea.is_some() {
                    continue;
                }
                let Some(site) =
                    test.admits_cached(x, y, test.level(cx, cy), Some(&providers), walls.as_ref())
                else {
                    continue;
                };
                let exposed = guns
                    .iter()
                    .any(|&(a, b, r)| (cx - a).pow(2) + (cy - b).pow(2) <= r * r);
                let (z, distance) = if let Some(z) = sea {
                    (z, 0)
                } else {
                    if exposed {
                        continue;
                    }
                    let Some((r, z)) = (1i32..=10).find_map(|r| {
                        (-r..=r).find_map(|d| {
                            [(r, d), (-r, d), (d, r), (d, -r)]
                                .into_iter()
                                .find_map(|(i, j)| zone(cx + i, cy + j).map(|z| (r, z)))
                        })
                    }) else {
                        continue;
                    };
                    (z, r)
                };
                // A power plant only bridges the way to a sea worth sailing.
                if !ty.naval && !targets.contains(&z) {
                    continue;
                }
                let useful = targets.contains(&z) && !covered.contains(&z);
                let home = (cx - i32::from(origin.0)).abs() + (cy - i32::from(origin.1)).abs();
                let active = ty.naval && targets.contains(&z) && covered.contains(&z);
                let rank = if useful {
                    0
                } else if active {
                    1
                } else {
                    2
                };
                choices.insert(
                    (exposed, rank, distance, home, site),
                    useful || capacity && active,
                );
            }
        }
    }
    let first = choices.keys().next()?;
    let retry = house
        .base_plan()
        .nodes()
        .iter()
        .filter(|n| !n.filled && n.type_or_control == ty.base_plan_type_index)
        .map(|n| n.retry_count.max(0) as usize)
        .max()
        .unwrap_or(0);
    let peers = choices
        .iter()
        .take_while(|(k, _)| (k.0, k.1) == (first.0, first.1));
    let count = peers.clone().count();
    peers
        .skip(retry % count)
        .next()
        .map(|(k, &useful)| (k.4, useful && !first.0))
}

/// The test [`open_site`] puts a site to: the top-left cell (x, y) of `ty`'s
/// foundation, within two levels of `center_level` (but for a naval yard),
/// where the house's player could place it by hand, with a ring of one cell
/// round the foundation free of buildings and terrain objects.
pub(crate) struct OpenSiteTest<'a> {
    pub bounds: Option<PlayfieldBounds>,
    pub placement_depth: u32,
    pub substrate: &'a ObjectSubstrate,
    pub interner: &'a StringInterner,
    pub terrain_objects: &'a TerrainObjectStore,
    pub session: &'a ScenarioSession,
    pub debug_tools: &'a DebugTools,
    pub alliances: &'a crate::sim::house_diplomacy::HouseAlliances,
    pub houses: &'a Houses,
    pub map: &'a crate::sim::world::WorldMap,
    pub terrain: &'a ResolvedTerrainGrid,
    pub rules: &'a RuleSet,
    pub owner: InternedId,
    pub ty: &'a ObjectType,
}

// A factory started at home can finish on the frame an outpost deploys.
// Prefer another legal site while its first refinery is waiting for a slot.
pub(super) fn near_pending_refinery(
    houses: &Houses,
    owner: InternedId,
    frame: u32,
    rules: &RuleSet,
    ty: &ObjectType,
    site: (i16, i16),
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let Some(trip) = house.vera_commander().and_then(|s| s.outpost_refinery) else {
        return false;
    };
    if frame.saturating_sub(trip.since) >= 180
        || ty.naval
        || ty.refinery
        || ty.construction_yard
        || !house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen)
    {
        return false;
    }
    let dx = i64::from(site.0) - i64::from(trip.goal.0);
    let dy = i64::from(site.1) - i64::from(trip.goal.1);
    dx * dx + dy * dy <= 12 * 12
}

impl OpenSiteTest<'_> {
    /// The level of the cell (x, y).
    pub(crate) fn level(&self, x: i32, y: i32) -> i32 {
        if let (Ok(ux), Ok(uy)) = (u16::try_from(x), u16::try_from(y))
            && let Some((lvl, _)) = self.terrain.ground_fields_at(ux, uy)
        {
            return i32::from(lvl as i8);
        }
        i32::from(
            crate::sim::cell_rect::get_cellclass_fallback(Some(self.terrain), x, y).signed_level(),
        )
    }

    /// The site (x, y) as a signed cell, when it passes the test.
    pub(crate) fn admits(&self, x: i32, y: i32, center_level: i32) -> Option<(i16, i16)> {
        let walls = crate::sim::ai_tech_sites::ring_walls(self);
        self.admits_cached(x, y, center_level, None, walls.as_ref())
    }

    /// [`Self::admits`] reusing pre-collected build-area provider cells and
    /// tech-wall ring check across batched candidate sites.
    fn admits_cached<W: Fn(u16, u16) -> bool>(
        &self,
        x: i32,
        y: i32,
        center_level: i32,
        providers: Option<&crate::sim::production::BuildAreaProviders>,
        walls: Option<&W>,
    ) -> Option<(i16, i16)> {
        let ty = self.ty;
        let substrate = self.substrate;
        let (width, height) = crate::sim::ai_base_site::foundation_size(ty);
        let (Ok(sx), Ok(sy), Ok(ux), Ok(uy)) = (
            i16::try_from(x),
            i16::try_from(y),
            u16::try_from(x),
            u16::try_from(y),
        ) else {
            return None;
        };
        if (sx, sy) == (0, 0) {
            return None;
        }
        if near_pending_refinery(
            self.houses,
            self.owner,
            self.session.battle_frame(),
            self.rules,
            ty,
            (sx, sy),
        ) {
            return None;
        }
        if let Some(providers) = providers
            && !providers.admits(ty, ux, uy)
        {
            return None;
        }
        if !ty.naval && (self.level(x, y) - center_level).abs() >= 3 {
            return None;
        }
        let ring_free = if ty.naval {
            true
        } else {
            (x - 1..=x + width).all(|cx| {
                (y - 1..=y + height).all(|cy| {
                    let inner = (x..x + width).contains(&cx) && (y..y + height).contains(&cy);
                    let (Ok(cx), Ok(cy)) = (u16::try_from(cx), u16::try_from(cy)) else {
                        return true;
                    };
                    inner
                        || substrate
                            .occupancy
                            .first_building_on_layer(cx, cy, MovementLayer::Ground)
                            .is_none()
                            && !self.terrain_objects.cell_index().contains_key(&(cx, cy))
                            && !walls.is_some_and(|blocked| blocked(cx, cy))
                })
            })
        };
        if !ring_free {
            return None;
        }
        if !can_place_building_at(
            self.bounds,
            self.placement_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            self.interner,
            self.terrain_objects,
            self.session,
            self.debug_tools,
            self.houses,
            Some(self.terrain),
            self.map.overlay_grid.as_ref(),
            self.rules,
            Some(self.rules.overlay_registry()),
            ty,
            (sx, sy),
            Some(self.owner),
            None,
            None,
        ) {
            return None;
        }
        if providers.is_none()
            && !crate::sim::production::is_within_build_area(
                &substrate.occupancy,
                &substrate.entities,
                self.interner,
                self.session,
                self.debug_tools,
                self.alliances,
                self.houses,
                self.rules,
                self.interner.resolve(self.owner),
                ty,
                ux,
                uy,
            )
        {
            return None;
        }
        Some((sx, sy))
    }
}

/// An asset counts once, only when the new field finishes concealing
/// all cells of its foundation that are still exposed.
struct ExposedBuilding {
    cells: Vec<(i32, i32)>,
    cost: i32,
}

pub(crate) fn gap_site(
    test: &OpenSiteTest<'_>,
    power: &PowerStates,
    modules: &ExtModules,
) -> Option<(i16, i16)> {
    use crate::sim::vision::{GapGeneratorSource, conceal_area_centre};
    let ty = test.ty;
    let owner = test.owner;
    if !ty.gap_generator
        || ty.gap_radius_in_cells <= 0
        || ty.naval
        || ty.wall
        || ty.gate
        || ty.building_upgrade().host().is_some()
    {
        return None;
    }
    let house = test.houses.get(&owner)?;
    if !house.plays_commander()
        || !house.ai_rules(test.rules).vera_brain_tuning()?.next_gen
        || module_claims(
            test.houses,
            modules,
            owner,
            vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
        )
    {
        return None;
    }
    let center = match house.base_plan_center() {
        (0, 0) => house.base_origin(),
        at => at,
    };
    let center = (i32::from(center.0), i32::from(center.1));
    let entities = &test.substrate.entities;
    let mut existing = Vec::new();
    let mut assets = Vec::new();
    for &id in house.base_projection().buildings() {
        let Some((building, hot)) = entities.get_with_hot(id) else {
            continue;
        };
        let status = hot.status();
        if building.owner() != owner
            || !status.is_live_on_map(hot.is_alive())
            || status.is_dying()
            || building.building_down(hot.mission())
            || hot.mission().queued().known() == Some(MissionType::Selling)
        {
            continue;
        }
        let Some(t) = crate::sim::world::entity_object_type(test.interner, building, test.rules)
        else {
            continue;
        };
        if t.gap_generator {
            // Let the field under construction come online before
            // committing to another one for the same buildings.
            if building.building_up(hot.mission()) || building.in_construction_bstate() {
                return None;
            }
            if crate::sim::world::building_operational_state(
                entities,
                test.interner,
                power,
                test.session.binary_frame(),
                id,
                test.rules,
            ) != Some(true)
            {
                continue;
            }
            let loc = crate::sim::movement::ground_pose::object_location(
                building,
                status.on_bridge(),
                Some(test.terrain),
            );
            let (x, y) = conceal_area_centre([loc.x, loc.y, loc.z]);
            let radius = if building.gap_supercharged() {
                t.super_gap_radius_in_cells
            } else {
                t.gap_radius_in_cells
            };
            existing.push(GapGeneratorSource {
                stable_id: id,
                owner,
                rx: x as u16,
                ry: y as u16,
                radius,
            });
        } else if !t.wall
            && !t.gate
            && !t.naval
            && !t.is_base_defense
            && !t.invisible_in_game
            // A building that grants sight to all players can reveal
            // its own position even while a field is running.
            && !t.reveal_to_all
            && t.cost > 0
            && t.foundation.valid()
            && let Some(cells) = gap_foundation(
                test.terrain,
                (building.position.rx(), building.position.ry()),
                &t.foundation,
            )
        {
            assets.push(ExposedBuilding {
                cells,
                cost: t.cost,
            });
        }
    }
    let providers = crate::sim::production::BuildAreaProviders::of(
        &test.substrate.occupancy,
        entities,
        test.interner,
        test.session,
        test.debug_tools,
        test.alliances,
        test.houses,
        test.rules,
        owner,
    );
    let walls = crate::sim::ai_tech_sites::ring_walls(test);
    let level = test.level(center.0, center.1);
    gap_search(
        center,
        assets,
        &existing,
        |x, y| {
            let (a, b) = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
            if !providers.admits(ty, a, b) {
                return None;
            }
            let z = test.level(x, y) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
            let (rx, ry) = conceal_area_centre([x * 256 + 128, y * 256 + 128, z]);
            Some(GapGeneratorSource {
                stable_id: 0,
                owner,
                rx: rx as u16,
                ry: ry as u16,
                radius: ty.gap_radius_in_cells,
            })
        },
        |x, y| test.admits_cached(x, y, level, Some(&providers), walls.as_ref()),
    )
}

/// A building stays visible if any tile is visible. At odd elevations
/// a tile can show through either of two cells on the shroud grid.
fn gap_foundation(
    terrain: &ResolvedTerrainGrid,
    anchor: (u16, u16),
    foundation: &crate::rules::foundation::Foundation,
) -> Option<Vec<(i32, i32)>> {
    let mut cells = Vec::new();
    for (dx, dy) in foundation.cell_offsets() {
        let at = (
            anchor.0.checked_add_signed(dx)?,
            anchor.1.checked_add_signed(dy)?,
        );
        let (first, second) = crate::sim::vision::cell_shroud_lattice(terrain, at);
        for id in std::iter::once(first).chain(second) {
            // A field cannot guarantee concealment on a missing map cell.
            if let crate::map::cell_index::NativeCellIdentity::Dummy = id {
                return None;
            }
            let (x, y) = terrain.native_cell_coord(id);
            cells.push((i32::from(x), i32::from(y)));
        }
    }
    (!cells.is_empty()).then_some(cells)
}

fn gap_search(
    center: (i32, i32),
    mut assets: Vec<ExposedBuilding>,
    existing: &[crate::sim::vision::GapGeneratorSource],
    project: impl Fn(i32, i32) -> Option<crate::sim::vision::GapGeneratorSource>,
    legal: impl Fn(i32, i32) -> Option<(i16, i16)>,
) -> Option<(i16, i16)> {
    for asset in &mut assets {
        asset
            .cells
            .retain(|&(x, y)| !existing.iter().any(|field| field.covers(x, y)));
    }
    assets.retain(|asset| !asset.cells.is_empty());
    if assets.len() < 3 {
        return None;
    }
    let mut best = None;
    for dx in -OPEN_SITE_REACH..=OPEN_SITE_REACH {
        for dy in -OPEN_SITE_REACH..=OPEN_SITE_REACH {
            let (x, y) = (center.0 + dx, center.1 + dy);
            let Some(field) = project(x, y) else { continue };
            let mut value = 0_i64;
            let mut count = 0;
            for asset in &assets {
                if asset.cells.iter().all(|&(cx, cy)| field.covers(cx, cy)) {
                    count += 1;
                    value += i64::from(asset.cost);
                }
            }
            let key = (value, count, -(dx * dx + dy * dy));
            if count >= 3
                && best.is_none_or(|(old, _)| key > old)
                && let Some(cell) = legal(x, y)
            {
                best = Some((key, cell));
            }
        }
    }
    best.map(|(_, cell)| cell)
}

/// VERA improvement (docs/en/vera-ai.md, `RefineryAtOre=`): the site of a
/// refinery a house VERA AI's commander plays builds, where the most ore no
/// refinery of the house serves lies in its reach
/// ([`crate::sim::ai_ore_sites`]), at least `min_value` (`SITE_MIN_VALUE`
/// where the house's yard places one), and
/// [`open_site`]'s test admits it, at the yard's level. `None` for any other
/// building or house, a refinery that undeploys into a unit (Yuri's slave
/// miner), or with no such site: the base's own search places it then.
#[allow(
    clippy::too_many_arguments,
    reason = "the owners the open-site test and the ore read take, as open_site takes them"
)]
pub(crate) fn refinery_ore_site(
    bounds: Option<PlayfieldBounds>,
    placement_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &Houses,
    map: &crate::sim::world::WorldMap,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    min_value: i64,
    goal: Option<(u16, u16)>,
) -> Option<(i16, i16)> {
    refinery_ore_site_and_value(
        bounds,
        placement_depth,
        goal,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        alliances,
        houses,
        map,
        rules,
        owner,
        ty,
        min_value,
        None,
    )
    .map(|(site, _)| site)
}

#[allow(
    clippy::too_many_arguments,
    reason = "the owners the open-site test and the ore read take, as open_site takes them"
)]
pub(crate) fn refinery_ore_site_and_value(
    bounds: Option<PlayfieldBounds>,
    placement_depth: u32,
    goal: Option<(u16, u16)>,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &Houses,
    map: &crate::sim::world::WorldMap,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    min_value: i64,
    mut field_centers: Option<&mut Vec<(u16, u16)>>,
) -> Option<((i16, i16), i64)> {
    use crate::sim::ai_ore_sites::{OreSites, OreWorld};
    if !crate::sim::commander_bridge::stationary_refinery(ty) {
        return None;
    }
    let house = houses.get(&owner)?;
    let tuning = house.ai_rules(rules).vera_brain_tuning();
    if !house.plays_commander() || !tuning.is_some_and(|tuning| tuning.refinery_at_ore) {
        return None;
    }
    // `RefineryNeedsOre=`: only ore its harvesters get to.
    let harvest_zones = tuning
        .is_some_and(|tuning| tuning.refinery_needs_ore)
        .then(|| {
            map.zone_grid
                .as_ref()
                .and_then(|grid| grid.map_for(crate::rules::locomotor_type::MovementZone::Crusher))
        })
        .flatten();
    let terrain = map.resolved_terrain.as_ref()?;
    let sites = OreSites::read(
        &OreWorld {
            entities: &substrate.entities,
            interner,
            terrain,
            overlays: map.overlay_grid.as_ref(),
            spawners: terrain_objects.spawning_cells(),
            rules,
            harvest_zones,
        },
        owner,
    )?;
    let candidates = sites.candidates(
        terrain,
        crate::sim::ai_base_site::foundation_size(ty),
        min_value,
        goal,
    );
    if candidates.is_empty() {
        return None;
    }
    let (fw, fh) = ty.foundation.dimensions();
    let expansion = build_area_provider_expansion(ty);
    let mut min_cx = i32::MAX;
    let mut min_cy = i32::MAX;
    let mut max_cx = i32::MIN;
    let mut max_cy = i32::MIN;
    for candidate in &candidates {
        min_cx = min_cx.min(candidate.site.0);
        min_cy = min_cy.min(candidate.site.1);
        max_cx = max_cx.max(candidate.site.0);
        max_cy = max_cy.max(candidate.site.1);
    }
    let provider_bounds = (
        min_cx.saturating_sub(expansion),
        min_cy.saturating_sub(expansion),
        max_cx
            .saturating_add(i32::from(fw).saturating_sub(1))
            .saturating_add(expansion),
        max_cy
            .saturating_add(i32::from(fh).saturating_sub(1))
            .saturating_add(expansion),
    );
    let providers = crate::sim::production::BuildAreaProviders::of_in_bounds(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        session,
        debug_tools,
        alliances,
        houses,
        rules,
        owner,
        Some(provider_bounds),
    );
    let test = OpenSiteTest {
        bounds,
        placement_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        alliances,
        houses,
        map,
        terrain,
        rules,
        owner,
        ty,
    };
    let walls = crate::sim::ai_tech_sites::ring_walls(&test);
    // Normal placement stops on the first match. Expansion planning
    // needs every field covered by an admitted candidate in this scan.
    let mut first = None;
    for candidate in candidates {
        let Some(site) = test.admits_cached(
            candidate.site.0,
            candidate.site.1,
            candidate.yard_level,
            Some(&providers),
            walls.as_ref(),
        ) else {
            continue;
        };
        first.get_or_insert((site, candidate.value));
        let Some(centers) = field_centers.as_deref_mut() else {
            break;
        };
        centers.push(crate::sim::ai_ore_sites::middle(
            (site.0 as u16, site.1 as u16),
            ty,
        ));
    }
    first
}

/// Cells past an enemy ship's longest reach that a factory site keeps
/// (`SafeFactorySites=`).
const SHIP_REACH_MARGIN: i32 = 2;

/// VERA improvement (docs/en/vera-ai.md, `SafeFactorySites=`): for a naval
/// yard (`[General] Shipyard=`) or war factory (`BuildWeapons=`) that a house
/// VERA AI's commander plays would place at `site`, where an enemy ship its
/// commander remembers (and has not lost from its last place) has the
/// foundation within its longest weapon's reach that hits the ground and
/// [`SHIP_REACH_MARGIN`] cells (for a war factory, not a ship that may not
/// fire at land, `LandTargeting=1`): the site nearest its plan centre, ring by
/// ring out to [`OPEN_SITE_REACH`] cells, that [`open_site`]'s test admits and
/// no such ship reaches. `None` with the key off, for any other building,
/// with no ship in reach of `site`, or with no such site: `site` stands then.
#[allow(
    clippy::too_many_arguments,
    reason = "the owners the open-site test takes, as open_site takes them"
)]
fn safe_factory_site(
    bounds: Option<PlayfieldBounds>,
    placement_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &Houses,
    map: &crate::sim::world::WorldMap,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    site: (i16, i16),
) -> Option<(i16, i16)> {
    let named = |list: &[String]| list.iter().any(|id| id.eq_ignore_ascii_case(&ty.id));
    if site == (0, 0) || !(named(&rules.shipyard_types) || named(&rules.build_weapons_types)) {
        return None;
    }
    let house = houses.get(&owner)?;
    if !house.plays_commander()
        || !house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|tuning| tuning.safe_factory_sites)
    {
        return None;
    }
    let ships: Vec<((u16, u16), i64)> = house
        .vera_commander()?
        .memory
        .objects
        .values()
        .filter(|object| !object.building && !object.lost)
        .filter_map(|object| {
            let ship = interner.object_type(object.type_id, rules)?;
            // A `LandTargeting=1` ship (a submarine, a dolphin, a squid) may
            // not fire at a building on land: only a naval yard fears it.
            let reach = (ship.category == ObjectCategory::Vehicle
                && ship.naval
                && (ty.naval || ship.land_targeting != 1))
                .then(|| ground_reach(rules, ship))?;
            (reach > 0).then_some((
                object.cell,
                i64::from(reach).saturating_add(i64::from(SHIP_REACH_MARGIN)),
            ))
        })
        .collect();
    let (width, height) = crate::sim::ai_base_site::foundation_size(ty);
    let under_fire = |(x, y): (i32, i32)| {
        ships.iter().any(|&(cell, reach)| {
            let (cx, cy) = (i32::from(cell.0), i32::from(cell.1));
            let dx = i64::from((x - cx).max(cx - (x + width - 1)).max(0));
            let dy = i64::from((y - cy).max(cy - (y + height - 1)).max(0));
            dx * dx + dy * dy <= reach.saturating_mul(reach)
        })
    };
    if !under_fire((i32::from(site.0), i32::from(site.1))) {
        return None;
    }
    let center = match house.base_plan_center() {
        (0, 0) => house.base_origin(),
        center => center,
    };
    if center == (0, 0) {
        return None;
    }
    let test = OpenSiteTest {
        bounds,
        placement_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        alliances,
        houses,
        map,
        terrain: map.resolved_terrain.as_ref()?,
        rules,
        owner,
        ty,
    };
    let expansion = build_area_provider_expansion(ty);
    let cx = i32::from(center.0);
    let cy = i32::from(center.1);
    let provider_bounds = (
        cx.saturating_sub(OPEN_SITE_REACH)
            .saturating_sub(width / 2)
            .saturating_sub(expansion),
        cy.saturating_sub(OPEN_SITE_REACH)
            .saturating_sub(height / 2)
            .saturating_sub(expansion),
        cx.saturating_add(OPEN_SITE_REACH)
            .saturating_sub(width / 2)
            .saturating_add(width.saturating_sub(1))
            .saturating_add(expansion),
        cy.saturating_add(OPEN_SITE_REACH)
            .saturating_sub(height / 2)
            .saturating_add(height.saturating_sub(1))
            .saturating_add(expansion),
    );
    let providers = crate::sim::production::BuildAreaProviders::of_in_bounds(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        session,
        debug_tools,
        alliances,
        houses,
        rules,
        owner,
        Some(provider_bounds),
    );
    let walls = crate::sim::ai_tech_sites::ring_walls(&test);
    let center = (i32::from(center.0), i32::from(center.1));
    let center_level = test.level(center.0, center.1);
    for reach in 0..=OPEN_SITE_REACH {
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                if dx.abs().max(dy.abs()) != reach {
                    continue;
                }
                let (x, y) = (center.0 + dx - width / 2, center.1 + dy - height / 2);
                if !under_fire((x, y))
                    && let Some(safe) =
                        test.admits_cached(x, y, center_level, Some(&providers), walls.as_ref())
                {
                    return Some(safe);
                }
            }
        }
    }
    None
}

/// The longest reach, in cells, of `ty`'s weapons that hit the ground (not
/// `NeverUse=` ones, nor a spawner's launcher with a negative `Range=`).
fn ground_reach(rules: &RuleSet, ty: &ObjectType) -> i32 {
    ty.weapon_list
        .iter()
        .flatten()
        .filter_map(|name| rules.weapon(name))
        .filter(|weapon| !weapon.never_use && weapon.range_leptons > 0)
        .filter(|weapon| {
            weapon
                .projectile
                .as_deref()
                .and_then(|name| rules.projectile(name))
                .is_none_or(|projectile| projectile.ag)
        })
        .map(|weapon| weapon.range_leptons / 256)
        .max()
        .unwrap_or(0)
}

/// `0x00444F65..0x004451AA`: the node's cell when it has one and
/// [`reserved_near`] admits it (`0x00444F9B`, upgrades already handled), else
/// a new site (`0x00444FE1`, `0x004450BD`) that the node, if
/// any, keeps (`0x00445055`, `0x0044519F`). The site's coordinate is its
/// centre at height 0; no ordinary site answers the null coordinate that
/// would take the upgrade arm at `0x00445614`, so a site of (0, 0) goes on to
/// be refused.
fn building_site(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    base_reservations: &CellReservationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    node: Option<usize>,
) -> (i16, i16) {
    let node_cell = node
        .map(|index| plan_node(&*houses, owner, index).packed_cell)
        .filter(|&packed| packed != 0);
    if let Some(packed) = node_cell {
        let cell = unpack_base_plan_cell(packed);
        if reserved_near(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            base_reservations,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            &*houses,
            terrain,
            overlays,
            rules,
            owner,
            ty,
            cell,
        ) {
            return cell;
        }
    }
    let site = find_base_building_site(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        base_reservations,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        &*houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        rules,
        owner,
        ty,
        SiteKey::Ordinary,
    );
    if let Some(index) = node
        && let Some(house) = houses.get_mut(&owner)
    {
        house.base_plan_mut().assign_site(
            index,
            pack_base_plan_cell(i32::from(site.0), i32::from(site.1)),
        );
    }
    site
}

/// The product's `Unlimbo(coord, 0)` at `site` (`0x004452D7`) and what follows
/// it up to the wall fill. `BuildingClass::Unlimbo` admits the site through
/// its `Can_Enter_Cell` (`sim::build_site`). A wall stamps its overlay and
/// deletes the object (`0x00440774..0x00440865`), then fills towards the
/// house's walls (`0x00445408`). Any other building stands and runs its
/// Unlimbo's grant pass (`0x0050B1D0`); its Unlimbo queued Construction
/// (`crate::sim::world::world_spawn::building_enter_idle_mode`), which keeps its owner's
/// discovery from opening it; its slave manager takes the hand-off
/// (`0x004452F0..0x004452FA`) and the queued Construction commences with no
/// readiness check (`0x00445329..0x0044533F`). A computer house's yard stands
/// in the Logic vector, which is re-read, so the new building's first Update
/// follows later in the same frame.
fn place_building(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    product: u64,
    site: (i16, i16),
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    if !can_place_building_at(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules,
        registry,
        ty,
        site,
        Some(owner),
        None,
        None,
    ) {
        return false;
    }
    let (Ok(rx), Ok(ry)) = (u16::try_from(site.0), u16::try_from(site.1)) else {
        return false;
    };
    if ty.wall {
        let Some(registry) = registry else {
            return false;
        };
        if sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                product,
                crate::sim::components::DriveCoord {
                    x: i32::from(rx) * 256 + 128,
                    y: i32::from(ry) * 256 + 128,
                    z: 0,
                },
                0,
                PlacementEvidence::EvaluateMark,
                rules,
                Some(registry),
                effects,
            )
            .is_none()
        {
            return false;
        }
        // NPSE 2.0 building Exit_Object C2F1A3 releases only after
        // Unlimbo succeeds, including a wall that deleted its own object.
        if rules.npatch()
            && let Some(house) = sim.houses.get_mut(&owner)
        {
            house
                .ai_production_mut()
                .release_parallel(ObjectCategory::Building, false);
        }
        crate::sim::production::autofill_walls(sim, rules, registry, ty, (rx, ry), owner, effects);
        return true;
    }
    let z = terrain_cell_level(sim.map.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
    if sim
        .reveal_constructed_object_at_height(
            product,
            rx,
            ry,
            0,
            z,
            PlacementEvidence::EvaluateMark,
            rules,
            effects,
        )
        .is_none()
    {
        return false;
    }
    // NPSE 2.0 building Exit_Object C2F1A3 precedes slave handoff and
    // mission callbacks after successful Unlimbo; failed placement retains it.
    if rules.npatch()
        && let Some(house) = sim.houses.get_mut(&owner)
    {
        house
            .ai_production_mut()
            .release_parallel(ObjectCategory::Building, false);
    }
    sim.note_mission_spawned_entities();
    slave_manager_hand_off(&mut sim.substrate, product);
    sim.apply_call_follow_ups(rules, effects);
    // The choice clear at `0x0044531F` compares the product with the choice
    // the exit cleared at its start; nothing in between sets it.
    let now = sim.session.binary_frame();
    if let Some((building, mission)) = sim.substrate.entities.get_mut_with_mission(product)
        && mission.current() == MissionId::NONE
        && mission.queued() == MissionId::from_known(MissionType::Construction)
    {
        crate::sim::mission::authority::commence_entity_mission(building, mission, now);
    }
    // Ares BuildingClass_KickOutUnit_Firewall (10014A50, hook 0x445355):
    // a firestorm wall section fills the gaps to the sections it links to.
    if rules.ares_form() {
        sim.ares_build_lines(product, (rx, ry), owner, rules, registry, effects);
    }
    true
}

/// VERA improvement: the failures to find a site after which a house VERA
/// AI's commander plays moves the node to the end of its plan.
const COMMANDER_SITE_TRIES: i32 = 3;

/// `0x004454E6..0x00445611`: after a failure, a wall or gate node
/// (`+0x1571`, `+0x16B7`) is removed; any other node's site is forgotten by
/// every node that holds it. Without a node nothing changes.
///
/// VERA improvement: a VERA AI house's extra war factory
/// ([`vera_extra_factory_node`]) then moves to the end of the plan, so the
/// buildings planned after it still go up; the original would choose it
/// again at once and fail again.
fn forget_failed_site(
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    node: Option<usize>,
    site: (i16, i16),
) {
    let Some(index) = node else {
        return;
    };
    let node_type = plan_node(houses, owner, index).type_or_control;
    if rules
        .building_type_at(node_type)
        .is_some_and(|ty| ty.wall || ty.gate)
    {
        remove_node(houses, owner, index);
        return;
    }
    let extra_factory = vera_extra_factory_node(houses, rules, owner, index);
    if let Some(house) = houses.get_mut(&owner) {
        // VERA improvement (docs/en/vera-ai.md): a house VERA AI's commander
        // plays counts the node's failures, and after `COMMANDER_SITE_TRIES`
        // builds the rest of its plan before it tries such a building again,
        // instead of building it over and over where it fits nowhere.
        let commander = house.plays_commander();
        let plan = house.base_plan_mut();
        plan.clear_failed_site(pack_base_plan_cell(i32::from(site.0), i32::from(site.1)));
        if commander {
            plan.count_failed_site(index);
        }
        let given_up = commander
            && plan
                .nodes()
                .get(index)
                .is_some_and(|node| node.retry_count >= COMMANDER_SITE_TRIES);
        if extra_factory || given_up {
            plan.move_to_end(index);
        }
    }
}

/// `0x0044540D..0x004454D4`: a placed `WallTower=` building hands its cell to
/// the first base defense node (`+0x1706`) after its own.
fn carry_wall_tower_site(
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    node: Option<usize>,
    site: (i16, i16),
) {
    let wall_tower = rules
        .general
        .building_types
        .wall_tower
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(&ty.id));
    // Without a node the index lookup (`vt+0x14`, `0x0042F3D0`) maps the null
    // pointer to `(0 - items) >> 4`, past the count, so no node takes the
    // cell.
    let (true, Some(index)) = (wall_tower, node) else {
        return;
    };
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    let defense = house
        .base_plan()
        .nodes()
        .iter()
        .enumerate()
        .skip(index + 1)
        .find(|(_, next)| {
            rules
                .building_type_at(next.type_or_control)
                .is_some_and(|ty| ty.is_base_defense)
        })
        .map(|(defense, _)| defense);
    if let Some(defense) = defense {
        house.base_plan_mut().assign_site(
            defense,
            pack_base_plan_cell(i32::from(site.0), i32::from(site.1)),
        );
    }
}

/// `HouseClass::Suggest_New_Object @ 0x004FBD80` for a factory that makes
/// `factory_rtti`: the house's choice of that kind, unchecked: the building
/// choice (`+0x564C`, `0x004FBDDC`) or a choice of `sim::ai_unit_choice`
/// (`+0x5650`, `+0x5654`, `+0x5658`).
///
/// `producer_naval` is the producing building's `Naval=`. NPSE's hook for this
/// read (`0x4FBDAF -> 0xC2F130`) takes the vehicle choice from `+0x16130`
/// while the producer is naval and from `+0x5650` otherwise, so a shipyard
/// stops reading a war factory's pick; an ordinary build has no naval slot and
/// always reads `+0x5650`.
pub(crate) fn suggest_new_object<'r>(
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
    factory_rtti: i32,
    producer_naval: bool,
) -> Option<&'r ObjectType> {
    let house = houses.get(&owner)?;
    let unit_choice = |kind: UnitChoiceKind| {
        rules.type_array_at(kind.category(), house.ai_unit_choices().get(kind))
    };
    // Steam gamemd, two-level tables4FBE0C/4FBDF8. This one
    // consumer and factory accounting accept object/type aliases, unlike
    // FindFactory's exact class comparison. Other RTTIs return null.
    match FactoryType::for_production_rtti(factory_rtti)? {
        FactoryType::BuildingType => rules.building_type_at(house.ai_production().building_choice),
        FactoryType::UnitType => unit_choice(UnitChoiceKind::of(
            ObjectCategory::Vehicle,
            producer_naval,
            rules.npatch(),
        )?),
        FactoryType::InfantryType => unit_choice(UnitChoiceKind::Infantry),
        FactoryType::AircraftType => unit_choice(UnitChoiceKind::Aircraft),
    }
}

/// `HouseClass`'s `NumConYards` (`ConYards.Count`): the owner's living
/// Construction Yards, limbo excluded. The Phobos `[AI]` gates read it at
/// `0x740A11` (`AIAutoDeployMCV`), `0x739889` (`AISetBaseCenter`) and
/// `0x4FD538` (`AIBiasSpawnCell`). `ConYards` holds `BuildingClass` objects, so
/// a unit whose type carries the flag does not count.
pub(crate) fn con_yard_count(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
) -> usize {
    entities
        .values_with_status()
        .filter(|(entity, status)| {
            entity.owner() == owner
                && entity.category().is_structure()
                && status.is_object_alive()
                && !status.in_limbo()
        })
        .filter(|(entity, _)| {
            interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|ty| ty.construction_yard)
        })
        .count()
}

/// `NumConYards > 0`, the `AIAutoDeployMCV` gate's test.
pub(crate) fn owner_has_con_yard(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    con_yard_count(entities, interner, rules, owner) > 0
}

/// Keep enough for a mobile response before expanding the perimeter.
/// A recent major raid justifies more coverage. Surplus cash removes
/// the limit, and existing emplacements can always be replaced.
///
/// VERA improvement (docs/en/vera-ai.md, `IslandDefenses=`): while its land
/// army reaches no enemy and no enemy landed lately ([`landed_lately`]), a
/// house adds none once that many defenses stand that are not
/// anti-aircraft-only ([`ground_defense`]), whatever its money. The open
/// slot waits whatever defense it would pick.
fn defer_new_defenses(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    house: &crate::sim::house_state::HouseState,
    rules: &RuleSet,
    owner: InternedId,
    frame: u32,
) -> bool {
    if !house.plays_commander() {
        return false;
    }
    let island_most = house
        .ai_rules(rules)
        .vera_brain_tuning()
        .map_or(0, |tuning| tuning.island_defenses);
    if island_most > 0
        && let Some(commander) = house.vera_commander()
        && commander.army.land_reach == Some(false)
    {
        let ground_defenses = house
            .base_plan()
            .nodes()
            .iter()
            .filter(|node| {
                node.filled
                    && rules
                        .building_type_at(node.type_or_control)
                        .is_some_and(|ty| ground_defense(rules, ty))
                    && node_building(substrate, owner, node).is_some()
            })
            .count();
        if ground_defenses >= island_most as usize
            && !landed_lately(substrate, interner, rules, commander, owner, frame)
        {
            return true;
        }
    }
    if house.economy().available_money() >= 3000
        || !house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen && !t.turtle)
    {
        return false;
    }
    let under_pressure = house.vera_commander().is_some_and(|commander| {
        let army = &commander.army;
        army.raid >= 3000 && frame.saturating_sub(army.raid_frame) < 1800
    });
    let limit = if under_pressure { 7 } else { 4 };
    house
        .base_plan()
        .nodes()
        .iter()
        .filter(|node| {
            node.filled
                && rules
                    .building_type_at(node.type_or_control)
                    .is_some_and(|ty| ty.is_base_defense)
                && node_building(substrate, owner, node).is_some()
        })
        .nth(limit - 1)
        .is_some()
}

/// How near its buildings, in cells, an enemy that came over the water
/// counts as landed (`IslandDefenses=`).
const LANDING_CELLS: i32 = 8;

/// How long, in frames, an enemy its commander saw landed counts
/// (`IslandDefenses=`).
const LANDING_FRAMES: u32 = 1800;

/// VERA improvement (`IslandDefenses=`): whether an enemy that came over the
/// water is at the base, as `commander` saw it: an infantry or a land vehicle
/// (not a ship, a flier, a jumpjet or a miner) that it remembers within
/// `LANDING_CELLS` of one of `owner`'s buildings, seen there in the last
/// `LANDING_FRAMES` frames and not lost from that place since.
fn landed_lately(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    rules: &RuleSet,
    commander: &crate::sim::commander_state::CommanderState,
    owner: InternedId,
    frame: u32,
) -> bool {
    let landed: Vec<(u16, u16)> = commander
        .memory
        .objects
        .values()
        .filter(|object| {
            !object.building && !object.lost && frame.saturating_sub(object.seen) <= LANDING_FRAMES
        })
        .filter(|object| {
            interner
                .object_type(object.type_id, rules)
                .is_some_and(|ty| {
                    matches!(
                        ty.category,
                        ObjectCategory::Infantry | ObjectCategory::Vehicle
                    ) && !ty.naval
                        && !ty.jumpjet
                        && !ty.balloon_hover
                        && !ty.harvester
                })
        })
        .map(|object| object.cell)
        .collect();
    !landed.is_empty()
        && substrate
            .entities
            .values_of_category_with_status(EntityCategory::Structure)
            .any(|(entity, status)| {
                entity.owner() == owner
                    && status.is_object_alive()
                    && !status.in_limbo()
                    && landed.iter().any(|&cell| {
                        crate::sim::commander_state::distance_sq(
                            cell,
                            (entity.position.rx(), entity.position.ry()),
                        ) <= LANDING_CELLS * LANDING_CELLS
                    })
            })
}

/// A base defense that counts towards `IslandDefenses=`: not a wall or gate,
/// and not an anti-aircraft one ([`anti_air_only`]). One that hits both
/// (Yuri's Gattling Cannon) counts.
fn ground_defense(rules: &RuleSet, ty: &ObjectType) -> bool {
    ty.is_base_defense && !ty.wall && !ty.gate && !anti_air_only(rules, ty)
}

/// Whether one of `ty`'s weapons (not a `NeverUse=` one) hits aircraft and
/// none hits the ground (a weapon without a projectile does).
fn anti_air_only(rules: &RuleSet, ty: &ObjectType) -> bool {
    let projectiles = || {
        ty.weapon_list
            .iter()
            .flatten()
            .filter_map(|name| rules.weapon(name))
            .filter(|weapon| !weapon.never_use)
            .map(|weapon| {
                weapon
                    .projectile
                    .as_deref()
                    .and_then(|name| rules.projectile(name))
            })
    };
    projectiles().any(|projectile| projectile.is_some_and(|projectile| projectile.aa))
        && !projectiles().any(|projectile| projectile.is_none_or(|projectile| projectile.ag))
}

impl Simulation {
    /// A lost building can leave a filled node before the next open one.
    /// Reopen that node for the commander before it advances a replacement.
    /// Keep the failure count so a blocked site still yields to other work.
    pub fn reopen_lost_base_node(&mut self, owner: InternedId, wanted: i32) {
        let Some(house) = self.houses.get_mut(&owner) else {
            return;
        };
        let plan = house.base_plan_mut();
        let Some(index) = plan.nodes().iter().position(|node| {
            node.type_or_control == wanted && node_building(&self.substrate, owner, node).is_none()
        }) else {
            return;
        };
        let mut node = plan.nodes()[index];
        if node.filled {
            self.computer_inputs.record_reopen(owner, wanted);
            node.filled = false;
            node.packed_cell = 0;
            plan.remove(index);
            plan.insert(index, node);
        }
    }
}

/// `BaseClass::Find_Node @ 0x0042EB50` for BuildingType index `wanted`, or
/// the first open node when `wanted` is -1. A node is open when
/// [`node_satisfied`] rejects it. The nonzero mode arm for -1 (`0x0042EB76`)
/// also asks [`node_may_replan`] for filled nodes and clears the cell if it
/// admits the node (`0x0042EBC3..0x0042EBD1`, zeroed static `0x0089C310`).
pub(crate) fn find_node(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    wanted: i32,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<usize> {
    find_node_with(
        substrate, interner, session, houses, overlays, rules, owner, wanted, registry, None, None,
    )
}

/// [`find_node`]; given the type tech levels, the generic defense nodes
/// also wait while `TowerCaps=` lets no base defense go up
/// ([`crate::sim::ai_base_defense::capped_defenses_wait`]), as those
/// [`defer_new_defenses`] holds back do.
pub(crate) fn find_node_with(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    wanted: i32,
    registry: Option<&OverlayTypeRegistry>,
    planning: Option<(&TypeTechLevels, &PowerStates)>,
    alliances: Option<&crate::sim::house_diplomacy::HouseAlliances>,
) -> Option<usize> {
    let policy = session.rule_policy().ai_base();
    let tech_walls = crate::sim::ai_tech_sites::tech_walls_enabled(&*houses, rules, owner);
    let mut index = 0;
    let mut defer = None;
    let mut capped = None;
    let mut towers = None;
    // The count is re-read every step (`0x0042EBAE`).
    while index < houses.get(&owner)?.base_plan().nodes().len() {
        let node = plan_node(&*houses, owner, index);
        if let Some(ready) = planned_upgrade_ready(
            substrate, interner, houses, rules, owner, index, &node, alliances,
        ) {
            if ready && (wanted == -1 || wanted == node.type_or_control) {
                return Some(index);
            }
            index += 1;
            continue;
        }
        let is_tech_wall_node = tech_walls
            && rules
                .building_type_at(node.type_or_control)
                .is_some_and(|ty| ty.wall);
        if is_tech_wall_node
            && (node.packed_cell == 0
                || !crate::sim::ai_tech_sites::wall_cell_protects_own_building(
                    &substrate.occupancy,
                    &substrate.entities,
                    rules,
                    owner,
                    node.packed_cell,
                ))
        {
            remove_node(houses, owner, index);
            continue;
        }
        if let Some(ty) = rules.building_type_at(node.type_or_control)
            && redundant_tech(substrate, interner, houses.get(&owner)?, rules, owner, ty)
        {
            index += 1;
            continue;
        }
        if wanted == -1 {
            if let Some(ty) = rules.building_type_at(node.type_or_control)
                && defer_robot_center(substrate, interner, houses.get(&owner)?, rules, owner, ty)
            {
                index += 1;
                continue;
            }
            // Only generic, unassigned defense slots wait. Leave the slot
            // in the plan and keep looking for economy or tech work.
            if node.type_or_control == -1 && !node.filled {
                let house = houses.get(&owner)?;
                if *capped.get_or_insert_with(|| {
                    planning.is_some_and(|(type_tech_levels, _)| {
                        crate::sim::ai_base_defense::capped_defenses_wait(
                            &substrate.entities,
                            interner,
                            type_tech_levels,
                            &*houses,
                            rules,
                            owner,
                            session.binary_frame(),
                        )
                    })
                }) || *defer.get_or_insert_with(|| {
                    defer_new_defenses(
                        substrate,
                        interner,
                        house,
                        rules,
                        owner,
                        // The commander's own clock.
                        session.battle_frame(),
                    )
                }) {
                    index += 1;
                    continue;
                }
            }
            // VERA improvement (`TowerCaps=`): a defense past the cap the
            // threat it has seen sets, or without power for it, waits, be
            // it new or one that fell.
            if let Some(ty) = rules.building_type_at(node.type_or_control)
                && houses
                    .get(&owner)
                    .is_some_and(|house| house.commander_caps_towers(rules))
                && crate::sim::ai_tower_caps::tower(rules, ty).is_some()
                && !{
                    let caps = towers.get_or_insert_with(|| {
                        crate::sim::ai_tower_caps::Towers::of_house(
                            &substrate.entities,
                            interner,
                            &*houses,
                            rules,
                            owner,
                            session.binary_frame(),
                        )
                    });
                    if let Some((_, grid)) = planning
                        && houses
                            .get(&owner)?
                            .vera_commander()
                            .and_then(|s| s.wanted_building)
                            == Some(node.type_or_control)
                    {
                        caps.allows_request(rules, ty, grid.get(&owner), session.binary_frame())
                    } else {
                        caps.allows(rules, ty)
                    }
                }
                && !node_satisfied(substrate, overlays, rules, owner, &node, registry)
            {
                index += 1;
                continue;
            }
            // Phobos `BaseClass_GetBaseNodeIndex_CheckValidBaseNode @
            // 0x42EB8E` hooks this arm's `0x50CAD0` call: a placed node whose
            // own type is a Construction Yard is invalid, so the plan moves
            // on instead of replanning the yard forever. The mode test
            // (`0x0042EB76`) and the placed byte (`0x0042EB84`) return the
            // node before the hook is reached.
            let forbid_yard_node = rules.phobos()
                && rules.general.ai_forbid_con_yard
                && node.filled
                && rules
                    .building_type_at(node.type_or_control)
                    .is_some_and(|ty| ty.construction_yard);
            if !node_satisfied(substrate, overlays, rules, owner, &node, registry) {
                if policy == AiBasePolicy::RetainAuthoredNodes || !node.filled {
                    return Some(index);
                }
                if !forbid_yard_node
                    && node_may_replan(
                        &substrate.occupancy,
                        &substrate.entities,
                        &*houses,
                        session.binary_frame(),
                        rules,
                        owner,
                        &node,
                    )
                {
                    if !is_tech_wall_node && let Some(house) = houses.get_mut(&owner) {
                        house.base_plan_mut().assign_site(index, 0);
                    }
                    return Some(index);
                }
            }
        } else if node.type_or_control == wanted
            && !node_satisfied(substrate, overlays, rules, owner, &node, registry)
        {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// `BaseClass @ 0x0042E780`: the node's building stands ([`node_building`]),
/// or a wall node's cell holds its wall overlay or any building.
pub(crate) fn node_satisfied(
    substrate: &ObjectSubstrate,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    node: &BasePlanNode,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    if node_building(substrate, owner, node).is_some() {
        return true;
    }
    let Some(ty) = rules.building_type_at(node.type_or_control) else {
        return false;
    };
    if !ty.wall {
        return false;
    }
    let Some((rx, ry)) = map_cell(node.packed_cell) else {
        return false;
    };
    // `cell+0x44 == ToOverlay(+0xE54)->ArrayIndex` (`0x0042E7CA..0x0042E7D9`).
    let wall_overlay = ty
        .to_overlay
        .as_deref()
        .and_then(|name| registry?.id_for_name(name));
    let overlay = overlays.and_then(|grid| grid.cell(rx, ry).overlay_id);
    (wall_overlay.is_some() && overlay == wall_overlay)
        || substrate
            .occupancy
            .first_building_on_layer(rx, ry, MovementLayer::Ground)
            .is_some()
}

/// `BaseClass @ 0x0042E820`: the house's building of the node's type whose
/// top-left cell is the node's cell. Upgrade orders use [`planned_upgrade_ready`].
pub(crate) fn node_building(
    substrate: &ObjectSubstrate,
    owner: InternedId,
    node: &BasePlanNode,
) -> Option<u64> {
    if node.packed_cell == 0 || node.type_or_control < 0 {
        return None;
    }
    let (rx, ry) = map_cell(node.packed_cell)?;
    let id = substrate
        .occupancy
        .first_building_on_layer(rx, ry, MovementLayer::Ground)?;
    let building = substrate.entities.get(id)?;
    ((building.position.rx(), building.position.ry()) == (rx, ry)
        && building.owner() == owner
        && building.seldom.type_facts.base_plan_type_index() == node.type_or_control)
        .then_some(id)
}

/// `HouseClass @ 0x0050CAD0`: whether a filled node whose building is gone
/// may be planned again in the nonzero mode arm of Find_Node. A control node
/// may; a refinery that gathers (a deployed Slave Miner) only while the
/// house has fewer gatherers on the map
/// (`+0x158`) than `AISlaveMinerNumber=` allows. An armed type,
/// a wall next to one of the house's buildings or a power plant may; any other
/// type only once `AIRestrictReplaceTime=` frames have passed since a
/// building of the house was attacked (`+0x54D8`).
fn node_may_replan(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    houses: &Houses,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    node: &BasePlanNode,
) -> bool {
    if node.type_or_control < 0 {
        return true;
    }
    let Some(ty) = rules.building_type_at(node.type_or_control) else {
        return false;
    };
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if ty.resource_destination && ty.resource_gatherer {
        // The Recalc preflight validated this row before the plan existed.
        return rules
            .ai_slave_miner_number
            .get(house.difficulty().table_index())
            .is_some_and(|&allowed| house.tracking().resource_gatherers() < allowed);
    }
    // The only caller already took Find_Node's nonzero mode arm. Native
    // `0x0050CB39` repeats that test here after the refinery case.
    // `TechnoTypeClass::GetWeapon(0) @ 0x007177C0`: the Primary slot.
    if ty.primary().is_some() {
        return true;
    }
    if ty.wall {
        let Some((rx, ry)) = map_cell(node.packed_cell) else {
            return false;
        };
        // `0x00481810` over the eight directions, `0x0047C520` on each.
        return crate::util::direction::DIRECTION_DELTAS
            .iter()
            .any(|&(dx, dy)| {
                let neighbor = map_cell_offset(rx, ry, dx, dy);
                neighbor
                    .and_then(|(nx, ny)| {
                        occupancy.first_building_on_layer(nx, ny, MovementLayer::Ground)
                    })
                    .and_then(|id| entities.get(id))
                    .is_some_and(|building| building.owner() == owner)
            });
    }
    if ty.power > 0 {
        return true;
    }
    house
        .strategy_emergency()
        .last_building_attack_frame()
        .wrapping_add(rules.general.ai_restrict_replace_time)
        <= binary_frame as i32
}

fn plan_node(houses: &Houses, owner: InternedId, index: usize) -> BasePlanNode {
    houses[&owner].base_plan().nodes()[index]
}

/// Phobos `AICleanWallNode` (`0x4451F8`: `MapClass::GetCellAt` then the eight
/// `GetNeighbourCell` directions): any neighbouring building whose type sets
/// `ProtectWithWall=` keeps the wall node.
fn wall_protected_by_neighbour(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    rules: &RuleSet,
    site: (i16, i16),
) -> bool {
    let (Ok(sx), Ok(sy)) = (u16::try_from(site.0), u16::try_from(site.1)) else {
        return false;
    };
    for (dx, dy) in [
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ] {
        let Some((cx, cy)) = map_cell_offset(sx, sy, dx, dy) else {
            continue;
        };
        let Some(id) = occupancy.first_building_on_layer(cx, cy, MovementLayer::Ground) else {
            continue;
        };
        let Some(building) = entities.get(id) else {
            continue;
        };
        if interner
            .object_type(building.type_ref(), rules)
            .is_some_and(|ty| ty.protect_with_wall)
        {
            return true;
        }
    }
    false
}

/// `HouseClass::AI_BuildWalls @ 0x0050C340` for house `owner`'s node at
/// `index`: walls the nearest `ProtectWithWall=` building before it
/// ([`wall_nodes`]) with the house's wall type. Whether it wrote any; it
/// makes no draw.
fn build_walls(
    interner: &StringInterner,
    substrate: &ObjectSubstrate,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let wall = wall_type(rules, house.side_index());
    let nodes = house.base_plan().nodes();
    let walls = wall_nodes(nodes, index, wall, |at| {
        let building = substrate
            .entities
            .get(node_building(substrate, owner, &nodes[at])?)?;
        let ty = interner.object_type(building.type_ref(), rules)?;
        ty.protect_with_wall.then(|| {
            (
                (building.position.rx() as i16, building.position.ry() as i16),
                crate::sim::ai_base_site::foundation_size(ty),
            )
        })
    });
    let Some((at, walls)) = walls else {
        return false;
    };
    if let Some(house) = houses.get_mut(&owner) {
        for node in walls {
            house.base_plan_mut().insert_after(at, node);
        }
    }
    true
}

/// `0x0050C346..0x0050C39D`: the first `[AI] ConcreteWalls=` type planned
/// for the side, as its array index; -1 without one, which then inserts `-1`
/// nodes as native does.
pub(crate) fn wall_type(rules: &RuleSet, side_index: i32) -> i32 {
    rules
        .concrete_wall_types
        .iter()
        .filter_map(|id| rules.object_in_category(ObjectCategory::Building, id))
        .find(|ty| ty.planned_for_side(side_index))
        .map_or(-1, |ty| ty.base_plan_type_index)
}

/// The nodes `0x0050C340` writes, and after which node. From the node before
/// `index` down, the first whose building is `ProtectWithWall=` (`protected`
/// of its index, `0x0042E820`: the building's top-left cell, `+0x9C / 256`,
/// and its foundation) and whose next node is not already of type `wall`
/// (`0x0050C3A1..0x0050C3EB`) gets `wall` nodes on every cell around its
/// foundation, in the order native inserts each right after that node
/// (`0x0050EB70` and its inlined copies), so the plan holds them reversed:
/// per column the top then the bottom cell (`0x0050C4AA..0x0050C604`), per
/// row the left then the right cell (`0x0050C63B..0x0050C793`), then the
/// corners top-left, top-right, bottom-left, bottom-right
/// (`0x0050C79D..0x0050C89A`). Cells are 16-bit words.
fn wall_nodes(
    nodes: &[BasePlanNode],
    index: usize,
    wall: i32,
    mut protected: impl FnMut(usize) -> Option<((i16, i16), (i32, i32))>,
) -> Option<(usize, Vec<BasePlanNode>)> {
    let (at, (x, y), (width, height)) = (0..index.min(nodes.len().saturating_sub(1)))
        .rev()
        .find_map(|at| {
            let (cell, size) = protected(at)?;
            (nodes[at + 1].type_or_control != wall).then_some((at, cell, size))
        })?;
    let (x, y) = (i32::from(x), i32::from(y));
    let (left, top, right, bottom) = (x - 1, y - 1, x + width, y + height);
    let node = |cx: i32, cy: i32| BasePlanNode {
        type_or_control: wall,
        packed_cell: pack_base_plan_cell(cx, cy),
        filled: false,
        retry_count: 0,
    };
    let mut walls = Vec::new();
    for column in 1..=width {
        walls.push(node(left + column, top));
        walls.push(node(left + column, bottom));
    }
    for row in 1..=height {
        walls.push(node(left, top + row));
        walls.push(node(right, top + row));
    }
    for (cx, cy) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
        walls.push(node(cx, cy));
    }
    Some((at, walls))
}

/// Removes house `owner`'s node `index`
/// ([`crate::sim::base_plan::BasePlanState::remove`]).
fn remove_node(houses: &mut Houses, owner: InternedId, index: usize) {
    if let Some(house) = houses.get_mut(&owner) {
        house.base_plan_mut().remove(index);
    }
}

/// A node cell as a map cell. `MapClass::operator[] @ 0x005657A0` answers
/// its empty dummy for a cell off the map, which holds no object and no
/// overlay; a negative word is always off the map.
fn map_cell(packed_cell: u32) -> Option<(u16, u16)> {
    let (x, y) = unpack_base_plan_cell(packed_cell);
    Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
}

fn map_cell_offset(rx: u16, ry: u16, dx: i32, dy: i32) -> Option<(u16, u16)> {
    let x = u16::try_from(i32::from(rx) + dx).ok()?;
    let y = u16::try_from(i32::from(ry) + dy).ok()?;
    Some((x, y))
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_base_building_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_base_perimeter_tests.rs"]
mod perimeter_tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_advanced_power_tests.rs"]
mod advanced_power_tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_island_tests.rs"]
mod island_tests;
