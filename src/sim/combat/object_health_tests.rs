use super::*;
use serde_json::{Value, json};
use std::cell::Cell;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/object_health.json")
}

/// The scalar and callback-mutation comparisons run the same Object body as
/// production. This adapter supplies only storage and explicitly observed sinks.
struct LocalHealthHost<'a, F> {
    health: &'a mut Health,
    status: &'a mut crate::sim::entity_store::HotStatus,
    strength: &'a Cell<i32>,
    npatch: bool,
    callback: F,
}

/// One hit as the receiver runs it: admission, the Health write, then each
/// call the hit asks for, made before the next is asked.
fn receive<F: FnMut(&mut Health, &mut crate::sim::entity_store::HotStatus, HealthCallback)>(
    host: &mut LocalHealthHost<'_, F>,
    packet: &mut i32,
    strength: i32,
    admitted: bool,
    building_no_c4: bool,
    condition_red: f64,
    source_present: bool,
    ares: bool,
) -> DamageState {
    let Some(mut hit) = ObjectHit::admit(Some(*host.health), *packet, admitted, building_no_c4)
    else {
        return DamageState::Unaffected;
    };
    let facts = HitFacts {
        strength,
        condition_red,
        source_present,
        ares,
        npatch_fixes: host.npatch,
        suppress_attacked_tags: false,
    };
    for alive in [true, false] {
        assert_an_unheard_hit_answers_as_its_calls_do(
            *host.health,
            *packet,
            building_no_c4,
            host.strength.get(),
            alive,
            &facts,
        );
    }
    let mut calls = commit(&mut hit, host.health, &facts);
    *packet = hit.packet();
    while let Some(call) = calls.next(LiveObject {
        health: Some(host.health.current()),
        alive: host.status.is_object_alive(),
        strength: Some(host.strength.get()),
    }) {
        (host.callback)(host.health, host.status, call);
    }
    calls.result()
}

/// The receiver asks for no calls when no Tag or module listens to a hit that
/// leaves Health above 0. Its answer is then the one those calls would end
/// with, had none of them changed anything.
fn assert_an_unheard_hit_answers_as_its_calls_do(
    health: Health,
    packet: i32,
    building_no_c4: bool,
    strength: i32,
    alive: bool,
    facts: &HitFacts,
) {
    let commit_again = || {
        let mut health = health;
        let mut hit = ObjectHit::admit(Some(health), packet, true, building_no_c4)
            .expect("the hit was admitted");
        let calls = commit(&mut hit, &mut health, facts);
        (calls, health.current())
    };
    let (quiet, _) = commit_again();
    if !quiet.only_for_listeners() {
        return;
    }
    let (mut heard, health) = commit_again();
    while let Some(call) = heard.next(LiveObject {
        health: Some(health),
        alive,
        strength: Some(strength),
    }) {
        assert!(
            matches!(call, HealthCallback::Tag { .. }),
            "only Tags hear of a hit that leaves {health} Health, got {call:?}"
        );
    }
    assert_eq!(quiet.unheard(alive), heard.result());
}

fn observe_virtual(
    health: &mut Health,
    status: &mut crate::sim::entity_store::HotStatus,
    callback: HealthCallback,
    mode: &str,
    kill_argument: i64,
    callbacks: &mut Vec<Value>,
) {
    // Tag visits have a separate observer. The original718 corpus
    // supplies an empty Tag attachment and records only these virtuals.
    if matches!(callback, HealthCallback::Tag { .. }) {
        return;
    }
    let slot = match callback {
        HealthCallback::Changed => "148",
        HealthCallback::Kill => "0E0",
        HealthCallback::Destroy => "0DC",
        HealthCallback::Tag { .. } => unreachable!(),
    };
    let argument = match callback {
        HealthCallback::Changed => 7,
        HealthCallback::Kill => kill_argument,
        HealthCallback::Destroy => 1,
        HealthCallback::Tag { .. } => unreachable!(),
    };
    let before = health.current();
    let alive_before = u8::from(status.is_object_alive());
    let mutation = match (callback, mode) {
        (HealthCallback::Changed, "heal_zero") => Some(0),
        (HealthCallback::Changed, "heal_negative") => Some(-17),
        (HealthCallback::Changed, "heal_above") | (HealthCallback::Destroy, "destroy_revive") => {
            Some(70001)
        }
        _ => None,
    };
    let mut writes = Vec::new();
    if let Some(hp) = mutation {
        health.set_for_test(hp);
        writes.push(json!({"field":"actual", "value":hp}));
    }
    if matches!(
        (callback, mode),
        (HealthCallback::Changed, "heal_clear_alive")
            | (HealthCallback::Destroy, "destroy_clear_alive")
            | (HealthCallback::Kill, "kill_clear_alive")
    ) {
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(false);
        writes.push(json!({"field":"alive", "value":0}));
    }
    callbacks.push(json!({"slot":slot,"argument":argument,"health_before":before,
                    "alive_before":alive_before,"supplied_writes":writes,"health_after":health.current(),
                    "alive_after":u8::from(status.is_object_alive())}));
}

