//! A hovercraft inherits a miner's Enter by joining its waypoint.
//! Use the same retail hover arena with a strip of water between the shores.

use super::{Command, CommandEnvelope, Scene, Simulation, path_grid_snapshot, retail, scene};
use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::combat::TargetKind;
use crate::sim::miner::{CargoBale, ResourceType};
use crate::sim::mission::MissionType;
use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
use crate::sim::world::{EntryBaseAction, EntryClickAction, FrameEffects};

#[test]
fn refinery_docking_checks_the_vehicle_before_hello() {
    for fix in [false, true] {
        let Some((rules, registry)) = retail(fix) else {
            return;
        };
        let Scene { mut sim, hover, .. } =
            scene(&rules, &registry, "LCRF", (7, 16), false, |_, _| false);
        let refinery = sim
            .spawn_object("GAREFN", "Americans", 23, 12, 0, &rules)
            .unwrap();
        let dock = |sim: &mut Simulation, id| {
            radio::transmit(
                sim,
                id,
                refinery,
                RadioMessage::CanDock,
                RadioPayload::default(),
                &rules,
                &mut FrameEffects::default(),
            )
        };
        if fix {
            assert_eq!(dock(&mut sim, hover), RadioResponse::Negatory);
            let building = sim.substrate.entities.get(refinery).unwrap();
            assert!(building.seldom.radio_contacts.is_empty());
            let miner = sim
                .spawn_object("CMIN", "Americans", 27, 19, 0, &rules)
                .unwrap();
            assert_eq!(dock(&mut sim, miner), RadioResponse::Roger);
        } else {
            assert_eq!(dock(&mut sim, hover), RadioResponse::Roger);
        }
    }
}

#[test]
fn refinery_waypoint_cannot_unload_a_transport_when_fixed() {
    for fix in [false, true] {
        let Some((rules, registry)) = retail(fix) else {
            return;
        };
        let Scene { mut sim, hover, .. } =
            scene(&rules, &registry, "LCRF", (7, 16), false, |x, _| {
                (12..=18).contains(&x)
            });
        let mut spawn = |kind: &str, x, y| {
            sim.spawn_object_with_overlay_registry(kind, "Americans", x, y, 0, &rules, &registry)
                .unwrap()
        };
        let tank = spawn("MTNK", 5, 16);
        let refinery = spawn("GAREFN", 23, 12);
        let miner = spawn("CMIN", 27, 19);
        assert!(sim.rebuild_dynamic_navigation(&rules));
        let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
        let owner = sim.interner.get("Americans").unwrap();
        let enter = |sim: &Simulation, actor, target| {
            assert_eq!(
                sim.entry_click_action_for_test(actor, target, EntryBaseAction::Select, &rules),
                Some(EntryClickAction::Enter)
            );
            Command::clicked_mission(actor, MissionType::Enter, TargetKind::Entity(target))
        };
        let step = |sim: &mut Simulation, command: Option<Command>| {
            if let Some(command) = command {
                sim.queue_command(CommandEnvelope::new(owner, sim.session.tick() + 1, command));
            }
            let commands = sim.take_due_commands();
            sim.advance_tick(&commands, Some(&rules), Some(&grid), Some(&registry), 33);
        };
        let board = enter(&sim, tank, hover);
        step(&mut sim, Some(board));
        for _ in 0..100 {
            if sim.substrate.entities.in_limbo(tank) {
                break;
            }
            step(&mut sim, None);
        }
        let passengers = |sim: &Simulation| {
            sim.substrate
                .entities
                .get(hover)
                .unwrap()
                .passenger_role()
                .passenger_count()
        };
        assert_eq!(passengers(&sim), 1);
        assert!(sim.substrate.entities.in_limbo(tank));

        let ore = CargoBale::of_type(TiberiumTypeId(0), ResourceType::Ore, &rules).unwrap();
        sim.substrate
            .update_miner(miner, |m| m.load_cargo(vec![ore]))
            .unwrap();
        let order = enter(&sim, miner, refinery);
        let record = sim
            .encode_planning_order_record(owner, &order, None)
            .unwrap();
        step(&mut sim, Some(Command::PlanningRecord { record }));
        let cell = sim.planning_paths(owner)[0].cells[0];
        let record = sim.encode_plan_connect_record(owner, hover, cell).unwrap();
        step(&mut sim, Some(Command::PlanningRecord { record }));
        assert!(
            sim.planning_paths(owner)
                .iter()
                .any(|p| p.actor_id == hover && p.cells == [cell])
        );
        let record = sim.encode_plan_commit_record(owner).unwrap();
        radio::take_transmit_log();
        step(&mut sim, Some(Command::PlanningRecord { record }));

        let mut requested = false;
        let mut contacted = false;
        let mut unloaded = false;
        for _ in 0..700 {
            step(&mut sim, None);
            requested |= radio::take_transmit_log().iter().any(|tx| {
                tx.sender_sid == hover
                    && tx.target_sid == refinery
                    && tx.msg == RadioMessage::CanDock.code()
            });
            let store = &sim.substrate.entities;
            contacted |= store
                .get(hover)
                .unwrap()
                .seldom
                .radio_contacts
                .contains(refinery);
            let mission = store.mission(hover).unwrap();
            unloaded |= [mission.current(), mission.queued()]
                .iter()
                .any(|m| m.known() == Some(MissionType::Unload));
        }
        assert!(requested);
        assert_eq!(contacted, !fix);
        assert_eq!(unloaded, !fix);
        assert_eq!(sim.substrate.entities.in_limbo(tank), fix);
        assert_eq!(passengers(&sim), u32::from(fix));
    }
}
