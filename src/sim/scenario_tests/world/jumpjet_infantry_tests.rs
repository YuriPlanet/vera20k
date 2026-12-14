//! Production checks of a Jumpjet infantryman's airborne actions
//! (`sim::movement::infantry_action`) on a retail map.

use crate::sim::animation::SequenceKind;
use crate::sim::movement::infantry_action::{DO_FIRE_FLY, DO_FLY, DO_HOVER};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::cell_trigger_tag_for_test;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_authored_cell_trigger_tags;
use crate::sim::world::sim_state_access::reconstruct_cellclass_dummy_for_map_resize;

/// One frame of a Rocketeer: its locomotor state, speed fraction (Foot
/// `+0x578`), Doing and displayed sequence.
#[derive(Debug, Clone, Copy)]
struct Pose {
    phase: i32,
    fraction: i32,
    doing: i32,
    sequence: Option<SequenceKind>,
    altitude: i32,
}

fn pose(sim: &super::Simulation, id: u64) -> Pose {
    let entity = sim.test_parts().substrate.entities.get(id).expect("rocketeer");
    let locomotor = entity.locomotor.as_ref().expect("locomotor");
    Pose {
        phase: locomotor.jumpjet_runtime().expect("Jumpjet").phase(),
        fraction: entity.foot_speed.applied_fraction().to_bits(),
        doing: entity.mission_leaf.as_infantry().expect("Infantry").doing(),
        // The Doing owns an infantryman's sequence (`infantry_sprite_pose`).
        sequence: sim
            .test_parts().substrate
            .entities
            .infantry_sprite_pose(id)
            .and_then(|(doing, _)| crate::rules::infantry_sequence::action_kind(doing)),
        altitude: crate::sim::movement::air_movement::current_fly_height(
            entity,
            sim.test_parts().substrate.entities.on_bridge(id),
            sim.test_parts().map.resolved_terrain.as_ref(),
        ),
    }
}

/// Retail Dustbowl with a Rocketeer on open level ground at (x, y), from which
/// it can fly eight cells east, with sixteen cells of open ground east of it.
/// The map's own `Player` house, whose start forces (an MCV, Rhinos and GIs)
/// stand within the 20mm's range of the hold, allies with both sides: a parked
/// Rocketeer engages whatever enemy comes near, and it would otherwise shoot
/// them, so the only enemies are the ones each test places. Each side keeps a
/// power plant out of the fight, so neither house is defeated under the Battle
/// mode's ShortGame.
pub(super) fn retail_dustbowl_rocketeer()
-> (crate::headless_scenario::HeadlessScenario, u64, u16, u16) {
    use crate::sim::house_state::HouseState;

    let dir = std::env::var("RA2_DIR")
        .ok()
        .filter(|path| !path.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            crate::test_fixture::game_config()
                .expect("set RA2_DIR or provide VERA.INI for this ignored test")
                .paths
                .ra2_dir
        });
    let mut scenario =
        crate::headless_scenario::load(&dir, "Dustbowl.mmx", 0x00C0_FFEE).expect("Dustbowl loads");
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    for (name, side, human) in [("Americans", 0, true), ("Russians", 1, false)] {
        let house = sim.test_parts_mut().interner.intern(name);
        sim.test_parts_mut().houses.get_or_register_for_test(house, || {
            let mut state = HouseState::new(house, side, None, human, 10_000, 10);
            // These additional fixture Houses join an already admitted
            // scenario, so they need the same bounded native name as every
            // launch House before the mixed world can be saved/restored.
            state.initialize_scenario_name(name);
            state
        });
    }
    let (rocketeer, x, y) = (40..100_u16)
        .flat_map(|y| (40..100_u16).map(move |x| (x, y)))
        .find_map(|(x, y)| {
            let grid = sim.path_grid()?;
            let terrain = sim.test_parts().map.resolved_terrain.as_ref()?;
            let level = terrain.cell(x, y)?.level;
            let open = (x.checked_sub(4)?..=x + 16).all(|cx| {
                (y - 1..=y + 1).all(|cy| {
                    crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                        (i32::from(cx), i32::from(cy)),
                        sim.playfield_bounds(),
                        Some(terrain),
                    ) && terrain.cell(cx, cy).is_some_and(|cell| {
                        cell.level == level
                            && cell.speed_costs.foot.is_some_and(|cost| !cost.is_zero())
                    }) && grid.cell(cx, cy).is_some_and(|cell| cell.ground_walkable)
                        && sim.test_parts().substrate.raw_cell_occupation.ground_bits(cx, cy) == 0
                })
            });
            if !open {
                return None;
            }
            let rocketeer = sim.spawn_object_with_overlay_registry(
                "JUMPJET",
                "Americans",
                x,
                y,
                64,
                &resources.rules,
                resources.rules.overlay_registry(),
            )?;
            Some((rocketeer, x, y))
        })
        .expect("open level ground for the flight");
    // Select the flight first. Placing both plants inside the candidate search
    // retained foundations after failed Rocketeer placement, and the old
    // eastern plant covered the conscript at x+16. Each independent search
    // now retains one successful plant outside the entire fight.
    for (plant, owner) in [("GAPOWR", "Americans"), ("NAPOWR", "Russians")] {
        let owner_id = sim.test_parts_mut().interner.intern(owner);
        let plant_type = resources.rules.object(plant).expect("retail power plant");
        (20..120_u16)
            .flat_map(|py| (20..120_u16).map(move |px| (px, py)))
            .filter(|&(px, py)| px.abs_diff(x + 8).max(py.abs_diff(y)) >= 24)
            .find_map(|(px, py)| {
                crate::sim::build_site::can_place_building_at(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.test_parts().substrate.occupancy,
                    &sim.test_parts().substrate.raw_cell_occupation,
                    &sim.test_parts().substrate.entities,
                    &sim.test_parts().interner,
                    &sim.test_parts().terrain_objects,
                    &sim.test_parts().session,
                    &sim.test_parts().debug_tools,
                    &sim.test_parts().houses,
                    sim.test_parts().map.resolved_terrain.as_ref(),
                    sim.test_parts().map.overlay_grid.as_ref(),
                    &resources.rules,
                    Some(resources.rules.overlay_registry()),
                    plant_type,
                    (px as i16, py as i16),
                    Some(owner_id),
                    None,
                    None,
                )
                .then(|| sim.spawn_object(plant, owner, px, py, 0, &resources.rules))
                .flatten()
            })
            .unwrap_or_else(|| panic!("room outside the fight for {plant}"));
    }
    for (house, ally) in [
        ("AMERICANS", "PLAYER"),
        ("PLAYER", "AMERICANS"),
        ("RUSSIANS", "PLAYER"),
        ("PLAYER", "RUSSIANS"),
    ] {
        sim.house_alliances_mut_for_test()
            .entry(house.to_string())
            .or_default()
            .insert(ally.to_string());
    }
    sim.resolve_type_handles(&resources.rules);
    (scenario, rocketeer, x, y)
}

