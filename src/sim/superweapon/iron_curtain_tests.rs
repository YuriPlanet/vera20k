//! The Iron Curtain (`iron_curtain`): its native comparisons against
//! `tools/superweapon_oracle.json` (`iron_curtain_launch`,
//! `curtain_overrides`; `--check` regenerates them), and the launch's
//! consequences through the production receivers and frames.

use super::{OBSERVED, Observed, launch};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::combat::RAD_NO_ATTACKER;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::superweapon::chronosphere_tests::{charge_super, place, world_with};
use crate::sim::superweapon::invulnerability::InvulnKind;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;

const IRON_CURTAIN: &str = "IronCurtainSpecial";

/// The keys the launch and its overrides read, with an Iron Curtain, a Foot
/// (MTNK), a Teleport Foot the warp latch can hold (CMIN), an Organic Foot
/// (DLPH, on land), a Terror Drone (DRON), an infantryman (E1) and a 1x1
/// building (GAPILL). `C4Warhead=Super` has retail's `InfDeath=2`, so a
/// curtained infantryman dies into a corpse.
const RULES: &str = "\
[General]\nIronCurtainInvokeAnim=IRONBLST\n\
[CombatDamage]\nC4Warhead=Super\nIronCurtainDuration=750\n\
[InfantryTypes]\n0=E1\n\
[VehicleTypes]\n0=MTNK\n1=CMIN\n2=DLPH\n3=DRON\n\
[AircraftTypes]\n[BuildingTypes]\n0=GAPILL\n\
[SuperWeaponTypes]\n0=IronCurtainSpecial\n\
[IronCurtainSpecial]\nType=IronCurtain\nRechargeTime=5\n\
[E1]\nStrength=125\nArmor=none\nSpeed=4\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[CMIN]\nStrength=1000\nArmor=heavy\nSpeed=6\n\
Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n\
[DLPH]\nStrength=200\nArmor=light\nSpeed=8\nOrganic=yes\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[DRON]\nPrimary=DroneJump\nStrength=100\nArmor=special_1\nSpeed=10\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[DroneJump]\nDamage=50\nROF=60\nRange=1.83\nProjectile=Invisible\nWarhead=Parasite\n\
[Invisible]\nInviso=yes\n\
[GAPILL]\nStrength=400\nArmor=concrete\n\
[Warheads]\n0=Super\n1=Parasite\n\
[Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nInfDeath=2\n\
[Parasite]\nVerses=100%,100%,100%,100%,100%,100%,0%,0%,0%,0%,0%\nParasite=yes\n";

/// [`RULES`] with `extra` merged over it and the invoke anim bound (12
/// frames, its retail `Report=`).
fn rules(extra: &str) -> RuleSet {
    let mut ini = IniFile::from_str(RULES);
    ini.merge(&IniFile::from_str(extra));
    let mut rules = RuleSet::from_ini(&ini).expect("iron curtain fixture rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[IRONBLST]\nRate=450\nTranslucent=yes\n",
    ));
    art.bind_anim_frame_count_for_test("IRONBLST", 12);
    art.set_anim_sounds_for_test("IRONBLST", Some("IronCurtainBlast"), None);
    rules.replace_art_registry_for_test(art);
    rules
}

/// TAction109 at waypoint `waypoint`, with its notes applied right after the
/// call, as the action's arm applies them.
fn fire_at_waypoint(sim: &mut Simulation, rules: &RuleSet, waypoint: i32) -> bool {
    let fired = sim.trigger_iron_curtain_at_waypoint(rules, waypoint);
    sim.apply_call_follow_ups_for_test(rules);
    fired
}

