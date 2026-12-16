//! Kratos `AttachEffectTypes`: per-object effect instances, attachment rules
//! and the shared effect pass.
//!
//! Native identity: Kratos `AttachEffect` (`src/Ext/ObjectType/AttachEffect.{h,cpp}`),
//! `AttachEffectScript` (`src/Ext/EffectType/AttachEffectScript.cpp`) and the
//! simple effect modules under `src/Ext/EffectType/Effect` / `StateType/State`.
//! Kratos keeps one `AttachEffect` component per object holding an ordered
//! list of `AttachEffectScript` children. Attachment filters, group/cumulative
//! merging, delay timers, `Next` hand-off and stack limits all run in `Attach`
//! and `CheckDurationAndDisable`; this module owns that state.
//!
//! Effect modules read the folded [`KratosAeStats`] cache each frame. Other
//! systems that already consult the Phobos AttachEffect getters also fold
//! these multipliers, because both extension families describe the same
//! gameplay stats and Kratos stays off unless its data turns its switch on.

use crate::rules::kratos_attach_effect::{
    KratosAeCategory, KratosAeImmune, KratosAeType, KratosAeWarhead, KratosCumulativeMode,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;

/// Who attached an instance (`AttachEffectScript::pSource`/`pSourceHouse`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct KratosAeSource {
    pub entity: Option<u64>,
    #[serde(default)]
    pub house: Option<InternedId>,
}

/// One live `AttachEffectScript` instance on an object.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeInstance {
    /// Index into the Kratos AE catalog.
    pub type_index: usize,
    pub source: KratosAeSource,
    pub from_passenger: bool,
    pub ae_mode: i32,
    /// `_duration`: total life set by `ResetDuration`/`MergeDuration`; -1 is
    /// immortal.
    pub duration_total: i32,
    /// Frames left before `Deactivate`; ignored while `hold` is true.
    pub remaining: i32,
    pub hold: bool,
    /// Frames left before `EnableEffects`; `-1` once started.
    pub initial_delay: i32,
    pub started: bool,
    /// Set when an effect module ended early (e.g. health gate); it still gets
    /// cleaned up by the next pass.
    pub ended: bool,
    pub skip_next: bool,
    /// Frames left until `DestroySelf` or `DamageSelf` fires; -1 idle.
    #[serde(default)]
    pub destroy_timer: i32,
    #[serde(default)]
    pub damage_timer: i32,
    /// Live attached animation per slot (`Idle`, `Active`, `Hit`, `Done`).
    #[serde(default)]
    pub anims: [Option<u64>; 4],
    /// `DamageSelf` amount fixed at start from the source's firepower fold.
    #[serde(default)]
    pub damage_self_amount: i32,
    /// Per-instance `TriggeredTimes` counter.
    #[serde(default)]
    pub trigger_count: i32,
}

impl KratosAeInstance {
    fn new(type_index: usize, source: KratosAeSource, ctx: KratosAeAttachContext) -> Self {
        Self {
            type_index,
            source,
            from_passenger: ctx.from_passenger,
            ae_mode: ctx.ae_mode,
            duration_total: -1,
            remaining: -1,
            hold: true,
            initial_delay: -1,
            started: false,
            ended: false,
            skip_next: false,
            destroy_timer: -1,
            damage_timer: -1,
            anims: [None; 4],
            damage_self_amount: 0,
            trigger_count: 0,
        }
    }
}

/// Where one attach call came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KratosAeAttachContext {
    pub source_entity: Option<u64>,
    pub source_house: Option<InternedId>,
    pub from_passenger: bool,
    pub ae_mode: i32,
    /// `onceCheck`: TechnoType-level `Attach` honours `AttachOnceInTechnoType`.
    pub once_check: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeDelayTimer {
    pub name: String,
    pub remaining: i32,
}

/// The folded Kratos AttachEffect status cache of one object.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeStats {
    pub firepower: f64,
    pub armor: f64,
    pub speed: f64,
    pub rof: f64,
    pub range_multiplier: f64,
    pub range_cell: f64,
    pub cloakable: bool,
    pub force_decloak: bool,
    pub disable_weapon: bool,
    pub deselect: bool,
    pub freeze: bool,
    pub no_money_no_talk: i32,
    pub paintball: Option<[f32; 4]>,
    pub immune: Option<KratosAeImmune>,
}

impl Default for KratosAeStats {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl KratosAeStats {
    pub const IDENTITY: KratosAeStats = KratosAeStats {
        firepower: 1.0,
        armor: 1.0,
        speed: 1.0,
        rof: 1.0,
        range_multiplier: 1.0,
        range_cell: 0.0,
        cloakable: false,
        force_decloak: false,
        disable_weapon: false,
        deselect: false,
        freeze: false,
        no_money_no_talk: 0,
        paintball: None,
        immune: None,
    };
}

/// All Kratos AE state of one object.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KratosAeState {
    pub instances: Vec<KratosAeInstance>,
    #[serde(default)]
    pub delay_timers: Vec<KratosAeDelayTimer>,
    /// Whether the TechnoType-level attach groups have been seeded.
    #[serde(default)]
    pub initial_attach_done: bool,
    /// `AttachEffect::PassengerIds`, refreshed from the transport's passengers.
    #[serde(default)]
    pub passenger_ids: Vec<i32>,
    pub stats: KratosAeStats,
}

