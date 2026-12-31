//! Pure event payload types and follow-up raisers for `ExtModules`.

use vera20k_wasm_ext_abi::triggers::{
    EVENT_BIRTH, EVENT_CRUSHED, EVENT_DETONATED, EVENT_HIT_BY_WARHEAD, EVENT_HIT_TARGET,
    EVENT_HOUSE_TRANSFERRED, EVENT_PASSENGER_ADDED, EVENT_PASSENGER_REMOVED,
    EVENT_PROJECTILE_INCOMING, EVENT_SUPER_WEAPON_LAUNCHED, EVENT_TRANSPORT_ENTERED,
    EVENT_TRANSPORT_EXITED,
};

use super::ModuleSource;
use super::cell_ref;
use crate::rules::ruleset::RuleSet;
use crate::sim::houses::Houses;
use crate::sim::ext_state::claims::DomainClaims;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::trigger_runtime::{StockClass, StockInput, TriggerRuntime, stock_class};
use crate::sim::world::{CallFollowUp, CallFollowUps, Simulation};

/// An occurrence an event site hands over. Unset integers stay −1 and
/// unset references 0, as the record layout asks.
#[derive(Debug, Clone, Copy)]
pub struct ModuleEvent {
    pub kind: i32,
    /// Creation serial, 0 for none.
    pub subject: u64,
    pub other: u64,
    pub projectile: u64,
    /// In cells.
    pub cell: Option<(u16, u16)>,
    pub value: i64,
    pub value2: i64,
    pub id: i32,
    /// Record the subject's position (`x`, `y`, `z`).
    pub at_subject: bool,
    /// A position in leptons the record carries instead (`Detonated`'s
    /// detonation point).
    pub at: Option<[i32; 3]>,
    /// The house the record carries instead of the trigger's (array index).
    pub house: Option<u32>,
    /// A polling event's index in the trigger it is checked for: only that
    /// event latches.
    pub poll: Option<usize>,
    /// Weapon, warhead and projectile type IDs whose type bindings the
    /// event reaches (−1 for none); not part of the record.
    pub weapon: i32,
    pub warhead: i32,
    pub projectile_type: i32,
    /// What a stock event's raise handed its Tag funnel, which the Ares
    /// predicates read; not part of the record.
    pub stock: StockInput,
    /// The modifier handle of a modifier event, 0 for none.
    pub modifier: u64,
}

/// The projectile whose detonation is being committed, for the module events
/// of the objects it hits (`ReceiverRun::shot`). Damage that a hit sets off in
/// turn keeps its own warhead or source, so [`Self::dealt`] tells the two
/// apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ModuleShot {
    /// 0 for a detonation without a flown projectile (a death weapon).
    projectile: u64,
    source: u64,
    warhead: InternedId,
    projectile_type: Option<InternedId>,
    weapon: Option<InternedId>,
}

impl ModuleShot {
    pub(crate) fn of(
        detonation: &crate::sim::projectile::ProjectileDetonation,
        flown: bool,
    ) -> Self {
        let payload = &detonation.payload;
        Self {
            projectile: if flown { detonation.projectile_id } else { 0 },
            source: detonation.source_id,
            warhead: payload.warhead,
            projectile_type: payload.projectile_type(),
            weapon: payload.installed_weapon(),
        }
    }

    /// Whether this shot dealt the damage of `warhead` from `attacker`.
    fn dealt(&self, attacker: u64, warhead: InternedId) -> bool {
        self.source == attacker && self.warhead == warhead
    }
}

impl ModuleEvent {
    /// `ProjectileIncoming` on `target`: `projectile`, just admitted, aims at
    /// it; `source` fired it (0 for none).
    pub(crate) fn projectile_incoming(projectile: u64, target: u64, source: u64) -> Self {
        Self {
            other: source,
            projectile,
            ..Self::new(EVENT_PROJECTILE_INCOMING, target)
        }
    }

    pub const fn new(kind: i32, subject: u64) -> Self {
        Self {
            kind,
            subject,
            other: 0,
            projectile: 0,
            cell: None,
            value: -1,
            value2: -1,
            id: -1,
            at_subject: false,
            at: None,
            house: None,
            poll: None,
            weapon: -1,
            warhead: -1,
            projectile_type: -1,
            stock: StockInput::NONE,
            modifier: 0,
        }
    }
}

