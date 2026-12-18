//! Tunnel locomotor regressions through the Unit setter (`0x00741970`) and
//! Process (`0x00728E30`), on a mod-style type: no retail type selects the
//! class.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::{LocomotorState, MovementLayer};
use crate::sim::movement::tunnel_movement::{TUNNEL_DEPTH_Z, TunnelState};
use crate::sim::world::{FrameEffects, Simulation};

const DIGGER: u64 = 1;

fn fixture() -> (Simulation, RuleSet) {
    fixture_with("", "")
}

fn fixture_with(general_extra: &str, type_extra: &str) -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nTunnelSpeed=1\n{general_extra}\n[AudioVisual]\nDigSound=DigSnd\n\
         [VehicleTypes]\n0=DIGR\n[DIGR]\nStrength=300\nSpeed=6\nROT=8\n\
         MovementZone=Normal\nLocomotor={{4A582743-9839-11D1-B709-00A024DDAFD1}}\n\
         {type_extra}\n"
    )))
    .expect("Tunnel fixture rules");
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    let type_id = sim.interner.intern("DIGR");
    let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
        DIGGER,
        10,
        10,
        0,
        0,
        owner,
        Health::new(300),
        type_id,
        EntityCategory::Unit,
        0,
        5,
        true,
    );
    entity.locomotor = Some(LocomotorState::from_object_type(
        rules.object("DIGR").expect("DIGR type"),
        0,
    ));
    sim.substrate.entities.insert_pair((entity, hot));
    sim.substrate
        .entities
        .status_mut_for_test(DIGGER)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    (sim, rules)
}

fn order(sim: &mut Simulation, rules: &RuleSet, cell: (u16, u16)) {
    sim.set_unit_destination(
        DIGGER,
        NavTargetRef::cell(cell.0, cell.1),
        rules,
        true,
        &mut FrameEffects::default(),
    );
}

fn tunnel_state(sim: &Simulation) -> Option<TunnelState> {
    sim.substrate
        .entities
        .get(DIGGER)?
        .locomotor
        .as_ref()?
        .tunnel_runtime()
        .map(|r| r.state())
}

