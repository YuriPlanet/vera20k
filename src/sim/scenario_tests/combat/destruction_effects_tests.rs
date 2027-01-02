//! Rust regression tests for the death-anim producers. Expected draws are
//! replayed on a clone of the Scenario stream in the native order recorded on
//! each producer; they are not native goldens. The retail Dustbowl test is the
//! exception: it compares a building death against native execution
//! (`tools/spatial_oracle/building_death_anims.py`).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::house_state::HouseState;
use crate::sim::movement::FacingClass;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::rng::SimRng;
use crate::sim::world::cell_objects;
use crate::sim::world::map_size_diamond;
use crate::sim::world::rng_state;

const RULES: &str = "\
[General]
AlliedCrew=E1
Engineer=ENGINEER
AlliedSurvivorDivisor=500
RefundPercent=50%
[InfantryTypes]
0=E1
1=ENGINEER
[VehicleTypes]
0=PLAIN
1=APOC
2=VETBOOM
3=AMMOBOOM
4=EMPTYBOOM
5=SHIP
6=SKIFF
7=SUB
8=EQUALSHIP
[AircraftTypes]
0=JET
[BuildingTypes]
0=PLANT
1=HALL
2=SHED
3=DEPOT
4=STATUE
[Warheads]
0=KILLWH
1=Super
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[ENGINEER]
Strength=75
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[PLAIN]
Strength=100
Explosion=EXPA,EXPB,EXPC
DestroyAnim=DESTA
[APOC]
Strength=100
Explodes=yes
Explosion=EXPA,EXPB,EXPC
[VETBOOM]
Strength=100
VeteranAbilities=EXPLODES
Explosion=EXPA,EXPB,EXPC
[AMMOBOOM]
Strength=100
Explodes=yes
Ammo=3
Explosion=EXPA,EXPB,EXPC
[EMPTYBOOM]
Strength=100
Explodes=yes
Ammo=0
Explosion=EXPA,EXPB,EXPC
[SHIP]
Strength=100
Naval=yes
Speed=6
SpeedType=Float
MovementZone=Water
Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}
Weight=4
Explosion=EXPA,EXPB,EXPC
[EQUALSHIP]
Strength=100
Naval=yes
Speed=6
SpeedType=Float
MovementZone=Water
Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}
Weight=3
Explosion=EXPA,EXPB,EXPC
[SKIFF]
Strength=100
Naval=yes
Speed=6
SpeedType=Float
MovementZone=Water
Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}
Weight=1
Explosion=EXPA,EXPB,EXPC
[SUB]
Strength=100
Naval=yes
Speed=6
SpeedType=Float
MovementZone=Water
Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}
Underwater=yes
Weight=4
Explosion=EXPA,EXPB,EXPC
[JET]
Strength=100
Explosion=EXPA,EXPB
DestroyAnim=DESTA
[PLANT]
Strength=100
Explosion=EXPA,EXPB
DestroyAnim=DESTA
[HALL]
Strength=100
DestroyAnim=DESTA
[SHED]
Strength=100
[STATUE]
Strength=100
DestroyAnim=DESTA
[DEPOT]
Strength=100
Cost=800
Crewed=yes
Explosion=EXPA,EXPB
DestroyAnim=DESTA
[KILLWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
Tiberium=yes
ProneDamage=100%
Sparky=no
InfDeath=2
PenetratesBunker=yes
AnimList=XGRYSML1,XGRYSML2,EXPLOSML,XGRYMED1,XGRYMED2,EXPLOMED,EXPLOLRG,TWLT070
";

const ART: &str = "\
[PLANT]
Foundation=2x2
[HALL]
Foundation=1x1
[SHED]
Foundation=1x1
[STATUE]
Foundation=1x1
Palette=lib
[DEPOT]
Foundation=2x2
[EXPA]
End=10
[EXPB]
End=10
[EXPC]
End=10
[DESTA]
End=10
";

fn rules() -> RuleSet {
    rules_from(RULES)
}

fn rules_from(text: &str) -> RuleSet {
    rules_with_art(text, ART)
}

fn rules_with_art(text: &str, art_text: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(text),
        &IniFile::from_str(art_text),
    )
    .expect("death anim rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(art_text));
    for name in ["EXPA", "EXPB", "EXPC", "DESTA"] {
        art.bind_anim_frame_count_for_test(name, 10);
    }
    rules.install_art_fixture(art);
    rules
}

fn sim(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    let owner = sim.test_parts_mut().interner.intern("Americans");
    sim.test_parts_mut()
        .houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, "Americans", rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

/// Every anim in creation order: (type, coordinate, delay, flags, zAdjust).
fn anims(sim: &Simulation) -> Vec<(String, AnimWorldCoord, i32, u32, i32)> {
    sim.test_parts()
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| {
            (
                sim.test_parts()
                    .interner
                    .resolve(anim.type_id())
                    .to_string(),
                anim.world_coord(),
                anim.runtime().delay_remaining,
                anim.draw_flags(),
                anim.z_adjust(),
            )
        })
        .collect()
}

fn pick(rng: &mut SimRng, list: &[&str]) -> String {
    list[(rng.next_u32() % list.len() as u32) as usize].to_string()
}

/// The Aircraft death arm plays one Explosion= anim and no DestroyAnim=.
#[test]
fn a_dying_aircraft_plays_one_explosion_and_no_destroy_anim() {
    let rules = rules();
    let mut sim = sim(3);
    let jet = spawn(&mut sim, &rules, "JET", 12, 12);
    let mut replay = sim.test_parts().scenario_rng.clone();
    let mut recorded = Vec::new();
    sim.death_animations(&rules)
        .aircraft_death_explosion(jet, &mut recorded);
    let explosion = pick(&mut replay, &["EXPA", "EXPB"]);
    let played: Vec<_> = anims(&sim).into_iter().map(|anim| anim.0).collect();
    assert_eq!(played, vec![explosion]);
    assert_eq!(sim.test_parts().scenario_rng.state(), replay.state());
}

fn kill(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    kill_with(sim, rules, id, "KILLWH", RAD_NO_ATTACKER, None);
}

fn kill_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    warhead: &str,
    attacker: u64,
    house: Option<InternedId>,
) {
    let warhead = sim.test_parts_mut().interner.intern(warhead);
    let hit = EntityDamageEvent::direct_receiver(
        id,
        100_000,
        0,
        attacker,
        house,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(
        rules,
        None,
        &[hit],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

/// A 20x20 open map whose cell (12, 12) stands two levels up, on Water or
/// Clear.
fn water_cell_sim(rules: &RuleSet, water: bool) -> Simulation {
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
    use crate::rules::terrain_rules::SpeedCostProfile;

    let open = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    let mut sim = sim(9);
    let cells = (0..20_u16)
        .flat_map(|y| (0..20_u16).map(move |x| (x, y)))
        .map(|(x, y)| {
            let mut cell = test_flat_cell(x, y);
            cell.speed_costs = open;
            cell.base_speed_costs = open;
            if (x, y) == (12, 12) {
                cell.level = 2;
                cell.land_type = if water {
                    LandType::Water.as_index()
                } else {
                    LandType::Clear.as_index()
                };
                cell.base_land_type = cell.land_type;
            }
            cell
        })
        .collect();
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(20, 20, cells));
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 20,
        off_fc: -128,
        off_100: -128,
        off_104: 256,
        off_108: 256,
    }));
    sim.set_playfield_size_height_for_test(Some(20));
    assert!(sim.rebuild_dynamic_navigation(rules));
    sim
}

/// Puts `id` `height` leptons above cell (12, 12)'s two ground levels and,
/// for a bomb, lands it from a DropAsBomb fall (the +8F byte persists).
fn drop_at_height(sim: &mut Simulation, id: u64, bomb: bool, height: i32) {
    let entity = sim.test_parts_mut().substrate.entities.get_mut(id).unwrap();
    // Two ground levels exercise a raw world Z rather than a floor-Z
    // substitute. Native GetHeight still sees the given height.
    entity.position.set_exact_z_leptons_for_test(Some(
        2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS + height,
    ));
    if bomb {
        entity.begin_bomb_fall();
        entity.finish_fall();
        assert!(entity.was_dropped_as_bomb(), "landing retains +8F");
    }
}