impl Default for KratosAeState {
    fn default() -> Self {
        Self {
            instances: Vec::new(),
            delay_timers: Vec::new(),
            initial_attach_done: false,
            passenger_ids: Vec::new(),
            stats: KratosAeStats::IDENTITY,
        }
    }
}

impl KratosAeState {
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty() && self.delay_timers.is_empty() && !self.initial_attach_done
    }

    pub fn mark_names(&self, types: &[KratosAeType]) -> Vec<String> {
        let mut marks = Vec::new();
        for instance in &self.instances {
            if !instance.started || instance.ended {
                continue;
            }
            let Some(effect) = types.get(instance.type_index) else {
                continue;
            };
            if effect.mark.activation.enabled {
                marks.extend(effect.mark.names.iter().cloned());
            }
        }
        marks
    }

    fn count_type_by_name(&self, name: &str, types: &[KratosAeType]) -> usize {
        self.instances
            .iter()
            .filter(|instance| {
                types
                    .get(instance.type_index)
                    .is_some_and(|entry| entry.name.eq_ignore_ascii_case(name))
            })
            .count()
    }

    fn delay_active(&self, name: &str) -> bool {
        self.delay_timers
            .iter()
            .any(|timer| timer.remaining > 0 && timer.name.eq_ignore_ascii_case(name))
    }

    fn start_delay(&mut self, name: &str, delay: i32) {
        if delay <= 0 {
            return;
        }
        if let Some(timer) = self
            .delay_timers
            .iter_mut()
            .find(|timer| timer.name.eq_ignore_ascii_case(name))
        {
            timer.remaining = timer.remaining.max(delay);
        } else {
            self.delay_timers.push(KratosAeDelayTimer {
                name: name.to_owned(),
                remaining: delay,
            });
        }
    }

    fn ticks_delays(&mut self) {
        self.delay_timers.retain_mut(|timer| {
            if timer.remaining > 0 {
                timer.remaining -= 1;
            }
            timer.remaining > 0
        });
    }
}

fn category_of(entity_category: crate::map::entities::EntityCategory) -> KratosAeCategory {
    match entity_category {
        crate::map::entities::EntityCategory::Structure => KratosAeCategory::Building,
        crate::map::entities::EntityCategory::Infantry => KratosAeCategory::Infantry,
        crate::map::entities::EntityCategory::Unit => KratosAeCategory::Unit,
        crate::map::entities::EntityCategory::Aircraft => KratosAeCategory::Aircraft,
    }
}

fn random_range(rng: &mut SimRng, range: [i32; 2], fallback: i32) -> i32 {
    if range[0] > 0 || range[1] > 0 {
        let low = range[0].min(range[1]).max(0);
        let high = range[0].max(range[1]).max(0);
        if high == low {
            return low;
        }
        let span = (high - low + 1) as u32;
        return low + (rng.next_u32() % span) as i32;
    }
    fallback.max(0)
}

/// Why one attach request was rejected; tests read this and production only
/// needs the boolean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KratosAeAttachResult {
    Attached,
    Merged,
    Disabled,
    Filtered,
    OnDelay,
    Contradiction,
    Duplicate,
    StackFull,
    UnknownType,
}

fn put_state(entities: &mut EntityStore, id: u64, state: KratosAeState) {
    if let Some(entity) = entities.get_mut(id) {
        entity.set_kratos_attach_effects(state);
    }
}

fn reset_instance_duration(instance: &mut KratosAeInstance, effect: &KratosAeType) {
    instance.duration_total = effect.duration;
    instance.hold = effect.hold_duration;
    if !instance.hold {
        instance.remaining = effect.duration;
    }
}

fn merge_instance_duration(instance: &mut KratosAeInstance, other_duration: i32) {
    if !instance.started || other_duration == 0 {
        return;
    }
    if other_duration < 0 {
        let time_left = if instance.hold {
            instance.duration_total
        } else {
            instance.remaining
        };
        instance.duration_total += other_duration;
        if instance.duration_total <= 0 || time_left <= 0 {
            instance.remaining = 0;
        } else {
            let left = time_left + other_duration;
            if left <= 0 {
                instance.remaining = 0;
            } else {
                instance.hold = false;
                instance.remaining = left;
            }
        }
    } else {
        instance.duration_total += other_duration;
        if !instance.hold {
            instance.remaining += other_duration;
        }
    }
}

fn outermost_owner(entities: &EntityStore, start: Option<u64>) -> Option<u64> {
    let mut current = start?;
    for _ in 0..8 {
        let Some(entity) = entities.get(current) else {
            return Some(current);
        };
        if let Some(transport) = entity.passenger_role().inside_transport_id() {
            current = transport;
        } else {
            return Some(current);
        }
    }
    Some(current)
}

