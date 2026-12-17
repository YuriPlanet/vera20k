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

/// Short object borrows let the same Object5F5390 body invoke synchronous world
/// callbacks. The host owns access, not a second health or event algorithm.
pub(super) trait ObjectHealthHost {
    /// [`RuleSet::npatch_fixes`](crate::rules::ruleset::RuleSet::npatch_fixes);
    /// the observation-only harness keeps stock.
    fn npatch_fixes(&self) -> bool {
        false
    }
    fn health(&self) -> Option<Health>;
    fn health_mut(&mut self) -> Option<&mut Health>;
    fn is_object_alive(&self) -> bool;
    fn current_strength(&self) -> Option<i32>;
    fn write_damage(&mut self, _damage: i32) {}
    /// Ares ObjectClass_ReceiveDamage_Culling (10053A10): whether a positive
    /// packet culls the object (CanCull 10052590, which may draw).
    fn culls(&mut self) -> bool {
        false
    }
    /// VERA: the positive `damage` just written to Strength, before the
    /// stock damage events. Wasm module `TakeDamage` triggers (RFC 0001
    /// appendix 4.3) are raised here; gamemd has no such call.
    fn committed(&mut self, _damage: i32) {}
    /// VERA: the final positive `damage` before Strength is written; a Wasm
    /// module `TakeDamage` decision (RFC 0001 6f) may replace it. gamemd has
    /// no such call.
    fn decide_damage(&mut self, damage: i32) -> i32 {
        damage
    }
    /// Whether non-lethal damage can trigger any tag or extension-module
    /// callback. When false, positive non-lethal hits write health and verify
    /// survival once without running empty callback passes.
    fn has_damage_callbacks(&self) -> bool {
        true
    }
    /// Phobos `WarheadTypeExt::Nonprovocative` (hook `0x5F57CF`): skip the
    /// attacked trigger events while keeping Kill, Destroy and every other
    /// damage callback.
    fn suppress_attacked_tags(&self) -> bool {
        false
    }
    fn invoke(&mut self, callback: HealthCallback);
}

