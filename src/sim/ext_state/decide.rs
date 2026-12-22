//! Decision-request types and builders for `ExtModules`, and the
//! `ProductionAllowed` step's kept answers.

use vera20k_wasm_ext_abi::decide::{
    EVENT_COMMAND_ALLOWED, EVENT_DEFEAT, EVENT_PRODUCTION_QUEUED, ResultArea,
};
use vera20k_wasm_ext_abi::triggers::EventDef;

use super::ModuleEvent;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::command::Command;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::{ProductionAnswers, TriggerRuntime};
use crate::sim::world::Simulation;

/// One decision (module docs), asked where the engine commits a result.
/// The point builds it from the owners it holds, and nothing without a
/// decider (`TriggerRuntime::module_decides`). The first caller holding the
/// world answers it ([`Simulation::decide`]), since each link's handler
/// reads the world through the module host; the point's own code then
/// applies the [`Decided`] answer.
///
/// Boxed: a point on the damage chain's recursion (`commit_entity`) holds
/// it as one pointer, so the chain's frames do not grow with it.
pub struct DecideAsk<'r>(pub Box<Ask<'r>>);

/// What a [`DecideAsk`] asks.
pub struct Ask<'r> {
    pub event: ModuleEvent,
    /// The event's house index, or `None` for the trigger's house.
    pub house: Option<u32>,
    /// The bound TechnoType, or `None` for the subject's type.
    pub type_id: Option<u32>,
    pub native: i64,
    /// The result a link that could not be asked passes on in place of the
    /// previous one.
    pub cached: Option<i64>,
    /// Each link's record `value` and `value2` (`DamageIncoming`).
    pub shape: Option<Box<LinkShape<'r>>>,
    /// [`ResultArea::none`] for the kinds without a result area.
    pub area: ResultArea,
    /// Validates an answer for the kind, returning `None` to reject it.
    pub accept: Box<dyn Fn(i64) -> Option<i64> + 'r>,
}

impl<'r> DecideAsk<'r> {
    /// `event` with the native result `native`; `accept` validates each
    /// link's answer for the kind.
    pub fn new(event: ModuleEvent, native: i64, accept: impl Fn(i64) -> Option<i64> + 'r) -> Self {
        Self(Box::new(Ask {
            event,
            house: None,
            type_id: None,
            native,
            cached: None,
            shape: None,
            area: ResultArea::none(),
            accept: Box::new(accept),
        }))
    }

    /// For house index `house`, not the trigger's.
    pub fn for_house(mut self, house: u32) -> Self {
        self.0.house = Some(house);
        self
    }

    /// For TechnoType `type_id`, not the subject's.
    pub fn for_type(mut self, type_id: u32) -> Self {
        self.0.type_id = Some(type_id);
        self
    }

    /// A link that could not be asked passes `cached` on, when set.
    pub fn cached(mut self, cached: Option<i64>) -> Self {
        self.0.cached = cached;
        self
    }

    /// A kind with a result area (`Fire`, `Launch`, `ProjectileFrame`,
    /// `MissionStep`, `MoveFrame`, `PathFound`) going in holding `native`,
    /// the native result's bytes (or none).
    pub(crate) fn with_area(mut self, native: Vec<u8>) -> Self {
        self.0.area = ResultArea::of(self.0.event.kind, native);
        self
    }

    /// Each link's record `value` and `value2` from `shape`, given the
    /// link's trigger event and its `previous` (`DamageIncoming`).
    pub(crate) fn shaped(mut self, shape: impl Fn(&EventDef, i64) -> (i64, i64) + 'r) -> Self {
        self.0.shape = Some(Box::new(shape));
        self
    }
}

/// A decision's result ([`Simulation::decide`]).
#[derive(Default)]
pub struct Decided {
    /// The last accepted answer; `None` leaves the native result in place.
    pub answer: Option<i64>,
    /// Some link was `Link::Unasked`.
    pub unasked: bool,
    /// The result area as the last accepted link left it, cut to the bytes
    /// its answer uses; as it went in when no link answered.
    pub area: Vec<u8>,
}

impl Decided {
    /// A yes/no kind's refusal: an answer of 0.
    pub(crate) fn refuses(&self) -> bool {
        self.answer == Some(0)
    }

    /// `Defeat`'s outcome: false when a decider vetoes or could not be
    /// asked; the gate asks again next frame.
    pub(crate) fn defeats(&self) -> bool {
        !self.unasked && !self.refuses()
    }
}

