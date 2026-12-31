use super::*;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
use crate::sim::combat::TargetKind;
use crate::sim::commander_bridge::RadiationForecast;
use crate::sim::components::NavTargetRef;
use crate::sim::radiation::RadDetonation;

fn arena() -> (RuleSet, Simulation, Profiles, InternedId) {
    scene(false)
}

fn scene(phobos: bool) -> (RuleSet, Simulation, Profiles, InternedId) {
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[RadiationTypes]\n0=HARMLESS\n1=OWNED\n2=LIVE\n[HARMLESS]\nRadSiteWarhead=ZERO\n[OWNED]\nRadHasOwner=yes\nRadHasInvoker=no\n[LIVE]\nRadHasOwner=no\nRadHasInvoker=yes\n[InfantryTypes]\n0=WALKER\n1=SHIELDED\n2=OTHER\n3=PLATED\n4=IMMUNE\n5=RIFLE\n6=SPY\n[IMMUNE]\nSpeed=5\nStrength=125\nImmune=yes\n\
         [SPY]\nSpeed=5\nStrength=125\nArmor=none\nPrimary=MakeupKit\nSpy=yes\n\
         [MakeupKit]\nDamage=1\nRange=-2\nROF=100\nProjectile=Round\nWarhead=FIELD\n\
         [RIFLE]\nSpeed=5\nStrength=125\nArmor=none\nPrimary=Shot\nSecondary=LongShot\n\
         [LongShot]\nDamage=10\nRange=9\nROF=20\nProjectile=Round\nWarhead=FIELD\n\
         [Shot]\nDamage=10\nRange=5\nROF=20\nProjectile=Round\nWarhead=FIELD\n[Round]\nAG=yes\n\
         [WALKER]\nSpeed=5\nStrength=125\nArmor=none\n\
         [SHIELDED]\nSpeed=5\nStrength=125\nImmuneToRadiation=yes\n\
         [OTHER]\nSpeed=5\nStrength=125\nImmuneToRadiation=no\nDeployer=yes\nDeployFire=yes\n\
         [PLATED]\nSpeed=5\nStrength=125\nArmor=plate\n\
         [VehicleTypes]\n0=TRACKED\n1=SEALED\n[TRACKED]\nSpeed=6\nStrength=500\nArmor=heavy\n\
         [SEALED]\nSpeed=6\nStrength=500\nArmor=heavy\nImmuneToRadiation=yes\n\
         [Warheads]\n0=FIELD\n1=ZERO\n[ZERO]\nVerses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n[FIELD]\nAffectsAllies=no\nRadiation=yes\n\
         Verses=100%,100%,0%,50%,10%,10%,0%,0%,0%,100%,100%\n\
         [Radiation]\nRadApplicationDelay=16\nRadDurationMultiple=1\nRadLevelMax=500\n\
         RadLevelDelay=90\nRadLevelFactor=0.2\nRadSiteWarhead=FIELD\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(phobos);
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    (rules, sim, profiles, owner)
}

fn contaminate(sim: &mut Simulation, rules: &RuleSet) {
    sim.apply_radiation_detonation_for_test(
        RadDetonation {
            rx: 24,
            ry: 24,
            rad_level: 500,
            spread: 5,
            rad_type: None,
            firing_house: None,
            invoker: None,
        },
        "TEMPERATE",
        rules,
    );
}

#[test]
fn fallout_moves_vulnerable_vehicles_and_blocks_new_trips_through_it() {
    let (rules, mut sim, profiles, owner) = arena();
    let tank = sim.spawn_object("TRACKED", "Russians", 24, 24, 0, &rules).unwrap();
    let sealed = sim.spawn_object("SEALED", "Russians", 25, 24, 0, &rules).unwrap();
    let arriving = sim.spawn_object("TRACKED", "Russians", 17, 24, 0, &rules).unwrap();
    contaminate(&mut sim, &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    let state = ArmyState::default();
    let response = prepare(&sim, &rules, &profiles, &view, &state, false);
    assert!(response.assigned.contains(&tank));
    assert!(!response.assigned.contains(&sealed));
    let field = response.field.as_ref().unwrap();
    assert!(field.blocks(arriving, &Command::Move { entity_id: arriving, target_rx: 31, target_ry: 24 }));
    assert!(!field.blocks(sealed, &Command::Move { entity_id: sealed, target_rx: 22, target_ry: 24 }));
    assert!(
        response.emergency.iter().any(|e| matches!(e.payload, Command::Move {entity_id,target_rx,target_ry}
        if entity_id == tank && !field.hot(tank,(target_rx,target_ry))))
    );
}

#[test]
fn fallout_alone_evacuates_susceptible_infantry_and_protects_the_exit() {
    let (rules, mut sim, profiles, owner) = arena();
    let mut x = 21;
    let [open, immune, deployed, armor] = ["WALKER", "SHIELDED", "OTHER", "PLATED"].map(|name| {
        x += 1;
        sim.spawn_object(name, "Russians", x, 24, 0, &rules)
            .unwrap()
    });
    contaminate(&mut sim, &rules);
    sim.entity_mut_for_test(deployed)
        .unwrap()
        .mission_leaf
        .set_infantry_doing_verified(crate::sim::commander_bridge::fixtures::DO_DEPLOYED)
        .unwrap();
    let mut view = View::read(&sim, &rules, &profiles, owner, false, true).unwrap();
    assert!(view.own.iter().find(|u| u.id == deployed).unwrap().deployed);
    let mut state = ArmyState::default();
    let mut groups = vec![vec![CommandEnvelope::new(
        owner,
        0,
        Command::Stop { entity_id: open },
    )]];
    let response = prepare(&sim, &rules, &profiles, &view, &state, false);
    assert!(!response.assigned.contains(&immune));
    assert!(!response.assigned.contains(&armor));
    assert!(response.emergency.iter().any(|e| matches!(e.payload,
        Command::Move {entity_id, ..} if entity_id == deployed)));
    response.apply(&mut state, &mut groups);
    let goal = decode_cell_key(state.orders[&open].target);
    assert!(RadiationForecast::new(&sim, &rules).hurts(open, (22, 24)));
    assert!(!RadiationForecast::new(&sim, &rules).hurts(open, goal));
    assert!(
        !groups
            .iter()
            .flatten()
            .any(|e| matches!(e.payload, Command::Stop { .. }))
    );
    sim.entity_mut_for_test(open)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(goal.0, goal.1)));
    view.own.iter_mut().find(|u| u.id == open).unwrap().mission = Some(MissionType::Move);
    let held = prepare(&sim, &rules, &profiles, &view, &state, false);
    assert!(held.assigned.contains(&open));
    assert!(
        held.emergency
            .iter()
            .all(|e| e.payload.ordered_object() != Some(open))
    );
}

