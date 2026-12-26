//! House orders (RFC 0001 section 6g): `order(house, ptr, len)`, and the
//! order results of section 6i.
//!
//! `order` checks the house, the command table (appendix 8.3) and the
//! per-frame limits, and queues the order in the calling module's slot. The
//! queue is module state: saved with the slot and hashed. The frame after
//! the call, the command step runs the frame's player commands first, then
//! each module's orders, mod before map and in issue order
//! ([`Simulation::run_ext_module_orders`]). Each order becomes the player
//! commands its house's player would send, executed by the same receiver
//! (`apply_command_with_overlays`) that executes received player commands,
//! so it passes the same checks against the state at that moment. A module
//! order is its house's own sender (`CommandSender::ModuleOrder`): under
//! custom control grants (shared houses) its house-wide commands need no
//! granted source, and its `QueueProduction` asks the prerequisites the
//! house's player would be asked (`production::buildable_by_player`), which
//! a computer house's own CanBuild skips. Orders never enter the network
//! command stream: every machine's modules issue them in lockstep, and
//! replays resimulate the modules.
//!
//! A client module's `client_send_order` (RFC 10, 6i) goes through the same
//! check ([`check_client_order`]) and becomes the same player commands
//! ([`CheckedOrder::commands`]); those enter the local player's command
//! stream like the player's own input (`app::ui_modules::local`).
//!
//! Commands of the table and the player commands they become:
//! - `Guard` with a cell is the player's area-guard click (`Command::Guard`
//!   with the cell, Foot ClickedAction_Cell `0x004D7E35..0x004D7E8B`);
//! - `Harvest` is the harvest click on a cell (`Command::clicked_mission`
//!   Harvest, the cell as destination);
//! - `Enter` is the entry click on the object: MEGAMISSION Enter, or Eaten
//!   at a `Grinding=` building, the object as destination;
//! - `UndeployBuilding` is the player's undeploy order; a Construction
//!   Yard's pack-up admits it as the house's player's while a module claims
//!   the house's `Production` (`CommandSender::ModuleOrder`,
//!   `world_commands::admission::command_delegates_yard_redeploy`);
//! - `SuspendProduction` is SUSPEND for the production category of the
//!   type (`production::category_for_object`);
//! - `TakeProduct` is the mobile PLACE (`Command::PlaceProducedMobile`,
//!   House Place_Production `0x004FB0E0`) of the factory kind's category:
//!   Infantry, Vehicle, Naval or Aircraft (kinds 2..5 of `FACTORY_KINDS`);
//! - `PlanWaypoint`, `PlanConnect` and `PlanCommit` are the house's player's
//!   Planning Mode input, executed by the PlanMgr receiver
//!   (`sim::world::planning`) as the player's records are. A waypoint is,
//!   for each unit, the MEGAMISSION the click of the command in `value`
//!   would send, with planning flag 1 and the target as NavComAux (append
//!   `0x00638120`); a connect is the click on a planned waypoint (`0x2A`,
//!   `0x00639740`/`0x00639800`), which on the unit's own path closes the
//!   loop there, checked and widened as the click is when it executes
//!   (`Simulation::house_connect_group`); a commit is leaving Planning Mode (`0x2B`, `0x00636CE0`),
//!   which starts the house's paths. Execute_DoList runs the paths' own
//!   dispatches for the computer house too, while modules run
//!   (`DoListHost::admits_ineligible`). The records carry the house's own
//!   command source (`house_planning_source`): under custom control grants
//!   the three commands answer `Unsupported`. `client_send_order` answers
//!   `Unsupported` for them: the player plans in Planning Mode.
//!
//! Results (RFC 6i "Order results"), for player commands and module orders
//! alike, raised after receiver application or execution-time admission refusal (vera20k-sim's
//! `raise_module_command_outcome`):
//! - `Commanded` on each actor of an applied command: `value` the command's
//!   appendix 8.3 number, `other` and `cell` its target, `value2` a serial
//!   the commands of one module order share, and the consecutive commands
//!   of one house with the same number and target (a player's click) share
//!   (vera20k-sim's `CommandSerial`), and `id` the issuer (`CommandIssuer`:
//!   0 `Player` for player-stream commands, 2 `SimModule` for house orders;
//!   the local client tags its own `client_send_order` arrivals as 1
//!   `ClientModule` on `SimEvent` delivery);
//! - `OrderSucceeded` (global, local provisional 1056, not an RFC-frozen
//!   number) once for an applied command with no actor subjects: a
//!   house-wide queue, place, take or other command whose `actors` are empty.
//!   `subject` is 0, `house` the issuing house, `value` the command number,
//!   `other`/`cell` its target, `value2` the same serial as `Commanded`, and
//!   `id` its issuer (0 `Player` or 2 `SimModule`). Actor commands keep
//!   `Commanded` per actor and never raise it; a refused command raises only
//!   `OrderRefused`;
//! - `OrderRefused` (global) for a refused command: once per actor, or
//!   once with subject 0 and `id` the type (TechnoType, or superweapon
//!   index) for a house-wide one; `house` the issuing house, `value` the
//!   number, `value2` the reason ([`CommandRefusal`]; a refusal the
//!   receiver names `Other` whose actor is no longer alive reads `Gone`).
//!
//! Residuals:
//! - `EjectBunker` answers `Unsupported`: it is a record no player input
//!   sends.
//! - No receiver refuses for credits, so no refusal is `CannotAfford`.
//! - `Enter` does not ask the entry click's What_Action rows
//!   (`Simulation::entry_click_action` reads the local player's control
//!   view): a target the click would answer NoEnter or Tote for still gets
//!   the Enter mission, which the unit's mission then gives up.
//! - Native AI gives missions directly, not through commands, so its units
//!   raise no `Commanded`. `CommandAllowed` narrowing a rally point to some
//!   producers still raises `Commanded` on every producer named.
//! - A player's `SuspendProduction`, `TakeProduct` and `SellWallAtCell`
//!   refusals carry `id` −1, as their records name no type.
//! - Planning Mode's waypoint, connect and commit records, the player's
//!   included, read as `PlanWaypoint`, `PlanConnect` and `PlanCommit`. The
//!   records a committed path dispatches at its waypoints (planning flag
//!   2) and node deletes raise neither event, nor do a player's other
//!   MEGAMISSION records that carry NavComAux, Ares' paid two-stage
//!   superweapon commands and commands without an 8.3 number. The PlanMgr receiver names no reason: a refused waypoint (a
//!   path at 16 waypoints, past its loop or a terminal waypoint) or connect
//!   reads `Other`. A shared-path `PlanWaypoint` appends to all members
//!   sharing that tail node whenever any member's append passes
//!   `CommandAllowed`.
//! - The orders and unit entries per module per frame are provisional
//!   (open question 7).
//! - `OrderSucceeded` is a module-trigger receipt only: it is not added to
//!   the fixed client `SimEvent` forwarded kinds, and its 1056 number is a
//!   local provisional extension rather than a frozen RFC assignment.