/// Execute1096E3769..6E37DA uses ABD490[0..9], not Launch's B0C038
/// ordering, and never selects +E8 or skips +27C. Alias input proves its
/// Cell GetCoords uses the receiver's canonical coordinate before +5.
#[test]
fn waypoint_curtain_uses_ground_spread_order_including_warped_foot() {
    for waypoint_cell in [(40, 40), (552, 39)] {
        let (rules, mut sim, _) = world_with(rules(""), 64, &[((40, 40), 2)]);
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        let index = terrain.index(40, 40).unwrap();
        terrain.cells_mut_for_test()[index].bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        let offsets = [
            (0, 0),
            (1, -1),
            (0, -1),
            (-1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ];
        let mut ordered = Vec::new();
        for &(dx, dy) in &offsets {
            let centre = dx == 0 && dy == 0;
            let id = place(
                &mut sim,
                &rules,
                if centre { "CMIN" } else { "MTNK" },
                ((40 + dx) as u16, (40 + dy) as u16),
                if centre { 2 } else { 0 },
                false,
                centre,
            );
            ordered.push(id);
        }
        let bridge = place(&mut sim, &rules, "MTNK", (40, 40), 2, true, false);
        sim.session
            .install_waypoints(&std::collections::HashMap::from([(
                1,
                crate::map::waypoints::Waypoint {
                    index: 1,
                    rx: waypoint_cell.0,
                    ry: waypoint_cell.1,
                },
            )]));
        sim.sound_events.clear_for_test();
        OBSERVED.set(Some(Vec::new()));
        assert!(fire_at_waypoint(&mut sim, &rules, 1));
        let called: Vec<_> = OBSERVED
            .take()
            .unwrap()
            .into_iter()
            .filter_map(|event| match event {
                Observed::Curtain(_, id) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(called, ordered);
        for &id in &ordered {
            assert_eq!(curtain(&sim, id).unwrap().1, 750);
        }
        assert!(curtain(&sim, bridge).is_none());
        assert!(sim.entities().get(ordered[0]).unwrap().chrono_warp_latch());
        let anim = sim.substrate.anims.iter().next().unwrap().1;
        assert_eq!(
            [
                anim.world_coord().x,
                anim.world_coord().y,
                anim.world_coord().z
            ],
            [10368, 10368, 213]
        );
        assert_eq!((anim.draw_flags(), anim.z_adjust()), (0x600, 0));
        assert!(!sim.sound_events.iter().any(|event| matches!(
            event,
            SimSoundEvent::SuperWeaponLaunched { .. } | SimSoundEvent::RadarEvent { .. }
        )));
        let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Waypoint IC", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&saved)
            .unwrap()
            .sim;
        for id in ordered {
            assert_eq!(curtain(&restored, id), curtain(&sim, id));
        }
    }
}

/// A saved slope byte past the 21-record table reads Z 0 at the waypoint, as
/// every cell looked up by coordinate does, instead of stopping the game.
#[test]
fn waypoint_curtain_on_a_slope_past_the_table_plays_at_ground_zero() {
    let (rules, mut sim, _) = world_with(rules(""), 64, &[]);
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    let index = terrain.index(40, 40).unwrap();
    terrain.cells_mut_for_test()[index].slope_type = 21;
    sim.session
        .install_waypoints(&std::collections::HashMap::from([(
            1,
            crate::map::waypoints::Waypoint {
                index: 1,
                rx: 40,
                ry: 40,
            },
        )]));
    assert!(fire_at_waypoint(&mut sim, &rules, 1));
    let anim = sim.substrate.anims.iter().next().unwrap().1;
    let coord = anim.world_coord();
    assert_eq!([coord.x, coord.y, coord.z], [10368, 10368, 5]);
}

#[test]
fn waypoint_curtain_calls_existing_infantry_and_organic_receivers_with_null_house() {
    let (rules, mut sim, _) = world_with(rules(""), 64, &[]);
    let infantry = place(&mut sim, &rules, "E1", (40, 40), 0, false, false);
    let organic = place(&mut sim, &rules, "DLPH", (41, 40), 0, false, false);
    let building = place(&mut sim, &rules, "GAPILL", (39, 40), 0, false, false);
    sim.session
        .install_waypoints(&std::collections::HashMap::from([(
            1,
            crate::map::waypoints::Waypoint {
                index: 1,
                rx: 40,
                ry: 40,
            },
        )]));
    OBSERVED.set(Some(Vec::new()));
    assert!(fire_at_waypoint(&mut sim, &rules, 1));
    let damage: Vec<_> = OBSERVED
        .take()
        .unwrap()
        .into_iter()
        .filter_map(|event| match event {
            Observed::ReceiveDamage(event) => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(damage.len(), 2);
    for (event, id, strength, ignore_defenses) in [
        (&damage[0], infantry, 125, true),
        (&damage[1], organic, 200, false),
    ] {
        assert_eq!(event.target_id, id);
        assert_eq!(event.damage, strength);
        assert_eq!(event.attacker_id, RAD_NO_ATTACKER);
        assert_eq!(event.source_house, None);
        assert_eq!(event.receiver_flags.ignore_defenses, ignore_defenses);
        let (_, core) = sim.entities().get_with_core(id).unwrap();
        assert_eq!(core.health().current(), 0);
        assert!(sim.entities().invulnerability(id).is_none());
    }
    // The infantryman is a corpse that keeps IsAlive; the dolphin's VERA-only
    // SHP death carries the dying mark.
    let corpse_status = sim.entities().status(infantry).unwrap();
    assert!(corpse_status.is_object_alive() && !corpse_status.is_dying());
    assert!(sim.entities().status(organic).unwrap().is_dying());
    assert_eq!(curtain(&sim, building).unwrap().1, 750);
}

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

fn rows<'a>(oracle: &'a Value, section: &str) -> &'a [Value] {
    oracle[section].as_array().unwrap()
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

/// The row's events named `name`, in order.
fn events<'a>(row: &'a Value, name: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |event| event[0] == name)
}

/// Launch with the walk observed: whether it launched, and what it called.
fn observed_launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    cell: (u16, u16),
    sw_type: InternedId,
) -> (bool, Vec<Observed>) {
    OBSERVED.set(Some(Vec::new()));
    let launched = launch(
        sim,
        rules,
        owner,
        cell.0,
        cell.1,
        sw_type,
        &mut crate::sim::world::FrameEffects::default(),
    );
    (launched, OBSERVED.take().unwrap())
}

/// The curtain's (start, duration, kind) on `id`.
fn curtain(sim: &Simulation, id: u64) -> Option<(i32, i32, InvulnKind)> {
    sim.substrate
        .entities
        .invulnerability(id)
        .map(|state| {
            (
                state.timer().start_frame(),
                state.timer().duration(),
                state.kind(),
            )
        })
}

/// The paralysis timer's (start, duration) on `id`.
fn paralysis(sim: &Simulation, id: u64) -> (i32, i32) {
    let timer = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .parasite()
        .paralysis();
    (timer.start_frame(), timer.duration())
}

/// Case 1 against `iron_curtain_launch`, through the production launch on a
/// flat 64-square map. Each row's cells carry its levels and bridge bits, and
/// its objects stand on their cells' lists in the row's order. A Foot is a
/// tank, a latched Foot a Teleport tank under the warp latch, and any other
/// object a 1x1 building. Compared:
/// - the charge gate;
/// - the anim and its constructor row;
/// - the EVA (the launch event) before radar event 13;
/// - each IronCurtain call with the cell whose list held the object;
/// - each call's duration and the Iron Curtain's byte, through the curtain
///   and a Foot's paralysis timer.
///
/// Left out:
/// - The mute row: VERA has no `0x00A8B538` (module RESIDUAL).
/// - The unlink row: a fixture stub clears `+0x30` inside the call, which
///   ends that list and moves the walk to the next cell. No Rust test
///   replays it: by reading, `cell_grid::live_successor` ends the list once
///   the object has left every cell list (RemoveContent clears `+0x30`,
///   `0x0047EAF0`), and with retail `C4Warhead=Super` (`InfDeath=2`) a
///   killed infantryman stays on its list for its death sequence.
///   `iron_curtain_command_observes_native_deck_order_after_nested_bridge_drop_in`
///   (`cell_receiver_tests`) runs the other link change, an object moved
///   onto another list inside the call.
/// - An object at a negative cell: no VERA cell list holds one. Real gamemd
///   answers the shared dummy there, whose lists are empty.
///
/// The latched building is placed unlatched: only a Foot carries the latch
/// in VERA, and the row shows a building's latch is not read.
#[test]
fn the_launch_matches_native() {
    let oracle = oracle();
    let mut compared = 0;
    for row in rows(&oracle, "iron_curtain_launch") {
        let objects = rows(row, "objects");
        if row["mute"] == true || objects.iter().any(|object| object["unlink"] == true) {
            continue;
        }
        let target = (int(&row["target"][0]), int(&row["target"][1]));
        let at = |offset: &Value| (target.0 + int(&offset[0]), target.1 + int(&offset[1]));
        let levels: Vec<((u16, u16), u8)> = rows(row, "levels")
            .iter()
            .map(|level| {
                let (x, y) = at(&level[0]);
                ((x as u16, y as u16), int(&level[1]) as u8)
            })
            .collect();
        let mut rules = rules("");
        rules.general.iron_curtain_duration = int(&row["duration"]);
        let (rules, mut sim, owner) = world_with(rules, 64, &levels);
        for bridge in rows(row, "bridges") {
            let (x, y) = at(bridge);
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            let index = terrain.index(x as u16, y as u16).unwrap();
            terrain.cells_mut_for_test()[index].bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        }

        // Prepended in reverse, each list ends in the row's order; a building
        // is appended.
        let mut ids = vec![None; objects.len()];
        for (index, object) in objects.iter().enumerate().rev() {
            let (x, y) = at(&object["offset"]);
            if x < 0 || y < 0 {
                continue;
            }
            let cell = (x as u16, y as u16);
            let level = levels
                .iter()
                .find(|(at, _)| *at == cell)
                .map_or(0, |&(_, level)| level);
            let foot = object["foot"] == true;
            let latch = foot && object["latch"] == true;
            let kind = match (foot, latch) {
                (false, _) => "GAPILL",
                (true, true) => "CMIN",
                (true, false) => "MTNK",
            };
            let bridge = object["bridge"] == true;
            ids[index] = Some(place(&mut sim, &rules, kind, cell, level, bridge, latch));
        }
        for (index, object) in objects.iter().enumerate() {
            let Some(id) = ids[index] else { continue };
            let (x, y) = at(&object["offset"]);
            let layer = if object["bridge"] == true {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            let listed: Vec<u64> = objects
                .iter()
                .zip(&ids)
                .filter(|(other, _)| {
                    other["offset"] == object["offset"] && other["bridge"] == object["bridge"]
                })
                .filter_map(|(_, id)| *id)
                .collect();
            assert_eq!(
                sim.substrate
                    .occupancy
                    .get(x as u16, y as u16)
                    .unwrap()
                    .snapshot_layer(layer),
                listed,
                "{row}: object {index} ({id})"
            );
        }

        let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
        let charged = row["charged"] == true;
        if !charged {
            sim.super_weapons
                .map_mut_for_test()
                .get_mut(&owner)
                .unwrap()
                .get_mut(&sw_type)
                .unwrap()
                .is_ready = false;
        }
        sim.sound_events.clear_for_test();
        let frame = sim.session.binary_frame() as i32;
        let cell = (target.0 as u16, target.1 as u16);
        let paralysis_before: Vec<Option<(i32, i32)>> = ids
            .iter()
            .map(|id| id.map(|id| paralysis(&sim, id)))
            .collect();
        let (launched, observed) = observed_launch(&mut sim, &rules, owner, cell, sw_type);
        assert_eq!(launched, charged, "{row}");

        let invoke = sim.interner.intern("IRONBLST");
        let anims: Vec<_> = sim
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| anim)
            .filter(|anim| anim.type_id() == invoke)
            .collect();
        let native_anims: Vec<&Value> = events(row, "anim").collect();
        assert_eq!(anims.len(), native_anims.len(), "{row}");
        if let (Some(anim), Some(native)) = (anims.first(), native_anims.first()) {
            let world = anim.world_coord();
            assert_eq!(
                [world.x, world.y, world.z],
                [int(&native[2][0]), int(&native[2][1]), int(&native[2][2])],
                "{row}"
            );
            // (delay, loopCount, drawFlags, zAdjust, reverse).
            assert_eq!(native[3], serde_json::json!([0, 1, 0x600, 0, 0]));
            assert_eq!((anim.draw_flags(), anim.z_adjust()), (0x600, 0), "{row}");
        }

        // PlayEVA, then CreateRadarEvent(13, cell).
        let lines: Vec<String> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|event| match event[0].as_str().unwrap() {
                "eva" => Some(format!("eva {}", event[1].as_str().unwrap())),
                "radar_event" => Some(format!(
                    "radar {} {},{}",
                    event[1], event[2][0], event[2][1]
                )),
                _ => None,
            })
            .collect();
        let pushed: Vec<String> = sim
            .sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::SuperWeaponLaunched {
                    owner: by,
                    sw_type: kind,
                    world,
                } if *by == owner
                    && *kind == sw_type
                    && (world.to_cell_sub_z().0, world.to_cell_sub_z().1) == cell =>
                {
                    Some("eva EVA_IronCurtainActivated".to_string())
                }
                SimSoundEvent::RadarEvent { radar } => Some(format!(
                    "radar {} {},{}",
                    radar.event_type as i32, radar.rx, radar.ry
                )),
                _ => None,
            })
            .collect();
        assert_eq!(pushed, lines, "{row}");

        // Each call: the object and the cell whose list held it.
        let mut looked = (0, 0);
        let mut native = Vec::new();
        for event in row["events"].as_array().unwrap() {
            match event[0].as_str().unwrap() {
                "cell" => looked = (int(&event[1][0]) as i16, int(&event[1][1]) as i16),
                "curtain" => {
                    // IronCurtainDuration=, the Super's house, the Iron
                    // Curtain's byte.
                    assert_eq!(int(&event[2]), int(&row["duration"]));
                    assert_eq!((event[3].as_bool(), int(&event[4])), (Some(true), 0));
                    if let Some(id) = ids[event[1].as_u64().unwrap() as usize] {
                        native.push(Observed::Curtain(looked, id));
                    }
                }
                _ => {}
            }
        }
        assert_eq!(observed, native, "{row}");
        let duration = int(&row["duration"]);
        for (index, id) in ids.iter().enumerate() {
            let Some(id) = *id else { continue };
            let called = native
                .iter()
                .any(|call| matches!(call, Observed::Curtain(_, called) if *called == id));
            assert_eq!(
                curtain(&sim, id),
                called.then_some((frame, duration, InvulnKind::IronCurtain)),
                "{row}: object {index}"
            );
            if objects[index]["foot"] == true {
                // A skipped Foot (the warp latch, or no launch) keeps its timer.
                let expected = if called {
                    Some((frame, 0))
                } else {
                    paralysis_before[index]
                };
                assert_eq!(Some(paralysis(&sim, id)), expected, "{row}: object {index}");
            }
        }
        compared += 1;
    }
    assert_eq!(compared, 16);
}

