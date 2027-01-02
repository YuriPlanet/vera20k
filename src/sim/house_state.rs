//! Per-player game state — identity + economy.
//!
//! Split from the monolithic HouseClass into purpose-specific systems. This module
//! holds the lightweight core: identity, economy scalars, and defeat/victory flags.
//!
//! Each House's state lives in the House array, [`crate::sim::houses::Houses`].

use std::collections::{BTreeMap, BTreeSet};

use crate::map::playfield::local_to_packed_cell;
use crate::rules::object_type::ObjectCategory;
use crate::rules::rule_policy::RulePolicy;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::economy::Economy;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use vera20k_sim_world::sim::snapshot::retired_driver::{Discarded, SavedDriverPolicy};

/// Native per-house AI difficulty index stored by `HouseClass`.
///
/// The discriminants are part of the gameplay contract: stock
/// `AIVirtualPurifiers=4,2,0` is indexed directly in Hard/Normal/Easy order.
#[repr(i32)]
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    Default,
)]
pub enum HouseDifficulty {
    Hard = 0,
    #[default]
    Normal = 1,
    Easy = 2,
}

impl HouseDifficulty {
    /// Convert a native HouseClass difficulty value without accepting drifted
    /// or out-of-range values.
    pub const fn from_native(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Hard),
            1 => Some(Self::Normal),
            2 => Some(Self::Easy),
            _ => None,
        }
    }

    /// Exact index into native hardest-first difficulty-control tables.
    pub const fn table_index(self) -> usize {
        self as usize
    }
}

/// House4F54A0's seven scalar doubles (+188..+1B8) and two delays
/// (+1C0/+1C8). SetDifficulty4F6EC0 is their one subsequent writer.
/// Only Firepower, ROF and RepairDelay have reached live scalar readers;
/// category speed/armor/cost/build-time getters read independent country data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HouseDifficultyBiases {
    firepower: NativeF64Bits,
    ground_speed: NativeF64Bits,
    air_speed: NativeF64Bits,
    armor: NativeF64Bits,
    rof: NativeF64Bits,
    cost: NativeF64Bits,
    build_time: NativeF64Bits,
    repair_delay: NativeF64Bits,
    build_delay: NativeF64Bits,
}

impl Default for HouseDifficultyBiases {
    fn default() -> Self {
        Self {
            firepower: NativeF64Bits::ONE,
            ground_speed: NativeF64Bits::ONE,
            air_speed: NativeF64Bits::ONE,
            armor: NativeF64Bits::ONE,
            rof: NativeF64Bits::ONE,
            cost: NativeF64Bits::ONE,
            build_time: NativeF64Bits::ONE,
            repair_delay: NativeF64Bits::from_bits(0),
            build_delay: NativeF64Bits::from_bits(0),
        }
    }
}

/// Constructor-only state from House4F54A0/4F634F. The ranged draw is owned
/// by Scenario; this House retains its scaled timer and AbstractClass+10.
/// Save504080/Load503040 preserve these fields in the raw House block.
/// Executed initialization: tools/input_oracle/campaign_start.py --houses
/// and campaign_start_houses.json (+meta). The current literal/nearby-LEA
/// census and full House Update4F8440 inspection establish no live reader
/// of+55F0/+55F8/+55FC. Retain the draw/state without inventing an attack
/// cadence. The live team timer+5798/+57A0 belongs to HouseTeamCreation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct NativeHouseConstruction {
    unique_id: i32,
    attack_timer: CdTimer,
    initial_attack_delay: i32,
}

/// House ReadScenarioINI500B40's independent Edge and three team ratios.
/// They do not replace the waypoint-derived edge (+577C) or AI-trigger ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct HouseScenarioParameters {
    edge: i32,
    ratio_team_aircraft: i32,
    ratio_team_infantry: i32,
    ratio_team_units: i32,
}

impl Default for HouseScenarioParameters {
    fn default() -> Self {
        Self {
            edge: -1,
            ratio_team_aircraft: 75,
            ratio_team_infantry: 75,
            ratio_team_units: 75,
        }
    }
}

/// The `Cost*Mult=` floats of the House's type (`HouseTypeClass+0x114..+0x124`,
/// in [`crate::rules::object_type::ObjectType::factor_slot`] order), which
/// `Cost_Of` multiplies in (`0x0050BDF0`). The type never changes, so the
/// House keeps the rules' values from its creation
/// ([`HouseState::project_country_mults`]) and prices objects without a
/// rules lookup, as the lifecycle's value totals must (`house_tracking`).
/// `Simulation::cost_of` checks the copy against the rules in debug builds.
/// The HouseType constructor stores 1.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CountryCostMults(pub [NativeF32Bits; 5]);

/// The `Speed*Mult=` floats of the House's type (Infantry, Units, Aircraft at
/// `HouseTypeClass+0x128/+0x12C/+0x130`). The HouseType constructor stores 1.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CountrySpeedMults([NativeF32Bits; 3]);

impl Default for CountrySpeedMults {
    fn default() -> Self {
        Self([NativeF32Bits::ONE; 3])
    }
}

impl Default for CountryCostMults {
    fn default() -> Self {
        Self([NativeF32Bits::ONE; 5])
    }
}

/// Accepted native HouseClass match result whose SavourDelay still owns the
/// scenario's deterministic frame lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum HouseOutcomeKind {
    Victory,
    Defeat,
}

/// Read-only result projection. House flags describe a pending result;
/// ScenarioSession owns the independent request after House's Vox wait.
/// The countdown remains the sole private House+298 CdTimer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct HouseOutcomeState {
    pub kind: HouseOutcomeKind,
}

/// Persistent HouseClass strategy-emergency state.
///
/// Native provenance:
/// - `House+0x250`: signed emergency mode, constructor zero;
/// - `House+0x249`: persistent All-To-Hunt candidate-bias latch;
/// - `House+0x54D8`: signed frame of the last Building damage admission.
///
/// The emergency block of `HouseClass::AI_Building_Strategy @ 0x004FD7A0`
/// (`sim::house_strategy`) steps the mode; All_To_Hunt sets the latch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HouseStrategyEmergencyState {
    mode: i32,
    all_to_hunt_bias: bool,
    last_building_attack_frame: i32,
    #[serde(default = "last_attacker_house_index_default")]
    last_attacker_house_index: i32,
    /// Phobos HouseExt `AIFireSaleDelayTimer` (persisted): None until the
    /// first last-legs tick with a positive `[General] AIFireSaleDelay=`.
    #[serde(default)]
    ai_fire_sale_delay_timer: Option<CdTimer>,
}

impl std::hash::Hash for HouseStrategyEmergencyState {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.mode.hash(hasher);
        self.all_to_hunt_bias.hash(hasher);
        self.last_building_attack_frame.hash(hasher);
        self.last_attacker_house_index.hash(hasher);
        // Phobos extension state; keep the native-only hash while unset.
        if let Some(timer) = self.ai_fire_sale_delay_timer {
            b"phobos-ai-fire-sale-delay-v1".hash(hasher);
            timer.hash(hasher);
        }
    }
}

const fn last_attacker_house_index_default() -> i32 {
    -1
}

/// Ares HouseExt constructor's SWLastIndex.
fn no_super_index() -> i32 {
    -1
}

/// [`HouseState::strategy_timer`]'s constructor value: started at frame 0
/// with no delay, so expired.
pub(crate) const fn strategy_timer_at_construction() -> CdTimer {
    CdTimer::started(0, 0)
}

/// HouseClass::Constructor004F5BAE..004F5BBA starts the enemy-search
/// countdown at the construction frame,0, with no delay.
pub(crate) const fn enemy_search_timer_at_construction() -> CdTimer {
    CdTimer::started(0, 0)
}

/// [`HouseState::eva_funds_timer`]'s constructor value
/// (`HouseClass::Constructor 0x004F5D2F`, the duration from `0x004F5CD0 MOV
/// EAX,1`): started at the construction frame, 0, for one frame.
pub(crate) const fn eva_funds_timer_at_construction() -> CdTimer {
    CdTimer::started(0, 1)
}

impl Default for HouseStrategyEmergencyState {
    fn default() -> Self {
        Self {
            mode: 0,
            all_to_hunt_bias: false,
            last_building_attack_frame: 0,
            last_attacker_house_index: last_attacker_house_index_default(),
            ai_fire_sale_delay_timer: None,
        }
    }
}

impl HouseStrategyEmergencyState {
    pub const fn mode(&self) -> i32 {
        self.mode
    }

    pub const fn all_to_hunt_bias(&self) -> bool {
        self.all_to_hunt_bias
    }

    pub const fn last_building_attack_frame(&self) -> i32 {
        self.last_building_attack_frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn last_attacker_house_index_for_test(&self) -> i32 {
        self.last_attacker_house_index
    }

    /// Strategy's emergency block (`0x004FD7A0..0x004FD848`) on `House+0x250`:
    /// state four only asks for Fire_Sale and All_To_Hunt (true). Otherwise
    /// zero becomes one below 25 credits and one becomes zero at 25 or more
    /// (a zero that just became one asks again); then three ends once the
    /// last building attack (`+0x54D8`) is more than 900 frames ago, and any
    /// other state becomes three within those 900 frames.
    pub(crate) fn advance(
        &mut self,
        current_frame: i32,
        mut available_wallet: impl FnMut() -> i32,
    ) -> bool {
        const LOW_WALLET_THRESHOLD: i32 = 25;
        const ATTACK_SUPPRESSION_FRAMES: i32 = 900;
        if self.mode == 4 {
            return true;
        }

        if self.mode == 0 && available_wallet() < LOW_WALLET_THRESHOLD {
            self.mode = 1;
        }
        if self.mode == 1 && available_wallet() >= LOW_WALLET_THRESHOLD {
            self.mode = 0;
        }

        let deadline = self
            .last_building_attack_frame
            .wrapping_add(ATTACK_SUPPRESSION_FRAMES);
        if self.mode == 3 {
            if deadline < current_frame {
                self.mode = 0;
            }
        } else if current_frame < deadline {
            self.mode = 3;
        }

        false
    }

    /// VERA: no emergency, hunt or delayed sale any more. What attacked the
    /// base last stays known ([`HouseState::seat_stand_in`]).
    const fn stand_down(&mut self) {
        self.mode = 0;
        self.all_to_hunt_bias = false;
        self.ai_fire_sale_delay_timer = None;
    }

    /// Phobos HouseExt `AIFireSaleDelayTimer`, None until first armed.
    pub(crate) const fn ai_fire_sale_delay_timer(&self) -> Option<CdTimer> {
        self.ai_fire_sale_delay_timer
    }

    pub(crate) fn start_ai_fire_sale_delay(&mut self, frame: i32, delay: i32) {
        self.ai_fire_sale_delay_timer = Some(CdTimer::started(frame, delay));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_mode_for_test(&mut self, mode: i32) {
        self.mode = mode;
    }

    /// Trigger action9 (6DEAFF) and Team script30 (6E99E5) write only
    /// House+250=4; the existing strategy timer and eventual FireSale/Hunt
    /// remain untouched.
    pub fn set_state_four(&mut self) {
        self.mode = 4;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_all_to_hunt_bias_for_test(&mut self) {
        self.set_all_to_hunt_bias()
    }

    /// Called only after the exact All-To-Hunt reverse scan completes.
    pub(crate) fn set_all_to_hunt_bias(&mut self) {
        self.all_to_hunt_bias = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn note_building_attack_for_test(&mut self, current_frame: i32) {
        self.note_building_attack(current_frame)
    }

    /// Native Building damage admission writes the current signed frame.
    pub(crate) fn note_building_attack(&mut self, current_frame: i32) {
        self.last_building_attack_frame = current_frame;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn note_building_attacker_for_test(&mut self, attacker_house_index: i32) {
        self.note_building_attacker(attacker_house_index)
    }

    /// Native Building damage admission stores the attacker's raw House-array
    /// index alongside the current attack frame before shared Techno damage.
    pub(crate) fn note_building_attacker(&mut self, attacker_house_index: i32) {
        self.last_attacker_house_index = attacker_house_index;
    }
}

/// Writer-owned `BaseClass` state embedded in native `HouseClass`.
///
/// `BuildingClass::MarkBaseReservation @ 0x00455F10` updates the four bounds on
/// every normal and repair-only writer call. Normal writers and
/// `BuildingClass::ClearBaseReservationAndRepairNeighbors @ 0x004561F0` also
/// maintain the ordered packed-cell perimeter vector.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BaseReservationState {
    min_x: i32,
    min_y: i32,
    width: i32,
    height: i32,
    /// Primary vector House+5720 (items5724, count5730), maintained by
    /// Mark455F10/Clear4561F0 and consumed by FindBaseBuildingSite5060B0.
    /// The separate defense-candidate vector+5738 is not this authority.
    perimeter_cells: Vec<u32>,
}

impl BaseReservationState {
    fn update_axis(minimum: &mut i32, span: &mut i32, incoming_start: i32, incoming_span: i32) {
        // Literal native order. A legitimate zero minimum is treated as
        // uninitialized again, and the prior span is deliberately retained.
        if *minimum == 0 {
            *minimum = incoming_start;
        }
        if incoming_start < *minimum {
            *span = span.wrapping_add(minimum.wrapping_sub(incoming_start));
            *minimum = incoming_start;
        }
        if incoming_start.wrapping_add(incoming_span) > minimum.wrapping_add(*span) {
            *span = incoming_start
                .wrapping_sub(*minimum)
                .wrapping_add(incoming_span);
        }
    }

    pub(crate) fn update_bounds(&mut self, start_x: i32, start_y: i32, width: i32, height: i32) {
        Self::update_axis(&mut self.min_x, &mut self.width, start_x, width);
        Self::update_axis(&mut self.min_y, &mut self.height, start_y, height);
    }

    /// Original HouseClass::AI_ScanBasePerimeter508BA2..508BCC replaces
    /// the four committed bounds after appending all generated plan nodes.
    pub(crate) fn commit_perimeter_expansion(&mut self, bounds: (i32, i32, i32, i32)) {
        (self.min_x, self.min_y, self.width, self.height) = bounds;
    }

    pub(crate) fn append_perimeter_cell_if_absent(&mut self, packed_cell: u32) {
        if !self.perimeter_cells.contains(&packed_cell) {
            self.perimeter_cells.push(packed_cell);
        }
    }

    pub(crate) fn remove_perimeter_cell(&mut self, packed_cell: u32) {
        if let Some(index) = self
            .perimeter_cells
            .iter()
            .position(|candidate| *candidate == packed_cell)
        {
            // Vec::remove performs the native stable shift-left removal.
            self.perimeter_cells.remove(index);
        }
    }

    /// `HouseClass+0x5754..+0x5760`: the left, top, width and height of the
    /// reserved cells.
    pub(crate) fn bounds(&self) -> (i32, i32, i32, i32) {
        (self.min_x, self.min_y, self.width, self.height)
    }

    pub(crate) fn perimeter_cells(&self) -> &[u32] {
        &self.perimeter_cells
    }
}

/// Independent persistent House AI-activation latches. Successful AI base-unit
/// deployment co-enables three of them; House update owns the separate
/// AutocreateAllowed writer and its three-store activation transaction.
///
/// gamemd-derived: `HouseClass__Constructor` clears the corresponding bytes at
/// `0x004F56F1`, `0x004F56F7`, `0x004F570A`, and `0x004F5710`;
/// `HouseClass__Save @ 0x00504080` and `HouseClass__Load @ 0x00503040`
/// persist the raw House block.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HouseAiActivationLatches {
    pub production: bool,
    pub autocreate_allowed: bool,
    pub ai_triggers_active: bool,
    pub auto_base_building: bool,
}

/// House bytes `+0x2BC..+0x2C0`. The constructor clears all five
/// (`0x004F5855..0x004F586D`); `BuildingClass::Infiltrate @ 0x004571E0` is
/// their only writer (operand census of each offset, 2026-10-12) and never
/// clears one.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct SpyGains {
    /// `+0x2BC`: the third side's technology, read by CanBuild for
    /// `RequiresStolenThirdTech=` (`0x004F79DA`).
    third_tech: bool,
    /// `+0x2BD`: the Soviets' technology (`RequiresStolenSovietTech=`,
    /// `0x004F79C6`).
    soviet_tech: bool,
    /// `+0x2BE`: the Allies' technology (`RequiresStolenAlliedTech=`,
    /// `0x004F798A`).
    allied_tech: bool,
    /// `+0x2BF`: veteran infantry.
    veteran_infantry: bool,
    /// `+0x2C0`: veteran units.
    veteran_units: bool,
    /// Ares HouseExt `+0x48`: veteran `Naval=` units, from
    /// `SpyEffect.NavalVeterancy` (`BuildingExt::ExtData::InfiltratedBy @
    /// 10012000`), never cleared.
    #[serde(default)]
    naval_veterancy: bool,
    /// Ares HouseExt `+0x49`: veteran aircraft (`SpyEffect.AircraftVeterancy`).
    #[serde(default)]
    aircraft_veterancy: bool,
    /// Ares HouseExt `+0x4A`: veteran buildings (`SpyEffect.BuildingVeterancy`).
    #[serde(default)]
    building_veterancy: bool,
}

impl SpyGains {
    fn gain_lab(&mut self, planning_side: i32) {
        match planning_side {
            0 => self.allied_tech = true,
            1 => self.soviet_tech = true,
            _ => self.third_tech = true,
        }
    }

    fn meets(self, obj: &crate::rules::object_type::ObjectType) -> bool {
        (!obj.requires_stolen_allied_tech || self.allied_tech)
            && (!obj.requires_stolen_soviet_tech || self.soviet_tech)
            && (!obj.requires_stolen_third_tech || self.third_tech)
    }
}

// The five native bytes fold as a derive would; the Ares bytes only once
// one is set, so a house in a game without Ares folds what it always did.
impl std::hash::Hash for SpyGains {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.third_tech.hash(state);
        self.soviet_tech.hash(state);
        self.allied_tech.hash(state);
        self.veteran_infantry.hash(state);
        self.veteran_units.hash(state);
        if self.naval_veterancy || self.aircraft_veterancy || self.building_veterancy {
            b"ares-spy-veterancy-v1".hash(state);
            self.naval_veterancy.hash(state);
            self.aircraft_veterancy.hash(state);
            self.building_veterancy.hash(state);
        }
    }
}

/// The veterancy one Ares infiltration gives its house
/// (`BuildingExt::ExtData::InfiltratedBy @ 10012000`): the House bytes
/// `+0x2BF`/`+0x2C0` and the HouseExt bytes `+0x48..+0x4A`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AresSpyVeterancy {
    pub(crate) infantry: bool,
    pub(crate) units: bool,
    pub(crate) naval: bool,
    pub(crate) aircraft: bool,
    pub(crate) buildings: bool,
}

/// The four class-local indices use ObjectCategory's registry order. Keeping
/// their constructor value here also gives HouseState::default() native -1s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct LastBuiltTypes([i32; 4]);

impl Default for LastBuiltTypes {
    fn default() -> Self {
        Self([-1; 4])
    }
}

/// What House+0x1602A holds. Localized text stays app-side, so the House
/// keeps where its name comes from rather than the resolved string.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HouseUiName {
    /// The constructor's copy of its HouseType's UIName text (`0x004F62FF`),
    /// also Read_Scenario_INI's fallback for an empty `UIName=`
    /// (`0x00500CF7..0x00500D05`).
    #[default]
    TypeName,
    /// `TXT_COMPUTER`: CreateHouses' computer Houses
    /// (`0x00688252..0x00688270`).
    Computer,
    /// A human node's handle (`0x00688092..0x006880A4`).
    Handle(String),
    /// Read_Scenario_INI's `UIName=` CSF key (`0x00500C5D..0x00500CF5`).
    Csf(String),
}

impl HouseUiName {
    /// The field holds at most 20 wide characters: CreateHouses copies
    /// `wcsncpy(.., 0x15)` and terminates +0x16052; Read_Scenario_INI
    /// terminates `aUIName[0x14]`.
    pub const CAPACITY_UTF16: usize = 20;

    pub fn handle(name: &str) -> Self {
        Self::Handle(Self::bounded(name))
    }

    /// `text` cut to the field's 20 UTF-16 units, never splitting a pair.
    pub fn bounded(text: &str) -> String {
        let mut units = 0;
        text.chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= Self::CAPACITY_UTF16
            })
            .collect()
    }
}

/// A Phobos `LimboDelivery` building: a type counted as owned and tracked in
/// limbo without a map object. `limbo_id` is the `LimboKill.IDs` value
/// assigned at creation (Phobos `BuildingExt::LimboID`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosLimboBuilding {
    pub type_id: InternedId,
    pub limbo_id: i32,
}

/// Phobos `HouseExt::SuspendedEMPulseSWs` entry: `suspender` is the firing
/// `[SuperWeaponTypes]` index and `suspended` the superweapon indices it
/// holds until its EMP cannon selects a weapon.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PhobosSuspendedEmpulse {
    pub suspender: i32,
    pub suspended: Vec<i32>,
}