use super::client_outbox::SimExtClientOutbox;
use super::ext_slots_mut;
use super::triggers::SimExtTriggers;
use vera20k_wasm_ext::triggers::{EVENT_COMMANDED, EVENT_ORDER_REFUSED, EVENT_ORDER_SUCCEEDED};
use vera20k_wasm_ext::{
    Invalid, NAME_SUPER_WEAPON, NAME_TECHNO_TYPE, Order, SimHost, Status, command_issuer,
};

use super::{Host, ModuleEvent, ModuleSource, Reader, Ref, decode_ref};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{
    Command, CommandEnvelope, CommandRefusal, CommandSender, MegaMissionTarget,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_state::DueModuleOrder;
use crate::sim::ext_state::claims::DomainClaims;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::production::{ProductionCategory, category_for_object};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::entity_object_type;
use crate::sim::world::{
    FrameEffects, HousePlanningEdit, Simulation, encode_house_planning_record,
    house_planning_source,
};

pub use crate::sim::ext_state::order_types::*;

/// What a command takes in `target` (appendix 8.3 command table).
#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetKindSpec {
    None,
    Cell,
    Object,
    /// An object, a cell or nothing (`Guard`).
    Any,
}

/// What a command takes in `value`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ValueSpec {
    None,
    Techno,
    Building,
    SuperWeapon,
    /// A plain index of `FACTORY_KINDS`, not a reference (`TakeProduct`).
    FactoryKind,
}

/// A checked target.
#[derive(Clone, Copy)]
enum Target {
    None,
    Cell(u16, u16),
    Object(u64),
}

/// The command table row of `kind`: target, value, and whether it takes
/// units; `None` for a command this engine does not run.
const fn command_spec(kind: i32) -> Option<(TargetKindSpec, ValueSpec, bool)> {
    use TargetKindSpec as T;
    use ValueSpec as V;
    Some(match kind {
        0 | 4 | 8 | 21 | 26 => (T::Cell, V::None, true),
        1 | 3 | 17 | 18 | 25 => (T::Object, V::None, true),
        5 => (T::Any, V::None, true),
        2 | 6 | 7 | 13 | 14 | 16 | 20 | 23 | 24 => (T::None, V::None, true),
        9 | 10 | 11 => (T::None, V::Techno, false),
        12 => (T::Cell, V::Building, false),
        19 => (T::Cell, V::SuperWeapon, false),
        22 => (T::Cell, V::None, false),
        27 => (T::None, V::FactoryKind, false),
        // `PlanWaypoint` takes the target of the command in `value`
        // (`check_order`); `PlanConnect` a cell or an object.
        PLAN_WAYPOINT | PLAN_CONNECT => (T::Any, V::None, true),
        PLAN_COMMIT => (T::None, V::None, false),
        // 15 EjectBunker and unknown commands (module residuals).
        _ => return None,
    })
}

/// `PlanWaypoint`: a Planning Mode waypoint for the units (appendix 8.3).
const PLAN_WAYPOINT: i32 = 28;
/// `PlanConnect`: the units' Planning Mode click on a planned waypoint.
const PLAN_CONNECT: i32 = 29;
/// `PlanCommit`: the house leaves Planning Mode; its paths start.
const PLAN_COMMIT: i32 = 30;

/// The commands a `PlanWaypoint` can give at its waypoint: those whose
/// click in Planning Mode becomes a waypoint (`Simulation::
/// encode_planning_order_record`) and that name a place for it.
const WAYPOINT_COMMANDS: [i32; 10] = [0, 1, 3, 4, 5, 17, 18, 21, 25, 26];

/// Whether `kind` edits Planning Mode paths (`PlanWaypoint`,
/// `PlanConnect`, `PlanCommit`).
const fn plans(kind: i32) -> bool {
    matches!(kind, PLAN_WAYPOINT..=PLAN_COMMIT)
}

/// The same house authority applies when accepting an order and when
/// draining it. Domain claims describe native AI decisions that yield;
/// they do not grant a guest another seat or revoke a live seat by themselves.
pub(super) fn order_house_allowed(
    houses: &Houses,
    claims: &DomainClaims,
    source: ModuleSource,
    index: usize,
) -> bool {
    let Some(&owner) = houses.order().get(index) else {
        return false;
    };
    let Some(state) = houses.get(&owner) else {
        return false;
    };
    // Use lockstep house state, not the current client's local house.
    if state.is_human() || state.player_control() || state.is_defeated() {
        return false;
    }
    order_source_allowed(claims, source, index)
}

/// Whether the source may speak for this house at all. Do not issue a
/// rejection into another seat's receipt stream for an unauthenticated order.
fn order_source_allowed(claims: &DomainClaims, source: ModuleSource, index: usize) -> bool {
    match source {
        ModuleSource::Bot(seat) => claims.bot_house(seat) == Some(index),
        _ => !claims.is_bot_house(index),
    }
}

