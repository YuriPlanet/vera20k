//! The event-type control points of RFC 0001 0.0.22 (appendix 4.3 and
//! 4.5): cheap decision points and delivered events on a unit's targeting,
//! firing, retaliation, movement, crushing, harvesting, deployment,
//! veterancy and cloak. Each entry checks `module_decides` or
//! `module_listens` before it reads any state, and an event built from its
//! arguments alone goes nowhere without a listener
//! (`Simulation::raise_module_event` checks), so nothing is read without
//! one (RFC 15.1).
//! None keeps state across frames: every decision completes at its commit
//! point and every delivered event is raised there.
//!
//! Decision points (decision-only, tier `preview`; 1 allow, 0 refuse unless
//! noted; asked only at commit points, never in the parallel target scan
//! `scan_batch` or the path batch `path_batch`):
//! - `FireAllowed` (veto): the fire routines' GetFireError ask
//!   (`combat::world_fire`, Unit `0x00736E3A`, Infantry `0x005206F3`,
//!   Aircraft `0x0041832E`, a building's admitted shot) once it answered OK;
//!   a refusal answers Rearm, as `DisableWeapons` does. `other` the target
//!   object, `cell` the target cell, `value` the weapon slot, `id` the
//!   weapon.
//! - `Retaliate`: TechnoClass::ReceiveDamage's retaliation tail
//!   (`0x00702A43`), after ShouldRetaliate answered, for a hit with a
//!   source; `native` that answer, `other` the source, `id` the warhead. A
//!   1 still needs the source in reach to take Override_Mission; either
//!   answer then reaches the scatter tail with it.
//! - `DestinationSet`: the represented class setter `Assign_Destination`
//!   (vt+0x480; `mission::concrete_effects`, Unit `0x00741970`, Infantry
//!   `0x0051AA40`, Aircraft `0x0041AA80`, Building) for a non-null
//!   destination. The result is a reference: the native destination (an
//!   object or cell, also in `other` or `cell`), another object or cell, or
//!   0 for none (the NULL destination). A reference to no live object or to
//!   an off-map cell, or one the setter's admission refuses, keeps the
//!   native destination.
//! - `CrushAllowed` (veto): Crush_Or_Prescatter_Cell (`0x007416A0`) for each
//!   occupant the crusher would crush (`bump_crush::crushes`), on the
//!   victim, `other` the crusher. A refusal leaves that occupant alive in
//!   the cell, as a commit-time `crushes` refusal does. Can_Enter_Cell's
//!   crush codes 4 and 5 (`0x0073F0A0`, a path query the RFC keeps free of
//!   module calls) are not asked, so the crusher still drives in.
//! - `HarvestCell`: `Scan_For_Tiberium` (vt+0x338, `miner::ore_scan`) for a
//!   miner or slave manager, asked right after the scan by the first caller
//!   holding the world (Mission_Harvest's step driver for a miner): the result is the cell to harvest, a cell
//!   reference (`native` the scanned cell's, 0 for none) or 0 for none; an
//!   off-map cell keeps the native answer.
//! - `DeployAllowed` (veto): before UnitClass::Deploy's transaction
//!   (`0x007393C0`, after its placement test), at a simple deployer's
//!   deploy admission (`0x00739AC0`) and before every infantryman's
//!   Do_Action(Deploy): Mission_Unload `0x0051F6E0` asks first; the
//!   unforced requests (`deploy::infantry_request_deploy`: the pending
//!   deploy `0x00521B40`, the computer's automatic deploy `0x00521631`, the
//!   Approach arm `0x00522472`) wait as a note that the first caller
//!   holding the world asks about right after the call. A
//!   refusal leaves the object as a refused deploy does: a DeploysInto unit
//!   queues Guard (without the EVA), a simple deployer's or an
//!   infantryman's Unload ends in Guard without deploying, the others stay
//!   as they stand. Undeploys are not asked.
//! - `TargetChanged` (0.6.14): the represented class setter `Assign_Target`
//!   before its store, for a non-null target other than the one held. The
//!   result is a reference: the native target (an object or cell, also in
//!   `other` or `cell`), another object or cell, or 0 for none. A reference
//!   to no live object, to an off-map cell, or to a target GetFireError
//!   answers ILLEGAL or CANT for (range aside) keeps the native target. A
//!   scan asks again on each scan whose target the object does not hold.
//!   The bare writes listed below are not asked.
//!
//! Delivered events (tier `v1`):
//! - `TargetChanged`: after the represented class setter `Assign_Target`
//!   (`0x006FCDB0`'s store at `0x006FCF3E`, `mission::concrete_effects`)
//!   changed TarCom, and after the bare writes with the world at hand
//!   (PointerExpired's clear, the arrival handler, a Temporal firer, a
//!   drainer, a parasite, a paradrop plane giving up). `other` the new
//!   target object, `cell` its cell; both 0 when cleared.
//! - `Deployed`: `value` 1 deployed, 0 undeployed; `other` the object it
//!   became, 0 when it stays itself.
//! - `Promoted`: `value` the new rank (1 veteran, 2 elite), at the rank
//!   sample (`0x006FA054`, Ares `1004F2E0`).
//! - `ExperienceGained`: on each recipient of a kill's experience, `other`
//!   the victim, `value` the gain in hundredths of a rank (`combat::
//!   record_kill`).
//! - `Cloaked` and `Decloaked`: when a cloak completes (state 1 → 2,
//!   `0x006FBA98`; a building's fade stage 15, `0x00454E7F`) and when an
//!   uncloak does (3 → 0; fade stage 0).
//!
//! Residuals:
//! - `MissionChanged` (100048) has no raise point yet: Commence, Assign,
//!   Override and Restore write the entity's MissionClass with neither the
//!   rules nor the frame effects at hand, from a score of callers.
//! - `TargetChanged` is not raised for the target a newly constructed object
//!   starts with (a survivor's planter, a paradrop plane's cell).
//! - `DeployAllowed` and `Deployed` do not cover Ares' convert-on-deploy
//!   arms beyond the simple deployer's.

