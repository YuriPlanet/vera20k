//! Tests for choosing an objective, committing the wave and keeping it supplied.

use super::*;
use super::tests::{engineer_at, huts_view};

#[test]
fn choose_target_prefers_main_army_reachable_and_downweights_mobile_refinery() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[AI]\nBuildRefinery=YAREFN\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=MTNK\n1=DISK\n2=SMIN\n\
         [MTNK]\nStrength=300\nCost=1000\nSpeed=7\nOwner=Americans\nPrimary=Gun\n\
         [DISK]\nStrength=300\nCost=1000\nSpeed=8\nJumpJet=yes\nOwner=Americans\nPrimary=Gun\n\
         [SMIN]\nStrength=1000\nCost=1500\nSpeed=4\nOwner=Russians\nHarvester=yes\nResourceGatherer=yes\nDeploysInto=YAREFN\n\
         [BuildingTypes]\n0=YAREFN\n1=YAPOWR\n2=GACNST\n\
         [YAREFN]\nStrength=1000\nCost=1500\nOwner=Russians\nRefinery=yes\nUndeploysInto=SMIN\n\
         [YAPOWR]\nStrength=600\nCost=600\nPower=250\nOwner=Russians\n\
         [GACNST]\nStrength=1000\nCost=2500\nOwner=Russians\nConstructionYard=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 83, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let mtnk_ty = sim.interner().get("MTNK").unwrap();
    let disk_ty = sim.interner().get("DISK").unwrap();
    let yarefn_ty = sim.interner().get("YAREFN").unwrap();
    let yapowr_ty = sim.interner().get("YAPOWR").unwrap();
    let cnst_ty = sim.interner().get("GACNST").unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);

    // 1. Mobile refinery (YAREFN, cost 1500) vs fixed power plant (YAPOWR, cost 600) at
    //    equal distance: GroupForces=yes downweights YAREFN (3000/8=375 < 600) so it targets
    //    YAPOWR, while GroupForces=no scores YAREFN higher (3000 > 600).
    let walkers: Vec<Own> = (0..6u64)
        .map(|i| Own {
            id: 10 + i,
            type_id: mtnk_ty,
            kind: Kind::Vehicle,
            cell: (10, 10),
            hp: 300,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(10 + i, (10, 10))
        })
        .collect();
    let walker_refs: Vec<&Own> = walkers.iter().collect();
    let army_bands = bands(&sim, &profiles, &walker_refs);
    let total = 6000;
    let buildings = vec![(1, (30, 10), yarefn_ty), (2, (10, 30), yapowr_ty)];
    let group_tuning = BrainTuning {
        group_forces: true,
        min_attack_value: 3000,
        ..BrainTuning::default()
    };
    let legacy_tuning = BrainTuning {
        group_forces: false,
        min_attack_value: 3000,
        ..BrainTuning::default()
    };

    let pick_group = choose_target(
        &sim,
        &rules,
        &Memory::default(),
        &profiles,
        &group_tuning,
        Approach::Develop,
        &buildings,
        &army_bands,
        &[],
        total,
        &[],
        &[],
        &[],
        1000,
        1,
    )
    .unwrap();
    assert_eq!(
        pick_group.id, 2,
        "GroupForces=yes must prefer fixed base structure over isolated mobile refinery"
    );

    let pick_legacy = choose_target(
        &sim,
        &rules,
        &Memory::default(),
        &profiles,
        &legacy_tuning,
        Approach::Develop,
        &buildings,
        &army_bands,
        &[],
        total,
        &[],
        &[],
        &[],
        1000,
        1,
    )
    .unwrap();
    assert_eq!(
        pick_legacy.id, 1,
        "GroupForces=no preserves legacy refinery scoring in choose_target"
    );

    // 2. Main-army reachability filter: 6 land tanks (6000) + 1 flier (1000) = 7000.
    //    Target 100 (GACNST, worth 10000) is marked unreachable by land (only flier reaches: 1000/7000 < 25%).
    //    Target 200 (YAPOWR, worth 600) is reachable by all 7 units (7000/7000 >= 50%).
    //    GroupForces=yes drops Target 100 so the land army attacks Target 200 instead of stalling.
    let flier = Own {
        id: 50,
        type_id: disk_ty,
        kind: Kind::Air,
        cell: (10, 10),
        hp: 300,
        category: crate::map::entities::EntityCategory::Unit,
        ..engineer_at(50, (10, 10))
    };
    let reach_buildings = vec![(100, (30, 10), cnst_ty), (200, (10, 30), yapowr_ty)];
    let pick_reach = choose_target(
        &sim,
        &rules,
        &Memory::default(),
        &profiles,
        &group_tuning,
        Approach::Develop,
        &reach_buildings,
        &army_bands,
        &[&flier],
        7000,
        &[],
        &[100],
        &[],
        1000,
        1,
    )
    .unwrap();
    assert_eq!(
        pick_reach.id, 200,
        "GroupForces=yes must drop targets reachable by <25% of the army when a >=50% target exists"
    );
}

