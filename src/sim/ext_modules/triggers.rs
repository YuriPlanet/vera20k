//! Module triggers on the simulation side (RFC 0001 sections 5, 6a and 7):
//! the `trigger_*` imports, raising events at their sites, filter clauses,
//! firing, and `on_events` delivery in the module phase. The triggers
//! themselves live in the trigger runtime
//! (`trigger_runtime::module_triggers`).
//!
//! Events raised so far, each where the engine already commits the outcome
//! (numbers in `vera20k_wasm_ext::triggers`):
//! - `TakeDamage`: right after the receiver's health write
//!   (`combat::receiver_health`, Object5F5390), beside stock events 38..43;
//! - `Killed`: the end of `Simulation::record_the_kill` (Techno702D40) for a
//!   terminal kill, after stock events 7, 48 and 29, with the lethal warhead
//!   when the receiver's kill path names one;
//! - `Fire`: the end of a FireAt that launched a bullet
//!   (`world_fire::emit_admitted_fire`, Techno6FDD50);
//! - `Timer`: the start of the module phase, once for a global trigger and
//!   once per instance (bound object, object of a bound type) for a trigger
//!   whose other events are object events;
//! - stock events, the other delivered events and the polling events:
//!   [`super::events`].
//!
//! Each site asks [`crate::sim::trigger_runtime::TriggerRuntime::module_listens`]
//! first and builds nothing when no trigger has the kind.
//!
//! Chains (open question 17): events raised by a module trigger's immediate
//! actions fire module triggers again, up to the caps in [`super::chains`];
//! a firing past them waits for the next module phase.
//!
//! Weapon, warhead and projectile type bindings (name kinds 1, 2 and 3)
//! serve the "Object + weapon" events (`Fire`): the event names the shot's
//! weapon, its warhead and its projectile type.
//!
//! Residuals:
//! - Immediate actions are the kinds [`super::run_action`] implements, run
//!   through it with the trigger house and the text `trigger_create` copied;
//!   other kinds make `trigger_create` answer `Unsupported`.
//! - A trigger mixing global events (house and logic events, global polls,
//!   `Defeat`) with object or cell events answers `Unsupported`, as does
//!   `Timer` with cell events. `Timer` with object events on a trigger bound
//!   only to weapon types never fires: such a trigger has no instances.
//! - The "flag" an event site checks is a per-kind test, then a map lookup
//!   by subject, not a side column in entity storage (RFC 15.1, item 1).

use super::client_outbox::SimExtClientOutbox;
use super::{SimExtModulesExt, SimExtRuntime, ext_runtime_mut, ext_slots, ext_slots_mut};
use vera20k_wasm_ext::triggers::{
    ACTION_MODULE, ACTION_SET_VAR, ActionDef, ActionTarget, EVENT_BIRTH, EVENT_BOMB_EXPLODED,
    EVENT_C4_EXPLODED, EVENT_C4_PLANTED, EVENT_ENGINEER_REPAIRED, EVENT_COMMANDED, EVENT_DEPLOYED,
    EVENT_FACTORY_PRODUCT_ABANDONED, EVENT_GRINDER_REFUND, EVENT_HOUSE_TRANSFERRED, EVENT_KILLED,
    EVENT_ORDER_DISPATCHED, EVENT_ORDER_REFUSED, EVENT_ORDER_SUCCEEDED, EVENT_PASSENGER_ADDED,
    EVENT_PASSENGER_REMOVED, EVENT_PRODUCTION_CANCELLED, EVENT_REPAIR_TOGGLED,
    EVENT_SALE_REFUND, EVENT_SOLD, EVENT_SUICIDE_DETONATED, EVENT_SUPER_WEAPON_LAUNCHED, EVENT_TIMER,
    EVENT_TRANSPORT_ENTERED, EVENT_TRANSPORT_EXITED, EventDef, FilterClause, FilterSubject, VarTarget,
};
use vera20k_wasm_ext::{
    EventRecord, Fault, Invalid, NAME_PROJECTILE, NAME_TECHNO_TYPE, NAME_WARHEAD, NAME_WEAPON,
    SimModule, Status, TriggerDef, VarScope, property_id, property_name,
};

use super::{
    ActionContext, GLOBAL_VARS, Host, LOCAL_VARS, ModuleSource, Ref, cell_ref, decode_ref,
    house_ref, run_action, techno_type, vars::VarStore,
};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::events::module_event_admits;
use crate::sim::ext_modules::events::module_poll_holders;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::trigger_difficulty;
use crate::sim::trigger_runtime::{
    MAX_BACKLOG_RECORDS, MAX_QUEUED_RECORDS, MAX_RECORDS_PER_FRAME, ModuleTrigger, TriggerScope,
};
use crate::sim::world::entity_object_type;
use crate::sim::world::house_by_country_index;
use crate::sim::world::{FrameEffects, Simulation};

pub use crate::sim::ext_state::event_types::ModuleEvent;

/// A variable a trigger may read or write, with the scope its holder must
/// have: Red Alert 2 variables are global, `vera.vars` ones (from 1000) have
/// their declared scope.
pub(super) fn variable_scope(vars: &VarStore, var: i32) -> Result<VarScope, Invalid> {
    if LOCAL_VARS.contains(&var) || GLOBAL_VARS.contains(&var) {
        return Ok(VarScope::Global);
    }
    vars.scope(var)
        .ok_or_else(|| Invalid(format!("unknown variable {var}")))
}

/// A clause's variable target must name a holder of the variable's scope.
fn check_clause_variable(vars: &VarStore, var: i32, target: VarTarget) -> Result<(), Invalid> {
    let scope = variable_scope(vars, var)?;
    let fits = match target {
        VarTarget::Global => scope == VarScope::Global,
        VarTarget::Subject | VarTarget::Other => scope == VarScope::Object,
        VarTarget::House => scope == VarScope::House,
    };
    match fits {
        true => Ok(()),
        false => Err(Invalid(format!(
            "variable {var} has {scope:?} scope, not {target:?}"
        ))),
    }
}

impl Host<'_, '_> {
    /// A house reference's array index; `None` for one past the houses.
    fn house_index(&self, reference: i64) -> Result<Option<u32>, Invalid> {
        match decode_ref(reference)? {
            Some(Ref::House(index)) if index < self.sim.houses().order().len() => {
                Ok(Some(index as u32))
            }
            Some(Ref::House(_)) => Ok(None),
            _ => Err(Invalid(format!("{reference:#x} is not a house reference"))),
        }
    }

    /// A module trigger's handle; `None` for 0 or a removed trigger. An
    /// object that is not a trigger is invalid.
    fn trigger_handle(&self, reference: i64) -> Result<Option<u64>, Invalid> {
        match decode_ref(reference)? {
            None => Ok(None),
            Some(Ref::Object(serial)) => {
                if self
                    .sim
                    .trigger_runtime()
                    .module_triggers()
                    .get(serial)
                    .is_some()
                {
                    Ok(Some(serial))
                } else if self.sim.entities().get(serial).is_some() {
                    Err(Invalid(format!("{reference:#x} is not a trigger")))
                } else {
                    Ok(None)
                }
            }
            Some(_) => Err(Invalid(format!("{reference:#x} is not a trigger"))),
        }
    }

