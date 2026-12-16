//! The tests of `rules::weapon_type` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::IniSection;
use crate::rules::weapon_type::*;

fn laser_corpus() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/rules_oracle/weapon_laser.json")
}

fn laser_state(weapon: &WeaponType) -> serde_json::Value {
    serde_json::json!({
        "is_laser": weapon.is_laser,
        "is_house_color": weapon.is_house_color,
        "is_big_laser": weapon.is_big_laser,
        "duration": weapon.laser_duration,
        "inner": weapon.laser_inner_color,
        "outer": weapon.laser_outer_color,
        "spread": weapon.laser_outer_spread,
    })
}

fn cached_laser_sections(sections: &serde_json::Value) -> IniFile {
    let mut ini = IniFile::empty();
    for (name, keys) in sections.as_object().unwrap() {
        let mut section = IniSection::new(name.clone());
        for (key, value) in keys.as_object().unwrap() {
            section.set(key, value.as_str().unwrap());
        }
        ini.replace_first_section(section);
    }
    ini
}

#[test]
fn laser_constructor_and_signed_duration_match_original_reader() {
    let native = laser_corpus();
    let controls = &native["controls"];
    let defaults = WeaponType::from_ini_section("LaserProbe", IniSection::empty());
    assert_eq!(laser_state(&defaults), controls["constructor"]);
    let rows = controls["duration_controls"].as_array().unwrap();
    assert_eq!(rows.len(), 24);
    for row in rows {
        let ini = cached_laser_sections(&row["sections"]);
        let weapon = WeaponType::from_ini_section("LaserProbe", ini.section("LaserProbe").unwrap());
        assert_eq!(laser_state(&weapon), row["state"], "{}", row["raw"]);
    }
}

#[test]
fn retained_laser_fields_participate_in_configuration_identity() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    let common = RulesLayerStack::new(IniFile::from_str(
        "[LaserProbe]\nIsLaser=junk\nIsHouseColor=junk\nIsBigLaser=junk\n",
    ));
    let mut identities = Vec::new();
    for initial in ["yes", "no"] {
        let first = RulesLayerStack::new(IniFile::from_str(&format!(
            "[BuildingTypes]\n0=Tower\n[Tower]\nPrimary=LaserProbe\n\
             [LaserProbe]\nIsLaser={initial}\nIsHouseColor={initial}\nIsBigLaser={initial}\n",
        )))
        .process()
        .unwrap();
        let (_, trace) = first.into_ini_and_native_type_construction_trace();
        let processed = common
            .process_with_fixed_art_and_registry_state(
                &IniFile::empty(),
                trace.into_registry_state_discarding_events(),
            )
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.weapon("LaserProbe").unwrap().is_laser,
            initial == "yes"
        );
        identities.push((rules.source_ini_hash(), rules.simulation_config_hash()));
    }
    assert_eq!(
        identities[0].0, identities[1].0,
        "same current rules source"
    );
    assert_ne!(
        identities[0].1, identities[1].1,
        "different retained laser admission"
    );
}