fn passenger_ae_modes(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    transport: u64,
) -> Vec<i32> {
    let Some(entity) = entities.get(transport) else {
        return Vec::new();
    };
    let mut modes = Vec::new();
    let passengers: Vec<u64> = if let Some(cargo) = entity.passenger_role().cargo() {
        cargo.passengers().to_vec()
    } else {
        entity.passenger_role().occupants().ids().to_vec()
    };
    for passenger in passengers {
        if let Some(passenger_entity) = entities.get(passenger)
            && let Some(object_type) = interner.object_type(passenger_entity.type_ref(), rules)
        {
            let assign = object_type.kratos_attach_effect();
            if assign.ae_mode >= 0 {
                modes.push(assign.ae_mode);
            }
        }
    }
    modes
}

/// `AttachEffect::Attach(types, chances, onceCheck, ...)`.
pub(crate) fn attach_types(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    target: u64,
    types: &[String],
    chances: &[f64],
    ctx: KratosAeAttachContext,
    rules: &RuleSet,
) {
    for (index, name) in types.iter().enumerate() {
        let chance = chances.get(index).copied().unwrap_or(1.0);
        if chance < 1.0
            && (chance <= 0.0 || f64::from(rng.next_u32() % 1_000_000) / 1_000_000.0 >= chance)
        {
            continue;
        }
        attach_one(entities, interner, rng, target, name, ctx, rules);
    }
}

/// One named attach call. Returns why it attached or was rejected.
pub(crate) fn attach_one(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    target: u64,
    name: &str,
    ctx: KratosAeAttachContext,
    rules: &RuleSet,
) -> KratosAeAttachResult {
    if !rules.kratos() {
        return KratosAeAttachResult::Disabled;
    }
    let Some(type_index) = rules.kratos_attach_effect_types().index_of(name) else {
        return KratosAeAttachResult::UnknownType;
    };
    let types = rules.kratos_attach_effect_types().types();
    let effect = &types[type_index];
    if !effect.enabled || effect.duration == 0 {
        return KratosAeAttachResult::Disabled;
    }
    if ctx.once_check && effect.attach_once_in_techno_type {
        return KratosAeAttachResult::Duplicate;
    }
    let (type_id, category) = {
        let Some(entity) = entities.get(target) else {
            return KratosAeAttachResult::Filtered;
        };
        let Some(object_type) = interner.object_type(entity.type_ref(), rules) else {
            return KratosAeAttachResult::Filtered;
        };
        (object_type.id.clone(), category_of(entity.category()))
    };
    if !effect
        .activation
        .filter
        .allows_techno_type(&type_id, category)
    {
        return KratosAeAttachResult::Filtered;
    }
    // Native `AttachEffect::Attach` (`AttachEffect.cpp:396..439`): a missing
    // source becomes the object itself, then `FromTransporter` climbs to the
    // shooter unless the effect came from a passenger.
    let mut source = ctx.source_entity.unwrap_or(target);
    if !ctx.from_passenger && effect.from_transporter {
        source = outermost_owner(entities, Some(source)).unwrap_or(source);
    }
    let source_house = ctx
        .source_house
        .or_else(|| entities.get(source).map(|entity| entity.owner()));
    let source_ae = KratosAeSource {
        entity: Some(source),
        house: source_house,
    };
    let mut state = entities
        .get_mut(target)
        .expect("target checked above")
        .take_kratos_attach_effects();
    let marks = state.mark_names(types);
    if !effect.activation.filter.allows_marks(&marks) {
        put_state(entities, target, state);
        return KratosAeAttachResult::Filtered;
    }
    if !effect.attach_with_out_types.is_empty()
        && state.instances.iter().any(|instance| {
            types.get(instance.type_index).is_some_and(|other| {
                effect
                    .attach_with_out_types
                    .iter()
                    .any(|blocked| other.name.eq_ignore_ascii_case(blocked))
            })
        })
    {
        put_state(entities, target, state);
        return KratosAeAttachResult::Contradiction;
    }
    let cumulative = effect.cumulative;
    let is_attack_mark = (ctx.from_passenger && cumulative != KratosCumulativeMode::No)
        || cumulative == KratosCumulativeMode::Attacker;
    let is_house_mark = cumulative == KratosCumulativeMode::House;

    let mut add = cumulative == KratosCumulativeMode::Yes;
    if !add {
        if !is_attack_mark && !is_house_mark && state.delay_active(&effect.name) {
            put_state(entities, target, state);
            return KratosAeAttachResult::OnDelay;
        }
        let mut find_same_ae = false;
        let mut find_same_group = false;
        let mut override_same_group = false;
        let has_group = !effect.group.is_empty() && !effect.group.eq_ignore_ascii_case("none");
        for instance in &mut state.instances {
            let Some(other) = types.get(instance.type_index) else {
                continue;
            };
            if !has_group {
                let mark_matched = if !is_attack_mark && !is_house_mark {
                    true
                } else if is_attack_mark {
                    instance.source.entity == Some(source)
                } else {
                    instance.source.house == source_house
                };
                if !find_same_ae && other.name.eq_ignore_ascii_case(&effect.name) && mark_matched {
                    find_same_ae = true;
                    if effect.reset_duration_on_reapply {
                        reset_instance_duration(instance, effect);
                    }
                }
            } else if !other.group.is_empty() && other.group.eq_ignore_ascii_case(&effect.group) {
                find_same_group = true;
                if effect.override_same_group {
                    if !other.name.eq_ignore_ascii_case(&effect.name) {
                        instance.ended = true;
                        override_same_group = true;
                    } else if effect.reset_duration_on_reapply {
                        reset_instance_duration(instance, effect);
                        find_same_ae = true;
                    }
                } else {
                    merge_instance_duration(instance, effect.duration);
                    find_same_ae = true;
                }
            }
        }
        add = if has_group {
            (!find_same_group || override_same_group)
                && (effect.hold_duration || effect.duration > 0)
        } else {
            !find_same_ae
        };
    }
    if add {
        // `MaxStack` counts live copies of the same type; ended copies are
        // already waiting for cleanup and do not hold a slot.
        let stack = state
            .instances
            .iter()
            .filter(|instance| {
                !instance.ended
                    && types
                        .get(instance.type_index)
                        .is_some_and(|entry| entry.name.eq_ignore_ascii_case(&effect.name))
            })
            .count();
        if effect.max_stack > 0 && stack >= effect.max_stack as usize {
            put_state(entities, target, state);
            return KratosAeAttachResult::StackFull;
        }
        let _ = state.count_type_by_name(&effect.name, types);
        let mut instance = KratosAeInstance::new(type_index, source_ae, ctx);
        instance.duration_total = effect.duration;
        instance.hold = effect.hold_duration;
        instance.remaining = effect.duration;
        let initial = random_range(rng, effect.initial_random_delay, effect.initial_delay);
        instance.initial_delay = if initial > 0 { initial + 1 } else { 0 };
        state.instances.push(instance);
        put_state(entities, target, state);
        KratosAeAttachResult::Attached
    } else {
        put_state(entities, target, state);
        KratosAeAttachResult::Merged
    }
}

