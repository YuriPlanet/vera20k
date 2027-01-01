//! Tests for the bomb owner. `native_bomb_corpus` compares against
//! `tools/spatial_oracle/bomb_class.json`, produced by running the original
//! BombClass/BombListClass code under Unicorn; the rest are Rust regression
//! tests of the production paths.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::bomb_attach_for_test;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::bomb_defuse_for_test;
use crate::sim::world::intern_rule_type_ids;
use crate::util::fixed_math::SimFixed;

const RULES: &str = "\
[AudioVisual]
BombAttachSound=CrazyIvanAttack
BombTickingSound=CrazyIvanBombTick
[CombatDamage]
IvanWarhead=IvanWH
IvanDamage=450
IvanTimedDelay=450
C4Warhead=Super
[InfantryTypes]
0=IVAN
1=ENGINEER
2=SCOUT3
[VehicleTypes]
0=HTNK
1=LTNK
[AircraftTypes]
[BuildingTypes]
0=GAPOWR
1=CAGARR
2=CABHUT
[Warheads]
0=IvanBomb
1=IvanWH
2=BombDisarm
3=Super
[IVAN]
Strength=125
Speed=4
Sight=6
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=IvanBomber
Explodes=yes
Ivan=yes
[ENGINEER]
Strength=75
Speed=4
Sight=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=DefuseKit
Engineer=yes
BombSight=4
[SCOUT3]
Strength=50
Speed=4
Sight=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
BombSight=3
[HTNK]
Strength=1000
Speed=4
ROT=5
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
[LTNK]
Strength=300
Speed=4
ROT=5
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
[GAPOWR]
Strength=750
Foundation=2x2
Power=100
[CAGARR]
Strength=750
Foundation=2x2
CanBeOccupied=yes
[CABHUT]
Strength=1000
Foundation=1x1
BridgeRepairHut=yes
[IvanBomber]
Damage=400
ROF=50
Range=1.5
Projectile=Invisible
Warhead=IvanBomb
[DefuseKit]
Damage=1
ROF=20
Range=1.5
Projectile=InvisibleAll
Warhead=BombDisarm
[Invisible]
Inviso=yes
[InvisibleAll]
Inviso=yes
[IvanBomb]
IvanBomb=yes
[BombDisarm]
BombDisarm=yes
[IvanWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
CellSpread=1.5
PercentAtMax=.25
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
";

fn rules() -> RuleSet {
    rules_from(RULES)
}

fn rules_from(text: &str) -> RuleSet {
    RuleSet::from_ini_with_sounds_for_test(
        &IniFile::from_str(text),
        &["CrazyIvanAttack", "CrazyIvanBombTick"],
    )
    .expect("bomb rules")
}

/// Americans (human) and Russians (computer), in that house order.
fn sim(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    for (name, side, human) in [("Americans", 0, true), ("Russians", 1, false)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    sim
}

fn arena(seed: u64, rules: &RuleSet) -> (Simulation, crate::sim::pathfinding::PathGrid) {
    let mut sim = sim(seed);
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    (sim, grid)
}

/// Spawn one object; a vehicle needs a cell without other objects.
fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn entity(sim: &Simulation, id: u64) -> &GameEntity {
    sim.substrate.entities.get(id).expect("entity")
}

/// Kill `id` with one sourceless hit.
fn kill(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let strength = sim.substrate.entities.health(id).unwrap().current();
    let super_wh = sim.interner.intern("Super");
    let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
        id,
        strength,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        super_wh,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    sim.commit_direct_damage_receiver(
        rules,
        None,
        hit,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(sim.substrate.entities.health(id).unwrap().current(), 0);
}

fn bomb(sim: &Simulation, id: u64) -> Option<&Bomb> {
    sim.bombs.record(id)
}

/// The human Americans send every order, a computer House's unit's too:
/// the DoList skips computer Houses' events (0x0064C4FB..0x0064C50D), and
/// MegaMission never compares sender and actor (0x004C71F6..0x004C721F).
fn attack(sim: &mut Simulation, attacker: u64, target: u64) {
    let sender = sim
        .interner
        .get("Americans")
        .expect("the fixture's human House");
    sim.queue_command(CommandEnvelope::new(
        sender,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: attacker,
            target_id: target,
        },
    ));
}

/// One frame; returns the native frame it ran as.
fn step(sim: &mut Simulation, rules: &RuleSet, grid: &crate::sim::pathfinding::PathGrid) -> i32 {
    let frame = sim.session.binary_frame() as i32;
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
    frame
}

/// Run until `done` holds after a frame; the frame it held after.
fn run_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &crate::sim::pathfinding::PathGrid,
    frames: usize,
    mut done: impl FnMut(&Simulation) -> bool,
) -> Option<i32> {
    for _ in 0..frames {
        let frame = step(sim, rules, grid);
        if done(sim) {
            return Some(frame);
        }
    }
    None
}

#[derive(serde::Deserialize)]
struct NativeBombCase {
    input: serde_json::Value,
    #[serde(default)]
    bombs: Vec<serde_json::Value>,
    #[serde(default)]
    bomb: Option<serde_json::Value>,
    #[serde(default)]
    events: Vec<serde_json::Value>,
    #[serde(default)]
    technos: Vec<serde_json::Value>,
    #[serde(default)]
    expired: Option<u64>,
    #[serde(default)]
    frame_index: Option<i64>,
    #[serde(default)]
    list: Option<serde_json::Value>,
    #[serde(default)]
    result: Option<serde_json::Value>,
}

fn native_bomb(fields: &serde_json::Value) -> Bomb {
    let int = |key: &str| fields[key].as_i64().unwrap_or(0) as i32;
    Bomb::for_test(
        fields["planter"].as_u64(),
        InternedId::default(),
        int("start"),
        int("end"),
    )
}

/// The original BombClass bodies, case by case, against VERA's: Attach's
/// gates and stores (end = start + IvanTimedDelay as a plain 32-bit add, the
/// planter's house, the attach sound for that house's player only), the
/// fuse boundary (IsTimerExpired: signed `Frame > end`), the clock frame,
/// Detonate's silent limbo branch and its source, Defuse, and the AI_Update
/// fuse check. Death bombs (`+0x30 = 1`) and spent or carrier-less records
/// have no VERA state and are skipped. The DetonateAtCoord arm rows reduce to
/// Attach's and Defuse's own gates (a non-Techno or missing target or firer
/// reaches Attach as null) and are exercised end to end by the production
/// tests below; the GetFireError rows are compared by
/// `native_fire_error_corpus`.
#[test]
fn native_bomb_corpus() {
    let cases: Vec<NativeBombCase> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bomb_class.json",
    ))
    .unwrap();
    assert_eq!(cases.len(), 97);
    let mut compared = 0;
    for case in cases {
        let input = &case.input;
        let name = input["name"].as_str().unwrap();
        let section = input["section"].as_str().unwrap();
        let native_rules = &input["rules"];
        let delay = native_rules["delay"].as_i64().unwrap_or(450) as i32;
        let flicker = native_rules["flicker"].as_i64().unwrap_or(8) as i32;
        let preset: Vec<&serde_json::Value> = input["bombs"]
            .as_array()
            .map(|bombs| bombs.iter().collect())
            .unwrap_or_default();
        let skipped = preset.iter().any(|fields| {
            fields["kind"].as_i64().unwrap_or(0) != 0
                || fields["spent"].as_i64().unwrap_or(0) != 0
                || fields["carrier"].is_null()
        });
        match section {
            "timer" if !skipped => {
                let frame = input["frame"].as_i64().unwrap() as i32;
                let expected = case.expired == Some(1);
                assert_eq!(native_bomb(preset[0]).expired(frame), expected, "{name}");
            }
            "clock" if !skipped => {
                let frame = input["frame"].as_i64().unwrap() as i32;
                assert_eq!(
                    native_bomb(preset[0]).clock_frame(frame, delay, flicker),
                    case.frame_index.map(|index| index as i32),
                    "{name}"
                );
            }
            "attach" | "detonate" | "defuse" | "expiry" if !skipped => {
                check_world_case(&case, name, section, delay);
            }
            _ => continue,
        }
        compared += 1;
    }
    // 55 state-machine rows less the six VERA cannot hold (death bombs,
    // spent or carrier-less records); the GetFireError rows are compared by
    // `native_fire_error_corpus`.
    assert_eq!(compared, 49);
}