/// One production frame of the retail runtime.
pub(super) fn retail_frame(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    orders: Vec<crate::sim::command::CommandEnvelope>,
) -> super::SimFrameOutput {
    scenario
        .runtime
        .advance_frame(
            &orders,
            crate::headless_scenario::SIM_TICK_MS,
            super::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("retail frame")
}

/// Foot4DA7B0..4DA806 is independent of the Jumpjet's arrival notification:
/// the holding infantryman continues raising only59 at the absolute cadence.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_rocketeer_hover_raises_its_cell_tag_on_absolute_frames_after_restore() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::trigger_runtime::TriggerEffect;

    let (mut scenario, actor, x, y) = retail_dustbowl_rocketeer();
    let target = (x + 8, y);
    let sim = &mut scenario.runtime.simulation;
    let map_text = format!(
        "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
             [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
             [Basic]\nNewINIFormat=4\n\
             [Triggers]\nAIR=Americans,<none>,Airborne cell,0,1,1,1,0\n\
             [Events]\nAIR=1,59,0,-1\n\
             [Actions]\nAIR=1,11,4,Name:JUMPJET,0,0,0,0,A\n\
             [Tags]\nAIR_TAG=2,Airborne cell,AIR\n[CellTags]\n{}=AIR_TAG\n",
        u32::from(target.1) * 1000 + u32::from(target.0)
    );
    let map = crate::map::map_file::MapFile::from_bytes(map_text.as_bytes()).unwrap();
    { let __tp = sim.test_parts_mut(); initialize_trigger_definitions(
        &*__tp.session,
        __tp.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    ) };
    { let __tp = sim.test_parts_mut(); install_authored_cell_trigger_tags(
        &*__tp.session,
        __tp.scenario_rng,
        &*__tp.map.resolved_terrain,
        __tp.trigger_runtime,
        &map,
    ) };
    { let __tp = sim.test_parts_mut(); classify_map_triggers(
        &*__tp.interner,
        &*__tp.session,
        __tp.scenario_rng,
        __tp.houses,
        __tp.trigger_runtime,
        &scenario.runtime.resources.rules,
    ) };
    let americans = sim.test_parts_mut().interner.intern("Americans");
    let mut orders = vec![CommandEnvelope::new(
        americans,
        sim.test_parts().session.tick() + 1,
        Command::Move {
            entity_id: actor,
            target_rx: target.0,
            target_ry: target.1,
        },
    )];
    // Retail rules, physical construction, command admission, ascent and hold
    // are the same production path as the adjacent flight regression.
    for _ in 0..240 {
        assert!(
            retail_frame(&mut scenario, std::mem::take(&mut orders))
                .tick
                .frame_committed
        );
    }
    let sim = &scenario.runtime.simulation;
    let (entity, status) = sim
        .test_parts()
        .substrate
        .entities
        .get_with_status(actor)
        .unwrap();
    assert_eq!((entity.position.rx(), entity.position.ry()), target);
    assert_eq!(pose(sim, actor).phase, 2, "the real Move finishes in hold");
    assert!(status.cell_marked());
    assert!(crate::sim::movement::air_movement::is_high_flying(
        entity,
        status,
        sim.test_parts().map.resolved_terrain.as_ref(),
        Some((&scenario.runtime.resources.rules, &sim.test_parts().interner)),
    ));
    let saved = GameSnapshot::save(sim, 0, 0, "Airborne cell", 0);
    let mut histories = Vec::new();
    for restore in [false, true] {
        if restore {
            let mut loaded = GameSnapshot::load(&saved).unwrap().sim;
            loaded.bind_shared_cell_dummy(crate::map::resolved_terrain::SharedCellDummy::fresh());
            { let __tp = loaded.test_parts_mut(); reconstruct_cellclass_dummy_for_map_resize(
                __tp.substrate.raw_cell_occupation,
                __tp.substrate.base_reservations,
                __tp.map.resolved_terrain.as_ref(),
                &*__tp.map.shared_cell_dummy,
                __tp.trigger_runtime,
            ) };
            loaded.restore_after_snapshot_load().unwrap();
            let resources = &scenario.runtime.resources;
            loaded.rebuild_caches_after_load(
                scenario
                    .runtime
                    .simulation
                    .test_parts().map
                    .resolved_terrain
                    .as_ref()
                    .unwrap()
                    .clone(),
                crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
                &resources.rules,
            );
            loaded
                .restore_map_authority_after_snapshot_load(
                    &resources.rules,
                    resources.rules.overlay_registry(),
                    None,
                )
                .unwrap();
            loaded.resolve_type_handles(&resources.rules);
            scenario.runtime.replace_simulation(loaded);
        }
        let mut messages = Vec::new();
        for _ in 0..64 {
            let frame = scenario.runtime.simulation.test_parts().session.binary_frame();
            let output = retail_frame(&mut scenario, Vec::new());
            assert!(output.tick.frame_committed);
            for effect in output.trigger_effects {
                if let TriggerEffect::LocalizedMessage { csf_label } = effect {
                    assert_eq!(csf_label, "Name:JUMPJET");
                    messages.push(frame);
                }
            }
        }
        assert_eq!(
            messages.len(),
            4,
            "a holding Rocketeer raises its cell every sixteen frames"
        );
        assert!(messages.iter().all(|frame| frame % 16 == 0));
        histories.push(messages);
    }
    assert_eq!(histories[0], histories[1]);
    // Attach a fresh authored one-shot under the same naturally holding
    // Rocketeer. The repeated later visits must observe immediate detach
    // and the ordinary frame tail's shared Tag/Trigger deferred cleanup.
    let once = crate::map::map_file::MapFile::from_bytes(
        map_text
            .replace("AIR_TAG=2,Airborne cell,AIR", "AIR_TAG=0,Airborne cell,AIR")
            .as_bytes(),
    )
    .unwrap();
    let sim = &mut scenario.runtime.simulation;
    { let __tp = sim.test_parts_mut(); initialize_trigger_definitions(
        &*__tp.session,
        __tp.trigger_runtime,
        &once,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    ) };
    { let __tp = sim.test_parts_mut(); install_authored_cell_trigger_tags(
        &*__tp.session,
        __tp.scenario_rng,
        &*__tp.map.resolved_terrain,
        __tp.trigger_runtime,
        &once,
    ) };
    { let __tp = sim.test_parts_mut(); classify_map_triggers(
        &*__tp.interner,
        &*__tp.session,
        __tp.scenario_rng,
        __tp.houses,
        __tp.trigger_runtime,
        &scenario.runtime.resources.rules,
    ) };
    let cell = sim
        .test_parts().map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity((target.0 as i16, target.1 as i16));
    assert!(cell_trigger_tag_for_test(&sim.test_parts().trigger_runtime, cell).is_some());
    let mut count = 0;
    for _ in 0..64 {
        let output = retail_frame(&mut scenario, Vec::new());
        assert!(output.tick.frame_committed);
        count += output.trigger_effects.into_iter().filter(|effect| {
            matches!(effect, TriggerEffect::LocalizedMessage { csf_label } if csf_label == "Name:JUMPJET")
        }).count();
    }
    assert_eq!(count, 1);
    assert!(
        cell_trigger_tag_for_test(&scenario.runtime.simulation.test_parts().trigger_runtime, cell).is_none()
    );
}

/// A Rocketeer on Dustbowl flies to a cell eight cells away and holds there,
/// then is ordered to attack a conscript eight cells beyond, which it closes
/// on. At cruise speed it takes Fly, in the hold Hover and at each shot
/// FireFly, whose sequence it shows; no airborne frame shows the standing or
/// walking pose. It reaches range still at speed and holds its fire until it
/// is at a tenth of full speed or less (the Infantry fire error's I4). Before
/// this chain, VERA showed its standing Ready frame in the air, and it fired
/// at full speed.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_dustbowl_rocketeer_flies_hovers_and_fires_in_its_airborne_poses() {
    use crate::sim::command::{Command, CommandEnvelope};

    let (mut scenario, rocketeer, x, y) = retail_dustbowl_rocketeer();
    let sim = &mut scenario.runtime.simulation;
    let americans = sim.test_parts_mut().interner.intern("Americans");
    let order = CommandEnvelope::new(
        americans,
        sim.test_parts().session.tick() + 1,
        Command::Move {
            entity_id: rocketeer,
            target_rx: x + 8,
            target_ry: y,
        },
    );
    let mut orders = vec![order];
    let mut flight = Vec::new();
    for _ in 0..240 {
        retail_frame(&mut scenario, std::mem::take(&mut orders));
        flight.push(pose(&scenario.runtime.simulation, rocketeer));
    }
    let airborne = |pose: &Pose| pose.altitude > 0;
    // Cruising at full speed it flies; the frame's sequence is its Doing's.
    let cruise: Vec<_> = flight
        .iter()
        .filter(|pose| pose.phase == 3 && pose.fraction > 52_428)
        .collect();
    assert!(
        !cruise.is_empty(),
        "the flight reached cruise speed: {flight:?}"
    );
    for pose in &cruise {
        assert_eq!(pose.doing, DO_FLY, "{pose:?}");
        assert_eq!(pose.sequence, Some(SequenceKind::Fly), "{pose:?}");
    }
    // Holding over the ordered cell it hovers.
    let held = flight.last().expect("flight frames");
    assert_eq!(held.phase, 2, "{flight:?}");
    assert_eq!(held.doing, DO_HOVER, "{held:?}");
    assert_eq!(held.sequence, Some(SequenceKind::Hover), "{held:?}");
    // No airborne frame shows the standing or walking pose.
    for pose in flight.iter().filter(|pose| airborne(pose)) {
        assert!(
            matches!(pose.sequence, Some(SequenceKind::Fly | SequenceKind::Hover)),
            "airborne pose {pose:?}"
        );
    }

    // Ordered to attack a conscript eight cells beyond its hold, three past
    // its 20mm's range, it closes in, slows and shoots from the hover.
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let conscript = sim
        .spawn_object_with_overlay_registry(
            "E2",
            "Russians",
            x + 16,
            y,
            192,
            &resources.rules,
            resources.rules.overlay_registry(),
        )
        .expect("conscript");
    sim.resolve_type_handles(&resources.rules);
    let attack = CommandEnvelope::new(
        americans,
        sim.test_parts().session.tick() + 1,
        Command::Attack {
            attacker_id: rocketeer,
            target_id: conscript,
        },
    );
    let mut orders = vec![attack];
    let mut shots = Vec::new();
    let mut fight = Vec::new();
    let mut held_by_speed = 0;
    for _ in 0..400 {
        let output = retail_frame(&mut scenario, std::mem::take(&mut orders));
        let sim = &scenario.runtime.simulation;
        let now = pose(sim, rocketeer);
        fight.push(now);
        if now.doing == DO_FIRE_FLY {
            assert_eq!(now.sequence, Some(SequenceKind::FireFly), "{now:?}");
        }
        if now.altitude > 0 {
            assert!(
                !matches!(now.sequence, Some(SequenceKind::Stand | SequenceKind::Walk)),
                "airborne pose {now:?}"
            );
        }
        let Some((target, target_hot)) = sim.test_parts().substrate.entities.get_with_hot(conscript) else {
            break;
        };
        // Within the 20mm's five cells while still faster than a tenth: the
        // Infantry fire error's I4 holds the shot.
        let shooter = sim.test_parts().substrate.entities.get(rocketeer).expect("rocketeer");
        let in_range = shooter.position.rx().abs_diff(target.position.rx()) <= 4
            && shooter.position.ry().abs_diff(target.position.ry()) <= 1;
        if in_range
            && now.fraction > 6553
            && sim
                .test_parts()
                .substrate
                .entities
                .attack_target_of(rocketeer)
                .is_some()
        {
            held_by_speed += 1;
        }
        for event in output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == rocketeer)
        {
            assert_eq!(
                event.target,
                crate::sim::combat::TargetKind::Entity(conscript),
                "the actual discharge targets the conscript"
            );
            shots.push((now, target_hot.health().current()));
        }
    }
    assert!(
        shots.len() >= 2,
        "the Rocketeer shot the conscript: {fight:?}"
    );
    assert!(
        held_by_speed > 0,
        "it reached range still at speed: {fight:?}"
    );
    for (shot, target_health) in &shots {
        // I4 (51C9B8) admits at no more than a tenth of full speed.
        // Infantry51DF70 clears68D before Techno FireAt; caller51BF7B's
        // moving Jumpjet tail521228..52126B then selects Hover below0.8.
        // Native jumpjet_infantry_actions rows376/383 establish that suffix;
        // phase2 retains FireFly. Assign_Target(NULL)0x007079A1 also selects
        // Hover when the killing shot expires the target.
        assert!(shot.fraction <= 6553, "{shot:?}");
        assert!(matches!(shot.phase, 2 | 3), "{shot:?}");
        let (doing, sequence) = if *target_health > 0 && shot.phase == 2 {
            (DO_FIRE_FLY, SequenceKind::FireFly)
        } else {
            (DO_HOVER, SequenceKind::Hover)
        };
        assert_eq!(shot.doing, doing, "{shot:?}");
        assert_eq!(shot.sequence, Some(sequence), "{shot:?}");
    }
    assert!(
        shots.iter().any(|(_, health)| *health <= 0),
        "the Rocketeer killed the conscript: {shots:?}"
    );
    assert!(
        fight.iter().any(|pose| pose.doing == DO_FIRE_FLY),
        "the airborne firing action was displayed: {fight:?}"
    );
    let after = pose(&scenario.runtime.simulation, rocketeer);
    assert_eq!(after.doing, DO_HOVER, "back to its hover: {after:?}");
}