    /// `trigger_create`: checks every event, clause and action, then adds
    /// the trigger to the trigger runtime.
    pub fn create_trigger(&mut self, def: &TriggerDef) -> Result<(i64, Status), Invalid> {
        // A bot's triggers only tell it what happened: every action a
        // `Module` delivery, and no decision (RFC 0001 6j).
        if self.source.is_bot()
            && (def.decide_key != -1 || def.actions.iter().any(|a| a.kind != ACTION_MODULE))
        {
            return Ok((0, Status::Refused));
        }
        if self.is_standard_player() {
            // StandardPlayer observes its own command outcomes and narrow
            // own-object lifecycle facts. Delivery is filtered again at the
            // native event site; no foreign carrier or killer information.
            let Some(own_house) = self.seat_house() else {
                return Ok((0, Status::Refused));
            };
            if !def.events.iter().all(|event| {
                matches!(
                    event.kind,
                    EVENT_COMMANDED | EVENT_ORDER_REFUSED | EVENT_ORDER_SUCCEEDED | EVENT_ORDER_DISPATCHED
                        | EVENT_FACTORY_PRODUCT_ABANDONED | EVENT_PRODUCTION_CANCELLED
                        | EVENT_SOLD | EVENT_SALE_REFUND | EVENT_REPAIR_TOGGLED | EVENT_GRINDER_REFUND | EVENT_KILLED
                        | EVENT_SUICIDE_DETONATED | EVENT_BOMB_EXPLODED
                        | EVENT_C4_PLANTED | EVENT_C4_EXPLODED | EVENT_ENGINEER_REPAIRED
                        | EVENT_TRANSPORT_ENTERED | EVENT_TRANSPORT_EXITED
                        | EVENT_SPIED_BY | EVENT_SUPER_WEAPON_LAUNCHED | EVENT_HOUSE_TRANSFERRED
                        | EVENT_DEPLOYED | EVENT_BIRTH | EVENT_PASSENGER_ADDED | EVENT_PASSENGER_REMOVED
                )
            }) {
                return Ok((0, Status::Refused));
            }
            if def.house != 0
                && self.house_index(def.house)? != Some(own_house as u32)
            {
                return Ok((0, Status::Refused));
            }
        }
        if let Some(status) = super::decide::check_decide_key(def, self.rules)? {
            return Ok((0, status));
        }
        let house = match def.house {
            0 => None,
            reference => match self.house_index(reference)? {
                Some(index) => Some(index),
                None => return Ok((0, Status::Gone)),
            },
        };
        let (mut scope, mut timer) = (None, false);
        for event in &def.events {
            for clause in &event.clauses {
                if let FilterSubject::Var { var, target } = clause.subject {
                    check_clause_variable(self.sim.ext_modules().vars(), var, target)?;
                }
            }
            let this = match self.event_scope(event)? {
                Ok(this) => this,
                Err(status) => return Ok((0, status)),
            };
            // `Timer` takes the scope of the trigger's other events: each
            // instance counts its periods (`raise_module_timers`).
            if event.kind == EVENT_TIMER {
                timer = true;
                continue;
            }
            scope = match (scope, this) {
                (None, this) => Some(this),
                (Some(a), b) if a == b => Some(a),
                // An object trigger admits weapon bindings only when every
                // event does.
                (Some(TriggerScope::Object { .. }), TriggerScope::Object { .. }) => {
                    Some(TriggerScope::Object { weapon: false })
                }
                _ => return Ok((0, Status::Unsupported)),
            };
        }
        let scope = match (scope, timer) {
            (None, true) => TriggerScope::Global,
            (Some(TriggerScope::Cell), true) | (None, false) => {
                return Ok((0, Status::Unsupported));
            }
            (Some(scope), _) => scope,
        };
        for action in &def.actions {
            if let Some(status) = self.check_action(action)? {
                return Ok((0, status));
            }
        }
        if !self
            .sim
            .trigger_runtime()
            .module_triggers()
            .can_create(self.source, scope, &def.events)
        {
            return Ok((0, Status::Refused));
        }
        // Not an object serial (RFC 0001 appendix "References"): making a
        // trigger leaves every later object's serial as it was.
        let Some(handle) = self.sim.allocate_module_handle() else {
            return Ok((0, Status::Refused));
        };
        // A module action's parameter text becomes a string ID here, once,
        // kept in its `value` (unused by `Module`), so a firing interns
        // nothing (RFC 0001 section 6h).
        let mut actions = def.actions.clone();
        for action in actions.iter_mut().filter(|a| a.kind == ACTION_MODULE) {
            action.params.value =
                i64::from(self.sim.ext_modules_mut().ini_mut().intern(&action.text));
        }
        let frame = self.sim.session().binary_frame();
        let trigger = ModuleTrigger::new(self.source, def, house, scope, actions, frame);
        self.sim.module_triggers_mut().create(handle, trigger);
        Ok((handle as i64, Status::Ok))
    }

    /// What `trigger_create` accepts of an action (appendix 5.1, 5.3).
    fn check_action(&self, action: &ActionDef) -> Result<Option<Status>, Invalid> {
        let params = &action.params;
        // SetVar's target must fit the variable's scope; `run_action` checks
        // the other kinds' operands when the trigger fires.
        match action.kind {
            ACTION_MODULE => Ok(None),
            // Object scope writes the target object, house scope the house
            // target, global scope ignores the target (appendix 5.3).
            ACTION_SET_VAR => match variable_scope(self.sim.ext_modules().vars(), params.id)? {
                VarScope::Global => Ok(None),
                VarScope::House if action.target == ActionTarget::House => Ok(None),
                VarScope::Object
                    if !matches!(action.target, ActionTarget::House | ActionTarget::Cell) =>
                {
                    Ok(None)
                }
                scope => Err(Invalid(format!(
                    "SetVar of {scope:?} variable {} targets {:?}",
                    params.id, action.target
                ))),
            },
            // Its `ProjectileSpec` is in module memory: `action` only.
            super::actions::CREATE_PROJECTILE => Ok(Some(Status::Unsupported)),
            kind if super::actions::has_action(kind, self.rules) => Ok(None),
            _ => Ok(Some(Status::Unsupported)),
        }
    }

    pub fn remove_trigger(&mut self, reference: i64) -> Result<Status, Invalid> {
        let Some(handle) = self.trigger_handle(reference)? else {
            return Ok(Status::Gone);
        };
        self.sim.module_triggers_mut().remove(handle);
        Ok(Status::Ok)
    }

