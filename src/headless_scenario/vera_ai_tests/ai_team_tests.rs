// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Retail skirmishes whose computer teams run under VERA AI's commander.

use crate::headless_scenario::{HeadlessScenario, SIM_TICK_MS, battle_session, load_session};
use crate::sim::world::Simulation;
use crate::sim::team_script_vm::TeamRosterVmForTest;

/// XMP03T4 with the local house idle and three computer houses: Russia
/// (Hard), Yuri (Normal) and France (Easy). Returns the computer houses.
fn retail_skirmish() -> (HeadlessScenario, Vec<crate::sim::intern::InternedId>) {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    retail_battle(
        |_| {},
        &[
            (LaunchCountry::Russia, AiDifficulty::Hard),
            (LaunchCountry::Yuri, AiDifficulty::Normal),
            (LaunchCountry::France, AiDifficulty::Easy),
        ],
    )
}

/// XMP03T4 with the local house idle, as `configure` adjusts the battle
/// session, against the computer `opponents`. Returns the computer houses.
fn retail_battle(
    configure: impl FnOnce(&mut crate::skirmish_launch::SkirmishLaunchSession),
    opponents: &[(
        crate::skirmish_launch::LaunchCountry,
        crate::skirmish_launch::AiDifficulty,
    )],
) -> (HeadlessScenario, Vec<crate::sim::intern::InternedId>) {
    use crate::sim::intern::InternedId;

    let ra2 = std::path::PathBuf::from(
        std::env::var("RA2_DIR").expect("set RA2_DIR to the retail RA2/YR install directory"),
    );
    // A four-start map: fewer start waypoints than houses would seed the
    // extra starts at random, which the lobby never allows.
    let map = "XMP03T4.MAP";
    let mut session = battle_session(map, opponents);
    configure(&mut session);
    let scenario = load_session(&ra2, map, 0x00C0_FFEE, session).unwrap();
    let computers: Vec<InternedId> = scenario
        .sim()
        .houses()
        .iter()
        .filter(|(_, house)| !house.is_human() && !house.multiplay_passive())
        .map(|(&id, _)| id)
        .collect();
    assert_eq!(computers.len(), opponents.len());
    (scenario, computers)
}

/// Idle sleep changes no result (`world::idle_sleep`): in a retail
/// skirmish with the scale battle's switches on, every frame matches with
/// sleep on and off.
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn retail_skirmish_plays_the_same_frames_with_idle_sleep_off() {
    let drive = |sleep: bool| {
        let (mut scenario, _) = retail_skirmish();
        let sim = &mut scenario.runtime.simulation;
        sim.batch_path_searches();
        sim.batch_target_scans();
        sim.separate_turn_streams(true);
        sim.sleep_idle_objects(sleep);
        let hashes: Vec<u64> = (0..300)
            .map(|_| {
                scenario.tick();
                scenario.sim().state_hash()
            })
            .collect();
        let sim = scenario.sim();
        (hashes, sim.steady_ai_visits() + sim.idle_sleep_counts().1)
    };
    let (asleep, counted) = drive(true);
    assert!(counted > 300, "{counted} visits counted with sleep on");
    let (awake, none) = drive(false);
    assert_eq!(none, 0, "no visit counted with sleep off");
    let first_apart = asleep.iter().zip(&awake).position(|(a, b)| a != b);
    assert_eq!(first_apart, None, "the first frame that differs");
}

/// Whether `entity` aims at an object of another house.
fn aims_at_another_house(sim: &Simulation, entity: &crate::sim::game_entity::GameEntity) -> bool {
    match sim.entities().attack_target_of(entity.stable_id()) {
        Some(crate::sim::combat::TargetKind::Entity(id)) => sim
            .entities()
            .get(id)
            .is_some_and(|target| target.owner() != entity.owner()),
        _ => false,
    }
}

