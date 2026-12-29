//! Object health uses short entity borrows around synchronous Tag, Kill and
//! Destroy callbacks. Techno then reads their live consequences before its
//! anger, delay-kill and survivor/death continuations.

use super::object_health::{HealthCallback, HitFacts, LiveObject, ObjectHit};
use super::receiver_call::ReceiverDamage;
use super::*;
use crate::sim::ext_modules::{DecideAsk, ModuleEvent, ModuleShot};
use crate::sim::houses::Houses;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};
use vera20k_wasm_ext_abi::triggers::{EVENT_FATAL_DAMAGE, EVENT_TAKE_DAMAGE};

pub(super) struct ReceiverHealthCommit {
    pub(super) building_entry_frame: Option<i32>,
    pub(super) state: damage::DamageState,
    pub(super) entered_techno_death: bool,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) reached_exact_zero: bool,
    pub(super) postmortem_candidate: Option<i32>,
    pub(super) fatal_category: EntityCategory,
    pub(super) positive_postlude: Option<(i32, bool, bool)>,
    pub(super) synchronous_retaliation: bool,
    pub(super) smoke_maintenance: Option<damage::DamageState>,
    pub(super) healing_only: bool,
    pub(super) latch_hostile_hit: bool,
    pub(super) uncloak_after_damage: bool,
    /// Immediate live-owner House anger update deferred to Techno
    /// `0x701E68`, after the Kratos DamageText hook (`0x701DFF`) and Phobos
    /// reflect (`0x701E18`).
    pub(super) house_threat_pending: Option<PendingHouseThreat>,
    /// The Psychedelic arm returned result 1 (`0x00701DBA`) before
    /// TechnoClass's own tail: only the Foot, Infantry and Unit receivers'
    /// tails follow, and they read the result, not `*damage`.
    pub(super) psychedelic: bool,
    /// `*pDamage` after Object's body (`0x00701DF8`), when Techno reached it:
    /// what Phobos' `0x701E18` hook reflects and counts.
    pub(super) object_packet: Option<i32>,
}

impl ReceiverHealthCommit {
    /// A receiver that returned `state` before any of Techno's tail.
    fn returned(state: damage::DamageState) -> Self {
        Self {
            building_entry_frame: None,
            state,
            entered_techno_death: false,
            #[cfg(any(test, feature = "test-support"))]
            reached_exact_zero: false,
            postmortem_candidate: None,
            fatal_category: EntityCategory::Unit,
            positive_postlude: None,
            synchronous_retaliation: false,
            smoke_maintenance: None,
            healing_only: false,
            latch_hostile_hit: false,
            uncloak_after_damage: false,
            house_threat_pending: None,
            psychedelic: false,
            object_packet: None,
        }
    }
}

pub(super) struct PendingHouseThreat {
    victim_owner: InternedId,
    source_owner: InternedId,
    delta: i32,
    apply: bool,
}

/// Techno `0x701E68`: apply the deferred immediate House anger update.
pub(super) fn apply_house_threat(
    houses: &mut Houses,
    house_alliances: &HouseAlliances,
    interner: &StringInterner,
    session: &ScenarioSession,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    pending: Option<PendingHouseThreat>,
) -> Option<i32> {
    let pending = pending?;
    if pending.apply {
        update_anger_nodes(
            houses,
            house_alliances,
            interner,
            pending.victim_owner,
            pending.source_owner,
            pending.delta,
            session.rule_policy(),
            rules.ares_form(),
            crate::sim::house_strategy::NearestEnemy::of(rules, resolved_terrain),
        );
    }
    Some(pending.delta)
}

/// The warhead's array index as module events name it, -1 for none.
fn module_warhead(interner: &StringInterner, rules: &RuleSet, event: &EntityDamageEvent) -> i32 {
    rules
        .warhead_index(interner.resolve(event.warhead_ref))
        .map_or(-1, |index| index as i32)
}

/// A module `TakeDamage` occurrence of `damage` on this receiver: the
/// source, the warhead and the subject's position.
fn take_damage_event(
    interner: &StringInterner,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    damage: i32,
) -> ModuleEvent {
    ModuleEvent {
        other: if event.attacker_id == RAD_NO_ATTACKER {
            0
        } else {
            event.attacker_id
        },
        value: i64::from(damage),
        id: module_warhead(interner, rules, event),
        at_subject: true,
        ..ModuleEvent::new(EVENT_TAKE_DAMAGE, event.target_id)
    }
}

