use super::*;
use crate::rules::ini_parser::IniFile;

fn rules(extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[BuildingTypes]\n0=B\n[B]\nStrength=100\n{extra}"
    )))
    .unwrap()
}

#[test]
fn turret_anim_frames_are_building_only_phobos_inputs() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=4\n\
         TurretAnim.LowPowerIdleFrames=3\n\
         TurretAnim.FiringFrames=2\n\
         TurretAnim.LowPowerFiringFrames=5\n\
         TurretAnim.IdleRate=6\n\
         TurretAnim.FiringRate=7\n",
    );
    let object = building.object("B").unwrap();
    assert_eq!(object.turret_anim_idle_frames, 4);
    assert_eq!(object.turret_anim_low_power_idle_frames, 3);
    assert_eq!(object.turret_anim_firing_frames, 2);
    assert_eq!(object.turret_anim_low_power_firing_frames, 5);
    assert_eq!(object.turret_anim_idle_rate, 6);
    assert_eq!(object.turret_anim_firing_rate, 7);
    assert!(building.phobos());

    // A stock TurretAnim name alone must not turn Phobos on; a vehicle's
    // same extension keys are ignored rather than opening its scope.
    let stock_name = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[B]\nTurretAnim=GUN\n",
    ))
    .unwrap();
    assert!(!stock_name.phobos());
    let vehicle = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=V\n[V]\nTurretAnim.IdleFrames=9\nTurretAnim.FiringFrames=8\n",
    ))
    .unwrap();
    let object = vehicle.object("V").unwrap();
    assert_eq!(object.turret_anim_idle_frames, 1);
    assert_eq!(object.turret_anim_firing_frames, 0);
    assert!(!vehicle.phobos());
}

#[test]
fn turret_anim_defaults_keep_the_stock_single_frame() {
    let building = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[B]\nTurret=yes\nTurretAnim=GUN\n",
    ))
    .unwrap();
    let object = building.object("B").unwrap();
    assert_eq!(object.turret_anim_idle_frames, 1);
    assert_eq!(object.turret_anim_low_power_idle_frames, 0);
    assert_eq!(object.turret_anim_firing_frames, 0);
    assert_eq!(object.turret_anim_low_power_firing_frames, 0);
    assert_eq!(object.turret_anim_idle_rate, 1);
    assert_eq!(object.turret_anim_firing_rate, 1);
    let mut art = BuildingArt::default();
    assert_eq!(art.turret_anim.frame(7, false, object), 7);
    assert_eq!(art.turret_anim.frame(7, true, object), 7);
}

#[test]
fn turret_anim_state_uses_block_order_and_per_block_rates() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=2\n\
         TurretAnim.LowPowerIdleFrames=3\n\
         TurretAnim.FiringFrames=4\n\
         TurretAnim.LowPowerFiringFrames=5\n\
         TurretAnim.IdleRate=2\n\
         TurretAnim.FiringRate=3\n",
    );
    let object = building.object("B").unwrap();
    let mut art = BuildingArt::default();

    // High-power idle: 2 frames per facing, rate 2; shape 7 selects 14/15.
    assert_eq!(art.turret_anim.frame(7, false, object), 14);
    assert_eq!(art.turret_anim.frame(7, false, object), 14);
    assert_eq!(art.turret_anim.frame(7, false, object), 15);
    assert_eq!(art.turret_anim.frame(7, false, object), 15);

    // Low-power idle starts after the idle block: 32*2 + 7*3 = 85.
    assert_eq!(art.turret_anim.frame(7, true, object), 85);

    // High-power firing starts after idle + low-power idle:
    // 32*2 + 32*3 + 7*4 = 188; rate 3 holds it there for three calls.
    assert!(art.begin_turret_anim_firing(false, object));
    assert!(!art.begin_turret_anim_firing(false, object));
    assert_eq!(art.turret_anim.frame(7, false, object), 188);
    assert_eq!(art.turret_anim.frame(7, false, object), 188);
    assert_eq!(art.turret_anim.frame(7, false, object), 188);
    assert_eq!(art.turret_anim.frame(7, false, object), 189);

    // Low-power firing is last: 32*(2+3+4) + 7*5 = 323.
    art.turret_anim = TurretAnimState::default();
    assert!(art.begin_turret_anim_firing(true, object));
    assert_eq!(art.turret_anim.frame(7, true, object), 323);
}

#[test]
fn turret_anim_firing_ignores_a_zero_frame_block() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.FiringFrames=0\n\
         TurretAnim.LowPowerFiringFrames=2\n",
    );
    let object = building.object("B").unwrap();
    let mut art = BuildingArt::default();
    assert!(!art.begin_turret_anim_firing(false, object));
    assert!(art.begin_turret_anim_firing(true, object));
}

#[test]
fn turret_anim_firing_returns_to_the_idle_block_after_its_last_frame() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=3\n\
         TurretAnim.FiringFrames=2\n",
    );
    let object = building.object("B").unwrap();
    let mut art = BuildingArt::default();
    assert!(art.begin_turret_anim_firing(false, object));

    // The firing block starts after the three-frame idle block:
    // 32*3 + 7*2 = 110, then its second frame is 111.
    assert_eq!(art.turret_anim.frame(7, false, object), 110);
    assert_eq!(art.turret_anim.frame(7, false, object), 111);

    // Its last frame clears the block; the next visit is idle frame 0:
    // 7*3 = 21.
    assert_eq!(art.turret_anim.frame(7, false, object), 21);
}

#[test]
fn turret_anim_zero_low_power_idle_uses_the_idle_block() {
    let building = rules(
        "Turret=yes\nTurretAnim=GUN\n\
         TurretAnim.IdleFrames=2\n\
         TurretAnim.LowPowerIdleFrames=0\n",
    );
    let object = building.object("B").unwrap();
    let mut art = BuildingArt::default();
    assert_eq!(art.turret_anim.frame(7, true, object), 14);
}
