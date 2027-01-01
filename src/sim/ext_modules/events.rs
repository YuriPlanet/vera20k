//! The event kinds module triggers take beyond `TakeDamage`, `Killed`,
//! `Fire` and `Timer` (RFC 0001 appendix 4): what `trigger_create` accepts
//! of each, where each is raised and what its record holds.
//!
//! Stock events 0..61 and, when Ares plays (`rules.ares_form()`), Ares
//! events 62..88 (appendix 4.1, 4.2), read through the trigger runtime's own
//! predicates (`trigger_runtime::module_events`; Ares' through
//! TEventExt::HasOccured 1004F7A0):
//! - object events 1, 4, 6, 7, 29, 34, 35, 38..44, 48, 49 and Ares 62..74,
//!   79, 80, 83..85, raised for bound objects at the object Tag funnel
//!   (`dispatch_object_tag_input`, the Tag6E53A0 ingress every native site
//!   uses); `other` is the raise's source or acting object;
//! - object events 2 (`SpiedBy`) and 3 (`ThievedBy`), which no native site
//!   raises on a Tag, raised for module triggers only
//!   (`ModuleEvent::infiltration`): 2 on the building after
//!   BuildingClass::Infiltrate (`0x004571E0`, the PerCell spy arm
//!   `0x0051A002`), the spy as `other`; 3 on the vehicle a thief took
//!   (TryThiefVehicleCapture `0x005203F7..0x0052046D` after ChangeOwner,
//!   Ares' capture `10045B60` after its Tag events), the thief as `other`,
//!   before the thief leaves. 3's `value` is the thief's house, which the
//!   record carries;
//! - cell events 25 and 26, for cells bound with a cell reference, from the
//!   foot's per-cell arrival (Foot4D8A70..4D8B66): a bound cell on the
//!   arrival cell's row (25) or column (26); and cell event 31 for a bound
//!   cell of the span a bridge collapse walks (fallen or not), after the
//!   map's own Tag at the walk's per-cell raise (575EE0, for a high
//!   bridge's collapse and an ordinary bridge's alike), `cell` the bound
//!   cell. A repair raises nothing, as natively;
//! - global raised events, for every global trigger: 23 (team leaves map,
//!   `id` a TeamType, beside TeamClass's event-23 Tag broadcasts 6E92D0 and
//!   6EA49F), 50 (any crate, at Pickup481A7F where the crate marks the
//!   Scenario crate byte) and Ares 75..77 (SWTypeExt::Activate 10032020 and
//!   Deactivate 100325D0, which raise them on the owner's House Tags: a
//!   trigger with a fixed house takes only its own house's);
//! - House events 5, 8..12, 15..22, 30, 32, 52, 55..58 and Ares 78, 81, 82,
//!   polled every eighth frame, and logic events 13, 14, 27, 28, 36, 37,
//!   45..47, 60, 61 and Ares 86, every frame, at the start of the module
//!   phase. Ares' `id` names the TechnoType (77: the SuperWeaponType).
//!
//! Stock events module triggers do not take (`Unsupported`):
//! - 0 is private and never true;
//! - 24, 53, 54 and 59 reach only map CellTags and the Map tag list, whose
//!   binding a module trigger has no form for;
//! - 33 (selected) depends on one player's selection and is off online;
//! - 51 (random delay) draws the native random stream for each trigger;
//! - Ares 87 and 88 read `value` as Ares' ResolveHouseParam selector
//!   (Country index or Player@X), not as a house index.
//!
//! New delivered events (appendix 4.3):
//! - `Birth` after a produced object's RecordLastBuilt (`0x004FB6B0`), with
//!   the factory or yard as `other` where the site knows it; after each
//!   member a reinforcement placed (SpawnReinforcements 65D8E0's Unlimbo
//!   loop 65E010 or its building exit, Chrono reinforcement 65EC30), the
//!   building of TActionCreateBuilding 6E4200 (after its Grand_Opening),
//!   each object HouseClass 50D440/50D320 recreates (stock actions 126 and
//!   130), and a module's `CreateObject`; for the building a unit deployed
//!   into (UnitClass::Deploy `0x007393C0`, before the unit's UnInit) and
//!   the unit a building undeployed into (Mission_Selling `0x00449CEA`,
//!   before the building's UnInit), the origin as `other`; for each
//!   survivor, crewman and pilot placed (SpawnSurvivors `0x00442D90`, a
//!   sale's crew `0x0044A5F0`, a dying unit's crew `0x007381BC`, Ares'
//!   pilots `10046540`), the building or vehicle as `other`;
//! - `TransportEntered` (passenger) and `PassengerAdded` (transport) at the
//!   end of AddPassenger (`0x00710670`), `value` the passenger's size;
//!   `TransportExited` and `PassengerRemoved` after a cargo departure placed
//!   its passenger (CargoClass::RemoveFirstPassenger 0x00473430, then the
//!   route's Unlimbo); in their garrison form (`value2` 1, `value` the
//!   occupants then inside) when an occupier enters (AddGarrisonOccupant
//!   `0x00522A18`), is ejected (SellBuilding `0x00457DE0`, after its
//!   placement bracket) or leaves inside (KillOccupants `0x004585C0`, an
//!   assault, Ares' fatal occupant hit; before the UnInit);
//! - `AttackedBy` on the target object after a FireAt that launched its
//!   bullet (Techno6FDD50), beside the shooter's `Fire`;
//! - `FatalDamage` after the Strength write that leaves 0 (Object5F5390),
//!   before Kill and Destroy, which read the live Strength again; and before
//!   the Record_The_Kill (vt+0xE0) of every death without a damage commit
//!   (`Simulation::record_the_kill`: crush, Temporal erase, a crash's live
//!   prefix, passengers and slaves dying inside, Magnetron drops, warp
//!   sinks), `value` the Strength left, `id` −1. A sale is no death;
//! - `Crushed` on the victim once a crush is decided, before its kill:
//!   Crush_Or_Prescatter_Cell (`0x007416A0`) and the Magnetron or Jumpjet
//!   landing crush (`0x0054CCDE`);
//! - `Detonated` after a fired projectile's whole detonation
//!   (`ModuleEvent::detonated`);
//! - `TargetChanged`, `Deployed`, `Promoted`, `ExperienceGained`, `Cloaked`
//!   and `Decloaked` at the unit control points (`ext_modules::control`);
//! - `HouseTransferred` at the end of ChangeOwner (`0x007014A0`), `house`
//!   the old house, `value` 1 when CaptureManager's Capture (0x00471D40),
//!   FreeUnit (0x004720D5), PsyDom's permanent capture or Ares' permanent
//!   mind control and Dominator transfer the object;
//! - `SuperWeaponLaunched` after SuperClass::Launch (`0x006CC390`);
//! - `ModifierStart`, `ModifierStacks` and `ModifierExpire` on the modified
//!   object, from the modifier store's callers (`ext_modules::modifiers`);
//! - `Commanded` on each actor of a command the receiver
//!   (EventClass::Execute 0x004C6CB0) applied, and `OrderRefused` (global)
//!   for one it refused, player commands and module orders alike, after the
//!   receiver in the command step (`ext_modules::orders`). The local
//!   provisional `OrderSucceeded` (1056, global) is the one success receipt
//!   for a command with no actor subjects (house-wide queue, place, take and
//!   the like); actor commands never raise it, and only a StandardPlayer
//!   seat can listen to it: `raises` answers no.
//!
//! Polling events (appendix 4.4): `PropertyPoll`, `HousePowerPoll` (the
//! trigger's house's `PowerOutput` minus `PowerDrain`), `ModifierCountPoll`
//! (modifiers on the subject in group `id` that the trigger's module
//! added), `DistancePoll` (the subject's `X`, `Y` to the centre of the cell
//! or waypoint `value`, by Sqrt_Approx 0x4CAC40, compared with `id`) and
//! `VariablePoll`, checked at the start of the module phase every
//! `interval` frames counted from the trigger's creation, or from the latest
//! change of a `VariablePoll`'s variable; an object on frames where that
//! count matches its creation serial modulo `interval`. Each fires when its
//! condition becomes true and only again after a check finds it false; the
//! record's `value` is the reading.
//!
//! Residuals:
//! - `Birth` is not raised for paradropped reinforcement members (they
//!   leave their plane later, raising `TransportExited`), spawned aircraft,
//!   crate units or the map's own starting objects (placed before modules
//!   install); `value` (production time) is −1.
//! - Cargo that leaves other than by a departure (a dying or crashing
//!   transport, an uninit) raises no `TransportExited`/`PassengerRemoved`,
//!   and neither does Ares' trench traverse moving an occupant between
//!   buildings (`transfer_garrison_head`).
//! - Stock 19..22 read `value` as the class type index; the `id` form is
//!   not read. Ares 77 compares the launched type's first 24 bytes with the
//!   whole name of `id`.
//! - Polls on type-bound triggers walk the object IDs on a frame something
//!   is due and read the types of that phase's objects alone (RFC 15.1
//!   item 1 wants a side column). A type-bound trigger's `Timer` reads every
//!   object's type when due.
//! - `HitByWarhead` and `HitTarget` miss a `Webby=` hit that webs its
//!   infantry, which leaves the receiver before any damage; `HitTarget` also
//!   misses hits without a projectile (`ModuleEvent::hits`).
//! - The other 4.3 events answer `Unsupported`: `SpawnFire`, `MissionChanged`
//!   (`ext_modules::control`),
//!   `HouseTransfer` (before ChangeOwner, which would have to recheck) and
//!   the modifier events.
//! - StandardPlayer-only economic lifecycle events: `ProductionCancelled`
//!   (1025) is raised after a real native `AbandonProduction` refund credits
//!   the owner (`AbandonTail`), with the exact held product serial, owner
//!   house, product type, refund and remaining balance. `Sold` (1066) and
//!   `SaleRefund` (1067) are raised at the native refund credit of a completed
//!   building sale or Ares repair-depot unit sale. `RepairToggled` (1068) is
//!   raised after the native ToggleRepair command actually flips an own
//!   building's RepairByte. All are global for a StandardPlayer seat only;
//!   foreign houses, hidden objects, illegal payloads and compatibility or
//!   non-standard listeners are filtered.

