use super::*;

#[test]
fn the_leaning_picks_within_its_range_and_differs_by_choice() {
    assert_eq!(lean_pick(7, 1, 0), 0);
    let mut by_salt = std::collections::BTreeSet::new();
    for lean in 1..200 {
        assert!(lean_pick(lean, 3, 9) < 9);
        by_salt.insert((lean_pick(lean, 1, 1000), lean_pick(lean, 2, 1000)));
        // The same leaning always picks alike.
        assert_eq!(lean_hash(lean, 42), lean_hash(lean, 42));
    }
    // Two kinds of choice are not tied to each other.
    assert!(by_salt.iter().filter(|(a, b)| a == b).count() < 5);
}

#[test]
fn the_timing_shift_stays_within_its_spread_on_both_sides() {
    let shifts: Vec<i64> = (1..500).map(timing_shift).collect();
    assert!(shifts.iter().all(|shift| shift.abs() <= TIMING_SPREAD));
    assert!(shifts.iter().any(|&shift| shift < 0));
    assert!(shifts.iter().any(|&shift| shift > 0));
}

#[test]
fn sideways_moves_across_the_way() {
    // Heading east, right is south (+y), left north.
    assert_eq!(sideways((20, 10), (10, 10), (30, 10), 5), (20, 15));
    assert_eq!(sideways((20, 10), (10, 10), (30, 10), -5), (20, 5));
    // Heading south, right is west (-x).
    assert_eq!(sideways((10, 20), (10, 10), (10, 30), 4), (6, 20));
    // No way or no shift: the cell stays.
    assert_eq!(sideways((20, 10), (10, 10), (10, 10), 5), (20, 10));
    assert_eq!(sideways((20, 10), (10, 10), (30, 10), 0), (20, 10));
    // Never past the map's edge.
    assert_eq!(sideways((1, 1), (0, 10), (10, 10), -5), (1, 0));
}

fn target(id: u64, score: i64) -> Target {
    Target {
        id,
        cell: (id as u16, 0),
        score,
        unpowers: 0,
    }
}

#[test]
fn a_clearly_better_target_always_wins() {
    for lean in 1..300 {
        let pick = near_best(vec![target(1, 50), target(2, 100), target(3, 84)], lean);
        assert_eq!(pick.map(|target| target.id), Some(2));
    }
    assert_eq!(near_best(Vec::new(), 1), None);
}

#[test]
fn the_leaning_spreads_over_targets_about_as_good() {
    let mut picked = std::collections::BTreeSet::new();
    for lean in 1..300 {
        let pick = near_best(
            vec![target(1, 100), target(2, 95), target(3, 86), target(4, 40)],
            lean,
        )
        .map(|target| target.id);
        assert_ne!(pick, Some(4));
        picked.insert(pick);
    }
    assert_eq!(picked.len(), 3);
}

#[test]
fn a_bridge_it_broke_stays_broken_by_its_huts() {
    let state = ArmyState {
        blown: vec![((40, 40), 100)],
        ..ArmyState::default()
    };
    // A hut at the bridge's end, within reach of the deck cell it fired on.
    assert!(blew(&state, (50, 50)));
    assert!(blew(&state, (40, 56)));
    // Another bridge's hut farther off.
    assert!(!blew(&state, (60, 40)));
    assert!(!blew(&ArmyState::default(), (40, 40)));
}

pub(super) fn engineer_at(id: u64, cell: (u16, u16)) -> Own {
    Own {
        id,
        type_id: InternedId::default(),
        kind: Kind::Engineer,
        cell,
        hp: 75,
        mission: None,
        in_team: false,
        category: crate::map::entities::EntityCategory::Infantry,
        ammo_full: true,
        airborne: false,
        on_bridge: false,
        passengers: 0,
        cargo: Vec::new(),
        docked: false,
        deployed: false,
        deploy_transitioning: false,
        disguised_as_enemy: false,
        invulnerable: false,
    }
}

pub(super) fn huts_view(frame: u32, own: Vec<Own>, huts: Vec<(u64, (u16, u16))>) -> View {
    View {
        formation: Default::default(),
        frame,
        owner: InternedId::default(),
        enemies: Vec::new(),
        own,
        allies: Vec::new(),
        seen: Vec::new(),
        base_center: (10, 10),
        starts: Vec::new(),
        map_size: (200, 200),
        tech: Vec::new(),
        neutral_garrisons: Vec::new(),
        huts,
    }
}

fn trip(hut: u64, cell: (u16, u16), from: (u16, u16)) -> HutTrip {
    HutTrip {
        hut,
        cell,
        since: 100,
        nearest: distance_sq(from, cell),
        nearer_at: 100,
    }
}

#[test]
fn an_engineers_way_to_a_bridge_hut_ends_mended_lost_or_given_up() {
    let mut state = ArmyState::default();
    state.hut_trips.insert(1, trip(10, (50, 50), (30, 30)));
    state.hut_trips.insert(2, trip(11, (80, 80), (60, 60)));
    state.hut_trips.insert(3, trip(12, (20, 20), (24, 23)));
    // Engineer 1 went into its hut and the bridge is whole; engineer 2 came
    // nearer to its hut; engineer 3 stands where it stood.
    let mut log = Vec::new();
    let huts = vec![(11, (80, 80)), (12, (20, 20))];
    let own = vec![engineer_at(2, (70, 70)), engineer_at(3, (24, 23))];
    follow_hut_trips(
        &mut state,
        &huts_view(1000, own.clone(), huts.clone()),
        &mut log,
    );
    assert_eq!(
        log,
        ["engineer 1 mended the bridge at the hut at (50, 50), 900 frames after it set out"]
    );
    assert_eq!(state.hut_trips.keys().copied().collect::<Vec<_>>(), [2, 3]);
    assert_eq!(
        (state.hut_trips[&2].nearest, state.hut_trips[&2].nearer_at),
        (200, 1000)
    );
    // Engineer 3 comes no nearer for too long and gives its hut up a while;
    // engineer 2 is lost on its way.
    let later = 100 + HUT_STALL_FRAMES + 30;
    log.clear();
    follow_hut_trips(
        &mut state,
        &huts_view(later, vec![own[1].clone()], huts),
        &mut log,
    );
    assert_eq!(log.len(), 2);
    assert!(log[0].starts_with("engineer 2 on its way to the hut at (80, 80) is lost"));
    assert!(log[1].starts_with("engineer 3 gives up the hut at (20, 20)"));
    assert!(state.hut_trips.is_empty());
    assert!(hut_given_up(&state, 12, later));
    assert!(!hut_given_up(&state, 11, later));
    assert!(!hut_given_up(&state, 12, later + HUT_SHUN_FRAMES));
}

#[test]
fn a_ready_aircraft_needs_a_current_contact_to_attack() {
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=JET\n[VehicleTypes]\n0=TANK\n[Warheads]\n0=AP\n\
         [JET]\nStrength=200\nAmmo=3\nAirportBound=yes\nSpeed=12\nPrimary=Rocket\n\
         [TANK]\nStrength=300\nCost=800\nSpeed=6\nArmor=heavy\nPrimary=Rocket\n\
         [Rocket]\nDamage=100\nROF=30\nRange=7\nWarhead=AP\nProjectile=MISSILE\n\
         [MISSILE]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(5);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let aircraft = Own {
        type_id: sim.interner().get("JET").unwrap(),
        kind: Kind::Air,
        hp: 200,
        category: EntityCategory::Aircraft,
        ..engineer_at(1, (10, 10))
    };
    let mut view = huts_view(130, vec![aircraft.clone()], Vec::new());
    let contact = Seen {
        id: 2,
        owner: sim.intern("Enemy"),
        type_id: sim.interner().get("TANK").unwrap(),
        kind: Kind::Vehicle,
        cell: (30, 30),
        hp: 300,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    };
    let mut memory = Memory::default();
    memory.objects.insert(
        contact.id,
        super::super::view::Remembered {
            owner: contact.owner,
            type_id: contact.type_id,
            cell: contact.cell,
            hp: contact.hp,
            seen: 100,
            building: false,
            lost: true,
            cargo: Vec::new(),
        },
    );
    let orders_for = |view: &View| {
        let mut orders = Orders::new(view.owner, 130, 130);
        strike_air(
            &sim,
            &rules,
            view,
            &memory,
            &profiles,
            &BrainTuning::default(),
            &mut ArmyState::default(),
            &mut orders,
            &[&aircraft],
            &[],
            None,
            &mut Vec::new(),
        );
        orders.into_groups()
    };
    assert!(orders_for(&view).is_empty());
    view.seen.push(contact);
    let groups = orders_for(&view);
    assert!(matches!(
        groups[0][0].payload,
        Command::Attack {
            attacker_id: 1,
            target_id: 2
        }
    ));
}

#[test]
fn saved_scout_trips_to_empty_banks_release_the_engineer() {
    let view = huts_view(500, vec![engineer_at(1, (10, 10))], Vec::new());
    let mut state = ArmyState::default();
    state
        .hut_trips
        .insert(1, trip((1_u64 << 63) | 2, (12, 12), (10, 10)));
    follow_hut_trips(&mut state, &view, &mut Vec::new());
    assert!(state.hut_trips.is_empty());
    assert!(state.hut_fails.is_empty());
}

#[test]
fn strike_air_batches_two_aircraft_instead_of_staggering_one_by_one() {
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=JET\n[VehicleTypes]\n0=TANK\n[Warheads]\n0=AP\n\
         [JET]\nStrength=200\nAmmo=3\nAirportBound=yes\nSpeed=12\nPrimary=Rocket\n\
         [TANK]\nStrength=300\nCost=800\nSpeed=6\nArmor=heavy\nPrimary=Rocket\n\
         [Rocket]\nDamage=100\nROF=30\nRange=7\nWarhead=AP\nProjectile=MISSILE\n\
         [MISSILE]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(5);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let ready_jet = Own {
        type_id: sim.interner().get("JET").unwrap(),
        kind: Kind::Air,
        hp: 200,
        category: EntityCategory::Aircraft,
        ammo_full: true,
        airborne: false,
        ..engineer_at(1, (10, 10))
    };
    let reloading_jet = Own {
        ammo_full: false,
        ..ready_jet.clone()
    };
    let second_ready = Own {
        id: 2,
        ..ready_jet.clone()
    };
    let contact = Seen {
        id: 10,
        owner: sim.intern("Enemy"),
        type_id: sim.interner().get("TANK").unwrap(),
        kind: Kind::Vehicle,
        cell: (30, 30),
        hp: 300,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    };
    let mut view = huts_view(130, vec![ready_jet.clone(), reloading_jet.clone()], Vec::new());
    view.seen.push(contact);
    let memory = Memory::default();

    // GroupForces=yes waits when only 1 of 2 jets is ready.
    let mut orders = Orders::new(view.owner, 130, 130);
    strike_air(
        &sim,
        &rules,
        &view,
        &memory,
        &profiles,
        &BrainTuning::default(),
        &mut ArmyState::default(),
        &mut orders,
        &[&ready_jet, &reloading_jet],
        &[],
        None,
        &mut Vec::new(),
    );
    assert!(orders.groups().is_empty());

    // Once both are ready, both launch together.
    let mut orders = Orders::new(view.owner, 130, 130);
    strike_air(
        &sim,
        &rules,
        &view,
        &memory,
        &profiles,
        &BrainTuning::default(),
        &mut ArmyState::default(),
        &mut orders,
        &[&ready_jet, &second_ready],
        &[],
        None,
        &mut Vec::new(),
    );
    assert_eq!(orders.groups().len(), 1);
    assert_eq!(orders.groups()[0].len(), 2);

    // GroupForces=no preserves legacy 1-of-2 staggered launch.
    let legacy = BrainTuning {
        group_forces: false,
        ..BrainTuning::default()
    };
    let mut orders = Orders::new(view.owner, 130, 130);
    strike_air(
        &sim,
        &rules,
        &view,
        &memory,
        &profiles,
        &legacy,
        &mut ArmyState::default(),
        &mut orders,
        &[&ready_jet, &reloading_jet],
        &[],
        None,
        &mut Vec::new(),
    );
    assert_eq!(orders.groups().len(), 1);
    assert_eq!(orders.groups()[0].len(), 1);
}