/// A grounded Rocketeer idling on Guard fidgets as native does: its idle turn
/// requests `Do_Action(Idle1 or Idle2)` (`0x0051CEE0`, `0x0051CF42`), and when
/// the fidget has played, the sequencer's default arm turns it to the fidget's
/// facing hint (`0x00520CEB..0x00520D16`; `Idle1=..,S`, `Idle2=..,E`) and
/// returns it to Ready, where it idles again. With the pose alone its fidget
/// never ended, and it never idled again.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn a_grounded_rocketeer_fidgets_and_turns_to_the_fidgets_facing() {
    use crate::sim::movement::infantry_action::{DO_IDLE1, DO_IDLE2, DO_READY};
    let row = serde_json::json!({"doing": DO_READY, "fraction": 0.0, "height": 0,
        "owner": {"phase": 0, "moving": false}});
    let (mut sim, rules, _) = rocketeer_crash_fixture(&row);
    // The crash fixture's rules-free Reveal intentionally skips Techno
    // Unlimbo's idle selection (0x006F6E2A..0x006F6E4F). This live idle test
    // needs the committed Guard that the ordinary rules-bearing owner sets.
    super::techno_ai::techno_unlimbo_idle_mode(
        &mut sim,
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.test_parts()
            .substrate
            .entities
            .mission(1)
            .unwrap()
            .current()
            .known(),
        Some(crate::sim::mission::MissionType::Guard)
    );
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    let mut fidgets = Vec::new();
    let mut playing: Option<i32> = None;
    for _ in 0..3000 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        let entity = sim.test_parts().substrate.entities.get(1).unwrap();
        let doing = entity.mission_leaf.as_infantry().unwrap().doing();
        match (playing, doing) {
            (None, DO_IDLE1 | DO_IDLE2) => {
                assert_eq!(
                    sim.test_parts().substrate
                        .entities
                        .infantry_sprite_pose(1)
                        .map(|pose| pose.0),
                    Some(doing)
                );
                playing = Some(doing);
            }
            (Some(action), DO_READY) => {
                fidgets.push((
                    action,
                    sim.test_parts()
                        .substrate
                        .entities
                        .body_facing_byte(1, sim.test_parts().session.binary_frame() - 1)
                        .unwrap(),
                ));
                playing = None;
            }
            _ => {}
        }
    }
    assert!(fidgets.len() >= 2, "it fidgets again: {fidgets:?}");
    for (action, facing) in &fidgets {
        let hint = if *action == DO_IDLE1 { 128 } else { 64 };
        assert_eq!(*facing, hint, "{fidgets:?}");
    }
}