/// Spawns `types` for the first house of `country`, in order, on free
/// infantry cells within 15 cells of its base centre.
fn spawn_beside_base(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    country: &str,
    types: &[&str],
) -> (crate::sim::intern::InternedId, Vec<u64>) {
    let house = house_of(sim, country);
    let (bx, by) = sim.houses()[&house]
        .base_center()
        .expect("the base has a centre");
    let cells = (0..900).map(|n| (i32::from(bx) + n % 30 - 15, i32::from(by) + n / 30 - 15));
    let spawned = spawn_on_free_cells(sim, rules, house, cells, types);
    (house, spawned)
}

/// The first house of `country`.
fn house_of(sim: &Simulation, country: &str) -> crate::sim::intern::InternedId {
    let country_id = sim
        .interner()
        .get(country)
        .expect("retail country interned");
    sim.houses()
        .iter()
        .find(|(_, house)| house.country() == Some(country_id))
        .map(|(&id, _)| id)
        .expect("a house of the country")
}

/// Spawns `types` for `house`, in order, each on the next of `cells`
/// that is a free infantry cell.
fn spawn_on_free_cells(
    sim: &mut Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    house: crate::sim::intern::InternedId,
    cells: impl IntoIterator<Item = (i32, i32)>,
    types: &[&str],
) -> Vec<u64> {
    use crate::sim::movement::locomotor::MovementLayer;

    let owner = sim.interner().resolve(house).to_string();
    let free: Vec<(u16, u16)> = cells
        .into_iter()
        .filter_map(|(rx, ry)| {
            let (rx, ry) = (u16::try_from(rx).ok()?, u16::try_from(ry).ok()?);
            let walkable = sim
                .path_grid()
                .is_some_and(|grid| grid.is_walkable_for_infantry(rx, ry));
            let empty = sim
                .occupancy()
                .get(rx, ry)
                .is_none_or(|cell| cell.is_empty_on(MovementLayer::Ground));
            (walkable && empty).then_some((rx, ry))
        })
        .collect();
    let mut free = free.into_iter();
    types
        .iter()
        .map(|type_name| {
            free.by_ref()
                .find_map(|(rx, ry)| {
                    let z = sim.terrain_cell_level(rx, ry).unwrap_or(0);
                    sim.spawn_object_at_height(type_name, &owner, rx, ry, 0, z, rules)
                })
                .expect("a free cell")
        })
        .collect()
}

/// The cells within 10 of `centre` on both axes, nearest first.
fn cells_nearest(centre: (i32, i32)) -> Vec<(i32, i32)> {
    let mut offsets: Vec<(i32, i32)> = (0..441).map(|n| (n % 21 - 10, n / 21 - 10)).collect();
    offsets.sort_by_key(|&(dx, dy)| (dx * dx + dy * dy, dy, dx));
    offsets
        .into_iter()
        .map(|(dx, dy)| (centre.0 + dx, centre.1 + dy))
        .collect()
}