    /// `trigger_bind` and, with `bind` false, `trigger_unbind`.
    pub(super) fn bind_trigger(
        &mut self,
        reference: i64,
        target: i64,
        bind: bool,
    ) -> Result<Status, Invalid> {
        let Some(handle) = self.trigger_handle(reference)? else {
            return Ok(Status::Gone);
        };
        let trigger = self.sim.trigger_runtime().module_triggers().get(handle);
        let scope = trigger.map(|trigger| trigger.scope());
        let subject_events_only = trigger.is_some_and(|trigger| {
            trigger.events().iter().all(|event| standard_bindable_subject_event(event.kind))
        });
        let refuse = |what: &str| {
            Err(Invalid(format!(
                "trigger {reference:#x} ({scope:?}) takes no {what} binding"
            )))
        };
        let target_ref = decode_ref(target)?;
        // StandardPlayer subject events start house-wide. The first valid
        // binding narrows the trigger permanently to object instances. Pure
        // house receipts and mixed subject/house triggers cannot be bound:
        // their global payloads do not identify a routable live object.
        let standard_global_binding = self.is_standard_player()
            && subject_events_only
            && scope == Some(TriggerScope::Global)
            && matches!(
                target_ref,
                Some(Ref::Object(_)) | Some(Ref::Type { kind: NAME_TECHNO_TYPE, .. })
            );
        let object_scope = matches!(scope, Some(TriggerScope::Object { .. })) || standard_global_binding;
        if self.is_standard_player()
            && scope == Some(TriggerScope::Global)
            && !standard_global_binding
            && matches!(target_ref, Some(Ref::Object(_) | Ref::Type { .. }))
        {
            return Ok(Status::Refused);
        }
        match target_ref {
            None => return Ok(Status::Gone),
            Some(Ref::Cell { .. }) if scope != Some(TriggerScope::Cell) => return refuse("cell"),
            Some(Ref::Object(_) | Ref::Type { .. }) if !object_scope => {
                return refuse("object or type");
            }
            Some(Ref::Type {
                kind: NAME_WEAPON | NAME_WARHEAD | NAME_PROJECTILE,
                ..
            }) if scope != Some(TriggerScope::Object { weapon: true }) => {
                return refuse("weapon, warhead or projectile");
            }
            _ => {}
        }
        let found = match target_ref {
            None => return Ok(Status::Gone),
            Some(Ref::Object(object)) => {
                if self.sim.entities().get(object).is_none() {
                    return match self.trigger_handle(target) {
                        Ok(None) => Ok(Status::Gone),
                        _ => Err(Invalid(format!("{target:#x} is not an object"))),
                    };
                }
                let triggers = self.sim.module_triggers_mut();
                if bind {
                    if standard_global_binding {
                        triggers.restrict_global_to_objects(handle);
                    }
                    triggers.bind_object(handle, object);
                    true
                } else {
                    triggers.unbind_object(handle, object)
                }
            }
            Some(Ref::Type {
                kind: NAME_TECHNO_TYPE,
                id,
            }) => {
                let known = i32::try_from(id).is_ok_and(|id| techno_type(self.rules, id).is_some());
                if !known {
                    return Err(Invalid(format!("no TechnoType {id}")));
                }
                let triggers = self.sim.module_triggers_mut();
                if bind {
                    if standard_global_binding {
                        triggers.restrict_global_to_objects(handle);
                    }
                    triggers.bind_type(handle, id);
                    true
                } else {
                    triggers.unbind_type(handle, id)
                }
            }
            Some(Ref::Type {
                kind: kind @ (NAME_WEAPON | NAME_WARHEAD | NAME_PROJECTILE),
                id,
            }) => {
                let known = match kind {
                    NAME_WEAPON => self.rules.weapon_at(id).is_some(),
                    NAME_WARHEAD => self.rules.warhead_at(id).is_some(),
                    _ => self.rules.projectile_at(id).is_some(),
                };
                if !known {
                    return Err(Invalid(format!("no type {id} of name kind {kind}")));
                }
                let triggers = self.sim.module_triggers_mut();
                if bind {
                    triggers.bind_weapon(handle, kind, id);
                    true
                } else {
                    triggers.unbind_weapon(handle, kind, id)
                }
            }
            Some(Ref::Cell { x, y }) => {
                let triggers = self.sim.module_triggers_mut();
                if bind {
                    triggers.bind_cell(handle, (x, y));
                    true
                } else {
                    triggers.unbind_cell(handle, (x, y))
                }
            }
            Some(_) => {
                return Err(Invalid(format!(
                    "{target:#x} cannot hold a trigger binding"
                )));
            }
        };
        Ok(if found { Status::Ok } else { Status::NotFound })
    }

    /// A trigger's property (appendix 7.9) for `get`, or with `write` for
    /// `set`; `None` when `reference` is not a module trigger.
    pub(super) fn trigger_property(
        &mut self,
        reference: i64,
        prop: i32,
        write: Option<i64>,
    ) -> Option<(i64, Status)> {
        let Ok(Some(handle)) = self.trigger_handle(reference) else {
            return None;
        };
        let triggers = self.sim.module_triggers_mut();
        let trigger = triggers.get(handle)?;
        let name = property_name(prop).unwrap_or_default();
        Some(match (name, write) {
            ("Enabled", None) => (i64::from(trigger.enabled()), Status::Ok),
            ("Enabled", Some(value)) => {
                triggers.set_enabled(handle, value != 0);
                (0, Status::Ok)
            }
            ("House", None) => (
                trigger.house().map_or(0, |index| house_ref(index as usize)),
                Status::Ok,
            ),
            ("Repeat", None) => (trigger.repeat() as i64, Status::Ok),
            ("House" | "Repeat", Some(_)) => (0, Status::Refused),
            // ACL_RESTRICTED: `MapId` is the stock map trigger ID, not a
            // module trigger field. Map trigger definitions are simulation-
            // private and have no module handle; tags have no handles yet
            // (RFC References). Refuse without inventing a map ID. The
            // StandardPlayer seat never reaches this handler (module handles
            // are Gone) and ClientView hides sim-only trigger handles.
            ("MapId", _) => (0, Status::Refused),
            _ => (0, Status::Unsupported),
        })
    }
}

