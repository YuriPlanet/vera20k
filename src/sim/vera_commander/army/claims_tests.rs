//! The order its infantry mans garrisons in (`ClaimEachGarrison=`), from
//! sites and sightings given directly; no frame is advanced.
use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::clear_ground_ini;
use crate::sim::intern::InternedId;
use crate::sim::vera_commander::army::tests::huts_view;
use crate::sim::vera_commander::view::Remembered;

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

/// No lone claimer walks to an empty building enemy units were seen near
/// lately; a house it holds there still takes more.
#[test]
fn no_claimer_walks_to_a_building_enemies_were_seen_near() {
    let threatened = Site {
        threatened: true,
        gate: true,
        ..site(1, (11, 10))
    };
    let quiet = site(2, (20, 10));
    let sites = [threatened, quiet];
    assert_eq!(ids(&sites, &claim_order(&sites)), vec![(2, 1)]);
}

/// A house it holds takes up to two; one enemy units came within reach of
/// lately is filled, and comes first. A full one takes none.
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

const RULES: &str = "\
[Countries]
0=Americans
1=Russians
[InfantryTypes]
0=E2
[VehicleTypes]
0=HTNK
[AircraftTypes]
0=ZEP
[BuildingTypes]
0=NAPOWR
[E2]
Strength=125
Cost=100
Primary=M1Carbine
[HTNK]
Strength=400
Cost=900
Primary=M1Carbine
[ZEP]
Strength=2000
Cost=2000
Primary=M1Carbine
[NAPOWR]
Strength=750
Cost=600
[M1Carbine]
Damage=10
ROF=20
Range=4
Warhead=SA
Projectile=BULLET
[BULLET]
AG=yes
AA=yes
[Warheads]
0=SA
[SA]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

/// Enemy ground units it remembers within the cells and the last
/// [`LATELY_FRAMES`] count; buildings, aircraft, older sightings and those
/// farther off do not.
#[test]
fn enemies_near_lately_are_ground_units_seen_within_the_minute() {
    let rules = RuleSet::from_ini(&clear_ground_ini(RULES)).unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in ["E2", "HTNK", "ZEP", "NAPOWR"] {
        interner.intern(name);
    }
    let profiles = Profiles::new(&interner, &rules);
    let id = |name: &str| interner.get(name).unwrap();
    let frame = 5000;
    let view = huts_view(frame, Vec::new(), Vec::new());
    let within = |radius, objects: Vec<Remembered>| {
        let mut memory = Memory::default();
        for (i, o) in objects.into_iter().enumerate() {
            memory.objects.insert(i as u64, o);
        }
        enemy_near_lately(&view, &memory, &profiles, (30, 30), radius)
    };
    let near = |objects| within(CLAIM_SAFE, objects);
    let seen = |name: &str, cell: (u16, u16), at: u32, building: bool| Remembered {
        owner: InternedId::default(),
        type_id: id(name),
        cell,
        hp: 100,
        seen: at,
        building,
        lost: false,
        cargo: Vec::new(),
    };
    assert!(near(vec![seen("E2", (36, 36), frame - 10, false)]));
    let distant = || vec![seen("HTNK", (41, 30), frame, false)];
    assert!(within(i32::MAX, distant()));
    assert!(!within(i32::MIN, distant()));
    assert!(near(vec![seen(
        "HTNK",
        (40, 30),
        frame - LATELY_FRAMES + 1,
        false
    )]));
    assert!(!near(vec![seen(
        "HTNK",
        (40, 30),
        frame - LATELY_FRAMES,
        false
    )]));
    assert!(!near(vec![seen("HTNK", (41, 30), frame, false)]));
    assert!(!near(vec![seen("ZEP", (30, 30), frame, false)]));
    assert!(!near(vec![seen("NAPOWR", (30, 30), frame, true)]));
    assert!(!near(Vec::new()));
}