/// Rust regression through the production damage receiver. Instruction
/// evidence: Techno702232, Unit737E78 and Infantry5181B5 (retail gamemd).
/// Both water branches retain Location Z and construct Wake before the
/// selected splash, with no selection draws. The low bomb gate alone skips
/// Techno's debris; high bombs and ordinary water deaths still consume it.
#[test]
fn low_dropped_bombs_use_class_water_splashes_without_debris() {
    let text = RULES
        .replace("[General]\n", "[General]\nWake=EXPA\n")
        .replace("1=ENGINEER\n", "1=ENGINEER\n2=ROCKET\n")
        .replace(
            "[PLAIN]\nStrength=100\nExplosion=EXPA,EXPB,EXPC\nDestroyAnim=DESTA",
            "[PLAIN]\nStrength=100\nExplosion=DESTA\nMaxDebris=2\nMinDebris=1\nDebrisAnims=DESTA",
        )
        + "\n[CombatDamage]\nSplashList=EXPC,EXPB\n\
           [ROCKET]\nStrength=100\nJumpJet=yes\nCrashable=yes\nSpeed=4\n\
           Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n";
    let rules = rules_from(&text);
    for (kind, bomb, height, water, splash) in [
        ("PLAIN", true, 10, true, Some(("EXPB", 5))),
        ("PLAIN", true, 0, true, Some(("EXPB", 5))),
        ("PLAIN", false, 0, true, None),
        ("PLAIN", true, 11, true, None),
        ("PLAIN", true, 0, false, None),
        ("E1", true, 10, true, Some(("EXPC", 3))),
        ("E1", true, 0, true, Some(("EXPC", 3))),
        ("ROCKET", true, 0, true, Some(("EXPC", 3))),
        ("ROCKET", true, 10, true, Some(("EXPC", 3))),
        ("SHIP", true, 0, true, None),
    ] {
        let mut sim = water_cell_sim(&rules, water);
        let id = spawn(&mut sim, &rules, kind, 12, 12);
        drop_at_height(&mut sim, id, bomb, height);
        let raw = position_world_coord(
            &sim.test_parts_mut()
                .substrate
                .entities
                .get(id)
                .unwrap()
                .position,
        );
        let before = sim.test_parts().scenario_rng.state();
        kill(&mut sim, &rules, id);
        let played = anims(&sim);
        if let Some((name, lift)) = splash {
            assert_eq!(
                played,
                vec![
                    (
                        "EXPA".to_string(),
                        AnimWorldCoord {
                            x: raw.x,
                            y: raw.y,
                            z: raw.z
                        },
                        0,
                        0x600,
                        0,
                    ),
                    (
                        name.to_string(),
                        AnimWorldCoord {
                            x: raw.x,
                            y: raw.y,
                            z: raw.z + lift
                        },
                        0,
                        0x600,
                        0,
                    ),
                ],
                "{kind} bomb={bomb} height={height} water={water}",
            );
            // Jumpjet Stop_Driver legitimately consumes placement draws
            // before this concrete death arm. Plain foot/vehicle controls
            // isolate the splash selections' absence of RNG draws.
            if kind != "ROCKET" {
                assert_eq!(
                    sim.test_parts().scenario_rng.state(),
                    before,
                    "no selection draw"
                );
            }
            if kind == "ROCKET" && height > 0 {
                let (entity, hot) = sim
                    .test_parts()
                    .substrate
                    .entities
                    .get_with_hot(id)
                    .unwrap();
                let status = hot.status();
                assert!(
                    entity.crash.is_crashing(),
                    "common Crashable tail follows splash"
                );
                assert!(status.is_object_alive());
                assert_eq!(hot.health().current(), 0);
                assert!(!status.is_dying());
                assert!(
                    !sim.test_parts()
                        .substrate
                        .pending_delete
                        .contains_object(&id)
                );
                continue;
            }
            assert!(!sim.test_parts().substrate.entities.is_object_alive(id));
            assert!(
                sim.test_parts()
                    .substrate
                    .pending_delete
                    .contains_object(&id)
            );
        } else if kind == "SHIP" {
            assert!(played.is_empty(), "ship sinking precedes water splash");
            let (ship, ship_hot) = sim
                .test_parts()
                .substrate
                .entities
                .get_with_hot(id)
                .unwrap();
            assert!(ship.sinking().is_active());
            assert_eq!(ship_hot.health().current(), 1);
        } else {
            assert!(
                played.len() >= 2,
                "debris plus ordinary explosion: {played:?}"
            );
            assert!(played.iter().all(|anim| anim.0 == "DESTA"));
            assert_ne!(
                sim.test_parts().scenario_rng.state(),
                before,
                "debris/explosion draw"
            );
        }
    }
}

/// Through the production receiver: an infantryman's InfDeath anim is built
/// inline at its Location with the death producers' `0x600`/0 arguments
/// (InfDeath 3 at `0x00518693`), and only InfDeath 8's `InfantryVirus=`
/// takes an owner (`0x0051887B..0x005188A9`): the killing source's house,
/// else the receiver's house argument.
#[test]
fn infantry_death_anims_are_built_inline_and_the_virus_takes_the_killers_house() {
    let text = RULES
        .replace(
            "[General]\n",
            "[General]\nInfantryExplode=EXPA\nInfantryVirus=EXPB\n",
        )
        .replace("1=Super\n", "1=Super\n2=BLASTWH\n3=VIRUSWH\n")
        + "[BLASTWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nInfDeath=3\n\
[VIRUSWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nInfDeath=8\n";
    let rules = rules_from(&text);
    let owners = |sim: &Simulation| -> Vec<Option<String>> {
        sim.test_parts()
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| {
                anim.owner_house()
                    .map(|house| sim.test_parts().interner.resolve(house).to_string())
            })
            .collect()
    };
    let world = || {
        let mut sim = sim(5);
        let russians = sim.test_parts_mut().interner.intern("Russians");
        sim.test_parts_mut()
            .houses
            .register(HouseState::new(russians, 1, None, false, 0, 10));
        (sim, russians)
    };

    let (mut sim, _) = world();
    let victim = spawn(&mut sim, &rules, "E1", 12, 12);
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(
        &sim.test_parts_mut()
            .substrate
            .entities
            .get(victim)
            .unwrap()
            .position,
    );
    kill_with(&mut sim, &rules, victim, "BLASTWH", RAD_NO_ATTACKER, None);
    let location = AnimWorldCoord { x, y, z: 0 };
    assert_eq!(
        anims(&sim),
        vec![("EXPA".to_string(), location, 0, 0x600, 0)]
    );
    assert_eq!(owners(&sim), vec![None]);

    let (mut sim, _) = world();
    let victim = spawn(&mut sim, &rules, "E1", 12, 12);
    let killer = sim
        .spawn_object_at_height("E1", "Russians", 14, 12, 0, 0, &rules)
        .unwrap();
    kill_with(&mut sim, &rules, victim, "VIRUSWH", killer, None);
    assert_eq!(
        anims(&sim),
        vec![("EXPB".to_string(), location, 0, 0x600, 0)]
    );
    assert_eq!(owners(&sim), vec![Some("Russians".to_string())]);

    let (mut sim, russians) = world();
    let victim = spawn(&mut sim, &rules, "E1", 12, 12);
    kill_with(
        &mut sim,
        &rules,
        victim,
        "VIRUSWH",
        RAD_NO_ATTACKER,
        Some(russians),
    );
    assert_eq!(owners(&sim), vec![Some("Russians".to_string())]);
}

