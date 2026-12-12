//! Phobos crush tilt and slowdown keys (`UnitTypeExt` fields and their
//! `[General]` defaults).

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;

fn rules_with(general: &str, tank_key: &str, ship_key: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(&format!(
        "[General]\n{general}\
         [VehicleTypes]\n0=TANK\n1=SHIP\n\
         [TANK]\nStrength=200\n{tank_key}\n\
         [SHIP]\nStrength=200\n{ship_key}\n"
    )))
    .process()
    .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

fn object<'a>(rules: &'a RuleSet, id: &str) -> &'a crate::rules::object_type::ObjectType {
    rules.object(id).unwrap()
}

#[test]
fn without_the_keys_the_stock_answers_are_kept() {
    let rules = rules_with("", "", "");
    assert!(!rules.phobos());
    let tank = object(&rules, "TANK");
    assert_eq!(
        tank.tilts_when_crushes_vehicles(&rules),
        tank.tilts_when_crushes
    );
    assert_eq!(
        tank.tilts_when_crushes_overlays(&rules),
        tank.tilts_when_crushes
    );
    assert_eq!(
        tank.crush_forward_tilt_per_frame(&rules, false, false)
            .to_bits(),
        0xbd4c_cccd
    );
    assert_eq!(
        tank.crush_forward_tilt_per_frame(&rules, true, true)
            .to_bits(),
        0xbca3_d70a
    );
    assert_eq!(
        tank.crush_overlay_extra_forward_tilt(&rules).to_bits(),
        0x3ca3_d70a
    );
    assert_eq!(tank.crush_slowdown_multiplier(&rules), 0.2);
    assert!(!tank.skip_crush_slowdown(&rules));

    let off = rules_with(
        "Phobos=no\nCrushSlowdownMultiplier=0.5\n",
        "TiltsWhenCrushes.Vehicles=no\nCrushForwardTiltPerFrame=-0.3\n",
        "",
    );
    assert!(!off.phobos(), "[General] Phobos=no wins over the keys");
    assert!(object(&off, "TANK").tilts_when_crushes_vehicles(&off));
    assert_eq!(
        object(&off, "TANK")
            .crush_forward_tilt_per_frame(&off, false, false)
            .to_bits(),
        0xbd4c_cccd
    );
    assert_eq!(object(&off, "TANK").crush_slowdown_multiplier(&off), 0.2);
}

#[test]
fn type_keys_override_the_stock_tilt_byte_and_turn_phobos_on() {
    let rules = rules_with(
        "",
        "TiltsWhenCrushes=no\nTiltsWhenCrushes.Vehicles=yes\nTiltsWhenCrushes.Overlays=yes\n",
        "TiltsWhenCrushes=yes\nTiltsWhenCrushes.Vehicles=no\nTiltsWhenCrushes.Overlays=no\n",
    );
    assert!(rules.phobos(), "a per-type key alone turns Phobos on");
    assert!(object(&rules, "TANK").tilts_when_crushes_vehicles(&rules));
    assert!(object(&rules, "TANK").tilts_when_crushes_overlays(&rules));
    assert!(!object(&rules, "SHIP").tilts_when_crushes_vehicles(&rules));
    assert!(!object(&rules, "SHIP").tilts_when_crushes_overlays(&rules));
}

#[test]
fn tilt_rates_and_the_overlay_extra_come_from_the_type() {
    let rules = rules_with(
        "",
        "CrushForwardTiltPerFrame=-0.3\nCrushOverlayExtraForwardTilt=0.05\n",
        "",
    );
    assert!(rules.phobos());
    let tank = object(&rules, "TANK");
    let rate = tank.crush_forward_tilt_per_frame(&rules, false, false);
    assert!((rate + 0.3).abs() < 1e-6, "{rate}");
    let ship_overlay = tank.crush_forward_tilt_per_frame(&rules, true, true);
    assert!(
        (ship_overlay + 0.3).abs() < 1e-6,
        "the type rate replaces -0.02"
    );
    let extra = tank.crush_overlay_extra_forward_tilt(&rules);
    assert!((extra - 0.05).abs() < 1e-6, "{extra}");
}

#[test]
fn the_global_slowdown_keys_are_inherited_and_a_type_overrides_them() {
    let rules = rules_with(
        "CrushSlowdownMultiplier=0.6\nSkipCrushSlowdown=yes\n",
        "CrushSlowdownMultiplier=0.4\nSkipCrushSlowdown=no\n",
        "",
    );
    assert!(rules.phobos());
    assert!((object(&rules, "TANK").crush_slowdown_multiplier(&rules) - 0.4).abs() < 1e-6);
    assert!(!object(&rules, "TANK").skip_crush_slowdown(&rules));
    assert!((object(&rules, "SHIP").crush_slowdown_multiplier(&rules) - 0.6).abs() < 1e-6);
    assert!(object(&rules, "SHIP").skip_crush_slowdown(&rules));
}

#[test]
fn the_keys_enter_the_simulation_config_hash() {
    let base = rules_with("Phobos=yes\n", "", "");
    assert!(base.phobos());
    let before = base.simulation_config_hash();

    let mut global = base.clone();
    global.general.crush_slowdown_multiplier = Some(0.5);
    assert_ne!(
        before,
        global.simulation_config_hash(),
        "the global slowdown value is part of the digest"
    );

    let mut own = base.clone();
    let tank = own
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("TANK"))
        .unwrap();
    tank.phobos_crush_forward_tilt_per_frame = Some(-0.2);
    assert_ne!(
        before,
        own.simulation_config_hash(),
        "a type tilt rate is part of the digest"
    );
}