/// Object5F5390, Steam gamemd: the threshold/first-damage Tags precede Kill
/// and Destroy; every synchronous return can change HP, Type, Alive or Tag.
/// Executed bodies and callback mutations: tag_lifecycle --damage-events.
/// No own RNG, timers or detach; the invoked owners retain those effects.
pub(super) fn commit(
    host: &mut impl ObjectHealthHost,
    packet: &mut i32,
    strength: i32,
    admitted: bool,
    building_no_c4: bool,
    condition_red: f64,
    source_present: bool,
    ares: bool,
) -> DamageState {
    let Some(previous) = host.health().map(Health::current) else {
        return DamageState::Unaffected;
    };
    if previous <= 0 || !admitted {
        return DamageState::Unaffected;
    }
    if building_no_c4 {
        *packet = (*packet).max(1);
        host.write_damage(*packet);
    }
    // Ares hook 0x5F5456 (10053A10), after the building minimum and before
    // the dispatch on the packet: a culled object takes its full Health.
    if *packet > 0 && host.culls() {
        *packet = previous;
        host.write_damage(*packet);
    }
    // VERA: Wasm module `TakeDamage` decision, after the cull and before
    // the sign dispatch (5F546A); see `sim::ext_modules::decide`.
    if *packet > 0 {
        let decided = host.decide_damage(*packet);
        if decided != *packet {
            *packet = decided;
            host.write_damage(*packet);
        }
    }
    if *packet == 0 {
        return DamageState::Unaffected;
    }
    if *packet < 0 {
        // 5F546A..5495: the intermediate write precedes the signed cap;
        // changed callback receives the capped value, and cannot change return0.
        let changed = {
            let health = host.health_mut().expect("represented receive target");
            let updated = previous.wrapping_sub(*packet).min(strength);
            health.set(updated);
            health.current() != previous
        };
        if changed {
            host.invoke(HealthCallback::Changed);
        }
        return DamageState::Unaffected;
    }
    *packet = (*packet).min(previous);
    host.write_damage(*packet);
    let post = previous.wrapping_sub(*packet);
    let mut result = DamageState::Damaged;
    let yellow = strength >> 1;
    // NPatch (NPExt bug-fix changelog item 65, issue #2968): native
    // Object5F5390 answers Yellow only for `yellow <= previous && post <
    // yellow`, so a hit landing exactly on `strength >> 1` classifies as
    // merely Damaged and the BuildingClass receiver's result table
    // (`0x00442476`, requested through `0x00442706`) never reaches its
    // damaged-building arm. Under npatch the exact boundary is on the yellow
    // side of both compares, so that hit crosses and the next one does not.
    let yellow_crossed = if host.npatch_fixes() {
        yellow < previous && post <= yellow
    } else {
        yellow <= previous && post < yellow
    };
    if yellow_crossed {
        result = DamageState::Yellow;
    }
    let red = X87::mul(
        X87::load_i32(strength),
        X87::load_f64(NativeF64Bits::from_bits(condition_red.to_bits())),
    );
    if X87::compare(red, X87::load_i32(previous)) == MaskedX87Ordering::Less
        && X87::compare(X87::load_i32(post), red) == MaskedX87Ordering::Less
    {
        result = DamageState::Red;
    }
    host.health_mut()
        .expect("represented receive target")
        .set(post);
    if post > 0 && !host.has_damage_callbacks() {
        if !host.is_object_alive() {
            return DamageState::AlreadyDead;
        }
        return result;
    }
    host.committed(*packet);
    //5F55F5..5643: Yellow's combat visit comes before its first Alive gate.
    if result == DamageState::Yellow {
        if source_present {
            host.invoke(HealthCallback::Tag {
                kind: 39,
                with_source: false,
            });
        }
        if !host.is_object_alive() {
            return DamageState::AlreadyDead;
        }
        host.invoke(HealthCallback::Tag {
            kind: 42,
            with_source: false,
        });
    }
    if !host.is_object_alive() {
        return DamageState::AlreadyDead;
    }
    if result == DamageState::Red {
        if source_present {
            host.invoke(HealthCallback::Tag {
                kind: 40,
                with_source: false,
            });
        }
        if !host.is_object_alive() {
            return DamageState::AlreadyDead;
        }
        host.invoke(HealthCallback::Tag {
            kind: 43,
            with_source: false,
        });
    }
    if !host.is_object_alive() {
        return DamageState::AlreadyDead;
    }
    //5F56AD..573F reads live HP/Type once before the first-damage group.
    //41(NULL) and41(attacker) are distinct original calls, not duplicates
    //to collapse. A source pointer, rather than hostility, gates combat kinds.
    if host.health().is_some_and(|health| health.current() != previous)
        && host.current_strength() == Some(previous)
    {
        if source_present {
            host.invoke(HealthCallback::Tag {
                kind: 38,
                with_source: false,
            });
        }
        if !host.is_object_alive() {
            return DamageState::AlreadyDead;
        }
        host.invoke(HealthCallback::Tag {
            kind: 41,
            with_source: false,
        });
        if !host.is_object_alive() {
            return DamageState::AlreadyDead;
        }
        if source_present {
            host.invoke(HealthCallback::Tag {
                kind: 41,
                with_source: true,
            });
        }
    }
    if !host.is_object_alive() {
        return DamageState::AlreadyDead;
    }
    //5F5752 retains the pre-Tag HP snapshot, then575A re-reads live HP.
    //A positive snapshot killed by a Tag returns5 without another Kill.
    if post > 0 && host.health().is_none_or(|health| health.current() <= 0) {
        return DamageState::AlreadyDead;
    }
    if host.health().is_some_and(|health| health.current() == 0) {
        host.invoke(HealthCallback::Kill);
        result = DamageState::Dead;
        //5F579F..57AF always invokes Destroy after Kill, even if that
        //callback changed HP or Alive. Later Alive gates return local result.
        host.invoke(HealthCallback::Destroy);
    }
    if !host.is_object_alive() {
        return result;
    }
    fn alive(host: &impl ObjectHealthHost) -> bool {
        host.is_object_alive()
    }
    // Ares 3.0 ObjectClass_ReceiveDamage_Trigger (100505A0, hook 0x5F57B5)
    // raises 6 and 44 also without an attacker, then 84 and 83 (attacked or
    // destroyed by House / by anybody) on every hit the object survives so
    // far, each only while it is still alive. Phobos Nonprovocative (hook
    // 0x5F57CF) suppresses these attacked trigger events as one block while
    // keeping Kill/Destroy and the unrelated damage tags above.
    let source_gate = ares || source_present;
    let suppress_attacked_tags = host.suppress_attacked_tags();
    if result != DamageState::Dead && source_gate && !suppress_attacked_tags {
        host.invoke(HealthCallback::Tag {
            kind: 6,
            with_source: true,
        });
        if !alive(host) {
            return result;
        }
        host.invoke(HealthCallback::Tag {
            kind: 44,
            with_source: true,
        });
    }
    if ares && !suppress_attacked_tags {
        for kind in [84, 83] {
            if !alive(host) {
                break;
            }
            host.invoke(HealthCallback::Tag {
                kind,
                with_source: true,
            });
        }
    }
    result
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