/// The corpus's `fire_error` rows ran `TechnoClass::GetFireError`'s two bomb
/// gates (`0x006FCB8D..0x006FCBCD`) alone: ILLEGAL (5), or on to the next
/// gate. Here the one GetFireError port answers them in full, range unasked,
/// for the weapon's own carrier at the planter's house (the Engineer's
/// BombDisarm, the Ivan's IvanBomb, an omni-firing tank gun otherwise)
/// against the row's Unit; a row that went on clears every later gate.
#[test]
fn native_fire_error_corpus() {
    let rules = rules_from(&format!(
        "{}[TankGun]\nDamage=90\nRange=5.75\nProjectile=Cannon\nWarhead=Super\nOmniFire=yes\n\
         [Cannon]\nAG=yes\n",
        RULES.replace("[LTNK]\n", "[LTNK]\nPrimary=TankGun\n")
    ));
    let cases: Vec<NativeBombCase> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bomb_class.json",
    ))
    .unwrap();
    let mut compared = 0;
    for case in cases
        .iter()
        .filter(|case| case.input["section"] == "fire_error")
    {
        let input = &case.input;
        let name = input["name"].as_str().unwrap();
        let flag = |key: &str| input[key].as_bool() == Some(true);
        let NativeWorld { mut sim, ids, .. } = native_world(input, &rules);
        let firer_type = if flag("bomb_disarm") {
            "ENGINEER"
        } else if flag("ivan_bomb") {
            "IVAN"
        } else {
            "LTNK"
        };
        let firer = spawn(&mut sim, &rules, firer_type, "house0", 11, 11);
        let code = crate::sim::combat::fire_error_world::FireSubject {
            occupancy: &sim.substrate.occupancy,
            entities: &sim.substrate.entities,
            spawn_managers: &sim.substrate.spawn_managers,
            bombs: &sim.bombs,
            voxel_anims: &sim.substrate.voxel_anims,
            interner: &sim.interner,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            alliances: &sim.house_alliances,
            active_wave_links: &sim.active_wave_links,
            houses: &sim.houses,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            power_states: &sim.power_states,
            rules: &rules,
            fog: None,
            firer: entity(&sim, firer),
            obj: rules.object(firer_type).unwrap(),
            target: Some(crate::sim::combat::TargetKind::Entity(ids[0])),
            weapon_index: 0,
        }
        .fire_error(false);
        let expected = match case.result.as_ref().and_then(serde_json::Value::as_i64) {
            Some(5) => crate::sim::combat::fire_error::FireError::Illegal,
            _ => {
                assert_eq!(case.result, Some(serde_json::json!("continue")), "{name}");
                crate::sim::combat::fire_error::FireError::Ok
            }
        };
        assert_eq!(code, expected, "{name}");
        compared += 1;
    }
    assert_eq!(compared, 5);
}

/// A corpus case's world: house `n` is `house{n}`, each techno stands at its
/// native Location, and a bomb is held only by the carrier whose `+0x38`
/// points at it (VERA keeps the record on its carrier; a record nothing points
/// at is no bomb). A carrier drawn as `visible` starts seen by the local house.
struct NativeWorld {
    sim: Simulation,
    ids: Vec<u64>,
    houses: Vec<InternedId>,
}

