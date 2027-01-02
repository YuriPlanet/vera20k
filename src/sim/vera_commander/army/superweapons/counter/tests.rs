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
