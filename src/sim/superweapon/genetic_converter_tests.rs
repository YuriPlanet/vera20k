//! The Genetic Mutator (`genetic_converter`): its native comparisons against
//! `tools/superweapon_oracle.json` (`genetic_launch`, `infantry_mutate_death`,
//! `make_infantry`; `--check` regenerates them), and the mutation through
//! the production receivers and frames on retail rules.

use super::{OBSERVED, Observed, launch};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::superweapon::chronosphere_tests::{
    charge_super, place, retail_rules_binding, step, world_with,
};
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;
use std::collections::BTreeSet;

const MUTATOR: &str = "GeneticConverterSpecial";

/// The keys case 9, the InfDeath 9 arm and the MakeInfantry end read, with
/// an infantryman (E1), the Brute, a dog (NotHuman), a tank and a 1x1
/// building. The warheads have retail's `InfDeath=` and `Verses=`.
const RULES: &str = "\
[General]\nIonBlast=RING1\nInfantryMutate=GENDEATH\nAnimToInfantry=BRUTE\n\
[SpecialWeapons]\nMutateWarhead=Mutate\nMutateExplosionWarhead=MutateExplosion\n\
[InfantryTypes]\n0=E1\n1=BRUTE\n2=DOG\n\
[VehicleTypes]\n0=MTNK\n\
[AircraftTypes]\n[BuildingTypes]\n0=GAPILL\n\
[SuperWeaponTypes]\n0=GeneticConverterSpecial\n\
[GeneticConverterSpecial]\nType=GeneticConverter\nRechargeTime=5\n\
[E1]\nStrength=125\nArmor=none\nSpeed=4\n\
[BRUTE]\nStrength=200\nArmor=plate\nSpeed=4\n\
[DOG]\nStrength=100\nArmor=none\nSpeed=8\nNotHuman=yes\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[GAPILL]\nStrength=400\nArmor=concrete\n\
[Warheads]\n0=Mutate\n1=MutateExplosion\n\
[Mutate]\nInfDeath=9\nVerses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n\
[MutateExplosion]\nInfDeath=9\nCellSpread=5\nPercentAtMax=1\n\
Verses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n";

/// [`RULES`] with `extra` merged over it, and RING1 and GENDEATH (retail's
/// `MakeInfantry=0`) bound.
fn rules(extra: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
    ini.merge(&IniFile::from_str(extra));
    let mut rules = RuleSet::from_ini(&ini).expect("genetic mutator fixture rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[RING1]\nRate=900\n[GENDEATH]\nRate=900\nMakeInfantry=0\n",
    ));
    art.bind_anim_frame_count_for_test("RING1", 15);
    art.bind_anim_frame_count_for_test("GENDEATH", 20);
    rules.replace_art_registry_for_test(art);
    rules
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

fn coord(value: &Value) -> [i32; 3] {
    [int(&value[0]), int(&value[1]), int(&value[2])]
}

/// The row's events named `name`, in order.
fn events<'a>(row: &'a Value, name: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |event| event[0] == name)
}

/// The anims of type `name`.
fn anims_of<'a>(sim: &'a Simulation, name: &str) -> Vec<&'a crate::sim::anim_class::AnimObject> {
    let Some(type_id) = sim.interner.get(name) else {
        return Vec::new();
    };
    sim.substrate
        .anims
        .iter()
        .map(|(_, anim)| anim)
        .filter(|anim| anim.type_id() == type_id)
        .collect()
}

