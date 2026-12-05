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

fn engineer_at(id: u64, cell: (u16, u16)) -> Own {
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
        disguised_as_enemy: false,
        invulnerable: false,
    }
}

fn huts_view(frame: u32, own: Vec<Own>, huts: Vec<(u64, (u16, u16))>) -> View {
    View {
        sight: Default::default(),
        frame,
        owner: InternedId::default(),
        enemies: Vec::new(),
        own,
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
    let profiles = Profiles::new(&sim.interner, &rules);
    let aircraft = Own {
        type_id: sim.interner.get("JET").unwrap(),
        kind: Kind::Air,
        hp: 200,
        category: EntityCategory::Aircraft,
        ..engineer_at(1, (10, 10))
    };
    let mut view = huts_view(130, vec![aircraft.clone()], Vec::new());
    let contact = Seen {
        id: 2,
        owner: sim.intern("Enemy"),
        type_id: sim.interner.get("TANK").unwrap(),
        kind: Kind::Vehicle,
        cell: (30, 30),
        hp: 300,
        on_bridge: false,
        cargo: Vec::new(),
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
            &mut Vec::new(),
        );
        orders.groups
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
fn scouting_learns_ore_and_depletion_only_inside_current_sight() {
    let mut view = huts_view(0, Vec::new(), Vec::new());
    view.map_size = (64, 64);
    let field = (44, 44);
    let ore = |(x, y)| (40..48).contains(&x) && (40..48).contains(&y);
    assert!(ore_fields(&view, &[], |_| panic!("read unseen terrain")).is_empty());
    view.sight.add_source(field, 9);
    let known = ore_fields(&view, &[], |cell| {
        assert!(view.sight.sees(cell));
        ore(cell)
    });
    assert_eq!(known, [field]);
    view.sight = Default::default();
    assert_eq!(
        ore_fields(&view, &known, |_| panic!("read depleted ore under fog")),
        known
    );
    view.sight.add_source(field, 9);
    assert!(ore_fields(&view, &known, |_| false).is_empty());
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
    let profiles = Profiles::new(&sim.interner, &rules);
    let ready_jet = Own {
        type_id: sim.interner.get("JET").unwrap(),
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
        type_id: sim.interner.get("TANK").unwrap(),
        kind: Kind::Vehicle,
        cell: (30, 30),
        hp: 300,
        on_bridge: false,
        cargo: Vec::new(),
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
        &mut Vec::new(),
    );
    assert!(orders.groups.is_empty());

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
        &mut Vec::new(),
    );
    assert_eq!(orders.groups.len(), 1);
    assert_eq!(orders.groups[0].len(), 2);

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
        &mut Vec::new(),
    );
    assert_eq!(orders.groups.len(), 1);
    assert_eq!(orders.groups[0].len(), 1);
}