/// Two retail Yuri TeamTypes whose members are spawned on the free cells
/// nearest the Yuri house's base centre once the bases stand: "Yuri
/// Infantry - M1" (`05FFB46C-G`, five Initiates and an engineer, script
/// `0,4 / 49 / 0,1`) and "Yuri Engineers" (`08B95EFC-G`,
/// `54 / 0,6 / 49 / 0,9 / 0,2`). The first team may recruit the house's
/// own Initiates; its leader's action 0 scan finds another house's
/// infantry, which an Initiate of the team attacks. For the second it
/// prints whether an engineer aimed at another house's building.
///
/// The cells 15 north of that base lie in no zone (0xFFFF), and
/// `Evaluate_Candidate`'s zone test (`0x006F7E7E..0x006F7E9C`) rejects
/// every quarry of a leader standing there: action 0 finds nothing, the
/// script runs out and the team is gone.
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn retail_yuri_teams_attack() {
    use crate::map::entities::EntityCategory;

    let (mut scenario, _) = retail_skirmish();
    for _ in 0..1500 {
        scenario.tick();
    }
    let runtime = &mut scenario.runtime;
    let (sim, resources) = (&mut runtime.simulation, &runtime.resources);
    let yuri = house_of(sim, "YuriCountry");
    let (bx, by) = sim.houses()[&yuri]
        .base_center()
        .expect("the base has a centre");
    let spawned = spawn_on_free_cells(
        sim,
        &resources.rules,
        yuri,
        cells_nearest((i32::from(bx), i32::from(by))),
        &[
            "INIT",
            "INIT",
            "INIT",
            "INIT",
            "INIT",
            "YENGINEER",
            "YENGINEER",
            "YENGINEER",
        ],
    );
    let factory_scan = sim.direct_greatest_threat(
        &resources.rules,
        None,
        spawned[5],
        crate::sim::combat::ScanMission::Quarry {
            mask: 0x1000,
            only_target_house_enemy: false,
        },
    );
    eprintln!(
        "a Yuri engineer's quarry-6 scan: {:?}",
        factory_scan.map(|pick| match pick {
            crate::sim::combat::TargetKind::Entity(id) => sim
                .interner()
                .resolve(sim.entities().get(id).unwrap().type_ref())
                .to_owned(),
            cell => format!("{cell:?}"),
        })
    );
    let teams: Vec<u64> = ["05FFB46C-G", "08B95EFC-G"]
        .into_iter()
        .map(|team_type| {
            let id = sim
                .interner()
                .get(team_type)
                .expect("retail TeamType interned");
            sim.create_team(id, Some(yuri), &resources.rules)
                .expect("under the TeamType's Max=")
        })
        .collect();
    let initiate = sim.interner().get("INIT").expect("INIT interned");
    let engineer = sim.interner().get("YENGINEER").expect("YENGINEER interned");
    let aims_at_a_building = |sim: &Simulation, id: u64| {
        let Some(entity) = sim.entities().get(id) else {
            return false;
        };
        aims_at_another_house(sim, entity)
            && matches!(
                sim.entities().attack_target_of(id),
                Some(crate::sim::combat::TargetKind::Entity(target))
                    if sim.entities().get(target).is_some_and(|target| {
                        target.category() == EntityCategory::Structure
                    })
            )
    };
    let (mut infantry_attacked, mut engineer_attacked) = (false, false);
    for frame in 1..=3_000u32 {
        scenario.tick();
        let sim = scenario.sim();
        infantry_attacked |= sim
            .team_script_vm()
            .vm_for_test()
            .team(teams[0])
            .is_some_and(|team| {
                team.members().any(|id| {
                    sim.entities().get(id).is_some_and(|entity| {
                        entity.type_ref() == initiate && aims_at_another_house(sim, entity)
                    })
                })
            });
        engineer_attacked |= spawned.iter().any(|&id| {
            sim.entities()
                .get(id)
                .is_some_and(|entity| entity.type_ref() == engineer)
                && aims_at_a_building(sim, id)
        });
        let report = if frame <= 1000 {
            frame % 50 == 0
        } else {
            frame % 500 == 0
        };
        if report {
            for &team_id in &teams {
                let Some(team) = sim.team_script_vm().vm_for_test().team(team_id) else {
                    eprintln!("frame {frame}: team {team_id} is gone");
                    continue;
                };
                let members: Vec<String> = team
                    .members()
                    .filter_map(|id| sim.entities().get_with_hot(id))
                    .map(|(entity, hot)| {
                        format!(
                            "{}@({},{}) m{} aims away {}",
                            sim.interner().resolve(entity.type_ref()),
                            entity.position.rx(),
                            entity.position.ry(),
                            hot.mission().effective().raw(),
                            aims_at_another_house(sim, entity),
                        )
                    })
                    .collect();
                eprintln!(
                    "frame {frame}: team {team_id} action {} at line {}, formed {}: {members:?}",
                    team.current_action(sim.team_script_vm().vm_for_test()),
                    team.cursor(),
                    team.formed(),
                );
            }
        }
        if infantry_attacked && engineer_attacked {
            break;
        }
    }
    eprintln!("an engineer aimed at another house's building: {engineer_attacked}");
    assert!(
        infantry_attacked,
        "no Initiate aimed at another house's object"
    );
}