/// Case 9 against `genetic_launch`, through the production launch on a flat
/// 64-square map. Each row's cells carry its levels and bridge bits, and its
/// infantry stand on their cells' lists in the row's order, each of a type
/// with the row's Strength. Compared:
/// - the charge gate;
/// - the IonBlast anim and its constructor row;
/// - the launch event (EVA and sound, `launch_lines_match_native` in the
///   app) before radar event 13;
/// - under `MutateExplosion=`, the area damage's coordinate, damage, source,
///   warhead and house;
/// - otherwise each ReceiveDamage call with the cell whose list held the
///   object: the Strength, distance 0, MutateWarhead=, no source, the
///   IgnoreDefenses and sixth arguments and the house.
///
/// Every infantryman's InfDeath 9 arm takes it off its list inside the call,
/// as the unlink row's stub does to one object, so each list of several
/// objects checks that the walk reads the next one first (`0x006CD9E0`).
///
/// Left out:
/// - The mute rows: VERA has no `0x00A8B538` (module RESIDUAL).
/// - The WhatAmI row: one cell's list holds a unit, a building and infantry
///   with Strength 0, -5 and `0x7FFFFFFF`, which no VERA cell admits.
///   `a_walk_damages_only_the_infantry_of_the_block` runs the filter.
/// - The drop-next row: a fixture stub takes the next object off its list
///   inside the call, which no receiver here does. By reading,
///   `cell_grid::live_successor` then ends the list at that object, as for
///   the Iron Curtain's unlink row.
/// - An object at a negative cell: no VERA cell list holds one. Real gamemd
///   answers the shared dummy there, whose lists are empty.
#[test]
fn the_launch_matches_native() {
    let oracle = oracle();
    let mut compared = 0;
    for row in rows(&oracle, "genetic_launch") {
        let objects = rows(row, "objects");
        if row["mute"] == true
            || objects
                .iter()
                .any(|object| object["drop_next"] == true || int(&object["what"]) != 0xF)
        {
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
        let strengths: BTreeSet<i32> = objects
            .iter()
            .map(|object| int(&object["strength"]))
            .collect();
        let mut extra = String::from("[InfantryTypes]\n");
        for (n, strength) in strengths.iter().enumerate() {
            extra += &format!("{}=S{strength}\n", 10 + n);
        }
        for strength in &strengths {
            extra += &format!("[S{strength}]\nStrength={strength}\nArmor=none\nSpeed=4\n");
        }
        let mut rules = rules(&extra);
        rules.general.mutate_explosion = row["explosion"] == true;
        let (rules, mut sim, owner) = world_with(rules, 64, &levels);
        for bridge in rows(row, "bridges") {
            let (x, y) = at(bridge);
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            let index = terrain.index(x as u16, y as u16).unwrap();
            terrain.cells_mut_for_test()[index].bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        }
        // Prepended in reverse, each list ends in the row's order.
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
            let kind = format!("S{}", int(&object["strength"]));
            let bridge = object["bridge"] == true;
            ids[index] = Some(place(&mut sim, &rules, &kind, cell, level, bridge, false));
        }

        let sw_type = charge_super(&mut sim, owner, MUTATOR);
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
        let cell = (target.0 as u16, target.1 as u16);
        OBSERVED.set(Some(Vec::new()));
        let launched = launch(
            &mut sim,
            &rules,
            owner,
            cell.0,
            cell.1,
            sw_type,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let observed = OBSERVED.take().unwrap();
        assert_eq!(launched, charged, "{row}");

        let rings = anims_of(&sim, "RING1");
        let native_anims: Vec<&Value> = events(row, "anim").collect();
        assert_eq!(rings.len(), native_anims.len(), "{row}");
        if let (Some(anim), Some(native)) = (rings.first(), native_anims.first()) {
            let world = anim.world_coord();
            assert_eq!([world.x, world.y, world.z], coord(&native[2]), "{row}");
            // (delay, loopCount, drawFlags, zAdjust, reverse).
            assert_eq!(native[3], serde_json::json!([0, 1, 0x600, 0, 0]));
            assert_eq!((anim.draw_flags(), anim.z_adjust()), (0x600, 0), "{row}");
        }

        // PlayEVA and PlayAtCoord (one launch event), then
        // CreateRadarEvent(13, cell).
        let lines: Vec<String> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|event| match event[0].as_str().unwrap() {
                "eva" => Some("launched".to_string()),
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
                    Some("launched".to_string())
                }
                SimSoundEvent::RadarEvent { radar } => Some(format!(
                    "radar {} {},{}",
                    radar.event_type as i32, radar.rx, radar.ry
                )),
                _ => None,
            })
            .collect();
        assert_eq!(pushed, lines, "{row}");
        // PlayAtCoord's full coordinate, deck height included.
        let sound: Vec<[i32; 3]> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event[0] == "play_at")
            .map(|event| [int(&event[2][0]), int(&event[2][1]), int(&event[2][2])])
            .collect();
        let played: Vec<[i32; 3]> = sim
            .sound_events
            .iter()
            .filter_map(|event| match *event {
                SimSoundEvent::SuperWeaponLaunched {
                    owner: by, world, ..
                } if by == owner => Some([world.x, world.y, world.z]),
                _ => None,
            })
            .collect();
        assert_eq!(played, sound, "{row}");

        let warhead = sim.interner.intern("Mutate");
        let explosion = sim.interner.intern("MutateExplosion");
        let mut looked = (0, 0);
        let mut native = Vec::new();
        for event in row["events"].as_array().unwrap() {
            match event[0].as_str().unwrap() {
                "cell" => looked = (int(&event[1][0]) as i16, int(&event[1][1]) as i16),
                "area_damage" => {
                    // No source, MutateExplosionWarhead=, affectsTiberium 0,
                    // the Super's house.
                    assert_eq!(int(&event[3]), 0);
                    assert_eq!(event[4], true);
                    assert_eq!(int(&event[5]), 0);
                    assert_eq!(event[6], true);
                    native.push(Observed::AreaDamage(
                        coord(&event[1]),
                        int(&event[2]),
                        (RAD_NO_ATTACKER, Some(owner), explosion),
                    ));
                }
                "damage" => {
                    // MutateWarhead=, no source, the Super's house.
                    assert_eq!(event[4], true);
                    assert_eq!(int(&event[5]), 0);
                    assert_eq!(event[8], true);
                    if let Some(id) = ids[event[1].as_u64().unwrap() as usize] {
                        native.push(Observed::ReceiveDamage(
                            looked,
                            EntityDamageEvent::direct_receiver(
                                id,
                                int(&event[2]),
                                int(&event[3]),
                                RAD_NO_ATTACKER,
                                Some(owner),
                                warhead,
                                ReceiverCallFlags {
                                    ignore_defenses: int(&event[6]) != 0,
                                    arg6: int(&event[7]) != 0,
                                },
                            ),
                        ));
                    }
                }
                _ => {}
            }
        }
        assert_eq!(observed, native, "{row}");
        compared += 1;
    }
    assert_eq!(compared, 14);
}