/// A trip of 12 or more cells keeps the Tunnel (`0x00746000`): the digger
/// turns and digs in, leaves its cell list at Z -256, travels below the
/// cells, and surfaces on the destination, back in its cell.
#[test]
fn long_trip_digs_travels_underground_and_surfaces() {
    let (mut sim, rules) = fixture();
    order(&mut sim, &rules, (30, 10));
    assert_eq!(tunnel_state(&sim), Some(TunnelState::PreDigIn));

    let mut underground_frames = 0;
    for frame in 1..3000 {
        sim.session.set_binary_frame_for_test(frame);
        sim.process_tunnel_locomotor(DIGGER, &rules, None, &mut FrameEffects::default());
        let (entity, status) = sim.substrate.entities.get_with_status(DIGGER).unwrap();
        if entity.movement_layer_or_ground() == MovementLayer::Underground {
            underground_frames += 1;
            let location = super::ground_pose::object_location(
                entity,
                status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            );
            assert_eq!(location.z, TUNNEL_DEPTH_Z);
            assert!(!status.cell_marked(), "underground leaves the cell");
            assert_eq!(
                crate::sim::world::entity_layer(
                    entity,
                    status,
                    sim.map.resolved_terrain.as_ref(),
                    None
                ),
                crate::sim::world::display_layers::DisplayLayer::UNDERGROUND
            );
        }
        if tunnel_state(&sim) == Some(TunnelState::Idle) {
            break;
        }
    }
    assert!(underground_frames > 0, "the trip ran below the cells");
    assert_eq!(tunnel_state(&sim), Some(TunnelState::Idle));
    let (entity, status) = sim.substrate.entities.get_with_status(DIGGER).unwrap();
    let location = super::ground_pose::object_location(
        entity,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    assert_eq!((location.x / 256, location.y / 256), (30, 10));
    assert_eq!(
        super::air_movement::current_fly_height(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref()
        ),
        0
    );
    assert!(status.cell_marked());
}

/// A destination that stops allowing burrowing while the digger travels:
/// ProcessDigging's own cell refuses it (Tunnel Can_Enter_Cell `0x0072A090`),
/// and its nearby-cell search keeps only burrowable cells (FNPC `0x0056DE5F`),
/// so it surfaces next to the destination instead of re-targeting it.
#[test]
fn blocked_destination_surfaces_on_a_burrowable_neighbour() {
    let (mut sim, rules) = fixture();
    order(&mut sim, &rules, (30, 10));
    let mut frame = 0;
    while tunnel_state(&sim) != Some(TunnelState::Digging) {
        frame += 1;
        sim.session.set_binary_frame_for_test(frame);
        sim.process_tunnel_locomotor(DIGGER, &rules, None, &mut FrameEffects::default());
        assert!(frame < 500, "the digger reaches its underground state");
    }
    // A slope refuses burrowing (CellClass `0x00486FF0`).
    sim.map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(30, 10)
        .unwrap()
        .slope_type = 1;
    while tunnel_state(&sim) != Some(TunnelState::Idle) {
        frame += 1;
        sim.session.set_binary_frame_for_test(frame);
        sim.process_tunnel_locomotor(DIGGER, &rules, None, &mut FrameEffects::default());
        assert!(frame < 3000, "the digger surfaces");
    }
    let (entity, status) = sim.substrate.entities.get_with_status(DIGGER).unwrap();
    let location = super::ground_pose::object_location(
        entity,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    let cell = (location.x / 256, location.y / 256);
    assert_ne!(cell, (30, 10));
    assert!(
        (cell.0 - 30).abs() <= 1 && (cell.1 - 10).abs() <= 1,
        "{cell:?}"
    );
}

/// A move order reaches the Unit setter through the class-setter dispatcher
/// (vt+0x480 = `UnitClass::Assign_Destination @ 0x00741970`), so a Tunnel
/// Unit starts digging instead of keeping a NavCom nothing drives toward.
#[test]
fn dispatched_order_reaches_the_unit_setter() {
    let (mut sim, rules) = fixture();
    sim.assign_destination_represented(
        DIGGER,
        Some(NavTargetRef::cell(30, 10)),
        &rules,
        &mut FrameEffects::default(),
    )
    .expect("dispatched destination");
    assert_eq!(tunnel_state(&sim), Some(TunnelState::PreDigIn));
}

/// A short trip with a cheap ground route drives: the Unit setter's Tunnel
/// arm (`0x007427C0..0x00742C14`) puts a Drive over the Tunnel.
#[test]
fn short_trip_drives_over_the_tunnel() {
    let (mut sim, rules) = fixture();
    order(&mut sim, &rules, (13, 10));
    let locomotor = sim
        .substrate
        .entities
        .get(DIGGER)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap();
    assert_eq!(locomotor.active_kind(), LocomotorKind::Drive);
    assert_eq!(locomotor.effective_kind(), LocomotorKind::Tunnel);
}

/// While it travels underground the digger answers the underground layer,
/// Ripple to the screen and Hidden to a sensor query
/// (`0x007291D0`), and its weapons answer FIRE_MOVING (`0x0072A1C0`)
/// from the first dig-in step.
#[test]
fn underground_digger_is_ripple_on_screen_and_hidden_to_sensors() {
    let (mut sim, rules) = fixture();
    order(&mut sim, &rules, (30, 10));
    let entity = sim.substrate.entities.get_mut(DIGGER).unwrap();
    let runtime = entity
        .locomotor
        .as_mut()
        .unwrap()
        .tunnel_runtime_mut()
        .unwrap();
    assert!(runtime.blocks_fire());
    runtime.set_state(TunnelState::Digging);
    let entity = sim.substrate.entities.get(DIGGER).unwrap();
    let screen = crate::sim::cloak_disguise::VisualCharacterQuery::screen(
        true, false, false, false, false, false,
    );
    let sensor = crate::sim::cloak_disguise::VisualCharacterQuery::sensor(true, false, false);
    assert_eq!(
        entity.visual_character(
            sim.substrate.entities.cloak(DIGGER),
            0,
            false,
            false,
            screen
        ),
        4
    );
    assert_eq!(
        entity.visual_character(
            sim.substrate.entities.cloak(DIGGER),
            0,
            false,
            false,
            sensor
        ),
        5
    );
    assert_eq!(
        entity.movement_layer_or_ground(),
        MovementLayer::Underground
    );
}

/// Ares TunnelLocomotionClass_Turning (Ares.dll `0x1005D500`, hook
/// `0x0072920C`): PreDigIn with a null Destination ends the dig (DugOut)
/// instead of turning toward the map origin.
#[test]
fn ares_null_destination_ends_the_dig() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules) = fixture();
    sim.substrate
        .entities
        .get_mut(DIGGER)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .tunnel_runtime_mut()
        .unwrap()
        .set_state(TunnelState::PreDigIn);
    sim.process_tunnel_locomotor(DIGGER, &rules, None, &mut FrameEffects::default());
    assert_eq!(tunnel_state(&sim), Some(TunnelState::DugOut));
}