use vera20k_wasm_ext_abi::decide::{
    EVENT_CRUSH_ALLOWED, EVENT_DEPLOY_ALLOWED, EVENT_DESTINATION_SET, EVENT_FIRE_ALLOWED,
    EVENT_HARVEST_CELL, EVENT_RETALIATE,
};
use vera20k_wasm_ext_abi::triggers::{
    EVENT_CLOAKED, EVENT_DECLOAKED, EVENT_DEPLOYED, EVENT_PROMOTED, EVENT_TARGET_CHANGED,
};

use super::decide::{DecideAsk, allow};
use super::{ModuleEvent, Ref, cell_ref, decode_ref};
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::map_cell_in_bounds;

/// A reference to `target`'s object or cell, for `other` and `cell`.
pub(super) fn target_fields(
    entities: &EntityStore,
    target: Option<TargetKind>,
) -> (u64, Option<(u16, u16)>) {
    match target {
        None => (0, None),
        Some(TargetKind::Cell(x, y)) => (0, Some((x, y))),
        Some(TargetKind::Entity(id)) => (
            id,
            entities
                .get(id)
                .map(|entity| (entity.position.rx(), entity.position.ry())),
        ),
    }
}

/// A NavCom destination as a module reference.
pub(super) fn destination_ref(destination: NavTargetRef) -> i64 {
    match destination {
        NavTargetRef::Cell { rx, ry } | NavTargetRef::Deck { rx, ry, .. } => cell_ref(rx, ry),
        NavTargetRef::Object { id } => id as i64,
    }
}