use super::SimExtModulesExt;
use super::triggers::SimExtTriggers;
use std::collections::BTreeSet;

use vera20k_wasm_ext::triggers::{
    ACTION_MODULE, EVENT_ATTACKED_BY, EVENT_BIRTH, EVENT_CRUSHED, EVENT_DETONATED,
    EVENT_DISTANCE_POLL, EVENT_FATAL_DAMAGE, EVENT_FIRE, EVENT_HIT_BY_WARHEAD, EVENT_HIT_TARGET,
    EVENT_HOUSE_POWER_POLL, EVENT_HOUSE_TRANSFERRED, EVENT_INI_ENTRY, EVENT_INI_KEY, EVENT_KILLED,
    EVENT_MODIFIER_COUNT_POLL, EVENT_MODIFIER_EXPIRE, EVENT_MODIFIER_STACKS, EVENT_MODIFIER_START,
    EVENT_MODULE, EVENT_PASSENGER_ADDED, EVENT_PASSENGER_REMOVED, EVENT_PROPERTY_POLL,
    EVENT_SUPER_WEAPON_LAUNCHED, EVENT_TAKE_DAMAGE, EVENT_TIMER, EVENT_TRANSPORT_ENTERED,
    EVENT_TRANSPORT_EXITED, EVENT_VARIABLE_POLL, EventDef,
};
use vera20k_wasm_ext::triggers::{
    EVENT_CLOAKED, EVENT_COMMANDED, EVENT_DECLOAKED, EVENT_DEPLOYED, EVENT_EXPERIENCE_GAINED,
    EVENT_ORDER_REFUSED, EVENT_ORDER_SUCCEEDED, EVENT_ORDER_DISPATCHED, EVENT_FACTORY_PRODUCT_ABANDONED, EVENT_PROJECTILE_INCOMING, EVENT_PROMOTED,
    EVENT_BOMB_EXPLODED, EVENT_C4_EXPLODED, EVENT_ENGINEER_REPAIRED, EVENT_C4_PLANTED, EVENT_GRINDER_REFUND,
    EVENT_PRODUCTION_CANCELLED, EVENT_REPAIR_TOGGLED, EVENT_SALE_REFUND, EVENT_SOLD,
    EVENT_SUICIDE_DETONATED, EVENT_TARGET_CHANGED,
};
use vera20k_wasm_ext::{Invalid, Status, VarScope, property_id, property_name};