#[test]
fn crossing_waves_are_concentrated_fliers_or_amphibious_vehicles() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[InfantryTypes]\n0=JUMP\n1=FOE\n[FOE]\nStrength=250\nSpeed=6\nConsideredAircraft=yes\nJumpjet=yes\nPrimary=Both\n[Both]\nDamage=100\nROF=40\nRange=7\nProjectile=DUAL\nWarhead=AP\n[DUAL]\nAA=yes\nAG=yes\n[VehicleTypes]\n0=ROBO\n1=TANK\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n[SHELL]\nAG=yes\n\
         [JUMP]\nStrength=125\nCost=600\nSpeed=8\nJumpjet=yes\nConsideredAircraft=yes\nPrimary=Gun\n\
         [ROBO]\nStrength=180\nCost=600\nSpeed=9\nMovementZone=AmphibiousCrusher\nPrimary=Gun\n\
         [TANK]\nStrength=300\nCost=700\nSpeed=6\nPrimary=Gun\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    for name in ["JUMP", "ROBO", "TANK"] {
        let units: Vec<_> = (1..=10).map(|id| Own {
            type_id: sim.interner().get(name).unwrap(),
            kind: if name=="JUMP" {Kind::Air} else {Kind::Vehicle},
            hp: rules.object(name).unwrap().strength,
            ..engineer_at(id, (12,12))
        }).collect();
        let group: Vec<_> = units.iter().collect();
        assert_eq!(crossing_wave(&group, &profiles, (12,12)), name != "TANK", "{name}");
        assert!(!crossing_wave(&group[..9], &profiles, (12,12)));
        assert!(!crossing_wave(&group, &profiles, (40,40)));
        if name=="TANK" { continue; }
        let mut view = huts_view(1000, units.clone(), vec![]);
        view.seen.push(Seen {
            id: 90, owner: sim.interner().get("Russians").unwrap(),
            type_id: sim.interner().get("FOE").unwrap(), kind: Kind::Air,
            cell:(14,12), hp:250, on_bridge:false, cargo:vec![], invulnerable:false,
        });
        let force = force_of(&group, &profiles);
        let tuning = BrainTuning { next_gen:true, group_forces:true, min_attack_value:5000, ..Default::default() };
        let withdraw = |target| local_fight(&view, &profiles, &tuning, &group, &force,
            (12,12), target, false).withdraw;
        assert!(!withdraw((40,12)), "{name} crosses brief fire");
        assert!(withdraw((15,12)), "{name} avoids sustained fire");
    }
}