impl ModuleEvent {
    /// Stock or Ares object event `kind` raised on `subject` (appendix 4.1,
    /// 4.2, the object Tag funnel), with what the raise passed the funnel;
    /// `None` for a `kind` that is no object event. The funnel
    /// (`dispatch_object_tag_input`) raises it after the object's Tag
    /// (`Simulation::raise_module_event`); [`Self::infiltration`] passes it
    /// on.
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn stock_object(
        kind: i32,
        subject: u64,
        other: Option<u64>,
        stock: StockInput,
    ) -> Option<Self> {
        if stock_class(kind) != Some(StockClass::Object) {
            return None;
        }
        Some(Self {
            other: other.unwrap_or(0),
            stock,
            ..Self::new(kind, subject)
        })
    }

    /// Fixture seam for the canonical stock infiltration event constructor.
    #[cfg(any(test, feature = "test-support"))]
    pub fn infiltration_for_test(kind: i32, subject: u64, actor: u64) -> Option<Self> {
        Self::infiltration(kind, subject, actor)
    }

    /// Stock 2 (`SpiedBy`) on an infiltrated building or 3 (`ThievedBy`) on
    /// a stolen vehicle, `actor` the spy or thief: a VERA raise for module
    /// triggers only, as the native sites raise neither on the object's Tag
    /// (`dispatch_object_tag_input` would reach map Tags as well). The
    /// infiltration and theft sites of the module docs raise it
    /// (`Simulation::raise_module_event`).
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn infiltration(kind: i32, subject: u64, actor: u64) -> Option<Self> {
        let stock = StockInput {
            actor: Some(actor),
            source: None,
            ares_source: None,
        };
        Self::stock_object(kind, subject, Some(actor), stock)
    }
}

impl Simulation {
    /// A global raised stock event (23, 50, Ares 75..77) for every global
    /// trigger with it. `owner` is the house whose House Tags the native
    /// raise reaches, if any: the record carries it, and a trigger whose
    /// house is fixed takes only that house's raise. The offers are its
    /// last act: they wait for the caller ([`ModuleOffer`]).
    pub(crate) fn raise_module_global_stock_event(
        &mut self,
        kind: i32,
        owner: Option<InternedId>,
        stock: StockInput,
    ) {
        raise_module_global_stock_event(
            &mut self.substrate.call_follow_ups,
            &self.houses,
            &self.trigger_runtime,
            kind,
            owner,
            stock,
        )
    }
}

/// A global raised stock event (23, 50, Ares 75..77) for every global
/// trigger with it. `owner` is the house whose House Tags the native
/// raise reaches, if any: the record carries it, and a trigger whose
/// house is fixed takes only that house's raise. The offers are its
/// last act: they wait for the caller ([`ModuleOffer`]).
pub(crate) fn raise_module_global_stock_event(
    call_follow_ups: &mut CallFollowUps,
    houses: &Houses,
    triggers: &TriggerRuntime,
    kind: i32,
    owner: Option<InternedId>,
    stock: StockInput,
) {
    if stock_class(kind) != Some(StockClass::Global) || !triggers.module_listens(kind) {
        return;
    }
    let house = owner
        .and_then(|owner| houses.index_of(owner))
        .map(|index| index as u32);
    for handle in triggers.module_triggers().global(kind) {
        let fixed = triggers
            .module_triggers()
            .get(handle)
            .and_then(|trigger| trigger.house());
        if owner.is_some() && fixed.is_some_and(|fixed| Some(fixed) != house) {
            continue;
        }
        call_follow_ups.push(CallFollowUp::ModuleOffer {
            handle,
            holder: 0,
            offer: ModuleOffer::Global { kind, house, stock },
        });
    }
}

