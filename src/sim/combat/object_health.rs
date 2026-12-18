//! The object's health (`ObjectClass+0x6C`) and Object5F5390's signed HP
//! commit. Damage preparation never predicts this result.
//! Original-byte comparisons: tools/spatial_oracle/object_health (718 rows).
use super::damage::DamageState;
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

pub use vera20k_sim_world::sim::combat::health_state::{Health, health_category};

/// WarheadTypeExt::CanCull (installed Ares 10052590), shared by the Object
/// receiver (10053A10, hook 0x5F5456) and the squid grapple (10053AC0, hook
/// 0x629BC0). `Culling=` (+0x174) first; the attacker's veterancy float
/// (+0x150, `< 1.0` Rookie, `< 2.0` Veteran, else Elite) selects
/// `Culling.%sBelowHealth`/`%sChance`. A positive BelowHealth is the highest
/// health percentage (`ftol(Health / Strength * 100.0)`) that culls; zero or
/// `-N` needs GetHealthStatus (5F5DD0: Red 0, Yellow 1, Green 2) `<= N`
/// unsigned. A negative chance always culls; otherwise one
/// `Scenario.Random.RandomRanged(0, 99) < chance` draw decides.
pub(crate) fn ares_can_cull(
    warhead: &crate::rules::warhead_type::WarheadType,
    attacker_veterancy: crate::util::native_x87::NativeF32Bits,
    victim: Health,
    victim_strength: i32,
    condition_red: f64,
    condition_yellow: f64,
    scenario_rng: &mut crate::sim::rng::SimRng,
) -> bool {
    let Some(combat) = warhead.ares_combat().filter(|_| warhead.culling) else {
        return false;
    };
    let veterancy = f32::from_bits(attacker_veterancy.bits());
    let rank = if !(veterancy < 2.0) {
        2
    } else if veterancy < 1.0 {
        0
    } else {
        1
    };
    let (below_health, chance) = combat.culling(rank);
    if below_health > 0 {
        let percent = X87::ftol_i32_low_masked(X87::mul(
            victim.ratio(victim_strength),
            X87::load_f64(NativeF64Bits::from_bits(100.0_f64.to_bits())),
        ));
        if percent > below_health {
            return false;
        }
    } else {
        let status = health_category(
            victim.current(),
            victim_strength,
            condition_red,
            condition_yellow,
        );
        if u32::from(status) > below_health.wrapping_neg() as u32 {
            return false;
        }
    }
    chance < 0 || scenario_rng.next_range_i32_inclusive(0, 99) < chance
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HealthCallback {
    Changed,
    Tag { kind: i32, with_source: bool },
    Kill,
    Destroy,
}

/// The values Object5F5390 takes with the packet and holds for the whole hit.
#[derive(Debug, Clone, Copy)]
pub(super) struct HitFacts {
    /// The type's Strength when the hit arrives. The first-damage test reads
    /// the live one ([`LiveObject::strength`]).
    pub(super) strength: i32,
    pub(super) condition_red: f64,
    /// The call carries an attacker object.
    pub(super) source_present: bool,
    pub(super) ares: bool,
    /// [`RuleSet::npatch_fixes`](crate::rules::ruleset::RuleSet::npatch_fixes).
    pub(super) npatch_fixes: bool,
    /// Phobos `WarheadTypeExt::Nonprovocative` (hook `0x5F57CF`): skip the
    /// attacked trigger events while keeping Kill, Destroy and every other
    /// damage callback.
    pub(super) suppress_attacked_tags: bool,
}

/// The struck object as it stands now. Every synchronous callback can change
/// its HP, Type or Alive, so [`HitCalls::next`] takes a fresh one each time.
#[derive(Debug, Clone, Copy)]
pub(super) struct LiveObject {
    pub(super) health: Option<i32>,
    pub(super) alive: bool,
    pub(super) strength: Option<i32>,
}

/// A packet the object admitted, before its Health write. Between
/// [`Self::admit`] and [`commit`] the receiver asks what may replace it: the
/// Ares cull, then a Wasm module's `TakeDamage` decision.
#[derive(Debug)]
pub(super) struct ObjectHit {
    previous: i32,
    packet: i32,
}

impl ObjectHit {
    /// `None` returns 0 (Unaffected) with the packet as it came: an object
    /// already at 0 Health or below, or a packet the receiver refused.
    pub(super) fn admit(
        health: Option<Health>,
        packet: i32,
        admitted: bool,
        building_no_c4: bool,
    ) -> Option<Self> {
        let previous = health?.current();
        if previous <= 0 || !admitted {
            return None;
        }
        let packet = if building_no_c4 {
            packet.max(1)
        } else {
            packet
        };
        Some(Self { previous, packet })
    }

    /// `*pDamage` as the hit stands.
    pub(super) fn packet(&self) -> i32 {
        self.packet
    }

    /// Ares hook 0x5F5456 (10053A10), after the building minimum and before
    /// the dispatch on the packet: a culled object takes its full Health.
    pub(super) fn cull(&mut self) {
        self.packet = self.previous;
    }

    /// VERA: a Wasm module's `TakeDamage` decision, after the cull and before
    /// the sign dispatch (5F546A); see `sim::ext_modules::decide`.
    pub(super) fn decide(&mut self, packet: i32) {
        self.packet = packet;
    }
}

/// Object5F5390's Health write (Steam gamemd): the packet's zero and sign
/// tests, its cap at the Health left and the Yellow and Red thresholds. The
/// calls that follow the write are the answer's; a packet of 0 writes and
/// calls nothing.
pub(super) fn commit(hit: &mut ObjectHit, health: &mut Health, facts: &HitFacts) -> HitCalls {
    let (previous, strength) = (hit.previous, facts.strength);
    let mut calls = HitCalls {
        previous,
        post: previous,
        facts: *facts,
        result: DamageState::Unaffected,
        stage: HitStage::Done,
    };
    if hit.packet == 0 {
        return calls;
    }
    if hit.packet < 0 {
        // 5F546A..5495: the intermediate write precedes the signed cap;
        // changed callback receives the capped value, and cannot change return0.
        calls.post = previous.wrapping_sub(hit.packet).min(strength);
        health.set(calls.post);
        if calls.post != previous {
            calls.stage = HitStage::Healed;
        }
        return calls;
    }
    hit.packet = hit.packet.min(previous);
    let post = previous.wrapping_sub(hit.packet);
    calls.result = DamageState::Damaged;
    let yellow = strength >> 1;
    // NPatch (NPExt bug-fix changelog item 65, issue #2968): native
    // Object5F5390 answers Yellow only for `yellow <= previous && post <
    // yellow`, so a hit landing exactly on `strength >> 1` classifies as
    // merely Damaged and the BuildingClass receiver's result table
    // (`0x00442476`, requested through `0x00442706`) never reaches its
    // damaged-building arm. Under npatch the exact boundary is on the yellow
    // side of both compares, so that hit crosses and the next one does not.
    let yellow_crossed = if facts.npatch_fixes {
        yellow < previous && post <= yellow
    } else {
        yellow <= previous && post < yellow
    };
    if yellow_crossed {
        calls.result = DamageState::Yellow;
    }
    let red = X87::mul(
        X87::load_i32(strength),
        X87::load_f64(NativeF64Bits::from_bits(facts.condition_red.to_bits())),
    );
    if X87::compare(red, X87::load_i32(previous)) == MaskedX87Ordering::Less
        && X87::compare(X87::load_i32(post), red) == MaskedX87Ordering::Less
    {
        calls.result = DamageState::Red;
    }
    health.set(post);
    calls.post = post;
    calls.stage = HitStage::YellowCombat;
    calls
}

/// Where a hit stands in Object5F5390's calls, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum HitStage {
    /// A heal that changed Health; nothing follows its one call.
    Healed,
    YellowCombat,
    Yellow,
    RedCombat,
    Red,
    FirstCombat,
    FirstAttacked,
    FirstAttackedBySource,
    Kill,
    Destroy,
    Attacked,
    AttackedBySource,
    AttackedByHouse,
    AttackedByAnybody,
    Done,
}