#[test]
fn group_forces_gather_thresholds_and_advance_retreat_rules() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n1=ShipWH\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,100%\n\
         [ShipWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [AntiLandGun]\nDamage=100\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [ShipGun]\nDamage=200\nROF=20\nRange=12\nWarhead=ShipWH\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n\
         [VehicleTypes]\n0=MTNK\n1=DRED\n\
         [MTNK]\nStrength=300\nCost=2000\nSpeed=7\nSight=8\nOwner=Americans,Russians\nPrimary=Gun\n\
         [DRED]\nStrength=800\nCost=2000\nSpeed=4\nArmor=special_1\nNaval=yes\nMovementZone=Water\nOwner=Russians\nPrimary=ShipGun\n\
         [BuildingTypes]\n0=GAPOWR\n1=GAPILL\n\
         [GAPOWR]\nStrength=600\nCost=800\nOwner=Russians\n\
         [GAPILL]\nStrength=700\nCost=1000\nIsBaseDefense=yes\nOwner=Russians\nPrimary=AntiLandGun\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 85, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let mtnk_ty = sim.interner().get("MTNK").unwrap();
    let dred_ty = sim.interner().get("DRED").unwrap();
    let powr_ty = sim.interner().get("GAPOWR").unwrap();
    let pill_ty = sim.interner().get("GAPILL").unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);

    // 1. gather(): with 9 tanks = 18000 (>= 2/3 of full_attack_value 24000) vs 6000 defense
    //    (force >= 2x defense, raw_odds >= 120), high distrust (50%) stalls GroupForces=no
    //    but launches under GroupForces=yes!
    let tanks: Vec<Own> = (0..9u64)
        .map(|i| Own {
            id: 10 + i,
            type_id: mtnk_ty,
            kind: Kind::Vehicle,
            cell: (10, 10),
            hp: 300,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(10 + i, (10, 10))
        })
        .collect();
    let tank_refs: Vec<&Own> = tanks.iter().collect();
    let army_bands = bands(&sim, &profiles, &tank_refs);
    let mut g_view = huts_view(5000, tanks.clone(), Vec::new());
    g_view.owner = owner;
    g_view.enemies = vec![enemy];
    g_view.base_center = (10, 10);
    g_view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 500,
        owner: enemy,
        type_id: powr_ty,
        kind: Kind::Building,
        cell: (40, 10),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    for i in 0..3u64 {
        g_view.seen.push(crate::sim::vera_commander::view::Seen {
            id: 600 + i,
            owner: enemy,
            type_id: pill_ty,
            kind: Kind::Defense,
            cell: (38, 9 + i as u16),
            hp: 700,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
    }
    let mut g_mem = Memory::default();
    g_view.remember(&mut g_mem);
    let (e_units, e_def) = g_view.known_enemy(&g_mem, &profiles);
    let buildings = vec![(500, (40, 10), powr_ty)];
    let group_tuning = BrainTuning {
        group_forces: true,
        trust_odds: true,
        full_attack_value: 24_000,
        min_attack_value: 6_000,
        retreat_percent: 170,
        ..BrainTuning::default()
    };
    let legacy_tuning = BrainTuning {
        group_forces: false,
        ..group_tuning.clone()
    };
    let mut state_group = ArmyState {
        mode: Mode::Gather,
        mode_frame: 4800,
        rally: (10, 10),
        distrust: 50,
        lean: 1,
        ..ArmyState::default()
    };
    let mut state_legacy = state_group.clone();
    let mut orders = Orders::new(owner, 5000, 5000);
    let mut log = Vec::new();
    gather(
        &sim,
        &rules,
        &g_view,
        &g_mem,
        &profiles,
        &group_tuning,
        &mut state_group,
        &mut orders,
        true,
        &tank_refs,
        &army_bands,
        &[],
        &buildings,
        &e_units,
        &e_def,
        &Force::default(),
        false,
        None,
        &mut log,
    );
    assert_eq!(
        state_group.mode,
        Mode::Advance,
        "GroupForces=yes must launch 18k army when >= 2x defense and raw_odds >= 120 despite distrust"
    );
    gather(
        &sim,
        &rules,
        &g_view,
        &g_mem,
        &profiles,
        &legacy_tuning,
        &mut state_legacy,
        &mut orders,
        true,
        &tank_refs,
        &army_bands,
        &[],
        &buildings,
        &e_units,
        &e_def,
        &Force::default(),
        false,
        None,
        &mut log,
    );
    assert_eq!(
        state_legacy.mode,
        Mode::Gather,
        "GroupForces=no stalls in Gather under 50% distrust"
    );

    // 2. advance(): retreat_floor = 7000 presses through borderline local defenders when
    //    force >= full_attack_value / 2 (12k) && force >= local * 2, AND skips a distant
    //    coastal naval unit (> 15 cells from target_cell) from `beyond` under GroupForces=yes.
    let adv_tanks: Vec<Own> = (0..7u64)
        .map(|i| Own {
            id: 20 + i,
            type_id: mtnk_ty,
            kind: Kind::Vehicle,
            cell: (32, 10),
            hp: 300,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(20 + i, (32, 10))
        })
        .collect();
    let adv_refs: Vec<&Own> = adv_tanks.iter().collect();
    let adv_bands = bands(&sim, &profiles, &adv_refs);
    let mut a_view = huts_view(6000, adv_tanks.clone(), Vec::new());
    a_view.owner = owner;
    a_view.enemies = vec![enemy];
    a_view.base_center = (10, 10);
    // Target building at (52, 10), local defenders worth 5000 (5x GAPILL) near wave at (34, 10)
    // so force (14000) >= 12000 and >= 2 * 5000, plus a coastal Dreadnought at (32, 14) which is
    // near the wave (dist 4) yet > 15 cells from target_cell (52, 10) (dist 20)!
    a_view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 700,
        owner: enemy,
        type_id: powr_ty,
        kind: Kind::Building,
        cell: (52, 10),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    for i in 0..5u64 {
        a_view.seen.push(crate::sim::vera_commander::view::Seen {
            id: 710 + i,
            owner: enemy,
            type_id: pill_ty,
            kind: Kind::Defense,
            cell: (34, 8 + i as u16),
            hp: 700,
            on_bridge: false,
            cargo: Vec::new(),
            invulnerable: false,
        });
    }
    a_view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 750,
        owner: enemy,
        type_id: dred_ty,
        kind: Kind::Naval,
        cell: (32, 14),
        hp: 800,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut a_mem = Memory::default();
    a_view.remember(&mut a_mem);
    let adv_buildings = vec![(700, (52, 10), powr_ty)];
    let mut adv_group = ArmyState {
        mode: Mode::Advance,
        mode_frame: 5500,
        rally: (10, 10),
        target: Some(700),
        target_cell: (52, 10),
        wave: adv_tanks.iter().map(|t| t.id).collect(),
        progress_frame: 5900,
        progress_distance: 20,
        ..ArmyState::default()
    };
    let mut adv_legacy = adv_group.clone();
    let mut a_orders = Orders::new(owner, 6000, 6000);
    let mut a_log = Vec::new();
    advance(
        &sim,
        &rules,
        &a_view,
        &a_mem,
        &profiles,
        &group_tuning,
        &mut adv_group,
        &mut a_orders,
        &adv_refs,
        &adv_bands,
        &[],
        &adv_buildings,
        &[],
        None,
        &mut a_log,
    );
    assert_eq!(
        adv_group.mode,
        Mode::Advance,
        "GroupForces=yes must press through local defenders at retreat_floor=7000 and ignore distant coastal navy"
    );
    advance(
        &sim,
        &rules,
        &a_view,
        &a_mem,
        &profiles,
        &legacy_tuning,
        &mut adv_legacy,
        &mut a_orders,
        &adv_refs,
        &adv_bands,
        &[],
        &adv_buildings,
        &[],
        None,
        &mut a_log,
    );
    assert_eq!(
        adv_legacy.mode,
        Mode::Retreat,
        "GroupForces=no retreats at retreat_floor=10000 / coastal naval beyond"
    );
}

/// Only a rested force advances on an enemy without buildings.
#[test]
fn an_advance_on_mobile_contacts_respects_alarms_and_regrouping() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=300\nCost=1000\nSpeed=6\nMovementZone=Normal\nPrimary=TestGun\n\
         [TestGun]\nDamage=40\nROF=35\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 37, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let tanks: Vec<_> = (1..=8)
        .map(|id| Own {
            type_id: sim.interner().get("TEST").unwrap(),
            kind: Kind::Vehicle,
            hp: 300,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(id, (21, 10))
        })
        .collect();
    let mut view = huts_view(6500, tanks, vec![]);
    view.owner = sim.interner().get("Russians").unwrap();
    view.starts = vec![(10, 10), (40, 10)];
    view.seen.push(Seen {
        id: 80,
        owner: sim.interner().get("Americans").unwrap(),
        type_id: view.own[0].type_id,
        kind: Kind::Vehicle,
        cell: (40, 10),
        hp: 300,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let units: Vec<_> = view.own.iter().collect();
    let bands = bands(&sim, &profiles, &units);
    let tuning = BrainTuning {
        next_gen: true,
        ..Default::default()
    };
    let run = |view: &View, raided, since, retreat_frame| {
        let mut state = ArmyState {
            rally: (10, 10),
            groups: groups::track(view, &profiles, &[]),
            mode_frame: since,
            retreat_frame,
            ..Default::default()
        };
        let empty = Force::default();
        let mut orders = Orders::new(view.owner, 6500, 6500);
        let mut memory = Memory::default();
        view.remember(&mut memory);
        gather(
            &sim,
            &rules,
            view,
            &memory,
            &profiles,
            &tuning,
            &mut state,
            &mut orders,
            true,
            &units,
            &bands,
            &[],
            &[],
            &empty,
            &empty,
            &empty,
            raided,
            None,
            &mut Vec::new(),
        );
        if state.mode == Mode::Advance {
            assert!(state.step.0 > 21);
            assert_eq!(state.target_cell, (40, 10));
            assert_eq!(state.target, None);
            assert_eq!(
                orders.groups().iter().map(Vec::len).sum::<usize>(),
                units.len()
            );
            assert!(
                units
                    .iter()
                    .all(|u| {
                        let order = state.orders[&u.id];
                        let at = decode_cell_key(order.target);
                        order.kind == ATTACK_MOVE && at.0 == state.step.0
                            && distance_sq(at, state.step) <= tuning.leash * tuning.leash
                    })
            );
        }
        state.mode
    };
    assert_eq!(run(&view, true, 0, 0), Mode::Gather);
    assert_eq!(run(&view, false, 0, 6400), Mode::Gather);
    assert_eq!(run(&view, false, 6200, 6000), Mode::Gather);
    assert_eq!(run(&view, false, 0, 0), Mode::Advance);

    // A force already facing hopeless odds must not launch this frame
    // and be recalled by exactly the same observation on the next think.
    view.seen = (100..140)
        .map(|id| Seen {
            id,
            owner: sim.interner().get("Americans").unwrap(),
            type_id: units[0].type_id,
            kind: Kind::Vehicle,
            cell: (23, 10),
            hp: 300,
            on_bridge: false,
            cargo: vec![],
            invulnerable: false,
        })
        .collect();
    assert_eq!(run(&view, false, 0, 0), Mode::Gather);
    // A public start on its own does not make an enemy.
    view.seen.clear();
    assert_eq!(run(&view, false, 0, 0), Mode::Gather);
}

#[test]
fn next_gen_relief_follows_the_column_over_a_long_detour() {
    let mut units: Vec<_> = (0..12).map(|id| engineer_at(id, (40, 50))).collect();
    let at = |units: &[Own], target, enabled| {
        let group: Vec<_> = units.iter().collect();
        let state = ArmyState {
            step: (130, 50),
            target_cell: target,
            ..Default::default()
        };
        column_center(&group, &state, enabled).unwrap()
    };
    units[0].cell = (125, 50);
    assert_eq!(at(&units, (160, 50), true), (40, 50));
    units[1].cell = (126, 50);
    units[2].cell = (127, 50);
    assert_eq!(at(&units, (160, 50), true), (126, 50));
    assert_ne!(at(&units, (160, 50), false), (126, 50));
    // A turn that has taken the main body closer to the new target
    // cannot be reversed by a detachment on the old waypoint.
    assert_ne!(at(&units, (30, 50), true), (126, 50));

    let state = ArmyState {
        step: (130, 50),
        target_cell: (30, 50),
        route: vec![(130, 50), (130, 10)],
        ..Default::default()
    };
    let split = |units: &[Own]| {
        let group: Vec<_> = units.iter().collect();
        column_center(&group, &state, true).unwrap()
    };
    // The two groups are far enough apart that no one stands in the middle.
    assert_eq!(split(&units), (126, 50));
    // A real main body at the middle still takes precedence.
    for unit in &mut units[3..6] {
        unit.cell = (60, 50);
    }
    assert_eq!(split(&units), (60, 50));
    // Two scouts at the turn cannot lead even if the middle is empty.
    for unit in &mut units[2..8] {
        unit.cell = (10, 50);
    }
    assert_eq!(split(&units[..8]), (38, 50));
}

#[test]
fn next_gen_joins_only_live_mutual_allied_attacks() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::house_state::HouseDifficulty;
    let rules = RuleSet::from_ini(&clear_ground_ini("[General]\nVeraAI=yes\n")).unwrap();
    let mut sim = rival_arena(&rules, 17);
    let ally = sim.interner().get("Russians").unwrap();
    let mut view = huts_view(6000, vec![], vec![]);
    view.owner = sim.interner().get("Americans").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&ally).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    let army = &mut sim.vera_commander_mut(ally).unwrap().army;
    army.mode = Mode::Advance;
    army.attack = Some(AttackRecord {
        frame: 5900,
        value: 7000,
        ..Default::default()
    });
    army.target = Some(54);
    army.target_cell = (18, 19);
    army.progress_frame = 5900;
    army.wave = vec![1, 2, 3, 4];
    assert!(cooperation::offensive(&sim, &view).is_none());
    sim.house_alliances_mut_for_test()
        .insert("AMERICANS".into(), ["RUSSIANS".into()].into());
    assert!(cooperation::offensive(&sim, &view).is_none());
    sim.house_alliances_mut_for_test()
        .insert("RUSSIANS".into(), ["AMERICANS".into()].into());
    assert_eq!(cooperation::offensive(&sim, &view), Some((ally, (18, 19))));
    // A search that has since made contact can also ask for support.
    let army = &mut sim.vera_commander_mut(ally).unwrap().army;
    army.attack = None;
    assert_eq!(cooperation::offensive(&sim, &view), Some((ally, (18, 19))));
    sim.vera_commander_mut(ally).unwrap().army.target = None;
    assert!(cooperation::offensive(&sim, &view).is_none());
    sim.vera_commander_mut(ally).unwrap().army.target = Some(54);
    view.frame = 7500;
    assert!(cooperation::offensive(&sim, &view).is_none());
    view.frame = 6010;
    sim.vera_commander_mut(ally).unwrap().army.mode = Mode::Retreat;
    assert!(cooperation::offensive(&sim, &view).is_none());
}
#[test]
fn next_gen_concentrates_fire_without_overkill_or_chasing() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=300\nCost=700\nSpeed=6\nPrimary=TestGun\n\
         [TestGun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )).unwrap();
    let mut sim = rival_arena(&rules, 37);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let ty = sim.interner().get("TEST").unwrap();
    let own = |id| Own {
        type_id: ty,
        kind: Kind::Vehicle,
        hp: 300,
        category: crate::map::entities::EntityCategory::Unit,
        ..engineer_at(id, (10, 10))
    };
    let target = |id, hp, cell, invulnerable| Seen {
        id,
        owner: sim.interner().get("Russians").unwrap(),
        type_id: ty,
        kind: Kind::Vehicle,
        cell,
        hp,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable,
    };
    let mut state = ArmyState::default();
    let mut orders = Orders::new(sim.interner().get("Americans").unwrap(), 90, 90);
    let enemies = [
        target(11, 300, (13, 10), false),
        target(12, 1, (12, 10), false),
        target(13, 1, (11, 10), true),
        target(14, 1, (23, 10), false),
    ];
    objective::engage(
        &sim,
        &rules,
        &huts_view(90, vec![], vec![]),
        &profiles,
        &mut state,
        &mut orders,
        &[&own(1), &own(2)],
        enemies.iter(),
    );
    assert_eq!(state.orders[&1].target, 12);
    assert_eq!(state.orders[&2].target, 11);
    assert!(orders.held(1) && orders.held(2));
    objective::engage(
        &sim,
        &rules,
        &huts_view(90, vec![], vec![]),
        &profiles,
        &mut state,
        &mut orders,
        &[&own(3)],
        enemies[2..].iter(),
    );
    assert!(!state.orders.contains_key(&3));
}

