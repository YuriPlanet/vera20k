//! Tests for the bomb owner. `native_bomb_corpus` compares against
//! `tools/spatial_oracle/bomb_class.json`, produced by running the original
//! BombClass/BombListClass code under Unicorn; the rest are Rust regression
//! tests of the production paths.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::foot_mark::foot_mark_put;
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

/// Supply the retained overlapping blast prestate after ordinary construction
/// on distinct cells. This is not a claim that Unlimbo admits infantry onto a
/// tank; Location, lists and raw bytes still pass through their shared owners.
fn place(sim: &mut Simulation, rules: &RuleSet, id: u64, (x, y): (i32, i32)) {
    let entity = sim.substrate.entities.get(id).unwrap();
    let old = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let infantry = entity.category() == crate::map::entities::EntityCategory::Infantry;
    // Foot Mark's list hooks skip Infantry raw callbacks. Unit Mark owns
    // its own raw writes, so only Infantry needs the explicit class receiver.
    if infantry {
        assert!(crate::sim::world::Simulation::object_raw_receiver_at(
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            id,
            old,
            false,
            rules.ares_form()
        ));
    }
    assert!(sim.foot_mark_remove_for_test(id, rules, None));
    let coord = crate::sim::components::DriveCoord { x, y, z: 0 };
    crate::sim::movement::ground_pose::foot_set_location(
        &mut sim.substrate.entities,
        id,
        coord,
        rules,
        &sim.interner,
    );
    assert!(foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        rules,
        None
    ));
    if infantry {
        assert!(crate::sim::world::Simulation::object_raw_receiver_at(
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            id,
            coord,
            true,
            rules.ares_form()
        ));
    }
}

/// Kill `id` with one sourceless hit.
fn kill(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let strength = entity(sim, id).health.current();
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
    assert_eq!(entity(sim, id).health.current(), 0);
}

