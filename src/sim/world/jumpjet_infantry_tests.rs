//! Production checks of a Jumpjet infantryman's airborne actions
//! (`sim::movement::infantry_action`) on a retail map.

use crate::sim::animation::SequenceKind;
use crate::sim::movement::infantry_action::{DO_FIRE_FLY, DO_FLY, DO_HOVER};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::trigger_runtime::cell_trigger_tag_for_test;
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_authored_cell_trigger_tags;
use crate::sim::world::display_registry::entity_display_layer;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::remove_entity_occupancy;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load;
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
    let entity = sim.substrate.entities.get(id).expect("rocketeer");
    let locomotor = entity.locomotor.as_ref().expect("locomotor");
    Pose {
        phase: locomotor.jumpjet_runtime().expect("Jumpjet").phase(),
        fraction: entity.foot_speed.applied_fraction().to_bits(),
        doing: entity.mission_leaf.as_infantry().expect("Infantry").doing(),
        // The Doing owns an infantryman's sequence (`infantry_sprite_pose`).
        sequence: entity
            .infantry_sprite_pose()
            .and_then(|(doing, _)| crate::rules::infantry_sequence::action_kind(doing)),
        altitude: crate::sim::movement::air_movement::current_fly_height(
            entity,
            sim.resolved_terrain.as_ref(),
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
                .expect("set RA2_DIR or provide config.toml for this ignored test")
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
        let house = sim.interner.intern(name);
        sim.houses.get_or_register_for_test(house, || {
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
            let terrain = sim.resolved_terrain.as_ref()?;
            let level = terrain.cell(x, y)?.level;
            let open = (x.checked_sub(4)?..=x + 16).all(|cx| {
                (y - 1..=y + 1).all(|cy| {
                    crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                        (i32::from(cx), i32::from(cy)),
                        *sim.playfield_bounds,
                        Some(terrain),
                    ) && terrain.cell(cx, cy).is_some_and(|cell| {
                        cell.level == level
                            && cell.speed_costs.foot.is_some_and(|cost| !cost.is_zero())
                    }) && grid.cell(cx, cy).is_some_and(|cell| cell.ground_walkable)
                        && sim.substrate.raw_cell_occupation.ground_bits(cx, cy) == 0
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
        let owner_id = sim.interner.intern(owner);
        let plant_type = resources.rules.object(plant).expect("retail power plant");
        (20..120_u16)
            .flat_map(|py| (20..120_u16).map(move |px| (px, py)))
            .filter(|&(px, py)| px.abs_diff(x + 8).max(py.abs_diff(y)) >= 24)
            .find_map(|(px, py)| {
                crate::sim::build_site::can_place_building_at(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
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
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &resources.rules);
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
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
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
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    );
    install_authored_cell_trigger_tags(
        &sim.session,
        &mut sim.scenario_rng,
        &sim.resolved_terrain,
        &mut sim.trigger_runtime,
        &map,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &scenario.runtime.resources.rules,
    );
    let americans = sim.interner.intern("Americans");
    let mut orders = vec![CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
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
    let entity = sim.substrate.entities.get(actor).unwrap();
    assert_eq!((entity.position.rx(), entity.position.ry()), target);
    assert_eq!(pose(sim, actor).phase, 2, "the real Move finishes in hold");
    assert!(entity.lifecycle.cell_marked());
    assert!(crate::sim::movement::air_movement::is_high_flying(
        entity,
        sim.resolved_terrain.as_ref(),
        Some((&scenario.runtime.resources.rules, &sim.interner)),
    ));
    let saved = GameSnapshot::save(sim, 0, 0, "Airborne cell", 0);
    let mut histories = Vec::new();
    for restore in [false, true] {
        if restore {
            let mut loaded = GameSnapshot::load(&saved).unwrap().sim;
            loaded.bind_shared_cell_dummy(crate::map::resolved_terrain::SharedCellDummy::fresh());
            reconstruct_cellclass_dummy_for_map_resize(
                &mut loaded.substrate.raw_cell_occupation,
                &mut loaded.substrate.base_reservations,
                loaded.resolved_terrain.as_ref(),
                &loaded.shared_cell_dummy,
                &mut loaded.trigger_runtime,
            );
            loaded.restore_after_snapshot_load().unwrap();
            let resources = &scenario.runtime.resources;
            rebuild_caches_after_load(
                &mut loaded.interner,
                &loaded.terrain_objects,
                &mut loaded.resolved_terrain,
                &loaded.shared_cell_dummy,
                &mut loaded.bridge_explosions,
                &mut loaded.metallic_debris,
                &mut loaded.terrain_speed_config,
                scenario
                    .runtime
                    .simulation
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
            resolve_type_handles(
                &mut loaded.interner,
                &mut loaded.rule_handles,
                &resources.rules,
            );
            scenario.runtime.replace_simulation(loaded);
        }
        let mut messages = Vec::new();
        for _ in 0..64 {
            let frame = scenario.runtime.simulation.session.binary_frame();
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
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &once,
        &crate::rules::team_ai_ini::TeamAiIniRegistry::default(),
        None,
        None,
        None,
    );
    install_authored_cell_trigger_tags(
        &sim.session,
        &mut sim.scenario_rng,
        &sim.resolved_terrain,
        &mut sim.trigger_runtime,
        &once,
    );
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &scenario.runtime.resources.rules,
    );
    let cell = sim
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity((target.0 as i16, target.1 as i16));
    assert!(cell_trigger_tag_for_test(&sim.trigger_runtime, cell).is_some());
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
        cell_trigger_tag_for_test(&scenario.runtime.simulation.trigger_runtime, cell).is_none()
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
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_rocketeer_flies_hovers_and_fires_in_its_airborne_poses() {
    use crate::sim::command::{Command, CommandEnvelope};

    let (mut scenario, rocketeer, x, y) = retail_dustbowl_rocketeer();
    let sim = &mut scenario.runtime.simulation;
    let americans = sim.interner.intern("Americans");
    let order = CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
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
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &resources.rules);
    let attack = CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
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
        let Some(target) = sim.substrate.entities.get(conscript) else {
            break;
        };
        // Within the 20mm's five cells while still faster than a tenth: the
        // Infantry fire error's I4 holds the shot.
        let shooter = sim.substrate.entities.get(rocketeer).expect("rocketeer");
        let in_range = shooter.position.rx().abs_diff(target.position.rx()) <= 4
            && shooter.position.ry().abs_diff(target.position.ry()) <= 1;
        if in_range && now.fraction > 6553 && shooter.attack_target.target().is_some() {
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
            shots.push((now, target.health.current()));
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

/// A Rocketeer parked over Dustbowl after a Move order engages the enemies
/// that come within its range. It stays on Move, as native's
/// `FootClass::Mission_Move @ 0x004D4200` keeps a NavCom that is its own cell,
/// and native's passive acquire gate passes a `BalloonHover=` Foot parked on
/// its NavCom's cell (`TechnoClass::PassiveAcquireGate @ 0x00709290`,
/// `0x00709301..0x00709360`), so its passive scan picks a target and it
/// shoots. Before this chain, VERA's gate refused every Move but a team's,
/// and a parked Rocketeer never fired.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_parked_rocketeer_engages_nearby_enemies() {
    use crate::sim::command::{Command, CommandEnvelope};

    let (mut scenario, rocketeer, x, y) = retail_dustbowl_rocketeer();
    let sim = &mut scenario.runtime.simulation;
    let americans = sim.interner.intern("Americans");
    let park = CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: rocketeer,
            target_rx: x + 8,
            target_ry: y,
        },
    );
    let mut orders = vec![park];
    for _ in 0..240 {
        retail_frame(&mut scenario, std::mem::take(&mut orders));
    }
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let parked = sim.substrate.entities.get(rocketeer).expect("rocketeer");
    let move_mission = parked.mission.current();
    assert_eq!(
        move_mission.known(),
        Some(crate::sim::mission::MissionType::Move),
        "parked on Move"
    );
    assert_eq!(
        parked.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::cell(
            parked.position.rx(),
            parked.position.ry()
        )),
        "parked on its NavCom's cell"
    );
    assert!(parked.attack_target.target().is_none());
    // A conscript three cells beyond the hold, the only enemy within its
    // 20mm's range.
    let conscript = sim
        .spawn_object_with_overlay_registry(
            "E2",
            "Russians",
            x + 11,
            y,
            192,
            &resources.rules,
            resources.rules.overlay_registry(),
        )
        .expect("conscript");
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &resources.rules);
    let mut shots = Vec::new();
    for _ in 0..300 {
        let output = retail_frame(&mut scenario, Vec::new());
        let sim = &scenario.runtime.simulation;
        let entity = sim.substrate.entities.get(rocketeer).expect("rocketeer");
        assert_eq!(entity.mission.current(), move_mission, "it stays on Move");
        for event in output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == rocketeer)
        {
            shots.push((event.target, pose(sim, rocketeer)));
        }
        if sim.substrate.entities.get(conscript).is_none() {
            break;
        }
    }
    assert!(shots.len() >= 2, "the parked Rocketeer fires: {shots:?}");
    for (target, pose) in &shots {
        assert!(
            *target == crate::sim::combat::TargetKind::Entity(conscript),
            "it shoots the conscript: {shots:?}"
        );
        assert!(
            matches!(pose.doing, DO_FIRE_FLY | DO_HOVER),
            "from its hover: {shots:?}"
        );
    }
    let sim = &scenario.runtime.simulation;
    assert!(
        sim.substrate
            .entities
            .get(conscript)
            .is_none_or(|entity| entity.health.current() < 125),
        "the conscript is hit"
    );
}

/// Through the production frame: a Rocketeer ordered to a cell four cells
/// east parks there on Move with its NavCom on its own cell (native
/// `FootClass::Mission_Move @ 0x004D4200` keeps Move while the NavCom is set),
/// and when an enemy stands three cells beyond, its passive scan acquires it
/// through the gate's Move arm (`0x00709301..0x00709360`) and it fires, still
/// parked and on Move. Before, the gate refused every Move but a team's.
#[test]
fn a_parked_rocketeer_scans_and_fires_on_move() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::mission::MissionType;
    let row = serde_json::json!({"doing": DO_HOVER, "fraction": 0.0, "armed": true,
        "owner": {"phase": 2, "moving": false}});
    let (mut sim, rules, shooter) = rocketeer_crash_fixture(&row);
    // The player has seen the enemy: the campaign scan gate needs +0x41B.
    crate::sim::arena_fixture::discover(&mut sim, shooter);
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    let americans = sim.interner.intern("Americans");
    let order = CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: 1,
            target_rx: 56,
            target_ry: 52,
        },
    );
    let mut orders = vec![order];
    let mut parked = false;
    for _ in 0..300 {
        sim.advance_tick(
            &std::mem::take(&mut orders),
            Some(&rules),
            Some(&grid),
            None,
            67,
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        let runtime = entity
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap();
        if entity.position.rx() == 56
            && runtime.phase() == 2
            && entity.navigation.nav_com()
                == Some(crate::sim::components::NavTargetRef::cell(56, 52))
        {
            parked = true;
            break;
        }
    }
    assert!(parked, "the Rocketeer parks on its NavCom's cell");
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(entity.mission.current().known(), Some(MissionType::Move));
    assert!(entity.attack_target.target().is_none());
    // The shooter steps three cells east of the hold.
    remove_entity_occupancy(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        shooter,
    );
    {
        let enemy = sim.substrate.entities.get_mut(shooter).unwrap();
        enemy.position.set_rx_for_test(59);
        enemy.position.set_ry_for_test(52);
    }
    sim.add_entity_occupancy(shooter);
    let rearm = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .seldom
        .rearm_timer
        .timer();
    let mut acquired = false;
    let mut fired = false;
    for _ in 0..120 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        let Some(entity) = sim.substrate.entities.get(1) else {
            break;
        };
        assert_eq!(entity.mission.current().known(), Some(MissionType::Move));
        acquired |=
            entity.attack_target.target() == Some(crate::sim::combat::TargetKind::Entity(shooter));
        fired |= entity.seldom.rearm_timer.timer() != rearm;
        if fired {
            break;
        }
    }
    assert!(acquired, "the parked Rocketeer acquires the enemy");
    assert!(fired, "and fires at it");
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
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .mission
            .current()
            .known(),
        Some(crate::sim::mission::MissionType::Guard)
    );
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    let mut fidgets = Vec::new();
    let mut playing: Option<i32> = None;
    for _ in 0..3000 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        let entity = sim.substrate.entities.get(1).unwrap();
        let doing = entity.mission_leaf.as_infantry().unwrap().doing();
        match (playing, doing) {
            (None, DO_IDLE1 | DO_IDLE2) => {
                assert_eq!(
                    entity.infantry_sprite_pose().map(|pose| pose.0),
                    Some(doing)
                );
                playing = Some(doing);
            }
            (Some(action), DO_READY) => {
                fidgets.push((
                    action,
                    entity.body_facing_byte(sim.session.binary_frame() - 1),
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

/// One frame of a shot-down Rocketeer: the Pose, Health, crash latch, and the
/// anims and Rocketeer sounds the frame produced.
#[derive(Debug)]
struct Fall {
    pose: Option<Pose>,
    health: i32,
    crashing: bool,
    rearm: Option<crate::sim::timer::CdTimer>,
    anims: Vec<String>,
    crash_sounds: usize,
}

/// A Rocketeer holding over Dustbowl is shot down by a Flak Track six cells
/// east. The killing hit builds `InfantryExplode=` (S_BANG34) where it hovers
/// and leaves it alive at Health 0; its `CrashingSound=` (RocketeerDie) plays
/// once. From the next frame it plays AirDeathStart at Health 1 and falls
/// from its 500-lepton hover to the ground, where it plays AirDeathFinish and
/// is removed without a body: the crash corpus's frames (a landing 12 frames
/// after the kill, removal 18 after that). The Flak Track never targets it
/// again (Assign_Target refuses a death action), and the faller never fires
/// (the Infantry fire error's I1). Before this chain, VERA removed it at the
/// hit.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_shot_down_rocketeer_falls_and_leaves_no_body() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::movement::infantry_action::{DO_AIR_DEATH_FINISH, DO_AIR_DEATH_START};

    let (mut scenario, rocketeer, x, y) = retail_dustbowl_rocketeer();
    let sim = &mut scenario.runtime.simulation;
    let americans = sim.interner.intern("Americans");
    let hold = CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: rocketeer,
            target_rx: x + 8,
            target_ry: y,
        },
    );
    let mut orders = vec![hold];
    for _ in 0..240 {
        retail_frame(&mut scenario, std::mem::take(&mut orders));
    }
    let held = pose(&scenario.runtime.simulation, rocketeer);
    assert_eq!((held.phase, held.doing), (2, DO_HOVER), "{held:?}");

    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let flak = sim
        .spawn_object("HTK", "Russians", x + 14, y + 1, 192, &resources.rules)
        .expect("Flak Track");
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &resources.rules);
    let russians = sim.interner.intern("Russians");
    let attack = CommandEnvelope::new(
        russians,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: flak,
            target_id: rocketeer,
        },
    );
    let mut orders = vec![attack];
    let mut seen: std::collections::BTreeSet<_> =
        sim.substrate.anims.iter().map(|(id, _)| *id).collect();
    let mut frames: Vec<Fall> = Vec::new();
    let mut flak_targets = Vec::new();
    for _ in 0..900 {
        let output = retail_frame(&mut scenario, std::mem::take(&mut orders));
        let sim = &scenario.runtime.simulation;
        let anims = sim
            .substrate
            .anims
            .iter()
            .filter(|(id, _)| seen.insert(**id))
            .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_string())
            .collect();
        let crash_sounds = output
            .sound_events
            .iter()
            .filter(|event| {
                matches!(event, super::SimSoundEvent::AnimationStarted { anim_id, sound_id, .. }
                    if *anim_id == rocketeer && sound_id.name_in(&scenario.runtime.resources.rules) == "RocketeerDie")
            })
            .count();
        let entity = sim
            .substrate
            .entities
            .get(rocketeer)
            .filter(|entity| entity.lifecycle.object_alive());
        frames.push(Fall {
            pose: entity.map(|_| pose(sim, rocketeer)),
            health: entity.map_or(0, |entity| entity.health.current()),
            crashing: entity.is_some_and(|entity| entity.crash.is_crashing()),
            rearm: entity.map(|entity| entity.seldom.rearm_timer.timer()),
            anims,
            crash_sounds,
        });
        flak_targets.push(
            sim.substrate
                .entities
                .get(flak)
                .and_then(|entity| entity.attack_target.target()),
        );
        if entity.is_none() {
            break;
        }
    }
    let kill = frames
        .iter()
        .position(|frame| frame.crashing)
        .unwrap_or_else(|| panic!("the Flak Track shot the Rocketeer down: {frames:#?}"));
    let at_kill = &frames[kill];
    let kill_pose = at_kill.pose.expect("it stays at the hit");
    assert_eq!(at_kill.health, 0, "{at_kill:?}");
    assert_eq!(kill_pose.altitude, 500, "killed in its hover: {at_kill:?}");
    assert_eq!(
        at_kill
            .anims
            .iter()
            .filter(|name| *name == "S_BANG34")
            .count(),
        1,
        "InfantryExplode at the hit: {at_kill:?}"
    );
    assert!(frames[..kill].iter().all(|frame| frame.pose.is_some()));
    // The crash corpus (`jumpjet_infantry_crash.json`): frames 0..=10 fall in
    // AirDeathStart, frame 11 lands in AirDeathFinish, frame 29 UnInits.
    let fall = &frames[kill + 1..];
    assert_eq!(fall.len(), 30, "removed on the corpus frame: {fall:#?}");
    let mut last_height = kill_pose.altitude;
    for (index, frame) in fall.iter().enumerate() {
        if index == 29 {
            assert!(frame.pose.is_none(), "removed: {frame:?}");
            break;
        }
        let now = frame.pose.expect("falling");
        let expected = if index < 11 {
            (DO_AIR_DEATH_START, SequenceKind::AirDeathStart)
        } else {
            (DO_AIR_DEATH_FINISH, SequenceKind::AirDeathFinish)
        };
        assert_eq!(
            (now.doing, now.sequence),
            (expected.0, Some(expected.1)),
            "frame {index}: {frame:?}"
        );
        assert_eq!(frame.health, 1, "frame {index}: {frame:?}");
        if index < 11 {
            assert!(
                now.altitude < last_height && now.altitude > 0,
                "frame {index}: {frame:?}"
            );
        } else {
            assert_eq!(now.altitude, 0, "frame {index}: {frame:?}");
        }
        last_height = now.altitude;
        // The faller never fires.
        assert_eq!(frame.rearm, fall[0].rearm, "frame {index}: {frame:?}");
    }
    // No body (`DeadBodies=` is Die1..5's) and no second explosion.
    let general = &scenario.runtime.resources.rules.general;
    for frame in fall {
        for name in &frame.anims {
            assert!(
                name != "S_BANG34"
                    && !general
                        .dead_bodies
                        .iter()
                        .any(|body| body.eq_ignore_ascii_case(name)),
                "{frame:?}"
            );
        }
    }
    // The crash sound plays once, following the Rocketeer.
    assert_eq!(
        frames.iter().map(|frame| frame.crash_sounds).sum::<usize>(),
        1,
        "{frames:#?}"
    );
    // After the hit nothing targets the faller.
    for target in &flak_targets[kill + 1..] {
        assert_ne!(
            *target,
            Some(crate::sim::combat::TargetKind::Entity(rocketeer)),
            "{flak_targets:?}"
        );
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
    *sim.scenario_rng = crate::sim::rng::SimRng::new(31);
    install_common_raw_terrain(&mut sim, 70, 70, 0, None);
    *sim.playfield_bounds = Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 64,
        off_fc: 0,
        off_100: 0,
        off_104: 64,
        off_108: 64,
    });
    *sim.playfield_size_height = Some(64);
    // Infantry's walk-or-fly choice (0x005221D0) asks the movement zones.
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim.session.set_binary_frame_for_test(1000);
    // Both Houses human: the native harness steps objects alone, so no
    // computer House update draws from the Scenario stream.
    for name in ["Americans", "Soviets"] {
        let house = sim.interner.intern(name);
        sim.houses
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
    assert_eq!(sim.substrate.allocate_stable_id(), 1);
    let americans = sim.interner.intern("Americans");
    let jumpjet = sim.interner.intern("JUMPJET");
    let mut rocketeer = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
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
    rocketeer.lifecycle.set_in_limbo_for_test(true);
    sim.substrate.entities.insert(rocketeer);
    {
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.animation = Some(crate::sim::animation::Animation::new(SequenceKind::Stand));
        entity.infantry = Some(crate::sim::infantry::InfantryRuntime::new());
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
    remove_entity_occupancy(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        1,
    );
    let height = input["height"].as_i64().unwrap_or(500) as i32;
    {
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.health.set_for_test(125);
        entity.position.set_exact_z_leptons_for_test(Some(height));
        entity.body_facing = crate::sim::movement::FacingClass::new(0x4000, 127);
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
        crate::sim::world::Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, 1);
        assert!(sim.substrate.set_cell_air_slot((52, 52), Some(1)));
    }
    // The row's action, started by Do_Action (forced) as the oracle starts it.
    let doing = input["doing"].as_i64().unwrap() as i32;
    if doing != -1 {
        assert!(
            sim.infantry_do_action(
                1,
                doing,
                true,
                &rules,
                &mut crate::sim::world::FrameEffects::default()
            )
            .unwrap()
        );
    }
    let shooter_type = sim.interner.intern("SHOOTER");
    let soviets = sim.interner.intern("Soviets");
    let shooter = sim.substrate.allocate_stable_id();
    let mut entity = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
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
    entity.lifecycle.set_in_limbo_for_test(true);
    sim.substrate.entities.insert(entity);
    reveal(&mut sim, shooter, 40, 40);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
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
    let terrain = sim.resolved_terrain.as_mut().unwrap();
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
        sim.session.set_binary_frame_for_test(frame);
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        let rocketeer = sim.substrate.entities.get(1).unwrap();
        if rocketeer.mission_leaf.as_infantry().unwrap().doing() == DO_AIR_DEATH_FINISH {
            assert_eq!(rocketeer.position.exact_z_leptons(), Some(1040));
            return;
        }
    }
    panic!("the shot-down Rocketeer did not reach AirDeathFinish");
}