/// Phobos `WeaponTypeExt` AttachEffect gates: the constructor's empty
/// lists and false switches, then every key through the production reader.
#[test]
fn attach_effect_gate_keys_read_with_their_defaults() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=Plain\nSecondary=Gated\n\
         [Plain]\nDamage=1\n\
         [Gated]\nDamage=1\nAttachEffect.RequiredTypes=AE1,AE2\n\
         AttachEffect.DisallowedTypes=AE3\n\
         AttachEffect.RequiredGroups=tag\nAttachEffect.DisallowedGroups=bad\n\
         AttachEffect.RequiredMinCounts=2,3\nAttachEffect.RequiredMaxCounts=4\n\
         AttachEffect.DisallowedMinCounts=1\nAttachEffect.DisallowedMaxCounts=5,6\n\
         AttachEffect.CheckOnFirer=yes\nAttachEffect.IgnoreFromSameSource=yes\n\
         AttachEffect.Required.Any=yes\nAttachEffect.Required.Houses=enemies\n\
         AttachEffect.Disallowed.Any=no\nAttachEffect.Disallowed.Houses=allies\n\
         AttachEffect.SameSourceOnly=yes\n\
         AttachEffect.AttachTypes=A1,A2\nAttachEffect.RemoveTypes=R1\n\
         AttachEffect.RemoveGroups=tagged\n\
         AttachEffect.DurationOverrides=5\nAttachEffect.InitialDelays=6\n\
         AttachEffect.CumulativeSourceMaxCount=3\n\
         AttachEffect.CumulativeRefreshAll=yes\n\
         AttachEffect.CumulativeRefreshAll.OnAttach=yes\n\
         AttachEffect.CumulativeRefreshSameSourceOnly=no\n\
         AttachEffect.ReplaceLongerDuration=yes\n\
         AttachEffect.CumulativeRemoveMinCounts=1\n\
         AttachEffect.CumulativeRemoveMaxCounts=2\n\
         [AttachEffectTypes]\n0=AE1\n1=AE2\n2=AE3\n\
         [AE1]\n[AE2]\n[AE3]\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[Gated]\nAttachEffect.RequiredGroups=other\n"),
    );
    let rules = RuleSet::from_rules_layers(&layers).unwrap();
    let plain = rules.weapon("Plain").unwrap();
    assert!(!plain.has_attach_effect_gates());
    assert!(plain.attach_effect_required_types.is_empty());
    assert!(plain.attach_effect_disallowed_types.is_empty());
    assert!(plain.attach_effect_required_groups.is_empty());
    assert!(plain.attach_effect_disallowed_groups.is_empty());
    assert!(plain.attach_effect_required_min_counts.is_empty());
    assert!(plain.attach_effect_required_max_counts.is_empty());
    assert!(plain.attach_effect_disallowed_min_counts.is_empty());
    assert!(plain.attach_effect_disallowed_max_counts.is_empty());
    assert!(!plain.attach_effect_check_on_firer);
    assert!(!plain.attach_effect_ignore_from_same_source);
    // `AEAttachInfoTypeClass`'s `requireAll = !Any` defaults.
    assert!(!plain.attach_effect_required_any);
    assert!(plain.attach_effect_disallowed_any);
    assert_eq!(
        plain.attach_effect_required_houses,
        crate::rules::phobos_shields::AffectedHouse::ALL
    );
    assert_eq!(
        plain.attach_effect_disallowed_houses,
        crate::rules::phobos_shields::AffectedHouse::ALL
    );
    assert!(!plain.attach_effect_same_source_only);
    assert!(plain.attach_effect.is_empty());
    assert_eq!(plain.attach_effect.cumulative_source_max_count, -1);
    assert!(!plain.attach_effect.cumulative_refresh_all);
    assert!(!plain.attach_effect.cumulative_refresh_all_on_attach);
    assert!(plain.attach_effect.cumulative_refresh_same_source_only);
    assert_eq!(plain.attach_effect.replace_longer_duration, None);

    let gated = rules.weapon("Gated").unwrap();
    assert!(gated.has_attach_effect_gates());
    assert_eq!(gated.attach_effect_required_types, vec!["AE1", "AE2"]);
    assert_eq!(gated.attach_effect_disallowed_types, vec!["AE3"]);
    assert_eq!(
        gated.attach_effect_required_groups,
        vec!["other"],
        "the later pass replaces the list"
    );
    assert_eq!(gated.attach_effect_disallowed_groups, vec!["bad"]);
    assert_eq!(gated.attach_effect_required_min_counts, vec![2, 3]);
    assert_eq!(gated.attach_effect_required_max_counts, vec![4]);
    assert_eq!(gated.attach_effect_disallowed_min_counts, vec![1]);
    assert_eq!(gated.attach_effect_disallowed_max_counts, vec![5, 6]);
    assert!(gated.attach_effect_check_on_firer);
    assert!(gated.attach_effect_ignore_from_same_source);
    assert!(gated.attach_effect_required_any);
    assert!(!gated.attach_effect_disallowed_any);
    assert!(
        gated
            .attach_effect_required_houses
            .contains(crate::rules::phobos_shields::AffectedHouse::ENEMIES)
    );
    assert!(
        gated
            .attach_effect_disallowed_houses
            .contains(crate::rules::phobos_shields::AffectedHouse::ALLIES)
    );
    assert!(gated.attach_effect_same_source_only);
    assert_eq!(gated.attach_effect.attach_types, vec!["A1", "A2"]);
    assert_eq!(gated.attach_effect.remove_types, vec!["R1"]);
    assert_eq!(gated.attach_effect.remove_groups, vec!["tagged"]);
    assert_eq!(gated.attach_effect.duration_overrides, vec![5]);
    assert_eq!(gated.attach_effect.initial_delays, vec![6]);
    assert_eq!(gated.attach_effect.cumulative_source_max_count, 3);
    assert!(gated.attach_effect.cumulative_refresh_all);
    assert!(gated.attach_effect.cumulative_refresh_all_on_attach);
    assert!(!gated.attach_effect.cumulative_refresh_same_source_only);
    assert_eq!(gated.attach_effect.replace_longer_duration, Some(true));
    assert_eq!(gated.attach_effect.cumulative_remove_min_counts, vec![1]);
    assert_eq!(gated.attach_effect.cumulative_remove_max_counts, vec![2]);
}