/// A link's record `value` and `value2` from its trigger's event and its
/// `previous` (`DecideAsk::shaped`).
pub type LinkShape<'s> = dyn Fn(&EventDef, i64) -> (i64, i64) + 's;

/// `ProductionQueued` for `owner` adding `object` (module docs): the
/// request, `None` without a decider or for a type or house it cannot name.
/// A refusal ([`Decided::refuses`]) fails the request.
pub(crate) fn production_queued_ask(
    trigger_runtime: &TriggerRuntime,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_PRODUCTION_QUEUED) {
        return None;
    }
    let (Some(type_id), Some(house)) = (
        rules
            .type_handle_in_category(object.category, &object.id)
            .map(|handle| handle.0),
        houses.index_of(owner),
    ) else {
        return None;
    };
    let event = ModuleEvent {
        id: type_id as i32,
        ..ModuleEvent::new(EVENT_PRODUCTION_QUEUED, 0)
    };
    Some(
        DecideAsk::new(event, 1, allow)
            .for_house(house as u32)
            .for_type(type_id),
    )
}

/// `Defeat` for `owner` (module docs): the request, `None` without a
/// decider or for a house it cannot name ([`Decided::defeats`]).
pub(crate) fn defeat_ask(
    trigger_runtime: &TriggerRuntime,
    houses: &Houses,
    owner: InternedId,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_DEFEAT) {
        return None;
    }
    let house = houses.index_of(owner)?;
    Some(DecideAsk::new(ModuleEvent::new(EVENT_DEFEAT, 0), 1, allow).for_house(house as u32))
}

impl Simulation {
    /// A `ProductionAllowed` step (module docs). The kept answers come out
    /// while `step` asks, so CanBuild's own answer, the step's input, reads
    /// none; `step` gets them as the previous step's answers. The answers it
    /// gives are kept until the next step, and each house whose answers
    /// changed rechecks its tech tree (House+0x1FC), so its sidebar gains or
    /// drops the type at the late house step, as after any other change to
    /// what it may build.
    pub fn production_allowed_step(
        &mut self,
        step: impl FnOnce(&mut Simulation, &ProductionAnswers) -> ProductionAnswers,
    ) {
        let previous = self
            .trigger_runtime
            .module_triggers_mut()
            .take_production_answers();
        let answers = step(self, &previous);
        for house in previous.changed_houses(&answers) {
            if let Some(owner) = self.houses.order().get(house as usize).copied() {
                self.houses.request_house_tech_tree_recheck(owner);
            }
        }
        self.trigger_runtime
            .module_triggers_mut()
            .keep_production_answers(answers);
    }
}

/// Whether the latest `ProductionAllowed` step disallowed `object` to
/// `owner`: CanBuild's entry check (module docs). One branch without a
/// refusal kept.
pub(crate) fn module_refuses_production(
    houses: &Houses,
    trigger_runtime: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
) -> bool {
    let triggers = trigger_runtime.module_triggers();
    if !triggers.refuses_any_production() {
        return false;
    }
    let (Some(house), Some(type_id)) = (
        houses
            .index_of(owner)
            .and_then(|index| u32::try_from(index).ok()),
        rules
            .type_handle_in_category(object.category, &object.id)
            .map(|handle| handle.0),
    ) else {
        return false;
    };
    triggers.refuses_production(house, type_id)
}

/// Whether the latest `ProductionAllowed` step answered 2 for `object` and
/// `owner`: CanBuild then skips the technology gates (module docs).
pub(crate) fn module_grants_production(
    houses: &Houses,
    trigger_runtime: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
) -> bool {
    let triggers = trigger_runtime.module_triggers();
    if !triggers.grants_any_production() {
        return false;
    }
    let (Some(house), Some(type_id)) = (
        houses
            .index_of(owner)
            .and_then(|index| u32::try_from(index).ok()),
        rules
            .type_handle_in_category(object.category, &object.id)
            .map(|handle| handle.0),
    ) else {
        return false;
    };
    triggers.grants_production(house, type_id)
}