/// `0x00441D2F..0x00441D61`: a custom-palette type (`+0xDF0`) gives its
/// DestroyAnim GetRemapColour's scheme from that palette for its owner; the
/// same anim from an ordinary type gains a house remap only with Ares.
#[test]
fn a_custom_palette_building_gives_its_destroy_anim_the_palette_scheme() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::sim::anim_class::AnimRemap;
    let mut rules = rules();
    let palette_root = TestDirectory::new("destroy-anim-palette");
    std::fs::write(palette_root.path().join("LIBTEM.PAL"), [0u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(palette_root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    let remaps = |kind: &str| {
        let mut sim = sim(5);
        let building = spawn(&mut sim, &rules, kind, 10, 20);
        kill(&mut sim, &rules, building);
        let owner = sim.test_parts_mut().interner.intern("Americans");
        let remaps: Vec<_> = sim
            .test_parts()
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| {
                (
                    sim.test_parts()
                        .interner
                        .resolve(anim.type_id())
                        .to_string(),
                    anim.remap(),
                )
            })
            .collect();
        (remaps, owner, sim.test_parts().interner.get("lib"))
    };
    let (statue, owner, palette) = remaps("STATUE");
    assert_eq!(
        statue,
        [(
            "DESTA".to_string(),
            Some(AnimRemap::ExtraBuildingScheme {
                house: owner,
                palette: palette.unwrap()
            })
        )]
    );
    let (hall, owner, _) = remaps("HALL");
    assert_eq!(
        hall,
        [(
            "DESTA".to_string(),
            rules.ares().then_some(AnimRemap::House(owner))
        )]
    );
}

/// `0x00737DE2..0x00737E5E`: a surface naval unit at least
/// `ShipSinkingWeight=` heavy (default 3.0) dying on a water cell sinks and
/// never reaches `Death_Explosion`: no pick, no anim. On a cell whose LandType
/// is not water, below the weight or `Underwater=`, it explodes.
#[test]
fn a_heavy_ship_dying_on_water_sinks_without_its_explosion() {
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
    use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
    let controls: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/naval_lifetime_controls.json",
    ))
    .unwrap();
    let repeat = &controls["repeat_fatal"];
    let rules = rules();
    let open = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    for (kind, water, sinks) in [
        ("SHIP", true, true),
        ("SHIP", false, false),
        ("SKIFF", true, false),
        ("SUB", true, false),
    ] {
        let mut sim = sim(9);
        let cells = (0..20_u16)
            .flat_map(|y| (0..20_u16).map(move |x| (x, y)))
            .map(|(x, y)| {
                let mut cell = test_flat_cell(x, y);
                cell.speed_costs = open;
                cell.base_speed_costs = open;
                if (x, y) == (12, 12) {
                    cell.land_type = LandType::Water.as_index();
                }
                cell
            })
            .collect();
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(20, 20, cells));
        sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 20,
            off_fc: -128,
            off_100: -128,
            off_104: 256,
            off_108: 256,
        }));
        sim.set_playfield_size_height_for_test(Some(20));
        assert!(sim.rebuild_dynamic_navigation(&rules));
        let ship = spawn(&mut sim, &rules, kind, 12, 12);
        if !water {
            // Only the gate's `+0xEC` read changes; the ship stays placed.
            let cell = sim
                .test_parts_mut()
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(12, 12);
            cell.unwrap().land_type = LandType::Clear.as_index();
        }
        let mut replay = sim.test_parts().scenario_rng.clone();
        kill(&mut sim, &rules, ship);
        let played: Vec<_> = anims(&sim).into_iter().map(|anim| anim.0).collect();
        if sinks {
            assert!(played.is_empty(), "{kind}: {played:?}");
            // Original Unit ReceiveDamage737E33..737E5E restores the ship
            // after the fatal receiver and retains it for Unit AI's sinking
            // suffix.
            let (retained, retained_hot) = sim
                .test_parts()
                .substrate
                .entities
                .get_with_hot(ship)
                .expect("retained hull");
            let retained_status = retained_hot.status();
            assert_eq!(
                retained_hot.health().current(),
                1,
                "a sinking hull retains native Health 1 until its terminal AI visit"
            );
            assert!(retained_status.is_object_alive());
            assert!(!retained_status.in_limbo());
            assert!(sim.in_logic_vector(ship));
            assert!(
                !sim.test_parts()
                    .substrate
                    .pending_delete
                    .contains_object(&ship)
            );
            assert!(
                !retained_status.cell_marked(),
                "native737F7A still unmarks the hull"
            );
            let owner = retained.owner();
            assert_eq!(sim.test_parts().houses[&owner].stats().units_lost(), 1);
            // An area dispatch rejects the now-unmarked hull (489A80).
            // The native repeated-hit packet is a direct Unit737C90 call.
            let before_area = rng_state(
                &sim.test_parts().scenario_rng,
                &sim.test_parts().main_rng,
                &sim.test_parts().mapgen_rng,
            );
            kill(&mut sim, &rules, ship);
            assert_eq!(sim.test_parts().houses[&owner].stats().units_lost(), 1);
            assert_eq!(
                rng_state(
                    &sim.test_parts().scenario_rng,
                    &sim.test_parts().main_rng,
                    &sim.test_parts().mapgen_rng
                ),
                before_area
            );
            assert_eq!(sim.test_parts().scenario_rng.state(), replay.state());

            // Match the native control's complete ambient streams after
            // setup. The physical Super section above is parsed by the same
            // production reader; ignoreDefenses bypasses armor calculation.
            *sim.test_parts_mut().main_rng = SimRng::new(1);
            *sim.test_parts_mut().scenario_rng = SimRng::new(1);
            *sim.test_parts_mut().mapgen_rng = SimRng::new(1);
            replay = sim.test_parts().scenario_rng.clone();
            for (stream, rng) in [
                ("main", sim.test_parts().main_rng.native_state_hex()),
                ("scenario", sim.test_parts().scenario_rng.native_state_hex()),
                ("mapgen", sim.test_parts().mapgen_rng.native_state_hex()),
            ] {
                assert_eq!(rng, repeat["rng_before"][stream].as_str().unwrap());
            }
            let input = &repeat["input"];
            let (retained, retained_hot) = sim
                .test_parts()
                .substrate
                .entities
                .get_with_hot(ship)
                .unwrap();
            assert_eq!(
                i64::from(retained_hot.health().current()),
                input["initial_health"]
            );
            assert_eq!(
                u64::from(retained.sinking().is_active()),
                input["initial_sinking"]
            );
            assert!(input["attacker"].is_null());
            assert!(input["house"].is_null());
            let warhead = sim
                .test_parts_mut()
                .interner
                .intern(repeat["calls"][0]["warhead"].as_str().unwrap());
            let direct_hit = EntityDamageEvent::direct_receiver(
                ship,
                i32::try_from(input["c4_damage"].as_i64().unwrap()).unwrap(),
                i32::try_from(input["distance"].as_i64().unwrap()).unwrap(),
                RAD_NO_ATTACKER,
                None,
                warhead,
                ReceiverCallFlags {
                    ignore_defenses: input["ignore_defenses"].as_bool().unwrap(),
                    arg6: input["arg6"].as_bool().unwrap(),
                },
            );
            sim.commit_direct_damage_receiver(
                &rules,
                None,
                direct_hit,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let (retained, retained_hot) = sim
                .test_parts()
                .substrate
                .entities
                .get_with_hot(ship)
                .unwrap();
            let retained_status = retained_hot.status();
            assert_eq!(i64::from(retained_hot.health().current()), repeat["health"]);
            assert_eq!(
                u64::from(retained_status.is_object_alive()),
                repeat["alive"]
            );
            assert_eq!(u64::from(retained.sinking().is_active()), repeat["sinking"]);
            assert_eq!(
                u64::from(sim.test_parts().houses[&owner].stats().units_lost()),
                repeat["losses"]
            );
            assert!(!retained_status.cell_marked());
            assert!(sim.in_logic_vector(ship));
            for (stream, rng) in [
                ("main", sim.test_parts().main_rng.native_state_hex()),
                ("scenario", sim.test_parts().scenario_rng.native_state_hex()),
                ("mapgen", sim.test_parts().mapgen_rng.native_state_hex()),
            ] {
                assert_eq!(rng, repeat["rng_after"][stream].as_str().unwrap());
            }
            // Terminal UnitAI records a null-source loss before shared
            // UnInit. Its later once-only recorder must not count it twice.
            sim.test_parts_mut()
                .substrate
                .entities
                .get_mut(ship)
                .unwrap()
                .position
                .set_exact_z_leptons_for_test(Some(-400));
            assert!(sim.tick_ship_sinking(
                ship,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default()
            ));
            assert_eq!(sim.test_parts().houses[&owner].stats().units_lost(), 3);
            assert!(
                sim.test_parts()
                    .substrate
                    .pending_delete
                    .contains_object(&ship)
            );
            assert!(sim.entities().contains(ship) && !sim.in_logic_vector(ship));
        } else {
            assert_eq!(
                played,
                vec![pick(&mut replay, &["EXPA", "EXPB", "EXPC"])],
                "{kind} water {water}"
            );
        }
        assert_eq!(
            sim.test_parts().scenario_rng.state(),
            replay.state(),
            "{kind} water {water}"
        );
    }
}