pub(crate) trait SimExtTriggers {
    fn with_module_host_impl<R>(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        f: impl FnOnce(&mut Host<'_, '_>) -> R,
    ) -> R;
    fn raise_module_event_impl(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        event: ModuleEvent,
    );
    fn raise_module_timers(&mut self, rules: &RuleSet, frame_effects: &mut FrameEffects<'_>);
    fn offer_module_event(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        holder: u64,
        event: &ModuleEvent,
    );
}

pub(crate) trait SimExtTriggersExtra {
    fn module_clauses_hold(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        clauses: &[FilterClause],
        event: &ModuleEvent,
        house: Option<u32>,
    ) -> bool;
    fn fire_module_trigger(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        holder: u64,
        event: &ModuleEvent,
        house: Option<u32>,
    );
    fn run_module_trigger_actions(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        record: EventRecord,
        house: Option<u32>,
        record_house: Option<u32>,
    );
    fn module_event_record(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        handle: u64,
        holder: u64,
        event: &ModuleEvent,
        house: Option<u32>,
    ) -> EventRecord;
    fn deliver_ext_module_events(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        index: usize,
        messaged: bool,
    ) -> Result<(), Fault>;
}

impl SimExtTriggers for Simulation {
    /// Runs `f` with the host module `source` sees, for the reads of an
    /// event site (clauses, the record's position):
    /// [`Simulation::with_ext_module`] on its slot. Inside that module's own
    /// call its slot is out of the list, and a placeholder stream serves:
    /// reads draw nothing. Reads reach no lent owner, so no frame effects
    /// are lent.
    fn with_module_host_impl<R>(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        f: impl FnOnce(&mut Host<'_, '_>) -> R,
    ) -> R {
        let overlay_registry = Some(rules.overlay_registry());
        let mut effects = FrameEffects::empty();
        match ext_slots(self.ext_modules())
            .iter()
            .position(|s| s.source == source)
        {
            Some(index) => {
                self.with_ext_module(rules, overlay_registry, &mut effects, index, |_, host| {
                    // A native caller (including tests) can use host.sim
                    // directly; it is not a read-only guest callback.
                    host.read_batch = None;
                    f(host)
                })
            }
            None => f(&mut Host {
                sim: self,
                rules,
                overlay_registry,
                frame_effects: &mut effects,
                rng: &mut SimRng::new(0),
                source,
                name: None,
                orders: &mut Vec::new(),
                rules_ini: None,
                read_batch: None,
            }),
        }
    }

    /// Offers an object event to the triggers bound to its subject or the
    /// subject's TechnoType, and to client modules. It does nothing unless
    /// `trigger_runtime.module_listens(event.kind)` when it is raised; this
    /// checks that, so a caller raising several events checks each one after
    /// the raise before it. A caller whose event takes reads to build checks
    /// it first.
    fn raise_module_event_impl(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        event: ModuleEvent,
    ) {
        if !self.trigger_runtime().module_listens(event.kind) {
            return;
        }
        if matches!(event.kind, EVENT_ORDER_DISPATCHED | EVENT_FACTORY_PRODUCT_ABANDONED
            | EVENT_PRODUCTION_CANCELLED | EVENT_SOLD | EVENT_SALE_REFUND | EVENT_REPAIR_TOGGLED
            | EVENT_GRINDER_REFUND | EVENT_SUICIDE_DETONATED | EVENT_BOMB_EXPLODED
            | EVENT_C4_PLANTED | EVENT_C4_EXPLODED | EVENT_ENGINEER_REPAIRED)
        {
            // Only the canonical command drain / native refund site publishes
            // these aggregate/own-seat economic facts. No client forwarding and
            // no object/type-based subscription.
            for handle in self.trigger_runtime().module_triggers().global(event.kind) {
                self.offer_module_event(rules, frame_effects, handle, 0, &event);
            }
            return;
        }
        // Client modules' `SimEvent` ([`super::client_outbox`]).
        self.forward_client_event(rules, &event);
        let triggers = self.trigger_runtime().module_triggers();
        let type_id = if triggers.has_type_bindings() {
            self.entities()
                .get(event.subject)
                .and_then(|entity| entity_object_type(self.interner(), entity, rules))
                .and_then(|object| rules.type_handle(&object.id))
                .map(|handle| handle.0)
        } else {
            None
        };
        let weapons: Vec<(i32, u32)> = if triggers.has_weapon_bindings() {
            [
                (NAME_WEAPON, event.weapon),
                (NAME_WARHEAD, event.warhead),
                (NAME_PROJECTILE, event.projectile_type),
            ]
            .into_iter()
            .filter_map(|(kind, id)| Some((kind, u32::try_from(id).ok()?)))
            .collect()
        } else {
            Vec::new()
        };
        let triggers = self.trigger_runtime().module_triggers();
        let mut handles = triggers.bound(event.kind, event.subject, type_id, &weapons);
        // Only unbound house subscriptions belong to the global route.
        // A StandardPlayer trigger narrowed by binding uses the normal
        // per-object route and holder, with the same seat ACL at emission.
        handles.extend(triggers.global(event.kind));
        handles.sort_unstable();
        handles.dedup();
        for handle in handles {
            let holder = if self.trigger_runtime().module_triggers().get(handle).is_some_and(|t| t.is_global())
            { 0 } else { event.subject };
            self.offer_module_event(rules, frame_effects, handle, holder, &event);
        }
    }

    /// `Timer` triggers whose period ends this frame, from the start of the
    /// module phase. A period counts from the trigger's creation frame. A
    /// global trigger has one instance; a trigger with object events counts
    /// the period on each instance: every bound object and every object of
    /// a bound type, in creation order.
    fn raise_module_timers(&mut self, rules: &RuleSet, frame_effects: &mut FrameEffects<'_>) {
        if !self.trigger_runtime().module_listens(EVENT_TIMER) {
            return;
        }
        let frame = self.session().binary_frame();
        for handle in self.trigger_runtime().module_triggers().handles() {
            let Some(trigger) = self.trigger_runtime().module_triggers().get(handle) else {
                continue;
            };
            if !trigger.enabled() {
                continue;
            }
            let Some(interval) = trigger
                .events()
                .iter()
                .find(|event| {
                    event.kind == EVENT_TIMER && timer_due(event, trigger.created(), frame)
                })
                .map(|event| event.interval)
            else {
                continue;
            };
            let holders = if trigger.is_global() {
                vec![0]
            } else {
                module_poll_holders(
                    self.entities(),
                    self.interner(),
                    self.trigger_runtime(),
                    rules,
                    handle,
                )
            };
            for holder in holders {
                let event = ModuleEvent {
                    // The frame of the previous firing, or of creation.
                    value: i64::from(frame) - i64::from(interval),
                    ..ModuleEvent::new(EVENT_TIMER, holder)
                };
                self.offer_module_event(rules, frame_effects, handle, holder, &event);
            }
        }
    }