use super::triggers::variable_scope;
use super::triggers::EVENT_SPIED_BY;
use super::{Host, ModuleEvent, Ref, decode_ref, house_ref, techno_type};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::triggers::module_trigger_house;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::module_stock_event_holds;
use crate::sim::trigger_runtime::stock_team_type_name;
use crate::sim::trigger_runtime::{
    StockClass, StockReading, TriggerScope, stock_class, stock_poll_due, value_filters_actor_house,
    value_names_house,
};
use crate::sim::world::entity_object_type;
use crate::sim::world::trigger_waypoint_location;
use crate::sim::world::{FrameEffects, Simulation};

/// New delivered events this engine raises (appendix 4.3, and the INI
/// module event of RFC 0001 section 6h).
const DELIVERED: [i32; 30] = [
    EVENT_PROJECTILE_INCOMING,
    EVENT_TAKE_DAMAGE,
    EVENT_HIT_BY_WARHEAD,
    EVENT_HIT_TARGET,
    EVENT_DETONATED,
    EVENT_CRUSHED,
    EVENT_TARGET_CHANGED,
    EVENT_DEPLOYED,
    EVENT_PROMOTED,
    EVENT_EXPERIENCE_GAINED,
    EVENT_CLOAKED,
    EVENT_DECLOAKED,
    EVENT_ATTACKED_BY,
    EVENT_FATAL_DAMAGE,
    EVENT_KILLED,
    EVENT_FIRE,
    EVENT_BIRTH,
    EVENT_TRANSPORT_ENTERED,
    EVENT_TRANSPORT_EXITED,
    EVENT_PASSENGER_ADDED,
    EVENT_PASSENGER_REMOVED,
    EVENT_HOUSE_TRANSFERRED,
    EVENT_TIMER,
    EVENT_SUPER_WEAPON_LAUNCHED,
    EVENT_MODIFIER_START,
    EVENT_MODIFIER_EXPIRE,
    EVENT_MODIFIER_STACKS,
    EVENT_MODULE,
    EVENT_COMMANDED,
    EVENT_ORDER_REFUSED,
];