/// Update's facing tail (`0x0054D60D..0x0054D692`): hovering in state 2 with a
/// TarCom, a `JumpJetTurn=` infantryman's locomotor Facing takes the direction
/// to it (`0x005F3DB0`) and PrimaryFacing keeps its own. Without the key the
/// locomotor Facing keeps its heading, which PrimaryFacing copies.
#[test]
fn a_hovering_jumpjet_turn_infantryman_aims_his_locomotor_at_his_target() {
    for jumpjet_turn in [true, false] {
        let input = serde_json::json!({
            "doing": 0,
            "jumpjet_turn": jumpjet_turn,
            "owner": {"phase": 2, "moving": true},
        });
        let (mut sim, rules, shooter) = rocketeer_crash_fixture(&input);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity
            .attack_target
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(shooter)));
        // Holding over its own coordinate: a destination elsewhere re-opens
        // the cruise (`0x0054BEE7`) and starts a turn.
        let here = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let runtime = entity
            .locomotor
            .as_mut()
            .unwrap()
            .jumpjet_runtime_mut()
            .unwrap();
        *runtime = runtime.clone().with_destination_for_test(here);
        sim.tick_jumpjet_cruise_one(1, &rules, &mut crate::sim::world::FrameEffects::default())
            .unwrap();
        let frame = sim.session.binary_frame();
        let entity = sim.substrate.entities.get(1).unwrap();
        let toward = crate::sim::movement::turret::facing_toward_target(
            entity,
            &crate::sim::combat::TargetKind::Entity(shooter),
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
        )
        .unwrap();
        assert_ne!(toward, 0x4000);
        let flight = entity
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .flight();
        assert_eq!(
            flight.facing().current(frame),
            if jumpjet_turn { toward } else { 0x4000 }
        );
        assert_eq!(entity.body_facing_current(frame), 0x4000);
    }
}