/// Events 25 and 26 for `actor` arriving at `cell`: every trigger bound
/// to a cell on that row (25) or column (26). The bound cell holds the
/// instance. The offers are its last act: they wait for the caller
/// ([`ModuleOffer`]); only a trigger's creation, removal or binding,
/// which no offer runs, changes which listen.
pub(crate) fn raise_module_line_events(
    call_follow_ups: &mut CallFollowUps,
    triggers: &TriggerRuntime,
    actor: u64,
    cell: (i16, i16),
) {
    let (Ok(x), Ok(y)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return;
    };
    for kind in [25, 26] {
        if !triggers.module_listens(kind) {
            continue;
        }
        let bound = triggers
            .module_triggers()
            .cell_bound(kind, |(bx, by)| if kind == 25 { by == y } else { bx == x });
        for (handle, (bx, by)) in bound {
            call_follow_ups.push(CallFollowUp::ModuleOffer {
                handle,
                holder: cell_ref(bx, by) as u64,
                offer: ModuleOffer::Line { kind, actor },
            });
        }
    }
}

/// Event 31 (`BridgeDestroyed`) at `cell`, where a collapse raised the
/// cell's Tag (the span walk 575EE0): every trigger bound to that cell, with
/// the cell as holder and the offer it makes. The caller holds the world
/// and offers each at once, after the map's own Tag.
pub(crate) fn module_bridge_offers(
    triggers: &TriggerRuntime,
    cell: (u16, u16),
) -> Vec<(u64, u64, ModuleOffer)> {
    if !triggers.module_listens(EVENT_BRIDGE_DESTROYED) {
        return Vec::new();
    }
    triggers
        .module_triggers()
        .cell_bound(EVENT_BRIDGE_DESTROYED, |bound| bound == cell)
        .into_iter()
        .map(|(handle, (x, y))| (handle, cell_ref(x, y) as u64, ModuleOffer::Bridge { cell }))
        .collect()
}

/// Stock event 31, a bridge cell's collapse (appendix 4.1).
pub(crate) const EVENT_BRIDGE_DESTROYED: i32 = 31;

impl ModuleEvent {
    /// `Birth` for `product`, after its RecordLastBuilt; `producer` is the
    /// factory or yard where the site knows it. Each `Birth` site of the
    /// module docs raises it (`Simulation::raise_module_event`).
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub fn birth(product: u64, producer: Option<u64>) -> Self {
        Self {
            other: producer.unwrap_or(0),
            ..Self::new(EVENT_BIRTH, product)
        }
    }

