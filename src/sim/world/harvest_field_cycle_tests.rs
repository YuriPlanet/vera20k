//! War Miner ore-field visits through the production frame (`advance_tick`)
//! on the oracle replay's scene (`harvest_field_oracle_tests::row_scene`):
//! Mission_Harvest state 0 finding ore and driving to it, state 1 cutting a
//! bale per StageClass gate, the hop to the next cell and the return once
//! the field runs dry. The per-step behaviour is pinned row by row against
//! gamemd in `harvest_field_oracle_tests`; these pin how the steps compose
//! over frames.

use super::harvest_field_oracle_tests::{registry, row_scene};
use super::refinery_dock_oracle_tests::Scene;
use crate::sim::miner::MinerState;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::world_commands::area_guard_key_command;
use crate::sim::world::world_commands::decode_native_command_record;
use crate::sim::world::world_commands::encode_megamission_record;

/// One miner's observable state after a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    cell: (u16, u16),
    state: Option<MinerState>,
    bales: usize,
    harvesting: bool,
    on_field: bool,
    driving: bool,
}

fn frame(s: &mut Scene) -> Sample {
    let grid = path_grid_snapshot(&s.sim.map.path_grid);
    s.sim
        .advance_tick(&[], Some(&s.rules), grid.as_deref(), Some(registry()), 67);
    let (miner, miner_hot) = s.sim.substrate.entities.get_with_hot(s.miner).unwrap();
    let state = s.sim.miner_of(miner).unwrap();
    Sample {
        cell: (miner.position.rx(), miner.position.ry()),
        state: miner.miner_state(s.sim.miner_of(miner), miner_hot.mission()),
        bales: state.cargo().len(),
        harvesting: state.harvesting(),
        on_field: crate::sim::miner::on_harvest_field(&s.sim, &s.rules, miner),
        driving: miner.navigation.nav_com().is_some(),
    }
}

/// A War Miner on Mission_Harvest state 0 at `at` with `ore` cells
/// (`[x, y, tiberium, variant, OverlayData]`), no growth or spread, standing
/// on its cell as a production unit does.
fn field(at: (u16, u16), ore: serde_json::Value) -> Scene {
    let mut s = row_scene(&serde_json::json!({
        "name": "field",
        "mission": "harvest",
        "status": 0,
        "miner_cell": [at.0, at.1],
        "unlimbo_at_cell": true,
        "ore": ore,
    }));
    s.sim.ore_growth_config = OreGrowthConfig::disabled();
    s
}

fn bales_at(s: &Scene, cell: (u16, u16)) -> Option<u8> {
    let overlay = s
        .sim
        .map
        .overlay_grid
        .as_ref()
        .unwrap()
        .cell(cell.0, cell.1);
    overlay.overlay_id.map(|_| overlay.overlay_data)
}

/// On ore at once: the first dispatch arms the stage (state 0's literal rate
/// 2) and each later bale comes one gate (9 steps of `HarvesterLoadRate` 2,
/// plus the dispatch-before-tick frame) after the last. A cell of density 2
/// gives two bales; the third gate clears it for nothing and the miner hops to
/// the neighbour, where it cuts on the frame after arrival: the stage was
/// never re-armed. With the field empty, state 1 sends it home partly full.
#[test]
fn war_miner_cuts_a_bale_per_gate_hops_without_waiting_and_returns_when_dry() {
    let mut s = field(
        (15, 15),
        serde_json::json!([[15, 15, 0, 0, 2], [16, 15, 0, 0, 2]]),
    );
    let mut samples = Vec::new();
    for _ in 0..400 {
        samples.push(frame(&mut s));
    }
    assert_eq!(
        samples[0].state,
        Some(MinerState::Harvest),
        "on ore at once"
    );
    assert!(samples[0].harvesting);
    let bale_frames: Vec<usize> = (1..samples.len())
        .filter(|&n| samples[n].bales > samples[n - 1].bales)
        .collect();
    assert_eq!(
        bale_frames.len(),
        4,
        "two bales from each cell: {bale_frames:?}"
    );
    // The stage armed at frame 0's dispatch counts 9 steps of 2; the dispatch
    // after the ninth cuts: 19 frames later, and 19 between the two cuts.
    assert_eq!(bale_frames[0], 19);
    assert_eq!(bale_frames[1] - bale_frames[0], 19);
    assert_eq!(
        bales_at(&s, (15, 15)),
        None,
        "the third gate cleared the cell"
    );
    // The hop: the third gate (19 frames after the second cut) sends it east.
    let hop = bale_frames[1] + 19;
    assert!(samples[hop].driving && samples[hop].harvesting);
    assert_eq!(
        samples[hop].state,
        Some(MinerState::Harvest),
        "state 1 holds for the hop"
    );
    let arrival = (hop..samples.len())
        .find(|&n| !samples[n].driving)
        .expect("the hop ends");
    assert_eq!(samples[arrival].cell, (16, 15));
    assert!(
        bale_frames[2] <= arrival + 1,
        "the first bale on the new cell comes on arrival, not a gate later \
         (arrival {arrival}, bale {})",
        bale_frames[2]
    );
    assert_eq!(bale_frames[3] - bale_frames[2], 19);
    // Density zero still has an ore overlay until the next cutting gate.
    let last_bale = bale_frames[3];
    assert!(
        samples[last_bale..last_bale + 19]
            .iter()
            .all(|s| s.on_field)
    );
    assert!(!samples[last_bale + 19].on_field);
    let end = samples.last().unwrap();
    assert_eq!(end.bales, 4);
    assert_eq!(
        end.state,
        Some(MinerState::ReturnToRefinery),
        "no ore within TiberiumShortScan: home with a part load"
    );
    assert!(!end.harvesting);
}

