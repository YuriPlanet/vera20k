//! State that `combat` owns.

/// `TechnoExt::IsHealthInThreshold` (`Ext/Techno/Body.cpp:752..759`): the
/// interval `(above, below]`, `above` inclusive at non-positive health; a
/// non-positive-health, zero-strength object matches unconditionally. A
/// positive health over a zero strength is the native `inf` and misses every
/// finite bound.
pub fn health_in_threshold(health: i32, strength: i32, above: f64, below: f64) -> bool {
    if health <= 0 && strength == 0 {
        return true;
    }
    let ratio = f64::from(health) / f64::from(strength);
    (if ratio > 0.0 {
        ratio > above
    } else {
        ratio >= above
    }) && ratio <= below
}