#[test]
fn smart_macro_caps_hidden_enemy_and_avoids_late_game_phantom_army() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=MTNK\n[Warheads]\n0=AP\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=BULLET\n\
         [BULLET]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 13);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    // Simulate heavy lifetime spending (100,000 credits) on buildings/trades.
    crate::sim::commander_bridge::fixtures::set_spent(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        100_000,
    );
    let profiles = Profiles::new(sim.interner(), &rules);
    let mtnk = sim.interner().get("MTNK").unwrap();
    let own: Vec<Own> = (1..=4)
        .map(|id| Own {
            type_id: mtnk,
            kind: Kind::Vehicle,
            hp: 300,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    let mut view = huts_view(30_000, own, Vec::new());
    view.owner = owner;
    view.enemies = vec![sim.interner().get("Americans").unwrap()];
    let memory = Memory::default();
    let mut enemy_units = Force::default();
    enemy_units.add(mtnk, profiles.get(mtnk).unwrap(), 300);

    let legacy_tuning = BrainTuning {
        smart_macro: false,
        hidden_army: false,
        enemy_spend_percent: 60,
        prior_enemy: vec!["MTNK".to_owned()],
        ..BrainTuning::default()
    };
    let legacy = hidden_enemy(&sim, &view, &memory, &profiles, &legacy_tuning, &enemy_units, 0);
    assert!(
        legacy.value > 20_000,
        "legacy HiddenArmy=no inflates phantom enemy army ({})",
        legacy.value
    );

    let smart_tuning = BrainTuning {
        smart_macro: true,
        enemy_spend_percent: 60,
        prior_enemy: vec!["MTNK".to_owned()],
        ..BrainTuning::default()
    };
    let smart = hidden_enemy(&sim, &view, &memory, &profiles, &smart_tuning, &enemy_units, 0);
    // Own army is 4 * 700 = 2800; 60% = 1680; minus 700 known = 980 cap!
    assert!(
        smart.value <= 1200,
        "SmartMacro=yes should bound unseen army near 980, got {}",
        smart.value
    );

    // Once the enemy base is scouted and own army is large (20 * 700 = 14000),
    // phantom hidden army must stay bounded <= 4000 - seen_units (never 60% of 14000).
    let mut seen_base_memory = memory.clone();
    seen_base_memory.objects.insert(
        900,
        super::super::view::Remembered {
            owner: view.enemies[0],
            type_id: mtnk,
            cell: (40, 40),
            hp: 500,
            seen: 30_000,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let big_own: Vec<Own> = (1..=20)
        .map(|id| Own {
            type_id: mtnk,
            kind: Kind::Vehicle,
            hp: 300,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    let mut big_view = huts_view(30_000, big_own, Vec::new());
    big_view.owner = owner;
    big_view.enemies = vec![view.enemies[0]];
    let smart_seen = hidden_enemy(
        &sim,
        &big_view,
        &seen_base_memory,
        &profiles,
        &smart_tuning,
        &enemy_units,
        0,
    );
    assert!(
        smart_seen.value <= 3500,
        "SmartMacro=yes with scouted enemy base should cap unseen army at <= 4000 - 700, got {}",
        smart_seen.value
    );

    // Early in a match (< 4500), spotting a free starting building shouldn't
    // erase the opponent's unseen starting army.
    crate::sim::commander_bridge::fixtures::set_spent(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        4_000,
    );
    let mut early_view = big_view;
    early_view.frame = 2_400;
    let mut tiny_seen_units = Force::default();
    tiny_seen_units.add(mtnk, profiles.get(mtnk).unwrap(), 150);
    let mut early_memory = Memory::default();
    early_memory.objects.insert(
        901,
        super::super::view::Remembered {
            owner: early_view.enemies[0],
            type_id: mtnk,
            cell: (40, 40),
            hp: 500,
            seen: 2_400,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let early_hidden = hidden_enemy(
        &sim,
        &early_view,
        &early_memory,
        &profiles,
        &smart_tuning,
        &tiny_seen_units,
        4_500,
    );
    assert!(
        early_hidden.value >= 1_500,
        "early opening should preserve unseen start_army floor, got {}",
        early_hidden.value
    );
}

#[test]
fn group_forces_keep_guard_credits_standing_base_defenses() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=ATESLA\n\
         [VehicleTypes]\n0=MTNK\n\
         [Warheads]\n0=AP\n\
         [ATESLA]\nStrength=600\nCost=1500\nIsBaseDefense=yes\nPrimary=Prism\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=6\nPrimary=Cannon\n\
         [Prism]\nDamage=120\nROF=60\nRange=8\nWarhead=AP\nProjectile=SHELL\n\
         [Cannon]\nDamage=65\nROF=60\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 5);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let mtnk = sim.interner().get("MTNK").unwrap();
    let atesla = sim.interner().get("ATESLA").unwrap();

    let mut own: Vec<Own> = (1..=10u64)
        .map(|id| Own {
            type_id: mtnk,
            kind: Kind::Vehicle,
            hp: 300,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10 + id as u16, 10))
        })
        .collect();
    // 6 Prism Towers ($9,000) standing in base => half ($4,500) covers a $4,000 raid.
    for i in 0..6u64 {
        own.push(Own {
            type_id: atesla,
            kind: Kind::Defense,
            hp: 600,
            category: EntityCategory::Structure,
            ..engineer_at(100 + i, (10 + i as u16, 12))
        });
    }
    let group: Vec<&Own> = own.iter().filter(|u| u.kind == Kind::Vehicle).collect();
    let view = huts_view(20_000, own.clone(), Vec::new());
    let mut state = ArmyState::default();
    state.raid = 4_000;
    state.raid_frame = 19_500;

    let legacy_tuning = BrainTuning {
        group_forces: false,
        ..BrainTuning::default()
    };
    let legacy_guard = keep_guard(&view, &profiles, &legacy_tuning, &state, &group);
    assert!(
        !legacy_guard.is_empty(),
        "legacy keep_guard ignores standing base defenses and holds units back"
    );

    let grouped_tuning = BrainTuning {
        group_forces: true,
        ..BrainTuning::default()
    };
    let grouped_guard = keep_guard(&view, &profiles, &grouped_tuning, &state, &group);
    assert!(
        grouped_guard.is_empty(),
        "GroupForces=yes should credit standing base defenses so fortified bases commit their full army, got {:?}",
        grouped_guard
    );

    // Raided lately or not, `HomeGuardPercent=` keeps that share of the
    // attack home ($7,000 of tanks: 20% keeps two), at most a third: three.
    let quiet = ArmyState::default();
    let floor = |percent: i32| {
        let tuning = BrainTuning {
            home_guard_percent: percent,
            ..BrainTuning::default()
        };
        keep_guard(&view, &profiles, &tuning, &quiet, &group).len()
    };
    assert_eq!(floor(0), 0);
    assert_eq!(floor(20), 2);
    assert_eq!(floor(90), 3);
    // With the raid, the larger of the two.
    let floored = BrainTuning {
        home_guard_percent: 20,
        ..grouped_tuning
    };
    assert_eq!(
        keep_guard(&view, &profiles, &floored, &state, &group).len(),
        2
    );
    // Without the floor (the historical commanders), the raid's guard still
    // goes past a third by one unit ($4,000 wanted, $2,310 a third: four
    // tanks, $2,800); with it, the guard stops at three.
    assert_eq!(legacy_guard.len(), 4);
    let capped = BrainTuning {
        home_guard_percent: 15,
        ..legacy_tuning
    };
    assert_eq!(
        keep_guard(&view, &profiles, &capped, &state, &group).len(),
        3
    );
}

#[test]
fn multi_tactics_two_prong_splits_fast_flank_wing_to_secondary_target() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::view::Remembered;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [General]\nBuildRefinery=GAREFN\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Weapon]\nDamage=60\nROF=40\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=400\nCost=1200\nSpeed=7\nPrimary=Weapon\n\
         [BuildingTypes]\n0=GAREFN\n1=GAPOWR\n\
         [GAREFN]\nStrength=1000\nCost=2000\nRefinery=yes\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 64);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let mtnk = sim.interner().get("MTNK").unwrap();
    let refn = sim.interner().get("GAREFN").unwrap();
    let powr = sim.interner().get("GAPOWR").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    let tanks: Vec<Own> = (1..=12u64)
        .map(|id| Own {
            type_id: mtnk,
            kind: Kind::Vehicle,
            hp: 400,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    let tank_refs: Vec<&Own> = tanks.iter().collect();
    let mut memory = Memory::default();
    memory.objects.insert(
        900,
        Remembered {
            owner: enemy,
            type_id: powr,
            cell: (50, 10),
            hp: 600,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    memory.objects.insert(
        901,
        Remembered {
            owner: enemy,
            type_id: refn,
            cell: (50, 40),
            hp: 1000,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let buildings = vec![(900u64, (50, 10), powr), (901u64, (50, 40), refn)];
    let mut state = ArmyState {
        mode: Mode::Advance,
        target: Some(900),
        target_cell: (50, 10),
        rally: (10, 10),
        wave: (1..=12u64).collect(),
        ..ArmyState::default()
    };
    let tuning = BrainTuning {
        multi_tactics: true,
        min_attack_value: 6000,
        ..BrainTuning::default()
    };
    let view = huts_view(1200, tanks.clone(), Vec::new());
    let mut orders = Orders::new(view.owner, 1200, 1200);
    let mut log = Vec::new();
    let taken = tactics::manage_flank_wing(
        &sim,
        &rules,
        &view,
        &memory,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders,
        &tank_refs,
        &buildings,
        &mut log,
    );
    assert!(
        (3..=6).contains(&taken.len()),
        "flank wing must split 3..=6 cohesive fast units, got {}",
        taken.len()
    );
    let wing = state
        .hunt
        .as_ref()
        .expect("flank wing stored in state.hunt");
    assert_eq!(
        wing.target, 901,
        "flank wing should target secondary outer refinery"
    );
    assert!(
        state.wave.len() >= 5,
        "main wave must remain strong after splitting flank wing"
    );

    // If the wing drops to 1 survivor, it returns its ID and holds it so
    // advance() cannot immediately overwrite the retreat on the same think.
    let survivor: Vec<&Own> = tanks.iter().filter(|u| u.id == taken[0]).collect();
    let mut orders2 = Orders::new(view.owner, 1230, 1230);
    let taken2 = tactics::manage_flank_wing(
        &sim,
        &rules,
        &huts_view(
            1230,
            survivor.iter().copied().cloned().collect(),
            Vec::new(),
        ),
        &memory,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders2,
        &survivor,
        &buildings,
        &mut log,
    );
    assert_eq!(
        taken2,
        vec![taken[0]],
        "retreating flank survivor must be returned so advance() cannot overwrite its retreat"
    );
    assert!(
        orders2.held(taken[0]),
        "retreating flank survivor must be held for the remainder of the think"
    );
    assert!(state.hunt.is_none());
    assert!(
        !state.hunt_fails.is_empty(),
        "ended flank wing must record cooldown entry in hunt_fails"
    );
    // The same arena with two widely separated economic targets.
    let mut mass = tanks.clone();
    for id in 13..=48 {
        let mut t = mass[0].clone();
        t.id = id;
        mass.push(t);
    }
    let mut third = memory.objects[&901].clone();
    third.cell = (15, 50);
    memory.objects.insert(902, third);
    let mut sites = buildings.clone();
    sites.push((902, (15, 50), refn));
    let mut adaptive = tuning.clone();
    adaptive.next_gen = true;

    let start = |count: u64, held: bool, docked: bool, front: bool| {
        let mut state = ArmyState {
            mode: Mode::Advance,
            target: Some(900),
            target_cell: (50, 10),
            rally: (10, 10),
            wave: (1..=count).collect(),
            ..Default::default()
        };
        let mut v = huts_view(1200, mass[..count as usize].to_vec(), Vec::new());
        let mut orders = Orders::new(v.owner, 1200, 1200);
        if held {
            orders.hold(1);
        }
        v.own[1].docked = docked;
        if front {
            state.fronts.push(crate::sim::commander_state::FrontOrder {
                target: 901,
                goal: (50, 40),
                stage: (20, 25),
                units: (101..=110).collect(),
                since: 1100,
                launch: Some(1150),
            });
        }
        let taken = tactics::manage_flank_wing(
            &sim,
            &rules,
            &v,
            &memory,
            &profiles,
            &adaptive,
            None,
            &mut state,
            &mut orders,
            &v.army().collect::<Vec<_>>(),
            &sites,
            &mut Vec::new(),
        );
        assert!(state.hunt.is_some());
        assert!(taken.len() * 2 < count as usize);
        assert!(taken.iter().all(|id| !state.wave.contains(id)));
        assert_eq!(taken.len() + state.wave.len(), count as usize);
        (v, state)
    };
    assert!(start(23, false, false, false).1.far_flank.is_none());
    assert!(start(24, false, false, false).1.far_flank.is_some());
    for (held, docked, id) in [(true, false, 1), (false, true, 2)] {
        let (_, reserved) = start(24, held, docked, false);
        assert!(reserved.far_flank.is_none());
        assert!(reserved.wave.contains(&id) && !on_flank(&reserved, id));
    }
    let (_, claimed) = start(48, false, false, true);
    assert_eq!(claimed.hunt.unwrap().target, 902);
    assert!(claimed.far_flank.is_none());
    let (mut later, mut large) = start(48, false, false, false);
    let a = large.hunt.as_ref().unwrap().clone();
    let b = large.far_flank.as_ref().unwrap().clone();
    assert_ne!(a.target, b.target);
    assert!(a.units.len() > 6 && b.units.len() > 6);
    assert!(a.units.iter().all(|id| !b.units.contains(id)));
    assert!(
        a.units
            .iter()
            .chain(&b.units)
            .all(|&id| out_with_attack(&large, id))
    );

    // A mid-turn call to defend an ally releases both wings before hunts run.
    let mut recalled = large.clone();
    set_mode(&mut recalled, Mode::Gather, 1250);
    prepare_flanks(&mut recalled, &adaptive);
    assert!(recalled.hunt.is_none() && recalled.far_flank.is_none());
    recalled.hunt = Some(a.clone());
    set_mode(&mut recalled, Mode::Advance, a.frame);
    prepare_flanks(&mut recalled, &adaptive);
    assert!(recalled.hunt.is_none());
    let mut previous = large.clone();
    previous.hunt.as_mut().unwrap().units.reverse();
    previous.mode = Mode::Retreat;
    previous.mode_frame = 1220;
    prepare_flanks(&mut previous, &adaptive);
    assert!(
        a.units
            .iter()
            .chain(&b.units)
            .all(|&id| out_with_attack(&previous, id))
    );
    previous.mode = Mode::Advance;
    previous.mode_frame = 1250;
    prepare_flanks(&mut previous, &adaptive);
    assert!(previous.hunt.is_none() && previous.far_flank.is_none());

    // Only the first wing runs into a formation. Its outermost tank is
    // the strategic representative, well away from the local fight.
    for unit in &mut later.own {
        if a.units.contains(&unit.id) {
            unit.cell = a.cell;
        }
        if b.units.contains(&unit.id) {
            unit.cell = b.cell;
        }
    }
    assert_eq!(a.cell, (50, 40));
    later.enemies = vec![enemy];
    let lead = Seen {
        id: 1000,
        owner: enemy,
        type_id: mtnk,
        kind: Kind::Vehicle,
        cell: (62, 25),
        hp: 400,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    };
    // Both buildings disappear while a single harvester is within reach of both.
    let mut cleared = large.clone();
    cleared.far_flank.as_mut().unwrap().cell = (30, 40);
    let mut after = huts_view(1240, mass.clone(), vec![]);
    after.seen.push(Seen {
        id: 1201,
        kind: Kind::Harvester,
        cell: (40, 40),
        ..lead.clone()
    });
    tactics::manage_flank_wing(
        &sim,
        &rules,
        &after,
        &Memory::default(),
        &profiles,
        &adaptive,
        None,
        &mut cleared,
        &mut Orders::new(after.owner, 1240, 1240),
        &after.army().collect::<Vec<_>>(),
        &[],
        &mut Vec::new(),
    );
    assert!(cleared.hunt.is_none());
    assert_eq!(cleared.far_flank.as_ref().unwrap().target, 1201);
    assert_eq!(cleared.far_flank.as_ref().unwrap().cell, (30, 40));
    // Remembering the miner by ID must not lead the wing out of its sector.
    for (cell, pursuing) in [((42, 40), true), ((50, 10), false)] {
        after.frame += 30;
        after.seen[0].cell = cell;
        let mut live = Memory::default();
        after.remember(&mut live);
        let mut orders = Orders::new(after.owner, after.frame.into(), after.frame);
        tactics::manage_flank_wing(
            &sim,
            &rules,
            &after,
            &live,
            &profiles,
            &adaptive,
            None,
            &mut cleared,
            &mut orders,
            &after.army().collect::<Vec<_>>(),
            &[],
            &mut Vec::new(),
        );
        assert_eq!(cleared.far_flank.is_some(), pursuing);
        if !pursuing {
            assert!(b.units.iter().all(|&id| orders.held(id)));
        }
    }
    // A guarded flank is passed over before departure. A mass at the main
    // objective must keep the wave together instead of peeling both wings off.
    for (cell, expected) in [((50, 40), Some(902)), ((50, 10), None)] {
        let mut guarded = huts_view(1200, mass.clone(), Vec::new());
        guarded.enemies = vec![enemy];
        guarded.seen.push(lead.clone());
        for i in 0..96u64 {
            guarded.add_grouped_contact(Seen {
                id: 1001 + i,
                cell: (cell.0 - 4 + (i % 10) as u16, cell.1 - 4 + (i / 10) as u16),
                ..lead.clone()
            });
        }
        let mut wave = ArmyState {
            mode: Mode::Advance,
            target: Some(900),
            target_cell: (50, 10),
            rally: (10, 10),
            wave: (1..=48).collect(),
            ..Default::default()
        };
        tactics::manage_flank_wing(
            &sim,
            &rules,
            &guarded,
            &memory,
            &profiles,
            &adaptive,
            None,
            &mut wave,
            &mut Orders::new(guarded.owner, 1200, 1200),
            &guarded.army().collect::<Vec<_>>(),
            &sites,
            &mut Vec::new(),
        );
        assert_eq!(
            wave.hunt.as_ref().map(|h| h.target),
            expected,
            "guards at {cell:?}"
        );
        assert!(wave.far_flank.is_none());
    }
    later.seen.push(lead.clone());
    for i in 0..36u16 {
        later.add_grouped_contact(Seen {
            id: 1001 + u64::from(i),
            cell: (48 + i % 6, 36 + i / 6),
            ..lead.clone()
        });
    }
    for frame in [1230, 1260] {
        later.frame = frame;
        let mut orders = Orders::new(later.owner, u64::from(frame), frame);
        tactics::manage_flank_wing(
            &sim,
            &rules,
            &later,
            &memory,
            &profiles,
            &adaptive,
            None,
            &mut large,
            &mut orders,
            &later.army().collect::<Vec<_>>(),
            &sites,
            &mut log,
        );
        if frame == 1230 {
            assert!(a.units.iter().all(|&id| orders.held(id)));
        }
        assert!(large.hunt.is_none());
        assert_eq!(large.far_flank.as_ref().unwrap().target, b.target);
    }
}

#[test]
fn multi_tactics_siege_chopper_deploys_at_standoff_and_undeploys_on_retreat() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=30\nROF=40\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [Arty]\nDamage=90\nROF=100\nRange=12\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=SCHP\n\
         [SCHP]\nStrength=300\nCost=1100\nSpeed=12\nSight=10\nConsideredAircraft=yes\nIsSimpleDeployer=yes\nDeployFire=yes\nPrimary=Gun\nSecondary=Arty\n\
         [BuildingTypes]\n0=ATESLA\n\
         [ATESLA]\nStrength=600\nCost=1500\nIsBaseDefense=yes\nPrimary=Gun\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let schp = sim.interner().get("SCHP").unwrap();
    let tesla = sim.interner().get("ATESLA").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    let profile = profiles.get(schp).unwrap();
    assert!(profile.simple_deployer);
    assert_eq!(profile.deployed_range, 12);

    let chopper = Own {
        type_id: schp,
        kind: Kind::Air,
        hp: 300,
        category: EntityCategory::Unit,
        deployed: false,
        ..engineer_at(1, (10, 10))
    };
    let defense = Seen {
        id: 500,
        owner: enemy,
        type_id: tesla,
        kind: Kind::Defense,
        cell: (20, 10),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    };
    let mut state = ArmyState {
        mode: Mode::Advance,
        ..ArmyState::default()
    };
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let mut view = huts_view(500, vec![chopper.clone()], Vec::new());
    view.seen.push(defense);
    let mut orders = Orders::new(view.owner, 500, 500);
    tactics::manage_siege_choppers(
        &sim,
        &view,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        &mut Vec::new(),
    );
    let deployed_cmd = orders
        .groups()
        .iter()
        .flatten()
        .any(|env| matches!(env.payload, Command::DeployMcv { entity_id: 1 }));
    assert!(
        deployed_cmd,
        "undeployed Siege Chopper over clear land within artillery range must deploy"
    );

    let mobile = BrainTuning {
        multi_tactics: true,
        next_gen: true,
        kite_air: true,
        ..Default::default()
    };
    // A pair of flying choppers must not qualify the group for the
    // two-artillery shortcut to launching an assault.
    let second = Own { id: 2, ..chopper.clone() };
    let pair = [&chopper, &second];
    assert!(formation::has_siege_pair(&pair, &profiles, &tuning));
    assert!(!formation::has_siege_pair(&pair, &profiles, &mobile));
    let mut air_orders = Orders::new(view.owner, 500, 500);
    let mut flying = ArmyState::default();
    tactics::manage_siege_choppers(
        &sim, &view, &profiles, &mobile, &mut flying, &mut air_orders, &mut Vec::new(),
    );
    assert!(air_orders.groups().is_empty() && !air_orders.held(1));
    view.own[0].deployed = true;
    tactics::manage_siege_choppers(
        &sim, &view, &profiles, &mobile, &mut flying, &mut air_orders, &mut Vec::new(),
    );
    assert!(air_orders.held(1));
    assert!(air_orders.groups().iter().flatten().any(|env|
        matches!(env.payload, Command::DeployMcv { entity_id: 1 })));

    // On Retreat, a deployed Siege Chopper must pack back up.
    state.mode = Mode::Retreat;
    let mut deployed_chopper = chopper;
    deployed_chopper.deployed = true;
    let view_retreat = huts_view(620, vec![deployed_chopper], Vec::new());
    let mut orders_retreat = Orders::new(view_retreat.owner, 620, 620);
    tactics::manage_siege_choppers(
        &sim,
        &view_retreat,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_retreat,
        &mut Vec::new(),
    );
    let undeploy_cmd = orders_retreat
        .groups()
        .iter()
        .flatten()
        .any(|env| matches!(env.payload, Command::DeployMcv { entity_id: 1 }));
    assert!(
        undeploy_cmd,
        "deployed Siege Chopper must undeploy on Retreat"
    );
}

#[test]
fn multi_tactics_floating_disc_drains_safe_power_plant_and_skips_heavy_aa() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::view::Remembered;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [DiskLaser]\nDamage=90\nROF=80\nRange=7\nWarhead=AP\nProjectile=SHELL\n\
         [DiskDrain]\nDamage=1\nROF=50\nRange=2\nWarhead=AP\nProjectile=SHELL\nDrainWeapon=yes\n\
         [AA]\nDamage=200\nROF=10\nRange=10\nWarhead=AP\nProjectile=AAPROJ\n\
         [SHELL]\nAG=yes\n\
         [AAPROJ]\nAA=yes\nAG=no\n\
         [VehicleTypes]\n0=DISK\n\
         [DISK]\nStrength=600\nCost=1750\nSpeed=15\nConsideredAircraft=yes\nPrimary=DiskLaser\nSecondary=DiskDrain\n\
         [BuildingTypes]\n0=GAPOWR\n1=NASAM\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\nDrainable=yes\n\
         [NASAM]\nStrength=600\nCost=1000\nIsBaseDefense=yes\nPrimary=AA\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let disk = sim.interner().get("DISK").unwrap();
    let powr = sim.interner().get("GAPOWR").unwrap();
    let sam = sim.interner().get("NASAM").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    assert!(profiles.get(disk).unwrap().drains_buildings);
    let discs: Vec<Own> = (1..=2u64)
        .map(|id| Own {
            type_id: disk,
            kind: Kind::Air,
            hp: 600,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    let disc_refs: Vec<&Own> = discs.iter().collect();
    let mut memory = Memory::default();
    // Safe power plant at (22, 10)
    memory.objects.insert(
        700,
        Remembered {
            owner: enemy,
            type_id: powr,
            cell: (22, 10),
            hp: 600,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    // Heavily AA-defended power plant at (22, 30)
    memory.objects.insert(
        701,
        Remembered {
            owner: enemy,
            type_id: powr,
            cell: (22, 30),
            hp: 600,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    for aa_id in 800..806u64 {
        memory.objects.insert(
            aa_id,
            Remembered {
                owner: enemy,
                type_id: sam,
                cell: (22, 30),
                hp: 600,
                seen: 100,
                building: true,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }
    let buildings = vec![(700u64, (22, 10), powr), (701u64, (22, 30), powr)];
    let mut view = huts_view(300, discs.clone(), Vec::new());
    view.seen.push(Seen {
        id: 700,
        owner: enemy,
        type_id: powr,
        kind: Kind::Building,
        cell: (22, 10),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut state = ArmyState::default();
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let mut orders = Orders::new(view.owner, 300, 300);
    let assigned = tactics::manage_drain_fliers(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders,
        &disc_refs,
        &buildings,
        false,
        &mut Vec::new(),
    );
    assert_eq!(assigned.len(), 2);
    assert!(
        orders
            .groups()
            .iter()
            .flatten()
            .any(|env| matches!(env.payload, Command::Attack { target_id: 700, .. })),
        "Floating Discs must attack the AA-safe Power Plant"
    );

    // If ONLY the AA-heavy Power Plant exists, discs refuse the suicide drain.
    memory.objects.remove(&700);
    let mut orders_aa = Orders::new(view.owner, 330, 330);
    let assigned_aa = tactics::manage_drain_fliers(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders_aa,
        &disc_refs,
        &[(701u64, (22, 30), powr)],
        false,
        &mut Vec::new(),
    );
    assert!(
        assigned_aa.is_empty(),
        "Floating Discs must refuse power plant covered by overwhelming AA"
    );
}

#[test]
fn multi_tactics_spy_disguises_then_infiltrates_and_c4_sabotages_building() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n1=Snap\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Snap]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nMakesDisguise=yes\n\
         [MakeupKit]\nDamage=1\nROF=100\nRange=-2\nWarhead=Snap\nProjectile=SHELL\n\
         [Pistols]\nDamage=100\nROF=20\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [InfantryTypes]\n0=SPY\n1=E1\n2=DOG\n3=TANY\n\
         [SPY]\nStrength=100\nCost=1000\nSpeed=4\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nPermaDisguise=yes\nPrimary=MakeupKit\n\
         [E1]\nStrength=100\nCost=200\nSpeed=4\nPrimary=Pistols\n\
         [DOG]\nStrength=100\nCost=200\nSpeed=8\nDetectDisguise=yes\nPrimary=Pistols\n\
         [TANY]\nStrength=200\nCost=1500\nSpeed=6\nC4=yes\nPrimary=Pistols\n\
         [BuildingTypes]\n0=GAPOWR\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\nSpyable=yes\nCanC4=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let spy_ty = sim.interner().get("SPY").unwrap();
    let e1_ty = sim.interner().get("E1").unwrap();
    let dog_ty = sim.interner().get("DOG").unwrap();
    let tany_ty = sim.interner().get("TANY").unwrap();
    let powr_ty = sim.interner().get("GAPOWR").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    assert!(profiles.get(spy_ty).unwrap().spy);
    assert_eq!(profiles.get(spy_ty).unwrap().kind, Kind::Other);
    assert!(profiles.get(tany_ty).unwrap().c4);
    assert!(profiles.get(powr_ty).unwrap().spyable);
    assert!(profiles.get(powr_ty).unwrap().can_c4);
    assert!(profiles.get(dog_ty).unwrap().detect_disguise);

    let spy_raw = Own {
        type_id: spy_ty,
        kind: Kind::Other,
        hp: 100,
        category: EntityCategory::Infantry,
        disguised_as_enemy: false,
        ..engineer_at(10, (8, 8))
    };
    let enemy_inf = Seen {
        id: 200,
        owner: enemy,
        type_id: e1_ty,
        kind: Kind::Infantry,
        cell: (25, 25),
        hp: 100,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    };
    let enemy_powr = Seen {
        id: 300,
        owner: enemy,
        type_id: powr_ty,
        kind: Kind::Building,
        cell: (25, 10),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    };
    let buildings = vec![(300u64, (25, 10), powr_ty)];
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let mut state = ArmyState {
        mode: Mode::Advance,
        rally: (8, 8),
        ..ArmyState::default()
    };

    // Undisguised Spy must disguise as visible enemy infantry first (Attack).
    let mut view1 = huts_view(400, vec![spy_raw.clone()], Vec::new());
    view1.seen.push(enemy_inf);
    let mut orders1 = Orders::new(view1.owner, 400, 400);
    tactics::manage_spies(
        &sim,
        &rules,
        &view1,
        &Memory::default(),
        &profiles,
        &tuning,
        &mut state,
        &mut orders1,
        &buildings,
        &mut Vec::new(),
    );
    assert!(
        orders1.groups().iter().flatten().any(|env| matches!(
            env.payload,
            Command::Attack {
                attacker_id: 10,
                target_id: 200
            }
        )),
        "undisguised Spy must disguise as visible enemy infantry first"
    );

    // Disguised Spy with no detector near target must infiltrate via CaptureBuilding.
    let mut spy_disguised = spy_raw;
    spy_disguised.disguised_as_enemy = true;
    let view2 = huts_view(430, vec![spy_disguised.clone()], Vec::new());
    let mut orders2 = Orders::new(view2.owner, 430, 430);
    tactics::manage_spies(
        &sim,
        &rules,
        &view2,
        &Memory::default(),
        &profiles,
        &tuning,
        &mut state,
        &mut orders2,
        &buildings,
        &mut Vec::new(),
    );
    assert!(
        orders2.groups().iter().flatten().any(|env| matches!(
            env.payload,
            Command::CaptureBuilding {
                engineer_id: 10,
                target_building_id: 300
            }
        )),
        "disguised Spy must infiltrate spyable enemy Power Plant"
    );

    // Disguised Spy with an Attack Dog camping right beside the Power Plant must NOT walk in.
    let mut view3 = huts_view(460, vec![spy_disguised], Vec::new());
    view3.seen.push(Seen {
        id: 201,
        owner: enemy,
        type_id: dog_ty,
        kind: Kind::Infantry,
        cell: (25, 12),
        hp: 100,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut orders3 = Orders::new(view3.owner, 460, 460);
    tactics::manage_spies(
        &sim,
        &rules,
        &view3,
        &Memory::default(),
        &profiles,
        &tuning,
        &mut state,
        &mut orders3,
        &buildings,
        &mut Vec::new(),
    );
    assert!(
        !orders3
            .groups()
            .iter()
            .flatten()
            .any(|env| matches!(env.payload, Command::CaptureBuilding { .. })),
        "Spy must hold off when a disguise detector camps beside the target"
    );

    // C4 commando adjacent to CanC4 building during Advance emits PlantC4.
    let tanya = Own {
        type_id: tany_ty,
        kind: Kind::Infantry,
        hp: 200,
        category: EntityCategory::Infantry,
        ..engineer_at(20, (22, 10))
    };
    let mut view4 = huts_view(500, vec![tanya.clone()], Vec::new());
    view4.seen.push(enemy_powr);
    let mut orders4 = Orders::new(view4.owner, 500, 500);
    tactics::manage_c4(
        &sim,
        &rules,
        &view4,
        &profiles,
        &tuning,
        &mut state,
        &mut orders4,
        &[&tanya],
        &mut Vec::new(),
    );
    assert!(
        orders4.groups().iter().flatten().any(|env| matches!(
            env.payload,
            Command::PlantC4 {
                attacker_id: 20,
                target_building_id: 300
            }
        )),
        "C4 commando must plant C4 on adjacent CanC4 enemy building"
    );
}

#[test]
fn multi_tactics_siege_chopper_transition_occupancy_and_wasm_domain() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::view::View;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=30\nROF=40\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [Arty]\nDamage=90\nROF=100\nRange=12\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=SCHP\n1=MTNK\n\
         [SCHP]\nStrength=300\nCost=1100\nSpeed=12\nSight=10\nConsideredAircraft=yes\nIsSimpleDeployer=yes\nDeployFire=yes\nPrimary=Gun\nSecondary=Arty\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nPrimary=Gun\n\
         [BuildingTypes]\n0=ATESLA\n\
         [ATESLA]\nStrength=600\nCost=1500\nIsBaseDefense=yes\nPrimary=Gun\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let schp_id = sim
        .spawn_object("SCHP", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let tesla_id = sim
        .spawn_object("ATESLA", "Americans", 18, 10, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);

    // 1. Mid-transition (landing_for_deploy): View::read(..., true) must report
    // deploy_transitioning=true, deployed=false; manage_siege_choppers must ONLY hold
    // and NOT emit Attack or a second DeployMcv.
    crate::sim::commander_bridge::fixtures::request_landing_for_deploy(
        sim.entity_mut_for_test(schp_id).unwrap(),
    );
    let view_mid = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    let own_mid = view_mid.own.iter().find(|u| u.id == schp_id).unwrap();
    assert!(!own_mid.deployed, "landing_for_deploy must not count as fully deployed");
    assert!(own_mid.deploy_transitioning, "landing_for_deploy must set deploy_transitioning");

    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let mut state = ArmyState {
        mode: Mode::Advance,
        ..ArmyState::default()
    };
    let mut orders_mid = Orders::new(owner, 500, 500);
    tactics::manage_siege_choppers(
        &sim,
        &view_mid,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_mid,
        &mut Vec::new(),
    );
    assert!(
        orders_mid.groups().is_empty(),
        "transitioning Siege Chopper must not receive Attack or DeployMcv orders"
    );
    assert!(
        orders_mid.held(schp_id),
        "transitioning Siege Chopper must be held"
    );

    // MultiTactics=no must NOT mark simple deployers as deployed or transitioning.
    let view_off = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let own_off = view_off.own.iter().find(|u| u.id == schp_id).unwrap();
    assert!(!own_off.deployed && !own_off.deploy_transitioning);

    // 2. Fully deployed: attacks defense in range and holds.
    {
        let e = sim.entity_mut_for_test(schp_id).unwrap();
        crate::sim::commander_bridge::fixtures::clear_landing_for_deploy(e);
        crate::sim::commander_bridge::fixtures::set_unit_deployed(e, 1);
    }
    let view_dep = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    let own_dep = view_dep.own.iter().find(|u| u.id == schp_id).unwrap();
    assert!(own_dep.deployed && !own_dep.deploy_transitioning);
    let mut orders_dep = Orders::new(owner, 530, 530);
    tactics::manage_siege_choppers(
        &sim,
        &view_dep,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_dep,
        &mut Vec::new(),
    );
    assert!(
        orders_dep.groups().iter().flatten().any(|env| matches!(
            env.payload,
            Command::Attack {
                attacker_id,
                target_id
            } if attacker_id == schp_id && target_id == tesla_id
        )),
        "fully deployed Siege Chopper must attack defense in artillery range"
    );

    // 2b. Deployed chopper with no target nearby tracks SIEGE_IDLE in state.orders
    // and undeploys after 90 idle frames.
    let mut view_idle = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    view_idle.seen.clear();
    view_idle.frame = 600;
    let mut orders_idle1 = Orders::new(owner, 600, 600);
    tactics::manage_siege_choppers(
        &sim,
        &view_idle,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_idle1,
        &mut Vec::new(),
    );
    assert!(
        orders_idle1.groups().is_empty() && orders_idle1.held(schp_id),
        "newly idle Siege Chopper must wait 90 frames before undeploying"
    );
    view_idle.frame = 700;
    let mut orders_idle2 = Orders::new(owner, 700, 700);
    tactics::manage_siege_choppers(
        &sim,
        &view_idle,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_idle2,
        &mut Vec::new(),
    );
    assert!(
        orders_idle2.groups().iter().flatten().any(
            |env| matches!(env.payload, Command::DeployMcv { entity_id } if entity_id == schp_id)
        ),
        "Siege Chopper idle for >= 90 frames must undeploy via SIEGE_IDLE hysteresis"
    );

    // 3. Flying chopper hovering over an occupied ground cell must NOT deploy.
    {
        let e = sim.entity_mut_for_test(schp_id).unwrap();
        crate::sim::commander_bridge::fixtures::set_unit_deployed(e, 0);
    }
    state.orders.remove(&schp_id);
    sim.spawn_object("MTNK", "Russians", 11, 10, 0, &rules).unwrap();
    let mut view_occ = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    view_occ.frame = 850;
    view_occ
        .own
        .iter_mut()
        .find(|u| u.id == schp_id)
        .unwrap()
        .cell = (11, 10);
    let mut orders_occ = Orders::new(owner, 850, 850);
    tactics::manage_siege_choppers(
        &sim,
        &view_occ,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_occ,
        &mut Vec::new(),
    );
    assert!(
        !orders_occ.groups().iter().flatten().any(
            |env| matches!(env.payload, Command::DeployMcv { entity_id } if entity_id == schp_id)
        ),
        "Siege Chopper must not deploy onto an occupied ground cell"
    );

    // 4. Wasm DOMAIN_ABILITIES claim suppresses manage_siege_choppers.
    let schp2 = sim
        .spawn_object("SCHP", "Russians", 12, 10, 0, &rules)
        .unwrap();
    assert_eq!(
        sim.claim_for_test(
            "Russians",
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES as u8,
            &rules
        ),
        vera20k_wasm_ext_abi::Status::Ok
    );
    let mut view_wasm = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    view_wasm.frame = 900;
    let mut orders_wasm = Orders::new(owner, 900, 900);
    tactics::manage_siege_choppers(
        &sim,
        &view_wasm,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_wasm,
        &mut Vec::new(),
    );
    assert!(
        !orders_wasm.groups().iter().flatten().any(
            |env| matches!(env.payload, Command::DeployMcv { entity_id } if entity_id == schp2)
        ),
        "Wasm DOMAIN_ABILITIES claim must suppress Siege Chopper deploy commands"
    );
}

#[test]
fn multi_tactics_flank_wing_excludes_slow_fliers_and_deployed_choppers() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::view::Remembered;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=40\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=ZEP\n1=SCHP\n\
         [ZEP]\nStrength=2000\nCost=2000\nSpeed=5\nConsideredAircraft=yes\nPrimary=Gun\n\
         [SCHP]\nStrength=300\nCost=1100\nSpeed=12\nConsideredAircraft=yes\nIsSimpleDeployer=yes\nDeployFire=yes\nPrimary=Gun\nSecondary=Gun\n\
         [BuildingTypes]\n0=GAREFN\n1=GAPOWR\n\
         [GAREFN]\nStrength=1000\nCost=2000\nRefinery=yes\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 60);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let zep = sim.interner().get("ZEP").unwrap();
    let schp = sim.interner().get("SCHP").unwrap();
    let refn = sim.interner().get("GAREFN").unwrap();
    let powr = sim.interner().get("GAPOWR").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    // 6 slow Kirovs (Speed=5) + 4 deployed Siege Choppers: NONE may be drafted as fast flankers!
    let mut units: Vec<Own> = (1..=6u64)
        .map(|id| Own {
            type_id: zep,
            kind: Kind::Air,
            hp: 2000,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    for id in 7..=10u64 {
        units.push(Own {
            type_id: schp,
            kind: Kind::Air,
            hp: 300,
            category: EntityCategory::Unit,
            deployed: true,
            ..engineer_at(id, (10, 10))
        });
    }
    let unit_refs: Vec<&Own> = units.iter().collect();
    let mut memory = Memory::default();
    memory.objects.insert(
        900,
        Remembered {
            owner: enemy,
            type_id: powr,
            cell: (48, 48),
            hp: 600,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    memory.objects.insert(
        901,
        Remembered {
            owner: enemy,
            type_id: refn,
            cell: (48, 12),
            hp: 1000,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let buildings = vec![(900u64, (48, 48), powr), (901u64, (48, 12), refn)];
    let mut state = ArmyState {
        mode: Mode::Advance,
        target: Some(900),
        target_cell: (48, 48),
        rally: (10, 10),
        wave: (1..=10).collect(),
        ..ArmyState::default()
    };
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let view = huts_view(1200, units.clone(), Vec::new());
    let mut orders = Orders::new(view.owner, 1200, 1200);
    let taken = tactics::manage_flank_wing(
        &sim,
        &rules,
        &view,
        &memory,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders,
        &unit_refs,
        &buildings,
        &mut Vec::new(),
    );
    assert!(
        taken.is_empty(),
        "slow Kirovs (Speed=5) and deployed Siege Choppers must not be drafted into a fast flank wing"
    );
}

#[test]
fn multi_tactics_drain_fliers_per_disc_ordering_retreat_and_drainable_checks() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::view::Remembered;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [DiskDrain]\nDamage=1\nROF=50\nRange=2\nWarhead=AP\nProjectile=SHELL\nDrainWeapon=yes\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=DISK\n\
         [DISK]\nStrength=600\nCost=1750\nSpeed=15\nConsideredAircraft=yes\nPrimary=DiskDrain\n\
         [BuildingTypes]\n0=GAPOWR\n1=CAPOWR\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\nDrainable=yes\n\
         [CAPOWR]\nStrength=600\nCost=800\nPower=200\nDrainable=no\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 60);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let disk = sim.interner().get("DISK").unwrap();
    let gapowr = sim.interner().get("GAPOWR").unwrap();
    let capowr = sim.interner().get("CAPOWR").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    assert!(profiles.get(gapowr).unwrap().drainable);
    assert!(!profiles.get(capowr).unwrap().drainable);

    // Disc 1 is right beside GAPOWR (40, 10); Disc 2 is far away at home (4, 10).
    let d1 = Own {
        type_id: disk,
        kind: Kind::Air,
        hp: 600,
        category: EntityCategory::Unit,
        ..engineer_at(1, (38, 10))
    };
    let d2 = Own {
        type_id: disk,
        kind: Kind::Air,
        hp: 600,
        category: EntityCategory::Unit,
        ..engineer_at(2, (4, 10))
    };
    let discs = vec![d1, d2];
    let disc_refs: Vec<&Own> = discs.iter().collect();
    let mut memory = Memory::default();
    memory.objects.insert(
        700,
        Remembered {
            owner: enemy,
            type_id: gapowr,
            cell: (40, 10),
            hp: 600,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let mut view = huts_view(300, discs.clone(), Vec::new());
    view.seen.push(Seen {
        id: 700,
        owner: enemy,
        type_id: gapowr,
        kind: Kind::Building,
        cell: (40, 10),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let mut state = ArmyState {
        mode: Mode::Advance,
        ..ArmyState::default()
    };
    let mut orders = Orders::new(view.owner, 300, 300);
    let assigned = tactics::manage_drain_fliers(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders,
        &disc_refs,
        &[(700u64, (40, 10), gapowr)],
        false,
        &mut Vec::new(),
    );
    assert_eq!(assigned, vec![1, 2]);
    assert!(
        orders.groups().iter().flatten().any(|env| matches!(
            env.payload,
            Command::Attack {
                attacker_id: 1,
                target_id: 700
            }
        )),
        "Disc 1 already near target must keep attacking (not pulled off by Disc 2 centroid)"
    );
    assert!(
        orders
            .groups()
            .iter()
            .flatten()
            .any(|env| matches!(env.payload, Command::Move { entity_id: 2, .. })),
        "Disc 2 far from target must move toward the drain target"
    );

    // Non-drainable CAPOWR must be skipped.
    let mut orders_capowr = Orders::new(view.owner, 330, 330);
    let assigned_capowr = tactics::manage_drain_fliers(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders_capowr,
        &disc_refs,
        &[(701u64, (40, 10), capowr)],
        false,
        &mut Vec::new(),
    );
    assert!(assigned_capowr.is_empty(), "non-Drainable CAPOWR must be skipped");

    // Mode::Retreat and raided==true must both skip drain sorties.
    let mut orders_raid = Orders::new(view.owner, 360, 360);
    assert!(
        tactics::manage_drain_fliers(
            &sim,
            &view,
            &memory,
            &profiles,
            &tuning,
            None,
            &mut state,
            &mut orders_raid,
            &disc_refs,
            &[(700u64, (40, 10), gapowr)],
            true,
            &mut Vec::new(),
        )
        .is_empty(),
        "drain sorties must skip while base is raided"
    );
    state.mode = Mode::Retreat;
    let mut orders_ret = Orders::new(view.owner, 390, 390);
    assert!(
        tactics::manage_drain_fliers(
            &sim,
            &view,
            &memory,
            &profiles,
            &tuning,
            None,
            &mut state,
            &mut orders_ret,
            &disc_refs,
            &[(700u64, (40, 10), gapowr)],
            false,
            &mut Vec::new(),
        )
        .is_empty(),
        "drain sorties must skip during Mode::Retreat"
    );
}

#[test]
fn multi_tactics_spy_falls_back_to_unguarded_target_when_top_target_has_dog() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [MakeupKit]\nDamage=1\nROF=100\nRange=-2\nWarhead=AP\nProjectile=SHELL\n\
         [Pistols]\nDamage=50\nROF=20\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=CAR\n[CAR]\nCrusher=yes\nStrength=300\nPrimary=Pistols\n         [InfantryTypes]\n0=SPY\n1=DOG\n\
         [SPY]\nStrength=100\nCost=1000\nSpeed=4\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nPermaDisguise=yes\nPrimary=MakeupKit\n\
         [DOG]\nStrength=100\nCost=200\nSpeed=8\nDetectDisguise=yes\nPrimary=Pistols\n\
         [BuildingTypes]\n0=GAPOWR\n1=GAREFN\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\nSpyable=yes\n\
         [GAREFN]\nStrength=1000\nCost=2000\nRefinery=yes\nSpyable=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let spy_ty = sim.interner().get("SPY").unwrap();
    let dog_ty = sim.interner().get("DOG").unwrap();
    let powr_ty = sim.interner().get("GAPOWR").unwrap();
    let refn_ty = sim.interner().get("GAREFN").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    let spy_disguised = Own {
        type_id: spy_ty,
        kind: Kind::Other,
        hp: 100,
        category: EntityCategory::Infantry,
        disguised_as_enemy: true,
        ..engineer_at(10, (8, 20))
    };
    // Top-priority Power Plant (300) at (25, 10) has a Dog right beside it at (25, 12);
    // secondary Refinery (301) at (25, 30) is completely unguarded.
    let mut view = huts_view(500, vec![spy_disguised], Vec::new());
    view.seen.push(Seen {
        id: 201,
        owner: enemy,
        type_id: dog_ty,
        kind: Kind::Infantry,
        cell: (25, 12),
        hp: 100,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let buildings = vec![(300u64, (25, 10), powr_ty), (301u64, (25, 30), refn_ty)];
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };
    let mut state = ArmyState {
        mode: Mode::Advance,
        rally: (8, 20),
        ..ArmyState::default()
    };
    let mut orders = Orders::new(view.owner, 500, 500);
    tactics::manage_spies(
        &sim,
        &rules,
        &view,
        &Memory::default(),
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        &buildings,
        &mut Vec::new(),
    );
    assert!(
        orders.groups().iter().flatten().any(|env| matches!(
            env.payload,
            Command::CaptureBuilding {
                engineer_id: 10,
                target_building_id: 301
            }
        )),
        "Spy must fall back to unguarded Spyable refinery when top Power Plant has a dog"
    );
    let mut adaptive=tuning.clone();
    adaptive.next_gen=true;
    // A detector eight cells from the objective blocks the last leg.
    view.seen[0].cell = (33, 10);
    state.orders.clear();
    let mut orders = Orders::new(view.owner, 550, 550);
    tactics::manage_spies(&sim, &rules, &view, &Memory::default(), &profiles, &adaptive,
        &mut state, &mut orders, &buildings, &mut Vec::new());
    assert!(orders.groups().iter().flatten().any(|env| matches!(
        env.payload, Command::CaptureBuilding { engineer_id: 10, target_building_id: 301 }
    )));
    view.seen[0].cell=(17,16);
    view.seen.push(Seen{id:202,kind:Kind::Vehicle,cell:(11,25),type_id:sim.interner().get("CAR").unwrap(),..view.seen[0].clone()});
    let mut orders=Orders::new(view.owner,600,600);
    tactics::manage_spies(&sim,&rules,&view,&Memory::default(),&profiles,&adaptive,&mut state,&mut orders,
        &[(301,(33,20),refn_ty)],&mut Vec::new());
    assert!(orders.groups().iter().flatten().any(|env|matches!(env.payload,
        Command::Move{entity_id:10,target_rx:x,target_ry:y}
        if distance_to_way_sq((11,25),(8,20),(x,y))>=9 && distance_sq((17,16),(x,y))>36)));

}

#[test]
fn multi_tactics_superweapon_safety_allies_invulnerable_footprints_and_bridges() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::view::{AlliedObject, Remembered};

    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
             [SHELL]\nAG=yes\n\
             [InfantryTypes]\n0=E1\n\
             [E1]\nStrength=100\nCost=200\nSpeed=4\nOrganic=yes\nPrimary=Gun\n\
             [VehicleTypes]\n0=MTNK\n1=SQUID\n\
             [MTNK]\nStrength=400\nCost=1000\nSpeed=7\nPrimary=Gun\n\
             [SQUID]\nStrength=200\nCost=1000\nSpeed=7\nOrganic=yes\nPrimary=Gun\n\
             [BuildingTypes]\n0=NACNST\n\
             [NACNST]\nStrength=1000\nCost=3000\n",
        ),
        &crate::rules::ini_parser::IniFile::from_str("[NACNST]\nFoundation=4x4\n"),
    )
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let e1 = sim.interner().get("E1").unwrap();
    let mtnk = sim.interner().get("MTNK").unwrap();
    let squid = sim.interner().get("SQUID").unwrap();
    let cnst = sim.interner().get("NACNST").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    // 1. Allied infantry and Organic non-infantry inside 3x3 both trigger safety check.
    let mut view = huts_view(500, Vec::new(), Vec::new());
    view.map_size = (40, 40);
    view.allies.push(AlliedObject {
        cell: (11, 10),
        category: EntityCategory::Infantry,
        type_id: e1,
    });
    assert!(
        tactics::friendly_infantry_in_3x3(&view, &profiles, (10, 10)),
        "allied infantry in 3x3 must trigger safety check"
    );
    view.allies.clear();
    view.own.push(Own {
        type_id: squid,
        kind: Kind::Vehicle,
        hp: 200,
        category: EntityCategory::Unit,
        ..engineer_at(50, (10, 11))
    });
    assert!(
        tactics::friendly_infantry_in_3x3(&view, &profiles, (10, 10)),
        "own Organic=yes vehicle in 3x3 must trigger safety check"
    );

    // 2. Invulnerable enemy tanks skipped; allied tank inside enemy cluster blocks Chrono-sink.
    let mut view_sink = huts_view(500, Vec::new(), Vec::new());
    for id in 1..=3u64 {
        view_sink.seen.push(Seen {
            id,
            owner: enemy,
            type_id: mtnk,
            kind: Kind::Vehicle,
            cell: (20, 20),
            hp: 400,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: true,
        });
    }
    assert!(
        superweapons::find_enemy_armor_cluster_for_test(&view_sink, &profiles).is_none(),
        "invulnerable enemy armor must not be selected for Chrono-sink"
    );
    for e in &mut view_sink.seen {
        e.invulnerable = false;
    }
    view_sink.allies.push(AlliedObject {
        cell: (21, 20),
        category: EntityCategory::Unit,
        type_id: mtnk,
    });
    assert!(
        superweapons::find_enemy_armor_cluster_for_test(&view_sink, &profiles).is_none(),
        "allied unit inside enemy 3x3 must block Chrono-sink"
    );

    // 3. Invulnerable friendly tanks skipped by find_friendly_chrono_cluster.
    let invuln_tanks: Vec<Own> = (1..=3u64)
        .map(|id| Own {
            type_id: mtnk,
            kind: Kind::Vehicle,
            hp: 400,
            category: EntityCategory::Unit,
            invulnerable: true,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    let invuln_refs: Vec<&Own> = invuln_tanks.iter().collect();
    let view_drop = huts_view(500, invuln_tanks.clone(), Vec::new());
    assert!(
        superweapons::find_friendly_chrono_cluster_for_test(&view_drop, &profiles, &invuln_refs)
            .is_none(),
        "invulnerable friendly tanks must be skipped by Chronosphere drop"
    );

    // 4. 4x4 building at top-left (10, 10) occupies 10..=13 x 10..=13, so landing
    // center (14, 14) (box 13..=15 x 13..=15) overlaps at (13, 13) and MUST be rejected;
    // (15, 14) (box 14..=16 x 13..=15) is clear; visible enemy unit at (16, 14) blocks (15, 14).
    let mut memory = Memory::default();
    memory.explored_width = 5;
    memory.explored = vec![u64::MAX; 4];
    memory.objects.insert(
        900,
        Remembered {
            owner: enemy,
            type_id: cnst,
            cell: (10, 10),
            hp: 1000,
            seen: 100,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let mut view_land = huts_view(500, Vec::new(), Vec::new());
    view_land.map_size = (40, 40);
    assert!(
        !superweapons::is_clear_land_3x3_for_test(&sim, &rules, &view_land, &memory, (14, 14)),
        "4x4 building at (10,10) must reject 3x3 landing centered at (14,14)"
    );
    assert!(
        superweapons::is_clear_land_3x3_for_test(&sim, &rules, &view_land, &memory, (15, 14)),
        "3x3 landing centered at (15,14) clears 4x4 building at (10,10)"
    );
    view_land.seen.push(Seen {
        id: 77,
        owner: enemy,
        type_id: mtnk,
        kind: Kind::Vehicle,
        cell: (16, 14),
        hp: 400,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    assert!(
        !superweapons::is_clear_land_3x3_for_test(&sim, &rules, &view_land, &memory, (15, 14)),
        "visible enemy unit inside 3x3 must reject landing center"
    );

    // 5. Water cell carrying a structural bridge must be rejected by is_pure_water_3x3.
    let water_rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n",
    ))
    .unwrap();
    let mut water_sim = rival_arena_with_size(&water_rules, 8, 24);
    crate::sim::arena_fixture::flood(
        &mut water_sim,
        &water_rules,
        24,
        (0..24).flat_map(|y| (0..24).map(move |x| (x, y))),
    );
    assert!(
        superweapons::is_pure_water_3x3_for_test(&water_sim, (10, 10)),
        "pure water 3x3 must be accepted"
    );
    water_sim
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(11, 10)
        .unwrap()
        .bridge_facts
        .raw_flags |= crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    assert!(
        !superweapons::is_pure_water_3x3_for_test(&water_sim, (10, 10)),
        "bridged water cell inside 3x3 must be rejected for Chrono-sink"
    );

    // 6. find_friendly_chrono_cluster rejects 3x3 boxes containing own Harvester,
    // own MCV, or allied vehicles, and accepts once bystanders are clear.
    let good_tanks: Vec<Own> = (101..=103u64)
        .map(|id| Own {
            type_id: mtnk,
            kind: Kind::Vehicle,
            hp: 400,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    let good_refs: Vec<&Own> = good_tanks.iter().collect();
    let mut with_harv = good_tanks.clone();
    with_harv.push(Own {
        type_id: mtnk,
        kind: Kind::Harvester,
        hp: 1000,
        category: EntityCategory::Unit,
        ..engineer_at(200, (11, 10))
    });
    assert!(
        superweapons::find_friendly_chrono_cluster_for_test(
            &huts_view(500, with_harv, Vec::new()),
            &profiles,
            &good_refs,
        )
        .is_none(),
        "Chronosphere must not warp an own Harvester sitting inside the 3x3 box"
    );
    let mut with_mcv = good_tanks.clone();
    with_mcv.push(Own {
        type_id: mtnk,
        kind: Kind::Mcv,
        hp: 1000,
        category: EntityCategory::Unit,
        ..engineer_at(201, (9, 10))
    });
    assert!(
        superweapons::find_friendly_chrono_cluster_for_test(
            &huts_view(500, with_mcv, Vec::new()),
            &profiles,
            &good_refs,
        )
        .is_none(),
        "Chronosphere must not warp an own MCV sitting inside the 3x3 box"
    );
    let mut view_ally_veh = huts_view(500, good_tanks.clone(), Vec::new());
    view_ally_veh.allies.push(AlliedObject {
        cell: (10, 11),
        category: EntityCategory::Unit,
        type_id: mtnk,
    });
    assert!(
        superweapons::find_friendly_chrono_cluster_for_test(&view_ally_veh, &profiles, &good_refs)
            .is_none(),
        "Chronosphere must not warp an allied vehicle sitting inside the 3x3 box"
    );
    view_ally_veh.allies.clear();
    assert!(
        superweapons::find_friendly_chrono_cluster_for_test(&view_ally_veh, &profiles, &good_refs)
            .is_some(),
        "Chronosphere accepts 3 clean combat vehicles once bystanders are gone"
    );

    // 7. try_iron_curtain refuses to shield advancing armor when an enemy tank overlaps the 3x3.
    let ic_rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [SuperWeaponTypes]\n0=IronCurtainSpecial\n\
         [IronCurtainSpecial]\nType=IronCurtain\nRechargeTime=5\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=APOC\n\
         [APOC]\nStrength=800\nCost=1750\nSpeed=4\nPrimary=Gun\n",
    ))
    .unwrap();
    let mut ic_sim = rival_arena_with_size(&ic_rules, 8, 40);
    ic_sim.intern_rule_type_ids(&ic_rules);
    ic_sim.resolve_type_handles(&ic_rules);
    let ic_owner = ic_sim.interner().get("Russians").unwrap();
    let ic_sw = ic_sim.interner().get("IronCurtainSpecial").unwrap();
    let apoc = ic_sim.interner().get("APOC").unwrap();
    let mut inst = crate::sim::superweapon::SuperWeaponInstance::new(ic_sw, ic_owner, 0);
    inst.set_is_active_for_test(true);
    inst.set_is_ready_for_test(true);
    crate::sim::commander_bridge::fixtures::insert_super_weapon(&mut ic_sim, ic_owner, ic_sw, inst);
    let ic_profiles = Profiles::new(ic_sim.interner(), &ic_rules);
    let ic_tanks: Vec<Own> = (1..=2u64)
        .map(|id| Own {
            type_id: apoc,
            kind: Kind::Vehicle,
            hp: 800,
            category: EntityCategory::Unit,
            ..engineer_at(id, (20, 20))
        })
        .collect();
    let ic_refs: Vec<&Own> = ic_tanks.iter().collect();
    let mut ic_view = huts_view(500, ic_tanks.clone(), Vec::new());
    ic_view.owner = ic_owner;
    ic_view.seen.push(Seen {
        id: 999,
        owner: ic_sim.interner().get("Americans").unwrap(),
        type_id: apoc,
        kind: Kind::Vehicle,
        cell: (21, 20),
        hp: 800,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut ic_state = ArmyState {
        mode: Mode::Advance,
        target_cell: (25, 20),
        wave: vec![1, 2],
        ..ArmyState::default()
    };
    let mut ic_orders = Orders::new(ic_owner, 500, 500);
    superweapons::try_iron_curtain_for_test(
        &ic_sim,
        &ic_rules,
        &ic_view,
        &ic_profiles,
        &mut ic_state,
        &mut ic_orders,
        &ic_refs,
    );
    assert!(
        ic_orders.groups().is_empty(),
        "Iron Curtain must not fire when an enemy heavy tank overlaps the 3x3 box"
    );
    ic_view.seen.clear();
    superweapons::try_iron_curtain_for_test(
        &ic_sim, &ic_rules, &ic_view, &ic_profiles, &mut ic_state, &mut ic_orders, &ic_refs,
    );
    let mut commands = ic_orders.groups().iter().flatten();
    assert!(matches!(commands.next().unwrap().payload, Command::LaunchSuperWeapon { .. }));
    assert!(commands.next().is_some(), "charge immediately after shielding");
}

#[test]
fn multi_tactics_flank_wing_mode_handoff_and_clean_sector_clear() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::groups::Hunt;
    use crate::sim::vera_commander::view::Remembered;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=400\nCost=1000\nSpeed=7\nPrimary=Gun\n\
         [BuildingTypes]\n0=GAREFN\n1=GAPOWR\n\
         [GAREFN]\nStrength=1000\nCost=2000\nRefinery=yes\n\
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 60);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let mtnk = sim.interner().get("MTNK").unwrap();
    let refn = sim.interner().get("GAREFN").unwrap();
    let powr = sim.interner().get("GAPOWR").unwrap();
    let enemy = sim.interner_mut_for_test().intern("Enemy");

    let tanks: Vec<Own> = (1..=12u64)
        .map(|id| Own {
            type_id: mtnk,
            kind: Kind::Vehicle,
            hp: 400,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    let tank_refs: Vec<&Own> = tanks.iter().collect();
    let tuning = BrainTuning {
        multi_tactics: true,
        ..BrainTuning::default()
    };

    // 1. Successful sector clear (wing target destroyed, no nearby buildings/harvesters)
    // must hold & return wing members and MUST NOT add an entry to state.hunt_fails.
    let mut clear_state = ArmyState {
        mode: Mode::Advance,
        mode_frame: 1000,
        rally: (10, 10),
        hunt: Some(Hunt {
            units: vec![1, 2, 3],
            target: 999,
            cell: (48, 12),
            frame: 1100,
        }),
        ..ArmyState::default()
    };
    let mut clear_orders = Orders::new(InternedId::default(), 1300, 1300);
    let released = tactics::manage_flank_wing(
        &sim,
        &rules,
        &huts_view(1300, tanks.clone(), Vec::new()),
        &Memory::default(),
        &profiles,
        &tuning,
        None,
        &mut clear_state,
        &mut clear_orders,
        &tank_refs,
        &[],
        &mut Vec::new(),
    );
    assert_eq!(released, vec![1, 2, 3]);
    assert!(clear_state.hunt.is_none());
    assert!(
        clear_state.hunt_fails.is_empty(),
        "successful flank sector clear must not poison state.hunt_fails"
    );

    // 2. An older Gather-phase hunt_fails entry (at < state.mode_frame) far from
    // the flank target must NOT lock out launching a flank wing during Advance.
    let mut memory = Memory::default();
    memory.objects.insert(
        900,
        Remembered {
            owner: enemy,
            type_id: powr,
            cell: (48, 48),
            hp: 600,
            seen: 1200,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    memory.objects.insert(
        901,
        Remembered {
            owner: enemy,
            type_id: refn,
            cell: (48, 12),
            hp: 1000,
            seen: 1200,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let buildings = vec![(900u64, (48, 48), powr), (901u64, (48, 12), refn)];
    let mut adv_state = ArmyState {
        mode: Mode::Advance,
        mode_frame: 1200,
        target: Some(900),
        target_cell: (48, 48),
        rally: (10, 10),
        wave: (1..=12).collect(),
        // Harvester hunt failed at frame 1100 (< mode_frame 1200) at unrelated cell (20, 45).
        hunt_fails: vec![((20, 45), 1100)],
        ..ArmyState::default()
    };
    let mut adv_orders = Orders::new(InternedId::default(), 1250, 1250);
    let launched = tactics::manage_flank_wing(
        &sim,
        &rules,
        &huts_view(1250, tanks.clone(), Vec::new()),
        &memory,
        &profiles,
        &tuning,
        None,
        &mut adv_state,
        &mut adv_orders,
        &tank_refs,
        &buildings,
        &mut Vec::new(),
    );
    assert!(
        (3..=6).contains(&launched.len()),
        "Gather-phase hunt_fails entry must not lock out Advance flank wing"
    );

    // 3. army::think clears stale state.hunt started before a mode transition
    // into Mode::Gather (even with HuntExposed=no) or Mode::Advance.
    let mut gather_state = ArmyState {
        mode: Mode::Gather,
        mode_frame: 1500,
        rally: (10, 10),
        hunt: Some(Hunt {
            units: vec![1, 2, 3],
            target: 901,
            cell: (48, 12),
            frame: 1200,
        }),
        ..ArmyState::default()
    };
    let tuning_no_hunt = BrainTuning {
        multi_tactics: true,
        hunt_exposed: false,
        ..BrainTuning::default()
    };
    let mut g_orders = Orders::new(InternedId::default(), 1530, 1530);
    think(
        &sim,
        &rules,
        &huts_view(1530, tanks[..3].to_vec(), Vec::new()),
        &memory,
        &profiles,
        &tuning_no_hunt,
        &mut gather_state,
        &mut g_orders,
        &[],
        &mut Dice::new(1),
        &mut Vec::new(),
    );
    assert!(
        gather_state.hunt.is_none(),
        "stale flank wing must be cleared on Mode::Gather even when HuntExposed=no"
    );

    let mut adv_stale = ArmyState {
        mode: Mode::Advance,
        mode_frame: 1600,
        target: Some(900),
        target_cell: (48, 48),
        rally: (10, 10),
        wave: vec![1, 2, 3],
        hunt: Some(Hunt {
            units: vec![1, 2],
            target: 777,
            cell: (30, 30),
            frame: 1400,
        }),
        ..ArmyState::default()
    };
    let mut a_orders = Orders::new(InternedId::default(), 1630, 1630);
    think(
        &sim,
        &rules,
        &huts_view(1630, tanks[..3].to_vec(), Vec::new()),
        &memory,
        &profiles,
        &tuning,
        &mut adv_stale,
        &mut a_orders,
        &[],
        &mut Dice::new(1),
        &mut Vec::new(),
    );
    assert!(
        adv_stale.hunt.is_none(),
        "stale Gather harvester hunt (frame < mode_frame) must be cleared on Mode::Advance"
    );
}

#[test]
fn engineers_single_claim_tech_shun_stalled_and_fallback_to_repair_or_base() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=ENGINEER\n\
         [BuildingTypes]\n0=GAPOWR\n1=GAREFN\n2=CAOILD\n3=CAAIRP\n[CAAIRP]\nStrength=1000\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon=ParaDropSpecial\n[SuperWeaponTypes]\n0=ParaDropSpecial\n[ParaDropSpecial]\nType=ParaDrop\n\
         [ENGINEER]\nStrength=75\nCost=500\nSpeed=4\nEngineer=yes\n\
         [GAPOWR]\nStrength=750\nCost=800\nRepairable=yes\n\
         [GAREFN]\nStrength=1000\nCost=2000\nRepairable=yes\n\
         [CAOILD]\nStrength=1000\nCapturable=yes\nNeedsEngineer=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 77, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let eng_ty = sim.interner().get("ENGINEER").unwrap();
    let refn_ty = sim.interner().get("GAREFN").unwrap();
    let oil_id = sim
        .spawn_object("CAOILD", "Russians", 22, 10, 0, &rules)
        .unwrap();

    let profiles = Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        smart_macro: true,
        routes: true,
        ..BrainTuning::default()
    };
    let mut state = ArmyState::default();
    let mut orders = Orders::new(InternedId::default(), 200, 200);
    let mut log = Vec::new();

    // Two free engineers, ONE tech building, and ONE severely damaged own Refinery:
    // Engineer 1 claims the tech building; Engineer 2 must NOT double-claim it and
    // instead goes to repair the damaged Refinery.
    let e1 = Own {
        type_id: eng_ty,
        ..engineer_at(1, (14, 10))
    };
    let e2 = Own {
        type_id: eng_ty,
        ..engineer_at(2, (16, 10))
    };
    let damaged_refn = Own {
        type_id: refn_ty,
        category: crate::map::entities::EntityCategory::Structure,
        kind: Kind::Building,
        hp: 400, // 40% of 1000 -> severely damaged
        ..engineer_at(500, (10, 10))
    };
    let mut view = huts_view(200, vec![e1.clone(), e2.clone(), damaged_refn.clone()], Vec::new());
    view.base_center = (10, 10);
    view.map_size = (64, 64);
    view.tech = vec![(oil_id, (22, 10))];
    // A fresh engineer takes the farther airport before the closer oil.
    let airport = sim.spawn_object("CAAIRP", "Russians", 35, 10, 0, &rules).unwrap();
    view.tech.push((airport, (35, 10)));
    let mut early = ArmyState::default();
    bridges::engineers(
        &sim, &rules, &profiles, &view,
        &BrainTuning { next_gen: true, smart_macro: true, ..Default::default() },
        &mut early, &mut Orders::new(view.owner, 200, 200), None, None,
        &Default::default(), &mut Vec::new(),
    );
    assert_eq!(early.hut_trips[&1].hut, airport);
    assert_eq!(early.hut_trips[&2].hut, oil_id);
    // Preserve a capture that began before the airport became available.
    let mut walking = ArmyState::default();
    walking.hut_trips.insert(1, trip(oil_id, (22, 10), e1.cell));
    bridges::engineers(
        &sim, &rules, &profiles, &view,
        &BrainTuning { next_gen: true, smart_macro: true, ..Default::default() },
        &mut walking, &mut Orders::new(view.owner, 200, 200), None, None,
        &Default::default(), &mut Vec::new(),
    );
    assert_eq!(walking.hut_trips[&1].hut, oil_id);
    assert_eq!(walking.hut_trips[&2].hut, airport);
    let mut guarded = huts_view(200, vec![e1.clone()], Vec::new());
    guarded.base_center = view.base_center;
    guarded.map_size = view.map_size;
    guarded.tech = view.tech.clone();
    guarded.enemies.push(sim.interner().get("Americans").unwrap());
    guarded.add_grouped_contact(Seen {
        id: 900,
        owner: guarded.enemies[0],
        type_id: eng_ty,
        kind: Kind::Infantry,
        cell: (37, 10),
        hp: 75,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let mut cautious = ArmyState::default();
    bridges::engineers(
        &sim, &rules, &profiles, &guarded,
        &BrainTuning { next_gen: true, smart_macro: true, ..Default::default() },
        &mut cautious, &mut Orders::new(view.owner, 200, 200), None, None,
        &Default::default(), &mut Vec::new(),
    );
    assert_eq!(cautious.hut_trips[&1].hut, oil_id);
    view.tech.pop();
    let dangers = route::Dangers::new(&view, &Memory::default(), &profiles, &[]);

    bridges::engineers(
        &sim,
        &rules,
        &profiles,
        &view,
        &tuning,
        &mut state,
        &mut orders,
        Some(&dangers),
        None,
        &Default::default(),
        &mut log,
    );
    let cap_targets: Vec<(u64, u64)> = orders
        .groups()
        .iter()
        .flatten()
        .filter_map(|env| match env.payload {
            Command::CaptureBuilding {
                engineer_id,
                target_building_id,
            } => Some((engineer_id, target_building_id)),
            _ => None,
        })
        .collect();
    assert_eq!(cap_targets, vec![(1, oil_id), (2, 500)], "each engineer takes a distinct job");
    assert_eq!(state.hut_trips.get(&1).map(|t| t.hut), Some(oil_id));
    assert_eq!(state.hut_trips.get(&2).map(|t| t.hut), Some(500));

    // If Engineer 1 makes no progress toward `oil_id` past HUT_STALL_FRAMES,
    // `oil_id` is shunned and Engineer 1's stale CAPTURE order is cleared so it
    // recalls safely toward base instead of looping forever.
    let later = 200 + HUT_STALL_FRAMES + 30;
    let e1_far = Own {
        type_id: eng_ty,
        ..engineer_at(1, (35, 35))
    };
    let mut stalled_view = huts_view(later, vec![e1_far], Vec::new());
    stalled_view.base_center = (10, 10);
    stalled_view.map_size = (64, 64);
    stalled_view.tech = vec![(oil_id, (22, 10))];
    // Keep initial nearest smaller than current distance so stall fires.
    state.hut_trips.get_mut(&1).unwrap().nearest = 10;
    let mut orders2 = Orders::new(InternedId::default(), u64::from(later), later);
    bridges::engineers(
        &sim,
        &rules,
        &profiles,
        &stalled_view,
        &tuning,
        &mut state,
        &mut orders2,
        Some(&dangers),
        None,
        &Default::default(),
        &mut log,
    );
    assert!(
        hut_given_up(&state, oil_id, later),
        "stalled tech building must be shunned"
    );
    assert!(
        orders2
            .groups()
            .iter()
            .flatten()
            .any(|env| matches!(env.payload, Command::Move { entity_id: 1, .. })),
        "surplus engineer far from base must be recalled toward base"
    );
    assert!(
        !orders2.groups().iter().flatten().any(|env| matches!(
            env.payload,
            Command::CaptureBuilding { engineer_id: 1, target_building_id } if target_building_id == oil_id
        )),
        "shunned tech building must not be re-targeted"
    );
}

#[test]
fn engineers_repair_trip_stalls_tech_capture_logs_and_hut_fallback_works() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=ENGINEER\n\
         [BuildingTypes]\n0=GAREFN\n1=CAOILD\n2=CABHUT\n3=GTWR\n\
         [Warheads]\n0=SA\n\
         [Gun]\nDamage=100\nROF=10\nRange=8\nProjectile=InvisibleLow\nWarhead=SA\n\
         [InvisibleLow]\nAG=yes\nInviso=yes\n\
         [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [ENGINEER]\nStrength=75\nCost=500\nSpeed=4\nEngineer=yes\n\
         [GAREFN]\nStrength=1000\nCost=2000\nRepairable=yes\n\
         [CAOILD]\nStrength=1000\nCapturable=yes\nNeedsEngineer=yes\n\
         [CABHUT]\nStrength=1000\nBridgeRepairHut=yes\n\
         [GTWR]\nStrength=600\nCost=500\nIsBaseDefense=yes\nPrimary=Gun\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 88, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let eng_ty = sim.interner().get("ENGINEER").unwrap();
    let refn_ty = sim.interner().get("GAREFN").unwrap();
    let oil_ty = sim.interner().get("CAOILD").unwrap();
    let gtwr_ty = sim.interner().get("GTWR").unwrap();
    let oil_id = sim
        .spawn_object("CAOILD", "Russians", 48, 10, 0, &rules)
        .unwrap();
    let hut_id = sim
        .spawn_object("CABHUT", "Russians", 18, 22, 0, &rules)
        .unwrap();

    let profiles = Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {
        smart_macro: true,
        routes: true,
        mend_bridges: true,
        ..BrainTuning::default()
    };

    // 1. Repair trip persists `nearer_at` across think frames (not reset every tick),
    //    shuns after HUT_STALL_FRAMES, and cancels a stale Capture mission even near base.
    let mut state = ArmyState::default();
    let mut log = Vec::new();
    let eng_near_base = Own {
        type_id: eng_ty,
        mission: Some(MissionType::Capture),
        ..engineer_at(10, (14, 10))
    };
    let damaged_refn = Own {
        type_id: refn_ty,
        category: crate::map::entities::EntityCategory::Structure,
        kind: Kind::Building,
        hp: 400,
        ..engineer_at(500, (10, 10))
    };
    let mut repair_view = huts_view(200, vec![eng_near_base.clone(), damaged_refn.clone()], Vec::new());
    repair_view.base_center = (10, 10);
    repair_view.map_size = (64, 64);
    let dangers_empty = route::Dangers::new(&repair_view, &Memory::default(), &profiles, &[]);
    let mut orders = Orders::new(InternedId::default(), 200, 200);
    bridges::engineers(
        &sim,
        &rules,
        &profiles,
        &repair_view,
        &tuning,
        &mut state,
        &mut orders,
        Some(&dangers_empty),
        None,
        &Default::default(),
        &mut log,
    );
    assert_eq!(state.hut_trips.get(&10).map(|t| (t.hut, t.nearer_at)), Some((500, 200)));

    // 300 frames later at the exact same cell: nearer_at must stay 200, NOT reset to 500!
    repair_view.frame = 500;
    let mut orders_mid = Orders::new(InternedId::default(), 500, 500);
    bridges::engineers(
        &sim,
        &rules,
        &profiles,
        &repair_view,
        &tuning,
        &mut state,
        &mut orders_mid,
        Some(&dangers_empty),
        None,
        &Default::default(),
        &mut log,
    );
    assert_eq!(
        state.hut_trips.get(&10).map(|t| t.nearer_at),
        Some(200),
        "active repair trip must preserve nearer_at across ticks so stall tracking triggers"
    );

    // Past HUT_STALL_FRAMES: shuns building 500 and halts the stale Capture mission near base.
    let stall_frame = 200 + HUT_STALL_FRAMES + 30;
    repair_view.frame = stall_frame;
    let mut orders_stall = Orders::new(InternedId::default(), u64::from(stall_frame), stall_frame);
    bridges::engineers(
        &sim,
        &rules,
        &profiles,
        &repair_view,
        &tuning,
        &mut state,
        &mut orders_stall,
        Some(&dangers_empty),
        None,
        &Default::default(),
        &mut log,
    );
    assert!(hut_given_up(&state, 500, stall_frame), "stalled repair building must be shunned");
    assert!(
        orders_stall.groups().iter().flatten().any(|env| matches!(
            env.payload,
            Command::Move { entity_id: 10, target_rx: 14, target_ry: 10 }
        )),
        "near-base engineer whose repair trip stalled must cancel its stale Capture mission"
    );

    // 2. When an engineer captures a pre-damaged tech building (hp < 50%), it enters
    //    `view.own` and the engineer is consumed: follow_engineer_trips must log "captured"
    //    rather than treating it as an active repair ("lost") or normal building repair.
    let mut cap_state = ArmyState::default();
    cap_state.hut_trips.insert(
        20,
        HutTrip {
            hut: oil_id,
            cell: (48, 10),
            since: 100,
            nearest: 4,
            nearer_at: 100,
        },
    );
    let captured_damaged_oil = Own {
        type_id: oil_ty,
        category: crate::map::entities::EntityCategory::Structure,
        kind: Kind::Building,
        hp: 300, // < 50% of 1000
        ..engineer_at(oil_id, (48, 10))
    };
    let cap_view = huts_view(160, vec![captured_damaged_oil], Vec::new());
    let mut cap_log = Vec::new();
    let mut cap_orders = Orders::new(InternedId::default(), 160, 160);
    bridges::engineers(
        &sim,
        &rules,
        &profiles,
        &cap_view,
        &tuning,
        &mut cap_state,
        &mut cap_orders,
        None,
        None,
        &Default::default(),
        &mut cap_log,
    );
    assert!(
        cap_log
            .iter()
            .any(|line| line.contains("captured the tech building")),
        "capturing a damaged tech building must log tech capture, got: {cap_log:?}"
    );
    assert!(cap_state.hut_trips.is_empty());

    // 3. When !cut_off and the only tech building's approach is blocked by enemy fire
    //    (even though the tech cell itself is safe >10 cells from the defense), the
    //    engineer must fall back to mending a safe broken bridge hut instead of idling.
    let mut fb_state = ArmyState::default();
    let eng_fb = Own {
        type_id: eng_ty,
        ..engineer_at(30, (10, 10))
    };
    let mut fb_view = huts_view(300, vec![eng_fb], vec![(hut_id, (18, 22))]);
    fb_view.base_center = (10, 10);
    fb_view.map_size = (64, 64);
    fb_view.tech = vec![(oil_id, (48, 10))];
    let enemy_owner = sim.interner().get("Russians").unwrap();
    fb_view.enemies = vec![enemy_owner];
    // Line of enemy defenses forming a lethal wall across x=32 so any route to (48,10)
    // has way.lost >= ENGINEER_LOSS, while (48,10) itself is 16 cells away (passes `safe`).
    for y in (4u16..=60).step_by(8) {
        fb_view.seen.push(crate::sim::vera_commander::view::Seen {
            id: 9000 + u64::from(y),
            owner: enemy_owner,
            type_id: gtwr_ty,
            kind: Kind::Defense,
            cell: (32, y),
            hp: 600,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
    }
    let mut fb_mem = Memory::default();
    fb_view.remember(&mut fb_mem);
    let fb_dangers = route::Dangers::new(&fb_view, &fb_mem, &profiles, &[]);
    assert!(
        fb_dangers
            .fire_at(&profiles, profiles.get(eng_ty).unwrap())
            .iter()
            .any(|&f| f > 0),
        "enemy defense wall must threaten the engineer"
    );
    let mut fb_orders = Orders::new(InternedId::default(), 300, 300);
    let mut fb_log = Vec::new();
    bridges::engineers(
        &sim,
        &rules,
        &profiles,
        &fb_view,
        &tuning,
        &mut fb_state,
        &mut fb_orders,
        Some(&fb_dangers),
        None,
        &Default::default(),
        &mut fb_log,
    );
    assert_eq!(
        fb_state.hut_trips.get(&30).map(|t| t.hut),
        Some(hut_id),
        "when tech route is lethal, engineer should fall back to mending a safe broken bridge hut"
    );
}

#[test]
fn engineers_repair_filters_and_hunt_or_ifv_handoff() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=ENGINEER\n\
         [VehicleTypes]\n0=FV\n1=HTNK\n\
         [BuildingTypes]\n0=GAYARD\n1=NOREPAIR\n2=CHEAP\n3=GAREFN\n\
         [Warheads]\n0=AP\n1=HE\n2=Mechanical\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [HE]\nVerses=100%,100%,100%,70%,70%,35%,75%,40%,20%,80%,100%\n\
         [Mechanical]\nVerses=0%,0%,0%,100%,100%,100%,0%,0%,0%,100%,100%\n\
         [InvisibleLow]\nAG=yes\n\
         [AAHeatSeeker2]\nAA=yes\nAG=yes\n\
         [HoverMissile]\nDamage=25\nROF=50\nRange=6\nProjectile=AAHeatSeeker2\nWarhead=HE\n\
         [RepairBullet]\nDamage=-50\nROF=80\nRange=1.8\nProjectile=InvisibleLow\nWarhead=Mechanical\n\
         [120mm]\nDamage=90\nROF=65\nRange=5.75\nProjectile=InvisibleLow\nWarhead=AP\n\
         [ENGINEER]\nStrength=75\nArmor=none\nCost=500\nSpeed=4\nEngineer=yes\nIFVMode=1\n\
         [FV]\nStrength=200\nArmor=light\nCost=600\nSpeed=10\nPassengers=1\nSizeLimit=1\nGunner=yes\nTurretCount=4\nWeaponCount=2\nWeapon1=HoverMissile\nWeapon2=RepairBullet\n\
         [HTNK]\nStrength=400\nArmor=heavy\nCost=900\nSpeed=6\nPrimary=120mm\n\
         [GAYARD]\nStrength=1000\nCost=1000\nNaval=yes\nRepairable=yes\n\
         [NOREPAIR]\nStrength=1000\nCost=1500\nRepairable=no\n\
         [CHEAP]\nStrength=1000\nCost=400\nRepairable=yes\n\
         [GAREFN]\nStrength=1000\nCost=2000\nRepairable=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 93, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let eng_ty = sim.interner().get("ENGINEER").unwrap();
    let fv_ty = sim.interner().get("FV").unwrap();
    let tank_ty = sim.interner().get("HTNK").unwrap();
    let yard_ty = sim.interner().get("GAYARD").unwrap();
    let norep_ty = sim.interner().get("NOREPAIR").unwrap();
    let cheap_ty = sim.interner().get("CHEAP").unwrap();
    let refn_ty = sim.interner().get("GAREFN").unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);

    // 1. Repair fallback ignores naval, unrepairable, cheap (<500), and >50% HP
    //    buildings, selecting only the eligible severely damaged land Refinery.
    let eng = Own {
        type_id: eng_ty,
        ..engineer_at(1, (14, 10))
    };
    let mk_bldg = |id, type_id, cell, hp| Own {
        type_id,
        category: crate::map::entities::EntityCategory::Structure,
        kind: Kind::Building,
        hp,
        ..engineer_at(id, cell)
    };
    let naval = mk_bldg(101, yard_ty, (15, 10), 200);
    let norep = mk_bldg(102, norep_ty, (16, 10), 200);
    let cheap = mk_bldg(103, cheap_ty, (17, 10), 200);
    let healthy = mk_bldg(104, refn_ty, (18, 10), 700);
    let eligible = mk_bldg(105, refn_ty, (22, 10), 400);
    let mut view = huts_view(
        200,
        vec![eng.clone(), naval, norep, cheap, healthy, eligible],
        Vec::new(),
    );
    view.base_center = (10, 10);
    view.map_size = (64, 64);
    let tuning = BrainTuning {
        fill_carriers: true,
        ..BrainTuning::default()
    };
    let mut state = ArmyState::default();
    let mut orders = Orders::new(InternedId::default(), 200, 200);
    let mut log = Vec::new();
    bridges::engineers(
        &sim,
        &rules,
        &profiles,
        &view,
        &tuning,
        &mut state,
        &mut orders,
        None,
        None,
        &Default::default(),
        &mut log,
    );
    assert_eq!(
        state.hut_trips.get(&1).map(|t| t.hut),
        Some(105),
        "repair fallback must skip naval/unrepairable/cheap/healthy buildings and repair eligible GAREFN"
    );

    // 2. `Orders::needing` treats an engineer stuck in native `MissionType::Hunt`
    //    as idle when `commander_control` is true, so the commander can reclaim it.
    let hunt_eng = Own {
        type_id: eng_ty,
        mission: Some(MissionType::Hunt),
        ..engineer_at(2, (12, 10))
    };
    for control in [true, false] {
        let mut cmd_orders =
            Orders::new(InternedId::default(), 300, 300).with_commander_control(control);
        let mut hunt_state = ArmyState::default();
        hunt_state.orders.insert(
            2,
            LastOrder {
                kind: MOVE,
                target: cell_key((25, 10)),
                frame: 295,
            },
        );
        cmd_orders.move_to(&mut hunt_state, &[&hunt_eng], (25, 10));
        assert_eq!(cmd_orders.groups().len(), usize::from(control));
        assert_eq!(hunt_state.orders[&2].frame, if control { 300 } else { 295 });
        if control {
            assert!(matches!(
                cmd_orders.groups()[0][0].payload,
                Command::Move {
                    entity_id: 2,
                    target_rx: 25,
                    target_ry: 10
                }
            ));
        }
    }

    let fv = Own {
        type_id: fv_ty,
        category: crate::map::entities::EntityCategory::Unit,
        kind: Kind::Vehicle,
        hp: 200,
        ..engineer_at(20, (12, 10))
    };
    let mut own_ifv = vec![eng.clone(), fv.clone()];
    for i in 0..6u64 {
        own_ifv.push(Own {
            type_id: tank_ty,
            category: crate::map::entities::EntityCategory::Unit,
            kind: Kind::Vehicle,
            hp: 400,
            ..engineer_at(30 + i, (10 + i as u16, 12))
        });
    }
    let mut ifv_view = huts_view(1000, own_ifv, Vec::new());
    ifv_view.base_center = (10, 10);
    ifv_view.map_size = (64, 64);
    let free: Vec<&Own> = ifv_view
        .own
        .iter()
        .filter(|u| u.kind != Kind::Engineer)
        .collect();
    let mut ifv_state = ArmyState::default();
    // Active hut_trip -> engineer must NOT be stolen by Repair IFV.
    ifv_state.hut_trips.insert(
        1,
        HutTrip {
            hut: 999,
            cell: (40, 10),
            since: 950,
            nearest: 26 * 26,
            nearer_at: 950,
        },
    );
    let mut ifv_orders = Orders::new(InternedId::default(), 1000, 1000);
    let mut ifv_log = Vec::new();
    let _ = fill_carriers(
        &sim,
        &rules,
        &ifv_view,
        &Memory::default(),
        &profiles,
        &tuning,
        &mut ifv_state,
        &mut ifv_orders,
        &free,
        &Force::default(),
        true,
        &mut ifv_log,
    );
    assert!(
        !ifv_state.boarding.contains_key(&1),
        "fill_carriers must not steal an engineer on an active hut_trips"
    );

    // Trip finishes/clears (even with an expired historical CAPTURE order) ->
    // engineer IS recruited to board the empty Repair IFV.
    ifv_state.hut_trips.clear();
    ifv_state.orders.insert(
        1,
        LastOrder {
            kind: CAPTURE,
            target: 999,
            frame: 100, // older than ENGINEER_TRIP_FRAMES
        },
    );
    let _ = fill_carriers(
        &sim,
        &rules,
        &ifv_view,
        &Memory::default(),
        &profiles,
        &tuning,
        &mut ifv_state,
        &mut ifv_orders,
        &free,
        &Force::default(),
        true,
        &mut ifv_log,
    );
    assert_eq!(
        ifv_state.boarding.get(&1).map(|&(carrier, _)| carrier),
        Some(20),
        "fill_carriers must recruit an idle engineer after its capture trip ends"
    );
}

#[test]
fn group_forces_raid_recall_preserves_trust_and_distrust_floor_decays_faster() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nSight=8\nOwner=Americans,Russians\nPrimary=Gun\n\
         [BuildingTypes]\n0=GACNST\n\
         [GACNST]\nStrength=1000\nCost=2500\nSight=8\nOwner=Americans,Russians\nConstructionYard=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 81, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let mtnk_ty = sim.interner().get("MTNK").unwrap();
    let cnst_ty = sim.interner().get("GACNST").unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);

    // 1. Faster decay under GroupForces=yes: decays at DOUBT_FRAMES/2 (1800), not waiting 3600.
    let mut decay_state = ArmyState {
        mode: Mode::Gather,
        distrust: 40,
        doubt: 25,
        doubt_frame: 1000,
        ..ArmyState::default()
    };
    let mut decay_view = huts_view(1000 + DOUBT_FRAMES / 2, Vec::new(), Vec::new());
    decay_view.owner = owner;
    decay_view.enemies = vec![enemy];
    let group_tuning = BrainTuning {
        group_forces: true,
        trust_odds: true,
        ..BrainTuning::default()
    };
    let legacy_tuning = BrainTuning {
        group_forces: false,
        trust_odds: true,
        ..BrainTuning::default()
    };
    let mut legacy_state = decay_state.clone();
    let mut orders = Orders::new(owner, u64::from(decay_view.frame), decay_view.frame);
    let mut dice = Dice::new(1);
    let mut log = Vec::new();
    think(
        &sim,
        &rules,
        &decay_view,
        &Memory::default(),
        &profiles,
        &group_tuning,
        &mut decay_state,
        &mut orders,
        &[],
        &mut dice,
        &mut log,
    );
    assert_eq!(
        decay_state.distrust,
        40 - DISTRUST_STEP,
        "GroupForces=yes must decay distrust after DOUBT_FRAMES / 2"
    );
    think(
        &sim,
        &rules,
        &decay_view,
        &Memory::default(),
        &profiles,
        &legacy_tuning,
        &mut legacy_state,
        &mut orders,
        &[],
        &mut dice,
        &mut log,
    );
    assert_eq!(
        legacy_state.distrust, 40,
        "GroupForces=no keeps full DOUBT_FRAMES decay interval"
    );

    // 2. Base-raid recall during Mode::Advance preserves distrust under GroupForces=yes
    //    even if the wave suffered losses before being recalled to defend home.
    let mut own = vec![
        Own {
            id: 1,
            type_id: cnst_ty,
            kind: Kind::Building,
            cell: (10, 10),
            hp: 1000,
            category: crate::map::entities::EntityCategory::Structure,
            ..engineer_at(1, (10, 10))
        },
        // 1 outnumbered defender at home (700 vs 2100 raid -> hold ~33% < defend_percent 150%).
        Own {
            id: 2,
            type_id: mtnk_ty,
            kind: Kind::Vehicle,
            cell: (11, 10),
            hp: 300,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(2, (11, 10))
        },
    ];
    // 2 tanks far away in Mode::Advance (worth 1400, down from original wave record 2800).
    for i in 0..2u64 {
        own.push(Own {
            id: 10 + i,
            type_id: mtnk_ty,
            kind: Kind::Vehicle,
            cell: (44 + i as u16, 44),
            hp: 300,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(10 + i, (44 + i as u16, 44))
        });
    }
    // 3 enemy tanks raiding right next to our ConYard at (12, 10) (worth 2100 > home 0).
    let mut seen = Vec::new();
    for i in 0..3u64 {
        seen.push(crate::sim::vera_commander::view::Seen {
            id: 100 + i,
            owner: enemy,
            type_id: mtnk_ty,
            kind: Kind::Vehicle,
            cell: (12 + i as u16, 10),
            hp: 300,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
    }
    let mut raid_view = huts_view(5000, own, Vec::new());
    raid_view.owner = owner;
    raid_view.enemies = vec![enemy];
    raid_view.base_center = (10, 10);
    raid_view.seen = seen;
    let mut raid_mem = Memory::default();
    raid_view.remember(&mut raid_mem);

    let mut raid_state = ArmyState {
        mode: Mode::Advance,
        mode_frame: 4000,
        target: Some(999),
        target_cell: (55, 55),
        distrust: 10,
        attack: Some(AttackRecord {
            frame: 4000,
            units: vec![10, 11, 12, 13],
            value: 2800,
            destroyed: 0,
            odds: 150,
            defense: 0,
        }),
        ..ArmyState::default()
    };
    let mut raid_orders = Orders::new(owner, 5000, 5000);
    let mut raid_log = Vec::new();
    let mut undefended = raid_state.clone();
    think(
        &sim,
        &rules,
        &raid_view,
        &raid_mem,
        &profiles,
        &group_tuning,
        &mut raid_state,
        &mut raid_orders,
        &[],
        &mut dice,
        &mut raid_log,
    );
    assert_ne!(
        raid_state.mode,
        Mode::Advance,
        "base raid must recall the advancing army"
    );
    assert!(
        raid_state.attack.is_none(),
        "recalled attack record must be closed out"
    );
    assert_eq!(
        raid_state.distrust, 10,
        "GroupForces=yes must not penalize distrust when a wave is recalled for base defense"
    );
    assert!(
        raid_log
            .iter()
            .any(|line| line.contains("recalled for defense")),
        "raid recall should log defense-recall trust preservation, got: {raid_log:?}"
    );

    // With no units or turrets at home there is no combat pair for
    // the odds calculation. The advancing tanks must still respond.
    raid_view.own.retain(|u| u.id != 2);
    let next = BrainTuning {
        next_gen: true,
        ..group_tuning.clone()
    };
    think(
        &sim,
        &rules,
        &raid_view,
        &raid_mem,
        &profiles,
        &next,
        &mut undefended,
        &mut Orders::new(owner, 5000, 5000),
        &[],
        &mut Dice::new(1),
        &mut Vec::new(),
    );
    assert_ne!(undefended.mode, Mode::Advance);
    assert_eq!(undefended.retreat_frame, 5000);
    for id in [10, 11] {
        let response = undefended.orders.get(&id).unwrap();
        assert_eq!(response.kind, ATTACK_MOVE);
        assert_eq!(response.target, cell_key((12, 10)));
    }

    // 3. Under GroupForces=yes, repeated losses clamp distrust at DISTRUST_GROUP_MOST (55),
    //    whereas GroupForces=no allows distrust up to DISTRUST_MOST (80).
    let mut cap_group = ArmyState {
        mode: Mode::Gather,
        distrust: 70,
        attack: Some(AttackRecord {
            frame: 4000,
            units: vec![10, 11, 12, 13],
            value: 2800,
            destroyed: 0,
            odds: 150,
            defense: 1000,
        }),
        ..ArmyState::default()
    };
    let mut cap_legacy = cap_group.clone();
    let empty_view = huts_view(6000, Vec::new(), Vec::new());
    let mut cap_orders = Orders::new(owner, 6000, 6000);
    let mut cap_log = Vec::new();
    think(
        &sim,
        &rules,
        &empty_view,
        &Memory::default(),
        &profiles,
        &group_tuning,
        &mut cap_group,
        &mut cap_orders,
        &[],
        &mut dice,
        &mut cap_log,
    );
    assert_eq!(
        cap_group.distrust, DISTRUST_GROUP_MOST,
        "GroupForces=yes must cap distrust at DISTRUST_GROUP_MOST (55)"
    );
    think(
        &sim,
        &rules,
        &empty_view,
        &Memory::default(),
        &profiles,
        &legacy_tuning,
        &mut cap_legacy,
        &mut cap_orders,
        &[],
        &mut dice,
        &mut cap_log,
    );
    assert!(
        cap_legacy.distrust > DISTRUST_GROUP_MOST && cap_legacy.distrust <= DISTRUST_MOST,
        "GroupForces=no keeps legacy DISTRUST_MOST cap (got {})",
        cap_legacy.distrust
    );
}

fn nighthawk_test_rules() -> RuleSet {
    use crate::sim::arena_fixture::clear_ground_ini;

    RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n1=SA\n2=DogWH\n3=AAWH\n4=HollowPoint\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SA]\nVerses=100%,100%,100%,75%,50%,50%,75%,50%,50%,50%,100%\n\
         [DogWH]\nVerses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [AAWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [HollowPoint]\nVerses=100%,100%,100%,1%,1%,1%,1%,1%,1%,1%,1%\n\
         [BULLET]\nAG=yes\n\
         [AAMISSILE]\nAA=yes\nAG=no\n\
         [GIGun]\nDamage=25\nROF=25\nRange=4\nWarhead=SA\nProjectile=BULLET\n\
         [ParaGun]\nDamage=60\nROF=20\nRange=6\nWarhead=SA\nProjectile=BULLET\n\
         [GGIGun]\nDamage=40\nROF=30\nRange=5\nWarhead=AP\nProjectile=BULLET\n\
         [SEALGun]\nDamage=80\nROF=20\nRange=5\nWarhead=SA\nProjectile=BULLET\n\
         [DogBite]\nDamage=100\nROF=20\nRange=1\nWarhead=DogWH\nProjectile=BULLET\n\
         [AWP]\nDamage=125\nROF=150\nRange=14\nWarhead=HollowPoint\nProjectile=BULLET\n\
         [PatriotGun]\nDamage=60\nROF=15\nRange=9\nWarhead=AAWH\nProjectile=AAMISSILE\n\
         [BlackHawkCannon]\nDamage=20\nROF=40\nRange=5\nWarhead=SA\nProjectile=BULLET\n\
         [InfantryTypes]\n0=E1\n1=GGI\n2=GHOST\n3=TANY\n4=ENGINEER\n5=SPY\n6=ADOG\n7=SNIPE\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nSize=1\nOwner=Americans\nPrimary=GIGun\nSecondary=ParaGun\nDeployer=yes\nDeployFire=yes\n\
         [GGI]\nStrength=140\nCost=400\nSpeed=4\nSize=1\nOwner=Americans\nPrimary=GGIGun\n\
         [GHOST]\nStrength=125\nCost=1000\nSpeed=6\nSize=1\nC4=yes\nMovementZone=AmphibiousDestroyer\nOwner=Americans\nPrimary=SEALGun\n\
         [TANY]\nStrength=125\nCost=1000\nSpeed=6\nSize=1\nC4=yes\nMovementZone=AmphibiousDestroyer\nOwner=Americans\nPrimary=SEALGun\n\
         [ENGINEER]\nStrength=75\nCost=500\nSpeed=4\nSize=1\nEngineer=yes\nOwner=Americans\n\
         [SPY]\nStrength=100\nCost=1000\nSpeed=4\nSize=1\nSpy=yes\nInfiltrate=yes\nOwner=Americans\n\
         [ADOG]\nStrength=100\nCost=200\nSpeed=8\nSize=1\nOwner=Americans\nPrimary=DogBite\n\
         [SNIPE]\nStrength=125\nCost=600\nSpeed=4\nSize=1\nOwner=Americans\nPrimary=AWP\n\
         [VehicleTypes]\n0=SHAD\n\
         [SHAD]\nStrength=175\nCost=1000\nSpeed=14\nArmor=light\nJumpJet=yes\nLandable=yes\nPassengers=5\nSizeLimit=2\nPreventAttackMove=yes\nCanPassiveAquire=no\nOwner=Americans\nPrimary=BlackHawkCannon\n\
         [BuildingTypes]\n0=GACNST\n1=GAREFN\n2=GAWEAP\n3=GAPOWR\n4=NASAM\n5=GAYARD\n\
         [GACNST]\nStrength=1000\nCost=3000\nArmor=steel\nCanC4=yes\nOwner=Russians\n\
         [GAREFN]\nStrength=900\nCost=2000\nArmor=steel\nCanC4=yes\nOwner=Russians\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nArmor=steel\nCanC4=yes\nOwner=Russians\n\
         [GAPOWR]\nStrength=750\nCost=800\nArmor=wood\nCanC4=yes\nOwner=Russians\n\
         [NASAM]\nStrength=900\nCost=1000\nArmor=steel\nIsBaseDefense=yes\nOwner=Russians\nPrimary=PatriotGun\n\
         [GAYARD]\nStrength=1000\nCost=5000\nArmor=steel\nNaval=yes\nCanC4=yes\nOwner=Russians\n",
    ))
    .unwrap()
}

fn nighthawk_own(
    id: u64,
    type_id: InternedId,
    kind: Kind,
    cell: (u16, u16),
    hp: i32,
    category: crate::map::entities::EntityCategory,
) -> Own {
    Own {
        id,
        type_id,
        kind,
        cell,
        hp,
        category,
        ..engineer_at(id, cell)
    }
}

fn spawn_test_passenger(
    sim: &mut Simulation,
    id: u64,
    owner: InternedId,
    type_id: InternedId,
    hp: i32,
    lift_id: u64,
) {
    let (mut entity, mut hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        id,
        10,
        10,
        0,
        0,
        owner,
        crate::sim::combat::Health::new(hp),
        type_id,
        crate::map::entities::EntityCategory::Infantry,
        0,
        5,
        false,
    );
    crate::sim::commander_bridge::fixtures::set_inside_transport(&mut entity, lift_id, false);
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    sim.entities_mut_for_test().insert_pair((entity, hot));
}

#[test]
fn nighthawk_drop_roll_varies_deterministically_across_leans_and_windows() {
    let mut low = 0usize;
    let mut high = 0usize;
    let mut windows = std::collections::BTreeSet::new();
    for lean in 1..200u32 {
        let r = transports::drop_roll(lean, 9000);
        assert!(r < 100, "roll out of range: {r}");
        assert_eq!(
            r,
            transports::drop_roll(lean, 9000),
            "same (lean, frame) must be deterministic"
        );
        if r < 50 {
            low += 1;
        } else {
            high += 1;
        }
    }
    assert!(low > 50 && high > 50, "expected balanced roll spread: {low} vs {high}");
    for w in 0..20u32 {
        windows.insert(transports::drop_roll(17, w * 4500));
    }
    assert!(
        windows.len() >= 10,
        "expected distinct rolls across phase windows, got {}",
        windows.len()
    );
}

#[test]
fn nighthawk_drops_board_only_combat_infantry_never_engineers_spies_or_dogs() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::rival_arena_with_size;

    let rules = nighthawk_test_rules();
    let mut sim = rival_arena_with_size(&rules, 91, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let shad_ty = sim.interner().get("SHAD").unwrap();
    let e1_ty = sim.interner().get("E1").unwrap();
    let ggi_ty = sim.interner().get("GGI").unwrap();
    let ghost_ty = sim.interner().get("GHOST").unwrap();
    let tany_ty = sim.interner().get("TANY").unwrap();
    let eng_ty = sim.interner().get("ENGINEER").unwrap();
    let spy_ty = sim.interner().get("SPY").unwrap();
    let dog_ty = sim.interner().get("ADOG").unwrap();
    let snipe_ty = sim.interner().get("SNIPE").unwrap();
    let cnst_ty = sim.interner().get("GACNST").unwrap();
    let refn_ty = sim.interner().get("GAREFN").unwrap();
    let weap_ty = sim.interner().get("GAWEAP").unwrap();
    let powr_ty = sim.interner().get("GAPOWR").unwrap();
    let yard_ty = sim.interner().get("GAYARD").unwrap();

    // Use lift IDs 3, 6, 9 (all id % 3 == 0) to also verify unique sorted pad assignment.
    let lifts: Vec<Own> = [3u64, 6, 9]
        .into_iter()
        .enumerate()
        .map(|(i, id)| nighthawk_own(id, shad_ty, Kind::Transport, (10 + i as u16, 10), 175, EntityCategory::Unit))
        .collect();
    let non_combat: Vec<Own> = vec![
        nighthawk_own(20, eng_ty, Kind::Engineer, (10, 11), 75, EntityCategory::Infantry),
        nighthawk_own(21, eng_ty, Kind::Engineer, (11, 11), 75, EntityCategory::Infantry),
        nighthawk_own(22, spy_ty, Kind::Infantry, (12, 11), 100, EntityCategory::Infantry),
        nighthawk_own(23, spy_ty, Kind::Infantry, (13, 11), 100, EntityCategory::Infantry),
        nighthawk_own(24, dog_ty, Kind::Infantry, (10, 12), 100, EntityCategory::Infantry),
        nighthawk_own(25, dog_ty, Kind::Infantry, (11, 12), 100, EntityCategory::Infantry),
        nighthawk_own(26, snipe_ty, Kind::Infantry, (10, 10), 125, EntityCategory::Infantry),
        nighthawk_own(27, snipe_ty, Kind::Infantry, (11, 10), 125, EntityCategory::Infantry),
        nighthawk_own(28, snipe_ty, Kind::Infantry, (12, 10), 125, EntityCategory::Infantry),
        nighthawk_own(29, dog_ty, Kind::Infantry, (15, 12), 100, EntityCategory::Infantry),
        nighthawk_own(30, eng_ty, Kind::Engineer, (10, 13), 75, EntityCategory::Infantry),
        nighthawk_own(31, snipe_ty, Kind::Infantry, (11, 13), 125, EntityCategory::Infantry),
    ];
    // Include high-worth Naval Yard (GAYARD) to confirm land drops never target Naval Yards.
    let enemy_buildings = vec![
        (899, (56, 56), yard_ty),
        (900, (50, 50), cnst_ty),
        (901, (48, 52), refn_ty),
        (902, (52, 48), weap_ty),
        (903, (46, 48), powr_ty),
    ];
    let tuning = BrainTuning {
        air_drops: true,
        drop_lessons: true,
        ..BrainTuning::default()
    };

    // 1. With ONLY engineers, spies, and dogs at home, zero Nighthawks may board.
    let mut view_nc = huts_view(10_000, lifts.iter().chain(&non_combat).cloned().collect(), Vec::new());
    view_nc.owner = owner;
    view_nc.enemies = vec![enemy];
    view_nc.base_center = (10, 10);
    view_nc.map_size = (64, 64);
    for &(id, cell, type_id) in &enemy_buildings {
        view_nc.seen.push(crate::sim::vera_commander::view::Seen {
            id,
            owner: enemy,
            type_id,
            kind: Kind::Building,
            cell,
            hp: 900,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
    }
    let mut mem = Memory::default();
    view_nc.remember(&mut mem);
    let mut state = ArmyState {
        rally: (10, 10),
        lean: 7,
        ..ArmyState::default()
    };
    let mut orders = Orders::new(owner, 10_000, 10_000);
    let lift_refs: Vec<&Own> = lifts.iter().collect();
    let nc_refs: Vec<&Own> = non_combat.iter().collect();
    let taken_nc = transports::air_drops(
        &sim,
        &rules,
        &view_nc,
        &mem,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders,
        &nc_refs,
        &lift_refs,
        &enemy_buildings,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    assert!(
        state.drops.is_empty() && taken_nc.is_empty(),
        "engineers, spies, dogs, and snipers must never board or reserve Nighthawks"
    );
    // Verify idle lifts with identical id % 3 (3, 6, 9) are routed to distinct home pads.
    let pad_targets: Vec<(u16, u16)> = orders
        .groups()
        .iter()
        .flatten()
        .filter_map(|e| match e.payload {
            Command::Move { target_rx, target_ry, .. } => Some((target_rx, target_ry)),
            _ => None,
        })
        .collect();
    for a in 0..pad_targets.len() {
        for b in (a + 1)..pad_targets.len() {
            assert!(
                distance_sq(pad_targets[a], pad_targets[b]) >= 4,
                "same-mod-3 lifts must get distinct spaced home pads: {pad_targets:?}"
            );
        }
    }

    // 2. Add 15 combat infantry (Tanya, 2x SEAL, 6x GI, 6x GGI) alongside the
    //    engineers/spies/dogs: all 3 Nighthawks must board strictly combat troops,
    //    prioritizing C4 commandos and excluding every non-combat unit.
    let mut combat: Vec<Own> = vec![
        nighthawk_own(100, tany_ty, Kind::Infantry, (10, 11), 125, EntityCategory::Infantry),
        nighthawk_own(101, ghost_ty, Kind::Infantry, (11, 11), 125, EntityCategory::Infantry),
        nighthawk_own(102, ghost_ty, Kind::Infantry, (12, 11), 125, EntityCategory::Infantry),
    ];
    for i in 0..6u64 {
        combat.push(nighthawk_own(110 + i, ggi_ty, Kind::Infantry, (10, 12), 140, EntityCategory::Infantry));
        combat.push(nighthawk_own(120 + i, e1_ty, Kind::Infantry, (11, 12), 125, EntityCategory::Infantry));
    }
    let all_inf: Vec<Own> = non_combat.iter().chain(&combat).cloned().collect();
    let all_inf_refs: Vec<&Own> = all_inf.iter().collect();
    let mut view_mix = huts_view(
        10_000,
        lifts.iter().chain(&all_inf).cloned().collect(),
        Vec::new(),
    );
    view_mix.owner = owner;
    view_mix.enemies = vec![enemy];
    view_mix.base_center = (10, 10);
    view_mix.map_size = (64, 64);
    view_mix.seen = view_nc.seen.clone();
    let mut log = Vec::new();
    let taken = transports::air_drops(
        &sim,
        &rules,
        &view_mix,
        &mem,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders,
        &all_inf_refs,
        &lift_refs,
        &enemy_buildings,
        true,
        false,
        12_000,
        &mut log,
    );
    assert_eq!(state.drops.len(), 3, "all 3 Nighthawks should begin boarding together");
    assert!(state.drops.iter().all(|d| d.leg == Leg::Boarding));
    let banned: std::collections::BTreeSet<u64> = non_combat.iter().map(|u| u.id).collect();
    let mut all_boarded = std::collections::BTreeSet::new();
    for drop in &state.drops {
        assert_ne!(drop.target, 899, "land drops must never target Naval Yards (GAYARD)");
        assert_eq!(drop.passengers.len(), 5, "each Nighthawk should board 5 combat troops");
        for &pid in &drop.passengers {
            assert!(!banned.contains(&pid), "banned non-combat unit {pid} boarded Nighthawk");
            assert!(all_boarded.insert(pid), "duplicate passenger {pid} across Nighthawks");
        }
        // Round-robin C4 placement spreads the 3 commandos (100, 101, 102), 1 per lift.
        assert!(
            drop.passengers.iter().any(|id| (100..=102).contains(id)),
            "expected one C4 commando per Nighthawk, got {:?}",
            drop.passengers
        );
    }
    assert!(taken.iter().all(|id| !banned.contains(id)));

    // 3. With AirDrops=no, drops are cleared and no lift is wanted.
    let disabled = BrainTuning {
        air_drops: false,
        ..tuning
    };
    state.lift_wanted = true;
    transports::air_drops(
        &sim,
        &rules,
        &view_mix,
        &mem,
        &profiles,
        &disabled,
        None,
        &mut state,
        &mut orders,
        &all_inf_refs,
        &lift_refs,
        &enemy_buildings,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    assert!(state.drops.is_empty());
    assert!(!state.lift_wanted);
}

#[test]
fn nighthawk_three_lift_team_undeploys_boarding_gis_waits_and_launches_together_to_spaced_landings() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::rival_arena_with_size;

    let rules = nighthawk_test_rules();
    let mut sim = rival_arena_with_size(&rules, 92, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let shad_ty = sim.interner().get("SHAD").unwrap();
    let e1_ty = sim.interner().get("E1").unwrap();
    let ghost_ty = sim.interner().get("GHOST").unwrap();
    let cnst_ty = sim.interner().get("GACNST").unwrap();
    let refn_ty = sim.interner().get("GAREFN").unwrap();
    let weap_ty = sim.interner().get("GAWEAP").unwrap();
    let powr_ty = sim.interner().get("GAPOWR").unwrap();
    let nasam_ty = sim.interner().get("NASAM").unwrap();

    let lifts: Vec<Own> = (1..=3u64)
        .map(|i| {
            let mut lift = nighthawk_own(i, shad_ty, Kind::Transport, (10 + i as u16, 10), 175, EntityCategory::Unit);
            lift.passengers = 4;
            lift
        })
        .collect();
    let enemy_buildings = vec![
        (900, (50, 50), cnst_ty),
        (901, (48, 52), refn_ty),
        (902, (52, 48), weap_ty),
        (903, (46, 48), powr_ty),
    ];
    let tuning = BrainTuning {
        air_drops: true,
        drop_lessons: true,
        ..BrainTuning::default()
    };

    // 1. Boarding GI undeploy handling + Leg::Ready waiting for boarding teammate:
    //    Lift 1 & 2 are Ready; Lift 3 is Boarding with a deployed GI (301), a
    //    transitioning GI (302), and a standing GI (303).
    let mut gi_deployed = nighthawk_own(301, e1_ty, Kind::Infantry, (12, 11), 125, EntityCategory::Infantry);
    gi_deployed.deployed = true;
    let mut gi_transitioning = nighthawk_own(302, e1_ty, Kind::Infantry, (12, 12), 125, EntityCategory::Infantry);
    gi_transitioning.deployed = true;
    gi_transitioning.deploy_transitioning = true;
    let gi_standing = nighthawk_own(303, e1_ty, Kind::Infantry, (13, 11), 125, EntityCategory::Infantry);

    // Put 4 combat passengers inside each Nighthawk, ending with amphibious GHOST
    // last so choose_team_mission is tested against last-rider AmphibiousDestroyer!
    for (idx, lift_id) in [1u64, 2, 3].into_iter().enumerate() {
        let base = 400 + idx as u64 * 10;
        for k in 0..3u64 {
            spawn_test_passenger(&mut sim, base + k, owner, e1_ty, 125, lift_id);
        }
        spawn_test_passenger(&mut sim, base + 3, owner, ghost_ty, 125, lift_id);
    }

    let mut view = huts_view(
        10_000,
        vec![
            lifts[0].clone(),
            lifts[1].clone(),
            lifts[2].clone(),
            gi_deployed.clone(),
            gi_transitioning.clone(),
            gi_standing.clone(),
        ],
        Vec::new(),
    );
    view.owner = owner;
    view.enemies = vec![enemy];
    view.base_center = (10, 10);
    view.map_size = (64, 64);
    for &(id, cell, type_id) in &enemy_buildings {
        view.seen.push(crate::sim::vera_commander::view::Seen {
            id,
            owner: enemy,
            type_id,
            kind: Kind::Building,
            cell,
            hp: 900,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
    }
    // Put enemy AA directly in the middle between home (10,10) and base (50,50)
    // so flank routing steers wide around the center.
    view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 950,
        owner: enemy,
        type_id: nasam_ty,
        kind: Kind::Defense,
        cell: (30, 30),
        hp: 900,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut mem = Memory::default();
    view.remember(&mut mem);
    let dangers = Dangers::new(&view, &mem, &profiles, &[]);

    let mut state = ArmyState {
        rally: (10, 10),
        lean: 7,
        drops: vec![
            Drop {
                lift: 1,
                passengers: vec![400, 401, 402, 403],
                target: 900,
                landing: (48, 48),
                turns: vec![(48, 48)],
                leg: Leg::Ready,
                frame: 9900,
            },
            Drop {
                lift: 2,
                passengers: vec![410, 411, 412, 413],
                target: 900,
                landing: (50, 48),
                turns: vec![(50, 48)],
                leg: Leg::Ready,
                frame: 9900,
            },
            Drop {
                lift: 3,
                passengers: vec![301, 302, 303, 420],
                target: 900,
                landing: (52, 48),
                turns: vec![(52, 48)],
                leg: Leg::Boarding,
                frame: 9950,
            },
        ],
        ..ArmyState::default()
    };
    let mut orders = Orders::new(owner, 10_000, 10_000);
    let lift_refs: Vec<&Own> = lifts.iter().collect();
    transports::air_drops(
        &sim,
        &rules,
        &view,
        &mem,
        &profiles,
        &tuning,
        Some(&dangers),
        &mut state,
        &mut orders,
        &[],
        &lift_refs,
        &enemy_buildings,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    let cmds: Vec<&Command> = orders
        .groups()
        .iter()
        .flatten()
        .map(|e| &e.payload)
        .collect();
    assert!(
        cmds.iter().any(|c| matches!(c, Command::ToggleInfantryDeploy { entity_id: 301 })),
        "deployed boarding GI must receive ToggleInfantryDeploy"
    );
    assert!(
        !cmds.iter().any(|c| matches!(c, Command::ToggleInfantryDeploy { entity_id: 302 })),
        "deploy_transitioning GI must NOT be re-toggled"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            Command::MegaMission {
                entity_id: 303,
                mission: MissionType::Enter,
                ..
            }
        )),
        "standing boarding GI must receive Enter command"
    );
    assert!(
        state.drops[0].leg == Leg::Ready && state.drops[1].leg == Leg::Ready,
        "ready lifts must wait while teammate lift 3 is still boarding"
    );

    // 2. Once all 3 lifts are Ready, all 3 must launch into Leg::Crossing on the
    //    exact same frame with 3 distinct spaced landings (distance_sq >= 4).
    state.drops[2].leg = Leg::Ready;
    state.drops[2].passengers = vec![420, 421, 422, 423];
    let mut view_ready = huts_view(10_030, lifts.clone(), Vec::new());
    view_ready.owner = owner;
    view_ready.enemies = vec![enemy];
    view_ready.base_center = (10, 10);
    view_ready.map_size = (64, 64);
    view_ready.seen = view.seen.clone();
    let mut orders_launch = Orders::new(owner, 10_030, 10_030);
    let mut launch_log = Vec::new();
    transports::air_drops(
        &sim,
        &rules,
        &view_ready,
        &mem,
        &profiles,
        &tuning,
        Some(&dangers),
        &mut state,
        &mut orders_launch,
        &[],
        &lift_refs,
        &enemy_buildings,
        true,
        false,
        12_000,
        &mut launch_log,
    );
    assert!(
        state.drops.iter().all(|d| d.leg == Leg::Crossing && d.frame == 10_030),
        "all 3 lifts must launch into Leg::Crossing together: {:?}",
        state.drops.iter().map(|d| (d.lift, d.leg, d.frame)).collect::<Vec<_>>()
    );
    assert!(
        launch_log
            .iter()
            .any(|ln| ln.contains("team of 3 lifts (12 combat troops) launches together")),
        "expected 3-lift synchronized team launch log, got {launch_log:?}"
    );
    for a in 0..3 {
        for b in (a + 1)..3 {
            assert!(
                distance_sq(state.drops[a].landing, state.drops[b].landing) >= 4,
                "team landings must be spaced >= 2 cells apart: {:?} vs {:?}",
                state.drops[a].landing,
                state.drops[b].landing
            );
        }
        assert!(
            state.drops[a].turns.len() >= 2,
            "expected multi-waypoint flank route around center AA, got {:?}",
            state.drops[a].turns
        );
    }

    // 3. Arrival at landing emits UnloadPassengers -> Leg::Landing, and emptying
    //    passengers hands them to state.raiders and returns home.
    let mut arrived_lifts = lifts.clone();
    for (slot, lift) in arrived_lifts.iter_mut().enumerate() {
        lift.cell = state.drops[slot].landing;
    }
    let mut view_arr = huts_view(10_500, arrived_lifts.clone(), Vec::new());
    view_arr.owner = owner;
    view_arr.enemies = vec![enemy];
    view_arr.base_center = (10, 10);
    view_arr.map_size = (64, 64);
    view_arr.seen = view_ready.seen.clone();
    let arr_refs: Vec<&Own> = arrived_lifts.iter().collect();
    let mut orders_arr = Orders::new(owner, 10_500, 10_500);
    transports::air_drops(
        &sim,
        &rules,
        &view_arr,
        &mem,
        &profiles,
        &tuning,
        Some(&dangers),
        &mut state,
        &mut orders_arr,
        &[],
        &arr_refs,
        &enemy_buildings,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    assert!(state.drops.iter().all(|d| d.leg == Leg::Landing));
    let unload_ids: std::collections::BTreeSet<u64> = orders_arr
        .groups()
        .iter()
        .flatten()
        .filter_map(|e| match e.payload {
            Command::UnloadPassengers { transport_id } => Some(transport_id),
            _ => None,
        })
        .collect();
    assert_eq!(unload_ids, [1u64, 2, 3].into_iter().collect());

    // The first infantryman is outside while the rest are still
    // unloading. No main-army order should take the landing away.
    let mut partial = state.clone();
    let at = partial.drops[0].landing;
    partial.drops[0].passengers.push(910);
    view_arr.own.push(nighthawk_own(910, e1_ty, Kind::Infantry, at, 125, EntityCategory::Infantry));
    let mut out = Orders::new(owner, 10_530, 10_530);
    let newer = BrainTuning { next_gen: true, ..tuning.clone() };
    let taken = transports::air_drops(
        &sim, &rules, &view_arr, &mem, &profiles, &newer, Some(&dangers),
        &mut partial, &mut out, &[], &arr_refs, &enemy_buildings,
        true, false, 12_000, &mut Vec::new(),
    );
    assert!(taken.contains(&910));
    assert_eq!(partial.raiders.get(&910), Some(&partial.drops[0].target));
    assert_eq!(partial.drops[0].leg, Leg::Landing);
    assert!(!partial.drops[0].passengers.contains(&910));
    assert!(out.groups().iter().flatten().any(|e| matches!(e.payload,
        Command::Attack { attacker_id: 910, .. }
    )));
    for lift in &mut arrived_lifts {
        lift.passengers = 0;
    }
    view_arr.frame = 10_600;
    view_arr.own = arrived_lifts.clone();
    let empty_refs: Vec<&Own> = arrived_lifts.iter().collect();
    let mut orders_done = Orders::new(owner, 10_600, 10_600);
    let claimed = transports::air_drops(
        &sim,
        &rules,
        &view_arr,
        &mem,
        &profiles,
        &tuning,
        Some(&dangers),
        &mut state,
        &mut orders_done,
        &[],
        &empty_refs,
        &enemy_buildings,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    assert!(state.drops.iter().all(|d| d.leg == Leg::Returning));
    assert!(state.raiders.keys().all(|id| claimed.contains(id)));
    assert_eq!(state.raiders.len(), 12, "all 12 dropped troops must enter state.raiders");

    // 4. A lone Ready lift (< MIN_TEAM_LIFTS) must NOT launch solo; it returns home.
    let mut solo_state = ArmyState {
        rally: (10, 10),
        lean: 7,
        drops: vec![Drop {
            lift: 1,
            passengers: vec![400, 401, 402, 403],
            target: 900,
            landing: (48, 48),
            turns: vec![(48, 48)],
            leg: Leg::Ready,
            frame: 10_000,
        }],
        ..ArmyState::default()
    };
    let solo_refs = vec![&lifts[0]];
    let mut solo_view = huts_view(10_100, vec![lifts[0].clone()], Vec::new());
    solo_view.owner = owner;
    solo_view.enemies = vec![enemy];
    solo_view.base_center = (10, 10);
    solo_view.map_size = (64, 64);
    solo_view.seen = view_ready.seen.clone();
    transports::air_drops(
        &sim,
        &rules,
        &solo_view,
        &mem,
        &profiles,
        &tuning,
        Some(&dangers),
        &mut solo_state,
        &mut Orders::new(owner, 10_100, 10_100),
        &[],
        &solo_refs,
        &enemy_buildings,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    assert_eq!(
        solo_state.drops[0].leg,
        Leg::Returning,
        "a lone ready Nighthawk must unload at home rather than suiciding solo"
    );
}

#[test]
fn nighthawk_raiders_plant_c4_and_deploy_against_buildings_while_boarding_gis_do_not_deploy() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::rival_arena_with_size;

    let rules = nighthawk_test_rules();
    let mut sim = rival_arena_with_size(&rules, 93, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let e1_ty = sim.interner().get("E1").unwrap();
    let ghost_ty = sim.interner().get("GHOST").unwrap();
    let cnst_ty = sim.interner().get("GACNST").unwrap();

    let seal_raider = nighthawk_own(
        501,
        ghost_ty,
        Kind::Infantry,
        (48, 50),
        125,
        EntityCategory::Infantry,
    );
    let gi_raider = nighthawk_own(
        502,
        e1_ty,
        Kind::Infantry,
        (48, 51),
        125,
        EntityCategory::Infantry,
    );
    let gi_boarding = nighthawk_own(
        503,
        e1_ty,
        Kind::Infantry,
        (12, 10),
        125,
        EntityCategory::Infantry,
    );

    let mut view = huts_view(
        11_000,
        vec![seal_raider.clone(), gi_raider.clone(), gi_boarding.clone()],
        Vec::new(),
    );
    view.owner = owner;
    view.enemies = vec![enemy];
    view.base_center = (10, 10);
    view.map_size = (64, 64);
    // Enemy ConYard next to dropped raiders, plus an enemy building right next to
    // the boarding GI to verify boarding GIs are blocked from deploying.
    view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 900,
        owner: enemy,
        type_id: cnst_ty,
        kind: Kind::Building,
        cell: (50, 50),
        hp: 1000,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 901,
        owner: enemy,
        type_id: e1_ty,
        kind: Kind::Infantry,
        cell: (15, 10),
        hp: 125,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut mem = Memory::default();
    view.remember(&mut mem);

    let mut state = ArmyState {
        rally: (10, 10),
        drops: vec![Drop {
            lift: 1,
            passengers: vec![503],
            target: 900,
            landing: (48, 48),
            turns: vec![(48, 48)],
            leg: Leg::Boarding,
            frame: 10_950,
        }],
        ..ArmyState::default()
    };
    state.raiders.insert(501, 900);
    state.raiders.insert(502, 900);

    let tuning = BrainTuning {
        air_drops: true,
        deploy_infantry: true,
        ..BrainTuning::default()
    };
    let mut orders = Orders::new(owner, 11_000, 11_000);
    let buildings = vec![(900, (50, 50), cnst_ty)];
    transports::air_drops(
        &sim,
        &rules,
        &view,
        &mem,
        &profiles,
        &tuning,
        None,
        &mut state,
        &mut orders,
        &[],
        &[],
        &buildings,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    let cmds: Vec<&Command> = orders
        .groups()
        .iter()
        .flatten()
        .map(|e| &e.payload)
        .collect();
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            Command::PlantC4 {
                attacker_id: 501,
                target_building_id: 900
            }
        )),
        "dropped C4 commando raider must emit PlantC4 on CanC4=yes building"
    );

    // Put the boarding drop back (it was pruned above because lifts was empty)
    // and test deploy_infantry directly.
    state.drops.push(Drop {
        lift: 1,
        passengers: vec![503],
        target: 900,
        landing: (48, 48),
        turns: vec![(48, 48)],
        leg: Leg::Boarding,
        frame: 10_950,
    });
    let mut dep_orders = Orders::new(owner, 11_000, 11_000);
    deploy_infantry(
        &sim,
        &rules,
        &view,
        &profiles,
        &tuning,
        &mut state,
        &mut dep_orders,
        &mut Vec::new(),
    );
    let dep_cmds: Vec<&Command> = dep_orders
        .groups()
        .iter()
        .flatten()
        .map(|e| &e.payload)
        .collect();
    assert!(
        dep_cmds.iter().any(|c| matches!(c, Command::ToggleInfantryDeploy { entity_id: 502 })),
        "dropped GI raider must deploy against target Kind::Building"
    );
    assert!(
        !dep_cmds.iter().any(|c| matches!(c, Command::ToggleInfantryDeploy { entity_id: 503 })),
        "GI currently boarding a Nighthawk must NOT deploy"
    );
}

#[test]
fn nighthawk_crossing_aborts_on_live_aa_home_emergency_and_lift_seats_needed() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::rival_arena_with_size;

    let rules = nighthawk_test_rules();
    let mut sim = rival_arena_with_size(&rules, 94, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let shad_ty = sim.interner().get("SHAD").unwrap();
    let e1_ty = sim.interner().get("E1").unwrap();
    let eng_ty = sim.interner().get("ENGINEER").unwrap();
    let spy_ty = sim.interner().get("SPY").unwrap();
    let dog_ty = sim.interner().get("ADOG").unwrap();
    let cnst_ty = sim.interner().get("GACNST").unwrap();
    let nasam_ty = sim.interner().get("NASAM").unwrap();

    let tuning = BrainTuning {
        air_drops: true,
        drop_lessons: true,
        ..BrainTuning::default()
    };

    // 1. Fatal live AA near landing aborts Leg::Crossing -> Leg::Returning and
    //    records drop_fails.
    let mut crossing_lift = nighthawk_own(1, shad_ty, Kind::Transport, (40, 48), 175, EntityCategory::Unit);
    crossing_lift.passengers = 5;
    let mut view_aa = huts_view(12_000, vec![crossing_lift.clone()], Vec::new());
    view_aa.owner = owner;
    view_aa.enemies = vec![enemy];
    view_aa.base_center = (10, 10);
    view_aa.map_size = (64, 64);
    // Two Patriot Missiles right next to landing (48, 48): lethal live AA.
    for i in 0..2u64 {
        view_aa.seen.push(crate::sim::vera_commander::view::Seen {
            id: 960 + i,
            owner: enemy,
            type_id: nasam_ty,
            kind: Kind::Defense,
            cell: (49, 48 + i as u16),
            hp: 900,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
    }
    let mut state_aa = ArmyState {
        rally: (10, 10),
        drops: vec![Drop {
            lift: 1,
            passengers: vec![400],
            target: 900,
            landing: (48, 48),
            turns: vec![(48, 48)],
            leg: Leg::Crossing,
            frame: 11_800,
        }],
        ..ArmyState::default()
    };
    let mem = Memory::default();
    let lift_refs = vec![&crossing_lift];
    let bldgs = [(900, (50, 50), cnst_ty)];
    transports::air_drops(
        &sim,
        &rules,
        &view_aa,
        &mem,
        &profiles,
        &tuning,
        None,
        &mut state_aa,
        &mut Orders::new(owner, 12_000, 12_000),
        &[],
        &lift_refs,
        &bldgs,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    assert_eq!(state_aa.drops[0].leg, Leg::Returning);
    assert!(!state_aa.drop_fails.is_empty(), "DropLessons=yes must record shunned landing");

    // 2. Home emergency frees walking boarding troops immediately AND Leg::Returning
    //    flies to its walkable pad before unloading (even when pad is pushed past
    //    distance_sq > 64 from rally by own buildings) and completes cleanly when empty.
    let mut staged_lift = nighthawk_own(2, shad_ty, Kind::Transport, (14, 14), 175, EntityCategory::Unit);
    staged_lift.passengers = 4;
    let walker = nighthawk_own(402, e1_ty, Kind::Infantry, (12, 12), 125, EntityCategory::Infantry);
    let mut own_em = vec![staged_lift.clone(), walker.clone()];
    // Ring of own buildings near rally (10,10) pushes home pad outward (>8 cells).
    for (k, cell) in [(600, (8, 10)), (601, (6, 10)), (602, (6, 12)), (603, (6, 8)), (604, (10, 10)), (605, (4, 10))] {
        own_em.push(nighthawk_own(k, cnst_ty, Kind::Building, cell, 1000, EntityCategory::Structure));
    }
    let mut state_em = ArmyState {
        rally: (10, 10),
        drops: vec![Drop { lift: 2, passengers: vec![401, 402], target: 900, landing: (48, 48), turns: vec![(48, 48)], leg: Leg::Boarding, frame: 11_900 }],
        ..ArmyState::default()
    };
    let mut view_em = huts_view(12_000, own_em.clone(), Vec::new());
    view_em.owner = owner;
    view_em.enemies = vec![enemy];
    view_em.base_center = (10, 10);
    view_em.map_size = (64, 64);
    let staged_refs = vec![&staged_lift];
    let taken_em = transports::air_drops(
        &sim,
        &rules,
        &view_em,
        &mem,
        &profiles,
        &tuning,
        None,
        &mut state_em,
        &mut Orders::new(owner, 12_000, 12_000),
        &[],
        &staged_refs,
        &bldgs,
        true,
        true,
        2_000,
        &mut Vec::new(),
    );
    assert_eq!(state_em.drops[0].leg, Leg::Returning);
    assert!(!taken_em.contains(&402), "home_emergency must immediately free outside boarding troops");
    // While loaded away from pad (hovering over buildings within rally<=64), must Move to pad, not Unload.
    let mut ret_orders = Orders::new(owner, 12_030, 12_030);
    view_em.frame = 12_030;
    transports::air_drops(
        &sim,
        &rules,
        &view_em,
        &mem,
        &profiles,
        &tuning,
        None,
        &mut state_em,
        &mut ret_orders,
        &[],
        &staged_refs,
        &bldgs,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    let ret_cmds: Vec<&Command> = ret_orders
        .groups()
        .iter()
        .flatten()
        .map(|e| &e.payload)
        .collect();
    assert!(
        !ret_cmds
            .iter()
            .any(|c| matches!(c, Command::UnloadPassengers { .. })),
        "loaded returning lift must fly to walkable pad before unloading"
    );
    let pad = ret_cmds
        .iter()
        .find_map(|c| match **c {
            Command::Move {
                target_rx,
                target_ry,
                ..
            } => Some((target_rx, target_ry)),
            _ => None,
        })
        .expect("must move to pad");
    // Once at pad (even if distant from rally) and unloaded, drop completes and leaves state.drops.
    staged_lift.cell = pad;
    staged_lift.passengers = 0;
    own_em[0] = staged_lift.clone();
    view_em.own = own_em;
    view_em.frame = 12_060;
    let at_pad_refs = vec![&staged_lift];
    transports::air_drops(
        &sim,
        &rules,
        &view_em,
        &mem,
        &profiles,
        &tuning,
        None,
        &mut state_em,
        &mut Orders::new(owner, 12_060, 12_060),
        &[],
        &at_pad_refs,
        &bldgs,
        true,
        false,
        12_000,
        &mut Vec::new(),
    );
    assert!(
        state_em.drops.is_empty(),
        "empty returning lift at walkable pad must finish Leg::Returning"
    );

    // 3. lift_seats_needed: 0 with no lifts, AirDrops=no, missing enemy base,
    //    active raid, or drop_fails >= 2; excludes engineers/spies/dogs/snipers.
    let snipe_ty = sim.interner().get("SNIPE").unwrap();
    let refn_ty = sim.interner().get("GAREFN").unwrap();
    let weap_ty = sim.interner().get("GAWEAP").unwrap();
    let mut mem_base = Memory::default();
    for (id, ty, cell) in [
        (900, cnst_ty, (50, 50)),
        (901, refn_ty, (48, 52)),
        (902, weap_ty, (52, 48)),
    ] {
        mem_base.objects.insert(
            id,
            super::super::view::Remembered {
                owner: enemy,
                type_id: ty,
                cell,
                hp: 900,
                seen: 12_000,
                building: true,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }
    let empty_state = ArmyState {
        rally: (10, 10),
        lift_wanted: true,
        ..ArmyState::default()
    };
    let mut view_no_lifts = huts_view(12_000, Vec::new(), Vec::new());
    view_no_lifts.base_center = (10, 10);
    assert_eq!(
        lift_seats_needed(&view_no_lifts, &mem_base, &profiles, &tuning, &empty_state),
        0,
        "must not train drop infantry before at least 1 Nighthawk exists at home"
    );

    let two_lifts_and_mix = vec![
        nighthawk_own(1, shad_ty, Kind::Transport, (10, 10), 175, EntityCategory::Unit),
        nighthawk_own(2, shad_ty, Kind::Transport, (11, 10), 175, EntityCategory::Unit),
        nighthawk_own(10, e1_ty, Kind::Infantry, (10, 11), 125, EntityCategory::Infantry),
        nighthawk_own(11, e1_ty, Kind::Infantry, (11, 11), 125, EntityCategory::Infantry),
        nighthawk_own(12, eng_ty, Kind::Engineer, (10, 12), 75, EntityCategory::Infantry),
        nighthawk_own(13, spy_ty, Kind::Infantry, (11, 12), 100, EntityCategory::Infantry),
        nighthawk_own(14, dog_ty, Kind::Infantry, (12, 12), 100, EntityCategory::Infantry),
        nighthawk_own(15, snipe_ty, Kind::Infantry, (13, 12), 125, EntityCategory::Infantry),
    ];
    let mut view_home = huts_view(12_000, two_lifts_and_mix, Vec::new());
    view_home.base_center = (10, 10);
    let state_two = ArmyState {
        rally: (10, 10),
        lift_wanted: false,
        ..ArmyState::default()
    };
    // 2 lifts * 5 seats = 10 seats, minus 2 combat E1s = 8 open seats
    // (engineer, spy, dog, and sniper must NOT reduce open combat seats).
    assert_eq!(lift_seats_needed(&view_home, &mem_base, &profiles, &tuning, &state_two), 8);
    assert_eq!(
        lift_seats_needed(&view_home, &Memory::default(), &profiles, &tuning, &state_two),
        0,
        "no scouted enemy land base => 0 lift_seats_needed"
    );
    let mut failed_state = state_two.clone();
    failed_state.drop_fails = vec![((48, 48), 11_000), ((50, 50), 11_500)];
    assert_eq!(
        lift_seats_needed(&view_home, &mem_base, &profiles, &tuning, &failed_state),
        0,
        "locked out by DROP_FAIL_LIMIT => 0 lift_seats_needed"
    );
    assert_eq!(
        lift_seats_needed(
            &view_home,
            &mem_base,
            &profiles,
            &BrainTuning { air_drops: false, ..tuning },
            &state_two
        ),
        0
    );
}

/// A strip of water down the middle of a 64-cell arena: home on the west
/// shore at (10, 30), an enemy refinery on the east shore at (52, 30), and a
/// landing craft out on the water carrying two tanks to (42, 30).
struct FerryField {
    rules: RuleSet,
    sim: Simulation,
    profiles: Profiles,
    view: View,
    home: Reach,
    refinery: InternedId,
}

impl FerryField {
    fn new() -> Self {
        use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=LCRF\n1=MTNK\n2=GUNNER\n[BuildingTypes]\n0=GAREFN\n\
             [LCRF]\nStrength=400\nCost=900\nSpeed=8\nPassengers=5\nSizeLimit=3\n\
             MovementZone=Amphibious\n\
             [MTNK]\nStrength=300\nCost=700\nSpeed=7\n\
             [GUNNER]\nStrength=300\nSpeed=7\nPrimary=Cannon\n\
             [Cannon]\nDamage=100\nROF=20\nRange=10\nProjectile=Shot\nWarhead=AP\n\
             [Shot]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [GAREFN]\nStrength=900\nCost=2000\nRefinery=yes\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 4, 64);
        flood(
            &mut sim,
            &rules,
            64,
            (0..64).flat_map(|y| (24..40).map(move |x| (x, y))),
        );
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let profiles = Profiles::new(sim.interner(), &rules);
        let home = reach_at(&sim, MovementZone::Normal, (10, 30)).unwrap();
        let mut view = huts_view(
            600,
            vec![Own {
                type_id: sim.interner().get("LCRF").unwrap(),
                kind: Kind::Transport,
                category: crate::map::entities::EntityCategory::Unit,
                hp: 400,
                mission: Some(MissionType::Move),
                passengers: 2,
                ..engineer_at(10, (30, 30))
            }],
            Vec::new(),
        );
        view.owner = sim.interner().get("Americans").unwrap();
        view.enemies = vec![sim.interner().get("Russians").unwrap()];
        view.base_center = (10, 30);
        view.map_size = (64, 64);
        let refinery = sim.interner().get("GAREFN").unwrap();
        Self {
            rules,
            sim,
            profiles,
            view,
            home,
            refinery,
        }
    }

    fn crossing(&self) -> ArmyState {
        ArmyState {
            rally: (12, 30),
            landing: Some((42, 30)),
            landing_target: Some(50),
            trips: vec![Trip {
                transport: 10,
                passengers: vec![11, 12],
                leg: Leg::Crossing,
                frame: 500,
            }],
            ..ArmyState::default()
        }
    }

    /// One think of the ferry, knowing `buildings`; the commands it gives.
    fn think(
        &self,
        tuning: &BrainTuning,
        state: &mut ArmyState,
        buildings: &[(u64, (u16, u16), InternedId)],
    ) -> Vec<Command> {
        let mut orders = Orders::new(self.view.owner, u64::from(self.view.frame), self.view.frame);
        let transports: Vec<&Own> = self
            .view
            .own
            .iter()
            .filter(|unit| unit.kind == Kind::Transport)
            .collect();
        let walkers: Vec<&Own> = self
            .view
            .own
            .iter()
            .filter(|unit| unit.kind.fights())
            .collect();
        transports::ferry(
            &self.sim,
            &self.rules,
            &self.view,
            &Memory::default(),
            &self.profiles,
            tuning,
            state,
            &mut orders,
            &walkers,
            &transports,
            buildings,
            &[self.home],
            &mut Vec::new(),
        );
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|envelope| envelope.payload)
            .collect()
    }
}

fn finishing() -> BrainTuning {
    BrainTuning {
        finish_crossings: true,
        ..BrainTuning::default()
    }
}

/// A landing craft is out on the water with two tanks when the land army
/// comes to reach the enemy: here an enemy refinery stands on the home
/// shore, as when a bridge is mended behind the boats. `FinishCrossings=`
/// sails it on to its landing, unloads there and brings it home; without it
/// the boat loses its landing and waits on the water with the tanks aboard.
#[test]
fn a_ferry_under_way_lands_when_its_army_reaches_the_enemy_by_land() {
    let mut field = FerryField::new();
    let across = (50, (52, 30), field.refinery);
    let near = (51, (16, 30), field.refinery);
    // The east shore is over the water; the west shore is not.
    assert!(!reaches(&field.sim, field.home, across.1, 5));
    assert!(reaches(&field.sim, field.home, near.1, 5));
    let both = [across, near];
    let tuning = finishing();
    let mut state = field.crossing();

    // Out on the water: it keeps its landing and drives on to it.
    let commands = field.think(&tuning, &mut state, &both);
    assert_eq!(state.landing, Some((42, 30)));
    assert_eq!(state.trips[0].leg, Leg::Crossing);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            Command::Move {
                entity_id: 10,
                target_rx: 42,
                target_ry: 30
            }
        )),
        "{commands:?}"
    );

    // At the landing it unloads.
    field.view.frame = 660;
    field.view.own[0].cell = (41, 30);
    let commands = field.think(&tuning, &mut state, &both);
    assert_eq!(state.trips[0].leg, Leg::Landing);
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::UnloadPassengers { transport_id: 10 })),
        "{commands:?}"
    );

    // Empty, it comes home.
    field.view.frame = 720;
    field.view.own[0].passengers = 0;
    field.think(&tuning, &mut state, &both);
    assert_eq!(state.trips[0].leg, Leg::Returning);
    field.view.frame = 780;
    let commands = field.think(&tuning, &mut state, &both);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            Command::Move {
                entity_id: 10,
                target_rx: 12,
                target_ry: 30
            }
        )),
        "{commands:?}"
    );

    // Home again, the trip ends and so does the landing.
    field.view.frame = 840;
    field.view.own[0].cell = (13, 30);
    field.think(&tuning, &mut state, &both);
    assert!(state.trips.is_empty());
    assert_eq!(state.landing, None);
    assert_eq!(state.landing_target, None);

    // Without the key the boat loses its landing and gets no order, even at
    // the landing with the tanks aboard.
    let mut field = FerryField::new();
    let mut state = field.crossing();
    let off = BrainTuning::default();
    assert!(field.think(&off, &mut state, &both).is_empty());
    assert_eq!(state.landing, None);
    field.view.frame = 660;
    field.view.own[0].cell = (41, 30);
    assert!(field.think(&off, &mut state, &both).is_empty());
    assert_eq!(state.trips[0].leg, Leg::Crossing);
}

/// The target a crossing goes for is gone, and no target left over the
/// water has a landing place (here: no transport whose reach can find one).
/// The crossing keeps the landing it has (`FinishCrossings=`); without the
/// key the landing is dropped and the boat gets no order.
#[test]
fn a_crossing_keeps_its_landing_when_its_target_goes() {
    let mut field = FerryField::new();
    // A boat whose reach is unknown: no landing can be found for it.
    field.view.own[0].type_id = InternedId::default();
    let other = [(60, (54, 20), field.refinery)];

    let mut state = field.crossing();
    let commands = field.think(&finishing(), &mut state, &other);
    assert_eq!(state.landing, Some((42, 30)));
    assert_eq!(state.landing_target, Some(50));
    assert!(
        commands.iter().any(|command| matches!(
            command,
            Command::Move {
                entity_id: 10,
                target_rx: 42,
                target_ry: 30
            }
        )),
        "{commands:?}"
    );

    let mut state = field.crossing();
    assert!(
        field
            .think(&BrainTuning::default(), &mut state, &other)
            .is_empty()
    );
    assert_eq!(state.landing, None);
}

/// When a crossing's old target vanishes and no new target has a landing,
/// `FinishCrossings=` winds down without boarding or launching home boats onto
/// the dead shore, and brings the returning craft all the way back to rally
/// even after `state.landing` clears.
#[test]
fn stale_landing_winds_down_without_boarding_new_waves_or_stranding_returning_craft() {
    let mut field = FerryField::new();
    let lcrf = field.sim.interner().get("LCRF").unwrap();
    let tank = field.sim.interner().get("MTNK").unwrap();
    // Second loaded transport waiting Ready at home, plus a third idle boat
    // and spare tanks at home that must not be boarded onto the stale shore.
    field.view.own.push(Own {
        type_id: lcrf,
        kind: Kind::Transport,
        category: crate::map::entities::EntityCategory::Unit,
        hp: 400,
        mission: Some(MissionType::Guard),
        passengers: 2,
        ..engineer_at(20, (12, 30))
    });
    field.view.own.push(Own {
        type_id: lcrf,
        kind: Kind::Transport,
        category: crate::map::entities::EntityCategory::Unit,
        hp: 400,
        mission: Some(MissionType::Guard),
        passengers: 0,
        ..engineer_at(30, (12, 31))
    });
    for id in [40, 41, 42] {
        field.view.own.push(Own {
            type_id: tank,
            kind: Kind::Vehicle,
            category: crate::map::entities::EntityCategory::Unit,
            hp: 300,
            mission: Some(MissionType::Guard),
            passengers: 0,
            ..engineer_at(id, (12, 29))
        });
    }
    // Only remaining enemy building sits 11 cells offshore in deep water
    // (outside `zone_cell`'s 8-cell search radius), so no new landing exists
    // while old target 50 is gone and `(42, 30)` remains on the east shore.
    crate::sim::arena_fixture::flood(
        &mut field.sim,
        &field.rules,
        64,
        (0..64).flat_map(|y| (24..40).chain(44..64).map(move |x| (x, y))),
    );
    field.home = reach_at(&field.sim, MovementZone::Normal, (10, 30)).unwrap();
    let other = [(60, (54, 30), field.refinery)];
    let tuning = finishing();
    let mut state = field.crossing();
    state.trips.push(Trip {
        transport: 20,
        passengers: vec![21, 22],
        leg: Leg::Ready,
        frame: 500,
    });

    // Ready boat at home unloads and drops; idle boat stays unboarded;
    // crossing boat 10 sails on to its landing.
    let commands = field.think(&tuning, &mut state, &other);
    assert_eq!(state.trips.len(), 1, "{:?}", state.trips);
    assert_eq!(state.trips[0].transport, 10);
    assert_eq!(state.trips[0].leg, Leg::Crossing);
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Command::UnloadPassengers { transport_id: 20 })),
        "{commands:?}"
    );
    assert!(
        commands.iter().any(|c| matches!(
            c,
            Command::Move {
                entity_id: 10,
                target_rx: 42,
                target_ry: 30
            }
        )),
        "{commands:?}"
    );

    // Boat 10 arrives, unloads, and becomes Returning.
    field.view.frame = 660;
    field.view.own[0].cell = (41, 30);
    field.think(&tuning, &mut state, &other);
    assert_eq!(state.trips[0].leg, Leg::Landing);

    field.view.frame = 720;
    field.view.own[0].passengers = 0;
    field.think(&tuning, &mut state, &other);
    assert_eq!(state.trips[0].leg, Leg::Returning);

    // Next tick: landing clears now that nothing is Crossing/Landing, yet the
    // Returning boat is STILL ordered back to rally (not stranded).
    field.view.frame = 780;
    let commands = field.think(&tuning, &mut state, &other);
    assert_eq!(state.landing, None);
    assert_eq!(state.landing_target, None);
    assert_eq!(state.trips.len(), 1);
    assert!(
        commands.iter().any(|c| matches!(
            c,
            Command::Move {
                entity_id: 10,
                target_rx: 12,
                target_ry: 30
            }
        )),
        "{commands:?}"
    );

    // Also when targets becomes empty while `landing` is already `None`, a
    // Returning trip still finishes and prunes on arrival at rally.
    field.view.frame = 840;
    field.view.own[0].cell = (13, 30);
    field.think(&tuning, &mut state, &[]);
    assert!(state.trips.is_empty());
}

fn rechecking() -> BrainTuning {
    BrainTuning {
        recheck_targets: true,
        ..BrainTuning::default()
    }
}

/// An over-the-water target it leaves be a while (`RecheckTargets=`) gets
/// no ferry; the next one does. Without the key the ferry goes for it.
#[test]
fn a_ferry_skips_a_target_it_leaves_be() {
    let field = FerryField::new();
    let first = (50, (52, 30), field.refinery);
    let second = (60, (52, 40), field.refinery);
    let both = [first, second];
    let fresh = || ArmyState {
        rally: (12, 30),
        avoid: vec![(50, 5000)],
        ..ArmyState::default()
    };
    let mut state = fresh();
    field.think(&rechecking(), &mut state, &both);
    assert_eq!(state.landing_target, Some(60));
    let mut state = fresh();
    field.think(&BrainTuning::default(), &mut state, &both);
    assert_eq!(state.landing_target, Some(50));
}

/// A building it cannot see is left be as long as it has gone unseen, from
/// `AVOID_FRAMES` to `RECHECK_AVOID_MOST`.
#[test]
fn a_building_long_unseen_is_left_be_longer() {
    assert_eq!(leave_be_frames(0), AVOID_FRAMES);
    assert_eq!(leave_be_frames(9000), 9000);
    assert_eq!(leave_be_frames(90000), RECHECK_AVOID_MOST);
}

/// A fleet on a strip of water (x 24..40) east of which enemy buildings
/// stand on land.
struct NavyField {
    rules: RuleSet,
    sim: Simulation,
    profiles: Profiles,
    view: View,
    refinery: InternedId,
}

impl NavyField {
    fn new() -> Self {
        use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=DEST\n[BuildingTypes]\n0=GAREFN\n[Warheads]\n0=AP\n\
             [DEST]\nStrength=600\nCost=1000\nSpeed=6\nNaval=yes\nMovementZone=Water\n\
             SpeedType=Float\nSight=8\nPrimary=Missile\n\
             [Missile]\nDamage=100\nROF=60\nRange=20\nWarhead=AP\nProjectile=MSL\n\
             [MSL]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [GAREFN]\nStrength=900\nCost=2000\nRefinery=yes\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 4, 64);
        flood(
            &mut sim,
            &rules,
            64,
            (0..64).flat_map(|y| (24..40).map(move |x| (x, y))),
        );
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let profiles = Profiles::new(sim.interner(), &rules);
        let mut view = huts_view(
            9000,
            vec![Own {
                type_id: sim.interner().get("DEST").unwrap(),
                kind: Kind::Naval,
                category: crate::map::entities::EntityCategory::Unit,
                hp: 600,
                mission: Some(MissionType::Guard),
                ..engineer_at(10, (30, 30))
            }],
            Vec::new(),
        );
        view.owner = sim.interner().get("Americans").unwrap();
        view.enemies = vec![sim.interner().get("Russians").unwrap()];
        view.base_center = (10, 30);
        view.map_size = (64, 64);
        let refinery = sim.interner().get("GAREFN").unwrap();
        Self {
            rules,
            sim,
            profiles,
            view,
            refinery,
        }
    }

    /// One think of the fleet, knowing `buildings` but seeing none of them.
    fn think(
        &self,
        tuning: &BrainTuning,
        state: &mut ArmyState,
        buildings: &[(u64, (u16, u16), InternedId)],
        log: &mut Vec<String>,
    ) -> Vec<Command> {
        self.think_knowing(tuning, state, buildings, &Memory::default(), log)
    }

    /// One think of the fleet with `memory`.
    fn think_knowing(
        &self,
        tuning: &BrainTuning,
        state: &mut ArmyState,
        buildings: &[(u64, (u16, u16), InternedId)],
        memory: &Memory,
        log: &mut Vec<String>,
    ) -> Vec<Command> {
        let mut orders = Orders::new(self.view.owner, u64::from(self.view.frame), self.view.frame);
        let naval: Vec<&Own> = self.view.own.iter().collect();
        let tuning = BrainTuning {
            next_gen: true,
            min_attack_value: 0,
            ..tuning.clone()
        };
        lead_navy(
            &self.sim,
            &self.rules,
            &self.view,
            memory,
            &self.profiles,
            &tuning,
            state,
            &mut orders,
            &naval,
            buildings,
            log,
        );
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|envelope| envelope.payload)
            .collect()
    }
}

/// A refinery broken out of sight (by long-range missiles) stays in memory
/// until the house sees its cell empty. One 15 cells inland, where no water
/// lies within the fleet's sight, is not a target for the fleet
/// (`RecheckTargets=`): from water at its missiles' reach it would wait for
/// ever and never see it. One near the shore it goes for, to water within
/// its sight; once a ship has that cell in sight and still does not see it,
/// the fleet leaves it be a while. Without the key the fleet waits at range
/// off the one inland.
#[test]
fn a_fleet_goes_only_where_it_sees_its_unseen_target_and_leaves_one_it_cannot_see() {
    let mut field = NavyField::new();
    let inland = (50, (54, 30), field.refinery);
    let shore = (51, (45, 34), field.refinery);
    let tuning = rechecking();
    let mut log = Vec::new();

    // Inland only: no target; the fleet keeps near home.
    let mut state = ArmyState::default();
    field.think(&tuning, &mut state, &[inland], &mut log);
    assert_eq!(state.naval_target, None);
    assert!(state.avoid.is_empty());
    // Without the key it goes for it, to the water nearest it.
    let mut off = ArmyState::default();
    let commands = field.think(&BrainTuning::default(), &mut off, &[inland], &mut log);
    assert_eq!(off.naval_target, Some(50));
    assert!(
        commands.iter().any(|command| matches!(
            command,
            Command::AttackMove {
                entity_id: 10,
                destination: Some(TargetKind::Cell(39, 30)),
                ..
            }
        )),
        "{commands:?}"
    );

    // Near the shore: it goes there, to water within its sight.
    let commands = field.think(&tuning, &mut state, &[inland, shore], &mut log);
    assert_eq!(state.naval_target, Some(51));
    assert!(
        commands.iter().any(|command| matches!(
            command,
            Command::AttackMove {
                entity_id: 10,
                destination: Some(TargetKind::Cell(39, 34)),
                ..
            }
        )),
        "{commands:?}"
    );

    // A ship has it in sight range and does not see it: left be a while,
    // and the fleet has no target left.
    field.view.frame = 9030;
    field.view.own[0].cell = (39, 33);
    field.think(&tuning, &mut state, &[inland, shore], &mut log);
    assert_eq!(state.avoid, vec![(51, 9030 + AVOID_FRAMES)]);
    assert_eq!(state.naval_target, None);
    assert!(
        log.iter().any(|line| line.contains("leaving it be")),
        "{log:?}"
    );
    field.view.frame = 9060;
    field.think(&tuning, &mut state, &[inland, shore], &mut log);
    assert_eq!(state.avoid.len(), 1);
    assert_eq!(state.naval_target, None);

    // Without the key the fleet stays on it.
    let mut off = ArmyState::default();
    field.think(&BrainTuning::default(), &mut off, &[shore], &mut log);
    assert_eq!(off.naval_target, Some(51));
    assert!(off.avoid.is_empty());

    // The fleet has gathered at the water, 8 cells off: no ship has it in
    // its sight less a cell. Seen 5400 frames ago, it is still a target; a
    // frame later it has gone unseen too long, and is left be.
    field.view.own[0].cell = (38, 30);
    let mut memory = Memory::default();
    memory.objects.insert(
        51,
        super::super::view::Remembered {
            owner: InternedId::default(),
            type_id: field.refinery,
            cell: shore.1,
            hp: 900,
            seen: 9060 - 5400,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let mut state = ArmyState::default();
    field.think_knowing(&tuning, &mut state, &[shore], &memory, &mut log);
    assert_eq!(state.naval_target, Some(51));
    assert!(state.avoid.is_empty());
    field.view.frame = 9061;
    field.think_knowing(&tuning, &mut state, &[shore], &memory, &mut log);
    // Left be as long as it has gone unseen, 5401 frames.
    assert_eq!(state.avoid, vec![(51, 9061 + 5401)]);
    assert_eq!(state.naval_target, None);
    // Without the key it stays.
    let mut off = ArmyState::default();
    field.think_knowing(
        &BrainTuning::default(),
        &mut off,
        &[shore],
        &memory,
        &mut log,
    );
    assert_eq!(off.naval_target, Some(51));
}

/// An enemy building in sight, at `cell`.
fn building_in_sight(id: u64, type_id: InternedId, cell: (u16, u16)) -> Seen {
    Seen {
        id,
        owner: InternedId::default(),
        type_id,
        kind: Kind::Building,
        cell,
        hp: 900,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    }
}

/// Ships, transports and drops skip a building it leaves be only while they
/// do not see it (`RecheckTargets=`): one in sight stands there, whether it
/// was left be for going unseen or for stalling the land army.
#[test]
fn a_building_left_be_is_skipped_only_out_of_sight() {
    let mut view = huts_view(9000, Vec::new(), Vec::new());
    let state = ArmyState {
        avoid: vec![(7, 12000)],
        ..ArmyState::default()
    };
    assert!(left_be_unseen(&view, &state, 7));
    assert!(!left_be_unseen(&view, &state, 8));
    view.seen
        .push(building_in_sight(7, InternedId::default(), (40, 40)));
    assert!(!left_be_unseen(&view, &state, 7));
}

/// A building the land army stalled on is left be and left to ships and
/// transports: in sight, the fleet and the ferry still go for it
/// (`RecheckTargets=`); out of sight, they skip it.
#[test]
fn ships_and_ferries_go_for_a_building_left_be_that_they_see() {
    let mut navy = NavyField::new();
    let shore = (51, (45, 34), navy.refinery);
    let mut log = Vec::new();
    let left_be = || ArmyState {
        avoid: vec![(51, 13500)],
        ..ArmyState::default()
    };
    let mut state = left_be();
    navy.think(&rechecking(), &mut state, &[shore], &mut log);
    assert_eq!(state.naval_target, None);
    navy.view
        .seen
        .push(building_in_sight(51, navy.refinery, shore.1));
    let mut state = left_be();
    navy.think(&rechecking(), &mut state, &[shore], &mut log);
    assert_eq!(state.naval_target, Some(51));

    let mut ferry = FerryField::new();
    let first = (50, (52, 30), ferry.refinery);
    let second = (60, (52, 40), ferry.refinery);
    ferry
        .view
        .seen
        .push(building_in_sight(50, ferry.refinery, first.1));
    let mut state = ArmyState {
        rally: (12, 30),
        avoid: vec![(50, 5000)],
        ..ArmyState::default()
    };
    ferry.think(&rechecking(), &mut state, &[first, second]);
    assert_eq!(state.landing_target, Some(50));
}

/// The fleet's middle near two buildings long unseen, neither in any ship's
/// sight less a cell: it leaves be only the one it goes for, and goes for
/// the other next (`RecheckTargets=`).
#[test]
fn a_gathered_fleet_leaves_be_only_the_building_it_goes_for() {
    let mut field = NavyField::new();
    let shore = (51, (45, 34), field.refinery);
    let north = (52, (44, 26), field.refinery);
    field.view.frame = 9061;
    field.view.own[0].cell = (38, 30);
    let mut memory = Memory::default();
    for &(id, cell, type_id) in &[shore, north] {
        memory.objects.insert(
            id,
            super::super::view::Remembered {
                owner: InternedId::default(),
                type_id,
                cell,
                hp: 900,
                seen: 9061 - 5401,
                building: true,
                lost: false,
                cargo: Vec::new(),
            },
        );
    }
    let mut state = ArmyState {
        naval_target: Some(51),
        ..ArmyState::default()
    };
    let mut log = Vec::new();
    field.think_knowing(
        &rechecking(),
        &mut state,
        &[shore, north],
        &memory,
        &mut log,
    );
    assert_eq!(state.avoid, vec![(51, 9061 + 5401)]);
    assert_eq!(state.naval_target, Some(52));
}

#[test]
fn the_army_withdraws_from_troops_outside_their_representatives_radius() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::vera_commander::view::FrameWorldIndex;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nCost=700\nSpeed=6\nPrimary=Gun\n\
         [Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 50, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    sim.spawn_object("TANK", "Russians", 45, 32, 0, &rules)
        .unwrap();
    for x in [24, 44, 45, 46] {
        sim.spawn_object("TANK", "Americans", x, 31, 0, &rules)
            .unwrap();
    }
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut world = FrameWorldIndex::default();
    for grouped in [false, true] {
        world.rebuild(&sim, &rules, &profiles, grouped);
        let view =
            View::read_with_index(&sim, &rules, &profiles, owner, false, false, &world).unwrap();
        assert_eq!(view.seen.len(), if grouped { 1 } else { 4 });
        assert_eq!(view.seen[0].cell, (24, 31));
        let group: Vec<_> = view.army().collect();
        let force = force_of(&group, &profiles);
        let fight = local_fight(
            &view,
            &profiles,
            &BrainTuning::default(),
            &group,
            &force,
            (45, 32),
            (46, 31),
            false,
        );
        assert_eq!(fight.local.value, 3 * 700);
        assert!(fight.withdraw);
    }
}

/// `HomeRally=`: the army waits at the edge of its base, three cells past
/// its front building and at most three past `BaseRadius=`, and at most a
/// third of the way to the enemy; off, six cells past that building and up
/// to half the way.
#[test]
fn home_rally_waits_at_the_edge_of_the_base() {
    let building = |id: u64, cell: (u16, u16)| Own {
        kind: Kind::Building,
        category: crate::map::entities::EntityCategory::Structure,
        ..engineer_at(id, cell)
    };
    let off = BrainTuning {
        next_gen: true,
        rally_distance: 10,
        base_radius: 13,
        ..BrainTuning::default()
    };
    let on = BrainTuning {
        home_rally: true,
        ..off.clone()
    };
    // The base's middle at (10, 10); its front building 10 cells east.
    let view = huts_view(3000, vec![building(1, (20, 10))], Vec::new());
    assert_eq!(rally_distance(&view, &off, (70, 10)), 16);
    assert_eq!(rally_distance(&view, &on, (70, 10)), 13);
    // At 30 cells the 33% cap rounds down to 9, below RallyDistance.
    assert_eq!(rally_distance(&view, &off, (40, 10)), 15);
    assert_eq!(rally_distance(&view, &on, (40, 10)), 9);
    // A front building 16 cells out: past BaseRadius= by three at most.
    let view = huts_view(3000, vec![building(1, (26, 10))], Vec::new());
    assert_eq!(rally_distance(&view, &off, (70, 10)), 22);
    assert_eq!(rally_distance(&view, &on, (70, 10)), 16);
    // A large configured radius must leave room for the three-cell margin.
    let wide = BrainTuning {
        base_radius: i32::MAX,
        ..on.clone()
    };
    assert_eq!(rally_distance(&view, &wide, (70, 10)), 19);
    // A small base: at least RallyDistance=.
    let view = huts_view(3000, vec![building(1, (12, 10))], Vec::new());
    assert_eq!(rally_distance(&view, &on, (70, 10)), 10);
}

#[test]
fn crossing_watch_uses_the_home_bank_or_the_middle_of_a_narrow_strip() {
    let path: Vec<_> = (0..=20).rev().map(|i| (10 + 4 * i, 50)).collect();
    let home = (10, 50);
    assert_eq!(crossing_post(&path, home, 15, |c| c.0 == 46, |_| false), Some((42, 50)));
    assert_eq!(crossing_post(&path, home, 15, |_| false, |(x, y)| {
        (42..=58).contains(&x) && y.abs_diff(50) >= 5
    }), Some((50, 50)));
    assert_eq!(crossing_post(&path, home, 15, |_| false, |_| false), None);
}

#[test]
fn ferry_aborts_an_exposed_landing_and_selects_another_beach() {
    let mut f=FerryField::new();
    let mut state=f.crossing();
    let tuning=BrainTuning{next_gen:true,..finishing()};
    f.view.seen.push(Seen{id:80, owner:f.sim.interner().get("Russians").unwrap(),
        type_id:f.sim.interner().get("GUNNER").unwrap(),kind:Kind::Vehicle,cell:(44,30),hp:300,
        on_bridge:false,cargo:vec![],invulnerable:false});
    let shore=[(50,(52,30),f.refinery)];
    // A safe boat without a course gets a bounded retry before it
    // gives up on the beach. No unloading or retreat during the wait.
    let first = f.think(&tuning,&mut state,&shore);
    assert_eq!(state.trips[0].leg,Leg::Crossing);
    assert!(!first.iter().any(|c| matches!(c, Command::UnloadPassengers { transport_id: 10 })));
    assert!(first.iter().any(|c| matches!(c, Command::Stop { entity_id: 10 })));
    let initial = f.view.frame;
    f.view.frame = 950;
    f.think(&tuning,&mut state,&shore);
    assert_eq!(state.trips[0].leg,Leg::Returning);
    assert!(state.landing.is_none());
    f.think(&tuning,&mut state,&shore);
    let at=state.landing.unwrap();
    assert!(distance_sq(at,(44,30))>13*13);
    assert!((40..=41).contains(&at.0));

    f.view.frame = initial;
    let mut sailing = f.crossing();
    sailing.courses.insert(10, crate::sim::commander_state::Course {
        duty: crate::sim::commander_state::Duty::Transport,
        goal: (42, 30), turns: vec![(42, 30)], started: 500, progress: 570, remaining: 144,
    });
    f.think(&tuning, &mut sailing, &shore);
    assert_eq!(sailing.trips[0].leg, Leg::Crossing);
    assert!(distance_sq(sailing.landing.unwrap(), (44, 30)) > 13 * 13);
}

#[test]
fn a_grouped_gun_aborts_the_landing_and_the_passengers_return_home() {
    let mut f = FerryField::new();
    let mut state = f.crossing();
    let tuning = BrainTuning { next_gen: true, finish_crossings: false, ..Default::default() };
    f.view.own[0].cell = (42, 30);
    let gun = Seen {
        id: 80, owner: f.view.enemies[0], type_id: f.sim.interner().get("GUNNER").unwrap(),
        kind: Kind::Vehicle, cell: (47, 47), hp: 300, on_bridge: false,
        cargo: vec![], invulnerable: false,
    };
    f.view.add_grouped_contact(Seen { id: 81, cell: (44, 30), ..gun.clone() });
    f.view.seen.push(gun);
    let shore = [(50, (52, 30), f.refinery)];
    let commands = f.think(&tuning, &mut state, &shore);
    assert!(commands.iter().all(|c| !matches!(c, Command::UnloadPassengers { .. })));
    assert_eq!(state.trips[0].leg, Leg::Returning);
    f.view.own[0].cell = state.rally;
    f.view.frame += 60;
    let home = f.think(&tuning, &mut state, &[]);
    assert!(home.iter().any(|c| matches!(c, Command::UnloadPassengers { transport_id: 10 })));
}

#[test]
fn ferry_waits_for_unloading_progress_before_moving_stalled_boats_apart() {
    let mut f = FerryField::new();
    let tuning = BrainTuning {
        next_gen: true,
        ..finishing()
    };
    let mut state = f.crossing();
    state.trips[0].leg = Leg::Returning;
    state.trips.push(Trip {
        transport: 11,
        ..state.trips[0].clone()
    });
    state.landing = None;
    f.view.own[0].mission = Some(MissionType::Guard);
    f.view.own[0].cell = state.rally;
    f.view.own.push(Own {
        id: 11,
        cell: (13, 30),
        ..f.view.own[0].clone()
    });
    f.view.own.push(engineer_at(20, (15, 30)));
    f.view.frame = 1600;
    // The voyage itself took much longer than the retry interval.
    let first = f.think(&tuning, &mut state, &[]);
    assert_eq!(first.len(), 2);
    assert!(
        first
            .iter()
            .all(|c| matches!(c, Command::UnloadPassengers { .. }))
    );
    for ship in &mut f.view.own[..2] {
        ship.mission = Some(MissionType::Unload);
    }
    f.view.frame += 240;
    assert!(f.think(&tuning, &mut state, &[]).is_empty());
    f.view.frame += 30;
    for ship in &mut f.view.own[..2] {
        ship.passengers = 1;
    }
    assert!(f.think(&tuning, &mut state, &[]).is_empty());
    f.view.frame += 299;
    assert!(f.think(&tuning, &mut state, &[]).is_empty());
    // Both ramps remain active with every exit blocked. Give each
    // stranded boat a different free cell and leave the engineer alone.
    f.view.frame += 1;
    let moves = f.think(&tuning, &mut state, &[]);
    let mut cells = Vec::new();
    for command in moves {
        let Command::Move {
            entity_id,
            target_rx,
            target_ry,
        } = command
        else {
            panic!("expected relocation");
        };
        assert!(matches!(entity_id, 10 | 11));
        let cell = (target_rx, target_ry);
        assert!(!f.view.own.iter().any(|u| u.cell == cell));
        assert!(!cells.contains(&cell));
        cells.push(cell);
    }
    assert_eq!(cells.len(), 2);
    assert_eq!(state.trips.len(), 2);
}

#[test]
fn ferry_without_the_route_planner_keeps_the_existing_unload_and_deadline() {
    let mut field = FerryField::new();
    let mut state = field.crossing();
    state.landing = None;
    field.view.own[0].cell = (14, 30);
    field.view.own[0].mission = Some(MissionType::Move);
    let unload = |commands: &[Command]| {
        commands
            .iter()
            .any(|c| matches!(c, Command::UnloadPassengers { transport_id: 10 }))
    };
    let tuning = BrainTuning {
        next_gen: false,
        ..finishing()
    };
    let mut returning = state.clone();
    returning.trips[0].leg = Leg::Returning;
    assert!(unload(&field.think(&tuning, &mut returning, &[])));
    // Loss of the destination does not restart the crossing deadline.
    assert!(unload(&field.think(&tuning, &mut state, &[])));
    assert_eq!(state.trips[0].leg, Leg::Crossing);
    field.view.frame = state.trips[0].frame + 3000;
    assert!(unload(&field.think(&tuning, &mut state, &[])));
    field.view.frame += 1;
    assert!(field.think(&tuning, &mut state, &[]).is_empty());
    assert!(state.trips.is_empty());
}

#[test]
fn ferry_recovers_an_unassigned_load_without_interrupting_a_busy_ship() {
    let mut f = FerryField::new();
    let tuning = BrainTuning {
        next_gen: true,
        ..finishing()
    };
    let mut state = ArmyState {
        rally: (12, 30),
        ..Default::default()
    };
    // The loading order completed after the destination disappeared.
    let commands = f.think(&tuning, &mut state, &[]);
    assert_eq!(state.trips.len(), 1);
    assert_eq!(state.trips[0].leg, Leg::Returning);
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Command::Move { entity_id: 10, .. }))
    );
    assert!(
        !commands
            .iter()
            .any(|c| matches!(c, Command::UnloadPassengers { .. }))
    );
    f.view.frame += 60;
    f.view.own[0].cell = state.rally;
    let home = f.think(&tuning, &mut state, &[]);
    assert!(
        home.iter()
            .any(|c| matches!(c, Command::UnloadPassengers { transport_id: 10 }))
    );
    f.view.own[0].mission = Some(MissionType::Unload);
    f.view.frame += 60;
    assert!(f.think(&tuning, &mut state, &[]).is_empty());
    f.view.own[0].passengers = 0;
    f.view.frame += 60;
    assert!(f.think(&tuning, &mut state, &[]).is_empty());
    assert!(state.trips.is_empty());
    f.view.own[0].passengers = 2;
    f.view.own[0].in_team = true;
    f.view.own[0].mission = Some(MissionType::Guard);
    f.view.frame += 60;
    assert!(f.think(&tuning, &mut state, &[]).is_empty());
    assert!(state.trips.is_empty());
}

#[test]
fn ferry_finishes_the_last_two_cells_after_an_idle_stop() {
    let mut f = FerryField::new();
    let mut state = f.crossing();
    let tuning = BrainTuning { next_gen: true, ..finishing() };
    let shore = [(50, (52, 30), f.refinery)];
    f.view.own[0].cell = (40, 30);
    f.view.own[0].mission = Some(MissionType::Guard);
    for _ in 0..2 {
        f.view.frame += 60;
        let commands = f.think(&tuning, &mut state, &shore);
        assert!(commands.iter().any(|c| matches!(c,
            Command::Move { entity_id: 10, target_rx: 42, target_ry: 30 }
        )), "{commands:?}");
    }
}

#[test]
fn cleanup_uses_the_current_survey_and_the_targets_own_losses() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::MatchStatistics;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=YARD\n[YARD]\nStrength=1000\nCost=3000\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Russians").unwrap();
    let mut view = huts_view(20_000, Vec::new(), Vec::new());
    view.seen.push(Seen {
        id: 900, owner, type_id: sim.interner().get("YARD").unwrap(),
        kind: Kind::Building, cell: (10, 10), hp: 1000, on_bridge: false,
        cargo: Vec::new(), invulnerable: false,
    });
    let mut memory = Memory::default();
    memory.destroyed = 1000;
    view.remember(&mut memory);
    let cleanup = |sim: &Simulation, memory: &Memory, frame| {
        formation::exposed_remnant(sim, memory, &profiles, 900, frame)
    };
    assert!(!cleanup(&sim, &memory, view.frame));
    sim.houses_mut_for_test().get_mut(&owner).unwrap()
        .set_stats_for_test(MatchStatistics::from_totals_for_test(0, 0, 0, 1, 0));
    assert!(cleanup(&sim, &memory, view.frame));
    assert!(!cleanup(&sim, &memory, view.frame + 100));
    view.frame = 100;
    view.remember(&mut memory);
    assert!(!cleanup(&sim, &memory, view.frame));
}

#[test]
fn engineers_prefer_defined_powers_in_enabled_slots_of_renamed_sites() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules=RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=STRIP\n1=EMPTY\n2=DEPOT\n3=EXTRA\n4=OPTIONAL\n5=LOCKED\n6=OWNER\n7=NEG\n\
         [STRIP]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon2=Supplies\n\
         [EMPTY]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon2=Undefined\n\
         [DEPOT]\nStrength=400\nCapturable=yes\nNeedsEngineer=no\nSuperWeapon=Supplies\n\
         [EXTRA]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapons=Supplies\n\
         [OPTIONAL]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon=Strike\n\
         [LOCKED]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon=HumanOnly\n\
         [OWNER]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon=SelfAux\n\
         [NEG]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon=BlockSelf\n\
         [SuperWeaponTypes]\n0=Supplies\n1=Strike\n2=HumanOnly\n3=SelfAux\n4=BlockSelf\n\
         [HumanOnly]\nType=ParaDrop\nSW.AllowAI=no\n[SelfAux]\nType=ParaDrop\nAuxBuilding=OWNER\n\
         [BlockSelf]\nType=ParaDrop\nSW.NegBuildings=NEG\n[Supplies]\nType=ParaDrop\n\
         [Strike]\nType=LightningStorm\nDisableableFromShell=yes\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.session_mut_for_test()
        .game_options_mut_for_test()
        .super_weapons = false;
    for (x, name, eligible) in [
        (5, "STRIP", true),
        (10, "EMPTY", false),
        (15, "DEPOT", false),
        (20, "EXTRA", true),
        (25, "OPTIONAL", false),
        (30, "LOCKED", false),
        (35, "OWNER", true),
        (40, "NEG", false),
    ] {
        let id = sim
            .spawn_object(name, "Americans", x, 10, 0, &rules)
            .unwrap();
        assert_eq!(
            super::super::prefers_tech_power(
                &sim,
                &rules,
                sim.interner().get("Russians").unwrap(),
                id,
                96 * 96,
            ),
            eligible,
            "{name}"
        );
    }
}

#[test]
fn engineers_train_for_a_power_within_reach_only() {
    use super::super::{CommanderState, Dice};
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [InfantryTypes]\n0=WORKER\n[BuildingTypes]\n0=RACKS\n1=STRIP\n2=DEPOT\n\
         [WORKER]\nStrength=75\nCost=500\nSpeed=4\nOwner=Americans,Russians\nPrerequisite=RACKS\nEngineer=yes\nTechLevel=1\n\
         [RACKS]\nStrength=600\nCost=500\nOwner=Americans,Russians\nFactory=InfantryType\nSight=110\nTechLevel=1\n\
         [STRIP]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon2=Supplies\n\
         [DEPOT]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\n\
         [SuperWeaponTypes]\n0=Supplies\n[Supplies]\nType=ParaDrop\n",
    )).unwrap();
    let worker = rules
        .type_array_index(
            crate::rules::object_type::ObjectCategory::Infantry,
            "WORKER",
        )
        .unwrap();
    for (site, distance, next_gen, train) in [
        ("DEPOT", 65, true, true),
        ("DEPOT", 66, true, false),
        ("STRIP", 66, false, false),
        ("STRIP", 96, true, true),
        ("STRIP", 97, true, false),
    ] {
        let mut sim = rival_arena_with_size(&rules, 91, 128);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Americans").unwrap();
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(1_000);
        sim.spawn_object("RACKS", "Americans", 12, 12, 0, &rules)
            .unwrap();
        sim.spawn_object(site, "Russians", 12 + distance, 12, 0, &rules)
            .unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let tuning = BrainTuning {
            next_gen,
            smart_macro: true,
            infantry_credits: 5_000,
            ..BrainTuning::default()
        };
        let mut state = CommanderState::default();
        let _ = super::super::think(
            &sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        assert_eq!(
            state.plan.infantry.contains(&worker),
            train,
            "{site} {distance} {next_gen}"
        );
    }
}

#[test]
fn engineers_walk_to_a_useful_airport_before_riding_to_oil() {
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[Water]\nFloat=100%\n\
         [SuperWeaponTypes]\n0=Supply\n1=Hidden\n\
         [Supply]\nType=ParaDrop\n[Hidden]\nType=ParaDrop\nSW.AllowAI=no\n\
         [BuildingTypes]\n0=STRIP\n1=OIL\n2=LOCKED\n3=FACTORY\n[FACTORY]\nStrength=500\nCost=2000\nCapturable=yes\nFactory=UnitType\n\
         [STRIP]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon=Supply\n\
         [OIL]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nProduceCashAmount=10\nProduceCashDelay=30\n\
         [LOCKED]\nStrength=400\nCapturable=yes\nNeedsEngineer=yes\nSuperWeapon=Hidden\n\
         [InfantryTypes]\n0=WORKER\n[WORKER]\nStrength=60\nSpeed=4\nEngineer=yes\nSize=1\n\
         [VehicleTypes]\n0=VAN\n[VAN]\nPassengers=1\nSizeLimit=1\nStrength=200\nSpeed=10\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 5, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let engineer = sim
        .spawn_object("WORKER", "Russians", 12, 30, 0, &rules)
        .unwrap();
    let van = sim
        .spawn_object("VAN", "Russians", 14, 30, 0, &rules)
        .unwrap();
    let oil = sim
        .spawn_object("OIL", "Americans", 52, 30, 0, &rules)
        .unwrap();
    let airport = sim
        .spawn_object("STRIP", "Americans", 44, 30, 0, &rules)
        .unwrap();
    let locked = sim
        .spawn_object("LOCKED", "Americans", 48, 34, 0, &rules)
        .unwrap();
    let factory = sim
        .spawn_object("FACTORY", "Americans", 36, 42, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    view.base_center = (12, 30);
    // The terrain fixture has no fog grid to supply the route bounds.
    view.map_size = (sim.session().map_width(), sim.session().map_height());
    view.frame = 200;
    view.tech = vec![(oil, (52, 30))];
    // The airport is in enemy hands, the derrick is unguarded and neutral.
    let enemy = sim.interner().get("Americans").unwrap();
    view.enemies = vec![enemy];
    view.seen = vec![Seen {
        id: airport,
        owner: enemy,
        type_id: sim.interner().get("STRIP").unwrap(),
        kind: Kind::Building,
        cell: (44, 30),
        hp: 400,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    }];
    // The same carrier could also take the engineer on an offensive raid.
    view.seen.push(Seen {
        id: factory,
        cell: (36, 42),
        type_id: sim.interner().get("FACTORY").unwrap(),
        ..view.seen[0].clone()
    });
    let decide = |v: &View, state: &mut ArmyState| {
        let mut orders = Orders::new(owner, u64::from(v.frame), v.frame);
        think(
            &sim,
            &rules,
            v,
            &Memory::default(),
            &profiles,
            &BrainTuning {
                next_gen: true,
                smart_macro: true,
                multi_tactics: true,
                ..Default::default()
            },
            state,
            &mut orders,
            &[],
            &mut Dice::new(1),
            &mut Vec::new(),
        );
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    let mut underway = ArmyState::default();
    decide(&view, &mut underway);
    assert_eq!(underway.tech_ride.map(|r| r.target), Some(oil));
    view.tech.push((airport, (44, 30)));
    view.frame += 30;
    decide(&view, &mut underway);
    assert_eq!(underway.tech_ride.map(|r| r.target), Some(oil));
    let mut fresh = ArmyState::default();
    let orders = decide(&view, &mut fresh);
    assert!(fresh.tech_ride.is_none());
    assert!(fresh.insertions.is_empty());
    assert_eq!(
        fresh.hut_trips.get(&engineer).map(|t| t.hut),
        Some(airport),
        "{orders:?}"
    );
    let capture = Command::CaptureBuilding {
        engineer_id: engineer,
        target_building_id: airport,
    };
    assert!(orders.contains(&capture), "{orders:?}");
    view.own.retain(|u| u.id != van);
    let mut on_foot = ArmyState::default();
    decide(&view, &mut on_foot);
    assert_eq!(on_foot.hut_trips[&engineer].hut, airport);
    // A power this AI cannot receive is no reason to buy a shuttle.
    flood(&mut sim, &rules, 64, (0..64).map(|y| (26, y)));
    view.tech = vec![(locked, (48, 34))];
    assert!(!tech_rides::needs_crossing(
        &sim,
        &rules,
        &view,
        &ArmyState::default()
    ));
    view.tech = vec![(airport, (44, 30))];
    assert!(tech_rides::needs_crossing(
        &sim,
        &rules,
        &view,
        &ArmyState::default()
    ));
}

/// Two rivals nearly as far away, as each adds buildings: the distances of
/// a recorded match, in which the army turned around at every step.
#[test]
fn the_army_keeps_its_front_until_another_is_clearly_nearer() {
    let base = (57, 101);
    let (north, south) = ((97, 57), (105, 140));
    let faces_south = |cell: (u16, u16)| cell.1 > base.1;
    assert_eq!(facing_front([south].into_iter(), base, |_| false), Some(south));
    assert_eq!(facing_front([north, south].into_iter(), base, faces_south), Some(south));
    // Its own front may still advance, and a tie break does not turn it.
    let power = (101, 139);
    let all = [north, (92, 55), south, power];
    assert_eq!(facing_front(all.into_iter(), base, faces_south), Some(power));
    // Without a front yet, or with one clearly nearer, it takes the nearest.
    assert_eq!(facing_front(all.into_iter(), base, |_| false), Some((92, 55)));
    let outpost = (75, 75);
    let all = [north, south, power, outpost];
    assert_eq!(facing_front(all.into_iter(), base, faces_south), Some(outpost));
    // The front it faced is gone.
    assert_eq!(facing_front([north].into_iter(), base, faces_south), Some(north));
    assert_eq!(facing_front(std::iter::empty(), base, faces_south), None);
}