/// The destination can disappear or become occupied after a hop starts.
/// In both cases the miner stops on bare ground before its next harvest check.
#[test]
fn a_lost_ore_destination_leaves_a_harvest_latch_off_the_field() {
    for occupied in [false, true] {
        let mut s = field(
            (15, 15),
            serde_json::json!([[15, 15, 0, 0, 2], [18, 15, 0, 0, 2]]),
        );
        let hop = (0..100)
            .map(|_| frame(&mut s))
            .find(|v| v.driving && v.harvesting)
            .expect("leaves the first ore cell");
        if occupied {
            s.sim
                .spawn_object("MTNK", "Americans", 18, 15, 0, &s.rules)
                .expect("another unit occupies the destination");
        } else {
            let grid = s.sim.map.overlay_grid.as_mut().unwrap();
            grid.clear_cell_silently(18, 15);
            grid.recalculate_runtime_cell(
                s.sim.map.resolved_terrain.as_mut().unwrap(),
                registry(),
                (18, 15),
            );
        }
        let stop = (0..200)
            .map(|_| frame(&mut s))
            .find(|v| !v.driving)
            .expect("the trip ends");
        assert_eq!(stop.cell == (18, 15), !occupied);
        assert_eq!(stop.bales, hop.bales);
        assert!(stop.harvesting && !stop.on_field);
        assert!(!frame(&mut s).harvesting);
    }
}

/// Frames until a War Miner on `field` has cut its first bale, still cutting.
fn until_first_bale(s: &mut Scene) {
    for _ in 0..60 {
        let sample = frame(s);
        if sample.bales > 0 {
            assert!(sample.harvesting && sample.state == Some(MinerState::Harvest));
            return;
        }
    }
    panic!("no bale");
}

fn order(s: &mut Scene, command: crate::sim::command::Command) {
    assert!(
        (s.sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &command,
            &s.rules,
            Some(registry()),
            &mut crate::sim::world::FrameEffects::default(),
        ))
        .is_ok()
    );
}

/// A player refinery order on a cutting miner: its mission becomes the
/// order's Enter, and `UnitClass::AI` (`0x007365BB..0x007365D8`) clears
/// Unit+0x6D2 on the next frame, so OREGATH is gone with the byte.
#[test]
fn a_return_order_ends_the_harvesting_byte_and_oregath() {
    let mut s = field((15, 15), serde_json::json!([[15, 15, 0, 0, 5]]));
    until_first_bale(&mut s);
    let miner = s.miner;
    let refinery = s.refinery;
    order(
        &mut s,
        crate::sim::command::Command::clicked_mission(
            miner,
            crate::sim::mission::MissionType::Enter,
            crate::sim::combat::TargetKind::Entity(refinery),
        ),
    );
    let sample = frame(&mut s);
    assert!(!sample.harvesting, "Unit+0x6D2 cleared by the unit AI");
}