#[test]
fn next_gen_keeps_its_rally_near_home_after_capturing_a_remote_site() {
    let site = Own {
        kind: Kind::Building,
        ..engineer_at(1, (70, 10))
    };
    let view = huts_view(3000, vec![site], vec![]);
    let tuning = BrainTuning {
        next_gen: true,
        rally_distance: 10,
        ..Default::default()
    };
    assert_eq!(rally_distance(&view, &tuning, (130, 10)), 10);
}

#[test]
fn routine_rally_does_not_reverse_a_recent_interception() {
    let mut unit = engineer_at(7, (35, 20));
    unit.mission = Some(MissionType::Move);
    let mut state = ArmyState::default();
    state.orders.insert(7, LastOrder {
        kind: ATTACK_MOVE, target: cell_key((45, 20)), frame: 100,
    });
    assert!(keep_heading(&state, &unit, (10, 20), 130));
    assert!(!keep_heading(&state, &unit, (55, 25), 130));
    assert!(!keep_heading(&state, &unit, (10, 20), 350));
    unit.mission = Some(MissionType::Guard);
    assert!(!keep_heading(&state, &unit, (10, 20), 130));
    unit.mission = Some(MissionType::Move);
    unit.cell = (43, 20);
    assert!(!keep_heading(&state, &unit, (10, 20), 130));
}