impl Host<'_, '_> {
    /// `order`: checks and queues one order.
    pub(super) fn queue_order(&mut self, house: i64, order: &Order) -> Result<Status, Invalid> {
        let Some(owner) = self.reader().house(house)? else {
            return Err(Invalid(format!("{house:#x} names no house")));
        };
        if self.sim.houses().get(&owner).is_none() {
            return Err(Invalid(format!("{house:#x} names no house")));
        }
        let Some(index) = self.sim.houses().index_of(owner) else {
            return Ok(Status::Gone);
        };
        if !order_house_allowed(
            self.sim.houses(),
            self.sim.ext_modules().claims(),
            self.source,
            index,
        ) {
            return Ok(Status::Refused);
        }
        if command_spec(order.kind).is_none() {
            return Ok(Status::Unsupported);
        }
        // Planning Mode records carry the house's own command source,
        // which custom control grants (and shared houses without one for
        // this house) do not give it.
        if plans(order.kind)
            && house_planning_source(self.sim.session(), self.sim.houses(), owner).is_none()
        {
            return Ok(Status::Unsupported);
        }
        let issued = self.orders.iter().filter(|o| o.frame == self.frame_now());
        let (count, units) = issued.fold((0, 0), |(n, u), o| (n + 1, u + o.units.len()));
        if count >= MAX_ORDERS_PER_FRAME || units + order.units.len() > MAX_UNITS_PER_FRAME {
            return Ok(Status::Refused);
        }
        let checked = if self.is_standard_player() {
            match check_client_order(
                self.sim.entities(),
                self.sim.session(),
                self.sim.houses(),
                self.rules,
                house,
                order,
            )? {
                Ok(checked) => checked,
                Err(status) => return Ok(status),
            }
        } else {
            match check_order(self.sim.session(), self.rules, order)? {
                Ok(checked) => checked,
                Err(status) => return Ok(status),
            }
        };
        // A standard player gets Gone for an object target it cannot see now,
        // exactly as for an object that does not exist; cells and explored
        // ground stay valid move/harvest destinations.
        if self.is_standard_player()
            && let Some(id) = checked.target_object()
            && !self.standard_view().is_some_and(|view| view.sees_object_id(id))
        {
            return Ok(Status::Gone);
        }
        if !planning_admits(self.sim, self.rules, owner, &checked) {
            return Ok(Status::Refused);
        }
        self.orders.push(PendingOrder {
            house: index,
            frame: self.frame_now(),
            command: checked.command,
            units: checked.units,
        });
        Ok(Status::Ok)
    }

    /// New synchronous submission protocol. The queue itself is the journal:
    /// its frame and ordinal survive existing saves, so retry does not append
    /// a second order. Sequence is over *all* accepted orders for this slot
    /// in this frame. Do not mix the legacy order API with a private cursor.
    pub(super) fn queue_order_at(&mut self, frame: u32, ordinal: u32, order: &Order)
        -> Result<(i64, Status), Invalid>
    {
        use vera20k_wasm_ext_abi::ingress_v1 as codes;
        let answer = |code| Ok((code, Status::Ok));
        if !self.is_standard_player() {
            return Ok((0, Status::Unsupported));
        }
        let Some(index) = self.seat_house() else { return Ok((0, Status::Gone)); };
        if !order_house_allowed(self.sim.houses(), self.sim.ext_modules().claims(), self.source, index) {
            return Ok((0, Status::Refused));
        }
        if frame != self.frame_now() { return answer(codes::STALE_FRAME); }
        let Some(&owner) = self.sim.houses().order().get(index) else { return Ok((0, Status::Gone)); };
        let ordinal = ordinal as usize;
        let current = self.orders.iter().filter(|pending| pending.frame == frame);
        let count = current.clone().count();
        if ordinal > count { return answer(codes::SEQUENCE_GAP); }
        if plans(order.kind) { return Ok((0, Status::Unsupported)); }
        let checked = match check_order(self.sim.session(), self.rules, order)? {
            Ok(checked) => checked,
            Err(status) => return Ok((0, status)),
        };
        // Dedup canonical semantic content, not caller memory addresses.
        // Do this before capacity checks: a retry of accepted work consumes
        // no extra slot, even when the queue is full.
        if ordinal < count {
            let old = current.clone().nth(ordinal).expect("counted");
            return answer(if old.house == index && old.command == checked.command && old.units == checked.units {
                codes::DUPLICATE
            } else { codes::CONFLICT });
        }
        // New protocol rejects a mixed/unowned actor list instead of
        // silently rewriting its identity before accepting the token.
        if checked.units.iter().any(|&id| !owns_unit(self.sim.entities(), owner, id)) {
            return Ok((0, Status::Refused));
        }
        let units = current.fold(0usize, |n, pending| n.saturating_add(pending.units.len()));
        if count >= MAX_ORDERS_PER_FRAME || units.saturating_add(checked.units.len()) > MAX_UNITS_PER_FRAME {
            return answer(codes::BACKPRESSURE);
        }
        // Real admission (including target sight and native planning checks)
        // and the same saved queue used by the legacy synchronous reference.
        // `order` also hands it to a recording of the match.
        let status = SimHost::order(self, super::house_ref(index), order)?;
        Ok((if status == Status::Ok { codes::QUEUED } else { 0 }, status))
    }

    fn frame_now(&self) -> u32 {
        self.sim.session().binary_frame()
    }
}

impl Reader<'_> {
    /// A waypoint's cell; `None` for a waypoint the map does not set.
    pub(crate) fn waypoint_cell(&self, number: i32) -> Option<(u16, u16)> {
        waypoint_cell(self.session, number)
    }
}

/// A waypoint's cell; `None` for a waypoint the map does not set.
pub(super) fn waypoint_cell(session: &ScenarioSession, number: i32) -> Option<(u16, u16)> {
    if !session.waypoint_is_valid(number) {
        return None;
    }
    let (x, y) = session.waypoint_cell(number)?;
    Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
}

/// An order checked against the command table (appendix 8.3): the one
/// check of `order` (RFC 6g) and `client_send_order` (RFC 10, 6i), so both
/// accept the same orders and turn them into the same player commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedOrder {
    command: OrderCommand,
    /// The unit entries as object IDs; empty for a house-wide command.
    units: Vec<u64>,
}