/// Retail Dustbowl runtime against native execution: a power plant killed
/// through the production receiver, with retail rules and art bound, throws
/// its `DebrisAnims=` chunks, rolls for and places its centre mark and plays
/// one `Explosion=` anim per foundation cell as the original does from the
/// same Scenario state (`tools/spatial_oracle/building_death_anims.py`: the
/// ReceiveDamage debris block, then DestructionEffects steps 7 and 8 with
/// CanPlace over the map's own cells and Place's writes; the stream is
/// reseeded at the kill so the scenario's earlier draws cannot move the
/// comparison). At the fixture's plant the origin cells carry ore, which
/// CanPlace's overlay check (`0x006B6002`) rejects for every candidate, so
/// no mark lands; on the clean ground at (73, 116) the placer picks among the
/// 1x1, 2x1 and 1x2 types (no 2x2 fits: (74, 117) is not Morphable), and at
/// (81, 123) among the preferred 2x2 types; the mark's type, cells and
/// SmudgeData are compared. An art-less `gtpowexp` pick constructs an End=0
/// anim as native does. An independently placed MCV then
/// plays one of its own `Explosion=` anims and throws `MetallicDebris=`
/// chunks, all with `0x600`/0. Ignored: needs the retail install (`RA2_DIR`
/// or `VERA.INI`).
#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or VERA.INI)"]
fn retail_dustbowl_death_anims_use_the_types_lists() {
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
    let golden: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/building_death_anims.json",
    ))
    .unwrap();
    let rows = golden["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 30);
    let map_spec = &golden["map"];
    let tile_lookup = crate::sim::smudge_grid::oracle_fixture::tile_lookup(map_spec);
    let smudge_names: Vec<&str> = golden["smudge_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|def| def["name"].as_str().unwrap())
        .collect();
    let ints = |value: &serde_json::Value| -> Vec<i64> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect()
    };
    for row in rows {
        let input = &row["input"];
        let mut scenario = crate::headless_scenario::load(&dir, "Dustbowl.mmx", 0x00C0_FFEE)
            .expect("Dustbowl loads");
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scenario.runtime;
        let rules = &resources.rules;
        let owner = sim.test_parts_mut().interner.intern("Americans");
        sim.test_parts_mut()
            .houses
            .get_or_register_for_test(owner, || HouseState::new(owner, 0, None, false, 10_000, 10));
        let location_input = ints(&input["location"]);
        let (cell_x, cell_y) = (
            (location_input[0] / 256) as u16,
            (location_input[1] / 256) as u16,
        );
        let map_cell = |x: u16, y: u16| {
            map_spec["cells"].as_array().unwrap().iter().find(|cell| {
                cell["x"].as_u64() == Some(u64::from(x)) && cell["y"].as_u64() == Some(u64::from(y))
            })
        };
        let ore = map_cell(cell_x, cell_y).unwrap()["overlay"].is_i64();
        // The native corpus fixes this location and the footprint's terrain.
        // Keep the independent MCV smoke check from choosing the plant's site.
        for (x, y) in (cell_y..cell_y + 2).flat_map(|y| (cell_x..cell_x + 2).map(move |x| (x, y))) {
            assert!(
                cell_objects(
                    &sim.test_parts().substrate.occupancy,
                    &sim.test_parts().terrain_objects,
                    (x, y),
                    crate::sim::movement::locomotor::MovementLayer::Ground
                )
                .next()
                .is_none(),
                "the native prior has no object in the plant's footprint"
            );
        }
        // Every native row supplies an already-placed Building and Location,
        // including the clean cells; no row executes construction admission.
        // Use the shared preplaced A8E7AC scope (Cell47C632 and Object Reveal)
        // for that prior without changing terrain or clearing its overlays.
        let plant = sim
            .with_object_placement_scope(|sim| {
                sim.spawn_object_with_overlay_registry(
                    "GAPOWR",
                    "Americans",
                    cell_x,
                    cell_y,
                    0,
                    rules,
                    resources.rules.overlay_registry(),
                )
            })
            .unwrap_or_else(|| {
                panic!("preplaced native corpus power plant at ({cell_x}, {cell_y})")
            });
        let mcv = if ore {
            Some(
                (40..100_u16)
                    .flat_map(|y| (40..100_u16).map(move |x| (x, y)))
                    .find_map(|(x, y)| {
                        let grid = sim.path_grid()?;
                        let terrain = sim.test_parts().map.resolved_terrain.as_ref()?;
                        let level = terrain.cell(x.checked_sub(3)?, y)?.level;
                        let (x0, y0) = (x.checked_sub(4)?, y.checked_sub(1)?);
                        let open = (x0..=x + 1).all(|cx| {
                            (y0..=y + 2).all(|cy| {
                                terrain.cell(cx, cy).is_some_and(|cell| cell.level == level)
                                    && grid.cell(cx, cy).is_some_and(|cell| cell.ground_walkable)
                            })
                        });
                        if !open {
                            return None;
                        }
                        sim.spawn_object("AMCV", "Americans", x, y, 0, rules)
                    })
                    .expect("an independent clear MCV cell"),
            )
        } else {
            None
        };
        sim.resolve_type_handles(rules);

        // The native row's inputs are this plant's: its retail lists, its
        // Location, and the cells its CanPlace reads.
        let gapowr = rules.object("GAPOWR").unwrap();
        let names = |value: &serde_json::Value| -> Vec<String> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(gapowr.explosion_anims, names(&input["explosion"]));
        assert_eq!(gapowr.debris_anims, names(&input["debris_anims"]));
        assert!(gapowr.debris_types.is_empty());
        assert_eq!(
            [gapowr.max_debris, gapowr.min_debris],
            [&input["max_debris"], &input["min_debris"]].map(|v| v.as_i64().unwrap() as i32)
        );
        assert_eq!(gapowr.foundation.dimensions(), (2, 2));
        let flagged = |burn: bool, crater: bool, w: i32, h: i32| {
            (burn || crater).then_some((burn, crater, w, h))
        };
        assert_eq!(
            rules
                .smudge_types
                .iter_with_id()
                .filter_map(|(_, def)| {
                    flagged(def.burn, def.crater, def.width, def.height)
                        .map(|flags| (def.name.clone(), flags))
                })
                .collect::<Vec<_>>(),
            golden["smudge_types"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|def| {
                    let field = |key: &str| def[key].as_u64().unwrap();
                    flagged(
                        field("burn") == 1,
                        field("crater") == 1,
                        field("width") as i32,
                        field("height") as i32,
                    )
                    .map(|flags| (def["name"].as_str().unwrap().to_string(), flags))
                })
                .collect::<Vec<_>>()
        );
        let entity = sim.test_parts().substrate.entities.get(plant).unwrap();
        let (rx, ry) = (entity.position.rx(), entity.position.ry());
        let location = position_world_coord(&entity.position);
        assert_eq!(
            vec![location.x, location.y, location.z]
                .into_iter()
                .map(i64::from)
                .collect::<Vec<_>>(),
            ints(&input["location"])
        );
        assert_eq!(
            map_size_diamond(sim.playfield_bounds(), sim.playfield_size_height())
                .map(|(w, h)| vec![i64::from(w), i64::from(h)]),
            Some(ints(&map_spec["size"]))
        );
        let terrain = sim.test_parts().map.resolved_terrain.as_ref().unwrap();
        let overlay = sim.test_parts().map.overlay_grid.as_ref().unwrap();
        let smudges = sim.test_parts().map.smudge_grid.as_ref().unwrap();
        for (x, y) in (ry..ry + 2).flat_map(|y| (rx..rx + 2).map(move |x| (x, y))) {
            let spec = map_cell(x, y).expect("the native table holds every footprint cell");
            let field = |key: &str| spec[key].as_i64();
            let cell = terrain.cell(x, y).unwrap();
            assert_eq!(Some(i64::from(cell.final_tile_index)), field("tile"));
            assert_eq!(i64::from(cell.slope_type), field("slope").unwrap_or(0));
            assert_eq!(
                cell.accepts_smudge,
                crate::map::resolved_terrain::current_tile_permissions(
                    &tile_lookup,
                    cell.final_tile_index
                )
                .0
            );
            let slot = overlay.cell(x, y);
            assert_eq!(slot.overlay_id.map(i64::from), field("overlay"));
            if slot.overlay_id.is_some() {
                assert_eq!(Some(i64::from(slot.overlay_data)), field("overlay_data"));
            }
            assert!(smudges.cell(x, y).type_id.is_none() && field("smudge").is_none());
        }
        let marks_before = smudges.clone();
        *sim.test_parts_mut().scenario_rng = SimRng::new(input["seed"].as_u64().unwrap());
        assert_eq!(
            sim.test_parts().scenario_rng.native_state_hex(),
            row["rng_before"].as_str().unwrap()
        );

        let warhead = sim.test_parts_mut().interner.intern("Super");
        let kill = |sim: &mut Simulation, id: u64| {
            let before: Vec<_> = sim
                .test_parts()
                .substrate
                .anims
                .iter()
                .map(|(id, _)| *id)
                .collect();
            let hit = EntityDamageEvent::direct_receiver(
                id,
                100_000,
                0,
                RAD_NO_ATTACKER,
                None,
                warhead,
                ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            );
            sim.commit_noncombat_aoe_hits(
                rules,
                Some(resources.rules.overlay_registry()),
                &[hit],
                &mut crate::sim::world::FrameEffects::default(),
            );
            // (type, coordinate, delay, flags, zAdjust, launch bits), in
            // construction order.
            sim.test_parts()
                .substrate
                .anims
                .iter()
                .filter(|(id, _)| !before.contains(id))
                .map(|(_, anim)| {
                    (
                        sim.test_parts()
                            .interner
                            .resolve(anim.type_id())
                            .to_string(),
                        [
                            anim.world_coord().x,
                            anim.world_coord().y,
                            anim.world_coord().z,
                        ]
                        .map(i64::from)
                        .to_vec(),
                        anim.runtime().delay_remaining,
                        anim.draw_flags(),
                        anim.z_adjust(),
                        anim.bounce().as_ref().map(|body| {
                            (
                                body.position().map(|v| i64::from(v.bits())).to_vec(),
                                body.velocity().map(|v| i64::from(v.bits())).to_vec(),
                            )
                        }),
                    )
                })
                .collect::<Vec<_>>()
        };
        let seed = input["seed"].as_u64().unwrap();
        let (debris, explosions): (Vec<_>, Vec<_>) = kill(sim, plant)
            .into_iter()
            .partition(|anim| anim.5.is_some());

        let native_debris = row["debris"].as_array().unwrap();
        assert_eq!(debris.len(), native_debris.len(), "seed {seed:#x}");
        for (anim, native) in debris.iter().zip(native_debris) {
            let ctor = &native["ctor"];
            assert_eq!(anim.0, ctor["type"].as_str().unwrap(), "seed {seed:#x}");
            assert_eq!(anim.1, ints(&ctor["coord"]), "seed {seed:#x}");
            assert_eq!(
                (anim.2, anim.3, anim.4),
                (
                    ctor["delay"].as_u64().unwrap() as i32,
                    ctor["flags"].as_u64().unwrap() as u32,
                    0
                ),
                "seed {seed:#x}"
            );
            let (position, velocity) = anim.5.clone().unwrap();
            assert_eq!(
                position,
                ints(&native["bounce"]["position_bits"]),
                "seed {seed:#x}"
            );
            assert_eq!(
                velocity,
                ints(&native["bounce"]["velocity_bits"]),
                "seed {seed:#x}"
            );
        }

        // The mark's footprint from the Location cell, the plant's origin:
        // Place's (cell, type, SmudgeData) writes in its y-outer order.
        let events = row["events"].as_array().unwrap();
        let native_marks: Vec<_> = row["marked"]
            .as_array()
            .unwrap()
            .iter()
            .map(|mark| {
                assert_eq!(mark["dummy"], false);
                let cell = ints(&mark["cell"]);
                (
                    (cell[1] as u16, cell[0] as u16),
                    smudge_names[mark["type"].as_u64().unwrap() as usize].to_string(),
                    mark["data"].as_u64().unwrap() as u8,
                )
            })
            .collect();
        let mut marks: Vec<_> = sim
            .test_parts()
            .map
            .smudge_grid
            .as_ref()
            .unwrap()
            .iter_occupied()
            .filter(|&(x, y, cell)| marks_before.cell(x, y) != cell)
            .map(|(x, y, cell)| {
                let def = rules.smudge_types.get(cell.type_id.unwrap()).unwrap();
                ((y, x), def.name.clone(), cell.frame_offset)
            })
            .collect();
        marks.sort();
        assert_eq!(marks, native_marks, "seed {seed:#x}");
        assert_eq!(native_marks.is_empty(), ore);

        let native_explosions: Vec<_> = events
            .iter()
            .filter(|event| event["call"] == "anim_ctor")
            .skip(native_debris.len())
            .map(|event| {
                (
                    event["type"].as_str().unwrap().to_string(),
                    ints(&event["coord"]),
                    event["delay"].as_u64().unwrap() as i32,
                    event["flags"].as_u64().unwrap() as u32,
                )
            })
            .collect();
        assert_eq!(
            explosions
                .iter()
                .map(|anim| (anim.0.clone(), anim.1.clone(), anim.2, anim.3))
                .collect::<Vec<_>>(),
            native_explosions,
            "seed {seed:#x}"
        );
        assert!(explosions.iter().all(|anim| anim.4 == 0));

        let Some(mcv) = mcv else {
            continue;
        };
        // ReadGeneral's 128-byte buffer leaves a literal final type D in
        // retail MetallicDebris. It is unread/non-Bouncer but still debris;
        // the selected type list, not presence of a Bounce body, classifies it.
        let (mcv_debris, mcv_explosions): (Vec<_>, Vec<_>) =
            kill(sim, mcv).into_iter().partition(|anim| {
                rules
                    .general
                    .metallic_debris
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&anim.0))
            });
        let amcv = rules.object("AMCV").unwrap();
        assert!(
            matches!(mcv_explosions.as_slice(), [(name, _, 0, 0x600, 0, None)]
                if amcv.explosion_anims.iter().any(|entry| entry.eq_ignore_ascii_case(name))),
            "{mcv_explosions:?}"
        );
        assert!(mcv_debris.len() < amcv.max_debris as usize);
        assert!(mcv_debris.iter().all(|anim| {
            rules
                .general
                .metallic_debris
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&anim.0))
                && (anim.2, anim.3, anim.4) == (0, 0x600, 0)
        }));
    }
}