#[test]
fn actual_signed_object_commit_matches_original_packet_results_and_callbacks() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let corpus = corpus();
        let rows = corpus["receiver"].as_array().unwrap();
        assert_eq!(rows.len(), 718);
        for row in rows {
            let input = &row["input"];
            let output = &row["output"];
            let mut health = Health::new(input["current"].as_i64().unwrap() as i32);
            let mut status = crate::sim::entity_store::HotStatus::default();
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(input["alive"] == 1);
            let mut packet = input["damage"].as_i64().unwrap() as i32;
            let admitted = packet != 0;
            let mut callbacks = Vec::new();
            let strength = Cell::new(input["strength"].as_i64().unwrap() as i32);
            let callback = |health: &mut Health,
                            status: &mut crate::sim::entity_store::HotStatus,
                            callback: HealthCallback| {
                observe_virtual(
                    health,
                    status,
                    callback,
                    input["callback"].as_str().unwrap(),
                    0,
                    &mut callbacks,
                );
            };
            let mut host = LocalHealthHost {
                health: &mut health,
                status: &mut status,
                strength: &strength,
                npatch: false,
                callback,
            };
            let result = receive(
                &mut host,
                &mut packet,
                strength.get(),
                admitted,
                input["kind"] == "building" && input["can_c4"] == false,
                0.25,
                false,
                ares_way,
            );
            drop(host);
            assert_eq!(
                health.current(),
                output["actual"].as_i64().unwrap() as i32,
                "{input}"
            );
            assert_eq!(
                packet,
                output["damage_packet"].as_i64().unwrap() as i32,
                "{input}"
            );
            assert_eq!(
                result as i32,
                output["result"].as_i64().unwrap() as i32,
                "{input}"
            );
            assert_eq!(
                u8::from(status.is_object_alive()),
                output["alive"].as_u64().unwrap() as u8,
                "{input}"
            );
            assert_eq!(json!(callbacks), output["callbacks"], "{input}");
        }
    }
}

