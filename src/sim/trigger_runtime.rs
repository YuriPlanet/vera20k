//! Native map-authored live Tag/Trigger ownership.
//!
//! Type registration follows Full_Init686B20's TeamType first references,
//! physical TriggerType reads and physical TagType reads. Runtime construction,
//! timer writes, Logic55AFB0 polling and deferred deletion all mutate this one
//! Simulation-owned, serialized authority. Reproducible bounded native histories:
//! tools/spatial_oracle/tag_lifecycle.{py,json,meta.json}.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use crate::map::actions::ActionEntry;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::events::EventCondition;
#[cfg(test)]
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_value::crt_atoi;
#[cfg(test)]
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
#[cfg(test)]
use crate::sim::world::FrameEffects;
#[cfg(test)]
use crate::sim::world::SimSoundEvent;
#[cfg(all(test, tests_sim_trigger))]
use crate::sim::world::Simulation;
use crate::util::state_hasher::hash_indices;

const ACTION_PLAY_SOUND: i32 = 19;
const ACTION_FORCE_TRIGGER: i32 = 22;
const ACTION_SET_GLOBAL: i32 = 28;
const ACTION_CLEAR_GLOBAL: i32 = 29;
const ACTION_CHANGE_VISIBLE_MAP_AREA: i32 = 40;
const ACTION_CENTER_CAMERA: i32 = 48;
const ACTION_ENABLE_TRIGGER: i32 = 53;
const ACTION_DISABLE_TRIGGER: i32 = 54;
const ACTION_SET_LOCAL: i32 = 56;
const ACTION_CLEAR_LOCAL: i32 = 57;
// VERA untrusted-map admission, not native Spring7265C0 semantics. Force22
// bypasses Tag's dispatch guard. Bound acyclic nesting and repeated branching
// too, so an authored graph cannot overflow the stack or expand exponentially.
const MAX_TRIGGER_SPRING_DEPTH: usize = 32;
const MAX_TRIGGER_SPRING_ACTIONS: usize = 4096;
const ACTION_DAMAGE_AT_WAYPOINT: i32 = 63;
const ACTION_ANNOUNCE_WIN: i32 = 67;
const ACTION_ANNOUNCE_LOSE: i32 = 68;
const ACTION_END_SCENARIO: i32 = 69;
const ACTION_PLAY_SOUND_AT_WAYPOINT: i32 = 99;
const ACTION_JUMP_CAMERA: i32 = 112;
const ACTION_SET_SUPER_CHARGE_PERCENTAGE: i32 = 129;
const ACTION_SET_ALTERNATE_BASE: i32 = 137;
const ACTION_CLEAR_ALTERNATE_BASE: i32 = 138;

const EVENT_ATTACKED: i32 = 6;
const EVENT_ANY: i32 = 8;
const EVENT_BRIDGE_COLLAPSED: i32 = 31;
const EVENT_GLOBAL_IS_SET: i32 = 27;
const EVENT_GLOBAL_IS_CLEAR: i32 = 28;
const EVENT_LOCAL_IS_SET: i32 = 36;
const EVENT_LOCAL_IS_CLEAR: i32 = 37;
const EVENT_ELAPSED_SCENARIO_TIME: i32 = 47;
const EVENT_TECHTYPE_EXISTS: i32 = 60;
const EVENT_TECHTYPE_DOES_NOT_EXIST: i32 = 61;
const LOGICAL_FRAMES_PER_SECOND: i32 = crate::util::fixed_math::RA2_LOGIC_FRAMES_PER_SECOND as i32;

/// Action20's music operand. Fresh reads retain the process catalog's index;
/// Name remains supported for old saved actions/effects and existing callers.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ThemeRequest {
    Name(String),
    Index(i32),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TriggerEffect {
    CameraAtCoord {
        coord: [i32; 3],
        velocity: Option<i32>,
    },
    RecentEventCell {
        cell: (i16, i16),
    },
    InputLockChanged {
        locked: bool,
        was_locked: bool,
    },
    /// TAction46's Display clears ahead of its lock: the current placement
    /// and its foundation, then the cursor modes. The other locks only lock.
    CancelPlacementModes,
    LocalizedMessage {
        csf_label: String,
    },
    /// A Wasm extension module stopped (`sim::ext_modules`); the players are
    /// told which and why (RFC 0001 section 3).
    ExtModuleStopped {
        reason: String,
    },
    /// Execute114 asks the retained client sidebar to select a nonempty strip.
    SelectSidebarTab {
        index: i32,
    },
    /// Execute115's named TechnoType cameo pulse, on the native frame clock.
    FlashSidebarCameo {
        category: crate::sim::production::ProductionCategory,
        type_index: i32,
        duration: i32,
        frame: i32,
    },
    /// Ordered native100/117 request. The app owns media, audio and clocks;
    /// 117 acquires a scenario hold only when its queued clip is drawn.
    RadarMovie {
        index: i32,
        pause_simulation: bool,
    },
    /// Full-screen movie in the running scenario, resolved and serviced by the client.
    FullscreenMovie {
        index: i32,
    },
    /// ChronoScreen53B460/53B560 edges; simulation owns its phase/cadence,
    /// while app resources own captured frames and physical audio.
    ChronoScreen {
        command: crate::sim::superweapon::chrono_screen::ChronoScreenCommand,
    },
    /// Execute110/6DF6FD forwards raw+90 to ScenarioPause684060.
    /// Its clock is the app system clock, not the deterministic world clock.
    ScenarioPause {
        duration: i32,
        outermost: bool,
    },
    ScenarioResume,
    /// Execute20 queues the song; the shared Theme owner controls admission,
    /// fade, subsequent playback and the process Main RNG.
    MusicTheme {
        request: ThemeRequest,
    },
    /// Home7315A0 also clears Follow, including when no coordinate is found.
    HomeCamera {
        coord: Option<[i32; 3]>,
    },
    /// 70F120 from trigger action 105 or team script action 52: the app owns
    /// the process wall-clock bubble. Reveal is synchronous in sim; this
    /// ordered cue never becomes gameplay state.
    TalkBubble {
        actor: Option<u64>,
        value: i32,
        duration: i32,
    },
    /// Ares trigger action 148 (TActionExt::Execute 100396C0) selects the
    /// announcer voice, VoxClass::EVAIndex: a process cache the client's
    /// announcer owns, which applies the voice-count bound.
    EvaVoice {
        index: i32,
    },
    /// Something about the scenario's Wasm extension modules the players
    /// should know at the start, such as a map's ignored `Wasm.Tags` (RFC
    /// 0001 section 2). Last, so saved effects keep their variant numbers.
    ExtModuleNotice {
        text: String,
    },
}

/// Original definition pointers translated to retained registry ordinals.
/// Resolve once while Read6DD5B0 executes; later constructors cannot change the
/// meaning of a short index or make a missing reference spring a new instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DefinitionReference {
    Team(usize),
    Trigger(usize),
    Tag(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RuntimeAction {
    entry: ActionEntry,
    reference: Option<DefinitionReference>,
    /// Original Read6DD5B0 materializes +90 once, including Vox753250.
    value: Option<i32>,
    /// Offline: the SOUNDMD name resolved by Read6DD7CE/FindIndex7514D0.
    /// Network playback: the authored name or nonnegative literal slot,
    /// resolved only by the client's audio owner. Also carries action21's
    /// network EVA reference; gameplay uses the unchanged numeric `value`.
    sound: Option<crate::rules::sound_ini::SoundReference>,
}

impl RuntimeAction {
    #[cfg(any(test, feature = "test-support"))]
    pub fn entry_for_test(&self) -> &ActionEntry {
        &self.entry
    }

    /// Sets the authored entry's waypoint.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_waypoint_index_for_test(&mut self, waypoint: Option<u32>) {
        self.entry.waypoint_index = waypoint;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reference_for_test(&self) -> Option<DefinitionReference> {
        self.reference
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn value_for_test(&self) -> Option<i32> {
        self.value
    }

    fn playback_operand(&self) -> bool {
        let kind = self.entry.kind;
        match self.entry.params.first().map_or(0, |value| crt_atoi(value)) {
            6 => kind == 21,
            7 => matches!(kind, 19 | 98 | 99),
            8 => kind == 20,
            _ => matches!(kind, 19 | 20 | 21 | 98 | 99),
        }
    }

    // VERA network adaptation: ObjectClass::Set_Custom_Sound5F6CB0 and
    // AI5F3E70 keep the same requested identity and wake/sleep admission on
    // every peer even when one client cannot play it. A negative literal
    // still means no sound. No RNG, timer or detach is added by this read.
    //
    // RESIDUAL: an action-99 name stays a name here, so where this player's
    // catalog lacks it the object keeps a custom sound (and stays awake for
    // it) whose every PlayAt7509E0 visit finds no cue and stops the object's
    // live handle: its previous loop is cut. Native resolves the name in each
    // player's own catalog to -1, and Set_Custom_Sound5F6CB0(-1) detaches the
    // handle through 405FD0, so the loop plays out. Network games only; a
    // misspelt, mod-only or locally missing name on a building or tree that
    // already plays a custom sound.
    fn retain_network_playback(&mut self) {
        if !self.playback_operand() || self.entry.kind == 20 {
            return;
        }
        use crate::rules::sound_ini::SoundReference;
        self.sound = match self.entry.params.first().map_or(0, |value| crt_atoi(value)) {
            6 | 7 => self
                .entry
                .params
                .get(1)
                .filter(|name| !name.is_empty())
                .map(|name| SoundReference::Name(name.to_ascii_uppercase())),
            _ => self
                .value
                .filter(|index| *index >= 0)
                .map(SoundReference::Index),
        };
    }
}

impl Hash for RuntimeAction {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.entry.hash(hasher);
        self.reference.hash(hasher);
        // VERA network adaptation: Read6DD7BC/6DD7CE/6DD7E0 resolves a
        // playback operand against a process catalog. Its raw name/index is
        // already in entry; local resolution is not shared simulation state.
        // An unusual action such as SetTimer27 still consumes +90 as gameplay
        // and must keep its actual resolved value in the hash.
        if !self.playback_operand() {
            self.value.hash(hasher);
            self.sound.hash(hasher);
        }
    }
}

/// Original shared TEvent+54, constructed null. Map parsing owns only the
/// condition; this Type-owned node retains the actual entering House across
/// live instances, Reset726400 and Enable. EventRegister7264C0 forwards it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RuntimeEvent {
    condition: EventCondition,
    retained_house: Option<crate::sim::intern::InternedId>,
}

