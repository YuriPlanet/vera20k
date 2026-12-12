//! Phobos `Speed=0` fixed vehicles and `NoTurret.TrackTarget` through the
//! production rules reader: the fixed rule is Vehicle-only and Phobos-gated;
//! the tracking option resolves the VehicleType override over `[General]`.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn vehicle(global: &str, techno: &str) -> RuleSet {
    let ini = format!("[General]\n{global}[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

fn infantry(global: &str, techno: &str) -> RuleSet {
    let ini = format!("[General]\n{global}[InfantryTypes]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

#[test]
fn fixed_vehicle_is_a_phobos_vehicle_with_speed_zero() {
    let fixed = vehicle("Phobos=yes\n", "Speed=0\n");
    let ty = fixed.object("TEST").expect("TEST type");
    assert!(fixed.fixed_vehicle_for(ty));

    let moving = vehicle("Phobos=yes\n", "Speed=1\n");
    let ty = moving.object("TEST").expect("TEST type");
    assert!(!moving.fixed_vehicle_for(ty));

    let off = vehicle("Phobos=no\n", "Speed=0\n");
    let ty = off.object("TEST").expect("TEST type");
    assert!(!off.fixed_vehicle_for(ty));

    let foot = infantry("Phobos=yes\n", "Speed=0\n");
    let ty = foot.object("TEST").expect("TEST type");
    assert!(!foot.fixed_vehicle_for(ty));
}

#[test]
fn no_turret_track_target_resolves_the_vehicle_override_then_general() {
    let global_on = vehicle("Phobos=yes\nNoTurret.TrackTarget=yes\n", "");
    let ty = global_on.object("TEST").expect("TEST type");
    assert!(global_on.no_turret_track_target_for(ty));

    let global_off = vehicle("Phobos=yes\nNoTurret.TrackTarget=no\n", "");
    let ty = global_off.object("TEST").expect("TEST type");
    assert!(!global_off.no_turret_track_target_for(ty));

    let override_on = vehicle(
        "Phobos=yes\nNoTurret.TrackTarget=no\n",
        "NoTurret.TrackTarget=yes\n",
    );
    let ty = override_on.object("TEST").expect("TEST type");
    assert!(override_on.no_turret_track_target_for(ty));

    let override_off = vehicle(
        "Phobos=yes\nNoTurret.TrackTarget=yes\n",
        "NoTurret.TrackTarget=no\n",
    );
    let ty = override_off.object("TEST").expect("TEST type");
    assert!(!override_off.no_turret_track_target_for(ty));

    let off = vehicle("Phobos=no\nNoTurret.TrackTarget=yes\n", "");
    let ty = off.object("TEST").expect("TEST type");
    assert!(!off.no_turret_track_target_for(ty));

    // Phobos stores the key in UnitTypeExt: an InfantryType section is not a
    // reader and does not make the key a Phobos input.
    let foot = infantry("Phobos=yes\n", "NoTurret.TrackTarget=yes\n");
    let ty = foot.object("TEST").expect("TEST type");
    assert!(!foot.no_turret_track_target_for(ty));
    let foot_key_only = infantry("", "NoTurret.TrackTarget=yes\n");
    assert!(!foot_key_only.phobos());
}

#[test]
fn the_digest_covers_fixed_vehicles_and_effective_track_target() {
    let fixed = vehicle("Phobos=yes\n", "Speed=0\n");
    let mut moving = fixed.clone();
    moving.object_list[0].speed = 1;
    assert_ne!(
        fixed.simulation_config_hash(),
        moving.simulation_config_hash(),
        "Speed 0 changes the digest while Phobos plays"
    );

    let base = vehicle("Phobos=yes\n", "");
    let mut track = base.clone();
    track.object_list[0].no_turret_track_target = Some(true);
    assert_ne!(
        base.simulation_config_hash(),
        track.simulation_config_hash(),
        "a VehicleType override changes the digest"
    );

    let mut global = base.clone();
    global.general.no_turret_track_target = true;
    assert_ne!(
        base.simulation_config_hash(),
        global.simulation_config_hash(),
        "a global value changes the digest"
    );

    let mut off = track.clone();
    off.set_phobos_for_test(false);
    let mut off_without = off.clone();
    off_without.object_list[0].no_turret_track_target = None;
    assert_eq!(
        off.simulation_config_hash(),
        off_without.simulation_config_hash(),
        "the override is ignored while Phobos is off"
    );
}