/// Kill Rocketeer 1 through the production receiver: one lethal direct hit.
fn shoot_the_rocketeer(
    sim: &mut super::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    shooter: u64,
) {
    let soviets = sim.interner.intern("Soviets");
    let warhead = sim.interner.intern("CrashWH");
    let health = sim.substrate.entities.get(1).unwrap().health.current();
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
            let before = sim.scenario_rng.logical_view().index_a;
            shoot_the_rocketeer(sim, &rules, shooter);
            let after = sim.scenario_rng.logical_view().index_a;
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
        let entity = sim.substrate.entities.get(1);
        if !accepted {
            // A refused crash: InfantryExplode, then UnInit.
            assert!(
                entity.is_none_or(|entity| !entity.lifecycle.object_alive()),
                "{name}: refused crash removes it"
            );
            continue;
        }
        let entity = entity.expect("a crashing Rocketeer stays");
        let crash = output["kills"][0].as_array().unwrap().last().unwrap()["after"].clone();
        assert!(
            entity.crash.is_crashing() && !entity.death.is_dying(),
            "{name}"
        );
        assert_eq!(entity.health.current(), 0, "{name}");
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
            sim.session.set_binary_frame_for_test(1000 + index as u32);
            if second == Some(index) {
                kill(&mut sim, &output["kills"][1], "second kill");
                native_before = index_after(&output["kills"][1]);
            }
            sim.session.set_binary_frame_for_test(1001 + index as u32);
            let before = sim.scenario_rng.logical_view().index_a;
            sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
            let native_after = expected["scenario_rng"][0].as_i64().unwrap() as i32;
            let draws = (
                scenario_draws(before, sim.scenario_rng.logical_view().index_a),
                scenario_draws(native_before, native_after),
            );
            native_before = native_after;
            let events = expected["events"].as_array().unwrap();
            let removed = events.iter().any(|event| event == "uninit");
            let entity = sim
                .substrate
                .entities
                .get(1)
                .filter(|e| e.lifecycle.object_alive());
            if removed {
                assert!(entity.is_none(), "{name}: removed on frame {index}");
                break;
            }
            let entity = entity.unwrap_or_else(|| panic!("{name}: alive on frame {index}"));
            let at = format!("{name}: frame {index}");
            assert_eq!(
                i64::from(entity.mission_leaf.as_infantry().unwrap().doing()),
                expected["doing"].as_i64().unwrap(),
                "{at}: Doing"
            );
            assert_eq!(
                i64::from(entity.native_stage().value()),
                expected["stage"].as_i64().unwrap(),
                "{at}: stage"
            );
            assert_eq!(
                i64::from(entity.health.current()),
                expected["health"].as_i64().unwrap(),
                "{at}: Health"
            );
            assert_eq!(
                i64::from(entity.position.exact_z_leptons().unwrap()),
                expected["coord"][2].as_i64().unwrap(),
                "{at}: height"
            );
            assert_eq!(
                sim.substrate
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
                    &sim.substrate.entities,
                    sim.terrain_objects.objects(),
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
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(52, 52), 0x01);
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
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    assert!(
        rocketeer.position.exact_z_leptons().unwrap() > 0,
        "he lifted off"
    );
    assert_eq!(sim.substrate.raw_cell_occupation.ground_bits(52, 52), 0);
}