fn bomb(sim: &Simulation, id: u64) -> Option<&Bomb> {
    sim.substrate
        .entities
        .get(id)
        .and_then(|entity| entity.bomb())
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
    Bomb {
        planter: fields["planter"].as_u64(),
        planter_house: InternedId::default(),
        start_frame: int("start"),
        end_frame: int("end"),
        ticking_sound: None,
        seen_by: 0,
        weapon: None,
        death_bomb: false,
    }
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
            let entity = sim.substrate.entities.get_mut(id).unwrap();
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
            entity.lifecycle.set_in_limbo_for_test(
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
        bomb.planter = fields["planter"].as_u64().map(|n| ids[n as usize]);
        bomb.planter_house = houses[fields["house"].as_u64().unwrap_or(0) as usize];
        bomb.ticking_sound =
            (fields["ticking_sound"].as_i64() != Some(-1)).then(|| "CrazyIvanBombTick".to_owned());
        if technos[slot]["visible"].as_u64() == Some(1) {
            bomb.seen_by = house_bit(&sim.houses.order(), local);
        }
        sim.bombs.records.insert(ids[slot], bomb.clone());
        sim.substrate
            .entities
            .get_mut(ids[slot])
            .unwrap()
            .set_bomb_for_test(bomb);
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
                    assert_eq!(planted.planter, Some(planter), "{name}");
                    let house = native["house"].as_str().unwrap();
                    assert_eq!(sim.interner.resolve(planted.planter_house), house, "{name}");
                    assert_eq!(
                        (planted.start_frame, planted.end_frame),
                        (
                            native["start"].as_i64().unwrap() as i32,
                            native["end"].as_i64().unwrap() as i32
                        ),
                        "{name}: the fuse"
                    );
                    assert!(sim.bombs.carriers.contains(&carrier), "{name}");
                    assert_eq!(
                        bomb_ticking_sound(&sim.substrate.entities, carrier),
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
            bomb_defuse_for_test(
                &mut sim.substrate,
                &mut sim.sound_events,
                &mut sim.bombs,
                carrier,
            );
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
/// (at the Location while out of limbo, stopped in limbo). Two row families
/// have no VERA counterpart: the purge (VERA drops a record the moment it goes
/// off or is defused) and the campaign rows (game mode 0: the recorded
/// campaign-visibility residual).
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
        if input["game_mode"].as_i64() == Some(0) || name.starts_with("update_purges") {
            continue;
        }
        let NativeWorld {
            mut sim,
            ids,
            houses,
        } = native_world(input, &rules);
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
        let local = houses[input["local_house"].as_u64().unwrap_or(0) as usize];
        for (slot, native) in case.technos.iter().enumerate() {
            if bomb(&sim, ids[slot]).is_some() {
                assert_eq!(
                    bomb_seen_by(&sim.substrate.entities, &sim.houses, ids[slot], local),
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
                    let at = bomb_ticking_coord(&sim.substrate.entities, carrier_of(owner))
                        .unwrap_or_else(|| panic!("{name}: the loop plays"));
                    assert_eq!(
                        bomb_ticking_sound(&sim.substrate.entities, carrier_of(owner)),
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
                        bomb_ticking_coord(&sim.substrate.entities, carrier).is_none(),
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
                    .all(|&carrier| bomb_ticking_sound(&sim.substrate.entities, carrier).is_none()),
                "{name}"
            );
        }
        compared += 1;
    }
    // 27 rows less three campaign rows and two purge rows.
    assert_eq!(compared, 22);
}

#[test]
fn bomb_list_owns_records_and_keeps_the_entity_cache_in_sync() {
    let rules = rules();
    let (mut sim, _grid) = arena(21, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let other = spawn(&mut sim, &rules, "HTNK", "Americans", 14, 10);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 11, 10);
    sim.bomb_attach_for_test(ivan, Some(tank), &rules);

    let record = sim.bombs.records.get(&tank).cloned().expect("owned record");
    assert_eq!(bomb(&sim, tank), Some(&record));
    assert!(sim.bomb_carriers().contains(&tank));

    sim.bomb_list_update_for_test(&rules);
    let refreshed = sim.bombs.records.get(&tank).cloned().expect("owned record");
    assert_eq!(bomb(&sim, tank), Some(&refreshed));

    sim.bomb_defuse_for_test(tank);
    assert!(sim.bombs.records.get(&tank).is_none());
    assert!(bomb(&sim, tank).is_none());
    assert!(!sim.bomb_carriers().contains(&tank));

    sim.bomb_attach_for_test(ivan, Some(tank), &rules);
    transfer_ivan_bomb(
        &mut sim.substrate.entities,
        &mut sim.sound_events,
        &mut sim.bombs,
        tank,
        other,
    );
    assert!(sim.bombs.records.get(&tank).is_none());
    assert!(bomb(&sim, tank).is_none());
    let moved = sim
        .bombs
        .records
        .get(&other)
        .cloned()
        .expect("moved record");
    assert_eq!(bomb(&sim, other), Some(&moved));
    assert!(sim.bomb_carriers().contains(&other));
    assert!(!sim.bomb_carriers().contains(&tank));
}

/// A Crazy Ivan's shot plants a bomb and deals nothing; the bomb goes off in
/// the tank's own AI turn IvanTimedDelay + 1 frames after the attach, for
/// IvanDamage with IvanWarhead.
#[test]
fn a_crazy_ivan_bombs_a_tank() {
    let rules = rules();
    let (mut sim, grid) = arena(21, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 11, 10);
    attack(&mut sim, ivan, tank);
    run_until(&mut sim, &rules, &grid, 200, |sim| {
        bomb(sim, tank).is_some()
    })
    .expect("planted");
    let planted = bomb(&sim, tank).unwrap();
    let start_frame = planted.start_frame;
    assert_eq!(planted.planter, Some(ivan));
    assert_eq!(sim.interner.resolve(planted.planter_house), "Russians");
    assert_eq!(
        entity(&sim, tank).health.current(),
        1000,
        "the shot deals nothing"
    );

    // The idle Ivan may bomb the survivor again in the very frame the first
    // bomb goes off, so the blast, not the bomb's absence, marks it.
    let went_off = run_until(&mut sim, &rules, &grid, 600, |sim| {
        let off = entity(sim, tank).health.current() < 1000;
        if !off {
            assert_eq!(
                bomb(sim, tank).map(|bomb| bomb.start_frame),
                Some(start_frame),
                "an Ivan cannot bomb a bombed target"
            );
        }
        off
    })
    .expect("the bomb goes off");
    assert_eq!(went_off, start_frame + 451, "IvanTimedDelay + 1");
    assert_eq!(entity(&sim, tank).health.current(), 1000 - 450);
    assert!(
        sim.substrate
            .entities
            .values()
            .filter(|entity| entity.stable_id() != tank)
            .all(|entity| entity.bomb().is_none()),
        "the Ivan fires no bomb elsewhere"
    );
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
    assert_eq!(bomb(&sim, tank).unwrap().planter, Some(ivan));
    assert!(
        entity(&sim, ivan).attack_target.target().is_none(),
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
    *restored.scenario_rng = (*sim.scenario_rng).clone();
    assert_eq!(restored.state_hash(), sim.state_hash());
    assert!(entity(&restored, ivan).attack_target.target().is_none());
    assert_eq!(bomb(&restored, tank), bomb(&sim, tank));
    assert_eq!(bomb_carriers(&restored.bombs), bomb_carriers(&sim.bombs));

    let next = spawn(&mut sim, rules, "HTNK", "Americans", 11, 11);
    attack(&mut sim, ivan, next);
    run_until(&mut sim, rules, &grid, 200, |sim| bomb(sim, next).is_some())
        .expect("Ivan accepts a subsequent explicit attack");
    assert_eq!(bomb(&sim, next).unwrap().planter, Some(ivan));
    assert!(entity(&sim, ivan).attack_target.target().is_none());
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
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(tank),
        rules,
    );
    let health = entity(&sim, tank).health.current();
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
    assert_eq!(entity(&sim, tank).health.current(), health);
    assert!(!bomb_carriers(&sim.bombs).contains(&tank));
    assert!(entity(&sim, engineer).attack_target.target().is_none());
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
        entity(sim, gi).last_fire_frame.frame() >= 0
    })
    .expect("the stock GI fires");
    assert_eq!(
        entity(&sim, gi).attack_target.target().unwrap(),
        crate::sim::combat::TargetKind::Entity(tank)
    );
}

/// A bomb outlives its planter (PointerGotInvalid only nulls it) and then
/// credits no one.
#[test]
fn a_bomb_outlives_its_planter_and_credits_no_one() {
    let rules = rules();
    let mut sim = sim(23);
    let tank = spawn(&mut sim, &rules, "LTNK", "Americans", 12, 10);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 11, 10);
    sim.session.set_binary_frame_for_test(100);
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(tank),
        &rules,
    );
    sim.uninit_with_rules(ivan, &rules);
    sim.flush_pending_delete();
    assert_eq!(bomb(&sim, tank).unwrap().planter, None);

    sim.session.set_binary_frame_for_test(100 + 451);
    sim.bomb_fuse_step(
        tank,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let tank = entity(&sim, tank);
    assert_eq!(tank.health.current(), 0, "450 kills the 300-strength tank");
    assert!(tank.seldom.kill_record.killer().is_none(), "no kill credit");
}