    /// `TransportEntered` on each passenger and `PassengerAdded` on
    /// `carrier`, after AddPassenger took them; `value` is the size each
    /// occupies, `value2` 0 (a transport, not a garrison). The end of
    /// AddPassenger (`0x00710670`) raises them in this order
    /// (`Simulation::raise_module_event`), each passenger's pair in turn.
    #[must_use = "raise each (Simulation::raise_module_event)"]
    pub(crate) fn passengers_added<'a>(
        carrier: u64,
        passengers: &'a [(u64, f64)],
    ) -> impl Iterator<Item = Self> + use<'a> {
        passengers.iter().flat_map(move |&(passenger, size)| {
            let space = size as i64;
            [
                (EVENT_TRANSPORT_ENTERED, passenger, carrier),
                (EVENT_PASSENGER_ADDED, carrier, passenger),
            ]
            .map(|(kind, subject, other)| Self {
                other,
                value: space,
                value2: 0,
                ..Self::new(kind, subject)
            })
        })
    }

    /// `TransportEntered` on `occupant` and `PassengerAdded` on `building`
    /// once an occupier garrisoned it (appendix 4.3: `value` the occupants
    /// now inside, `value2` 1 for a garrison). AddGarrisonOccupant
    /// (`0x00522A18`) raises them in this order
    /// (`Simulation::raise_module_event`).
    #[must_use = "raise each (Simulation::raise_module_event)"]
    pub(crate) fn garrison_entered(building: u64, occupant: u64, occupants: i32) -> [Self; 2] {
        [
            (EVENT_TRANSPORT_ENTERED, occupant, building),
            (EVENT_PASSENGER_ADDED, building, occupant),
        ]
        .map(|(kind, subject, other)| Self {
            other,
            value: i64::from(occupants),
            value2: 1,
            ..Self::new(kind, subject)
        })
    }

    /// `TransportExited` on `occupant` and `PassengerRemoved` on `building`
    /// once an occupant left the garrison: ejected onto the map (raised
    /// after the ejection loop), or removed inside it (KillOccupants, an
    /// assault, Ares' fatal occupant hit; raised before the UnInit, so the
    /// occupant is still there to read). `value` the occupants left
    /// inside, `value2` 1 for a garrison, as on entry. Each of those sites
    /// raises them in this order (`Simulation::raise_module_event`).
    #[must_use = "raise each (Simulation::raise_module_event)"]
    pub(crate) fn garrison_left(building: u64, occupant: u64, occupants: i32) -> [Self; 2] {
        [
            (EVENT_TRANSPORT_EXITED, occupant, building),
            (EVENT_PASSENGER_REMOVED, building, occupant),
        ]
        .map(|(kind, subject, other)| Self {
            other,
            value: i64::from(occupants),
            value2: 1,
            ..Self::new(kind, subject)
        })
    }

    /// `TransportExited` on `passenger` and `PassengerRemoved` on `carrier`
    /// after a cargo departure placed the passenger; `value` is the size it
    /// occupied, `value2` 0 (a transport, not a garrison). The departure
    /// (CargoClass::RemoveFirstPassenger `0x00473430`, then the route's
    /// Unlimbo) raises them in this order (`Simulation::raise_module_event`).
    #[must_use = "raise each (Simulation::raise_module_event)"]
    pub(crate) fn passenger_removed(carrier: u64, passenger: u64, size: f64) -> [Self; 2] {
        [
            (EVENT_TRANSPORT_EXITED, passenger, carrier),
            (EVENT_PASSENGER_REMOVED, carrier, passenger),
        ]
        .map(|(kind, subject, other)| Self {
            other,
            value: size as i64,
            value2: 0,
            ..Self::new(kind, subject)
        })
    }

    /// `Detonated` once a projectile's detonation, its cluster loop
    /// included, is done (`BulletClass::Detonate` 0x00469020's commit,
    /// `combat::world_receiver::commit_projectiles`): on
    /// the source object (0 without one, which only weapon, warhead and
    /// projectile bindings reach), `other` the source, `id` the warhead,
    /// `cell` and `x`, `y`, `z` the impact. Only a fired projectile raises
    /// it (it reached its target, fused, collided, lost its target or ended
    /// its NUKE wait); a death weapon's or an animation's bare
    /// `DetonateAtCoord`, a Phobos AttachEffect shot and a crit warhead
    /// detonation reuse the detonation path without a projectile and raise
    /// nothing. `None` without a listener or for another detonation reason;
    /// that commit raises it (`Simulation::raise_module_event`).
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn detonated(
        trigger_runtime: &TriggerRuntime,
        interner: &StringInterner,
        rules: &RuleSet,
        detonation: &crate::sim::projectile::ProjectileDetonation,
    ) -> Option<Self> {
        use crate::sim::projectile::ProjectileDetonationReason as Reason;
        if !trigger_runtime.module_listens(EVENT_DETONATED)
            || !matches!(
                detonation.reason,
                Reason::ReachedTarget
                    | Reason::Fuse
                    | Reason::Collision
                    | Reason::TargetExpired
                    | Reason::AnimEnded
            )
        {
            return None;
        }
        let payload = &detonation.payload;
        let index = |found: Option<u32>| found.map_or(-1, |index| index as i32);
        let warhead = index(rules.warhead_index(interner.resolve(payload.warhead)));
        let projectile_type = index(
            payload
                .projectile_type()
                .and_then(|id| rules.projectile_index(interner.resolve(id))),
        );
        let weapon = index(
            payload
                .installed_weapon()
                .and_then(|id| rules.weapon_index(interner.resolve(id))),
        );
        let impact = detonation.impact;
        let cell = u16::try_from(impact.x.div_euclid(256))
            .ok()
            .zip(u16::try_from(impact.y.div_euclid(256)).ok());
        Some(Self {
            other: detonation.source_id,
            projectile: detonation.projectile_id,
            cell,
            id: warhead,
            at: Some([impact.x, impact.y, impact.z]),
            weapon,
            warhead,
            projectile_type,
            ..Self::new(EVENT_DETONATED, detonation.source_id)
        })
    }

    /// `HitByWarhead` on the object `event` struck and, when `shot` dealt it,
    /// `HitTarget` on the shooter: once per object, warhead and detonation,
    /// after the damage is written and before the object dies of it. `damage`
    /// is the packet the object took: negative when it healed, 0 when Verses,
    /// a shield or a module left nothing, a `Psychedelic=` warhead's berserk
    /// frames. An immune object raises neither, and a warhead fired with
    /// `Damage=0` finds no objects at all (`Apply_area_damage` 0x00489280
    /// returns at once), so only its `Detonated` is raised.
    ///
    /// Both bind the weapon, warhead and projectile types beside the object.
    /// Damage without a projectile (radiation, waves, a module's own `Damage`)
    /// has no weapon to name and raises only `HitByWarhead`.
    #[must_use = "raise them (Simulation::raise_module_event)"]
    pub(crate) fn hits(
        trigger_runtime: &TriggerRuntime,
        interner: &StringInterner,
        rules: &RuleSet,
        event: &crate::sim::combat::EntityDamageEvent,
        shot: Option<ModuleShot>,
        damage: i32,
    ) -> [Option<Self>; 2] {
        let by_warhead = trigger_runtime.module_listens(EVENT_HIT_BY_WARHEAD);
        let on_target = trigger_runtime.module_listens(EVENT_HIT_TARGET);
        if !by_warhead && !on_target {
            return [None, None];
        }
        let index = |found: Option<u32>| found.map_or(-1, |index| index as i32);
        let warhead = index(rules.warhead_index(interner.resolve(event.warhead_ref)));
        let shot = shot.filter(|shot| shot.dealt(event.attacker_id, event.warhead_ref));
        let weapon = index(
            shot.and_then(|shot| shot.weapon)
                .and_then(|id| rules.weapon_index(interner.resolve(id))),
        );
        let projectile_type = index(
            shot.and_then(|shot| shot.projectile_type)
                .and_then(|id| rules.projectile_index(interner.resolve(id))),
        );
        let hit = Self {
            other: event.attacker_id,
            projectile: shot.map_or(0, |shot| shot.projectile),
            value: i64::from(damage),
            id: warhead,
            at_subject: true,
            weapon,
            warhead,
            projectile_type,
            ..Self::new(EVENT_HIT_BY_WARHEAD, event.target_id)
        };
        [
            by_warhead.then_some(hit),
            (on_target && shot.is_some()).then_some(Self {
                kind: EVENT_HIT_TARGET,
                subject: event.attacker_id,
                other: event.target_id,
                id: weapon,
                at_subject: false,
                ..hit
            }),
        ]
    }

    /// `Crushed` on `victim`, `other` its crusher and `x`, `y`, `z` its
    /// position, once the crush is decided and before the victim's kill is
    /// recorded (so it is still there to read; `FatalDamage` and `Killed`
    /// follow): the Unit's Crush_Or_Prescatter_Cell (`0x007416A0`), a
    /// Magnetron drop's landing crush and a Jumpjet's landing crush raise it
    /// (`Simulation::raise_module_event`).
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn crushed(victim: u64, crusher: u64) -> Self {
        Self {
            other: crusher,
            at_subject: true,
            ..Self::new(EVENT_CRUSHED, victim)
        }
    }

    /// `HouseTransferred` on `object` after ChangeOwner moved it from
    /// `old_owner`; `value` 1 for a mind control. `None` without a listener.
    /// The end of ChangeOwner (`0x007014A0`) raises it
    /// (`Simulation::raise_module_event`).
    #[must_use = "raise it (Simulation::raise_module_event)"]
    pub(crate) fn house_transferred(
        trigger_runtime: &TriggerRuntime,
        houses: &Houses,
        object: u64,
        old_owner: InternedId,
        mind_control: bool,
    ) -> Option<Self> {
        if !trigger_runtime.module_listens(EVENT_HOUSE_TRANSFERRED) {
            return None;
        }
        Some(Self {
            house: houses.index_of(old_owner).map(|index| index as u32),
            value: i64::from(mind_control),
            ..Self::new(EVENT_HOUSE_TRANSFERRED, object)
        })
    }
}