/// A Rocketeer lifting off stays in his cell's object list while his layer
/// query (`0x0054B8D0`) answers Ground, below two levels (208 leptons), and
/// leaves it once the query answers Air: Place_Down and Pick_Up
/// (`0x005683C0`, `0x005687F0`) ask that query (`0x00568405`, `0x00568835`).
/// Frame by frame through the production tick, his height, the layer query
/// and the cell list agree.
#[test]
fn a_rocketeer_lifting_off_leaves_his_cell_list_at_two_levels() {
    use crate::sim::command::Command;
    use crate::sim::world::display_layers::DisplayLayer;
    let (mut sim, rules, _) = grounded_rocketeer();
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
    let (mut low, mut high) = (0, 0);
    for frame in 0..90 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
        let rocketeer = sim.substrate.entities.get(1).unwrap();
        let height = crate::sim::movement::air_movement::current_fly_height(
            rocketeer,
            sim.resolved_terrain.as_ref(),
        );
        let layer = entity_display_layer(
            &sim.substrate.entities,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            1,
            &rules,
        )
        .unwrap();
        let listed = sim
            .substrate
            .occupancy
            .get(rocketeer.position.rx(), rocketeer.position.ry())
            .is_some_and(|cell| {
                cell.iter_layer(crate::sim::movement::locomotor::MovementLayer::Ground)
                    .any(|occupant| occupant.entity_id == 1)
            });
        assert_eq!(
            layer == DisplayLayer::GROUND,
            height < 208,
            "frame {frame}: height {height}, layer {layer:?}"
        );
        assert_eq!(
            listed,
            layer == DisplayLayer::GROUND,
            "frame {frame}: height {height}, layer {layer:?}"
        );
        if (1..208).contains(&height) {
            low += 1;
        } else if height >= 208 {
            high += 1;
        }
    }
    assert!(low > 0 && high > 0, "{low} frames low, {high} high");
}