/// An object or cell reference; anything else is not an answer.
fn object_or_cell(answer: i64) -> Option<i64> {
    match decode_ref(answer) {
        Ok(None | Some(Ref::Object(_) | Ref::Cell { .. })) => Some(answer),
        _ => None,
    }
}

/// A cell reference or 0; anything else is not an answer.
fn cell_or_none(answer: i64) -> Option<i64> {
    match decode_ref(answer) {
        Ok(None | Some(Ref::Cell { .. })) => Some(answer),
        _ => None,
    }
}

/// `FireAllowed` for `shooter` about to fire weapon slot `slot` (weapon ID
/// `weapon`, −1 unknown) at `target` (module docs): the request, `None`
/// without a decider. A refusal
/// ([`Decided::refuses`](super::decide::Decided::refuses)) answers Rearm.
pub(crate) fn fire_allowed_ask(
    trigger_runtime: &TriggerRuntime,
    entities: &EntityStore,
    rules: &RuleSet,
    shooter: u64,
    target: TargetKind,
    slot: i32,
    weapon: Option<&str>,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_FIRE_ALLOWED) {
        return None;
    }
    let (other, cell) = target_fields(entities, Some(target));
    let event = ModuleEvent {
        other,
        cell,
        value: i64::from(slot),
        id: weapon
            .and_then(|name| rules.weapon_index(name))
            .map_or(-1, |index| index as i32),
        ..ModuleEvent::new(EVENT_FIRE_ALLOWED, shooter)
    };
    Some(DecideAsk::new(event, 1, allow))
}

/// `Retaliate` for `victim` hit by `source` with warhead `warhead` (module
/// docs), whose native ShouldRetaliate answered `native`: the request,
/// `None` without a decider. An answer of 1 retaliates, 0 does not.
pub(crate) fn retaliate_ask(
    trigger_runtime: &TriggerRuntime,
    interner: &StringInterner,
    rules: &RuleSet,
    victim: u64,
    source: u64,
    warhead: InternedId,
    native: bool,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_RETALIATE) {
        return None;
    }
    let event = ModuleEvent {
        other: source,
        id: rules
            .warhead_index(interner.resolve(warhead))
            .map_or(-1, |index| index as i32),
        ..ModuleEvent::new(EVENT_RETALIATE, victim)
    };
    Some(DecideAsk::new(event, i64::from(native), allow))
}

/// `DestinationSet` for `subject` handed the non-null `native` destination
/// (module docs): the request, `None` without a decider
/// ([`destination_set_answer`]).
pub(crate) fn destination_set_ask(
    trigger_runtime: &TriggerRuntime,
    entities: &EntityStore,
    subject: u64,
    native: NavTargetRef,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_DESTINATION_SET) {
        return None;
    }
    let native_ref = destination_ref(native);
    let (other, cell) = match native {
        NavTargetRef::Cell { rx, ry } | NavTargetRef::Deck { rx, ry, .. } => (0, Some((rx, ry))),
        NavTargetRef::Object { id } => target_fields(entities, Some(TargetKind::Entity(id))),
    };
    let event = ModuleEvent {
        other,
        cell,
        value: native_ref,
        ..ModuleEvent::new(EVENT_DESTINATION_SET, subject)
    };
    Some(DecideAsk::new(event, native_ref, object_or_cell))
}

/// What `DestinationSet`'s `answer` (`None` when no link answered) makes of
/// the `native` destination: `None` keeps it, `Some(None)` asks for no
/// destination, `Some(Some(_))` replaces it with a live object or an
/// on-map cell. The setter's own admission of a replacement is the
/// caller's.
pub(crate) fn destination_set_answer(
    entities: &EntityStore,
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    native: NavTargetRef,
    answer: Option<i64>,
) -> Option<Option<NavTargetRef>> {
    let answer = answer?;
    if answer == destination_ref(native) {
        return None;
    }
    match decode_ref(answer).ok()? {
        None => Some(None),
        Some(Ref::Object(id)) if entities.get(id).is_some() => Some(Some(NavTargetRef::object(id))),
        Some(Ref::Cell { x, y })
            if map_cell_in_bounds(
                playfield_bounds,
                playfield_size_height,
                (x as i16, y as i16),
            ) =>
        {
            Some(Some(NavTargetRef::cell(x, y)))
        }
        _ => None,
    }
}

