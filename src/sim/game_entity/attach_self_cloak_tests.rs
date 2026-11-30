use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::attach_effect::receiver::apply_ares_attach_effect_detonation;
use crate::sim::game_entity::attach_effect::receiver::update_ares_attach_effects;
use crate::sim::game_entity::attach_effect::receiver::validate_attached_stats_after_restore;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::{
    projectile::ProjectileCoord,
    world::{ObjectAiCtx, Simulation},
};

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
            .self_effect,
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
            .self_effect,
        SelfEffectState::Pending(0)
    );
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "self-cloak", 0);
    let mut sim = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    visit(&mut sim, &rules, actor, 102);
    let entity = sim.entities().get(actor).unwrap();
    assert_eq!(entity.seldom.ares.attach_effects.entries[0].remaining, 3);
    assert_eq!(
        entity.seldom.ares.attach_effects.self_effect,
        SelfEffectState::Applied(0)
    );
    assert!(entity.cloak_ability_active(false));
    assert_eq!(
        entity.cloak.as_deref().unwrap().state(),
        1,
        "the existing cloak AI consumes the new ability"
    );
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .cloak
        .as_mut()
        .unwrap()
        .establish_unlimbo_fully_cloaked();
    visit(&mut sim, &rules, actor, 103);
    visit(&mut sim, &rules, actor, 104);
    visit(&mut sim, &rules, actor, 105);
    let entity = sim.entities().get(actor).unwrap();
    assert!(entity.seldom.ares.attach_effects.entries.is_empty());
    assert_eq!(
        entity.seldom.ares.attach_effects.self_effect,
        SelfEffectState::Pending(1),
        "expiry consumes the first repeat-wait tick in the same head"
    );
    assert!(!entity.cloak_ability_active(false));
    assert_eq!(
        entity.cloak.as_deref().unwrap().state(),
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
            .self_effect,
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
            .entries[0]
            .remaining,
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

fn hit(sim: &mut Simulation, rules: &RuleSet, actor: u64) {
    let entity = sim.entities().get(actor).unwrap();
    let p = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let owner = entity.owner();
    apply_ares_attach_effect_detonation(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        ProjectileCoord::new(p.x, p.y, p.z),
        Some(owner),
        rules.warhead("CLOAK_WH").unwrap(),
        rules,
    );
}

#[test]
fn temporary_cloak_keeps_permanent_crate_eligibility_and_respects_type_prohibition() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, actor) = scene(false);
    hit(&mut sim, &rules, actor);
    assert!(
        sim.entities()
            .get(actor)
            .unwrap()
            .cloak_ability_active(false)
    );
    assert_eq!(
        crate::sim::crates::multiplayer_eligible_slot(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            &rules,
            actor,
            0,
            3
        ),
        3,
        "a temporary ability is not a permanent crate"
    );
    sim.substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .stealth_ability
        .grant();
    update_ares_attach_effects(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        actor,
        &rules,
    );
    update_ares_attach_effects(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        actor,
        &rules,
    );
    let entity = sim.entities().get(actor).unwrap();
    assert!(!entity.cloak_attached());
    assert!(
        entity.cloak_ability_active(false),
        "expiry keeps the permanent grant"
    );
    assert_eq!(
        crate::sim::crates::multiplayer_eligible_slot(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            &rules,
            actor,
            0,
            3
        ),
        0
    );
    let blocked = sim
        .spawn_object("BLOCKED", "Americans", 14, 14, 0, &rules)
        .unwrap();
    hit(&mut sim, &rules, blocked);
    visit(&mut sim, &rules, blocked, 100);
    assert_eq!(
        sim.entities()
            .get(blocked)
            .unwrap()
            .cloak
            .as_deref()
            .unwrap()
            .state(),
        0
    );
    assert_eq!(
        crate::sim::crates::multiplayer_eligible_slot(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            &rules,
            blocked,
            0,
            3
        ),
        0,
        "Cloakable.Allowed=no rejects cloak crates too"
    );
    validate_attached_stats_after_restore(
        &sim.substrate.entities,
        &sim.substrate.pending_delete,
        &sim.interner,
        &rules,
    )
    .unwrap();
}