/// `AttachEffect::Attach(typeData)`: unindexed list then indexed groups. Called
/// on the object's first active Kratos frame, which seeds the `AEMode` groups
/// from the transport's current passengers.
pub(crate) fn seed_type_groups(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    id: u64,
    rules: &RuleSet,
) {
    let (assign, source_house) = {
        let Some(entity) = entities.get(id) else {
            return;
        };
        let Some(object_type) = interner.object_type(entity.type_ref(), rules) else {
            return;
        };
        (object_type.kratos_attach_effect().clone(), entity.owner())
    };
    if assign.is_empty() {
        return;
    }
    let mut state = entities
        .get_mut(id)
        .expect("entity checked above")
        .take_kratos_attach_effects();
    if state.initial_attach_done {
        put_state(entities, id, state);
        return;
    }
    let passenger_ids = passenger_ae_modes(entities, interner, rules, id);
    state.passenger_ids = passenger_ids.clone();
    let ctx = KratosAeAttachContext {
        source_entity: None,
        source_house: Some(source_house),
        once_check: true,
        ..Default::default()
    };
    put_state(entities, id, state);
    if !assign.attach_types.is_empty() {
        attach_types(
            entities,
            interner,
            rng,
            id,
            &assign.attach_types,
            &assign.attach_chances,
            ctx,
            rules,
        );
    }
    for group in assign.groups.values() {
        if group.attach_by_passenger {
            if passenger_ids.contains(&group.index) {
                let group_ctx = KratosAeAttachContext {
                    ae_mode: group.index,
                    ..ctx
                };
                attach_types(
                    entities,
                    interner,
                    rng,
                    id,
                    &group.types,
                    &group.chances,
                    group_ctx,
                    rules,
                );
            }
        } else {
            attach_types(
                entities,
                interner,
                rng,
                id,
                &group.types,
                &group.chances,
                ctx,
                rules,
            );
        }
    }
    let mut state = entities
        .get_mut(id)
        .expect("entity checked above")
        .take_kratos_attach_effects();
    state.initial_attach_done = true;
    put_state(entities, id, state);
}

/// Deferred `DestroySelf` triggered while folding one object's effects.
struct KratosAeDestroyTrigger {
    peaceful: bool,
}

/// Deferred `DamageSelf` tick; resolved to a damage event by the world owner
/// because the warhead and source firepower live outside the entity store.
struct KratosAeDamageTrigger {
    source: Option<u64>,
    source_house: Option<InternedId>,
    damage: i32,
    warhead: String,
    ignore_armor: bool,
    peaceful: bool,
}

#[derive(Default)]
pub(crate) struct KratosAeFrameActions {
    destroy_self: Vec<KratosAeDestroyTrigger>,
    damage_self: Vec<KratosAeDamageTrigger>,
}