/// Every object's expiry reaches the bomb list (`0x00725961`), and only a
/// bomb the expiring object planted is written: the carrier of any other
/// bomb is read, not handed out.
#[test]
fn an_expiry_hands_out_only_the_carriers_of_the_bombs_its_object_planted() {
    let rules = rules();
    let mut sim = sim(27);
    let tank = spawn(&mut sim, &rules, "LTNK", "Americans", 12, 10);
    let other = spawn(&mut sim, &rules, "HTNK", "Americans", 14, 10);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 11, 10);
    let second = spawn(&mut sim, &rules, "IVAN", "Russians", 13, 10);
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(tank),
        &rules,
    );
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        second,
        Some(other),
        &rules,
    );
    assert_eq!(bomb_carriers(&sim.bombs).len(), 2);

    let handed_out = sim.substrate.entities.hand_outs();
    Simulation::bomb_planter_expired(&mut sim.substrate, &mut sim.bombs, ivan);
    assert_eq!(sim.substrate.entities.hand_outs() - handed_out, 1);
    assert_eq!(bomb(&sim, tank).unwrap().planter, None);
    assert_eq!(bomb(&sim, other).unwrap().planter, Some(second));
}

/// UnInit defuses silently (`0x005F65F3`); a building changing hands loses
/// its bomb unless it is `CanBeOccupied=` (`0x00448277`); mind control keeps
/// a unit's.
#[test]
fn removal_and_capture_defuse_silently() {
    let rules = rules();
    let mut sim = sim(24);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 30, 10);
    let sold = spawn(&mut sim, &rules, "GAPOWR", "Americans", 10, 10);
    let captured = spawn(&mut sim, &rules, "GAPOWR", "Americans", 14, 10);
    let garrison = spawn(&mut sim, &rules, "CAGARR", "Americans", 18, 10);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 22, 10);
    for carrier in [sold, captured, garrison, tank] {
        bomb_attach_for_test(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &mut sim.sound_events,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.bombs,
            sim.session.binary_frame(),
            ivan,
            Some(carrier),
            &rules,
        );
    }
    let russians = sim.interner.intern("Russians");

    sim.uninit_with_rules(sold, &rules);
    assert!(bomb(&sim, sold).is_none());
    sim.change_owner_with_rules(
        captured,
        russians,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    // Ares hook 0x448277 (100163B0) resumes past the defuse.
    assert_eq!(
        bomb(&sim, captured).is_some(),
        rules.ares(),
        "an engineer's capture defuses in stock"
    );
    sim.change_owner_with_rules(
        garrison,
        russians,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        bomb(&sim, garrison).is_some(),
        "an occupied building keeps it"
    );
    sim.change_owner_with_rules(
        tank,
        russians,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(bomb(&sim, tank).is_some(), "a unit changing hands keeps it");
    let mut carriers = vec![garrison, tank];
    if rules.ares() {
        carriers.insert(0, captured);
    }
    assert_eq!(
        bomb_carriers(&sim.bombs)
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        carriers
    );
    assert_eq!(entity(&sim, sold).health.current(), 750, "silently");
}

/// A dying Crazy Ivan's death weapon is his own bomber: it plants a bomb on
/// him that goes off at once, IvanDamage at his Location with himself as the
/// planter. A tank at that Location takes the whole 450 once (the death
/// weapon's own shot deals nothing), and what the blast kills is credited to
/// his house.
#[test]
fn a_dying_crazy_ivan_explodes() {
    let rules = rules();
    let (mut sim, _grid) = arena(25, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 12);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 12, 12);
    let engineer = spawn(&mut sim, &rules, "ENGINEER", "Americans", 13, 12);
    for id in [tank, ivan, engineer] {
        place(&mut sim, &rules, id, (3000, 3100));
    }
    kill(&mut sim, &rules, ivan);
    assert!(
        bomb_carriers(&sim.bombs).is_empty(),
        "planted and gone off at once"
    );
    assert_eq!(entity(&sim, tank).health.current(), 1000 - 450);
    let engineer = entity(&sim, engineer);
    assert_eq!(engineer.health.current(), 0);
    assert_eq!(
        engineer.seldom.kill_record.killer(),
        sim.interner.get("Russians")
    );
}

