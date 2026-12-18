use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::attach_effect::receiver::validate_attached_stats_after_restore;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{ObjectAiCtx, Simulation};

fn scene(self_effect: bool) -> (Simulation, RuleSet, u64) {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nCloakingStages=6\n[VehicleTypes]\n0=SELF_TEST\n1=BLOCKED\n[Warheads]\n0=CLOAK_WH\n\
         [SELF_TEST]\nStrength=100\nSpeed=4\nCloakingSpeed=1\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
         AttachEffect.Duration={}\nAttachEffect.InitialDelay=2\nAttachEffect.Delay=2\n\
         AttachEffect.Cloakable=yes\nAttachEffect.PenetratesIronCurtain=yes\n\
         [BLOCKED]\nStrength=100\nSpeed=4\nCloakable.Allowed=no\n\
         [CLOAK_WH]\nCellSpread=.7\nAffectsAllies=yes\n\
         Verses=3%,3%,3%,3%,3%,3%,3%,3%,3%,3%,3%\n\
         AttachEffect.Duration=2\nAttachEffect.Cloakable=yes\n",
        if self_effect { 3 } else { 0 }
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    let actor = sim
        .spawn_object("SELF_TEST", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.resolve_type_handles(&rules);
    (sim, rules, actor)
}

fn visit(sim: &mut Simulation, rules: &RuleSet, actor: u64, frame: u32) {
    sim.session.set_binary_frame_for_test(frame);
    sim.object_ai_visit_one(actor, Some(rules), &mut ObjectAiCtx::default());
}

#[test]
fn self_cloak_reaches_normal_ai_and_restores_the_initial_and_repeat_waits() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, actor) = scene(true);
    visit(&mut sim, &rules, actor, 100);
    assert_eq!(
        sim.entities()
            .get(actor)
            .unwrap()
            .seldom
            .ares
            .attach_effects
            .self_effect(),
        SelfEffectState::Pending(1)
    );
    visit(&mut sim, &rules, actor, 101);
    assert_eq!(
        sim.entities()
            .get(actor)
            .unwrap()
            .seldom
            .ares
            .attach_effects
            .self_effect(),
        SelfEffectState::Pending(0)
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "self-cloak", 0);
    let mut sim = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    visit(&mut sim, &rules, actor, 102);
    let entity = sim.entities().get(actor).unwrap();
    assert_eq!(
        entity.seldom.ares.attach_effects.entries()[0].remaining(),
        3
    );
    assert_eq!(
        entity.seldom.ares.attach_effects.self_effect(),
        SelfEffectState::Applied(0)
    );
    assert!(entity.cloak_ability_active(false));
    assert_eq!(
        sim.entities().cloak(actor).unwrap().state(),
        1,
        "the existing cloak AI consumes the new ability"
    );
    sim.substrate.entities.update_cloak(actor, |cloak| {
        cloak.establish_unlimbo_fully_cloaked();
    });
    visit(&mut sim, &rules, actor, 103);
    visit(&mut sim, &rules, actor, 104);
    visit(&mut sim, &rules, actor, 105);
    let entity = sim.entities().get(actor).unwrap();
    assert!(entity.seldom.ares.attach_effects.entries().is_empty());
    assert_eq!(
        entity.seldom.ares.attach_effects.self_effect(),
        SelfEffectState::Pending(1),
        "expiry consumes the first repeat-wait tick in the same head"
    );
    assert!(!entity.cloak_ability_active(false));
    assert_eq!(
        sim.entities().cloak(actor).unwrap().state(),
        3,
        "losing ability must continue the existing uncloak clock"
    );
    visit(&mut sim, &rules, actor, 106);
    assert_eq!(
        sim.entities()
            .get(actor)
            .unwrap()
            .seldom
            .ares
            .attach_effects
            .self_effect(),
        SelfEffectState::Pending(0)
    );
    visit(&mut sim, &rules, actor, 107);
    assert_eq!(
        sim.entities()
            .get(actor)
            .unwrap()
            .seldom
            .ares
            .attach_effects
            .entries()[0]
            .remaining(),
        3
    );
    validate_attached_stats_after_restore(
        &sim.substrate.entities,
        &sim.substrate.pending_delete,
        &sim.interner,
        &rules,
    )
    .unwrap();
}
