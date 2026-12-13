//! Team-script tests moved from `sim/movement/foot_path.rs`.

use crate::sim::components::DriveCoord;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::FrameEffects;

/// A computer team member's failed search first leaves its team
/// (Remove_Member `0x6EA870`, its idle included, `0x004D40DA..0x004D4134`),
/// then takes the null setter, Area Guard and its House's post (`0x004D413A`
/// on): the idle never sees the post's NavCom, so Area Guard stays queued.
#[test]
fn a_failed_team_member_leaves_its_team_before_its_post() {
    let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    );
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.intern("Americans");
    let mut house = HouseState::new(owner, 0, None, false, 0, 10);
    house.set_base_center_for_test(Some((16, 16)));
    sim.houses_mut_for_test().register(house);
    let id = sim
        .spawn_object("MTNK", "Americans", 13, 15, 0, &rules)
        .unwrap();
    sim.entities_mut_for_test()
        .mission_mut_for_test(id)
        .unwrap()
        .apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Move),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
    crate::sim::team_script_vm::join_team_for_test(&mut sim, &[id], false, false);
    sim.finish_find_path_failure_for_test(
        id,
        DriveCoord::cell(28, 28, 0),
        &rules,
        &mut FrameEffects::default(),
    )
    .unwrap();
    assert!(sim.team_script_vm().team_for_member(id).is_none());
    let (e, e_hot) = sim.entities().get_with_hot(id).unwrap();
    assert!(e.navigation.nav_com().is_some(), "sent to its post");
    assert_eq!(
        e_hot.mission().queued().known(),
        Some(MissionType::AreaGuard)
    );
}