/// A retained request with no loaded group keeps the original null remap;
/// Ares441D25->441D37 instead assigns the ordinary house conversion.
#[test]
fn palette_binding_missing_file_keeps_destroy_anim_unremapped() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let art = IniFile::from_str(ART);
    let mut layers = RulesLayerStack::new(IniFile::from_str(RULES));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[STATUE]\nImage=EMPTY\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("DESTA", 10);
    rules.install_art_data(registry);
    let root = TestDirectory::new("destroy-anim-missing-palette");
    let assets = AssetManager::from_loose_root_for_test(root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    assert_eq!(
        rules.object("STATUE").unwrap().custom_palette_name(),
        Some("lib")
    );
    let mut sim = sim(5);
    let building = spawn(&mut sim, &rules, "STATUE", 10, 20);
    kill(&mut sim, &rules, building);
    let remaps: Vec<_> = sim
        .test_parts()
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| {
            (
                sim.test_parts().interner.resolve(anim.type_id()),
                anim.remap(),
            )
        })
        .collect();
    let owner = sim.test_parts().interner.get("Americans").unwrap();
    assert_eq!(
        remaps,
        [(
            "DESTA",
            rules
                .ares()
                .then_some(crate::sim::anim_class::AnimRemap::House(owner))
        )]
    );
}

/// Legal original one-successful-group case: A's failed request is retained
/// through an empty later ART read, while B's valid group must still bind.
/// A must neither shadow B's body/MAKE palette nor inherit B's DestroyAnim
/// scheme (717820 null-store,626F47..626F62 loaded-group count,441D25).
#[test]
fn palette_binding_failed_request_does_not_shadow_or_inherit_loaded_group() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::sim::anim_class::AnimRemap;
    let root_rules = RULES.replace(
        "[HALL]\nStrength=100\nDestroyAnim=DESTA",
        "[HALL]\nStrength=100\nDestroyAnim=DESTA\nImage=MISS",
    );
    let art = IniFile::from_str(&format!("{ART}\n[MISS]\nPalette=missing\n[EMPTY]\n"));
    let mut layers = RulesLayerStack::new(IniFile::from_str(&root_rules));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[HALL]\nImage=EMPTY\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("DESTA", 10);
    rules.install_art_data(registry);
    let root = TestDirectory::new("retained-missing-plus-valid-palette");
    std::fs::write(root.path().join("LIBTEM.PAL"), [0u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(root.path());
    assert_eq!(rules.object("HALL").unwrap().image, "EMPTY");
    assert_eq!(
        rules.object("HALL").unwrap().custom_palette_name(),
        Some("missing")
    );
    assert_eq!(
        rules.object("STATUE").unwrap().custom_palette_name(),
        Some("lib")
    );
    // The public body/MAKE resolver skips A's missing file and names B's
    // actual group, instead of a first-request marker shared by every type.
    let (name, _palette) = rules
        .load_extra_building_palette(&assets, "tem", None)
        .unwrap();
    assert_eq!(name, "lib");
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    for (kind, loaded) in [("HALL", false), ("STATUE", true)] {
        assert_eq!(
            rules
                .loaded_custom_palette_name(rules.object(kind).unwrap())
                .is_some(),
            loaded
        );
        let mut sim = sim(5);
        let owner = sim.test_parts_mut().interner.intern("Americans");
        let building = spawn(&mut sim, &rules, kind, 10, 20);
        kill(&mut sim, &rules, building);
        let remaps: Vec<_> = sim
            .test_parts()
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| {
                (
                    sim.test_parts().interner.resolve(anim.type_id()),
                    anim.remap(),
                )
            })
            .collect();
        assert_eq!(
            remaps,
            [(
                "DESTA",
                if loaded {
                    Some(AnimRemap::ExtraBuildingScheme {
                        house: owner,
                        palette: sim.test_parts().interner.get("lib").unwrap(),
                    })
                } else {
                    rules.ares().then_some(AnimRemap::House(owner))
                }
            )],
            "{kind}"
        );
    }
}