#[test]
fn test_parse_weapon() {
    // Damage, Speed, Range, Projectile and Warhead come from the ordered
    // Rules owner. A nonzero ROT keeps the ballistic postpass off
    // ReadSpeed's value.
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nPrimary=105mm\n\
         [105mm]\nDamage=65\nROF=50\nRange=5.75\nSpeed=40\n\
         Projectile=InvisibleLow\nWarhead=AP\n\
         [InvisibleLow]\nROT=1\n",
    ))
    .unwrap();
    let weapon = rules.weapon("105mm").unwrap();

    assert_eq!(weapon.id, "105mm");
    assert_eq!(weapon.damage, 65);
    assert_eq!(weapon.range_leptons, 1472, "5.75 cells * 256");
    assert_eq!(weapon.rof, 50);
    assert_eq!(weapon.speed, 102);
    assert_eq!(weapon.projectile, Some("InvisibleLow".to_string()));
    assert_eq!(weapon.warhead, Some("AP".to_string()));
}

#[test]
fn test_weapon_defaults() {
    let ini: IniFile = IniFile::from_str("[Empty]\nFixtureOnly=1\n");
    let section: &IniSection = ini.section("Empty").unwrap();
    let weapon: WeaponType = WeaponType::from_ini_section("Empty", section);

    assert_eq!(weapon.damage, 0);
    assert_eq!(weapon.range_leptons, 0);
    assert_eq!(weapon.rof, 0);
    assert_eq!(weapon.projectile, None);
    assert_eq!(weapon.warhead, None);
    // New fields should all default correctly
    assert_eq!(weapon.ambient_damage, 0);
    assert_eq!(weapon.laser_duration, 10);
    assert_eq!(weapon.rad_level, 0);
    assert!(!weapon.is_sonic);
    assert!(!weapon.is_laser);
    assert!(!weapon.is_electric_bolt);
    assert!(!weapon.distributed_weapon_fire);
    assert!(!weapon.disguise_fire_only);
    assert!(weapon.anim.is_empty());
    assert_eq!(weapon.laser_inner_color, [0, 0, 0]);
    assert!(weapon.decloak_to_fire, "native omitted-key default is yes");
}

#[test]
fn assault_anim_keeps_current_on_empty_and_uses_the_native_factory() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=KEEP_MISSING\n1=KEEP_EMPTY\n2=CLEAR\n3=CREATE\n\
         [KEEP_MISSING]\nPrimary=KeepMissing\n[KEEP_EMPTY]\nPrimary=KeepEmpty\n\
         [CLEAR]\nPrimary=Clear\n[CREATE]\nPrimary=Create\n\
         [KeepMissing]\nDamage=1\nAssaultAnim=UCFLASH\n\
         [KeepEmpty]\nDamage=1\nAssaultAnim=UCFLASH\n\
         [Clear]\nDamage=1\nAssaultAnim=UCFLASH\n\
         [Create]\nDamage=1\nAssaultAnim=UCFLASH\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[KEEP_MISSING]\nSecondary=KeepMissing\n\
             [KeepMissing]\nDamage=1\n\
             [KeepEmpty]\nAssaultAnim=\n\
             [Clear]\nAssaultAnim=none\n\
             [Create]\nAssaultAnim=LateAnim\n",
        ),
    );
    let processed = layers.process().unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();

    assert_eq!(
        rules.weapon("KeepMissing").unwrap().assault_anim.as_deref(),
        Some("UCFLASH"),
        "a later missing key retains the current animation"
    );
    assert_eq!(
        rules.weapon("KeepEmpty").unwrap().assault_anim.as_deref(),
        Some("UCFLASH"),
        "an empty ReadString result retains the current animation"
    );
    assert_eq!(rules.weapon("Clear").unwrap().assault_anim, None);
    assert_eq!(
        rules.weapon("Create").unwrap().assault_anim.as_deref(),
        Some("LateAnim"),
        "the native factory allocates an unknown nonempty name"
    );
}