#[test]
fn cheap_scout_refuses_tanks_for_watching_and_keeps_post_death_cooldown() {
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n1=ADOG\n[BuildingTypes]\n0=POWR\n[Warheads]\n0=AP\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nPrimary=Gun\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nPrimary=Gun\n\
         [ADOG]\nStrength=100\nCost=200\nSpeed=8\nPrimary=Gun\n\
         [POWR]\nStrength=500\nCost=800\n\
         [Gun]\nDamage=25\nROF=30\nRange=5\nWarhead=AP\nProjectile=BULLET\n\
         [BULLET]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(9);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(&sim.interner, &rules);
    let mtnk = sim.interner.get("MTNK").unwrap();
    let e1 = sim.interner.get("E1").unwrap();
    let adog = sim.interner.get("ADOG").unwrap();
    let powr = sim.interner.get("POWR").unwrap();
    let tuning = BrainTuning::default();
    let buildings = vec![(99, (120, 120), powr)];
    let memory = Memory::default();

    let make_unit = |id: u64, type_id: InternedId, kind: Kind, category: EntityCategory| Own {
        type_id,
        kind,
        category,
        ..engineer_at(id, (20, 20))
    };

    // 6 tanks only: CheapScout must NOT send a 700-credit tank to watch the map.
    let tanks: Vec<Own> = (1..=6)
        .map(|id| make_unit(id, mtnk, Kind::Vehicle, EntityCategory::Unit))
        .collect();
    let tank_refs: Vec<&Own> = tanks.iter().collect();
    let mut state = ArmyState {
        rally: (20, 20),
        ..ArmyState::default()
    };
    let view = huts_view(1000, tanks.clone(), Vec::new());
    let mut orders = Orders::new(view.owner, 1000, 1000);
    scout(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        &tank_refs,
        &buildings,
        &[],
        Some((120, 120)),
        None,
        &mut Vec::new(),
    );
    assert_eq!(state.scout, None);

    // 5 tanks + 1 GI + 1 Dog: picks the fast cheap Dog (cost 200, speed 8).
    let gi = make_unit(10, e1, Kind::Infantry, EntityCategory::Infantry);
    let dog = make_unit(11, adog, Kind::Infantry, EntityCategory::Infantry);
    let mut mixed: Vec<Own> = tanks.iter().take(5).cloned().collect();
    mixed.push(gi.clone());
    mixed.push(dog.clone());
    let mixed_refs: Vec<&Own> = mixed.iter().collect();
    let view = huts_view(1000, mixed.clone(), Vec::new());
    let mut orders = Orders::new(view.owner, 1000, 1000);
    scout(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        &mixed_refs,
        &buildings,
        &[],
        Some((120, 120)),
        None,
        &mut Vec::new(),
    );
    assert_eq!(state.scout, Some(11));
    assert_eq!(state.scout_frame, 1000);

    // Alive at frame 2500: refreshes scout_frame to 2500 (so cooldown counts from death).
    let view = huts_view(2500, mixed.clone(), Vec::new());
    let mut orders = Orders::new(view.owner, 2500, 2500);
    scout(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        &mixed_refs,
        &buildings,
        &[],
        Some((120, 120)),
        None,
        &mut Vec::new(),
    );
    assert_eq!(state.scout, Some(11));
    assert_eq!(state.scout_frame, 2500);

    // Dog dies AND army dips below WATCH_ARMY (5 units) at frame 2530.
    let small: Vec<Own> = tanks.iter().take(5).cloned().collect();
    let small_refs: Vec<&Own> = small.iter().collect();
    let view = huts_view(2530, small.clone(), Vec::new());
    let mut orders = Orders::new(view.owner, 2530, 2530);
    scout(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        &small_refs,
        &buildings,
        &[],
        Some((120, 120)),
        None,
        &mut Vec::new(),
    );
    assert_eq!(state.scout, None);
    assert_eq!(state.scout_frame, 2500);

    // Army returns to 6 units (5 tanks + GI) at frame 2600: still inside 2*ScoutFrames (1800) post-death cooldown!
    let mut regrown: Vec<Own> = tanks.iter().take(5).cloned().collect();
    regrown.push(gi);
    let regrown_refs: Vec<&Own> = regrown.iter().collect();
    let view = huts_view(2600, regrown.clone(), Vec::new());
    let mut orders = Orders::new(view.owner, 2600, 2600);
    scout(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        &regrown_refs,
        &buildings,
        &[],
        Some((120, 120)),
        None,
        &mut Vec::new(),
    );
    assert_eq!(state.scout, None);

    // After full post-death cooldown (2500 + 1800 = 4300), GI is dispatched.
    let view = huts_view(4300, regrown.clone(), Vec::new());
    let mut orders = Orders::new(view.owner, 4300, 4300);
    scout(
        &sim,
        &view,
        &memory,
        &profiles,
        &tuning,
        &mut state,
        &mut orders,
        &regrown_refs,
        &buildings,
        &[],
        Some((120, 120)),
        None,
        &mut Vec::new(),
    );
    assert_eq!(state.scout, Some(10));
}

