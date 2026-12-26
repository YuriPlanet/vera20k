//! Stock SUB's retained-target clause in CanAutoCloak6FBDC0.
//!
//! Original6FBEF4..6FBF01 asks the existing CanFireAtTarget range query;
//! ordinary human Attack can retain a legal target outside that range.
//! The water arena supplies terrain and visibility. Actor construction,
//! target admission and cloak AI remain ordinary production paths.

use crate::sim::combat::TargetKind;
use crate::sim::combat::in_range::techno_can_fire_at_target;
use crate::sim::command::Command;
use crate::sim::vision::FogState;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;

fn placed_sub_with_attack(
    rules: &crate::rules::ruleset::RuleSet,
    target_rx: u16,
) -> (super::Simulation, u64, u64) {
    let sub_type = rules.object("SUB").expect("retail submarine");
    assert!(sub_type.cloakable);
    assert!(!sub_type.cloak_stop);
    assert_eq!(sub_type.primary(), Some("SubTorpedo"));
    assert!(sub_type.cloaking_speed > 0);
    assert!(!rules.weapon("SubTorpedo").unwrap().decloak_to_fire);

    let mut sim = crate::sim::arena_fixture::rival_water_arena(rules, 0xC10A_0028, 64);
    sim.fog = FogState::new(64, 64);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    let sub = sim
        .spawn_object("SUB", "Americans", 24, 24, 64, rules)
        .expect("ordinary SUB Unlimbo on Water");
    let target = sim
        .spawn_object("DEST", "Russians", target_rx, 24, 192, rules)
        .expect("ordinary naval target Unlimbo on Water");
    // Supplied session knowledge, as on an unveiled map, before issuing the
    // command. No combat target, cloak, health or timer is assigned by hand.
    sim.fog.mark_visible_for_owner(owner, target_rx, 24);
    let (actor, hot) = sim.substrate.entities.get_with_hot(sub).unwrap();
    let status = hot.status();
    assert!(status.in_playfield());
    assert!(status.cell_marked());
    assert!(!status.in_limbo());
    assert_eq!(hot.health().current(), sub_type.strength);
    assert_eq!(actor.cloak().unwrap().state(), 0);
    let frame = sim.session.binary_frame() as i32;
    assert!(
        sim.substrate
            .entities
            .rearm_timer(sub)
            .unwrap()
            .timer()
            .expired(frame)
    );
    assert!(actor.cloak().unwrap().recloak_delay().expired(frame));
    assert!(sim.houses[&owner].is_human());
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: sub,
            target_id: target,
        },
        Some(rules),
    ));
    assert_eq!(
        sim.substrate.entities.attack_target_of(sub),
        Some(TargetKind::Entity(target)),
        "ordinary Attack must retain the naval target"
    );
    (sim, sub, target)
}

#[test]
fn retail_sub_in_range_attack_blocks_cloak_before_weapon_rearm() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, sub, target) = placed_sub_with_attack(rules, 29);
    assert!(techno_can_fire_at_target(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        sub,
        TargetKind::Entity(target),
        rules,
        None
    ));
    // Inspect the same producer facts before mission AI has an opportunity to
    // fire: this distinguishes the target-range gate from the rearm gate.
    assert!(
        !super::stock_cloak_tick_facts(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.houses,
            Some(&sim.bombs),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            sub,
            rules,
            None
        )
        .unwrap()
        .can_auto_cloak
    );
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
    assert_eq!(
        sim.substrate
            .entities
            .get(sub)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        0
    );
}

#[test]
fn retail_sub_finishes_cloak_with_distant_attack_retained() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, sub, target) = placed_sub_with_attack(rules, 48);
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    // Advance the connected mission/movement/cloak phases. No state, timer,
    // health or position is rewritten to manufacture the completion.
    for _ in 0..30 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
    }
    let actor = sim.substrate.entities.get(sub).unwrap();
    assert_eq!(actor.cloak().unwrap().state(), 2);
    assert_eq!(
        sim.substrate.entities.attack_target_of(sub),
        Some(TargetKind::Entity(target))
    );
    assert!(!techno_can_fire_at_target(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        sub,
        TargetKind::Entity(target),
        rules,
        None
    ));
    assert!(sim.fire_events.iter().all(|event| event.attacker_id != sub));
}