#[test]
fn weapon_fire_flags_keep_read_bool_defaults_across_rules_passes() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=Probe\nSecondary=Defaults\n\
         [Probe]\nDistributedWeaponFire=yes\nDisguiseFireOnly=yes\n\
         [Defaults]\nDamage=1\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[Probe]\nDistributedWeaponFire=on\nDisguiseFireOnly=no\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Probe]\nDisguiseFireOnly=on\n"),
    );

    let rules = RuleSet::from_rules_layers(&layers).unwrap();
    let probe = rules.weapon("Probe").unwrap();
    assert!(
        probe.distributed_weapon_fire,
        "invalid 'on' keeps the current true value"
    );
    assert!(
        !probe.disguise_fire_only,
        "valid no followed by invalid 'on' keeps the current false value"
    );
    let defaults = rules.weapon("Defaults").unwrap();
    assert!(!defaults.distributed_weapon_fire);
    assert!(!defaults.disguise_fire_only);
}

#[test]
fn authored_phobos_gravity_changes_the_rules_digest() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    let digest = |gravity: &str| {
        let processed = RulesLayerStack::new(IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[Projectiles]\n0=SHELL\n[SHELL]\nGravity={gravity}\n"
        )))
        .process()
        .unwrap();
        RuleSet::from_processed_rules(&processed)
            .unwrap()
            .simulation_config_hash()
    };
    assert_ne!(
        digest("6.5"),
        digest("<default>"),
        "a per-projectile Gravity= changes the multiplayer rules identity"
    );
    assert_ne!(
        digest("1e39"),
        digest("<default>"),
        "an authored binary32 infinity is still a distinct configuration"
    );
}

#[test]
fn turret_recoil_suppress_only_applies_while_phobos_plays() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    let read = |general: &str, suppress: &str| {
        let processed = RulesLayerStack::new(IniFile::from_str(&format!(
            "{general}[WeaponTypes]\n0=W\n[W]\nDamage=10\n\
             TurretRecoil.Suppress={suppress}\n\
             [BuildingTypes]\n0=Tower\n[Tower]\nPrimary=W\n"
        )))
        .process()
        .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        let weapon = rules.weapon("W").unwrap();
        (
            rules.phobos(),
            weapon.turret_recoil_suppressed(rules.phobos()),
        )
    };
    // The key alone counts under `Phobos=no`, but only a Phobos game reads it.
    assert_eq!(read("[General]\nPhobos=yes\n", "yes"), (true, true));
    assert_eq!(read("[General]\nPhobos=yes\n", "no"), (true, false));
    assert_eq!(read("[General]\nPhobos=no\n", "yes"), (false, false));
    // A weapon's key alone switches Phobos on, as every Phobos reader's does.
    assert_eq!(read("", "yes"), (true, true));
    assert_eq!(
        WeaponType::from_ini_section("W", IniSection::empty()).turret_recoil_suppressed(true),
        false,
        "the constructor default leaves recoil armed"
    );
}

#[test]
fn phobos_fireonce_charge_turret_and_kick_passengers_keys() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    let rules = |general: &str, weapon: &str| {
        let processed = RulesLayerStack::new(IniFile::from_str(&format!(
            "{general}[WeaponTypes]\n0=W\n[W]\nDamage=10\n{weapon}\
             [BuildingTypes]\n0=Tower\n[Tower]\nPrimary=W\n"
        )))
        .process()
        .unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    };

    let defaults = WeaponType::from_ini_section("W", IniSection::empty());
    assert!(defaults.fire_once_reset_sequence(true));
    assert!(defaults.charge_turret_delays(true).is_empty());
    assert!(defaults.kick_out_passengers(true, true));
    assert!(!defaults.kick_out_passengers(true, false));
    assert!(defaults.kick_out_passengers(false, false));

    let off = rules(
        "[General]\nPhobos=no\n",
        "FireOnce=yes\nFireOnce.ResetSequence=no\nChargeTurret.Delays=10,20\nKickOutPassengers=no\n",
    );
    let weapon = off.weapon("W").unwrap();
    assert!(!off.phobos());
    assert!(weapon.fire_once_reset_sequence(false));
    assert!(weapon.charge_turret_delays(false).is_empty());
    assert!(weapon.kick_out_passengers(false, false));

    let on = rules(
        "[General]\nAircraftWeapon.KickOutPassengers=no\n",
        "FireOnce=yes\nFireOnce.ResetSequence=no\n\
         ChargeTurret.Delays=10, 20, -3\nKickOutPassengers=yes\n",
    );
    let weapon = on.weapon("W").unwrap();
    assert!(on.phobos());
    assert!(!on.general.aircraft_weapon_kick_out_passengers);
    assert!(!weapon.fire_once_reset_sequence(true));
    assert_eq!(weapon.charge_turret_delays(true), [10, 20, -3]);
    assert!(weapon.kick_out_passengers(true, false));

    let inherited = rules(
        "[General]\nAircraftWeapon.KickOutPassengers=no\n",
        "KickOutPassengers=<none>\n",
    );
    assert!(
        !inherited
            .weapon("W")
            .unwrap()
            .kick_out_passengers(true, inherited.general.aircraft_weapon_kick_out_passengers)
    );
    let global_default = rules("", "");
    assert!(global_default.general.aircraft_weapon_kick_out_passengers);
}

