//! Phobos `Jumpjet*` warhead overrides through the production projectile
//! detonation path. `WarheadTypeExt::LocomotorWarhead` is installed only by
//! the `IsLocomotor=` arm and only the Jumpjet locomotor link consumes it.

use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::world::Simulation;

const JUMPJET_KEYS: &str = "\
    JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\nJumpjetCrash=11\n\
    JumpjetHeight=100\nJumpjetAccel=3.5\nJumpjetWobbles=.5\n\
    JumpjetNoWobbles=yes\nJumpjetDeviation=77\n";

fn detonate_at_target(
    sim: &mut Simulation,
    rules: &RuleSet,
    firer: u64,
    target: u64,
    warhead: &str,
) {
    let position = crate::sim::movement::ground_pose::position_world_coord(
        &sim.entities().get(target).expect("target").position,
    );
    let detonation = ProjectileDetonation {
        projectile_id: 1,
        source_id: firer,
        target: ProjectileTarget::Entity(target),
        impact: ProjectileCoord::new(position.x, position.y, position.z),
        payload: ProjectilePayload::new(5000, sim.intern(warhead), None, false),
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    let mut run = super::world_receiver::ReceiverRun::default();
    super::world_receiver::commit_projectiles(sim, &mut run, &[detonation], rules, None);
    run.finish();
}

fn scene(locomotor: &str, warhead_body: &str) -> (Simulation, RuleSet, u64, u64) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=FIRER\n1=TANK\n\
         [Warheads]\n0=WH\n\
         [WH]\nIsLocomotor=yes\nLocomotor={locomotor}\n{warhead_body}\
         [FIRER]\nStrength=500\nArmor=none\nSpeed=6\nSize=1\n\
         [TANK]\nStrength=300\nArmor=none\nSpeed=7\nSize=1\n\
         JumpjetTurnRate=4\nJumpjetSpeed=30\nJumpjetClimb=5\nJumpjetCrash=5\n\
         JumpjetHeight=500\nJumpjetAccel=2\nJumpjetWobbles=0.15\nJumpjetDeviation=40\n"
    )))
    .expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let firer = sim
        .spawn_object("FIRER", "Americans", 20, 20, 0, &rules)
        .expect("firer");
    let target = sim
        .spawn_object("TANK", "Russians", 21, 20, 0, &rules)
        .expect("target");
    (sim, rules, firer, target)
}

#[test]
fn warhead_jumpjet_overrides_reach_the_locomotor_through_projectile_detonation() {
    let (mut sim, rules, firer, target) = scene(
        "{92612C46-F71F-11D1-AC9F-006008055BB5}",
        JUMPJET_KEYS,
    );
    detonate_at_target(&mut sim, &rules, firer, target, "WH");

    let locomotor = sim
        .entities()
        .get(target)
        .expect("target")
        .locomotor
        .as_ref()
        .expect("locomotor");
    let params = locomotor
        .jumpjet_runtime()
        .expect("locomotor arm installs Jumpjet")
        .params();
    assert_eq!(params.turn_rate(), 9);
    assert_eq!(params.speed(), 33);
    assert_eq!(f32::from_bits(params.climb_bits()), 7.5);
    assert_eq!(f32::from_bits(params.crash_bits()), 11.0);
    assert_eq!(params.height(), 208);
    assert_eq!(f32::from_bits(params.accel_bits()), 3.5);
    assert_eq!(f32::from_bits(params.wobbles_bits()), 0.5);
    assert_eq!(params.deviation(), 77);
    assert!(params.no_wobbles());
}

#[test]
fn non_jumpjet_locomotor_detonation_ignores_jumpjet_override_keys() {
    let (mut sim, rules, firer, target) = scene(
        "{4A582741-9839-11D1-B709-00A024DDAFD1}",
        JUMPJET_KEYS,
    );
    detonate_at_target(&mut sim, &rules, firer, target, "WH");

    let locomotor = sim
        .entities()
        .get(target)
        .expect("target")
        .locomotor
        .as_ref()
        .expect("locomotor");
    assert_eq!(locomotor.active_kind(), LocomotorKind::Drive);
    assert!(
        locomotor.jumpjet_runtime().is_none(),
        "Jumpjet overrides only apply to the Jumpjet locomotor link"
    );
}