/// Two retail transport TeamTypes, each in a duel against an idle local
/// house that starts with only its MCV (`UnitCount=0`), deployed on the
/// first frame, so that undefended construction yard is the team's
/// least-threat target (mode 0):
/// - "Soviet Engineer vs Ally" (`0C143EFC-G`: an HTK and five SENGINEER,
///   `58,131086 / 14 / 43 / 47,2 / 8,0 / 49 / 46,131074`), Russia against
///   America;
/// - "Allied Tanya vs Soviet Con" (`0AD4D7BC-G`: a Night Hawk, Tanya,
///   three GIs and a Guardian GI, `TransportsReturnOnUnload=yes`,
///   `58,7 / 14 / 43 / 47,25 / 8,2 / 46,131097 / 49`), France against
///   Russia.
///
/// Each team's members are spawned beside the computer base once it
/// stands. The infantry board the transport, leaving the team (actions
/// 14 and 43); it carries them to the yard (47) and unloads them, and
/// they rejoin the team (8). Five riders fill the Night Hawk, so action
/// 14 finishes on its no-transport arm without archiving a cell (only a
/// transport with a seat left reaches `Set_ArchiveTarget @ 0x0070C610`).
/// It keeps the post its Area Guard archived before the team stepped
/// (`TeamClass::AI @ 0x006E9140` spares a `TransportsReturnOnUnload=`
/// transport's archive), and the unload sends it out of the team to that
/// post.
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn retail_transport_teams_load_and_unload() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    for (local, opponent, country, team_type, types) in [
        (
            LaunchCountry::America,
            LaunchCountry::Russia,
            "Russians",
            "0C143EFC-G",
            [
                "HTK",
                "SENGINEER",
                "SENGINEER",
                "SENGINEER",
                "SENGINEER",
                "SENGINEER",
            ],
        ),
        (
            LaunchCountry::Russia,
            LaunchCountry::France,
            "French",
            "0AD4D7BC-G",
            ["SHAD", "TANY", "E1", "E1", "E1", "GGI"],
        ),
    ] {
        let (mut scenario, _) = retail_battle(
            |session| {
                session.local_slot_mut().country = local;
                session.options.unit_count = 0;
            },
            &[(opponent, AiDifficulty::Hard)],
        );
        let sim = scenario.sim();
        let human = sim
            .houses()
            .iter()
            .find(|(_, house)| house.is_human())
            .map(|(&id, _)| id)
            .expect("the local house");
        let mcv = sim
            .entities()
            .iter_sorted()
            .find(|(_, entity)| entity.owner() == human)
            .map(|(id, _)| id)
            .expect("the local MCV");
        let deploy = CommandEnvelope::new(
            human,
            sim.session().tick() + 1,
            Command::DeployMcv { entity_id: mcv },
        );
        scenario
            .runtime
            .advance_frame(
                &[deploy],
                SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("simulation frame failed; prior world mutations remain");
        for _ in 0..1500 {
            scenario.tick();
        }
        let runtime = &mut scenario.runtime;
        let (sim, resources) = (&mut runtime.simulation, &runtime.resources);
        let yards: Vec<String> = sim
            .entities()
            .iter_sorted()
            .filter(|(_, entity)| entity.owner() == human)
            .map(|(_, entity)| sim.interner().resolve(entity.type_ref()).to_string())
            .collect();
        eprintln!("{team_type}: the local house owns {yards:?}");
        // The members stand together in a free 3x3 block, within Stray of
        // their mean, the team's centre (`Calc_Center @ 0x006EAEE0`).
        // Action 14 (`0x006ED200`) sends a member farther off there on
        // Move before it joins, and a Night Hawk in flight cannot be
        // boarded: on Move with a NavCom it answers its passengers
        // NEGATIVE (`UnitClass::Receive_Radio`,
        // `0x007377F5..0x0073780D`), and a cell they stand in refuses its
        // landing (State 4, `0x0054C6CE..0x0054C714`, to Stop_Moving at
        // `0x0054CA3C`).
        let house = house_of(sim, country);
        let (bx, by) = sim.houses()[&house]
            .base_center()
            .expect("the base has a centre");
        let free = |sim: &Simulation, rx: i32, ry: i32| {
            let (Ok(x), Ok(y)) = (u16::try_from(rx), u16::try_from(ry)) else {
                return false;
            };
            sim.path_grid()
                .is_some_and(|grid| grid.is_walkable_for_infantry(x, y))
                && sim.occupancy().get(x, y).is_none_or(|cell| {
                    cell.is_empty_on(crate::sim::movement::locomotor::MovementLayer::Ground)
                })
        };
        let block = (0..900)
            .map(|n| (i32::from(bx) + n % 30 - 15, i32::from(by) + n / 30 - 15))
            .find(|&(rx, ry)| (-1..=1).all(|dy| (-1..=1).all(|dx| free(&*sim, rx + dx, ry + dy))))
            .expect("a free 3x3 block beside the base");
        let spawned =
            spawn_on_free_cells(sim, &resources.rules, house, cells_nearest(block), &types);
        let id = sim
            .interner()
            .get(team_type)
            .expect("retail TeamType interned");
        // The computer house may already have made the team; then it
        // recruits the new members.
        let team_id = sim
            .create_team(id, Some(house), &resources.rules)
            .or_else(|| {
                sim.team_script_vm()
                    .vm_for_test()
                    .teams_in_order()
                    .find(|team| team.team_type_id() == Some(id) && team.owner() == house)
                    .map(|team| team.id())
            })
            .expect("a team of the TeamType");
        let (transport, infantry) = (spawned[0], &spawned[1..]);
        // The transport's cell, which a computer's Foot on Area Guard
        // archives as its post (`FootClass::Mission_AreaGuard`,
        // `0x004D6D78..0x004D6DB9`) before the team steps.
        let post = sim
            .entities()
            .get(transport)
            .map(|entity| (entity.position.rx(), entity.position.ry()))
            .expect("the transport stands");
        // The first frame all the infantry were aboard the transport and
        // its archive then, the first frame after that they were all
        // members again, and the first frame the team stood without the
        // transport, with its NavCom then. A team whose engineers took the
        // only building ends instead: action 46 (`0x006EE310`) finds no
        // target and completes, and `TeamClass::AI` destroys a team run
        // past its script's end (`0x006E9140`, to `0x006E9713`).
        let (mut loaded, mut archive, mut unloaded) = (None, None, None);
        let mut transport_left = None;
        let mut present = (true, vec![true; spawned.len()]);
        for frame in 1..=6_000u32 {
            scenario.tick();
            let sim = scenario.sim();
            let team = sim.team_script_vm().vm_for_test().team(team_id);
            let aboard = infantry.iter().all(|&id| {
                sim.entities().get(id).is_some_and(|entity| {
                    entity.passenger_role().inside_transport_id() == Some(transport)
                })
            });
            if loaded.is_none() && aboard {
                loaded = Some(frame);
            }
            if loaded.is_some() && unloaded.is_none() {
                archive = sim
                    .entities()
                    .get(transport)
                    .and_then(|entity| entity.archive_target());
            }
            let rejoined = team.is_some_and(|team| {
                infantry
                    .iter()
                    .all(|&id| team.members().any(|member| member == id))
            });
            if loaded.is_some() && unloaded.is_none() && rejoined {
                unloaded = Some(frame);
            }
            let now = (
                team.is_some(),
                spawned
                    .iter()
                    .map(|&id| sim.entities().get(id).is_some())
                    .collect::<Vec<_>>(),
            );
            let changed = now != present;
            present = now;
            if frame % 250 == 0 || unloaded == Some(frame) || changed {
                let members: Vec<String> = spawned
                    .iter()
                    .map(|&id| {
                        let Some((entity, hot)) = sim.entities().get_with_hot(id) else {
                            return format!("{id}:gone");
                        };
                        format!(
                            "{}@({},{}) hp{} m{} {} nav {:?}{}",
                            sim.interner().resolve(entity.type_ref()),
                            entity.position.rx(),
                            entity.position.ry(),
                            hot.health().current(),
                            hot.mission().effective().raw(),
                            match sim.team_script_vm().team_for_member(id) {
                                Some((member_team, _)) if member_team == team_id => "in",
                                Some(_) => "in another team",
                                None => "out",
                            },
                            entity.navigation.nav_com(),
                            if entity.passenger_role().is_inside_transport() {
                                " aboard"
                            } else {
                                ""
                            },
                        )
                    })
                    .collect();
                match team {
                    Some(team) => eprintln!(
                        "frame {frame}: {team_type} action {} at line {}: {members:?}",
                        team.current_action(sim.team_script_vm().vm_for_test()),
                        team.cursor(),
                    ),
                    None => eprintln!("frame {frame}: {team_type} is gone: {members:?}"),
                }
            }
            if let Some(done) = unloaded {
                if transport_left.is_none()
                    && team.is_some_and(|team| team.members().all(|member| member != transport))
                {
                    transport_left = Some((
                        frame,
                        sim.entities()
                            .get(transport)
                            .and_then(|entity| entity.navigation.nav_com()),
                    ));
                }
                if frame >= done + 60 {
                    break;
                }
            }
        }
        eprintln!(
            "{team_type}: aboard at {loaded:?}, transport archive {archive:?}, \
             rejoined after unloading at {unloaded:?}, transport left with its \
             NavCom at {transport_left:?}"
        );
        assert!(loaded.is_some(), "{team_type}: the infantry never boarded");
        assert!(
            unloaded.is_some(),
            "{team_type}: the infantry never rejoined"
        );
        if team_type == "0AD4D7BC-G" {
            let (x, y) = post;
            assert_eq!(
                archive,
                Some(crate::sim::combat::TargetKind::Cell(x, y)),
                "the full Night Hawk archived a cell over its post"
            );
            assert_eq!(
                transport_left.map(|(_, nav_com)| nav_com),
                Some(Some(crate::sim::components::NavTargetRef::Cell {
                    rx: x,
                    ry: y
                })),
                "the Night Hawk left its team for its post"
            );
        } else {
            assert_eq!(transport_left, None, "the HTK left its team");
        }
    }
}

