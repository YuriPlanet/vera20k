use super::*;

/// One defense at `cell` whose fire carries `reach` cells, on an open map of
/// 80 by 80 cells.
fn one_defense(cell: (u16, u16), reach: i32) -> Dangers {
    let threat = Threat {
        cell,
        type_id: crate::sim::intern::StringInterner::new().intern("GAPILL"),
        hp: 400,
        defense: true,
        repulse: false,
        cargo: Vec::new(),
    };
    Dangers::cover(vec![threat], &[reach], (80, 80))
}

fn distance_sq(a: (u16, u16), b: (u16, u16)) -> i32 {
    super::super::model::distance_sq(a, b)
}

#[test]
fn a_weak_unit_goes_around_fire_it_knows_of() {
    let sim = Simulation::new();
    let dangers = one_defense((40, 40), 8);
    // A defense that kills the unit within a tile: the way keeps out of its
    // reach.
    let way = find(&sim, &dangers, &[2000], 100, None, (8, 40), (72, 40), &[]).unwrap();
    assert_eq!(way.lost, 0);
    assert!(way.passes.is_empty());
    assert_eq!(way.turns.last(), Some(&(72, 40)));
    assert!(
        way.path
            .iter()
            .all(|&middle| distance_sq(middle, (40, 40)) > 8 * 8)
    );
    assert!(
        way.turns
            .iter()
            .any(|&(_, y)| (i32::from(y) - 40).abs() > 8),
        "it turns aside"
    );
    // Fire that hurts it nothing: the straight way.
    let straight = find(&sim, &dangers, &[0], 100, None, (8, 40), (72, 40), &[]).unwrap();
    assert!(
        straight
            .turns
            .iter()
            .all(|&(_, y)| (i32::from(y) - 40).abs() <= TILE)
    );
    assert!(straight.turns.len() <= way.turns.len());
}

#[test]
fn a_way_through_fire_counts_the_health_it_costs() {
    let sim = Simulation::new();
    let dangers = one_defense((40, 40), 8);
    // From inside the fire, the unit loses health getting out.
    let way = find(&sim, &dangers, &[2000], 100, None, (40, 44), (72, 40), &[]).unwrap();
    assert!(way.lost > 0);
    assert_eq!(way.passes, vec![0]);
    // A sturdier unit loses less of its health on the same way.
    let sturdy = find(&sim, &dangers, &[2000], 1000, None, (40, 44), (72, 40), &[]).unwrap();
    assert!(sturdy.lost < way.lost);
}

#[test]
fn a_way_keeps_out_of_the_circles_it_shuns() {
    let sim = Simulation::new();
    let dangers = one_defense((0, 0), 0);
    let shun = [((40, 40), 10)];
    let way = find(&sim, &dangers, &[0], 100, None, (8, 40), (72, 40), &shun).unwrap();
    let inner = &way.path[1..way.path.len() - 1];
    assert!(
        inner
            .iter()
            .all(|&middle| distance_sq(middle, (40, 40)) > 10 * 10)
    );
    assert_eq!(way.turns.last(), Some(&(72, 40)));
    // Off the map there is no way.
    assert_eq!(
        find(&sim, &dangers, &[0], 100, None, (8, 40), (90, 40), &[]),
        None
    );
}

#[test]
fn a_unit_heads_for_the_first_turn_not_yet_reached() {
    let way = Way {
        turns: vec![(10, 10), (20, 10), (30, 10)],
        ..Way::default()
    };
    assert_eq!(way.next_from((9, 10), 4), Some((20, 10)));
    assert_eq!(way.next_from((0, 10), 4), Some((10, 10)));
    let last = Way {
        turns: vec![(10, 10)],
        ..Way::default()
    };
    assert_eq!(last.next_from((9, 10), 4), Some((10, 10)));
    assert_eq!(Way::default().next_from((9, 10), 4), None);
}

#[test]
fn an_army_way_weighs_the_enemy_that_beat_it_back() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=HTNK\n[Warheads]\n0=AP\n[HTNK]\nStrength=400\nArmor=heavy\nCost=900\n\
         Primary=120mm\n[120mm]\nDamage=90\nROF=65\nRange=5.75\nProjectile=Cannon\nWarhead=AP\n\
         [Cannon]\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut interner = crate::sim::intern::StringInterner::new();
    let tank = interner.intern("HTNK");
    let profiles = Profiles::new(&interner, &rules);
    let threat = |repulse| Threat {
        cell: (40, 40),
        type_id: tank,
        hp: 400,
        defense: false,
        repulse,
        cargo: Vec::new(),
    };
    let dangers = Dangers::cover(vec![threat(false), threat(true)], &[8, 12], (80, 80));
    let mut army = Force::default();
    army.add(tank, profiles.get(tank).unwrap(), 400);
    // A tank it sees counts nothing for the army's way: the army fights it
    // wherever it meets it. The tanks that beat an attack back there count,
    // as a defense does.
    let fire = dangers.defense_fire_at(&profiles, &army);
    assert_eq!(fire[0], 0);
    assert!(fire[1] > 0);
}