impl CheckedOrder {
    /// The units the order names (object IDs).
    pub fn units(&self) -> &[u64] {
        &self.units
    }

    /// A house-wide command (production, placement, superweapon, wall
    /// sale): the command table lists no units for it.
    pub fn house_wide(&self) -> bool {
        self.units.is_empty()
    }

    /// The target object ID when this order targets an object.
    pub fn target_object(&self) -> Option<u64> {
        match self.command {
            OrderCommand::MoveToObject(id)
            | OrderCommand::Attack(id)
            | OrderCommand::Guard(Some(id))
            | OrderCommand::CaptureBuilding(id)
            | OrderCommand::PlantC4(id)
            | OrderCommand::Enter(id)
            | OrderCommand::PlanConnectObject(id) => Some(id),
            _ => None,
        }
    }

    /// The player commands the order becomes, as the order's house's player
    /// would send them; `None` where a type the order names is gone.
    pub fn commands(&self, sim: &Simulation, rules: &RuleSet) -> Option<Vec<Command>> {
        order_commands(
            sim.entities(),
            sim.interner(),
            rules,
            &self.command,
            &self.units,
        )
    }
}

/// Checks `order` against the command table: target and value of the
/// listed kinds, unit entries exactly where the table lists units.
/// `Ok(Err(status))` for an order the table refuses (`Unsupported` for a
/// command this engine does not run, `NotFound` for a missing waypoint).
pub(crate) fn check_order(
    session: &ScenarioSession,
    rules: &RuleSet,
    order: &Order,
) -> Result<Result<CheckedOrder, Status>, Invalid> {
    let Some((target_spec, value_spec, takes_units)) = command_spec(order.kind) else {
        return Ok(Err(Status::Unsupported));
    };
    if order.kind == PLAN_WAYPOINT {
        return check_waypoint(session, rules, order);
    }
    if takes_units == order.units.is_empty() {
        return Ok(Err(Status::Refused));
    }
    let mut unit_ids = Vec::with_capacity(order.units.len());
    for &unit in &order.units {
        match decode_ref(unit)? {
            Some(Ref::Object(id)) => unit_ids.push(id),
            _ => return Ok(Err(Status::Refused)),
        }
    }
    let target = match (target_spec, decode_ref(order.target)?) {
        (TargetKindSpec::None | TargetKindSpec::Any, None) => Target::None,
        (TargetKindSpec::Object | TargetKindSpec::Any, Some(Ref::Object(id))) => Target::Object(id),
        (TargetKindSpec::Cell | TargetKindSpec::Any, Some(Ref::Cell { x, y })) => {
            Target::Cell(x, y)
        }
        (TargetKindSpec::Cell | TargetKindSpec::Any, Some(Ref::Waypoint(number))) => {
            match waypoint_cell(session, number) {
                Some((x, y)) => Target::Cell(x, y),
                None => return Ok(Err(Status::NotFound)),
            }
        }
        _ => return Ok(Err(Status::Refused)),
    };
    let value = if value_spec == ValueSpec::FactoryKind {
        // Infantry, Vehicle, Naval and Aircraft: a building or defense
        // is placed with `PlaceReadyBuilding`.
        match order.value {
            2..=5 => Some(order.value as u32),
            _ => return Ok(Err(Status::Refused)),
        }
    } else {
        match (value_spec, decode_ref(order.value)?) {
            (ValueSpec::None, None) => None,
            (
                ValueSpec::Techno | ValueSpec::Building,
                Some(Ref::Type {
                    kind: NAME_TECHNO_TYPE,
                    id,
                }),
            ) => {
                let object = i32::try_from(id)
                    .ok()
                    .and_then(|id| super::techno_type(rules, id))
                    .ok_or_else(|| Invalid(format!("no TechnoType {id}")))?;
                if value_spec == ValueSpec::Building
                    && object.category != crate::rules::object_type::ObjectCategory::Building
                {
                    return Ok(Err(Status::Refused));
                }
                Some(id)
            }
            (
                ValueSpec::SuperWeapon,
                Some(Ref::Type {
                    kind: NAME_SUPER_WEAPON,
                    id,
                }),
            ) => {
                if usize::try_from(id)
                    .ok()
                    .and_then(|i| rules.super_weapon_order.get(i))
                    .is_none()
                {
                    return Err(Invalid(format!("no SuperWeapon {id}")));
                }
                Some(id)
            }
            _ => return Ok(Err(Status::Refused)),
        }
    };
    let Some(command) = order_command(order.kind, target, value) else {
        return Ok(Err(Status::Refused));
    };
    Ok(Ok(CheckedOrder {
        command,
        units: unit_ids,
    }))
}

/// The checks Planning Mode's left press makes on the selection before
/// a waypoint or connect click (PlanMgr `0x0063A5A0`): no building and no
/// Aircraft without Phobos `ExtendedAircraftMissions` (`0x00639DA0`); and
/// for a waypoint, LeftUp's homogeneous selection (`0x00639040`): every
/// unit on no path, or all on one shared last waypoint, within the
/// planner's unit capacity. Other orders pass.
/// The selection is the house's units the order lists, as a player selects
/// only their own; others drop out at execution, as for every order. The
/// paths are read as they are at issue: this frame's and last frame's
/// orders have not run yet.
fn planning_admits(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    checked: &CheckedOrder,
) -> bool {
    use crate::sim::world::PlanningSelectionCheck;
    let selected = || owned_units(sim.entities(), owner, &checked.units);
    match checked.command {
        OrderCommand::PlanWaypoint(_) => {
            let units = selected();
            sim.planning_selection_refusal(&units, Some(rules))
                .is_none()
                && sim.planning_selection_check(&units) == PlanningSelectionCheck::Admit
                && sim.planning_house_has_capacity(owner, &units)
        }
        OrderCommand::PlanConnectCell(..) | OrderCommand::PlanConnectObject(_) => sim
            .planning_selection_refusal(&selected(), Some(rules))
            .is_none(),
        _ => true,
    }
}