/// Per-frame `AttachEffect::CheckDurationAndDisable`: advance initial delays
/// and lifetime, run `Next` hand-off and fold the status cache.
pub(crate) fn update_entity(
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    rng: &mut SimRng,
    id: u64,
    rules: &RuleSet,
) -> KratosAeFrameActions {
    let mut actions = KratosAeFrameActions::default();
    if entities.get(id).is_none() {
        return actions;
    }
    // Only build Kratos state for objects whose type or current state cares.
    let type_has_assign = {
        let Some(entity) = entities.get(id) else {
            return actions;
        };
        interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object_type| !object_type.kratos_attach_effect().is_empty())
    };
    if type_has_assign {
        seed_type_groups(entities, interner, rng, id, rules);
    }
    let has_state = entities
        .get(id)
        .is_some_and(|entity| entity.kratos_attach_effects().is_empty() == false);
    if !has_state {
        return actions;
    }
    let in_transport = entities
        .get(id)
        .and_then(|entity| entity.passenger_role().inside_transport_id())
        .is_some();
    let mut state = entities
        .get_mut(id)
        .expect("entity checked above")
        .take_kratos_attach_effects();
    let types = rules.kratos_attach_effect_types().types();
    state.ticks_delays();
    let mut next_to_attach: Vec<String> = Vec::new();
    let mut names_to_delay: Vec<(String, i32)> = Vec::new();
    for instance in &mut state.instances {
        let Some(effect) = types.get(instance.type_index) else {
            instance.ended = true;
            continue;
        };
        if instance.ended {
            continue;
        }
        if !instance.started {
            if instance.initial_delay > 0 {
                instance.initial_delay -= 1;
                if instance.initial_delay > 0 {
                    continue;
                }
            }
            instance.started = true;
            if !instance.hold {
                instance.remaining = instance.duration_total;
            }
            instance.destroy_timer = if effect.destroy_self.activation.enabled {
                effect.destroy_self.delay.max(0)
            } else {
                -1
            };
            instance.damage_timer = if effect.damage_self.activation.enabled {
                0
            } else {
                -1
            };
            instance.damage_self_amount = if effect.damage_self.activation.enabled {
                let source_id = instance.source.entity.unwrap_or(id);
                let firepower = if effect.damage_self.firepower_multiplier
                    && entities
                        .get_with_core(source_id)
                        .is_some_and(|(entity, core)| entity_alive(entity, &core))
                {
                    entities
                        .get(source_id)
                        .map(|source| {
                            crate::sim::combat::crit::current_firepower_multiplier(
                                entities, interner, houses, rules, source,
                            )
                        })
                        .unwrap_or(1.0)
                } else {
                    1.0
                };
                (f64::from(effect.damage_self.damage) * firepower) as i32
            } else {
                0
            };
        }
        if !instance.hold {
            if instance.remaining > 0 {
                instance.remaining -= 1;
            }
            if instance.remaining <= 0 {
                instance.ended = true;
            }
        }
        if effect.destroy_self.activation.enabled && instance.destroy_timer >= 0 {
            if instance.destroy_timer > 0 {
                instance.destroy_timer -= 1;
            }
            if instance.destroy_timer == 0 && (effect.destroy_self.in_transport || !in_transport) {
                instance.destroy_timer = -1;
                actions.destroy_self.push(KratosAeDestroyTrigger {
                    peaceful: effect.destroy_self.peaceful,
                });
            }
        }
        if effect.damage_self.activation.enabled && instance.damage_timer >= 0 {
            if instance.damage_timer > 0 {
                instance.damage_timer -= 1;
            }
            if instance.damage_timer <= 0 {
                actions.damage_self.push(KratosAeDamageTrigger {
                    source: instance.source.entity,
                    source_house: instance.source.house,
                    damage: instance.damage_self_amount,
                    warhead: effect.damage_self.warhead.clone(),
                    ignore_armor: effect.damage_self.ignore_armor,
                    peaceful: effect.damage_self.peaceful,
                });
                instance.trigger_count += 1;
                let triggered_times = effect.damage_self.activation.triggered_times;
                if triggered_times > 0 && instance.trigger_count >= triggered_times {
                    instance.ended = true;
                } else {
                    instance.damage_timer = effect.damage_self.rof.max(0);
                }
            }
        }
        if instance.ended {
            names_to_delay.push((
                effect.name.clone(),
                random_range(rng, effect.random_delay, effect.delay),
            ));
            if !instance.skip_next {
                next_to_attach.extend(effect.next.iter().cloned());
            }
        }
    }
    state.instances.retain(|instance| !instance.ended);
    for (name, delay) in names_to_delay {
        state.start_delay(&name, delay);
    }
    state.stats = fold_kratos_stats(&state, types);
    put_state(entities, id, state);
    // `Next` attaches after the old instance is removed and the old state is
    // back on the entity, so group/delay checks see it.
    let source_house = entities.get(id).map(|entity| entity.owner());
    for name in next_to_attach {
        let ctx = KratosAeAttachContext {
            source_entity: None,
            source_house,
            ..Default::default()
        };
        attach_one(entities, interner, rng, id, &name, ctx, rules);
    }
    actions
}