/// The polling events (appendix 4.4), every one of which this engine checks.
const POLLS: [i32; 5] = [
    EVENT_PROPERTY_POLL,
    EVENT_HOUSE_POWER_POLL,
    EVENT_MODIFIER_COUNT_POLL,
    EVENT_DISTANCE_POLL,
    EVENT_VARIABLE_POLL,
];

/// What `PropertyPoll` reads on a bound object (appendix 4.4); `Money` is
/// its one global form, on the trigger's house.
const OBJECT_POLL_PROPERTIES: [&str; 9] = [
    "Health",
    "HealthPercent",
    "Ammo",
    "PassengerCount",
    "TransportSpaceLeft",
    "Storage",
    "Mission",
    "Moving",
    "LandType",
];

/// The stock events a module trigger takes here: Ares' (62..88) only when
/// Ares plays (appendix 4.2).
fn takes_stock(rules: &RuleSet, kind: i32) -> bool {
    stock_class(kind).is_some() && (kind < 62 || rules.ares_form())
}

/// Whether this engine raises event `kind`: `has_kind(0, kind)`.
pub(super) fn raises(rules: &RuleSet, kind: i32) -> bool {
    takes_stock(rules, kind) || DELIVERED.contains(&kind) || POLLS.contains(&kind)
}

/// Events checked in the module phase rather than raised at a site.
fn is_polled(kind: i32) -> bool {
    POLLS.contains(&kind)
        || matches!(
            stock_class(kind),
            Some(StockClass::House | StockClass::Logic)
        )
}

/// The share of holders whose check falls on one frame: every `interval`
/// frames from the trigger's poll start, staggered by creation serial
/// (appendix 4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PollPhase {
    interval: u32,
    phase: u32,
}

impl PollPhase {
    fn of(interval: i32, start: u32, frame: u32) -> Option<Self> {
        let interval = u32::try_from(interval).ok().filter(|i| *i > 0)?;
        (frame > start).then(|| Self {
            interval,
            phase: (frame - start) % interval,
        })
    }

    fn holds(self, holder: u64) -> bool {
        (holder % u64::from(self.interval)) as u32 == self.phase
    }
}

/// The objects of each phase, with their TechnoTypes, as far as this frame's
/// polls have needed them, so polls on one phase share one scan. An action
/// may create, remove or convert objects, so the scans are dropped whenever
/// a polled trigger with actions is offered an event.
#[derive(Default)]
struct PhaseScans(Vec<(PollPhase, Vec<(u64, u32)>)>);

impl PhaseScans {
    fn objects(
        &mut self,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        due: PollPhase,
    ) -> &[(u64, u32)] {
        let at = match self.0.iter().position(|(scanned, _)| *scanned == due) {
            Some(at) => at,
            None => {
                let objects = entities
                    .iter_sorted()
                    .filter(|(id, _)| due.holds(*id))
                    .filter_map(|(id, entity)| {
                        let handle = interner.type_handle(entity.type_ref(), rules)?;
                        Some((id, handle.0))
                    })
                    .collect();
                self.0.push((due, objects));
                self.0.len() - 1
            }
        };
        &self.0[at].1
    }
}

/// The name of TechnoType or, for Ares 77, SuperWeaponType `def.id`, which
/// stock events 60 and 61 and Ares' typed events compare.
fn stock_type_name<'r>(rules: &'r RuleSet, def: &EventDef) -> Option<&'r str> {
    match def.kind {
        60 | 61 | 78 | 80 | 81 | 82 | 86 => techno_type(rules, def.id).map(|o| o.id.as_str()),
        77 => usize::try_from(def.id)
            .ok()
            .and_then(|index| rules.super_weapon_order.get(index))
            .map(String::as_str),
        _ => None,
    }
}

impl Host<'_, '_> {
    /// The modifiers `source` put on `holder` in group `group` (appendix
    /// 4.4); `None` once the holder is gone.
    fn holder_modifier_count(
        &self,
        holder: u64,
        source: super::ModuleSource,
        group: i32,
    ) -> Option<usize> {
        Some(
            self.sim
                .entities()
                .get(holder)?
                .module_modifier_count(source, group),
        )
    }

    /// The scope variable `var` was declared with.
    fn var_scope(&self, var: i32) -> Result<VarScope, Invalid> {
        variable_scope(self.sim.ext_modules().vars(), var)
    }

