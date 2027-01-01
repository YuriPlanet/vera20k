use super::super::tests::{engineer_at, huts_view};
use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

#[test]
fn spy_changes_for_the_route_then_the_door_but_not_for_a_detector() {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n2=Transit\n\
         [Warheads]\n0=Hit\n1=Mask\n[Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Mask]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\nMakesDisguise=yes\n\
         [Copy]\nDamage=1\nROF=100\nRange=-2\nWarhead=Mask\nProjectile=Slug\n\
         [Rifle]\nDamage=30\nROF=20\nRange=6\nWarhead=Hit\nProjectile=Slug\n[Slug]\nAG=yes\n\
         [InfantryTypes]\n0=Courier\n1=Local\n2=Armed\n3=Watcher\n\
         [Courier]\nStrength=100\nSpeed=5\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nPermaDisguise=yes\nPrimary=Copy\n\
         [Local]\nStrength=100\nSpeed=5\n[Armed]\nStrength=100\nSpeed=5\nPrimary=Rifle\n\
         [Watcher]\nStrength=100\nSpeed=5\nPrimary=Rifle\nDetectDisguise=yes\n\
         [BuildingTypes]\n0=Workshop\n[Workshop]\nStrength=800\nCost=2000\nSpyable=yes\nFactory=UnitType\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    let third = sim.interner_mut_for_test().intern("Transit");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            third, 0, None, false, 0, 10,
        ));
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("Courier", "Americans", 14, 20, 0, &rules)
        .unwrap();
    let a = sim
        .spawn_object("Local", "Russians", 44, 21, 0, &rules)
        .unwrap();
    let b = sim
        .spawn_object("Local", "Transit", 21, 29, 0, &rules)
        .unwrap();
    let p = Profiles::new(sim.interner(), &rules);
    let key = |s| sim.interner().get(s).unwrap();
    let enemy = key("Russians");
    let uniform = key("Local");
    let spy = Own {
        type_id: key("Courier"),
        kind: Kind::Infantry,
        disguised_as_enemy: true,
        ..engineer_at(id, (14, 20))
    };
    let mut view = huts_view(500, vec![spy.clone()], vec![]);
    view.owner = key("Americans");
    view.enemies = vec![enemy, third];
    view.map_size = (64, 64);
    let goal = Seen {
        id: 501,
        owner: enemy,
        cell: (45, 20),
        kind: Kind::Building,
        type_id: key("Workshop"),
        cargo: vec![],
        on_bridge: false,
        invulnerable: false,
        hp: 800,
    };
    let model = Seen {
        id: a,
        cell: (44, 21),
        kind: p.get(uniform).unwrap().kind,
        hp: 100,
        type_id: uniform,
        ..goal.clone()
    };
    let armed = key("Armed");
    let watcher = key("Watcher");
    view.seen = vec![
        goal.clone(),
        model.clone(),
        Seen {
            id: b,
            owner: third,
            cell: (21, 29),
            ..model.clone()
        },
        Seen {
            id: 502,
            owner: third,
            cell: (25, 20),
            type_id: armed,
            ..model.clone()
        },
    ];
    let wear = |sim: &mut Simulation, house| {
        sim.entity_mut_for_test(id)
            .unwrap()
            .disguise_mut_for_test()
            .acquire(0, Some(uniform), Some(house));
    };
    let choose = |sim: &Simulation, v: &View, next| {
        change(sim, &rules, v, &p, &spy, next, Some(&goal)).map(|e| e.id)
    };
    wear(&mut sim, enemy);
    assert_eq!(
        choose(&sim, &view, goal.cell),
        Some(b),
        "the next gun belongs to a third house"
    );
    assert_eq!(choose(&sim, &view, (14, 35)), None, "the detour is safe");
    let plan = |sim: &Simulation, view: &View, s: &mut ArmyState| {
        let mut orders = Orders::new(view.owner, 500, 500);
        let tuning = BrainTuning {
            next_gen: true,
            multi_tactics: true,
            ..Default::default()
        };
        tactics::manage_spies(
            sim,
            &rules,
            view,
            &Memory::default(),
            &p,
            &tuning,
            s,
            &mut orders,
            &[(goal.id, goal.cell, goal.type_id)],
            &mut vec![],
        );
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    let mut state = ArmyState::default();
    let commands = plan(&sim, &view, &mut state);
    assert!(
        matches!(&commands[..],[Command::Attack{attacker_id,target_id}] if *attacker_id==id && *target_id==b),
        "{commands:?}"
    );
    assert_eq!(state.spy_goals.get(&id), Some(&goal.id));
    wear(&mut sim, third);
    let commands = plan(&sim, &view, &mut state);
    assert!(
        matches!(&commands[..],[Command::CaptureBuilding{engineer_id,target_building_id}] if *engineer_id==id && *target_building_id==goal.id),
        "{commands:?}"
    );
    wear(&mut sim, enemy);
    view.seen[3].type_id = watcher;
    assert_eq!(
        choose(&sim, &view, goal.cell),
        None,
        "a detector sees through both uniforms"
    );
    view.seen[3].type_id = armed;
    wear(&mut sim, third);
    assert_eq!(choose(&sim, &view, goal.cell), None, "stay covered");
    assert_eq!(
        choose(&sim, &view, (14, 35)),
        None,
        "finish a safe detour before changing for the door"
    );
    let bypass = &mut view;
    bypass.own[0].mission = Some(MissionType::Move);
    state.orders.insert(
        id,
        LastOrder {
            kind: MOVE,
            target: cell_key((14, 35)),
            frame: 470,
        },
    );
    assert!(plan(&sim, bypass, &mut state).is_empty());
    assert_eq!(state.orders[&id].target, cell_key((14, 35)));
    view.seen.push(Seen {
        id: 503,
        cell: (18, 20),
        type_id: armed,
        ..model.clone()
    });
    assert_eq!(
        choose(&sim, &view, goal.cell),
        Some(a),
        "immediate fire outweighs the next leg"
    );
    view.seen[3].cell = (15, 20);
    assert_eq!(
        choose(&sim, &view, goal.cell),
        None,
        "equal danger cannot cause swapping"
    );
    view.seen.truncate(3);
    assert_eq!(
        choose(&sim, &view, goal.cell),
        Some(a),
        "once clear prepare for the door"
    );
    view.seen.remove(1);
    assert_eq!(choose(&sim, &view, goal.cell), None, "no observed model");
}