/// `AttachEffect::FeedbackAttach`: feedback of the fired weapon on its holder
/// (or on the holder's transport when `AttachToTransporter=true`).
pub(crate) fn feedback(
    entities: &mut EntityStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    holder: u64,
    weapon_id: &str,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
) {
    let Some(weapon) = rules.weapon(weapon_id) else {
        return;
    };
    let feedback = weapon.kratos_attach_effect.feedback.clone();
    if feedback.is_empty() {
        return;
    }
    if !entities
        .get_with_core(holder)
        .is_some_and(|(entity, core)| entity_alive(entity, &core))
    {
        return;
    }
    let in_transport = entities
        .get(holder)
        .and_then(|entity| entity.passenger_role().inside_transport_id());
    let outer = outermost_owner(entities, Some(holder)).unwrap_or(holder);
    let target = if in_transport.is_some() {
        outer
    } else {
        holder
    };
    let Some((type_id, category)) = entities.get(target).and_then(|entity| {
        let object_type = interner.object_type(entity.type_ref(), rules)?;
        Some((object_type.id.clone(), category_of(entity.category())))
    }) else {
        return;
    };
    let in_air = entities
        .get_with_core(target)
        .is_some_and(|(entity, core)| {
            crate::sim::movement::air_movement::current_fly_height(
                entity,
                core.status().on_bridge(),
                terrain,
            ) > 0
        });
    let types = rules.kratos_attach_effect_types().types();
    for group in feedback.values() {
        if !group.activation.enabled || group.attach_effects.is_empty() {
            continue;
        }
        if !group
            .activation
            .filter
            .allows_techno_type(&type_id, category)
        {
            continue;
        }
        if !group.activation.filter.affect_in_air && in_air {
            continue;
        }
        let marks = entities
            .get(target)
            .map(|entity| entity.kratos_attach_effects().mark_names(types))
            .unwrap_or_default();
        if !group.activation.filter.allows_marks(&marks) {
            continue;
        }
        let ctx = KratosAeAttachContext::default();
        attach_types(
            entities,
            interner,
            rng,
            target,
            &group.attach_effects,
            &group.attach_chances,
            ctx,
            rules,
        );
    }
}

/// Fold active modules into the cache read by combat/movement owners.
fn fold_kratos_stats(state: &KratosAeState, types: &[KratosAeType]) -> KratosAeStats {
    let mut stats = KratosAeStats::IDENTITY;
    for instance in &state.instances {
        if !instance.started || instance.ended {
            continue;
        }
        let Some(effect) = types.get(instance.type_index) else {
            continue;
        };
        let status = &effect.status;
        if status.activation.enabled {
            stats.firepower *= status.firepower_multiplier;
            stats.armor *= status.armor_multiplier;
            stats.speed *= status.speed_multiplier;
            stats.rof *= status.rof_multiplier;
            stats.range_multiplier *= status.range_multiplier;
            stats.range_cell += status.range_cell;
            stats.cloakable |= status.cloakable;
            stats.force_decloak |= status.force_decloak;
        }
        if effect.disable_weapon.activation.enabled && effect.disable_weapon.disable {
            stats.disable_weapon = true;
        }
        if effect.deselect.activation.enabled && effect.deselect.disable {
            stats.deselect = true;
        }
        if effect.freeze.activation.enabled {
            stats.freeze = true;
        }
        if effect.no_money_no_talk.activation.enabled {
            stats.no_money_no_talk = stats.no_money_no_talk.max(effect.no_money_no_talk.money);
        }
        if effect.paintball.activation.enabled {
            stats.paintball = Some([
                f32::from(effect.paintball.color[0]) / 255.0,
                f32::from(effect.paintball.color[1]) / 255.0,
                f32::from(effect.paintball.color[2]) / 255.0,
                effect.paintball.bright_multiplier,
            ]);
        }
        if effect.immune.enabled() {
            let immune = stats.immune.get_or_insert_with(KratosAeImmune::default);
            immune.psionics |= effect.immune.psionics;
            immune.psionic_weapons |= effect.immune.psionic_weapons;
            immune.radiation |= effect.immune.radiation;
            immune.poison |= effect.immune.poison;
            immune.emp |= effect.immune.emp;
            immune.parasite |= effect.immune.parasite;
            immune.temporal |= effect.immune.temporal;
            immune.is_locomotor |= effect.immune.is_locomotor;
            immune
                .anti_warheads
                .extend(effect.immune.anti_warheads.iter().cloned());
            immune
                .accept_warheads
                .extend(effect.immune.accept_warheads.iter().cloned());
        }
    }
    stats
}

