//! Local House display identity for the browser match-ended report.
//!
//! Kept outside the wasm-only lifecycle module so its repeated-House
//! regression test also runs on desktop test builds.

pub(crate) fn browser_local_house<'a>(
    sim: Option<&'a crate::sim::world::Simulation>,
) -> Option<&'a str> {
    sim.and_then(|sim| {
        sim.session()
            .current_house()
            .map(|owner| sim.house_display_name(owner))
    })
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::browser_local_house;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn browser_local_house_uses_the_stored_name_for_repeated_houses() {
        let mut sim = Simulation::with_seed(37);
        let first = sim.intern("GDI");
        let duplicate = sim.intern("\0HOUSE:1:GDI");
        sim.houses_mut_for_test()
            .register(HouseState::new(first, 0, None, true, 1000, 10));
        let mut second = HouseState::new(duplicate, 0, None, false, 1000, 10);
        second.initialize_scenario_name("GDI");
        sim.houses_mut_for_test().register(second);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(duplicate));

        assert_eq!(sim.interner().resolve(duplicate), "\0HOUSE:1:GDI");
        assert_eq!(browser_local_house(Some(&sim)), Some("GDI"));
    }
}