/// "Soviet MCV" (`043F83EC-G`: one SMCV, script `043F23CC-G`
/// `54 / 9 / 49`, which the Hard "Soviet MCV - H" trigger makes for a
/// house without a Construction Yard) for a Hard Soviet AI against an
/// idle America on XMP03T4. Once the base stands its yard is removed, and
/// an SMCV is spawned beside the base for the team. The MCV becomes a
/// yard again, it leaves the team as it does, and the team is done with
/// its TeamType's `Max=` slot free. The house's own MCV routes act on a
/// team member too (UnitClass::AI's Hunt queue has no team check), so
/// the deploy may be theirs: the test prints the MCV's orders.
/// [`retail_soviet_mcv_team_deploys_its_mcv_by_action_9`] isolates
/// action 9.
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn retail_hard_soviet_mcv_team_rebuilds_its_yard() {
    use crate::sim::mission::MissionType;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let (mut scenario, _) = retail_battle(|_| {}, &[(LaunchCountry::Russia, AiDifficulty::Hard)]);
    for _ in 0..1500 {
        scenario.tick();
    }
    let yards = |sim: &Simulation, owner| -> Vec<u64> {
        sim.entities()
            .values_with_status()
            .filter(|(entity, status)| {
                !status.is_dying()
                    && entity.owner() == owner
                    && sim.interner().resolve(entity.type_ref()) == "NACNST"
            })
            .map(|(entity, _)| entity.stable_id())
            .collect()
    };
    let runtime = &mut scenario.runtime;
    let (sim, resources) = (&mut runtime.simulation, &runtime.resources);
    let soviet = house_of(sim, "Russians");
    let lost = yards(sim, soviet);
    assert!(!lost.is_empty(), "the base has a yard");
    for yard in &lost {
        sim.uninit_with_rules(*yard, &resources.rules);
    }
    let (_, spawned) = spawn_beside_base(sim, &resources.rules, "Russians", &["SMCV"]);
    let mcv = spawned[0];
    let team_type = sim
        .interner()
        .get("043F83EC-G")
        .expect("retail TeamType interned");
    let team = sim
        .create_team(team_type, Some(soviet), &resources.rules)
        .or_else(|| {
            sim.team_script_vm()
                .vm_for_test()
                .teams_in_order()
                .find(|team| team.team_type_id() == Some(team_type) && team.owner() == soviet)
                .map(|team| team.id())
        })
        .expect("a team of the TeamType");
    let (mut joined, mut on_9, mut rebuilt, mut done) = (None, None, None, None);
    let mut orders: Vec<(u32, Option<MissionType>, Option<MissionType>)> = Vec::new();
    for frame in 1..=3_000u32 {
        scenario.tick();
        let sim = scenario.sim();
        let line = sim.team_script_vm().vm_for_test().team(team);
        if joined.is_none() && line.is_some_and(|line| line.members().any(|id| id == mcv)) {
            joined = Some(frame);
        }
        if on_9.is_none() && line.is_some_and(|line| line.cursor() == 1) {
            on_9 = Some((frame, line.map(|line| line.member_count())));
        }
        if let Some((_, hot)) = sim
            .entities()
            .get_with_hot(mcv)
            .filter(|(_, hot)| !hot.status().is_dying())
        {
            let order = (
                hot.mission().current().known(),
                hot.mission().queued().known(),
            );
            if orders.last().is_none_or(|last| (last.1, last.2) != order) {
                orders.push((frame, order.0, order.1));
            }
        }
        if rebuilt.is_none() && !yards(sim, soviet).is_empty() {
            rebuilt = Some(frame);
        }
        if done.is_none() && line.is_none_or(|line| line.cursor() >= 2) {
            done = Some(frame);
        }
        if rebuilt.is_some() && done.is_some() {
            break;
        }
    }
    let sim = scenario.sim();
    let live = sim
        .team_script_vm()
        .vm_for_test()
        .teams_in_order()
        .filter(|line| line.team_type_id() == Some(team_type) && line.owner() == soviet)
        .count();
    eprintln!(
        "MCV team: joined at {joined:?}, on action 9 {on_9:?}, yard rebuilt at {rebuilt:?}, \
         done at {done:?}, {live} left of the type; MCV orders (frame, current, queued) \
         {orders:?}"
    );
    assert!(joined.is_some(), "the MCV never joined the team");
    assert!(rebuilt.is_some(), "no yard was rebuilt");
    assert!(done.is_some(), "the team stayed on its script");
    assert_eq!(live, 0, "the TeamType's Max= slot is still taken");
}

