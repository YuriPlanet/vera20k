//! Native Warhead Shake fields through the production Bullet detonation path.

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

fn layered_rules() -> RuleSet {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[Warheads]\n0=BOTH\n1=YONLY\n2=OFF\n\
         [BOTH]\nShakeXlo=1\nShakeXhi=6\nShakeYlo=-3\nShakeYhi=5\n\
         [YONLY]\nShakeXlo=0\nShakeXhi=0\nShakeYlo=-2\nShakeYhi=4\n\
         [OFF]\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[BOTH]\nShakeXhi=10\n"),
    );
    RuleSet::from_processed_rules(&layers.process().expect("rules pass stack"))
        .expect("projected rules")
}

fn detonation(world: &mut Simulation, warhead: &str, projectile_id: u64) -> ProjectileDetonation {
    let payload = ProjectilePayload::new(0, world.interner.intern(warhead), None, false);
    ProjectileDetonation {
        projectile_id,
        source_id: crate::sim::combat::RAD_NO_ATTACKER,
        target: ProjectileTarget::Cell { rx: 10, ry: 10 },
        impact: ProjectileCoord::new(2688, 2688, 0),
        payload,
        reason: ProjectileDetonationReason::DeathWeapon,
    }
}

#[test]
fn warhead_shake_rules_drive_ordered_conditional_main_rng_detonation_updates() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let stock = retail.rules.warhead("HE").expect("stock HE warhead");
    assert_eq!(
        [
            stock.shake_x_lo,
            stock.shake_x_hi,
            stock.shake_y_lo,
            stock.shake_y_hi,
        ],
        [0; 4]
    );

    let rules = layered_rules();
    let both = rules.warhead("BOTH").expect("registered Warhead");
    assert_eq!(both.shake_x_lo, 1);
    assert_eq!(both.shake_x_hi, 10);
    assert_eq!(both.shake_y_lo, -3);
    assert_eq!(both.shake_y_hi, 5);
    let off = rules.warhead("OFF").expect("registered default Warhead");
    assert_eq!(
        [
            off.shake_x_lo,
            off.shake_x_hi,
            off.shake_y_lo,
            off.shake_y_hi
        ],
        [0; 4]
    );

    let mut world = Simulation::with_seed(0x5A_AA_1E);
    intern_rule_type_ids(&mut world.interner, &rules);
    world.resolve_type_handles(&rules);
    let mut expected_rng = world.main_rng.clone();
    let expected_x = expected_rng.next_range_i32_inclusive(1, 10);
    let expected_y = expected_rng.next_range_i32_inclusive(-3, 5);
    let expected_y_only = expected_rng.next_range_i32_inclusive(-2, 4);
    let expected_state = expected_rng.logical_state();

    let requests = [
        detonation(&mut world, "BOTH", 1),
        detonation(&mut world, "YONLY", 2),
        detonation(&mut world, "OFF", 3),
    ];
    let mut run = super::world_receiver::ReceiverRun::default();
    super::world_receiver::commit_projectiles(&mut world, &mut run, &requests, &rules, None);
    run.finish();

    assert_eq!(
        &world.screen_shake_updates[..],
        &[
            crate::sim::combat::ScreenShakeUpdate {
                x: Some(expected_x),
                y: Some(expected_y),
            },
            crate::sim::combat::ScreenShakeUpdate {
                x: None,
                y: Some(expected_y_only),
            },
        ]
    );
    assert_eq!(world.main_rng.logical_state(), expected_state);
}

fn local_shake_rules(general: &str, local_key: &str, off_key: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n{general}\n[Warheads]\n0=LOCAL\n1=OFF\n\
         [LOCAL]\nShakeXlo=1\nShakeXhi=6\nShakeYlo=-3\nShakeYhi=5\n{local_key}\n\
         [OFF]\nShakeXlo=1\nShakeXhi=6\nShakeYlo=-3\nShakeYhi=5\n{off_key}\n"
    )))
    .expect("local-shake rules")
}

fn local_shake_world(rules: &RuleSet) -> Simulation {
    let mut world = Simulation::with_seed(0x5A_AA_1E);
    intern_rule_type_ids(&mut world.interner, rules);
    world.resolve_type_handles(rules);
    world
}

fn fire_local_shake(
    world: &mut Simulation,
    rules: &RuleSet,
    warhead: &str,
    projectile_id: u64,
) -> Vec<crate::sim::combat::ScreenShakeUpdate> {
    world.screen_shake_updates.clear_for_test();
    let requests = [detonation(world, warhead, projectile_id)];
    let mut run = super::world_receiver::ReceiverRun::default();
    super::world_receiver::commit_projectiles(world, &mut run, &requests, rules, None);
    run.finish();
    world.screen_shake_updates.as_slice().to_vec()
}

fn hidden_and_visible_views() -> (
    crate::sim::combat::LocalTacticalView,
    crate::sim::combat::LocalTacticalView,
) {
    let (px, py) = crate::util::lepton::absolute_leptons_to_screen(2688, 2688, 0);
    (
        crate::sim::combat::LocalTacticalView {
            left: px - 10.0,
            top: py - 10.0,
            width: 20.0,
            height: 20.0,
        },
        // 400 px left of the view exceeds native CoordsToClient's 360 px
        // inclusive horizontal padding, so this point is genuinely hidden.
        crate::sim::combat::LocalTacticalView {
            left: px + 400.0,
            top: py - 10.0,
            width: 40.0,
            height: 40.0,
        },
    )
}

