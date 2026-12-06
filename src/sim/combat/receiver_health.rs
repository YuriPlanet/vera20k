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
    pub(super) house_threat_delta: Option<i32>,
    /// The Psychedelic arm returned result 1 (`0x00701DBA`) before
    /// TechnoClass's own tail: only the Foot, Infantry and Unit receivers'
    /// tails follow, and they read the result, not `*damage`.
    pub(super) psychedelic: bool,
    /// `*pDamage` after Object's body (`0x00701DF8`), when Techno reached it:
    /// what Phobos' `0x701E18` hook reflects and counts.
    #[cfg(feature = "phobos")]
    pub(super) object_packet: Option<i32>,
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
    #[cfg(any(test, feature = "test-support"))]
    reached_exact_zero: bool,
}

impl ReceiverHealthHost<'_, '_, '_> {
    /// A module `TakeDamage` occurrence of `damage` on this receiver: the
    /// source, the warhead and the subject's position.
    fn take_damage_event(&self, damage: i32) -> crate::sim::ext_modules::ModuleEvent {
        use vera20k_wasm_ext::triggers::EVENT_TAKE_DAMAGE;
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
    fn object(&self) -> Option<&GameEntity> {
        self.world.substrate.entities.get(self.event.target_id)
    }

    fn object_mut(&mut self) -> Option<&mut GameEntity> {
        self.world.substrate.entities.get_mut(self.event.target_id)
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
        let (Some(attacker), Some(victim), Some(strength)) = (
            self.world.substrate.entities.get(event.attacker_id),
            self.world.substrate.entities.get(event.target_id),
            self.current_strength(),
        ) else {
            return false;
        };
        let (veterancy, health) = (attacker.veterancy.raw(), victim.health);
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
        use vera20k_wasm_ext::triggers::EVENT_TAKE_DAMAGE;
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
        use vera20k_wasm_ext::triggers::{EVENT_FATAL_DAMAGE, EVENT_TAKE_DAMAGE};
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
                .get(self.event.target_id)
                .is_some_and(|target| target.health.current() == 0)
        {
            let event = crate::sim::ext_modules::ModuleEvent {
                kind: EVENT_FATAL_DAMAGE,
                ..self.take_damage_event(damage)
            };
            self.world
                .raise_module_event(self.rules, &mut self.effects, event);
        }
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

pub(super) fn commit_receiver_health(
    event: &EntityDamageEvent,
    caller_damage: &mut ReceiverDamage,
    world: &mut Simulation,
    rules: &RuleSet,
    receiver_outcome: Option<ResolvedReceiveDamage>,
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
        let target = world.substrate.entities.get_mut(target_id)?;
        target.berserk.start(value);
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
            house_threat_delta: None,
            psychedelic: true,
            #[cfg(feature = "phobos")]
            object_packet: None,
        });
    }
    let (strength, building_no_c4) = {
        let target = world.substrate.entities.get(target_id)?;
        let ty = world.interner.object_type(target.type_ref(), rules)?;
        if target.category() == EntityCategory::Structure {
            building_entry_frame = Some(crate::sim::building_art::receiver_body_frame(
                target,
                ty,
                rules,
                world.object_tech_level(ty),
            ));
        }
        (
            ty.strength,
            target.category() == EntityCategory::Structure && !ty.can_c4,
        )
    };
    let mut packet = receive_outcome.hp_delta;
    let mut host = ReceiverHealthHost {
        world: &mut *world,
        event,
        caller_damage: &mut *caller_damage,
        rules,
        effects: effects.reborrow(),
        execute_world_callbacks,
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
    // Techno701DF8 reads the caller's word after Object and its callbacks.
    let final_packet = if execute_world_callbacks {
        caller_damage.read(&world.voxel_type_damage, rules)
    } else if receive_outcome.apply_object_damage {
        packet
    } else {
        receive_outcome.post_object_damage.unwrap_or(packet)
    };
    let reached_survivor_postlude = receive_outcome.reached_survivor_postlude;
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
    //Steam gamemd: Object701DF8 returns before701E12/701E32's live Type
    //reads,701E23/701E61's live Owners and701E68's immediate anger update.
    //This precedes result5/PostMortem exits, feedback sounds and Uncloak.
    //Control-flow evidence: original701DF8..701E71; arithmetic retains the
    //existing receiver_anger_delta/House owner and its native comparisons.
    let house_threat_delta = if reached_survivor_postlude
        && let Some(source_owner) = live_source_owner
        && let Some(target) = world.substrate.entities.get(target_id)
        && let Some(ty) = world.interner.object_type(target.type_ref(), rules)
    {
        let victim_owner = target.owner();
        let delta = receiver_anger_delta(final_packet, ty.strength, rules.type_cost(ty));
        if execute_world_callbacks {
            update_anger_nodes(
                &mut world.houses,
                &world.house_alliances,
                &world.interner,
                victim_owner,
                source_owner,
                delta,
                world.session.rule_policy(),
                rules.ares_form(),
                crate::sim::house_strategy::NearestEnemy::of(
                    rules,
                    world.map.resolved_terrain.as_ref(),
                ),
            );
        }
        Some(delta)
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
    if let Some(target) = world.substrate.entities.get_mut(target_id) {
        let ty = world.interner.object_type(target.type_ref(), rules)?;
        let already_dead = state == damage::DamageState::AlreadyDead;
        //701FCB..70202E resets disguise reveal before the live exact-zero
        //override. Dead/AlreadyDead never take this survivor-only arm.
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
            let category = target.category();
            target.disguise_mut(binary_frame).receive_damage_reveal(
                binary_frame,
                final_packet,
                category,
            );
        }
        //Object5's early return skips Techno70202E's independent HP override.
        entered_techno_death |=
            reached_survivor_postlude && !already_dead && target.health.current() == 0;
        if entered_techno_death {
            fatal_category = target.category();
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
        smoke_maintenance = survivor.then_some((target.category(), state));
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
        // `0x00701E6D..0x00701FC8`: any result but 0 (Unaffected) or 5
        // (AlreadyDead, which returned) starts the radar combat flash, a
        // death included, except the delay-kill death arm, which returns 5
        // first (`0x00701ED0..0x00701F7D`).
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
        house_threat_delta,
        psychedelic: false,
        #[cfg(feature = "phobos")]
        object_packet: reached_survivor_postlude.then_some(final_packet),
    })
}

