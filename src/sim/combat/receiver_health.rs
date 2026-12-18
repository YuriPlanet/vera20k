//! Object health uses short entity borrows around synchronous Tag, Kill and
//! Destroy callbacks. Techno then reads their live consequences before its
//! anger, delay-kill and survivor/death continuations.

use super::receiver_call::ReceiverDamage;
use super::*;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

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
    pub(super) smoke_maintenance: Option<(EntityCategory, damage::DamageState)>,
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

pub(super) struct PendingHouseThreat {
    victim_owner: InternedId,
    source_owner: InternedId,
    delta: i32,
    apply: bool,
}

/// Techno `0x701E68`: apply the deferred immediate House anger update.
pub(super) fn apply_house_threat(
    houses: &mut crate::sim::houses::Houses,
    house_alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &crate::sim::intern::StringInterner,
    session: &crate::sim::scenario_session::ScenarioSession,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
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

/// World access for the one Object5F5390 port. Observation-only callers use
/// the same body without executing the world's callback owners.
struct ReceiverHealthHost<'world, 'input, 'effects> {
    world: &'world mut Simulation,
    event: &'input EntityDamageEvent,
    caller_damage: &'input mut ReceiverDamage,
    rules: &'input RuleSet,
    effects: FrameEffects<'effects>,
    execute_world_callbacks: bool,
    suppress_attacked_tags: bool,
    #[cfg(any(test, feature = "test-support"))]
    reached_exact_zero: bool,
}

impl ReceiverHealthHost<'_, '_, '_> {
    /// A module `TakeDamage` occurrence of `damage` on this receiver: the
    /// source, the warhead and the subject's position.
    fn take_damage_event(&self, damage: i32) -> crate::sim::ext_modules::ModuleEvent {
        use vera20k_wasm_ext_abi::triggers::EVENT_TAKE_DAMAGE;
        let event = self.event;
        let warhead = self
            .rules
            .warhead_index(self.world.interner.resolve(event.warhead_ref))
            .map_or(-1, |index| index as i32);
        crate::sim::ext_modules::ModuleEvent {
            other: if event.attacker_id == RAD_NO_ATTACKER {
                0
            } else {
                event.attacker_id
            },
            value: i64::from(damage),
            id: warhead,
            at_subject: true,
            ..crate::sim::ext_modules::ModuleEvent::new(EVENT_TAKE_DAMAGE, event.target_id)
        }
    }
}