/// Per-player game state.
///
/// Created once per player at game start, lives for the duration of the match.
/// Heavy subsystems (power, fog, production queues, AI) remain in their own
/// containers — HouseState holds the lightweight scalars.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct HouseState {
    /// Owner name as interned ID (resolve via interner for display).
    name: InternedId,
    /// House+15FF4's bounded narrow name, independent of its owner key and
    /// participant display handle. Fresh scenario initialization installs it
    /// before map objects; None marks partial diagnostic Houses that have not
    /// run that admission. Save504080/Load503040 retain the native name.
    #[serde(default)]
    native_scenario_name: Option<String>,
    /// House+0x1602A, the player-facing name every message, score and
    /// Diplomacy row reads.
    #[serde(default)]
    ui_name: HouseUiName,
    /// House+0x248: the player sent EXIT (`Execute_DoList 0x0064C7E7`).
    /// Diplomacy hides its chat box (`0x00658525`); nothing else in live
    /// play reads it.
    #[serde(default)]
    left_game: bool,
    #[serde(default)]
    native_construction: Option<NativeHouseConstruction>,
    #[serde(default)]
    scenario_parameters: HouseScenarioParameters,
    /// House+16C's retained initial Techno records. ReadScenario684C1B calls
    /// 50D610 after fresh population; 50D320 later replays them in reverse.
    /// They retain type identity and signed map-cell words, not live objects
    /// or BaseClass nodes. Save5045E1/Load503D08 preserve order and duplicates.
    #[serde(default)]
    initial_techno_records: Vec<(InternedId, (i16, i16))>,
    /// Native House+27C count of TagTypes carrying AllowWin(action15).
    /// Constructor4F57F6 writes zero; Fill684EC3 counts definition families,
    /// and active Tag destructor6E509B decrements a nonzero count.
    #[serde(default)]
    allow_win_tags: i32,
    /// The sole House+298 result timer. Constructor4F5825/4F582B writes
    /// (-1,0); AllowWin-tag destruction starts60 at6E50B1, Flag_To_Die
    /// starts0 at4FC9B6, and FlagWin/Lose normally replaces it with SavourDelay. Actions67/68 preserve it;
    /// 69 resumes the same paused timer. Native replay controls:
    /// tools/spatial_oracle/tag_lifecycle (active_cleanup histories).
    #[serde(default)]
    allow_win_timer: CdTimer,
    /// Native signed Country+BC identity (ctor511416=-1), retained by the House.
    /// House+1E8 selects only0/1/2; its branch consumers treat all others alike.
    /// Stock YR uses 0=Allied, 1=Soviet,
    /// 2=Yuri, 3=Civilian, and 4=Mutant.
    side_index: i32,
    /// Country interned ID from map INI `Country=` key (e.g., "Americans", "Russians").
    country: Option<InternedId>,
    /// Ares3.0 HouseExt+4C: ordered permanent Country plans. Constructor
    ///10021072 leaves it empty; live factory ownership is a separate source.
    #[serde(default)]
    permanent_factory_plans: Vec<crate::rules::ruleset::CountryIdx>,
    /// Native HouseClass `IsHuman` byte.
    is_human: bool,
    /// Native HouseClass `PlayerControl` byte. It differs from `IsHuman` in
    /// scenario modes and participates independently in EventClass admission.
    #[serde(default)]
    player_control: bool,
    /// Per-house native difficulty. Human houses retain Normal unless a map or
    /// game-mode initializer explicitly assigns another native value.
    #[serde(default)]
    difficulty: HouseDifficulty,
    /// Registration index into `Rules.personalities`, assigned once when a
    /// skirmish computer house is created.
    ///
    /// Product extension (no native counterpart). Persisted because it decides
    /// which AI triggers this house suppresses or reweights, so a save that
    /// dropped it would reload as a different opponent. `None` — every human
    /// house, every campaign house, and every rules set without
    /// `[AIPersonalities]` — leaves the trigger table exactly as retail has it.
    #[serde(default)]
    personality: Option<u16>,
    /// VERA improvement: the AI this house plays (`AiProfile`,
    /// docs/en/vera-ai.md). The skirmish launch sets it once for a computer
    /// slot; every other house keeps Original AI. Persisted, so a save
    /// reloads the same opponent.
    #[serde(default)]
    ai_profile: crate::rules::vera_ai::AiProfile,
    /// VERA improvement: VERA AI's commander, for a house it plays
    /// (`Brain=`, docs/en/vera-ai.md); default for every other house.
    /// An older save has no commander and continues with its original teams.
    #[serde(default)]
    vera_commander: Option<Box<crate::sim::commander_state::CommanderState>>,
    // In action playback retain the controller's seat rules and its public
    // last-stand order, with no private model, strategy or route history.
    #[serde(skip)]
    recorded_commander: Option<bool>,
    // Replay counterpart of the live commander's public vehicle orders.
    #[serde(skip)]
    recorded_holds: Vec<u64>,
    // Action recordings predate player-style crate entry for VERA infantry.
    // Derived from the recording on both startup and checkpoint restore.
    #[serde(skip)]
    legacy_crate_entry: bool,
    /// VERA improvement, test only: what sim-bench takes from a computer
    /// house in VERA AI's head-to-head runs ([`BenchHandicap`]). Default,
    /// so it changes nothing, in every game a player starts.
    #[serde(default)]
    bench_handicap: BenchHandicap,
    /// VERA: a launch's bot seat (RFC 0001 6j) plays this house. Derived
    /// from the module claims, which own it (`HouseClaim::bot_seat`): the
    /// launch sets it from the seat, and every claim sync, a load's
    /// included, rewrites it ([`crate::sim::houses::Houses::mark_bot_seats`]).
    /// Not saved.
    #[serde(skip)]
    bot_seat: bool,
    /// Original House scalar difficulty fields. All seven biases begin at1.0
    /// and both delays at0.0; the shared SetDifficulty owner replaces them.
    #[serde(default)]
    difficulty_biases: HouseDifficultyBiases,
    /// `MultiplayPassive=` from this house's country/house-type rules.
    ///
    /// gamemd keeps this on the house type and reads it back out of the house
    /// during defeat evaluation: a passive house is never tested for defeat and
    /// never counted in the "everyone still alive is allied" game-over scan.
    /// Stock `Neutral` (Civilian) and `Special` (JP) both set it, and they exist
    /// in every skirmish, so without it the alive set can never shrink to one.
    ///
    /// Stamped once at house creation from the country's rules, and then read
    /// straight off the house, so the house rung never resolves the country
    /// itself. A house a fixture builds directly keeps `false`, the INI default
    /// for `MultiplayPassive=`.
    ///
    /// Persisted state, and versioned as such: it is an authoritative input to
    /// the win/loss outcome, so a save that dropped it would reload as an
    /// ordinary house and lose the match forever. It is nonetheless left out of
    /// the state hash and the retail multiplayer checksum, which fold the
    /// mutable `HouseClass` bytes — gamemd keeps this one on the house type.
    #[serde(default)]
    multiplay_passive: bool,
    // Keep the two historical wire fields for player saves. They occupy
    // no live house storage and always write the ordinary computer defaults.
    #[serde(default, rename = "command_driven")]
    retired_controller: Discarded<bool>,
    #[serde(default, rename = "driver_policy")]
    retired_policy: Discarded<SavedDriverPolicy>,
    /// The HouseType's `Cost*Mult=`, projected from the rules at creation.
    /// Like `multiplay_passive` it is the type's, so it is left out of the
    /// state hash.
    #[serde(default)]
    country_cost_mults: CountryCostMults,
    /// The HouseType's `Speed*Mult=`, projected with the cost factors and
    /// likewise left out of the state hash. Read through [`Self::speed_bonus`].
    #[serde(default)]
    country_speed_mults: CountrySpeedMults,
    /// Whether this player has been eliminated.
    is_defeated: bool,
    /// House+1F6, constructor4F5722=false. Flag_To_Die4FC980 arms
    /// the shared+298 timer; Update4F87F3 clears this before Blowup_All.
    #[serde(default)]
    to_die: bool,
    /// House+1F9: Constructor4F54A0 clears this at4F5734. Fly's
    /// PlayfieldLatch4CD510 sets it for each qualifying evacuated passenger's
    /// owner; TEvent::HasOccurred71E940 event18 reads it. Original gamemd.exe.
    #[serde(default)]
    civilians_evacuated: bool,
    /// Victory flag.
    has_won: bool,
    /// Defeat flag. Note: Flag_To_Lose clears HasWon first.
    has_lost: bool,
    /// HouseClass+0x241 map-clear byte folded by the retail multiplayer
    /// checksum. Distinct from the fog owner's+0x240 reveal guard, which
    /// TAction17 reads (6E0FE8) and gap re-admission clears independently.
    ///
    /// Defeat/reveal paths set this independently of the win/loss flags, and
    /// shroud restoration can clear it again.
    #[serde(default)]
    map_is_clear: bool,
    /// Aggregate active SpySat state for this house.
    ///
    /// This is the edge-trigger authority for whole-map reveal/restoration.
    /// Individual uplinks do not own the transition. The first marked,
    /// non-limbo, non-selling SpySat in house building order decides it:
    /// warp-out clears the latch; otherwise that provider sets it.
    #[serde(default)]
    spy_sat_active: bool,
    /// House+24B: Constructor4F57A7 arms the first local Update's full
    /// Map4ADCD0 sight pass. Update4F9353 clears it before the callback;
    /// Fill_In_Data's earlier mobile-only pass leaves it armed. Save/Load
    /// retains this byte with the House. Executed: house_initial_sight.
    #[serde(default)]
    initial_sight_refresh_pending: bool,
    /// The object counts the defeat gate reads (`house_tracking`), written by
    /// the lifecycle authority at construction, deletion, Limbo, Unlimbo and
    /// owner change.
    #[serde(default)]
    tracking: crate::sim::house_tracking::HouseTracking,
    /// House+1FC: retained tech-tree invalidation, initially set by
    /// HouseCtor4F5746. Building Limbo445D99, GrandOpening446A61,
    /// DiscoveredBy44D61A and ChangeOwner44936E/449379 set it again.
    /// The late House4F9265..4F9302 consumer clears it after the Factory
    /// sweep; cancellation is an event, never a synchronous refund here.
    #[serde(default)]
    tech_recheck: bool,
    /// The house's Wasm module `BuildTimeMultiplier` (RFC 0001 appendix
    /// 7.2), composed by the modifier owner (`sim::ext_modules::modifiers`),
    /// which rebuilds it after a load; raw `fixed` (Q16.16), `None` without
    /// a modifier.
    #[serde(skip)]
    module_build_time: Option<i64>,
    /// Tech Hospital self-heal capacity — `HouseClass+0x164`.
    ///
    /// `BuildingClass::OnConstructionComplete` adds the built type's
    /// `InfantryGainSelfHeal` here (`0x0044638E..0x00446398`), Limbo and
    /// ChangeOwner subtract it again. `TechnoClass::AI_Update`'s infantry pulse
    /// runs while it is above zero (`0x0050D9C0`) and heals
    /// `SelfHealInfantryAmount × this` (`0x0050D9E0`); `0x0070A534` reads the
    /// same predicate for the status pip. Stock source: `[CATHOSP]`.
    ///
    /// Private to this owner: every read is [`Self::self_heal_infantry`] and
    /// every write is [`Self::grant_self_heal`] / [`Self::revoke_self_heal`].
    #[serde(default)]
    self_heal_infantry: i32,
    /// Tech Machine Shop self-heal capacity — `HouseClass+0x168`. The unit
    /// counterpart of [`Self::self_heal_infantry`], fed by
    /// `UnitsGainSelfHeal` and read by `0x0050D9D0`/`0x0050D9F0`. Stock source:
    /// `[CAMACH]`. Private, as above.
    #[serde(default)]
    self_heal_units: i32,
    /// Historical House4FD150 primary base cell; updates at native building
    /// lifecycle boundaries rather than when a consumer requests a destination.
    /// The existing House base owner publishes this with its private radius;
    /// launch/deploy's explicit House50E000 writes retain that radius.
    base_center: Option<(u16, u16)>,
    #[serde(default)]
    base_projection: crate::sim::world::HouseBaseState,
    /// Alternate base-placement cell written by trigger actions 137/138.
    ///
    /// This is the packed-zero `HouseClass+0x5494` authority. It is distinct
    /// from the launch/primary `base_center` (`HouseClass+0x5490`) and defaults
    /// to the native invalid sentinel `(0, 0)`.
    #[serde(default)]
    alternate_base_center: (u16, u16),
    /// Stable IDs in native HouseClass's owned `[AI] BuildConst=` vector order
    /// (`RulesClass__ReadAI @ 0x00672AE0`, binding
    /// `0x00672B14..0x00672C01`). Successful Unlimbo/re-entry and capture
    /// append at the tail; Limbo and old-owner transfer stable-remove in place.
    #[serde(default)]
    build_const_order: Vec<u64>,
    /// Ordered native `BaseClass` plan authority. Scenario nodes are installed
    /// before map-object Unlimbo; later ordinary planning remains disconnected.
    #[serde(default)]
    base_plan: crate::sim::base_plan::BasePlanState,
    /// Packed-zero-default center owned by native `BaseClass` at
    /// `HouseClass+0x5750`. A successful non-controlled ConstructionYard
    /// deploy writes this after anchoring BasePlan node zero; it is distinct
    /// from the launch/primary `base_center` at `HouseClass+0x5490`.
    #[serde(default)]
    base_plan_center: (u16, u16),
    /// Native `HouseClass+0x5700` BaseClass reservation writer outputs.
    #[serde(default)]
    base_reservation: BaseReservationState,
    /// House TechLevel: launch options offline, or the campaign map reader with
    /// Scenario's retained mission counter as its default.
    tech_level: i32,
    /// Live HouseClass CurrentIQ (+0x24C), used by AI behavior thresholds.
    ///
    /// Named scenario houses read their own `IQ=`. Generated skirmish computer
    /// houses are stamped from `[IQ] MaxIQLevels`; generated human and special
    /// houses retain the native constructor value zero.
    current_iq: i32,
    /// HouseClass `+0x1D0`: the map section's `IQ=`, which only
    /// `HouseClass::Read_Scenario_INI` writes (`0x00500DBA`, with CurrentIQ).
    /// `ScenarioClass::Full_Init` reads the map's houses only in a campaign
    /// (`0x006877B9`), so every skirmish house keeps the constructor's zero
    /// (`0x004F56BD`). Its one gameplay reader is the computer's low-credit
    /// sale (`[IQ] SellBack`, `0x004507A4`); the House CRC does not fold it.
    #[serde(default)]
    authored_iq: i32,
    /// Native `AngerStruct` scores keyed by the other house's stable identity.
    ///
    /// gamemd stores an O(N^2) vector in global HouseClass creation order. The
    /// Rust House array already owns that exact order in
    /// `Houses::order`, so only touched scores live here; enemy selection
    /// still scans that order, never this map's key order.
    #[serde(default)]
    grudge_scores: BTreeMap<InternedId, i32>,
    /// HouseClass's ScoutStruct marks (+561C), consumed by Script_Scout6EE800.
    /// Constructor4F602A..4F6181 registers every peer with mark0; unmarked
    /// peers are implicit in Houses::order(), including later registrations.
    /// Save50422D..50427B retains the marks. Rust snapshots retain logical
    /// identities: native Load503641 only fixes up the final peer pointer,
    /// whose allocation-dependent stale-address effects are not reproduced.
    #[serde(default)]
    scouted_houses: BTreeSet<InternedId>,
    /// House selected by `HouseClass::UpdateAngerNodes`, or native `-1` as None.
    #[serde(default)]
    enemy_house: Option<InternedId>,
    /// House+0x577C, the map edge this house's aircraft come from and leave
    /// by. Encoding: 0=N, 1=E, 2=S, 3=W. The constructor writes North
    /// (`0x004F5C79`); only DetermineEdge
    /// ([`crate::sim::world::Simulation::determine_house_edge`]) changes it.
    waypoint_edge: u8,
    /// End-of-match score-screen statistics (Kills / Losses / Built columns).
    ///
    /// gamemd keeps the same three quantities on the house: per-house
    /// `UnitsKilled`/`BuildingsKilled` tables that the score screen sums, a
    /// `UnitsLost`/`BuildingsLost` pair, and four "quantity built" counters that
    /// its `Record_Last_Built` step increments once per finished factory item.
    /// The score reads totals; negative BuildLimit additionally reads the
    /// successful-production items retained by `produced_type_counts`.
    ///
    /// House Save504080/Load503040 preserve the native inline statistics and
    /// all four built Counters (naval_house_stats native execution). Keep the
    /// existing totals through loading: an active sinking hull has already
    /// booked its first loss and records another at terminal depth. These
    /// live values also feed TerminalScoreSnapshot's Scenario RNG bound and
    /// participate in the deterministic hash from schema227.
    stats: MatchStatistics,
    /// House+244: Engineer PerCell519F4F records that this House has had a
    /// building captured. Constructor4F577D clears it, and the original
    /// TEvent Evaluate71F0E1 reads it for event kind3 (tables71F328/71F350).
    /// There is no clearing writer. TEvent3 also retains its native raised-kind
    /// gate: the ordinary House event8 poll alone does not satisfy it.
    #[serde(default)]
    building_capture_notified: bool,
    /// Last type ArrayIndex in each ObjectCategory registry (not a count).
    /// House4F57DE..4F57F0 initializes +26C/+270/+274/+278 to -1.
    /// Record_Last_Built4FB6B0 writes before DontScore; Building discovery
    /// 44D601 also writes its owner's building slot outside ScenarioInit.
    /// Executed controls: tag_lifecycle --build-type-events (Steam gamemd).
    #[serde(default)]
    last_built_types: LastBuiltTypes,
    /// Successful scored factory deliveries by category and native Type
    /// ArrayIndex: House+55A0/55B4/55C8/55DC, Record_Last_Built4FB6B0
    /// -> Counter49FA00. Owned/active tracking, discovery, construction and
    /// ChangeOwner do not write this history. Missing indices mean zero;
    /// registration growth cannot erase earlier items. Save504080/Load503040
    /// retain the four native streams (naval_house_stats executed corpus).
    ///
    /// House4F5B13..34 calls Counter constructor49F9B0, starting empty.
    /// Starting forces never call Record in this model, so their
    /// clear5D6FAD..5D6FDA is an elided zero reset.
    /// Only nonzero items are stored; MatchStatistics.built is their wrapping
    /// sum, updated by the same owner and checked when restoring a save.
    #[serde(default)]
    produced_type_counts: [BTreeMap<i32, i32>; 4],
    /// House+54E0: the last building that left this House through an owner
    /// change. `BuildingClass::ChangeOwner` records it on the old owner after
    /// the Techno owner swap (`0x00448C70`) and forgets it on the new owner
    /// when the new owner had lost it (`0x00448C8C..0x00448C94`).
    /// `HouseClass::PointerExpired` forgets it, whatever the control
    /// (`0x004FB9BB..0x004FB9C3`); the constructor clears it (`0x004F5A65`).
    /// A computer engineer within `0xF00` leptons of it goes back for it
    /// without scanning (`0x0051E16E..0x0051E209`), its only reader. Census:
    /// operand `0x54e0`, 9 hits (with Load `0x0050332D`), 2026-10-12.
    #[serde(default)]
    lost_building: Option<u64>,
    /// What this house's spies took (House `+0x2BC..+0x2C0`), written only by
    /// `BuildingClass::Infiltrate` (`sim::spy_infiltration`).
    #[serde(default)]
    spy_gains: SpyGains,
    /// Ares HouseExt `+0x58` Academies: this house's on-map buildings whose
    /// type has a positive `Academy.*Veterancy`, in the order
    /// `HouseExt::UpdateAcademy` (`10022760`) appended them. Placement
    /// (hook `0x00446366`) adds, Limbo (`0x00445905`) and a capture's old
    /// owner (`0x00448AB2`) remove, the captor (`0x004491D5`) adds.
    #[serde(default)]
    ares_academies: Vec<u64>,
    /// Ares HouseExt `+0x34` ReverseEngineered: the TechnoTypes this house
    /// reverse engineered at a `ReverseEngineersVictims=` grinder, in the
    /// order `HouseExt::ExtData::ReverseEngineer` (`10022360`) appended them
    /// (AresMap find-or-insert `10020250`). RequirementsMet (`10021FF0`)
    /// answers Overridden for a listed type and trigger event 78 reads it;
    /// `SpyEffect.UndoReverseEngineer` (`10012000`) empties it.
    #[serde(default)]
    ares_reverse_engineered: Vec<crate::rules::superweapon_type::TechnoTypeReference>,
    /// Ares HouseExt `+0x40` StolenTech (constructor 0): the bits of every
    /// `SpyEffect.StolenTechIndex=` building this house's spies entered
    /// (`BuildingExt::ExtData::InfiltratedBy @ 10012000`), which
    /// `Prerequisite.StolenTechs=` asks (RequirementsMet `10021FF0`).
    /// Nothing clears it.
    #[serde(default)]
    ares_stolen_tech: u32,
    /// Ares HouseExt `+0x14` SWLastIndex (constructor -1): the
    /// `[SuperWeaponTypes]` index of the last Super a new-type handler
    /// launched that was neither PostClick nor `SW.AutoFire` (common Launch
    /// 10032ED0). Fire_SW's PostClick pairing (hook 4FAE72, 10034C90), the
    /// ChronoWarp's source (1006FB60) and the PostClick presentation of the
    /// common Launch read it.
    #[serde(default = "no_super_index")]
    ares_last_super: i32,
    /// Ares HouseExt `+0x8/+0x9` Degrades (`Nullable<bool>`, constructed
    /// unset): `Degrades=` in this House's own map section, read by
    /// `HouseExt::LoadFromINI` (`10021A70`) from hook `0x0050114D` at the end
    /// of `HouseClass::Read_Scenario_INI`. Saves before it convert with it
    /// unset (`snapshot::migration`).
    #[serde(default)]
    ares_degrades: Option<bool>,
    /// House+2D8: how many of this house's `PowersUnit=` buildings are
    /// counted as operational (each building's `+0x662`). The constructor
    /// clears it; `sim::powered_unit` is its only writer.
    #[serde(default)]
    powered_unit_centers: i32,
    /// House+1F4: first discovery of this House's foreign object by PlayerPtr.
    /// Constructor4F5716 clears it; TechnoDiscovered6F4A25 sets it and no
    /// clearing writer exists. TEvent71F0FB reads it for event kind5, after
    /// resolving the House by its CountryType index through502D30.
    /// Native House CRC502D60 omits1F4. Like Techno41A/B/C this is a
    /// client-relative retained observation and is excluded from peer hashing.
    #[serde(default)]
    discovered_by_current_house: bool,
    /// Sole credit balance and economy statistics; serialized and hashed.
    economy: Economy,
    /// Snapshot/hash authority for the Strategy emergency-state block.
    #[serde(default)]
    strategy_emergency: HouseStrategyEmergencyState,
    /// `HouseClass+0x5634`/`+0x563C`, the timer that runs Strategy
    /// (`sim::house_strategy::update_strategy`). The constructor starts it at
    /// the construction frame, which is frame 0, with no delay
    /// (`0x004F5B9D..0x004F5BA8`). Persisted and hashed (schema v234).
    #[serde(default = "strategy_timer_at_construction")]
    strategy_timer: CdTimer,
    /// Phobos `LimboDelivery` virtual buildings owned by this house.
    #[serde(default)]
    phobos_limbo_buildings: Vec<PhobosLimboBuilding>,
    /// Phobos `HouseExt::SuperExts` per-definition shot counts, incremented
    /// by every accepted `SWTypeExt::FireSuperWeaponExt` launch regardless of
    /// route; `SW.Shots` availability compares against these.
    #[serde(default)]
    phobos_sw_shot_counts: std::collections::BTreeMap<InternedId, i32>,
    /// Phobos `SuspendedEMPulseSWs`: superweapons another EMPulse super
    /// suspended, keyed by the suspender's `[SuperWeaponTypes]` index.
    #[serde(default)]
    phobos_suspended_empulse: Vec<PhobosSuspendedEmpulse>,
    /// Phobos HouseExt `AISuperWeaponDelayTimer`: counts the configured
    /// `[General] AISuperWeaponDelay=` between computer `AI_TryFireSW` calls.
    /// The constructor leaves it expired, as `CDTimerClass {}` does.
    #[serde(default = "strategy_timer_at_construction")]
    phobos_ai_super_weapon_timer: CdTimer,
    /// House+5640/+5648. Post_Map_Init00686A12..00686A2B starts it once;
    /// AI_Building_Strategy004FD50F..004FD538 only reads it. HouseSave504080
    /// preserves it in the raw House payload; snapshots and hashes do too.
    #[serde(default = "enemy_search_timer_at_construction")]
    enemy_search_timer: CdTimer,
    /// The team timer and `RatioAITriggerTeam=` (`HouseClass+0x5798`/`+0x57A0`,
    /// `+0x565C`), owned by the computer's team creation (`ai_team_creation`
    /// in `vera20k-sim-teams`). Persisted and hashed (schema v238).
    #[serde(default)]
    team_creation: crate::sim::teams::HouseTeamCreation,
    /// Native House bytes `+0x1EE`, `+0x1EF`, `+0x1F2`, and `+0x1F3`. All four
    /// persist, while Production, AutocreateAllowed, and AITriggersActive
    /// directly enter House CRC.
    #[serde(default)]
    ai_activation: HouseAiActivationLatches,
    /// The computer's production mode, building choice and naval latch
    /// (`HouseClass+0x1E4`, `+0x564C`, `+0x1F0`), owned by
    /// `sim::ai_base_building`. Persisted and hashed (schema v232).
    #[serde(default)]
    ai_production: crate::sim::ai_base_building::HouseAiProduction,
    /// The computer's Unit, Infantry and Aircraft choices (`HouseClass+0x5650`,
    /// `+0x5654`, `+0x5658`), owned by `sim::ai_unit_choice`. Persisted and
    /// hashed (schema v238).
    #[serde(default)]
    ai_unit_choices: crate::sim::ai_unit_choice::HouseAiUnitChoices,
    /// Native `HouseClass+0x242`: "a harvester of this house found no ore".
    ///
    /// Exhaustive instruction census (`search_instructions` operand `+0x242]`,
    /// 1,164,209 instructions, 4 hits, 2026-09-05):
    /// - `HouseClass__Constructor` `0x004F5771` writes BL (= 0);
    /// - `UnitClass::Mission_Harvest @ 0x0073E5E0` writes 1 at `0x0073E911`
    ///   on the state-0 scan-miss path (no ore in `TiberiumLongScan`, no
    ///   destination, no archive) when the type is `Harvester=yes`;
    /// - `UnitClass::Mission_Guard @ 0x00740810` reads it at `0x00740922` —
    ///   the AI-house arm re-queues Harvest only while it is clear;
    /// - `HouseClass__AI_Choose_Unit` reads it at `0x004FEB7B` (AI harvester
    ///   production bias).
    ///
    /// No clearing writer exists anywhere: once set it stays set for the rest
    /// of the match (save/load carries the raw House block). Both readers are
    /// ported: `Mission_Guard` arm (ii) in `techno_ai/mission_handlers.rs`,
    /// which keeps an AI-house miner parked on Guard
    /// (`miner_system::handle_going_to_idle`), and `AI_Choose_Unit` in
    /// `ai_unit_choice`.
    /// Persisted and hashed (schema v132).
    #[serde(default)]
    harvester_no_ore: bool,
    /// Native `HouseClass+0x57D4`: the `EVA_InsufficientFunds` nag timer
    /// (`HouseClass::Update 0x004F8B3C..0x004F8C53`: the expiry test
    /// `0x004F8B4E..0x004F8B63`, the restart `0x004F8BD0..0x004F8BE1`). Only
    /// the local player's house reaches that block natively; here every human
    /// house runs it and the app keeps the local filter. Persisted and hashed
    /// (schema v133).
    #[serde(default = "eva_funds_timer_at_construction")]
    eva_funds_timer: CdTimer,
    /// Native `[0x00A8F040]`, the `EVA_LowPower` one-shot guard
    /// (`0x004F8D02` test, `0x004F8D61` set, `0x004F8DAB` clear). It is a
    /// process global gated behind `this == PlayerPtr`, so one flag per human
    /// house is the same state. Persisted and hashed (schema v133). RESIDUAL
    /// (kept by the maintainer, 2026-11-15): nothing saves, loads or resets
    /// the global, so after a load gamemd warns again if still short, and a
    /// match that ended short leaves the next one silent until power returns.
    #[serde(default)]
    eva_low_power_guard: bool,
    /// Native `HouseClass+0x245`: a building's auto-repair start sets it
    /// (`0x004506FF`), and while set no other building of the house starts
    /// one. [`HouseState::release_repair_latch`] clears it. Persisted and
    /// hashed (schema v216).
    #[serde(default)]
    repair_start_latch: bool,
    /// Native `HouseClass+0x280` timer: the auto-repair start of a house no
    /// human controls arms it (`0x00450764..0x00450779`), and the latch holds
    /// until it expires. The constructor starts it at the construction frame
    /// with no time left. Persisted and hashed (schema v216). RESIDUAL
    /// (invisible): native Load's NoInit restarts it (0x004F5327..0x004F5339),
    /// so a loaded computer may repair 36-90 frames sooner there.
    repair_latch_timer: CdTimer,
    /// House+57E4..+15FF3: native retained 130x130 padded spatial threat map.
    /// Constructor4F61EF/4F6312 clears it. Save504093 and Load5031C9 retain
    /// it through the raw House stream; rebuilding from current objects loses
    /// incremental rounding/clamping and diplomacy history.
    #[serde(default)]
    spatial_threat: crate::sim::house_threat::HouseSpatialThreat,
    /// Transient monotonic counter bumped on every `spatial_threat` mutation
    /// so pass-scoped `ThreatPrecheckMemo` caches invalidate automatically.
    /// Never saved or hashed.
    #[serde(skip)]
    spatial_threat_generation: u64,
    #[serde(default)]
    super_weapon_targets: HouseSuperWeaponTargets,
    /// Phobos `HouseExt::ForceOnlyTargetHouseEnemyMode`: `None` is native
    /// `-1` (disabled), `Some(0..=2)` forces false/true/random for Phobos'
    /// attack actions. Appended after the legacy save fields so old saves
    /// default both values.
    #[serde(default)]
    force_only_target_house_enemy_mode: Option<i32>,
    /// The resolved boolean of the mode above; mode 2 stores its draw.
    #[serde(default)]
    force_only_target_house_enemy: bool,
    /// VERA: the computer plays this House in its player's place
    /// ([`crate::sim::stand_in`]). Appended after the older save fields, which
    /// load without one.
    #[serde(default)]
    stand_in: Option<crate::sim::stand_in::StandIn>,
}