/// Accepted Psychedelic-warhead state owned by TechnoClass: the berserk byte
/// (`Techno+0x298`) and its time, the signed dword at `+0x29C`. The receiver's
/// Psychedelic arm starts it ([`Self::start`]) and `TechnoClass::AI_Update`
/// counts it down ([`Self::count_down`]).
///
/// The time is the exact distance-zero damage kernel result, so it
/// deliberately remains signed rather than becoming a Rust duration type.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BerserkState {
    active: bool,
    timer: i32,
}

impl BerserkState {
    /// The object is berserk.
    pub const fn is_active(self) -> bool {
        self.active
    }

    /// The time left. The Psychedelic arm and the countdown use the field;
    /// tests read it through this.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn timer(self) -> i32 {
        self.timer
    }

    /// A fixture's state.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn for_test(active: bool, timer: i32) -> Self {
        Self { active, timer }
    }

    /// Install a fixture's byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_active_for_test(&mut self, active: bool) {
        self.active = active;
    }

    /// Install a fixture's time.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_timer_for_test(&mut self, timer: i32) {
        self.timer = timer;
    }

    /// The Psychedelic arm's writes (`0x00701D6B..0x00701D7D`): the time,
    /// then the flag. Answers whether this hit turned the object berserk; a
    /// berserk object only has its time refreshed.
    pub fn start(&mut self, time: i32) -> bool {
        self.timer = time;
        !std::mem::replace(&mut self.active, true)
    }

    /// `TechnoClass::AI_Update`'s countdown (`0x006F9F0D..0x006F9F31`): a
    /// berserk object's time drops by one each frame. At zero or below the
    /// flag and the time clear, and the answer is true.
    pub fn count_down(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.timer = self.timer.wrapping_sub(1);
        if self.timer > 0 {
            return false;
        }
        *self = Self::default();
        true
    }
}