/// Whether `(x, y)` fits in a native MegaMission cell token.
fn valid_plan_cell(x: u16, y: u16) -> bool {
    i16::try_from(x)
        .ok()
        .zip(i16::try_from(y).ok())
        .is_some_and(|(x, y)| MegaMissionTarget::Cell { x, y }.token().is_ok())
}

/// Whether `waypoint`'s target fits in a native PlanMgr record token.
fn valid_waypoint_target(waypoint: WaypointCommand) -> bool {
    match waypoint {
        WaypointCommand::Move(x, y)
        | WaypointCommand::AttackMove(x, y)
        | WaypointCommand::GuardArea(x, y)
        | WaypointCommand::ForceAttackCell(x, y)
        | WaypointCommand::Harvest(x, y) => valid_plan_cell(x, y),
        WaypointCommand::MoveToObject(id)
        | WaypointCommand::Attack(id)
        | WaypointCommand::GuardObject(id)
        | WaypointCommand::CaptureBuilding(id)
        | WaypointCommand::PlantC4(id)
        | WaypointCommand::Enter(id) => i32::try_from(id).is_ok(),
    }
}

/// `PlanWaypoint`: `value` names the command the waypoint gives, one of
/// [`WAYPOINT_COMMANDS`], and the order is checked as that command's
/// (target, units); `Guard` needs a target, as the waypoint is its place.
fn check_waypoint(
    session: &ScenarioSession,
    rules: &RuleSet,
    order: &Order,
) -> Result<Result<CheckedOrder, Status>, Invalid> {
    let Some(kind) = i32::try_from(order.value)
        .ok()
        .filter(|kind| WAYPOINT_COMMANDS.contains(kind))
    else {
        return Ok(Err(Status::Refused));
    };
    let given = Order {
        kind,
        value: 0,
        ..order.clone()
    };
    Ok(check_order(session, rules, &given)?.and_then(|checked| {
        let Some(waypoint) = WaypointCommand::from_order_command(&checked.command)
            .filter(|&w| valid_waypoint_target(w))
        else {
            return Err(Status::Refused);
        };
        Ok(CheckedOrder {
            command: OrderCommand::PlanWaypoint(waypoint),
            units: checked.units,
        })
    }))
}

/// `client_send_order`'s check (RFC 10, 6i): [`check_order`], then only the
/// units `house` (a house reference) owns stay, as a player's input names
/// only the player's own units. An order that lists units but keeps none is
/// `Refused`.
pub fn check_client_order(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    house: i64,
    order: &Order,
) -> Result<Result<CheckedOrder, Status>, Invalid> {
    let owner = match decode_ref(house)? {
        Some(Ref::House(index)) => houses.order().get(index).copied(),
        _ => None,
    };
    let Some(owner) = owner else {
        return Ok(Err(Status::Refused));
    };
    // The player plans paths in Planning Mode itself.
    if plans(order.kind) {
        return Ok(Err(Status::Unsupported));
    }
    let mut checked = match check_order(session, rules, order)? {
        Ok(checked) => checked,
        Err(status) => return Ok(Err(status)),
    };
    if checked.house_wide() {
        return Ok(Ok(checked));
    }
    checked.units = owned_units(entities, owner, &checked.units);
    if checked.units.is_empty() {
        return Ok(Err(Status::Refused));
    }
    Ok(Ok(checked))
}

/// The units of `units` that exist and belong to `owner`, in order.
fn owned_units(entities: &EntityStore, owner: InternedId, units: &[u64]) -> Vec<u64> {
    units
        .iter()
        .copied()
        .filter(|&id| owns_unit(entities, owner, id))
        .collect()
}

fn owns_unit(entities: &EntityStore, owner: InternedId, id: u64) -> bool {
    entities.get(id).is_some_and(|entity| entity.owner() == owner)
}

/// The command of a checked order; `None` where target and value do not fit.
fn order_command(kind: i32, target: Target, value: Option<u32>) -> Option<OrderCommand> {
    use OrderCommand as C;
    Some(match (kind, target, value) {
        (0, Target::Cell(x, y), _) => C::Move(x, y),
        (1, Target::Object(id), _) => C::MoveToObject(id),
        (2, ..) => C::Stop,
        (3, Target::Object(id), _) => C::Attack(id),
        (4, Target::Cell(x, y), _) => C::AttackMove(x, y),
        (5, Target::Object(id), _) => C::Guard(Some(id)),
        (5, Target::Cell(x, y), _) => C::GuardArea(x, y),
        (5, Target::None, _) => C::Guard(None),
        (6, ..) => C::DeployMcv,
        (7, ..) => C::UndeployBuilding,
        (8, Target::Cell(x, y), _) => C::SetRally(x, y),
        (9, _, Some(id)) => C::QueueProduction(id),
        (10, _, Some(id)) => C::SuspendProduction(id),
        (11, _, Some(id)) => C::CancelProductionByType(id),
        (12, Target::Cell(x, y), Some(id)) => C::PlaceReadyBuilding(id, x, y),
        (13, ..) => C::SellBuilding,
        (14, ..) => C::ToggleRepair,
        (16, ..) => C::UnloadPassengers,
        (17, Target::Object(id), _) => C::CaptureBuilding(id),
        (18, Target::Object(id), _) => C::PlantC4(id),
        (19, Target::Cell(x, y), Some(id)) => C::LaunchSuperWeapon(id, x, y),
        (20, ..) => C::ToggleInfantryDeploy,
        (21, Target::Cell(x, y), _) => C::ForceAttackCell(x, y),
        (22, Target::Cell(x, y), _) => C::SellWallAtCell(x, y),
        (23, ..) => C::Scatter,
        (24, ..) => C::TogglePrimaryFactory,
        (25, Target::Object(id), _) => C::Enter(id),
        (26, Target::Cell(x, y), _) => C::Harvest(x, y),
        (27, _, Some(kind)) => C::TakeProduct(kind),
        (PLAN_CONNECT, Target::Cell(x, y), _) if valid_plan_cell(x, y) => C::PlanConnectCell(x, y),
        (PLAN_CONNECT, Target::Object(id), _) if i32::try_from(id).is_ok() => {
            C::PlanConnectObject(id)
        }
        (PLAN_COMMIT, ..) => C::PlanCommit,
        _ => return None,
    })
}