/// The crash corpus's rules: a Rocketeer (the retail `[JUMPJET]` Jumpjet block
/// and `[RocketeerSequence]`) and an area warhead to shoot it down with;
/// `armed` gives the Rocketeer the shooter's gun.
fn rocketeer_rules_armed(armed: bool) -> crate::rules::ruleset::RuleSet {
    rocketeer_rules(if armed { "Primary=CrashGun\n" } else { "" })
}

/// [`rocketeer_rules_armed`] with `extra` as more `[JUMPJET]` keys.
fn rocketeer_rules(extra: &str) -> crate::rules::ruleset::RuleSet {
    use crate::rules::ini_parser::IniFile;
    let art = IniFile::from_str(
        "[ROCK]\nSequence=RocketeerSequence\nFireUp=2\n\
         [RocketeerSequence]\nReady=0,1,1\nGuard=0,1,1\nProne=86,1,6\nWalk=8,6,6\n\
         FireUp=164,6,6\nDown=260,2,2\nCrawl=86,6,6\nUp=276,2,2\nFireProne=212,6,6\n\
         Idle1=56,15,0,S\nIdle2=71,15,0,E\nDie1=134,15,0\nDie2=149,15,0\nDie3=0,0,0\n\
         Die4=0,0,0\nDie5=0,0,0\nFly=292,6,6\nHover=292,6,6\nFireFly=370,6,6\n\
         Tumble=340,15,0\nAirDeathStart=340,8,0\nAirDeathFalling=348,1,0\n\
         AirDeathFinish=349,6,0\nParadrop=418,1,0\nCheer=419,8,0,E\nPanic=8,6,6\n",
    );
    let mut rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&format!(
            "[General]\nConditionRed=0.25\n\
         [InfantryTypes]\n0=JUMPJET\n\
         [VehicleTypes]\n0=SHOOTER\n\
         [JUMPJET]\nStrength=125\nArmor=flak\nImage=ROCK\nJumpJet=yes\nCrashable=yes\n\
         BalloonHover=yes\nLocomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\n\
         SpeedType=Hover\nMovementZone=Fly\nJumpjetSpeed=30\nJumpjetClimb=20\n\
         JumpjetCrash=25\nJumpjetHeight=500\nJumpjetWobbles=.01\nJumpjetDeviation=1\n\
         JumpjetNoWobbles=yes\nCrashingSound=RocketeerDie\n{}\
         [SHOOTER]\nStrength=100\nPrimary=CrashGun\n\
         [CrashGun]\nDamage=150\nRange=6\nWarhead=CrashWH\n\
         [CrashWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            extra
        )),
        &art,
    )
    .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