/// A bombed Crazy Ivan who dies blows up once: his death weapon cannot plant
/// on a bombed target (Attach's gate at `0x00438EA3`), so only the bomb he
/// carries goes off (`0x00702672`), credited to its planter.
#[test]
fn a_bombed_crazy_ivan_blows_up_once() {
    let rules = rules();
    let (mut sim, _grid) = arena(33, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", 11, 12);
    let carrier = spawn(&mut sim, &rules, "IVAN", "Russians", 12, 12);
    let engineer = spawn(&mut sim, &rules, "ENGINEER", "Russians", 13, 12);
    let planter = spawn(&mut sim, &rules, "IVAN", "Americans", 25, 25);
    for id in [tank, carrier, engineer] {
        place(&mut sim, &rules, id, (3000, 3100));
    }
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        planter,
        Some(carrier),
        &rules,
    );
    kill(&mut sim, &rules, carrier);
    assert!(bomb_carriers(&sim.bombs).is_empty());
    assert_eq!(entity(&sim, tank).health.current(), 1000 - 450, "one blast");
    let engineer = entity(&sim, engineer);
    assert_eq!(engineer.health.current(), 0);
    assert_eq!(
        engineer.seldom.kill_record.killer(),
        sim.interner.get("Americans")
    );
}

/// A blast that kills another carrier sets that bomb off in its death
/// (`0x00702672`), within the first blast's damage: the first carrier, at the
/// same Location, takes both.
#[test]
fn a_blast_sets_off_the_bombs_it_kills() {
    let rules = rules();
    let (mut sim, _grid) = arena(32, &rules);
    let first = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 12);
    let second = spawn(&mut sim, &rules, "ENGINEER", "Americans", 12, 12);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 25, 25);
    for id in [first, second] {
        place(&mut sim, &rules, id, (3000, 3100));
    }
    sim.session.set_binary_frame_for_test(100);
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(first),
        &rules,
    );
    sim.session.set_binary_frame_for_test(200);
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(second),
        &rules,
    );
    sim.session.set_binary_frame_for_test(100 + 451);
    sim.bomb_fuse_step(
        first,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(entity(&sim, second).health.current(), 0);
    assert!(bomb_carriers(&sim.bombs).is_empty(), "both went off");
    assert_eq!(entity(&sim, first).health.current(), 1000 - 2 * 450);
}

