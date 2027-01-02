use super::*;
#[test]
fn a_ready_raid_waits_for_reachable_guns_and_disperses_until_the_last_rival_spends() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::commander_bridge::fixtures::insert_super_weapon;
    use crate::sim::superweapon::SuperWeaponInstance;
    use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[SuperWeaponTypes]\n0=Shift\n1=MoveGroup\n\
         [Shift]\nType=ChronoSphere\nRechargeTime=1\nPreClick=yes\n\
         [MoveGroup]\nType=ChronoWarp\nPostClick=yes\nPreDependent=ChronoSphere\n\
         [Warheads]\n0=Siege\n[Siege]\nVerses=100%,100%,100%,75%,50%,50%,200%,200%,200%,100%,100%\n\
         [Beam]\nDamage=100\nRange=10\nROF=40\nWarhead=Siege\n\
         [VehicleTypes]\n0=LANCE\n1=BEAMER\n2=SREF\n\
         [LANCE]\nStrength=200\nCost=1200\nSpeed=5\nPrimary=Beam\n\
         [BEAMER]\nStrength=200\nCost=1200\nSpeed=5\nPrimary=Beam\n\
         [SREF]\nStrength=200\nCost=1200\nSpeed=5\n\
         [BuildingTypes]\n0=YARD\n1=PORTAL\n\
         [YARD]\nConstructionYard=yes\nStrength=500\nCost=2500\nArmor=wood\n\
         [PORTAL]\nSuperWeapon=Shift\nStrength=500\nCost=2500\nArmor=wood\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 6, 96);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let key = |name| sim.interner().get(name).unwrap();
    let owner = key("Americans");
    let enemy = key("Russians");
    let shift = key("Shift");
    let portal = key("PORTAL");
    let gun = key("LANCE");
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = huts_view(
        1000,
        grid::square((20, 20))
            .enumerate()
            .map(|(i, cell)| Own {
                kind: Kind::Vehicle,
                type_id: if i == 8 { key("BEAMER") } else { gun },
                category: EntityCategory::Unit,
                ..engineer_at(i as u64 + 101, cell)
            })
            .collect(),
        vec![],
    );
    view.owner = owner;
    view.enemies = vec![enemy];
    view.base_center = (20, 20);
    view.map_size = (96, 96);
    let targets = [
        (80, (48, 50), key("YARD")),
        (81, (52, 50), key("YARD")),
        (82, (56, 50), key("YARD")),
    ];
    for (id, cell, type_id) in targets {
        view.seen.push(Seen {
            id,
            cell,
            type_id,
            owner: enemy,
            kind: Kind::Building,
            hp: 500,
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        });
    }
    view.own.push(Own {
        kind: Kind::Vehicle,
        type_id: key("SREF"),
        category: EntityCategory::Unit,
        ..engineer_at(124, (14, 14))
    });
    let set = |sim: &mut Simulation, who, ready| {
        let mut sw = SuperWeaponInstance::new(shift, who, 0);
        sw.set_is_active_for_test(ready);
        sw.set_is_ready_for_test(ready);
        sw.set_ready_tick_for_test(0);
        insert_super_weapon(sim, who, shift, sw);
    };
    set(&mut sim, owner, true);
    set(&mut sim, enemy, true);
    let mut state = ArmyState::default();
    state.warp_plan = Some(crate::sim::commander_state::WarpPlan {
        net: 10000,
        eta: 0,
        striker: Some(gun),
        ..Default::default()
    });
    let think = |sim: &Simulation, view: &View, state: &mut ArmyState| {
        let mut orders = Orders::new(owner, view.frame.into(), view.frame);
        countdown::claim(sim, view, &profiles, state, &mut orders);
        assert!(orders.warp_member(109));
        assert!(!orders.warp_member(124));
        orders.direct_warp(|o| {
            try_chronosphere(
                sim,
                &rules,
                view,
                &Memory::default(),
                &profiles,
                &BrainTuning {
                    next_gen: true,
                    multi_tactics: true,
                    ..Default::default()
                },
                state,
                o,
                &view.army().collect::<Vec<_>>(),
                &[],
                &targets,
                &mut Vec::new(),
            )
        });
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    let moves = think(&sim, &view, &mut state);
    let center = decode_cell_key(state.orders[&101].target);
    assert!(state.orders.values().all(|o| grid::screened(o, view.frame)));
    for command in moves {
        let Command::Move {
            entity_id,
            target_rx,
            target_ry,
        } = command
        else {
            panic!("unexpected early cast")
        };
        view.own
            .iter_mut()
            .find(|u| u.id == entity_id)
            .unwrap()
            .cell = (target_rx, target_ry);
    }
    assert!(
        view.own[..9]
            .iter()
            .all(|u| slots(center).any(|s| s == u.cell))
    );
    view.frame += 30;
    assert!(think(&sim, &view, &mut state).is_empty());
    set(&mut sim, enemy, false);
    view.frame += 30;
    let moves = think(&sim, &view, &mut state);
    assert_eq!(moves.len(), 8);
    let mut arrivals = Vec::new();
    for command in moves {
        let Command::Move {
            entity_id,
            target_rx,
            target_ry,
        } = command
        else {
            panic!("expected regroup")
        };
        let cell = (target_rx, target_ry);
        assert!(grid::inside(cell, center));
        arrivals.push((entity_id, cell));
    }
    let mut arrived = |v: &mut View, n| {
        for (id, cell) in arrivals.drain(..n) {
            v.own.iter_mut().find(|u| u.id == id).unwrap().cell = cell;
        }
        v.frame += 30;
    };
    arrived(&mut view, 3);
    let mut stranded = state.clone();
    assert!(
        think(&sim, &view, &mut state)
            .iter()
            .any(|c| matches!(c, Command::Move { .. }))
    );
    assert!(state.demolition_raid.is_empty());
    view.frame += 200;
    think(&sim, &view, &mut stranded);
    assert_eq!(stranded.demolition_raid.len(), 4);
    view.frame -= 200;
    arrived(&mut view, 4);
    think(&sim, &view, &mut state);
    assert!(state.demolition_raid.is_empty());
    let mut emergency = state.clone();
    view.own.push(Own {
        kind: Kind::Building,
        category: EntityCategory::Structure,
        type_id: portal,
        hp: 2,
        ..engineer_at(140, (40, 20))
    });
    view.seen.push(Seen {
        id: 160,
        cell: (42, 20),
        type_id: gun,
        owner: enemy,
        kind: Kind::Vehicle,
        hp: 200,
        on_bridge: false,
        cargo: vec![],
        invulnerable: true,
    });
    let threat = pressure(&sim, &rules, &view, &profiles);
    assert!(threat.remaining.is_some() && threat.attackers.is_empty());
    think(&sim, &view, &mut emergency);
    assert_eq!(emergency.demolition_raid.len(), 8);
    view.seen.last_mut().unwrap().invulnerable = false;
    assert!(
        pressure(&sim, &rules, &view, &profiles)
            .attackers
            .contains(&160)
    );
    view.seen.pop();
    arrived(&mut view, 1);
    think(&sim, &view, &mut state);
    assert_eq!(state.demolition_raid.len(), 9);
}