/// A Phobos `SubterraneanHeight`/`SubterraneanSpeed` pair on the type replaces
/// both the -256 depth and the 19-lepton step. `SubterraneanSpeed=5` converts
/// to 12 whole leptons/frame, and the type's height is used for the arrived Z.
#[test]
fn type_subterranean_values_override_the_globals() {
    let (mut sim, rules) = fixture_with(
        "[General]\nSubterraneanHeight=-512\nSubterraneanSpeed=10\n",
        "SubterraneanHeight=-384\nSubterraneanSpeed=5\n",
    );
    assert!(rules.phobos(), "the keys turn Phobos on");
    assert_eq!(
        rules.object("DIGR").unwrap().subterranean_height,
        Some(-384)
    );
    assert_eq!(rules.object("DIGR").unwrap().subterranean_speed, Some(12));
    order(&mut sim, &rules, (30, 10));

    let mut frame = 0;
    while tunnel_state(&sim) != Some(TunnelState::Digging) {
        frame += 1;
        sim.session.set_binary_frame_for_test(frame);
        sim.process_tunnel_locomotor(DIGGER, &rules, None, &mut FrameEffects::default());
        assert!(frame < 1000, "the digger reaches its underground state");
    }
    let before = {
        let (entity, status) = sim.substrate.entities.get_with_status(DIGGER).unwrap();
        super::ground_pose::object_location(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    assert_eq!(before.z, -384, "the type height is the underground Z");

    sim.session.set_binary_frame_for_test(frame + 1);
    sim.process_tunnel_locomotor(DIGGER, &rules, None, &mut FrameEffects::default());
    let after = {
        let (entity, status) = sim.substrate.entities.get_with_status(DIGGER).unwrap();
        super::ground_pose::object_location(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    assert_eq!(after.x - before.x, 12, "SubterraneanSpeed=5 is 12/frame");
    assert_eq!(after.z, -384);
}

/// Without a type override, the global keys drive both the depth and the
/// horizontal step: `SubterraneanSpeed=10` is 25 whole leptons/frame.
#[test]
fn global_subterranean_values_drive_the_type_without_its_own() {
    let (mut sim, rules) = fixture_with(
        "[General]\nSubterraneanHeight=-512\nSubterraneanSpeed=10\n",
        "",
    );
    assert_eq!(rules.general.subterranean_height, -512);
    assert_eq!(rules.general.subterranean_speed, 25);
    order(&mut sim, &rules, (30, 10));

    let mut frame = 0;
    while tunnel_state(&sim) != Some(TunnelState::Digging) {
        frame += 1;
        sim.session.set_binary_frame_for_test(frame);
        sim.process_tunnel_locomotor(DIGGER, &rules, None, &mut FrameEffects::default());
        assert!(frame < 1000, "the digger reaches its underground state");
    }
    let before = {
        let (entity, status) = sim.substrate.entities.get_with_status(DIGGER).unwrap();
        super::ground_pose::object_location(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    assert_eq!(before.z, -512);

    sim.session.set_binary_frame_for_test(frame + 1);
    sim.process_tunnel_locomotor(DIGGER, &rules, None, &mut FrameEffects::default());
    let after = {
        let (entity, status) = sim.substrate.entities.get_with_status(DIGGER).unwrap();
        super::ground_pose::object_location(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    assert_eq!(after.x - before.x, 25);
}

/// `Z_Adjust` (`0x00729E50`): `_ftol` truncates DiggingIn's ramp, a body
/// facing byte in 71..139 takes the full depth at once, the held states add
/// the floor term to 45, and the base states return zero whatever it is.
#[test]
fn z_adjust_truncates_its_ramp_and_adds_the_floor_rows() {
    use crate::sim::movement::tunnel_movement::{TUNNEL_DIG_Z_ADJUST_ROWS, TunnelRuntime};
    let digging_in = TunnelRuntime::for_test_dig(TunnelState::DiggingIn, 0, 10);
    assert_eq!(digging_in.draw_z_adjust(3, 0, 0), 13, "45 * 0.3 truncates");
    assert_eq!(digging_in.draw_z_adjust(3, 70 << 8, 0), 13, "byte 70 ramps");
    assert_eq!(
        digging_in.draw_z_adjust(3, 71 << 8, 0),
        TUNNEL_DIG_Z_ADJUST_ROWS,
        "byte 71 takes the full depth"
    );
    let dug_in = TunnelRuntime::for_test_dig(TunnelState::DugIn, 0, 10);
    assert_eq!(
        dug_in.draw_z_adjust(5, 0, 36),
        TUNNEL_DIG_Z_ADJUST_ROWS + 36
    );
    let digging_out = TunnelRuntime::for_test_dig(TunnelState::DiggingOut, 0, 10);
    assert_eq!(
        digging_out.draw_z_adjust(10, 0, 7),
        7,
        "surfaced: the floor term"
    );
    let idle = TunnelRuntime::for_test_dig(TunnelState::Idle, 0, 10);
    assert_eq!(idle.draw_z_adjust(5, 0, 36), 0);
}
