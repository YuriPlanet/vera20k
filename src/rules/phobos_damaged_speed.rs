//! Phobos `DamagedSpeed`: the Drive/Ship speed multiplier while a techno is
//! at or below `[AudioVisual] ConditionYellow`.
//!
//! Phobos stores a global `Valueable<double>` on `RulesExt` and a
//! `Nullable<double>` on each UnitType's extension. The hook at Drive
//! `0x004B3DF0` / Ship `0x006A343F` reads the type value and falls back to the
//! global one, then multiplies the native result. The documented maximum is
//! 1.0: a larger value must not make a damaged mover faster, so the shared
//! reader clamps the upper end. A non-finite value falls back to the stock
//! 0.75 rather than entering the x87 chain.

use crate::util::native_x87::NativeF64Bits;

/// `RulesExt::DamagedSpeed`'s constructor value and the stock Drive/Ship
/// damaged-mover multiplier.
pub const DEFAULT_DAMAGED_SPEED: NativeF64Bits = NativeF64Bits::from_bits(0x3fe8_0000_0000_0000);

/// Read one `DamagedSpeed` value with Phobos's documented upper bound.
///
/// The clamp is deliberately only an upper bound: Phobos does not reject a
/// value below zero. NaN and infinities are not valid multipliers and keep the
/// stock value instead of reaching the deterministic x87 path.
pub fn clamp_damaged_speed(value: f64) -> NativeF64Bits {
    if !value.is_finite() {
        return DEFAULT_DAMAGED_SPEED;
    }
    NativeF64Bits::from_bits(if value > 1.0 { 1.0 } else { value }.to_bits())
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    fn bits(value: f64) -> u64 {
        NativeF64Bits::from_bits(value.to_bits()).bits()
    }

    /// Phobos `Parser<double>` scans through binary32 before widening, so an
    /// authored `0.4` is `f64::from(0.4_f32)`, not the binary64 literal.
    fn phobos_bits(value: f32) -> u64 {
        f64::from(value).to_bits()
    }

    fn rules(body: &str) -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[AudioVisual]\nConditionYellow=50%\n[VehicleTypes]\n0=MTNK\n\
             [MTNK]\nSpeed=6\nStrength=100\n{body}"
        )))
        .unwrap()
    }

    #[test]
    fn stock_and_below_one_values_keep_their_bits() {
        assert_eq!(clamp_damaged_speed(0.75), DEFAULT_DAMAGED_SPEED);
        assert_eq!(clamp_damaged_speed(0.5).bits(), bits(0.5));
        assert_eq!(clamp_damaged_speed(0.0), NativeF64Bits::POSITIVE_ZERO);
    }

    #[test]
    fn values_above_one_clamp_to_full_speed() {
        assert_eq!(clamp_damaged_speed(1.5), NativeF64Bits::ONE);
        assert_eq!(clamp_damaged_speed(2.0), NativeF64Bits::ONE);
    }

    #[test]
    fn non_finite_values_keep_the_stock_multiplier() {
        assert_eq!(clamp_damaged_speed(f64::NAN), DEFAULT_DAMAGED_SPEED);
        assert_eq!(clamp_damaged_speed(f64::INFINITY), DEFAULT_DAMAGED_SPEED);
        assert_eq!(
            clamp_damaged_speed(f64::NEG_INFINITY),
            DEFAULT_DAMAGED_SPEED
        );
    }

    #[test]
    fn the_type_key_overrides_the_global_key() {
        let rules = rules("[General]\nDamagedSpeed=0.6\n[MTNK]\nDamagedSpeed=0.4\n");
        assert_eq!(
            rules
                .damaged_speed_for(rules.object("MTNK").unwrap())
                .bits(),
            phobos_bits(0.4)
        );
    }

    #[test]
    fn an_unset_type_key_inherits_the_global_key() {
        let rules = rules("[General]\nDamagedSpeed=0.6\n");
        assert_eq!(
            rules
                .damaged_speed_for(rules.object("MTNK").unwrap())
                .bits(),
            phobos_bits(0.6)
        );
    }

    #[test]
    fn a_map_layer_can_set_the_type_value() {
        let mut stack = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=6\nStrength=100\n",
        ));
        stack.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[MTNK]\nDamagedSpeed=0.3\n"),
        );
        let processed = stack.process().unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules
                .damaged_speed_for(rules.object("MTNK").unwrap())
                .bits(),
            phobos_bits(0.3)
        );
    }

    #[test]
    fn a_type_key_alone_turns_phobos_on() {
        let rules = rules("[MTNK]\nDamagedSpeed=0.4\n");
        assert!(rules.phobos());
        assert_eq!(
            rules
                .damaged_speed_for(rules.object("MTNK").unwrap())
                .bits(),
            phobos_bits(0.4)
        );
    }

    #[test]
    fn a_non_unit_type_key_is_not_a_phobos_input() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[AudioVisual]\nConditionYellow=50%\n\
             [InfantryTypes]\n0=E1\n\
             [E1]\nSpeed=4\nStrength=50\nDamagedSpeed=0.2\n",
        ))
        .unwrap();
        assert!(!rules.phobos());
        assert_eq!(
            rules.damaged_speed_for(rules.object("E1").unwrap()),
            DEFAULT_DAMAGED_SPEED
        );
    }

    #[test]
    fn a_map_layer_can_set_the_global_value() {
        let mut stack = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=6\nStrength=100\n",
        ));
        stack.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[General]\nDamagedSpeed=0.55\n"),
        );
        let processed = stack.process().unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules
                .damaged_speed_for(rules.object("MTNK").unwrap())
                .bits(),
            phobos_bits(0.55)
        );
    }

    #[test]
    fn a_value_above_one_cannot_accelerate_a_damaged_mover() {
        let rules = rules("[General]\nDamagedSpeed=1.5\n");
        assert_eq!(
            rules.damaged_speed_for(rules.object("MTNK").unwrap()),
            NativeF64Bits::ONE
        );
    }

    #[test]
    fn phobos_off_keeps_the_stock_multiplier() {
        let rules = rules("[General]\nPhobos=no\nDamagedSpeed=0.4\n");
        assert_eq!(
            rules.damaged_speed_for(rules.object("MTNK").unwrap()),
            DEFAULT_DAMAGED_SPEED
        );
    }
}