/// A grounded Rocketeer, as an unload leaves him (Ground layer, height 0), and
/// the fixture's Soviet unit.
fn grounded_rocketeer() -> (super::Simulation, crate::rules::ruleset::RuleSet, u64) {
    let input = serde_json::json!({
        "doing": 0,
        "height": 0,
        "owner": {"phase": 0, "moving": false},
    });
    let (mut sim, rules, shooter) = rocketeer_crash_fixture(&input);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .set_layer_for_test(crate::sim::movement::locomotor::MovementLayer::Ground);
    (sim, rules, shooter)
}

/// The ground route (factory rally, unload, Approach, a grounded mover's Move)
/// gives a Rocketeer his cell through Foot's setter, as Infantry's does
/// (`0x0051B1D2` -> `0x004D94B0`): the NavCom with the order (`0x004D9510`)
/// and the Jumpjet's `Move_To` (`0x004D965D`). It left both to his `Process`.
#[test]
fn a_ground_route_order_gives_a_rocketeer_his_navcom_and_move_to() {
    let (mut sim, rules, _) = grounded_rocketeer();
    *sim.path_grid = Some(std::sync::Arc::new(
        crate::sim::pathfinding::PathGrid::test_all_passable(70, 70),
    ));
    sim.assign_destination_represented(
        1,
        Some(crate::sim::components::NavTargetRef::cell(60, 52)),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        rocketeer.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::cell(60, 52))
    );
    let runtime = rocketeer
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert!(runtime.moving(), "his Move_To ran with the order");
}

