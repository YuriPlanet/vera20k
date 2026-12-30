//! Retail Dustbowl runs of a Battle Fortress's riders firing from it: the
//! only retail `OpenTopped=yes` type, loaded with five GIs through the
//! production boarding.

use crate::headless_scenario::HeadlessScenario;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::world::{SimFrameOutput, TickLane};

/// A loaded Battle Fortress on retail Dustbowl.
struct Fortress {
    scenario: HeadlessScenario,
    bfrt: u64,
    /// The GIs, in boarding order; the last is the cargo head.
    gis: Vec<u64>,
    cell: (u16, u16),
}

/// Retail Dustbowl with an Americans Battle Fortress on open level ground at
/// `cell`, with open level ground from two cells west to twelve cells east of
/// it, one cell north and four south, and five GIs boarded through the
/// production boarding. Americans and Russians are both human (no AI orders) and both
/// allied with the map's own `Player` house, whose start forces would
/// otherwise join the fight; each keeps a power plant out of the fight, so
/// neither is defeated under the Battle mode's ShortGame.
fn retail_dustbowl_battle_fortress() -> Fortress {
    retail_dustbowl_battle_fortress_boarded(5)
}

/// [`retail_dustbowl_battle_fortress`] with `riders` GIs boarded (at most 5).
fn retail_dustbowl_battle_fortress_boarded(riders: u16) -> Fortress {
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
    let rules = &resources.rules;
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let house = sim.test_parts_mut().interner.intern(name);
        sim.test_parts_mut().houses.get_or_register_for_test(house, || {
            HouseState::new(house, side, None, true, 10_000, 10)
        });
    }
    let (bfrt, x, y) = (40..100_u16)
        .flat_map(|y| (40..100_u16).map(move |x| (x, y)))
        .find_map(|(x, y)| {
            let grid = sim.path_grid()?;
            let terrain = sim.test_parts().map.resolved_terrain.as_ref()?;
            let level = terrain.cell(x, y)?.level;
            let open = (x - 2..=x + 12).all(|cx| {
                (y - 1..=y + 4).all(|cy| {
                    terrain.cell(cx, cy).is_some_and(|cell| cell.level == level)
                        && grid.cell(cx, cy).is_some_and(|cell| cell.ground_walkable)
                })
            });
            if !open {
                return None;
            }
            let bfrt = sim.spawn_object("BFRT", "Americans", x, y, 0, rules)?;
            Some((bfrt, x, y))
        })
        .expect("open level ground for the fight");
    // A power plant each, sixteen or more cells from the fight.
    for (plant, owner) in [("GAPOWR", "Americans"), ("NAPOWR", "Russians")] {
        (20..120_u16)
            .flat_map(|py| (20..120_u16).map(move |px| (px, py)))
            .filter(|&(px, py)| px.abs_diff(x).max(py.abs_diff(y)) >= 16)
            .find_map(|(px, py)| sim.spawn_object(plant, owner, px, py, 0, rules))
            .unwrap_or_else(|| panic!("room for {plant}"));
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
    sim.resolve_type_handles(rules);
    let mut fortress = Fortress {
        scenario,
        bfrt,
        gis: Vec::new(),
        cell: (x, y),
    };
    for _ in 0..riders {
        let rider = board_infantry(&mut fortress, "E1");
        fortress.gis.push(rider);
    }
    fortress
}

/// Exercise the player's Enter order, class setter, Walk/Teleport arrival
/// and OpenTopped registration, rather than fabricating cargo.
fn board_infantry(fortress: &mut Fortress, kind: &str) -> u64 {
    let (x, y) = fortress.cell;
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut fortress.scenario.runtime;
    let rider = sim
        .spawn_object_with_overlay_registry(
            kind,
            "Americans",
            x - 2,
            y + 2,
            0,
            &resources.rules,
            resources.rules.overlay_registry(),
        )
        .unwrap_or_else(|| panic!("{kind} spawns"));
    sim.resolve_type_handles(&resources.rules);
    let enter = order(
        fortress,
        Command::clicked_mission(rider, MissionType::Enter, TargetKind::Entity(fortress.bfrt)),
    );
    retail_frame(&mut fortress.scenario, vec![enter]);
    for _ in 0..300 {
        if fortress
            .scenario
            .sim()
            .test_parts().substrate
            .entities
            .get(rider)
            .is_some_and(|entity| {
                entity.passenger_role().open_transport_id() == Some(fortress.bfrt)
            })
        {
            return rider;
        }
        retail_frame(&mut fortress.scenario, Vec::new());
    }
    panic!("{kind} must finish player-ordered boarding");
}

