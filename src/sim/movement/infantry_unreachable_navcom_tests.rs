//! `InfantryClass::Movement_Actions`' unreachable-NavCom recovery
//! (`0x00520FAF..0x00521144`) on retail rules, through the production
//! Movement_Actions entry.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::parallel_fire::PostTurnPlan;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::world::FrameEffects;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

/// Beyond the Water column, out of an infantryman's zone.
const ACROSS: NavTargetRef = NavTargetRef::Cell { rx: 20, ry: 10 };
/// On his side of it.
const NEAR: NavTargetRef = NavTargetRef::Cell { rx: 12, ry: 10 };

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Plain,
    Moving,
    EnemyPlant,
    Tethered,
    OffPlayfield,
    Entering,
    /// His failed-path byte (`+0x6DC`) set, on his dry cell.
    Blocked,
    /// His failed-path byte set, and his cell flooded under him.
    BlockedInWater,
    /// His failed-path byte set, on the map's last row: the cell south-east
    /// of his is off the map.
    BlockedAtEdge,
}

/// One Movement_Actions visit of a `type_id` man standing at (10,10) (at
/// (10,31) when [`Case::BlockedAtEdge`]) on a retail 32-cell arena that a
/// Water column at x 16 splits, holding `nav` as his NavCom: whether he keeps
/// it (or drops it to none). A standing man's turn is first planned as Phase
/// 3 plans it (`combat::parallel_fire`), which must leave him to the serial
/// walk exactly when the walk drops it or stamps the Dummy.
fn visit(type_id: &str, nav: NavTargetRef, case: Case) -> Option<bool> {
    let rules: RuleSet = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flood(&mut sim, &rules, 32, (0..32).map(|y| (16, y)));
    let row = if case == Case::BlockedAtEdge { 31 } else { 10 };
    let id = sim
        .spawn_object(type_id, "Americans", 10, row, 0, &rules)
        .unwrap();
    let partner = sim
        .spawn_object("E1", "Americans", 8, 8, 0, &rules)
        .unwrap();
    if case == Case::BlockedInWater {
        crate::sim::arena_fixture::flood(
            &mut sim,
            &rules,
            32,
            (0..32).map(|y| (16, y)).chain([(10, 10)]),
        );
    }
    let mut nav = nav;
    if case == Case::EnemyPlant {
        let plant = sim
            .spawn_object("GAPOWR", "Russians", 22, 10, 0, &rules)
            .unwrap();
        nav = NavTargetRef::Object { id: plant };
    }
    if case == Case::Moving {
        // A Move on his side of the water gets his Walk locomotor going.
        let order = crate::sim::command::Command::Move {
            entity_id: id,
            target_rx: 4,
            target_ry: 10,
        };
        assert!(sim.apply_command("Americans", &order, Some(&rules)));
        let path = path_grid_snapshot(&sim.map.path_grid);
        for _ in 0..30 {
            let walking = crate::sim::movement::motion_query::is_moving(
                sim.substrate.entities.get(id).unwrap(),
                false,
            ) == Some(true);
            if walking {
                break;
            }
            sim.advance_tick(&[], Some(&rules), path.as_deref(), None, 67);
        }
    }
    let (man, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(id).unwrap();
    assert!(
        hot.status().in_playfield(),
        "{type_id} {case:?}: spawned in the playfield"
    );
    man.navigation.set_nav_com_for_test(Some(nav));
    match case {
        Case::Plain | Case::EnemyPlant => {}
        Case::Blocked | Case::BlockedInWater | Case::BlockedAtEdge => man
            .infantry
            .as_mut()
            .unwrap()
            .set_cell_entry_blocked_for_test(true),
        Case::Moving => assert_eq!(
            crate::sim::movement::motion_query::is_moving(man, false),
            Some(true),
            "the Move got him walking"
        ),
        Case::Tethered => man.seldom.tether.set_for_test(Some(partner)),
        Case::OffPlayfield => hot.status_mut().set_in_playfield_for_test(false),
        Case::Entering => hot.mission_mut().apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Enter),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        }),
    }
    if case != Case::Moving {
        assert_ne!(
            hot.mission().effective().known(),
            Some(MissionType::Move),
            "the stopped Move prefix stays out of these rows"
        );
    }
    let blocked = matches!(
        case,
        Case::Blocked | Case::BlockedInWater | Case::BlockedAtEdge
    );
    let plan = (case == Case::Plain || blocked).then(|| {
        // Ready, his loop under way: the sequencer leaves him be.
        let (man, stage) = sim.substrate.entities.get_mut_with_stage(id).unwrap();
        man.mission_leaf.set_infantry_doing_verified(0).unwrap();
        stage.set_value(-1);
        crate::sim::combat::parallel_fire::plan_post_turns_for_test(&sim, &rules, &[id])
            .into_iter()
            .next()
            .unwrap()
    });
    let dummy = sim.effective_shared_cell_dummy().state_words();
    sim.infantry_movement_actions(id, &rules, None, &mut FrameEffects::default());
    let stamped = sim.effective_shared_cell_dummy().state_words() != dummy;
    assert_eq!(
        stamped,
        case == Case::BlockedAtEdge,
        "{type_id} {case:?}: the walk's lookups stamped the Dummy"
    );
    let after = sim.substrate.entities.get(id).unwrap().navigation.nav_com();
    assert!(
        after.is_none() || after == Some(nav),
        "{type_id} {case:?}: NavCom became {after:?}"
    );
    if let Some(plan) = plan {
        assert_eq!(
            plan == PostTurnPlan::Deferred,
            after.is_none() || stamped,
            "{type_id} {case:?} {nav:?}: planned {plan:?}"
        );
        if let PostTurnPlan::PureInfantry {
            blocked: planned, ..
        } = plan
        {
            assert_eq!(planned, blocked, "{type_id} {case:?}: counted as blocked");
        }
    }
    Some(after.is_some())
}