/// Rocketeer 1 over cell (52, 52) of a flat 70 x 70 map, in the corpus row's
/// locomotor state, height, Doing and speed fraction, holding that cell's air
/// slot; a Soviet shooter at (40, 40). The Scenario RNG is seeded as the
/// oracle seeds it (31).
fn rocketeer_crash_fixture(
    input: &serde_json::Value,
) -> (super::Simulation, crate::rules::ruleset::RuleSet, u64) {
    use super::lifecycle_tests::install_common_raw_terrain;
    use super::{PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest};
    use crate::map::entities::EntityCategory;
    use crate::sim::house_state::HouseState;
    use crate::util::fixed_math::SimFixed;
    let rules = rocketeer_rules(&format!(
        "{}{}",
        if input["armed"].as_bool().unwrap_or(false) {
            "Primary=CrashGun\n"
        } else {
            ""
        },
        if input["jumpjet_turn"].as_bool().unwrap_or(false) {
            "JumpJetTurn=yes\n"
        } else {
            ""
        },
    ));
    let mut sim = super::Simulation::with_seed(0);
    *sim.test_parts_mut().scenario_rng = crate::sim::rng::SimRng::new(31);
    install_common_raw_terrain(&mut sim, 70, 70, 0, None);
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 64,
        off_fc: 0,
        off_100: 0,
        off_104: 64,
        off_108: 64,
    }));
    sim.set_playfield_size_height_for_test(Some(64));
    // Infantry's walk-or-fly choice (0x005221D0) asks the movement zones.
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.test_parts_mut().session.set_binary_frame_for_test(1000);
    // Both Houses human: the native harness steps objects alone, so no
    // computer House update draws from the Scenario stream.
    for name in ["Americans", "Soviets"] {
        let house = sim.test_parts_mut().interner.intern(name);
        sim.test_parts_mut().houses
            .register(HouseState::new(house, 0, None, true, 0, 10));
    }
    let reveal = |sim: &mut super::Simulation, id: u64, rx: u16, ry: u16| {
        assert!(matches!(
            sim.try_reveal_entity(
                id,
                RevealRequest {
                    position: RevealPosition::new(
                        rx,
                        ry,
                        0,
                        None,
                        SimFixed::from_num(128),
                        SimFixed::from_num(128)
                    ),
                    placement: PlacementEvidence::MarkSucceeded,
                    logic_eligible: true,
                }
            ),
            RevealOutcome::Revealed { .. }
        ));
    };
    assert_eq!(sim.substrate_mut_for_test().allocate_stable_id(), 1);
    let americans = sim.test_parts_mut().interner.intern("Americans");
    let jumpjet = sim.test_parts_mut().interner.intern("JUMPJET");
    let (rocketeer, mut rocketeer_hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        1,
        52,
        52,
        0,
        0,
        americans,
        crate::sim::combat::Health::new(125),
        jumpjet,
        EntityCategory::Infantry,
        0,
        5,
        false,
    );
    rocketeer_hot
        .status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    sim.test_parts_mut()
        .substrate
        .entities
        .insert_pair((rocketeer, rocketeer_hot));
    {
        sim.test_parts_mut().substrate.entities.set_animation_for_test(
            1,
            Some(crate::sim::animation::Animation::new(SequenceKind::Stand)),
        );
        let entity = sim.test_parts_mut().substrate.entities.get_mut(1).unwrap();
        entity.install_infantry_for_test(Some(crate::sim::infantry::InfantryRuntime::new()));
        entity.mission_leaf = crate::sim::mission::leaf::MissionLeafState::for_entity_category(
            EntityCategory::Infantry,
        );
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::from_object_type(
                rules.object("JUMPJET").unwrap(),
                0,
            ),
        );
    }
    reveal(&mut sim, 1, 52, 52);
    sim.remove_entity_occupancy(1);
    let height = input["height"].as_i64().unwrap_or(500) as i32;
    {
        let (entity, mut hot) = sim
            .test_parts_mut()
            .substrate
            .entities
            .hot_slot_mut_for_test(1)
            .unwrap();
        *hot.body_facing_mut() = crate::sim::movement::FacingClass::new(0x4000, 127);
        hot.health_mut().set_for_test(125);
        entity.position.set_exact_z_leptons_for_test(Some(height));
        entity
            .foot_speed
            .set_speed_fraction_native_bits(input["fraction"].as_f64().unwrap_or(0.0).to_bits());
        let loco = entity.locomotor.as_mut().unwrap();
        let runtime = loco.jumpjet_runtime_mut().unwrap();
        let mut flight = runtime.flight();
        flight.facing_mut().snap(0x4000, 1000);
        // The oracle's locomotor holds `JumpjetHeight=` as its target height
        // whatever the row's height (`jumpjet_infantry_actions` ROCKETEER).
        flight.set_target_height_for_test(500);
        *runtime = runtime
            .clone()
            .with_phase_for_test(input["owner"]["phase"].as_i64().unwrap() as i32)
            .with_moving_for_test(input["owner"]["moving"].as_bool().unwrap())
            .with_destination_for_test(crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 })
            .with_flight_for_test(flight);
    }
    sim.add_entity_occupancy(1);
    if height > 0 {
        // This oracle midpoint is already airborne: native takeoff has added
        // its tracker entry before the held-cell slot is established.
        { let __tp = sim.test_parts_owners_mut(); crate::sim::world::Simulation::aircraft_tracker_add(&*__tp.session, __tp.substrate, 1) };
        assert!(sim.substrate_mut_for_test().set_cell_air_slot((52, 52), Some(1)));
    }
    // The row's action, started by Do_Action (forced) as the oracle starts it.
    let doing = input["doing"].as_i64().unwrap() as i32;
    if doing != -1 {
        assert!(sim.infantry_do_action(1, doing, true, &rules).unwrap());
    }
    let shooter_type = sim.test_parts_mut().interner.intern("SHOOTER");
    let soviets = sim.test_parts_mut().interner.intern("Soviets");
    let shooter = sim.substrate_mut_for_test().allocate_stable_id();
    let (entity, mut entity_hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        shooter,
        40,
        40,
        0,
        0,
        soviets,
        crate::sim::combat::Health::new(100),
        shooter_type,
        EntityCategory::Unit,
        0,
        5,
        true,
    );
    entity_hot
        .status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    sim.test_parts_mut()
        .substrate
        .entities
        .insert_pair((entity, entity_hot));
    reveal(&mut sim, shooter, 40, 40);
    sim.resolve_type_handles(&rules);
    (sim, rules, shooter)
}