    /// What `trigger_create` accepts of one event, and what it binds to:
    /// `Err(status)` for a kind this engine does not raise or a missing
    /// waypoint; invalid arguments are invalid.
    pub(super) fn event_scope(
        &self,
        def: &EventDef,
    ) -> Result<Result<TriggerScope, Status>, Invalid> {
        let object = TriggerScope::Object { weapon: false };
        let invalid = |why: String| Err(Invalid(format!("event {}: {why}", def.kind)));
        if (def.kind == EVENT_TIMER || POLLS.contains(&def.kind)) && def.interval < 1 {
            return invalid(format!("interval {}", def.interval));
        }
        let scope = match def.kind {
            EVENT_TIMER
            | EVENT_SUPER_WEAPON_LAUNCHED
            | EVENT_HOUSE_POWER_POLL
            | EVENT_ORDER_REFUSED => TriggerScope::Global,
            // Subject-bearing StandardPlayer events are initially house-wide;
            // bind_trigger may narrow an eligible trigger to object scope.
            EVENT_ORDER_SUCCEEDED | EVENT_ORDER_DISPATCHED | EVENT_FACTORY_PRODUCT_ABANDONED
            | EVENT_PRODUCTION_CANCELLED | EVENT_SOLD | EVENT_SALE_REFUND | EVENT_REPAIR_TOGGLED
            | EVENT_GRINDER_REFUND | EVENT_SUICIDE_DETONATED | EVENT_BOMB_EXPLODED
            | EVENT_C4_PLANTED | EVENT_C4_EXPLODED | EVENT_ENGINEER_REPAIRED
            | EVENT_KILLED | EVENT_TRANSPORT_ENTERED | EVENT_TRANSPORT_EXITED | EVENT_SPIED_BY
            | EVENT_HOUSE_TRANSFERRED | EVENT_DEPLOYED | EVENT_BIRTH
            | EVENT_PASSENGER_ADDED | EVENT_PASSENGER_REMOVED | EVENT_COMMANDED
                if self.is_standard_player() => TriggerScope::Global,
            // A registered module event: object or global as registered.
            EVENT_MODULE => match self.sim.ext_modules().ini().event_is_global(def.id) {
                Some(true) => TriggerScope::Global,
                Some(false) => object,
                None => return invalid(format!("no module event {}", def.id)),
            },
            // Start-of-match records only, never a trigger's.
            EVENT_INI_ENTRY | EVENT_INI_KEY => {
                return invalid("IniEntry and IniKey are not trigger events".into());
            }
            // Decision-only (appendix 4.5): Defeat asks about a house and
            // needs no binding; ProductionAllowed and ProductionQueued bind
            // to the type, CommandAllowed to the commanded object or its
            // type.
            vera20k_wasm_ext::decide::EVENT_DEFEAT => TriggerScope::Global,
            vera20k_wasm_ext::decide::EVENT_PRODUCTION_ALLOWED
            | vera20k_wasm_ext::decide::EVENT_PRODUCTION_QUEUED
            | vera20k_wasm_ext::decide::EVENT_COMMAND_ALLOWED => object,
            // The unit decisions (`decide`, `control`, `unit_ai`) bind to the
            // object or its type.
            vera20k_wasm_ext::decide::EVENT_DAMAGE_INCOMING
            | vera20k_wasm_ext::decide::EVENT_FIRE_ALLOWED
            | vera20k_wasm_ext::decide::EVENT_RETALIATE
            | vera20k_wasm_ext::decide::EVENT_DESTINATION_SET
            | vera20k_wasm_ext::decide::EVENT_CRUSH_ALLOWED
            | vera20k_wasm_ext::decide::EVENT_HARVEST_CELL
            | vera20k_wasm_ext::decide::EVENT_DEPLOY_ALLOWED
            | vera20k_wasm_ext::decide::EVENT_IDLE_MISSION
            | vera20k_wasm_ext::decide::EVENT_MISSION_STEP
            // Movement (`motion`, `paths`): the mover or its type.
            | vera20k_wasm_ext::decide::EVENT_MOVE_FRAME
            | vera20k_wasm_ext::decide::EVENT_PATH_FOUND
            | vera20k_wasm_ext::decide::EVENT_APPROACH_POINT => object,
            // `Fire`, `Launch`, `Detonated` and the hits also bind the weapon,
            // warhead and projectile type; `ProjectileFrame` binds the projectile type.
            EVENT_FIRE
            | EVENT_DETONATED
            | EVENT_HIT_BY_WARHEAD
            | EVENT_HIT_TARGET
            | vera20k_wasm_ext::decide::EVENT_LAUNCH
            | vera20k_wasm_ext::decide::EVENT_PROJECTILE_FRAME => TriggerScope::Object { weapon: true },
            EVENT_TAKE_DAMAGE
            | EVENT_PROJECTILE_INCOMING
            | EVENT_ATTACKED_BY
            | EVENT_CRUSHED
            | EVENT_FATAL_DAMAGE
            | EVENT_KILLED
            | EVENT_BIRTH
            | EVENT_TRANSPORT_ENTERED
            | EVENT_TRANSPORT_EXITED
            | EVENT_PASSENGER_ADDED
            | EVENT_PASSENGER_REMOVED
            | EVENT_HOUSE_TRANSFERRED
            | EVENT_MODIFIER_START
            | EVENT_MODIFIER_EXPIRE
            | EVENT_MODIFIER_STACKS
            | EVENT_COMMANDED
            | EVENT_TARGET_CHANGED
            | EVENT_DEPLOYED
            | EVENT_PROMOTED
            | EVENT_EXPERIENCE_GAINED
            | EVENT_CLOAKED
            | EVENT_DECLOAKED => object,
            // Appendix 4.4: other properties are refused at creation.
            EVENT_PROPERTY_POLL => match property_name(def.id) {
                Some("Money") => TriggerScope::Global,
                Some(name) if OBJECT_POLL_PROPERTIES.contains(&name) => object,
                _ => return invalid(format!("PropertyPoll of property {}", def.id)),
            },
            // A modifier group; 0 counts the ungrouped ones.
            EVENT_MODIFIER_COUNT_POLL if def.id < 0 => {
                return invalid(format!("modifier group {}", def.id));
            }
            EVENT_MODIFIER_COUNT_POLL => object,
            EVENT_DISTANCE_POLL => match decode_ref(def.value)? {
                Some(Ref::Cell { .. }) => object,
                Some(Ref::Waypoint(number)) if self.reader().waypoint_cell(number).is_some() => {
                    object
                }
                Some(Ref::Waypoint(_)) => return Ok(Err(Status::NotFound)),
                _ => return invalid(format!("{:#x} is not a cell", def.value)),
            },
            EVENT_VARIABLE_POLL => match variable_scope(self.sim.ext_modules().vars(), def.id)? {
                VarScope::Object => object,
                VarScope::Global | VarScope::House => TriggerScope::Global,
            },
            kind => {
                let Some(class) = stock_class(kind).filter(|_| takes_stock(self.rules, kind))
                else {
                    return Ok(Err(Status::Unsupported));
                };
                if let Some(status) = self.check_stock_arguments(def)? {
                    return Ok(Err(status));
                }
                match class {
                    StockClass::Object => object,
                    StockClass::Cell => TriggerScope::Cell,
                    StockClass::Global | StockClass::House | StockClass::Logic => {
                        TriggerScope::Global
                    }
                }
            }
        };
        Ok(Ok(scope))
    }