    /// One trigger instance meets one occurrence: its events of that kind
    /// whose clauses hold latch, and when every event has latched the
    /// trigger fires.
    fn offer_module_event(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        holder: u64,
        event: &ModuleEvent,
    ) {
        let difficulty = trigger_difficulty(self.session(), self.trigger_runtime());
        let frame = self.session().binary_frame();
        let Some(trigger) = self.trigger_runtime().module_triggers().get(handle) else {
            return;
        };
        if !trigger.enabled() || !trigger.admits_difficulty(difficulty) {
            return;
        }
        if !standard_trigger_admits(self, trigger.source(), event) {
            return;
        }
        let (source, created, poll_start) =
            (trigger.source(), trigger.created(), trigger.poll_start());
        let fixed_house = trigger.house();
        // A StandardPlayer seat receives only the normalized, house-scoped
        // record of a lifecycle event it was admitted. The raw payload never
        // crosses the seat boundary.
        let standard_seat = standard_bot_house(self, source).is_some();
        let scoped = (standard_seat && standard_scoped_kind(event.kind))
            .then(|| standard_scoped_event(self, source, event));
        let event = match &scoped {
            Some(Some(event)) => event,
            Some(None) => return,
            None => event,
        };
        let events: Vec<(usize, EventDef)> = trigger
            .events()
            .iter()
            .enumerate()
            .filter(|(_, def)| {
                def.kind == event.kind
                    && (def.kind != EVENT_TIMER || timer_due(def, created, frame))
            })
            .map(|(bit, def)| (bit, def.clone()))
            .collect();
        let house = fixed_house.or_else(|| {
            module_trigger_house(
                self.entities(),
                self.interner(),
                self.houses(),
                rules,
                event.subject,
            )
        });
        let mut seen = 0u32;
        let mut record_house = event.house;
        for (bit, def) in events {
            let Some(carried) = module_event_admits(
                self.entities(),
                self.interner(),
                self.session(),
                self.team_script_vm(),
                self.houses(),
                self.resolved_terrain(),
                self.power_states(),
                self.trigger_runtime(),
                rules,
                &def,
                bit,
                event,
                house,
                poll_start,
            ) else {
                continue;
            };
            if self.module_clauses_hold(rules, source, &def.clauses, event, house) {
                seen |= 1 << bit;
                record_house = carried.or(record_house);
            }
        }
        if seen != 0 && self.module_triggers_mut().latch(handle, holder, seen) {
            let event = ModuleEvent {
                house: record_house,
                ..*event
            };
            self.fire_module_trigger(rules, frame_effects, handle, holder, &event, house);
        }
    }
}

/// Stock 2 (`SpiedBy`): raised for module triggers only by
/// `Simulation::raise_module_event` at the native infiltration site.
pub(super) const EVENT_SPIED_BY: i32 = 2;

/// StandardPlayer events with a live subject and normal object dispatch.
/// Receipt-only and subjectless events deliberately stay house-wide.
fn standard_bindable_subject_event(kind: i32) -> bool {
    matches!(
        kind,
        EVENT_COMMANDED | EVENT_KILLED | EVENT_TRANSPORT_ENTERED | EVENT_TRANSPORT_EXITED
            | EVENT_SPIED_BY | EVENT_HOUSE_TRANSFERRED | EVENT_DEPLOYED | EVENT_BIRTH
            | EVENT_PASSENGER_ADDED | EVENT_PASSENGER_REMOVED
    )
}

/// Kinds a StandardPlayer trigger receives with a normalized payload
/// (`standard_scoped_event`), regardless of house or object routing.
fn standard_scoped_kind(kind: i32) -> bool {
    matches!(
        kind,
        EVENT_KILLED | EVENT_TRANSPORT_ENTERED | EVENT_TRANSPORT_EXITED | EVENT_SPIED_BY
            | EVENT_SUPER_WEAPON_LAUNCHED | EVENT_HOUSE_TRANSFERRED | EVENT_DEPLOYED
            | EVENT_BIRTH | EVENT_PASSENGER_ADDED | EVENT_PASSENGER_REMOVED
            | EVENT_PRODUCTION_CANCELLED | EVENT_SOLD | EVENT_SALE_REFUND | EVENT_REPAIR_TOGGLED
            | EVENT_GRINDER_REFUND | EVENT_SUICIDE_DETONATED | EVENT_BOMB_EXPLODED
            | EVENT_C4_PLANTED | EVENT_C4_EXPLODED | EVENT_ENGINEER_REPAIRED
    )
}

fn standard_bot_house(sim: &Simulation, source: ModuleSource) -> Option<u32> {
    let ModuleSource::Bot(seat) = source else { return None; };
    if sim.ext_modules().claims().bot_policy_of_seat(seat)
        != Some(crate::skirmish_launch::BotSeatPolicy::StandardPlayer)
    { return None; }
    sim.ext_modules().claims().bot_house(seat).map(|index| index as u32)
}

/// The lawful own-seat payload of an admitted lifecycle event. Only the
/// own house, own object serials, a public garrison site, an owned producer,
/// the observed own superweapon launch id/target cell, and non-identifying
/// state flags cross the seat boundary. No killer, weapon, warhead,
/// attacker position or foreign owner is carried.
fn standard_scoped_event(
    sim: &Simulation,
    source: ModuleSource,
    event: &ModuleEvent,
) -> Option<ModuleEvent> {
    let index = standard_bot_house(sim, source)?;
    let own_house = *sim.houses().order().get(index as usize)?;
    let own = |id: u64| {
        sim.entities()
            .get(id)
            .is_some_and(|entity| entity.owner() == own_house)
    };
    Some(match event.kind {
        EVENT_KILLED => ModuleEvent {
            house: Some(index),
            ..ModuleEvent::new(EVENT_KILLED, event.subject)
        },
        EVENT_TRANSPORT_ENTERED | EVENT_TRANSPORT_EXITED => ModuleEvent {
            house: Some(index),
            other: event.other,
            value: event.value,
            value2: event.value2,
            ..ModuleEvent::new(event.kind, event.subject)
        },
        EVENT_SPIED_BY => ModuleEvent {
            house: Some(index),
            other: event.other,
            ..ModuleEvent::new(EVENT_SPIED_BY, event.subject)
        },
        EVENT_SUPER_WEAPON_LAUNCHED => ModuleEvent {
            house: Some(index),
            id: event.id,
            cell: event.cell,
            ..ModuleEvent::new(EVENT_SUPER_WEAPON_LAUNCHED, 0)
        },
        EVENT_HOUSE_TRANSFERRED => ModuleEvent {
            house: Some(index),
            value: event.value,
            ..ModuleEvent::new(EVENT_HOUSE_TRANSFERRED, event.subject)
        },
        EVENT_DEPLOYED => ModuleEvent {
            house: Some(index),
            other: if own(event.other) { event.other } else { 0 },
            value: event.value,
            ..ModuleEvent::new(EVENT_DEPLOYED, event.subject)
        },
        EVENT_BIRTH => ModuleEvent {
            house: Some(index),
            other: if own(event.other) { event.other } else { 0 },
            ..ModuleEvent::new(EVENT_BIRTH, event.subject)
        },
        EVENT_PASSENGER_ADDED | EVENT_PASSENGER_REMOVED => ModuleEvent {
            house: Some(index),
            other: event.other,
            value: event.value,
            value2: event.value2,
            ..ModuleEvent::new(event.kind, event.subject)
        },
        // Own-seat economic facts: only the exact owner house, serial,
        // TechnoType, refund and balance/reason cross the seat boundary.
        // Any other payload fields (other, cell, at, projectile, weapon,
        // warhead) are dropped by ModuleEvent::new.
        EVENT_PRODUCTION_CANCELLED => ModuleEvent {
            house: Some(index),
            value: event.value,
            value2: event.value2,
            id: event.id,
            ..ModuleEvent::new(EVENT_PRODUCTION_CANCELLED, event.subject)
        },
        EVENT_SOLD | EVENT_SALE_REFUND => ModuleEvent {
            house: Some(index),
            value: event.value,
            value2: event.value2,
            id: event.id,
            ..ModuleEvent::new(event.kind, event.subject)
        },
        EVENT_GRINDER_REFUND => ModuleEvent {
            house: Some(index),
            value: event.value,
            value2: event.value2,
            id: event.id,
            ..ModuleEvent::new(EVENT_GRINDER_REFUND, event.subject)
        },
        EVENT_REPAIR_TOGGLED => ModuleEvent {
            house: Some(index),
            value: event.value,
            value2: event.value2,
            id: event.id,
            // `other` is the exact switch origin (0 command, 1 automatic,
            // 2 engineer, 3 capture, 4 selling, 5 debug trainer); not an
            // object reference for this event.
            other: event.other,
            ..ModuleEvent::new(EVENT_REPAIR_TOGGLED, event.subject)
        },
        // Own-seat ordinary engineer repair receipt: exact actor/target/type/cell
        // only; house normalized to this seat, `id` = actor type low ID,
        // `other` = target raw serial, `value` = target type low ID,
        // `value2` = target house reference, `frame` = effect tick. These
        // fields are populated by world_orders.rs, not reserved zeroes.
        EVENT_ENGINEER_REPAIRED => ModuleEvent {
            house: Some(index),
            other: event.other,
            id: event.id,
            cell: event.cell,
            value: event.value,
            value2: event.value2,
            ..ModuleEvent::new(EVENT_ENGINEER_REPAIRED, event.subject)
        },
        EVENT_SUICIDE_DETONATED | EVENT_BOMB_EXPLODED | EVENT_C4_PLANTED | EVENT_C4_EXPLODED => {
            ModuleEvent {
                house: Some(index),
                other: event.other,
                id: event.id,
                cell: event.cell,
                value: 0,
                value2: 0,
                ..ModuleEvent::new(event.kind, event.subject)
            }
        }
        _ => return None,
    })
}

/// Filter at emission, while the victim and ordinary cargo endpoints
/// still have authoritative owners. Missing owners never grant visibility.
fn standard_trigger_admits(
    sim: &Simulation,
    source: ModuleSource,
    event: &ModuleEvent,
) -> bool {
    let standard_only = matches!(event.kind, EVENT_ORDER_DISPATCHED | EVENT_FACTORY_PRODUCT_ABANDONED
        | EVENT_PRODUCTION_CANCELLED | EVENT_SOLD | EVENT_SALE_REFUND | EVENT_REPAIR_TOGGLED
        | EVENT_GRINDER_REFUND | EVENT_SUICIDE_DETONATED | EVENT_BOMB_EXPLODED
        | EVENT_C4_PLANTED | EVENT_C4_EXPLODED | EVENT_ENGINEER_REPAIRED);
    let ModuleSource::Bot(seat) = source else {
        return !standard_only;
    };
    if sim.ext_modules().claims().bot_policy_of_seat(seat)
        != Some(crate::skirmish_launch::BotSeatPolicy::StandardPlayer)
    {
        return !standard_only;
    }
    let Some(index) = sim.ext_modules().claims().bot_house(seat) else {
        return false;
    };
    let Some(&house) = sim.houses().order().get(index) else {
        return false;
    };
    let owned = |id: u64| {
        sim.entities()
            .get(id)
            .is_some_and(|entity| entity.owner() == house)
    };
    let exists = |id: u64| sim.entities().get(id).is_some();
    match event.kind {
        EVENT_COMMANDED | EVENT_KILLED => owned(event.subject),
        EVENT_TRANSPORT_ENTERED | EVENT_TRANSPORT_EXITED => {
            if event.subject == event.other || event.subject == 0 || event.other == 0 {
                return false;
            }
            if event.value2 == 0 {
                event.value > 0 && owned(event.subject) && owned(event.other)
            } else if event.value2 == 1 {
                // Garrison entry/ejection/inside loss: the occupant is ours;
                // the garrison site may be ours, neutral or civilian. Only
                // our own occupant's lawful event is exposed, never a foreign
                // occupier's identity or count.
                event.value >= 0 && owned(event.subject)
                    && exists(event.other)
            } else {
                false
            }
        }
        EVENT_PASSENGER_ADDED | EVENT_PASSENGER_REMOVED => {
            // Carrier-side mirror of the transport pair. Both endpoints must
            // be ours, in cargo and garrison form alike: a foreign occupant
            // of one of our buildings is never identified to the seat.
            if event.subject == event.other || event.subject == 0 || event.other == 0 {
                return false;
            }
            matches!(event.value2, 0 | 1)
                && event.value >= 0
                && owned(event.subject)
                && owned(event.other)
        }
        EVENT_SPIED_BY => {
            // Native SpiedBy is on the infiltrated building with our spy as
            // other. Foreign spies and absent objects never grant visibility.
            event.subject != 0
                && event.subject != event.other
                && owned(event.other)
                && exists(event.subject)
        }
        EVENT_SUPER_WEAPON_LAUNCHED => event.house == Some(index as u32),
        EVENT_HOUSE_TRANSFERRED => {
            // Raised after ChangeOwner: event.house is the old owner and the
            // entity carries the new one. A transfer is visible only when it
            // takes our object away or brings one to us; foreign-to-foreign
            // moves stay hidden (their old owner index is never exposed).
            let Some(old) = event
                .house
                .and_then(|old| sim.houses().order().get(old as usize).copied())
            else {
                return false;
            };
            event.subject != 0
                && exists(event.subject)
                && matches!(event.value, 0 | 1)
                && (old == house || owned(event.subject))
        }
        EVENT_DEPLOYED => {
            // Deploy/undeploy/repack of one of our objects. `other` is the
            // object it became; a foreign one is normalized to 0 rather than
            // hidden or leaked.
            event.subject != 0
                && owned(event.subject)
                && matches!(event.value, 0 | 1)
        }
        EVENT_BIRTH => {
            // Production, deploy, undeploy and survivor birth of our object.
            // The producer is exposed only when it is ours too.
            event.subject != 0 && owned(event.subject)
        }
        EVENT_ORDER_REFUSED | EVENT_ORDER_SUCCEEDED | EVENT_ORDER_DISPATCHED | EVENT_FACTORY_PRODUCT_ABANDONED => event.house == Some(index as u32),
        EVENT_PRODUCTION_CANCELLED => {
            // Refunded active product abandonment: own owner only, exact held
            // serial, TechnoType and native refund/balance. No foreign serial
            // or illegal payload reaches the seat.
            event.house == Some(index as u32)
                && event.subject > 0
                && event.subject <= i64::MAX as u64
                && event.other == 0
                && event.id >= 0
                && event.value2 >= 0
                && i32::try_from(event.value).is_ok()
        }
        EVENT_SOLD | EVENT_SALE_REFUND => {
            // Completed native sale and its refund credit. Owner-at-refund
            // match, exact sold serial/type, reason 0 building or 1 unit.
            event.house == Some(index as u32)
                && event.subject > 0
                && event.subject <= i64::MAX as u64
                && event.other == 0
                && event.id >= 0
                && matches!(event.value2, 0 | 1)
                && i32::try_from(event.value).is_ok()
        }
        EVENT_GRINDER_REFUND => {
            // Actual grinder refund credit: exact grinder owner house, victim
            // serial/type, credited i32 refund, source 0 victim / 1 cargo /
            // 2 parasite, and no extra payload fields.
            event.house == Some(index as u32)
                && event.subject > 0
                && event.subject <= i64::MAX as u64
                && event.other == 0
                && event.id >= 0
                && matches!(event.value2, 0..=2)
                && i32::try_from(event.value).is_ok()
        }
        EVENT_REPAIR_TOGGLED => {
            // Only an actual opposite-state switch on an own building; `other`
            // carries the exact origin (0 explicit ToggleRepair command, 1 auto,
            // 2 engineer, 3 capture/owner change, 4 selling, 5 debug trainer).
            // Legacy command matching accepts only source 0.
            event.house == Some(index as u32)
                && event.subject > 0
                && event.subject <= i64::MAX as u64
                && matches!(event.other, 0..=5)
                && event.id >= 0
                && matches!(event.value, 0 | 1)
                && matches!(event.value2, 0 | 1)
                && event.value != event.value2
        }
        EVENT_ENGINEER_REPAIRED => {
            event.house == Some(index as u32)
                && event.subject > 0 && event.subject <= i64::MAX as u64
                && event.other > 0 && event.other <= i64::MAX as u64
                && event.subject != event.other && event.id >= 0
                && i32::try_from(event.value).is_ok_and(|v|v>=0)
                && sim.houses().order().iter().enumerate().any(|(i, _)| house_ref(i) == event.value2)
                && event.cell.is_some()
        }
        EVENT_SUICIDE_DETONATED | EVENT_BOMB_EXPLODED | EVENT_C4_PLANTED | EVENT_C4_EXPLODED => {
            // Exact own-seat F3 effect receipt. Target visibility/ownness was
            // authenticated before the effect (and may have died with it), so
            // the normalized payload only needs owner house, positive actor/
            // target raws, TechnoType, exact cell, and reserved zeros.
            event.house == Some(index as u32)
                && event.subject > 0
                && event.subject <= i64::MAX as u64
                && event.other > 0
                && event.other <= i64::MAX as u64
                && event.id >= 0
                && event.value == 0
                && event.value2 == 0
                && event.cell.is_some()
        }
        _ => false,
    }
}

/// The trigger house when the definition names none: the subject's
/// current owner, else the Neutral house (RFC 6a).
pub(super) fn module_trigger_house(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    subject: u64,
) -> Option<u32> {
    let owner = entities.get(subject).map(|entity| entity.owner());
    let neutral = || {
        rules
            .country_index_of_name("Neutral")
            .and_then(|country| house_by_country_index(interner, houses, country, rules))
    };
    owner
        .or_else(neutral)
        .and_then(|house| houses.index_of(house))
        .map(|index| index as u32)
}

impl SimExtTriggersExtra for Simulation {
    /// Whether every clause holds, each read as the trigger's module would
    /// read it with `get` or `var_get`, viewpoint properties for the trigger
    /// house. A reading that is not `Ok` fails.
    fn module_clauses_hold(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        clauses: &[FilterClause],
        event: &ModuleEvent,
        house: Option<u32>,
    ) -> bool {
        if clauses.is_empty() {
            return true;
        }
        // Viewpoint properties read for the trigger house (appendix 7).
        let trigger_view = super::View::of_trigger_house(house);
        let house = house.map_or(0, |index| house_ref(index as usize));
        self.with_module_host(rules, source, |host| {
            let standard = host.standard_view();
            let trigger_house = if host.is_standard_player() {
                host.seat_house().map(|index| index as u32)
            } else {
                None
            };
            let read_house = trigger_house.map_or(house, |index| house_ref(index as usize));
            let reader = host.reader();
            clauses.iter().all(|clause| {
                let reading = match clause.subject {
                    FilterSubject::Subject(prop) => match standard {
                        Some(view) => {
                            view.read_gated(event.subject as i64, prop, view.own_view())
                        }
                        None => reader.read_in(event.subject as i64, prop, trigger_view),
                    },
                    FilterSubject::Other(prop) => match standard {
                        Some(view) => view.read_gated(event.other as i64, prop, view.own_view()),
                        None => reader.read_in(event.other as i64, prop, trigger_view),
                    },
                    FilterSubject::House(prop) => match standard {
                        Some(view) => view.read_gated(read_house, prop, view.own_view()),
                        None => reader.read_in(house, prop, trigger_view),
                    },
                    FilterSubject::Var { var, target } => {
                        let scope = match target {
                            VarTarget::Global => 0,
                            VarTarget::Subject => event.subject as i64,
                            VarTarget::Other => event.other as i64,
                            VarTarget::House => read_house,
                        };
                        match standard {
                            Some(view) => view.var_get(scope, var),
                            None => reader.read_var(scope, var),
                        }
                    }
                };
                matches!(reading, Ok((value, Status::Ok)) if clause.holds(value))
            })
        })
    }