#[test]
fn local_tactical_view_matches_native_padded_inclusive_bounds() {
    use crate::sim::combat::LocalTacticalView;

    let view = LocalTacticalView {
        left: 100.0,
        top: 200.0,
        width: 300.0,
        height: 150.0,
    };
    for point in [
        (100.0 - 360.0, 200.0 - 180.0),
        (100.0 + 300.0 + 360.0, 200.0 + 150.0 + 180.0),
        (100.0 - 360.0, 200.0 + 75.0),
        (100.0 + 300.0 + 360.0, 200.0 + 75.0),
        (100.0 + 150.0, 200.0 - 180.0),
        (100.0 + 150.0, 200.0 + 150.0 + 180.0),
    ] {
        assert!(view.contains_world_point(point), "inclusive edge {point:?}");
    }
    for point in [
        (100.0 - 360.5, 200.0),
        (100.0 + 300.0 + 360.5, 200.0),
        (100.0, 200.0 - 180.5),
        (100.0, 200.0 + 150.0 + 180.5),
    ] {
        assert!(
            !view.contains_world_point(point),
            "outside padding {point:?}"
        );
    }
}

#[test]
fn phobos_shake_is_local_skips_hidden_detonation_and_main_rng_draws() {
    let rules = local_shake_rules("ShakeIsLocal=yes", "", "");
    let (visible, hidden) = hidden_and_visible_views();

    let mut hidden_world = local_shake_world(&rules);
    hidden_world.set_local_tactical_view(Some(hidden));
    let before_hidden = hidden_world.main_rng.logical_state();
    assert!(
        fire_local_shake(&mut hidden_world, &rules, "LOCAL", 1).is_empty(),
        "a hidden detonation must not shake the screen"
    );
    assert_eq!(
        hidden_world.main_rng.logical_state(),
        before_hidden,
        "Phobos SkipShaking skips both Main RNG axis draws"
    );

    let mut visible_world = local_shake_world(&rules);
    visible_world.set_local_tactical_view(Some(visible));
    let mut expected_rng = visible_world.main_rng.clone();
    let expected_x = expected_rng.next_range_i32_inclusive(1, 6);
    let expected_y = expected_rng.next_range_i32_inclusive(-3, 5);
    assert_eq!(
        fire_local_shake(&mut visible_world, &rules, "LOCAL", 1),
        vec![crate::sim::combat::ScreenShakeUpdate {
            x: Some(expected_x),
            y: Some(expected_y),
        }]
    );
    assert_eq!(
        visible_world.main_rng.logical_state(),
        expected_rng.logical_state()
    );
}

#[test]
fn phobos_shake_is_local_admits_native_padded_edge() {
    let rules = local_shake_rules("ShakeIsLocal=yes", "", "");
    let (px, py) = crate::util::lepton::absolute_leptons_to_screen(2688, 2688, 0);
    // The view starts 360 px right and 180 px below the impact: the point lies
    // exactly on native CoordsToClient's inclusive padded corner, outside the
    // strict battlefield rectangle.
    let view = crate::sim::combat::LocalTacticalView {
        left: px + 360.0,
        top: py + 180.0,
        width: 20.0,
        height: 20.0,
    };
    let mut world = local_shake_world(&rules);
    world.set_local_tactical_view(Some(view));
    let mut expected_rng = world.main_rng.clone();
    let expected_x = expected_rng.next_range_i32_inclusive(1, 6);
    let expected_y = expected_rng.next_range_i32_inclusive(-3, 5);
    assert_eq!(
        fire_local_shake(&mut world, &rules, "LOCAL", 1),
        vec![crate::sim::combat::ScreenShakeUpdate {
            x: Some(expected_x),
            y: Some(expected_y),
        }],
        "the native inclusive padded edge stays visible"
    );
    assert_eq!(world.main_rng.logical_state(), expected_rng.logical_state());
}

#[test]
fn phobos_shake_is_local_warhead_override_and_master_switch() {
    let (_, hidden) = hidden_and_visible_views();

    let override_no = local_shake_rules("ShakeIsLocal=yes", "ShakeIsLocal=no", "");
    let mut world = local_shake_world(&override_no);
    world.set_local_tactical_view(Some(hidden));
    let mut expected_rng = world.main_rng.clone();
    let expected_x = expected_rng.next_range_i32_inclusive(1, 6);
    let expected_y = expected_rng.next_range_i32_inclusive(-3, 5);
    assert_eq!(
        fire_local_shake(&mut world, &override_no, "LOCAL", 1),
        vec![crate::sim::combat::ScreenShakeUpdate {
            x: Some(expected_x),
            y: Some(expected_y),
        }],
        "a warhead's no overrides the global yes"
    );
    assert_eq!(world.main_rng.logical_state(), expected_rng.logical_state());

    let own_yes = local_shake_rules("FixtureOnly=1", "ShakeIsLocal=yes", "");
    let mut world = local_shake_world(&own_yes);
    world.set_local_tactical_view(Some(hidden));
    let before = world.main_rng.logical_state();
    assert!(fire_local_shake(&mut world, &own_yes, "LOCAL", 1).is_empty());
    assert_eq!(world.main_rng.logical_state(), before);

    let master_off = local_shake_rules(
        "Phobos=no\nShakeIsLocal=yes",
        "ShakeIsLocal=yes",
        "ShakeIsLocal=yes",
    );
    let mut world = local_shake_world(&master_off);
    world.set_local_tactical_view(Some(hidden));
    let mut expected_rng = world.main_rng.clone();
    let expected_x = expected_rng.next_range_i32_inclusive(1, 6);
    let expected_y = expected_rng.next_range_i32_inclusive(-3, 5);
    assert_eq!(
        fire_local_shake(&mut world, &master_off, "LOCAL", 1),
        vec![crate::sim::combat::ScreenShakeUpdate {
            x: Some(expected_x),
            y: Some(expected_y),
        }],
        "with the Phobos switch off the retail shake path always plays"
    );
    assert_eq!(world.main_rng.logical_state(), expected_rng.logical_state());
}