#[test]
fn a_raid_with_an_empty_center_can_be_sent_onto_a_ship() {
    use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
    use crate::sim::vera_commander::army::tests::{engineer_at, huts_view};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Water]\nFloat=100%\n[Warheads]\n0=Siege\n\
         [Siege]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Beam]\nDamage=100\nRange=9\nROF=40\nWarhead=Siege\n\
         [VehicleTypes]\n0=LANCE\n1=SHIP\n2=HOVER\n\
         [LANCE]\nStrength=200\nCost=1200\nSpeed=5\nPrimary=Beam\n\
         [SHIP]\nNaval=yes\nMovementZone=Water\nSpeedType=Float\nStrength=700\nCost=1800\nSpeed=5\n\
         [HOVER]\nStrength=200\nCost=1200\nSpeed=5\nPrimary=Beam\nMovementZone=Amphibious\n\
         [BuildingTypes]\n0=WORKS\n[WORKS]\nStrength=1000\nCost=2000\nArmor=wood\nFactory=UnitType\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 6, 96);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    flood(
        &mut sim,
        &rules,
        96,
        (60..80).flat_map(|x| (55..75).map(move |y| (x, y))),
    );
    let key = |name| sim.interner().get(name).unwrap();
    let enemy = key("Russians");
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut view = huts_view(
        1000,
        vec![Own {
            kind: Kind::Building,
            category: EntityCategory::Structure,
            type_id: key("WORKS"),
            hp: 1000,
            ..engineer_at(101, (30, 25))
        }],
        vec![],
    );
    view.owner = key("Americans");
    view.enemies = vec![enemy];
    view.map_size = (96, 96);
    for (i, cell) in [(24, 24), (26, 26), (26, 24), (24, 26), (70, 65)]
        .into_iter()
        .enumerate()
    {
        view.seen.push(Seen {
            id: 200 + i as u64,
            cell,
            owner: enemy,
            hp: 200,
            type_id: if i == 4 { key("SHIP") } else { key("LANCE") },
            kind: if i == 4 { Kind::Naval } else { Kind::Vehicle },
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        });
    }
    let evaluate = |v: &View| intercept(&sim, &rules, v, &profiles, &Memory::default(), &[enemy]);
    let (src, dest) = evaluate(&view).unwrap();
    assert_eq!(src, (25, 25));
    assert_eq!((dest.0.abs_diff(70), dest.1.abs_diff(65)), (1, 1));
    assert!(pure_terrain(&sim, dest, true));
    view.own.push(engineer_at(333, (25, 25)));
    // The central square would also sink our engineer. The two
    // vehicles on one flank still make a safe, profitable target.
    let (flank, _) = evaluate(&view).unwrap();
    assert!(!grid::inside((25, 25), flank));
    assert_eq!(
        view.contacts()
            .filter(|e| grid::inside(e.cell, flank))
            .count(),
        2
    );
    view.own.pop();
    view.own[0].cell = (45, 25);
    assert_eq!(evaluate(&view), None);
    view.own[0].cell = (30, 25);
    for e in &mut view.seen[..4] {
        e.invulnerable = true;
    }
    assert_eq!(evaluate(&view), None);
    for e in &mut view.seen[..4] {
        e.invulnerable = false;
        e.type_id = key("HOVER");
    }
    assert_eq!(evaluate(&view), None);
    assert!(retry(1, 100) && retry(69, 100) && !retry(101, 100));
}
