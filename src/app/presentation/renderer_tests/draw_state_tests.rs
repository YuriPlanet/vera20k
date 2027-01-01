//! Draw state of records the app captures (moved from
//! `render::draw_state`'s tests, which cannot reach the app).

use crate::app::presentation::frame::ObjectRecord;
use crate::map::entities::EntityCategory;
use crate::render::draw_state::*;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::intern::InternedId;
use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};

fn entity() -> GameEntity {
    GameEntity::new_at_frame_zero_for_test(
        1,
        0,
        0,
        0,
        0,
        InternedId::from_index(0),
        Health::new(100),
        InternedId::from_index(0),
        EntityCategory::Unit,
        0,
        1,
        true,
    )
    .0
}

/// The record of `entity`, an enemy's, captured for a local player whose
/// sensor covers its cell (`TechnoClass::IsSensorVisibleToPlayer`), the
/// observer the capture asks.
fn sensed_by_the_player(
    entity: &GameEntity,
    cloak: Option<crate::sim::cloak_disguise::CloakRuntime>,
) -> ObjectRecord {
    let mut sim = crate::sim::world::Simulation::new();
    *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
    let viewer = sim.interner_mut_for_test().intern("SENSING-PLAYER");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(viewer));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(8, 8);
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
    let cell = |v| crate::util::lepton::lepton_to_cell(v) as u16;
    sim.fog_mut_for_test()
        .increment_sensor_at(viewer, cell(x), cell(y));
    sim.entities_mut_for_test().insert(entity.clone());
    if let Some(cloak) = cloak {
        sim.entities_mut_for_test()
            .set_cloak_for_test(entity.stable_id(), Some(cloak));
    }
    crate::app::presentation::frame::PresentationFrame::of_test(
        &sim,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    )
    .object(entity.stable_id())
    .cloned()
    .expect("the building has a record")
}

/// A fading building's body follows its GetVisualState (`0x004544A0`)
/// while its slot anims draw as at stage zero and fade only through the
/// `+0x178` it writes them (`0x00454E3A..0x00454E70`): at stage 11 an
/// unsensed enemy's body is gone and its anims still draw; at 15 their
/// ramp is 16 unless the player senses the building.
#[test]
fn a_fading_building_hands_its_slot_anims_a_ramp_not_its_visual_state() {
    let mut building = entity();
    building.set_category_for_test(EntityCategory::Structure);
    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    let observer = ObserverDrawContext::default();
    for (stage, sensed, body_visible, ramp) in [
        (11, false, false, 11),
        (15, false, false, 16),
        (15, true, true, 15),
    ] {
        cloak.set_building_stage_for_test(stage);
        let building = if sensed {
            sensed_by_the_player(&building, Some(cloak))
        } else {
            ObjectRecord::of_test_with_cloak(&building, Some(cloak))
        };
        let body = DrawState::for_entity(&building, 0, 3, observer);
        let anims = DrawState::for_building_slot_anims(&building, 0, 3, observer);
        assert_eq!(body.visible, body_visible, "stage {stage} body");
        assert!(anims.visible, "stage {stage} anims");
        assert_eq!(anims.state.fx_params[0], 1.0, "stage {stage} anim material");
        assert_eq!(
            building_slot_anim_ramp(&building, anims.native_visual_state),
            ramp,
            "stage {stage} ramp"
        );
    }
}

#[test]
fn teleport_adapter_uses_distinct_producer_flags() {
    let mut entity = entity();
    entity.install_teleport_state_for_test(Some(TeleportState::for_test(
        TeleportPhase::ChronoDelay,
        1,
        2,
        4,
    )));
    let state = DrawState::for_entity(
        &ObjectRecord::of_test(&entity),
        45,
        3,
        ObserverDrawContext::default(),
    )
    .state;
    assert_eq!(state.fx_flags, FX_WARP);
    assert_eq!(state.fx_params[0], 0.5);
}