/// Physical RULESMD, fixed ARTMD, Battle override and AnyTown scenario through
/// the production source/reader owner. The existing 33x33 field fixture supplies
/// clear terrain and two owned refineries; this is a frame integration test,
/// not a whole-map native comparison.
#[test]
fn retail_war_miner_area_guard_returns_to_harvesting() {
    use crate::rules::overlay_types::OverlayTypeRegistry;
    use crate::sim::mission::MissionType;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let registry = OverlayTypeRegistry::from_ini(&retail.processed_rules, None);
    assert!(retail.rules.object("HARV").unwrap().harvester);
    for on_ore in [true, false] {
        let mut s = super::refinery_dock_oracle_tests::scene_with(
            &serde_json::json!({
                "mission": "guard", "status": 0, "linked": false,
                "miner_cell": [15, 15], "unlimbo_at_cell": true,
            }),
            retail.rules.clone(),
            &retail.processed_rules,
        );
        s.sim.ore_growth_config = OreGrowthConfig::disabled();
        let owner = s.sim.entities().get(s.miner).unwrap().owner();
        s.sim.session.set_current_house_for_test(Some(owner));
        s.sim.houses.reorder_for_test(&[owner]);
        let ore_cell = if on_ore { (15, 15) } else { (16, 15) };
        let ore = registry.id_for_name("TIB01").unwrap();
        let grid = s.sim.map.overlay_grid.as_mut().unwrap();
        grid.place_overlay(ore_cell.0, ore_cell.1, ore, 10);
        grid.recalculate_runtime_cell(
            s.sim.map.resolved_terrain.as_mut().unwrap(),
            &registry,
            ore_cell,
        );
        // G's existing selection producer, exact event codec and receiver;
        // no test assigns AreaGuard or Harvest directly.
        let command = area_guard_key_command(
            s.sim.playfield_bounds(),
            s.sim.playfield_size_height(),
            &s.sim.substrate.occupancy,
            &s.sim.substrate.entities,
            &s.sim.substrate.spawn_managers,
            &s.sim.substrate.miners,
            &s.sim.substrate.slave_managers,
            &s.sim.bombs,
            &s.sim.substrate.voxel_anims,
            &s.sim.interner,
            &s.sim.terrain_objects,
            &s.sim.session,
            &s.sim.houses,
            s.sim.map.resolved_terrain.as_ref(),
            s.sim.map.overlay_grid.as_ref(),
            s.miner,
            &s.rules,
        )
        .unwrap();
        let record = encode_megamission_record(
            &s.sim.substrate.entities,
            &s.sim.session,
            &s.sim.houses,
            owner,
            &command,
        )
        .unwrap();
        let command = decode_native_command_record(
            &s.sim.substrate.entities,
            &s.sim.session,
            &s.sim.houses,
            &record,
            0,
        )
        .unwrap();
        assert!(
            (s.sim.apply_command_with_overlays(
                crate::sim::command::CommandSender::Player(None),
                "Americans",
                &command.payload,
                &s.rules,
                Some(&registry),
                &mut Default::default(),
            ))
            .is_ok()
        );
        let mut harvested = false;
        for _ in 0..180 {
            let grid = path_grid_snapshot(&s.sim.map.path_grid);
            s.sim
                .advance_tick(&[], Some(&s.rules), grid.as_deref(), Some(&registry), 67);
            let (miner, miner_hot) = s.sim.entities().get_with_hot(s.miner).unwrap();
            if !s.sim.miner_of(miner).unwrap().cargo().is_empty() {
                assert_eq!(
                    miner_hot.mission().current().known(),
                    Some(MissionType::Harvest)
                );
                assert_eq!((miner.position.rx(), miner.position.ry()), ore_cell);
                harvested = true;
                break;
            }
        }
        assert!(
            harvested,
            "G must resume harvesting from on_ore={on_ore}; mission {:?}",
            s.sim.entities().mission(s.miner).unwrap().current()
        );
    }
}