impl super::object_health::ObjectHealthHost for ReceiverHealthHost<'_, '_, '_> {
    fn npatch_fixes(&self) -> bool {
        self.rules.npatch_fixes()
    }
    fn suppress_attacked_tags(&self) -> bool {
        self.suppress_attacked_tags
    }
    fn health(&self) -> Option<super::Health> {
        self.world.substrate.entities.health(self.event.target_id)
    }

    fn health_mut(&mut self) -> Option<&mut super::Health> {
        self.world
            .substrate
            .entities
            .health_mut(self.event.target_id)
    }

    fn is_object_alive(&self) -> bool {
        self.world
            .substrate
            .entities
            .is_object_alive(self.event.target_id)
    }

    fn current_strength(&self) -> Option<i32> {
        let target = self.world.substrate.entities.get(self.event.target_id)?;
        Some(
            self.world
                .interner
                .object_type(target.type_ref(), self.rules)?
                .strength,
        )
    }

    fn write_damage(&mut self, damage: i32) {
        if self.execute_world_callbacks {
            self.caller_damage
                .write(&mut self.world.voxel_type_damage, self.rules, damage);
        }
    }

    /// 10053A10 culls only without ignoreDefenses, with a warhead and an
    /// attacker object; it passes the attacker without a Techno check. An
    /// observation-only commit never draws, and neither does a game without
    /// Ares, which never culls: the switch is asked before the warhead.
    fn culls(&mut self) -> bool {
        let event = self.event;
        if !self.rules.ares()
            || !self.execute_world_callbacks
            || event.receiver_flags.ignore_defenses
            || event.attacker_id == RAD_NO_ATTACKER
        {
            return false;
        }
        let rules = self.rules;
        let Some(warhead) = self.world.interner.warhead_type(event.warhead_ref, rules) else {
            return false;
        };
        let (Some(attacker), Some(victim_health), Some(strength)) = (
            self.world.substrate.entities.get(event.attacker_id),
            self.world.substrate.entities.health(event.target_id),
            self.current_strength(),
        ) else {
            return false;
        };
        let (veterancy, health) = (attacker.veterancy.raw(), victim_health);
        super::object_health::ares_can_cull(
            warhead,
            veterancy,
            health,
            strength,
            rules.general.condition_red,
            rules.general.condition_yellow,
            &mut self.world.scenario_rng,
        )
    }

    /// Wasm module `TakeDamage` decision (RFC 0001 6f): the final damage
    /// before Strength is written; see `sim::ext_modules::decide`.
    fn decide_damage(&mut self, damage: i32) -> i32 {
        use vera20k_wasm_ext_abi::triggers::EVENT_TAKE_DAMAGE;
        if !self.execute_world_callbacks
            || !self.world.trigger_runtime.module_decides(EVENT_TAKE_DAMAGE)
        {
            return damage;
        }
        let event = self.take_damage_event(damage);
        let ask = crate::sim::ext_modules::DecideAsk::new(event, i64::from(damage), |answer| {
            Some(answer.clamp(0, i64::from(i32::MAX)))
        });
        self.world
            .decide(self.rules, ask)
            .answer
            .and_then(|answer| i32::try_from(answer).ok())
            .unwrap_or(damage)
    }

    /// Wasm module `TakeDamage` (RFC 0001 appendix 4.3): after the Strength
    /// write, with the source, the warhead and the damage written; then
    /// `FatalDamage` when the write left 0, before Kill and Destroy (which
    /// read the live Strength again, 5F5752..579A).
    fn committed(&mut self, damage: i32) {
        use vera20k_wasm_ext_abi::triggers::{EVENT_FATAL_DAMAGE, EVENT_TAKE_DAMAGE};
        if !self.execute_world_callbacks {
            return;
        }
        if self.world.trigger_runtime.module_listens(EVENT_TAKE_DAMAGE) {
            let event = self.take_damage_event(damage);
            self.world
                .raise_module_event(self.rules, &mut self.effects, event);
        }
        if self
            .world
            .trigger_runtime
            .module_listens(EVENT_FATAL_DAMAGE)
            && self
                .world
                .substrate
                .entities
                .health(self.event.target_id)
                .is_some_and(|health| health.current() == 0)
        {
            let event = crate::sim::ext_modules::ModuleEvent {
                kind: EVENT_FATAL_DAMAGE,
                ..self.take_damage_event(damage)
            };
            self.world
                .raise_module_event(self.rules, &mut self.effects, event);
        }
    }

    fn has_damage_callbacks(&self) -> bool {
        self.execute_world_callbacks
            && (self.world.trigger_runtime.has_any_module_listener()
                || (super::world_receiver::callbacks_enabled(&self.world.receiver_fixture)
                    && self
                        .world
                        .trigger_runtime
                        .object_tag(self.event.target_id)
                        .is_some()))
    }

    fn invoke(&mut self, callback: super::object_health::HealthCallback) {
        use super::object_health::HealthCallback;
        let id = self.event.target_id;
        let context = UninitContext::new(self.rules).with_effects(&mut self.effects);
        match callback {
            //5F5486: a heal that changed Strength calls vt+148 Flash(7).
            HealthCallback::Changed => {
                if self.execute_world_callbacks {
                    Simulation::flash_object(
                        &self.world.interner,
                        &self.world.session,
                        &self.world.fog,
                        &self.world.house_alliances,
                        &mut self.world.substrate,
                        id,
                        7,
                    );
                }
            }
            HealthCallback::Tag { kind, with_source } => {
                if self.execute_world_callbacks
                    && super::world_receiver::callbacks_enabled(&self.world.receiver_fixture)
                {
                    self.world.dispatch_object_tag_event(
                        id,
                        kind,
                        Some(id),
                        with_source.then_some(self.event.attacker_id),
                        context,
                    );
                }
            }
            HealthCallback::Kill => {
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.reached_exact_zero = true;
                }
                if !self.execute_world_callbacks {
                    return;
                }
                self.world.substrate.begin_receiver_kill_record(id);
                //5F5772..579A: the supplied source-House ABI pointer stays
                //fixed, but comparison against the source Techno's Owner is live.
                let attacker = self.event.attacker_id;
                let live_owner = (attacker != RAD_NO_ATTACKER)
                    .then(|| {
                        self.world
                            .substrate
                            .entities
                            .get(attacker)
                            .map(GameEntity::owner)
                    })
                    .flatten();
                let source = if let Some(house) = self.event.source_house
                    && (attacker == RAD_NO_ATTACKER || live_owner != Some(house))
                {
                    super::KillSource::House(Some(house))
                } else {
                    super::KillSource::Techno((attacker != RAD_NO_ATTACKER).then_some(attacker))
                };
                // The lethal warhead for a Wasm module `Killed` record.
                let warhead = self
                    .rules
                    .warhead_index(self.world.interner.resolve(self.event.warhead_ref))
                    .map_or(-1, |index| index as i32);
                self.world.record_the_kill_by_warhead(
                    id,
                    source,
                    super::KillCallback::Terminal,
                    warhead,
                    context,
                );
            }
            HealthCallback::Destroy => {
                if self.execute_world_callbacks {
                    // Both ordinary and delayed death use the same Destroy
                    // here, before Techno's PostMortem branch. It books no
                    // loss: the Kill above already called RecordKill.
                    Simulation::close_kill_record(&mut self.world.substrate, id);
                    if super::world_receiver::callbacks_enabled(&self.world.receiver_fixture) {
                        self.world.detach_all(id, true, context);
                    }
                }
            }
        }
    }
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

