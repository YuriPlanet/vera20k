//! Stop during the last step into a transport on retail XMP03T4.
use crate::headless_scenario::{SIM_TICK_MS, battle_session, load_session};
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::MissionType;
use crate::sim::world::{FrameEffects, TickLane};
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};

#[test]
fn stop_during_boarding_does_not_strand_a_passenger_under_the_transport() {
    let Some((root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let directory = crate::map::source::test_support::TestDirectory::new("stop-boarding");
    let path = directory.path().join("boarding.map");
    let name = path.to_str().unwrap();
    for (kind, carrier) in [("E1", "FV"), ("MTNK", "LCRF")] {
        let mut map =
            String::from_utf8(assets.resolve_ref("XMP03T4.MAP").unwrap().bytes.to_vec()).unwrap();
        let mut units =
            format!("Transport=<human player>,{carrier},256,31,89,0,Guard,None,0,-1,0,-1,1,0\n");
        let mut infantry = String::new();
        if kind == "E1" {
            for (i, (x, y)) in [(29, 89), (31, 87), (33, 89), (31, 91), (29, 87), (33, 91)]
                .into_iter()
                .enumerate()
            {
                infantry +=
                    &format!("GI{i}=<human player>,E1,256,{x},{y},0,Guard,0,None,0,0,0,1,1\n");
            }
        } else {
            units += "Tank=<human player>,MTNK,256,29,89,0,Guard,None,0,-1,0,-1,1,0\n";
        }
        for (section, records) in [("Infantry", infantry), ("Units", units)] {
            let marker = format!("[{section}]");
            if let Some(start) = map.find(&marker) {
                let end = start + map[start..].find('\n').unwrap() + 1;
                map.insert_str(end, &records);
            } else {
                map.push_str(&format!("\n{marker}\n{records}"));
            }
        }
        for (fix, stop) in [(false, true), (true, true), (true, false)] {
            std::fs::write(&path, format!("{map}\n[General]\nFixOriginalBugs={fix}\n")).unwrap();
            let mut launch = battle_session(name, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
            launch.local_slot_mut().country = LaunchCountry::America;
            launch.local_slot_mut().start_position = LaunchStartPosition::Position(0);
            launch.opponents[0].start_position = LaunchStartPosition::Position(1);
            launch.options.unit_count = 0;
            launch.options.short_game = false;
            launch.options.crates = false;
            let mut scene = load_session(&root, name, 0x1234_5678, launch).unwrap();
            assert_eq!(scene.runtime.resources.rules.general.fix_original_bugs, fix);
            let sim = scene.sim();
            let local = sim.test_parts().session.current_house().unwrap();
            let ids = |k: &str| {
                sim.entities()
                    .values()
                    .filter(|e| {
                        e.owner() == local && sim.test_parts().interner.resolve(e.type_ref()) == k
                    })
                    .map(|e| e.stable_id())
                    .collect::<Vec<_>>()
            };
            let transport = ids(carrier)[0];
            let riders = ids(kind);
            assert_eq!(riders.len(), if kind == "E1" { 6 } else { 1 });
            let mut arriving = None;
            for frame in 0..180 {
                let sim = scene.sim();
                let entities = &sim.test_parts().substrate.entities;
                if arriving.is_none() {
                    arriving = riders.iter().copied().find(|&id| {
                        let e = entities.get(id).unwrap();
                        !entities.in_limbo(id)
                            && e.has_live_contact_with(transport)
                            && (e.position.rx(), e.position.ry()) == (31, 89)
                    });
                    if frame == 0 || (stop && arriving.is_some()) {
                        let tick = sim.test_parts().session.tick() + 1;
                        for &id in &riders {
                            let order = if frame == 0 {
                                Command::clicked_mission(
                                    id,
                                    MissionType::Enter,
                                    TargetKind::Entity(transport),
                                )
                            } else {
                                Command::Stop { entity_id: id }
                            };
                            scene
                                .runtime
                                .simulation
                                .queue_command(CommandEnvelope::new(local, tick, order));
                        }
                    }
                }
                let commands = scene.runtime.simulation.take_due_commands();
                scene
                    .runtime
                    .advance_frame(
                        &commands,
                        SIM_TICK_MS,
                        TickLane::Ordinary,
                        &mut FrameEffects::default(),
                    )
                    .unwrap();
            }
            let rider = arriving.expect("passenger enters the cell before boarding");
            let parts = scene.sim().test_parts();
            let entities = &parts.substrate.entities;
            let occupants = parts.substrate.occupancy.get(31, 89).unwrap().as_slice();
            assert!(occupants.iter().any(|o| o.entity_id == transport));
            let boards = fix || !stop;
            assert_eq!(
                occupants.iter().any(|o| o.entity_id == rider),
                !boards,
                "{kind} under {carrier}"
            );
            assert_eq!(entities.in_limbo(rider), boards);
            assert_eq!(
                entities.get(rider).unwrap().passenger_role().transporter(),
                boards.then_some(transport)
            );
        }
    }
}