/// The walk's WhatAmI test (`CMP EAX, 0xF`, `0x006CD9EE`): of an
/// infantryman, a tank and a building in the block, only the infantryman
/// receives its Strength.
#[test]
fn a_walk_damages_only_the_infantry_of_the_block() {
    let mut rules = rules("");
    rules.general.mutate_explosion = false;
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    let infantry = place(&mut sim, &rules, "E1", (40, 40), 0, false, false);
    let tank = place(&mut sim, &rules, "MTNK", (41, 40), 0, false, false);
    let building = sim
        .spawn_object_at_height("GAPILL", "Americans", 39, 40, 0, 0, &rules)
        .unwrap();
    let sw_type = charge_super(&mut sim, owner, MUTATOR);
    OBSERVED.set(Some(Vec::new()));
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        40,
        40,
        sw_type,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let observed = OBSERVED.take().unwrap();
    let damaged: Vec<u64> = observed
        .iter()
        .filter_map(|call| match call {
            Observed::ReceiveDamage(_, event) => Some(event.target_id),
            Observed::AreaDamage(..) => None,
        })
        .collect();
    assert_eq!(damaged, vec![infantry]);
    for id in [tank, building] {
        let object = sim.substrate.entities.get(id).unwrap();
        assert!(!object.death.is_dying() && object.health.current() > 0);
    }
}

/// NPatch (NPExt bug-fix changelog item 4, issue #2934): a MakeInfantry end
/// whose Unlimbo the occupied cell refuses frees the failed creation instead
/// of leaving it in limbo. Natively every completed frame of the mutator's
/// GENDEATH anim over a blocked cell allocates a fresh brute and never
/// destroys the refused one, so memory shrinks until the game stalls. The
/// anim still steps its stage back and retries on the next completed frame,
/// as natively (`0x00424B23`); the fixture's location and stage come from
/// the refused `make_infantry` capture row.
#[test]
fn npatch_a_refused_make_infantry_creation_is_freed() {
    let mut rules = rules("");
    rules.set_npatch_for_test(true);
    let (rules, mut sim, americans) = world_with(rules, 64, &[((40, 41), 2)]);
    // The vehicle bit blocks the cell's infantry admission, as the capture's
    // refused row does.
    sim.substrate.raw_cell_occupation.mark_ground(
        40,
        41,
        crate::sim::cell_kernel::INFANTRY_OCCUPATION_VEHICLE_BIT,
    );
    let anim = super::super::spawn_super_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        "GENDEATH",
        [10340, 10556, 208],
    )
    .expect("the MakeInfantry anim");
    sim.substrate.set_anim_owner_house(anim, americans);
    sim.substrate
        .anims
        .get_mut(anim)
        .unwrap()
        .runtime_mut_for_test()
        .current_frame = 11;

    let ends = sim.anim_make_infantry(
        anim,
        0,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(!ends, "the refused Unlimbo keeps the anim for its retry");
    assert_eq!(
        sim.anim(anim).unwrap().runtime().current_frame,
        10,
        "the stage steps back one for the next completed frame"
    );
    assert!(
        !sim.substrate
            .entities
            .values()
            .any(|entity| entity.lifecycle.in_limbo()),
        "the failed creation is freed, not left in limbo"
    );
}

