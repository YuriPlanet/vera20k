//! BuildingClass body control and transient placement/sale descriptors.
//!
//! Native447780 Begin_Mode,4509D0 UpdateAnimation and43FFB4 queued body
//! application share the entity's sole StageClass. Retained BState/queued BState
//! live here; MissionCom owns Construction/Selling status and cadence, and
//! MissionLeaf owns the one ready byte+6DD. Building43FB20 calls the animation,
//! pre-ready promotion, mission, post-ready promotion and queued body in that
//! order inside each live Logic visit. Evidence: original execution in
//! tools/spatial_oracle/building_construction.json; integrated comparisons live
//! beside world/techno_ai/building_construction_tests.rs.

use crate::sim::game_options::GameOptions;
use crate::sim::stage::StageClass;

/// Begin_Mode's body modes. Construction and sale use 0 and 1; a nuclear
/// silo's Mission_Missile also steps through Active (2), Aux1 (4) and Aux2 (5)
/// (`0x0044C9C7`, `0x0044CA88`, `0x0044CCC5`). Gate animation modes remain
/// with the separate gate mechanism.
///
/// Begin_Mode reads each mode's {start, count, rate} from BuildingType
/// `+0xF04 + 12 * mode` (art `AnimIdle=`, `AnimActive=`, `AnimAux1=`,
/// `AnimAux2=`; constructor {0,1,0}). Only Construction binds its control
/// here; the others take the constructor's {0,1,0}.
/// RESIDUAL: art `AnimActive=` (stock GAWEAP/YAWEAP/NAWEAP {0,1,0}, the
/// construction yards, NAINDP and YACOMD {0,26,3}, the repair depots and
/// CAOUTP {0,7,2}) is not bound. No ported caller begins Active on those
/// types; the silo (NAMISL) authors none of the four keys, so its modes run
/// the constructor control exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildingBodyMode {
    Construction,
    Idle,
    Active,
    Aux1,
    Aux2,
}

impl BuildingBodyMode {
    const fn raw(self) -> i32 {
        match self {
            Self::Construction => 0,
            Self::Idle => 1,
            Self::Active => 2,
            Self::Aux1 => 4,
            Self::Aux2 => 5,
        }
    }
}

/// Native Building+534/+538 and a derived immutable type-control cache. The
/// cache is bound by the shared type initializer (or explicit oracle fixture);
/// it is not an animation clock or a second mission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingBody {
    state: i32,
    queued: i32,
    construction_control: [i32; 3],
    /// Ares `SellFrameDuration` (BuildingTypeExt `+0x228`), bound with the
    /// control (`rules::buildup_asset_catalog`) in a game read the Ares way.
    /// `None`, any other game, leaves a sale at its mode's own rate.
    #[serde(default)]
    sell_rate: Option<i32>,
}

/// The stock fields in their order; the sale rate folds once bound, so a
/// game without it hashes as before.
impl std::hash::Hash for BuildingBody {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.state.hash(hasher);
        self.queued.hash(hasher);
        self.construction_control.hash(hasher);
        if let Some(rate) = self.sell_rate {
            b"ares-building-sell-rate-v1".hash(hasher);
            rate.hash(hasher);
        }
    }
}

impl Default for BuildingBody {
    fn default() -> Self {
        Self {
            state: -1,
            queued: -1,
            construction_control: crate::rules::buildup_asset_catalog::NO_BUILDUP,
            sell_rate: None,
        }
    }
}

impl BuildingBody {
    pub fn bind_control(&mut self, control: [i32; 3]) {
        self.construction_control = control;
        // Ares: without a bound SellTime the sale runs at the control's own
        // rate (`1000F450` with `SellTime` unset); `bind_sell_rate` follows.
        // Only a body that already holds a sale rate is Ares'.
        if self.sell_rate.is_some() {
            self.sell_rate = Some(control[2]);
        }
    }
    /// Called only in a game read the Ares way (`RuleSet::ares_form`).
    pub fn bind_sell_rate(&mut self, rate: i32) {
        self.sell_rate = Some(rate);
    }
    pub const fn construction_control(&self) -> [i32; 3] {
        self.construction_control
    }
    pub const fn state(&self) -> i32 {
        self.state
    }