#[test]
fn cheap_scout_holds_at_rally_when_finding_route_is_lethal() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=E1\n[BuildingTypes]\n0=TOWER\n[Warheads]\n0=AP\n\
         [E1]\nStrength=100\nCost=200\nSpeed=4\nPrimary=Gun\n\
         [TOWER]\nStrength=500\nCost=1000\nIsBaseDefense=yes\nPrimary=Laser\n\
         [Gun]\nDamage=10\nROF=30\nRange=4\nWarhead=AP\nProjectile=BULLET\n\
         [Laser]\nDamage=500\nROF=10\nRange=12\nWarhead=AP\nProjectile=BULLET\n\
         [BULLET]\nAG=yes\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 11, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(&sim.interner, &rules);
    let e1 = sim.interner.get("E1").unwrap();
    let tower = sim.interner.get("TOWER").unwrap();
    let gi = Own {
        type_id: e1,
        kind: Kind::Infantry,
        hp: 100,
        category: EntityCategory::Infantry,
        ..engineer_at(1, (10, 10))
    };
    let mut view = huts_view(100, vec![gi.clone()], Vec::new());
    view.map_size = (64, 64);
    let mut memory = Memory::default();
    // Lethal defense sitting directly on the unexplored start (40, 40).
    memory.objects.insert(
        50,
        super::super::view::Remembered {
            owner: sim.intern("Enemy"),
            type_id: tower,
            cell: (40, 40),
            hp: 500,
            seen: 90,
            building: true,
            lost: false,
            cargo: Vec::new(),
        },
    );
    let dangers = Dangers::new(&view, &memory, &profiles, &[]);
    let mut state = ArmyState {
        rally: (12, 12),
        ..ArmyState::default()
    };
    let mut orders = Orders::new(view.owner, 100, 100);
    scout(
        &sim,
        &view,
        &memory,
        &profiles,
        &BrainTuning::default(),
        &mut state,
        &mut orders,
        &[&gi],
        &[],
        &[(40, 40)],
        Some((40, 40)),
        Some(&dangers),
        &mut Vec::new(),
    );
    assert_eq!(state.scout, Some(1));
    // Scout holds at rally (12, 12) instead of driving into the lethal tower at (40, 40).
    assert!(
        matches!(
            orders.groups.first().and_then(|g| g.first()).map(|e| &e.payload),
            Some(Command::Move {
                entity_id: 1,
                target_rx: 12,
                target_ry: 12,
            })
        ),
        "expected Move to rally (12, 12), got {:?}",
        orders.groups
    );

    // Legacy CheapScout=no falls back to a straight-line move into (40, 40).
    let legacy = BrainTuning {
        cheap_scout: false,
        ..BrainTuning::default()
    };
    let mut legacy_state = ArmyState {
        rally: (12, 12),
        ..ArmyState::default()
    };
    let mut legacy_orders = Orders::new(view.owner, 100, 100);
    scout(
        &sim,
        &view,
        &memory,
        &profiles,
        &legacy,
        &mut legacy_state,
        &mut legacy_orders,
        &[&gi],
        &[],
        &[(40, 40)],
        Some((40, 40)),
        Some(&dangers),
        &mut Vec::new(),
    );
    assert!(
        matches!(
            legacy_orders
                .groups
                .first()
                .and_then(|g| g.first())
                .map(|e| &e.payload),
            Some(Command::Move {
                entity_id: 1,
                target_rx: 40,
                target_ry: 40,
            })
        ),
        "legacy CheapScout=no should preserve straight-line move to (40, 40), got {:?}",
        legacy_orders.groups
    );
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
    let owner = sim.interner.get("Russians").unwrap();
    // Simulate heavy lifetime spending (100,000 credits) on buildings/trades.
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_spent_for_test(100_000);
    let profiles = Profiles::new(&sim.interner, &rules);
    let mtnk = sim.interner.get("MTNK").unwrap();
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
    view.enemies = vec![sim.interner.get("Americans").unwrap()];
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
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .economy_mut()
        .set_spent_for_test(4_000);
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
    let profiles = Profiles::new(&sim.interner, &rules);
    let mtnk = sim.interner.get("MTNK").unwrap();
    let atesla = sim.interner.get("ATESLA").unwrap();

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
}