/// `TargetChanged`'s decision form for `subject` about to take the non-null
/// `native` target (module docs): the request, `None` without a decider or
/// when the target is the one it holds ([`target_changed_answer`]).
pub(crate) fn target_changed_ask(
    trigger_runtime: &TriggerRuntime,
    entities: &EntityStore,
    subject: u64,
    native: TargetKind,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_TARGET_CHANGED)
        || entities.attack_target_of(subject) == Some(native)
    {
        return None;
    }
    let native_ref = destination_ref(native.into());
    let (other, cell) = target_fields(entities, Some(native));
    let event = ModuleEvent {
        other,
        cell,
        value: native_ref,
        ..ModuleEvent::new(EVENT_TARGET_CHANGED, subject)
    };
    Some(DecideAsk::new(event, native_ref, object_or_cell))
}

/// What the decision's `answer` makes of the `native` target, as
/// [`destination_set_answer`]: `None` keeps it, `Some(None)` sets no target.
/// Whether the subject may attack a replacement is the caller's.
pub(crate) fn target_changed_answer(
    entities: &EntityStore,
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    native: TargetKind,
    answer: Option<i64>,
) -> Option<Option<TargetKind>> {
    destination_set_answer(
        entities,
        playfield_bounds,
        playfield_size_height,
        native.into(),
        answer,
    )
    .map(|replacement| {
        replacement.map(|replacement| match replacement {
            NavTargetRef::Cell { rx, ry } | NavTargetRef::Deck { rx, ry, .. } => {
                TargetKind::Cell(rx, ry)
            }
            NavTargetRef::Object { id } => TargetKind::Entity(id),
        })
    })
}

/// `CrushAllowed` for `crusher` about to crush `victim` (module docs): the
/// request, `None` without a decider. A refusal
/// ([`Decided::refuses`](super::decide::Decided::refuses)) leaves the victim.
pub(crate) fn crush_allowed_ask(
    trigger_runtime: &TriggerRuntime,
    crusher: u64,
    victim: u64,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_CRUSH_ALLOWED) {
        return None;
    }
    let event = ModuleEvent {
        other: crusher,
        ..ModuleEvent::new(EVENT_CRUSH_ALLOWED, victim)
    };
    Some(DecideAsk::new(event, 1, allow))
}

/// `HarvestCell` for `harvester`, whose scan answered `native` (module
/// docs): the request, `None` without a decider ([`harvest_cell_answer`]).
pub(crate) fn harvest_cell_ask(
    trigger_runtime: &TriggerRuntime,
    harvester: u64,
    native: Option<(u16, u16)>,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_HARVEST_CELL) {
        return None;
    }
    let native_ref = native.map_or(0, |(x, y)| cell_ref(x, y));
    let event = ModuleEvent {
        cell: native,
        value: native_ref,
        ..ModuleEvent::new(EVENT_HARVEST_CELL, harvester)
    };
    Some(DecideAsk::new(event, native_ref, cell_or_none))
}

/// The cell to harvest, or `None`, once `HarvestCell` answered `answer`
/// (`None` when no link did) on the scan's `native`.
pub(crate) fn harvest_cell_answer(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    native: Option<(u16, u16)>,
    answer: Option<i64>,
) -> Option<(u16, u16)> {
    let Some(answer) = answer else {
        return native;
    };
    match decode_ref(answer) {
        Ok(None) => None,
        Ok(Some(Ref::Cell { x, y }))
            if map_cell_in_bounds(
                playfield_bounds,
                playfield_size_height,
                (x as i16, y as i16),
            ) =>
        {
            Some((x, y))
        }
        _ => native,
    }
}