    /// Pin the construction state for tests (state 0 = constructing).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_for_test(&mut self, state: i32) {
        self.state = state;
    }
    pub const fn queued(&self) -> i32 {
        self.queued
    }
    /// Whether a mode is queued, which [`Self::apply_queued`] applies or clears.
    pub const fn is_queued(&self) -> bool {
        self.queued != -1
    }
    /// Drop a queued mode, so the current one plays on.
    pub fn cancel_queued(&mut self) {
        self.queued = -1;
    }
    fn control(&self) -> [i32; 3] {
        if self.state == 0 {
            self.construction_control
        } else {
            crate::rules::buildup_asset_catalog::NO_BUILDUP
        }
    }

    ///447794 always publishes the request;44779A..4477BC applies an initial
    /// mode or Construction immediately. Map initialization uses its explicit
    /// scenario-init path below. `selling` is the building's current mission
    /// (`+0xAC`) being Selling, which only the Ares rate reads.
    pub fn begin(
        &mut self,
        mode: BuildingBodyMode,
        stage: &mut StageClass,
        now: i32,
        selling: bool,
    ) {
        self.queued = mode.raw();
        if self.state == -1 || mode == BuildingBodyMode::Construction {
            self.apply(stage, now, false, &GameOptions::default(), selling);
        }
    }
    pub fn initialize_idle(&mut self, stage: &mut StageClass, now: i32) {
        self.queued = 1;
        self.apply(stage, now, false, &GameOptions::default(), false);
    }
    ///43FFB4..440042: an identical queued mode only clears the request.
    /// Different stock modes restart through SpeedNormalize, even mode0.
    pub fn apply_queued(
        &mut self,
        stage: &mut StageClass,
        now: i32,
        options: &GameOptions,
        selling: bool,
    ) {
        if self.is_queued() {
            if self.queued != self.state {
                self.apply(stage, now, true, options, selling);
            } else {
                self.queued = -1;
            }
        }
    }
    fn apply(
        &mut self,
        stage: &mut StageClass,
        now: i32,
        queued_tail: bool,
        options: &GameOptions,
        selling: bool,
    ) {
        self.state = self.queued;
        self.queued = -1;
        let [start, _, mut rate] = self.control();
        // Ares 3.0 100144E0 (hook 0x447A63): while the current mission is
        // Selling, any mode starts at the type's SellFrameDuration instead
        // of its own rate; the normalization below still applies.
        if selling && let Some(sell_rate) = self.sell_rate {
            rate = sell_rate;
        }
        if queued_tail {
            rate = options.speed_normalize(rate);
        }
        // Immediate Construction uses raw rate. Idle's stock rate is0,
        // including when Type+d23 requests normalization (447A63).
        stage.restart(start, now, rate);
    }
    ///4509DE StageClass step,451145..451218 ready admission and451296 wrap.
    /// `ready_allowed` is !HasTurret OR effective Construction/Selling. Ready
    /// stays set until its mission or successful Commence clears it.
    /// `archive_less_sale_length` is the Phobos `SellBuildupLength` stage for
    /// an archive-less `UndeploysInto=` sale (`0x4511D6`), or `None` for the
    /// ordinary end-of-sequence test.
    pub fn update(
        &self,
        stage: &mut StageClass,
        now: i32,
        archive_less_sale_length: Option<i32>,
        ready_allowed: bool,
        options: &GameOptions,
    ) -> bool {
        let stepped = stage.advance(now);
        if !ready_allowed {
            return false;
        }
        if !stepped {
            return self.ready_unstepped(stage);
        }
        let [start, count, control_rate] = self.control();
        let end = start.wrapping_add(count);
        let done = stage.value() == end.wrapping_sub(1)
            || archive_less_sale_length.is_some_and(|length| stage.value() == length);
        if stage.value() >= end {
            stage.restart(start, now, options.speed_normalize(control_rate));
        }
        done
    }
    /// [`Self::update`]'s answer when `stage` does not step: ready while the
    /// body is unset or its clock stands still.
    pub fn ready_unstepped(&self, stage: &StageClass) -> bool {
        self.state == -1 || stage.rate() == 0
    }
}