#[test]
fn weapon_fireonce_and_kick_passenger_keys_change_the_rules_digest() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    let digest = |general: &str, body: &str| {
        let processed = RulesLayerStack::new(IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n{general}[WeaponTypes]\n0=W\n\
             [W]\nDamage=10\nFireOnce=yes\n{body}\
             [BuildingTypes]\n0=Tower\n[Tower]\nPrimary=W\n"
        )))
        .process()
        .unwrap();
        RuleSet::from_processed_rules(&processed)
            .unwrap()
            .simulation_config_hash()
    };
    let baseline = digest("", "");
    assert_ne!(
        baseline,
        digest("", "FireOnce.ResetSequence=no\n"),
        "disabling the FireOnce sequence reset changes the rules identity"
    );
    // ChargeTurret.Delays is presentation-only and has no config_hash tag;
    // the source-layer text itself is always part of the hash, so this test
    // cannot observe that absence through a changed scenario INI body.
    assert_ne!(
        baseline,
        digest("", "KickOutPassengers=no\n"),
        "a per-weapon passenger policy change enters the rules identity"
    );
    assert_ne!(
        baseline,
        digest("AircraftWeapon.KickOutPassengers=no\n", ""),
        "the aircraft passenger global enters the rules identity"
    );
}

#[test]
fn authored_phobos_target_and_laser_flags_change_the_rules_digest() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    let digest = |body: &str| {
        let processed = RulesLayerStack::new(IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[WeaponTypes]\n0=W\n[W]\nDamage=10\n{body}"
        )))
        .process()
        .unwrap();
        RuleSet::from_processed_rules(&processed)
            .unwrap()
            .simulation_config_hash()
    };
    assert_ne!(
        digest(""),
        digest("CanTarget.DriverKilled=no\n"),
        "a disabled driver-killed target changes the multiplayer rules identity"
    );
    assert_ne!(
        digest(""),
        digest("LaserPositionUpdate=target\n"),
        "a laser position update changes the multiplayer rules identity"
    );
    assert_ne!(
        digest(""),
        digest("LaserPositionUpdate=target\nLaserPositionUpdate.StopOnFirerConvert=yes\n"),
        "the per-weapon stop flag changes the multiplayer rules identity"
    );
}