/// An attack interrupts the same retail miner, then its idle hook resumes work.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_war_miner_attacks_without_cutting_ore_and_resumes_its_idle_mission() {
    use crate::rules::overlay_types::OverlayTypeRegistry;
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseState;
    use crate::sim::mission::{MissionId, MissionType};

    for (on_ore, expected) in [(true, MissionType::Harvest), (false, MissionType::Guard)] {
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let registry = OverlayTypeRegistry::from_ini(&retail.processed_rules, None);
        let harv = retail.rules.object("HARV").unwrap();
        assert!(harv.harvester && !harv.weeder);
        assert_eq!(harv.primary(), Some("20mmRapid"));

        let mut s = super::refinery_dock_oracle_tests::scene_with(
            &serde_json::json!({
                "mission": "harvest", "status": 0, "linked": false,
                "miner_cell": [15, 15], "unlimbo_at_cell": true,
            }),
            retail.rules,
            &retail.processed_rules,
        );
        s.sim.ore_growth_config = OreGrowthConfig::disabled();
        let retail_order = |s: &mut Scene, command: Command| {
            assert!(
                (s.sim.apply_command_with_overlays(
                    crate::sim::command::CommandSender::Player(None),
                    "Americans",
                    &command,
                    &s.rules,
                    Some(&registry),
                    &mut crate::sim::world::FrameEffects::default(),
                ))
                .is_ok()
            );
        };
        if on_ore {
            let ore = registry.id_for_name("TIB01").unwrap();
            let grid = s.sim.map.overlay_grid.as_mut().unwrap();
            grid.place_overlay(15, 15, ore, 10);
            grid.recalculate_runtime_cell(
                s.sim.map.resolved_terrain.as_mut().unwrap(),
                &registry,
                (15, 15),
            );
        } else {
            let miner_id = s.miner;
            retail_order(
                &mut s,
                Command::Stop {
                    entity_id: miner_id,
                },
            );
        }
        let step = |s: &mut Scene| {
            let grid = path_grid_snapshot(&s.sim.map.path_grid);
            s.sim
                .advance_tick(&[], Some(&s.rules), grid.as_deref(), Some(&registry), 67);
        };
        for _ in 0..60 {
            step(&mut s);
            if !on_ore || !s.sim.miner(s.miner).unwrap().cargo().is_empty() {
                break;
            }
        }
        let bales = s.sim.miner(s.miner).unwrap().cargo().len();
        assert_eq!(bales, usize::from(on_ore), "initial field gate");
        let ore_before = bales_at(&s, (15, 15));
        let enemy = s.sim.interner.intern("Russians");
        s.sim
            .houses
            .register(HouseState::new(enemy, 1, None, true, 0, 10));
        let victim = s
            .sim
            .spawn_object("E1", "Russians", 20, 15, 0, &s.rules)
            .unwrap();
        s.sim
            .substrate
            .mission_assign_exact(
                victim,
                MissionId::from_known(MissionType::Sleep),
                s.sim.session.binary_frame(),
            )
            .unwrap();
        let initial_health = s
            .sim
            .substrate
            .entities
            .health(victim)
            .unwrap()
            .current();
        let miner_id = s.miner;
        retail_order(
            &mut s,
            Command::Attack {
                attacker_id: miner_id,
                target_id: victim,
            },
        );

        let mut damaged = false;
        let mut returned = false;
        for _ in 0..400 {
            step(&mut s);
            if let Some(health) = s.sim.substrate.entities.health(victim) {
                damaged |= health.current() < initial_health;
            }
            let (miner, miner_hot) = s.sim.substrate.entities.get_with_hot(s.miner).unwrap();
            if miner_hot.mission().current().known() == Some(MissionType::Attack) {
                assert_eq!(
                    s.sim.miner_of(miner).unwrap().cargo().len(),
                    bales,
                    "Attack does not harvest"
                );
                assert_eq!(
                    bales_at(&s, (15, 15)),
                    ore_before,
                    "Attack leaves the field alone"
                );
                assert!(
                    !s.sim.miner_of(miner).unwrap().harvesting(),
                    "Unit AI clears OREGATH before fire"
                );
            } else if !s.sim.substrate.entities.contains(victim) {
                assert_eq!(miner_hot.mission().current().known(), Some(expected));
                returned = true;
                break;
            }
        }
        assert!(
            damaged,
            "stock 20mmRapid fired through the production combat host"
        );
        assert!(
            returned,
            "target cleanup reaches the stock harvester idle hook: miner {:?}, victim {:?}",
            s.sim.substrate.entities.get_with_hot(s.miner).map(|(e, hot)| (
                hot.mission().current(),
                hot.mission().queued(),
                e.navigation.nav_com(),
                s.sim.substrate.entities.attack_target_of(s.miner),
            )),
            s.sim.substrate.entities.core_of(victim).map(|core| (
                core.health().current(),
                core.status().is_dying(),
                core.status().is_object_alive(),
                s.sim.substrate.entities.infantry_sprite_pose(victim),
            )),
        );
        if on_ore {
            let mut resumed = false;
            for _ in 0..60 {
                step(&mut s);
                if s.sim.miner(s.miner).unwrap().cargo().len() > bales {
                    resumed = true;
                    break;
                }
            }
            assert!(resumed, "promoted Harvest cuts another bale");
        }
    }
}