    /// A stock event's `value` and `id` (appendix 4.1, 4.2): house indices
    /// in range, variables in their tables, a known TechnoType, TeamType or
    /// SuperWeaponType, an existing waypoint (`NotFound` otherwise).
    fn check_stock_arguments(&self, def: &EventDef) -> Result<Option<Status>, Invalid> {
        let houses = self.sim.houses().order().len() as i64;
        let in_range = |range: std::ops::Range<i64>| match range.contains(&def.value) {
            true => Ok(None),
            false => Err(Invalid(format!(
                "event {} value {} outside {range:?}",
                def.kind, def.value
            ))),
        };
        let named = |found: bool, what: &str| match found {
            true => Ok(None),
            false => Err(Invalid(format!("event {} {what} {}", def.kind, def.id))),
        };
        let waypoint = || {
            i32::try_from(def.value)
                .ok()
                .and_then(|waypoint| {
                    trigger_waypoint_location(
                        self.sim.session(),
                        self.sim.resolved_terrain(),
                        waypoint,
                    )
                })
                .is_none()
                .then_some(Status::NotFound)
        };
        match def.kind {
            kind if value_names_house(kind) => in_range(0..houses),
            // `ThievedBy`: the thief's house.
            3 => in_range(0..houses),
            kind if value_filters_actor_house(kind) && def.value != -1 => in_range(0..houses),
            27 | 28 => in_range(0..50),
            36 | 37 => in_range(0..100),
            60 | 61 | 78 | 80 | 81 | 82 | 86 => {
                named(techno_type(self.rules, def.id).is_some(), "TechnoType")
            }
            23 => named(
                usize::try_from(def.id)
                    .ok()
                    .and_then(|id| stock_team_type_name(self.sim.trigger_runtime(), id))
                    .is_some(),
                "TeamType",
            ),
            34 => Ok(waypoint()),
            // Ares: the source's or the source House's array index.
            63 | 65 | 68 | 70 | 72 | 74 | 84 | 85 => in_range(0..houses),
            75 | 76 => in_range(0..self.rules.super_weapon_order.len() as i64),
            77 => match stock_type_name(self.rules, def) {
                Some(_) => Ok(i32::try_from(def.value)
                    .ok()
                    .and_then(|waypoint| self.sim.session().waypoint_cell(waypoint))
                    .is_none()
                    .then_some(Status::NotFound)),
                None => named(false, "SuperWeaponType"),
            },
            _ => Ok(None),
        }
    }
}