/// `SuperClass::Launch 0x006CCF09`: the invoke animation is a real
/// `AnimClass`, so its art `Report=` plays from `AnimClass::Start` (retail
/// `[IRONBLST] Report=IronCurtainBlast`, which no separate launch cue
/// carries).
#[test]
fn the_invoke_anim_plays_its_report() {
    let (rules, mut sim, owner) = world_with(rules(""), 64, &[]);
    let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        10,
        10,
        sw_type,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::AnimationStarted { sound_id, .. }
            if sound_id.name_in(&rules).eq_ignore_ascii_case("IronCurtainBlast")
    )));
}

/// `InfantryClass::IronCurtain @ 0x00522632` kills through `ReceiveDamage`
/// (`+0x16C`, `C4Warhead=`), so the death reaches `Death_Announcement`
/// (`+0x3B8`): each human-owned kill publishes the radar type-7 request
/// (`0x004D98FE`) whose client-side 8-cell dedupe limits "Unit lost". The
/// tank beside them is curtained.
///
/// The launch's line (`0x006CCF21`) and radar event (`0x006CCF2F`) come
/// before the walk (`0x006CCF39`), so before its kills' "Unit lost" lines:
/// the critical `EVA_IronCurtainActivated` reaches VoxClass first.
#[test]
fn curtained_infantry_die_and_announce_each_loss() {
    let (rules, mut sim, owner) = world_with(rules(""), 64, &[]);
    let spawn = |sim: &mut Simulation, kind: &str, at: u16| {
        sim.spawn_object_at_height(kind, "Americans", at, at, 0, 0, &rules)
            .unwrap()
    };
    let first = spawn(&mut sim, "E1", 10);
    let second = spawn(&mut sim, "E1", 11);
    let tank = spawn(&mut sim, "MTNK", 9);
    let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
    sim.sound_events.clear_for_test();
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        10,
        10,
        sw_type,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let lost: Vec<InternedId> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::UnitLost { owner, .. } => Some(*owner),
            _ => None,
        })
        .collect();
    assert_eq!(lost, vec![owner, owner]);
    let position = |wanted: fn(&SimSoundEvent) -> bool| {
        sim.sound_events
            .iter()
            .position(wanted)
            .expect("the event was pushed")
    };
    let launched = position(|event| matches!(event, SimSoundEvent::SuperWeaponLaunched { .. }));
    let radar = position(|event| matches!(event, SimSoundEvent::RadarEvent { .. }));
    let first_loss = position(|event| matches!(event, SimSoundEvent::UnitLost { .. }));
    assert!(launched < radar && radar < first_loss);
    for id in [first, second] {
        let (_, infantry_core) = sim.substrate.entities.get_with_core(id).unwrap();
        assert!(infantry_core.status().is_object_alive() && infantry_core.health().current() == 0);
        assert!(sim.substrate.entities.invulnerability(id).is_none());
    }
    assert!(!sim.substrate.entities.status(tank).unwrap().is_dying());
    assert!(curtain(&sim, tank).is_some());
}