    /// Runs a firing trigger's actions in order: module actions queue a
    /// record for the module phase, the others run now through
    /// [`run_action`] with the trigger house (RFC section 5, "Action
    /// timing").
    fn fire_module_trigger(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        holder: u64,
        event: &ModuleEvent,
        house: Option<u32>,
    ) {
        let Some((source, delivers_only)) = self
            .trigger_runtime()
            .module_triggers()
            .get(handle)
            .map(|trigger| {
                let actions = trigger.actions();
                (
                    trigger.source(),
                    actions.iter().all(|action| action.kind == ACTION_MODULE),
                )
            })
        else {
            return;
        };
        let record = self.module_event_record(rules, source, handle, holder, event, None);
        // Past the chain caps the firing waits, with this record, for the
        // next module phase (RFC section 5, "Chains"). A firing that only
        // queues records runs nothing now, so it cannot extend a chain: it
        // neither counts nor waits, and a module that only watches leaves
        // the chains of the others as they are.
        let frame = self.session().binary_frame();
        if !delivers_only && !ext_runtime_mut(self.ext_modules_mut()).chain.admit(frame) {
            self.module_triggers_mut()
                .defer_capped(handle, holder, record);
            return;
        }
        let record_house = event.house.or(house);
        self.run_module_trigger_actions(rules, frame_effects, handle, record, house, record_house);
    }