fn native_world(input: &serde_json::Value, rules: &RuleSet) -> NativeWorld {
    let mut sim = sim(9);
    let houses: Vec<InternedId> = (0..4)
        .map(|n| {
            let id = sim.interner.intern(&format!("house{n}"));
            sim.houses
                .register(HouseState::new(id, 0, None, false, 0, 10));
            id
        })
        .collect();
    sim.session
        .set_binary_frame_for_test(input["frame"].as_i64().unwrap_or(1000) as u32);
    let technos = input["technos"].as_array().unwrap();
    let ids: Vec<u64> = technos
        .iter()
        .enumerate()
        .map(|(n, techno)| {
            let kind = match techno["rtti"].as_u64().unwrap_or(0x0F) {
                0x0F => match techno["bomb_sight"].as_i64().unwrap_or(0) {
                    4 => "ENGINEER",
                    3 => "SCOUT3",
                    _ => "IVAN",
                },
                0x06 if techno["bridge_hut"].as_bool() == Some(true) => "CABHUT",
                0x06 => "GAPOWR",
                _ => "HTNK",
            };
            let owner = format!("house{}", techno["house"].as_u64().unwrap_or(0));
            let id = spawn(&mut sim, rules, kind, &owner, 10 + 4 * n as u16, 10);
            let (entity, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(id)
                .unwrap();
            if let Some(location) = techno["location"].as_array() {
                let axis = |i: usize| location[i].as_i64().unwrap() as i32;
                entity.position.set_rx_for_test((axis(0) / 256) as u16);
                entity
                    .position
                    .set_sub_x_for_test(SimFixed::from_num(axis(0) % 256));
                entity.position.set_ry_for_test((axis(1) / 256) as u16);
                entity
                    .position
                    .set_sub_y_for_test(SimFixed::from_num(axis(1) % 256));
                entity.position.set_exact_z_leptons_for_test(Some(axis(2)));
            }
            // Native's detector list holds exactly the objects on the map with
            // a BombSight (Unlimbo adds, Limbo removes), so an unlisted one is
            // one in limbo.
            let unlisted_detector = techno["bomb_sight"].as_i64().unwrap_or(0) != 0
                && !input["detectors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|listed| listed.as_u64() == Some(n as u64));
            status.lifecycle_mut_for_test().set_in_limbo_for_test(
                techno["in_limbo"].as_bool() == Some(true) || unlisted_detector,
            );
            id
        })
        .collect();
    let local = houses[input["local_house"].as_u64().unwrap_or(0) as usize];
    for (n, fields) in input["bombs"].as_array().into_iter().flatten().enumerate() {
        let slot = fields["carrier"].as_u64().unwrap() as usize;
        if technos[slot]["bomb"].as_u64() != Some(n as u64) {
            continue;
        }
        let mut bomb = native_bomb(fields);
        bomb.set_planter_for_test(fields["planter"].as_u64().map(|n| ids[n as usize]));
        bomb.set_planter_house_for_test(houses[fields["house"].as_u64().unwrap_or(0) as usize]);
        bomb.set_ticking_sound_for_test(
            (fields["ticking_sound"].as_i64() != Some(-1)).then(|| "CrazyIvanBombTick".to_owned()),
        );
        if technos[slot]["visible"].as_u64() == Some(1) {
            let (word, bit) = house_bit(&sim.houses, local).unwrap();
            let mut seen_by = vec![0; word + 1];
            seen_by[word] = bit;
            bomb.refresh_visibility(&seen_by);
        }
        sim.bombs.records.insert(ids[slot], bomb.clone());
        sim.bombs.carriers.insert(ids[slot]);
    }
    sim.sound_events.clear_for_test();
    NativeWorld { sim, ids, houses }
}

/// Build the case's technos and bombs in a world and run VERA's side.
fn check_world_case(case: &NativeBombCase, name: &str, section: &str, delay: i32) {
    let input = &case.input;
    let mut text = RULES.replace("IvanTimedDelay=450", &format!("IvanTimedDelay={delay}"));
    if input["rules"]["attach_sound"].as_i64() == Some(-1) {
        text = text.replace("BombAttachSound=CrazyIvanAttack\n", "");
    }
    if input["rules"]["ticking_sound"].as_i64() == Some(-1) {
        text = text.replace("BombTickingSound=CrazyIvanBombTick\n", "");
    }
    let rules = rules_from(&text);
    let NativeWorld {
        mut sim,
        ids,
        houses: _,
    } = native_world(input, &rules);
    let index = |value: &serde_json::Value| value.as_u64().map(|n| ids[n as usize]);
    match section {
        // Ares BombListClass_Plant_AllTechnos (hook 0x438E86) admits any
        // Techno planter, so the stock refusal of another has no Ares row.
        "attach"
            if rules.ares_form()
                && input["planter"].as_u64().is_some_and(|n| {
                    input["technos"][n as usize]["rtti"]
                        .as_u64()
                        .unwrap_or(0x0F)
                        != 0x0F
                }) => {}
        "attach" => {
            let planter = index(&input["planter"]).unwrap_or(u64::MAX);
            let target = index(&input["target"]);
            let carrier_before = target.and_then(|id| bomb(&sim, id)).cloned();
            bomb_attach_for_test(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                &sim.house_alliances,
                &mut sim.sound_events,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.bombs,
                sim.session.binary_frame(),
                planter,
                target,
                &rules,
            );
            let native = case.bombs.first();
            match native {
                Some(native) => {
                    let carrier = index(&input["target"]).unwrap();
                    let planted = bomb(&sim, carrier).expect("planted");
                    assert_eq!(planted.planter(), Some(planter), "{name}");
                    let house = native["house"].as_str().unwrap();
                    assert_eq!(
                        sim.interner.resolve(planted.planter_house()),
                        house,
                        "{name}"
                    );
                    assert_eq!(
                        (planted.start_frame(), planted.end_frame()),
                        (
                            native["start"].as_i64().unwrap() as i32,
                            native["end"].as_i64().unwrap() as i32
                        ),
                        "{name}: the fuse"
                    );
                    assert!(sim.bombs.carriers.contains(&carrier), "{name}");
                    assert_eq!(
                        bomb_ticking_sound(&sim.bombs, carrier),
                        (native["ticking_sound"].as_i64() != Some(-1))
                            .then_some("CrazyIvanBombTick"),
                        "{name}: the ticking cue is captured"
                    );
                    let countdown = case.list.as_ref().unwrap()["countdown"].as_i64();
                    assert_eq!(
                        Some(i64::from(sim.bombs.visibility_countdown)),
                        countdown,
                        "{name}: 0x00438FCA"
                    );
                    // The sound is the planter's player's only: VERA names
                    // the planter's house; the app matches the local player.
                    let local = format!("house{}", input["local_house"].as_u64().unwrap_or(0));
                    let heard = sim.sound_events.iter().any(|event| {
                        matches!(event, SimSoundEvent::VocAt { audible_to: Some(houses), .. }
                            if sim.interner.resolve(houses[0]) == local)
                    });
                    let native_heard = case.events.iter().any(|event| event[0] == "play_at");
                    assert_eq!(heard, native_heard, "{name}: the attach sound");
                }
                None => {
                    assert_eq!(
                        target.and_then(|id| bomb(&sim, id)),
                        carrier_before.as_ref(),
                        "{name}: nothing planted"
                    );
                    assert!(sim.sound_events.is_empty(), "{name}");
                    let countdown = case.list.as_ref().unwrap()["countdown"].as_i64();
                    assert_eq!(
                        Some(i64::from(sim.bombs.visibility_countdown)),
                        countdown,
                        "{name}: the countdown is left alone"
                    );
                }
            }
        }
        "detonate" => {
            let carrier = ids[1];
            let native_blast = case.events.iter().any(|event| event[0] == "area_damage");
            let blast = crate::sim::world::Simulation::take_bomb_blast(
                &sim.interner,
                &sim.session,
                &mut sim.substrate,
                &sim.map.resolved_terrain,
                &mut sim.bombs,
                &mut sim.sound_events,
                carrier,
                &rules,
            );
            assert!(
                bomb(&sim, carrier).is_none(),
                "{name}: the record goes first"
            );
            assert_eq!(blast.is_some(), native_blast, "{name}: silent in limbo");
            if let Some(blast) = blast {
                let event = case
                    .events
                    .iter()
                    .find(|event| event[0] == "area_damage")
                    .unwrap();
                let native_source = event[3]
                    .as_str()
                    .map(|name| ids[name["techno".len()..].parse::<usize>().unwrap()]);
                assert_eq!(
                    blast.source,
                    native_source.unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
                    "{name}: the source"
                );
                // Native always ends a hut's 5x5 scan in 0x00574C20 or
                // 0x00574000; which one is the shared hut dispatcher's choice
                // (bridge_orchestrator), not the bomb's.
                let hut = case
                    .events
                    .iter()
                    .any(|event| event[0] == "bridge_low" || event[0] == "bridge_high");
                assert_eq!(blast.bridge_hut, hut, "{name}: the hut");
            }
        }
        "defuse" => {
            let carrier = ids[1];
            bomb_defuse_for_test(&mut sim.sound_events, &mut sim.bombs, carrier);
            assert!(bomb(&sim, carrier).is_none(), "{name}");
            assert!(!sim.bombs.carriers.contains(&carrier), "{name}");
        }
        "expiry" => {
            let carrier = ids[0];
            let had = bomb(&sim, carrier).is_some();
            sim.bomb_fuse_step(
                carrier,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let detonated = had && bomb(&sim, carrier).is_none();
            let native = case.events.iter().any(|event| event[0] == "detonate");
            assert_eq!(detonated, native, "{name}");
        }
        _ => unreachable!(),
    }
    let _ = &case.technos;
    let _ = &case.bomb;
}

/// `BombListClass::UpdateAll` against the corpus's `update_all` rows: the
/// countdown after the call, each carrier's BombVisible for the local player
/// (the planter's house, or a listed detector of that player inside
/// `BombSight << 8`, through Sqrt_Approx), and where the ticking loop plays
/// (at the Location while out of limbo, stopped in limbo). Only the purge
/// rows have no counterpart because expired or defused records go immediately.
#[test]
fn native_update_all_corpus() {
    let cases: Vec<NativeBombCase> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/bomb_class.json",
    ))
    .unwrap();
    let rules = rules();
    let mut compared = 0;
    for case in cases
        .iter()
        .filter(|case| case.input["section"] == "update_all")
    {
        let input = &case.input;
        let name = input["name"].as_str().unwrap();
        if name.starts_with("update_purges") {
            continue;
        }
        let NativeWorld {
            mut sim,
            ids,
            houses,
        } = native_world(input, &rules);
        let local = houses[input["local_house"].as_u64().unwrap_or(0) as usize];
        sim.session.set_current_house_for_test(Some(local));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                input["game_mode"].as_i64() != Some(0),
            ),
        );
        // The fixture generator makes the planter human in this case.
        // Its exported inputs only retain the separate PlayerControl list.
        if name == "update_campaign_human_planter" {
            sim.houses
                .get_mut(&houses[0])
                .unwrap()
                .set_is_human_for_test(true);
        }
        for index in input["player_control"].as_array().into_iter().flatten() {
            let id = houses[index.as_u64().unwrap() as usize];
            sim.houses
                .get_mut(&id)
                .unwrap()
                .set_player_control_for_test(true);
        }
        sim.bombs.visibility_countdown = input["countdown"].as_i64().unwrap() as i32;
        crate::sim::world::Simulation::bomb_list_update(
            &sim.interner,
            &mut sim.substrate,
            &sim.houses,
            &sim.map.resolved_terrain,
            &mut sim.bombs,
            &mut sim.sound_events,
            &rules,
        );
        let list = case.list.as_ref().unwrap();
        assert_eq!(
            i64::from(sim.bombs.visibility_countdown),
            list["countdown"].as_i64().unwrap(),
            "{name}: countdown"
        );
        for (slot, native) in case.technos.iter().enumerate() {
            if bomb(&sim, ids[slot]).is_some() {
                assert_eq!(
                    sim.bomb_seen_by(ids[slot], local),
                    native["visible"] == 1,
                    "{name}: techno{slot} BombVisible"
                );
            }
        }
        let technos = input["technos"].as_array().unwrap();
        let carrier_of = |bomb_name: &serde_json::Value| {
            let n: u64 = bomb_name.as_str().unwrap()["bomb".len()..].parse().unwrap();
            let slot = technos
                .iter()
                .position(|techno| techno["bomb"].as_u64() == Some(n))
                .unwrap();
            ids[slot]
        };
        for event in &case.events {
            match event[0].as_str().unwrap() {
                "play_at" | "update_loop" => {
                    let (coords, owner) = if event[0] == "play_at" {
                        (&event[2], &event[3])
                    } else {
                        (&event[1], &event[2])
                    };
                    let at =
                        bomb_ticking_coord(&sim.substrate.entities, &sim.bombs, carrier_of(owner))
                            .unwrap_or_else(|| panic!("{name}: the loop plays"));
                    assert_eq!(
                        bomb_ticking_sound(&sim.bombs, carrier_of(owner)),
                        Some("CrazyIvanBombTick"),
                        "{name}: the retained cue plays"
                    );
                    let native: Vec<i32> = coords
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_i64().unwrap() as i32)
                        .collect();
                    assert_eq!(vec![at.x, at.y, at.z], native, "{name}: at the Location");
                }
                "voc_release" => {
                    let carrier = carrier_of(&event[1]);
                    assert!(
                        bomb_ticking_coord(&sim.substrate.entities, &sim.bombs, carrier).is_none(),
                        "{name}"
                    );
                    assert!(
                        sim.sound_events.iter().any(|event| matches!(
                            event,
                            SimSoundEvent::AnimationStopped { anim_id, stop_sound_id: None, .. }
                                if *anim_id == ticking_sound_owner(carrier)
                        )),
                        "{name}: limbo hard-stops the handle before the countdown"
                    );
                }
                other => panic!("{name}: unexpected {other}"),
            }
        }
        // The ticking pass reads the bomb's retained cue, copied from
        // Rules+0x20C at 0x00438EFD. A saved -1 stays silent.
        if input["bombs"][0]["ticking_sound"].as_i64() == Some(-1) {
            assert!(case.events.is_empty(), "{name}");
            assert!(
                bomb_carriers(&sim.bombs)
                    .iter()
                    .all(|&carrier| bomb_ticking_sound(&sim.bombs, carrier).is_none()),
                "{name}"
            );
        }
        compared += 1;
    }
    // 27 rows less two purge rows.
    assert_eq!(compared, 25);
}