/// Phobos `IronCurtain.EffectOnOrganics`: the retail default kills an
/// infantryman and an Organic Foot with the curtain's kill warhead;
/// `invulnerable` curtains both; `ignore` leaves both untouched.
#[test]
fn iron_curtain_effect_on_organics_selects_kill_invulnerable_or_ignore() {
    for (effect, behaviour) in [
        ("", "kill"),
        ("invulnerable", "invulnerable"),
        ("ignore", "ignore"),
    ] {
        let extra = if effect.is_empty() {
            String::new()
        } else {
            format!("[CombatDamage]\nIronCurtain.EffectOnOrganics={effect}\n")
        };
        let (rules, mut sim, owner) = world_with(rules(&extra), 64, &[]);
        let spawn = |sim: &mut Simulation, kind: &str, x: u16| {
            sim.spawn_object_at_height(kind, "Americans", x, 10, 0, 0, &rules)
                .unwrap()
        };
        let infantry = spawn(&mut sim, "E1", 10);
        let dolphin = spawn(&mut sim, "DLPH", 11);
        let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
        assert!(launch(
            &mut sim,
            &rules,
            owner,
            10,
            10,
            sw_type,
            &mut crate::sim::world::FrameEffects::default()
        ));
        for id in [infantry, dolphin] {
            let (_, core) = sim.substrate.entities.get_with_core(id).unwrap();
            match behaviour {
                "kill" => {
                    assert_eq!(core.health().current(), 0, "{effect}: killed");
                    assert!(
                        sim.substrate.entities.invulnerability(id).is_none(),
                        "{effect}: not curtained"
                    );
                }
                "invulnerable" => {
                    assert!(core.health().current() > 0, "{effect}: survived");
                    assert!(
                        sim.substrate.entities.invulnerability(id).is_some(),
                        "{effect}: curtained"
                    );
                }
                _ => {
                    assert!(core.health().current() > 0, "ignore: survived");
                    assert!(
                        sim.substrate.entities.invulnerability(id).is_none(),
                        "ignore: untouched"
                    );
                }
            }
        }
    }
}

/// Phobos' organic hook tests `WhatAmI() == Infantry` as well as the type's
/// `Organic=` byte. An InfantryType that clears `Organic` still uses the
/// configured `IronCurtain.Effect` instead of falling through to a curtain.
#[test]
fn infantry_curtain_effect_applies_when_organic_is_no() {
    let extra = "[E1]\nOrganic=no\nIronCurtain.Effect=ignore\n\
                 [CombatDamage]\nIronCurtain.EffectOnOrganics=invulnerable\n";
    let (rules, mut sim, owner) = world_with(rules(extra), 64, &[]);
    let infantry = sim
        .spawn_object_at_height("E1", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let sw_type = charge_super(&mut sim, owner, IRON_CURTAIN);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        10,
        10,
        sw_type,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let (_, core) = sim.substrate.entities.get_with_core(infantry).unwrap();
    assert!(
        core.health().current() > 0,
        "ignore leaves the infantry alive"
    );
    assert!(
        sim.substrate.entities.invulnerability(infantry).is_none(),
        "ignore does not curtain it"
    );
}