/// The "Soviet MCV" team (`043F83EC-G`) of a Hard Soviet AI on XMP03T4,
/// with an SMCV spawned beside the standing base for it and the house's
/// `AutoBaseBuilding` latch cleared, so neither UnitClass::AI's Hunt
/// queue nor Mission_Guard's Unload arm deploys the MCV. Put on line 1,
/// action 9 asks the yard to stand at the MCV's own cell and orders it
/// to Unload; Mission_Unload deploys it, it leaves the team as a yard, and
/// the team, empty, is done.
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn retail_soviet_mcv_team_deploys_its_mcv_by_action_9() {
    use crate::sim::mission::{MissionId, MissionType};
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let (mut scenario, _) = retail_battle(|_| {}, &[(LaunchCountry::Russia, AiDifficulty::Hard)]);
    for _ in 0..1500 {
        scenario.tick();
    }
    let yards = |sim: &Simulation, owner| -> usize {
        sim.entities()
            .values_with_status()
            .filter(|(entity, status)| {
                !status.is_dying()
                    && entity.owner() == owner
                    && sim.interner().resolve(entity.type_ref()) == "NACNST"
            })
            .count()
    };
    let runtime = &mut scenario.runtime;
    let (sim, resources) = (&mut runtime.simulation, &runtime.resources);
    let soviet = house_of(sim, "Russians");
    let standing = yards(sim, soviet);
    let house = sim
        .houses_mut_for_test()
        .get_mut(&soviet)
        .expect("the Soviet house");
    house.set_ai_activation_for_test(crate::sim::house_state::HouseAiActivationLatches {
        auto_base_building: false,
        ..house.ai_activation()
    });
    // The first cell near the base where a yard can stand from every
    // origin within a cell of it: the MCV's own cell (action 9's test),
    // Deploy's (-1, -1), and a cell of drift.
    let yard = resources.rules.object("NACNST").expect("retail NACNST");
    let (bx, by) = sim.houses()[&soviet]
        .base_center()
        .expect("the base has a centre");
    let mut around: Vec<(i32, i32)> = (0..1681).map(|n| (n % 41 - 20, n / 41 - 20)).collect();
    around.sort_by_key(|&(dx, dy)| (dx * dx + dy * dy, dy, dx));
    let (rx, ry) = around
        .into_iter()
        .map(|(dx, dy)| (i32::from(bx) + dx, i32::from(by) + dy))
        .find(|&(rx, ry)| {
            (-1..=1).all(|dy| {
                (-1..=1).all(|dx| {
                    let (Ok(x), Ok(y)) = (i16::try_from(rx + dx), i16::try_from(ry + dy)) else {
                        return false;
                    };
                    sim.can_place_building_at_for_test(&resources.rules, yard, (x, y))
                })
            })
        })
        .and_then(|(rx, ry)| Some((u16::try_from(rx).ok()?, u16::try_from(ry).ok()?)))
        .expect("room for a yard near the base");
    let z = sim.terrain_cell_level(rx, ry).unwrap_or(0);
    let owner = sim.interner().resolve(soviet).to_string();
    let mcv = sim
        .spawn_object_at_height("SMCV", &owner, rx, ry, 0, z, &resources.rules)
        .expect("the MCV spawns");
    let team_type = sim
        .interner()
        .get("043F83EC-G")
        .expect("retail TeamType interned");
    let team = sim
        .create_team(team_type, Some(soviet), &resources.rules)
        .or_else(|| {
            sim.team_script_vm()
                .vm_for_test()
                .teams_in_order()
                .find(|team| team.team_type_id() == Some(team_type) && team.owner() == soviet)
                .map(|team| team.id())
        })
        .expect("a team of the TeamType");
    // A full team forms and starts its script over (`0x006E91AD..
    // 0x006E91F5`), so it is put on line 1 once formed.
    let mut joined = None;
    for frame in 1..=60u32 {
        scenario.tick();
        if scenario
            .sim()
            .team_script_vm()
            .vm_for_test()
            .team(team)
            .is_some_and(|line| line.formed() && line.members().any(|id| id == mcv))
        {
            joined = Some(frame);
            break;
        }
    }
    assert!(joined.is_some(), "the MCV never joined the team");
    scenario
        .runtime
        .simulation
        .team_script_vm_mut()
        .vm_mut_for_test()
        .seek_line_for_test(team, 1);
    let (mut ordered, mut deployed, mut done) = (None, None, None);
    for frame in 1..=1_500u32 {
        scenario.tick();
        let sim = scenario.sim();
        let line = sim.team_script_vm().vm_for_test().team(team);
        if ordered.is_none()
            && line.is_some_and(|line| line.cursor() == 1)
            && sim.entities().mission(mcv).is_some_and(|mission| {
                mission.effective() == MissionId::from_known(MissionType::Unload)
            })
        {
            ordered = Some(frame);
        }
        if deployed.is_none() && yards(sim, soviet) > standing {
            deployed = Some(frame);
        }
        if done.is_none() && line.is_none_or(|line| line.cursor() >= 2) {
            done = Some(frame);
        }
        if deployed.is_some() && done.is_some() {
            break;
        }
    }
    eprintln!(
        "MCV team, house routes off, MCV at ({rx},{ry}): joined at {joined:?}, Unload on \
         action 9 at {ordered:?}, deployed at {deployed:?}, done at {done:?}"
    );
    assert!(
        ordered.is_some(),
        "action 9 never ordered the MCV to Unload"
    );
    assert!(deployed.is_some(), "the MCV did not deploy");
    assert!(done.is_some(), "the team stayed on its script");
}