impl RuntimeEvent {
    #[cfg(any(test, feature = "test-support"))]
    pub fn condition_for_test(&self) -> &EventCondition {
        &self.condition
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn retained_house_for_test(&self) -> Option<crate::sim::intern::InternedId> {
        self.retained_house
    }
}
impl From<EventCondition> for RuntimeEvent {
    fn from(condition: EventCondition) -> Self {
        Self {
            condition,
            retained_house: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TriggerType {
    id: String,
    owner: Option<String>,
    linked: Option<usize>,
    enabled: bool,
    /// Literal Type+9C/9D/9E order, indexed by Scenario difficulty0/1/2.
    difficulty: [bool; 3],
    events: Vec<RuntimeEvent>,
    /// Header token8, sticky Type+A0 Read727475..72749B; Engineer Tag transfer.
    transfer_on_capture: bool,
    actions: Vec<RuntimeAction>,
}

impl TriggerType {
    #[cfg(any(test, feature = "test-support"))]
    pub fn id_for_test(&self) -> &str {
        &self.id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn events_for_test(&self) -> &[RuntimeEvent] {
        &self.events
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn actions_for_test(&self) -> &[RuntimeAction] {
        &self.actions
    }

    // Constructor726C80, not a header manufactured from retail defaults.
    fn new(id: String) -> Self {
        Self {
            id,
            owner: None,
            linked: None,
            enabled: true,
            difficulty: [true; 3],
            events: Vec::new(),
            transfer_on_capture: false,
            actions: Vec::new(),
        }
    }
    fn admits_difficulty(&self, difficulty: i32) -> bool {
        usize::try_from(difficulty)
            .ok()
            .and_then(|i| self.difficulty.get(i))
            .copied()
            .unwrap_or(true)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TagType {
    id: String,
    /// TagType6E6080 stores a separate48-byte display name used by6E5E70.
    name: String,
    repeat: i32,
    trigger: Option<usize>,
}

impl TagType {
    #[cfg(any(test, feature = "test-support"))]
    pub fn id_for_test(&self) -> &str {
        &self.id
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RuntimeDefinitions {
    team_types: Vec<String>,
    /// TeamType+D0 references resolved during physical Read6F1341. This is
    /// the sole owner; Team constructors consume the retained ordinal and
    /// never re-run a factory or infer the pointer from a truncated Type ID.
    team_tags: Vec<Option<usize>>,
    trigger_types: Vec<TriggerType>,
    tag_types: Vec<TagType>,
}

mod actions;
mod definitions;
mod dispatch;
mod events;
pub mod lifecycle;
mod module_events;
mod module_triggers;
#[cfg(any(test, feature = "dev-overlays"))]
mod trace;
mod untriggered;

pub use untriggered::{StockActionCall, StockReference, StockReferenceKind};

pub use module_events::StockInput;
pub use module_events::value_names_house;
pub use module_events::{
    StockClass, StockReading, stock_class, stock_poll_due, value_filters_actor_house,
};
pub use module_triggers::{
    DeferredFiring, MAX_BACKLOG_RECORDS, MAX_DEFERRED, MAX_QUEUED_RECORDS, MAX_RECORDS_PER_FRAME,
    ModuleTrigger, ModuleTriggers, ProductionAnswers, TriggerScope,
};

use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::world::house_by_country_index;
pub(crate) use actions::talk_bubble_set_object_and_frame;
pub(crate) use ares::KillDriverPasses;
pub(crate) use ares::raise_ares_super_event;
#[cfg(test)]
use definitions::event_classification;
#[cfg(any(test, feature = "test-support"))]
pub use dispatch::cell_trigger_tag_for_test;
#[cfg(any(test, feature = "test-support"))]
pub use dispatch::clear_tag_dispatch_trace_for_test;
pub(crate) use dispatch::dispatch_airborne_cell_tag_event;
pub use dispatch::global_variables;
#[cfg(any(test, feature = "test-support"))]
pub use dispatch::tag_dispatch_trace_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use dispatch::trigger_local_is_set_for_test;
pub(crate) use lifecycle::attach_object_trigger_tag;
pub use lifecycle::attach_team_trigger_tag;
pub use lifecycle::classify_map_triggers;
pub(crate) use lifecycle::delete_live_tag;
#[cfg(test)]
pub(crate) use lifecycle::inherit_local_variables_for_fresh_load;
pub use lifecycle::initialize_trigger_definitions;
pub use lifecycle::install_authored_cell_trigger_tags;
#[cfg(any(test, feature = "test-support"))]
pub use lifecycle::install_team_ai_registry;
pub use lifecycle::object_has_trigger_tag;
#[cfg(test)]
pub(crate) use lifecycle::retain_local_variables_for_fresh_load;
pub(crate) use lifecycle::trigger_definitions_prepared;
pub use lifecycle::trigger_difficulty;
pub(crate) use lifecycle::validate_restored_trigger_runtime;
pub use module_events::module_stock_event_holds;
#[cfg(any(test, feature = "dev-overlays"))]
use trace::TriggerTrace;
#[cfg(any(test, feature = "dev-overlays"))]
pub use trace::{TraceTag, TriggerSpringRecord, TriggerTraceEvent};

pub use untriggered::stock_definition;
pub use untriggered::stock_team_type_name;

/// Record a reinforcement member the placement could not place; nothing
/// where the trigger trace is not built.
pub(crate) fn trace_placement_refused(
    triggers: &mut TriggerRuntime,
    binary_frame: u32,
    cell: (i16, i16),
) {
    #[cfg(any(test, feature = "dev-overlays"))]
    trace::trace_placement_refused(triggers, binary_frame, cell);
    #[cfg(not(any(test, feature = "dev-overlays")))]
    let _ = (triggers, binary_frame, cell);
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LiveTrigger {
    type_index: usize,
    timer: CdTimer,
    completed: u32,
    /// Live+2C, ctor725FB5 null; only nonnull shared Event+54 forwards here.
    retained_house: Option<crate::sim::intern::InternedId>,
    enabled: bool,
    pending: bool,
}

impl LiveTrigger {
    #[cfg(any(test, feature = "test-support"))]
    pub fn type_index_for_test(&self) -> usize {
        self.type_index
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn timer_for_test(&self) -> CdTimer {
        self.timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn enabled_for_test(&self) -> bool {
        self.enabled
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn retained_house_for_test(&self) -> Option<crate::sim::intern::InternedId> {
        self.retained_house
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveTag {
    type_index: usize,
    ///6E4F44 prepends instances, reversing definition-construction order.
    triggers: Vec<usize>,
    /// Native+2C is written by attachment operations, not reconstructed from
    /// live Object/Cell indexes. Object5F3B80 frees an attached Object without
    /// decrementing this counter; damage-events' destruction controls pin it.
    refs: i32,
    attached_cell: (i16, i16),
    pending: bool,
    dispatch_guard: bool,
}

impl LiveTag {
    #[cfg(any(test, feature = "test-support"))]
    pub fn type_index_for_test(&self) -> usize {
        self.type_index
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn triggers_for_test(&self) -> &[usize] {
        &self.triggers
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn refs_for_test(&self) -> i32 {
        self.refs
    }
}
// The derived fold, but with the trigger list as 64-bit words on every
// target ([`hash_indices`]).
impl Hash for LiveTag {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.type_index.hash(hasher);
        hash_indices(&self.triggers, hasher);
        self.refs.hash(hasher);
        self.attached_cell.hash(hasher);
        self.pending.hash(hasher);
        self.dispatch_guard.hash(hasher);
    }
}
/// Team IDs and Techno stable IDs belong to separate identity domains.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum TagAttachment {
    Object(u64),
    Team(u64),
}

/// Derived runtime indexes for O(1) object/team tag lookups, tag detachment,
/// and trigger deletion. Lazily populated on first mutation after construction
/// or deserialization; never saved or hashed.
#[derive(Debug, Clone, Default)]
struct TriggerIndexes {
    ready: bool,
    object_attachments: crate::sim::paged_index::PagedIndex<usize>,
    team_attachments: crate::sim::paged_index::PagedIndex<usize>,
    tag_attachments: Vec<Vec<TagAttachment>>,
    tag_cells: crate::util::lookup_hash::LookupMap<usize, Vec<NativeCellIdentity>>,
    trigger_parent_tag: Vec<Option<usize>>,
    team_type_tag_cache: (
        usize,
        crate::util::lookup_hash::LookupMap<crate::sim::intern::InternedId, Option<usize>>,
    ),
    /// Derived cache: `team_types.len()` and ASCII-lowercased TeamType name to
    /// its TeamType Tag ordinal. `attach_team_trigger_tag` otherwise scans the
    /// whole `team_types` vector once per distinct TeamType.
    team_type_tag_by_name: (
        usize,
        crate::util::lookup_hash::LookupMap<String, Option<usize>>,
    ),
}

impl TriggerRuntime {
    /// Every live trigger's timer counts `frames` later (the dropship loadout
    /// phase), so an elapsed-time event measures the battle only.
    pub(crate) fn delay_timers(&mut self, frames: i32) {
        for trigger in self.triggers.iter_mut().flatten() {
            trigger.timer.delay(frames);
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TriggerRuntime {
    globals_set: BTreeSet<u32>,
    locals_set: BTreeSet<u32>,
    definitions: definitions::Registered,
    tags: Vec<Option<LiveTag>>,
    triggers: Vec<Option<LiveTrigger>>,
    /// Native registry order survives storage holes and stable-removal.
    tag_order: Vec<usize>,
    trigger_order: Vec<usize>,
    logic_tags: Vec<usize>,
    map_tags: Vec<usize>,
    house_tags: BTreeMap<crate::sim::intern::InternedId, Vec<usize>>,
    attachments: BTreeMap<TagAttachment, usize>,
    /// CellClass allocation identity, including the process-wide Dummy. Two
    /// authored coordinates can resolve to one retained cell attachment.
    cell_tags: BTreeMap<NativeCellIdentity, usize>,
    /// Scenario+34AA/34A9/34AB/34BE, consumed in Logic55AFB0 order.
    dirty: [bool; 4],
    logic_cursor: i32,
    map_cursor: i32,
    definitions_prepared: bool,
    classified: bool,
    /// Triggers Wasm extension modules made, with their bindings and queued
    /// records (RFC 0001 section 7). Empty without modules.
    module: ModuleTriggers,
    /// Derived cache: `(trigger_types.len(), any_has_event_24)` so cell arrivals
    /// skip scanning `map_tags` when no trigger definition listens for zone entry.
    #[serde(skip)]
    has_event24_cache: Option<(usize, bool)>,
    /// Derived runtime lookup and reverse indexes; never saved or hashed.
    #[serde(skip)]
    indexes: TriggerIndexes,
    /// The empty stand-in of a presentation copy of the world
    /// ([`Self::detached`]). Debug builds refuse reads of it.
    #[serde(skip)]
    detached: bool,
    /// Whether event sites also build payloads for client modules' forwarded
    /// `SimEvent` kinds (`sim::ext_modules::client_outbox`). Presentation
    /// only: set when modules are installed or restored, never saved.
    #[serde(skip)]
    client_forward: bool,
    /// Scratch for one synchronous Spring call tree. Empty between dispatches;
    /// save/restore and checksums keep only the authoritative trigger state.
    #[serde(skip)]
    spring_depth: usize,
    #[serde(skip)]
    spring_actions_left: usize,
    #[serde(skip)]
    movie: dispatch::MovieDispatch,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    fixture_difficulty: Option<i32>,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    action_trace: Vec<(i32, i32)>,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    dispatch_trace: Vec<(usize, i32)>,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    poll_dispatch_calls: usize,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    freed_trace: Vec<&'static str>,
    /// Native stock comparison abandons its real first-poll stack at the same
    /// first gameplay action boundary; no action receives a success substitute.
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    stop_before_action: Option<i32>,
    /// Dev campaign trigger-trace capture: `Some` while recording.
    #[cfg(any(test, feature = "dev-overlays"))]
    #[serde(skip)]
    trace: Option<TriggerTrace>,
}

/// Draw-free transfer of the outgoing Scenario's local values into a fresh
/// Scenario. TriggerRuntime remains authoritative; saved restoration does not
/// use this transfer. ClearScene6851F0 clears globals, but retains these slots.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "Vec<u32>", into = "Vec<u32>")]
pub struct RetainedLocalVariables {
    set: BTreeSet<u32>,
}

impl TryFrom<Vec<u32>> for RetainedLocalVariables {
    type Error = &'static str;

    fn try_from(indices: Vec<u32>) -> Result<Self, Self::Error> {
        if indices.len() > 100
            || indices.iter().any(|&index| index >= 100)
            || indices.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err("invalid co-op local variable indices");
        }
        Ok(Self {
            set: indices.into_iter().collect(),
        })
    }
}

impl From<RetainedLocalVariables> for Vec<u32> {
    fn from(locals: RetainedLocalVariables) -> Self {
        locals.set.into_iter().collect()
    }
}

impl PartialEq for TriggerRuntime {
    fn eq(&self, other: &Self) -> bool {
        self.globals_set == other.globals_set
            && self.locals_set == other.locals_set
            && self.tables() == other.tables()
            && self.tags == other.tags
            && self.triggers == other.triggers
            && self.tag_order == other.tag_order
            && self.trigger_order == other.trigger_order
            && self.logic_tags == other.logic_tags
            && self.map_tags == other.map_tags
            && self.house_tags == other.house_tags
            && self.attachments == other.attachments
            && self.cell_tags == other.cell_tags
            && self.dirty == other.dirty
            && self.logic_cursor == other.logic_cursor
            && self.map_cursor == other.map_cursor
            && self.definitions_prepared == other.definitions_prepared
            && self.classified == other.classified
            && self.module == other.module
    }
}
impl Eq for TriggerRuntime {}

impl TriggerRuntime {
    /// The empty runtime a presentation copy of the world holds in place of
    /// the triggers (`Simulation::presentation_copy`): only gameplay reads
    /// them. Debug builds panic on a read of it, so a reader of the copy
    /// shows up instead of finding no trigger.
    pub(crate) fn detached() -> Self {
        Self {
            detached: true,
            ..Self::default()
        }
    }

    /// Debug builds: refuse a read of a [`Self::detached`] runtime.
    #[inline]
    pub(crate) fn check_attached(&self) {
        debug_assert!(
            !self.detached,
            "read of the triggers of a presentation copy of the world: only the live world holds them"
        );
    }

    /// `TeamTypeClass::Array[index]` (`0x00A8ECA4`) by ID, in constructor
    /// order. None past its end, where native reads out of bounds.
    pub fn team_type_at(&self, index: usize) -> Option<&str> {
        self.tables().team_types.get(index).map(String::as_str)
    }

    /// Populate transient lookup and reverse indexes from authoritative maps
    /// once after construction or deserialization.
    pub(super) fn ensure_indexes(&mut self) {
        if self.indexes.ready
            && self.indexes.tag_attachments.len() == self.tags.len()
            && self.indexes.trigger_parent_tag.len() == self.triggers.len()
        {
            return;
        }
        self.indexes.object_attachments.clear();
        self.indexes.team_attachments.clear();
        self.indexes.tag_attachments.clear();
        self.indexes
            .tag_attachments
            .resize_with(self.tags.len(), Vec::new);
        for (&attachment, &tag) in &self.attachments {
            match attachment {
                TagAttachment::Object(id) => {
                    self.indexes.object_attachments.insert(id, tag);
                }
                TagAttachment::Team(id) => {
                    self.indexes.team_attachments.insert(id, tag);
                }
            }
            if tag >= self.indexes.tag_attachments.len() {
                self.indexes.tag_attachments.resize_with(tag + 1, Vec::new);
            }
            self.indexes.tag_attachments[tag].push(attachment);
        }
        self.indexes.tag_cells.clear();
        for (&cell, &tag) in &self.cell_tags {
            self.indexes.tag_cells.entry(tag).or_default().push(cell);
        }
        self.indexes.trigger_parent_tag.clear();
        self.indexes
            .trigger_parent_tag
            .resize(self.triggers.len(), None);
        for (tag_index, tag) in self.tags.iter().enumerate() {
            if let Some(tag) = tag {
                for &trigger in &tag.triggers {
                    if trigger >= self.indexes.trigger_parent_tag.len() {
                        self.indexes.trigger_parent_tag.resize(trigger + 1, None);
                    }
                    self.indexes.trigger_parent_tag[trigger] = Some(tag_index);
                }
            }
        }
        self.indexes.ready = true;
    }

    /// A selection raises an event on the entire attached tag. Besides
    /// Selected, other conditions such as Any can respond to that event.
    pub fn observes_selection(&self, additions: &[u64]) -> bool {
        self.check_attached();
        !additions.is_empty()
            && (self.module_listens(33)
                || (!self.attachments.is_empty()
                    && additions.iter().any(|&id| self.object_tag(id).is_some())))
    }

    #[inline]
    pub fn object_tag(&self, subject: u64) -> Option<usize> {
        if self.attachments.is_empty() {
            return None;
        }
        if self.indexes.ready {
            let tag = self.indexes.object_attachments.get(&subject).copied();
            debug_assert_eq!(
                tag,
                self.attachments
                    .get(&TagAttachment::Object(subject))
                    .copied(),
                "object_attachments index diverged for object {subject}"
            );
            tag
        } else {
            self.attachments
                .get(&TagAttachment::Object(subject))
                .copied()
        }
    }

    #[inline]
    pub(super) fn team_tag(&self, team: u64) -> Option<usize> {
        if self.attachments.is_empty() {
            return None;
        }
        if self.indexes.ready {
            let tag = self.indexes.team_attachments.get(&team).copied();
            debug_assert_eq!(
                tag,
                self.attachments.get(&TagAttachment::Team(team)).copied(),
                "team_attachments index diverged for team {team}"
            );
            tag
        } else {
            self.attachments.get(&TagAttachment::Team(team)).copied()
        }
    }

    fn index_remove_tag_attachment(&mut self, tag: usize, attachment: TagAttachment) {
        if let Some(list) = self.indexes.tag_attachments.get_mut(tag)
            && let Some(pos) = list.iter().position(|&item| item == attachment)
        {
            list.swap_remove(pos);
        }
    }

    fn index_add_tag_attachment(&mut self, tag: usize, attachment: TagAttachment) {
        if tag >= self.indexes.tag_attachments.len() {
            self.indexes.tag_attachments.resize_with(tag + 1, Vec::new);
        }
        self.indexes.tag_attachments[tag].push(attachment);
    }

    fn index_remove_tag_cell(&mut self, tag: usize, cell: NativeCellIdentity) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) =
            self.indexes.tag_cells.entry(tag)
        {
            let list = entry.get_mut();
            if let Some(pos) = list.iter().position(|&item| item == cell) {
                list.swap_remove(pos);
            }
            if list.is_empty() {
                entry.remove();
            }
        }
    }

    /// Trigger deleting destructor726950 selected by the common725C70 owner.
    /// Pointer expiry splices this identity out of every live Tag chain.
    pub(crate) fn delete_live_trigger(&mut self, index: usize) {
        if self.trigger(index).is_none() {
            return;
        }
        self.ensure_indexes();
        if let Some(parent) = self
            .indexes
            .trigger_parent_tag
            .get_mut(index)
            .and_then(Option::take)
            && let Some(tag) = self.tags.get_mut(parent).and_then(Option::as_mut)
        {
            tag.triggers.retain(|&t| t != index);
        }
        debug_assert!(
            self.tags
                .iter()
                .flatten()
                .all(|tag| !tag.triggers.contains(&index)),
            "trigger_parent_tag missed live tag referencing trigger {index}"
        );
        if let Ok(pos) = self.trigger_order.binary_search(&index) {
            self.trigger_order.remove(pos);
        } else {
            self.trigger_order.retain(|&t| t != index);
        }
        self.triggers[index] = None;
        #[cfg(any(test, feature = "test-support"))]
        self.freed_trace.push("trigger");
    }

    pub(crate) fn has_live_tag(&self, id: usize) -> bool {
        self.tag(id).is_some()
    }
    pub(crate) fn has_live_trigger(&self, id: usize) -> bool {
        self.trigger(id).is_some()
    }

    /// Map568CDB..568DCA's fresh InitCellAttributes line-marker subset.
    /// The caller supplies its existing anti-diagonal final cell iterator and
    /// the MapClass cell-array rect (`+0x124..+0x130`) the lines span.
    /// Horizontal25 wins over vertical26 for a Tag carrying both. Flags
    /// remain on cells after a later Tag detach, as the native writer does.
    /// Steam gamemd; tools/spatial_oracle/tag_lifecycle --line-events.
    pub(crate) fn initialize_cell_trigger_lines(
        &self,
        bounds: crate::sim::cell_rect::NativeStartBounds,
        terrain: &mut ResolvedTerrainGrid,
        cells: impl Iterator<Item = (i32, i32)>,
    ) {
        for (x, y) in cells {
            let source = terrain.native_cell_identity((x as i16, y as i16));
            let Some(tag) = self.cell_tags.get(&source).copied() else {
                continue;
            };
            let Some(tag) = self.tag(tag) else {
                continue;
            };
            let coord = terrain.native_cell_coord(source);
            let (kind, count, flag) = if self.tables().has_event(tag.type_index, 25) {
                (25, bounds.width, 0x100000)
            } else if self.tables().has_event(tag.type_index, 26) {
                (26, bounds.height, 0x200000)
            } else {
                continue;
            };
            for offset in 0..count {
                let cell = if kind == 25 {
                    (bounds.min_rx.wrapping_add(offset) as i16, coord.1)
                } else {
                    (coord.0, bounds.min_ry.wrapping_add(offset) as i16)
                };
                let identity = terrain.native_cell_identity(cell);
                let flags = terrain.native_cell_flags(identity) | flag;
                terrain.write_native_cell_flags(identity, flags);
            }
        }
    }
    pub fn hash_state(&self, hasher: &mut impl Hasher) {
        // Definition ordinals, timers, active registration order, attachments
        // and the deferred queue affect later actions and are all retained.
        // Observers never participate in this fold. Index lists fold as
        // 64-bit words on every target ([`hash_indices`]).
        self.hash_globals(hasher);
        self.hash_locals(hasher);
        self.hash_definitions(hasher);
        self.hash_live(hasher);
    }

    // A start report lists the four parts of `hash_state` apart
    // (`Simulation::state_hash_owners`); together they fold the same bytes.

    /// The set Scenario globals.
    pub(crate) fn hash_globals(&self, hasher: &mut impl Hasher) {
        self.globals_set.hash(hasher);
    }

    /// The set locals.
    pub(crate) fn hash_locals(&self, hasher: &mut impl Hasher) {
        self.locals_set.hash(hasher);
    }

    /// The map's TeamType names, and its trigger and Tag types with their
    /// events and actions.
    pub(crate) fn hash_definitions(&self, hasher: &mut impl Hasher) {
        self.tables().hash(hasher);
    }

    /// The live Tags and triggers, their orders, attachments and cursors.
    pub(crate) fn hash_live(&self, hasher: &mut impl Hasher) {
        self.hash_live_world(hasher);
        // Stock play has no module triggers and folds nothing new.
        if !self.module.is_empty() {
            b"module-triggers-v1".hash(hasher);
            self.module.hash(hasher);
        }
    }

    /// Bot-only subscriptions cannot decide or write directly. Their
    /// resulting host operations, if any, are recorded on the bot input lane.
    pub(crate) fn hash_live_world(&self, hasher: &mut impl Hasher) {
        self.tags.hash(hasher);
        self.triggers.hash(hasher);
        hash_indices(&self.tag_order, hasher);
        hash_indices(&self.trigger_order, hasher);
        hash_indices(&self.logic_tags, hasher);
        hash_indices(&self.map_tags, hasher);
        self.house_tags.len().hash(hasher);
        for (house, tags) in &self.house_tags {
            house.hash(hasher);
            hash_indices(tags, hasher);
        }
        self.attachments.hash(hasher);
        self.cell_tags.hash(hasher);
        self.dirty.hash(hasher);
        self.logic_cursor.hash(hasher);
        self.map_cursor.hash(hasher);
        self.definitions_prepared.hash(hasher);
        self.classified.hash(hasher);
    }

    /// The module trigger registry (`module_triggers`).
    pub fn module_triggers(&self) -> &ModuleTriggers {
        &self.module
    }

    pub fn module_triggers_mut(&mut self) -> &mut ModuleTriggers {
        &mut self.module
    }

    /// Whether any module trigger or client event forwarding is active.
    #[inline]
    pub fn has_any_module_listener(&self) -> bool {
        !self.module.kinds().is_empty() || self.client_forward
    }

    /// Whether a module trigger listens for event `kind`: the one check an
    /// event site makes before it builds a payload (RFC 0001 section 15).
    /// With client forwarding on it is also true for the kinds client
    /// modules receive as `SimEvent`.
    #[inline]
    pub fn module_listens(&self, kind: i32) -> bool {
        self.module.listens(kind) || self.forwards_to_clients(kind)
    }

    /// Whether object event `kind` raised on `subject` reaches anything: the
    /// object's attached Tag, or a module or client listening for `kind`
    /// (the two receivers of `Simulation::dispatch_object_tag_event`).
    #[inline]
    pub(crate) fn object_event_listened(&self, subject: u64, kind: i32) -> bool {
        self.object_tag(subject).is_some() || self.module_listens(kind)
    }

    /// Whether an event of `kind` goes to the client outbox.
    #[inline]
    pub fn forwards_to_clients(&self, kind: i32) -> bool {
        self.client_forward && crate::sim::ext_modules::CLIENT_FORWARDED_EVENTS.contains(&kind)
    }

    /// Whether events of the forwarded kinds go to the client outbox: on
    /// while client modules run.
    pub fn set_client_forwarding(&mut self, on: bool) {
        self.client_forward = on;
    }

    /// Whether a module trigger decides event `kind`: the one check a
    /// decision point makes before it builds a request (RFC 0001 15.1).
    #[inline]
    pub(crate) fn module_decides(&self, kind: i32) -> bool {
        self.module.decides(kind)
    }

    /// VERA-only match-checksum terms
    /// ([`Simulation::multiplayer_frame_checksum`]): each set
    /// Scenario global, then each set local (high bit set), then each live
    /// trigger in registration order with what `TriggerClass::ComputeCRC @
    /// 0x00726790` folds (type, Destroyed `+0x30`, Enabled, the timer's
    /// remaining time, the occurred-event bits), then each live Tag with
    /// what `TagClass::ComputeCRC @ 0x006E56E0` folds (type, Destroyed).
    /// `ScenarioClass::ComputeCRC @ 0x0068B940` folds no variable; VERA adds
    /// them because actions write them and events poll them.
    pub(crate) fn fold_match_checksum(
        &self,
        frame: i32,
        checksum: &mut crate::sim::multiplayer_checksum::RetailChecksumAccumulator,
    ) {
        for &index in &self.globals_set {
            checksum.fold_value(index);
        }
        for &index in &self.locals_set {
            checksum.fold_value(index | 0x8000_0000);
        }
        for trigger in self.trigger_order.iter().filter_map(|&i| self.trigger(i)) {
            checksum.fold_value(trigger.type_index as u32);
            checksum.fold_value(u32::from(trigger.pending) | u32::from(trigger.enabled) << 1);
            checksum.fold_value(trigger.timer.remaining(frame) as u32);
            checksum.fold_value(trigger.completed);
        }
        for tag in self.tag_order.iter().filter_map(|&i| self.tag(i)) {
            checksum.fold_value(tag.type_index as u32);
            checksum.fold_value(u32::from(tag.pending));
        }
        self.module
            .fold_match_checksum(|value| checksum.fold_value(value));
    }
    pub fn tag(&self, index: usize) -> Option<&LiveTag> {
        self.tags.get(index)?.as_ref()
    }
    pub fn trigger(&self, index: usize) -> Option<&LiveTrigger> {
        self.triggers.get(index)?.as_ref()
    }
    /// The Tag's `FirstTrigger` chain, compared by `Type->ID` the way TAction
    /// 600 does (`_stricmp`, `Ext/TAction/Body.cpp:698-712`).
    pub(crate) fn tag_carries_trigger_type(&self, tag: usize, type_id: &str) -> bool {
        self.tag(tag).is_some_and(|live| {
            live.triggers.iter().any(|&live| {
                self.trigger(live)
                    .and_then(|trigger| self.tables().trigger_types.get(trigger.type_index))
                    .is_some_and(|typ| typ.id.eq_ignore_ascii_case(type_id))
            })
        })
    }
    /// The firing live trigger's type index, for action 600's type-id match.
    pub(crate) fn trigger_type_index(&self, live: usize) -> Option<usize> {
        self.trigger(live).map(|trigger| trigger.type_index)
    }
    /// The authored Type ID of a trigger type.
    pub(crate) fn trigger_type_id(&self, type_index: usize) -> Option<&str> {
        self.tables()
            .trigger_types
            .get(type_index)
            .map(|typ| typ.id.as_str())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn trigger_types_for_test(&self) -> &[TriggerType] {
        &self.tables().trigger_types
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn tag_types_for_test(&self) -> &[TagType] {
        &self.tables().tag_types
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn trigger_order_for_test(&self) -> &[usize] {
        &self.trigger_order
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn tag_order_for_test(&self) -> &[usize] {
        &self.tag_order
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn attachments_for_test(&self) -> &BTreeMap<TagAttachment, usize> {
        &self.attachments
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn action_trace_for_test(&self) -> &[(i32, i32)] {
        &self.action_trace
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn action_trace_mut_for_test(&mut self) -> &mut Vec<(i32, i32)> {
        &mut self.action_trace
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn dispatch_trace_for_test(&self) -> &[(usize, i32)] {
        &self.dispatch_trace
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn dispatch_trace_mut_for_test(&mut self) -> &mut Vec<(usize, i32)> {
        &mut self.dispatch_trace
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn poll_dispatch_calls_for_test(&self) -> usize {
        self.poll_dispatch_calls
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_poll_dispatch_calls_for_test(&mut self) {
        self.poll_dispatch_calls = 0;
    }

    /// The TeamType ids the trigger definitions name, in registry order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn team_types_for_test(&self) -> &[String] {
        &self.tables().team_types
    }
    /// The definitions' TeamType ids and the Tag each TeamType carries.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_team_types_for_test(&mut self, ids: Vec<String>, tags: Vec<Option<usize>>) {
        self.definitions.change(|tables| {
            tables.team_types = ids;
            tables.team_tags = tags;
        });
    }
    /// Empty trigger definitions, as before a scenario reads its own.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_definitions_for_test(&mut self) {
        self.definitions = Default::default();
    }
    /// TeamType `id` in the definitions, registered when missing.
    #[cfg(any(test, feature = "test-support"))]
    pub fn team_type_for_test(&mut self, id: &str) -> Option<usize> {
        self.definitions.change(|tables| tables.team_type(id))
    }
    /// TriggerType `id` in the definitions, registered when missing.
    #[cfg(any(test, feature = "test-support"))]
    pub fn trigger_type_for_test(&mut self, id: &str) -> Option<usize> {
        self.definitions.change(|tables| tables.trigger_type(id))
    }
    /// TagType `id` in the definitions, registered when missing.
    #[cfg(any(test, feature = "test-support"))]
    pub fn tag_type_for_test(&mut self, id: &str) -> Option<usize> {
        self.definitions.change(|tables| tables.tag_type(id))
    }
    /// An authored action as the definitions read it, without EVA, sound or
    /// theme tables.
    #[cfg(any(test, feature = "test-support"))]
    pub fn resolve_action_for_test(&mut self, entry: ActionEntry) -> RuntimeAction {
        self.definitions
            .change(|tables| tables.resolve_action_for_test(entry))
    }
    /// The house event `event` of TriggerType `trigger_type` retains.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_event_retained_house_for_test(
        &mut self,
        trigger_type: usize,
        event: usize,
        house: Option<crate::sim::intern::InternedId>,
    ) {
        self.definitions.retain_house(trigger_type, event, house);
    }
    /// The house live trigger `live` retains.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_trigger_retained_house_for_test(
        &mut self,
        live: usize,
        house: Option<crate::sim::intern::InternedId>,
    ) {
        self.triggers[live]
            .as_mut()
            .expect("a live trigger")
            .retained_house = house;
    }
    fn evaluate_event(
        &self,
        condition: &EventCondition,
        current_frame: u32,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        match condition.kind {
            EVENT_ELAPSED_SCENARIO_TIME => {
                condition.value <= (current_frame as i32) / LOGICAL_FRAMES_PER_SECOND
            }
            EVENT_GLOBAL_IS_SET
            | EVENT_GLOBAL_IS_CLEAR
            | EVENT_LOCAL_IS_SET
            | EVENT_LOCAL_IS_CLEAR => {
                let global = matches!(condition.kind, EVENT_GLOBAL_IS_SET | EVENT_GLOBAL_IS_CLEAR);
                let limit = if global { 50 } else { 100 };
                if !(0..limit).contains(&condition.value) {
                    // Native Get689760/689A00 leaves an uninitialized output
                    // byte on invalid indices. Reject malformed conditions;
                    // stack residue is not a deterministic gameplay contract.
                    return false;
                }
                let values = if global {
                    &self.globals_set
                } else {
                    &self.locals_set
                };
                values.contains(&(condition.value as u32))
                    == matches!(condition.kind, EVENT_GLOBAL_IS_SET | EVENT_LOCAL_IS_SET)
            }
            EVENT_TECHTYPE_EXISTS | EVENT_TECHTYPE_DOES_NOT_EXIST => {
                // TEventClass::HasOccurred, original gamemd.exe:
                // 71E96B/71EA30 select the last global TechnoType with an
                // exact stored ID before comparing concrete type pointers.
                // Reuse Action106's registry owner, including its explicit
                // unrepresentable truncated-identity boundary.
                let Some(object) = condition
                    .type_name
                    .as_deref()
                    .and_then(|name| rules.native_techno_type_exact(name))
                else {
                    return false;
                };
                let count = count_techtype(entities, interner, object);
                if condition.kind == EVENT_TECHTYPE_EXISTS {
                    // 71EA19 checks the signed threshold inside the scan:
                    // zero/negative still requires a nonempty Techno vector.
                    !entities.is_empty() && count as i64 >= i64::from(condition.value)
                } else {
                    count == 0
                }
            }
            _ => false,
        }
    }
}

/// Caller-owned parameters to native Tag6E53A0 / Register7264C0. `actor`
/// supplies Entered's actual House; `source` is the live source Techno passed
/// by Object5F5390, not a copied damage-source House.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct TagEventInput {
    kind: i32,
    actor: Option<u64>,
    source: Option<u64>,
    cell: (i16, i16),
    force: bool,
    /// A non-Techno object Ares passes in the Techno source slot.
    ares_source: Option<AresEventSource>,
}

/// A Tag raise a callee makes as its last act, which the world caller makes
/// when its call returns ([`crate::sim::world::CallFollowUp::Tag`]).
/// gamemd raises it before the callee returns, so the rest of any caller
/// between the two runs first (the notes' sim-scale deviation); the raise
/// then runs as a direct one: Register, Spring and the actions, nested
/// in it as they are natively ([`Simulation::raise_tag_note`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TagNote {
    /// Tag6E53A0 on the object's attached Tag, then the modules' raise
    /// ([`Simulation::dispatch_object_tag_event`]).
    Object { subject: u64, input: TagEventInput },
    /// Tag6E53A0 on the Tag the callee found: a cell's.
    Live { tag: usize, input: TagEventInput },
    /// NotifyUnderAttack's House Tag walk
    /// ([`Simulation::raise_house_attacked_tags`]).
    HouseAttacked(crate::sim::intern::InternedId),
    /// Ares' RaiseOwnerTagEvent on the owner's House Tags, then the modules'
    /// ([`raise_ares_super_event`]).
    AresSuper {
        owner: crate::sim::intern::InternedId,
        kind: i32,
        source: AresEventSource,
    },
}

impl TagNote {
    /// `kind` on `subject`'s attached Tag, with the actor and source
    /// [`Simulation::dispatch_object_tag_event`] takes.
    pub(crate) fn object(subject: u64, kind: i32, actor: Option<u64>, source: Option<u64>) -> Self {
        Self::Object {
            subject,
            input: TagEventInput {
                kind,
                actor,
                source,
                ..Default::default()
            },
        }
    }

    /// An Ares event on `subject`'s attached Tag whose source is not a
    /// Techno ([`Simulation::dispatch_object_ares_event`]).
    pub(crate) fn ares(subject: u64, kind: i32, source: Option<AresEventSource>) -> Self {
        Self::Object {
            subject,
            input: TagEventInput {
                kind,
                actor: Some(subject),
                ares_source: source,
                ..Default::default()
            },
        }
    }
}

/// What Ares 3.0 passes as RaiseEvent's `TechnoClass*` source when it is not
/// a Techno. TEventExt::HasOccured (1004F7A0) reads it only for the kind it
/// was raised with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AresEventSource {
    /// A HouseClass: an abductee's previous owner (74) or a destroyer's
    /// House (85).
    House(crate::sim::intern::InternedId),
    /// The fired or deactivated SuperClass, by its type (75, 76).
    Super(crate::sim::intern::InternedId),
    /// SWTypeExt::Activate's SWLaunchEventData: the Super's type and its
    /// target Cell (77).
    Launch {
        sw_type: crate::sim::intern::InternedId,
        cell: (i16, i16),
    },
}

/// The two native TeamClass event23 broadcasts use opposite array walks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TeamTagOrder {
    Forward,
    Reverse,
}

/// Spring7265C0 resolves its authored House per action, preserving the incoming
/// actor and packed Cell alongside the live Trigger. Direct TAction controls
/// may deliberately supply no live instance.
#[derive(Clone, Copy)]
pub(crate) struct TriggerActionContext {
    live_index: Option<usize>,
    incoming_house: Option<crate::sim::intern::InternedId>,
    input: TagEventInput,
}

#[cfg(any(test, feature = "test-support"))]
impl TriggerActionContext {
    /// An action of live trigger `live_index` (none for an action no live
    /// instance runs) on behalf of `incoming_house`, with no event input.
    pub(crate) fn for_test(
        live_index: Option<usize>,
        incoming_house: Option<crate::sim::intern::InternedId>,
    ) -> Self {
        Self {
            live_index,
            incoming_house,
            input: TagEventInput::default(),
        }
    }

    /// The context a dispatch gives TriggerType `type_index`'s actions:
    /// its owner as the incoming House, with no event input.
    pub(crate) fn of_trigger_type_for_test(
        world: &crate::sim::world::Simulation,
        type_index: usize,
        live_index: Option<usize>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Self {
        dispatch::trigger_action_context(
            world.interner(),
            world.houses(),
            world.trigger_runtime(),
            type_index,
            live_index,
            TagEventInput::default(),
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
impl TagEventInput {
    /// An event of `kind` with no actor, source or cell.
    pub(crate) fn of_kind_for_test(kind: i32) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }
}

/// Scenario global variables: SetGlobal689670 rejects indices from 0x32.
pub const SCENARIO_GLOBAL_COUNT: usize = 50;

impl TriggerRuntime {
    /// Retail CellClass::Constructor @ 0x0047BBF0, reached by
    /// MapClass::Resize @ 0x00565C10, directly clears Dummy+3C at 0x0047BC18.
    /// This is not ReplaceTag485250: retain Tag refs, timers and live state.
    /// Source: original gamemd.exe instructions.
    pub(super) fn reconstruct_dummy_for_map_resize(&mut self) {
        if let Some(previous) = self.cell_tags.remove(&NativeCellIdentity::Dummy)
            && self.indexes.ready
        {
            self.index_remove_tag_cell(previous, NativeCellIdentity::Dummy);
        }
    }

    fn replace_cell_trigger_tag(&mut self, cell: NativeCellIdentity, tag: Option<usize>) {
        self.ensure_indexes();
        if let Some(previous) = self.cell_tags.remove(&cell) {
            self.index_remove_tag_cell(previous, cell);
            if let Some(old) = self.tags[previous].as_mut() {
                old.refs = old.refs.wrapping_sub(1);
                #[cfg(any(test, feature = "dev-overlays"))]
                self.trace_refs(previous);
            }
        }
        if let Some(tag) = tag {
            self.cell_tags.insert(cell, tag);
            self.indexes.tag_cells.entry(tag).or_default().push(cell);
            let live = self.tags[tag]
                .as_mut()
                .expect("a Tag handed to a cell is a live Tag");
            live.refs = live.refs.wrapping_add(1);
            #[cfg(any(test, feature = "dev-overlays"))]
            self.trace_refs(tag);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn replace_trigger_tag_attachment_for_test(
        &mut self,
        attachment: TagAttachment,
        tag: Option<usize>,
    ) -> bool {
        self.replace_trigger_tag_attachment(attachment, tag)
    }

    fn replace_trigger_tag_attachment(
        &mut self,
        attachment: TagAttachment,
        tag: Option<usize>,
    ) -> bool {
        self.ensure_indexes();
        if let Some(previous) = self.attachments.remove(&attachment) {
            match attachment {
                TagAttachment::Object(id) => {
                    self.indexes.object_attachments.remove(&id);
                }
                TagAttachment::Team(id) => {
                    self.indexes.team_attachments.remove(&id);
                }
            }
            self.index_remove_tag_attachment(previous, attachment);
            if let Some(old) = self.tags[previous].as_mut()
                && matches!(attachment, TagAttachment::Object(_))
            {
                old.refs = old.refs.wrapping_sub(1);
                #[cfg(any(test, feature = "dev-overlays"))]
                self.trace_refs(previous);
            }
        }
        if let Some(tag) = tag {
            self.attachments.insert(attachment, tag);
            match attachment {
                TagAttachment::Object(id) => {
                    self.indexes.object_attachments.insert(id, tag);
                }
                TagAttachment::Team(id) => {
                    self.indexes.team_attachments.insert(id, tag);
                }
            }
            self.index_add_tag_attachment(tag, attachment);
            let live = self.tags[tag]
                .as_mut()
                .expect("a Tag handed to an attachment is a live Tag");
            if matches!(attachment, TagAttachment::Object(_)) {
                live.refs = live.refs.wrapping_add(1);
                #[cfg(any(test, feature = "dev-overlays"))]
                self.trace_refs(tag);
            }
        }
        tag.is_some()
    }
    /// Physical Object storage disappears without a SetTag5F5B50 call.
    /// Steam gamemd Object5F3B80, including actual scalar/drain controls in
    /// tag_lifecycle --damage-events, leaves Tag+2C and the Tag itself intact.
    /// Remove only the Rust index whose source object no longer exists; no
    /// counter write, pending ticket, RNG draw or timer change belongs here.
    pub(crate) fn finalize_object_trigger_tag_attachment(&mut self, object: u64) {
        if !self.attachments.is_empty() {
            if !self.indexes.ready || self.indexes.object_attachments.contains_key(&object) {
                if let Some(previous) = self.attachments.remove(&TagAttachment::Object(object))
                    && self.indexes.ready
                {
                    self.indexes.object_attachments.remove(&object);
                    self.index_remove_tag_attachment(previous, TagAttachment::Object(object));
                }
            } else {
                debug_assert!(
                    !self
                        .attachments
                        .contains_key(&TagAttachment::Object(object)),
                    "object_attachments missed finalizing attachment for {object}"
                );
            }
        }
        // A module trigger binding goes with its object (RFC 0001 section 7).
        self.module.forget_object(object);
    }
    pub fn attach_team_member_trigger_tag(&mut self, team: u64, object: u64) {
        // AddMember6EA582..6EA587 skips attachment when Team+70 is NULL,
        // retaining an authored Object Tag. The B3/Passengers admission gate
        // belongs to the shared Team caller; Object5F5B50 owns references.
        // Executed controls: tools/spatial_oracle/team_creation.member_tag.
        let Some(tag) = self.team_tag(team) else {
            return;
        };
        self.replace_trigger_tag_attachment(TagAttachment::Object(object), Some(tag));
    }
    /// Team RemoveMember6EA892..6EA8B5 may clear only the Team's own Tag.
    /// Its caller retains the native House admission gate; authored object
    /// attachments belonging to another Tag remain intact.
    pub(crate) fn clear_team_member_trigger_tag(&mut self, team: u64, object: u64) {
        if let Some(tag) = self.team_tag(team)
            && self.object_tag(object) == Some(tag)
        {
            self.replace_trigger_tag_attachment(TagAttachment::Object(object), None);
        }
    }
    fn detach_live_tag(&mut self, index: usize) {
        self.ensure_indexes();
        //7258D0 -> every Object/Cell, Map577920 and Logic55B880. This does
        // not set Tag.pending; ProcessTriggerEvent queues its removal separately.
        if !self.logic_tags.is_empty() {
            self.logic_tags.retain(|&tag| tag != index);
        }
        if !self.map_tags.is_empty() {
            self.map_tags.retain(|&tag| tag != index);
        }
        for tags in self.house_tags.values_mut() {
            if !tags.is_empty() {
                tags.retain(|&tag| tag != index);
            }
        }
        if let Some(attached) = self.indexes.tag_attachments.get_mut(index)
            && !attached.is_empty()
        {
            let mut attachments = std::mem::take(attached);
            if attachments.len() > 1 {
                attachments.sort_unstable();
            }
            for attachment in attachments {
                self.replace_trigger_tag_attachment(attachment, None);
            }
        }
        debug_assert!(
            !self.attachments.values().any(|&tag| tag == index),
            "tag_attachments missed attachment for tag {index}"
        );
        if let Some(mut cells) = self.indexes.tag_cells.remove(&index) {
            if cells.len() > 1 {
                cells.sort_unstable();
            }
            for cell in cells {
                self.replace_cell_trigger_tag(cell, None);
            }
        }
        debug_assert!(
            !self.cell_tags.values().any(|&tag| tag == index),
            "tag_cells missed cell for tag {index}"
        );
    }
    fn adjust_tag_destructor_cursors(&mut self, flags: u8, game_state: i32, started: bool) {
        if (game_state as u8) == 0 || !started {
            return;
        }
        for (bit, cursor, count) in [
            (16, &mut self.logic_cursor, self.logic_tags.len()),
            (4, &mut self.map_cursor, self.map_tags.len()),
        ] {
            if flags & bit != 0 && *cursor >= -1 {
                *cursor = cursor.wrapping_sub(1);
                if *cursor < 0 && count == 0 {
                    *cursor = 0;
                }
            }
        }
    }
    /// Pickup481AC1 writes Scenario+34BE only after its optional Tag callback
    /// survives. Logic55AFB0 consumes and clears this existing serialized flag.
    /// Steam gamemd; tools/spatial_oracle/trigger_crate.json.
    pub(crate) fn mark_crate_pickup_event(&mut self) {
        self.dirty[3] = true;
    }
    /// LogicClass::AI's ambient fade writes Scenario+34AB after each step
    /// (`0x0055B4BA`), so the next Logic55AFB0 poll tries events 45/46
    /// before event 13.
    pub(crate) fn mark_ambient_light_changed(&mut self) {
        self.dirty[2] = true;
    }
    /// TagClass::IsTransferable6E57C0 reads each linked LIVE Trigger's
    /// Type+A0, without enabled, pending or difficulty tests (retail gamemd).
    pub(crate) fn object_tag_is_transferable(&self, object: u64) -> bool {
        self.object_tag(object)
            .and_then(|tag| self.tag(tag))
            .is_some_and(|tag| {
                tag.triggers.iter().any(|&live| {
                    self.trigger(live).is_some_and(|trigger| {
                        self.tables().trigger_types[trigger.type_index].transfer_on_capture
                    })
                })
            })
    }

    /// ObjectClass::SetTag5F5B50 after IsTransferable6E57C0: engineer
    /// capture519F66, thief capture520439 and vehicle crew738374 all copy
    /// the attachment. The source keeps its reference; the old zero-ref Tag
    /// is not deleted here. Source: retail gamemd.exe instructions.
    pub(crate) fn transfer_object_tag(&mut self, source: u64, target: u64) {
        if self.object_tag_is_transferable(source) {
            let tag = self.object_tag(source);
            self.replace_trigger_tag_attachment(TagAttachment::Object(target), tag);
        }
    }

    /// Unconditionally moves an attached trigger tag from one object to
    /// another (for example when a vehicle deploys into a building or a
    /// building undeploys back into a vehicle). Attaches to `target` before
    /// detaching `source` so the tag's live reference count never drops to
    /// zero transiently.
    pub(crate) fn move_object_tag(&mut self, source: u64, target: u64) {
        if source == target {
            return;
        }
        if let Some(tag) = self.object_tag(source) {
            self.replace_trigger_tag_attachment(TagAttachment::Object(target), Some(tag));
            self.replace_trigger_tag_attachment(TagAttachment::Object(source), None);
        }
    }
}

fn validate_live_registry<T>(
    family: &str,
    entries: &[Option<T>],
    order: &[usize],
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for &index in order {
        if !seen.insert(index) || entries.get(index).is_none_or(Option::is_none) {
            return Err(format!("{family} registry has an invalid identity {index}"));
        }
    }
    if seen.len() != entries.iter().flatten().count() {
        return Err(format!("{family} storage and active registry disagree"));
    }
    Ok(())
}

/// Resolve a trigger's canonical HouseType owner to the first registered House.
///
/// gamemd-derived: `TriggerTypeClass::Read` canonicalizes the owner through
/// `HouseTypeClass__FindIndexOfName @ 0x005117D0` (alias before ID in source
/// order; `<random>` returns -2). Before that lookup, ReadINI727292..7272AA
/// handles its literal `<none>` by selecting Country zero. Scenario475540
/// does not have this TriggerType caller rule.
/// Only registered Country results reach this owner. `TriggerClass::Spring @
/// 0x007265C0` passes that type index to `HouseClass__Find_By_Country_Index @
/// 0x00502D30`, whose global House-array scan returns the first matching
/// registration.
fn resolve_trigger_house(
    interner: &StringInterner,
    houses: &Houses,
    trigger_owner: Option<&str>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<crate::sim::intern::InternedId> {
    let trigger_house_type = rules.trigger_house_type_index(trigger_owner?)?;
    house_by_country_index(interner, houses, trigger_house_type, rules)
}

fn parse_visible_map_area(fields: &[String]) -> Option<[i32; 4]> {
    let atoi = |index: usize| {
        fields
            .get(index)
            .map(|field| crate::rules::ini_value::crt_atoi(field))
    };
    Some([atoi(2)?, atoi(3)?, atoi(4)?, atoi(5)?])
}

fn count_techtype(
    entities: &EntityStore,
    interner: &StringInterner,
    object: &crate::rules::object_type::ObjectType,
) -> usize {
    // HasOccurred71EA03/71EAC0 walks all stored Technos, including Limbo
    // and Health0, comparing virtual84's concrete type pointer. Category
    // plus interned ID preserves that identity for representable types.
    let Some(type_id) = interner.get(&object.id) else {
        return 0;
    };
    let category = crate::map::entities::EntityCategory::from(object.category);
    entities
        .values()
        .filter(|e| e.category() == category && e.type_ref() == type_id)
        .count()
}

// Observer read surface over the definitions and live instances above. The
// views are read-only: every mutation keeps its existing owner, and no view
// reconstructs a reference from a raw authored token — resolved identities
// come straight from this runtime's own definition registries.

/// One trigger event's observer view: the condition kind and its
/// materialized value. The predicate's typed name/team fields stay with the
/// evaluation owner; a wave-timing observer needs kind and value only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerEventView {
    pub kind: i32,
    pub value: i32,
}

/// One trigger action's observer view. `team_type` is the TeamType id the
/// action's definition reference resolved to (the reinforcement and
/// create-team actions 4/7/80/107 carry one); `waypoint` is the action's
/// materialized `TAction+44` destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerActionView {
    pub kind: i32,
    pub team_type: Option<String>,
    pub value: Option<i32>,
    pub waypoint: Option<u32>,
    /// The trigger an action 53 (enable trigger) names, when the loaded
    /// entry resolved one — the indirect outcome hop a defense persona's
    /// protected-target walk follows (a solo defense map's statue carries
    /// destroyed -> enable the trigger whose action announces the loss).
    pub enable_trigger: Option<String>,
}

/// One trigger's definition chain: the head trigger's events and actions,
/// followed by every linked trigger's, walked exactly like the definition
/// getters (`TagType6E61F0` -> `TriggerType7271E0`, the `has_event`/
/// `has_action` link traversal) with a cycle guard.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TriggerDefinitionView {
    pub events: Vec<TriggerEventView>,
    pub actions: Vec<TriggerActionView>,
}

/// One armed (registered, live) trigger instance's observer view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmedTriggerView {
    /// The chain head's TriggerType id (exact case).
    pub trigger_id: String,
    pub enabled: bool,
    /// The per-event completion bits the poll consumes.
    pub completed_event_bits: u32,
    /// The live timer's remaining frames when the chain head's own events
    /// carry an elapsed-time event (13/51): the timer owner starts it at the
    /// instance's construction (event 13: `value * 15` logic frames; 51:
    /// `(value / 2 + RandomRanged(0, value)) * 15`) and re-arms it on every
    /// repeat fire. `None` when the head carries none — the read
    /// never invents a deadline. Event 47 (elapsed scenario time) has no
    /// timer; an observer computes its deadline from the event view's value.
    pub timer_remaining_frames: Option<i32>,
    /// The head chain's events and actions.
    pub definition: TriggerDefinitionView,
}

impl TriggerRuntime {
    /// Walk `head`'s definition chain (linked triggers included) into an
    /// observer view.
    fn definition_view(&self, head: Option<usize>) -> TriggerDefinitionView {
        let mut view = TriggerDefinitionView::default();
        let mut next = head;
        let mut visited = BTreeSet::new();
        while let Some(index) = next {
            if !visited.insert(index) {
                break;
            }
            let typ = &self.tables().trigger_types[index];
            view.events
                .extend(typ.events.iter().map(|event| TriggerEventView {
                    kind: event.condition.kind,
                    value: event.condition.value,
                }));
            view.actions
                .extend(typ.actions.iter().map(|action| TriggerActionView {
                    kind: action.entry.kind,
                    team_type: match action.reference {
                        Some(DefinitionReference::Team(team)) => {
                            Some(self.tables().team_types[team].clone())
                        }
                        _ => None,
                    },
                    value: action.value,
                    waypoint: action.entry.waypoint_index,
                    enable_trigger: match action.reference {
                        Some(DefinitionReference::Trigger(trigger)) => {
                            Some(self.tables().trigger_types[trigger].id.clone())
                        }
                        _ => None,
                    },
                }));
            next = typ.linked;
        }
        view
    }

    /// Every registered live trigger instance, in registry order, read at
    /// `current_frame`.
    pub fn armed_trigger_views(&self, current_frame: i32) -> Vec<ArmedTriggerView> {
        self.check_attached();
        self.trigger_order
            .iter()
            .filter_map(|&index| {
                let live = self.trigger(index)?;
                let typ = &self.tables().trigger_types[live.type_index];
                let has_timer_event = typ
                    .events
                    .iter()
                    .any(|event| matches!(event.condition.kind, 13 | 51));
                Some(ArmedTriggerView {
                    trigger_id: typ.id.clone(),
                    enabled: live.enabled,
                    completed_event_bits: live.completed,
                    timer_remaining_frames: has_timer_event
                        .then(|| live.timer.remaining(current_frame)),
                    definition: self.definition_view(Some(live.type_index)),
                })
            })
            .collect()
    }

    /// One trigger definition's observer view, found by its authored id —
    /// registered or not: a lose trigger may carry no tag anywhere, so no
    /// live instance ever exists for it, while an enable-trigger hop (the
    /// defense persona's protected-target walk) still reads its outcome.
    pub fn trigger_definition_view(&self, trigger_id: &str) -> Option<TriggerDefinitionView> {
        self.check_attached();
        let index = self
            .tables()
            .trigger_types
            .iter()
            .position(|typ| typ.id == trigger_id)?;
        Some(self.definition_view(Some(index)))
    }

    /// The definition chains attached to `object` (the retained Object
    /// attachment funnel's registrations), each walked through its linked
    /// triggers. An object with no attached Tag yields an empty vec.
    pub fn object_tag_definition_views(&self, object: u64) -> Vec<TriggerDefinitionView> {
        self.check_attached();
        match self.object_tag(object) {
            Some(tag) => self
                .tag(tag)
                .map(|live| {
                    vec![self.definition_view(self.tables().tag_types[live.type_index].trigger)]
                })
                .unwrap_or_default(),
            None => Vec::new(),
        }
    }

    /// The tag attached to a cell, as its tag-storage index.
    pub fn cell_tag(&self, cell: NativeCellIdentity) -> Option<usize> {
        self.cell_tags.get(&cell).copied()
    }

    /// A global trigger variable's current value. Out-of-range indices read
    /// clear, never panic.
    pub fn global_variable_is_set(&self, index: u32) -> bool {
        self.check_attached();
        self.globals_set.contains(&index)
    }

    /// A local trigger variable's current value. Out-of-range indices read
    /// clear, never panic.
    pub fn local_variable_is_set(&self, index: u32) -> bool {
        self.check_attached();
        self.locals_set.contains(&index)
    }
}

#[path = "trigger_runtime_ares.rs"]
mod ares;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_ares_tests.rs"]
mod ares_tests;

#[cfg(any(test, feature = "test-support"))] // shared with the crates above
pub mod ingress_fixture;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_factory_owner_tests.rs"]
mod factory_owner_tests;

// Vanilla duplicate keys: Ares's `INIClass_Parse_Override` (`0x5260D9`) keeps
// only the later one (rules::ini_parser::ares_syntax).
#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_duplicate_ini_tests.rs"]
mod duplicate_ini_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_zone_entry_tests.rs"]
mod zone_entry_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_native_tests.rs"]
mod native_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_superweapon_state_tests.rs"]
mod superweapon_state_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_superweapon_grant_tests.rs"]
mod superweapon_grant_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_defense_target_tests.rs"]
mod defense_target_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_type_tech_level_tests.rs"]
mod type_tech_level_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_no_factories_tests.rs"]
mod no_factories_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_damage_event_tests.rs"]
mod damage_event_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_reveal_zone_tests.rs"]
mod reveal_zone_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_ai_activation_tests.rs"]
mod ai_activation_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_crate_tests.rs"]
mod crate_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_build_type_tests.rs"]
mod build_type_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_house_notification_tests.rs"]
mod house_notification_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_house_attacked_tests.rs"]
mod house_attacked_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_group_wakeup_tests.rs"]
mod group_wakeup_tests;
#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_wakeup_tests.rs"]
mod wakeup_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_lightning_tests.rs"]
mod lightning_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_building_power_tests.rs"]
mod building_power_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_house_directive_tests.rs"]
mod house_directive_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_home_camera_tests.rs"]
mod home_camera_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_explosion_tests.rs"]
mod explosion_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_movement_event_tests.rs"]
mod movement_event_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_shroud_spy_tests.rs"]
mod shroud_spy_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_periodic_cell_tests.rs"]
mod periodic_cell_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_infantry_psycho_tests.rs"]
mod infantry_psycho_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_ore_tests.rs"]
mod ore_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_particle_tests.rs"]
mod particle_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_map_lighting_tests.rs"]
mod map_lighting_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_tint_tests.rs"]
mod tint_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_ambient_event_tests.rs"]
mod ambient_event_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_nuke_tests.rs"]
mod nuke_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_direct_strike_tests.rs"]
mod direct_strike_tests;

#[cfg(all(test, tests_sim_trigger))]
mod meteor_action_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_talk_tests.rs"]
mod talk_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_cargo_tests.rs"]
mod cargo_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_restore_tests.rs"]
mod restore_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_scenario_pause_tests.rs"]
mod scenario_pause_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_outcome_tests.rs"]
mod outcome_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_digest_ini_tests.rs"]
mod digest_ini_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_building_sale_tests.rs"]
mod building_sale_native_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_drop_crate_tests.rs"]
mod drop_crate_tests;