    /// A firing trigger's actions, in order, on `record`: the trigger house
    /// is `house`, the record carries `record_house`.
    fn run_module_trigger_actions(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        record: EventRecord,
        house: Option<u32>,
        record_house: Option<u32>,
    ) {
        let Some(trigger) = self.trigger_runtime().module_triggers().get(handle) else {
            return;
        };
        let (source, actions) = (trigger.source(), trigger.actions().to_vec());
        let trigger_house =
            house.and_then(|index| self.houses().order().get(index as usize).copied());
        let record = EventRecord {
            house: record_house.map_or(0, |index| house_ref(index as usize)),
            ..record
        };
        for action in actions {
            if action.kind == ACTION_MODULE {
                self.module_triggers_mut().enqueue(
                    source,
                    EventRecord {
                        key: action.params.id,
                        args: action.params.value as i32,
                        target: action.target as i32,
                        ..record
                    },
                );
                continue;
            }
            // In a trigger, house 0 is the trigger house and the event
            // supplies the other object (appendix 5.1).
            let mut params = action.params;
            params.other = record.other;
            let target = match action.target {
                ActionTarget::Subject => record.subject,
                ActionTarget::Other => record.other,
                ActionTarget::TagHolder => record.holder,
                ActionTarget::Projectile => record.projectile,
                // House 0 is the trigger house (RFC 6b), for the actions
                // that write any reference (`SetProperty`, `Modify`) too.
                ActionTarget::House if params.house == 0 => record.house,
                ActionTarget::House => params.house,
                ActionTarget::Cell => params.cell,
            };
            let context = ActionContext {
                rules,
                overlay_registry: Some(rules.overlay_registry()),
                frame_effects: &mut *frame_effects,
                text: &action.text,
                trigger_house,
                source,
            };
            ext_runtime_mut(self.ext_modules_mut()).chain.enter();
            let result = run_action(self, action.kind, target, &params, context);
            ext_runtime_mut(self.ext_modules_mut()).chain.leave();
            // `trigger_create` checked the action; what is left is a data
            // error at execution, logged and skipped (RFC 6b).
            match result {
                Ok((_, Status::Ok)) => {}
                Ok((_, status)) => log::info!(
                    target: "ext_module",
                    "trigger {handle} action {} answered {status:?}",
                    action.kind
                ),
                Err(Invalid(why)) => log::warn!(
                    target: "ext_module",
                    "trigger {handle} action {} refused: {why}",
                    action.kind
                ),
            }
        }
    }