#[test]
fn old_and_new_marches_do_not_cross_a_live_field_and_resume_after_decay() {
    let (rules, mut sim, profiles, owner) = arena();
    let [moving, arriving, safe] = [22, 24, 26].map(|y| {
        sim.spawn_object("WALKER", "Russians", 16, y, 0, &rules)
            .unwrap()
    });
    sim.entity_mut_for_test(moving)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(32, 22)));
    contaminate(&mut sim, &rules);
    let mut state = ArmyState::default();
    let run = |sim: &Simulation, state: &mut ArmyState| {
        let view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        let mut groups = vec![vec![
            CommandEnvelope::new(
                owner,
                0,
                Command::AttackMove {
                    entity_id: arriving,
                    target: None,
                    destination: Some(TargetKind::Cell(32, 24)),
                },
            ),
            CommandEnvelope::new(
                owner,
                0,
                Command::Move {
                    entity_id: safe,
                    target_rx: 10,
                    target_ry: 26,
                },
            ),
        ]];
        prepare(sim, &rules, &profiles, &view, state, false).apply(state, &mut groups);
        groups
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    let commands = run(&sim, &mut state);
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Command::Stop {entity_id} if *entity_id==moving))
    );
    assert!(
        !commands
            .iter()
            .any(|c| c.ordered_object() == Some(arriving))
    );
    assert!(commands.iter().any(|c| c.ordered_object() == Some(safe)));
    for _ in 0..510 {
        sim.advance_tick(&[], Some(&rules), None, None, 33);
    }
    assert!(!RadiationForecast::new(&sim, &rules).hurts(arriving, (24, 24)));
    assert!(
        run(&sim, &mut state)
            .iter()
            .any(|c| c.ordered_object() == Some(arriving))
    );
}

#[test]
fn guard_leaves_a_damaging_edge_before_the_site_fades() {
    use crate::sim::world::FrameEffects;
    let (rules, mut sim, profiles, owner) = arena();
    let walker = sim
        .spawn_object("OTHER", "Russians", 19, 24, 0, &rules)
        .unwrap();
    sim.entity_mut_for_test(walker)
        .unwrap()
        .mission_leaf
        .set_infantry_doing_verified(crate::sim::commander_bridge::fixtures::DO_DEPLOYED)
        .unwrap();
    contaminate(&mut sim, &rules);
    let mut state = ArmyState::default();
    let mut moves = 0;
    for frame in 0..90 {
        if frame % 30 == 0 {
            let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
            let mut groups = Vec::new();
            prepare(&sim, &rules, &profiles, &view, &state, false).apply(&mut state, &mut groups);
            moves += groups
                .iter()
                .flatten()
                .filter(|e| matches!(e.payload, Command::Move { .. }))
                .count();
            sim.apply_house_order_groups(groups, &rules, &mut FrameEffects::empty());
        }
        sim.advance_tick(&[], Some(&rules), None, None, 33);
    }
    let (unit, core) = sim.entities().get_with_core(walker).unwrap();
    assert!(core.is_alive());
    assert_eq!(moves, 1);
    assert!(RadiationForecast::new(&sim, &rules).hurts(walker, (19, 24)));
    assert!(
        !RadiationForecast::new(&sim, &rules)
            .hurts(walker, (unit.position.rx(), unit.position.ry()))
    );
}