/// Whether event `def` (index `bit` of its trigger) takes `event`, and
/// the house its record carries instead of the trigger's: a stock
/// event's predicate and retained house, a polling event's own check.
pub(super) fn module_event_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    def: &EventDef,
    bit: usize,
    event: &ModuleEvent,
    house: Option<u32>,
    poll_start: u32,
) -> Option<Option<u32>> {
    match def.kind {
        kind if POLLS.contains(&kind) => (event.poll == Some(bit)).then_some(None),
        // A module event trigger takes only its own event ID.
        EVENT_MODULE => (def.id == event.id).then_some(None),
        kind if stock_class(kind).is_some() => {
            let reading = StockReading {
                def,
                subject: event.subject,
                other: event.other,
                input: event.stock,
                trigger_house: house,
                poll_start,
                type_name: stock_type_name(rules, def),
            };
            let (holds, carried) = module_stock_event_holds(
                entities,
                interner,
                session,
                teams,
                houses,
                terrain,
                power_states,
                triggers,
                &reading,
                rules,
            );
            holds.then_some(carried.or(event.house))
        }
        _ => Some(None),
    }
}

pub use crate::sim::ext_state::event_types::*;

pub(crate) trait SimExtEvents {
    fn apply_module_offer_impl(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        holder: u64,
        offer: ModuleOffer,
    );
    fn poll_module_events(&mut self, rules: &RuleSet, frame_effects: &mut FrameEffects<'_>);
}

trait SimExtEventsPriv {
    fn module_poll_reading(
        &mut self,
        rules: &RuleSet,
        source: super::ModuleSource,
        def: &EventDef,
        holder: u64,
        house: Option<u32>,
    ) -> Option<i64>;
}

impl SimExtEvents for Simulation {
    /// Offer a raised event its raiser left ([`ModuleOffer`]) to the trigger
    /// `handle`, with `holder` the instance.
    fn apply_module_offer_impl(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
        handle: u64,
        holder: u64,
        offer: ModuleOffer,
    ) {
        self.offer_module_event(rules, frame_effects, handle, holder, &offer.event());
    }