#[test]
fn next_gen_new_crews_join_a_committed_wave_without_retreating() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[InfantryTypes]\n0=CREW\n[CREW]\nStrength=75\nCost=100\nSpeed=5\nPrimary=TestGun\n\
         [TestGun]\nDamage=40\nROF=40\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
         [SHELL]\nAG=yes\n[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )).unwrap();
    let mut sim = rival_arena(&rules, 37);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let ty = sim.interner().get("CREW").unwrap();
    let crew = |id| Own {
        type_id: ty,
        kind: Kind::Infantry,
        ..engineer_at(id, (10, 10))
    };
    let mut view = huts_view(3000, vec![], vec![]);
    view.owner = sim.interner().get("Americans").unwrap();
    view.seen.push(Seen {
        id: 100,
        owner: sim.interner().get("Russians").unwrap(),
        type_id: ty,
        kind: Kind::Infantry,
        cell: (11, 10),
        hp: 75,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    let mut state = ArmyState {
        mode: Mode::Retreat,
        scout: Some(1),
        ..Default::default()
    };
    state.strategy.approach = Approach::LastStand;
    state.strategy.since = 3000;
    for frame in [3000, 3060, 3180, 3390] {
        view.frame = frame;
        if frame == 3060 {
            view.own.push(crew(1));
        }
        if frame == 3390 {
            view.own.push(crew(2));
        }
        let mut orders = Orders::new(view.owner, u64::from(frame), frame);
        let plan = last_stand::run(
            &sim,
            &rules,
            &view,
            &Memory::default(),
            &profiles,
            &BrainTuning::default(),
            &mut state,
            &mut orders,
            &mut Vec::new(),
        );
        assert_eq!(state.scout, None);
        assert_eq!(plan.reserve, 0);
        if frame < 3180 {
            assert_eq!(state.mode, Mode::Gather);
        } else {
            assert_eq!(state.mode, Mode::Advance);
            for unit in &view.own {
                assert!(state.wave.contains(&unit.id));
                assert_eq!(state.orders[&unit.id].target, 100);
            }
        }
    }
    // A worker still attached to its miner is outside the player's
    // command set. The same unit becomes eligible when the link clears.
    let id = sim
        .spawn_object("CREW", "Americans", 10, 10, 0, &rules)
        .unwrap();
    view.own = vec![crew(id)];
    for (frame, master) in [(3420, Some(99)), (3450, None)] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .set_slave_for_test(crate::sim::slave_manager::SlaveLink::for_test(
                master,
                Vec::new(),
            ));
        view.frame = frame;
        let mut orders = Orders::new(view.owner, u64::from(frame), frame);
        last_stand::run(
            &sim,
            &rules,
            &view,
            &Memory::default(),
            &profiles,
            &BrainTuning::default(),
            &mut state,
            &mut orders,
            &mut Vec::new(),
        );
        assert_eq!(state.wave.contains(&id), master.is_none());
        assert_eq!(orders.groups().is_empty(), master.is_some());
    }
}

#[test]
fn next_gen_resumes_a_committed_push_and_reads_pre_strategy_state() {
    use crate::sim::commander_state::Strategy;
    let mut state = ArmyState::default();
    let mut old = serde_json::to_value(&state).unwrap();
    old.as_object_mut().unwrap().remove("strategy");
    assert_eq!(serde_json::from_value::<ArmyState>(old).unwrap(), state);
    state.strategy = Strategy {
        approach: Approach::LastStand,
        since: 3010,
        collapse_since: Some(2800),
        receipts: 20_000,
        last_receipt: 2980,
        expecting_refund: true,
        idle_since: Some(3080),
        ..Default::default()
    };
    state.mode = Mode::Advance;
    state.wave = vec![2, 4, 17];
    state.strategy.scouting.unit = Some(3);
    state.strategy.scouting.stalled = Some((11, (30, 25), 3140));
    state.strategy.loss_pressure = 450;
    state.strategy.last_alarm = 3000;
    let json = serde_json::to_string(&state).unwrap();
    assert_eq!(serde_json::from_str::<ArmyState>(&json).unwrap(), state);
}