/// Stock layered rules/ART -> explicit Attack -> infantry FireAt -> Attach.
/// `FireOnce` clears the planter's target in the same object turn, before
/// another order or the victim's fuse can run.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_fire_once_ivan_releases_target_on_attach() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, grid) = arena(21, rules);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let tank = spawn(&mut sim, rules, "HTNK", "Americans", 12, 10);
    let ivan = spawn(&mut sim, rules, "IVAN", "Russians", 11, 10);
    assert!(rules.weapon("IvanBomber").unwrap().fire_once);
    attack(&mut sim, ivan, tank);
    run_until(&mut sim, rules, &grid, 200, |sim| bomb(sim, tank).is_some())
        .expect("the stock shot attaches a bomb");
    assert_eq!(bomb(&sim, tank).unwrap().planter(), Some(ivan));
    assert!(
        sim.substrate.entities.attack_target_of(ivan).is_none(),
        "FireAt must clear the FireOnce target in the attach frame"
    );

    let terrain = sim.map.resolved_terrain.as_ref().unwrap().clone();
    let bytes = crate::sim::snapshot::GameSnapshot::save_validated(&sim, 0, 0, "FireOnce", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("snapshot")
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    restored.install_resolved_terrain_for_new_map(terrain);
    assert!(restored.rebuild_dynamic_navigation(rules));
    intern_rule_type_ids(&mut restored.interner, rules);
    restored.resolve_type_handles(rules);
    // Snapshot loading has its own Scenario reseed policy; compare retained
    // gameplay after aligning that unrelated owner.
    restored.scenario_rng = sim.scenario_rng.clone();
    assert_eq!(restored.state_hash(), sim.state_hash());
    assert!(restored.substrate.entities.attack_target_of(ivan).is_none());
    assert_eq!(bomb(&restored, tank), bomb(&sim, tank));
    assert_eq!(bomb_carriers(&restored.bombs), bomb_carriers(&sim.bombs));

    let next = spawn(&mut sim, rules, "HTNK", "Americans", 11, 11);
    attack(&mut sim, ivan, next);
    run_until(&mut sim, rules, &grid, 200, |sim| bomb(sim, next).is_some())
        .expect("Ivan accepts a subsequent explicit attack");
    assert_eq!(bomb(&sim, next).unwrap().planter(), Some(ivan));
    assert!(sim.substrate.entities.attack_target_of(ivan).is_none());
}