/// The super weapon targeting state a House keeps: where its nuclear missile flies
/// (`HouseClass+0x5784`), its scripted offensive target (`+0x54F0`) and its
/// last super weapon alert (`+0x54F4` cell, `+0x54FC` frame).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HouseSuperWeaponTargets {
    /// `+0x5784` NukeTarget: `SuperClass::Launch`'s MultiMissile arm stores
    /// the target cell (`0x006CDDC4`) and the silo's Mission_Missile reads
    /// it for the warning anim and the missile (`0x0044C9DC`, `0x0044CAA9`).
    /// Constructor (0, 0) (`0x004F5C8D`).
    nuke_target: (u16, u16),
    /// `+0x5780` EMPTarget, constructor (0, 0) (`0x004F5C7F`): where the
    /// EMP cannons' Missile mission aims (`0x0044CD42..0x0044D006`). Ares's
    /// EMPulse Activate (10071200) and the cannon hook 44CCE7 (10036570)
    /// write it; nothing in the stock game does.
    #[serde(default)]
    emp_target: (u16, u16),
    /// House+54F0; constructor4F5A81/88 writes (0,0). TAction135/136
    /// change this preference, not the already-launched NukeTarget+5784.
    #[serde(default)]
    preferred_target: (u16, u16),
    /// `+0x54F4` PreferredDefensiveCell: the base the launch alert
    /// (`0x004FB0BD`) asks the computer to shield. `HouseClass::AI_TryFireSW
    /// @ 0x005098F0` aims its ForceShield there (`0x00509A6D..0x00509A9B`)
    /// while the alert is younger than `[General] AISuperDefenseFrames=`
    /// (`superweapon::ai_fire`). Constructor (0, 0) (`0x004F5A8F`); trigger
    /// actions140/141 also write it (`0x0050DA20`, `0x0050DA50`).
    defense_cell: (u16, u16),
    /// `+0x54FC`: the frame of that alert (`0x004FB0C9`); constructor -100
    /// (`0x004F5AB1`).
    defense_frame: i32,
    /// House+54EC: constructor4F5A77 writes1; active Execute35 stores the
    /// signed Action+90 at6DE1F1. AI target pickers read it independently of
    /// the scripted target cell. Steam gamemd.
    #[serde(default = "default_super_target_kind")]
    preferred_kind: i32,
}

const fn default_super_target_kind() -> i32 {
    1
}

impl Default for HouseSuperWeaponTargets {
    fn default() -> Self {
        Self {
            nuke_target: (0, 0),
            emp_target: (0, 0),
            preferred_target: (0, 0),
            defense_cell: (0, 0),
            defense_frame: -100,
            preferred_kind: default_super_target_kind(),
        }
    }
}

const ANGER_DECAY_PERIOD_FRAMES: i32 = 100;

impl HouseState {
    /// Apply the unconditional House-update anger decay without enemy
    /// reselection.
    ///
    /// gamemd-derived: `HouseClass__Update @ 0x004F8440`. On exact signed frame
    /// multiples of 100, native forward-walks the registered peer vector and
    /// decrements only scores strictly greater than one.
    pub(crate) fn decay_anger_scores(&mut self, house_order: &[InternedId], current_frame: i32) {
        if current_frame % ANGER_DECAY_PERIOD_FRAMES != 0 {
            return;
        }
        for &peer in house_order {
            if peer == self.name {
                continue;
            }
            if let Some(score) = self.grudge_scores.get_mut(&peer)
                && *score > 1
            {
                *score = score.wrapping_sub(1);
            }
        }
    }

    // ---- Operations named for the native writes ---------------------------

    /// `FUN_0050DFE0` (trigger action 137) writes House+0x5494, the
    /// alternate base centre.
    pub(crate) fn set_alternate_base(&mut self, cell: (u16, u16)) {
        self.alternate_base_center = cell;
    }

    /// `FUN_0050DFF0` (trigger action 138) writes packed zero to House+0x5494.
    pub(crate) fn clear_alternate_base(&mut self) {
        self.alternate_base_center = (0, 0);
    }

    /// The base plan's anchor cell, written where the plan is (re)centred.
    pub(crate) fn anchor_base_plan(&mut self, cell: (u16, u16)) {
        self.base_plan_center = cell;
    }

    /// HouseClass::Read_Scenario_INI stores `IQ=` as both the authored IQ
    /// (+0x1D0) and CurrentIQ (+0x24C) (`0x00500DBA..0x00500DC0`).
    pub(crate) fn install_scenario_iq(&mut self, iq: i32) {
        self.current_iq = iq;
        self.authored_iq = iq;
    }

    /// ScenarioClass::Create_Houses stamps a generated computer slot with
    /// Rules.MaxIQLevels in non-campaign sessions.
    pub(crate) fn stamp_computer_iq(&mut self, max_iq_levels: i32) {
        self.current_iq = max_iq_levels;
    }

    /// The anger rescan's pick: the eligible peer with the highest grudge,
    /// or none.
    pub(crate) fn assign_enemy(&mut self, enemy: Option<InternedId>) {
        self.enemy_house = enemy;
    }

    /// The enemy is forgotten (defeated, or now an ally).
    pub(crate) fn forget_enemy(&mut self) {
        self.enemy_house = None;
    }

    /// Phobos `HouseExt::SetForceOnlyTargetHouseEnemy`: invalid modes disable
    /// the force; mode 2 stores the caller's random draw.
    pub(crate) fn set_force_only_target_house_enemy(
        &mut self,
        mode: Option<i32>,
        random_value: bool,
    ) {
        let mode = mode.filter(|mode| (0..=2).contains(mode));
        self.force_only_target_house_enemy_mode = mode;
        self.force_only_target_house_enemy = match mode {
            Some(0) => false,
            Some(1) => true,
            Some(2) => random_value,
            _ => false,
        };
    }

    pub const fn force_only_target_house_enemy_mode(&self) -> Option<i32> {
        self.force_only_target_house_enemy_mode
    }

    pub const fn force_only_target_house_enemy(&self) -> bool {
        self.force_only_target_house_enemy
    }

    /// UpdateAngerNodes' node update: `delta` joins the peer's grudge,
    /// creating the node unless `delta` is zero.
    pub(crate) fn add_anger(&mut self, peer: InternedId, delta: i32) {
        if delta != 0 || self.grudge_scores.contains_key(&peer) {
            let score = self.grudge_scores.entry(peer).or_insert(0);
            *score = score.wrapping_add(delta);
        }
    }

    pub fn has_scouted_house(&self, peer: InternedId) -> bool {
        self.scouted_houses.contains(&peer)
    }

    /// HouseClass::Mark_Threat_Source00504860: mark a registered peer, with
    /// no alliance, defeat, human or passive gate. The shared House array
    /// supplies the constructor-registered peer list without duplicating it.
    pub(crate) fn mark_scouted_house(&mut self, peer: InternedId, order: &[InternedId]) {
        if peer != self.name && order.contains(&peer) {
            self.scouted_houses.insert(peer);
        }
    }

    pub(crate) fn hash_scouted_houses(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.scouted_houses.is_empty() {
            b"house-scout-marks-v1".hash(hasher);
            self.scouted_houses.hash(hasher);
        }
    }

    /// The House update's EVA pass retains the funds-nag timer and the
    /// low-power guard it advanced.
    pub(crate) fn retain_eva_nag_state(&mut self, funds_timer: CdTimer, low_power_guard: bool) {
        self.eva_funds_timer = funds_timer;
        self.eva_low_power_guard = low_power_guard;
    }

    /// `MOV byte ptr [ECX+0x242], 1` at `0x0073E911`: a harvester found no ore.
    pub(crate) fn note_harvester_no_ore(&mut self) {
        self.harvester_no_ore = true;
    }

    /// VERA improvement: the rescan of a computer that takes the no-ore
    /// fixes found ore in reach again (`miner::no_ore_rescan`). The original
    /// game never clears the latch.
    pub(crate) fn clear_harvester_no_ore(&mut self) {
        self.harvester_no_ore = false;
    }

    /// MPlayer_Defeated's Defeated flag (`+0x1F5`, `0x004FC0C2`).
    pub(crate) fn mark_defeated(&mut self) {
        self.is_defeated = true;
    }

    /// House+0x241: the whole map is clear for this House.
    pub(crate) fn mark_map_clear(&mut self) {
        self.map_is_clear = true;
    }

    /// Reshroud and the map reset clear House+0x241.
    pub(crate) fn mark_map_shrouded(&mut self) {
        self.map_is_clear = false;
    }

    /// MultiplayPassive from the House's country ([`resolve_multiplay_passive`]).
    pub(crate) fn resolve_multiplay_passive(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        country: Option<&str>,
    ) {
        self.multiplay_passive = resolve_multiplay_passive(rules, country);
    }

    /// Harness Houses that sit the match out (the benchmark and synthetic
    /// digest worlds) take `MultiplayPassive`, which the defeat gate and the
    /// game-over alive scan skip. A native House takes it only from its
    /// country at construction (`Self::resolve_multiplay_passive`); no
    /// native write changes it later.
    pub fn make_multiplay_passive(&mut self) {
        self.multiplay_passive = true;
    }

    /// Player control (`+0x1ED`): Create_Houses (`688109..10F`) grants it to
    /// the local source node only; Read_Scenario_INI reads `PlayerControl=`.
    pub(crate) fn assign_player_control(&mut self, controlled: bool) {
        self.player_control = controlled;
    }

    /// `68AD0C/68AD18`: the campaign's selected House becomes human
    /// (`+0x1EC`) and player-controlled (`+0x1ED`).
    pub(crate) fn make_campaign_player(&mut self) {
        self.is_human = true;
        self.player_control = true;
    }

    /// An authored lockstep role makes its primary House human. The map's
    /// PlayerControl byte remains independent of the source's order authority.
    pub(crate) fn admit_campaign_role(&mut self) {
        self.is_human = true;
    }

    /// The House's reinforcement edge ([`determine_waypoint_edge`]).
    pub(crate) fn assign_waypoint_edge(&mut self, edge: u8) {
        self.waypoint_edge = edge;
    }

    /// The auto-repair start latch, set as a repair starts.
    pub(crate) fn latch_repair_start(&mut self) {
        self.repair_start_latch = true;
    }

    /// `0x00450759`: the latch timer for a House no human controls.
    pub(crate) fn arm_repair_latch(&mut self, now: i32, duration: i32) {
        self.repair_latch_timer.start(now, duration);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn restart_strategy_timer_for_test(&mut self, frame: i32, delay: i32) {
        self.restart_strategy_timer(frame, delay)
    }

    /// `HouseClass::Update @ 0x004F8FBE..0x004F9032`: the Strategy timer
    /// restarts at this frame with the delay `AI_Building_Strategy` returned.
    pub(crate) fn restart_strategy_timer(&mut self, frame: i32, delay: i32) {
        self.strategy_timer.start(frame, delay);
    }

    /// ScenarioClass::Post_Map_Init006869EA..00686A2B: only IsHuman and
    /// MultiplayPassive gate this one-time start; PlayerControl does not.
    pub(crate) fn initialize_enemy_search_timer(
        &mut self,
        frame: i32,
        general: &crate::rules::ruleset::GeneralRules,
    ) {
        if !self.is_human() && !self.multiplay_passive() {
            self.enemy_search_timer
                .start(frame, self.difficulty_value(general.ai_hate_delays()));
        }
    }

    /// House+577A, stored after SpySat's map callback (`509069/509017`).
    pub(crate) fn record_spy_sat(&mut self, active: bool) {
        self.spy_sat_active = active;
    }

    /// Append a construction-eligible building once, in arrival order.
    pub(crate) fn append_build_const(&mut self, stable_id: u64) -> bool {
        if self.build_const_order.contains(&stable_id) {
            return false;
        }
        self.build_const_order.push(stable_id);
        true
    }

    /// Stable-remove a building from the construction order.
    pub(crate) fn remove_build_const(&mut self, stable_id: u64) {
        if let Some(index) = self
            .build_const_order
            .iter()
            .position(|&id| id == stable_id)
        {
            self.build_const_order.remove(index);
        }
    }

    /// The retained House4FD150 radius, also read by House500200/501AC0.
    pub(crate) fn base_radius(&self) -> i32 {
        self.base_projection.radius()
    }

    /// House50E000's explicit primary write, called at Unit7398CE and scenario
    /// launch. It does not recalculate radius or replace alternate/BasePlan cells.
    pub(crate) fn set_base_center(&mut self, cell: (u16, u16)) {
        self.base_center = Some(cell);
    }

    /// `4FD150`'s publication of the primary centre with its radius.
    pub(crate) fn retain_base_geometry(&mut self, primary: Option<(u16, u16)>, radius: i32) {
        self.base_center = primary;
        self.base_projection.retain_radius(radius);
    }

    /// Supplied physical House+5490/+5498 inputs in native query corpora.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_geometry_for_test(&mut self, primary: Option<(u16, u16)>, radius: i32) {
        self.retain_base_geometry(primary, radius);
    }

    /// The House factors TechnoType `Cost_Of` (`0x00711F00`) reads: its
    /// country's `Cost*Mult=` and its FactoryPlant products. The restricted
    /// plant factor is neutral until a target type resolves it.
    pub fn cost_factors(&self) -> crate::rules::ruleset::HouseCostFactors {
        crate::rules::ruleset::HouseCostFactors {
            country: self.country_cost_mults.0,
            factory_plant: self.base_projection.factory_plant_factors(),
            restricted_factory_plant: crate::util::native_x87::NativeF32Bits::ONE,
        }
    }

    /// [`Self::cost_factors`] with the Phobos restricted-plant factor for
    /// `object`: the target-type-dependent half of `Cost_Of` (`0x711F39`).
    pub(crate) fn cost_factors_for(
        &self,
        object: &crate::rules::object_type::ObjectType,
    ) -> crate::rules::ruleset::HouseCostFactors {
        let mut factors = self.cost_factors();
        factors.restricted_factory_plant =
            self.base_projection.restricted_factory_plant_factor(object);
        factors
    }

    // ---- Sub-owners: their own operations carry the rules ----------------

    pub(super) fn tracking_mut(
        &mut self,
        _: crate::sim::house_tracking::TrackingWrite,
    ) -> &mut crate::sim::house_tracking::HouseTracking {
        &mut self.tracking
    }

    pub(crate) fn base_projection_mut(&mut self) -> &mut crate::sim::world::HouseBaseState {
        &mut self.base_projection
    }

    pub fn economy_mut(&mut self) -> &mut Economy {
        &mut self.economy
    }

    pub(crate) fn team_creation_mut(&mut self) -> &mut crate::sim::teams::HouseTeamCreation {
        &mut self.team_creation
    }

    pub(crate) fn ai_production_mut(
        &mut self,
    ) -> &mut crate::sim::ai_base_building::HouseAiProduction {
        &mut self.ai_production
    }

    pub(crate) fn ai_unit_choices_mut(
        &mut self,
    ) -> &mut crate::sim::ai_unit_choice::HouseAiUnitChoices {
        &mut self.ai_unit_choices
    }

    /// The house's base plan, whose order VERA AI's commander changes.
    pub(crate) fn base_plan_mut(&mut self) -> &mut crate::sim::base_plan::BasePlanState {
        &mut self.base_plan
    }

    /// VERA: keep only queued AI buildings whose base-plan node is still open.
    /// The tail stores type indices, so a plan edit, a filled node or a removed
    /// node can leave a type the factory would build without a plan node.
    pub(crate) fn prune_ai_building_queue(&mut self) {
        let base_plan = &self.base_plan;
        self.ai_production.retain_queued_buildings(|type_index| {
            base_plan
                .nodes()
                .iter()
                .any(|node| !node.filled && node.type_or_control == type_index)
        });
    }