#[test]
fn next_gen_final_plan_keeps_payable_fighters_and_discards_rebuilding() {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Shell]\nAG=yes\n[Gun]\nDamage=40\nROF=40\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [InfantryTypes]\n0=CREW\n1=ENG\n\
         [CREW]\nCost=100\nSpeed=5\nStrength=75\nPrimary=Gun\nTechLevel=1\nOwner=Americans\n\
         [ENG]\nCost=500\nSpeed=4\nStrength=75\nEngineer=yes\nTechLevel=1\nOwner=Americans\n\
         [VehicleTypes]\n0=TANK\n1=MCV\n\
         [TANK]\nCost=800\nStrength=300\nSpeed=6\nPrimary=Gun\nTechLevel=1\nOwner=Americans\n\
         [MCV]\nCost=3000\nStrength=600\nSpeed=4\nDeploysInto=YARD\nTechLevel=1\nOwner=Americans\n\
         [BuildingTypes]\n0=INF\n1=VEH\n2=YARD\n\
         [INF]\nFactory=InfantryType\nStrength=500\nCost=500\nTechLevel=1\nOwner=Americans\n\
         [VEH]\nFactory=UnitType\nStrength=1000\nCost=2000\nTechLevel=1\nOwner=Americans\n\
         [YARD]\nConstructionYard=yes\nFactory=BuildingType\nStrength=1000\nCost=3000\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 73, 40);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Americans").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_country_for_test(Some(owner));
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    house.economy_mut().set_credits_for_test(150);
    sim.spawn_object("INF", "Americans", 10, 10, 0, &rules)
        .unwrap();
    sim.spawn_object("VEH", "Americans", 14, 10, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let mut plan = liquidation::final_plan(
        &sim,
        &rules,
        &view,
        &Memory::default(),
        &profiles,
        rules
            .ai_rules(AiProfile::Adaptive)
            .vera_brain_tuning()
            .unwrap(),
        &ArmyState::default(),
    );
    assert_eq!(plan.reserve, 0);
    assert_eq!(plan.infantry, [0]);
    assert_eq!(plan.unit, [0]);
    let mut orders = Orders::new(owner, 0, 0);
    liquidation::fund(
        &sim,
        &rules,
        &view,
        &profiles,
        &mut plan,
        &mut Default::default(),
        true,
        &mut orders,
        &mut Vec::new(),
    );
    assert!(orders.groups().is_empty());
    assert_eq!(plan.infantry, [0]);
    assert!(plan.unit.is_empty());
}

#[test]
fn team_command_holds_in_buildup_and_stage_then_launches_on_assault_and_sweeps_unseen_sector() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::commander_state::{TeamPosture, TeamRole};
    use crate::sim::vera_commander::team::TeamBrief;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Shell]\nAG=yes\n[Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nCost=1000\nStrength=400\nSpeed=6\nPrimary=Gun\n\
         [BuildingTypes]\n0=POWR\n[POWR]\nCost=800\nStrength=600\nPower=200\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 81, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let tank_ty = sim.interner().get("TANK").unwrap();
    let powr_ty = sim.interner().get("POWR").unwrap();
    let tanks: Vec<Own> = (0..6u64)
        .map(|i| Own {
            type_id: tank_ty,
            kind: Kind::Vehicle,
            hp: 400,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(100 + i, (10 + (i as u16 % 3), 10 + (i as u16 / 3)))
        })
        .collect();
    let tank_refs: Vec<&Own> = tanks.iter().collect();
    let army_bands = bands(&sim, &profiles, &tank_refs);
    let mut view = huts_view(4800, tanks.clone(), vec![]);
    view.owner = owner;
    view.base_center = (10, 10);
    view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 500,
        owner: enemy,
        type_id: powr_ty,
        kind: Kind::Building,
        cell: (48, 48),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut mem = Memory::default();
    view.remember(&mut mem);
    let (e_units, e_def) = view.known_enemy(&mem, &profiles);
    let buildings = vec![(500, (48, 48), powr_ty)];
    let tuning = BrainTuning {
        next_gen: true,
        team_command: true,
        min_attack_value: 5400,
        full_attack_value: 24000,
        ..BrainTuning::default()
    };

    let run = |brief: TeamBrief, frame: u32, known_buildings: &[(u64, (u16, u16), InternedId)]| {
        let mut v = huts_view(frame, tanks.clone(), vec![]);
        v.owner = owner;
        v.base_center = (10, 10);
        v.seen = view.seen.clone();
        let mut state = ArmyState {
            mode: Mode::Gather,
            mode_frame: 2000,
            rally: (10, 10),
            lean: 1,
            ..ArmyState::default()
        };
        let mut orders = Orders::new(owner, u64::from(frame), frame);
        let mut log = Vec::new();
        gather_with_team(
            &sim,
            &rules,
            &v,
            &mem,
            &profiles,
            &tuning,
            &mut state,
            &mut orders,
            true,
            &tank_refs,
            &army_bands,
            &[],
            known_buildings,
            &e_units,
            &e_def,
            &Force::default(),
            false,
            None,
            Some(brief),
            &mut log,
        );
        state
    };

    let buildup = TeamBrief {
        posture: TeamPosture::Buildup,
        role: TeamRole::Hold,
        since: 3000,
        sector: Some((48, 48)),
        defend_ally: None,
        defend_cell: (0, 0),
        defend_need: 0,
        combined_value: 6000,
        attackers: 0,
        launch_delay: 0,
        partner_advancing: false,
        relaxed: false,
    };
    // During fresh Buildup (< 1200f), hold even a solo-ready army to sync with teammates.
    assert_eq!(run(buildup, 3800, &buildings).mode, Mode::Gather);
    // After a long Buildup stall (>= 1200f) with crushing solo odds, the escape
    // valve prevents an ally from freezing indefinitely if its partner is stuck.
    assert_eq!(run(buildup, 4800, &buildings).mode, Mode::Advance);

    let stage = TeamBrief {
        posture: TeamPosture::Stage,
        role: TeamRole::Spearhead,
        since: 4700,
        attackers: 2,
        combined_value: 12000,
        ..buildup
    };
    assert_eq!(run(stage, 4800, &buildings).mode, Mode::Gather);

    // Arrival-sync delay holds closer Spearhead until elapsed >= launch_delay.
    let delayed = TeamBrief {
        posture: TeamPosture::Assault,
        role: TeamRole::Spearhead,
        since: 4800,
        launch_delay: 180,
        attackers: 2,
        combined_value: 12000,
        ..buildup
    };
    assert_eq!(run(delayed, 4860, &buildings).mode, Mode::Gather);
    let launched = run(delayed, 4980, &buildings);
    assert_eq!(launched.mode, Mode::Advance);
    assert_eq!(launched.target, Some(500));

    // Fair-play sector sweep: no personal building sighted near (15, 50) waits
    // briefly for partner launch, then marches to the pinged sector with target = None.
    let sweep = TeamBrief {
        sector: Some((15, 50)),
        launch_delay: 0,
        partner_advancing: false,
        ..delayed
    };
    assert_eq!(run(sweep, 4830, &buildings).mode, Mode::Gather);
    let sweep_go = TeamBrief {
        partner_advancing: true,
        ..sweep
    };
    let swept = run(sweep_go, 4830, &buildings);
    assert_eq!(swept.mode, Mode::Advance);
    assert_eq!(swept.target, None);
    assert_eq!(swept.target_cell, (15, 50));
}