/// Launch event v1 knowledge contract, before any filter or callback.
/// Map/Mod retain their original scripting payload; Bot target knowledge
/// is limited to a launch by its own registered house.
pub(crate) fn module_super_weapon_launch_cell(
    claims: &DomainClaims,
    source: ModuleSource,
    house: Option<u32>,
    cell: (u16, u16),
) -> Option<(u16, u16)> {
    let admitted = match source {
        ModuleSource::Bot(seat) => claims
            .bot_house(seat)
            .is_some_and(|own_house| Some(own_house as u32) == house),
        ModuleSource::Map | ModuleSource::Mod | ModuleSource::ModLayer(_) => true,
    };
    admitted.then_some(cell)
}

/// `SuperWeaponLaunched` (global) after `owner`'s Super of type
/// `sw_type` launched at `cell`. The offers are its last act: they wait
/// for the caller ([`ModuleOffer`]).
pub(crate) fn raise_module_super_weapon_launched(
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    triggers: &TriggerRuntime,
    claims: &DomainClaims,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    cell: (u16, u16),
) {
    if !triggers.module_listens(EVENT_SUPER_WEAPON_LAUNCHED) {
        return;
    }
    let id = rules
        .super_weapon_index(interner.resolve(sw_type))
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1);
    let house = houses.index_of(owner).map(|index| index as u32);
    for handle in triggers
        .module_triggers()
        .global(EVENT_SUPER_WEAPON_LAUNCHED)
    {
        // Map and Mod modules retain the v1 launch event's target cell.
        // Bots (both StandardPlayer and Compatibility) only receive the cell
        // for their own house. Redact a foreign bot's target before filters
        // or callbacks, rather than changing the Map/Mod contract.
        let target_cell = triggers
            .module_triggers()
            .get(handle)
            .and_then(|trigger| module_super_weapon_launch_cell(claims, trigger.source(), house, cell));
        call_follow_ups.push(CallFollowUp::ModuleOffer {
            handle,
            holder: 0,
            offer: ModuleOffer::SuperWeaponLaunched {
                id,
                cell: target_cell,
                house,
            },
        });
    }
}

