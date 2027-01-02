//! What the computer players decided, for a recording that plays without
//! them. Decisions are taken where they are made, before order admission,
//! construction, payment, placement and combat. No AI memory, entities, cash,
//! timers or random values come from this stream. Matches always use the
//! ordinary controllers; only a replay plays the stream.
//!
//! The original AI's attack teams are not decisions here. Their scripts are
//! part of the simulation and run again in a replay.
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_unit_choice::{HouseAiUnitChoices, UnitChoiceKind};
use crate::sim::base_plan::{BasePlanNode, unpack_base_plan_cell};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::ext_modules::module_claims;
use crate::sim::ext_state::ExtModules;
use crate::sim::ext_state::recorded::{RecordedBotInput, RecordedBots};
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::{FrameEffects, Simulation};
use crate::skirmish_launch::AiDifficulty;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use vera20k_wasm_ext_abi::{DOMAIN_FORCES, DOMAIN_PRODUCTION, DOMAIN_SUPER_WEAPONS};

const MAX_INPUTS: usize = 8192;
const MAX_NODES: usize = 4096;
const MAX_DRAWS: u16 = 1024;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Mode {
    #[default]
    Live,
    /// Captures while the frames keep the state hash of the live world, which
    /// an older recording is checked against.
    Capture,
    /// Captures a running match, whose frames hash what a replay can check.
    Record,
    Playback,
}

/// Opaque to the replay reader. The world admits these only at the
/// original point in the simulation, never through the player channel.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordedComputerInput(Input);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Input {
    Production {
        owner: InternedId,
        selection: Selection,
    },
    Refused {
        owner: InternedId,
        slot: u8,
        selection: Selection,
    },
    Site {
        owner: InternedId,
        product: u64,
        site: Option<(i16, i16)>,
        selection: Selection,
    },
    Naval {
        owner: InternedId,
    },
    Retry {
        owner: InternedId,
        tries: i32,
        types: Vec<i32>,
    },
    Reopen {
        owner: InternedId,
        building: i32,
    },
    Prioritize {
        owner: InternedId,
        building: i32,
    },
    Think {
        owner: InternedId,
    },
    LastStand {
        owner: InternedId,
        active: bool,
    },
    Orders(Vec<Vec<CommandEnvelope>>),
    /// A bankrupt house planned its economy again; `planned` is false when it
    /// gave up instead.
    Rebuild {
        owner: InternedId,
        planned: bool,
        selection: Selection,
    },
    // Appended to preserve the tags of existing recordings.
    HoldConverter { owner: InternedId, weapon: InternedId },
    VehicleHolds { owner: InternedId, ids: Vec<u64> },
}

/// What one frame's bots and computer players did.
#[derive(Clone, Debug, Default)]
pub struct FrameActions {
    pub bots: Vec<RecordedBotInput>,
    pub computers: Vec<RecordedComputerInput>,
    /// Why the frame cannot be played back without its controllers.
    pub error: Option<String>,
}