/// The other stock one-shot bomb route uses the same FireAt tail; defusing
/// keeps the victim alive, retires the carrier index and releases the order.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_fire_once_defuse_releases_target_and_carrier() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, grid) = arena(26, rules);
    let tank = spawn(&mut sim, rules, "HTNK", "Americans", 12, 10);
    let ivan = spawn(&mut sim, rules, "IVAN", "Russians", 30, 10);
    let engineer = spawn(&mut sim, rules, "ENGINEER", "Americans", 11, 10);
    assert!(rules.weapon("DefuseKit").unwrap().fire_once);
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.houses,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(tank),
        rules,
    );
    let health = sim.substrate.entities.health(tank).unwrap().current();
    // The ordinary DisarmBomb click emits Attack for an allied object
    // (`app/input/context_order.rs::bomb_order`), retaining native Attack
    // admission without Command::Attack's enemy-only convenience gate.
    sim.queue_command(CommandEnvelope::new(
        entity(&sim, engineer).owner(),
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: engineer,
            target_id: tank,
        },
    ));
    run_until(&mut sim, rules, &grid, 100, |sim| bomb(sim, tank).is_none())
        .expect("the stock kit defuses the friendly tank");
    assert_eq!(
        sim.substrate.entities.health(tank).unwrap().current(),
        health
    );
    assert!(!bomb_carriers(&sim.bombs).contains(&tank));
    assert!(sim.substrate.entities.attack_target_of(engineer).is_none());
}

/// A normal retail weapon must keep attacking its surviving target.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_non_fire_once_shot_retains_target() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, grid) = arena(21, rules);
    let tank = spawn(&mut sim, rules, "HTNK", "Americans", 12, 10);
    let gi = spawn(&mut sim, rules, "E1", "Russians", 11, 10);
    assert!(!rules.weapon("M1Carbine").unwrap().fire_once);
    attack(&mut sim, gi, tank);
    run_until(&mut sim, rules, &grid, 200, |sim| {
        sim.substrate.entities.last_fire_frame(gi).unwrap().frame() >= 0
    })
    .expect("the stock GI fires");
    assert_eq!(
        sim.substrate.entities.attack_target_of(gi).unwrap(),
        crate::sim::combat::TargetKind::Entity(tank)
    );
}