/// `CommandAllowed` for `command` at the command receiver (module docs):
/// one request per actor, each with `native` 1, in actor order; none
/// without a decider or an actor. [`command_admission`] applies the answers.
#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs for command_allowed_asks"
)]
pub(crate) fn command_allowed_asks(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    trigger_runtime: &TriggerRuntime,
    rules: &RuleSet,
    command: &Command,
) -> Vec<(u64, DecideAsk<'static>)> {
    if !trigger_runtime.module_decides(EVENT_COMMAND_ALLOWED) {
        return Vec::new();
    }
    let Some(request) = super::order_types::command_request(
        playfield_bounds,
        playfield_size_height,
        interner,
        session,
        houses,
        terrain,
        rules,
        command,
    ) else {
        return Vec::new();
    };
    request
        .actors
        .iter()
        .map(|&actor| {
            let event = ModuleEvent {
                other: request.other,
                cell: request.cell,
                value: i64::from(request.number),
                ..ModuleEvent::new(EVENT_COMMAND_ALLOWED, actor)
            };
            (actor, DecideAsk::new(event, 1, allow))
        })
        .collect()
}

/// `command` without the actors that hold a module's `IgnoreOrders` modifier
/// (`modifiers`); the command as sent while no object holds one.
#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs for obeying_actors"
)]
pub(crate) fn obeying_actors(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    entities: &crate::sim::entity_store::EntityStore,
    modifiers: &super::ModifierStore,
    rules: &RuleSet,
    command: &Command,
) -> CommandAdmission {
    if !modifiers.holds(super::Stat::IgnoreOrders) {
        return CommandAdmission::Allowed;
    }
    // Every command that orders an object counts, one without an appendix
    // 8.3 number too.
    let decoded;
    let command_read = match command {
        Command::SynchronizedRecord { record } => {
            decoded = crate::sim::world::house_record_command(
                playfield_bounds,
                playfield_size_height,
                interner,
                session,
                houses,
                terrain,
                record,
                rules,
            );
            decoded.as_ref()
        }
        _ => Some(command),
    };
    let actors: Vec<u64> = match command_read {
        Some(Command::SetRally { producer_ids, .. }) => producer_ids.clone(),
        Some(Command::PlanningRecord { .. }) => super::order_types::command_request(
            playfield_bounds,
            playfield_size_height,
            interner,
            session,
            houses,
            terrain,
            rules,
            command,
        )
        .map(|request| request.actors)
        .unwrap_or_default(),
        Some(command) => match *command {
            Command::TogglePrimaryFactory { entity_id } => vec![entity_id],
            // The order is the tank's inside.
            Command::EjectBunker { bunker_id } => entities
                .get(bunker_id)
                .and_then(|bunker| bunker.bunker.occupant())
                .into_iter()
                .collect(),
            ref command => command.ordered_object().into_iter().collect(),
        },
        None => Vec::new(),
    };
    let asked = actors.len();
    let obeying = actors
        .into_iter()
        .filter(|&actor| {
            entities
                .get(actor)
                .is_none_or(|entity| !entity.module_ignores_orders())
        })
        .collect();
    command_admission(command, asked, obeying)
}

/// What `CommandAllowed` or `IgnoreOrders` leaves of `command`, when `asked` of its actors
/// were asked and `allowed` were not refused.
pub(crate) fn command_admission(
    command: &Command,
    asked: usize,
    allowed: Vec<u64>,
) -> CommandAdmission {
    match command {
        _ if allowed.len() == asked => CommandAdmission::Allowed,
        Command::SetRally { rx, ry, .. } if !allowed.is_empty() => {
            CommandAdmission::Narrowed(Command::SetRally {
                rx: *rx,
                ry: *ry,
                producer_ids: allowed,
            })
        }
        _ => CommandAdmission::Refused,
    }
}

/// What `CommandAllowed` leaves of a command.
pub(crate) enum CommandAdmission {
    /// The command as sent.
    Allowed,
    /// Every actor was refused: the receiver does nothing.
    Refused,
    /// A rally point for the producers not refused.
    Narrowed(Command),
}

/// A yes/no result: 1 or 0; anything else keeps the previous result.
pub fn allow(answer: i64) -> Option<i64> {
    matches!(answer, 0 | 1).then_some(answer)
}

/// `ProductionAllowed`'s result: 0 refuses, 1 keeps CanBuild's own answer,
/// 2 allows past the technology, country and prerequisite gates (the room
/// bans, `AllowType` forbids and build limits still hold); anything else
/// keeps the previous result.
pub fn allow_or_grant(answer: i64) -> Option<i64> {
    matches!(answer, 0..=2).then_some(answer)
}