/// Takes the orders due in this command step, each as the player commands
/// its house's player would send. Units that are gone or no longer belong
/// to the house drop out (RFC 6g "Validation"); a disabled slot's and a
/// defeated house's orders are dropped. A StandardPlayer's house must also
/// pass the same authority check as at submission.
/// A live authenticated StandardPlayer also receives a pre-dispatch refusal
/// for ordinary commands or actors removed at this boundary. Legacy modes
/// keep their previous no-receipt behaviour here.
#[allow(
    clippy::too_many_arguments,
    reason = "the narrow owners of ExtDriverVTable::take_due_orders"
)]
pub fn take_due_orders(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    ext_modules: &mut ExtModules,
    binary_frame: u32,
    tick: u64,
    rules: &RuleSet,
) -> Vec<DueModuleOrder> {
    let now = binary_frame;
    use crate::sim::ext_state::{DispatchState, OrderReceipt, OrderTicket};
    let async_session_allowed = session.game_mode() == crate::sim::scenario_session::ScenarioGameMode::Skirmish
        && !session.execution_topology().is_lockstep() && !session.replay_observer();
    // Resolve live preview slots before borrowing the mutable queue list.
    // Other targets cannot run a desktop worker at all.
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let async_live = std::collections::BTreeSet::<ModuleSource>::new();
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    let mut async_live = std::collections::BTreeSet::new();
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    if async_session_allowed {
        for slot in super::ext_slots(ext_modules) {
            if slot.module.bytes() == super::ASYNC_SLOT_MARKER
                && super::offline_async::live_for_drain(ext_modules, slot.source) {
                async_live.insert(slot.source);
            }
        }
    }
    let mut due = Vec::new();
    let mut cancelled = Vec::new();
    for slot in ext_slots_mut(ext_modules) {
        // A stopped slot normally has no queued orders. Fail closed even if
        // an inconsistent restored slot still contains them.
        let async_slot = slot.module.bytes() == super::ASYNC_SLOT_MARKER;
        if slot.disabled.is_some() || (async_slot && (!async_session_allowed || !async_live.contains(&slot.source))) {
            cancelled.extend(super::ingress::cancelled_orders(
                slot.source, now, std::mem::take(&mut slot.orders)));
            continue;
        }
        // Seal the ready set before any dispatch. The current frame stays
        // queued; no newly submitted work can extend this ready batch.
        let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut slot.orders)
            .into_iter()
            .partition(|order| order.frame != now);
        slot.orders = waiting;
        let source = slot.source;
        let mut ordinal_by_frame = std::collections::BTreeMap::<u32, u32>::new();
        for order in ready {
            let ordinal = ordinal_by_frame.entry(order.frame).or_default();
            due.push((source, *ordinal, order, async_slot));
            *ordinal = ordinal.saturating_add(1);
        }
    }
    // A recorded bot's orders come back through the seat that issued them.
    let mut recorded_ordinals = std::collections::BTreeMap::<(usize, u32), u32>::new();
    for order in ext_modules.recorded_bots_mut().take_due(now) {
        let Some(seat) = ext_modules.claims().bot_seat(order.house) else {
            continue;
        };
        let ordinal = recorded_ordinals.entry((order.house, order.frame)).or_default();
        due.push((ModuleSource::Bot(seat), *ordinal, order, false));
        *ordinal = ordinal.saturating_add(1);
    }
    for receipt in cancelled {
        super::ext_runtime_mut(ext_modules).receipt_journal.push(receipt);
    }
    let mut groups = Vec::new();
    for (source, ordinal, order, async_slot) in due {
        // Native journal only (not a guest-visible diagnostic). Record even
        // a vanished assignment, but never deliver it to a different guest.
        let receipt = source.is_bot();
        if receipt {
            groups.push(DueModuleOrder::ReceiptBegin(OrderReceipt {
                ticket: OrderTicket { source, house: order.house, frame: order.frame, ordinal },
                dispatch_frame: now, requested: order.units.len().max(1),
                applied: 0, refused: 0, state: DispatchState::NotDispatched,
            }));
        }
        'dispatch: {
            // The source must still own the right to address this house. If its
            // assignment changed, do not deliver an old command's details to a
            // different controller. Explicit grant generations are future work.
            if source.is_bot()
                && !order_source_allowed(ext_modules.claims(), source, order.house)
            {
                break 'dispatch;
            }
            let Some(&owner) = houses.order().get(order.house) else {
                break 'dispatch;
            };
            let standard = matches!(source, ModuleSource::Bot(seat)
                if ext_modules.claims().bot_policy_of_seat(seat)
                    .is_some_and(crate::skirmish_launch::BotSeatPolicy::is_standard_player));
            // Every other module keeps its rule: an accepted order runs
            // unless its house was defeated since (RFC 6g).
            let allowed = if standard {
                order_house_allowed(houses, ext_modules.claims(), source, order.house)
            } else {
                houses.get(&owner).is_some_and(|house| !house.is_defeated())
            };
            // A preview worker never acquires compatibility-policy authority
            // from a change of launch grant between queue and dispatch.
            if async_slot && !standard { break 'dispatch; }
            let units = if allowed {
                owned_units(entities, owner, &order.units)
            } else {
                Vec::new()
            };
            let envelopes = |commands: Vec<Command>| {
                commands
                    .into_iter()
                    .map(|command| CommandEnvelope::new(owner, tick, command))
                    .collect::<Vec<_>>()
            };
            if standard && (!allowed || units.len() != order.units.len()) {
                // Reuse exactly the ordinary order decoder for the refused
                // subset. No refused envelope will enter the native receiver.
                let rejected: Vec<_> = order.units.iter().copied()
                    .filter(|&id| !allowed || !owns_unit(entities, owner, id))
                    .collect();
                if let Some(commands) = order_commands(entities, interner, rules, &order.command, &rejected)
                    && !commands.is_empty()
                {
                    // Other is the existing public reason for an admission
                    // failure; the event layer normalizes dead actors to Gone.
                    groups.push(DueModuleOrder::Refused(envelopes(commands), CommandRefusal::Other));
                }
            }
            if !allowed || (standard && !order.units.is_empty() && units.is_empty()) {
                break 'dispatch;
            }
            if standard
                && let OrderCommand::Enter(target) = &order.command
                && entities.get(*target).is_none_or(|entity| {
                    matches!(entity.category(), crate::map::entities::EntityCategory::Unit
                        | crate::map::entities::EntityCategory::Aircraft)
                })
            {
                // The contextual submit is ordinary Enter, not a new saved
                // command. Recheck standard mobile entry (including a now
                // missing target) against the native Select entry row just
                // before dispatch. All other existing order kinds are unchanged.
                for actor in units {
                    let command = Command::clicked_mission(actor, MissionType::Enter, TargetKind::Entity(*target));
                    groups.push(DueModuleOrder::ContextEntry {
                        actor,
                        target: *target,
                        command: CommandEnvelope::new(owner, tick, command),
                    });
                }
                break 'dispatch;
            }
            let commands = match plan_edits(entities, interner, rules, &order.command, &units) {
                Some(Some(edits)) => Some(edits.iter().filter_map(|edit| {
                    let record = encode_house_planning_record(entities, session, houses, owner, edit)?;
                    Some(Command::PlanningRecord { record })
                }).collect()),
                Some(None) => None,
                None => order_commands(entities, interner, rules, &order.command, &units),
            };
            if let Some(commands) = commands
                && !commands.is_empty()
            {
                groups.push(DueModuleOrder::Ready(envelopes(commands)));
            }
        }
        if receipt { groups.push(DueModuleOrder::ReceiptEnd); }
    }
    groups
}

