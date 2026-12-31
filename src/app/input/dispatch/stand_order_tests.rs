//! What the Stop and Guard keys send for a unit with a companion (a Kratos
//! Stand).

use super::unit_orders::key_order_count;
use super::{queue_area_guard_orders, queue_stop_orders};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::world::Simulation;

/// The player's unit and the companion its effect gave it. Both are armed: the
/// Guard key passes over a selected unit without a weapon.
fn unit_with_companion() -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=MASTER\n1=STAND\n\
         [WeaponTypes]\n0=GUN\n[GUN]\nDamage=1\nRange=5\nROF=20\nWarhead=WH\n\
         [Warheads]\n0=WH\n[WH]\nCellSpread=0\n\
         [MASTER]\nStrength=500\nSpeed=6\nPrimary=GUN\nAttachEffectTypes=Companion\n\
         [STAND]\nStrength=100\nSpeed=6\nPrimary=GUN\n\
         [Companion]\nDuration=-1\nStand.Type=STAND\nStand.VirtualUnit=no\n",
    ))
    .expect("companion rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.set_input_delay_ticks(0);
    let owner = sim.interner().get("Americans").unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .set_player_control_for_test(true);
    let unit = sim
        .spawn_object("MASTER", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 67);
    let companion = sim
        .entities()
        .iter_sorted()
        .find(|(_, entity)| sim.interner().resolve(entity.type_ref()) == "STAND")
        .map(|(id, _)| id)
        .expect("the effect brings its companion");
    (sim, rules, unit, companion)
}

fn sent(sim: &mut Simulation) -> Vec<Command> {
    sim.take_frame_commands_for_test()
        .into_iter()
        .map(|order| order.payload)
        .collect()
}

#[test]
fn stop_and_guard_send_a_companion_one_order_of_its_own() {
    let (mut sim, rules, unit, companion) = unit_with_companion();
    let own_cell = |sim: &Simulation, id: u64| {
        let position = &sim.entities().get(id).unwrap().position;
        Some(TargetKind::Cell(position.rx(), position.ry()))
    };
    let stops = [unit, companion].map(|entity_id| Command::Stop { entity_id });
    let guards = [unit, companion].map(|entity_id| Command::Guard {
        entity_id,
        target: own_cell(&sim, entity_id),
    });
    // Selected or not, it gets exactly one, and the order limit counts it.
    for selected in [vec![unit], vec![unit, companion]] {
        assert_eq!(key_order_count(&sim, &rules, &selected), 2, "{selected:?}");
        queue_stop_orders(&mut sim, &rules, selected.clone());
        assert_eq!(sent(&mut sim), stops, "{selected:?}");
        queue_area_guard_orders(&mut sim, &rules, &selected, false);
        assert_eq!(sent(&mut sim), guards, "{selected:?}");
    }
}
