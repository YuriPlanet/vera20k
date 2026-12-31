//! American paradrops over a crowd of Robot Tanks and GIs on retail XMP03T4.
use crate::headless_scenario::{SIM_TICK_MS, battle_session, load_session};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::{FrameEffects, Simulation, TickLane};
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};

const TARGET: (i32, i32) = (63, 111);
const CROWD_RADIUS: i32 = 6;
const PARADROP: &str = "AmericanParaDropSpecial";
/// Enough for five passes and the turn for home.
const FRAMES: usize = 1600;

fn in_crowd(x: i32, y: i32) -> bool {
    let (dx, dy) = (x - TARGET.0, y - TARGET.1);
    dx * dx + dy * dy <= CROWD_RADIUS * CROWD_RADIUS
}

/// Every GI on the ground or under a parachute, with its cell.
fn soldiers(sim: &Simulation) -> Vec<(u64, (i32, i32))> {
    sim.entities()
        .values()
        .filter(|e| {
            sim.test_parts().interner.resolve(e.type_ref()) == "E1"
                && !sim.entities().in_limbo(e.stable_id())
        })
        .map(|e| {
            let cell = (i32::from(e.position.rx()), i32::from(e.position.ry()));
            (e.stable_id(), cell)
        })
        .collect()
}

/// The original circles five times and carries all eight GIs off the map. Fix
/// Original Gameplay Bugs lands them beside the crowd.
#[test]
fn paratroopers_land_beside_a_crowd_that_fills_the_drop_zone() {
    let Some((root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let directory = crate::map::source::test_support::TestDirectory::new("paradrop-crowd");
    let path = directory.path().join("crowd.map");
    let name = path.to_str().unwrap();
    let mut map =
        String::from_utf8(assets.resolve_ref("XMP03T4.MAP").unwrap().bytes.to_vec()).unwrap();
    let (mut infantry, mut units) = (String::new(), String::new());
    for x in TARGET.0 - CROWD_RADIUS..=TARGET.0 + CROWD_RADIUS {
        for y in TARGET.1 - CROWD_RADIUS..=TARGET.1 + CROWD_RADIUS {
            if !in_crowd(x, y) {
                continue;
            }
            if (x + y) % 2 == 0 {
                infantry += &format!(
                    "Crowd{x}x{y}=<human player>,E1,256,{x},{y},0,Guard,0,None,0,0,0,1,1\n"
                );
            } else {
                units += &format!(
                    "Crowd{x}x{y}=<human player>,ROBO,256,{x},{y},0,Guard,None,0,-1,0,-1,1,0\n"
                );
            }
        }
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
    for fix in [false, true] {
        std::fs::write(
            &path,
            format!("{map}\n[General]\nFixOriginalBugs={fix}\n[{PARADROP}]\nRechargeTime=.01\n"),
        )
        .unwrap();
        let mut launch = battle_session(name, &[(LaunchCountry::Russia, AiDifficulty::Easy)]);
        launch.local_slot_mut().country = LaunchCountry::America;
        launch.local_slot_mut().start_position = LaunchStartPosition::Position(0);
        launch.opponents[0].start_position = LaunchStartPosition::Position(1);
        launch.options.unit_count = 0;
        launch.options.short_game = false;
        launch.options.crates = false;
        let mut scene = load_session(&root, name, 0x1234_5678, launch).unwrap();
        assert_eq!(scene.runtime.resources.rules.general.fix_original_bugs, fix);
        let local = scene.sim().test_parts().session.current_house().unwrap();
        let crowd = soldiers(scene.sim());
        assert!(crowd.len() > 40, "the crowd stands in the drop zone");
        let runtime = &mut scene.runtime;
        let paradrop = runtime
            .simulation
            .test_parts()
            .interner
            .get(PARADROP)
            .unwrap();
        assert!(runtime.simulation.trigger_grant_super_for_test(
            &runtime.resources.rules,
            local,
            paradrop,
            true
        ));
        let (mut launched, mut aboard) = (false, None);
        for _ in 0..FRAMES {
            let parts = scene.sim().test_parts();
            if !launched
                && parts.super_weapons[&local]
                    .get(&paradrop)
                    .is_some_and(|sw| sw.is_ready())
            {
                launched = true;
                let tick = parts.session.tick() + 1;
                let order = Command::LaunchSuperWeapon {
                    sw_type_id: paradrop,
                    target_rx: TARGET.0 as u16,
                    target_ry: TARGET.1 as u16,
                };
                scene
                    .runtime
                    .simulation
                    .queue_command(CommandEnvelope::new(local, tick, order));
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
            let sim = scene.sim();
            let parts = sim.test_parts();
            assert!(launched || parts.session.tick() < 60, "never ready");
            aboard = sim
                .entities()
                .values()
                .find(|e| parts.interner.resolve(e.type_ref()) == "PDPLANE")
                .filter(|e| {
                    let mission = sim.entities().mission(e.stable_id()).unwrap();
                    mission.current() == MissionId::from_known(MissionType::Retreat)
                })
                .and_then(|e| sim.entities().passenger_role(e.stable_id()).cargo())
                .map(|cargo| cargo.count());
            if aboard.is_some() {
                break;
            }
        }
        assert_eq!(
            aboard,
            Some(if fix { 0 } else { 8 }),
            "who flies home with the plane"
        );
        let landed: Vec<_> = soldiers(scene.sim())
            .into_iter()
            .filter(|(id, _)| !crowd.iter().any(|(member, _)| member == id))
            .map(|(_, cell)| cell)
            .collect();
        assert_eq!(landed.len(), if fix { 8 } else { 0 }, "{landed:?}");
        // The squad comes down beside the crowd, not across the map.
        assert!(
            landed.iter().all(|&(x, y)| {
                let (dx, dy) = (x - TARGET.0, y - TARGET.1);
                dx * dx + dy * dy <= (CROWD_RADIUS + 8) * (CROWD_RADIUS + 8)
            }),
            "{landed:?}"
        );
    }
}
