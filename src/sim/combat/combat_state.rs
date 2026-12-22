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

/// TechnoClass vt+0x80, whether an object counts as a vehicle, by its class:
/// a Unit that is not `NonVehicle=` (`0x00746400`, UnitType `+0xE1B`), a
/// building that is a 1x1 `UndeploysInto=` (`0x00457620` → `0x00465D40`,
/// [`ObjectType::is_1x1_with_undeploy`]), an aircraft its vt+0x50 calls low
/// (`0x0041B910`), never an infantryman (`0x004263B0`). `low_flying` is that
/// vt+0x50 in the caller's own map lookup, asked only for an aircraft.
///
/// [`ObjectType::is_1x1_with_undeploy`]: crate::rules::object_type::ObjectType::is_1x1_with_undeploy
pub fn vehicle_like(
    class: crate::map::entities::EntityCategory,
    non_vehicle: bool,
    is_1x1_with_undeploy: bool,
    low_flying: impl FnOnce() -> bool,
) -> bool {
    match class {
        crate::map::entities::EntityCategory::Unit => !non_vehicle,
        crate::map::entities::EntityCategory::Structure => is_1x1_with_undeploy,
        crate::map::entities::EntityCategory::Aircraft => low_flying(),
        crate::map::entities::EntityCategory::Infantry => false,
    }
}