#[test]
fn cheap_scout_releases_expensive_opening_tank_once_enemy_is_found() {
    use crate::map::entities::EntityCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=MTNK\n\
         [Warheads]\n0=AP\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nPrimary=Cannon\n\
         [Cannon]\nDamage=65\nROF=60\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 48);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(&sim.interner, &rules);
    let mtnk = sim.interner.get("MTNK").unwrap();
    let tuning = BrainTuning {
        cheap_scout: true,
        keep_scouting: true,
        ..BrainTuning::default()
    };

    let tanks: Vec<Own> = (1..=8u64)
        .map(|id| Own {
            type_id: mtnk,
            kind: Kind::Vehicle,
            hp: 300,
            category: EntityCategory::Unit,
            ..engineer_at(id, (10, 10))
        })
        .collect();
    let tank_refs: Vec<&Own> = tanks.iter().collect();
    let memory = Memory::default();
    let mut state = ArmyState::default();

    // Opening search (frame=100 < 4500, no known buildings): fast tank may scout.
    let view_find = huts_view(100, tanks.clone(), Vec::new());
    let mut orders_find = Orders::new(view_find.owner, 100, 100);
    scout(
        &sim,
        &view_find,
        &memory,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_find,
        &tank_refs,
        &[],
        &[(36, 36)],
        Some((36, 36)),
        None,
        &mut Vec::new(),
    );
    assert!(
        state.scout.is_some(),
        "opening search with only tanks should dispatch one fast tank"
    );

    // Enemy building spotted (finding -> false): CheapScout=yes must release the
    // expensive tank back to the main army rather than keeping it on watch duty.
    let buildings = vec![(900u64, (36, 36), mtnk)];
    let view_watch = huts_view(1200, tanks.clone(), Vec::new());
    let mut orders_watch = Orders::new(view_watch.owner, 1200, 1200);
    scout(
        &sim,
        &view_watch,
        &memory,
        &profiles,
        &tuning,
        &mut state,
        &mut orders_watch,
        &tank_refs,
        &buildings,
        &[],
        Some((36, 36)),
        None,
        &mut Vec::new(),
    );
    assert_eq!(
        state.scout, None,
        "CheapScout=yes must release an expensive opening tank once the enemy base is found"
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
    let profiles = Profiles::new(&sim.interner, &rules);
    let mtnk = sim.interner.get("MTNK").unwrap();
    let refn = sim.interner.get("GAREFN").unwrap();
    let powr = sim.interner.get("GAPOWR").unwrap();
    let enemy = sim.interner.intern("Enemy");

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
    let wing = state.flank_wing.as_ref().expect("flank wing created");
    assert_eq!(wing.target, 901, "flank wing should target secondary outer refinery");
    assert!(
        state.wave.len() >= 6,
        "main wave must remain strong after splitting flank wing"
    );

    // If the wing drops to 1 survivor, it cleans up and returns instead of trickling 1-by-1.
    let survivor: Vec<&Own> = tanks.iter().filter(|u| u.id == taken[0]).collect();
    let mut orders2 = Orders::new(view.owner, 1230, 1230);
    let taken2 = tactics::manage_flank_wing(
        &sim,
        &rules,
        &huts_view(1230, survivor.iter().copied().cloned().collect(), Vec::new()),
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
    assert!(taken2.is_empty());
    assert!(state.flank_wing.is_none());
    assert!(state.flank_cooldown_until > 1230);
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
         [SCHP]\nStrength=300\nCost=1100\nSpeed=12\nConsideredAircraft=yes\nIsSimpleDeployer=yes\nDeployFire=yes\nPrimary=Gun\nSecondary=Arty\n\
         [BuildingTypes]\n0=ATESLA\n\
         [ATESLA]\nStrength=600\nCost=1500\nIsBaseDefense=yes\nPrimary=Gun\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(&sim.interner, &rules);
    let schp = sim.interner.get("SCHP").unwrap();
    let tesla = sim.interner.get("ATESLA").unwrap();
    let enemy = sim.interner.intern("Enemy");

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
        .groups
        .iter()
        .flatten()
        .any(|env| matches!(env.payload, Command::DeployMcv { entity_id: 1 }));
    assert!(
        deployed_cmd,
        "undeployed Siege Chopper over clear land within artillery range must deploy"
    );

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
        .groups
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
         [GAPOWR]\nStrength=600\nCost=800\nPower=200\n\
         [NASAM]\nStrength=600\nCost=1000\nIsBaseDefense=yes\nPrimary=AA\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 8, 40);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(&sim.interner, &rules);
    let disk = sim.interner.get("DISK").unwrap();
    let powr = sim.interner.get("GAPOWR").unwrap();
    let sam = sim.interner.get("NASAM").unwrap();
    let enemy = sim.interner.intern("Enemy");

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
        &mut Vec::new(),
    );
    assert_eq!(assigned.len(), 2);
    assert!(
        orders
            .groups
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
    let profiles = Profiles::new(&sim.interner, &rules);
    let spy_ty = sim.interner.get("SPY").unwrap();
    let e1_ty = sim.interner.get("E1").unwrap();
    let dog_ty = sim.interner.get("DOG").unwrap();
    let tany_ty = sim.interner.get("TANY").unwrap();
    let powr_ty = sim.interner.get("GAPOWR").unwrap();
    let enemy = sim.interner.intern("Enemy");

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
        orders1.groups.iter().flatten().any(|env| matches!(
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
        orders2.groups.iter().flatten().any(|env| matches!(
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
            .groups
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
        orders4.groups.iter().flatten().any(|env| matches!(
            env.payload,
            Command::PlantC4 {
                attacker_id: 20,
                target_building_id: 300
            }
        )),
        "C4 commando must plant C4 on adjacent CanC4 enemy building"
    );
}
