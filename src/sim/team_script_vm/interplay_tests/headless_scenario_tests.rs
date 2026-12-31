//! Team-script tests moved from `sim/headless_scenario/mod.rs` (its `mod retail_construction_tests`).

use crate::headless_scenario::load_session;
use crate::sim::headless_scenario::*;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;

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

/// Advances one frame with the commands now due, as `tick` does with none.
fn tick_with_due_commands(scenario: &mut HeadlessScenario) -> crate::sim::world::SimFrameOutput {
    let commands = scenario.runtime.simulation.take_due_commands();
    scenario
        .runtime
        .advance_frame(
            &commands,
            SIM_TICK_MS,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("simulation frame failed")
}

/// "Yuri Armor - E1" (`05FC195C-G`: three Lashers and a Gattling Tank,
/// the "Yuri Unit Hunter" script `54 / 61 / 0,5 / 49 / 0,4 / 0,1`) for a
/// Normal Yuri against an idle America on XMP03T4. Once the base stands,
/// a Yuri Tank Bunker is placed on the nearest open ground beside it and
/// the team's members are spawned there. Action 61 sends the first
/// member that the bunker admits into it, and the team goes on past it.
/// Then the stock "Yuri Chaos - M1" (`07C0304C-G`, one Chaos Drone, the
/// same script) reaches action 61 beside a second, free bunker: the
/// drone (`Bunkerable=no`) stays in its team and the team goes on.
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn retail_yuri_armor_team_mans_a_tank_bunker() {
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let (mut scenario, _) = retail_battle(|_| {}, &[(LaunchCountry::Yuri, AiDifficulty::Normal)]);
    crate::sim::team_script_vm::attach(&mut scenario.runtime.simulation);
    for _ in 0..1500 {
        scenario.tick();
    }
    let runtime = &mut scenario.runtime;
    let (sim, resources) = (&mut runtime.simulation, &runtime.resources);
    let yuri = house_of(sim, "YuriCountry");
    let (bx, by) = sim.houses()[&yuri]
        .base_center()
        .expect("the base has a centre");
    // A 2x2 foundation inside a free 4x4 square, so a tank can reach it,
    // where the bunker's own placement test admits it (the AI's base
    // changes which free cells are ramps, ore or otherwise unbuildable).
    let placing = std::sync::Arc::clone(resources);
    let open = move |sim: &Simulation, rx: i32, ry: i32| {
        let (Ok(x), Ok(y)) = (i16::try_from(rx), i16::try_from(ry)) else {
            return false;
        };
        let natbnk = placing.rules.object("NATBNK").expect("retail NATBNK");
        sim.can_place_building_at_for_test(&placing.rules, natbnk, (x, y))
            && (-1..3).all(|dy| {
                (-1..3).all(|dx| {
                    let (Ok(x), Ok(y)) = (u16::try_from(rx + dx), u16::try_from(ry + dy)) else {
                        return false;
                    };
                    sim.path_grid()
                        .is_some_and(|grid| grid.is_walkable_for_infantry(x, y))
                        && sim
                            .occupancy()
                            .get(x, y)
                            .is_none_or(|cell| cell.is_empty_on(MovementLayer::Ground))
                })
            })
    };
    let (rx, ry) = cells_nearest((i32::from(bx), i32::from(by)))
        .into_iter()
        .find(|&(rx, ry)| open(&*sim, rx, ry))
        .and_then(|(rx, ry)| Some((u16::try_from(rx).ok()?, u16::try_from(ry).ok()?)))
        .expect("open ground beside the base");
    let z = sim.terrain_cell_level(rx, ry).unwrap_or(0);
    let owner = sim.interner().resolve(yuri).to_string();
    let bunker = sim
        .spawn_object_at_height("NATBNK", &owner, rx, ry, 0, z, &resources.rules)
        .expect("the bunker spawns");
    let (_, members) = spawn_beside_base(
        sim,
        &resources.rules,
        "YuriCountry",
        &["LTNK", "LTNK", "LTNK", "YTNK"],
    );
    let team_type = sim
        .interner()
        .get("05FC195C-G")
        .expect("retail TeamType interned");
    // The computer house may already have made the team; then it
    // recruits the new members.
    let team = sim
        .create_team(team_type, Some(yuri), &resources.rules)
        .or_else(|| {
            sim.team_script_vm()
                .teams_in_order()
                .find(|team| team.team_type_id() == Some(team_type) && team.owner() == yuri)
                .map(|team| team.id())
        })
        .expect("a team of the TeamType");
    let (mut seeking, mut installed, mut passed) = (None, None, None);
    for frame in 1..=3_000u32 {
        scenario.tick();
        let sim = scenario.sim();
        if seeking.is_none() {
            seeking = members
                .iter()
                .find(|&&id| {
                    sim.entities()
                        .get(id)
                        .is_some_and(|entity| entity.seldom.radio_contacts.slot(0) == Some(bunker))
                })
                .map(|&id| (frame, id));
        }
        if installed.is_none() {
            installed = sim
                .entities()
                .bunker(bunker)
                .occupant()
                .filter(|occupant| members.contains(occupant))
                .map(|occupant| (frame, occupant));
        }
        let vm = sim.team_script_vm().vm();
        let line = vm
            .team(team)
            .map(|team| (team.cursor(), team.current_action(vm)));
        if passed.is_none() && line.is_none_or(|(cursor, _)| cursor >= 2) {
            passed = Some((frame, line));
        }
        if frame % 250 == 0 {
            eprintln!(
                "frame {frame}: team line {line:?}, seeking {seeking:?}, installed {installed:?}"
            );
        }
        if installed.is_some() && passed.is_some() {
            break;
        }
    }
    eprintln!(
        "bunker at ({rx},{ry}): sought at {seeking:?}, manned at {installed:?}, \
         the team passed action 61 at {passed:?}"
    );
    assert!(installed.is_some(), "no team member manned the bunker");
    assert!(passed.is_some(), "the team stayed on action 61");

    let runtime = &mut scenario.runtime;
    let (sim, resources) = (&mut runtime.simulation, &runtime.resources);
    let (fx, fy) = cells_nearest((i32::from(bx), i32::from(by)))
        .into_iter()
        .find(|&(rx, ry)| open(&*sim, rx, ry))
        .and_then(|(rx, ry)| Some((u16::try_from(rx).ok()?, u16::try_from(ry).ok()?)))
        .expect("more open ground beside the base");
    let z = sim.terrain_cell_level(fx, fy).unwrap_or(0);
    let free = sim
        .spawn_object_at_height("NATBNK", &owner, fx, fy, 0, z, &resources.rules)
        .expect("the second bunker spawns");
    spawn_beside_base(sim, &resources.rules, "YuriCountry", &["CAOS"]);
    let team_type = sim
        .interner()
        .get("07C0304C-G")
        .expect("retail TeamType interned");
    let team = sim
        .create_team(team_type, Some(yuri), &resources.rules)
        .or_else(|| {
            sim.team_script_vm()
                .teams_in_order()
                .find(|team| team.team_type_id() == Some(team_type) && team.owner() == yuri)
                .map(|team| team.id())
        })
        .expect("a team of the TeamType");
    let (mut on_61, mut past) = (None, None);
    for frame in 1..=3_000u32 {
        scenario.tick();
        let sim = scenario.sim();
        let Some(line) = sim.team_script_vm().team(team) else {
            break;
        };
        let members: Vec<u64> = line.members().collect();
        if line.cursor() == 1 {
            on_61 = Some((frame, members));
        } else if line.cursor() >= 2 && on_61.is_some() {
            let held = sim.entities().get(free).is_none_or(|bunker| {
                sim.entities().bunker(free).occupant().is_some()
                    || bunker.seldom.radio_contacts.slot(0).is_some()
            });
            past = Some((frame, members, held));
            break;
        }
    }
    eprintln!("Chaos Drone team: on action 61 {on_61:?}, past it {past:?}");
    let (_, on_61) = on_61.expect("the Chaos Drone team never reached action 61");
    let (_, members, held) = past.expect("the Chaos Drone team stayed on action 61");
    assert!(
        !on_61.is_empty(),
        "the team reached action 61 without a drone"
    );
    assert_eq!(members, on_61, "a drone left its team at action 61");
    assert!(!held, "the second bunker was taken");
}

/// "Soviet SChop vs All" (`07C3092C-G`: two Siege Choppers, script
/// `54 / 53 / 47,131072 / 9 / 0,9 / 49 / 0,2 / 0,1`) for a Normal Soviet
/// AI against an idle America on XMP03T4, with two Siege Choppers spawned
/// beside the standing base for the team.
///
/// The team holds on action 54, as natively. Each chopper reaches the
/// gather point and hovers there: a `DeployToLand=` simple deployer's
/// State 2 holds without clearing the moving byte (`0x0054BE09..0x0054BE2F`).
/// So `Coordinate_Move` keeps its NavCom (`Is_Moving` at `0x006EBDA2`) and
/// counts it unarrived (`0x006EBF01..0x006EBF13`); only a `BalloonHover=`
/// member is let off (`0x006EBED5..0x006EBEFB`). Ares bug 895814 reports
/// this of the game: the AI's Siege Choppers run their script only once an
/// enemy is within range, and `BalloonHover=yes` cures it. That release is
/// not reproduced here.
///
/// Put on line 3 instead, as action 6 would, the team's action 9 orders
/// each chopper (`IsSimpleDeployer=`) to Unload, and they start to land.
/// Action 9 is done at once, and the team's next attack order queues
/// Attack over their Unload, as `Coordinate_Attack` does natively
/// (`0x006EB79A..0x006EB7B5`): Unit vt+0x4E4 (`0x00736D50`) keeps only a
/// `DeployToFire=` unit, or a computer one deploying into a `TickTank=`
/// building, on Unload, and the Siege Chopper is neither. The queued
/// Attack waits while the chopper comes down
/// (`UnitClass::Is_Ready_To_Commence @ 0x00744270`, the moving arm
/// `0x007442C2..0x00744327`; a descending jumpjet is moving,
/// `JumpjetLocomotionClass::Is_Moving_Now @ 0x0054D0D0`), so each takes
/// it once it is down, before it deploys.
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn retail_soviet_siege_chopper_team_holds_then_attacks_undeployed() {
    use crate::sim::mission::MissionType;
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::{STATE_DESCEND, STATE_HOLD};
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let (mut scenario, _) = retail_battle(|_| {}, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
    crate::sim::team_script_vm::attach(&mut scenario.runtime.simulation);
    for _ in 0..1500 {
        scenario.tick();
    }
    let runtime = &mut scenario.runtime;
    let (sim, resources) = (&mut runtime.simulation, &runtime.resources);
    let (soviet, choppers) =
        spawn_beside_base(sim, &resources.rules, "Russians", &["SCHP", "SCHP"]);
    let team_type = sim
        .interner()
        .get("07C3092C-G")
        .expect("retail TeamType interned");
    let team = sim
        .create_team(team_type, Some(soviet), &resources.rules)
        .or_else(|| {
            sim.team_script_vm()
                .teams_in_order()
                .find(|team| team.team_type_id() == Some(team_type) && team.owner() == soviet)
                .map(|team| team.id())
        })
        .expect("a team of the TeamType");
    // Hovering on Move at its destination in State 2, with a NavCom and
    // the moving byte set (State 1 passes through State 2 at lift-off);
    // the team recruits the choppers on its first frames.
    let holding = |sim: &Simulation, id: u64| {
        sim.entities().get_with_hot(id).is_some_and(|(entity, hot)| {
            let at = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            hot.mission().current().known() == Some(MissionType::Move)
                && entity.navigation.nav_com().is_some()
                && entity
                    .locomotor
                    .as_ref()
                    .and_then(|locomotor| locomotor.jumpjet_runtime())
                    .is_some_and(|jumpjet| {
                        let to = jumpjet.destination();
                        jumpjet.phase() == STATE_HOLD
                            && jumpjet.moving()
                            && (to.x, to.y) == (at.x, at.y)
                    })
        })
    };
    let mut held = None;
    for frame in 1..=1_500u32 {
        scenario.tick();
        let sim = scenario.sim();
        let line = sim.team_script_vm().team(team).expect("the team lives");
        assert!(
            line.cursor() <= 0,
            "the team left action 54 at frame {frame}"
        );
        let both = choppers
            .iter()
            .all(|&id| line.members().any(|member| member == id) && holding(sim, id));
        match held {
            None if both => held = Some(frame),
            Some(since) => assert!(
                both,
                "a chopper left the team or its hold at frame {frame} (held from {since})"
            ),
            None => {}
        }
    }
    let since = held.expect("the choppers never held at the gather point");
    let sim = scenario.sim();
    let cells: Vec<_> = choppers
        .iter()
        .filter_map(|&id| sim.entities().get(id))
        .map(|entity| {
            (
                (entity.position.rx(), entity.position.ry()),
                entity.navigation.nav_com(),
            )
        })
        .collect();
    eprintln!("Siege Chopper team: held on action 54 from frame {since}: {cells:?}");
    assert!(since <= 1_000, "the choppers held only from frame {since}");

    scenario
        .runtime
        .simulation
        .team_script_vm_mut()
        .vm_mut()
        .seek_line_for_test(team, 3);
    // The phase of each chopper's jumpjet, its height, whether it is
    // deployed and its mission.
    let state = |sim: &Simulation, id: u64| {
        let (entity, hot) = sim.entities().get_with_hot(id).expect("the chopper lives");
        (
            entity
                .locomotor
                .as_ref()
                .and_then(|locomotor| locomotor.jumpjet_runtime())
                .map(|jumpjet| jumpjet.phase()),
            crate::sim::movement::air_movement::current_fly_height(
                entity,
                hot.status().on_bridge(),
                sim.resolved_terrain(),
            ),
            entity.is_deployed(),
            hot.mission().current().known(),
        )
    };
    let (mut on_9, mut past, mut attacking) = (None, None, None);
    // Each chopper's state on the first frame it is on Attack.
    let mut ordered = vec![None; choppers.len()];
    for frame in 1..=600u32 {
        scenario.tick();
        let sim = scenario.sim();
        let states: Vec<_> = choppers.iter().map(|&id| state(sim, id)).collect();
        assert!(
            states.iter().all(|state| !state.2),
            "a chopper deployed at frame {frame}: {states:?}"
        );
        for (first, state) in ordered.iter_mut().zip(&states) {
            if first.is_none() && state.3 == Some(MissionType::Attack) {
                *first = Some((frame, *state));
            }
        }
        let cursor = sim.team_script_vm().team(team).map(|team| team.cursor());
        if on_9.is_none() && cursor == Some(3) {
            on_9 = Some((frame, states.clone()));
        }
        if past.is_none() && on_9.is_some() && cursor.is_none_or(|cursor| cursor >= 4) {
            past = Some(frame);
        }
        if states
            .iter()
            .all(|state| state.3 == Some(MissionType::Attack))
        {
            attacking = Some((frame, cursor, states));
            break;
        }
    }
    eprintln!(
        "Siege Chopper team: on action 9 {on_9:?}, past it at {past:?}, attacking at \
         {attacking:?}"
    );
    let (_, unloading) = on_9.expect("the team never ran action 9");
    assert!(
        unloading.iter().all(|state| {
            state.0 == Some(STATE_DESCEND) && state.3 == Some(MissionType::Unload)
        }),
        "action 9 did not set both choppers landing to unload: {unloading:?}"
    );
    assert!(past.is_some(), "the team stayed on action 9");
    attacking.expect("no attack order took the choppers off Unload");
    eprintln!("Siege Chopper team: each chopper's first Attack frame {ordered:?}");
    // Is_Ready_To_Commence @ 0x00744270 holds the queued Attack while the
    // jumpjet moves, so none takes it on the way down (it was once
    // expected in the air).
    assert!(
        ordered
            .iter()
            .flatten()
            .all(|(_, state)| state.0 != Some(STATE_DESCEND)),
        "a chopper took Attack while it was descending: {ordered:?}"
    );
}

/// A Normal Soviet house's Rhino, in no team, shot by a GI beside it:
/// `UnitClass::ReceiveDamage`'s computer-owner response gives it the GI
/// as its NavCom and queues Move (`combat::unit_damage_response`), it
/// drives off its cell at the GI, and crushes it.
#[test]
#[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
fn retail_computer_rhino_runs_at_the_gi_that_shoots_it() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::{MissionId, MissionType};
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let (mut scenario, _) = retail_battle(|_| {}, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
    crate::sim::team_script_vm::attach(&mut scenario.runtime.simulation);
    for _ in 0..60 {
        scenario.tick();
    }
    let runtime = &mut scenario.runtime;
    let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
    let (_, spawned) = spawn_beside_base(sim, rules, "Russians", &["HTNK"]);
    let rhino = spawned[0];
    let start = {
        let entity = sim.entities().get(rhino).expect("the Rhino");
        (entity.position.rx(), entity.position.ry())
    };
    let america = house_of(sim, "Americans");
    let gi = spawn_on_free_cells(
        sim,
        rules,
        america,
        cells_nearest((i32::from(start.0), i32::from(start.1))),
        &["E1"],
    )[0];
    let tick = sim.session().tick();
    sim.queue_command(CommandEnvelope::new(
        america,
        tick + 1,
        Command::Attack {
            attacker_id: gi,
            target_id: rhino,
        },
    ));
    let full = sim.entities().health(rhino).unwrap().current();
    let move_mission = MissionId::from_known(MissionType::Move);
    let (mut hit, mut charged, mut moved, mut died) = (None, None, None, None);
    let (mut gi_cell, mut crushed) = (None, false);
    for frame in 1..=600u32 {
        let output = tick_with_due_commands(&mut scenario);
        let sim = scenario.sim();
        let (entity, hot) = sim.entities().get_with_hot(rhino).expect("the Rhino lives");
        if hit.is_none() && hot.health().current() < full {
            assert!(
                sim.team_script_vm().team_for_member(rhino).is_none(),
                "the Rhino joined a team before the hit"
            );
            hit = Some(frame);
        }
        if charged.is_none()
            && entity.navigation.nav_com() == Some(NavTargetRef::object(gi))
            && (hot.mission().queued() == move_mission || hot.mission().current() == move_mission)
        {
            charged = Some(frame);
        }
        if charged.is_some()
            && moved.is_none()
            && (entity.position.rx(), entity.position.ry()) != start
        {
            moved = Some(frame);
        }
        match sim
            .entities()
            .get_with_core(gi)
            .filter(|(_, core)| !core.status().is_dying() && core.health().current() > 0)
        {
            Some((gi, _)) => gi_cell = Some((gi.position.rx(), gi.position.ry())),
            None => {
                died = Some(frame);
                // The per-cell crush plays the victim's `CrushSound=` at
                // the crusher's Location, in the victim's own cell.
                crushed = output.sound_events.iter().any(|event| {
                    matches!(
                        event,
                        crate::sim::world::SimSoundEvent::EntityCrushed { world, .. }
                            if gi_cell
                                == Some((world.to_cell_sub_z().0, world.to_cell_sub_z().1))
                    )
                });
                break;
            }
        }
    }
    eprintln!(
        "hit {hit:?}, charged {charged:?}, moved {moved:?}, GI died {died:?}, crushed {crushed}"
    );
    assert!(hit.is_some(), "the GI never hit the Rhino");
    assert!(
        charged >= hit,
        "the Rhino never took the GI as its NavCom on Move"
    );
    assert!(moved.is_some(), "the Rhino never left its cell");
    assert!(died.is_some(), "the GI survived");
    assert!(crushed, "the GI died, but not under the Rhino");
}