/// The calls that follow a hit's Health write: a heal's flash, or the
/// threshold and first-damage Tags, Kill and Destroy, then the attacked Tags.
/// Each runs synchronously in the receiver, which asks [`Self::next`] for the
/// next one with the object as the last left it, then [`Self::result`].
/// Executed bodies and callback mutations: tag_lifecycle --damage-events.
/// No own RNG, timers or detach; the calls retain those effects.
#[derive(Debug)]
pub(super) struct HitCalls {
    previous: i32,
    post: i32,
    facts: HitFacts,
    result: DamageState,
    stage: HitStage,
}

impl HitCalls {
    /// Only Tags and modules hear of this hit: damage that left Health above
    /// 0. Kill, Destroy and a heal's flash run for every object.
    pub(super) fn only_for_listeners(&self) -> bool {
        self.stage == HitStage::YellowCombat && self.post > 0
    }

    /// The result of a hit [only listeners hear of](Self::only_for_listeners)
    /// when there is none: no call does anything, which leaves one Alive gate
    /// of them all.
    pub(super) fn unheard(self, alive: bool) -> DamageState {
        if alive {
            self.result
        } else {
            DamageState::AlreadyDead
        }
    }

    /// The hit's result, once [`Self::next`] has answered `None`.
    pub(super) fn result(&self) -> DamageState {
        debug_assert_eq!(self.stage, HitStage::Done);
        self.result
    }