/// The bomb and the carrier list survive a snapshot and fold into the hash.
#[test]
fn a_bomb_survives_a_snapshot() {
    let rules = rules();
    let mut sim = sim(27);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 11, 10);
    let unbombed = sim.state_hash();
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.houses,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(tank),
        &rules,
    );
    assert_ne!(sim.state_hash(), unbombed, "the bomb is hashed");
    // Two UpdateAll calls after the attach: the planter's house sees it.
    crate::sim::world::Simulation::bomb_list_update(
        &sim.interner,
        &mut sim.substrate,
        &sim.houses,
        &sim.map.resolved_terrain,
        &mut sim.bombs,
        &mut sim.sound_events,
        &rules,
    );
    crate::sim::world::Simulation::bomb_list_update(
        &sim.interner,
        &mut sim.substrate,
        &sim.houses,
        &sim.map.resolved_terrain,
        &mut sim.bombs,
        &mut sim.sound_events,
        &rules,
    );
    let russians = sim.interner.get("Russians").unwrap();
    assert!(sim.bomb_seen_by(tank, russians));
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "bomb", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    // The envelope reseeds Scenario RNG; that policy is not under test here.
    restored.scenario_rng = sim.scenario_rng.clone();
    assert_eq!(
        bomb(&restored, tank),
        bomb(&sim, tank),
        "BombVisible is saved"
    );
    assert_eq!(bomb_carriers(&restored.bombs), bomb_carriers(&sim.bombs));
    assert_eq!(restored.state_hash(), sim.state_hash());
    // `BombListClass::Clear` runs before a load and Save skips the countdown.
    assert_eq!(restored.bombs.visibility_countdown, 45);
}

#[test]
fn a_second_campaign_house_keeps_the_primary_planters_sight_on_load() {
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::snapshot::GameSnapshot;

    let rules = rules();
    let mut sim = sim(29);
    let player = sim.interner.get("Americans").unwrap();
    let second = sim.interner.get("Russians").unwrap();
    sim.session.set_game_mode(ScenarioGameMode::Campaign);
    sim.session.set_current_house_for_test(Some(player));
    sim.houses
        .get_mut(&second)
        .unwrap()
        .set_player_control_for_test(true);
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 10);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Americans", 11, 10);
    sim.bomb_attach_for_test(ivan, Some(tank), &rules);
    sim.bomb_list_update_for_test(&rules);
    assert!(!sim.bomb_seen_by(tank, second));
    sim.bomb_list_update_for_test(&rules);
    assert!(sim.bomb_seen_by(tank, second));
    assert!(!bomb_seen_by(
        &sim.substrate.entities,
        &sim.bombs,
        &sim.houses,
        tank,
        second
    ));

    let bytes = GameSnapshot::save(&sim, 0, 0, "bomb", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert!(restored.bomb_seen_by(tank, second));
    for mode in [
        ScenarioGameMode::Lan,
        ScenarioGameMode::Wol,
        ScenarioGameMode::Skirmish,
    ] {
        restored.session.set_game_mode(mode);
        for viewer in [Some(player), Some(second), None] {
            restored.session.set_current_house_for_test(viewer);
            assert!(restored.bomb_seen_by(tank, player));
            assert!(!restored.bomb_seen_by(tank, second));
        }
    }
}

#[test]
fn updating_the_original_bomb_mask_keeps_later_houses_visible() {
    let mut bomb = Bomb::for_test(None, InternedId::default(), 1, 50);
    bomb.refresh_visibility(&[1, 2]);
    assert_eq!(bomb.seen_by(), 1);
    bomb.note_seen_by(1 << 63);
    assert_eq!(bomb.visibility_word(0), 1 << 63);
    assert_eq!(bomb.visibility_word(1), 2);
    bomb.refresh_visibility(&[0]);
    assert_eq!(bomb.seen_by(), 0);
    assert_eq!(bomb.visibility_word(1), 0);
}

#[test]
fn planter_and_detector_sight_follow_the_full_house_order_through_a_save() {
    let rules = rules();
    for (planter, detector) in [
        (63, 64),
        (64, 119),
        (119, 127),
        (127, 63),
        (128, 129),
        (255, 256),
    ] {
        let mut sim = sim(28);
        let count = 130.max(detector + 1);
        for index in 2..count {
            let id = sim.interner.intern(&format!("House{index}"));
            sim.houses
                .register(HouseState::new(id, 0, None, false, 0, 10));
        }
        let unknown = sim.interner.intern("Unregistered");
        let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
        let ivan = spawn(&mut sim, &rules, "IVAN", &format!("House{planter}"), 11, 10);
        let engineer = spawn(
            &mut sim,
            &rules,
            "ENGINEER",
            &format!("House{detector}"),
            13,
            10,
        );
        let far = spawn(&mut sim, &rules, "HTNK", "Americans", 24, 10);
        let other = spawn(&mut sim, &rules, "IVAN", "Russians", 23, 10);
        sim.bomb_attach_for_test(ivan, Some(tank), &rules);
        sim.bomb_attach_for_test(other, Some(far), &rules);
        let check = |sim: &Simulation, expected: &[usize]| {
            assert_eq!(sim.houses.order().len(), count);
            for (index, &house) in sim.houses.order().iter().enumerate() {
                assert_eq!(
                    sim.bomb_seen_by(tank, house),
                    expected.contains(&index),
                    "planter {planter}, detector {detector}, viewer {index}"
                );
                assert_eq!(
                    sim.bomb_seen_by(far, house),
                    !expected.is_empty() && index == 1,
                    "only the second planter sees the distant bomb"
                );
            }
            assert!(!sim.bomb_seen_by(tank, unknown));
        };
        let hash = sim.state_hash();
        sim.bomb_list_update_for_test(&rules);
        check(&sim, &[]);
        sim.bomb_list_update_for_test(&rules);
        check(&sim, &[planter, detector]);
        assert_eq!(sim.state_hash(), hash, "sight is local feedback");

        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "bomb", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        restored.restore_after_snapshot_load().unwrap();
        check(&restored, &[planter, detector]);
        // Leaving sight takes effect only at the next refresh.
        let (_, status) = restored
            .substrate
            .entities
            .get_mut_with_status_for_test(engineer)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
        for _ in 0..45 {
            restored.bomb_list_update_for_test(&rules);
        }
        check(&restored, &[planter, detector]);
        restored.bomb_list_update_for_test(&rules);
        check(&restored, &[planter]);
    }
}