/// One production frame of the retail runtime.
fn retail_frame(scenario: &mut HeadlessScenario, orders: Vec<CommandEnvelope>) -> SimFrameOutput {
    scenario
        .runtime
        .advance_frame(
            &orders,
            crate::headless_scenario::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("retail frame")
}

fn spawn_enemy(fortress: &mut Fortress, kind: &str, cell: (u16, u16)) -> u64 {
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut fortress.scenario.runtime;
    let id = sim
        .spawn_object(kind, "Russians", cell.0, cell.1, 0, &resources.rules)
        .expect("enemy spawns");
    sim.resolve_type_handles(&resources.rules);
    id
}

fn order(fortress: &Fortress, payload: Command) -> CommandEnvelope {
    let sim = fortress.scenario.sim();
    CommandEnvelope::new(
        sim.test_parts().interner.get("Americans").expect("Americans house"),
        sim.test_parts().session.tick() + 1,
        payload,
    )
}

/// The 3-D lepton distance between two objects' coordinates.
fn distance(fortress: &Fortress, a: u64, b: u64) -> i32 {
    let entities = &fortress.scenario.sim().test_parts().substrate.entities;
    let [a, b] = [a, b].map(|id| {
        let coord = position_world_coord(&entities.get(id).expect("object lives").position);
        [coord.x, coord.y, coord.z]
    });
    crate::util::native_x87::distance_3d_leptons(a, b)
}

/// A loaded Battle Fortress ordered onto an Apocalypse twelve cells east:
///
/// - The order hands every rider the target (`SetTargetForPassengers
///   0x00710550` from MEGAMISSION `0x004C749D`), and each drops it on its next
///   AI pass because it cannot fire at it and, on Guard, may not chase it
///   (`Approach_Target 0x004D5690` from `0x006FAAEF`).
/// - The Fortress drives on past its own 20mm's 5.5 cells and stops at the
///   first cell centre where its 3-D distance is under GetWeaponRange, which
///   caps its range at the riders' M60 (4 cells, `0x004D885C..0x004D88F4`).
/// - A Stop clears the riders' targets with the Fortress's (`0x004C7650`).
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_dustbowl_battle_fortress_orders_reach_its_riders() {
    let mut fortress = retail_dustbowl_battle_fortress();
    let (x, y) = fortress.cell;
    let (bfrt, gis) = (fortress.bfrt, fortress.gis.clone());
    let apocalypse = spawn_enemy(&mut fortress, "APOC", (x + 12, y));
    let targets = |fortress: &Fortress| -> Vec<Option<TargetKind>> {
        gis.iter()
            .map(|&id| {
                let entities = &fortress.scenario.sim().test_parts().substrate.entities;
                entities.attack_target_of(id)
            })
            .collect()
    };

    let attack = order(
        &fortress,
        Command::Attack {
            attacker_id: bfrt,
            target_id: apocalypse,
        },
    );
    retail_frame(&mut fortress.scenario, vec![attack]);
    assert_eq!(
        targets(&fortress),
        vec![Some(TargetKind::Entity(apocalypse)); 5],
        "the order reaches every rider"
    );
    retail_frame(&mut fortress.scenario, Vec::new());
    assert_eq!(targets(&fortress), vec![None; 5], "out of reach on Guard");
    for &id in &gis {
        let gi_mission = fortress
            .scenario
            .sim()
            .test_parts()
            .substrate
            .entities
            .mission(id)
            .unwrap();
        assert_eq!(gi_mission.current().known(), Some(MissionType::Guard));
    }

    let mut previous = distance(&fortress, bfrt, apocalypse);
    let (mut moved, mut passed_own_range, mut stop) = (false, false, None);
    for frame in 0..600 {
        retail_frame(&mut fortress.scenario, Vec::new());
        let now = distance(&fortress, bfrt, apocalypse);
        let transport = fortress
            .scenario
            .sim()
            .test_parts().substrate
            .entities
            .get(bfrt)
            .unwrap();
        let moving = crate::sim::movement::motion_query::is_moving(&transport) == Some(true);
        moved |= moving;
        passed_own_range |= moving && now < 1408;
        if moved && !moving {
            stop = Some((frame, previous, now));
            break;
        }
        previous = now;
    }
    let (frame, before, at) = stop.expect("the Fortress stops");
    println!("stopped at frame {frame}: {before} -> {at} leptons");
    assert!(passed_own_range, "drives on inside its own 5.5 cells");
    // Straight along the row, the first centre under 4 cells is 3 cells out.
    let rest = fortress
        .scenario
        .sim()
        .test_parts().substrate
        .entities
        .get(bfrt)
        .map(|transport| position_world_coord(&transport.position))
        .unwrap();
    assert_eq!(
        (rest.x % 256, rest.y % 256),
        (128, 128),
        "rests on a centre"
    );
    assert!(
        (1024 - 256..1024).contains(&at),
        "stops at the riders' M60 range: {at}"
    );

    // In reach, each rider's own Guard scan takes the Apocalypse again
    // (`+0x50C`, `0x006FA6EE`), so the Stop below has targets to clear.
    let passive = |fortress: &Fortress| {
        gis.iter().all(|&id| {
            let entities = &fortress.scenario.sim().test_parts().substrate.entities;
            entities.passive_scan(id).unwrap().acquired()
                && entities.attack_target_of(id) == Some(TargetKind::Entity(apocalypse))
        })
    };
    for _ in 0..120 {
        if passive(&fortress) {
            break;
        }
        retail_frame(&mut fortress.scenario, Vec::new());
    }
    assert!(passive(&fortress), "the riders re-acquire it in reach");

    let stop_order = order(&fortress, Command::Stop { entity_id: bfrt });
    retail_frame(&mut fortress.scenario, vec![stop_order]);
    assert_eq!(targets(&fortress), vec![None; 5], "Stop clears the riders");
    assert!(
        fortress
            .scenario
            .sim()
            .test_parts()
            .substrate
            .entities
            .attack_target_of(bfrt)
            .is_none()
    );
}

/// A loaded Battle Fortress force-fired at the ground: the order hands the
/// riders the cell (`SetTargetForPassengers 0x00710550` takes a cell TarCom
/// too). A cell six cells east is inside their Para plus the open-topped
/// bonus, which `InRange` adds for a cell target as for an object
/// (`0x006F72C8`, pinned by `tools/spatial_oracle/walk_cell_range`), so they
/// keep it and fire at it; a cell eight cells east is beyond it, so each
/// rider drops it on its next AI pass (`0x006FAAEF`).
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_dustbowl_battle_fortress_riders_force_fire_at_the_ground() {
    let mut fortress = retail_dustbowl_battle_fortress();
    let (x, y) = fortress.cell;
    let (bfrt, gis) = (fortress.bfrt, fortress.gis.clone());
    let targets = |fortress: &Fortress| -> Vec<Option<TargetKind>> {
        gis.iter()
            .map(|&id| {
                let entities = &fortress.scenario.sim().test_parts().substrate.entities;
                entities.attack_target_of(id)
            })
            .collect()
    };
    for (cells, kept) in [(8, false), (6, true)] {
        let cell = TargetKind::Cell(x + cells, y);
        let force = order(
            &fortress,
            Command::ForceAttackCell {
                attacker_id: bfrt,
                target_rx: x + cells,
                target_ry: y,
            },
        );
        retail_frame(&mut fortress.scenario, vec![force]);
        assert_eq!(targets(&fortress), vec![Some(cell); 5], "{cells} cells");
        let output = retail_frame(&mut fortress.scenario, Vec::new());
        let expected = if kept { Some(cell) } else { None };
        assert_eq!(targets(&fortress), vec![expected; 5], "{cells} cells");
        if kept {
            let mut fired = output
                .fire_events
                .iter()
                .any(|event| gis.contains(&event.attacker_id) && event.target == cell);
            for _ in 0..60 {
                if fired {
                    break;
                }
                let output = retail_frame(&mut fortress.scenario, Vec::new());
                fired = output
                    .fire_events
                    .iter()
                    .any(|event| gis.contains(&event.attacker_id) && event.target == cell);
            }
            assert!(fired, "the riders fire at the ground {cells} cells away");
        }
        let stop = order(&fortress, Command::Stop { entity_id: bfrt });
        retail_frame(&mut fortress.scenario, vec![stop]);
    }
}

/// A GI ordered into an empty Battle Fortress from two cells away walks in
/// (the player's MEGAMISSION Enter) and boards. Inside, it keeps the Fortress's
/// coordinate frame after frame and leaves no infantry occupation on the cells
/// it crossed: its walk does not carry on from inside the transport.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_dustbowl_battle_fortress_rider_walks_in_and_stays_put() {
    let mut fortress = retail_dustbowl_battle_fortress_boarded(0);
    let (x, y) = fortress.cell;
    let bfrt = fortress.bfrt;
    // The map's own objects can hold infantry sub-cells here before the GI
    // exists: an ore tree fills the ones at the western edge.
    let near = move || (x - 3..=x + 1).flat_map(move |cx| (y - 1..=y + 3).map(move |cy| (cx, cy)));
    let infantry_bits = |fortress: &Fortress| -> Vec<((u16, u16), u8)> {
        let occupation = &fortress.scenario.sim().test_parts().substrate.raw_cell_occupation;
        near()
            .map(|(cx, cy)| ((cx, cy), occupation.ground_bits(cx, cy) & 0x1F))
            .collect()
    };
    let before = infantry_bits(&fortress);
    let gi = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut fortress.scenario.runtime;
        let id = sim
            .spawn_object_with_overlay_registry(
                "E1",
                "Americans",
                x - 2,
                y + 2,
                0,
                &resources.rules,
                resources.rules.overlay_registry(),
            )
            .expect("GI spawns");
        sim.resolve_type_handles(&resources.rules);
        id
    };
    let enter = order(
        &fortress,
        Command::clicked_mission(gi, MissionType::Enter, TargetKind::Entity(bfrt)),
    );
    retail_frame(&mut fortress.scenario, vec![enter]);
    let inside = |fortress: &Fortress| {
        fortress
            .scenario
            .sim()
            .test_parts().substrate
            .entities
            .get(gi)
            .unwrap()
            .passenger_role()
            .inside_transport()
            .is_some_and(|(_, open)| open == true)
    };
    let mut frames = 0;
    while !inside(&fortress) {
        assert!(frames < 300, "the GI boards");
        retail_frame(&mut fortress.scenario, Vec::new());
        frames += 1;
    }
    println!("boarded after {frames} frames");
    let arrival = position_world_coord(
        &fortress
            .scenario
            .sim()
            .test_parts().substrate
            .entities
            .get(gi)
            .unwrap()
            .position,
    );
    for frame in 0..60 {
        retail_frame(&mut fortress.scenario, Vec::new());
        let sim = fortress.scenario.sim();
        let [rider, transport] =
            [gi, bfrt].map(|id| sim.test_parts().substrate.entities.get(id).expect("object lives"));
        assert!(inside(&fortress), "frame {frame}: still inside");
        assert!(
            sim.test_parts().substrate.entities.in_limbo(gi),
            "frame {frame}: in limbo"
        );
        assert_eq!(
            position_world_coord(&rider.position),
            arrival,
            "frame {frame}: a stationary carrier retains the arrival subcell"
        );
        assert_eq!(
            rider.passenger_role().open_transport_id(),
            Some(transport.stable_id())
        );
        for (cx, cy) in near() {
            assert!(
                !sim.test_parts().substrate.occupancy.contains_entity(cx, cy, gi),
                "frame {frame}: the rider is listed in ({cx}, {cy})"
            );
        }
        assert_eq!(
            infantry_bits(&fortress),
            before,
            "frame {frame}: the rider left infantry occupation behind"
        );
    }
}