/// The fixture's Soviet unit, moved to `cell` from the (40, 40) the orders
/// below still name, and given a locomotor, from which a unit answers `+0x4C`.
fn move_shooter(sim: &mut super::Simulation, shooter: u64, cell: (u16, u16)) {
    remove_entity_occupancy(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        shooter,
    );
    {
        let unit = sim.substrate.entities.get_mut(shooter).unwrap();
        unit.position.set_rx_for_test(cell.0);
        unit.position.set_ry_for_test(cell.1);
        unit.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
    }
    sim.add_entity_occupancy(shooter);
}

/// Rocketeer 1's `Move_To` ran with the order, and outside Enter it named the
/// cell it placed him in as his NavCom (`0x0054B421..0x0054B44B`), within a
/// cell of `near`.
fn assert_rocketeer_flies_near(sim: &super::Simulation, near: (u16, u16)) {
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    let runtime = rocketeer
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert!(runtime.moving(), "his Move_To ran with the order");
    let destination = runtime.destination();
    let placed = ((destination.x / 256) as u16, (destination.y / 256) as u16);
    assert_eq!(
        rocketeer.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::cell(
            placed.0, placed.1
        )),
        "Move_To names the cell it placed him in"
    );
    assert!(
        placed.0.abs_diff(near.0) <= 1 && placed.1.abs_diff(near.1) <= 1,
        "placed by {near:?}: {placed:?}"
    );
}