/// Ares441D25->441D37 assigns GetRemapColour for every DestroyAnim. Two
/// successful groups must remain distinct after their donor buildings leave
/// the world, including a TerrainPalette donor whose body uses the ISO palette.
#[test]
fn destroy_anim_retains_each_loaded_palette_and_house_fallback_after_save() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::rules::art_data::ArtRegistry;
    use crate::sim::anim_class::AnimRemap;
    let mut ini = IniFile::from_str(RULES);
    ini.merge(&IniFile::from_str(
        "[BuildingTypes]\n5=NORMAL\n[HALL]\nImage=FIRST\n\
         [SHED]\nImage=MISSING\nDestroyAnim=DESTA\n\
         [NORMAL]\nStrength=100\nDestroyAnim=DESTA\n",
    ));
    let art = IniFile::from_str(&format!(
        "{ART}\n[FIRST]\nPalette=first\nTerrainPalette=yes\nFoundation=1x1\n\
         [MISSING]\nPalette=absent\nFoundation=1x1\n[NORMAL]\nFoundation=1x1\n"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut registry = ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("DESTA", 10);
    rules.install_art_data(registry);
    let root = TestDirectory::new("destroy-anim-per-type-palettes");
    std::fs::write(root.path().join("FIRSTTEM.PAL"), [1u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    let one_group_hash = rules.simulation_config_hash();
    std::fs::write(root.path().join("LIBTEM.PAL"), [2u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    assert_eq!(
        one_group_hash != rules.simulation_config_hash(),
        rules.ares()
    );
    assert!(rules.art().get("FIRST").unwrap().terrain_palette);

    let mut sim = sim(5);
    let owner = sim.test_parts().interner.get("Americans").unwrap();
    // The shared interner preserves first spelling; palette lookup is still
    // case-insensitive after this identity is frozen and later rendered.
    let first = sim.test_parts_mut().interner.intern("FIRST");
    let lib = sim.test_parts_mut().interner.intern("lib");
    let fallback = rules.ares().then_some(AnimRemap::House(owner));
    let expected = [
        Some(AnimRemap::ExtraBuildingScheme {
            house: owner,
            palette: first,
        }),
        if rules.ares() {
            Some(AnimRemap::ExtraBuildingScheme {
                house: owner,
                palette: lib,
            })
        } else {
            None
        },
        fallback,
        fallback,
    ];
    for (index, kind) in ["HALL", "STATUE", "SHED", "NORMAL"].into_iter().enumerate() {
        let building = spawn(&mut sim, &rules, kind, 10 + index as u16 * 3, 20);
        kill(&mut sim, &rules, building);
        sim.flush_pending_delete();
        assert!(
            sim.entities().get(building).is_none(),
            "donor {kind} retired"
        );
    }
    let remaps: Vec<_> = sim.anims().map(|(_, anim)| anim.remap()).collect();
    assert_eq!(remaps, expected);
    let bytes = crate::util::save_codec::serialize(&sim).unwrap();
    let restored: Simulation = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        restored
            .anims()
            .map(|(_, anim)| anim.remap())
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(restored.test_parts().interner.resolve(first), "FIRST");
    assert_eq!(restored.test_parts().interner.resolve(lib), "lib");
    let id = *sim.anims().next().unwrap().0;
    let before = sim.state_hash();
    sim.test_parts_mut().substrate.anims.set_anim_remap(
        id,
        AnimRemap::ExtraBuildingScheme {
            house: owner,
            palette: lib,
        },
    );
    assert_ne!(
        sim.state_hash(),
        before,
        "the frozen palette enters simulation hashing"
    );
}

const PICK_TYPES: &str = "\
[ONE]
Strength=100
DestroyAnim=DESTA
DestroyAnim.Random=no
[ODD]
Strength=100
DestroyAnim=D0,D1,D2,D3,D4,D5,D6,D7,D8
DestroyAnim.Random=no
[EVEN]
Strength=100
DestroyAnim=E0,E1,E2,E3,E4,E5,E6,E7
DestroyAnim.Random=no
[RANDOM]
Strength=100
DestroyAnim=R0,R1,R2,R3,R4,R5,R6,R7
DestroyAnim.Random=yes
[TURRET]
Strength=100
Turret=yes
DestroyAnim=DESTA
DestroyAnim.Random=no
[GLOBAL]
Strength=100
DestroyAnim=E0,E1,E2,E3,E4,E5,E6,E7
[MAKEINF]
Strength=100
DestroyAnim=M0
";

const PICK_ART: &str = "\
[D0]
End=10
[D1]
End=10
[D2]
End=10
[D3]
End=10
[D4]
End=10
[D5]
End=10
[D6]
End=10
[D7]
End=10
[D8]
End=10
[E0]
End=10
[E1]
End=10
[E2]
End=10
[E3]
End=10
CreateUnit=PLAIN
CreateUnit.InheritFacings=yes
[E4]
End=10
[E5]
End=10
[E6]
End=10
[E7]
End=10
[R0]
End=10
[R1]
End=10
[R2]
End=10
[R3]
End=10
[R4]
End=10
[R5]
End=10
[R6]
End=10
[R7]
End=10
[M0]
End=10
MakeInfantry=0
MakeInfantryOwner=Random
";

/// `RULES` plus the pick fixtures, so the stock `DestroyAnim` path can be
/// compared with the Phobos one on the same retail-shaped `PLAIN` section.
fn pick_text(global_random: Option<bool>, types: &str) -> String {
    let mut text = RULES.replace(
        "7=SUB\n",
        "7=SUB\n8=ONE\n9=ODD\n10=EVEN\n11=RANDOM\n12=TURRET\n13=GLOBAL\n14=MAKEINF\n",
    );
    if let Some(random) = global_random {
        text = text.replace(
            "[General]\n",
            &format!(
                "[General]\nDestroyAnim.Random={}\n",
                if random { "yes" } else { "no" }
            ),
        );
    }
    text + types + "\n[STOCKONE]\nStrength=100\nDestroyAnim=DESTA\n"
}

fn pick_rules(text: &str) -> RuleSet {
    let art_text = format!(
        "{}\n{PICK_ART}\n",
        ART.replace(
            "[DESTA]\nEnd=10",
            "[DESTA]\nEnd=10\nCreateUnit=PLAIN\nCreateUnit.InheritTurretFacings=yes"
        )
    );
    let art_ini = IniFile::from_str(&art_text);
    let animations: String = art_ini
        .section_names()
        .iter()
        .filter(|name| !matches!(**name, "PLANT" | "HALL" | "SHED" | "STATUE" | "DEPOT"))
        .enumerate()
        .map(|(index, name)| format!("{index}={name}\n"))
        .collect();
    let rules_ini = IniFile::from_str(&format!("{text}\n[Animations]\n{animations}"));
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &IniFile::from_str(&art_text))
            .expect("destroy-anim pick rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(&art_text));
    for name in [
        "DESTA", "D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "E0", "E1", "E2", "E3",
        "E4", "E5", "E6", "E7", "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "M0",
    ] {
        art.bind_anim_frame_count_for_test(name, 10);
    }
    rules.install_art_fixture(art);
    rules
}

fn kill_destroy_anim(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let warhead = sim.test_parts_mut().interner.intern("KILLWH");
    let hit = EntityDamageEvent::direct_receiver(
        id,
        100_000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(
        rules,
        None,
        &[hit],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

/// Runs the production damage receiver through Unit death and answers the one
/// DestroyAnim it created, the Scenario RNG clone taken before the pick, and
/// the state after.
fn play_destroy(
    rules: &RuleSet,
    kind: &str,
    raw_facing: u16,
) -> (u64, InternedId, String, SimRng, String) {
    let mut sim = sim(7);
    let id = spawn(&mut sim, rules, kind, 12, 12);
    let owner = sim.test_parts().houses.order()[0];
    {
        *sim.test_parts_mut()
            .substrate
            .entities
            .body_facing_mut_for_test(id)
            .unwrap() = FacingClass::new(raw_facing, 0);
        let entity = sim.test_parts_mut().substrate.entities.get_mut(id).unwrap();
        entity.barrel_facing = Some(FacingClass::new(raw_facing, 0));
    }
    let before_rng = sim.test_parts().scenario_rng.clone();
    kill_destroy_anim(&mut sim, rules, id);
    let played = anims(&sim);
    assert_eq!(played.len(), 1, "{kind} plays one DestroyAnim");
    (
        id,
        owner,
        played[0].0.clone(),
        before_rng,
        sim.test_parts().scenario_rng.native_state_hex(),
    )
}

/// Phobos `ProcessDestroyAnims` (`Ext/AnimType/Body.cpp:15-43`) and the
/// `UnitClass_Destroy_DestroyAnim` hook (`0x738807`): random off selects by
/// the unit's body DirType; a short list stays at index 0; random on takes
/// `RandomRanged(0, count - 1)`, and a one-entry list takes no draw.
#[test]
fn phobos_destroy_anim_pick_uses_facing_and_consumes_only_the_documented_draws() {
    let rules = pick_rules(&pick_text(Some(false), PICK_TYPES));
    assert!(rules.phobos(), "a Phobos key turns the extension on");
    let even = rules.object("EVEN").expect("EVEN type");
    assert_eq!(even.phobos_destroy_anim_random, Some(false));
    assert_eq!(
        rules.object("GLOBAL").unwrap().phobos_destroy_anim_random,
        None,
        "an absent per-type key follows [General]"
    );
    assert!(!rules.phobos_globals.destroy_anim_random);

    for (kind, raw, expected) in [
        ("ODD", 0x0000, "D8"),
        ("ODD", 0xffff, "D8"),
        ("EVEN", 0x0000, "E0"),
        ("EVEN", 0x2480, "E0"),
        ("EVEN", 0x8000, "E3"),
        ("EVEN", 0xff80, "E6"),
        ("ONE", 0xffff, "DESTA"),
        ("TURRET", 0x1234, "DESTA"),
        ("GLOBAL", 0x8000, "E3"),
    ] {
        let (_, _, played, before, after) = play_destroy(&rules, kind, raw);
        assert_eq!(played, expected, "{kind} at {raw:#06x}");
        assert_eq!(
            before.native_state_hex(),
            after,
            "{kind} non-random pick takes no draw"
        );
    }

    let rules = pick_rules(&pick_text(Some(true), PICK_TYPES));
    assert!(rules.phobos());
    assert!(rules.phobos_globals.destroy_anim_random);
    assert_eq!(
        rules.object("ONE").unwrap().phobos_destroy_anim_random,
        Some(false)
    );
    let (_, _, one, before, after) = play_destroy(&rules, "ONE", 0xffff);
    assert_eq!(one, "DESTA");
    assert_eq!(
        before.native_state_hex(),
        after,
        "the per-type no override suppresses the draw"
    );

    let (_, _, picked, mut expected_rng, after) = play_destroy(&rules, "RANDOM", 0x0000);
    let index = expected_rng.next_range_i32_inclusive(0, 7);
    assert_eq!(picked, format!("R{index}"), "one RandomRanged draw");
    assert_eq!(after, expected_rng.native_state_hex());

    let (_, _, picked, mut expected_rng, after) = play_destroy(&rules, "GLOBAL", 0x0000);
    let index = expected_rng.next_range_i32_inclusive(0, 7);
    assert_eq!(
        picked,
        format!("E{index}"),
        "a type without the key follows [General]"
    );
    assert_eq!(after, expected_rng.native_state_hex());
}

/// Phobos `ProcessDestroyAnims` stores the victim owner, the dead unit as
/// invoker, `FromDeathUnit` and the inherited body/turret facings
/// (`Ext/AnimType/Body.cpp:52-70`); the stock producer stores none of them.
#[test]
fn phobos_destroy_anim_stores_owner_invoker_and_death_facings() {
    let rules = pick_rules(&pick_text(Some(false), PICK_TYPES));
    let mut sim = sim(7);
    let id = spawn(&mut sim, &rules, "EVEN", 12, 12);
    let owner = sim.test_parts().houses.order()[0];
    {
        *sim.test_parts_mut()
            .substrate
            .entities
            .body_facing_mut_for_test(id)
            .unwrap() = FacingClass::new(0x8000, 0);
        let entity = sim.test_parts_mut().substrate.entities.get_mut(id).unwrap();
        entity.barrel_facing = Some(FacingClass::new(0x8000, 0));
    }
    kill_destroy_anim(&mut sim, &rules, id);
    let anim = sim
        .test_parts()
        .substrate
        .anims
        .iter()
        .last()
        .map(|(_, anim)| anim)
        .expect("one DestroyAnim");
    assert_eq!(anim.owner_house(), Some(owner));
    assert_eq!(anim.invoker(), Some(id));
    assert_eq!(anim.invoker_house(), Some(owner));
    assert!(anim.from_death_unit());
    assert_eq!(anim.death_unit_facing(), Some(0x80));
    assert!(!anim.death_unit_has_turret());
    assert_eq!(anim.death_unit_turret_facing(), None);
}

/// Phobos `ProcessDestroyAnims(pThis, pKiller)` passes the killing House as
/// `SetAnimOwnerHouseKind`'s `pInvoker`: `CreateUnit.Owner=Killer` and
/// `Invoker` resolve that House, while the anim keeps the destroyed unit as
/// its stored invoker and the victim owner as its stored invoker house.
#[test]
fn phobos_destroy_anim_owner_killer_and_invoker_use_the_killing_house() {
    for selector in ["Killer", "Invoker"] {
        let art_text = ART
            .replace(
                "[DESTA]\nEnd=10",
                "[DESTA]\nEnd=10\nCreateUnit=PLAIN\nCreateUnit.InheritTurretFacings=yes",
            )
            .replace(
                "CreateUnit=PLAIN",
                &format!("CreateUnit=PLAIN\nCreateUnit.Owner={selector}"),
            );
        let rules = rules_with_art(
            &format!("{RULES}\n[Animations]\n0=EXPA\n1=EXPB\n2=EXPC\n3=DESTA\n"),
            &art_text,
        );
        let config = rules
            .art()
            .anim_runtime_config("DESTA")
            .expect("DESTA animation runtime config");
        assert!(
            config.phobos_create_unit.is_some(),
            "the test ART configures CreateUnit"
        );
        let mut sim = sim(7);
        let americans = sim.test_parts().houses.order()[0];
        let russians = sim.test_parts_mut().interner.intern("Russians");
        sim.test_parts_mut()
            .houses
            .register(HouseState::new(russians, 1, None, false, 0, 10));
        let victim = spawn(&mut sim, &rules, "PLAIN", 12, 12);
        let killer = sim
            .spawn_object_at_height("PLAIN", "Russians", 14, 12, 0, 0, &rules)
            .expect("killer entity");
        assert_eq!(
            sim.test_parts()
                .substrate
                .entities
                .get(killer)
                .map(crate::sim::game_entity::GameEntity::owner),
            Some(russians),
            "the attacker belongs to the second House"
        );
        kill_with(&mut sim, &rules, victim, "KILLWH", killer, Some(russians));
        let anim = sim
            .test_parts()
            .substrate
            .anims
            .iter()
            .last()
            .map(|(_, anim)| anim)
            .expect("one DestroyAnim");
        assert_eq!(
            anim.owner_house(),
            Some(russians),
            "{selector} selects the killing House"
        );
        assert_eq!(
            anim.invoker(),
            Some(victim),
            "the stored invoker stays the destroyed unit"
        );
        assert_eq!(
            anim.invoker_house(),
            Some(americans),
            "the stored invoker House stays the victim's"
        );
    }
}

/// `SetAnimOwnerHouseKind` (`Ext/Anim/Body.cpp:112-126`) also honors a
/// `MakeInfantry=` type's `MakeInfantryOwner` and marks the anim remappable;
/// a `CreateUnit.Owner` would override it.
#[test]
fn phobos_destroy_anim_make_infantry_owner_uses_its_selector() {
    let rules = pick_rules(&pick_text(Some(false), PICK_TYPES));
    let mut sim = sim(7);
    let m0 = sim.test_parts_mut().interner.intern("M0");
    let anim_type = sim
        .test_parts()
        .interner
        .anim_type_config(m0, &rules)
        .expect("M0 anim runtime config");
    assert_eq!(anim_type.make_infantry, 0);
    assert_eq!(
        anim_type.phobos_make_infantry_owner,
        crate::rules::ares_warhead::HouseSelector::Random
    );
    let id = spawn(&mut sim, &rules, "MAKEINF", 12, 12);
    kill_destroy_anim(&mut sim, &rules, id);
    let anim = sim
        .test_parts()
        .substrate
        .anims
        .iter()
        .last()
        .map(|(_, anim)| anim)
        .expect("one DestroyAnim");
    assert_eq!(
        sim.test_parts().interner.resolve(anim.type_id()),
        "M0",
        "the MAKEINF type plays M0"
    );
    assert!(anim.from_death_unit());
    let owner = anim.owner_house();
    assert!(owner.is_some());
    assert!(
        matches!(
            anim.remap(),
            Some(crate::sim::anim_class::AnimRemap::House(remap_owner)) if Some(remap_owner) == owner
        ),
        "MakeInfantryOwner marks the anim remappable"
    );
}

/// `Turret=yes` makes `ProcessDestroyAnims` store
/// `DeathUnitHasTurret` and the secondary facing.
#[test]
fn phobos_destroy_anim_stores_the_turret_facing_only_with_a_turret() {
    let rules = pick_rules(&pick_text(Some(false), PICK_TYPES));
    let mut sim = sim(7);
    let id = spawn(&mut sim, &rules, "TURRET", 12, 12);
    let owner = sim.test_parts().houses.order()[0];
    {
        *sim.test_parts_mut()
            .substrate
            .entities
            .body_facing_mut_for_test(id)
            .unwrap() = FacingClass::new(0x1234, 0);
        let entity = sim.test_parts_mut().substrate.entities.get_mut(id).unwrap();
        entity.barrel_facing = Some(FacingClass::new(0x1234, 0));
    }
    kill_destroy_anim(&mut sim, &rules, id);
    let anim = sim
        .test_parts()
        .substrate
        .anims
        .iter()
        .last()
        .map(|(_, anim)| anim)
        .expect("one DestroyAnim");
    assert_eq!(anim.owner_house(), Some(owner));
    assert!(anim.death_unit_has_turret());
    assert_eq!(
        anim.death_unit_turret_facing(),
        Some(0x1234),
        "the 16-bit secondary facing is stored without quantization"
    );
}

/// Without a Phobos key the stock `Random__Next() % count` pick runs, draws
/// even for one entry, and stores no owner/invoker/death facts.
#[test]
fn stock_destroy_anim_pick_keeps_its_one_draw_and_no_death_facts() {
    let text = RULES.replace("7=SUB\n", "7=SUB\n8=STOCKONE\n")
        + "\n[STOCKONE]\nStrength=100\nDestroyAnim=DESTA\n";
    let rules = rules_from(&text);
    assert!(!rules.phobos());
    let mut sim = sim(7);
    let id = spawn(&mut sim, &rules, "STOCKONE", 12, 12);
    let before = sim.test_parts().scenario_rng.native_state_hex();
    kill_destroy_anim(&mut sim, &rules, id);
    assert_eq!(anims(&sim)[0].0, "DESTA");
    assert_ne!(
        sim.test_parts().scenario_rng.native_state_hex(),
        before,
        "the stock pick always draws"
    );
    let anim = sim
        .test_parts()
        .substrate
        .anims
        .iter()
        .last()
        .map(|(_, anim)| anim)
        .expect("one DestroyAnim");
    assert_eq!(anim.owner_house(), None);
    assert_eq!(anim.invoker(), None);
    assert!(!anim.from_death_unit());
    assert_eq!(anim.death_unit_facing(), None);
}

/// Phobos `UnitTypeExt::Sinkable` overrides the stock type gate at
/// `0x737DE2`: `yes` lets a non-Naval, under-weight vehicle sink on Water,
/// while `no` makes a stock deep-draught ship use `Death_Explosion`.
#[test]
fn phobos_sinkable_overrides_the_stock_type_gate() {
    let text = RULES
        .replace(
            "[PLAIN]\nStrength=100\n",
            "[PLAIN]\nStrength=100\nSpeedType=Float\nMovementZone=Water\nSinkable=yes\n",
        )
        .replace(
            "[SHIP]\nStrength=100\n",
            "[SHIP]\nStrength=100\nSinkable=no\n",
        );
    let rules = rules_from(&text);
    assert!(rules.phobos(), "a Sinkable key turns Phobos on");

    let mut sim = water_cell_sim(&rules, true);
    let plain = spawn(&mut sim, &rules, "PLAIN", 12, 12);
    kill(&mut sim, &rules, plain);
    assert!(
        anims(&sim).is_empty(),
        "Sinkable=yes bypasses Naval/Weight and plays no explosion"
    );
    assert!(
        sim.test_parts()
            .substrate
            .entities
            .get(plain)
            .unwrap()
            .sinking()
            .is_active()
    );

    let mut sim = water_cell_sim(&rules, true);
    let ship = spawn(&mut sim, &rules, "SHIP", 12, 12);
    kill(&mut sim, &rules, ship);
    assert!(
        !anims(&sim).is_empty(),
        "Sinkable=no suppresses a stock ship's sinking path"
    );
    assert!(
        !sim.test_parts()
            .substrate
            .entities
            .get(ship)
            .unwrap()
            .sinking()
            .is_active()
    );
}

/// With Phobos on and no `Sinkable=` key, Phobos's strict `Weight >` default
/// applies; the stock gate keeps `>=` when Phobos is off.
#[test]
fn phobos_sinkable_default_uses_the_phobos_strict_weight_gate() {
    let stock = rules_from(RULES);
    assert!(!stock.phobos());
    let phobos = rules_from(&RULES.replace("[General]\n", "[General]\nPhobos=yes\n"));
    assert!(phobos.phobos(), "the explicit switch turns Phobos on");

    let mut sim = water_cell_sim(&stock, true);
    let stock_ship = spawn(&mut sim, &stock, "EQUALSHIP", 12, 12);
    kill(&mut sim, &stock, stock_ship);
    assert!(
        sim.test_parts()
            .substrate
            .entities
            .get(stock_ship)
            .unwrap()
            .sinking()
            .is_active(),
        "the stock `>=` gate sinks a hull at the exact threshold"
    );
    assert!(anims(&sim).is_empty());

    let mut sim = water_cell_sim(&phobos, true);
    let phobos_ship = spawn(&mut sim, &phobos, "EQUALSHIP", 12, 12);
    kill(&mut sim, &phobos, phobos_ship);
    assert!(
        !sim.test_parts()
            .substrate
            .entities
            .get(phobos_ship)
            .unwrap()
            .sinking()
            .is_active(),
        "Phobos's strict `Weight >` default explodes a hull at the exact threshold"
    );
    assert!(
        !anims(&sim).is_empty(),
        "the no-sink path plays the ordinary death explosion"
    );
}

/// `[General] Sinkable=` supplies the default, and a per-type key wins.
#[test]
fn phobos_global_sinkable_default_yields_to_the_type() {
    let text = RULES
        .replace("[General]\n", "[General]\nSinkable=yes\n")
        .replace(
            "[PLAIN]\nStrength=100\n",
            "[PLAIN]\nStrength=100\nSpeedType=Float\nMovementZone=Water\n",
        )
        .replace(
            "[SKIFF]\nStrength=100\n",
            "[SKIFF]\nStrength=100\nSinkable=no\n",
        );
    let rules = rules_from(&text);
    assert!(rules.phobos());

    let mut sim = water_cell_sim(&rules, true);
    let global = spawn(&mut sim, &rules, "PLAIN", 12, 12);
    kill(&mut sim, &rules, global);
    assert!(
        anims(&sim).is_empty(),
        "the global default lets a non-Naval vehicle sink"
    );

    let mut sim = water_cell_sim(&rules, true);
    let local = spawn(&mut sim, &rules, "SKIFF", 12, 12);
    kill(&mut sim, &rules, local);
    assert!(
        !anims(&sim).is_empty(),
        "the per-type Sinkable=no wins over the global yes"
    );
}

/// Phobos `0x7364DC` replaces the native five-lepton step with the type's
/// `SinkSpeed=`, defaulting to `[General] SinkSpeed=` (5).
#[test]
fn phobos_sink_speed_changes_the_per_frame_descent() {
    let text = RULES.replace(
        "[SHIP]\nStrength=100\n",
        "[SHIP]\nStrength=100\nSinkSpeed=11\n",
    );
    let rules = rules_from(&text);
    let mut sim = water_cell_sim(&rules, true);
    let ship = spawn(&mut sim, &rules, "SHIP", 12, 12);
    kill(&mut sim, &rules, ship);
    let before = position_world_coord(
        &sim.test_parts()
            .substrate
            .entities
            .get(ship)
            .unwrap()
            .position,
    )
    .z;
    sim.tick_ship_sinking(
        ship,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let after = position_world_coord(
        &sim.test_parts()
            .substrate
            .entities
            .get(ship)
            .unwrap()
            .position,
    )
    .z;
    assert_eq!(
        after,
        before - 11,
        "SinkSpeed=11 replaces the stock five-lepton descent"
    );
}

/// Phobos `0x737E2A` (`UnitClass_ReceiveDamage_Sinkable_BridgeOrHeight`):
/// a Hover craft killed on a bridge deck explodes instead of sinking under
/// `Fix Original Gameplay Bugs`, while one afloat on water still sinks.
#[test]
fn a_hover_craft_on_a_bridge_explodes_instead_of_sinking_when_fixed() {
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
    use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
    let open = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    let text = format!(
        "{}\n[HOVER]\nStrength=100\nNaval=yes\nSpeed=6\nSpeedType=Float\nMovementZone=Water\n\
         Locomotor={{4A582742-9839-11d1-B709-00A024DDAFD1}}\nWeight=4\nExplosion=EXPA,EXPB,EXPC\n",
        RULES.replace("8=EQUALSHIP", "8=EQUALSHIP\n9=HOVER")
    );
    for (phobos, fixed) in [(false, false), (false, true), (true, false)] {
        for deck in [false, true] {
            let mut rules = rules_from(&text);
            rules.general.fix_original_bugs = fixed;
            rules.set_phobos_for_test(phobos);
            let raises = phobos || fixed;
            let mut sim = sim(9);
            let cells = (0..20_u16)
                .flat_map(|y| (0..20_u16).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let mut cell = test_flat_cell(x, y);
                    cell.speed_costs = open;
                    cell.base_speed_costs = open;
                    if (x, y) == (12, 12) {
                        cell.land_type = LandType::Water.as_index();
                        if deck {
                            cell.bridge_facts.raw_flags = 0x100;
                            cell.has_bridge_deck = true;
                            cell.bridge_walkable = true;
                            cell.bridge_deck_level = 4;
                        }
                    }
                    cell
                })
                .collect();
            sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(
                20, 20, cells,
            ));
            sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
                base: 20,
                off_fc: -128,
                off_100: -128,
                off_104: 256,
                off_108: 256,
            }));
            sim.set_playfield_size_height_for_test(Some(20));
            assert!(sim.rebuild_dynamic_navigation(&rules));
            let craft = crate::map::entities::MapEntity {
                owner: "Americans".to_string(),
                type_id: "HOVER".to_string(),
                health: 256,
                cell_x: 12,
                cell_y: 12,
                facing: 0,
                category: crate::map::entities::EntityCategory::Unit,
                sub_cell: 0,
                veterancy: Some(0),
                high: deck,
                mission: None,
                recruitable_a: true,
                recruitable_b: true,
                group: -1,
                follows: None,
                structure_columns: Default::default(),
                structure_ai_sellable: false,
                structure_ai_repairable: false,
                structure_online: true,
                trigger_tag: None,
            };
            assert_eq!(sim.spawn_from_map(&[craft], Some(&rules)), 1);
            let craft = sim.entities().keys_sorted()[0];
            assert_eq!(
                sim.test_parts().substrate.entities.on_bridge(craft),
                deck,
                "phobos {phobos} fixed {fixed} deck {deck}"
            );
            kill(&mut sim, &rules, craft);
            let sinking = sim
                .test_parts()
                .substrate
                .entities
                .get(craft)
                .is_some_and(|craft| craft.sinking().is_active());
            assert_eq!(
                sinking,
                !(raises && deck),
                "phobos {phobos} fixed {fixed} deck {deck}: only a deck hit under the fix explodes"
            );
        }
    }
}