/// Original Walk75BE20..75BE3C stops the last path step before PerCell can
/// conceal an open-topped rider. Native Infantry fire admission reads that
/// speed fraction; being hidden must not strand a moving-speed fire refusal.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_battle_fortress_player_boarding_retires_walking_speed() {
    for kind in ["E1", "GGI", "GHOST", "CLEG"] {
        let mut fortress = retail_dustbowl_battle_fortress_boarded(0);
        let rider = board_infantry(&mut fortress, kind);
        let actor = fortress
            .scenario
            .sim()
            .test_parts().substrate
            .entities
            .get(rider)
            .unwrap();
        println!(
            "{kind} speed={:?} nav={:?} doing={:?}",
            actor.foot_speed.applied_fraction(),
            actor.navigation.nav_com(),
            actor.mission_leaf.as_infantry().map(|leaf| leaf.doing())
        );
        assert_eq!(
            actor.foot_speed.applied_fraction(),
            crate::util::fixed_math::SIM_ZERO,
            "{kind} must stop before boarding conceals its ordinary movement tail"
        );
    }
}

/// Stock passenger weapon choices and permissions were checked with original
/// Infantry/Techno selection (521917/6F3330), GetFireError's FireInTransport
/// gate6FC363 and retail RULESMD. Values come through the production reader.
/// Every armed, non-balloon, Size<=2 stock Infantry family with a permitted
/// undeployed weapon is exercised, including campaign/civilian aliases.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_battle_fortress_permitted_stock_riders_emit_their_weapons() {
    let cases = [
        ("E1", "Para"),
        ("E2", "M1Carbine"),
        ("SHK", "ElectricBolt"),
        ("GHOST", "MP5"),
        ("YURI", "MindControl"),
        ("DESO", "RadBeamWeapon"),
        ("CTECH", "Pistola"),
        ("WEEDGUY", "NukeCarrier"),
        ("CLEG", "NeutronRifle"),
        ("CCOMAND", "ChronoMP5"),
        ("PTROOP", "MindControl"),
        ("YURIPR", "SuperPsiWave"),
        ("SNIPE", "AWP"),
        ("ALL", "AlligatorBite"),
        ("TANY", "DoublePistols"),
        ("FLAKT", "FlakGuyGun"),
        ("VLADIMIR", "Pistola"),
        ("PENTGEN", "Pistola"),
        ("SSRV", "Pistola"),
        ("CIVA", "Pistola"),
        ("CIVB", "Pistola"),
        ("CIVC", "Pistola"),
        ("POLARB", "BearBite"),
        ("JOSH", "ChimpBite"),
        ("GGI", "MissileLauncher"),
        ("INIT", "PsychicJab"),
        ("BORIS", "AKM"),
        ("VIRUS", "Virusgun"),
        ("CLNT", "CLINTGUN"),
        ("ARND", "TERMIGUN"),
        ("STLN", "STALGUN"),
        ("SLAV", "SHOVEL"),
        ("MUMY", "Mummysmash"),
    ];
    for (kind, expected_weapon) in cases {
        let mut fortress = retail_dustbowl_battle_fortress_boarded(0);
        let rider = board_infantry(&mut fortress, kind);
        let (x, y) = fortress.cell;
        let target = if kind == "YURIPR" {
            // Native I8: AreaFire uses the firer's own cell. This is PsiWave,
            // not Yuri Prime's outside-transport SuperMindControl.
            TargetKind::Cell(x, y)
        } else {
            let enemy = spawn_enemy(
                &mut fortress,
                if matches!(kind, "YURI" | "PTROOP" | "CLEG" | "MUMY") {
                    "MTNK"
                } else {
                    "E2"
                },
                (
                    x + if matches!(kind, "YURI" | "PTROOP" | "CLEG") {
                        6
                    } else {
                        1
                    },
                    y,
                ),
            );
            TargetKind::Entity(enemy)
        };
        let command = match target {
            TargetKind::Entity(target_id) => Command::Attack {
                attacker_id: fortress.bfrt,
                target_id,
            },
            TargetKind::Cell(rx, ry) => Command::ForceAttackCell {
                attacker_id: fortress.bfrt,
                target_rx: rx,
                target_ry: ry,
            },
        };
        let envelope = order(&fortress, command);
        let mut output = retail_frame(&mut fortress.scenario, vec![envelope]);
        let mut fired = None;
        for _ in 0..180 {
            if let Some(event) = output
                .fire_events
                .iter()
                .find(|event| event.attacker_id == rider)
            {
                fired = Some(
                    fortress
                        .scenario
                        .sim()
                        .test_parts().interner
                        .resolve(event.weapon_id)
                        .to_string(),
                );
                break;
            }
            output = retail_frame(&mut fortress.scenario, Vec::new());
        }
        assert_eq!(
            fired.as_deref(),
            Some(expected_weapon),
            "{kind} must fire its own weapon from BFRT"
        );
        if let TargetKind::Entity(target_id) = target {
            if matches!(kind, "YURI" | "PTROOP") {
                for _ in 0..20 {
                    if fortress
                        .scenario
                        .sim()
                        .test_parts().substrate
                        .entities
                        .get(target_id)
                        .is_some_and(|victim| {
                            victim.seldom.mind_control.controller() == Some(rider)
                        })
                    {
                        break;
                    }
                    retail_frame(&mut fortress.scenario, Vec::new());
                }
                let sim = fortress.scenario.sim();
                let victim = sim.test_parts().substrate.entities.get(target_id).unwrap();
                assert_eq!(
                    victim.seldom.mind_control.controller(),
                    Some(rider),
                    "{kind} captures through its own manager"
                );
                assert_eq!(
                    victim.owner(),
                    sim.test_parts().substrate.entities.get(rider).unwrap().owner()
                );
            }
        }
    }
}