    /// The next call of the hit on the object as it is `live`.
    pub(super) fn next(&mut self, live: LiveObject) -> Option<HealthCallback> {
        use HitStage as Stage;
        let source = self.facts.source_present;
        let tag = |kind, with_source| HealthCallback::Tag { kind, with_source };
        loop {
            // 5F55F5..5643: Yellow's combat visit comes before the first
            // Alive gate, and 5F579F..57AF always invokes Destroy after Kill,
            // even if that callback changed HP or Alive. A gate before Kill
            // returns 5, a later one the local result.
            let ungated = matches!(
                self.stage,
                Stage::Healed | Stage::YellowCombat | Stage::Destroy
            );
            if !live.alive && !ungated {
                if self.stage <= Stage::Kill {
                    self.result = DamageState::AlreadyDead;
                }
                self.stage = Stage::Done;
            }
            let (next, call) = match self.stage {
                Stage::Healed => (Stage::Done, Some(HealthCallback::Changed)),
                Stage::YellowCombat if self.result != DamageState::Yellow => {
                    (Stage::RedCombat, None)
                }
                Stage::YellowCombat => (Stage::Yellow, source.then(|| tag(39, false))),
                Stage::Yellow => (Stage::RedCombat, Some(tag(42, false))),
                Stage::RedCombat if self.result != DamageState::Red => (Stage::FirstCombat, None),
                Stage::RedCombat => (Stage::Red, source.then(|| tag(40, false))),
                Stage::Red => (Stage::FirstCombat, Some(tag(43, false))),
                // 5F56AD..573F reads live HP/Type once before the
                // first-damage group. 41(NULL) and 41(attacker) are distinct
                // original calls, not duplicates to collapse. A source
                // pointer, rather than hostility, gates combat kinds.
                Stage::FirstCombat
                    if live.health.is_none_or(|health| health == self.previous)
                        || live.strength != Some(self.previous) =>
                {
                    (Stage::Kill, None)
                }
                Stage::FirstCombat => (Stage::FirstAttacked, source.then(|| tag(38, false))),
                Stage::FirstAttacked => (Stage::FirstAttackedBySource, Some(tag(41, false))),
                Stage::FirstAttackedBySource => (Stage::Kill, source.then(|| tag(41, true))),
                // 5F5752 retains the pre-Tag HP snapshot, then 575A re-reads
                // live HP. A positive snapshot killed by a Tag returns 5
                // without another Kill.
                Stage::Kill if self.post > 0 && live.health.is_none_or(|health| health <= 0) => {
                    self.result = DamageState::AlreadyDead;
                    (Stage::Done, None)
                }
                Stage::Kill if live.health == Some(0) => {
                    self.result = DamageState::Dead;
                    (Stage::Destroy, Some(HealthCallback::Kill))
                }
                Stage::Kill => (Stage::Attacked, None),
                Stage::Destroy => (Stage::Attacked, Some(HealthCallback::Destroy)),
                // Ares 3.0 ObjectClass_ReceiveDamage_Trigger (100505A0, hook
                // 0x5F57B5) raises 6 and 44 also without an attacker, then 84
                // and 83 (attacked or destroyed by House / by anybody) on
                // every hit the object survives so far, each only while it is
                // still alive. Phobos Nonprovocative (hook 0x5F57CF)
                // suppresses these attacked trigger events as one block while
                // keeping Kill/Destroy and the unrelated damage tags above.
                Stage::Attacked if self.facts.suppress_attacked_tags => (Stage::Done, None),
                Stage::Attacked
                    if self.result == DamageState::Dead || !(self.facts.ares || source) =>
                {
                    (Stage::AttackedByHouse, None)
                }
                Stage::Attacked => (Stage::AttackedBySource, Some(tag(6, true))),
                Stage::AttackedBySource => (Stage::AttackedByHouse, Some(tag(44, true))),
                Stage::AttackedByHouse if !self.facts.ares => (Stage::Done, None),
                Stage::AttackedByHouse => (Stage::AttackedByAnybody, Some(tag(84, true))),
                Stage::AttackedByAnybody => (Stage::Done, Some(tag(83, true))),
                Stage::Done => return None,
            };
            self.stage = next;
            if call.is_some() {
                return call;
            }
        }
    }
}

impl crate::sim::world::Simulation {
    /// A Wasm module's `Health` write: object `id`'s health with no kill
    /// credit or damage events, as the heal cheat sets it, clamped to its
    /// type's Strength; a building's house refreshes its power. It neither
    /// kills nor revives: a value of 0 or less, or a dying object, is
    /// `Refused` (killing without credit needs the death owner's own path),
    /// and a dead one is `Gone`.
    pub fn set_object_health(
        &mut self,
        id: u64,
        value: i64,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> vera20k_wasm_ext_abi::Status {
        use vera20k_wasm_ext_abi::Status;
        let Some((entity, core)) = self.substrate.entities.get_with_core(id) else {
            return Status::Gone;
        };
        let status = core.status();
        let Some(strength) = crate::sim::world::entity_object_type(&self.interner, entity, rules)
            .map(|object| object.strength)
        else {
            return Status::Refused;
        };
        if !status.is_object_alive() {
            return Status::Gone;
        }
        if value <= 0 || status.is_dying() || !core.is_alive() {
            return Status::Refused;
        }
        let health = i32::try_from(value)
            .unwrap_or(i32::MAX)
            .min(strength.max(1));
        let Some((entity, entity_health)) = self.substrate.entities.get_mut_with_health(id) else {
            return Status::Gone;
        };
        entity_health.set(health);
        if entity.category() == crate::map::entities::EntityCategory::Structure {
            let owner = entity.owner();
            Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, true);
        }
        Status::Ok
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "object_health_tests.rs"]
mod tests;