#[test]
fn team_command_responder_dispatches_real_relief_force_while_keeping_home_guard() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::commander_state::{TeamPosture, TeamRole};
    use crate::sim::vera_commander::team::TeamBrief;
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Shell]\nAG=yes\n[Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nCost=1000\nStrength=400\nSpeed=6\nPrimary=Gun\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 83, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let ally = sim.interner().get("Russians").unwrap();
    let tank_ty = sim.interner().get("TANK").unwrap();
    let tanks: Vec<Own> = (0..10u64)
        .map(|i| Own {
            type_id: tank_ty,
            kind: Kind::Vehicle,
            hp: 400,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(200 + i, (10 + (i as u16 % 5), 10 + (i as u16 / 5)))
        })
        .collect();
    let tank_refs: Vec<&Own> = tanks.iter().collect();
    let mut view = huts_view(4000, tanks.clone(), vec![]);
    view.owner = owner;
    view.base_center = (10, 10);
    let mut state = ArmyState::default();
    let mut orders = Orders::new(owner, 4000, 4000);
    let mut log = Vec::new();
    let brief = TeamBrief {
        posture: TeamPosture::Defend,
        role: TeamRole::Responder,
        since: 3980,
        sector: Some((30, 12)),
        defend_ally: Some(ally),
        defend_cell: (30, 12),
        defend_need: 5000,
        combined_value: 10000,
        attackers: 0,
        launch_delay: 0,
        partner_advancing: false,
        relaxed: false,
    };
    let sent = cooperation::reinforce_team(
        &sim,
        &view,
        &profiles,
        None,
        &mut state,
        &mut orders,
        &tank_refs,
        brief,
        &mut log,
    );
    // 65% cap of 10 tanks = 6 sent, 4 kept home as guard.
    assert_eq!(sent.len(), 6);
    assert!(!orders.groups().is_empty());
    // `keep_heading` recognizes TEAM_RELIEF orders so a routine regroup in the
    // opposite direction does not yank an outbound relief column around.
    let moving = Own {
        mission: Some(MissionType::Move),
        ..(*sent[0]).clone()
    };
    assert_eq!(state.orders[&moving.id].kind, TEAM_RELIEF);
    assert!(keep_heading(&state, &moving, (2, 10), 4030));
}