/// `InfantryClass::ReceiveDamage`'s NotHuman rung (`0x005184F7`): a dog
/// dies with Die1 whatever the warhead's InfDeath, so the mutator leaves no
/// InfantryMutate anim over it, only a corpse at Health 0. The fixture binds
/// no Die1 frames; the retail test below sees the Die1 Doing.
#[test]
fn a_dog_dies_with_die1_instead_of_mutating() {
    let mut rules = rules("");
    rules.general.mutate_explosion = false;
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    let dog = place(&mut sim, &rules, "DOG", (40, 40), 0, false, false);
    let sw_type = charge_super(&mut sim, owner, MUTATOR);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        40,
        40,
        sw_type,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let dog = sim.substrate.entities.get(dog).unwrap();
    assert!(!dog.death.is_dying() && dog.lifecycle.object_alive());
    assert_eq!(dog.health.current(), 0);
    assert!(anims_of(&sim, "GENDEATH").is_empty());
}

/// Retail rules with the launch's anims and the infantry sequences bound.
fn retail_rules() -> Option<RuleSet> {
    retail_rules_binding(&[("RING1", 15), ("GENDEATH", 20)])
}

/// Steps until no GENDEATH anim is left, at most `frames` frames.
fn until_mutants_end(sim: &mut Simulation, rules: &RuleSet, frames: usize) {
    for _ in 0..frames {
        if anims_of(sim, "GENDEATH").is_empty() {
            return;
        }
        step(sim, rules);
    }
    panic!("the InfantryMutate anims outlived {frames} frames");
}

/// The Brutes standing in the store, with their cells.
fn brutes(sim: &Simulation) -> Vec<(u64, InternedId, (u16, u16))> {
    sim.substrate
        .entities
        .values()
        .filter(|entity| {
            sim.interner.resolve(entity.type_ref()) == "BRUTE" && !entity.lifecycle.in_limbo()
        })
        .map(|entity| {
            (
                entity.stable_id(),
                entity.owner(),
                (entity.position.rx(), entity.position.ry()),
            )
        })
        .collect()
}

/// The computer's Genetic Mutator on retail rules, through AI_TryFireSW's
/// AI_Fire_GenMutator arm: it fires at the Americans' infantry, and the
/// Brutes its anims leave are its own and hunt.
#[test]
fn retail_computer_mutator_leaves_hunting_brutes() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    let russians = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_enemy_house_for_test(Some(americans));
    for (x, y) in [(30, 30), (31, 30), (30, 31), (31, 31)] {
        sim.spawn_object_at_height("E1", "Americans", x, y, 0, 0, &rules)
            .unwrap();
    }
    let sw_type = charge_super(&mut sim, russians, MUTATOR);

    super::super::ai_fire::try_fire(
        &mut sim,
        &rules,
        russians,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(!sim.super_weapons[&russians][&sw_type].is_ready);
    assert!(!anims_of(&sim, "GENDEATH").is_empty());
    until_mutants_end(&mut sim, &rules, 600);
    let brutes = brutes(&sim);
    assert!(!brutes.is_empty());
    for (id, owner, _) in brutes {
        assert_eq!(owner, russians);
        let brute = sim.substrate.entities.get(id).unwrap();
        let hunt = MissionId::from_known(MissionType::Hunt);
        assert!(brute.mission.queued() == hunt || brute.mission.current() == hunt);
    }
}

