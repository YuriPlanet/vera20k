//! Ported scenarios from ra2-mono's SuperweaponTargetPreflightTests.cs,
//! contributed under VERA's GPLv3 from the author's earlier ra2-mono work.

use super::*;

fn input(requirements: &TargetRequirements) -> TargetPreflightInput<'_> {
    TargetPreflightInput {
        target_cell: Some((10, 10)),
        requires_target_cell: false,
        requirements,
        contents: &[],
        target_in_bounds: true,
        terrain_is_water: Some(false),
        fire_into_shroud: true,
        shrouded: None,
        range: (-1.0, -1.0),
        requires_launch_site: false,
        launch_sites: &[],
    }
}

fn requirements(target: TargetMask, house: HouseMask) -> TargetRequirements {
    TargetRequirements { target, house }
}

#[test]
fn mono_house_requirement_alone_does_not_reject_empty_cell() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let requirements = requirements(TargetMask::NONE, HouseMask::ENEMIES);
    assert!(evaluate_target(&input(&requirements)).is_ok());
}