    /// The polling events whose check falls on this frame, from the start
    /// of the module phase: stock and Ares House and logic events on their
    /// stock cadence, the 4.4 polls on their interval.
    fn poll_module_events(&mut self, rules: &RuleSet, frame_effects: &mut FrameEffects<'_>) {
        let triggers = self.trigger_runtime().module_triggers();
        if !triggers.kinds().iter().any(|&kind| is_polled(kind)) {
            return;
        }
        let frame = self.session().binary_frame();
        let mut scans = PhaseScans::default();
        for handle in self.trigger_runtime().module_triggers().handles() {
            let Some(trigger) = self.trigger_runtime().module_triggers().get(handle) else {
                continue;
            };
            if !trigger.enabled() {
                continue;
            }
            let (global, poll_start, source) =
                (trigger.is_global(), trigger.poll_start(), trigger.source());
            let fixed_house = trigger.house();
            // Only a trigger's own actions change the objects during the polls.
            let acts = trigger.actions().iter().any(|a| a.kind != ACTION_MODULE);
            let polls: Vec<(usize, EventDef)> = trigger
                .events()
                .iter()
                .enumerate()
                .filter(|(_, def)| is_polled(def.kind))
                .map(|(bit, def)| (bit, def.clone()))
                .collect();
            let mut offered = Vec::new();
            for (bit, def) in polls {
                if stock_class(def.kind).is_some() {
                    if stock_poll_due(def.kind, frame) && !offered.contains(&def.kind) {
                        offered.push(def.kind);
                        let event = ModuleEvent::new(def.kind, 0);
                        self.offer_module_event(rules, frame_effects, handle, 0, &event);
                        if acts {
                            scans.0.clear();
                        }
                    }
                    continue;
                }
                // The cadence first, so a frame with nothing due selects nothing.
                let Some(due) = PollPhase::of(def.interval, poll_start, frame) else {
                    continue;
                };
                let holders = if !global {
                    due_poll_holders(
                        self.entities(),
                        self.interner(),
                        self.trigger_runtime(),
                        rules,
                        handle,
                        due,
                        &mut scans,
                    )
                } else if due.holds(0) {
                    vec![0]
                } else {
                    continue;
                };
                let house = fixed_house.or_else(|| {
                    module_trigger_house(self.entities(), self.interner(), self.houses(), rules, 0)
                });
                for holder in holders {
                    let reading = self.module_poll_reading(rules, source, &def, holder, house);
                    let holds = reading.is_some_and(|reading| def.compares(reading));
                    if !self
                        .module_triggers_mut()
                        .poll_edge(handle, holder, bit, holds)
                    {
                        continue;
                    }
                    let event = ModuleEvent {
                        value: reading.unwrap_or(-1),
                        poll: Some(bit),
                        ..ModuleEvent::new(def.kind, holder)
                    };
                    self.offer_module_event(rules, frame_effects, handle, holder, &event);
                    if acts {
                        scans.0.clear();
                    }
                }
            }
        }
    }
}

/// The live objects of `due` that an object poll of `handle` checks:
/// [`Self::module_poll_holders`] of that phase, selected without reading
/// any other object's type.
fn due_poll_holders(
    entities: &EntityStore,
    interner: &StringInterner,
    trigger_runtime: &TriggerRuntime,
    rules: &RuleSet,
    handle: u64,
    due: PollPhase,
    scans: &mut PhaseScans,
) -> Vec<u64> {
    let triggers = trigger_runtime.module_triggers();
    let mut holders: BTreeSet<u64> = triggers
        .bound_objects(handle)
        .into_iter()
        .filter(|&id| due.holds(id))
        .collect();
    let types = triggers.bound_types(handle);
    if !types.is_empty() {
        holders.extend(
            scans
                .objects(entities, interner, rules, due)
                .iter()
                .filter(|(_, kind)| types.contains(kind))
                .map(|&(id, _)| id),
        );
    }
    holders
        .into_iter()
        .filter(|id| entities.get(*id).is_some())
        .collect()
}

/// The live objects an object poll or an object trigger's `Timer`
/// checks: those bound to `handle`, and every object of a type bound to
/// it, in creation order.
pub(super) fn module_poll_holders(
    entities: &EntityStore,
    interner: &StringInterner,
    trigger_runtime: &TriggerRuntime,
    rules: &RuleSet,
    handle: u64,
) -> Vec<u64> {
    let triggers = trigger_runtime.module_triggers();
    let mut holders: BTreeSet<u64> = triggers.bound_objects(handle).into_iter().collect();
    let types = triggers.bound_types(handle);
    if !types.is_empty() {
        holders.extend(
            entities
                .iter_sorted()
                .filter(|(_, entity)| {
                    entity_object_type(interner, entity, rules)
                        .and_then(|object| rules.type_handle(&object.id))
                        .is_some_and(|handle| types.contains(&handle.0))
                })
                .map(|(id, _)| id),
        );
    }
    holders
        .into_iter()
        .filter(|id| entities.get(*id).is_some())
        .collect()
}

impl SimExtEventsPriv for Simulation {
    /// A polling event's reading, as the trigger's module would read it
    /// with `get` or `var_get`; `None` when a read is not `Ok`.
    fn module_poll_reading(
        &mut self,
        rules: &RuleSet,
        source: super::ModuleSource,
        def: &EventDef,
        holder: u64,
        house: Option<u32>,
    ) -> Option<i64> {
        let house = house.map_or(0, |index| house_ref(index as usize));
        self.with_module_host(rules, source, |host| {
            let reader = host.reader();
            let get = |reference: i64, name: &str| match property_id(name)
                .map(|prop| reader.read(reference, prop))
            {
                Some(Ok((value, Status::Ok))) => Some(value),
                _ => None,
            };
            match def.kind {
                EVENT_PROPERTY_POLL => {
                    let reference = if holder == 0 { house } else { holder as i64 };
                    match reader.read(reference, def.id) {
                        Ok((value, Status::Ok)) => Some(value),
                        _ => None,
                    }
                }
                EVENT_HOUSE_POWER_POLL => {
                    Some(get(house, "PowerOutput")? - get(house, "PowerDrain")?)
                }
                // The module's own modifiers in group `id` (appendix 4.4).
                EVENT_MODIFIER_COUNT_POLL => {
                    Some(host.holder_modifier_count(holder, source, def.id)? as i64)
                }
                // VERA's reading: the subject's `X`, `Y` to the cell's
                // centre, by the shared lepton distance (Sqrt_Approx).
                EVENT_DISTANCE_POLL => {
                    let (x, y) = match decode_ref(def.value).ok()?? {
                        Ref::Cell { x, y } => (x, y),
                        Ref::Waypoint(number) => reader.waypoint_cell(number)?,
                        _ => return None,
                    };
                    let centre = |cell: u16| i64::from(cell) * 256 + 128;
                    let dx = centre(x) - get(holder as i64, "X")?;
                    let dy = centre(y) - get(holder as i64, "Y")?;
                    let (dx, dy) = (i32::try_from(dx).ok()?, i32::try_from(dy).ok()?);
                    Some(i64::from(crate::sim::cell_kernel::native_xy_distance(
                        dx, dy,
                    )))
                }
                EVENT_VARIABLE_POLL => {
                    let scope = match host.var_scope(def.id) {
                        Ok(VarScope::Object) => holder as i64,
                        Ok(VarScope::House) => house,
                        _ => 0,
                    };
                    match reader.read_var(scope, def.id) {
                        Ok((value, Status::Ok)) => Some(value),
                        _ => None,
                    }
                }
                _ => None,
            }
        })
    }
}