#[test]
fn a_shot_down_rocketeer_finishes_on_the_fixed_bridge_deck() {
    use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
    use crate::sim::movement::infantry_action::DO_AIR_DEATH_FINISH;

    let input = serde_json::json!({
        "doing": 23,
        "height": 1080,
        "owner": {"phase": 2, "moving": true},
    });
    let (mut sim, rules, shooter) = rocketeer_crash_fixture(&input);
    let terrain = sim.test_parts_mut().map.resolved_terrain.as_mut().unwrap();
    terrain.cell_mut_for_test(52, 52).unwrap().level = 2;
    let anchor = terrain.native_cell_identity((52, 52));
    terrain.set_authored_high_bridge_deck(anchor, 10);
    terrain.apply_runtime_bridge_mark_stamp(
        BridgeFlagStamp::new((52, 52), 0, true),
        BridgeStampFamily::Nesw,
    );
    shoot_the_rocketeer(&mut sim, &rules, shooter);
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    for frame in 1001..=1030 {
        sim.test_parts_mut().session.set_binary_frame_for_test(frame);
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        let rocketeer = sim.test_parts_mut().substrate.entities.get(1).unwrap();
        if rocketeer.mission_leaf.as_infantry().unwrap().doing() == DO_AIR_DEATH_FINISH {
            assert_eq!(rocketeer.position.exact_z_leptons(), Some(1040));
            return;
        }
    }
    panic!("the shot-down Rocketeer did not reach AirDeathFinish");
}

/// Kill Rocketeer 1 through the production receiver: one lethal direct hit.
fn shoot_the_rocketeer(
    sim: &mut super::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    shooter: u64,
) {
    let soviets = sim.test_parts_mut().interner.intern("Soviets");
    let warhead = sim.test_parts_mut().interner.intern("CrashWH");
    let health = sim.test_parts().substrate.entities.health(1).unwrap().current();
    sim.commit_direct_damage_receiver(
        rules,
        None,
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            1,
            health + 100,
            0,
            shooter,
            Some(soviets),
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        ),
        &mut crate::sim::world::FrameEffects::default(),
    );
}