/// An object order takes the same Foot setter, with the order and without a
/// route: the object is his NavCom (`0x004D9510`), and his Jumpjet's
/// `Move_To` (`0x004D965D`) seeds its placement search with the coordinate
/// the object gives him then (`+0x4C` at `0x004D9628`). The order used to
/// leave the `Move_To` to his `Process`.
#[test]
fn an_object_order_flies_a_rocketeer_with_the_order() {
    let (mut sim, rules, shooter) = grounded_rocketeer();
    *sim.path_grid = Some(std::sync::Arc::new(
        crate::sim::pathfinding::PathGrid::test_all_passable(70, 70),
    ));
    move_shooter(&mut sim, shooter, (46, 44));
    sim.assign_destination_represented(
        1,
        Some(crate::sim::components::NavTargetRef::object(shooter)),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_rocketeer_flies_near(&sim, (46, 44));
}

/// A team's object target, a base defense's Archive and a stopped Move's
/// reissue give a Rocketeer an object through his class setter
/// (`0x0051AA40` -> `0x004D94B0`), and it flies him there. That setter used
/// to answer false for a Jumpjet object and leave him where he was.
#[test]
fn the_class_setter_flies_a_rocketeer_to_an_object() {
    let (mut sim, rules, shooter) = grounded_rocketeer();
    move_shooter(&mut sim, shooter, (46, 44));
    assert_eq!(
        sim.assign_infantry_destination(
            1,
            crate::sim::components::NavTargetRef::object(shooter),
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        Ok(true)
    );
    assert_rocketeer_flies_near(&sim, (46, 44));
}

/// The mission effects' class setter, `vt+0x480(destination, 1)`, is
/// Infantry's for a Rocketeer as for any infantryman: Rescue's return home
/// (`0x004DE165..0x004DE17B`) and AreaGuard's leash return fly him there. They
/// used to write his NavCom alone, and he hovered for good under a NavCom he
/// never flew to.
#[test]
fn the_mission_destination_setter_flies_a_rocketeer() {
    let (mut sim, rules, _) = grounded_rocketeer();
    sim.assign_destination_represented(
        1,
        Some(crate::sim::components::NavTargetRef::cell(60, 52)),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    assert_rocketeer_flies_near(&sim, (60, 52));
}

/// An order to the cell a `JumpJet=` infantryman is in returns before any
/// write (`0x0051AA84..0x0051AB2E`): his NavCom stays empty and his Jumpjet
/// stays still. It used to fly him there.
#[test]
fn an_order_to_a_rocketeers_own_cell_is_ignored() {
    let (mut sim, rules, _) = grounded_rocketeer();
    assert_eq!(
        sim.assign_infantry_destination(
            1,
            crate::sim::components::NavTargetRef::cell(52, 52),
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        Ok(true),
        "the void setter still dispatched"
    );
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    assert_eq!(rocketeer.navigation.nav_com(), None);
    assert!(
        !rocketeer
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .moving()
    );
}

/// The own-cell test compares the object's GetCoords cell (`+0x48`), so an
/// object order to a unit standing in his cell is ignored too.
#[test]
fn an_object_order_into_a_rocketeers_own_cell_is_ignored() {
    let (mut sim, rules, shooter) = grounded_rocketeer();
    move_shooter(&mut sim, shooter, (52, 52));
    assert_eq!(
        sim.assign_infantry_destination(
            1,
            crate::sim::components::NavTargetRef::object(shooter),
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        Ok(true)
    );
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    assert_eq!(rocketeer.navigation.nav_com(), None);
    assert!(
        !rocketeer
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .moving()
    );
}

/// Give the fixture's flat cells the Hover row a moving Rocketeer's re-order
/// reads for his cell's `0x004834A0` land test.
fn give_cells_hover_costs(sim: &mut super::Simulation) {
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    for y in 0..70 {
        for x in 0..70 {
            terrain.cell_mut_for_test(x, y).unwrap().speed_costs.hover =
                Some(crate::util::native_x87::NativeF32Bits::ONE);
        }
    }
}

/// The mission effects' setter re-orders a moving Rocketeer as any other
/// caller does: Stop_Driver, then Foot's setter, which flies him to the new
/// destination.
#[test]
fn the_mission_destination_setter_reorders_a_moving_rocketeer() {
    let (mut sim, rules, _) = grounded_rocketeer();
    give_cells_hover_costs(&mut sim);
    let destination = |sim: &mut super::Simulation, cell: (u16, u16)| {
        sim.assign_destination_represented(
            1,
            Some(crate::sim::components::NavTargetRef::cell(cell.0, cell.1)),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    };
    destination(&mut sim, (40, 60));
    assert_rocketeer_flies_near(&sim, (40, 60));
    destination(&mut sim, (60, 52));
    assert_rocketeer_flies_near(&sim, (60, 52));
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

/// A re-order of a moving `JumpJet=` infantryman runs Stop_Driver
/// (`0x0051AB4A..0x0051ABD1`) whatever his mission and NavCom, before Foot's
/// setter flies him to the order. Its Can_Enter_Cell answer for his cell is
/// the only writer of his `+0x6DC` byte: whatever the byte held, the re-order
/// leaves the same answer in it. Re-orders used to skip it.
#[test]
fn a_moving_rocketeers_reorder_runs_stop_driver_first() {
    let order =
        |sim: &mut super::Simulation, rules: &crate::rules::ruleset::RuleSet, cell: (u16, u16)| {
            assert_eq!(
                sim.assign_infantry_destination(
                    1,
                    crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
                    rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                ),
                Ok(true)
            );
        };
    let answer = |held: bool| {
        let (mut sim, rules, _) = grounded_rocketeer();
        give_cells_hover_costs(&mut sim);
        order(&mut sim, &rules, (40, 60));
        // On Attack with the order's cell as his NavCom, the exception that
        // spares a moving infantryman of another type.
        let rocketeer = sim.substrate.entities.get_mut(1).unwrap();
        rocketeer.mission.set_current_for_test(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Attack),
            0,
        );
        rocketeer
            .navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(60, 52)));
        rocketeer
            .infantry
            .as_mut()
            .unwrap()
            .set_cell_entry_blocked_for_test(held);
        order(&mut sim, &rules, (60, 52));
        assert_rocketeer_flies_near(&sim, (60, 52));
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .infantry
            .as_ref()
            .unwrap()
            .cell_entry_blocked()
    };
    assert_eq!(answer(false), answer(true));
}

/// Foot's setter refuses before the NavCom while its locomotor swap is active
/// (one of its three refusals, `0x004D94CD..0x004D94F3`), whatever the class
/// and locomotor: a Rocketeer's order neither names a NavCom nor flies him.
#[test]
fn foot_admission_refuses_a_rocketeers_order_during_a_locomotor_swap() {
    let (mut sim, rules, _) = grounded_rocketeer();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .lift
        .set_swap_active_for_test(true);
    assert_eq!(
        sim.assign_infantry_destination(
            1,
            crate::sim::components::NavTargetRef::cell(60, 52),
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        Ok(true),
        "the void setter still dispatched"
    );
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    assert_eq!(rocketeer.navigation.nav_com(), None);
    assert!(
        !rocketeer
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .moving()
    );
}

/// So a grounded Rocketeer's Move order survives the frame after it. The
/// order applies at the frame's tail; the next frame's AI visit commits Move
/// and runs `Mission_Move` (`0x004D4200`) before his `Process`, and it finds
/// the NavCom and keeps the cadence. With the NavCom left to his `Process`,
/// it found none and a still locomotor, and queued Guard (`0x004D4242`).
#[test]
fn a_grounded_rocketeers_move_order_survives_its_first_mission_visit() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::mission::MissionType;
    let (mut sim, rules, _) = grounded_rocketeer();
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    let americans = sim.interner.intern("Americans");
    let order = CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: 1,
            target_rx: 60,
            target_ry: 52,
        },
    );
    sim.advance_tick(&[order], Some(&rules), Some(&grid), None, 67);
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    assert_eq!(rocketeer.mission.queued().known(), Some(MissionType::Move));
    sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    assert_eq!(rocketeer.mission.current().known(), Some(MissionType::Move));
    assert_eq!(rocketeer.mission.queued().known(), None);
}

/// A Rocketeer taken over in flight stops over the cell he is in. The owner
/// change's null destination (`0x007014E9`) is Infantry `0x0051AA40(NULL, 1)`,
/// which reaches Foot's null arm (`0x0051B1D2` -> `0x004D94B0`): the
/// Jumpjet's `Stop_Moving` (`0x004D96B9` -> `0x0054B4D0`) re-targets the
/// nearest passable cell to him, and the NavCom it wrote is cleared again
/// (`0x004D96BC`). His locomotor then flies that re-target alone.
#[test]
fn a_rocketeer_taken_over_in_flight_stops_over_his_cell() {
    use crate::sim::command::Command;
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_TRANSLATE;
    let input = serde_json::json!({
        "doing": 0,
        "height": 0,
        "owner": {"phase": 0, "moving": false},
    });
    let (mut sim, rules, _) = rocketeer_crash_fixture(&input);
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: 1,
            target_rx: 64,
            target_ry: 52,
        },
        Some(&rules),
    ));
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    let cruising = |sim: &super::Simulation| {
        let rocketeer = sim.substrate.entities.get(1).unwrap();
        let runtime = rocketeer
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap();
        runtime.phase() == STATE_TRANSLATE && rocketeer.position.rx() >= 55
    };
    for _ in 0..240 {
        if cruising(&sim) {
            break;
        }
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    }
    assert!(cruising(&sim), "he cruises toward his order");
    // The fixture's placement published no Techno+508 threat; the unarmed
    // Rocketeer's is zero.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .cached_spatial_threat
        .withdraw();
    let soviets = sim.interner.intern("Soviets");
    sim.change_owner_with_rules(
        1,
        soviets,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    let here = (
        i32::from(rocketeer.position.rx()),
        i32::from(rocketeer.position.ry()),
    );
    let runtime = rocketeer
        .locomotor
        .as_ref()
        .unwrap()
        .jumpjet_runtime()
        .unwrap();
    assert!(runtime.moving(), "Stop_Moving re-targets, it does not null");
    assert_eq!(
        (runtime.destination().x / 256, runtime.destination().y / 256),
        here,
        "the re-target is the cell he is over"
    );
    assert_eq!(rocketeer.navigation.nav_com(), None);
    for _ in 0..120 {
        sim.advance_tick(&[], Some(&rules), Some(&grid), None, 67);
    }
    let rocketeer = sim.substrate.entities.get(1).unwrap();
    assert!(
        i32::from(rocketeer.position.rx()) <= here.0 + 1,
        "he stopped near ({}, {}) instead of flying on: now at ({}, {})",
        here.0,
        here.1,
        rocketeer.position.rx(),
        rocketeer.position.ry()
    );
}
