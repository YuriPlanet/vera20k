//! Phobos `SuperClass_AI_UseWeeds` (`0x6CBD2C`) thresholds.
//!
//! The step is the branch's whole decision: the amount is consumed once, and
//! below it the 15/915-frame timer values only stage the building animation.

use super::weed_charge_step;

#[test]
fn enough_weeds_consume_one_charge_and_are_ready() {
    let step = weed_charge_step(56, 56, 0.9, false);
    assert!(step.ready);
    assert!(step.consumed);
    assert_eq!(step.timer_left, 0);

    // Exactly one charge's worth; the excess stays in the store for the next.
    let step = weed_charge_step(200, 56, 0.9, false);
    assert!(step.consumed);
}

#[test]
fn the_readiness_animation_threshold_stages_the_timer() {
    // 50.4 of 56: just below 90% keeps the "not ready" 915.
    let step = weed_charge_step(50, 56, 0.9, false);
    assert!(!step.ready);
    assert!(!step.consumed);
    assert_eq!(step.timer_left, 915);

    // 51 of 56 is at or above 90%.
    let step = weed_charge_step(51, 56, 0.9, false);
    assert!(!step.ready);
    assert_eq!(step.timer_left, 15);
}

#[test]
fn a_ready_super_consumes_nothing() {
    let step = weed_charge_step(1000, 56, 0.9, true);
    assert!(step.ready);
    assert!(!step.consumed);
}

#[test]
fn a_zero_amount_never_charges() {
    let step = weed_charge_step(1000, 0, 0.9, false);
    assert!(!step.ready);
    assert!(!step.consumed);
    assert_eq!(step.timer_left, 915);
}