#[test]
fn receiver_commit_keeps_negative_heal_on_exact_zero_techno_tail_and_wide_hits() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::combat::{EntityDamageEvent, ResolvedReceiveDamage, damage::DamageOutcome};
    use crate::sim::intern::test_interner;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=X\n[X]\nStrength=70000\nArmor=none\n",
    ))
    .unwrap();
    let mut interner = test_interner();
    let warhead = interner.intern("WH");
    for (hp, damage, alive, expected, expected_state, object_kill, techno_death) in [
        (
            1,
            i32::MIN,
            true,
            -2147483647,
            DamageState::Unaffected,
            false,
            false,
        ),
        (65536, 65536, true, 0, DamageState::Dead, true, true),
        (100, 1, false, 99, DamageState::AlreadyDead, false, false),
        (100, 100, false, 0, DamageState::AlreadyDead, false, false),
        (-17, 1, true, -17, DamageState::Unaffected, false, false),
    ] {
        let mut world = crate::sim::world::Simulation::new();
        let mut entity =
            crate::sim::game_entity::GameEntity::test_default(1, "X", "Americans", 2, 2);
        entity.set_type_ref_for_test(interner.intern("X"));
        entity.set_owner_for_test(interner.intern("Americans"));
        world.interner = interner.clone();
        world.substrate.entities.insert(entity);
        {
            let (_, mut hot) = world.substrate.entities.hot_slot_mut_for_test(1).unwrap();
            hot.health_mut().set_for_test(hp);
            hot.status_mut()
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(alive);
        }
        *world
            .substrate
            .entities
            .estimated_health_mut_for_test(1)
            .unwrap() = crate::sim::estimated_health::EstimatedHealth::from_raw(-123);
        let event =
            EntityDamageEvent::area(1, damage, 0, super::super::RAD_NO_ATTACKER, None, warhead);
        let outcome = DamageOutcome {
            readiness_damage: None,
            apply_object_damage: hp > 0,
            hp_delta: if hp > 0 { damage } else { 0 },
            post_object_damage: Some(damage),
            psychedelic_value: None,
            invulnerability_impact_damage: None,
            reached_survivor_postlude: true,
            accepted: true,
        };
        let resolved = ResolvedReceiveDamage {
            outcome,
            invulnerability_impact: None,
        };
        let receipt = super::super::receiver_health::commit_receiver_health(
            &event,
            &mut crate::sim::combat::receiver_call::ReceiverDamage::new(
                event.damage,
                event.damage_writeback,
            ),
            &mut world,
            &rules,
            Some(resolved),
            None,
            &mut crate::sim::world::FrameEffects::default(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            world.substrate.entities.health(1).unwrap().current(),
            expected
        );
        assert_eq!(
            world.substrate.entities.estimated_health(1).unwrap().get(),
            -123
        );
        assert_eq!(receipt.state, expected_state);
        assert_eq!(receipt.reached_exact_zero, object_kill);
        assert_eq!(receipt.entered_techno_death, techno_death);
        // Result 5 returns before the survivor tail (`0x00701F80`).
        assert_eq!(receipt.uncloak_after_damage, alive && !techno_death);
        assert_eq!(
            receipt.synchronous_retaliation,
            alive && !techno_death && damage >= 0
        );
        if damage == 65536 {
            assert_eq!(receipt.positive_postlude.unwrap().0, 65536);
        }
    }
}

/// The integer `is_full` answers what the masked chop53 division and
/// FCOMP against 1.0 answer, including x/0, 0/0 and the i32 extremes.
#[test]
fn is_full_matches_the_masked_ratio_compare() {
    use crate::util::native_x87::MaskedX87Ordering::{Equal, Greater};
    let mut values = vec![i32::MIN, i32::MIN + 1, i32::MAX - 1, i32::MAX];
    for base in [0i32, 1, 2, 3, 100, 600, 1 << 24, 1 << 30] {
        for delta in [-1i32, 0, 1] {
            let v = base + delta;
            values.extend([v, -v]);
        }
    }
    for &strength in &values {
        for &health in &values {
            let health = Health::new(health);
            let native = matches!(health.compare_ratio(strength, 1.0), Equal | Greater);
            assert_eq!(health.is_full(strength), native, "{health:?} / {strength}");
        }
    }
}

/// NPatch #2968 (NPExt bug-fix changelog item 65): a hit landing exactly on
/// `strength >> 1` is the yellow crossing, and the next hit from that boundary
/// does not cross it again, so the yellow Tags (39 with a source, 42) run once.
#[test]
fn npatch_exact_yellow_hit_crosses_once() {
    let strength = Cell::new(100);
    let mut health = Health::new(100);
    let mut status = crate::sim::entity_store::HotStatus::default();
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    let mut results = Vec::new();
    let mut yellow_tags = Vec::new();
    for damage in [50, 10] {
        let mut host = LocalHealthHost {
            health: &mut health,
            status: &mut status,
            strength: &strength,
            npatch: true,
            callback: |_: &mut Health,
                       _: &mut crate::sim::entity_store::HotStatus,
                       callback: HealthCallback| {
                if let HealthCallback::Tag {
                    kind: kind @ (39 | 42),
                    ..
                } = callback
                {
                    yellow_tags.push(kind);
                }
            },
        };
        let mut packet = damage;
        results.push(receive(
            &mut host,
            &mut packet,
            strength.get(),
            true,
            false,
            0.25,
            true,
            false,
        ));
    }
    assert_eq!(results, [DamageState::Yellow, DamageState::Damaged]);
    assert_eq!(yellow_tags, [39, 42]);
    assert_eq!(health.current(), 40);
}

#[path = "object_health_trigger_tests.rs"]
mod trigger_tests;