/// Kratos `FindAndAttachEffect` (`Finder.cpp:479..635`) reached from the
/// `MapClass::DamageArea` hook (`0x489280`): every live techno in the
/// warhead's `CellSpread` gets the warhead's attach list, or the attacker gets
/// `GetEffectTypes`/`AttachToSource` with the scanned target as the source.
pub(crate) fn trigger_warhead_attach(
    world: &mut Simulation,
    rules: &RuleSet,
    warhead_ref: InternedId,
    impact: ProjectileCoord,
    source_id: u64,
    source_house: Option<InternedId>,
) {
    let Some(warhead) = world.interner.warhead_type(warhead_ref, rules) else {
        return;
    };
    let config: KratosAeWarhead = warhead.kratos_attach_effect.clone();
    if config.is_empty() {
        return;
    }
    let assign = &config.assign;
    let source_usable = source_id != 0
        && world
            .substrate
            .entities
            .get_with_core(source_id)
            .is_some_and(|(entity, core)| entity_alive(entity, &core));
    if assign.attach_to_source && !source_usable {
        return;
    }
    let has_get = !assign.get_types.is_empty();
    let source_has_ae = !assign.attach_to_source || source_usable;
    let targets = crate::sim::combat::phobos_airburst::cell_spread_technos_by_distance(
        &world.substrate.occupancy,
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        &world.session,
        world.map.resolved_terrain.as_ref(),
        rules,
        impact,
        warhead.cell_spread_f64,
        assign.attach_full_airspace,
    );
    let mut eligible: Vec<u64> = Vec::new();
    for (target, _) in targets {
        let Some((entity, core)) = world.substrate.entities.get_with_core(target) else {
            continue;
        };
        if !entity_alive(entity, &core) {
            continue;
        }
        if !config.affect_shooter && target == source_id {
            continue;
        }
        if !config.affect_in_air {
            let terrain = world.map.resolved_terrain.as_ref();
            let fly_height = crate::sim::movement::air_movement::current_fly_height(
                entity,
                core.status().on_bridge(),
                terrain,
            );
            if fly_height > 0 {
                continue;
            }
        }
        if !warhead_house_allows(
            &warhead,
            source_house,
            entity.owner(),
            &world.house_alliances,
            &world.interner,
        ) {
            continue;
        }
        eligible.push(target);
    }
    let mut attach_count = 0i32;
    for target in eligible {
        let target_house = world
            .substrate
            .entities
            .get(target)
            .map(|entity| entity.owner());
        if assign.attach_to_source {
            let ctx = KratosAeAttachContext {
                source_entity: Some(target),
                source_house: target_house,
                ..Default::default()
            };
            attach_types(
                &mut world.substrate.entities,
                &world.interner,
                &mut world.scenario_rng,
                source_id,
                &assign.attach_types,
                &assign.attach_chances,
                ctx,
                rules,
            );
            attach_count += 1;
        } else {
            let ctx = KratosAeAttachContext {
                source_entity: Some(source_id),
                source_house,
                ..Default::default()
            };
            attach_types(
                &mut world.substrate.entities,
                &world.interner,
                &mut world.scenario_rng,
                target,
                &assign.attach_types,
                &assign.attach_chances,
                ctx,
                rules,
            );
            attach_count += 1;
        }
        if has_get && source_has_ae && source_usable {
            let ctx = KratosAeAttachContext {
                source_entity: Some(target),
                source_house: target_house,
                ..Default::default()
            };
            attach_types(
                &mut world.substrate.entities,
                &world.interner,
                &mut world.scenario_rng,
                source_id,
                &assign.get_types,
                &assign.get_chances,
                ctx,
                rules,
            );
        }
        if config.max_attach_techno > 0 && attach_count >= config.max_attach_techno {
            break;
        }
    }
}

fn entity_alive(
    entity: &crate::sim::game_entity::GameEntity,
    core: &crate::sim::entity_store::HotCore,
) -> bool {
    let status = core.status();
    !status.in_limbo()
        && status.is_object_alive()
        && core.is_alive()
        && !entity.sinking().is_active()
        && !status.is_warped_out()
}

fn warhead_house_allows(
    warhead: &crate::rules::warhead_type::WarheadType,
    source_house: Option<InternedId>,
    target_house: InternedId,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &StringInterner,
) -> bool {
    let Some(source_house) = source_house else {
        return true;
    };
    let owner = warhead.affects_owner.unwrap_or(warhead.affects_allies);
    if source_house == target_house {
        return owner;
    }
    if alliances.is_allied(interner, source_house, target_house) {
        warhead.affects_allies
    } else {
        warhead.affects_enemies
    }
}

