//! Garrison priorities and the contacts considered by a new survey.
use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::vera_commander::army::tests::huts_view;
use crate::sim::vera_commander::view::{FrameWorldIndex, Seen};

fn site(id: u64, cell: (u16, u16)) -> Site {
    Site {
        id,
        cell,
        own: false,
        bunker: false,
        inside: 0,
        most: 5,
        hot: false,
        threatened: false,
        gate: false,
        key: false,
        bridge: false,
        distance: distance_sq(cell, (10, 10)),
    }
}

fn ids(sites: &[Site], order: &[(usize, usize)]) -> Vec<(u64, usize)> {
    order
        .iter()
        .map(|&(index, free)| (sites[index].id, free))
        .collect()
}

/// A Battle Bunker comes before every civilian building however near, and
/// is filled; each empty civilian building gets one claimer before a house
/// it holds gets more.
#[test]
fn bunkers_fill_first_then_one_claimer_each_then_held_houses() {
    let held = Site {
        own: true,
        inside: 1,
        ..site(1, (11, 10))
    };
    let empty = site(2, (12, 10));
    let bunker = Site {
        own: true,
        bunker: true,
        inside: 2,
        ..site(3, (25, 10))
    };
    let sites = [held, empty, bunker];
    assert_eq!(
        ids(&sites, &claim_order(&sites)),
        vec![(3, 3), (2, 1), (1, 1)]
    );
}

/// Among empty civilian buildings, one on a way into the base comes first,
/// then one by a refinery or tech building, then one at a bridge's head,
/// then the nearest.
#[test]
fn claims_go_to_ways_in_then_key_buildings_then_bridge_heads_then_the_nearest() {
    let near = site(1, (11, 10));
    let far = site(2, (20, 10));
    let bridge = Site {
        bridge: true,
        ..site(3, (28, 10))
    };
    let key = Site {
        key: true,
        bridge: true,
        ..site(4, (29, 10))
    };
    let key_only = Site {
        key: true,
        ..site(5, (30, 10))
    };
    let gate = Site {
        gate: true,
        ..site(6, (31, 10))
    };
    let sites = [near, far, bridge, key, key_only, gate];
    assert_eq!(
        ids(&sites, &claim_order(&sites)),
        vec![(6, 1), (4, 1), (5, 1), (3, 1), (1, 1), (2, 1)]
    );
}

/// No lone soldier goes to a building with a nearby enemy.
#[test]
fn no_claimer_walks_to_a_threatened_building() {
    let threatened = Site {
        threatened: true,
        gate: true,
        ..site(1, (11, 10))
    };
    let quiet = site(2, (20, 10));
    let sites = [threatened, quiet];
    assert_eq!(ids(&sites, &claim_order(&sites)), vec![(2, 1)]);
}

/// Reinforce threatened houses first. Quiet houses take at most two.
#[test]
fn held_houses_take_two_unless_enemies_came_in_reach() {
    let quiet = Site {
        own: true,
        inside: 1,
        most: 10,
        ..site(1, (11, 10))
    };
    let hot = Site {
        own: true,
        inside: 1,
        most: 10,
        hot: true,
        ..site(2, (20, 10))
    };
    let two = Site {
        own: true,
        inside: 2,
        most: 10,
        ..site(3, (12, 10))
    };
    let small = Site {
        own: true,
        inside: 0,
        most: 1,
        ..site(4, (13, 10))
    };
    let sites = [quiet, hot, two, small];
    assert_eq!(
        ids(&sites, &claim_order(&sites)),
        vec![(2, 9), (1, TOPUP_MOST - 1), (4, 1)]
    );
}

#[test]
fn garrisons_count_surface_combatants_inside_the_search_radius() {
    let mut view = huts_view(5000, Vec::new(), Vec::new());
    let threat = |kind, cell| Seen {
        id: 1,
        owner: Default::default(),
        type_id: Default::default(),
        kind,
        cell,
        hp: 100,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    };
    for (kind, expected) in [
        (Kind::Infantry, true),
        (Kind::Naval, true),
        (Kind::Vehicle, true),
        (Kind::Air, false),
        (Kind::Defense, false),
        (Kind::Building, false),
    ] {
        view.seen = vec![threat(kind, (40, 30))];
        assert_eq!(enemy_near(&view, (30, 30), CLAIM_SAFE), expected);
    }
    view.seen = vec![threat(Kind::Vehicle, (41, 30))];
    assert!(!enemy_near(&view, (30, 30), CLAIM_SAFE));
    assert!(enemy_near(&view, (30, 30), i32::MAX));
    assert!(!enemy_near(&view, (30, 30), i32::MIN));
}

#[test]
fn a_group_member_guards_the_building_only_while_present() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nCost=700\nSight=1\nSpeed=6\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 50, 96);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    sim.spawn_object("TANK", "Russians", 8, 8, 0, &rules)
        .unwrap();
    let lead = sim
        .spawn_object("TANK", "Americans", 49, 55, 0, &rules)
        .unwrap();
    let near = sim
        .spawn_object("TANK", "Americans", 64, 55, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut world = FrameWorldIndex::default();
    for (frame, threatened) in [(5000, true), (5060, false)] {
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        world.rebuild(&sim, &rules, &profiles, true);
        let view =
            View::read_with_index(&sim, &rules, &profiles, owner, true, false, &world).unwrap();
        assert_eq!(view.seen.len(), 1);
        assert_eq!(view.seen[0].id, lead);
        let mut farm = site(3, (67, 55));
        farm.threatened = enemy_near(&view, farm.cell, CLAIM_SAFE);
        assert_eq!(claim_order(&[farm]).is_empty(), threatened);
        if threatened {
            sim.despawn_entity_for_test(near);
        }
    }
}