/// InfantryClass::ReceiveDamage's InfDeath 9 head (`0x00517FF5..
/// 0x00518010`): an infantryman above the ground (GetHeight, vt+0x1C8) takes
/// no damage from an `InfDeath=9` warhead. The walk leaves one standing a
/// lepton up as it was; the one on the ground beside it mutates.
#[test]
fn an_infantryman_above_the_ground_is_not_mutated() {
    let mut rules = rules("");
    rules.general.mutate_explosion = false;
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    let grounded = place(&mut sim, &rules, "E1", (40, 40), 0, false, false);
    let raised = place(&mut sim, &rules, "E1", (41, 40), 0, false, false);
    {
        let entity = sim.substrate.entities.get_mut(raised).unwrap();
        entity.position.put_location(DriveCoord {
            x: 41 * 256 + 128,
            y: 40 * 256 + 128,
            z: 1,
        });
    }
    let sw_type = charge_super(&mut sim, owner, MUTATOR);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        40,
        40,
        sw_type,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let entity = sim.substrate.entities.get(raised).unwrap();
    assert!(entity.lifecycle.object_alive() && !entity.death.is_dying());
    assert_eq!(entity.health.current(), 125);
    assert!(
        sim.substrate
            .entities
            .get(grounded)
            .is_none_or(|entity| !entity.lifecycle.object_alive())
    );
    assert_eq!(anims_of(&sim, "GENDEATH").len(), 1);
}

/// Each anim arm of InfantryClass::ReceiveDamage ends in UnInit inside the
/// receiver (`0x00518B9A`), before Apply_area_damage dispatches its next
/// record. Three infantrymen hold spots 2 to 4 of a cell, and a fourth,
/// listed after them, stands at its centre (no spot preference). Under
/// `MutateExplosion=` each of the three mutates and leaves its spot, so
/// PlaceInfantryInCell finds one for the fourth, which mutates too.
#[test]
fn a_fourth_infantryman_at_a_full_cells_centre_mutates() {
    use crate::sim::movement::ground_pose;
    let mut rules = rules("");
    rules.general.mutate_explosion = true;
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    let spawn = |sim: &mut Simulation, (x, y): (u16, u16)| {
        sim.spawn_object_at_height("E1", "Americans", x, y, 0, 0, &rules)
            .unwrap()
    };
    let fourth = spawn(&mut sim, (41, 40));
    let three: Vec<u64> = (0..3).map(|_| spawn(&mut sim, (40, 40))).collect();
    let spots: BTreeSet<Option<u8>> = three
        .iter()
        .map(|&id| sim.substrate.entities.get(id).unwrap().sub_cell())
        .collect();
    assert_eq!(spots, BTreeSet::from([Some(2), Some(3), Some(4)]));

    // The fourth moves to the centre of (40, 40), behind the three on its list.
    let [x, y] =
        ground_pose::position_world_xy(&sim.substrate.entities.get(fourth).unwrap().position);
    assert!(Simulation::object_raw_receiver_at(
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        fourth,
        DriveCoord { x, y, z: 0 },
        false,
        rules.ares_form()
    ));
    let occupancy = &mut sim.substrate.occupancy;
    occupancy.move_entity(
        41,
        40,
        40,
        40,
        fourth,
        MovementLayer::Ground,
        Some(0),
        CellListInsertion::PrependNonBuilding,
    );
    for &id in &three {
        let spot = sim.substrate.entities.get(id).unwrap().sub_cell();
        let occupancy = &mut sim.substrate.occupancy;
        occupancy.remove(40, 40, id);
        occupancy.add(
            40,
            40,
            id,
            MovementLayer::Ground,
            spot,
            CellListInsertion::PrependNonBuilding,
        );
    }
    let centre = DriveCoord {
        x: 40 * 256 + 128,
        y: 40 * 256 + 128,
        z: 0,
    };
    {
        let entity = sim.substrate.entities.get_mut(fourth).unwrap();
        entity.position.put_location(centre);
        entity.set_sub_cell(Some(0));
    }
    assert!(Simulation::object_raw_receiver_at(
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        fourth,
        centre,
        true,
        rules.ares_form()
    ));
    let listed: Vec<u64> = sim
        .substrate
        .occupancy
        .get(40, 40)
        .unwrap()
        .iter_layer(MovementLayer::Ground)
        .map(|occupant| occupant.entity_id)
        .collect();
    assert_eq!(listed.len(), 4);
    assert_eq!(listed.last(), Some(&fourth));

    let sw_type = charge_super(&mut sim, owner, MUTATOR);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        40,
        40,
        sw_type,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let doing = sim
        .substrate
        .entities
        .get(fourth)
        .and_then(|entity| entity.mission_leaf.as_infantry())
        .map(|leaf| leaf.doing());
    assert_eq!(anims_of(&sim, "GENDEATH").len(), 4, "fourth: {doing:?}");
    for &id in three.iter().chain([&fourth]) {
        assert!(
            sim.substrate
                .entities
                .get(id)
                .is_none_or(|entity| !entity.lifecycle.object_alive()),
            "{id} mutated and is gone"
        );
    }
}