/// The fixture with three Ares bomb weapons: the Russian light tank's
/// TankBomber (IvanBomb.Delay/Damage), SCOUT3's DeathBomber
/// (IvanBomb.DeathBomb, not Detachable) and SIVAN's SpreadBomber (a
/// CellSpread 1 IvanBomb warhead), and a 1x1 BOX.
fn ares_rules() -> RuleSet {
    let text = RULES
        .replace("2=SCOUT3\n", "2=SCOUT3\n3=SIVAN\n")
        .replace("2=CABHUT\n", "2=CABHUT\n3=BOX\n")
        .replace("3=Super\n", "3=Super\n4=SpreadBomb\n")
        .replace("[LTNK]\n", "[LTNK]\nPrimary=TankBomber\n")
        .replace("BombSight=3\n", "BombSight=3\nPrimary=DeathBomber\n");
    let mut rules = rules_from(&format!(
        "{text}[SIVAN]\nStrength=125\nSpeed=4\nSight=6\n\
         Locomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\nPrimary=SpreadBomber\n\
         [BOX]\nStrength=750\nFoundation=1x1\n\
         [TankBomber]\nDamage=1\nROF=50\nRange=3\nProjectile=Invisible\nWarhead=IvanBomb\n\
         IvanBomb.Delay=100\nIvanBomb.Damage=200\n\
         [DeathBomber]\nDamage=1\nROF=50\nRange=1.5\nProjectile=Invisible\nWarhead=IvanBomb\n\
         IvanBomb.DeathBomb=yes\nIvanBomb.Detachable=no\n\
         [SpreadBomber]\nDamage=1\nROF=50\nRange=1.5\nProjectile=Invisible\nWarhead=SpreadBomb\n\
         [SpreadBomb]\nIvanBomb=yes\nCellSpread=1\n"
    ));
    rules.set_buildup_control_for_test("BOX", [0, 4, 1]);
    rules
}

/// A CellSpread 1 IvanBomb warhead plants on every Techno one ring around
/// its target's cell but its planter (Ares.dll 10056AF0 walking
/// CellSpreadIterator 10056550).
#[test]
fn ares_a_spread_warhead_bombs_the_technos_around_its_target() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ares_rules();
    let (mut sim, grid) = arena(42, &rules);
    let target = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let near = spawn(&mut sim, &rules, "HTNK", "Americans", 13, 11);
    let far = spawn(&mut sim, &rules, "HTNK", "Americans", 15, 10);
    let ivan = spawn(&mut sim, &rules, "SIVAN", "Russians", 11, 10);
    attack(&mut sim, ivan, target);
    run_until(&mut sim, &rules, &grid, 200, |sim| {
        bomb(sim, target).is_some()
    })
    .expect("planted");
    assert!(bomb(&sim, near).is_some(), "one ring out");
    assert!(bomb(&sim, far).is_none(), "three rings out");
    assert!(bomb(&sim, ivan).is_none(), "never the planter");
}

/// IvanBomb.DeathBomb turns a bomb on an enemy into a death bomb: its fuse
/// never runs out (IsTimerExpired, kind 1) but its carrier's death sets it
/// off; DeathBombOnAllies=no keeps a bomb on an ally timed. A bomb that is
/// not IvanBomb.Detachable refuses the Engineer's BombDisarm shot (hook
/// 0x6FCBAD, Ares.dll 10056C60).
#[test]
fn ares_death_bombs_wait_for_their_carrier_and_resist_engineers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ares_rules();
    let mut sim = sim(43);
    let enemy = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let ally = spawn(&mut sim, &rules, "HTNK", "Russians", 16, 10);
    let scout = spawn(&mut sim, &rules, "SCOUT3", "Russians", 30, 10);
    let engineer = spawn(&mut sim, &rules, "ENGINEER", "Americans", 11, 11);
    let weapon = sim.interner.intern("DeathBomber");
    sim.session.set_binary_frame_for_test(100);
    bomb_attach(
        &mut sim.substrate,
        &sim.interner,
        &sim.houses,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        scout,
        Some(enemy),
        Some(weapon),
        &rules,
    );
    bomb_attach(
        &mut sim.substrate,
        &sim.interner,
        &sim.houses,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        scout,
        Some(ally),
        Some(weapon),
        &rules,
    );
    assert!(bomb(&sim, enemy).unwrap().death_bomb());
    assert!(
        !bomb(&sim, ally).unwrap().death_bomb(),
        "DeathBombOnAllies=no"
    );

    sim.session.set_binary_frame_for_test(100 + 451);
    sim.bomb_fuse_step(
        enemy,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(bomb(&sim, enemy).is_some(), "a death bomb has no fuse");

    assert!(!bomb_detachable(&sim.bombs, &sim.interner, enemy, &rules));
    let code = crate::sim::combat::fire_error_world::FireSubject {
        occupancy: &sim.substrate.occupancy,
        entities: &sim.substrate.entities,
        spawn_managers: &sim.substrate.spawn_managers,
        bombs: &sim.bombs,
        voxel_anims: &sim.substrate.voxel_anims,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        alliances: &sim.house_alliances,
        active_wave_links: &sim.active_wave_links,
        houses: &sim.houses,
        terrain: sim.map.resolved_terrain.as_ref(),
        overlays: sim.map.overlay_grid.as_ref(),
        power_states: &sim.power_states,
        rules: &rules,
        fog: None,
        firer: entity(&sim, engineer),
        obj: rules.object("ENGINEER").unwrap(),
        target: Some(crate::sim::combat::TargetKind::Entity(enemy)),
        weapon_index: 0,
    }
    .fire_error(false);
    assert_eq!(code, crate::sim::combat::fire_error::FireError::Illegal);

    kill(&mut sim, &rules, enemy);
    assert!(
        !bomb_carriers(&sim.bombs).contains(&enemy),
        "gone off with it"
    );
    assert_eq!(
        sim.substrate.entities.health(engineer).unwrap().current(),
        0,
        "the blast"
    );
}

/// A sold building's bomb goes off (IvanBomb.DetonateOnSell, on by default;
/// BuildingClass_Mi_Selling_DetonatePostBuildup, hook 0x44A1FF) before the
/// sale completes.
#[test]
fn ares_a_sold_buildings_bomb_goes_off() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ares_rules();
    let mut sim = sim(44);
    let sold = spawn(&mut sim, &rules, "BOX", "Americans", 10, 10);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 30, 10);
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.houses,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(sold),
        &rules,
    );
    assert!(crate::sim::production::sell_building_now_for_test(
        &mut sim, &rules, sold
    ));
    assert!(bomb_carriers(&sim.bombs).is_empty());
    assert!(
        sim.substrate.entities.health(tank).unwrap().current() < 1000,
        "the blast"
    );
}

