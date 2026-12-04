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