/// `Simulation` entry points used by the combat and update call sites. Each
/// splits the `Simulation` borrow to hand its sub-owners to the free functions.
impl Simulation {
    pub(crate) fn update_kratos_attach_effects(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        if !rules.kratos() {
            return;
        }
        let actions = {
            let Self {
                substrate,
                interner,
                houses,
                scenario_rng,
                ..
            } = self;
            update_entity(
                &mut substrate.entities,
                interner,
                houses,
                scenario_rng,
                id,
                rules,
            )
        };
        let immune_emp = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.kratos_attach_effects().stats.immune.as_ref())
            .is_some_and(|immune| immune.emp);
        if immune_emp && let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.clear_kratos_ae_emp_lock();
        }
        self.apply_kratos_ae_actions(id, actions, rules, effects);
        self.apply_call_follow_ups(rules, effects);
    }

    fn apply_kratos_ae_actions(
        &mut self,
        id: u64,
        actions: KratosAeFrameActions,
        rules: &RuleSet,
        _effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        if let Some(destroy) = actions.destroy_self.into_iter().next() {
            let alive = self
                .substrate
                .entities
                .get_with_core(id)
                .is_some_and(|(entity, core)| entity_alive(entity, &core));
            if alive {
                if destroy.peaceful {
                    let owner = self.substrate.entities.get(id).map(|entity| entity.owner());
                    if let Some(health) = self.substrate.entities.health_mut(id) {
                        health.set(0);
                    }
                    self.substrate
                        .call_follow_ups
                        .push(crate::sim::world::CallFollowUp::Teardown(
                            crate::sim::world::Teardown::RecordKillAndUnInit {
                                id,
                                source: crate::sim::combat::KillSource::House(owner),
                            },
                        ));
                } else {
                    self.queue_kratos_c4_damage(id, None, rules);
                }
            }
        }
        for tick in actions.damage_self {
            if self.substrate.entities.get(id).is_none() {
                break;
            }
            let warhead_name = if tick.warhead.is_empty() {
                rules.bridge_warheads.c4_name.as_str()
            } else if rules.warhead(&tick.warhead).is_some() {
                tick.warhead.as_str()
            } else {
                rules.bridge_warheads.c4_name.as_str()
            };
            let Some(warhead) = rules.warhead(warhead_name).cloned() else {
                continue;
            };
            if tick.peaceful {
                let current = self
                    .substrate
                    .entities
                    .health(id)
                    .map(|health| health.current())
                    .unwrap_or(0);
                if current <= 0 {
                    continue;
                }
                let multiplier = if tick.ignore_armor {
                    1.0_f64
                } else {
                    let armor = self
                        .substrate
                        .entities
                        .get(id)
                        .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                        .map(|object| object.armor_id())
                        .unwrap_or(crate::rules::armor::ArmorId::NONE);
                    f64::from_bits(warhead.interaction(armor).multiplier().bits())
                };
                let real_damage = crate::sim::combat::damage::kernel::apply_warhead_damage(
                    tick.damage,
                    warhead.cell_spread_f64,
                    warhead.percent_at_max_f64,
                    crate::util::native_x87::NativeF64Bits::from_bits(multiplier.to_bits()),
                    0,
                    self.session.no_damage(),
                    rules.combat_damage.max_damage,
                );
                if real_damage >= current && real_damage > 0 {
                    let owner = self.substrate.entities.get(id).map(|entity| entity.owner());
                    if let Some(health) = self.substrate.entities.health_mut(id) {
                        health.set(0);
                    }
                    self.substrate
                        .call_follow_ups
                        .push(crate::sim::world::CallFollowUp::Teardown(
                            crate::sim::world::Teardown::RecordKillAndUnInit {
                                id,
                                source: crate::sim::combat::KillSource::House(owner),
                            },
                        ));
                    break;
                }
                if real_damage != 0
                    && let Some(health) = self.substrate.entities.health_mut(id)
                {
                    health.heal(-real_damage);
                }
            } else {
                let attacker = tick
                    .source
                    .filter(|source| *source != id && *source != 0)
                    .unwrap_or(crate::sim::combat::RAD_NO_ATTACKER);
                let crewed = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.crewed);
                let warhead_ref = self.interner.intern(&warhead.id);
                let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                    id,
                    tick.damage,
                    0,
                    attacker,
                    tick.source_house,
                    warhead_ref,
                    crate::sim::combat::ReceiverCallFlags {
                        ignore_defenses: tick.ignore_armor,
                        arg6: crewed,
                    },
                );
                self.substrate
                    .call_follow_ups
                    .push(crate::sim::world::CallFollowUp::Damage(
                        crate::sim::world::DamageNote::Object(event),
                    ));
            }
        }
    }

    fn queue_kratos_c4_damage(
        &mut self,
        id: u64,
        attacker: Option<(u64, Option<InternedId>)>,
        rules: &RuleSet,
    ) {
        let Some(health) = self
            .substrate
            .entities
            .health(id)
            .map(|health| health.current())
        else {
            return;
        };
        let crewed = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| self.interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.crewed);
        let warhead_ref = self.interner.intern(&rules.bridge_warheads.c4_name);
        let (attacker_id, source_house) = attacker.unwrap_or((
            crate::sim::combat::RAD_NO_ATTACKER,
            self.substrate.entities.get(id).map(|entity| entity.owner()),
        ));
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            health.saturating_add(1),
            0,
            attacker_id,
            source_house,
            warhead_ref,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: crewed,
            },
        );
        self.substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::Damage(
                crate::sim::world::DamageNote::Object(event),
            ));
    }

    pub(crate) fn kratos_ae_attach_types(
        &mut self,
        target: u64,
        types: &[String],
        chances: &[f64],
        ctx: KratosAeAttachContext,
        rules: &RuleSet,
    ) {
        if !rules.kratos() || types.is_empty() {
            return;
        }
        let Self {
            substrate,
            interner,
            scenario_rng,
            ..
        } = self;
        attach_types(
            &mut substrate.entities,
            interner,
            scenario_rng,
            target,
            types,
            chances,
            ctx,
            rules,
        );
    }

    pub(crate) fn kratos_ae_attach_one(
        &mut self,
        target: u64,
        name: &str,
        ctx: KratosAeAttachContext,
        rules: &RuleSet,
    ) -> KratosAeAttachResult {
        if !rules.kratos() {
            return KratosAeAttachResult::Disabled;
        }
        let Self {
            substrate,
            interner,
            scenario_rng,
            ..
        } = self;
        attach_one(
            &mut substrate.entities,
            interner,
            scenario_rng,
            target,
            name,
            ctx,
            rules,
        )
    }

    pub(crate) fn kratos_ae_feedback(&mut self, holder: u64, weapon_id: &str, rules: &RuleSet) {
        if !rules.kratos() {
            return;
        }
        let Self {
            substrate,
            interner,
            scenario_rng,
            map,
            ..
        } = self;
        feedback(
            &mut substrate.entities,
            interner,
            scenario_rng,
            holder,
            weapon_id,
            map.resolved_terrain.as_ref(),
            rules,
        );
    }
}