pub(super) fn commit_receiver_health(
    event: &EntityDamageEvent,
    caller_damage: &mut ReceiverDamage,
    world: &mut Simulation,
    rules: &RuleSet,
    receiver_outcome: Option<ResolvedReceiveDamage>,
    psychedelic_transition: Option<PsychedelicTransition>,
    effects: &mut FrameEffects<'_>,
    execute_world_callbacks: bool,
) -> Option<ReceiverHealthCommit> {
    let target_id = event.target_id;
    let attacker_id = event.attacker_id;
    let receive_outcome = receiver_outcome?.outcome;
    let binary_frame = world.session.binary_frame();
    let mut building_entry_frame = None;
    let mut fatal_category = EntityCategory::Unit;
    let live_source_owner = (attacker_id != RAD_NO_ATTACKER)
        .then(|| {
            world
                .substrate
                .entities
                .get(attacker_id)
                .map(GameEntity::owner)
        })
        .flatten();
    let attacker_owner = event.source_house.or(live_source_owner);
    let hostile_source = |target: &GameEntity,
                          source_owner: Option<InternedId>,
                          alliances: &HouseAlliances,
                          interner: &StringInterner| {
        attacker_id != RAD_NO_ATTACKER
            && source_owner.is_some_and(|source_owner| {
                !alliances.is_allied(interner, target.owner(), source_owner)
            })
    };
    if let Some(value) = receive_outcome.psychedelic_value {
        //701D71..701DBA returns before Object and Techno's own tail.
        //The caller owns team removal before, then target-clear/Hunt after.
        //Phobos' 0x701D6B hook writes the combined timer; `activates` is
        //false for a <=0 result, which skips 0x701D71..0x701DB9.
        let transition = psychedelic_transition.unwrap_or(PsychedelicTransition {
            duration: value,
            activates: true,
        });
        let target = world.substrate.entities.get_mut(target_id)?;
        target
            .berserk_mut()
            .apply_psychedelic(transition.duration, transition.activates);
        return Some(ReceiverHealthCommit {
            building_entry_frame,
            state: damage::DamageState::Damaged,
            entered_techno_death: false,
            #[cfg(any(test, feature = "test-support"))]
            reached_exact_zero: false,
            postmortem_candidate: None,
            fatal_category,
            positive_postlude: Some((
                value,
                true,
                hostile_source(
                    target,
                    attacker_owner,
                    &world.house_alliances,
                    &world.interner,
                ),
            )),
            synchronous_retaliation: false,
            smoke_maintenance: None,
            healing_only: false,
            latch_hostile_hit: false,
            uncloak_after_damage: false,
            house_threat_pending: None,
            psychedelic: true,
            object_packet: None,
        });
    }
    let (initial_ty, initial_victim_owner, initial_category, building_no_c4) = {
        let (target, hot) = world.substrate.entities.get_with_hot(target_id)?;
        let ty = world.interner.object_type(target.type_ref(), rules)?;
        let category = target.category();
        if category == EntityCategory::Structure {
            building_entry_frame = Some(crate::sim::building_art::receiver_body_frame(
                target,
                hot.health(),
                hot.mission(),
                ty,
                rules,
                world.object_tech_level(ty),
            ));
        }
        (
            ty,
            target.owner(),
            category,
            category == EntityCategory::Structure && !ty.can_c4,
        )
    };
    let strength = initial_ty.strength;
    let mut packet = receive_outcome.hp_delta;
    let has_listener = world.trigger_runtime.has_any_module_listener();
    let object_tag = super::world_receiver::callbacks_enabled(&world.receiver_fixture)
        && world.trigger_runtime.object_tag(target_id).is_some();
    let callbacks_possible = execute_world_callbacks
        && (has_listener
            || world
                .trigger_runtime
                .module_decides(vera20k_wasm_ext_abi::triggers::EVENT_TAKE_DAMAGE)
            || object_tag);
    let suppress_attacked_tags = rules.phobos()
        && world
            .interner
            .warhead_type(event.warhead_ref, rules)
            .is_some_and(|warhead| warhead.nonprovocative());
    let mut host = ReceiverHealthHost {
        world: &mut *world,
        event,
        caller_damage: &mut *caller_damage,
        rules,
        effects: effects.reborrow(),
        execute_world_callbacks,
        suppress_attacked_tags,
        #[cfg(any(test, feature = "test-support"))]
        reached_exact_zero: false,
    };
    let state = super::object_health::commit(
        &mut host,
        &mut packet,
        strength,
        receive_outcome.apply_object_damage,
        building_no_c4,
        rules.general.condition_red,
        attacker_id != RAD_NO_ATTACKER,
        rules.ares(),
    );
    #[cfg(any(test, feature = "test-support"))]
    let reached_exact_zero = host.reached_exact_zero;
    let world_unchanged = !callbacks_possible
        && packet > 0
        && !matches!(
            state,
            damage::DamageState::Dead | damage::DamageState::AlreadyDead
        );
    // Read the caller's damage word after health commit and any callbacks.
    let final_packet = if execute_world_callbacks {
        caller_damage.read(&world.voxel_type_damage, rules)
    } else if receive_outcome.apply_object_damage {
        packet
    } else {
        receive_outcome.post_object_damage.unwrap_or(packet)
    };
    let reached_survivor_postlude = receive_outcome.reached_survivor_postlude;
    let live_source_owner = if world_unchanged {
        live_source_owner
    } else {
        (attacker_id != RAD_NO_ATTACKER)
            .then(|| {
                world
                    .substrate
                    .entities
                    .get(attacker_id)
                    .map(GameEntity::owner)
            })
            .flatten()
    };
    let attacker_owner = event.source_house.or(live_source_owner);
    // Capture the immediate live-owner House anger update; the caller applies
    // it at Techno `0x701E68`, after DamageText `0x701DFF` and Phobos reflect
    // `0x701E18`.
    let house_threat_pending =
        if reached_survivor_postlude && let Some(source_owner) = live_source_owner {
            let resolved = if world_unchanged {
                Some((initial_victim_owner, initial_ty))
            } else {
                world.substrate.entities.get(target_id).and_then(|target| {
                    let ty = world.interner.object_type(target.type_ref(), rules)?;
                    Some((target.owner(), ty))
                })
            };
            resolved.map(|(victim_owner, ty)| PendingHouseThreat {
                victim_owner,
                source_owner,
                delta: receiver_anger_delta(final_packet, ty.strength, rules.type_cost(ty)),
                apply: execute_world_callbacks,
            })
        } else {
            None
        };
    let mut entered_techno_death = state == damage::DamageState::Dead;
    let mut postmortem_candidate = None;
    let mut positive_postlude = None;
    let mut synchronous_retaliation = false;
    let mut smoke_maintenance = None;
    let mut healing_only = false;
    let mut latch_hostile_hit = false;
    let mut uncloak_after_damage = false;
    if let Some((target, target_health)) = world.substrate.entities.get_mut_with_health(target_id) {
        let ty = if world_unchanged {
            initial_ty
        } else {
            world.interner.object_type(target.type_ref(), rules)?
        };
        let category = if world_unchanged {
            initial_category
        } else {
            target.category()
        };
        let already_dead = state == damage::DamageState::AlreadyDead;
        // Reset disguise reveal before the live exact-zero override.
        if reached_survivor_postlude
            && matches!(
                state,
                damage::DamageState::Damaged
                    | damage::DamageState::Yellow
                    | damage::DamageState::Red
            )
            && ty.can_disguise
            && !ty.perma_disguise
        {
            target.disguise_mut(binary_frame).receive_damage_reveal(
                binary_frame,
                final_packet,
                category,
            );
        }
        // Check exact-zero override unless already dead.
        entered_techno_death |=
            reached_survivor_postlude && !already_dead && target_health.current() == 0;
        if entered_techno_death {
            fatal_category = category;
        }
        let survivor = reached_survivor_postlude && !already_dead && !entered_techno_death;
        uncloak_after_damage = survivor;
        let hostile = hostile_source(
            target,
            attacker_owner,
            &world.house_alliances,
            &world.interner,
        );
        latch_hostile_hit = survivor && hostile;
        smoke_maintenance = survivor.then_some((category, state));
        synchronous_retaliation = event.damage >= 0 && survivor;
        healing_only = packet < 0 && !entered_techno_death;
        if packet > 0 {
            positive_postlude = Some((packet, survivor, hostile));
        }
        if state == damage::DamageState::Dead {
            postmortem_candidate =
                postmortem_duration_for_event(event, target, rules, &world.interner, state);
            if postmortem_candidate.is_some() {
                positive_postlude = None;
                synchronous_retaliation = false;
                smoke_maintenance = None;
                latch_hostile_hit = false;
            }
        }
        // Start radar combat flash on any damaging or lethal result except
        // delayed-kill postmortem restores.
        if reached_survivor_postlude
            && postmortem_candidate.is_none()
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
    }
    Some(ReceiverHealthCommit {
        building_entry_frame,
        state,
        entered_techno_death,
        #[cfg(any(test, feature = "test-support"))]
        reached_exact_zero,
        postmortem_candidate,
        fatal_category,
        positive_postlude,
        synchronous_retaliation,
        smoke_maintenance,
        healing_only,
        latch_hostile_hit,
        uncloak_after_damage,
        house_threat_pending,
        psychedelic: false,
        object_packet: reached_survivor_postlude.then_some(final_packet),
    })
}

/// Accepted Psychedelic-warhead state owned by TechnoClass: the berserk byte
/// (`Techno+0x298`) and its time, the signed dword at `+0x29C`. The receiver's
/// Psychedelic arm starts it ([`Self::start`]) and `TechnoClass::AI_Update`
/// counts it down ([`Self::count_down`]).
///
#[cfg(test)]
pub use vera20k_sim_world::sim::combat::BerserkState;
