//! AP-015: shared local direct-fire judgment. This layer consumes observed
//! native capability estimates; it cannot select a strategic objective,
//! mutate a task, read hidden state or admit a command. Unknown effects are
//! not weak guns. A time-to-kill estimate is never a safety authorization.

use crate::rules::combat_capability::FireEstimate;

const SLOW_TICKS: u64 = 1800;
const REPLACEMENT_TICKS: u64 = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Assessment { Ineligible, Unresolved, NoOutput, Slow, Effective }

pub(crate) fn assess(legal: bool, fire: FireEstimate, hp: i32) -> Assessment {
    if !legal { return Assessment::Ineligible; }
    if fire.uncertain || hp <= 0 { return Assessment::Unresolved; }
    match fire.finish_ticks(hp) {
        None => Assessment::NoOutput,
        Some(t) if t > SLOW_TICKS && fire.shots_to_finish(hp) != 1 => Assessment::Slow,
        Some(_) => Assessment::Effective,
    }
}

/// Positive, modeled direct output. These are upper-envelope estimates from
/// the existing live capability query, not a simulation of selected shots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DirectShot {
    finish: u64,
    rate: u64,
    volleys: u32,
}
impl DirectShot {
    pub(crate) fn from_estimate(fire: FireEstimate, hp: i32) -> Option<Self> {
        if fire.volley_milli == 0 { return None; }
        Some(Self { finish: fire.finish_ticks(hp)?, rate: fire.output90_milli,
            volleys: fire.shots_to_finish(hp) })
    }
    pub(crate) fn slow(self) -> bool { self.finish > SLOW_TICKS && self.volleys > 1 }
    /// Strong hysteresis: an ordinary already-ready contact can displace a
    /// weak shot, but neither a merely different target nor another weak shot
    /// is a reason to retask. Caller owns native readiness and priority gates.
    pub(crate) fn decisively_improves(self, old: Self) -> bool {
        old.slow() && self.finish <= REPLACEMENT_TICKS
            && self.rate >= old.rate.saturating_mul(2)
            && old.finish >= self.finish.saturating_mul(3)
    }
}

/// Existing pronounced losing-exchange policy, now shared at the execution
/// layer. Its caller still owns actual HP, compatible live output and support.
pub(crate) fn losing_direct_trade(our_dps: i64, their_dps: i64,
    our_hp: i32, their_hp: i32, our_reach: i32, their_reach: i32) -> bool {
    if their_dps <= 0 || our_hp <= 0 || their_hp <= 0 { return false; }
    if our_reach >= their_reach.saturating_add(3) { return false; }
    if our_dps <= 0 { return true; }
    i128::from(their_hp)*i128::from(their_dps)*10
        >= i128::from(our_hp)*i128::from(our_dps)*18
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    fn fire(volley: u64, rate: u64) -> FireEstimate {
        FireEstimate { volley_milli: volley, output90_milli: rate, ..Default::default() }
    }
    fn shot(volley: u64, rate: u64, hp: i32) -> DirectShot {
        DirectShot::from_estimate(fire(volley, rate), hp).expect("direct fire")
    }
    #[test]
    fn ap015_strong_ready_contact_can_replace_only_a_weak_direct_shot() {
        let weak = shot(1_000, 3_000, 500);
        let soft = shot(100_000, 150_000, 125);
        assert!(weak.slow());
        assert!(soft.decisively_improves(weak));
        assert!(!weak.decisively_improves(soft));
        assert!(!soft.decisively_improves(soft));
        assert!(!shot(2_000, 3_000, 10).decisively_improves(weak));
        assert!(!shot(10_000, 15_000, 150).decisively_improves(weak));
    }
    #[test]
    fn ap015_a_large_slow_volley_and_unknown_special_effects_are_preserved() {
        let one = fire(500_000, 1_000);
        assert_eq!(assess(true, one, 500), Assessment::Effective);
        assert!(!shot(500_000, 1_000, 500).slow());
        let special = FireEstimate { uncertain: true, ..fire(1000, 1000) };
        assert_eq!(assess(true, special, 500), Assessment::Unresolved);
        assert!(DirectShot::from_estimate(special, 500).is_none());
        assert!(DirectShot::from_estimate(fire(0, 0), 500).is_none());
        assert!(DirectShot::from_estimate(one, 0).is_none());
    }
    #[test]
    fn ap015_slow_rank_has_a_strict_threshold_and_keeps_native_ineligibility() {
        let exact = fire(1000, 5000);
        assert_eq!(assess(true, exact, 100), Assessment::Effective);
        assert_eq!(assess(true, exact, 101), Assessment::Slow);
        assert_eq!(assess(false, exact, 101), Assessment::Ineligible);
        assert_eq!(assess(true, FireEstimate::default(), 101), Assessment::NoOutput);
    }
    #[test]
    fn ap015_shared_exchange_keeps_standoff_and_equal_trade_exceptions() {
        assert!(losing_direct_trade(12, 50, 200, 400, 5, 5));
        assert!(!losing_direct_trade(12, 50, 200, 400, 12, 5));
        assert!(!losing_direct_trade(100, 100, 200, 200, 5, 5));
        assert!(!losing_direct_trade(0, 0, 200, 400, 5, 5));
    }
    #[test]
    fn ap015_rules_armor_output_drives_the_replacement_not_type_names() {
        use crate::rules::combat_capability::{WeaponMatch, weapon_match};
        use crate::rules::ruleset::RuleSet;
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=ALPHA\n1=BRAVO\n[VehicleTypes]\n0=CHARLIE\n[ALPHA]\nStrength=100\nSpeed=4\nPrimary=Beam\n[BRAVO]\nStrength=100\nArmor=none\n[CHARLIE]\nStrength=500\nArmor=heavy\n[Beam]\nDamage=100\nROF=30\nRange=8\nWarhead=Hit\nProjectile=Ground\n[Ground]\nAG=yes\nAA=no\nInviso=yes\n[Hit]\nVerses=100%,100%,100%,1%,1%,1%,1%,1%,1%,1%,1%\n"
        )).expect("rules fixture");
        let weapon = rules.weapon("Beam").expect("weapon");
        let estimate = |target: &str| {
            let victim = rules.object(target).expect("target");
            let answer = weapon_match(&rules, weapon, victim, false);
            assert!(matches!(answer, WeaponMatch::Direct(_)));
            let mut result = FireEstimate::default();
            result.add(answer);
            DirectShot::from_estimate(result, victim.strength).expect("direct shot")
        };
        assert!(estimate("BRAVO").decisively_improves(estimate("CHARLIE")));
    }
}