/// Ares BombClass_GetCurrentFrame (100568C0) over a 13-frame image: six
/// two-frame stages of `delay / 6`, the second frame in the blink half; a
/// rate below 1 counts single frames up to the last stage index; a death
/// bomb shows the last frame; an image of one frame shows frame 0.
#[test]
fn ares_clock_frame_counts_stages_over_the_image() {
    let mut bomb = native_bomb(&serde_json::json!({"start": 0, "end": 450}));
    let clock = |bomb: &Bomb, frame, frames, rate| {
        super::ares_clock_frame(
            bomb.start_frame(),
            bomb.death_bomb(),
            frame,
            frames,
            450,
            rate,
        )
    };
    assert_eq!(clock(&bomb, 0, 13, 8), Some(0));
    assert_eq!(clock(&bomb, 8, 13, 8), Some(1));
    assert_eq!(clock(&bomb, 75, 13, 8), Some(3));
    assert_eq!(
        clock(&bomb, 1000, 13, 8),
        Some(11),
        "capped at the last stage"
    );
    assert_eq!(clock(&bomb, 75, 13, 0), Some(2), "75 / (450 / 12)");
    assert_eq!(clock(&bomb, 75, 1, 8), Some(0));
    bomb.set_death_bomb_for_test(true);
    assert_eq!(clock(&bomb, 75, 13, 8), Some(12));
}

/// `TechnoClass::AI_Update`'s fuse check (`0x006FA6F5`) does not run for a
/// carrier in limbo: native adds and removes the carrier from the tick list
/// with Unlimbo and Limbo. The fuse still expires while it waits.
#[test]
fn a_limbo_carrier_does_not_expire_its_bomb() {
    let rules = rules();
    let (mut sim, _grid) = arena(59, &rules);
    let carrier = spawn(&mut sim, &rules, "HTNK", "Americans", 10, 10);
    let bomb = native_bomb(&serde_json::json!({"start": 0, "end": 5}));
    sim.bombs.records.insert(carrier, bomb);
    sim.bombs.carriers.insert(carrier);
    sim.session.set_binary_frame_for_test(6);

    let expired = |sim: &Simulation| {
        bomb_fuse_expired(&sim.substrate.entities, &sim.bombs, &sim.session, carrier)
    };
    assert!(expired(&sim));

    sim.substrate
        .entities
        .status_mut_for_test(carrier)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    assert!(!expired(&sim), "a limbo carrier waits");

    sim.substrate
        .entities
        .status_mut_for_test(carrier)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    assert!(expired(&sim), "the fuse does not restart on unlimbo");
}

/// An Ivan beside his own transport with a bomb on an enemy tank, in a game
/// with Ares and Phobos switched as asked.
fn planter_scene(ares: bool, phobos: bool) -> (Simulation, RuleSet, [u64; 3]) {
    let mut rules = rules_from(&RULES.replace("[LTNK]", "[LTNK]\nPassengers=3\nSizeLimit=2"));
    rules.set_ares_for_test(ares);
    rules.set_phobos_for_test(phobos);
    let (mut sim, _) = arena(69, &rules);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 11, 10);
    let transport = spawn(&mut sim, &rules, "LTNK", "Russians", 10, 10);
    let target = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    sim.bomb_attach_for_test(ivan, Some(target), &rules);
    assert_eq!(bomb(&sim, target).unwrap().planter(), Some(ivan));
    (sim, rules, [ivan, transport, target])
}

/// Phobos (hooks 0x5F530B and 0x725961): an Ivan who boards a transport is
/// away, not gone, so his bomb stays his until he really dies in there.
#[test]
fn phobos_an_ivan_in_a_transport_keeps_his_bomb() {
    for (ares, phobos) in [(false, false), (true, false), (false, true), (true, true)] {
        let (mut sim, rules, [ivan, transport, target]) = planter_scene(ares, phobos);
        assert!(crate::sim::passenger::board_passenger(
            &mut sim,
            &rules,
            ivan,
            transport,
            crate::sim::passenger::BoardingArm::InfantryTransport,
            None,
            &mut FrameEffects::default(),
        ));
        assert!(sim.substrate.entities.status(ivan).unwrap().in_limbo());
        assert_eq!(
            bomb(&sim, target).unwrap().planter(),
            phobos.then_some(ivan),
            "aboard: Ares {ares}, Phobos {phobos}"
        );
        sim.uninit_with_rules(ivan, &rules);
        assert_eq!(bomb(&sim, target).unwrap().planter(), None, "dead aboard");
    }
}

/// What the planter is for: the kills of a bomb that goes off while he rides
/// a transport count for his house.
#[test]
fn phobos_a_bomb_scores_for_an_ivan_in_a_transport() {
    for phobos in [false, true] {
        let (mut sim, rules, [ivan, transport, target]) = planter_scene(false, phobos);
        assert!(crate::sim::passenger::board_passenger(
            &mut sim,
            &rules,
            ivan,
            transport,
            crate::sim::passenger::BoardingArm::InfantryTransport,
            None,
            &mut FrameEffects::default(),
        ));
        let bystander = spawn(&mut sim, &rules, "ENGINEER", "Americans", 12, 11);
        sim.session.set_binary_frame_for_test(451);
        sim.bomb_fuse_step(target, &rules, None, &mut FrameEffects::default());
        assert!(!sim.bombs.has_bomb(target));
        let core = sim.substrate.entities.core_of(bystander);
        assert!(!core.is_some_and(|core| core.health().current() > 0));
        let russians = sim.interner.get("Russians").unwrap();
        assert_eq!(
            sim.houses[&russians].stats().units_killed(),
            u32::from(phobos),
            "Phobos {phobos}"
        );
    }
}

/// The same hook skips a planter who only cloaks, as Ares' does; a killed one
/// loses the bomb whatever the game.
#[test]
fn a_cloaking_planter_keeps_and_a_killed_one_loses_the_bomb() {
    for (ares, phobos) in [(false, false), (true, false), (false, true)] {
        let (mut sim, rules, [ivan, _, target]) = planter_scene(ares, phobos);
        sim.detach_all_pointer_expired(ivan, &rules, &mut FrameEffects::default());
        assert_eq!(
            bomb(&sim, target).unwrap().planter(),
            (ares || phobos).then_some(ivan),
            "cloaked: Ares {ares}, Phobos {phobos}"
        );
        let (mut sim, rules, [ivan, _, target]) = planter_scene(ares, phobos);
        kill(&mut sim, &rules, ivan);
        assert_eq!(bomb(&sim, target).unwrap().planter(), None, "killed");
    }
}