#[test]
fn overlapping_field_types_use_their_own_damage_rules() {
    let (rules, mut sim, _, _) = scene(true);
    let id = sim
        .spawn_object("WALKER", "Russians", 24, 24, 0, &rules)
        .unwrap();
    sim.apply_radiation_detonation_for_test(
        RadDetonation {
            rx: 24,
            ry: 24,
            rad_level: 500,
            spread: 5,
            rad_type: Some("HARMLESS".into()),
            firing_house: None,
            invoker: None,
        },
        "TEMPERATE",
        &rules,
    );
    assert!(sim.radiation().sites().next().is_some());
    assert!(!RadiationForecast::new(&sim, &rules).hurts(id, (24, 24)));
    contaminate(&mut sim, &rules);
    assert!(RadiationForecast::new(&sim, &rules).hurts(id, (24, 24)));
}

#[test]
fn forecast_matches_live_pulses_before_the_first_hit() {
    for (phobos, kind, level, expected) in [
        (false, "WALKER", 4, Some(true)),
        (false, "IMMUNE", 500, Some(false)),
        (true, "OWNED", 100, None),
        (true, "LIVE", 100, None),
    ] {
        let (rules, mut sim, _, owner) = scene(phobos);
        let id = sim
            .spawn_object(
                if phobos { "WALKER" } else { kind },
                "Russians",
                24,
                24,
                0,
                &rules,
            )
            .unwrap();
        let source = sim
            .spawn_object("WALKER", "Russians", 14, 14, 0, &rules)
            .unwrap();
        for _ in 0..14 {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        sim.apply_radiation_detonation_for_test(
            RadDetonation {
                rx: 24,
                ry: 24,
                rad_level: level,
                spread: 2,
                rad_type: phobos.then(|| kind.into()),
                firing_house: Some(owner),
                invoker: Some(source),
            },
            "TEMPERATE",
            &rules,
        );
        let hp = sim.entities().health(id).unwrap().current();
        let before = sim.state_hash();
        let forecast = RadiationForecast::new(&sim, &rules).hurts(id, (24, 24));
        assert_eq!(sim.state_hash(), before);
        for _ in 0..4 {
            sim.advance_tick(&[], Some(&rules), None, None, 33);
        }
        let hurt = sim.entities().health(id).unwrap().current() < hp;
        assert_eq!(forecast, hurt, "{kind}");
        if let Some(expected) = expected {
            assert_eq!(hurt, expected, "{kind}");
        }
    }
}

#[test]
fn a_spy_can_disguise_across_fallout_without_crossing_it() {
    let (rules, mut sim, profiles, owner) = arena();
    let spy = sim
        .spawn_object("SPY", "Russians", 16, 24, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object("WALKER", "Americans", 32, 24, 0, &rules)
        .unwrap();
    contaminate(&mut sim, &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let response = prepare(&sim, &rules, &profiles, &view, &ArmyState::default(), false);
    let field = response.field.unwrap();
    assert!(field.blocks(
        spy,
        &Command::MoveToObject {
            entity_id: spy,
            target_id: target
        }
    ));
    assert!(!field.blocks(
        spy,
        &Command::Attack {
            attacker_id: spy,
            target_id: target
        }
    ));
}

#[test]
fn a_rifleman_only_needs_clean_ground_up_to_firing_range() {
    let (rules, mut sim, profiles, owner) = arena();
    let rifle = sim
        .spawn_object("RIFLE", "Russians", 18, 24, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object("WALKER", "Americans", 24, 24, 0, &rules)
        .unwrap();
    let attack = Command::Attack {
        attacker_id: rifle,
        target_id: target,
    };
    let march = Command::AttackMove {
        entity_id: rifle,
        target: None,
        destination: Some(TargetKind::Cell(24, 24)),
    };
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(rifle)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(target)));
    sim.entities_mut_for_test()
        .mission_mut_for_test(rifle)
        .unwrap()
        .set_current_for_test(
            crate::sim::mission::MissionId::from_known(MissionType::Attack),
            0,
        );
    sim.entity_mut_for_test(rifle)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::Object { id: target }));
    for (center, blocked) in [(24, false), (20, true)] {
        sim.apply_radiation_detonation_for_test(
            RadDetonation {
                rx: center,
                ry: 24,
                rad_level: 500,
                spread: 1,
                rad_type: None,
                firing_house: None,
                invoker: None,
            },
            "TEMPERATE",
            &rules,
        );
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let response = prepare(&sim, &rules, &profiles, &view, &ArmyState::default(), false);
        let stops = response
            .emergency
            .iter()
            .any(|e| matches!(e.payload, Command::Stop { entity_id } if entity_id == rifle));
        assert_eq!(stops, blocked);
        let field = response.field.unwrap();
        assert!(!field.hot(rifle, (18, 24)));
        assert_eq!(field.hot(rifle, (19, 24)), blocked);
        assert!(field.hot(rifle, (24, 24)));
        assert_eq!(field.blocks(rifle, &attack), blocked);
        assert!(field.blocks(rifle, &march));
        assert!(field.blocks(
            rifle,
            &Command::ForceAttackCell {
                attacker_id: rifle,
                target_rx: 28,
                target_ry: 24,
            }
        ));
    }
}