impl Input {
    fn kind(&self) -> &'static str {
        match self {
            Self::Production { .. } => "production",
            Self::Refused { .. } => "refused choice",
            Self::Site { .. } => "construction site",
            Self::Naval { .. } => "enable naval production",
            Self::Retry { .. } => "retry sites",
            Self::Reopen { .. } => "reopen site",
            Self::Prioritize { .. } => "prioritize building",
            Self::Think { .. } => "turn",
            Self::LastStand { .. } => "last stand",
            Self::Orders(_) => "orders",
            Self::Rebuild { .. } => "economy rebuild",
            Self::VehicleHolds { .. } => "vehicle holds",
            Self::HoldConverter { .. } => "reserve a charged converter",
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct ComputerInputs {
    mode: Mode,
    pending: VecDeque<Input>,
    error: Option<String>,
}

impl ComputerInputs {
    #[inline]
    pub(crate) fn playing(&self) -> bool {
        self.mode == Mode::Playback
    }

    #[inline]
    pub(crate) fn capturing(&self) -> bool {
        matches!(self.mode, Mode::Capture | Mode::Record)
    }

    fn push(&mut self, input: Input) {
        if self.pending.len() >= MAX_INPUTS {
            self.reject("too many computer decisions");
        } else {
            self.pending.push_back(input);
        }
    }

    fn reject(&mut self, why: impl Into<String>) {
        self.error.get_or_insert_with(|| why.into());
    }

    pub(crate) fn check(&self) -> Result<()> {
        if let Some(error) = &self.error {
            anyhow::bail!("{error}");
        }
        if !self.capturing()
            && let Some(input) = self.pending.front()
        {
            anyhow::bail!("unconsumed computer decision: {}", input.kind());
        }
        Ok(())
    }

    // An action replay has no private commander orders. Record the
    // decision where automatic fire would otherwise consume the charge.
    pub(crate) fn hold_converter(&mut self, owner: InternedId, weapon: InternedId, live: bool) -> bool {
        if self.playing() {
            if matches!(self.pending.front(), Some(Input::HoldConverter { owner:o, weapon:w })
                if *o==owner && *w==weapon)
            {
                self.pending.pop_front();
                return true;
            }
            return false;
        }
        if live && self.capturing() {
            self.push(Input::HoldConverter { owner, weapon });
        }
        live
    }

    pub(crate) fn record_groups(&mut self, groups: &[Vec<CommandEnvelope>]) {
        if self.capturing() && !groups.is_empty() {
            self.push(Input::Orders(groups.to_vec()));
        }
    }

    pub(crate) fn record_naval(&mut self, owner: InternedId) {
        if self.capturing() {
            self.push(Input::Naval { owner });
        }
    }

    pub(crate) fn record_reopen(&mut self, owner: InternedId, building: i32) {
        if self.capturing() {
            self.push(Input::Reopen { owner, building });
        }
    }

    pub(crate) fn record_priority(&mut self, owner: InternedId, building: i32) {
        if self.capturing() {
            self.push(Input::Prioritize { owner, building });
        }
    }

    pub(crate) fn record_retry(&mut self, owner: InternedId, tries: i32, types: Vec<i32>) {
        if !types.is_empty() && self.capturing() {
            self.push(Input::Retry {
                owner,
                tries,
                types,
            });
        }
    }
}

fn admits_commander(houses: &Houses, modules: &ExtModules, owner: InternedId, domain: i64) -> bool {
    houses
        .get(&owner)
        .is_some_and(|h| h.recorded_commander().is_some() && h.plays_commander())
        && !module_claims(houses, modules, owner, domain)
}

impl Simulation {
    /// Capture every controller's actions while an older recording plays.
    pub fn begin_action_capture(&mut self) -> Result<()> {
        self.begin_actions(Mode::Capture, false)
    }

    /// Record a match from its first frame, so that its replay needs neither
    /// the bots nor the computer players.
    pub fn begin_action_recording(&mut self) -> Result<()> {
        if self.computer_inputs.mode == Mode::Record {
            return Ok(());
        }
        ensure!(
            self.session.tick() == 0 && self.session.is_battle(),
            "only a new skirmish or network match records its actions"
        );
        self.begin_actions(Mode::Record, false)
    }

    /// Record a match that continues from a save, whose recording starts with
    /// the loaded world instead of a new one.
    pub fn resume_action_recording(&mut self) -> Result<()> {
        ensure!(
            self.session.is_offline_skirmish()
                && self.session.started()
                && !self.has_suspended_frame(),
            "only a loaded offline skirmish resumes its recording"
        );
        self.begin_actions(Mode::Record, true)
    }

    fn begin_actions(&mut self, mode: Mode, resumed: bool) -> Result<()> {
        ensure!(
            self.computer_inputs.mode == Mode::Live,
            "controller already bound"
        );
        self.ext_modules.begin_bot_capture(resumed)?;
        self.computer_inputs.mode = mode;
        Ok(())
    }

    /// Whether this match's recording carries its controllers' actions.
    pub fn records_actions(&self) -> bool {
        self.computer_inputs.mode == Mode::Record
    }

    /// The hash a recording of this world stores.
    pub fn recording_hash(&self) -> u64 {
        if self.computer_inputs.mode == Mode::Record {
            self.action_world_hash()
        } else {
            self.state_hash()
        }
    }

    /// Runs `read` on the world a playback of this recording holds now: the
    /// bots and commanders are away, and their recorded seats stand in. The
    /// match goes on with them afterwards, unchanged.
    pub(crate) fn as_playback<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> Result<T> {
        ensure!(self.records_actions(), "this match records no actions");
        self.computer_inputs.check()?;
        ensure!(
            self.computer_inputs.pending.is_empty(),
            "a computer decision waits to be recorded"
        );
        self.ext_modules.recorded_bots().check()?;
        let mut commanders = Vec::new();
        for owner in self.houses.order().to_vec() {
            if let Some(live) = self
                .houses
                .get_mut(&owner)
                .and_then(|house| house.lend_commander())
            {
                commanders.push((owner, live));
            }
        }
        let bots = self.ext_modules.lend_bots();
        // Every module of a match that records its actions is a bot, and a
        // bot's triggers only call the bot.
        let triggers = std::mem::take(self.trigger_runtime.module_triggers_mut());
        let recorder = std::mem::replace(
            &mut self.computer_inputs,
            ComputerInputs {
                mode: Mode::Playback,
                ..ComputerInputs::default()
            },
        );
        let result = read(self);
        self.computer_inputs = recorder;
        *self.trigger_runtime.module_triggers_mut() = triggers;
        self.ext_modules.return_bots(bots);
        for (owner, live) in commanders {
            if let Some(house) = self.houses.get_mut(&owner) {
                house.return_commander(live);
            }
        }
        Ok(result)
    }

    /// The actions of the frame that just completed.
    pub(crate) fn take_frame_actions(&mut self) -> FrameActions {
        if !self.computer_inputs.capturing() {
            return FrameActions::default();
        }
        let bots = self.ext_modules.recorded_bots_mut().take_inputs();
        let computers = self
            .computer_inputs
            .pending
            .drain(..)
            .map(RecordedComputerInput)
            .collect();
        let error = RecordedBots::check_bounds(&bots)
            .and_then(|()| self.computer_inputs.check())
            .err()
            .map(|error| format!("{error:#}"));
        FrameActions {
            bots,
            computers,
            error,
        }
    }

    /// Replace the controller but retain the seat. The game still consults
    /// its identity for economics, rule options and automatic responses.
    pub fn play_computer_inputs(&mut self) -> Result<()> {
        self.play_computer_inputs_with_crate_entry(true)
    }

    pub fn play_computer_inputs_with_crate_entry(&mut self, enabled: bool) -> Result<()> {
        ensure!(
            self.computer_inputs.mode == Mode::Live,
            "controller already bound"
        );
        for owner in self.houses.order().to_vec() {
            if let Some(house) = self.houses.get_mut(&owner)
                && house.plays_commander()
            {
                house.start_recorded_commander(house.commander_last_stand(), enabled);
            }
        }
        self.computer_inputs.mode = Mode::Playback;
        Ok(())
    }

    pub(crate) fn resume_computers(
        &mut self,
        fresh: &Self,
        recorded: &[Option<bool>],
    ) -> Result<()> {
        ensure!(
            fresh.playing_computer_inputs() && recorded.len() == self.houses.order().len(),
            "computer seat count differs"
        );
        for (id, &stance) in self.houses.order().to_vec().iter().zip(recorded) {
            let house = self
                .houses
                .get_mut(id)
                .ok_or_else(|| anyhow::anyhow!("unknown house"))?;
            // A player's seat has a computer only while one stands in there
            // (`crate::sim::stand_in`), whatever it has in the fresh world.
            let level = house.stand_in_level();
            ensure!(
                house.vera_commander().is_none()
                    && fresh.houses.get(id).is_some_and(|fresh| {
                        let commanded = if house.is_player_seat() {
                            level == Some(AiDifficulty::Vera)
                        } else {
                            fresh.recorded_commander().is_some()
                        };
                        fresh.is_player_seat() == house.is_player_seat()
                            && commanded == stance.is_some()
                    }),
                "computer identity differs"
            );
            if let Some(active) = stance {
                let crate_entry =
                    level.is_some() || fresh.houses[id].commander_allows_crate_entry();
                house.start_recorded_commander(active, crate_entry);
            }
        }
        self.computer_inputs.mode = Mode::Playback;
        Ok(())
    }

    pub fn playing_computer_inputs(&self) -> bool {
        self.computer_inputs.playing()
    }

    pub fn queue_computer_inputs(&mut self, inputs: &[RecordedComputerInput]) -> Result<()> {
        self.computer_inputs.check()?;
        ensure!(
            inputs.is_empty() || self.playing_computer_inputs(),
            "unexpected computer decisions"
        );
        ensure!(inputs.len() <= MAX_INPUTS, "computer input frame too large");
        let mut remaining = MAX_INPUTS;
        for RecordedComputerInput(input) in inputs {
            if let Input::Orders(groups) = input {
                ensure!(
                    !groups.is_empty() && groups.len() <= remaining,
                    "invalid order groups"
                );
                for group in groups {
                    ensure!(
                        !group.is_empty() && group.len() <= remaining,
                        "invalid order group"
                    );
                    remaining -= group.len();
                }
            }
        }
        self.computer_inputs
            .pending
            .extend(inputs.iter().map(|s| s.0.clone()));
        Ok(())
    }

    pub fn check_computer_inputs(&self) -> Result<()> {
        self.computer_inputs.check()
    }

    /// The original draw is consumed at this point, never injected by the
    /// recording. Army dice thereafter are private to the controller.
    pub fn commander_turn_seed(&mut self, owner: InternedId) -> u32 {
        if self.computer_inputs.capturing() {
            self.computer_inputs.push(Input::Think { owner });
        }
        self.draw_commander_dice_seed()
    }

    // A replay runs without the private task schedule. Record only a change
    // to its public hold orders, including the release of the last vehicle.
    pub fn record_vehicle_holds(
        &mut self,
        owner: InternedId,
        next: &crate::sim::commander_state::CommanderState,
    ) {
        if self.computer_inputs.capturing()
            && let Some(old) = self.houses.get(&owner).and_then(|h| h.vera_commander())
            && !old.held_vehicles().eq(next.held_vehicles())
        {
            self.computer_inputs.push(Input::VehicleHolds {
                owner,
                ids: next.held_vehicles().collect(),
            });
        }
    }

    pub fn record_commander_stance(&mut self, owner: InternedId, was: bool, active: bool) {
        if self.computer_inputs.capturing() && was != active {
            self.computer_inputs
                .push(Input::LastStand { owner, active });
        }
    }

    fn admits_order(&self, c: &CommandEnvelope) -> bool {
        use crate::sim::combat::TargetKind::{Cell, Entity};
        use crate::sim::mission::MissionType;
        use Command::*;
        let valid = |target: &Option<crate::sim::combat::TargetKind>| !matches!(target, Some(Cell(x,y)) if *x >= 512 || *y >= 512);
        let domain = match &c.payload {
            CancelProductionByType { .. }
            | SellBuilding { .. }
            | TogglePrimaryFactory { .. } => DOMAIN_FORCES | DOMAIN_PRODUCTION,
            Move {
                target_rx,
                target_ry,
                ..
            }
            | ForceAttackCell {
                target_rx,
                target_ry,
                ..
            } if *target_rx < 512 && *target_ry < 512 => DOMAIN_FORCES,
            LaunchSuperWeapon {
                target_rx,
                target_ry,
                ..
            } if *target_rx < 512 && *target_ry < 512 => DOMAIN_FORCES | DOMAIN_SUPER_WEAPONS,
            SetRally {
                rx,
                ry,
                producer_ids,
            } if *rx < 512 && *ry < 512 && (1..=MAX_INPUTS).contains(&producer_ids.len()) => {
                DOMAIN_FORCES | DOMAIN_PRODUCTION
            }
            MegaMission {
                mission: MissionType::Enter | MissionType::Eaten,
                target: None,
                destination: Some(Entity(_)),
                ..
            } => DOMAIN_FORCES,
            MegaMission {
                mission: MissionType::Harvest,
                target: None,
                destination: Some(Cell(x, y)),
                ..
            } if *x < 512 && *y < 512 => DOMAIN_FORCES,
            AttackMove {
                target,
                destination,
                ..
            } if valid(target) && valid(destination) => DOMAIN_FORCES,
            Guard { target, .. } if valid(target) => DOMAIN_FORCES,
            MoveToObject { .. }
            | Attack { .. }
            | Stop { .. }
            | DeployMcv { .. }
            | UndeployBuilding { .. }
            | EjectBunker { .. }
            | UnloadPassengers { .. }
            | CaptureBuilding { .. }
            | PlantC4 { .. }
            | ToggleInfantryDeploy { .. }
            | Scatter { .. } => DOMAIN_FORCES,
            _ => return false,
        };
        c.execute_tick == self.session.tick()
            && admits_commander(&self.houses, &self.ext_modules, c.owner, domain)
            && c.payload
                .interned_ids()
                .all(|id| (id.index() as usize) < self.interner.len())
    }

    pub(crate) fn play_commander_inputs(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut spawned = false;
        let mut thinkers = Vec::new();
        while let Some(input) = self.computer_inputs.pending.pop_front() {
            let admits = |owner, domain| {
                admits_commander(&self.houses, &self.ext_modules, owner, domain)
            };
            match input {
                Input::Production { .. } | Input::Refused { .. } | Input::Site { .. }
                | Input::HoldConverter { .. } => {
                    self.computer_inputs.pending.push_front(input);
                    break;
                }
                Input::Orders(groups)
                    if groups.iter().all(|group| {
                        group.first().is_some_and(|first| {
                            group
                                .iter()
                                .all(|c| c.owner == first.owner && self.admits_order(c))
                        })
                    }) =>
                {
                    spawned |= self.apply_house_order_groups(groups, rules, effects);
                }
                Input::Naval { owner } if admits(owner, DOMAIN_PRODUCTION) => {
                    self.allow_naval_production(owner);
                }
                Input::Retry {
                    owner,
                    tries,
                    types,
                } if admits(owner, DOMAIN_PRODUCTION)
                    && (1..=1024).contains(&tries)
                    && types.len() <= MAX_NODES
                    && types.iter().all(|&ty| rules.building_type_at(ty).is_some()) =>
                {
                    self.forgive_failed_base_sites(owner, tries, |ty| types.contains(&ty));
                }
                Input::Reopen { owner, building }
                    if admits(owner, DOMAIN_PRODUCTION)
                        && rules.building_type_at(building).is_some() =>
                {
                    self.reopen_lost_base_node(owner, building)
                }
                Input::Prioritize { owner, building }
                    if admits(owner, DOMAIN_PRODUCTION)
                        && self.houses[&owner].base_plan().nodes().len() < MAX_NODES
                        && rules.building_type_at(building).is_some() =>
                {
                    self.bring_base_building_forward(owner, building)
                }
                Input::Think { owner }
                    if !thinkers.contains(&owner)
                        && (admits(owner, DOMAIN_PRODUCTION)
                            || admits(owner, DOMAIN_FORCES)) =>
                {
                    thinkers.push(owner);
                    self.draw_commander_dice_seed();
                }
                Input::VehicleHolds { owner, ids } if thinkers.contains(&owner) => {
                    if !self.houses.get_mut(&owner).is_some_and(|h| h.restore_vehicle_holds(ids)) {
                        self.computer_inputs.reject("rejected computer input: vehicle holds");
                        break;
                    }
                }
                Input::LastStand { owner, active } if thinkers.contains(&owner) => {
                    if let Some(house) = self.houses.get_mut(&owner) {
                        house.use_recorded_commander(active);
                    }
                }
                other => {
                    self.computer_inputs
                        .reject(format!("rejected computer input: {}", other.kind()));
                    break;
                }
            }
        }
        spawned
    }
}

// Only the planner's proposed queue and ordered plan are transferred.
// Factories, paid costs, placed buildings and parallel reservations stay
// owned by the normal simulation.
type Bounds = (i32, i32, i32, i32);
const KINDS: [UnitChoiceKind; 4] = [
    UnitChoiceKind::Unit,
    UnitChoiceKind::NavalUnit,
    UnitChoiceKind::Infantry,
    UnitChoiceKind::Aircraft,
];

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Choices {
    units: HouseAiUnitChoices,
    building: i32,
    queue: Vec<i32>,
}

impl Choices {
    fn read(house: &HouseState) -> Self {
        Self {
            units: *house.ai_unit_choices(),
            building: house.ai_production().building_choice(),
            queue: house.ai_production().queued_buildings().to_vec(),
        }
    }

    fn apply(self, house: &mut HouseState, rules: &RuleSet) -> Result<()> {
        for kind in KINDS {
            let index = self.units.get(kind);
            ensure!(
                index == -1 || rules.type_array_at(kind.category(), index).is_some(),
                "unknown production choice"
            );
        }
        ensure!(
            self.building == -1 || rules.building_type_at(self.building).is_some(),
            "unknown building choice"
        );
        ensure!(
            self.queue
                .iter()
                .all(|&t| rules.building_type_at(t).is_some()),
            "unknown queued building"
        );
        ensure!(
            house
                .ai_production_mut()
                .select_recorded_buildings(self.building, &self.queue),
            "invalid building queue"
        );
        *house.ai_unit_choices_mut() = self.units;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanEdit {
    at: usize,
    remove: usize,
    insert: Vec<BasePlanNode>,
}

impl PlanEdit {
    fn between(a: &[BasePlanNode], b: &[BasePlanNode]) -> Option<Self> {
        if a == b {
            return None;
        }
        let at = a.iter().zip(b).take_while(|(a, b)| a == b).count();
        let same = a[at..]
            .iter()
            .rev()
            .zip(b[at..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        Some(Self {
            at,
            remove: a.len() - at - same,
            insert: b[at..b.len() - same].to_vec(),
        })
    }

    fn apply(self, house: &mut HouseState, rules: &RuleSet) -> Result<()> {
        let plan = house.base_plan_mut();
        let len = plan.nodes().len();
        ensure!(
            self.at <= len
                && self.remove <= len - self.at
                && self.insert.len() <= MAX_NODES
                && len - self.remove + self.insert.len() <= MAX_NODES,
            "invalid base plan edit"
        );
        for n in &self.insert {
            ensure!(
                (matches!(n.type_or_control, -2 | -1)
                    || rules.building_type_at(n.type_or_control).is_some())
                    && (0..=65535).contains(&n.retry_count)
                    && safe_cell(unpack_base_plan_cell(n.packed_cell)),
                "invalid planned building"
            );
        }
        for _ in 0..self.remove {
            plan.remove(self.at);
        }
        for (i, node) in self.insert.into_iter().enumerate() {
            plan.insert(self.at + i, node);
        }
        Ok(())
    }
}

fn safe_cell((x, y): (i16, i16)) -> bool {
    (0..512).contains(&x) && (0..512).contains(&y)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choices: Option<Choices>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    edit: Option<PlanEdit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bounds: Option<Bounds>,
    draws: u16,
}

impl Selection {
    fn empty(&self) -> bool {
        self.choices.is_none() && self.edit.is_none() && self.bounds.is_none() && self.draws == 0
    }

    fn apply(
        self,
        houses: &mut Houses,
        scenario_rng: &mut SimRng,
        rules: &RuleSet,
        owner: InternedId,
    ) -> Result<()> {
        ensure!(
            self.draws <= MAX_DRAWS,
            "computer random stream budget exceeded"
        );
        let house = houses
            .get_mut(&owner)
            .ok_or_else(|| anyhow::anyhow!("unknown computer"))?;
        if let Some(c) = self.choices {
            c.apply(house, rules)?;
        }
        if let Some(edit) = self.edit {
            edit.apply(house, rules)?;
        }
        if let Some((x, y, w, h)) = self.bounds {
            ensure!(
                (-512..512).contains(&x)
                    && (-512..512).contains(&y)
                    && (0..=1024).contains(&w)
                    && (0..=1024).contains(&h),
                "invalid perimeter"
            );
            house
                .base_reservation_mut()
                .commit_perimeter_expansion((x, y, w, h));
        }
        for _ in 0..self.draws {
            scenario_rng.next_u32();
        }
        Ok(())
    }
}

struct Before {
    choices: Choices,
    nodes: Vec<BasePlanNode>,
    bounds: Bounds,
    rng: SimRng,
}

impl Before {
    fn read(houses: &Houses, scenario_rng: &SimRng, owner: InternedId) -> Self {
        let h = &houses[&owner];
        Self {
            choices: Choices::read(h),
            nodes: h.base_plan().nodes().to_vec(),
            bounds: h.base_reservation().bounds(),
            rng: scenario_rng.clone(),
        }
    }

    fn finish(
        mut self,
        houses: &Houses,
        scenario_rng: &SimRng,
        owner: InternedId,
    ) -> Result<Selection> {
        let h = &houses[&owner];
        let choices = Choices::read(h);
        let bounds = h.base_reservation().bounds();
        // Includes the object-local turn generator. Never serialize it or
        // seek by changing RNG cursors. Playback consumes real draws.
        #[cfg(any(test, feature = "test-support"))]
        let _quiet = crate::sim::rng::untraced_draws();
        let mut draws = 0;
        while !self.rng.same_state_as(scenario_rng) {
            ensure!(
                draws < MAX_DRAWS,
                "computer selection consumed too many draws"
            );
            self.rng.next_u32();
            draws += 1;
        }
        Ok(Selection {
            choices: (choices != self.choices).then_some(choices),
            edit: PlanEdit::between(&self.nodes, h.base_plan().nodes()),
            bounds: (bounds != self.bounds).then_some(bounds),
            draws,
        })
    }
}

impl ComputerInputs {
    /// Whether this house's production decisions are recorded or played.
    #[inline]
    fn covers_production(
        &self,
        session: &ScenarioSession,
        houses: &Houses,
        ext_modules: &ExtModules,
        owner: InternedId,
    ) -> bool {
        self.mode != Mode::Live
            && houses.get(&owner).is_some_and(|house| {
                !house.is_controlled_by_human(session.rule_policy()) && !house.multiplay_passive()
            })
            && !module_claims(houses, ext_modules, owner, DOMAIN_PRODUCTION)
    }
}

impl Simulation {
    pub(crate) fn computer_production(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        kind: Option<UnitChoiceKind>,
        decide: impl FnOnce(&mut Self),
    ) {
        if !self.computer_inputs.covers_production(
            &self.session,
            &self.houses,
            &self.ext_modules,
            owner,
        ) {
            decide(self);
            return;
        }
        // Match ai_base_building::update_production_choices. The original
        // RA2 chooser runs every frame. A factory refusal is always immediate.
        if kind.is_none() && !rules.ra2() && self.session.binary_frame() % 8 != 0
            && !self.houses.get(&owner).is_some_and(|house| {
                crate::sim::ai_base_building::opening_production(&self.session, house, rules)
            })
        {
            return;
        }
        if self.computer_inputs.capturing() {
            let before = Before::read(&self.houses, &self.scenario_rng, owner);
            decide(self);
            match before.finish(&self.houses, &self.scenario_rng, owner) {
                Ok(selection) => {
                    if let Some(kind) = kind {
                        self.computer_inputs.push(Input::Refused {
                            owner,
                            slot: kind as u8,
                            selection,
                        });
                    } else if !selection.empty() {
                        self.computer_inputs
                            .push(Input::Production { owner, selection });
                    }
                }
                Err(error) => self.computer_inputs.reject(error.to_string()),
            }
            return;
        }
        // An unchanged periodic production choice has no input.
        if kind.is_none()
            && !matches!(self.computer_inputs.pending.front(),Some(Input::Production{owner:id,..}) if *id==owner)
        {
            return;
        }
        let selection = match self.computer_inputs.pending.pop_front() {
            Some(Input::Production {
                owner: id,
                selection,
            }) if id == owner && kind.is_none() => selection,
            Some(Input::Refused {
                owner: id,
                slot,
                selection,
            }) if id == owner
                && kind.map(|k| k as u8) == Some(slot)
                && selection.edit.is_none()
                && selection.bounds.is_none() =>
            {
                selection
            }
            _ => {
                self.computer_inputs
                    .reject("wrong computer production decision");
                return;
            }
        };
        if let Err(error) = selection.apply(&mut self.houses, &mut self.scenario_rng, rules, owner)
        {
            self.computer_inputs.reject(error.to_string());
        }
    }

    /// The plan of a house that starts its economy over. It weighs what the
    /// commander remembers, which a playback does not have.
    pub(crate) fn computer_rebuild(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        decide: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        if !self.computer_inputs.covers_production(
            &self.session,
            &self.houses,
            &self.ext_modules,
            owner,
        ) {
            return decide(self);
        }
        if self.computer_inputs.capturing() {
            let before = Before::read(&self.houses, &self.scenario_rng, owner);
            let planned = decide(self);
            match before.finish(&self.houses, &self.scenario_rng, owner) {
                Ok(selection) => self.computer_inputs.push(Input::Rebuild {
                    owner,
                    planned,
                    selection,
                }),
                Err(error) => self.computer_inputs.reject(error.to_string()),
            }
            return planned;
        }
        match self.computer_inputs.pending.pop_front() {
            Some(Input::Rebuild {
                owner: id,
                planned,
                selection,
            }) if id == owner => {
                if let Err(error) =
                    selection.apply(&mut self.houses, &mut self.scenario_rng, rules, owner)
                {
                    self.computer_inputs.reject(error.to_string());
                }
                planned
            }
            _ => {
                self.computer_inputs
                    .reject("missing computer economy rebuild");
                true
            }
        }
    }

    pub(crate) fn computer_site(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        product: u64,
        decide: impl FnOnce(&mut Self) -> Option<(i16, i16)>,
    ) -> Option<(i16, i16)> {
        if !self.computer_inputs.covers_production(
            &self.session,
            &self.houses,
            &self.ext_modules,
            owner,
        ) {
            return decide(self);
        }
        if self.computer_inputs.capturing() {
            let before = Before::read(&self.houses, &self.scenario_rng, owner);
            let site = decide(self);
            match before.finish(&self.houses, &self.scenario_rng, owner) {
                Ok(selection) => self.computer_inputs.push(Input::Site {
                    owner,
                    product,
                    site,
                    selection,
                }),
                Err(error) => self.computer_inputs.reject(error.to_string()),
            }
            return site;
        }
        match self.computer_inputs.pending.pop_front() {
            Some(Input::Site {
                owner: id,
                product: p,
                site,
                selection,
            }) if owner == id
                && product == p
                && (site.is_none_or(safe_cell)
                    || (site == Some(HOLD_SITE)
                        && selection.empty()
                        && admits_commander(&self.houses, &self.ext_modules, owner, DOMAIN_PRODUCTION)
                        && self.substrate.entities.get(product)
                            .filter(|entity| entity.owner() == owner)
                            .and_then(|entity| self.object_type(entity.type_ref(), rules))
                            .is_some_and(crate::sim::commander_bridge::stationary_refinery)))
                && selection.choices.is_none() =>
            {
                if let Err(error) =
                    selection.apply(&mut self.houses, &mut self.scenario_rng, rules, owner)
                {
                    self.computer_inputs.reject(error.to_string());
                    return None;
                }
                site
            }
            _ => {
                self.computer_inputs
                    .reject("missing or invalid computer construction site");
                None
            }
        }
    }
}

/// A commander deferred placement. This is consumed before any map lookup
/// and is never a valid cell for a base plan or an ordinary unit order.
pub(crate) const HOLD_SITE: (i16, i16) = (i16::MIN, i16::MIN);

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::base_plan::pack_base_plan_cell;

    fn scene() -> (Simulation, RuleSet, InternedId) {
        let mut sim = Simulation::with_seed(197);
        let owner = sim.interner.intern("Computer1");
        sim.houses
            .register(HouseState::new(owner, 0, Some(owner), false, 1000, 10));
        let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
        (sim, rules, owner)
    }

    #[test]
    fn converter_reservation_replays_once_for_the_correct_weapon() {
        let (mut sim, _, owner) = scene();
        let weapon = sim.interner.intern("Converter");
        let mut inputs = ComputerInputs { mode: Mode::Record, ..Default::default() };
        assert!(inputs.hold_converter(owner,weapon,true));
        assert!(!inputs.hold_converter(owner,weapon,false));
        inputs.mode=Mode::Playback;
        assert!(!inputs.hold_converter(weapon,owner,true));
        assert!(inputs.hold_converter(owner,weapon,false));
        assert!(!inputs.hold_converter(owner,weapon,true));
        inputs.check().unwrap();
    }

    #[test]
    fn deferred_placement_replays_without_admitting_negative_map_cells() {
        let (mut live, rules, owner) = scene();
        let mut ordinary = live.clone();
        let house = live.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
        let mut viewer = live.clone();
        live.begin_action_capture().unwrap();
        viewer.play_computer_inputs().unwrap();
        assert!(!safe_cell(HOLD_SITE));
        live.computer_site(&rules, owner, 77, |_| Some(HOLD_SITE));
        let tape = live.take_frame_actions().computers;
        viewer.queue_computer_inputs(&tape).unwrap();
        // A recorded commander cannot defer an unknown product.
        assert!(viewer.computer_site(&rules, owner, 77, |_| panic!()).is_none());
        assert!(viewer.check_computer_inputs().is_err());
        ordinary.play_computer_inputs().unwrap();
        ordinary.queue_computer_inputs(&tape).unwrap();
        assert!(ordinary.computer_site(&rules, owner, 77, |_| panic!()).is_none());
        assert!(ordinary.check_computer_inputs().is_err());
    }

    #[test]
    fn recorded_site_uses_the_right_stream_but_never_reruns_the_planner() {
        for inside in [false, true] {
            let (mut live, rules, owner) = scene();
            if inside {
                live.scenario_rng.begin_turn_streams(3);
                live.scenario_rng.enter_turn(77);
            }
            let mut viewer = live.clone();
            live.begin_action_capture().unwrap();
            viewer.play_computer_inputs().unwrap();
            let site = live.computer_site(&rules, owner, 77, |sim| {
                for _ in 0..7 {
                    sim.scenario_rng.next_u32();
                }
                sim.houses.get_mut(&owner).unwrap().base_plan_mut().insert(
                    0,
                    BasePlanNode {
                        type_or_control: -1,
                        packed_cell: pack_base_plan_cell(9, 13),
                        ..Default::default()
                    },
                );
                Some((9, 13))
            });
            let recorded = live.take_frame_actions().computers;
            assert_eq!(recorded.len(), 1);
            assert!(live.queue_computer_inputs(&recorded).is_err());
            viewer.queue_computer_inputs(&recorded).unwrap();
            assert!(viewer.check_computer_inputs().is_err());
            let actual = viewer.computer_site(&rules, owner, 77, |_| panic!("re-ran site choice"));
            viewer.check_computer_inputs().unwrap();
            assert_eq!(site, actual);
            assert!(viewer.scenario_rng.same_state_as(&live.scenario_rng));
            assert_eq!(
                viewer.houses[&owner].base_plan(),
                live.houses[&owner].base_plan()
            );
        }
    }

    #[test]
    fn a_recorded_rebuild_never_reruns_the_planner() {
        for planned in [true, false] {
            let (mut live, rules, owner) = scene();
            let mut viewer = live.clone();
            live.begin_action_capture().unwrap();
            viewer.play_computer_inputs().unwrap();
            let decided = live.computer_rebuild(&rules, owner, |sim| {
                sim.scenario_rng.next_u32();
                sim.houses.get_mut(&owner).unwrap().base_plan_mut().insert(
                    0,
                    BasePlanNode {
                        type_or_control: -1,
                        packed_cell: pack_base_plan_cell(9, 13),
                        ..Default::default()
                    },
                );
                planned
            });
            assert_eq!(decided, planned);
            let recorded = live.take_frame_actions().computers;
            viewer.queue_computer_inputs(&recorded).unwrap();
            let played = viewer.computer_rebuild(&rules, owner, |_| panic!("re-ran the plan"));
            viewer.check_computer_inputs().unwrap();
            assert_eq!(played, planned);
            assert!(viewer.scenario_rng.same_state_as(&live.scenario_rng));
            assert_eq!(
                viewer.houses[&owner].base_plan(),
                live.houses[&owner].base_plan()
            );
            // A recording without the decision is refused.
            viewer.computer_rebuild(&rules, owner, |_| panic!("re-ran the plan"));
            assert!(viewer.check_computer_inputs().is_err());
        }
    }

    #[test]
    fn recorded_opening_production_stops_on_the_same_frame_as_live() {
        let (mut live, rules, owner) = scene();
        let house = live.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
        let mut viewer = live.clone();
        live.begin_action_capture().unwrap();
        viewer.play_computer_inputs().unwrap();
        assert!(viewer.houses[&owner].plays_commander());
        assert!(viewer.houses[&owner].vera_commander().is_none());
        for (frame, expected) in [(3599, 1), (3600, 1), (3601, 0), (3608, 1)] {
            live.session.set_binary_frame_for_test(frame);
            viewer.session.set_binary_frame_for_test(frame);
            live.computer_production(&rules, owner, None, |sim| {
                sim.scenario_rng.next_u32();
            });
            let inputs = live.take_frame_actions().computers;
            assert_eq!(inputs.len(), expected, "frame {frame}");
            viewer.queue_computer_inputs(&inputs).unwrap();
            viewer.computer_production(&rules, owner, None, |_| panic!("replayed decision"));
            viewer.check_computer_inputs().unwrap();
            assert!(viewer.scenario_rng.same_state_as(&live.scenario_rng));
        }
    }

    #[test]
    fn sparse_and_refused_choices_do_not_consume_each_other() {
        let (mut sim, rules, owner) = scene();
        sim.play_computer_inputs().unwrap();
        let test = RecordedComputerInput(Input::Refused {
            owner,
            slot: UnitChoiceKind::Unit as u8,
            selection: Selection::default(),
        });
        sim.queue_computer_inputs(&[test]).unwrap();
        sim.computer_production(&rules, owner, None, |_| panic!("re-ran idle turn"));
        assert!(sim.check_computer_inputs().is_err());
        sim.computer_production(&rules, owner, Some(UnitChoiceKind::Unit), |_| {
            panic!("re-ran refusal")
        });
        sim.check_computer_inputs().unwrap();
        assert!(
            sim.computer_site(&rules, owner, 3, |_| panic!("re-ran missing site"))
                .is_none()
        );
        assert!(sim.check_computer_inputs().is_err());
    }

    #[test]
    fn held_vehicles_survive_recording_boundaries_and_release_once() {
        use crate::sim::commander_state::{Duty, UnitTask};
        let (mut live, rules, owner) = scene();
        let house = live.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
        let mut viewer = live.clone();
        live.begin_action_capture().unwrap();
        viewer.play_computer_inputs().unwrap();
        for (hold, changes, ride) in [
            (true, 1, false), (true, 0, false), (false, 1, false),
            (true, 1, true), (true, 0, true), (false, 1, true), (true, 1, true),
        ] {
            live.commander_turn_seed(owner);
            let mut state = live.houses[&owner].vera_commander().unwrap().clone();
            if ride {
                state.army.insertions = vec![crate::sim::commander_state::Insertion {
                    carrier: 7, passenger: 8, spy: true, boarded: true,
                    released: (!hold).then_some(2), ..Default::default()
                }];
            } else if hold {
                state.army.tasks.insert(7, UnitTask {
                    duty: Duty::Service, since: 1, confirmed: 1, resume_wave: None,
                });
            } else {
                state.army.tasks.remove(&7);
            }
            live.record_vehicle_holds(owner, &state);
            let seat = live.houses.get_mut(&owner).unwrap();
            *seat.vera_commander_mut().unwrap() = state;
            let loan = seat.lend_commander().unwrap();
            assert_eq!(seat.holds_vehicle(7), hold);
            seat.return_commander(loan);
            assert!(seat.recorded_holds().is_empty());
            let actions = live.take_frame_actions().computers;
            assert_eq!(actions.len(), 1 + changes);
            viewer.queue_computer_inputs(&actions).unwrap();
            viewer.run_vera_commanders(&rules, &mut FrameEffects::empty());
            viewer.check_computer_inputs().unwrap();
            assert_eq!(viewer.houses[&owner].holds_vehicle(7), hold);
            assert_eq!(live.action_world_hash(), viewer.action_world_hash());
        }
        for sim in [&mut live, &mut viewer] {
            assert!(sim.houses[&owner].holds_vehicle(7));
            sim.claim_for_test("Computer1", vera20k_wasm_ext_abi::DOMAIN_FORCES as u8, &rules);
            assert!(!sim.houses[&owner].holds_vehicle(7));
        }
        assert_eq!(live.action_world_hash(), viewer.action_world_hash());
    }

    #[test]
    fn a_recorded_commander_is_a_seat_without_a_brain() {
        let (mut sim, rules, owner) = scene();
        sim.play_computer_inputs().unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .start_recorded_commander(false, false);
        assert!(sim.houses[&owner].plays_commander());
        assert!(sim.houses[&owner].vera_commander().is_none());
        let mut rng = sim.scenario_rng.clone();
        rng.next_u32();
        let inputs = [
            RecordedComputerInput(Input::Think { owner }),
            RecordedComputerInput(Input::VehicleHolds { owner, ids: vec![9] }),
            RecordedComputerInput(Input::LastStand {
                owner,
                active: true,
            }),
        ];
        sim.queue_computer_inputs(&inputs).unwrap();
        sim.run_vera_commanders(&rules, &mut FrameEffects::empty());
        sim.check_computer_inputs().unwrap();
        assert!(sim.houses[&owner].commander_last_stand());
        assert!(sim.houses[&owner].holds_vehicle(9));
        assert!(!sim.houses[&owner].holds_vehicle(10));
        let house = sim.houses.get_mut(&owner).unwrap();
        assert!(!house.restore_vehicle_holds(vec![5, 5]));
        assert!(!house.restore_vehicle_holds(vec![8, 5]));
        assert_eq!(house.recorded_holds(), &[9]);
        assert!(rng.same_state_as(&sim.scenario_rng));
        // Another frame with no orders must not fall back to a native controller.
        sim.run_vera_commanders(&rules, &mut FrameEffects::empty());
        assert!(rng.same_state_as(&sim.scenario_rng));
        let (mut next, _, _) = scene();
        assert!(next.resume_computers(&sim, &[None]).is_err());
        next.resume_computers(&sim, &[Some(true)]).unwrap();
        assert!(next.houses[&owner].commander_last_stand());
        assert!(next.houses[&owner].vera_commander().is_none());
        assert!(!next.houses[&owner].commander_allows_crate_entry());
    }

    #[test]
    fn a_match_goes_on_with_its_controllers_after_a_minute_is_taken() {
        let (mut sim, _, owner) = scene();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .return_commander(Default::default());
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.begin_action_recording().unwrap();
        sim.module_triggers_mut().bind_cell(1, (3, 4));
        let triggers = sim.trigger_runtime.module_triggers().clone();
        let hash = sim.state_hash();
        sim.as_playback(|world| {
            assert!(world.houses[&owner].plays_commander());
            assert!(world.houses[&owner].vera_commander().is_none());
            assert_eq!(*world.trigger_runtime.module_triggers(), Default::default());
        })
        .unwrap();
        assert!(sim.houses[&owner].vera_commander().is_some());
        assert_eq!(*sim.trigger_runtime.module_triggers(), triggers);
        assert!(sim.records_actions());
        assert_eq!(sim.state_hash(), hash);
    }

    #[test]
    fn commands_cannot_escape_their_house_tick_or_channel() {
        let (mut sim, rules, owner) = scene();
        sim.play_computer_inputs().unwrap();
        let other = sim.interner.intern("Player");
        sim.houses
            .register(HouseState::new(other, 1, Some(other), true, 2000, 10));
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .use_recorded_commander(false);
        let mut command =
            CommandEnvelope::new(owner, sim.session.tick(), Command::Stop { entity_id: 1 });
        assert!(sim.admits_order(&command));
        command.execute_tick += 1;
        assert!(!sim.admits_order(&command));
        command.execute_tick -= 1;
        command.owner = other;
        assert!(!sim.admits_order(&command));
        command.owner = owner;
        command.payload = Command::Move {
            entity_id: 1,
            target_rx: u16::MAX,
            target_ry: 42,
        };
        assert!(!sim.admits_order(&command));
        use crate::rules::mission_data::MissionType;
        use crate::sim::combat::TargetKind;
        command.payload = Command::clicked_mission(1, MissionType::Eaten, TargetKind::Entity(2));
        assert!(sim.admits_order(&command));
        command.payload = Command::clicked_mission(1, MissionType::Eaten, TargetKind::Cell(3, 4));
        assert!(!sim.admits_order(&command));
        command.payload = Command::Destruct;
        assert!(!sim.admits_order(&command));
        let input = RecordedComputerInput(Input::Orders(vec![vec![command]]));
        sim.queue_computer_inputs(&[input]).unwrap();
        sim.run_vera_commanders(&rules, &mut FrameEffects::empty());
        assert!(sim.check_computer_inputs().is_err());
    }

    #[test]
    fn recorded_primary_change_selects_the_same_factory_once() {
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=WORKS\n[WORKS]\nStrength=800\nFactory=UnitType\n",
        ))
        .unwrap();
        let mut live = rival_arena(&rules, 27);
        let owner = live.interner.get("Russians").unwrap();
        let house = live.houses.get_mut(&owner).unwrap();
        house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
        house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
        let ids = [10, 18].map(|x| {
            live.spawn_object("WORKS", "Russians", x, 16, 0, &rules)
                .unwrap()
        });
        let mut viewer = live.clone();
        live.begin_action_capture().unwrap();
        viewer.play_computer_inputs().unwrap();
        live.apply_house_order_groups(
            vec![vec![CommandEnvelope::new(
                owner,
                live.session.tick(),
                Command::TogglePrimaryFactory { entity_id: ids[1] },
            )]],
            &rules,
            &mut FrameEffects::empty(),
        );
        let tape = live.take_frame_actions().computers;
        assert_eq!(tape.len(), 1);
        viewer.queue_computer_inputs(&tape).unwrap();
        viewer.run_vera_commanders(&rules, &mut FrameEffects::empty());
        viewer.check_computer_inputs().unwrap();
        for game in [&live, &viewer] {
            assert_eq!(
                ids.map(|id| game.production().is_primary_factory(id)),
                [false, true]
            );
        }
    }

    #[test]
    fn replayed_orders_respect_each_module_claim() {
        for domain in [DOMAIN_FORCES, DOMAIN_PRODUCTION, DOMAIN_SUPER_WEAPONS] {
            let (mut sim, rules, owner) = scene();
            sim.play_computer_inputs().unwrap();
            sim.houses
                .get_mut(&owner)
                .unwrap()
                .use_recorded_commander(false);
            let sw_type_id = sim.interner.intern("Storm");
            assert_eq!(
                sim.claim_for_test("Computer1", domain as u8, &rules),
                vera20k_wasm_ext_abi::Status::Ok,
            );
            let allows =
                |cmd| sim.admits_order(&CommandEnvelope::new(owner, sim.session.tick(), cmd));
            assert_eq!(
                allows(Command::Stop { entity_id: 1 }),
                domain != DOMAIN_FORCES
            );
            assert_eq!(
                allows(Command::SetRally {
                    producer_ids: vec![1],
                    rx: 9,
                    ry: 12
                }),
                domain == DOMAIN_SUPER_WEAPONS,
            );
            assert_eq!(
                allows(Command::SellBuilding { entity_id: 1 }),
                domain == DOMAIN_SUPER_WEAPONS,
            );
            assert_eq!(
                allows(Command::TogglePrimaryFactory { entity_id: 1 }),
                domain == DOMAIN_SUPER_WEAPONS,
            );
            assert_eq!(
                allows(Command::LaunchSuperWeapon {
                    sw_type_id,
                    target_rx: 9,
                    target_ry: 12
                }),
                domain == DOMAIN_PRODUCTION,
            );
        }
    }

    #[test]
    fn naval_and_reopened_sites_round_trip_without_a_commander() {
        let (mut sim, _, owner) = scene();
        let rules =
            RuleSet::from_ini(&IniFile::from_str("[BuildingTypes]\n0=YARD\n[YARD]\n")).unwrap();
        let house = sim.houses.get_mut(&owner).unwrap();
        house.ai_production_mut().forbid_naval();
        house.base_plan_mut().insert(
            0,
            BasePlanNode {
                type_or_control: 0,
                packed_cell: pack_base_plan_cell(6, 9),
                filled: true,
                retry_count: 4,
            },
        );
        let mut viewer = sim.clone();
        viewer.play_computer_inputs().unwrap();
        viewer
            .houses
            .get_mut(&owner)
            .unwrap()
            .use_recorded_commander(false);
        sim.begin_action_capture().unwrap();
        sim.allow_naval_production(owner);
        sim.reopen_lost_base_node(owner, 0);
        sim.forgive_failed_base_sites(owner, 3, |ty| ty == 0);
        let tape = sim.take_frame_actions().computers;
        assert_eq!(tape.len(), 3);
        viewer.queue_computer_inputs(&tape).unwrap();
        viewer.run_vera_commanders(&rules, &mut FrameEffects::empty());
        viewer.check_computer_inputs().unwrap();
        let original = &sim.houses[&owner];
        let after = &viewer.houses[&owner];
        assert!(after.ai_production().naval_allowed());
        assert_eq!(after.base_plan(), original.base_plan());
        let node = &after.base_plan().nodes()[0];
        assert!(!node.filled);
        assert_eq!((node.packed_cell, node.retry_count), (0, 0));
        assert!(after.vera_commander().is_none());
    }

    #[test]
    fn invalid_plans_and_unbounded_draw_counts_are_refused() {
        let (mut sim, rules, owner) = scene();
        let h = sim.houses.get_mut(&owner).unwrap();
        for edit in [
            PlanEdit {
                at: usize::MAX,
                remove: 0,
                insert: vec![],
            },
            PlanEdit {
                at: 0,
                remove: usize::MAX,
                insert: vec![],
            },
            PlanEdit {
                at: 0,
                remove: 0,
                insert: vec![BasePlanNode {
                    type_or_control: i32::MAX,
                    ..Default::default()
                }],
            },
            PlanEdit {
                at: 0,
                remove: 0,
                insert: vec![BasePlanNode {
                    type_or_control: -1,
                    packed_cell: u32::MAX,
                    ..Default::default()
                }],
            },
        ] {
            assert!(edit.apply(h, &rules).is_err());
            assert!(h.base_plan().nodes().is_empty());
        }
        let before = sim.scenario_rng.clone();
        let selection = Selection {
            draws: u16::MAX,
            ..Default::default()
        };
        assert!(selection
            .apply(&mut sim.houses, &mut sim.scenario_rng, &rules, owner)
            .is_err());
        assert!(before.same_state_as(&sim.scenario_rng));
    }
}