/// A raised event a module trigger is offered, which its raiser leaves for
/// the world caller as its last act ([`CallFollowUp::ModuleOffer`]): what
/// its record holds beyond the kind's defaults, rebuilt when it applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleOffer {
    /// A global raised stock event
    /// (`Simulation::raise_module_global_stock_event`).
    Global {
        kind: i32,
        house: Option<u32>,
        stock: StockInput,
    },
    /// Event 25 or 26 for `actor` (`raise_module_line_events`).
    Line { kind: i32, actor: u64 },
    /// Event 31 on a bound cell of the span a collapse walked
    /// (`module_bridge_offers`): the record's `cell`. Applied at once by
    /// `Simulation::dispatch_bridge_cell_tag_event`, not left as a
    /// follow-up.
    Bridge { cell: (u16, u16) },
    /// `SuperWeaponLaunched`
    /// (`raise_module_super_weapon_launched`).
    SuperWeaponLaunched {
        id: i32,
        cell: Option<(u16, u16)>,
        house: Option<u32>,
    },
}

impl ModuleOffer {
    pub fn event(self) -> ModuleEvent {
        match self {
            Self::Global { kind, house, stock } => ModuleEvent {
                house,
                stock,
                ..ModuleEvent::new(kind, 0)
            },
            Self::Line { kind, actor } => ModuleEvent {
                other: actor,
                ..ModuleEvent::new(kind, 0)
            },
            Self::Bridge { cell } => ModuleEvent {
                cell: Some(cell),
                ..ModuleEvent::new(EVENT_BRIDGE_DESTROYED, 0)
            },
            Self::SuperWeaponLaunched { id, cell, house } => ModuleEvent {
                id,
                cell,
                house,
                ..ModuleEvent::new(EVENT_SUPER_WEAPON_LAUNCHED, 0)
            },
        }
    }
}