/// Wasm module `TakeDamage` decision (RFC 0001 6f): the final positive
/// damage before Strength is written, `None` without a decider; see
/// `sim::ext_modules::decide`.
fn take_damage_ask(
    interner: &StringInterner,
    trigger_runtime: &TriggerRuntime,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    damage: i32,
) -> Option<DecideAsk<'static>> {
    trigger_runtime.module_decides(EVENT_TAKE_DAMAGE).then(|| {
        let event = take_damage_event(interner, rules, event, damage);
        DecideAsk::new(event, i64::from(damage), |answer| {
            Some(answer.clamp(0, i64::from(i32::MAX)))
        })
    })
}

/// Ares ObjectClass_ReceiveDamage_Culling (10053A10): whether a positive
/// packet culls the object (CanCull 10052590, which may draw). It culls only
/// without ignoreDefenses, with a warhead and an attacker object; it passes
/// the attacker without a Techno check. A game without Ares never culls or
/// draws: the switch is asked before the warhead.
fn ares_culls(
    entities: &EntityStore,
    interner: &StringInterner,
    scenario_rng: &mut SimRng,
    rules: &RuleSet,
    event: &EntityDamageEvent,
) -> bool {
    if !rules.ares() || event.receiver_flags.ignore_defenses || event.attacker_id == RAD_NO_ATTACKER
    {
        return false;
    }
    let Some(warhead) = interner.warhead_type(event.warhead_ref, rules) else {
        return false;
    };
    let (Some(attacker), Some(health), Some(strength)) = (
        entities.get(event.attacker_id),
        entities.health(event.target_id),
        live_strength(entities, interner, rules, event.target_id),
    ) else {
        return false;
    };
    super::object_health::ares_can_cull(
        warhead,
        attacker.veterancy.raw(),
        health,
        strength,
        rules.general.condition_red,
        rules.general.condition_yellow,
        scenario_rng,
    )
}

/// The Strength of the target's type as it stands now.
fn live_strength(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> Option<i32> {
    Some(
        interner
            .object_type(entities.get(id)?.type_ref(), rules)?
            .strength,
    )
}

/// What Object5F5390 reads of the target again after each call.
fn live_object(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> LiveObject {
    LiveObject {
        health: entities.health(id).map(Health::current),
        alive: entities.is_object_alive(id),
        strength: live_strength(entities, interner, rules, id),
    }
}

/// The attacker's live owner, when the call has an attacker.
fn live_source_owner(entities: &EntityStore, event: &EntityDamageEvent) -> Option<InternedId> {
    (event.attacker_id != RAD_NO_ATTACKER)
        .then(|| entities.get(event.attacker_id).map(GameEntity::owner))
        .flatten()
}

/// Whether the target carries a Tag, whose events its damage raises.
fn tag_listens(fixture: &ReceiverFixture, trigger_runtime: &TriggerRuntime, id: u64) -> bool {
    super::world_receiver::callbacks_enabled(fixture) && trigger_runtime.object_tag(id).is_some()
}

/// Who Kill (5F5772..579A) credits: the supplied source-House ABI pointer
/// stays fixed, but the comparison against the source Techno's Owner is live.
fn kill_source(entities: &EntityStore, event: &EntityDamageEvent) -> super::KillSource {
    let attacker = event.attacker_id;
    if let Some(house) = event.source_house
        && (attacker == RAD_NO_ATTACKER || live_source_owner(entities, event) != Some(house))
    {
        super::KillSource::House(Some(house))
    } else {
        super::KillSource::Techno((attacker != RAD_NO_ATTACKER).then_some(attacker))
    }
}

/// The call has an attacker object, and its House is no ally of the target's.
fn hostile_source(
    alliances: &HouseAlliances,
    interner: &StringInterner,
    event: &EntityDamageEvent,
    target_owner: InternedId,
    source_owner: Option<InternedId>,
) -> bool {
    event.attacker_id != RAD_NO_ATTACKER
        && source_owner
            .is_some_and(|source_owner| !alliances.is_allied(interner, target_owner, source_owner))
}

/// How one accepted Psychedelic hit changes the target's berserk state.
/// Phobos replaces `0x701D6B` (`Ext/WarheadType/Hooks.cpp:693-711`) and
/// combines the old `BerzerkDurationLeft` with the raw kernel damage via
/// `CalcValueWithStackingMode`; a result `<= 0` jumps to `0x701DBA` without
/// touching the active flag, team, target or mission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PsychedelicTransition {
    pub(super) duration: i32,
    pub(super) activates: bool,
}

/// Compute a Psychedelic hit's timer transition. Stock (`Phobos` off) always
/// installs the raw kernel value and runs the native activation block.
pub(super) fn psychedelic_transition(
    rules: &RuleSet,
    warhead: Option<&crate::rules::warhead_type::WarheadType>,
    current_timer: i32,
    raw_value: i32,
) -> PsychedelicTransition {
    if !rules.phobos() {
        return PsychedelicTransition {
            duration: raw_value,
            activates: true,
        };
    }
    let mode = warhead
        .and_then(crate::rules::warhead_type::WarheadType::psychedelic_stacking_mode)
        .unwrap_or(rules.combat_damage.psychedelic_stacking_mode);
    let duration = mode.apply(current_timer, raw_value);
    PsychedelicTransition {
        duration,
        activates: duration > 0,
    }
}

/// 701D71..701DBA returns before Object and Techno's own tail. The caller
/// owns team removal before, then target-clear/Hunt after. Phobos' 0x701D6B
/// hook writes the combined timer; `activates` is false for a <=0 result,
/// which skips 0x701D71..0x701DB9.
fn commit_psychedelic(
    entities: &mut EntityStore,
    alliances: &HouseAlliances,
    interner: &StringInterner,
    event: &EntityDamageEvent,
    value: i32,
    transition: Option<PsychedelicTransition>,
) -> Option<ReceiverHealthCommit> {
    let source_owner = event
        .source_house
        .or_else(|| live_source_owner(entities, event));
    let transition = transition.unwrap_or(PsychedelicTransition {
        duration: value,
        activates: true,
    });
    if !entities.apply_psychedelic(
        event.target_id,
        transition.duration,
        transition.activates,
    ) {
        return None;
    }
    let target = entities.get(event.target_id)?;
    let hostile = hostile_source(alliances, interner, event, target.owner(), source_owner);
    Some(ReceiverHealthCommit {
        positive_postlude: Some((value, true, hostile)),
        psychedelic: true,
        ..ReceiverHealthCommit::returned(damage::DamageState::Damaged)
    })
}

/// What Techno's tail reads of the target, as it is once Object's body
/// returned.
#[derive(Clone, Copy)]
struct TargetFacts<'r> {
    ty: &'r ObjectType,
    owner: InternedId,
    category: EntityCategory,
}