/// Presentation ledger only. Original stock human route completes at
/// N+2+(count-1)*rate, or N+3 for rate0. One-frame nonzero-rate controls never
/// land on their last frame after a step. Native route rows validate this
/// estimate; it never participates in simulation admission.
pub fn player_placement_frames_to_complete(
    control: [i32; 3],
    _options: &GameOptions,
) -> Option<i32> {
    let [_, count, rate] = control;
    if rate == 0 {
        Some(3)
    } else if count > 1 && rate > 0 {
        Some(2i32.saturating_add(count.saturating_sub(1).saturating_mul(rate)))
    } else {
        None
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy)]
pub enum ConstructionEntry {
    Queued,
    Commenced,
    DeployReady,
    WatchingReady,
}

/// Test fixture: the state a placement route leaves a building in once its
/// Unlimbo queued Construction (`crate::sim::world::world_spawn::building_enter_idle_mode`) —
/// still queued after a player's PLACE, commenced by a computer yard's exit
/// (`0x00445329..0x0044533F`), or queued with the ready byte set by a deploy
/// (`0x0073984E`) — composed from the production verbs.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy)]
pub struct BuildingUp {
    control: [i32; 3],
    entry: ConstructionEntry,
}

#[cfg(any(test, feature = "test-support"))]
impl BuildingUp {
    pub const fn placed_by_player(control: [i32; 3], _now: i32) -> Self {
        Self {
            control,
            entry: ConstructionEntry::Queued,
        }
    }
    pub const fn placed_by_computer(control: [i32; 3], _now: i32) -> Self {
        Self {
            control,
            entry: ConstructionEntry::Commenced,
        }
    }
    pub const fn deployed(control: [i32; 3], _now: i32) -> Self {
        Self {
            control,
            entry: ConstructionEntry::DeployReady,
        }
    }
    pub const fn into_parts(self) -> ([i32; 3], ConstructionEntry) {
        (self.control, self.entry)
    }
    pub fn completing_in_ticks(ticks: i32, current_frame: i32) -> Self {
        assert!(ticks >= 1);
        if ticks == 1 {
            Self {
                control: crate::rules::buildup_asset_catalog::NO_BUILDUP,
                entry: ConstructionEntry::WatchingReady,
            }
        } else {
            Self::placed_by_computer([0, ticks, 1], current_frame)
        }
    }
}

/// Sale route bookkeeping; body, ready and mission state stay with their owners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingDown {
    undeploy_order: bool,
    // The admitted order may repack its AI-owned yard across later mission visits.
    delegated_owner: Option<crate::sim::intern::InternedId>,
}

impl std::hash::Hash for BuildingDown {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.undeploy_order.hash(hasher);
        if let Some(owner) = self.delegated_owner {
            b"delegated-redeploy".hash(hasher);
            owner.hash(hasher);
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackUpFrame {
    StageZero,
    StageOne,
    Waiting,
    Complete,
}
impl BuildingDown {
    pub const fn commenced(_now: i32, undeploy_order: bool) -> Self {
        Self {
            undeploy_order,
            delegated_owner: None,
        }
    }
    pub const fn with_delegated_owner(
        mut self,
        owner: crate::sim::intern::InternedId,
    ) -> Self {
        self.delegated_owner = Some(owner);
        self
    }
    pub const fn delegated_owner(self) -> Option<crate::sim::intern::InternedId> {
        self.delegated_owner
    }
    pub const fn undeploy_order(self) -> bool {
        self.undeploy_order
    }
    pub fn visit(self, status: &mut u32, ready: bool, has_upgrades: bool) -> PackUpFrame {
        match *status {
            // MissionSelling44AB4A returns before the ordinary44ABAC status
            // write. QueueGuard is refused while Selling, so later visits
            // remove the remaining levels before entering ordinary stage1.
            0 if has_upgrades => PackUpFrame::StageZero,
            0 => {
                *status = 1;
                PackUpFrame::StageZero
            }
            1 => PackUpFrame::StageOne,
            _ if ready => PackUpFrame::Complete,
            _ => PackUpFrame::Waiting,
        }
    }
}