    /// The `EventRecord` of `event` for trigger `handle` on `holder`, with
    /// key 0 and the house at array index `house` (0 for none): what a
    /// firing queues for `on_events`, and what a decision request carries.
    fn module_event_record(
        &mut self,
        rules: &RuleSet,
        source: ModuleSource,
        handle: u64,
        holder: u64,
        event: &ModuleEvent,
        house: Option<u32>,
    ) -> EventRecord {
        let house = house.map_or(0, |index| house_ref(index as usize));
        let [x, y, z] = if let Some(at) = event.at {
            at
        } else if event.at_subject {
            self.with_module_host(rules, source, |host| {
                ["X", "Y", "Z"].map(|name| {
                    match property_id(name)
                        .map(|prop| host.reader().read(event.subject as i64, prop))
                    {
                        Some(Ok((value, Status::Ok))) => i32::try_from(value).unwrap_or(-1),
                        _ => -1,
                    }
                })
            })
        } else {
            [-1; 3]
        };
        EventRecord {
            key: 0,
            kind: event.kind,
            trigger: handle as i64,
            holder: holder as i64,
            subject: event.subject as i64,
            other: event.other as i64,
            house,
            projectile: event.projectile as i64,
            modifier: event.modifier as i64,
            cell: event.cell.map_or(0, |(x, y)| cell_ref(x, y)),
            value: event.value,
            value2: event.value2,
            id: event.id,
            frame: self.session().binary_frame() as i32,
            x,
            y,
            z,
            args: 0,
            target: 0,
        }
    }

    /// The module phase's delivery for module `index`: its queued records go
    /// to `on_events` in batches of what the delivery area holds, 16 at most,
    /// each with a whole budget. The first batch always starts unless an
    /// `on_message` call already did this frame (`messaged`, RFC section 5:
    /// the first of either), so `ProductionAllowed` spending the frame's
    /// budget cannot starve delivery; later batches start while the frame's
    /// use is below the budget, up to [`MAX_RECORDS_PER_FRAME`] records.
    /// The rest wait, in order, for the next frame. Records of a disabled or removed trigger,
    /// and every record once the game has ended, are dropped. The module
    /// stops when producers hit the queue cap or delivery leaves too much backlog.
    fn deliver_ext_module_events(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        index: usize,
        messaged: bool,
    ) -> Result<(), Fault> {
        let Some(slot) = ext_slots(self.ext_modules()).get(index) else {
            return Ok(());
        };
        let (source, capacity) = (slot.source, slot.module.batch_capacity());
        let ended = self.session().outcome_request().is_some();
        let triggers = self.module_triggers_mut();
        if capacity == 0 || ended {
            triggers.clear_queue(source);
            return Ok(());
        }
        if triggers.queue_overflowed(source) {
            return Err(Fault::Backlog(MAX_QUEUED_RECORDS + 1));
        }
        let ready = triggers.prepare_delivery(source).min(MAX_RECORDS_PER_FRAME);
        let frame = self.session().binary_frame();
        let mut delivered = 0;
        while delivered < ready {
            let slot = &mut ext_slots_mut(self.ext_modules_mut())[index];
            if !slot.may_start_call(frame) && (delivered > 0 || messaged) {
                break;
            }
            let budget = slot.frame_budget;
            let batch = self
                .module_triggers_mut()
                .take(source, capacity.min(ready - delivered));
            if batch.is_empty() {
                break;
            }
            delivered += batch.len();
            let used = self.with_ext_module(
                rules,
                overlay_registry,
                frame_effects,
                index,
                |module: &mut SimModule, host| module.deliver(&batch, budget, host),
            )?;
            ext_slots_mut(self.ext_modules_mut())[index].charge_frame_ops(frame, used);
        }
        let triggers = self.trigger_runtime().module_triggers();
        if triggers.queue_overflowed(source) {
            return Err(Fault::Backlog(MAX_QUEUED_RECORDS + 1));
        }
        let backlog = triggers.queued(source);
        if backlog > MAX_BACKLOG_RECORDS {
            return Err(Fault::Backlog(backlog));
        }
        Ok(())
    }
}

/// Whether a `Timer` event's period ends on `frame`.
pub(super) fn timer_due(event: &EventDef, created: u32, frame: u32) -> bool {
    let interval = u32::try_from(event.interval).unwrap_or(0);
    interval > 0 && frame > created && (frame - created) % interval == 0
}