fn scenario_draws(before: i32, after: i32) -> i32 {
    (after - before).rem_euclid(97)
}

/// Parity with `tools/spatial_oracle/jumpjet_infantry_crash.json`: a
/// Rocketeer shot down through the production receiver stops its locomotor
/// as often as the native kill (one Scenario draw each: 10 from Hover or
/// Cheer, 11 from Fly, FireFly or no action), keeps its action and crash
/// latch as native does, and then, through `advance_tick`, falls,
/// plays AirDeathStart, lands in AirDeathFinish at Health 1 and is removed
/// on the native frame. Below twice the level height its Mark lists it in
/// its cell, as native's does; Update's own Mark bracket keeps it out of the
/// cell top it falls toward. A second kill in the fall draws 10 more and one at
/// its landing (the Health-0 re-entry into Stop_Driver); a fall from 1200
/// leptons outlasts AirDeathStart, plays AirDeathFalling and takes the default
/// arm to Hover before it lands; a grounded kill crashes nothing and draws
/// nothing. Every frame, Assign_Target refuses the faller exactly while its
/// native action is a death action (`0x006FCF2D`): a Cheer faller stays a
/// target.
///
/// Not compared: the Scenario draws of the fall's other frames. VERA's also
/// carry the faller's Guard mission, which native runs too (InfantryClass::AI
/// calls FootClass::AI at any Health, `0x0051BC9D`) but the oracle does not.
#[test]
#[ignore = "slow; CI runs it"]
fn a_shot_down_rocketeer_falls_like_the_native_crash() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/jumpjet_infantry_crash.json",
    ))
    .expect("corpus parses");
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    for row in corpus.as_array().expect("rows") {
        let name = row["name"].as_str().unwrap();
        let input = &row["input"];
        let output = &row["output"];
        let (mut sim, rules, shooter) = rocketeer_crash_fixture(input);
        let kill = |sim: &mut super::Simulation, native: &serde_json::Value, label: &str| {
            let before = sim.test_parts().scenario_rng.logical_view().index_a;
            shoot_the_rocketeer(sim, &rules, shooter);
            let after = sim.test_parts().scenario_rng.logical_view().index_a;
            let steps = native.as_array().unwrap();
            let native_before = if label == "kill" {
                output["before"]["scenario_rng"][0].as_i64().unwrap() as i32
            } else {
                steps[0]["after"]["scenario_rng"][0].as_i64().unwrap() as i32
                    - steps[0]["events"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|event| event[0] == "stop_moving")
                        .count() as i32
            };
            let native_after = steps.last().unwrap()["after"]["scenario_rng"][0]
                .as_i64()
                .unwrap() as i32;
            assert_eq!(
                scenario_draws(before, after),
                scenario_draws(native_before, native_after),
                "{name}: {label} Scenario draws"
            );
            steps.last().unwrap()["accepted"].as_bool().unwrap()
        };
        let accepted = kill(&mut sim, &output["kills"][0], "kill");
        let entity = sim.test_parts().substrate.entities.get_with_hot(1);
        if !accepted {
            // A refused crash: InfantryExplode, then UnInit.
            assert!(
                entity.is_none_or(|(_, hot)| !hot.status().is_object_alive()),
                "{name}: refused crash removes it"
            );
            continue;
        }
        let (entity, hot) = entity.expect("a crashing Rocketeer stays");
        let crash = output["kills"][0].as_array().unwrap().last().unwrap()["after"].clone();
        assert!(
            entity.crash.is_crashing() && !hot.status().is_dying(),
            "{name}"
        );
        assert_eq!(hot.health().current(), 0, "{name}");
        assert_eq!(
            i64::from(entity.mission_leaf.as_infantry().unwrap().doing()),
            crash["doing"].as_i64().unwrap(),
            "{name}: Doing after the kill"
        );
        let frames = output["frames"].as_array().unwrap();
        let second = input["second_kill_frame"]
            .as_u64()
            .map(|frame| frame as usize);
        let index_after = |kill: &serde_json::Value| {
            kill.as_array().unwrap().last().unwrap()["after"]["scenario_rng"][0]
                .as_i64()
                .unwrap() as i32
        };
        let mut native_before = index_after(&output["kills"][0]);
        for (index, expected) in frames.iter().enumerate() {
            // The native harness kills between visits, then increments its
            // absolute frame before frame_step. advance_tick commits its
            // frame after the visit; align inputs rather than retiming Stage.
            sim.test_parts_mut().session.set_binary_frame_for_test(1000 + index as u32);
            if second == Some(index) {
                kill(&mut sim, &output["kills"][1], "second kill");
                native_before = index_after(&output["kills"][1]);
            }
            sim.test_parts_mut().session.set_binary_frame_for_test(1001 + index as u32);
            let before = sim.test_parts_mut().scenario_rng.logical_view().index_a;
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            let native_after = expected["scenario_rng"][0].as_i64().unwrap() as i32;
            let draws = (
                scenario_draws(before, sim.test_parts().scenario_rng.logical_view().index_a),
                scenario_draws(native_before, native_after),
            );
            native_before = native_after;
            let events = expected["events"].as_array().unwrap();
            let removed = events.iter().any(|event| event == "uninit");
            let entity = sim
                .test_parts()
                .substrate
                .entities
                .get_with_hot(1)
                .filter(|(_, hot)| hot.status().is_object_alive());
            if removed {
                assert!(entity.is_none(), "{name}: removed on frame {index}");
                break;
            }
            let (entity, hot) = entity.unwrap_or_else(|| panic!("{name}: alive on frame {index}"));
            let at = format!("{name}: frame {index}");
            assert_eq!(
                i64::from(entity.mission_leaf.as_infantry().unwrap().doing()),
                expected["doing"].as_i64().unwrap(),
                "{at}: Doing"
            );
            assert_eq!(
                i64::from(hot.stage().value()),
                expected["stage"].as_i64().unwrap(),
                "{at}: stage"
            );
            assert_eq!(
                i64::from(hot.health().current()),
                expected["health"].as_i64().unwrap(),
                "{at}: Health"
            );
            assert_eq!(
                i64::from(entity.position.exact_z_leptons().unwrap()),
                expected["coord"][2].as_i64().unwrap(),
                "{at}: height"
            );
            assert_eq!(
                sim.test_parts().substrate
                    .occupancy
                    .get(entity.position.rx(), entity.position.ry())
                    .is_some_and(|cell| {
                        cell.iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
                            .any(|object| object.entity_id == 1)
                    }),
                expected["listed"].as_bool().unwrap(),
                "{at}: in its cell's ground list"
            );
            // The landing: at Health 0 its forced AirDeathFinish re-enters
            // Stop_Driver (`0x0051DA96`), one Stop_Moving and one draw.
            if events.iter().any(|event| event[0] == "set_height") {
                assert_eq!(draws.0, draws.1, "{at}: landing Scenario draws");
            }
            let native_doing = expected["doing"].as_i64().unwrap() as i32;
            assert_eq!(
                crate::sim::mission::concrete_effects::assign_target_commits(
                    &sim.test_parts().substrate.entities,
                    sim.test_parts().terrain_objects.objects(),
                    Some(crate::sim::combat::TargetKind::Entity(1)),
                ),
                expected["health"].as_i64() != Some(0)
                    && !crate::sim::movement::infantry_action::in_death_sequence(native_doing),
                "{at}: a target"
            );
        }
    }
}