/// `DeployAllowed` for `deployer` (module docs): the request, `None`
/// without a decider. A refusal
/// ([`Decided::refuses`](super::decide::Decided::refuses)) keeps it from
/// deploying.
pub(crate) fn deploy_allowed_ask(
    trigger_runtime: &TriggerRuntime,
    deployer: u64,
) -> Option<DecideAsk<'static>> {
    if !module_decides_deploy(trigger_runtime) {
        return None;
    }
    let event = ModuleEvent::new(EVENT_DEPLOY_ALLOWED, deployer);
    Some(DecideAsk::new(event, 1, allow))
}

/// Whether a module trigger decides `DeployAllowed`: without one
/// [`deploy_allowed_ask`] asks nothing and every deploy is allowed.
#[inline]
pub(crate) fn module_decides_deploy(trigger_runtime: &TriggerRuntime) -> bool {
    trigger_runtime.module_decides(EVENT_DEPLOY_ALLOWED)
}

/// The TarCom of `subject` now, for [`ModuleEvent::target_changed`] after a
/// write; `None` both without the object and without a target.
pub(crate) fn module_target_before(
    entities: &EntityStore,
    triggers: &TriggerRuntime,
    subject: u64,
) -> Option<TargetKind> {
    if !triggers.module_listens(EVENT_TARGET_CHANGED) {
        return None;
    }
    entities.attack_target_of(subject)
}

impl ModuleEvent {
    /// `TargetChanged` on `subject` when its TarCom no longer holds `before`
    /// (module docs); `None` without a listener, without the object or
    /// without a change. Each TarCom writer with the world at hand raises it
    /// (`Simulation::raise_module_event`) right after its write.
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn target_changed(
        trigger_runtime: &TriggerRuntime,
        entities: &EntityStore,
        subject: u64,
        before: Option<TargetKind>,
    ) -> Option<Self> {
        if !trigger_runtime.module_listens(EVENT_TARGET_CHANGED) {
            return None;
        }
        let now = entities.attack_target(subject)?.target();
        if now == before {
            return None;
        }
        let (other, cell) = target_fields(entities, now);
        Some(Self {
            other,
            cell,
            ..Self::new(EVENT_TARGET_CHANGED, subject)
        })
    }

    /// `Deployed` on `subject` (module docs): `deployed` false for an
    /// undeploy; `became` the object it turned into. The deploy and undeploy
    /// sites raise it (`Simulation::raise_module_event`): a DeploysInto
    /// unit's deploy and a building's undeploy (`world_spawn`), an
    /// infantryman's (`infantry_action`) and a simple deployer's
    /// (`unit_simple_deploy`).
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn deployed(subject: u64, became: Option<u64>, deployed: bool) -> Self {
        Self {
            other: became.unwrap_or(0),
            value: i64::from(deployed),
            ..Self::new(EVENT_DEPLOYED, subject)
        }
    }

    /// `Promoted` on `subject`, `rank` 1 veteran or 2 elite. The rank sample
    /// (`0x006FA054`, Ares `1004F2E0`) raises it
    /// (`Simulation::raise_module_event`).
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn promoted(subject: u64, rank: i64) -> Self {
        Self {
            value: rank,
            ..Self::new(EVENT_PROMOTED, subject)
        }
    }

    /// `Cloaked` (`cloaked`) or `Decloaked` on `subject`. The cloak tick
    /// raises it (`Simulation::raise_module_event`) when a cloak completes
    /// (`0x006FBA98`; a building's fade stage 15, `0x00454E7F`) or an
    /// uncloak does.
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn cloak_edge(subject: u64, cloaked: bool) -> Self {
        let kind = if cloaked {
            EVENT_CLOAKED
        } else {
            EVENT_DECLOAKED
        };
        Self::new(kind, subject)
    }
}