#[test]
fn campaign_shroud_scan_runs_through_the_production_harvest_frame() {
    use crate::sim::components::NavTargetRef;
    let corpus = crate::test_fixture::json("tools/spatial_oracle/harvest_field.json");
    let mut compared = 0;
    for row in corpus["harvest"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["owned_by_current_house"].as_bool().is_some())
    {
        let mut scene = row_scene(&row["input"]);
        scene.sim.ore_growth_config = OreGrowthConfig::disabled();
        frame(&mut scene);
        let miner = scene.sim.substrate.entities.get(scene.miner).unwrap();
        let destination = match miner.navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
            None => serde_json::Value::Null,
            Some(other) => panic!("unexpected mining destination {other:?}"),
        };
        assert_eq!(
            destination, row["state"]["miner_nav"],
            "{}: production frame destination",
            row["input"]["name"]
        );
        compared += 1;
    }
    assert_eq!(compared, 4);
}

/// NPatch #2955 and Fix Original Gameplay Bugs: the Guard key's harvester
/// arm (`0x00730D60`) admits a foreign harvester natively, which then stalls
/// on Area Guard; under either fix it asks that the issuing house controls
/// the harvester.
#[test]
fn guard_key_harvester_arm_asks_the_issuing_house_under_the_fix() {
    use crate::sim::house_state::HouseState;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    for (npatch, fix, admitted) in [
        (false, false, true),
        (true, false, false),
        (false, true, false),
    ] {
        let mut rules = retail.rules.clone();
        rules.set_npatch_fixes_for_test(npatch);
        rules.general.fix_original_bugs = fix;
        let mut s = super::refinery_dock_oracle_tests::scene_with(
            &serde_json::json!({
                "mission": "guard", "status": 0, "linked": false,
                "miner_cell": [15, 15], "unlimbo_at_cell": true,
            }),
            rules,
            &retail.processed_rules,
        );
        let owner = s.sim.entities().get(s.miner).unwrap().owner();
        let other = s.sim.interner.intern("Russians");
        s.sim
            .houses
            .register(HouseState::new(other, 1, None, true, 0, 10));
        s.sim.session.set_current_house_for_test(Some(other));
        s.sim.houses.reorder_for_test(&[other, owner]);
        let command = area_guard_key_command(
            s.sim.playfield_bounds(),
            s.sim.playfield_size_height(),
            &s.sim.substrate.occupancy,
            &s.sim.substrate.entities,
            &s.sim.substrate.spawn_managers,
            &s.sim.substrate.miners,
            &s.sim.substrate.slave_managers,
            &s.sim.bombs,
            &s.sim.substrate.voxel_anims,
            &s.sim.interner,
            &s.sim.terrain_objects,
            &s.sim.session,
            &s.sim.houses,
            s.sim.map.resolved_terrain.as_ref(),
            s.sim.map.overlay_grid.as_ref(),
            s.miner,
            &s.rules,
        );
        assert_eq!(
            command.is_some(),
            admitted,
            "npatch {npatch} fix {fix}: a foreign harvester on the Guard key"
        );
    }
}

/// A War/Chrono Miner stationary on top of an elevated bridge deck
/// (`on_bridge == true`) above an ore cell must not extract ore from the
/// ground plane four levels underneath, even if already in `MinerState::Harvest`.
#[test]
fn harvester_on_bridge_deck_does_not_extract_ore_underneath() {
    use crate::map::bridge_facts::{
        BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION,
    };

    let mut s = row_scene(&serde_json::json!({
        "name": "harvester_on_bridge_no_dig",
        "mission": "harvest",
        "status": 1,
        "miner_cell": [15, 15],
        "unlimbo_at_cell": true,
        "ore": [[15, 15, 0, 0, 5]],
    }));
    s.sim.ore_growth_config = OreGrowthConfig::disabled();
    {
        let terrain = s.sim.map.resolved_terrain.as_mut().unwrap();
        let cell = terrain.cell_mut_for_test(15, 15).unwrap();
        cell.bridge_facts.raw_flags =
            BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_TRANSITION | BRIDGE_FLAG_ANCHOR_SELF;
    }
    if let Some((miner, status)) = s.sim.substrate.entities.get_mut_with_status(s.miner) {
        status.on_bridge_mut_for_test().store(true);
        miner.position.set_z_for_test(4);
    }

    let mut last = None;
    for _ in 0..30 {
        last = Some(frame(&mut s));
    }
    let last = last.unwrap();
    assert_eq!(
        last.bales, 0,
        "a harvester on a bridge deck must not cut ore from beneath the deck"
    );
    assert!(
        !last.harvesting,
        "harvesting flag must clear after harvest_ore_tick rejects an on_bridge miner"
    );
    assert_eq!(
        bales_at(&s, (15, 15)),
        Some(5),
        "ore underneath the bridge deck must remain untouched"
    );
}
