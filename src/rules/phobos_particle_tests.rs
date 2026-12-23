//! Phobos particle keys: `[ParticleSystemType] AdjustTargetCoordsOnRotation=`
//! and `[ParticleType] Gas.MaxDriftSpeed=`.
//!
//! Phobos hooks `ParticleSystemClass::AI_Fire @ 0x0062FA41` and
//! `ParticleClass::Gas_AI_DriftSpeed @ 0x0062BE30`. Both keys retain the stock
//! answer when absent, and either key alone selects Phobos for the game.

use crate::rules::ini_parser::IniFile;
use crate::rules::particle_system_type::ParticleSystemTypeId;
use crate::rules::particle_type::ParticleTypeId;
use crate::rules::ruleset::RuleSet;

fn rules(general: &str, gas_key: &str, rotation_key: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[General]\n{general}\
         [Particles]\n0=GasCloud\n\
         [ParticleSystems]\n0=FireStreamSys\n\
         [GasCloud]\nBehavesLike=Gas\nMaxEC=64\n{gas_key}\
         [FireStreamSys]\nBehavesLike=Fire\nHoldsWhat=GasCloud\n\
         SpawnFrames=5\nLifetime=-1\n{rotation_key}"
    ));
    RuleSet::from_ini(&ini).expect("particle rules")
}

fn ids(rules: &RuleSet) -> (ParticleTypeId, ParticleSystemTypeId) {
    (
        rules.p_type_id_by_name("GasCloud").expect("GasCloud"),
        rules
            .ps_type_id_by_name("FireStreamSys")
            .expect("FireStreamSys"),
    )
}

#[test]
fn defaults_keep_stock_behaviour_and_mark_no_phobos_key() {
    let rules = rules("", "", "");
    assert!(!rules.phobos(), "no key means no Phobos input");
    let (gas, fire) = ids(&rules);
    assert_eq!(rules.particle_type(gas).gas_max_drift_speed, 2);
    assert!(
        rules
            .particle_system_type(fire)
            .adjust_target_coords_on_rotation
    );
    assert_eq!(rules.particle_gas_max_drift_speed(gas), 2);
    assert!(rules.particle_system_adjust_target_coords_on_rotation(fire));
}

#[test]
fn either_key_selects_phobos_and_is_read_from_its_own_section() {
    let gas_only = rules("", "Gas.MaxDriftSpeed=7\n", "");
    assert!(
        gas_only.phobos(),
        "Gas.MaxDriftSpeed alone must select the extension"
    );
    let (gas, fire) = ids(&gas_only);
    assert_eq!(gas_only.particle_gas_max_drift_speed(gas), 7);
    assert!(gas_only.particle_system_adjust_target_coords_on_rotation(fire));

    let rotation_only = rules("", "", "AdjustTargetCoordsOnRotation=no\n");
    assert!(
        rotation_only.phobos(),
        "AdjustTargetCoordsOnRotation alone must select the extension"
    );
    let (gas, fire) = ids(&rotation_only);
    assert_eq!(rotation_only.particle_gas_max_drift_speed(gas), 2);
    assert!(!rotation_only.particle_system_adjust_target_coords_on_rotation(fire));

    let both = rules(
        "",
        "Gas.MaxDriftSpeed=7\n",
        "AdjustTargetCoordsOnRotation=no\n",
    );
    assert!(both.phobos());
    let (gas, fire) = ids(&both);
    assert_eq!(both.particle_gas_max_drift_speed(gas), 7);
    assert!(!both.particle_system_adjust_target_coords_on_rotation(fire));
}

#[test]
fn explicit_general_phobos_no_keeps_the_stock_answers() {
    let rules = rules(
        "Phobos=no\n",
        "Gas.MaxDriftSpeed=7\n",
        "AdjustTargetCoordsOnRotation=no\n",
    );
    assert!(!rules.phobos());
    let (gas, fire) = ids(&rules);
    assert_eq!(rules.particle_gas_max_drift_speed(gas), 2);
    assert!(rules.particle_system_adjust_target_coords_on_rotation(fire));
}