/// Object's body as Techno's tail reads it.
struct ObjectBody<'r> {
    state: damage::DamageState,
    /// The packet Object's body left, capped at the Health it found.
    packet: i32,
    /// The caller's damage word, read after Object's body and its calls.
    final_packet: i32,
    /// Techno reached its tail (`0x00701DF8`).
    reached_tail: bool,
    /// The target as the hit found it, while no call could have changed it;
    /// `None` reads it again.
    unchanged: Option<TargetFacts<'r>>,
    /// The attacker's owner after Object's body.
    source_owner: Option<InternedId>,
}

/// The House anger update after Object's body, between the live owners, for
/// [`apply_house_threat`]. An observation-only commit answers the delta and
/// writes none.
fn pending_house_threat(
    interner: &StringInterner,
    entities: &EntityStore,
    rules: &RuleSet,
    target_id: u64,
    body: &ObjectBody<'_>,
    apply: bool,
) -> Option<PendingHouseThreat> {
    let source_owner = body.source_owner.filter(|_| body.reached_tail)?;
    let (victim_owner, ty) = match body.unchanged {
        Some(target) => (target.owner, target.ty),
        None => {
            let target = entities.get(target_id)?;
            (
                target.owner(),
                interner.object_type(target.type_ref(), rules)?,
            )
        }
    };
    Some(PendingHouseThreat {
        victim_owner,
        source_owner,
        delta: receiver_anger_delta(body.final_packet, ty.strength, rules.type_cost(ty)),
        apply,
    })
}