/// GetFireError's bomb gates (`0x006FCB8D`, `0x006FCBAD`) and the BombDisarm
/// arm (`0x004699C4`): an Engineer's DefuseKit fires only at a bombed object,
/// and defuses it; the Ivan fires only at an unbombed one.
#[test]
fn an_engineer_defuses_a_bomb() {
    let rules = rules();
    let (mut sim, grid) = arena(26, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 10);
    let clean = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 14);
    let engineer = spawn(&mut sim, &rules, "ENGINEER", "Americans", 11, 14);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 30, 10);
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        ivan,
        Some(tank),
        &rules,
    );

    // Against an unbombed tank the kit is illegal: nothing happens.
    attack(&mut sim, engineer, clean);
    for _ in 0..60 {
        step(&mut sim, &rules, &grid);
    }
    assert_eq!(entity(&sim, clean).health.current(), 1000);

    attack(&mut sim, engineer, tank);
    run_until(&mut sim, &rules, &grid, 300, |sim| {
        bomb(sim, tank).is_none()
    })
    .expect("the engineer defuses it");
    assert_eq!(entity(&sim, tank).health.current(), 1000, "no damage");
}

/// Neither player's Engineer defuses a bomb it was not ordered to.
/// `TechnoClass::CanAcquireTarget` (`0x0070924D`) keeps a human player's
/// from picking its own target. A computer player's scans, but its
/// Infantry override asks for capturable buildings (`0x0051E147`, mask
/// `0x200`) and `Greatest_Threat`'s Engineer rewrite (`0x006F8EFB`) drops
/// infantry and vehicles, so the scan never offers it a bombed tank.
#[test]
fn no_engineer_defuses_unordered() {
    let rules = rules();
    let (mut sim, grid) = arena(30, &rules);
    let russian_tank = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 10);
    let american_tank = spawn(&mut sim, &rules, "HTNK", "Americans", 22, 10);
    let american_ivan = spawn(&mut sim, &rules, "IVAN", "Americans", 30, 30);
    let russian_ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 5, 30);
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        american_ivan,
        Some(russian_tank),
        &rules,
    );
    bomb_attach_for_test(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.sound_events,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.bombs,
        sim.session.binary_frame(),
        russian_ivan,
        Some(american_tank),
        &rules,
    );
    spawn(&mut sim, &rules, "ENGINEER", "Americans", 12, 11);
    spawn(&mut sim, &rules, "ENGINEER", "Russians", 22, 11);
    for _ in 0..300 {
        step(&mut sim, &rules, &grid);
    }
    assert!(
        bomb(&sim, american_tank).is_some(),
        "the computer's Engineer waits for an order"
    );
    assert!(
        bomb(&sim, russian_tank).is_some(),
        "the player's Engineer waits for an order"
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
    assert!(bomb_seen_by(
        &sim.substrate.entities,
        &sim.houses,
        tank,
        russians
    ));
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "bomb", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    // The envelope reseeds Scenario RNG; that policy is not under test here.
    *restored.scenario_rng = (*sim.scenario_rng).clone();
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

/// Attach captures the cue; changing rules and saving do not replace it or
/// allocate gameplay identities. BombClass::CRC (0x00438A90) omits the cue.
#[test]
fn ticking_cues_survive_rule_changes_and_load_without_changing_gameplay_ids() {
    let rules = rules();
    let later = rules_from(&RULES.replace(
        "BombTickingSound=CrazyIvanBombTick",
        "BombTickingSound=CrazyIvanAttack",
    ));
    let silent = rules_from(&RULES.replace("BombTickingSound=CrazyIvanBombTick\n", ""));
    let scene = || {
        let mut world = sim(31);
        let old = spawn(&mut world, &rules, "HTNK", "Americans", 12, 10);
        let new = spawn(&mut world, &rules, "HTNK", "Americans", 14, 10);
        let ivan = spawn(&mut world, &rules, "IVAN", "Russians", 11, 10);
        (world, old, new, ivan)
    };
    let (mut world, old, new, ivan) = scene();
    let (mut quiet_world, quiet_old, quiet_new, quiet_ivan) = scene();
    bomb_attach_for_test(
        &mut world.substrate,
        &world.interner,
        &world.house_alliances,
        &mut world.sound_events,
        world.map.resolved_terrain.as_ref(),
        &mut world.bombs,
        world.session.binary_frame(),
        ivan,
        Some(old),
        &rules,
    );
    bomb_attach_for_test(
        &mut quiet_world.substrate,
        &quiet_world.interner,
        &quiet_world.house_alliances,
        &mut quiet_world.sound_events,
        quiet_world.map.resolved_terrain.as_ref(),
        &mut quiet_world.bombs,
        quiet_world.session.binary_frame(),
        quiet_ivan,
        Some(quiet_old),
        &silent,
    );
    assert_eq!(
        world.interner.intern("LaterGameplayType"),
        quiet_world.interner.intern("LaterGameplayType"),
        "sound choice cannot shift a later gameplay ID"
    );
    bomb_attach_for_test(
        &mut world.substrate,
        &world.interner,
        &world.house_alliances,
        &mut world.sound_events,
        world.map.resolved_terrain.as_ref(),
        &mut world.bombs,
        world.session.binary_frame(),
        ivan,
        Some(new),
        &later,
    );
    bomb_attach_for_test(
        &mut quiet_world.substrate,
        &quiet_world.interner,
        &quiet_world.house_alliances,
        &mut quiet_world.sound_events,
        quiet_world.map.resolved_terrain.as_ref(),
        &mut quiet_world.bombs,
        quiet_world.session.binary_frame(),
        quiet_ivan,
        Some(quiet_new),
        &silent,
    );
    bomb_attach_for_test(
        &mut world.substrate,
        &world.interner,
        &world.house_alliances,
        &mut world.sound_events,
        world.map.resolved_terrain.as_ref(),
        &mut world.bombs,
        world.session.binary_frame(),
        ivan,
        Some(old),
        &later,
    );
    assert_eq!(
        bomb_ticking_sound(&world.substrate.entities, old),
        Some("CrazyIvanBombTick")
    );
    assert_eq!(
        bomb_ticking_sound(&world.substrate.entities, new),
        Some("CrazyIvanAttack")
    );
    assert_eq!(quiet_world.bomb_ticking_sound(quiet_old), None);
    assert_eq!(
        world.state_hash(),
        quiet_world.state_hash(),
        "cue choice leaves gameplay unchanged"
    );

    let bytes = crate::sim::snapshot::GameSnapshot::save(&world, 0, 0, "cues", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.bomb_ticking_sound(old), Some("CrazyIvanBombTick"));
    assert_eq!(restored.bomb_ticking_sound(new), Some("CrazyIvanAttack"));
    assert!(bomb_ticking_coord(&restored.substrate.entities, old).is_some());
    assert!(bomb_ticking_coord(&restored.substrate.entities, new).is_some());
    // Both silent and audible replacements get a fresh handle in order,
    // even if the app has not drained the previous bomb's detach yet.
    for (replacement, expected) in [(&silent, None), (&later, Some("CrazyIvanAttack"))] {
        restored.sound_events.clear_for_test();
        bomb_defuse_for_test(
            &mut restored.substrate,
            &mut restored.sound_events,
            &mut restored.bombs,
            old,
        );
        assert!(bomb_ticking_coord(&restored.substrate.entities, old).is_none());
        bomb_attach_for_test(
            &mut restored.substrate,
            &restored.interner,
            &restored.house_alliances,
            &mut restored.sound_events,
            restored.map.resolved_terrain.as_ref(),
            &mut restored.bombs,
            restored.session.binary_frame(),
            ivan,
            Some(old),
            replacement,
        );
        assert_eq!(restored.bomb_ticking_sound(old), expected);
        assert!(matches!(restored.sound_events.as_slice(), [
            SimSoundEvent::ObjectSoundDetached { owner: retired },
            SimSoundEvent::ObjectSoundDetached { owner: fresh },
            SimSoundEvent::VocAt { sound_id, .. },
        ] if *retired == ticking_sound_owner(old)
            && *fresh == ticking_sound_owner(old)
            && sound_id.name_in(replacement) == "CrazyIvanAttack"));
    }
}

/// The clock shows for the planter's player from the second UpdateAll after
/// the attach (Attach sets the countdown to 1), then refreshes every 46th
/// frame: an Engineer of the carrier's own player standing by starts seeing
/// it at the next refresh, and neither answer is part of the world hash.
#[test]
fn who_sees_a_bomb_follows_the_native_refresh() {
    let rules = rules();
    let (mut sim, grid) = arena(28, &rules);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let ivan = spawn(&mut sim, &rules, "IVAN", "Russians", 11, 10);
    let (americans, russians) = (
        sim.interner.get("Americans").unwrap(),
        sim.interner.get("Russians").unwrap(),
    );
    attack(&mut sim, ivan, tank);
    run_until(&mut sim, &rules, &grid, 200, |sim| {
        bomb(sim, tank).is_some()
    })
    .expect("planted");
    assert!(
        !bomb_seen_by(&sim.substrate.entities, &sim.houses, tank, russians),
        "not in the attach frame"
    );
    step(&mut sim, &rules, &grid);
    assert!(
        !bomb_seen_by(&sim.substrate.entities, &sim.houses, tank, russians),
        "the countdown's 1 runs out first"
    );
    step(&mut sim, &rules, &grid);
    assert!(
        bomb_seen_by(&sim.substrate.entities, &sim.houses, tank, russians),
        "the second UpdateAll refreshes"
    );
    assert!(
        !bomb_seen_by(&sim.substrate.entities, &sim.houses, tank, americans),
        "the carrier's owner has no detector"
    );
    assert_eq!(sim.bombs.visibility_countdown, 45);

    // An American Engineer (BombSight=4) one cell away is seen at the next
    // refresh, 46 frames on. The Ivan leaves first: bombing the Engineer
    // would attach again, and every attach forces a refresh.
    sim.uninit_with_rules(ivan, &rules);
    spawn(&mut sim, &rules, "ENGINEER", "Americans", 12, 11);
    for _ in 0..45 {
        step(&mut sim, &rules, &grid);
        if bomb(&sim, tank).is_none() {
            break;
        }
    }
    assert!(bomb(&sim, tank).is_some(), "the fuse outlasts the refresh");
    assert!(
        !bomb_seen_by(&sim.substrate.entities, &sim.houses, tank, americans),
        "not before the refresh"
    );
    step(&mut sim, &rules, &grid);
    assert!(
        bomb_seen_by(&sim.substrate.entities, &sim.houses, tank, americans),
        "the Engineer's player sees it"
    );
    assert!(bomb_seen_by(
        &sim.substrate.entities,
        &sim.houses,
        tank,
        russians
    ));

    // The refresh writes no hashed state.
    let before = sim.state_hash();
    sim.bombs.visibility_countdown = 0;
    if let Some(bomb) = sim.bombs.records.get_mut(&tank) {
        bomb.seen_by = 0;
    }
    if let Some(cached) = sim
        .substrate
        .entities
        .get_mut(tank)
        .and_then(|entity| entity.bomb_mut())
    {
        cached.seen_by = 0;
    }
    crate::sim::world::Simulation::bomb_list_update(
        &sim.interner,
        &mut sim.substrate,
        &sim.houses,
        &sim.map.resolved_terrain,
        &mut sim.bombs,
        &mut sim.sound_events,
        &rules,
    );
    assert!(bomb_seen_by(
        &sim.substrate.entities,
        &sim.houses,
        tank,
        americans
    ));
    assert_eq!(sim.state_hash(), before, "BombVisible is presentation");
}

/// Retail startup, Battle mode and map through the production reader (skipped
/// without assets), including the fixed SOUNDMD catalog:
/// the `[CombatDamage]` and `[AudioVisual]` keys the bomb reads, the two
/// Crazy Ivans and three Engineers that use it, and the stock data the
/// cursor and click rules lean on: no object opts out of `Bombable=`, and
/// only the Ivans have `AttackCursorOnFriendlies=`.
#[test]
fn retail_rules_arm_the_stock_bomb() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let damage = &rules.combat_damage;
    assert_eq!(damage.ivan_warhead.as_deref(), Some("IvanWH"));
    assert_eq!(
        (
            damage.ivan_damage,
            damage.ivan_timed_delay,
            damage.ivan_icon_flicker_rate
        ),
        (450, 450, 8)
    );
    assert_eq!(
        rules.general.bomb_ticking_sound.as_deref(),
        Some("CrazyIvanBombTick")
    );
    assert_eq!(
        rules.general.bomb_attach_sound.as_deref(),
        Some("CrazyIvanAttack")
    );
    let primary_warhead = |kind: &str| {
        let object = rules.object(kind).unwrap();
        let weapon = rules.weapon(object.primary().unwrap()).unwrap();
        rules.warhead(weapon.warhead.as_deref().unwrap()).unwrap()
    };
    for ivan in ["IVAN", "CIVAN"] {
        let object = rules.object(ivan).unwrap();
        assert!(object.ivan && object.attack_cursor_on_friendlies, "{ivan}");
        assert!(primary_warhead(ivan).ivan_bomb, "{ivan}");
    }
    for engineer in ["ENGINEER", "SENGINEER", "YENGINEER"] {
        let object = rules.object(engineer).unwrap();
        assert!(object.engineer, "{engineer}");
        assert_eq!(object.bomb_sight, 4, "{engineer}");
        assert!(primary_warhead(engineer).bomb_disarm, "{engineer}");
    }
    assert!(rules.all_objects().all(|object| object.bombable));
    let mut friendly_cursor: Vec<&str> = rules
        .all_objects()
        .filter(|object| object.attack_cursor_on_friendlies)
        .map(|object| object.id.as_str())
        .collect();
    friendly_cursor.sort_unstable();
    assert_eq!(friendly_cursor, ["CIVAN", "IVAN"]);
}