#[test]
fn team_command_island_bypass_and_sweep_route_preservation() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::commander_state::{TeamPosture, TeamRole};
    use crate::sim::vera_commander::team::TeamBrief;

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Shell]\nAG=yes\n[Gun]\nDamage=50\nROF=40\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nCost=1000\nStrength=400\nSpeed=6\nPrimary=Gun\n\
         [BuildingTypes]\n0=POWR\n[POWR]\nCost=600\nStrength=600\n",
    ))
    .unwrap();
    let mut sim = rival_arena_with_size(&rules, 89, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let owner = sim.interner().get("Americans").unwrap();
    let enemy = sim.interner().get("Russians").unwrap();
    let tank_ty = sim.interner().get("TANK").unwrap();
    let powr_ty = sim.interner().get("POWR").unwrap();

    let tanks: Vec<Own> = (0..6u64)
        .map(|i| Own {
            type_id: tank_ty,
            kind: Kind::Vehicle,
            hp: 400,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(300 + i, (10 + (i as u16 % 3), 10 + (i as u16 / 3)))
        })
        .collect();
    let tank_refs: Vec<&Own> = tanks.iter().collect();
    let army_bands = bands(&sim, &profiles, &tank_refs);
    let mut view = huts_view(3800, tanks.clone(), vec![]);
    view.owner = owner;
    view.base_center = (10, 10);
    // Distant enemy building at (58, 58) — far from sweep sector (15, 50) (> 32 cells).
    view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 600,
        owner: enemy,
        type_id: powr_ty,
        kind: Kind::Building,
        cell: (58, 58),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut mem = Memory::default();
    view.remember(&mut mem);
    let (e_units, e_def) = view.known_enemy(&mem, &profiles);
    let distant_buildings = vec![(600, (58, 58), powr_ty)];
    let tuning = BrainTuning {
        next_gen: true,
        team_command: true,
        min_attack_value: 5400,
        full_attack_value: 24000,
        ..BrainTuning::default()
    };

    // 1. Island ally (`land_open = false`) is never frozen by team_hold during Buildup.
    let mut island_state = ArmyState {
        mode: Mode::Gather,
        mode_frame: 2000,
        rally: (10, 10),
        lean: 1,
        ..ArmyState::default()
    };
    let mut orders = Orders::new(owner, 3800, 3800);
    let mut log = Vec::new();
    let buildup = TeamBrief {
        posture: TeamPosture::Buildup,
        role: TeamRole::Hold,
        since: 3500,
        sector: Some((58, 58)),
        defend_ally: None,
        defend_cell: (0, 0),
        defend_need: 0,
        combined_value: 6000,
        attackers: 0,
        launch_delay: 0,
        partner_advancing: false,
        relaxed: false,
    };
    gather_with_team(
        &sim,
        &rules,
        &view,
        &mem,
        &profiles,
        &tuning,
        &mut island_state,
        &mut orders,
        false,
        &tank_refs,
        &army_bands,
        &[],
        &distant_buildings,
        &e_units,
        &e_def,
        &Force::default(),
        false,
        None,
        Some(buildup),
        &mut log,
    );
    assert_eq!(island_state.mode, Mode::Advance);

    // 1b. Split-landmass ally (`land_open = true`, local enemy reachable, shared
    //     sector across water with an unreachable remembered building) is NOT
    //     frozen by `sector_reachable` falling back to unreachable buildings.
    let mut split_sim = rival_arena_with_size(&rules, 91, 64);
    crate::sim::arena_fixture::flood(
        &mut split_sim,
        &rules,
        64,
        (0..64u16).flat_map(|y| (30..34u16).map(move |x| (x, y))),
    );
    split_sim.intern_rule_type_ids(&rules);
    split_sim.resolve_type_handles(&rules);
    let split_profiles = Profiles::new(split_sim.interner(), &rules);
    let split_owner = split_sim.interner().get("Americans").unwrap();
    let split_enemy = split_sim.interner().get("Russians").unwrap();
    let split_tank_ty = split_sim.interner().get("TANK").unwrap();
    let split_powr_ty = split_sim.interner().get("POWR").unwrap();
    let split_tanks: Vec<Own> = (0..6u64)
        .map(|i| Own {
            type_id: split_tank_ty,
            kind: Kind::Vehicle,
            hp: 400,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(400 + i, (10 + (i as u16 % 3), 10 + (i as u16 / 3)))
        })
        .collect();
    let split_refs: Vec<&Own> = split_tanks.iter().collect();
    let split_bands = bands(&split_sim, &split_profiles, &split_refs);
    let mut split_view = huts_view(3800, split_tanks.clone(), vec![]);
    split_view.owner = split_owner;
    split_view.base_center = (10, 10);
    // Local reachable building at (18, 48) on west landmass, plus unreachable
    // building at (52, 52) on east landmass across the water channel.
    split_view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 700,
        owner: split_enemy,
        type_id: split_powr_ty,
        kind: Kind::Building,
        cell: (18, 48),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    split_view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 701,
        owner: split_enemy,
        type_id: split_powr_ty,
        kind: Kind::Building,
        cell: (52, 52),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    let mut split_mem = Memory::default();
    split_view.remember(&mut split_mem);
    let (se_units, se_def) = split_view.known_enemy(&split_mem, &split_profiles);
    let split_buildings = vec![
        (700, (18, 48), split_powr_ty),
        (701, (52, 52), split_powr_ty),
    ];
    let mut split_state = ArmyState {
        mode: Mode::Gather,
        mode_frame: 2000,
        rally: (10, 10),
        lean: 1,
        ..ArmyState::default()
    };
    let mut split_orders = Orders::new(split_owner, 3800, 3800);
    let split_buildup = TeamBrief {
        sector: Some((52, 52)),
        ..buildup
    };
    gather_with_team(
        &split_sim,
        &rules,
        &split_view,
        &split_mem,
        &split_profiles,
        &tuning,
        &mut split_state,
        &mut split_orders,
        true,
        &split_refs,
        &split_bands,
        &[],
        &split_buildings,
        &se_units,
        &se_def,
        &Force::default(),
        false,
        None,
        Some(split_buildup),
        &mut log,
    );
    assert_eq!(split_state.mode, Mode::Advance);
    assert_eq!(split_state.target, Some(700));

    // 2. During a team sector sweep toward (15, 50), `advance_with_team` keeps
    //    `state.via` and `state.route` intact when only a distant building (> 32
    //    cells away) is known, and locks onto a nearby building once sighted.
    let sweep_brief = TeamBrief {
        posture: TeamPosture::Assault,
        role: TeamRole::Spearhead,
        since: 4800,
        sector: Some((15, 50)),
        attackers: 2,
        combined_value: 12000,
        partner_advancing: true,
        ..buildup
    };
    let mut sweep_state = ArmyState {
        mode: Mode::Advance,
        mode_frame: 4800,
        rally: (10, 10),
        target: None,
        target_cell: (15, 50),
        via: Some((12, 30)),
        route: vec![(12, 30), (14, 42)],
        wave: tanks.iter().map(|t| t.id).collect(),
        progress_frame: 4800,
        progress_distance: 40,
        step_frame: 4800,
        step: (11, 20),
        ..ArmyState::default()
    };
    let mut adv_view = huts_view(4860, tanks.clone(), vec![]);
    adv_view.owner = owner;
    adv_view.base_center = (10, 10);
    adv_view.seen = view.seen.clone();
    let mut orders2 = Orders::new(owner, 4860, 4860);
    advance_with_team(
        &sim,
        &rules,
        &adv_view,
        &mem,
        &profiles,
        &tuning,
        &mut sweep_state,
        &mut orders2,
        &tank_refs,
        &army_bands,
        &[],
        &distant_buildings,
        &[],
        None,
        Some(sweep_brief),
        &mut log,
    );
    assert_eq!(sweep_state.target, None);
    assert_eq!(sweep_state.via, Some((12, 30)));
    assert_eq!(sweep_state.route, vec![(12, 30), (14, 42)]);

    // Once a building inside 32 cells of the sweep sector is sighted, lock onto it.
    adv_view.seen.push(crate::sim::vera_commander::view::Seen {
        id: 601,
        owner: enemy,
        type_id: powr_ty,
        kind: Kind::Building,
        cell: (18, 48),
        hp: 600,
        on_bridge: false,
        cargo: Vec::new(),
        invulnerable: false,
    });
    adv_view.remember(&mut mem);
    let with_nearby = vec![(600, (58, 58), powr_ty), (601, (18, 48), powr_ty)];
    let mut orders3 = Orders::new(owner, 4890, 4890);
    advance_with_team(
        &sim,
        &rules,
        &adv_view,
        &mem,
        &profiles,
        &tuning,
        &mut sweep_state,
        &mut orders3,
        &tank_refs,
        &army_bands,
        &[],
        &with_nearby,
        &[],
        None,
        Some(sweep_brief),
        &mut log,
    );
    assert_eq!(sweep_state.target, Some(601));
    assert_eq!(sweep_state.target_cell, (18, 48));
}