/// Techno's own reads and writes on the target after Object's body, into
/// `commit`: what the receiver's caller continues with. `None` when the
/// target's type no longer resolves.
fn techno_tail(
    entities: &mut EntityStore,
    alliances: &HouseAlliances,
    interner: &StringInterner,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    body: &ObjectBody<'_>,
    binary_frame: u32,
    commit: &mut ReceiverHealthCommit,
) -> Option<()> {
    let state = body.state;
    let Some((target, target_health)) = entities.get_mut_with_health(event.target_id) else {
        return Some(());
    };
    let (ty, category) = match body.unchanged {
        Some(facts) => (facts.ty, facts.category),
        None => (
            interner.object_type(target.type_ref(), rules)?,
            target.category(),
        ),
    };
    let already_dead = state == damage::DamageState::AlreadyDead;
    // Reset disguise reveal before the live exact-zero override.
    if body.reached_tail
        && matches!(
            state,
            damage::DamageState::Damaged | damage::DamageState::Yellow | damage::DamageState::Red
        )
        && ty.can_disguise
        && !ty.perma_disguise
    {
        target.disguise_mut(binary_frame).receive_damage_reveal(
            binary_frame,
            body.final_packet,
            category,
        );
    }
    // Check exact-zero override unless already dead.
    commit.entered_techno_death |=
        body.reached_tail && !already_dead && target_health.current() == 0;
    if commit.entered_techno_death {
        commit.fatal_category = category;
    }
    let survivor = body.reached_tail && !already_dead && !commit.entered_techno_death;
    commit.uncloak_after_damage = survivor;
    let hostile = hostile_source(
        alliances,
        interner,
        event,
        target.owner(),
        event.source_house.or(body.source_owner),
    );
    commit.latch_hostile_hit = survivor && hostile;
    commit.smoke_maintenance = survivor.then_some(state);
    commit.synchronous_retaliation = event.damage >= 0 && survivor;
    commit.healing_only = body.packet < 0 && !commit.entered_techno_death;
    if body.packet > 0 {
        commit.positive_postlude = Some((body.packet, survivor, hostile));
    }
    if state == damage::DamageState::Dead {
        commit.postmortem_candidate =
            postmortem_duration_for_event(event, target, rules, interner, state);
        if commit.postmortem_candidate.is_some() {
            commit.positive_postlude = None;
            commit.synchronous_retaliation = false;
            commit.smoke_maintenance = None;
            commit.latch_hostile_hit = false;
        }
    }
    // Start radar combat flash on any damaging or lethal result except
    // delayed-kill postmortem restores.
    if body.reached_tail
        && commit.postmortem_candidate.is_none()
        && matches!(
            state,
            damage::DamageState::Damaged
                | damage::DamageState::Yellow
                | damage::DamageState::Red
                | damage::DamageState::Dead
        )
    {
        target
            .seldom
            .radar_combat_flash
            .start(binary_frame as i32, rules.general.radar_combat_flash_time);
    }
    Some(())
}