/// A grounded Rocketeer ordered away clears his sub-cell as he lifts off:
/// Update's grounded reset hands the ground he leaves to his raw REMOVE
/// receiver (vtable `+0xF4`, `0x0054D407..0x0054D438`), Infantry's
/// `0x00521850`. His Mark never writes that bit (`0x0047EAFE`).
#[test]
fn a_rocketeer_lifting_off_clears_his_sub_cell() {
    use crate::sim::command::Command;
    let input = serde_json::json!({
        "doing": 0,
        "height": 0,
        "owner": {"phase": 0, "moving": false},
    });
    let (mut sim, rules, _) = rocketeer_crash_fixture(&input);
    assert_eq!(sim.test_parts_mut().substrate.raw_cell_occupation.ground_bits(52, 52), 0x01);
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: 1,
            target_rx: 60,
            target_ry: 52,
        },
        Some(&rules),
    ));
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    let rocketeer = sim.test_parts().substrate.entities.get(1).unwrap();
    assert!(
        rocketeer.position.exact_z_leptons().unwrap() > 0,
        "he lifted off"
    );
    assert_eq!(sim.test_parts().substrate.raw_cell_occupation.ground_bits(52, 52), 0);
}

/// Retail's `JumpJet=` infantry all set `HoverAttack=` (production reader over
/// retail `rulesmd.ini`), which keeps the setter's Walk piggyback arms
/// (`0x0051AD1F..0x0051B1CA`, a RESIDUAL on `assign_infantry_destination`)
/// dormant.
#[test]
fn retail_jumpjet_infantry_all_hover_attack() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let jumpjets: Vec<&str> = rules
        .infantry_ids
        .iter()
        .map(String::as_str)
        .filter(|id| rules.object(id).is_some_and(|object| object.jumpjet))
        .collect();
    assert_eq!(jumpjets, ["JUMPJET", "LUNR"]);
    for id in jumpjets {
        assert!(rules.object(id).unwrap().hover_attack, "{id}");
    }
}

/// A Rocketeer shot down past the map's `Size=` diamond still lands and is
/// removed, without Fix Original Gameplay Bugs: State 5 drops him by
/// `JumpjetCrash=` only over a cell `In_Bounds` admits (`0x0054CBC2`), but
/// Update's descent lowers him wherever he is (`ObjectClass::SetHeight @
/// 0x005F6060` has no bounds test), so he falls more slowly and the impact
/// (`0x0054CC16`) still meets the ground. Unlike the Fly wreck
/// (`crash_tests`), the Jumpjet crash has nothing for the switch to fix.
#[test]
fn a_rocketeer_shot_down_off_the_map_still_lands() {
    let removed_on = |off_map: bool| {
        let input = serde_json::json!({
            "doing": 23,
            "fraction": 0.0,
            "owner": {"phase": 2, "moving": true},
        });
        let (mut sim, rules, shooter) = rocketeer_crash_fixture(&input);
        if off_map {
            // The diamond's far diagonal x + y = 64 + 2 * 10 = 84 is short
            // of (52, 52).
            sim.set_playfield_size_height_for_test(Some(10));
            assert!(!sim.map_cell_in_bounds((52, 52)));
        }
        shoot_the_rocketeer(&mut sim, &rules, shooter);
        assert!(
            sim.test_parts()
                .substrate
                .entities
                .get(1)
                .unwrap()
                .crash
                .is_crashing()
        );
        let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
        (1001..=1300).find(|&frame| {
            sim.test_parts_mut()
                .session
                .set_binary_frame_for_test(frame);
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            !sim.test_parts()
                .substrate
                .entities
                .hot_of(1)
                .is_some_and(|hot| hot.status().lifecycle().object_alive())
        })
    };
    let over = removed_on(false).expect("a Rocketeer shot down over the map is removed");
    let past = removed_on(true).expect("a Rocketeer shot down off the map is removed");
    assert!(
        past > over,
        "off the map only Update's descent brings him down"
    );
}