/// A standing rifleman drops a NavCom across the water, a cell or an enemy
/// plant there, and keeps one on his side; a walking man, a tethered man,
/// one outside the playfield, one entering and an `Infiltrate=` spy keep
/// theirs.
#[test]
fn an_infantryman_drops_a_nav_com_he_cannot_reach() {
    let Some(kept) = visit("E1", ACROSS, Case::Plain) else {
        return;
    };
    assert!(!kept, "unreachable cell");
    assert!(
        !visit("E1", ACROSS, Case::EnemyPlant).unwrap(),
        "unreachable plant"
    );
    assert!(visit("E1", NEAR, Case::Plain).unwrap(), "reachable");
    for case in [
        Case::Moving,
        Case::Tethered,
        Case::OffPlayfield,
        Case::Entering,
    ] {
        assert!(visit("E1", ACROSS, case).unwrap(), "{case:?}");
    }
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().unwrap();
    assert!(rules.object("SPY").unwrap().infiltrate);
    assert!(visit("SPY", ACROSS, Case::Plain).unwrap(), "spy");
}

/// A blocked man (`+0x6DC`) keeps a NavCom he cannot reach when his
/// Can_Enter_Cell answers 7 for his own cell, as it does once the cell under
/// him is water, and drops it on dry ground as an unblocked man does. Phase
/// 3 plans his turn side by side whenever he keeps it, except on the map's
/// last row, where the ask looks up the cell south-east of his, off the map,
/// and so stamps the Dummy.
#[test]
fn a_blocked_infantryman_keeps_his_nav_com_only_where_he_cannot_stand() {
    let Some(kept) = visit("E1", ACROSS, Case::Blocked) else {
        return;
    };
    assert!(!kept, "blocked on dry ground");
    assert!(
        visit("E1", ACROSS, Case::BlockedInWater).unwrap(),
        "blocked in water"
    );
    assert!(
        visit("E1", NEAR, Case::Blocked).unwrap(),
        "blocked, reachable"
    );
    assert!(
        visit("E1", NEAR, Case::BlockedInWater).unwrap(),
        "in water, reachable"
    );
    assert!(
        visit("E1", NEAR, Case::BlockedAtEdge).unwrap(),
        "at the edge, reachable"
    );
}