/// The Planning Mode edits of a `PlanWaypoint`, `PlanConnect` or
/// `PlanCommit` order: one per unit, as the house's player's click sends
/// one record per selected unit, or the house's commit. `None` for any
/// other order; `Some(None)` where a type the waypoint's command names is
/// gone.
fn plan_edits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    command: &OrderCommand,
    units: &[u64],
) -> Option<Option<Vec<HousePlanningEdit>>> {
    use OrderCommand as C;
    let connect = |target| {
        units
            .iter()
            .map(|&actor| HousePlanningEdit::Connect { actor, target })
            .collect()
    };
    Some(Some(match *command {
        C::PlanWaypoint(given) => {
            let inner = given.into_order_command();
            let Some(commands) = order_commands(entities, interner, rules, &inner, units) else {
                return Some(None);
            };
            commands
                .into_iter()
                .map(HousePlanningEdit::Waypoint)
                .collect()
        }
        // Cell words go bit for bit, as `encode_megamission_record` writes them.
        C::PlanConnectCell(x, y) => connect(MegaMissionTarget::Cell {
            x: x as i16,
            y: y as i16,
        }),
        C::PlanConnectObject(id) => match i32::try_from(id) {
            Ok(id) => connect(MegaMissionTarget::Object { id }),
            Err(_) => return Some(None),
        },
        C::PlanCommit => vec![HousePlanningEdit::Commit],
        _ => return None,
    }))
}

/// The player commands of one order.
fn order_commands(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    command: &OrderCommand,
    units: &[u64],
) -> Option<Vec<Command>> {
    use OrderCommand as C;
    let object = |id: u32| rules.all_objects().nth(usize::try_from(id).ok()?);
    let techno = |id: u32| interner.get(&object(id)?.id);
    let each = |make: &dyn Fn(u64) -> Command| units.iter().map(|&id| make(id)).collect();
    Some(match *command {
        C::Move(x, y) => each(&|entity_id| Command::Move {
            entity_id,
            target_rx: x,
            target_ry: y,
        }),
        C::MoveToObject(target_id) => each(&|entity_id| Command::MoveToObject {
            entity_id,
            target_id,
        }),
        C::Stop => each(&|entity_id| Command::Stop { entity_id }),
        C::Attack(target_id) => each(&|attacker_id| Command::Attack {
            attacker_id,
            target_id,
        }),
        C::AttackMove(x, y) => each(&|entity_id| Command::AttackMove {
            entity_id,
            target: None,
            destination: Some(TargetKind::Cell(x, y)),
        }),
        C::Guard(target) => each(&|entity_id| Command::Guard {
            entity_id,
            target: target.map(TargetKind::Entity),
        }),
        C::GuardArea(x, y) => each(&|entity_id| Command::Guard {
            entity_id,
            target: Some(TargetKind::Cell(x, y)),
        }),
        C::DeployMcv => each(&|entity_id| Command::DeployMcv { entity_id }),
        C::UndeployBuilding => each(&|entity_id| Command::UndeployBuilding { entity_id }),
        C::SetRally(rx, ry) => vec![Command::SetRally {
            rx,
            ry,
            producer_ids: units.to_vec(),
        }],
        C::QueueProduction(id) => vec![Command::QueueProduction {
            type_id: techno(id)?,
        }],
        C::SuspendProduction(id) => vec![Command::SuspendProduction {
            category: category_for_object(object(id)?),
        }],
        C::CancelProductionByType(id) => vec![Command::CancelProductionByType {
            type_id: techno(id)?,
            all: false,
        }],
        C::PlaceReadyBuilding(id, rx, ry) => vec![Command::PlaceReadyBuilding {
            type_id: techno(id)?,
            rx,
            ry,
        }],
        C::SellBuilding => each(&|entity_id| Command::SellBuilding { entity_id }),
        C::ToggleRepair => each(&|entity_id| Command::ToggleRepair { entity_id }),
        C::UnloadPassengers => each(&|transport_id| Command::UnloadPassengers { transport_id }),
        C::CaptureBuilding(target_building_id) => each(&|engineer_id| Command::CaptureBuilding {
            engineer_id,
            target_building_id,
        }),
        C::PlantC4(target_building_id) => each(&|attacker_id| Command::PlantC4 {
            attacker_id,
            target_building_id,
        }),
        C::LaunchSuperWeapon(id, target_rx, target_ry) => {
            let name = rules.super_weapon_order.get(usize::try_from(id).ok()?)?;
            vec![Command::LaunchSuperWeapon {
                sw_type_id: interner.get(name)?,
                target_rx,
                target_ry,
            }]
        }
        C::ToggleInfantryDeploy => each(&|entity_id| Command::ToggleInfantryDeploy { entity_id }),
        C::ForceAttackCell(target_rx, target_ry) => each(&|attacker_id| Command::ForceAttackCell {
            attacker_id,
            target_rx,
            target_ry,
        }),
        C::SellWallAtCell(x, y) => vec![Command::SellWallAtCell {
            x: x as i16,
            y: y as i16,
        }],
        C::Scatter => each(&|entity_id| Command::Scatter { entity_id }),
        C::TogglePrimaryFactory => each(&|entity_id| Command::TogglePrimaryFactory { entity_id }),
        C::Enter(target) => {
            // The entry click's mission: Eaten at a Grinder, else Enter.
            let grinder = entities
                .get(target)
                .filter(|entity| {
                    entity.category() == crate::map::entities::EntityCategory::Structure
                })
                .and_then(|entity| entity_object_type(interner, entity, rules))
                .is_some_and(|object| object.grinding);
            let mission = if grinder {
                MissionType::Eaten
            } else {
                MissionType::Enter
            };
            each(&|entity_id| {
                Command::clicked_mission(entity_id, mission, TargetKind::Entity(target))
            })
        }
        C::Harvest(x, y) => each(&|entity_id| {
            Command::clicked_mission(entity_id, MissionType::Harvest, TargetKind::Cell(x, y))
        }),
        // Planning Mode records need the house's command source:
        // `plan_edits`, which `client_send_order` never reaches.
        C::PlanWaypoint(_) | C::PlanConnectCell(..) | C::PlanConnectObject(_) | C::PlanCommit => {
            return None;
        }
        C::TakeProduct(kind) => vec![Command::PlaceProducedMobile {
            category: match kind {
                2 => ProductionCategory::Infantry,
                3 => ProductionCategory::Vehicle,
                4 => ProductionCategory::Ship,
                5 => ProductionCategory::Aircraft,
                _ => return None,
            },
        }],
    })
}