#[test]
fn skip_weapon_picking_is_derived_from_every_target_filter() {
    let weapon = |body: &str| {
        let ini = IniFile::from_str(&format!("[W]\nDamage=10\n{body}"));
        WeaponType::from_ini_section("W", ini.section("W").unwrap())
    };
    assert!(
        weapon("").skip_weapon_picking(),
        "constructor defaults skip weapon picking"
    );
    assert!(!weapon("CanTarget=units\n").skip_weapon_picking());
    assert!(!weapon("CanTargetHouses=allies\n").skip_weapon_picking());
    assert!(!weapon("CanTarget.MinHealth=.5\n").skip_weapon_picking());
    assert!(!weapon("CanTargetVeterancy=veteran\n").skip_weapon_picking());
    assert!(
        !weapon("AttachEffect.RequiredTypes=AE\n").skip_weapon_picking(),
        "an AttachEffect list is part of the derivation"
    );
    assert!(
        !weapon("CanTarget.DriverKilled=no\n").skip_weapon_picking(),
        "a disabled driver-killed target is part of the derivation"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn weapon_fire_flags_retail_battle_defaults_and_map_overrides() {
    let Some(stock) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for id in ["105mm", "MirageGun", "MirageGunE"] {
        let weapon = stock.rules.weapon(id).expect("stock WeaponType");
        assert!(!weapon.distributed_weapon_fire, "{id}");
        assert!(!weapon.disguise_fire_only, "{id}");
    }

    let patch = IniFile::from_str("[105mm]\nDistributedWeaponFire=yes\nDisguiseFireOnly=yes\n");
    let Some(patched) =
        crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let weapon = patched.rules.weapon("105mm").unwrap();
    assert!(weapon.distributed_weapon_fire);
    assert!(weapon.disguise_fire_only);
}

/// Phobos `Ext/WeaponType/Body.cpp:90-102,131-132` and
/// `Ext/Rules/Body.cpp:281-282`: the electric-bolt keys read through Phobos's
/// readers, carry the constructor defaults when absent, and open the Phobos
/// switch even without `[General] Phobos=yes`.
#[test]
fn phobos_electric_bolt_keys_carry_defaults_and_open_the_switch() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    let defaults = WeaponType::from_ini_section(
        "W",
        IniFile::from_str("[W]\nDamage=10\n").section("W").unwrap(),
    );
    assert_eq!(defaults.phobos_bolt_disable, [false; 3]);
    assert_eq!(defaults.phobos_bolt_arcs, 8);
    assert_eq!(defaults.phobos_bolt_duration, 17);
    assert_eq!(defaults.phobos_bolt_follow_flh, None);
    assert_eq!(defaults.phobos_ebolt_z_adjust, None);
    assert_eq!(
        defaults.phobos_ebolt_z_adjust_clamp_initial_depth_for_building,
        None
    );

    let read = |general: &str, body: &str| {
        let processed = RulesLayerStack::new(IniFile::from_str(&format!(
            "{general}[AudioVisual]\nEBoltZAdjust=7\n\
             EBoltZAdjust.ClampInitialDepthForBuilding=no\n\
             [BuildingTypes]\n0=Tower\n[Tower]\nPrimary=W\n[W]\nDamage=10\n{body}"
        )))
        .process()
        .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        let weapon = rules.weapon("W").unwrap().clone();
        (
            rules.phobos(),
            weapon,
            rules.phobos_visuals.ebolt_z_adjust,
            rules
                .phobos_visuals
                .ebolt_z_adjust_clamp_initial_depth_for_building,
        )
    };

    let body = "IsElectricBolt=yes\nBolt.Disable1=yes\nBolt.Disable3=yes\n\
                Bolt.Arcs=2\nBolt.Duration=5\nBolt.FollowFLH=no\n\
                EBoltZAdjust=3\nEBoltZAdjust.ClampInitialDepthForBuilding=yes\n";
    let (phobos, weapon, global_z, global_clamp) = read("[General]\nPhobos=yes\n", body);
    assert!(phobos);
    assert_eq!(weapon.phobos_bolt_disable, [true, false, true]);
    assert_eq!(weapon.phobos_bolt_arcs, 2);
    assert_eq!(weapon.phobos_bolt_duration, 5);
    assert_eq!(weapon.phobos_bolt_follow_flh, Some(false));
    assert_eq!(weapon.phobos_ebolt_z_adjust, Some(3));
    assert_eq!(
        weapon.phobos_ebolt_z_adjust_clamp_initial_depth_for_building,
        Some(true)
    );
    assert_eq!(global_z, 7);
    assert!(!global_clamp);

    // With `Phobos=no` the switch stays off; the sim and render paths read the
    // key values only while `rules.phobos()` is true.
    let (phobos, weapon, _, _) = read("[General]\nPhobos=no\n", body);
    assert!(!phobos);
    assert_eq!(weapon.phobos_bolt_disable, [true, false, true]);

    // Each key alone opens the Phobos switch.
    let (phobos, weapon, _, _) = read("", "IsElectricBolt=yes\nBolt.Duration=5\n");
    assert!(phobos);
    assert_eq!(weapon.phobos_bolt_duration, 5);
    let audio_only = RulesLayerStack::new(IniFile::from_str("[AudioVisual]\nEBoltZAdjust=7\n"))
        .process()
        .unwrap();
    assert!(RuleSet::from_processed_rules(&audio_only).unwrap().phobos());
}