/// One receiver's Health commit: Object's body with the world's synchronous
/// calls, then Techno's anger update and its reads of the survivor. An
/// observation-only commit (`execute_world_callbacks` false) takes the same
/// path without those calls, draws or writes outside the target.
pub(super) fn commit_receiver_health(
    event: &EntityDamageEvent,
    caller_damage: &mut ReceiverDamage,
    world: &mut Simulation,
    rules: &RuleSet,
    receiver_outcome: Option<ResolvedReceiveDamage>,
    psychedelic_transition: Option<PsychedelicTransition>,
    effects: &mut FrameEffects<'_>,
    shot: Option<ModuleShot>,
    execute_world_callbacks: bool,
) -> Option<ReceiverHealthCommit> {
    let target_id = event.target_id;
    let receive_outcome = receiver_outcome?.outcome;
    if let Some(value) = receive_outcome.psychedelic_value {
        let commit = commit_psychedelic(
            &mut world.substrate.entities,
            &world.house_alliances,
            &world.interner,
            event,
            value,
            psychedelic_transition,
        );
        if commit.is_some() && execute_world_callbacks {
            let (triggers, interner) = (&world.trigger_runtime, &world.interner);
            let hits = ModuleEvent::hits(triggers, interner, rules, event, shot, value);
            for hit in hits.into_iter().flatten() {
                world.raise_module_event(rules, effects, hit);
            }
        }
        return commit;
    }
    if execute_world_callbacks && receive_outcome.accepted && !receive_outcome.apply_object_damage {
        // An accepted packet of zero: Object's body below never sees it.
        let (triggers, interner) = (&world.trigger_runtime, &world.interner);
        let hits = ModuleEvent::hits(triggers, interner, rules, event, shot, 0);
        for hit in hits.into_iter().flatten() {
            world.raise_module_event(rules, effects, hit);
        }
    }
    let source_owner = live_source_owner(&world.substrate.entities, event);
    let (target, building_entry_frame) = {
        let (target, hot) = world.substrate.entities.get_with_hot(target_id)?;
        let ty = world.interner.object_type(target.type_ref(), rules)?;
        let category = target.category();
        let entry_frame = (category.is_structure()).then(|| {
            crate::sim::building_art::receiver_body_frame(
                target,
                hot.health(),
                hot.mission(),
                ty,
                rules,
                world.object_tech_level(ty),
            )
        });
        let facts = TargetFacts {
            ty,
            owner: target.owner(),
            category,
        };
        (facts, entry_frame)
    };
    let building_no_c4 = target.category.is_structure() && !target.ty.can_c4;
    let calls_possible = execute_world_callbacks
        && (world.trigger_runtime.has_any_module_listener()
            || world.trigger_runtime.module_decides(EVENT_TAKE_DAMAGE)
            || tag_listens(&world.receiver_fixture, &world.trigger_runtime, target_id));
    let facts = HitFacts {
        strength: target.ty.strength,
        condition_red: rules.general.condition_red,
        source_present: event.attacker_id != RAD_NO_ATTACKER,
        ares: rules.ares(),
        npatch_fixes: rules.npatch_fixes(),
        suppress_attacked_tags: rules.phobos()
            && world
                .interner
                .warhead_type(event.warhead_ref, rules)
                .is_some_and(|warhead| warhead.nonprovocative()),
    };
    let mut packet = receive_outcome.hp_delta;
    let mut state = damage::DamageState::Unaffected;
    #[cfg(any(test, feature = "test-support"))]
    let mut reached_exact_zero = false;
    if let Some(mut hit) = ObjectHit::admit(
        world.substrate.entities.health(target_id),
        packet,
        receive_outcome.apply_object_damage,
        building_no_c4,
    ) {
        let culled = execute_world_callbacks
            && hit.packet() > 0
            && ares_culls(
                &world.substrate.entities,
                &world.interner,
                &mut world.scenario_rng,
                rules,
                event,
            );
        if culled {
            hit.cull();
        }
        if execute_world_callbacks && (culled || building_no_c4) {
            caller_damage.write(&mut world.voxel_type_damage, rules, hit.packet());
        }
        let ask = if execute_world_callbacks && hit.packet() > 0 {
            take_damage_ask(
                &world.interner,
                &world.trigger_runtime,
                rules,
                event,
                hit.packet(),
            )
        } else {
            None
        };
        if let Some(ask) = ask
            && let Some(answer) = world.decide(rules, ask).answer
            && let Ok(decided) = i32::try_from(answer)
            && decided != hit.packet()
        {
            hit.decide(decided);
            caller_damage.write(&mut world.voxel_type_damage, rules, decided);
        }
        let entities=&mut world.substrate.entities;
        let mut calls=if entities.regional_storage_enabled() {
            let address=entities.regional_address(target_id).expect("regional receive target owner");
            // Resolve at the actual native HP publication point, after
            // admission/module decisions. A source that has expired is
            // unknown, never guessed from its old region or house.
            let projectile=shot.and_then(|shot|shot.matching_projectile(event.attacker_id,event.warhead_ref));
            entities.with_regional_health(address,event.attacker_id,projectile,|health|
                super::object_health::commit(&mut hit,health,&facts))
                .expect("current native regional receive target")
        } else {
            let health=entities.health_mut(target_id).expect("represented receive target");
            super::object_health::commit(&mut hit,health,&facts)
        };
        packet = hit.packet();
        let damaged = execute_world_callbacks && packet > 0;
        if damaged {
            caller_damage.write(&mut world.voxel_type_damage, rules, packet);
        }
        let heard = execute_world_callbacks
            && (world.trigger_runtime.has_any_module_listener()
                || tag_listens(&world.receiver_fixture, &world.trigger_runtime, target_id));
        if calls.only_for_listeners() && !heard {
            state = calls.unheard(world.substrate.entities.is_object_alive(target_id));
        } else {
            // Wasm module `TakeDamage` (RFC 0001 appendix 4.3): after the
            // Strength write, with the source, the warhead and the damage
            // written; then `FatalDamage` when the write left 0, before Kill
            // and Destroy (which read the live Strength again, 5F5752..579A).
            if damaged && world.trigger_runtime.module_listens(EVENT_TAKE_DAMAGE) {
                let taken = take_damage_event(&world.interner, rules, event, packet);
                world.raise_module_event(rules, effects, taken);
            }
            if execute_world_callbacks {
                let (triggers, interner) = (&world.trigger_runtime, &world.interner);
                let hits = ModuleEvent::hits(triggers, interner, rules, event, shot, packet);
                for hit in hits.into_iter().flatten() {
                    world.raise_module_event(rules, effects, hit);
                }
            }
            if damaged
                && world.trigger_runtime.module_listens(EVENT_FATAL_DAMAGE)
                && world
                    .substrate
                    .entities
                    .health(target_id)
                    .is_some_and(|health| health.current() == 0)
            {
                let fatal = ModuleEvent {
                    kind: EVENT_FATAL_DAMAGE,
                    ..take_damage_event(&world.interner, rules, event, packet)
                };
                world.raise_module_event(rules, effects, fatal);
            }
            while let Some(call) = calls.next(live_object(
                &world.substrate.entities,
                &world.interner,
                rules,
                target_id,
            )) {
                #[cfg(any(test, feature = "test-support"))]
                {
                    reached_exact_zero |= call == HealthCallback::Kill;
                }
                if !execute_world_callbacks {
                    continue;
                }
                let context = UninitContext::new(rules).with_effects(effects);
                match call {
                    // 5F5486: a heal that changed Strength calls vt+148 Flash(7).
                    HealthCallback::Changed => Simulation::flash_object(
                        &world.interner,
                        &world.session,
                        &world.fog,
                        &world.house_alliances,
                        &mut world.substrate,
                        target_id,
                        7,
                    ),
                    HealthCallback::Tag { kind, with_source } => {
                        if super::world_receiver::callbacks_enabled(&world.receiver_fixture) {
                            world.dispatch_object_tag_event(
                                target_id,
                                kind,
                                Some(target_id),
                                with_source.then_some(event.attacker_id),
                                context,
                            );
                        }
                    }
                    HealthCallback::Kill => {
                        world.substrate.begin_receiver_kill_record(target_id);
                        let source = kill_source(&world.substrate.entities, event);
                        // The lethal warhead for a Wasm module `Killed` record.
                        let warhead = module_warhead(&world.interner, rules, event);
                        world.record_the_kill(
                            target_id,
                            source,
                            super::KillCallback::Settled { warhead },
                            context,
                        );
                    }
                    // Both ordinary and delayed death use the same Destroy
                    // here, before Techno's PostMortem branch. It books no
                    // loss: the Kill above already called RecordKill.
                    HealthCallback::Destroy => {
                        Simulation::close_kill_record(&mut world.substrate, target_id);
                        if super::world_receiver::callbacks_enabled(&world.receiver_fixture) {
                            world.detach_all(target_id, true, context);
                        }
                    }
                }
            }
            state = calls.result();
        }
    }
    // While no call could change the target or the attacker, the tail reads
    // them as the hit found them.
    let unchanged = !calls_possible
        && packet > 0
        && !matches!(
            state,
            damage::DamageState::Dead | damage::DamageState::AlreadyDead
        );
    let body = ObjectBody {
        state,
        packet,
        // Read the caller's damage word after health commit and any callbacks.
        final_packet: if execute_world_callbacks {
            caller_damage.read(&world.voxel_type_damage, rules)
        } else if receive_outcome.apply_object_damage {
            packet
        } else {
            receive_outcome.post_object_damage.unwrap_or(packet)
        },
        reached_tail: receive_outcome.reached_survivor_postlude,
        unchanged: unchanged.then_some(target),
        source_owner: if unchanged {
            source_owner
        } else {
            live_source_owner(&world.substrate.entities, event)
        },
    };
    let house_threat_pending = pending_house_threat(
        &world.interner,
        &world.substrate.entities,
        rules,
        target_id,
        &body,
        execute_world_callbacks,
    );
    let mut commit = ReceiverHealthCommit {
        building_entry_frame,
        entered_techno_death: state == damage::DamageState::Dead,
        #[cfg(any(test, feature = "test-support"))]
        reached_exact_zero,
        house_threat_pending,
        object_packet: body.reached_tail.then_some(body.final_packet),
        ..ReceiverHealthCommit::returned(state)
    };
    techno_tail(
        &mut world.substrate.entities,
        &world.house_alliances,
        &world.interner,
        rules,
        event,
        &body,
        world.session.binary_frame(),
        &mut commit,
    )?;
    Some(commit)
}