pub(crate) trait SimExtOrders {
    fn raise_module_command_outcome_impl(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        sender: CommandSender,
        command: &CommandEnvelope,
        outcome: Result<(), CommandRefusal>,
    );
}

impl SimExtOrders for Simulation {
    /// `Commanded`, `OrderRefused` and `OrderSucceeded` (RFC 0001 6i and the
    /// local provisional success receipt) for one command applied by the receiver
    /// or refused at admission or in the receiver. Nothing is read unless a module
    /// trigger listens.
    fn raise_module_command_outcome_impl(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        sender: CommandSender,
        command: &CommandEnvelope,
        outcome: Result<(), CommandRefusal>,
    ) {
        let listens = match outcome {
            Ok(()) => {
                self.trigger_runtime().module_listens(EVENT_COMMANDED)
                    || self.trigger_runtime().module_listens(EVENT_ORDER_SUCCEEDED)
            }
            Err(_) => self.trigger_runtime().module_listens(EVENT_ORDER_REFUSED),
        };
        if !listens {
            return;
        }
        let Some(request) = command_request(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.interner(),
            self.session(),
            self.houses(),
            self.resolved_terrain(),
            rules,
            &command.payload,
        ) else {
            return;
        };
        // The house that issued the order.
        let house = self
            .houses()
            .index_of(command.owner)
            .and_then(|index| u32::try_from(index).ok());
        if outcome.is_ok() {
            let key = (command.owner, request.number, request.other, request.cell);
            let frame = self.session().binary_frame();
            let serial = self.ext_modules_mut().command_serial(frame, key);
            let issuer = match sender {
                CommandSender::Player(_) => command_issuer::PLAYER,
                CommandSender::HouseOrder | CommandSender::ModuleOrder => {
                    command_issuer::SIM_MODULE
                }
            };
            if request.actors.is_empty() {
                let event = ModuleEvent {
                    other: request.other,
                    cell: request.cell,
                    value: i64::from(request.number),
                    value2: serial,
                    id: issuer,
                    house,
                    ..ModuleEvent::new(EVENT_ORDER_SUCCEEDED, 0)
                };
                for handle in self
                    .trigger_runtime()
                    .module_triggers()
                    .global(EVENT_ORDER_SUCCEEDED)
                {
                    self.offer_module_event(rules, frame_effects, handle, 0, &event);
                }
                return;
            }
            for &actor in &request.actors {
                let event = ModuleEvent {
                    other: request.other,
                    cell: request.cell,
                    value: i64::from(request.number),
                    value2: serial,
                    id: issuer,
                    ..ModuleEvent::new(EVENT_COMMANDED, actor)
                };
                self.raise_module_event_impl(rules, frame_effects, event);
            }
            return;
        }
        let Err(refusal) = outcome else {
            return;
        };
        let subjects = if request.actors.is_empty() {
            vec![0]
        } else {
            request.actors.clone()
        };
        for subject in subjects {
            // The receiver names what it checked; an actor that is no
            // longer alive explains an unnamed refusal.
            let gone = subject != 0 && !self.entities().is_active(subject);
            let reason = match refusal {
                CommandRefusal::Other if gone => CommandRefusal::Gone,
                reason => reason,
            };
            let event = ModuleEvent {
                other: request.other,
                cell: request.cell,
                value: i64::from(request.number),
                value2: reason as i64,
                id: if subject == 0 { request.id } else { -1 },
                house,
                ..ModuleEvent::new(EVENT_ORDER_REFUSED, subject)
            };
            // Client modules' `SimEvent` ([`super::client_outbox`]).
            self.forward_client_event(rules, &event);
            for handle in self
                .trigger_runtime()
                .module_triggers()
                .global(EVENT_ORDER_REFUSED)
            {
                self.offer_module_event(rules, frame_effects, handle, 0, &event);
            }
        }
    }
}

#[cfg(all(test, tests_sim_ext))]
#[path = "orders_plan_tests.rs"]
mod plan_tests;