/// A freshly teleported rider must finish materializing inside, acquire and
/// freeze a target outside the hull's range. Native carrier Stop710550 clears
/// TarCom but keeps a Guard rider's beam (not ordinary Attack->Idle->LetGo).
/// Moving beyond OpenToppedWarpDistance releases it; otherwise it erases.
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_battle_fortress_chrono_rider_freezes_releases_and_erases() {
    let control: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/temporal_stop.open_topped_guard.json",
    ))
    .unwrap();
    let native_stop = &control["rows"][0]["output"]["after_stop"];
    for release_by_moving in [true, false] {
        let mut fortress = retail_dustbowl_battle_fortress_boarded(0);
        let rider = board_infantry(&mut fortress, "CLEG");
        assert!(
            fortress
                .scenario
                .sim()
                .test_parts().substrate
                .entities
                .get(rider)
                .unwrap()
                .is_warping_in()
        );
        let (x, y) = fortress.cell;
        let target = spawn_enemy(&mut fortress, "MTNK", (x + 5, y + 3));
        assert!((1408..1792).contains(&distance(&fortress, fortress.bfrt, target)));
        fortress
            .scenario
            .runtime
            .simulation
            .test_parts_mut()
            .substrate
            .entities
            .mission_mut_for_test(target)
            .unwrap()
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(MissionType::Sleep),
                0,
            );
        let original_health = fortress
            .scenario
            .sim()
            .test_parts()
            .substrate
            .entities
            .health(target)
            .unwrap()
            .current();
        let mut frozen = false;
        let mut stop_issued = false;
        let mut stop_observed = false;
        let mut move_issued = false;
        let mut completed = false;
        let mut pending = None;
        for frame in 0..1000 {
            // Observe range-triggered release before another Guard scan.
            if move_issued
                && !fortress
                    .scenario
                    .sim()
                    .test_parts()
                    .substrate
                    .entities
                    .temporal(rider)
                    .is_warping_someone()
            {
                assert!(
                    distance(&fortress, rider, target)
                        > fortress
                            .scenario
                            .runtime
                            .resources
                            .rules
                            .combat_damage
                            .open_topped_warp_distance
                            .wrapping_mul(256),
                    "release must follow the production retail distance limit"
                );
                let (victim, victim_hot) = fortress
                    .scenario
                    .sim()
                    .test_parts()
                    .substrate
                    .entities
                    .get_with_hot(target)
                    .unwrap();
                assert!(
                    !victim.ai_frozen(
                        victim_hot.status(),
                        fortress
                            .scenario
                            .sim()
                            .test_parts()
                            .substrate
                            .entities
                            .temporal(target)
                            .chain_head()
                    )
                );
                assert_eq!(victim_hot.health().current(), original_health);
                completed = true;
                break;
            }
            retail_frame(&mut fortress.scenario, pending.take().into_iter().collect());
            let sim = fortress.scenario.sim();
            let (actor, actor_hot) = sim.test_parts().substrate.entities.get_with_hot(rider).unwrap();
            if sim.test_parts().substrate.entities.temporal(rider).warp_target() == Some(target) {
                assert!(!actor.is_warping_in());
                let (victim, victim_hot) =
                    sim.test_parts().substrate.entities.get_with_hot(target).unwrap();
                let victim_status = victim_hot.status();
                assert!(victim.ai_frozen(
                    victim_status,
                    sim.test_parts().substrate.entities.temporal(target).chain_head()
                ));
                assert_eq!(victim_hot.health().current(), original_health);
                frozen = true;
                if !stop_issued {
                    pending = Some(order(
                        &fortress,
                        Command::Stop {
                            entity_id: fortress.bfrt,
                        },
                    ));
                    stop_issued = true;
                }
                if stop_issued
                    && sim
                        .test_parts()
                        .substrate
                        .entities
                        .attack_target_of(actor.stable_id())
                        .is_none()
                    && !stop_observed
                {
                    assert_eq!(
                        sim.test_parts()
                            .substrate
                            .entities
                            .attack_target_of(actor.stable_id())
                            .is_none(),
                        native_stop["target_is_null"].as_bool().unwrap()
                    );
                    assert_eq!(
                        i64::from(actor_hot.mission().current().raw()),
                        native_stop["mission"].as_i64().unwrap()
                    );
                    assert_eq!(
                        sim.test_parts()
                            .substrate
                            .entities
                            .temporal(rider)
                            .warp_target()
                            .is_some(),
                        native_stop["temporal_target"].as_u64().unwrap() != 0
                    );
                    assert_eq!(
                        victim.ai_frozen(
                            victim_status,
                            sim.test_parts()
                                .substrate
                                .entities
                                .temporal(target)
                                .chain_head()
                        ),
                        native_stop["victim_warped"].as_bool().unwrap()
                    );
                    stop_observed = true;
                    if release_by_moving {
                        // The fixture's two-cell western corridor is flat and
                        // puts the carrier >7 cells from the stationary victim.
                        pending = Some(order(
                            &fortress,
                            Command::Move {
                                entity_id: fortress.bfrt,
                                target_rx: x - 2,
                                target_ry: y,
                            },
                        ));
                        move_issued = true;
                    }
                }
            }
            if !sim.test_parts().substrate.entities.is_object_alive(target) {
                assert!(
                    !release_by_moving,
                    "the range-release scenario must preserve a living victim"
                );
                assert!(!sim.test_parts().substrate.entities.temporal(rider).is_warping_someone());
                completed = true;
                break;
            }
            if matches!(frame, 120 | 300 | 999) {
                println!(
                    "chrono frame {frame}: warp={} mission={:?} queued={:?} target={:?} beam={:?} fraction={:?} doing={:?}",
                    actor.is_warping_in(),
                    actor_hot.mission().current(),
                    actor_hot.mission().queued(),
                    sim.test_parts()
                        .substrate
                        .entities
                        .attack_target(actor.stable_id()),
                    sim.test_parts()
                        .substrate
                        .entities
                        .temporal(rider)
                        .warp_target(),
                    actor.foot_speed.applied_fraction(),
                    actor.mission_leaf.as_infantry().map(|leaf| leaf.doing())
                );
            }
        }
        assert!(frozen, "rider freezes the target after hidden cooldown");
        assert!(
            stop_observed,
            "carrier Stop clears TarCom and retains the native Guard beam"
        );
        assert!(
            completed,
            "carrier distance releases it, or the complete Temporal chain erases it"
        );
    }
}

#[test]
fn retail_battle_fortress_forbidden_weapons_do_not_gain_transport_permission() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for weapon in [
        "DefuseKit",
        "MakeupKit",
        "BadTeeth",
        "GoodTeeth",
        "Punch",
        "Smash",
        "TerrorBomb",
        "IvanBomber",
        "Mummypunch",
    ] {
        assert!(
            !retail.rules.weapon(weapon).unwrap().fire_in_transport,
            "{weapon}"
        );
    }
    // Native NeverUse selection excludes the scanner. Permission alone must
    // not turn an Engineer into a repair gunner in an OpenTopped carrier.
    let scanner = retail.rules.weapon("VirtualScanner").unwrap();
    assert!(scanner.fire_in_transport);
    assert!(scanner.never_use);
}