    pub(crate) fn base_reservation_mut(&mut self) -> &mut BaseReservationState {
        &mut self.base_reservation
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn strategy_emergency_mut_for_test(&mut self) -> &mut HouseStrategyEmergencyState {
        self.strategy_emergency_mut()
    }

    pub(crate) fn strategy_emergency_mut(&mut self) -> &mut HouseStrategyEmergencyState {
        &mut self.strategy_emergency
    }

    /// Exercise native statistics callbacks without exposing mutable stats.
    #[cfg(any(test, feature = "test-support"))]
    pub fn record_kill_for_test(&mut self, category: crate::map::entities::EntityCategory) {
        self.stats_mut().record_kill(category);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn record_loss_for_test(&mut self, category: crate::map::entities::EntityCategory) {
        self.stats_mut().record_loss(category);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn steal_tech_for_test(&mut self, planning_side: i32) {
        self.steal_tech(planning_side);
    }

    pub(crate) fn stats_mut(&mut self) -> &mut MatchStatistics {
        &mut self.stats
    }

    // ---- Fixture operations ----------------------------------------------

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_side_index_for_test(&mut self, value: i32) {
        self.side_index = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_country_for_test(&mut self, value: Option<InternedId>) {
        self.country = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_human_for_test(&mut self, value: bool) {
        self.is_human = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_player_control_for_test(&mut self, value: bool) {
        self.player_control = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_difficulty_for_test(&mut self, value: HouseDifficulty) {
        self.difficulty = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_multiplay_passive_for_test(&mut self, value: bool) {
        self.multiplay_passive = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ui_name_for_test(&mut self, name: HouseUiName) {
        self.ui_name = name;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_defeated_for_test(&mut self, value: bool) {
        self.is_defeated = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_map_is_clear_for_test(&mut self, value: bool) {
        self.map_is_clear = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spy_sat_active_for_test(&mut self, value: bool) {
        self.spy_sat_active = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_base_center_for_test(&mut self, value: Option<(u16, u16)>) {
        self.base_center = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_alternate_base_center_for_test(&mut self, value: (u16, u16)) {
        self.alternate_base_center = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_build_const_order_for_test(&mut self, value: Vec<u64>) {
        self.build_const_order = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_base_plan_center_for_test(&mut self, value: (u16, u16)) {
        self.base_plan_center = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tech_level_for_test(&mut self, value: i32) {
        self.tech_level = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_current_iq_for_test(&mut self, value: i32) {
        self.current_iq = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_authored_iq_for_test(&mut self, value: i32) {
        self.authored_iq = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_enemy_house_for_test(&mut self, value: Option<InternedId>) {
        self.enemy_house = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_waypoint_edge_for_test(&mut self, value: u8) {
        self.waypoint_edge = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_strategy_timer_for_test(&mut self, value: CdTimer) {
        self.strategy_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_harvester_no_ore_for_test(&mut self, value: bool) {
        self.harvester_no_ore = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_eva_funds_timer_for_test(&mut self, value: CdTimer) {
        self.eva_funds_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_eva_low_power_guard_for_test(&mut self, value: bool) {
        self.eva_low_power_guard = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_repair_start_latch_for_test(&mut self, value: bool) {
        self.repair_start_latch = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_repair_latch_timer_for_test(&mut self, value: CdTimer) {
        self.repair_latch_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_tracking_for_test(&mut self, value: crate::sim::house_tracking::HouseTracking) {
        self.tracking = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_stats_for_test(&mut self, value: MatchStatistics) {
        self.stats = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_economy_for_test(&mut self, value: Economy) {
        self.economy = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn economy_mut_for_test(&mut self) -> &mut Economy {
        &mut self.economy
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn tracking_mut_for_test(&mut self) -> &mut crate::sim::house_tracking::HouseTracking {
        &mut self.tracking
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn build_const_order_mut_for_test(&mut self) -> &mut Vec<u64> {
        &mut self.build_const_order
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn grudge_scores_mut_for_test(&mut self) -> &mut BTreeMap<InternedId, i32> {
        &mut self.grudge_scores
    }

    pub const fn name(&self) -> InternedId {
        self.name
    }

    pub const fn side_index(&self) -> i32 {
        self.side_index
    }

    pub const fn country(&self) -> Option<InternedId> {
        self.country
    }

    pub(crate) fn permanent_factory_plans(&self) -> &[crate::rules::ruleset::CountryIdx] {
        &self.permanent_factory_plans
    }

    ///10021130 checks membership before appending. Selling/capture/loss does
    /// not revoke a plan, and this append does not write tech-recheck/timers.
    pub(crate) fn acquire_factory_plan(&mut self, country: crate::rules::ruleset::CountryIdx) {
        if !self.permanent_factory_plans.contains(&country) {
            self.permanent_factory_plans.push(country);
        }
    }

    /// House.ReadINI500CC5 ->100244C9..10024516 appends without a dedupe
    /// guard. Only the scenario reader invokes this; CreateHouses does not.
    pub(crate) fn read_scenario_factory_plan(
        &mut self,
        country: Option<crate::rules::ruleset::CountryIdx>,
    ) {
        if let Some(country) = country {
            self.permanent_factory_plans.push(country);
        }
    }

    pub const fn is_human(&self) -> bool {
        self.is_human
    }

    pub const fn player_control(&self) -> bool {
        self.player_control
    }

    /// VERA: the computer standing in for this House's player, while one does
    /// ([`crate::sim::stand_in`]).
    pub const fn stand_in(&self) -> Option<&crate::sim::stand_in::StandIn> {
        self.stand_in.as_ref()
    }

    /// VERA: whether the computer plays this House for a player who may still
    /// come back to it, or take it back.
    pub const fn player_may_return(&self) -> bool {
        matches!(&self.stand_in, Some(stand_in) if !stand_in.player_left())
    }

    /// The player the computer stands in for won't come back.
    pub(crate) const fn mark_stand_in_player_left(&mut self) {
        if let Some(stand_in) = &mut self.stand_in {
            stand_in.mark_player_left();
        }
    }

    /// Whether this is a player's House: one a person plays, or one the
    /// computer plays in their place ([`crate::sim::stand_in`]). Its explored
    /// map, its side in the computers' alliances and its place among the
    /// players stay a player's either way. Orders, production and every AI
    /// rule ask [`Self::is_human`], which only the first answers.
    pub const fn is_player_seat(&self) -> bool {
        self.is_human || self.stand_in.is_some()
    }

    /// Whether the person this House belongs to is still in the match: they
    /// play it, watch after it was beaten, or handed it to the computer.
    pub const fn player_present(&self) -> bool {
        match &self.stand_in {
            Some(stand_in) => !stand_in.player_left(),
            None => self.is_human && !self.left_game,
        }
    }

    /// The computer plays this House from now on: no person controls it, and
    /// what they built and chose stays. [`Self::seat_player`] undoes it.
    pub(crate) fn seat_stand_in(&mut self, player_left: bool) {
        self.stand_in = Some(crate::sim::stand_in::StandIn::new(
            std::mem::replace(&mut self.ui_name, HouseUiName::Computer),
            self.difficulty,
            player_left,
        ));
        self.is_human = false;
        self.player_control = false;
        self.reset_computer_choices();
        self.harvester_no_ore = false;
    }

    /// A computer that plays here until the House's player is back.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seat_stand_in_for_test(&mut self) {
        self.seat_stand_in(false);
    }

    /// The same computer in a slot of its own.
    #[cfg(any(test, feature = "test-support"))]
    pub fn forget_stand_in_for_test(&mut self) {
        self.stand_in = None;
    }

    /// Nothing planned, chosen or switched on: what a House starts with.
    fn reset_computer_choices(&mut self) {
        self.ai_activation = HouseAiActivationLatches::default();
        self.ai_production = Default::default();
        self.ai_unit_choices = Default::default();
        self.base_plan.rebuild([]);
        self.base_plan_center = (0, 0);
        self.strategy_emergency.stand_down();
    }

    /// A person plays this House again, with nothing left of the computer
    /// that stood in: no commander, building plan, choices or activation.
    /// Returns the difficulty its player had, whose row the caller restores.
    /// `played_here` is whether that person plays on this machine: the one
    /// House in a network game whose keys and messages are this player's.
    pub(crate) fn seat_player(&mut self, played_here: bool) -> Option<HouseDifficulty> {
        let stand_in = self.stand_in.take()?;
        let difficulty = stand_in.difficulty();
        self.ui_name = stand_in.into_player_name();
        self.is_human = true;
        self.player_control = played_here;
        self.left_game = false;
        self.ai_profile = crate::rules::vera_ai::AiProfile::Original;
        self.vera_commander = None;
        self.recorded_commander = None;
        self.legacy_crate_entry = false;
        self.current_iq = 0;
        self.reset_computer_choices();
        Some(difficulty)
    }

    pub const fn difficulty(&self) -> HouseDifficulty {
        self.difficulty
    }

    /// The commander personality driving this house, if `[AIPersonalities]`
    /// registered one for it. See [`crate::rules::personality`].
    pub const fn personality(&self) -> Option<u16> {
        self.personality
    }

    /// Installed once by the skirmish launch (`crate::rules::personality`) when
    /// the slot asked for a commander. Nothing else writes it: a house keeps
    /// its commander for the match, and the talking-head layer only reads it.
    pub const fn set_personality(&mut self, personality: Option<u16>) {
        self.personality = personality;
    }

    /// The strategy half of a commander, applied once right after
    /// [`Self::set_personality`] — the person who talks also fights
    /// differently.
    ///
    /// `TriggerRatio=` becomes the `+0x565C` starting value, so a map's
    /// `RatioAITriggerTeam=` (read after the launch houses are built) and
    /// trigger op 76 still overwrite it. `TeamDelayPercent=` re-paces the first
    /// team timer here; every later one is scaled at its restart
    /// (`ai_team_creation::update_team_creation` in `vera20k-sim-teams`),
    /// which keeps the personality in rules instead of duplicating it into the
    /// house's saved state.
    pub(crate) fn apply_commander_strategy(
        &mut self,
        definition: &crate::rules::personality::PersonalityDef,
        rules: &crate::rules::ruleset::RuleSet,
        array_index: i32,
        frame: i32,
    ) {
        use crate::rules::personality::{NEUTRAL_WEIGHT_PERCENT, scale_team_delay};
        self.team_creation
            .set_trigger_ratio(definition.trigger_ratio);
        if definition.team_delay_percent == NEUTRAL_WEIGHT_PERCENT {
            return;
        }
        // Only the difficulty row is scaled; the house's team phase stays as
        // the per-house offset, or every house would restart on one frame.
        let delay = self.difficulty_value(self.ai_rules(rules).team_delays());
        let delay = scale_team_delay(delay, definition.team_delay_percent)
            .wrapping_add(Self::team_phase(&rules.general, array_index));
        self.team_creation.restart(frame, delay);
    }

    /// VERA improvement: the AI this house plays (docs/en/vera-ai.md).
    pub const fn ai_profile(&self) -> crate::rules::vera_ai::AiProfile {
        self.ai_profile
    }

    /// Whether computer infantry may acquire a civilian building for occupation and
    /// turn its attack into a garrison order. A commander also assigns defenders directly.
    pub(crate) fn garrisons_attack_targets(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        !self.plays_commander()
            || self
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|tuning| tuning.garrison)
    }

    /// Whether VERA AI's commander owns this house's unit orders and suppresses
    /// automatic base responses, idle patrols and stock MCV regroups.
    pub(crate) fn commander_controls_units(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        self.plays_commander()
            && self
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|tuning| tuning.commander_control)
    }

    /// Whether VERA AI's commander skips retail `build_walls` insertions around
    /// buildings so the construction yard focuses on economy, tech and defenses.
    pub(crate) fn commander_skips_walls(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        self.plays_commander()
            && self
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|tuning| tuning.smart_macro)
    }

    /// Whether VERA AI's commander holds each kind of base defense to a
    /// count the threat it has seen sets (`TowerCaps=`,
    /// `sim::ai_tower_caps`).
    pub(crate) fn commander_caps_towers(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        self.plays_commander()
            && self
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|tuning| tuning.tower_caps)
    }

    /// Whether VERA AI's commander leaves tank bunkers (`Bunker=`) out of
    /// its base defenses (`SkipTankBunkers=`).
    pub(crate) fn commander_skips_tank_bunkers(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        self.plays_commander()
            && self
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|tuning| tuning.skip_tank_bunkers)
    }

    /// Whether VERA AI's commander expands with MCVs, relocates MCVs to reach
    /// water for a Naval Yard, and selects among all live Construction Yards
    /// when placing Naval Yards and expansion Refineries.
    pub(crate) fn commander_expands_bases(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        self.plays_commander()
            && self
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|tuning| tuning.expand_bases)
    }

    /// VERA improvement: whether VERA AI's commander plays this house
    /// (`Brain=` at its difficulty, docs/en/vera-ai.md): it chooses what the
    /// house's factories build and leads its army, and the house draws none
    /// of the match's global AI triggers.
    pub fn plays_commander(&self) -> bool {
        !self.is_human && (self.vera_commander.is_some() || self.recorded_commander.is_some())
    }

    /// The recorded last stand of a house whose commander's actions play back.
    pub(crate) fn recorded_commander(&self) -> Option<bool> {
        self.recorded_commander
    }

    /// Bind the replay rule at startup or after seeking. A later change in
    /// last-stand orders must leave this recording's movement rules intact.
    pub(crate) fn start_recorded_commander(&mut self, last_stand: bool, crate_entry: bool) {
        self.use_recorded_commander(last_stand);
        self.legacy_crate_entry = !crate_entry;
    }

    pub(crate) fn commander_allows_crate_entry(&self) -> bool {
        self.recorded_commander.is_none() || !self.legacy_crate_entry
    }

    /// Plays this house's commander from a recording.
    pub(crate) fn use_recorded_commander(&mut self, last_stand: bool) {
        if let Some(brain) = self.vera_commander.take() {
            self.recorded_holds = brain.held_vehicles().collect();
        }
        self.recorded_commander = Some(last_stand);
    }

    pub(crate) fn holds_vehicle(&self, id: u64) -> bool {
        self.plays_commander() && self.vera_commander.as_ref().map_or_else(
            || self.recorded_holds.binary_search(&id).is_ok(),
            |brain| brain.holds_vehicle(id),
        )
    }

    /// An external Forces owner takes over even between commander turns.
    /// Replay has only the public holds, with no private tasks to cancel.
    pub(crate) fn release_commander_holds(&mut self) {
        if let Some(brain) = self.vera_commander_mut() {
            let army = &mut brain.army;
            army.insertions.clear();
            army.tasks.retain(|id, task| {
                use crate::sim::commander_state::Duty;
                task.duty != Duty::Service
                    && !(task.duty == Duty::Crew && army.crew_wait.contains_key(id))
            });
        }
        self.recorded_holds.clear();
    }

    pub(crate) fn recorded_holds(&self) -> &[u64] {
        &self.recorded_holds
    }

    /// Input playback and checkpoint restore share the strict order needed
    /// by holds_vehicle. Reject malformed recordings without losing prior holds.
    #[must_use]
    pub(crate) fn restore_vehicle_holds(&mut self, ids: Vec<u64>) -> bool {
        if !ids.windows(2).all(|pair| pair[0] < pair[1]) {
            return false;
        }
        self.recorded_holds = ids;
        true
    }

    /// Hands over the live commander and leaves its recorded stand-in.
    pub(crate) fn lend_commander(
        &mut self,
    ) -> Option<Box<crate::sim::commander_state::CommanderState>> {
        if !self.plays_commander() {
            return None;
        }
        let last_stand = self.commander_last_stand();
        let live = self.vera_commander.take()?;
        self.recorded_holds = live.held_vehicles().collect();
        self.recorded_commander = Some(last_stand);
        Some(live)
    }

    /// Takes back what [`Self::lend_commander`] handed over.
    pub(crate) fn return_commander(
        &mut self,
        live: Box<crate::sim::commander_state::CommanderState>,
    ) {
        self.recorded_holds.clear();
        self.vera_commander = Some(live);
        self.recorded_commander = None;
    }

    pub(crate) fn commander_last_stand(&self) -> bool {
        if let Some(active) = self.recorded_commander {
            return !self.is_human && active;
        }
        self.plays_commander()
            && self.vera_commander().is_some_and(|commander| {
                commander.army.strategy.approach == crate::sim::commander_state::Approach::LastStand
            })
    }

    pub(crate) fn commander_uses_player_rules(&self, policy: RulePolicy) -> bool {
        policy.vera_commander_player_rules() && self.plays_commander()
    }

    /// Whether a launch's bot seat (RFC 0001 6j) plays this house, also
    /// once its bot has stopped.
    pub fn bot_seat(&self) -> bool {
        self.bot_seat
    }

    /// Seats (or unseats) a bot for this house: its launch slot at the
    /// launch, then its seat's claim ([`crate::sim::houses::Houses::mark_bot_seats`]).
    pub(crate) fn seat_bot(&mut self, bot_seat: bool) {
        self.bot_seat = bot_seat;
    }

    /// A bot seat's house plays the player's economy (RFC 0001 6j): no
    /// `AIVirtualPurifiers=`, `RefundPercent=` on sales, no
    /// `MultiplayerAICM=` opening grant, no `CompEasyBonus=` step and the
    /// player's `[Normal]` combat row. A bot helps its house only through
    /// its own calls (`AddMoney`, `InstantProduction`,
    /// `IgnorePrerequisites`). Its selected difficulty still indexes the AI
    /// tables native AI reads in any domain the bot leaves to it. Older
    /// saves and recorded launches keep the computer's economy.
    pub(crate) fn bot_uses_player_economy(&self, policy: RulePolicy) -> bool {
        policy.bot_seat_player_economy() && self.bot_seat && !self.is_human
    }

    /// A computer house on the player's economy: Brutal VERA on player
    /// rules, or a bot seat's house.
    pub(crate) fn computer_uses_player_economy(&self, policy: RulePolicy) -> bool {
        self.commander_uses_player_rules(policy) || self.bot_uses_player_economy(policy)
    }

    /// Eligibility, prices and unit rules shared by a player and Brutal VERA.
    /// The commander still owns its AI orders and never gains player control.
    pub(crate) fn uses_player_rules(&self, policy: RulePolicy) -> bool {
        self.is_controlled_by_human(policy) || self.commander_uses_player_rules(policy)
    }

    /// Economy, capture-keep, disguise, build-limit, crate and repair rules
    /// shared by a human player, Brutal VERA and a bot seat's house, regardless
    /// of the launch difficulty on a bot seat. Keeps legacy AI prerequisite
    /// skipping separate so a stopped bot's native AI handover keeps working.
    pub fn uses_player_economy_or_combat_rules(&self, policy: RulePolicy) -> bool {
        self.uses_player_rules(policy) || self.bot_uses_player_economy(policy)
    }

    /// Select the controller when a new game seats this house. Loading a
    /// save resumes the selection the writer persisted.
    fn select_vera_commander(&mut self, rules: &crate::rules::ruleset::RuleSet) {
        let enabled = !self.is_human
            && !self.bench_handicap.no_commander
            && self
                .ai_rules(rules)
                .vera_brain()
                .is_some_and(|brain| self.difficulty_value(brain) != 0);
        if enabled {
            self.vera_commander.get_or_insert_with(Default::default);
        } else {
            self.vera_commander = None;
        }
    }

    /// [`Self::select_vera_commander`] at `frame` for the house at
    /// `array_index`: a commander seated here first thinks `array_index`
    /// frames on, wrapping at its `ThinkFrames=`
    /// ([`CommanderState::delay_first_think`]). One already seated keeps its
    /// time.
    ///
    /// [`CommanderState::delay_first_think`]: crate::sim::commander_state::CommanderState::delay_first_think
    fn seat_vera_commander(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        array_index: i32,
        frame: i32,
    ) {
        let seated = self.vera_commander.is_some();
        self.select_vera_commander(rules);
        if !seated && self.vera_commander.is_some() {
            let tuning = self
                .ai_rules(rules)
                .vera_brain_tuning()
                .cloned()
                .unwrap_or_default();
            let lost = self.stats.buildings_lost();
            if let Some(commander) = self.vera_commander_mut() {
                commander.delay_first_think(frame, array_index, tuning.think_frames);
                // What the House lost under its player is no loss of its own.
                commander.army.strategy.losses = lost;
            }
        }
    }

    /// Resume the VERA team controller used before the Brutal commander.
    pub(crate) fn keep_team_ai(&mut self) {
        self.vera_commander = None;
    }

    /// The handicap sim-bench put on this house ([`BenchHandicap`]).
    pub const fn bench_handicap(&self) -> BenchHandicap {
        self.bench_handicap
    }

    /// Puts `handicap` on this house, at `array_index`, for a sim-bench run
    /// at `frame`, and takes its income cut from the credits it starts with.
    /// A commander it seats first thinks as the launch's do
    /// ([`Self::seat_vera_commander`]).
    pub(crate) fn set_bench_handicap(
        &mut self,
        handicap: BenchHandicap,
        rules: &crate::rules::ruleset::RuleSet,
        array_index: i32,
        frame: i32,
    ) {
        let handicap = BenchHandicap {
            income_cut: handicap.income_cut.min(100),
            ..handicap
        };
        let start = self.economy.available_money().max(0);
        let cut = i32::try_from(i64::from(start) * i64::from(handicap.income_cut) / 100)
            .unwrap_or(i32::MAX);
        // Off the balance without counting as spent, as if the house had
        // started with less.
        self.economy.add_credits(-cut);
        self.bench_handicap = handicap;
        self.seat_vera_commander(rules, array_index, frame);
    }

    /// VERA AI's commander state (docs/en/vera-ai.md).
    pub fn vera_commander(&self) -> Option<&crate::sim::commander_state::CommanderState> {
        self.vera_commander.as_deref()
    }

    /// VERA AI's commander state, which the commander updates after a think.
    pub fn vera_commander_mut(
        &mut self,
    ) -> Option<&mut crate::sim::commander_state::CommanderState> {
        self.vera_commander.as_deref_mut()
    }

    /// The AI values this house reads: VERA AI's own where it plays VERA AI,
    /// else the match's rules.
    pub fn ai_rules<'r>(
        &self,
        rules: &'r crate::rules::ruleset::RuleSet,
    ) -> crate::rules::vera_ai::AiRules<'r> {
        // A sim-bench seat's own VERA AI values (`BenchHandicap::vera_seat`).
        if self.ai_profile != crate::rules::vera_ai::AiProfile::Original
            && let Some(vera) = crate::rules::vera_ai::seat_override(self.bench_handicap.vera_seat)
        {
            return crate::rules::vera_ai::AiRules::with_vera(rules, vera);
        }
        rules.ai_rules(self.ai_profile)
    }

    /// VERA improvement: installed once by the skirmish launch for a computer
    /// slot, right after [`Self::set_difficulty`] and before any commander
    /// strategy. VERA AI re-arms the first team timer with its own
    /// `TeamDelays=` plus the house's team phase, as SetDifficulty arms it
    /// from the rules' (`0x004F7102..0x004F712D`), and takes its own
    /// `RepairDelay=` in place of the difficulty row's (House+1C0). Original
    /// AI keeps what SetDifficulty stored. A commander seated here first
    /// thinks `array_index` frames on, wrapping at its `ThinkFrames=`
    /// ([`CommanderState::delay_first_think`]).
    ///
    /// [`CommanderState::delay_first_think`]: crate::sim::commander_state::CommanderState::delay_first_think
    pub fn play_ai_profile(
        &mut self,
        profile: crate::rules::vera_ai::AiProfile,
        rules: &crate::rules::ruleset::RuleSet,
        array_index: i32,
        frame: i32,
    ) {
        self.ai_profile = profile;
        self.seat_vera_commander(rules, array_index, frame);
        if profile == crate::rules::vera_ai::AiProfile::Original {
            return;
        }
        let ai = rules.ai_rules(profile);
        if let Some(&delay) = ai
            .vera_repair_delay()
            .and_then(|delays| delays.get(self.difficulty.table_index()))
        {
            self.difficulty_biases.repair_delay = NativeF64Bits::from_bits(delay.to_bits());
        }
        let team_delay = self
            .difficulty_value(ai.team_delays())
            .wrapping_add(Self::team_phase(&rules.general, array_index));
        self.team_creation.restart(frame, team_delay);
    }

    pub const fn multiplay_passive(&self) -> bool {
        self.multiplay_passive
    }

    pub const fn country_cost_mults(&self) -> CountryCostMults {
        self.country_cost_mults
    }

    pub const fn is_defeated(&self) -> bool {
        self.is_defeated
    }

    pub const fn map_is_clear(&self) -> bool {
        self.map_is_clear
    }

    pub const fn civilians_evacuated(&self) -> bool {
        self.civilians_evacuated
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_civilians_evacuated_for_test(&mut self) {
        self.mark_civilians_evacuated()
    }

    /// Fly::PlayfieldLatch4CD589..4CD58F only sets the passenger House's
    /// retained byte. It is not reset by later deaths or further evacuations.
    pub(crate) fn mark_civilians_evacuated(&mut self) {
        self.civilians_evacuated = true;
    }

    pub const fn spy_sat_active(&self) -> bool {
        self.spy_sat_active
    }

    pub(crate) const fn initial_sight_refresh_pending(&self) -> bool {
        self.initial_sight_refresh_pending
    }

    pub(super) fn take_initial_sight_refresh(&mut self) -> bool {
        std::mem::take(&mut self.initial_sight_refresh_pending)
    }

    pub const fn tracking(&self) -> &crate::sim::house_tracking::HouseTracking {
        &self.tracking
    }

    pub const fn base_center(&self) -> Option<(u16, u16)> {
        self.base_center
    }

    /// game.exe's house centre (`HouseClass+0x53BC..+0x53C4`, leptons): its
    /// writers store a cell's centre at height 0 (`cell * 256 + 128`, e.g.
    /// the projection `0x004E87E3..0x004E8804`) where gamemd stores the cell
    /// (`+0x5490`, [`Self::base_center`]) and reads it with the ground's
    /// height; none reads the empty coordinate (`0x00A40F48`, zero).
    pub(crate) fn ra2_center_coord(&self) -> [i32; 3] {
        self.base_center.map_or([0; 3], |(x, y)| {
            [i32::from(x) * 256 + 128, i32::from(y) * 256 + 128, 0]
        })
    }

    pub const fn base_projection(&self) -> &crate::sim::world::HouseBaseState {
        &self.base_projection
    }

    pub const fn alternate_base_center(&self) -> (u16, u16) {
        self.alternate_base_center
    }

    pub fn build_const_order(&self) -> &[u64] {
        &self.build_const_order
    }

    pub const fn base_plan(&self) -> &crate::sim::base_plan::BasePlanState {
        &self.base_plan
    }

    pub const fn base_plan_center(&self) -> (u16, u16) {
        self.base_plan_center
    }

    pub const fn base_reservation(&self) -> &BaseReservationState {
        &self.base_reservation
    }

    pub const fn tech_level(&self) -> i32 {
        self.tech_level
    }

    pub const fn current_iq(&self) -> i32 {
        self.current_iq
    }

    pub const fn authored_iq(&self) -> i32 {
        self.authored_iq
    }

    pub const fn grudge_scores(&self) -> &BTreeMap<InternedId, i32> {
        &self.grudge_scores
    }

    pub const fn enemy_house(&self) -> Option<InternedId> {
        self.enemy_house
    }

    pub const fn waypoint_edge(&self) -> u8 {
        self.waypoint_edge
    }

    pub const fn stats(&self) -> &MatchStatistics {
        &self.stats
    }

    pub const fn economy(&self) -> &Economy {
        &self.economy
    }

    /// `HouseClass::Available_Storage @ 0x004F69D0`: the storage capacity
    /// (`+0x310`) minus the House store's total (`+0x2FC`,
    /// `StorageClass::GetTotalAmount`), which only Ares fills
    /// (`sim::ares_tiberium_storage`).
    pub(crate) fn available_storage(&self) -> i32 {
        self.tracking
            .storage_capacity()
            .wrapping_sub(self.economy.ares_storage().house_store().total_amount())
    }

    pub const fn strategy_emergency(&self) -> &HouseStrategyEmergencyState {
        &self.strategy_emergency
    }

    pub const fn strategy_timer(&self) -> &CdTimer {
        &self.strategy_timer
    }

    pub const fn phobos_ai_super_weapon_timer(&self) -> &CdTimer {
        &self.phobos_ai_super_weapon_timer
    }

    pub fn phobos_limbo_buildings(&self) -> &[PhobosLimboBuilding] {
        &self.phobos_limbo_buildings
    }

    pub fn phobos_limbo_building_count(&self, type_id: InternedId) -> i32 {
        self.phobos_limbo_buildings
            .iter()
            .filter(|building| building.type_id == type_id)
            .count()
            .try_into()
            .unwrap_or(i32::MAX)
    }

    pub(crate) fn push_phobos_limbo_building(
        &mut self,
        type_id: InternedId,
        limbo_id: i32,
        object: &crate::rules::object_type::ObjectType,
        phobos: bool,
    ) {
        self.base_projection.push_limbo_plant(limbo_id, object, phobos);
        self.phobos_limbo_buildings
            .push(PhobosLimboBuilding { type_id, limbo_id });
    }

    pub fn phobos_shot_count_entries(&self) -> &std::collections::BTreeMap<InternedId, i32> {
        &self.phobos_sw_shot_counts
    }

    pub fn phobos_shot_count(&self, type_id: InternedId) -> i32 {
        self.phobos_sw_shot_counts
            .get(&type_id)
            .copied()
            .unwrap_or(0)
    }

    pub fn record_phobos_shot(&mut self, type_id: InternedId) {
        let count = self.phobos_sw_shot_counts.entry(type_id).or_insert(0);
        *count = count.wrapping_add(1);
    }

    /// Remove virtual buildings matching `ids` in list order, at most
    /// `counts[i]` per ID (missing counts mean unlimited) and removing each
    /// distinct ID once, as Phobos `ApplyLimboKill` does.
    pub(crate) fn remove_phobos_limbo_buildings(
        &mut self,
        ids: &[i32],
        counts: &[i32],
    ) -> Vec<PhobosLimboBuilding> {
        let mut removed = Vec::new();
        let mut seen_ids = std::collections::BTreeSet::new();
        for (index, &id) in ids.iter().enumerate() {
            if !seen_ids.insert(id) {
                continue;
            }
            let limit = counts.get(index).copied().unwrap_or(i32::MAX).max(0);
            let mut taken = 0i32;
            let mut kept = Vec::with_capacity(self.phobos_limbo_buildings.len());
            for building in self.phobos_limbo_buildings.drain(..) {
                if building.limbo_id == id && taken < limit {
                    taken += 1;
                    self.base_projection.remove_limbo_plant(building.limbo_id);
                    removed.push(building);
                } else {
                    kept.push(building);
                }
            }
            self.phobos_limbo_buildings = kept;
        }
        removed
    }

    pub fn phobos_suspended_empulse(&self, suspender: i32) -> &[i32] {
        self.phobos_suspended_empulse
            .iter()
            .find(|entry| entry.suspender == suspender)
            .map_or(&[], |entry| entry.suspended.as_slice())
    }

    pub fn phobos_suspended_empulse_entries(&self) -> &[PhobosSuspendedEmpulse] {
        &self.phobos_suspended_empulse
    }

    pub(crate) fn add_phobos_suspended_empulse(&mut self, suspender: i32, suspended: Vec<i32>) {
        if suspended.is_empty() {
            return;
        }
        if let Some(entry) = self
            .phobos_suspended_empulse
            .iter_mut()
            .find(|entry| entry.suspender == suspender)
        {
            for index in suspended {
                if !entry.suspended.contains(&index) {
                    entry.suspended.push(index);
                }
            }
        } else {
            self.phobos_suspended_empulse.push(PhobosSuspendedEmpulse {
                suspender,
                suspended,
            });
        }
    }

    pub(crate) fn take_phobos_suspended_empulse(&mut self, suspender: i32) -> Vec<i32> {
        let Some(position) = self
            .phobos_suspended_empulse
            .iter()
            .position(|entry| entry.suspender == suspender)
        else {
            return Vec::new();
        };
        self.phobos_suspended_empulse.remove(position).suspended
    }

    pub(crate) fn start_phobos_ai_super_weapon_timer(&mut self, frame: i32, delay: i32) {
        self.phobos_ai_super_weapon_timer.start(frame, delay);
    }

    pub(crate) const fn enemy_search_timer(&self) -> &CdTimer {
        &self.enemy_search_timer
    }

    pub const fn team_creation(&self) -> &crate::sim::teams::HouseTeamCreation {
        &self.team_creation
    }

    pub const fn ai_production(&self) -> &crate::sim::ai_base_building::HouseAiProduction {
        &self.ai_production
    }

    pub const fn ai_unit_choices(&self) -> &crate::sim::ai_unit_choice::HouseAiUnitChoices {
        &self.ai_unit_choices
    }

    pub const fn harvester_no_ore(&self) -> bool {
        self.harvester_no_ore
    }

    pub const fn eva_funds_timer(&self) -> &CdTimer {
        &self.eva_funds_timer
    }

    pub const fn eva_low_power_guard(&self) -> bool {
        self.eva_low_power_guard
    }

    pub const fn repair_start_latch(&self) -> bool {
        self.repair_start_latch
    }

    pub const fn repair_latch_timer(&self) -> &CdTimer {
        &self.repair_latch_timer
    }

    /// Final fresh-reader name: HouseReadINI500A62 or offline generated
    /// CreateHouses688072/688238. The original copies at most20 narrow bytes;
    /// parsed INI names use one widened scalar per native byte. No case/space
    /// normalization or mutable human/owner classification chooses this name.
    pub fn initialize_scenario_name(&mut self, name: &str) {
        assert!(
            self.native_scenario_name.is_none(),
            "fresh House name installed once"
        );
        self.native_scenario_name = Some(
            name.split('\0')
                .next()
                .unwrap_or_default()
                .chars()
                .take(20)
                .collect(),
        );
    }

    pub fn native_scenario_name(&self) -> Option<&str> {
        self.native_scenario_name.as_deref()
    }

    pub fn ui_name(&self) -> &HouseUiName {
        &self.ui_name
    }

    pub(crate) fn set_ui_name(&mut self, name: HouseUiName) {
        self.ui_name = name;
    }

    /// The House's own start timers count `frames` later (the dropship
    /// loadout phase): strategy, enemy search, team creation, EVA funds,
    /// repair latch, fire sale, result and attack timers.
    pub(crate) fn delay_timers(&mut self, frames: i32) {
        if let Some(construction) = self.native_construction.as_mut() {
            construction.attack_timer.delay(frames);
        }
        if let Some(timer) = self.strategy_emergency.ai_fire_sale_delay_timer.as_mut() {
            timer.delay(frames);
        }
        // A House whose player left in that time dies as the battle starts.
        if !self.to_die {
            self.allow_win_timer.delay(frames);
        }
        for timer in [
            &mut self.strategy_timer,
            &mut self.phobos_ai_super_weapon_timer,
            &mut self.enemy_search_timer,
            &mut self.eva_funds_timer,
            &mut self.repair_latch_timer,
        ] {
            timer.delay(frames);
        }
        self.team_creation.delay_timer(frames);
    }

    pub fn left_game(&self) -> bool {
        self.left_game
    }

    pub(crate) fn mark_left_game(&mut self) {
        self.left_game = true;
    }

    pub(crate) fn validate_scenario_name(&self) -> Result<(), &'static str> {
        if self.native_scenario_name.as_ref().is_some_and(|name| {
            name.contains('\0')
                || name.chars().count() > 20
                || name.chars().any(|c| u32::from(c) > 255)
        }) {
            return Err("House native name exceeds its terminated20-byte storage");
        }
        let stand_in_name = self
            .stand_in
            .as_ref()
            .map(|stand_in| stand_in.player_name());
        for name in std::iter::once(&self.ui_name).chain(stand_in_name) {
            if let HouseUiName::Handle(name) = name
                && name.encode_utf16().count() > HouseUiName::CAPACITY_UTF16
            {
                return Err("House UI name exceeds its terminated 20-character storage");
            }
        }
        if self.stand_in.is_some() && self.is_human {
            return Err("House has both a player and a computer standing in for one");
        }
        Ok(())
    }

    /// The shared House field writer for production4FB6B0 and discovery44D601.
    /// Scoring, admission and notification effects stay with those callers.
    pub(crate) fn record_built_type(&mut self, category: ObjectCategory, type_index: i32) {
        self.last_built_types.0[category as usize] = type_index;
    }

    /// HasOccurred71EFEB..71F03D reads the incoming House's class-local slot.
    pub(crate) fn last_built_type_index(&self, category: ObjectCategory) -> i32 {
        self.last_built_types.0[category as usize]
    }

    /// Record4FB6B0's four DontScore-admitted Counter increments. The caller
    /// stores LastBuilt first and retains cue/tech-recheck ordering afterward.
    pub(crate) fn record_scored_production(&mut self, category: ObjectCategory, type_index: i32) {
        assert!(type_index >= 0, "produced Type must have a registry index");
        let items = &mut self.produced_type_counts[category as usize];
        let count = items.entry(type_index).or_default();
        *count = count.wrapping_add(1);
        if *count == 0 {
            items.remove(&type_index);
        }
        self.stats.record_built();
    }

    /// Every item [`Self::produced_count`] holds for `category` whose type's
    /// `Naval=` is `naval`, summed: how many such objects this House has
    /// finished. War Factory and Naval Yard products feed one counter; this
    /// keeps them apart, as the two kinds of factory are. A VERA reader
    /// (`app::input::primary_rotation`); gamemd has no such total.
    pub fn produced_total(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        category: ObjectCategory,
        naval: bool,
    ) -> i64 {
        self.produced_type_counts[category as usize]
            .iter()
            .filter(|&(&index, _)| {
                rules
                    .type_array_at(category, index)
                    .is_some_and(|object| object.naval == naval)
            })
            .map(|(_, &count)| i64::from(count))
            .sum()
    }

    /// Counter49FAE0's logical item query. Sparse lookup replaces native
    /// allocation/zero-fill; allocator capacity has no gameplay consumer here.
    pub fn produced_count(&self, category: ObjectCategory, type_index: i32) -> i32 {
        self.produced_type_counts[category as usize]
            .get(&type_index)
            .copied()
            .unwrap_or(0)
    }

    /// Explicit retained Counter prior, for the tests that need one.
    /// Normal construction/acquisition must never call this fixture adapter.
    /// Client tests reach it through the `test-support` feature.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_produced_count_for_test(
        &mut self,
        category: ObjectCategory,
        type_index: i32,
        count: i32,
    ) {
        assert!(type_index >= 0);
        let items = &mut self.produced_type_counts[category as usize];
        if count == 0 {
            items.remove(&type_index);
        } else {
            items.insert(type_index, count);
        }
        self.stats.built = self
            .produced_type_counts
            .iter()
            .flat_map(|items| items.values())
            .fold(0_u32, |total, &item| total.wrapping_add(item as u32));
    }

    pub(crate) fn hash_production_history(&self, hasher: &mut impl std::hash::Hasher) {
        if self
            .produced_type_counts
            .iter()
            .any(|items| !items.is_empty())
        {
            std::hash::Hash::hash(b"house-produced-type-counts-v1", hasher);
            std::hash::Hash::hash(&self.produced_type_counts, hasher);
        }
    }

    /// VERA's derived Built cache is not independently mutable or rebuilt
    /// from live objects. Reject an inconsistent saved cache before commit.
    pub(crate) fn validate_production_history(&self) -> Result<(), &'static str> {
        let mut total = 0_u32;
        for items in &self.produced_type_counts {
            for (&index, &count) in items {
                if index < 0 || count == 0 {
                    return Err("produced items require nonnegative indices and nonzero counts");
                }
                total = total.wrapping_add(count as u32);
            }
        }
        if total != self.stats.built() {
            return Err("Built total disagrees with produced type history");
        }
        Ok(())
    }

    /// Original50D610 appends even when an earlier snapshot already exists.
    pub(crate) fn retain_initial_techno(&mut self, type_id: InternedId, cell: (i16, i16)) {
        self.initial_techno_records.push((type_id, cell));
    }

    /// 50D326 captures the count; 50D33A re-reads the selected record after
    /// each synchronous repair/creation callback. Appends do not extend a pass.
    pub(crate) fn initial_techno_record_count(&self) -> usize {
        self.initial_techno_records.len()
    }

    pub(crate) fn initial_techno_record(&self, index: usize) -> Option<(InternedId, (i16, i16))> {
        self.initial_techno_records.get(index).copied()
    }

    pub(crate) fn hash_initial_records(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.initial_techno_records.is_empty() {
            b"house-initial-techno-records-v1".hash(hasher);
            self.initial_techno_records.hash(hasher);
        }
    }

    pub(crate) fn register_allow_win_tag_type(&mut self) {
        self.allow_win_tags = self.allow_win_tags.wrapping_add(1);
    }

    pub(crate) fn removed_allow_win_tag(&mut self, frame: i32) {
        if self.allow_win_tags != 0 {
            self.allow_win_tags = self.allow_win_tags.wrapping_sub(1);
        }
        self.allow_win_timer.start(frame, 60);
    }

    pub(crate) fn hash_allow_win_tags(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.allow_win_tags != 0 || self.allow_win_timer != CdTimer::default() {
            b"house-allow-win-tags-v1".hash(hasher);
            self.allow_win_tags.hash(hasher);
            self.allow_win_timer.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn allow_win_tag_state(&self) -> (i32, CdTimer) {
        (self.allow_win_tags, self.allow_win_timer)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn supply_allow_win_tag_state(&mut self, count: i32, timer: CdTimer) {
        self.allow_win_tags = count;
        self.allow_win_timer = timer;
    }

    /// Bind the actual constructor's numeric identity and one Scenario draw.
    /// Original4F634F uses RandomRanged450..1800, then ftol of its product
    /// with Rules+10A8 ([AI] AttackDelay). Only this owner stores the timer.
    pub(crate) fn bind_native_construction(
        &mut self,
        unique_id: i32,
        computer_difficulty: HouseDifficulty,
        frame: i32,
        raw_timer_draw: u32,
        attack_delay: f64,
    ) {
        use crate::util::native_x87::MaskedX87Chop53 as X;
        assert!(
            self.native_construction.is_none(),
            "House construction bound once"
        );
        let delay = X::ftol_i32_low_masked(X::mul(
            X::load_i32(raw_timer_draw as i32),
            X::load_f64(NativeF64Bits::from_bits(attack_delay.to_bits())),
        ));
        self.difficulty = computer_difficulty;
        self.native_construction = Some(NativeHouseConstruction {
            unique_id,
            attack_timer: CdTimer::started(frame, delay),
            initial_attack_delay: delay,
        });
    }

    pub fn native_unique_id(&self) -> Option<i32> {
        self.native_construction
            .map(|construction| construction.unique_id)
    }

    /// Apply the map-reader's native fields to their existing House/wallet
    /// owners. Dynamic TechLevel default comes from Scenario's mission counter.
    pub(crate) fn initialize_scenario_parameters(
        &mut self,
        read: crate::map::houses::ScenarioHouseParameters,
        campaign_player_difficulty: Option<HouseDifficulty>,
        general: Option<&crate::rules::ruleset::GeneralRules>,
    ) {
        self.tech_level = read.tech_level;
        self.scenario_parameters = HouseScenarioParameters {
            edge: read.edge,
            ratio_team_aircraft: read.ratio_team_aircraft,
            ratio_team_infantry: read.ratio_team_infantry,
            ratio_team_units: read.ratio_team_units,
        };
        self.economy.initialize_scenario_credits(
            read.credits,
            campaign_player_difficulty,
            general.map_or(0, |g| g.campaign_money_delta_easy),
            general.map_or(0, |g| g.campaign_money_delta_hard),
        );
    }

    pub const fn authored_edge(&self) -> i32 {
        self.scenario_parameters.edge
    }

    pub const fn scenario_team_ratios(&self) -> [i32; 3] {
        [
            self.scenario_parameters.ratio_team_aircraft,
            self.scenario_parameters.ratio_team_infantry,
            self.scenario_parameters.ratio_team_units,
        ]
    }

    /// Active Execute77/78/79 stores the full signed Action+90 at
    /// 6DF38E/6DF3B8/6DF3E2 (Steam gamemd). These are the
    /// existing ReadScenarioINI500B40 fields +5660/+5664/+5668, independent
    /// of the live AI-trigger selector's +565C ratio. No timer or RNG write.
    pub(crate) fn set_aircraft_team_ratio(&mut self, value: i32) {
        self.scenario_parameters.ratio_team_aircraft = value;
    }

    pub(crate) fn set_infantry_team_ratio(&mut self, value: i32) {
        self.scenario_parameters.ratio_team_infantry = value;
    }

    pub(crate) fn set_unit_team_ratio(&mut self, value: i32) {
        self.scenario_parameters.ratio_team_units = value;
    }

    pub(crate) fn hash_scenario_parameters(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.scenario_parameters != HouseScenarioParameters::default() {
            b"house-scenario-parameters-v1".hash(hasher);
            self.scenario_parameters.hash(hasher);
        }
        if self.economy.scenario_credits() != 0 {
            b"house-scenario-credits-v1".hash(hasher);
            self.economy.scenario_credits().hash(hasher);
        }
        if let Some(degrades) = self.ares_degrades {
            b"ares-house-degrades-v1".hash(hasher);
            degrades.hash(hasher);
        }
    }

    pub(crate) fn hash_native_construction(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if let Some(name) = &self.native_scenario_name {
            b"house-native-scenario-name-v1".hash(hasher);
            name.hash(hasher);
        }
        if let Some(construction) = self.native_construction {
            b"house-native-construction-v1".hash(hasher);
            construction.hash(hasher);
        }
    }

    pub fn native_attack_timer(&self) -> Option<(CdTimer, i32)> {
        self.native_construction
            .map(|construction| (construction.attack_timer, construction.initial_attack_delay))
    }

    /// The infantry self-heal count — `HouseClass+0x164`, the value
    /// `HasInfSelfHeal @ 0x0050D9C0` tests and `0x0070A534` draws the status
    /// pip from.
    pub fn self_heal_infantry(&self) -> i32 {
        self.self_heal_infantry
    }

    /// The unit self-heal count — `HouseClass+0x168`, the value
    /// `HasUnitSelfHeal @ 0x0050D9D0` tests and `0x0070A5A0` draws the status
    /// pip from.
    pub fn self_heal_units(&self) -> i32 {
        self.self_heal_units
    }

    /// `BuildingClass::OnConstructionComplete`'s grant
    /// (`0x00446382..0x004463B4`) and the arrival half of `ChangeOwner`
    /// (`0x00448B0A..`): a plain 32-bit add of the built type's
    /// `InfantryGainSelfHeal` / `UnitsGainSelfHeal`, with no clamp.
    pub fn grant_self_heal(&mut self, infantry: i32, units: i32) {
        self.self_heal_infantry = self.self_heal_infantry.wrapping_add(infantry);
        self.self_heal_units = self.self_heal_units.wrapping_add(units);
    }

    /// `BuildingClass::Limbo`'s share (`0x004459AE..0x004459CA`, unit arm at
    /// `0x004459E0`) and the departure half of `ChangeOwner`
    /// (`0x00448AFC..0x00448B04`, `0x00448B3E..0x00448B46`): subtract, then
    /// raise a negative count to zero.
    pub fn revoke_self_heal(&mut self, infantry: i32, units: i32) {
        self.self_heal_infantry = self.self_heal_infantry.wrapping_sub(infantry).max(0);
        self.self_heal_units = self.self_heal_units.wrapping_sub(units).max(0);
    }

    /// The cell the house's nuclear missile flies to (`HouseClass+0x5784`).
    pub fn nuke_target(&self) -> (u16, u16) {
        self.super_weapon_targets.nuke_target
    }

    /// `SuperClass::Launch 0x006CDDC4`: the MultiMissile arm's target.
    pub(crate) fn set_nuke_target(&mut self, cell: (u16, u16)) {
        self.super_weapon_targets.nuke_target = cell;
    }

    /// The cell the house's EMP cannons fire at (`HouseClass+0x5780`).
    pub fn emp_target(&self) -> (u16, u16) {
        self.super_weapon_targets.emp_target
    }

    /// SW_EMPulse::Activate (Ares 3.0 `100711C0`) and the EMP cannon's
    /// Missile hook (`10036570`, hook 0x44CCE7) aim the cannons at `cell`.
    pub(crate) fn aim_emp_cannons(&mut self, cell: (u16, u16)) {
        self.super_weapon_targets.emp_target = cell;
    }

    /// House+54EC, separate from the scripted offensive target cell.
    pub fn preferred_super_weapon_target_kind(&self) -> i32 {
        self.super_weapon_targets.preferred_kind
    }

    /// Execute35 at6DE1F1 stores the full signed dword without clamping,
    /// starting a timer, drawing RNG or changing an already launched Super.
    pub(crate) fn set_preferred_super_weapon_target_kind(&mut self, value: i32) {
        self.super_weapon_targets.preferred_kind = value;
    }

    /// House+54F0, shared by AI superweapon target consumers.
    pub fn preferred_super_weapon_target(&self) -> (u16, u16) {
        self.super_weapon_targets.preferred_target
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_preferred_super_weapon_target_for_test(&mut self, cell: (u16, u16)) {
        self.set_preferred_super_weapon_target(cell)
    }

    /// House50DA00, reached by TAction1356E43E0. The action rejects an
    /// empty waypoint; this owner stores its packed cell without map clamps.
    /// Identity/controls: tools/spatial_oracle/trigger_superweapon_state.meta.json.
    pub(crate) fn set_preferred_super_weapon_target(&mut self, cell: (u16, u16)) {
        self.super_weapon_targets.preferred_target = cell;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_preferred_super_weapon_target_for_test(&mut self) {
        self.clear_preferred_super_weapon_target()
    }

    /// House50DA10, reached by TAction1366E4440, copies the initialized
    /// empty cell A8EF98. No timer, RNG, object pointer or detach is involved.
    pub(crate) fn clear_preferred_super_weapon_target(&mut self) {
        self.super_weapon_targets.preferred_target = (0, 0);
    }

    /// The last super weapon alert's defence cell and frame (`+0x54F4`,
    /// `+0x54FC`).
    pub fn super_weapon_defense(&self) -> ((u16, u16), i32) {
        (
            self.super_weapon_targets.defense_cell,
            self.super_weapon_targets.defense_frame,
        )
    }

    /// Inputs for Ares `IsTargetConstraintsEligible`10032110: the house's
    /// chosen enemy (`+0x5600`) and its scripted offensive cell (`+0x54F0`).
    pub fn target_constraints_observations(
        &self,
    ) -> crate::rules::superweapon_targeting::HouseTargetingObservations {
        crate::rules::superweapon_targeting::HouseTargetingObservations {
            has_enemy: self.enemy_house.is_some(),
            offensive_cell: self.super_weapon_targets.preferred_target,
        }
    }

    /// The launch alert's stores (`0x004FB0BD`, `0x004FB0C9`), also made by
    /// House50DA20 from TAction1406E4460 with the current binary frame.
    pub(crate) fn alert_super_weapon_defense(&mut self, cell: (u16, u16), frame: i32) {
        self.super_weapon_targets.defense_cell = cell;
        self.super_weapon_targets.defense_frame = frame;
    }

    /// House50DA50, reached by TAction1416E44C0: clear the alert and restore
    /// its constructor frame (-100). Original Steam gamemd,
    /// instruction reading. Native also clears +54F8, which nothing in gamemd
    /// sets (see `superweapon::ai_fire`), so it stays zero here.
    pub(crate) fn clear_super_weapon_defense(&mut self) {
        self.super_weapon_targets.defense_cell = (0, 0);
        self.super_weapon_targets.defense_frame = -100;
    }

    /// Folded only off the constructor values, so houses that never saw a
    /// super weapon hash as earlier schemas did.
    pub(crate) fn hash_super_weapon_targets(&self, hasher: &mut impl std::hash::Hasher) {
        let cells = &self.super_weapon_targets;
        let default = HouseSuperWeaponTargets::default();
        if cells.nuke_target != default.nuke_target
            || cells.defense_cell != default.defense_cell
            || cells.defense_frame != default.defense_frame
        {
            std::hash::Hash::hash(b"house-super-weapon-cells-v1", hasher);
            // Preserve the original three-field fold for existing launches.
            std::hash::Hash::hash(&cells.nuke_target, hasher);
            std::hash::Hash::hash(&cells.defense_cell, hasher);
            std::hash::Hash::hash(&cells.defense_frame, hasher);
        }
        if cells.preferred_kind != default.preferred_kind {
            std::hash::Hash::hash(b"house-super-target-kind-v1", hasher);
            std::hash::Hash::hash(&cells.preferred_kind, hasher);
        }
        if cells.preferred_target != default.preferred_target {
            std::hash::Hash::hash(b"house-preferred-super-target-v377", hasher);
            std::hash::Hash::hash(&cells.preferred_target, hasher);
        }
        if cells.emp_target != default.emp_target {
            std::hash::Hash::hash(b"house-emp-target-v1", hasher);
            std::hash::Hash::hash(&cells.emp_target, hasher);
        }
    }
    /// The old House's notification before the arrival's Building ChangeOwner.
    pub(crate) fn notify_building_capture(&mut self) {
        self.building_capture_notified = true;
    }

    /// Retained input to original TEvent kind3, not current building ownership.
    pub fn building_capture_notified(&self) -> bool {
        self.building_capture_notified
    }

    /// The old owner records House+54E0 (`0x00448C70`).
    pub(crate) fn record_lost_building(&mut self, building: u64) {
        self.lost_building = Some(building);
    }

    /// House+54E0 is forgotten if it names `building`: the new owner's clear
    /// in `BuildingClass::ChangeOwner` (`0x00448C8C`) and
    /// `HouseClass::PointerExpired` (`0x004FB9BB`). Answers whether it did.
    pub(crate) fn forget_lost_building(&mut self, building: u64) -> bool {
        let named = self.lost_building == Some(building);
        if named {
            self.lost_building = None;
        }
        named
    }

    /// House+54E0, read by a computer engineer's Greatest_Threat.
    pub(crate) fn lost_building(&self) -> Option<u64> {
        self.lost_building
    }

    /// The module `BuildTimeMultiplier` a build's time is scaled by, raw
    /// `fixed` (Q16.16): 1.0 without one.
    pub fn module_build_time_factor(&self) -> i64 {
        self.module_build_time.unwrap_or(1 << 16)
    }

    /// Sets the composed module `BuildTimeMultiplier`: only the modifier
    /// owner writes it.
    pub(crate) fn set_module_build_time(&mut self, factor: Option<i64>) {
        self.module_build_time = factor;
    }

    /// Shared House+1FC writer. Constructor4F5746 requests the first tail;
    /// House4F927C/4F92ED consumes it before strips, hold/revoke50AF10 and
    /// grant50B1D0. Lifecycle/discovery and changed Super status reuse it.
    pub(crate) fn request_tech_recheck(&mut self) {
        self.tech_recheck = true;
    }

    pub fn take_tech_recheck(&mut self) -> bool {
        std::mem::take(&mut self.tech_recheck)
    }

    pub fn tech_recheck_pending(&self) -> bool {
        self.tech_recheck
    }

    /// `BuildingClass::Infiltrate`'s tech arm (`0x004573C6..0x004573EA`): the
    /// infiltrated BuildTech building's `AIBasePlanningSide=` names the side
    /// whose technology this house now has: 0 the Allies' (`+0x2BE`), 1 the
    /// Soviets' (`+0x2BD`), any other the third side's (`+0x2BC`). Every
    /// accepted infiltration then requests House+1FC, even if already gained.
    /// Native execution: tools/spy_infiltration_oracle.md.
    pub(crate) fn steal_tech(&mut self, planning_side: i32) {
        self.spy_gains.gain_lab(planning_side);
        self.request_tech_recheck();
    }

    /// The planning side of a lab determines which technology it grants.
    pub fn has_lab_technology(&self, side: i32) -> bool {
        let mut projected = self.spy_gains;
        projected.gain_lab(side);
        projected == self.spy_gains
    }

    /// `HouseClass::CanBuild`'s `RequiresStolen*Tech=` gates
    /// (`0x004F7976..0x004F79E2`): whether this house has stolen what
    /// `obj` requires.
    pub(crate) fn has_stolen_tech_for(&self, obj: &crate::rules::object_type::ObjectType) -> bool {
        self.spy_gains.meets(obj)
    }

    /// Project only the lab reward. No house state or tech notifications change.
    pub(crate) fn lab_completes_tech(
        &self,
        side: i32,
        product: &crate::rules::object_type::ObjectType,
    ) -> bool {
        let mut projected = self.spy_gains;
        projected.gain_lab(side);
        !self.spy_gains.meets(product) && projected.meets(product)
    }

    /// Infiltrate's factory arm on a `Factory=InfantryType` building
    /// (`0x0045751E..0x00457524`): this house's infantry start veteran from
    /// now on, then House+1FC requests the existing tech/sidebar pass.
    /// Native execution: tools/spy_infiltration_oracle.md.
    pub fn grant_veteran_infantry(&mut self) {
        self.spy_gains.veteran_infantry = true;
        self.request_tech_recheck();
    }

    /// Infiltrate's factory arm on a `Factory=UnitType` building
    /// (`0x004574BD..0x004574C3`): this house's vehicles (and undeploying
    /// buildings) start veteran from now on, then House+1FC requests the
    /// existing tech/sidebar pass. Native execution: tools/spy_infiltration_oracle.md.
    pub fn grant_veteran_units(&mut self) {
        self.spy_gains.veteran_units = true;
        self.request_tech_recheck();
    }

    /// The veterancy arms of Ares' infiltration (`10012000`): set each
    /// granted byte, then House+1FC once any was. Answers whether any was.
    pub(crate) fn grant_ares_spy_veterancy(&mut self, gains: AresSpyVeterancy) -> bool {
        let gains_any = gains != AresSpyVeterancy::default();
        let spy = &mut self.spy_gains;
        spy.veteran_infantry |= gains.infantry;
        spy.veteran_units |= gains.units;
        spy.naval_veterancy |= gains.naval;
        spy.aircraft_veterancy |= gains.aircraft;
        spy.building_veterancy |= gains.buildings;
        if gains_any {
            self.request_tech_recheck();
        }
        gains_any
    }

    /// Ares HouseExt `+0x48`, read by the Unit constructor and InitFromType
    /// hooks (`0x00735678`, `0x0074689B`) and `CameoIsElite @ 1003D800`.
    pub fn naval_veterancy(&self) -> bool {
        self.spy_gains.naval_veterancy
    }

    /// Ares HouseExt `+0x49`, read by `AircraftClass_Init_Academy`
    /// (`0x00413FD2`) and `CameoIsElite`.
    pub fn aircraft_veterancy(&self) -> bool {
        self.spy_gains.aircraft_veterancy
    }

    /// Ares HouseExt `+0x4A`, read by `BuildingClass_Init_Academy`
    /// (`0x00442D1B`) and `CameoIsElite`.
    pub fn building_veterancy(&self) -> bool {
        self.spy_gains.building_veterancy
    }

    /// House `+0x2BF`, read by `InfantryClass::InitFromType` (`0x00517D2A`).
    pub fn veteran_infantry(&self) -> bool {
        self.spy_gains.veteran_infantry
    }

    /// House `+0x2C0`, read by the Unit constructor and InitFromType
    /// (`0x00735647`, `0x0074686A`) and `BuildingClass::Init_Managers`
    /// (`0x00442CE0`).
    pub fn veteran_units(&self) -> bool {
        self.spy_gains.veteran_units
    }

    /// `HouseClass::RobotTanksBackOnline @ 0x0050E010`'s increment; returns
    /// the new count.
    pub(crate) fn gain_powered_center(&mut self) -> i32 {
        self.powered_unit_centers = self.powered_unit_centers.wrapping_add(1);
        self.powered_unit_centers
    }

    /// The decrement of `LostPoweredCenter @ 0x0050E0E0` and of
    /// Removed_From_Game's copy of it; returns the new count.
    pub(crate) fn lose_powered_center(&mut self) -> i32 {
        self.powered_unit_centers = self.powered_unit_centers.wrapping_sub(1);
        self.powered_unit_centers
    }

    /// `HouseClass @ 0x0050E1B0`: a signed count above zero. Its UnitType
    /// argument is unread (`RET 4`).
    pub(crate) fn has_powered_center(&self) -> bool {
        self.powered_unit_centers > 0
    }

    /// Folded only while nonzero, so a house without a powering building
    /// hashes as earlier schemas did.
    pub(crate) fn hash_powered_unit_centers(&self, hasher: &mut impl std::hash::Hasher) {
        if self.powered_unit_centers != 0 {
            std::hash::Hash::hash(b"house-powered-unit-centers-v1", hasher);
            std::hash::Hash::hash(&self.powered_unit_centers, hasher);
        }
    }

    /// Folded only once a spy has taken something, so other houses hash as
    /// earlier schemas did.
    pub(crate) fn hash_spy_gains(&self, hasher: &mut impl std::hash::Hasher) {
        if self.spy_gains != SpyGains::default() {
            std::hash::Hash::hash(b"house-spy-gains-v1", hasher);
            std::hash::Hash::hash(&self.spy_gains, hasher);
        }
        // The other veterancy grant a house holds, folded while it has one.
        if !self.ares_academies.is_empty() {
            std::hash::Hash::hash(b"ares-house-academies-v1", hasher);
            std::hash::Hash::hash(&self.ares_academies, hasher);
        }
        // The technology a house took at its grinders, folded while it has any.
        if !self.ares_reverse_engineered.is_empty() {
            std::hash::Hash::hash(b"ares-house-reverse-engineered-v1", hasher);
            std::hash::Hash::hash(&self.ares_reverse_engineered, hasher);
        }
        // The technology bits its spies stole, folded once it has any.
        if self.ares_stolen_tech != 0 {
            std::hash::Hash::hash(b"ares-house-stolen-tech-v1", hasher);
            std::hash::Hash::hash(&self.ares_stolen_tech, hasher);
        }
    }

    /// The StolenTech arm of Ares' infiltration (`10012000`): OR the
    /// building type's `SpyEffect.StolenTechIndex` bits into HouseExt
    /// `+0x40`, then set House+1FC.
    pub(crate) fn steal_ares_tech(&mut self, bits: u32) {
        self.ares_stolen_tech |= bits;
        self.request_tech_recheck();
    }

    /// Whether this house holds every StolenTech bit of `required`
    /// (`Prerequisite.StolenTechs`); an empty set is met (`10021FF0`).
    pub(crate) fn has_ares_stolen_techs(&self, required: u32) -> bool {
        self.ares_stolen_tech & required == required
    }

    /// The list half of `HouseExt::ExtData::ReverseEngineer` (`10022360`):
    /// append `reversed` unless it is listed (AresMap find-or-insert
    /// `10020250`). Answers whether it was appended.
    pub(crate) fn record_ares_reverse_engineered(
        &mut self,
        reversed: &crate::rules::superweapon_type::TechnoTypeReference,
    ) -> bool {
        if self.ares_reverse_engineered.contains(reversed) {
            return false;
        }
        self.ares_reverse_engineered.push(reversed.clone());
        true
    }

    /// Whether this house reverse engineered the type `id` of `category`
    /// (HouseExt `+0x34`), as RequirementsMet (`10021FF0`) and trigger event
    /// 78 ask. Both sides hold the Rules registry's stored IDs.
    pub(crate) fn has_ares_reverse_engineered(
        &self,
        category: crate::rules::object_type::ObjectCategory,
        id: &str,
    ) -> bool {
        self.ares_reverse_engineered
            .iter()
            .any(|kind| kind.category == category && kind.id == id)
    }

    /// `SpyEffect.UndoReverseEngineer` (`BuildingExt::ExtData::InfiltratedBy
    /// @ 10012000`): empty the list, then set House+1FC.
    pub(crate) fn undo_ares_reverse_engineering(&mut self) {
        self.ares_reverse_engineered.clear();
        self.request_tech_recheck();
    }

    /// `HouseExt::ExtData::UpdateAcademy` (`10022760`): append an academy
    /// not yet listed, or remove a listed one; anything else is a no-op.
    pub(crate) fn update_ares_academy(&mut self, building: u64, added: bool) {
        let listed = self.ares_academies.iter().position(|&id| id == building);
        match (added, listed) {
            (true, None) => self.ares_academies.push(building),
            (false, Some(index)) => {
                self.ares_academies.remove(index);
            }
            _ => {}
        }
    }

    /// Ares HouseExt Academies, which `ApplyAcademy` (`10020750`) walks.
    pub(crate) fn ares_academies(&self) -> &[u64] {
        &self.ares_academies
    }

    /// Ares HouseExt SWLastIndex, -1 when no Super set it.
    pub(crate) fn ares_last_super(&self) -> i32 {
        self.ares_last_super
    }

    /// The common Launch's write (10032F99): the House remembers the Super
    /// it launched last.
    pub(crate) fn remember_ares_last_super(&mut self, index: i32) {
        self.ares_last_super = index;
    }

    /// `HouseExt::LoadFromINI @ 10021A70`: the House section's `Degrades=`
    /// through Ares' `Nullable<bool>` reader (`1000E9B0`).
    pub(crate) fn read_ares_degrades(&mut self, section: &crate::rules::ini_parser::IniSection) {
        self.ares_degrades = section.read_ares_nullable_bool("Degrades", self.ares_degrades);
    }

    /// Whether low power degrades this House's buildings (`100247A0`): the
    /// country's `Degrades=` when set, else not `MultiplayPassive`; the
    /// House's own map value, when set, overrides both.
    pub(crate) fn ares_degrades(&self, country_degrades: Option<bool>) -> bool {
        self.ares_degrades
            .or(country_degrades)
            .unwrap_or(!self.multiplay_passive)
    }

    /// Folded only once a launch set it, so other houses hash as earlier
    /// schemas did.
    pub(crate) fn hash_ares_last_super(&self, hasher: &mut impl std::hash::Hasher) {
        if self.ares_last_super != no_super_index() {
            std::hash::Hash::hash(b"ares-house-last-super-v1", hasher);
            std::hash::Hash::hash(&self.ares_last_super, hasher);
        }
    }

    /// Folded only while set, so a house that never lost a building hashes as
    /// earlier schemas did.
    pub(crate) fn hash_lost_building(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(building) = self.lost_building {
            std::hash::Hash::hash(b"house-lost-building-v1", hasher);
            std::hash::Hash::hash(&building, hasher);
        }
    }

    pub(crate) fn notify_discovered_by_current_house(&mut self) {
        self.discovered_by_current_house = true;
    }

    pub fn discovered_by_current_house(&self) -> bool {
        self.discovered_by_current_house
    }

    pub(crate) fn hash_event_notifications(&self, hasher: &mut impl std::hash::Hasher) {
        if self.building_capture_notified {
            std::hash::Hash::hash(b"house-building-capture-notification-v1", hasher);
            std::hash::Hash::hash(&self.building_capture_notified, hasher);
        }
        if self.last_built_types != LastBuiltTypes::default() {
            std::hash::Hash::hash(b"house-last-built-types-v1", hasher);
            std::hash::Hash::hash(&self.last_built_types, hasher);
        }
    }

    /// A frame needs the commander seat and house rules. The enemy
    /// observations and threat plane stay with the live simulation.
    pub(crate) fn presentation_copy(&mut self) -> Self {
        let grid = std::mem::replace(
            &mut self.spatial_threat,
            crate::sim::house_threat::HouseSpatialThreat::none(),
        );
        let memory = self
            .vera_commander_mut()
            .map(|ai| std::mem::take(&mut ai.memory));
        let copy = self.clone();
        if let Some(memory) = memory {
            self.vera_commander_mut().expect("same commander").memory = memory;
        }
        self.spatial_threat = grid;
        copy
    }

    pub(crate) fn configure_spatial_threat_grid(&mut self, grid: crate::map::cell_index::CellGrid) {
        self.spatial_threat.configure(grid);
        self.spatial_threat_generation = self.spatial_threat_generation.wrapping_add(1);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spatial_threat_values_for_test(&self) -> &[i32] {
        self.spatial_threat_values()
    }

    pub fn spatial_threat_values(&self) -> &[i32] {
        self.spatial_threat.values()
    }

    pub(crate) fn spatial_threat_at(&self, cell: (i16, i16)) -> Result<i32, String> {
        self.spatial_threat.at(cell)
    }

    /// EstimateZoneThreat585F40 level1 reads House+57E4 by ZoneRecord+20.
    pub(crate) fn spatial_threat_at_padded_index(&self, index: i32) -> Result<i32, String> {
        self.spatial_threat.at_padded_index(index)
    }

    /// Monotonic counter bumped on every `spatial_threat` mutation on this
    /// House (transient, never saved or hashed).
    #[inline]
    pub(crate) fn spatial_threat_generation(&self) -> u64 {
        self.spatial_threat_generation
    }

    /// `ares` is the caller's `rules.ares_form()`, for the index the writers
    /// take (`HouseSpatialThreat::caller_index`). An off-grid kernel is
    /// skipped ([`crate::sim::house_threat::HouseSpatialThreat`]'s `adjust`).
    pub fn adjust_spatial_threat(&mut self, cell: (i16, i16), delta: i32, ares: bool) {
        self.spatial_threat.adjust(cell, delta, ares);
        self.spatial_threat_generation = self.spatial_threat_generation.wrapping_add(1);
    }

    /// [`Self::adjust_spatial_threat`] with the per-cell kernel shared across
    /// all receiver Houses of one publication.
    pub(crate) fn adjust_spatial_threat_with_kernel(
        &mut self,
        kernel: &crate::sim::house_threat::ThreatAdjustKernel,
    ) {
        self.spatial_threat.apply_kernel(kernel);
        self.spatial_threat_generation = self.spatial_threat_generation.wrapping_add(1);
    }

    pub fn clear_spatial_threat(&mut self) {
        self.spatial_threat.clear();
        self.spatial_threat_generation = self.spatial_threat_generation.wrapping_add(1);
    }
    /// The HouseType this House was made from (HouseClass `+0x34`): its
    /// `Country=`, else its own name, which a map House shares with its type.
    pub fn house_type_id(&self) -> InternedId {
        self.country.unwrap_or(self.name)
    }

    /// Take the `Cost*Mult=` and `Speed*Mult=` of the House's type from
    /// `rules` ([`CountryCostMults`]); the scenario's House creation calls it
    /// once.
    pub fn project_country_mults(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) {
        let house_type = interner.resolve(self.house_type_id());
        self.country_cost_mults = CountryCostMults(rules.country_cost_mults(house_type));
        self.country_speed_mults = CountrySpeedMults(rules.country_speed_mults(house_type));
    }

    /// `HouseClass::GetSpeedBonus @ 0x0050C050`: the HouseType's float for
    /// the type's WhatAmI (AircraftType `+0x130`, InfantryType `+0x128`,
    /// UnitType `+0x12C`), 1.0 for any other type.
    pub(crate) fn speed_bonus(
        &self,
        category: crate::rules::object_type::ObjectCategory,
    ) -> NativeF32Bits {
        use crate::rules::object_type::ObjectCategory;
        let [infantry, units, aircraft] = self.country_speed_mults.0;
        match category {
            ObjectCategory::Infantry => infantry,
            ObjectCategory::Vehicle => units,
            ObjectCategory::Aircraft => aircraft,
            ObjectCategory::Building => NativeF32Bits::ONE,
        }
    }

    /// HouseClass::SetDifficulty4F6EC0 stores the literal row index and nine
    /// scalar doubles. Groundspeed/Airspeed/BuildTime multiply the row by
    /// GameSpeedBias first; nonzero GameMode additionally multiplies all seven
    /// biases by their HouseType scalar. Both delays copy the row. The native
    /// PC53/chop operation order is retained by the shared arithmetic owner;
    /// tools/spatial_oracle/house_difficulty executes these original stores.
    /// TeamTimer restarts at frame for TeamDelays[d] plus the house's
    /// [`Self::team_phase`], wrapping (`0x004F7102..0x004F712D`).
    pub(crate) fn set_difficulty(
        &mut self,
        difficulty: HouseDifficulty,
        general: &crate::rules::ruleset::GeneralRules,
        country: crate::rules::ruleset::CountryDifficultyBiases,
        policy: RulePolicy,
        array_index: i32,
        frame: i32,
    ) {
        self.write_difficulty_row(difficulty, general, country, policy);
        let team_delay = self
            .difficulty_value(&general.team_delays)
            .wrapping_add(Self::team_phase(general, array_index));
        self.team_creation.restart(frame, team_delay);
    }

    /// Writes the selected row's enum, multipliers and delays. The caller owns
    /// the team timer: the launch path restarts it from the row, a live switch
    /// keeps its current deadline.
    fn write_difficulty_row(
        &mut self,
        difficulty: HouseDifficulty,
        general: &crate::rules::ruleset::GeneralRules,
        country: crate::rules::ruleset::CountryDifficultyBiases,
        policy: RulePolicy,
    ) {
        self.difficulty = difficulty;
        let row = general.difficulty_rows[difficulty.table_index()];
        self.set_difficulty_multipliers(difficulty, general, country, policy);
        self.difficulty_biases.repair_delay = NativeF64Bits::from_bits(row.repair_delay.to_bits());
        self.difficulty_biases.build_delay = NativeF64Bits::from_bits(row.build_delay.to_bits());
    }

    /// Reapplies a difficulty chosen while the match is running. The team timer
    /// keeps its current deadline: restarting it would push the next team out by
    /// the new row's full delay, which a downgrade must not do. Later restarts
    /// read the new row. A VERA profile also takes its own `RepairDelay=` for
    /// the new row, as [`Self::play_ai_profile`] installs it at launch, and a
    /// bot seat's house keeps the player's `[Normal]` row. Leaving
    /// Hard drops the Brutal VERA commander, a Hard-only seat; returning to Hard
    /// does not reseat it, because the seat's previous team AI is not retained.
    pub(crate) fn set_difficulty_live(
        &mut self,
        difficulty: HouseDifficulty,
        rules: &crate::rules::ruleset::RuleSet,
        country: crate::rules::ruleset::CountryDifficultyBiases,
        policy: RulePolicy,
    ) {
        self.write_difficulty_row(difficulty, &rules.general, country, policy);
        if self.bot_uses_player_economy(policy) {
            self.play_player_difficulty_row(&rules.general, country, policy);
        } else if self.ai_profile != crate::rules::vera_ai::AiProfile::Original {
            let ai = self.ai_rules(rules);
            if let Some(&delay) = ai
                .vera_repair_delay()
                .and_then(|delays| delays.get(self.difficulty.table_index()))
            {
                self.difficulty_biases.repair_delay = NativeF64Bits::from_bits(delay.to_bits());
            }
        }
        if difficulty != HouseDifficulty::Hard {
            self.keep_team_ai();
        }
    }

    /// [`Self::set_difficulty`], as the scenario's House creation calls it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_difficulty_from_rules_for_test(
        &mut self,
        difficulty: HouseDifficulty,
        general: &crate::rules::ruleset::GeneralRules,
        country: crate::rules::ruleset::CountryDifficultyBiases,
        policy: RulePolicy,
        array_index: i32,
        frame: i32,
    ) {
        self.set_difficulty(difficulty, general, country, policy, array_index, frame);
    }

    /// The row a human plays (`ScenarioClass::Create_Houses` passes every
    /// human with difficulty 1, `0x00688132`): the seven multipliers and both
    /// delays of `[Normal]`. The difficulty enum, and the AI tables and team
    /// timer it indexes, stay as selected.
    pub(crate) fn play_player_difficulty_row(
        &mut self,
        general: &crate::rules::ruleset::GeneralRules,
        country: crate::rules::ruleset::CountryDifficultyBiases,
        policy: RulePolicy,
    ) {
        let row = general.difficulty_rows[HouseDifficulty::Normal.table_index()];
        self.set_difficulty_multipliers(HouseDifficulty::Normal, general, country, policy);
        self.difficulty_biases.repair_delay = NativeF64Bits::from_bits(row.repair_delay.to_bits());
        self.difficulty_biases.build_delay = NativeF64Bits::from_bits(row.build_delay.to_bits());
    }

    /// The seven gameplay multipliers. AI decision timers use the selected
    /// opponent difficulty independently of the row its units play with.
    pub(crate) fn set_difficulty_multipliers(
        &mut self,
        difficulty: HouseDifficulty,
        general: &crate::rules::ruleset::GeneralRules,
        country: crate::rules::ruleset::CountryDifficultyBiases,
        policy: RulePolicy,
    ) {
        use crate::util::native_x87::MaskedX87Chop53 as X;
        let row = general.difficulty_rows[difficulty.table_index()];
        let bits = |value: f64| NativeF64Bits::from_bits(value.to_bits());
        let bias = bits(general.game_speed_bias);
        let fold = |value: f64, speed_scaled: bool, country: NativeF64Bits| {
            let mut value = X::load_f64(bits(value));
            if speed_scaled {
                value = X::mul(value, X::load_f64(bias));
            }
            if policy.uses_country_difficulty_biases() {
                value = X::mul(value, X::load_f64(country));
            }
            X::store_f64_masked_chop(value)
        };
        self.difficulty_biases = HouseDifficultyBiases {
            firepower: fold(row.firepower, false, country.firepower),
            ground_speed: fold(row.ground_speed, true, country.ground_speed),
            air_speed: fold(row.air_speed, true, country.air_speed),
            armor: fold(row.armor, false, country.armor),
            rof: fold(row.rof, false, country.rof),
            cost: fold(row.cost, false, country.cost),
            build_time: fold(row.build_time, true, country.build_time),
            ..self.difficulty_biases
        };
    }

    /// `HouseClass::SetDifficulty`'s phase on the first team check: one
    /// 175-frame slot per house index (`0x004F7102..0x004F711B`), so a retail
    /// eight-seat game's computers do not all restart on one frame. VERA
    /// `[General] AIMassTeamPhase=` wraps it over those same eight slots
    /// (`HouseIndex % 8`): a 120-slot map would otherwise make house 119 wait
    /// 175 * 119 frames (~23 minutes at 15 frames/second) for its first team.
    fn team_phase(general: &crate::rules::ruleset::GeneralRules, array_index: i32) -> i32 {
        let seat = if general.ai_mass_team_phase {
            array_index.rem_euclid(8)
        } else {
            array_index
        };
        seat.wrapping_mul(175)
    }

    /// The house's ROF multiplier (`HouseClass+0x1A8`).
    pub(crate) const fn rof_bias(&self) -> NativeF64Bits {
        self.difficulty_biases.rof
    }

    /// The one House+188 Firepower input shared by actual FireAt6FE33D and
    /// EstimateDamage6FDBCD. Country/difficulty folding happens only above.
    pub(crate) const fn firepower_bias(&self) -> NativeF64Bits {
        self.difficulty_biases.firepower
    }

    /// House+1C0; the computer auto-repair owner scales this retained double
    /// to its Scenario ranged-draw bounds (450759).
    pub fn repair_delay(&self) -> f64 {
        f64::from_bits(self.difficulty_biases.repair_delay.bits())
    }

    /// ROF and RepairDelay retain their established hash positions. Fold the
    /// other stored native biases only off their constructor values.
    pub(crate) fn hash_difficulty_biases(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        let bias = self.difficulty_biases;
        let rest = [
            bias.firepower,
            bias.ground_speed,
            bias.air_speed,
            bias.armor,
            bias.cost,
            bias.build_time,
            bias.build_delay,
        ];
        if rest
            != [
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::ONE,
                NativeF64Bits::from_bits(0),
            ]
        {
            b"house-difficulty-biases-v1".hash(hasher);
            for value in rest {
                value.bits().hash(hasher);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_repair_delay_for_test(&mut self, delay: f64) {
        self.difficulty_biases.repair_delay = NativeF64Bits::from_bits(delay.to_bits());
    }

    /// Immutable native scalar order: Firepower/Groundspeed/Airspeed/Armor/
    /// ROF/Cost/BuildTime/RepairDelay/BuildDelay. Used by startup receipts.
    pub fn scalar_difficulty_biases(&self) -> [NativeF64Bits; 9] {
        let b = self.difficulty_biases;
        [
            b.firepower,
            b.ground_speed,
            b.air_speed,
            b.armor,
            b.rof,
            b.cost,
            b.build_time,
            b.repair_delay,
            b.build_delay,
        ]
    }

    /// The house's entry of a per-difficulty Rules vector, indexed by
    /// `+0x184` (hardest first). Native reads past a short vector's end;
    /// VERA reads 0 there (retail vectors hold three entries).
    pub fn difficulty_value(&self, values: &[i32]) -> i32 {
        values
            .get(self.difficulty.table_index())
            .copied()
            .unwrap_or(0)
    }

    /// `Execute_DoList 0x0064C4FB..0x0064C50D` admits a registered House
    /// when either IsHuman or PlayerControl is set, in every session mode.
    pub const fn event_dispatch_eligible(&self) -> bool {
        self.is_human || self.player_control
    }

    /// Native mode-aware House-control predicate shared by successful Building
    /// Unlimbo BasePlan satisfaction and the early House-update activation.
    /// `HouseClass::IsControlledByHuman @ 0x0050B730` supplies the former;
    /// `HouseClass__Update @ 0x004F8440` inlines the same branch shape.
    pub const fn is_controlled_by_human(&self, policy: RulePolicy) -> bool {
        self.is_human || (policy.counts_player_control_as_human() && self.player_control)
    }

    /// The cell the house bases itself around: the alternate base centre
    /// (`+0x5494`) unless it is the empty cell `(0, 0)` (`0xA8EF98`, zeroed
    /// by its static initializer `0x004F50A0`), else the primary (`+0x5490`,
    /// `(0, 0)` while unset); `(0, 0)` is none.
    pub fn base_origin(&self) -> (u16, u16) {
        if self.alternate_base_center != (0, 0) {
            self.alternate_base_center
        } else {
            self.base_center.unwrap_or((0, 0))
        }
    }

    /// `HouseClass::Update 0x004F9302..0x004F9338`: the auto-repair latch
    /// releases once its timer has expired.
    pub(crate) fn release_repair_latch(&mut self, frame: u32) {
        if self.repair_start_latch && self.repair_latch_timer.expired(frame as i32) {
            self.repair_start_latch = false;
        }
    }

    /// Read-only snapshot of the four independent activation bytes. HouseState
    /// owns all runtime writes; consumers cannot replace the retained block.
    pub const fn ai_activation(&self) -> HouseAiActivationLatches {
        self.ai_activation
    }

    /// Active TAction74/75 stores only House+1F2 at6DF2FA/6DF339.
    /// The House team timer, selector RNG and existing Teams remain with
    /// ai_team_creation. Steam gamemd; trigger_action_values --ai-activation.
    pub(crate) fn set_ai_triggers_active(&mut self, active: bool) {
        self.ai_activation.ai_triggers_active = active;
    }

    /// Execute30 at 0x006DE206 tests Action+0x90's low byte, then writes 1/0 to
    /// House+0x1F3. Production/autocreate/AI-trigger latches stay independent.
    pub(crate) fn set_auto_base_building_from_trigger(&mut self, value: i32) -> bool {
        let enabled = value as u8 != 0;
        self.ai_activation.auto_base_building = enabled;
        enabled
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ai_activation_for_test(&mut self, latches: HouseAiActivationLatches) {
        self.ai_activation = latches;
    }

    /// Co-enable the three successful AI base-unit deploy latches.
    ///
    /// gamemd-derived: `UnitClass__Deploy @ 0x007393C0` writes Production at
    /// `0x007398FF`, AITriggersActive at `0x0073990C`, then AutoBaseBuilding at
    /// `0x00739919`, with no branch or call between the stores.
    pub(crate) fn enable_ai_deploy_latches(&mut self) {
        self.ai_activation.production = true;
        self.ai_activation.ai_triggers_active = true;
        self.ai_activation.auto_base_building = true;
    }

    /// Action3 ->6E45E0 writes only House+1EE; it does not enable either
    /// AutocreateAllowed/AITriggersActive/AutoBaseBuilding sibling latch.
    pub(crate) fn enable_scripted_production(&mut self) {
        self.ai_activation.production = true;
    }

    /// Execute13 6DEB18 -> shared House selector6E45E0 ->6DEB41 writes
    /// only House+1EF=1 (Steam gamemd). This neither
    /// co-enables the other activation bytes nor immediately creates a team.
    pub(crate) fn enable_scripted_autocreate(&mut self) {
        self.ai_activation.autocreate_allowed = true;
    }

    /// Run the early `HouseClass__Update` AI-activation transition.
    ///
    /// gamemd-derived: `HouseClass__Update @ 0x004F8440`, block
    /// `0x004F8564..0x004F85B7`, rejects the mode-aware controlled House,
    /// accepts any nonzero AutoBaseBuilding or signed `CurrentIQ >=
    /// Rules+0x143C`, then writes AutoBaseBuilding, Production, and
    /// AutocreateAllowed in that order without touching AITriggersActive.
    pub(crate) fn update_ai_activation(&mut self, policy: RulePolicy, iq_production: i32) {
        if self.is_controlled_by_human(policy)
            || (!self.ai_activation.auto_base_building && self.current_iq < iq_production)
        {
            return;
        }
        self.ai_activation.auto_base_building = true;
        self.ai_activation.production = true;
        self.ai_activation.autocreate_allowed = true;
    }

    pub const fn is_to_die(&self) -> bool {
        self.to_die
    }

    /// Original4FC980: idempotent current-flag return, no RNG or outcome.
    /// Repeated calls preserve the existing shared timer's anchor/duration.
    pub(crate) fn flag_to_die(&mut self, frame: i32) -> bool {
        if !self.has_won && !self.to_die && !self.has_lost {
            self.to_die = true;
            self.allow_win_timer.start(frame, 0);
        }
        self.to_die
    }

    /// Update4F87C2..4F87FA clears the latch before the shared Blowup_All
    /// receiver. Other+298 writers may have postponed the originally zero timer.
    pub(crate) fn take_due_to_die(&mut self, frame: i32) -> bool {
        if self.to_die && self.allow_win_timer.expired(frame) {
            self.to_die = false;
            true
        } else {
            false
        }
    }

    pub const fn has_won(&self) -> bool {
        self.has_won
    }

    pub const fn has_lost(&self) -> bool {
        self.has_lost
    }

    pub const fn outcome(&self) -> Option<HouseOutcomeState> {
        let kind = if self.has_won {
            HouseOutcomeKind::Victory
        } else if self.has_lost {
            HouseOutcomeKind::Defeat
        } else {
            return None;
        };
        Some(HouseOutcomeState { kind })
    }

    /// Read the sole House+298 countdown in the native signed frame domain.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn outcome_timer(&self) -> CdTimer {
        self.allow_win_timer
    }

    /// Remaining frames on the House+298 AllowWin countdown for the
    /// StandardPlayer own-house projection: -1 when no outcome is accepted
    /// (both stored result flags false) or the timer is paused/stopped;
    /// otherwise the signed frame-domain frames left, clamped at zero.
    pub fn outcome_timer_left(&self, current_frame: i32) -> i32 {
        if self.outcome().is_none() {
            return -1;
        }
        let timer = self.allow_win_timer;
        if timer.start_frame() == crate::sim::timer::PAUSED_START_FRAME {
            return -1;
        }
        timer.remaining(current_frame).max(0)
    }

    /// Numeric state block4FC9EE..4FCA59. The complete Flag_To_Win port
    /// (including input/audio effects) belongs to world::house_defeat.
    /// Pending Flag_To_Die+1F6 blocks victory at4FCA04.
    pub fn accept_win_result(&mut self, frame: i32, savour_frames: i32, skip_timer: bool) -> bool {
        if self.has_won || self.to_die || self.has_lost {
            return false;
        }
        self.has_won = true;
        if !skip_timer {
            self.allow_win_timer.start(frame, savour_frames);
        }
        true
    }

    /// Numeric state block4FCBDE..4FCC42: clear Win before ToDie/Lost tests,
    /// then accept/re-arm only once. Actions68 preserve the existing timer.
    pub(crate) fn accept_lose_result(
        &mut self,
        frame: i32,
        savour_frames: i32,
        skip_timer: bool,
    ) -> bool {
        self.has_won = false;
        if self.to_die || self.has_lost {
            return false;
        }
        self.has_lost = true;
        if !skip_timer {
            self.allow_win_timer.start(frame, savour_frames);
        }
        true
    }

    ///69/4FCDDC resumes+298 only when its native anchor is -1.
    pub(crate) fn resume_result_timer(&mut self, frame: i32) {
        self.allow_win_timer.resume(frame);
    }

    /// HouseClass::Update4F85BE/4F86FE admits the whole-Vox wait on
    /// exact zero of+298. The victory arm at 4F85FF/4F8605 compares
    /// the AllowWin count at +27C signed when the policy requires it.
    pub(crate) fn pending_outcome(
        &self,
        frame: i32,
        policy: RulePolicy,
    ) -> Option<HouseOutcomeKind> {
        let kind = self.outcome()?.kind;
        (self.allow_win_timer.expired(frame)
            && (kind == HouseOutcomeKind::Defeat
                || !policy.victory_requires_cleared_allow_win_tags()
                || self.allow_win_tags <= 0))
            .then_some(kind)
    }

    /// House4F8657 clears Won only after the Vox wait. The defeat path
    /// 4F8780..4F87BB deliberately retains Lost; neither owns session flags.
    pub(crate) fn complete_outcome(&mut self, kind: HouseOutcomeKind) {
        if kind == HouseOutcomeKind::Victory {
            self.has_won = false;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn supply_result_flags_for_test(&mut self, won: bool, lost: bool, timer: CdTimer) {
        self.has_won = won;
        self.has_lost = lost;
        self.allow_win_timer = timer;
    }

    /// Fixture write of the retained super-weapon targeting/alert block.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_super_weapon_targets_for_test(
        &mut self,
        nuke: (u16, u16),
        emp: (u16, u16),
        preferred: (u16, u16),
        preferred_kind: i32,
        defense: (u16, u16),
        defense_frame: i32,
    ) {
        self.super_weapon_targets = HouseSuperWeaponTargets {
            nuke_target: nuke,
            emp_target: emp,
            preferred_target: preferred,
            preferred_kind,
            defense_cell: defense,
            defense_frame,
        };
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_left_game_for_test(&mut self) {
        self.mark_left_game();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn flag_to_die_for_test(&mut self, frame: i32) -> bool {
        self.flag_to_die(frame)
    }

    pub fn new(
        name: InternedId,
        side_index: impl Into<i32>,
        country: Option<InternedId>,
        is_human: bool,
        credits: i32,
        tech_level: i32,
    ) -> Self {
        Self {
            name,
            native_scenario_name: None,
            ui_name: HouseUiName::TypeName,
            left_game: false,
            native_construction: None,
            scenario_parameters: HouseScenarioParameters::default(),
            initial_techno_records: Vec::new(),
            side_index: side_index.into(),
            country,
            permanent_factory_plans: Vec::new(),
            is_human,
            player_control: is_human,
            difficulty: HouseDifficulty::Normal,
            difficulty_biases: HouseDifficultyBiases::default(),
            personality: None,
            ai_profile: crate::rules::vera_ai::AiProfile::Original,
            vera_commander: Default::default(),
            recorded_commander: None,
            recorded_holds: Vec::new(),
            legacy_crate_entry: false,
            bench_handicap: BenchHandicap::default(),
            bot_seat: false,
            multiplay_passive: false,
            retired_controller: Default::default(),
            retired_policy: Default::default(),
            country_cost_mults: CountryCostMults::default(),
            country_speed_mults: CountrySpeedMults::default(),
            is_defeated: false,
            to_die: false,
            civilians_evacuated: false,
            has_won: false,
            has_lost: false,
            allow_win_tags: 0,
            allow_win_timer: CdTimer::default(),
            map_is_clear: false,
            spy_sat_active: false,
            initial_sight_refresh_pending: true,
            tracking: Default::default(),
            tech_recheck: true,
            module_build_time: None,
            self_heal_infantry: 0,
            self_heal_units: 0,
            base_center: None,
            base_projection: crate::sim::world::HouseBaseState::default(),
            alternate_base_center: (0, 0),
            build_const_order: Vec::new(),
            base_plan: crate::sim::base_plan::BasePlanState::default(),
            base_plan_center: (0, 0),
            base_reservation: BaseReservationState::default(),
            tech_level,
            current_iq: 0,
            authored_iq: 0,
            grudge_scores: BTreeMap::new(),
            scouted_houses: BTreeSet::new(),
            enemy_house: None,
            force_only_target_house_enemy_mode: None,
            force_only_target_house_enemy: false,
            waypoint_edge: 0,
            stats: MatchStatistics::default(),
            building_capture_notified: false,
            last_built_types: LastBuiltTypes::default(),
            produced_type_counts: Default::default(),
            lost_building: None,
            spy_gains: SpyGains::default(),
            ares_academies: Vec::new(),
            ares_reverse_engineered: Vec::new(),
            ares_stolen_tech: 0,
            ares_last_super: no_super_index(),
            ares_degrades: None,
            powered_unit_centers: 0,
            discovered_by_current_house: false,
            economy: Economy::new(credits),
            strategy_emergency: HouseStrategyEmergencyState::default(),
            strategy_timer: strategy_timer_at_construction(),
            phobos_limbo_buildings: Vec::new(),
            phobos_sw_shot_counts: std::collections::BTreeMap::new(),
            phobos_suspended_empulse: Vec::new(),
            phobos_ai_super_weapon_timer: strategy_timer_at_construction(),
            enemy_search_timer: enemy_search_timer_at_construction(),
            team_creation: Default::default(),
            ai_activation: HouseAiActivationLatches::default(),
            ai_production: Default::default(),
            ai_unit_choices: Default::default(),
            harvester_no_ore: false,
            eva_funds_timer: eva_funds_timer_at_construction(),
            eva_low_power_guard: false,
            repair_start_latch: false,
            repair_latch_timer: CdTimer::started(0, 0),
            spatial_threat: Default::default(),
            spatial_threat_generation: 0,
            super_weapon_targets: HouseSuperWeaponTargets::default(),
            stand_in: None,
        }
    }
}

impl crate::sim::world::Simulation {
    /// Bind the common exact-name query's native ordinal to the existing
    /// internal House identity. Only fully initialized scenario Houses take
    /// this path; generated preconsumed and partial diagnostic rows retain
    /// their explicit internal-key projection in the map constructor owner.
    pub fn scenario_house_named(houses: &Houses, requested: &str) -> Option<InternedId> {
        let index = crate::map::houses::find_house_index(
            houses.order().iter().map(|owner| {
                houses
                    .get(owner)
                    .expect("registered House array entry")
                    .native_scenario_name()
                    .expect("scenario House names initialized before object readers")
            }),
            requested,
        )?;
        Some(houses.order()[index])
    }
}

/// House accounting shared by loss-trigger predicates and the score screen.
///
/// HasOccurred15/16 (`71F03F`/`71F058`) reads the same cumulative loss
/// counters that RecordKill updates, interpreted as signed32-bit values.
/// These count admitted callbacks, including building captures, rather than
/// objects currently absent from the map. The counters wrap on increment.
///
/// gamemd sums two 20-entry per-victim kill tables (`+0x53E4`, `+0x5438`)
/// into one number for the Kills column, adds its two loss counters for the
/// Losses column, and sums its four per-category built counters for the Built
/// column. Totals are all the screen ever reads, so these are kept as totals.
/// VERA accumulates that total by category instead, so a victim House past
/// gamemd's 20 entries still counts as a kill rather than landing in the
/// attacker's loss counter or past the table (`0x7030AC`, `0x70164D`). Its
/// Score column reads [`Economy::score`](crate::sim::economy::Economy::score).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct MatchStatistics {
    /// Non-building objects recorded as kills for this house, including allies.
    units_killed: u32,
    /// Buildings recorded as kills for this house, including captures.
    buildings_killed: u32,
    /// Admitted non-building loss callbacks for this house.
    units_lost: u32,
    /// Admitted building loss callbacks for this house, including captures.
    buildings_lost: u32,
    /// Derived wrapping sum of HouseState's successful-production items:
    /// placed buildings and delivered units, `DontScore=` types excepted
    /// (`production::factory_lifecycle::record_last_built`).
    built: u32,
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_statistics_tests.rs"]
mod statistics_tests;

impl MatchStatistics {
    #[cfg(any(test, feature = "test-support"))]
    pub const fn units_killed(&self) -> u32 {
        self.units_killed
    }

    #[cfg(test)]
    pub const fn buildings_killed(&self) -> u32 {
        self.buildings_killed
    }

    pub const fn units_lost(&self) -> u32 {
        self.units_lost
    }

    pub const fn buildings_lost(&self) -> u32 {
        self.buildings_lost
    }

    pub const fn built(&self) -> u32 {
        self.built
    }

    /// RecordKill70305C/7031A9 increment one native loss counter. Callers own
    /// DontScore, Insignificant and sale admission; this owner only mutates it.
    pub(crate) fn record_loss(&mut self, category: crate::map::entities::EntityCategory) {
        let counter = if category.is_structure() {
            &mut self.buildings_lost
        } else {
            &mut self.units_lost
        };
        *counter = counter.wrapping_add(1);
    }

    /// RecordKill `0x007030AC`/`0x007031DC` and ChangeOwner `0x0070164D`
    /// credit one kill (`TechnoClass::GetOwningHouseIndex @ 0x006F9DB0` is
    /// read before ChangeOwner's owner store). Native indexes a 20-entry
    /// per-victim table whose neighbour is the loss counter: units `+0x53E4`,
    /// UnitsLost `+0x5434`, buildings `+0x5438`, BuildingsLost `+0x5488`, so
    /// a victim of House 20 or later writes past the tables the score screen
    /// (`0x005C996D`) and Diplomacy dialog (`0x00658330`) actually sum. VERA
    /// seats more Houses than the native table holds, so it credits the
    /// category total directly: within Houses 0..19 this is the same sum, and
    /// every later victim is counted once instead of corrupting a loss count
    /// or being dropped. Deliberate difference: gamemd on a map with more
    /// than 20 Houses books a House-20 kill as the killer's UnitsLost, which
    /// trigger events 15 and 16 read; VERA does not reproduce that write past
    /// the table. Both callers share this mutation.
    pub(crate) fn record_kill(&mut self, category: crate::map::entities::EntityCategory) {
        let counter = if category.is_structure() {
            &mut self.buildings_killed
        } else {
            &mut self.units_killed
        };
        *counter = counter.wrapping_add(1);
    }

    /// Only HouseState's successful-production owner updates this derived sum.
    fn record_built(&mut self) {
        self.built = self.built.wrapping_add(1);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn from_totals_for_test(
        units_killed: u32,
        buildings_killed: u32,
        units_lost: u32,
        buildings_lost: u32,
        built: u32,
    ) -> Self {
        Self {
            units_killed,
            buildings_killed,
            units_lost,
            buildings_lost,
            built,
        }
    }

    /// Score-screen and Diplomacy Kills: units + buildings destroyed.
    pub const fn kills(&self) -> u32 {
        self.units_killed.wrapping_add(self.buildings_killed)
    }

    /// Score-screen Losses column: units + buildings lost.
    pub const fn losses(&self) -> u32 {
        self.units_lost + self.buildings_lost
    }
}

/// Look up a HouseState by interned owner ID (O(1) BTreeMap lookup).
pub fn house_state_for_owner_id(
    houses: &crate::sim::houses::Houses,
    owner_id: InternedId,
) -> Option<&HouseState> {
    houses.get(&owner_id)
}

/// Look up a HouseState by owner name string (case-insensitive).
/// Requires the interner to convert the name to an InternedId first.
/// Returns None if the name is not interned or no house matches.
pub fn house_state_for_owner<'a>(
    houses: &'a crate::sim::houses::Houses,
    owner: &str,
    interner: &crate::sim::intern::StringInterner,
) -> Option<&'a HouseState> {
    let id = interner.get(owner)?;
    houses.get(&id)
}

/// Mutable version of `house_state_for_owner`.
pub fn house_state_for_owner_mut<'a>(
    houses: &'a mut crate::sim::houses::Houses,
    owner: &str,
    interner: &crate::sim::intern::StringInterner,
) -> Option<&'a mut HouseState> {
    let id = interner.get(owner)?;
    houses.get_mut(&id)
}

/// Resolve the live owner's HouseType+148 float through its current country.
/// Unknown diagnostic owners/countries use the constructor's neutral1.0.
pub fn income_mult_for_owner(
    houses: &crate::sim::houses::Houses,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    owner: &str,
) -> crate::util::native_x87::NativeF32Bits {
    let house = house_state_for_owner(houses, owner, interner);
    let mult = house
        .and_then(|h| h.country)
        .map(|c| rules.country_income_mult(interner.resolve(c)))
        .unwrap_or(crate::util::native_x87::NativeF32Bits::ONE);
    house.map_or(mult, |h| h.bench_handicap.income(mult))
}

/// VERA improvement, test only: what sim-bench takes from a computer house
/// so VERA AI's head-to-head runs can test it against the AI it replaced,
/// or on less money (docs/en/vera-ai.md). No game a player starts sets it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BenchHandicap {
    /// The house plays VERA AI without its commander, as VERA AI played
    /// before the commander came (`Brain=0`).
    #[serde(default)]
    pub no_commander: bool,
    /// Percent taken from the credits the house starts with and from every
    /// load its harvesters bring in.
    #[serde(default)]
    pub income_cut: u8,
    /// A VERA AI house reads the VERA AI values sim-bench installed this
    /// many'th (`--seat-vera-ai-ini`), from its next think, in place of the
    /// built-in ones; 0: the built-in ones. What the house set up at the
    /// start (`TeamDelays=`, `RepairDelay=`, its base plan) stays the
    /// built-in values'.
    #[serde(default)]
    pub vera_seat: u8,
}

impl BenchHandicap {
    /// The house's `IncomeMult` once the income cut is taken.
    pub(crate) fn income(
        self,
        mult: crate::util::native_x87::NativeF32Bits,
    ) -> crate::util::native_x87::NativeF32Bits {
        if self.income_cut == 0 {
            return mult;
        }
        let kept = f32::from(100 - self.income_cut.min(100)) / 100.0;
        crate::util::native_x87::NativeF32Bits::from_bits(
            (f32::from_bits(mult.bits()) * kept).to_bits(),
        )
    }
}

/// Map side name string to numeric index.
/// "Allies"/"GDI" → 0, "Soviet"/"Nod" → 1, "ThirdSide"/"YuriCountry" → 2.
pub fn side_index_from_name(side: Option<&str>) -> i32 {
    side_index_alias(side).unwrap_or(0)
}

fn side_index_alias(side: Option<&str>) -> Option<i32> {
    match side.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("allied" | "allies" | "gdi") => Some(0),
        Some("soviet" | "nod" | "russia") => Some(1),
        Some("thirdside" | "yuricountry" | "yuri") => Some(2),
        _ => None,
    }
}

/// Resolve the side identity used to construct a house.
///
/// Rules-owned country membership is authoritative. An explicit side name is
/// the next-best source for incomplete scenario data, followed by the legacy
/// stock aliases and finally the caller's explicit fallback.
pub fn resolve_house_side_index(
    rules: &crate::rules::ruleset::RuleSet,
    country: Option<&str>,
    side: Option<&str>,
    fallback: i32,
) -> i32 {
    // The Country's Side for any index, as Ares 3.0
    // HouseClass_CTOR_FixSideIndices 10024030 (hook 0x004F645F) gives a
    // constructor-only House; the stock constructor keeps -1 past side 2.
    // Map Houses then take their type's Side in ReadINI (`0x00500B40`), so
    // Ares' Neutral/Special exception there changes nothing for them.
    // A registered constructor-only Country has Side=-1. It is an actual
    // native value, not a missing-country invitation to use the fallback.
    country
        .and_then(|country| rules.country_side_index_raw(country))
        .or_else(|| {
            side.and_then(|side| rules.side_index(side))
                .map(|index| i32::from(index.0))
        })
        .or_else(|| side_index_alias(side))
        .unwrap_or(fallback)
}

/// Resolve a house's `MultiplayPassive` fact from its country/house-type rules.
///
/// The RuleSet identity owner resolves missing Country to entry0 and known
/// names through its shared alias lookup. An unresolved constructor retains
/// the reader's false default.
pub fn resolve_multiplay_passive(
    rules: &crate::rules::ruleset::RuleSet,
    country: Option<&str>,
) -> bool {
    let key = rules.scenario_country_name(country);
    key.is_some_and(|key| rules.country_multiplay_passive(key))
}

/// Resolve a house type's `WallOwner=` permission. Missing data keeps the native
/// constructor default of `true`; an absent `Country=` binds to registry entry zero.
pub fn resolve_wall_owner(rules: &crate::rules::ruleset::RuleSet, country: Option<&str>) -> bool {
    let key = rules.scenario_country_name(country);
    key.is_none_or(|key| rules.country_wall_owner(key))
}

/// Cell-space distance through the native Sqrt_Approx/Math::ftol pipeline.
fn native_edge_distance(anchor: (u16, u16), reference: (i32, i32)) -> i32 {
    crate::util::native_x87::sqrt_approx_length([
        i32::from(anchor.0 as i16).wrapping_sub(reference.0),
        i32::from(anchor.1 as i16).wrapping_sub(reference.1),
    ])
}

/// `HouseClass::DetermineEdge`'s edge choice (`0x0050DCAF..0x0050DEC1`) from
/// its anchor cell; [`crate::sim::world::Simulation::determine_house_edge`]
/// finds the anchor.
///
/// The four asymmetric reference points live in the map's LocalSize frame and
/// must be skewed into cell-grid coordinates before comparison. Strictly-better
/// replacement preserves the native N/E/S/W tie order.
pub(crate) fn determine_waypoint_edge(anchor: (u16, u16), bounds: PlayfieldBounds) -> u8 {
    let references = [
        (bounds.off_104 / 2, 1),
        (bounds.off_104, bounds.off_108),
        (bounds.off_104 / 2, bounds.off_108.wrapping_mul(2)),
        (0, bounds.off_108),
    ];
    let mut best_edge = 0u8;
    let mut best_distance = i32::MAX;
    for (edge, local_reference) in references.into_iter().enumerate() {
        let reference = local_to_packed_cell(bounds, local_reference.0, local_reference.1);
        let distance = native_edge_distance(anchor, reference);
        if distance < best_distance {
            best_distance = distance;
            best_edge = edge as u8;
        }
    }
    best_edge
}

#[cfg(all(test, tests_sim_h_o))]
mod ai_activation_latch_tests {
    use super::{HouseAiActivationLatches, HouseDifficulty, HouseState};

    #[test]
    fn house_ai_activation_latches_default_false() {
        let house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        assert_eq!(house.ai_activation, HouseAiActivationLatches::default());
        assert!(!house.ai_activation.production);
        assert!(!house.ai_activation.autocreate_allowed);
        assert!(!house.ai_activation.ai_triggers_active);
        assert!(!house.ai_activation.auto_base_building);
        assert_eq!(house.current_iq, 0);
    }

    #[test]
    fn house_ai_activation_deploy_enable_is_ordered_and_idempotent() {
        let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        house.ai_activation = HouseAiActivationLatches {
            production: true,
            autocreate_allowed: false,
            ai_triggers_active: false,
            auto_base_building: true,
        };

        house.enable_ai_deploy_latches();
        assert_eq!(
            house.ai_activation,
            HouseAiActivationLatches {
                production: true,
                autocreate_allowed: false,
                ai_triggers_active: true,
                auto_base_building: true,
            }
        );
        let once = house.ai_activation;
        house.enable_ai_deploy_latches();
        assert_eq!(house.ai_activation, once);
    }

    #[test]
    fn house_ai_activation_signed_threshold_and_auto_base_bypass() {
        for (current_iq, threshold, auto_base, expected) in [
            (4, 5, false, false),
            (5, 5, false, true),
            (6, 5, false, true),
            (0, -1, false, true),
            (-100, 5, true, true),
        ] {
            let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
            house.current_iq = current_iq;
            house.ai_activation.ai_triggers_active = true;
            house.ai_activation.auto_base_building = auto_base;

            house.update_ai_activation(
                crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
                threshold,
            );

            assert_eq!(house.ai_activation.production, expected);
            assert_eq!(house.ai_activation.autocreate_allowed, expected);
            assert_eq!(house.ai_activation.auto_base_building, expected);
            assert!(
                house.ai_activation.ai_triggers_active,
                "House update never writes AITriggersActive"
            );
        }
    }

    #[test]
    fn house_ai_activation_uses_mode_sensitive_control_predicate() {
        let mut campaign_current = HouseState::new(Default::default(), 0, None, true, 0, 10);
        campaign_current.current_iq = 5;
        campaign_current
            .update_ai_activation(crate::rules::rule_policy::RulePolicy::stock_campaign(), 5);
        assert_eq!(
            campaign_current.ai_activation,
            HouseAiActivationLatches::default()
        );

        let mut campaign_player_control =
            HouseState::new(Default::default(), 0, None, false, 0, 10);
        campaign_player_control.player_control = true;
        campaign_player_control.current_iq = 5;
        campaign_player_control
            .update_ai_activation(crate::rules::rule_policy::RulePolicy::stock_campaign(), 5);
        assert_eq!(
            campaign_player_control.ai_activation,
            HouseAiActivationLatches::default()
        );

        let mut skirmish_player_control = campaign_player_control.clone();
        skirmish_player_control.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert!(skirmish_player_control.ai_activation.production);
        assert!(skirmish_player_control.ai_activation.autocreate_allowed);
        assert!(skirmish_player_control.ai_activation.auto_base_building);

        let mut skirmish_current = HouseState::new(Default::default(), 0, None, true, 0, 10);
        skirmish_current.current_iq = 5;
        skirmish_current.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert_eq!(
            skirmish_current.ai_activation,
            HouseAiActivationLatches::default()
        );
    }

    #[test]
    fn house_ai_activation_preserves_split_states_and_completes_deploy_state() {
        let mut split = HouseState::new(Default::default(), 0, None, false, 0, 10);
        split.current_iq = 4;
        split.ai_activation = HouseAiActivationLatches {
            production: true,
            autocreate_allowed: true,
            ai_triggers_active: false,
            auto_base_building: false,
        };
        let below_threshold = split.ai_activation;
        split.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert_eq!(split.ai_activation, below_threshold);

        split.current_iq = 5;
        split.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert_eq!(
            split.ai_activation,
            HouseAiActivationLatches {
                production: true,
                autocreate_allowed: true,
                ai_triggers_active: false,
                auto_base_building: true,
            }
        );

        let mut deployed = HouseState::new(Default::default(), 0, None, false, 0, 10);
        deployed.current_iq = i32::MIN;
        deployed.enable_ai_deploy_latches();
        assert!(!deployed.ai_activation.autocreate_allowed);
        deployed.update_ai_activation(
            crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
            5,
        );
        assert_eq!(
            deployed.ai_activation,
            HouseAiActivationLatches {
                production: true,
                autocreate_allowed: true,
                ai_triggers_active: true,
                auto_base_building: true,
            }
        );
    }

    #[test]
    fn house_ai_activation_has_no_defeat_passive_or_difficulty_gate_and_is_idempotent() {
        for difficulty in [HouseDifficulty::Hard, HouseDifficulty::Easy] {
            let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
            house.current_iq = 5;
            house.is_defeated = true;
            house.multiplay_passive = true;
            house.difficulty = difficulty;
            house.economy.add_credits(4321);

            house.update_ai_activation(
                crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
                5,
            );
            let once = house.ai_activation;
            house.update_ai_activation(
                crate::rules::rule_policy::RulePolicy::stock_multiplayer(),
                5,
            );

            assert_eq!(house.ai_activation, once);
            assert_eq!(
                once,
                HouseAiActivationLatches {
                    production: true,
                    autocreate_allowed: true,
                    ai_triggers_active: false,
                    auto_base_building: true,
                }
            );
            assert_eq!(house.current_iq, 5);
            assert_eq!(house.economy.credits(), 4321);
            assert!(house.is_defeated);
            assert!(house.multiplay_passive);
            assert_eq!(house.difficulty, difficulty);
        }
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod outcome_tests {
    use super::{HouseOutcomeKind, HouseState};
    use crate::rules::rule_policy::AllowWinTagsPolicy;
    use crate::sim::scenario_session::ScenarioGameMode;

    #[test]
    fn flag_to_die_producer_and_update_gate_match_original_execution() {
        use crate::sim::timer::CdTimer;
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/pending_house_death.json",
        ))
        .unwrap();
        for row in corpus["flags"].as_array().unwrap() {
            let mut house = HouseState::new(Default::default(), 0, None, true, 0, 10);
            let frame = row["frame"].as_i64().unwrap() as i32;
            if row["initial"][0] == 1 {
                house.flag_to_die(frame);
            }
            house.supply_result_flags_for_test(
                row["initial"][1] == 1,
                row["initial"][2] == 1,
                CdTimer::started(
                    row["initial_timer"][0].as_i64().unwrap() as i32,
                    row["initial_timer"][1].as_i64().unwrap() as i32,
                ),
            );
            assert_eq!(
                house.flag_to_die(frame),
                row["result"] == 1,
                "{}",
                row["name"]
            );
            let snapshot = |house: &HouseState| {
                serde_json::json!({
                "flags":[u8::from(house.is_to_die()),u8::from(house.has_won()),u8::from(house.has_lost())],
                "timer":[house.outcome_timer().start_frame(),house.outcome_timer().duration()]})
            };
            assert_eq!(snapshot(&house), row["produced"]);
            assert_eq!(house.flag_to_die(frame + 1), row["repeated_result"] == 1);
            assert_eq!(snapshot(&house), row["produced"]);
            assert_eq!(
                house.take_due_to_die(frame + 1),
                row["blowup"].as_bool().unwrap()
            );
            assert_eq!(snapshot(&house), row["consumed"]);
        }
    }

    #[test]
    fn flag_to_die_shares_result_timer_and_blocks_terminal_results_until_consumed() {
        use crate::sim::timer::CdTimer;
        let mut house = HouseState::new(Default::default(), 0, None, true, 0, 10);
        assert!(!house.is_to_die());
        assert!(house.flag_to_die(20));
        assert_eq!(house.outcome_timer(), CdTimer::started(20, 0));
        assert!(house.flag_to_die(40));
        assert_eq!(house.outcome_timer(), CdTimer::started(20, 0));
        assert!(!house.accept_win_result(40, 90, false));
        assert!(!house.accept_lose_result(40, 90, false));
        assert!(house.outcome().is_none());
        // AllowWin Tag destruction can replace the same timer after admission.
        house.supply_allow_win_tag_state(0, CdTimer::started(20, 60));
        assert!(!house.take_due_to_die(79));
        assert!(house.take_due_to_die(80));
        assert!(!house.is_to_die());
        assert!(!house.take_due_to_die(80));
        assert!(house.accept_lose_result(80, 90, false));
        assert!(!house.flag_to_die(81));
        assert_eq!(house.outcome_timer(), CdTimer::started(80, 90));

        let mut winner = HouseState::new(Default::default(), 0, None, true, 0, 10);
        assert!(winner.accept_win_result(10, 90, false));
        assert!(!winner.flag_to_die(11));
        assert_eq!(winner.outcome_timer(), CdTimer::started(10, 90));
    }

    #[test]
    fn gsi_01_04_savour_gates_exact_frame_and_defeat_restarts_pending_victory() {
        let mut house = HouseState::new(Default::default(), 0, None, true, 0, 10);
        let policy = ScenarioGameMode::Skirmish.stock_rule_policy(None);
        assert!(house.accept_win_result(100, 90, false));
        assert!(house.pending_outcome(189, policy).is_none());
        assert!(house.pending_outcome(190, policy).is_some());

        let mut replaced = HouseState::new(Default::default(), 0, None, true, 0, 10);
        assert!(replaced.accept_win_result(100, 90, false));
        assert!(replaced.accept_lose_result(150, 90, false));
        assert!(!replaced.has_won);
        assert!(replaced.has_lost);
        assert_eq!(
            replaced.outcome().expect("defeat outcome").kind,
            HouseOutcomeKind::Defeat
        );
        assert_eq!(
            replaced.outcome_timer(),
            crate::sim::timer::CdTimer::started(150, 90)
        );
        assert!(!replaced.accept_win_result(160, 90, false));
        assert!(!replaced.accept_lose_result(170, 90, false));
        assert_eq!(
            replaced.outcome_timer(),
            crate::sim::timer::CdTimer::started(150, 90)
        );
    }

    #[test]
    fn announce_preserves_the_shared_timer_and_campaign_allow_win_gate() {
        let mut house = HouseState::new(Default::default(), 0, None, true, 0, 10);
        let policy = ScenarioGameMode::Campaign.stock_rule_policy(None);
        let paused = crate::sim::timer::CdTimer::from_raw(-1, 60);
        house.supply_allow_win_tag_state(1, paused);
        assert!(house.accept_win_result(100, 90, true));
        assert_eq!(house.outcome_timer(), paused, "67 must not write a timer");
        assert!(house.pending_outcome(1000, policy).is_none());
        house.resume_result_timer(1000);
        assert_eq!(house.outcome_timer().duration(), 60);
        assert!(
            house.pending_outcome(1060, policy).is_none(),
            "AllowWin count blocks Win"
        );
        let ungated = policy.with_allow_win_tags(AllowWinTagsPolicy::Ignore);
        assert_eq!(
            house.pending_outcome(1060, ungated),
            Some(HouseOutcomeKind::Victory)
        );
        house.removed_allow_win_tag(1060);
        assert!(house.pending_outcome(1119, policy).is_none());
        assert!(house.pending_outcome(1120, policy).is_some());

        let mut loss = HouseState::new(Default::default(), 0, None, true, 0, 10);
        loss.supply_allow_win_tag_state(5, crate::sim::timer::CdTimer::default());
        assert!(loss.accept_lose_result(0, 90, true));
        assert!(
            loss.pending_outcome(0, policy).is_some(),
            "68 preserves expired ctor timer; no AllowWin gate"
        );
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod difficulty_tests {
    use super::{HouseDifficulty, HouseState, NativeF64Bits};

    #[test]
    fn the_bench_income_cut_keeps_the_rest_of_the_income() {
        use crate::sim::house_state::BenchHandicap;
        use crate::util::native_x87::NativeF32Bits;
        let mult = NativeF32Bits::from_bits(1.0f32.to_bits());
        let kept = |cut| {
            f32::from_bits(
                BenchHandicap {
                    income_cut: cut,
                    ..Default::default()
                }
                .income(mult)
                .bits(),
            )
        };
        assert_eq!(kept(0), 1.0);
        assert!((kept(10) - 0.9).abs() < 1e-6);
        assert_eq!(kept(100), 0.0);
        assert_eq!(kept(250), 0.0, "a cut past 100 takes all");
    }

    #[test]
    fn commander_expands_bases_is_gated_by_profile_and_ini() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        use crate::sim::house_state::HouseDifficulty;

        let rules_on = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules_on, 4);
        let owner = sim.interner.get("Russians").unwrap();
        {
            let house = sim.houses.get_mut(&owner).unwrap();
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            house.play_ai_profile(AiProfile::Vera, &rules_on, 0, 0);
        }
        assert!(sim.houses[&owner].commander_expands_bases(&rules_on));

        sim.houses
            .get_mut(&owner)
            .unwrap()
            .play_ai_profile(AiProfile::Original, &rules_on, 0, 0);
        assert!(
            !sim.houses[&owner].commander_expands_bases(&rules_on),
            "Original AI must never enable commander_expands_bases"
        );
    }

    #[test]
    fn campaign_can_admit_country_difficulty_biases() {
        use crate::rules::ruleset::{CountryDifficultyBiases, GeneralRules};
        use crate::sim::scenario_session::ScenarioGameMode;

        let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        let general = GeneralRules::default();
        let country = CountryDifficultyBiases {
            rof: NativeF64Bits::from_bits(0.5f64.to_bits()),
            ..CountryDifficultyBiases::default()
        };
        let campaign_policy = ScenarioGameMode::Campaign.stock_rule_policy(None);
        let skirmish_policy = ScenarioGameMode::Skirmish.stock_rule_policy(None);
        let mut rof_for = |policy| {
            house.set_difficulty(HouseDifficulty::Normal, &general, country, policy, 0, 0);
            house.rof_bias()
        };
        let campaign_rof = rof_for(campaign_policy);
        let skirmish_rof = rof_for(skirmish_policy);
        assert_ne!(campaign_rof, skirmish_rof);
        assert_eq!(
            rof_for(campaign_policy.with_uses_country_difficulty_biases(true)),
            skirmish_rof
        );
    }

    /// VERA `[General] AIMassTeamPhase=` reuses the eight retail seat phases:
    /// house 8 waits as long as house 0 instead of eight 175-frame slots more.
    /// The default keeps the original's per-house stagger, so the
    /// `house_difficulty` oracle above stays exactly as it is.
    #[test]
    fn ai_mass_team_phase_wraps_the_team_timer() {
        use crate::rules::ruleset::{CountryDifficultyBiases, GeneralRules};
        use crate::sim::scenario_session::ScenarioGameMode;

        let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        let country = CountryDifficultyBiases::default();
        let policy = ScenarioGameMode::Skirmish.stock_rule_policy(None);
        let mut delay = |general: &GeneralRules, index: i32| {
            house.set_difficulty(HouseDifficulty::Normal, general, country, policy, index, 0);
            house.team_creation().timer().duration()
        };
        let stock = GeneralRules::default();
        let mut wrapped = GeneralRules::default();
        wrapped.ai_mass_team_phase = true;
        let base = delay(&stock, 0);
        assert_eq!(delay(&stock, 1) - base, 175);
        assert_eq!(delay(&stock, 7) - base, 1225);
        assert_eq!(delay(&stock, 8) - base, 1400);
        assert_eq!(delay(&wrapped, 0) - base, 0);
        assert_eq!(delay(&wrapped, 7) - base, 1225);
        for index in [8, 40, 80, 119] {
            assert_eq!(
                delay(&wrapped, index) - base,
                (index % 8) * 175,
                "house {index} reuses its retail seat phase"
            );
        }
    }

    #[test]
    fn native_difficulty_values_are_hardest_first() {
        assert_eq!(HouseDifficulty::Hard as i32, 0);
        assert_eq!(HouseDifficulty::Normal as i32, 1);
        assert_eq!(HouseDifficulty::Easy as i32, 2);
        assert_eq!(HouseDifficulty::from_native(0), Some(HouseDifficulty::Hard));
        assert_eq!(
            HouseDifficulty::from_native(1),
            Some(HouseDifficulty::Normal)
        );
        assert_eq!(HouseDifficulty::from_native(2), Some(HouseDifficulty::Easy));
        assert_eq!(HouseDifficulty::from_native(-1), None);
        assert_eq!(HouseDifficulty::from_native(3), None);
    }

    #[test]
    fn new_house_defaults_to_normal_difficulty() {
        let house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        assert_eq!(house.difficulty, HouseDifficulty::Normal);
        assert_eq!(house.current_iq, 0);
        assert_eq!(house.rof_bias(), super::NativeF64Bits::ONE);
    }

    /// `tools/spatial_oracle/house_difficulty.py` runs the original
    /// `HouseClass::SetDifficulty @ 0x004F6EC0` over difficulty, GameMode,
    /// country `ROF=`, row `ROF=` values and house indexes; every row replays
    /// through [`HouseState::set_difficulty`].
    #[test]
    fn set_difficulty_matches_the_original() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/house_difficulty.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 72);
        let bits = |value: &serde_json::Value| {
            f64::from_bits(u64::from_str_radix(value.as_str().unwrap(), 16).unwrap())
        };
        for row in &rows {
            let input = &row["input"];
            let difficulty_rows = std::array::from_fn(|index| {
                let v = &input["row_values"][index];
                crate::rules::ruleset::DifficultyRules {
                    firepower: bits(&v[0]),
                    ground_speed: bits(&v[1]),
                    air_speed: bits(&v[2]),
                    armor: bits(&v[3]),
                    rof: bits(&v[4]),
                    cost: bits(&v[5]),
                    build_time: bits(&v[6]),
                    repair_delay: bits(&v[7]),
                    build_delay: bits(&v[8]),
                    ..Default::default()
                }
            });
            let difficulty =
                HouseDifficulty::from_native(input["difficulty"].as_i64().unwrap() as i32).unwrap();
            let mut general = crate::rules::ruleset::GeneralRules::default();
            general.difficulty_rows = difficulty_rows;
            general.game_speed_bias = bits(&input["game_speed_bias"]);
            general.team_delays = vec![11, 22, 33];
            let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
            house.set_difficulty(
                difficulty,
                &general,
                {
                    let c = &input["country_scalars"];
                    let scalar = |key: &str| NativeF64Bits::from_bits(bits(&c[key]).to_bits());
                    crate::rules::ruleset::CountryDifficultyBiases {
                        firepower: scalar("firepower"),
                        ground_speed: scalar("groundspeed"),
                        air_speed: scalar("airspeed"),
                        armor: scalar("armor"),
                        rof: scalar("rof"),
                        cost: scalar("cost"),
                        build_time: scalar("build_time"),
                    }
                },
                crate::sim::scenario_session::ScenarioGameMode::from_game_mode(
                    input["mode"].as_i64().unwrap() as i32,
                )
                .stock_rule_policy(None),
                input["array_index"].as_i64().unwrap() as i32,
                100,
            );
            assert_eq!(
                i64::from(house.difficulty as i32),
                row["difficulty"].as_i64().unwrap(),
                "{input}"
            );
            assert_eq!(
                format!("{:016x}", house.rof_bias().bits()),
                row["rof_bias"].as_str().unwrap(),
                "{input}"
            );
            for (field, value) in [
                "firepower",
                "groundspeed",
                "airspeed",
                "armor",
                "rof",
                "cost",
                "build_time",
                "repair_delay",
                "build_delay",
            ]
            .into_iter()
            .zip(house.scalar_difficulty_biases())
            {
                assert_eq!(
                    format!("{:016x}", value.bits()),
                    row["biases"][field].as_str().unwrap(),
                    "{field}: {input}"
                );
            }
            let team_timer = house.team_creation.timer();
            assert_eq!(
                [team_timer.start_frame(), team_timer.duration()],
                [0, 1].map(|slot| row["team_timer"][slot].as_i64().unwrap() as i32),
                "{input}"
            );
        }
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod multiplay_passive_tests {
    use super::resolve_multiplay_passive;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    fn rules_with_country_order(first: &str, second: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[Countries]\n0={first}\n1={second}\n\
             [Americans]\nSide=Allies\n\
             [Neutral]\nSide=Civilian\nMultiplayPassive=true\n"
        ));
        RuleSet::from_ini(&ini).expect("country registry parses")
    }

    #[test]
    fn named_country_resolves_its_own_multiplay_passive() {
        let rules = rules_with_country_order("Americans", "Neutral");
        assert!(resolve_multiplay_passive(&rules, Some("Neutral")));
        assert!(!resolve_multiplay_passive(&rules, Some("Americans")));
        // Case-insensitive, like every other country lookup.
        assert!(resolve_multiplay_passive(&rules, Some("neutral")));
    }

    #[test]
    fn absent_country_binds_to_the_first_countries_entry() {
        // The native `[Houses]` reader defaults a missing `Country=` to -1 and
        // maps -1 to 0, so the house takes the FIRST `[Countries]` entry. It
        // does not fall back to the house's own section name — with `Neutral`
        // sitting at entry 1, a section-name fallback would answer `true` here.
        let americans_first = rules_with_country_order("Americans", "Neutral");
        assert!(!resolve_multiplay_passive(&americans_first, None));

        // Flip the registry order and the same absent key now follows entry 0.
        let neutral_first = rules_with_country_order("Neutral", "Americans");
        assert!(resolve_multiplay_passive(&neutral_first, None));
    }

    #[test]
    fn missing_rules_or_unknown_country_is_not_passive() {
        let rules = rules_with_country_order("Americans", "Neutral");
        assert!(!resolve_multiplay_passive(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            Some("Neutral")
        ));
        assert!(!resolve_multiplay_passive(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None
        ));
        assert!(!resolve_multiplay_passive(&rules, Some("Nonexistent")));
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod waypoint_edge_tests {
    use super::*;

    fn square_bounds() -> PlayfieldBounds {
        PlayfieldBounds {
            base: 100,
            off_fc: 0,
            off_100: 0,
            off_104: 100,
            off_108: 100,
        }
    }

    #[test]
    fn transformed_reference_points_select_their_corresponding_edges() {
        let bounds = square_bounds();
        assert_eq!(determine_waypoint_edge((51, 50), bounds), 0);
        assert_eq!(determine_waypoint_edge((150, 50), bounds), 1);
        assert_eq!(determine_waypoint_edge((150, 150), bounds), 2);
        assert_eq!(determine_waypoint_edge((50, 150), bounds), 3);
    }

    #[test]
    fn gsi_04_16_dustbowl_local_size_skew_selects_south() {
        let bounds = PlayfieldBounds {
            base: 70,
            off_fc: 2,
            off_100: 8,
            off_104: 65,
            off_108: 62,
        };
        assert_eq!(local_to_packed_cell(bounds, 32, 124), (100, 102));
        assert_eq!(determine_waypoint_edge((69, 115), bounds), 2);
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod signed_country_side_tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};

    #[test]
    fn registered_country_retains_negative_side_instead_of_declared_fallback() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Bound\n1=Unbound\n[Sides]\nAllied=Bound\n",
        ))
        .unwrap();
        assert_eq!(resolve_house_side_index(&rules, Some("Bound"), None, 9), 0);
        assert_eq!(
            resolve_house_side_index(&rules, Some("Unbound"), Some("Allied"), 9),
            -1
        );
        assert_eq!(resolve_house_side_index(&rules, Some("Absent"), None, 9), 9);
        let house = HouseState::new(Default::default(), -1, None, false, 0, 10);
        let bytes = crate::util::save_codec::serialize(&house).unwrap();
        let restored: HouseState = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(restored.side_index, -1);
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod produced_total_tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};

    /// VERA primary rotation counts War Factory and Naval Yard products
    /// apart, though both feed the one Vehicle counter.
    #[test]
    fn ships_and_tanks_are_counted_apart() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n1=BOAT\n[TANK]\nStrength=1\n[BOAT]\nStrength=1\nNaval=yes\n",
        ))
        .unwrap();
        let mut house = HouseState::new(Default::default(), 0, None, false, 0, 10);
        house.set_produced_count_for_test(ObjectCategory::Vehicle, 0, 3);
        house.set_produced_count_for_test(ObjectCategory::Vehicle, 1, 2);
        assert_eq!(
            house.produced_total(&rules, ObjectCategory::Vehicle, false),
            3
        );
        assert_eq!(
            house.produced_total(&rules, ObjectCategory::Vehicle, true),
            2
        );
    }
}

#[cfg(any(test, feature = "test-support"))]
impl HouseState {
    /// [`Self::initialize_scenario_parameters`] for a fixture's house.
    pub fn initialize_scenario_parameters_for_test(
        &mut self,
        read: crate::map::houses::ScenarioHouseParameters,
        campaign_player_difficulty: Option<HouseDifficulty>,
        general: Option<&crate::rules::ruleset::GeneralRules>,
    ) {
        self.initialize_scenario_parameters(read, campaign_player_difficulty, general)
    }

    /// The house's team-creation state for a fixture to stage.
    pub fn team_creation_mut_for_test(&mut self) -> &mut crate::sim::teams::HouseTeamCreation {
        self.team_creation_mut()
    }

    /// [`Self::set_ai_triggers_active`] for a fixture's house.
    pub fn set_ai_triggers_active_for_test(&mut self, active: bool) {
        self.set_ai_triggers_active(active)
    }
}

impl crate::rules::ruleset::HouseCostFactorSource for HouseState {
    fn factors_for(
        &self,
        object: &crate::rules::object_type::ObjectType,
    ) -> crate::rules::ruleset::HouseCostFactors {
        self.cost_factors_for(object)
    }
}