/// The rules keys and their constructor defaults.
#[test]
fn bomb_rules_keys() {
    let rules = rules();
    assert_eq!(rules.combat_damage.ivan_warhead.as_deref(), Some("IvanWH"));
    assert_eq!(
        (
            rules.combat_damage.ivan_damage,
            rules.combat_damage.ivan_timed_delay,
            rules.combat_damage.ivan_icon_flicker_rate,
        ),
        (450, 450, 8)
    );
    assert_eq!(
        rules.general.bomb_attach_sound.as_deref(),
        Some("CrazyIvanAttack")
    );
    let ivan = rules.object("IVAN").unwrap();
    assert!(ivan.ivan && ivan.bombable);
    assert_eq!(rules.object("ENGINEER").unwrap().bomb_sight, 4);
    let bare = rules_from("[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n");
    assert_eq!(bare.combat_damage.ivan_warhead, None);
    assert_eq!(
        (
            bare.combat_damage.ivan_damage,
            bare.combat_damage.ivan_timed_delay,
            bare.combat_damage.ivan_icon_flicker_rate,
        ),
        (100, 450, 8),
        "RulesClass constructor 0x00666B88..0x00666BA8"
    );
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

/// When Ares plays: a Unit plants (BombListClass_Plant_AllTechnos, hook
/// 0x438E86), PlantBomb (10055AE0) fuses the bomb its weapon's
/// IvanBomb.Delay out, and the blast deals IvanBomb.Damage
/// (BombClass_Detonate1, hook 0x438799).
#[test]
fn ares_a_tank_plants_with_its_weapons_delay_and_damage() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = ares_rules();
    let (mut sim, grid) = arena(41, &rules);
    let target = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    let tank = spawn(&mut sim, &rules, "LTNK", "Russians", 10, 10);
    attack(&mut sim, tank, target);
    run_until(&mut sim, &rules, &grid, 200, |sim| {
        bomb(sim, target).is_some()
    })
    .expect("a tank plants in Ares");
    let planted = bomb(&sim, target).unwrap();
    let start = planted.start_frame;
    assert_eq!(
        (planted.planter, planted.end_frame),
        (Some(tank), start + 100)
    );
    let went_off = run_until(&mut sim, &rules, &grid, 300, |sim| {
        entity(sim, target).health.current() < 1000
    })
    .expect("the bomb goes off");
    assert_eq!(went_off, start + 101, "IvanBomb.Delay + 1");
    assert_eq!(entity(&sim, target).health.current(), 1000 - 200);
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
    assert!(bomb(&sim, enemy).unwrap().death_bomb);
    assert!(
        !bomb(&sim, ally).unwrap().death_bomb,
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

    assert!(!bomb_detachable(
        &sim.substrate.entities,
        &sim.interner,
        enemy,
        &rules
    ));
    let code = crate::sim::combat::fire_error_world::FireSubject {
        occupancy: &sim.substrate.occupancy,
        entities: &sim.substrate.entities,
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
    assert_eq!(entity(&sim, engineer).health.current(), 0, "the blast");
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
    assert!(entity(&sim, tank).health.current() < 1000, "the blast");
}

/// Ares BombClass_GetCurrentFrame (100568C0) over a 13-frame image: six
/// two-frame stages of `delay / 6`, the second frame in the blink half; a
/// rate below 1 counts single frames up to the last stage index; a death
/// bomb shows the last frame; an image of one frame shows frame 0.
#[test]
fn ares_clock_frame_counts_stages_over_the_image() {
    let mut bomb = native_bomb(&serde_json::json!({"start": 0, "end": 450}));
    let clock = |bomb: &Bomb, frame, frames, rate| bomb.ares_clock_frame(frame, frames, 450, rate);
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
    bomb.death_bomb = true;
    assert_eq!(clock(&bomb, 75, 13, 8), Some(12));
}
