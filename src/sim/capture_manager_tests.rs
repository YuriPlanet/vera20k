//! Tests for the mind-control owner. The `native_` tests compare against
//! corpora produced by running the original functions
//! (`tools/spatial_oracle/capture_*.py`); elsewhere expected draws are
//! replayed on a clone of the Scenario stream in the native order recorded on
//! each function (Rust regression only).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::house_state::HouseState;
use crate::sim::rng::SimRng;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;

const RULES: &str = "\
[General]
AICaptureNormal=75,5,5,15
AICaptureWounded=15,40,40,5
AICaptureLowPower=15,5,75,5
AICaptureLowMoney=15,75,5,5
AICaptureLowMoneyMark=2000
AICaptureWoundedMark=.25
[CombatDamage]
OverloadCount=3,6,10,50
OverloadDamage=0,50,100,500
OverloadFrames=30,60,60,60
ControlledAnimationType=MINDANIM
C4Warhead=Super
[AudioVisual]
YuriMindControlSound=YuriMindControl
MindClearedSound=MindCleared
MasterMindOverloadDeathSound=MasterMindOverloadVoice
[InfantryTypes]
0=YURI
1=E1
2=DOG
[VehicleTypes]
0=MIND
1=HTNK
2=AMCV
3=TRNS
[AircraftTypes]
[BuildingTypes]
0=YAPSYT
1=GAPOWR
2=GACNST
3=BIOR
[Warheads]
0=Controller
1=Super
2=KILLWH
[YURI]
Strength=100
Speed=4
Sight=6
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=MindControl
ImmuneToPsionics=yes
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[DOG]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
ImmuneToPsionics=yes
[MIND]
Strength=500
Speed=4
ROT=5
Sight=6
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=MultipleMindControlTank
ImmuneToPsionics=yes
[HTNK]
Strength=400
Speed=4
[YAPSYT]
Strength=1000
Primary=MultipleMindControlTower
ImmuneToPsionics=yes
[GAPOWR]
Strength=750
ImmuneToPsionics=no
[AMCV]
Strength=1000
Speed=4
DeploysInto=GACNST
[GACNST]
Strength=1000
ConstructionYard=yes
UndeploysInto=AMCV
ImmuneToPsionics=no
[BIOR]
Strength=900
Passengers=5
[TRNS]
Strength=300
Speed=4
Passengers=5
SizeLimit=2
[MindControl]
Damage=1
ROF=200
Range=7
Speed=100
Projectile=PsychicControl
Warhead=Controller
[MultipleMindControlTank]
Damage=3
ROF=10
Range=6
Speed=100
InfiniteMindControl=yes
Projectile=PsychicControl
Warhead=Controller
[MultipleMindControlTower]
Damage=3
ROF=100
Range=7
Projectile=PsychicControl
Warhead=Controller
[PsychicControl]
Inviso=yes
[Controller]
MindControl=yes
Verses=100%,100%,100%,100%,100%,100%,0%,0%,0%,100%,100%
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[KILLWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[Clear]
Buildable=yes
";

const ART: &str = "\
[YAPSYT]
Foundation=2x2
[GACNST]
Foundation=4x4
[BIOR]
Foundation=2x2
[MINDANIM]
LoopCount=-1
Rate=300
[GAPOWR]
Foundation=2x2
Height=3
";

fn rules() -> RuleSet {
    rules_from(RULES)
}

fn rules_from(text: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(text),
        &IniFile::from_str(ART),
        &["YuriMindControl", "MindCleared", "MasterMindOverloadVoice"],
    )
    .expect("mind control rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(ART));
    art.bind_anim_frame_count_for_test("MINDANIM", 8);
    rules.replace_art_registry_for_test(art);
    rules
}

/// YuriCountry (computer, side 2), Americans (human, side 0) and Russians
/// (computer, side 1).
fn sim(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    for (name, side, human) in [
        ("YuriCountry", 2, false),
        ("Americans", 0, true),
        ("Russians", 1, false),
    ] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn owner(sim: &Simulation, id: u64) -> String {
    let entity = sim.substrate.entities.get(id).expect("entity");
    sim.interner.resolve(entity.owner()).to_string()
}

/// Phobos `AllowDeployControlledMCV` (hooks `0x00700ED0` and
/// `0x00739956`): the deploy admission opens and the new yard keeps the
/// controller's node, so the captured MCV does not become a free building.
#[test]
fn phobos_allow_deploy_controlled_mcv_transfers_control_to_the_yard() {
    let rules = rules_from(
        &RULES
            .replace("[General]\n", "[General]\nAllowDeployControlledMCV=yes\n")
            .replace(
                "[AMCV]\nStrength=1000\n",
                "[AMCV]\nStrength=1000\nMindControlRingOffset=77\n",
            )
            .replace(
                "[GACNST]\nStrength=1000\n",
                "[GACNST]\nStrength=1000\nDeployFacing=0\n",
            ),
    );
    assert!(rules.phobos());
    assert!(rules.general.allow_deploy_controlled_mcv);

    let mut sim = sim(71);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let mcv = spawn(&mut sim, &rules, "AMCV", "Americans", 20, 22);
    assert!(sim.capture_unit(
        yuri,
        mcv,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let mcv_ring = sim
        .substrate
        .entities
        .get(mcv)
        .unwrap()
        .seldom
        .mind_control
        .ring_anim()
        .expect("captured MCV has a live mind-control ring");
    assert_eq!(owner(&sim, mcv), "YuriCountry");
    assert!(sim.can_deploy_slash_unload(mcv, &rules));

    assert!(sim.deploy_mcv(
        mcv,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let yard = sim
        .substrate
        .entities
        .values_with_status()
        .find(|(entity, status)| {
            !status.is_dying() && sim.interner.resolve(entity.type_ref()) == "GACNST"
        })
        .expect("deployed yard")
        .0
        .stable_id();
    assert_eq!(owner(&sim, yard), "YuriCountry");
    assert_eq!(
        sim.substrate
            .entities
            .get(yard)
            .unwrap()
            .seldom
            .mind_control
            .controller(),
        Some(yuri)
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(yard)
            .unwrap()
            .seldom
            .mind_control
            .ring_anim(),
        Some(mcv_ring),
        "deployed yard keeps the ring anim"
    );
    let yard_ring_anim = sim.anim(mcv_ring).expect("yard ring anim stays alive");
    assert!(!yard_ring_anim.runtime().inactive);
    assert_eq!(yard_ring_anim.owner_entity(), Some(yard));
    assert_eq!(
        yard_ring_anim.z_adjust(),
        crate::sim::capture_manager::BUILDING_RING_Z_ADJUST
    );
    assert_eq!(
        yard_ring_anim.world_coord().z,
        2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
        "deployed yard applies building ring height offset"
    );
    assert_eq!(victims(&sim, yuri), vec![yard]);

    // The reverse conversion (`UndeploysInto=`) uses the same gate: Phobos
    // hooks `BuildingClass::IsControllable` for this direction too.
    let yuri_house = sim.intern("YuriCountry");
    sim.houses
        .get_mut(&yuri_house)
        .unwrap()
        .set_is_human_for_test(true);
    sim.session.game_options_mut_for_test().mcv_redeploy = true;
    sim.substrate
        .entities
        .finish_building_construction_for_test(yard);
    assert!(crate::sim::world::can_undeploy_building_runtime(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        yard,
        false,
        &rules,
    ));
    sim.finish_undeploy(
        yard,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let unit = sim
        .substrate
        .entities
        .values_with_status()
        .find(|(entity, status)| {
            !status.is_dying() && sim.interner.resolve(entity.type_ref()) == "AMCV"
        })
        .expect("repacked MCV")
        .0
        .stable_id();
    assert_eq!(owner(&sim, unit), "YuriCountry");
    assert_eq!(
        sim.substrate
            .entities
            .get(unit)
            .unwrap()
            .seldom
            .mind_control
            .controller(),
        Some(yuri)
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(unit)
            .unwrap()
            .seldom
            .mind_control
            .ring_anim(),
        Some(mcv_ring),
        "repacked MCV preserves the mind-control ring anim instead of destroying it on Limbo"
    );
    let unit_ring_anim = sim
        .anim(mcv_ring)
        .expect("repacked MCV ring anim stays alive");
    assert!(
        !unit_ring_anim.runtime().inactive,
        "repacked MCV ring anim must remain active"
    );
    assert_eq!(unit_ring_anim.owner_entity(), Some(unit));
    assert_eq!(unit_ring_anim.z_adjust(), 0);
    assert_eq!(
        unit_ring_anim.world_coord().z,
        77,
        "repacked MCV applies its MindControlRingOffset"
    );
    assert_eq!(victims(&sim, yuri), vec![unit]);
}

/// Stock YR (`Phobos=no`): mind-controlled non-ConstructionYard deployables
/// (such as Slave Miners) and permanently controlled MCVs/yards release mind
/// control on conversion rather than transferring it via the Phobos hook.
#[test]
fn stock_deploy_and_repack_do_not_transfer_mind_control_when_phobos_is_off() {
    let text = format!(
        "{}\n\
         [SMIN]\nStrength=1000\nSpeed=4\nDeploysInto=SMCV\n\
         [SMCV]\nStrength=1000\nUndeploysInto=SMIN\nDeployFacing=0\nImmuneToPsionics=no\n",
        RULES
            .replace(
                "[VehicleTypes]\n0=MIND\n",
                "[VehicleTypes]\n0=MIND\n4=SMIN\n"
            )
            .replace(
                "[BuildingTypes]\n0=YAPSYT\n",
                "[BuildingTypes]\n0=YAPSYT\n4=SMCV\n"
            )
    );
    let rules = rules_from(&text);
    assert!(!rules.phobos());

    let mut sim = sim(73);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let miner = spawn(&mut sim, &rules, "SMIN", "Americans", 20, 22);
    assert!(sim.capture_unit(
        yuri,
        miner,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.deploy_mcv(
        miner,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let deployed = sim
        .substrate
        .entities
        .values_with_status()
        .find(|(entity, status)| {
            !status.is_dying() && sim.interner.resolve(entity.type_ref()) == "SMCV"
        })
        .expect("deployed non-yard building")
        .0
        .stable_id();
    let link = &sim
        .substrate
        .entities
        .get(deployed)
        .unwrap()
        .seldom
        .mind_control;
    assert_eq!(
        link.controller(),
        None,
        "stock deploy does not transfer controller"
    );
    assert!(!link.permanent());
    assert_eq!(
        link.ring_anim(),
        None,
        "stock deploy does not transfer ring anim"
    );
    assert!(
        victims(&sim, yuri).is_empty(),
        "controller releases the old unit"
    );

    // Reverse conversion (repack) with stock rules also never transfers mind control.
    let fresh_building = spawn(&mut sim, &rules, "SMCV", "Americans", 26, 22);
    assert!(sim.capture_unit(
        yuri,
        fresh_building,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.substrate
        .entities
        .finish_building_construction_for_test(fresh_building);
    sim.finish_undeploy(
        fresh_building,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let repacked = sim
        .substrate
        .entities
        .values_with_status()
        .find(|(entity, status)| {
            !status.is_dying() && sim.interner.resolve(entity.type_ref()) == "SMIN"
        })
        .expect("repacked non-yard unit")
        .0
        .stable_id();
    let repacked_link = &sim
        .substrate
        .entities
        .get(repacked)
        .unwrap()
        .seldom
        .mind_control;
    assert_eq!(
        repacked_link.controller(),
        None,
        "stock repack does not transfer controller"
    );
    assert_eq!(
        repacked_link.ring_anim(),
        None,
        "stock repack does not transfer ring anim"
    );
    assert!(victims(&sim, yuri).is_empty());
}

/// The stock gate still refuses a captured MCV; only the Phobos key above
/// admits it.
#[test]
fn stock_gate_refuses_a_mind_controlled_mcv_deploy() {
    let rules = rules_from(RULES);
    assert!(!rules.phobos());
    let mut sim = sim(72);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let mcv = spawn(&mut sim, &rules, "AMCV", "Americans", 20, 22);
    assert!(sim.capture_unit(
        yuri,
        mcv,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(!sim.can_deploy_slash_unload(mcv, &rules));
}

fn victims(sim: &Simulation, controller: u64) -> Vec<u64> {
    sim.substrate
        .entities
        .get(controller)
        .and_then(|entity| entity.capture_manager())
        .map(|manager| manager.victims().collect())
        .unwrap_or_default()
}

fn queued_mission(sim: &Simulation, id: u64) -> Option<MissionType> {
    sim.substrate.entities.mission(id)?.queued().known()
}

/// One DecideUnitFate draw for a computer-owned result.
fn fate_draw(replay: &mut SimRng) {
    let _roll = replay.next_range_i32_inclusive(1, 100);
}

/// Original Unit746A9C tail with an attached Anim buffer. The oracle does
/// not construct/capture that buffer; VERA uses the existing ring allocator
/// here to check the tail against a real retained Anim and its owning link.
#[test]
fn native_mirage_ring_tail_uses_current_house_or_campaign_control_flags() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/mirage_disguise.json",
    ))
    .unwrap();
    let rules = rules();
    let rows = native["ring"].as_array().unwrap();
    for row in rows {
        let input = &row["input"];
        let context = row["name"].as_str().unwrap();
        let mut sim = sim(7);
        let target = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
        attach_control_ring(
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
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            target,
            "MINDANIM",
            &rules,
            Some(&sim.houses),
        );
        let owner = sim.interner.get("Americans").unwrap();
        let viewer = if input["viewer"] == input["owner"] {
            owner
        } else {
            sim.interner.get("Russians").unwrap()
        };
        sim.session.set_current_house_for_test(Some(viewer));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(input["mode"] != 0),
        );
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_is_human_for_test(input["human"] == 1);
        house.set_player_control_for_test(input["player"] == 1);
        if input["owner_allied_with_viewer"] == true {
            let viewer_name = sim.interner.resolve(viewer).to_owned();
            sim.house_alliances_mut_for_test()
                .entry("Americans".into())
                .or_default()
                .insert(viewer_name);
        }
        let tree = sim.interner.intern("TREE01");
        let entity = sim.substrate.entities.get_mut(target).unwrap();
        let disguise = entity.existing_disguise_for_test();
        if input["raw_disguised"] == 1 {
            disguise.acquire(1, Some(tree), None);
        } else {
            disguise.clear_unit();
        }
        let link = *entity.seldom.mind_control;
        let ring = link.ring_anim().expect("existing owner attached the ring");
        let runtime = sim.anim(ring).unwrap().runtime().clone();
        let coord = anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.map.resolved_terrain.as_ref(),
            ring,
        );
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        // Both input values ensure this is a write, not an accidentally
        // correct constructor default. Native used a nonzero poison byte.
        for initial_hidden in [false, true] {
            sim.substrate.set_anim_hidden(ring, initial_hidden);
            update_disguise_ring_visibility(&mut sim.substrate, &sim.session, &sim.houses, target);
            assert_eq!(
                u8::from(sim.anim(ring).unwrap().draw_runtime().hidden),
                row["hidden_after"].as_u64().unwrap() as u8,
                "{context}"
            );
            assert_eq!(
                *sim.anim(ring).unwrap().runtime(),
                runtime,
                "{context}: no second animation clock"
            );
            assert_eq!(
                anim_absolute_coord(
                    &sim.substrate.entities,
                    &sim.substrate.anims,
                    sim.map.resolved_terrain.as_ref(),
                    ring
                ),
                coord,
                "{context}: no relocation"
            );
            assert_eq!(
                *sim.substrate
                    .entities
                    .get(target)
                    .unwrap()
                    .seldom
                    .mind_control,
                link,
                "{context}: existing ring ownership"
            );
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng,
                "{context}: no RNG draws"
            );
        }
    }
    assert_eq!(rows.len(), 7);
}

/// A captured building wears its ring at its GetCoords (`0x00447AC0`, the
/// foundation centre), `Height=` levels up at the level height the original
/// static initializer computes (`capture_ring_height.json`), sorted 1024
/// lower.
#[test]
fn a_captured_buildings_ring_sits_height_levels_above_its_centre() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/capture_ring_height.json",
    ))
    .unwrap();
    assert_eq!(
        native["level_height"],
        crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
    );
    let rules = rules();
    let mut sim = sim(25);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 14, 10);
    // Built: CanCapture refuses a building still in Construction.
    let now = sim.session.binary_frame();
    let _ =
        sim.substrate
            .mission_assign_exact(plant, MissionId::from_known(MissionType::Guard), now);
    assert!(sim.capture_unit(
        yuri,
        plant,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let entity = sim.substrate.entities.get(plant).unwrap();
    let ring = entity.seldom.mind_control.ring_anim().expect("ring anim");
    let north_west = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let centre = anim_owner_coords(
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        plant,
    )
    .unwrap();
    assert_eq!(
        (centre.x, centre.y),
        (north_west.x + 128, north_west.y + 128),
        "the 2x2 foundation centre"
    );
    let at = anim_absolute_coord(
        &sim.substrate.entities,
        &sim.substrate.anims,
        sim.map.resolved_terrain.as_ref(),
        ring,
    )
    .unwrap();
    assert_eq!((at.x, at.y, at.z), (centre.x, centre.y, centre.z + 3 * 104));
    assert_eq!(sim.anim(ring).unwrap().z_adjust(), -1024);
}

/// Original DecideUnitFate `0x004723B0` under Unicorn
/// (`tools/spatial_oracle/capture_decide_fate.py`): for every row, the
/// reason table the original read, the arm its choice took (Hunt, grinder,
/// absorber or none), whether Hunt was queued and the Scenario stream after
/// the call. The unit's own house is poor and unpowered, so reading it
/// instead of the controller's would change the reason.
#[test]
fn native_decide_unit_fate_corpus() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/capture_decide_fate.json",
    ))
    .unwrap();
    let rows = corpus.as_array().unwrap();
    assert_eq!(rows.len(), 156);
    let hunt = MissionId::from_known(MissionType::Hunt).raw();
    let mut by_strength = std::collections::BTreeMap::new();
    for row in rows {
        let input = &row["input"];
        let int = |key: &str| input[key].as_i64().unwrap() as i32;
        let strength = int("strength");
        let rules = by_strength.entry(strength).or_insert_with(|| {
            rules_from(&RULES.replace("[E1]\nStrength=125", &format!("[E1]\nStrength={strength}")))
        });
        let tables: Vec<Vec<i32>> = input["tables"]
            .as_array()
            .unwrap()
            .iter()
            .map(|table| {
                table
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|weight| weight.as_i64().unwrap() as i32)
                    .collect()
            })
            .collect();
        rules.mind_control.ai_capture = tables.try_into().unwrap();
        rules.mind_control.ai_capture_low_money_mark = int("money_mark");
        rules.mind_control.ai_capture_wounded_mark = input["wounded_mark"].as_f64().unwrap() as f32;
        let rules: &RuleSet = rules;

        let mut sim = sim(1);
        let yuri = spawn(&mut sim, rules, "YURI", "YuriCountry", 10, 10);
        let human = int("unit_house_human") != 0;
        let unit_house = if human { "Americans" } else { "Russians" };
        let unit = spawn(&mut sim, rules, "E1", unit_house, 12, 10);
        sim.substrate
            .entities
            .health_mut_for_test(unit)
            .unwrap()
            .set_for_test(int("health"));
        let controller_house = sim.interner.get("YuriCountry").unwrap();
        sim.houses
            .get_mut(&controller_house)
            .unwrap()
            .economy_mut()
            .set_credits_for_test(int("money"));
        let mut power_state = crate::sim::power_system::PowerState::default();
        power_state.set_total_output_for_test(int("produced"));
        power_state.set_total_drain_for_test(int("drained"));
        sim.power_states
            .map_mut_for_test()
            .insert(controller_house, power_state);
        let russians = sim.interner.get("Russians").unwrap();
        sim.houses
            .get_mut(&russians)
            .unwrap()
            .economy_mut()
            .set_credits_for_test(0);
        let mut power_state = crate::sim::power_system::PowerState::default();
        power_state.set_total_output_for_test(0);
        power_state.set_total_drain_for_test(100);
        sim.power_states
            .map_mut_for_test()
            .insert(russians, power_state);
        let seed = input["seed"].as_u64().unwrap();
        sim.scenario_rng = SimRng::new(seed);
        assert_ne!(queued_mission(&sim, unit), Some(MissionType::Hunt));

        decide_unit_fate(
            sim.playfield_bounds(),
            &mut sim.substrate,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.object_placement_scope,
            &mut sim.scenario_rng,
            &sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut *sim.team_script_vm,
            &mut sim.houses,
            &sim.map,
            &mut sim.power_states,
            &sim.ares_firestorm,
            &sim.ares_tunnels,
            &mut sim.trigger_runtime,
            &sim.ext_modules,
            yuri,
            unit,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());

        let events = row["events"].as_array().unwrap();
        let has = |key: &str| events.iter().any(|event| event.get(key).is_some());
        assert_eq!(
            sim.scenario_rng.next_u32(),
            row["next_random"].as_u64().unwrap() as u32,
            "{input}"
        );
        assert_eq!(
            queued_mission(&sim, unit) == Some(MissionType::Hunt),
            has("queue_mission"),
            "{input}"
        );
        if let Some(queued) = events
            .iter()
            .find_map(|event| event["queue_mission"].as_array())
        {
            assert_eq!(queued, &[serde_json::json!(hunt), serde_json::json!(0)]);
        }
        if human {
            assert!(events.is_empty(), "{input}");
            continue;
        }
        let health = crate::sim::combat::Health::new(int("health"));
        let reason = capture_reason(
            &sim.houses,
            &sim.power_states,
            controller_house,
            health,
            strength,
            rules,
        );
        if let Some(table) = events.iter().find_map(|event| event["table"].as_str()) {
            let native = match table {
                "low_money" => CaptureReason::LowMoney,
                "low_power" => CaptureReason::LowPower,
                "wounded" => CaptureReason::Wounded,
                "normal" => CaptureReason::Normal,
                other => panic!("reason {other}"),
            };
            assert_eq!(reason, native, "{input}");
        }
        let mut replay = SimRng::new(seed);
        let roll = replay.next_range_i32_inclusive(1, 100);
        let arm = match capture_decision(rules.mind_control.ai_capture_table(reason), roll) {
            Some(2) => "grinder",
            Some(3) => "absorber",
            Some(1 | 4 | 6) => "hunt",
            None | Some(5) => "none",
            Some(other) => panic!("choice {other}"),
        };
        let native_arm = if has("grinder") {
            "grinder"
        } else if has("absorber") {
            "absorber"
        } else if has("queue_mission") {
            "hunt"
        } else {
            "none"
        };
        assert_eq!(arm, native_arm, "{input}");
    }
}

/// DecideUnitFate's choice 3 (`0x0047261F..0x0047262E`): the computer
/// controller's new Foot seeks a Bio Reactor of its house
/// ([`crate::sim::building_entry::foot_enter_bio_reactor`]) and, one taking it, gets no Hunt.
/// The corpus above stubs the seek to find none.
#[test]
fn a_captive_sent_to_a_bio_reactor_does_not_hunt() {
    let mut rules = rules_from(&RULES.replace(
        "[BIOR]\nStrength=900\nPassengers=5",
        "[BIOR]\nStrength=900\nPassengers=5\nInfantryAbsorb=yes\nSizeLimit=15",
    ));
    rules.mind_control.ai_capture = std::array::from_fn(|_| vec![0, 0, 100, 0]);
    let mut sim = sim(39);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let reactor = spawn(&mut sim, &rules, "BIOR", "YuriCountry", 16, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let mut replay = sim.scenario_rng.clone();

    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    fate_draw(&mut replay);

    let entity = sim.substrate.entities.get(gi).unwrap();
    assert_eq!(queued_mission(&sim, gi), Some(MissionType::Enter));
    assert!(sim
        .substrate
        .entities
        .building_entry(gi)
        .should_enter_absorber());
    assert_eq!(
        entity.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::object(reactor))
    );
    // The Infantry setter's Enter arm HELLOs the absorber (`0x0051ACD4`).
    assert_eq!(entity.seldom.radio_contacts.slot(0), Some(reactor));
    assert_eq!(sim.scenario_rng.state(), replay.state());
}

/// Original CaptureManagerClass::Update `0x00471A50` after the original
/// constructor, frame by frame (`tools/spatial_oracle/capture_overload_update.py`):
/// which frames check, each check's C4 damage, voice and five spark systems
/// (offsets from the controller's Location), the countdown and voice latch
/// after the run, whether the controller survived, and the Scenario stream.
/// The native ReceiveDamage is recorded rather than run, so the Rust
/// controller is given the Strength to survive every row except in the
/// killing case, whose captives do not exist (no fate draws either side).
#[test]
fn native_overload_update_corpus() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/capture_overload_update.json",
    ))
    .unwrap();
    let cases = corpus.as_array().unwrap();
    assert_eq!(cases.len(), 22);
    let text = RULES
        .replace("[MIND]\nStrength=500", "[MIND]\nStrength=100000")
        .replace(
            "C4Warhead=Super\n",
            "C4Warhead=Super\nDefaultSparkSystem=SparkSys\n",
        )
        + "[ParticleSystems]\n0=SparkSys\n[SparkSys]\nBehavesLike=Spark\nLifetime=5\n";
    let mut rules = rules_from(&text);
    let spark_type = rules.ps_type_id_by_name("SparkSys").expect("spark system");
    let ints = |value: &serde_json::Value| -> Vec<i32> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_i64().unwrap() as i32)
            .collect()
    };
    let nodes = |count: i64| -> Vec<ControlNode> {
        (0..count as u64)
            .map(|index| {
                ControlNode::new(1_000_000 + index, InternedId::default(), Default::default())
            })
            .collect()
    };
    for case in cases {
        let input = &case["input"];
        let name = input["name"].as_str().unwrap();
        let (count, damage, frames) = match input.get("tables") {
            Some(tables) => (
                ints(&tables["count"]),
                ints(&tables["damage"]),
                ints(&tables["frames"]),
            ),
            None => (
                vec![3, 6, 10, 50],
                vec![0, 50, 100, 500],
                vec![30, 60, 60, 60],
            ),
        };
        rules.mind_control.overload_count = count;
        rules.mind_control.overload_damage = damage;
        rules.mind_control.overload_frames = frames;
        let rules = &rules;

        let mut sim = sim(1);
        let mind = spawn(&mut sim, rules, "MIND", "YuriCountry", 10, 10);
        let infinite = input
            .get("infinite")
            .is_none_or(|flag| flag.as_bool().unwrap());
        let constructed = &case["constructed"];
        let max = constructed["max"].as_i64().unwrap() as i32;
        let mut manager = CaptureManagerState::with_victims_for_test(max, infinite, &[]);
        manager.set_nodes_for_test(nodes(input["captives"].as_i64().unwrap()));
        assert_eq!(
            manager.overload_countdown(),
            constructed["countdown"].as_i64().unwrap() as i32
        );
        assert_eq!(manager.overload_sound_played(), constructed["latch"] != 0);
        assert_eq!(manager.infinite(), constructed["infinite"] != 0);
        if !infinite {
            assert_eq!(
                manager.overload_pip_state(manager.count()),
                None,
                "{name}: a finite manager above capacity has no overload pip"
            );
        }
        assert_eq!(
            manager.overload_pip_countdown(),
            constructed["flash"].as_i64().unwrap() as i32,
            "{name}: constructor pip countdown"
        );
        let (entity, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(mind).unwrap();
        entity.install_capture_manager(Box::new(manager));
        if input.get("kill").is_some() {
            // Dies to the first damaging row, as the fixture's owner does.
            hot.health_mut().set_for_test(50);
        }
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let location = glam::IVec3::new(location.x, location.y, location.z);
        sim.scenario_rng = SimRng::new(input["seed"].as_u64().unwrap());
        let native_location = ints(
            &input
                .get("location")
                .cloned()
                .unwrap_or(serde_json::json!([12928, 25728, 480])),
        );
        let native_frames: std::collections::BTreeMap<i64, &serde_json::Value> = case["frames"]
            .as_array()
            .unwrap()
            .iter()
            .map(|frame| (frame["frame"].as_i64().unwrap(), frame))
            .collect();

        for frame in 1..=input["calls"].as_i64().unwrap() {
            if let Some(count) = input
                .get("captives_at")
                .and_then(|changes| changes.get(frame.to_string()))
            {
                sim.substrate
                    .entities
                    .update_capture_manager(mind, |manager| {
                        manager.set_nodes_for_test(nodes(count.as_i64().unwrap()));
                    });
            }
            let health = sim.substrate.entities.health(mind).unwrap().current();
            let systems: Vec<u64> = sim.particle_systems().iter().map(|(&id, _)| id).collect();
            sim.sound_events.clear_for_test();

            sim.capture_manager_update(
                mind,
                rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );

            // Event checkpoints record the original manager after Update.
            // A retired Rust owner has no presentation state to compare;
            // the legacy killing callback does not establish its lifetime.
            if let (Some(native), Some(manager)) = (
                native_frames.get(&frame),
                sim.substrate
                    .entities
                    .get(mind)
                    .and_then(|entity| entity.capture_manager()),
            ) {
                assert_eq!(
                    manager.overload_pip_countdown(),
                    native["after"]["flash"].as_i64().unwrap() as i32,
                    "{name} frame {frame}: native pip countdown"
                );
            }

            let events: Vec<&serde_json::Value> = native_frames
                .get(&frame)
                .map(|native| native["events"].as_array().unwrap().iter().collect())
                .unwrap_or_default();
            let native_damage = events
                .iter()
                .find_map(|event| event["damage"].as_i64())
                .unwrap_or(0) as i32;
            if let Some(event) = events.iter().find(|event| event.get("damage").is_some()) {
                assert_eq!(
                    event["args"],
                    serde_json::json!([0, 0x0C4C_4C40, 0, 0, 0, 0])
                );
            }
            let dealt = health
                - sim
                    .substrate
                    .entities
                    .health(mind)
                    .map_or(0, |health| health.current());
            assert_eq!(dealt, native_damage, "{name} frame {frame}");
            // The voice plays at the controller's Location on both sides.
            let voices: Vec<glam::IVec3> = sim
                .sound_events
                .iter()
                .filter_map(|event| match event {
                    SimSoundEvent::VocAt {
                        sound_id,
                        rx,
                        ry,
                        sub_x,
                        sub_y,
                        world_z_leptons,
                        ..
                    } if sound_id.name_in(&rules) == "MasterMindOverloadVoice" => {
                        Some(glam::IVec3::new(
                            i32::from(*rx) * 256 + sub_x.to_num::<i32>(),
                            i32::from(*ry) * 256 + sub_y.to_num::<i32>(),
                            *world_z_leptons,
                        ))
                    }
                    _ => None,
                })
                .collect();
            let native_voices = events
                .iter()
                .filter(|event| event.get("sound").is_some())
                .inspect(|event| assert_eq!(ints(&event["at"]), native_location, "{name}"))
                .count();
            assert_eq!(voices.len(), native_voices, "{name} frame {frame}");
            assert!(
                voices.iter().all(|&at| at == location),
                "{name} frame {frame}"
            );
            let sparks: Vec<[i32; 3]> = sim
                .particle_systems()
                .iter()
                .filter(|(id, _)| !systems.contains(id))
                .map(|(_, system)| {
                    assert_eq!(system.type_id(), spark_type);
                    assert_eq!(system.target_coords(), glam::IVec3::ZERO);
                    assert!(system.target_ref().is_none() && system.owner_entity().is_none());
                    assert!(system.owner_house().is_none());
                    let offset = system.coords() - location;
                    [offset.x, offset.y, offset.z]
                })
                .collect();
            let native_sparks: Vec<[i32; 3]> = events
                .iter()
                .filter(|event| event.get("spark").is_some())
                .map(|event| {
                    assert_eq!(event["target_at"], serde_json::json!([0, 0, 0]));
                    let at = ints(&event["at"]);
                    [
                        at[0] - native_location[0],
                        at[1] - native_location[1],
                        at[2] - native_location[2],
                    ]
                })
                .collect();
            assert_eq!(sparks, native_sparks, "{name} frame {frame}");
        }

        let final_state = &case["final"];
        let alive = sim.substrate.entities.is_object_alive(mind);
        assert_eq!(alive, final_state["alive"] != 0, "{name}");
        if alive {
            // This legacy fixture executes only CaptureManager::Update:
            // no shared RockingUpdate integrates/damps the stored rate.
            // Its native damage/particle callbacks remain recorded stubs.
            let rate = sim
                .substrate
                .entities
                .rocking(mind)
                .map_or(0, |state| state.native_bits()[2]);
            assert_eq!(
                rate,
                (final_state["lean"].as_f64().unwrap() as f32).to_bits(),
                "{name}: final native sideways rate"
            );
            let manager = sim
                .substrate
                .entities
                .get(mind)
                .and_then(|entity| entity.capture_manager())
                .unwrap();
            assert_eq!(
                manager.overload_countdown(),
                final_state["countdown"].as_i64().unwrap() as i32,
                "{name}"
            );
            assert_eq!(
                manager.overload_sound_played(),
                final_state["latch"] != 0,
                "{name}"
            );
            assert_eq!(
                manager.overload_pip_countdown(),
                final_state["flash"].as_i64().unwrap() as i32,
                "{name}: final native pip countdown"
            );
        }
        assert_eq!(
            sim.scenario_rng.next_u32(),
            case["next_random"].as_u64().unwrap() as u32,
            "{name}"
        );
    }
}

/// Full native471A50 with physical stock MIND/Spark rules, actual nonlethal
/// Unit damage and five ParticleSystem constructors. Captive count alone is
/// an explicit supplied component prior on both sides. The additive Techno
/// bracket executes Mission/targeting before overload; other rows visit only
/// the manager. No real capture, fatal FreeAll or particle AI is claimed here.
/// The ordinary world witness owns legal shots/real nodes/next-frame lurch.
#[test]
fn native_joined_overload_preserves_constructor_rng_ids_and_rate_words() {
    use crate::sim::native_identity::NativeUniqueIdCursor;
    use serde_json::{Value, json};

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/capture_overload_joined.json",
    ))
    .unwrap();
    let techno_order: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/capture_overload_techno_order.json",
    ))
    .unwrap();
    let initial = &corpus["initial"];
    // Independent physical map copies can have different payload identities;
    // their selected type, overload and Spark reader outputs must agree.
    for key in ["type", "rules", "spark_types", "fixed_sources"] {
        assert_eq!(initial[key], techno_order["joined_inputs"][key]);
    }
    let object = rules.object("MIND").unwrap();
    let weapon = rules.weapon(object.primary().unwrap()).unwrap();
    assert_eq!(json!(object.strength), initial["type"]["strength"]);
    assert_eq!(json!(object.primary().unwrap()), initial["type"]["primary"]);
    assert_eq!(json!(weapon.damage), initial["type"]["primary_damage"]);
    assert_eq!(
        format!("{:016x}", object.weight.to_num::<f64>().to_bits()),
        initial["type"]["weight_bits"].as_str().unwrap()
    );
    assert_eq!(
        json!(rules.mind_control.overload_count),
        initial["rules"]["count"]
    );
    assert_eq!(
        json!(rules.mind_control.overload_damage),
        initial["rules"]["damage"]
    );
    assert_eq!(
        json!(rules.mind_control.overload_frames),
        initial["rules"]["frames"]
    );
    assert_eq!(
        json!(rules.bridge_warheads.c4_name),
        initial["rules"]["c4_warhead"]
    );
    assert_eq!(
        json!(rules.combat_damage.default_spark_system),
        initial["rules"]["default_spark"]
    );

    let rng_state = |world: &Simulation| {
        json!({
            "main": world.main_rng.native_state_hex(),
            "scenario": world.scenario_rng.native_state_hex(),
            "mapgen": world.mapgen_rng.native_state_hex(),
        })
    };
    let compare_actor = |world: &Simulation, id: u64, expected: &Value| {
        let (actor, core) = world.substrate.entities.get_with_core(id).unwrap();
        let status = core.status();
        let manager = actor.capture_manager().unwrap();
        let point = crate::sim::movement::ground_pose::object_location(
            actor,
            status.on_bridge(),
            world.map.resolved_terrain.as_ref(),
        );
        assert_eq!(json!(core.health().current()), expected["health"]);
        assert_eq!(json!(u8::from(status.is_object_alive())), expected["alive"]);
        assert_eq!(json!(u8::from(status.in_limbo())), expected["limbo"]);
        assert_eq!(json!([point.x, point.y, point.z]), expected["location"]);
        assert_eq!(
            json!(
                world
                    .substrate
                    .entities
                    .rocking(id)
                    .map_or([0; 4], |state| state.native_bits())
            ),
            expected["rocking_bits"]
        );
        assert_eq!(json!(manager.count()), expected["count"]);
        assert_eq!(json!(manager.overload_countdown()), expected["countdown"]);
        assert_eq!(
            json!(u8::from(manager.overload_sound_played())),
            expected["latch"]
        );
        assert_eq!(json!(manager.overload_pip_countdown()), expected["flash"]);
    };
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    let mut signs = std::collections::BTreeMap::<u64, std::collections::BTreeSet<u32>>::new();
    for row in rows.iter().chain(std::iter::once(&techno_order["joined"])) {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let count = input["captives"].as_u64().unwrap();
        let through_techno = input["techno_order"].as_bool() == Some(true);
        let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 1, 64);
        intern_rule_type_ids(&mut world.interner, &rules);
        world.resolve_type_handles(&rules);
        let mind = world
            .spawn_object("MIND", "Americans", 8, 8, 128, &rules)
            .unwrap();
        let entity = world.substrate.entities.get_mut(mind).unwrap();
        let manager = entity.capture_manager_mut().unwrap();
        assert_eq!(json!(manager.max_control()), row["context"]["manager_max"]);
        assert_eq!(
            json!(u8::from(manager.infinite())),
            row["context"]["manager_infinite"]
        );
        manager.set_nodes_for_test(
            (0..count)
                .map(|index| {
                    ControlNode::new(1_000_000 + index, InternedId::default(), Default::default())
                })
                .collect(),
        );
        if through_techno {
            manager.set_overload_countdown_for_test(input["countdown"].as_i64().unwrap() as i32);
            world
                .session
                .set_binary_frame_for_test(input["frame"].as_u64().unwrap() as u32);
            let (actor, actor_hot) = world.substrate.entities.get_with_hot(mind).unwrap();
            assert_eq!(
                json!(actor_hot.mission().current().raw()),
                row["context"]["mission"]
            );
            assert_eq!(
                world
                    .substrate
                    .entities
                    .passive_scan(actor.stable_id())
                    .unwrap()
                    .timer(),
                crate::sim::mission::MissionTimer::armed(
                    row["context"]["passive_timer"][0].as_u64().unwrap() as u32,
                    row["context"]["passive_timer"][2].as_u64().unwrap() as u32,
                )
            );
        }
        // Spawn imported the record before the fixture wrote the cache.
        world.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(
            row["native_cursor_before"].as_u64().unwrap() as u32,
        ));
        world.main_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
        world.scenario_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
        world.mapgen_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
        compare_actor(&world, mind, &row["before"]);
        assert_eq!(rng_state(&world), row["rng_before"]);
        let previous: std::collections::BTreeSet<_> =
            world.particle_systems().iter().map(|(&id, _)| id).collect();
        let (_, draws) = crate::sim::rng::trace_draws(|| {
            if through_techno {
                world.object_ai_visit_one(
                    mind,
                    Some(&rules),
                    &mut crate::sim::world::ObjectAiCtx::default(),
                );
            } else {
                for frame in 0..input["visits"].as_u64().unwrap() as u32 {
                    world.session.set_binary_frame_for_test(frame);
                    world.capture_manager_update(mind, &rules, None, &mut FrameEffects::default());
                }
            }
        });
        let words: Vec<_> = draws.iter().map(|draw| draw["value"].clone()).collect();
        let expected_words: Vec<_> = row["rng_requests"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|request| request["raw_draws"].as_array().unwrap().iter().cloned())
            .collect();
        assert_eq!(
            words, expected_words,
            "{name}: every raw word in order, including rejection words"
        );
        assert_eq!(json!(draws.len()), row["raw_draw_count"]);
        assert_eq!(
            rng_state(&world),
            row["rng_after"],
            "{name}: complete three streams"
        );
        assert_eq!(
            json!(world.native_unique_ids.as_ref().unwrap().current_raw()),
            row["native_cursor_after"]
        );
        compare_actor(&world, mind, &row["after"]);
        if count > 3 {
            signs
                .entry(count)
                .or_default()
                .insert(row["after"]["rocking_bits"][2].as_u64().unwrap() as u32 >> 31);
        }
        let births: Vec<_> = world
            .substrate
            .logic
            .as_slice()
            .iter()
            .copied()
            .filter(|id| !previous.contains(id) && world.particle_systems().contains_key(*id))
            .collect();
        let expected = row["particle_systems"].as_array().unwrap();
        assert_eq!(
            births.len(),
            expected.len(),
            "{name}: actual ordered Spark births"
        );
        for (id, expected) in births.into_iter().zip(expected) {
            let system = world.particle_systems().get(id).unwrap();
            let state = &expected["state"];
            assert_eq!(
                json!(rules.particle_system_type(system.type_id()).name),
                expected["type"]
            );
            assert_eq!(json!(system.native_unique_id()), state["native_id"]);
            assert_eq!(json!(system.coords().to_array()), state["position"]);
            assert_eq!(json!(system.coords().to_array()), expected["position"]);
            assert_eq!(json!(system.target_coords().to_array()), state["target"]);
            assert_eq!(
                json!(system.target_coords().to_array()),
                expected["args"]["target"]
            );
            assert_eq!(json!(system.lifetime()), state["lifetime"]);
            assert_eq!(
                json!(system.spark_spawn_frames()),
                state["spark_spawn_frames"]
            );
            assert_eq!(json!(system.done_spawning()), state["time_to_die"]);
            assert_eq!(
                json!(world.in_logic_vector(system.stable_id())),
                state["logic"]
            );
            assert_eq!(json!(system.particles().len()), state["particle_count"]);
            assert!(system.alive() && !system.in_limbo() && system.particles().is_empty());
            assert!(
                system.owner_entity().is_none()
                    && system.target_ref().is_none()
                    && system.owner_house().is_none()
            );
            for key in ["owner", "target_object", "house"] {
                assert_eq!(state[key], json!(0));
                assert_eq!(expected["args"][key], json!(0));
            }
            assert_eq!(
                expected["rng_request_before"], expected["rng_request_after"],
                "selected stock SparkSys ctor has no RNG draws at this seam"
            );
            assert_eq!(
                expected["native_cursor_after"].as_u64().unwrap(),
                expected["native_cursor_before"].as_u64().unwrap() + 1
            );
        }
    }
    assert_eq!(
        signs.get(&4).unwrap(),
        &std::collections::BTreeSet::from([0, 1])
    );
    assert_eq!(
        signs.get(&7).unwrap(),
        &std::collections::BTreeSet::from([0, 1])
    );
}

/// Nodes (with their original house), the pip countdown and the victim's
/// link survive a save, and each retained state participates in the hash.
#[test]
fn mind_control_state_round_trips_and_is_hashed() {
    let rules = rules();
    let mut sim = sim(21);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.substrate
        .entities
        .update_capture_manager(yuri, |manager| {
            manager.set_overload_countdown_for_test(7);
            manager.set_overload_sound_played_for_test(true);
            // Declared nonzero persistence input; the real pulse above owns
            // natural initialization and expiry of this field.
            manager.set_overload_pip_countdown_for_test(5);
        });

    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "mind_control", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("snapshot")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("mind-control links resolve");
    assert_eq!(victims(&restored, yuri), [gi]);
    let americans = restored.interner.get("Americans").unwrap();
    let manager = restored
        .substrate
        .entities
        .get(yuri)
        .unwrap()
        .capture_manager()
        .unwrap();
    assert_eq!(manager.original_owner(gi), Some(americans));
    assert_eq!(
        (
            manager.overload_countdown(),
            manager.overload_sound_played(),
            manager.overload_pip_countdown(),
        ),
        (7, true, 5)
    );
    let entity = restored.substrate.entities.get(gi).unwrap();
    assert_eq!(entity.seldom.mind_control.controller(), Some(yuri));
    assert!(entity.seldom.mind_control.ring_anim().is_some());

    let linked = restored.state_hash();
    {
        let entity = restored.substrate.entities.get_mut(yuri).unwrap();
        entity
            .capture_manager_mut()
            .unwrap()
            .set_overload_pip_countdown_for_test(4);
    }
    assert_ne!(restored.state_hash(), linked, "the pip countdown is hashed");
    {
        let entity = restored.substrate.entities.get_mut(yuri).unwrap();
        entity
            .capture_manager_mut()
            .unwrap()
            .set_overload_pip_countdown_for_test(5);
    }
    assert_eq!(restored.state_hash(), linked);
    restored
        .substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .seldom
        .mind_control = Default::default();
    assert_ne!(restored.state_hash(), linked, "the victim link is hashed");
    *restored
        .substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .seldom
        .mind_control = MindControlLink::controlled_by_for_test(yuri);
    let without_ring = restored.state_hash();
    let entity = restored.substrate.entities.get_mut(yuri).unwrap();
    entity.capture_manager_mut().unwrap().pointer_expired(gi);
    assert_ne!(restored.state_hash(), without_ring, "the nodes are hashed");
}

/// ChangeOwner leaves an attack-move alone: only the MegaMission bodies,
/// the Foot constructor and PointerExpired write `Foot+0x5C4..+0x5D1`. Its
/// Enter_Idle_Mode asks RefreshMegaMission, which resumes the order with
/// Guard committed on the spot, but CaptureUnit then resets the captive's
/// orders to Guard (`vt+0x3D0` at `0x00471EA5`): it stands still with its
/// MegaMission kept. FreeUnit has no such reset, so the released object goes
/// on to the MegaDestination for its old owner.
#[test]
fn a_released_captive_resumes_its_attack_move() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::MissionType;
    let rules = rules();
    let mut sim = sim(33);
    // A human controller keeps its captive's orders (no DecideUnitFate roll).
    let yuri_house = sim.interner.intern("YuriCountry");
    sim.houses
        .get_mut(&yuri_house)
        .unwrap()
        .set_is_human_for_test(true);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let captive = sim.substrate.entities.get_mut(gi).unwrap();
    *captive.seldom.mega_mission = crate::sim::mission::mega_mission::MegaMission::attack_move(
        Some(crate::sim::combat::TargetKind::Cell(30, 30)),
    );
    // Its FootClass::AI has cleared Foot+6B3 since the Unlimbo (`0x004DA54E`).
    captive.mission_leaf.set_foot_idle_entry_latch(0);
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let (captive, captive_hot) = sim.substrate.entities.get_with_hot(gi).unwrap();
    assert!(captive.seldom.mega_mission.is_attack_move());
    assert_eq!(captive.navigation.nav_com(), None);
    assert_eq!(
        captive_hot.mission().effective().known(),
        Some(MissionType::Guard)
    );

    // Frames pass before the release; FootClass::AI clears Foot+6B3 again.
    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .mission_leaf
        .set_foot_idle_entry_latch(0);
    assert!(sim.free_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(owner(&sim, gi), "Americans");
    let (freed, freed_hot) = sim.substrate.entities.get_with_hot(gi).unwrap();
    assert!(freed.seldom.mega_mission.is_attack_move());
    assert_eq!(freed.navigation.nav_com(), Some(NavTargetRef::cell(30, 30)));
    assert_eq!(
        freed_hot.mission().effective().known(),
        Some(MissionType::Move)
    );
}

/// Techno6FA6F5 checks a carried bomb before CaptureManager471A50. A
/// naturally due fatal Ivan fuse must free the captives before the manager
/// can emit another overload pulse. Stock rules, four actual capture shots and all
/// intervening ordinary object/particle turns use their production owners.
#[test]
#[ignore = "slow; CI runs it"]
fn a_due_ivan_bomb_precedes_the_same_turn_mastermind_overload() {
    use crate::sim::arena_fixture::mastermind::{MindScene, spark_ids};

    let Some(mut scene) = MindScene::retail() else {
        return;
    };
    scene.capture_four_through_real_attacks();
    let rules = scene.rules().clone();
    let mind = scene.mind();
    // The native timer uses Frame > end (Bomb438A70), while the original
    // manager's countdown returns after decrementing a positive value.
    // Pick an attach frame that makes these existing clocks expire together;
    // do not replace either retained clock or supply a damage/ownership result.
    let fuse_visits = rules.combat_damage.ivan_timed_delay + 1;
    let cycle = rules.mind_control.overload_frames[1] + 1;
    let attach_countdown = fuse_visits % cycle;
    for _ in 0..=cycle {
        let controller = scene.simulation().entities().get(mind).unwrap();
        if controller.capture_manager().unwrap().overload_countdown() == attach_countdown {
            break;
        }
        scene.step();
    }
    let controller = scene.simulation().entities().get(mind).unwrap();
    assert_eq!(
        controller.capture_manager().unwrap().overload_countdown(),
        attach_countdown
    );
    let ivan = scene
        .simulation_mut_for_test()
        .spawn_object("IVAN", "Russians", 48, 48, 0, &rules)
        .expect("retail Ivan supplied at the existing Attach entry");
    scene
        .simulation_mut_for_test()
        .bomb_attach_for_test(ivan, Some(mind), &rules);
    assert!(scene.simulation().bombs.has_bomb(mind));

    for _ in 0..=fuse_visits {
        let sim = scene.simulation();
        let (controller, controller_status) = sim.entities().get_with_status(mind).unwrap();
        assert!(controller_status.is_object_alive());
        let expired = sim
            .bombs
            .record(mind)
            .unwrap()
            .expired(sim.session.binary_frame() as i32);
        if expired {
            assert_eq!(
                controller.capture_manager().unwrap().overload_countdown(),
                0
            );
            assert!(
                sim.substrate.entities.health(mind).unwrap().current()
                    <= rules.combat_damage.ivan_damage
            );
            let before = spark_ids(&scene);
            scene.step();
            assert!(
                !scene.simulation().entities().is_object_alive(mind),
                "the real Ivan blast must kill the controller"
            );
            let original_owner = scene.simulation().interner.get("Russians").unwrap();
            for victim in scene.targets() {
                let actor = scene.simulation().entities().get(victim).unwrap();
                assert_eq!(
                    actor.owner(),
                    original_owner,
                    "death must restore each captive"
                );
                assert!(!actor.seldom.mind_control.is_mind_controlled());
            }
            assert!(!scene.simulation().bomb_carriers().contains(&mind));
            let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
                "tools/spatial_oracle/capture_overload_techno_order.json",
            ))
            .unwrap();
            let native = native["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["input"]["name"] == "killing_bomb_frees_captures_before_visit")
                .unwrap();
            let expected_sparks = native["manager_events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|event| event.get("spark").is_some())
                .count();
            assert_eq!(
                spark_ids(&scene).difference(&before).count(),
                expected_sparks,
                "the fatal fuse must run before a due overload can create five SparkSys objects"
            );
            return;
        }
        scene.step();
    }
    panic!("the ordinary retained Ivan fuse never expired");
}

#[test]
fn control_link_timer_selection_ports_cleanup_and_snapshot_share_the_manager() {
    use crate::rules::art_data::ArtRegistry;
    use crate::sim::world::{FrameEffects, UninitContext};
    let input = IniFile::from_str(
        &RULES
            .replace(
                "[CombatDamage]",
                "[CombatDamage]\nMindControlAttackLineFrames=20",
            )
            .replace("[E1]", "[E1]\nLeptonMindControlOffset=90"),
    );
    let art = IniFile::from_str(
        "[MIND]\nPrimaryFireFLH=0,0,5\nAlternateFLH0=0,0,20\nAlternateFLH1=0,0,40\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&input, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let mut sim = sim(31);
    let house = sim.interner.get("YuriCountry").unwrap();
    sim.houses
        .get_mut(&house)
        .unwrap()
        .set_is_human_for_test(true);
    sim.session.set_binary_frame_for_test(100);
    let controller = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let first = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let second = spawn(&mut sim, &rules, "HTNK", "Russians", 14, 10);
    assert!(sim.capture_unit(
        controller,
        first,
        &rules,
        None,
        &mut FrameEffects::default()
    ));
    assert!(sim.capture_unit(
        controller,
        second,
        &rules,
        None,
        &mut FrameEffects::default()
    ));
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let lines = capture_link_coordinates(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        controller,
        &rules,
    );
    assert_eq!(lines.len(), 2);
    assert_eq!(
        (
            lines[0].from.z,
            lines[0].to.z,
            lines[1].from.z,
            lines[1].to.z
        ),
        (40, 70, 20, 90)
    );
    assert!(lines.iter().all(|line| line.owner == house));
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng,
        "read-only coordinates do not draw RNG"
    );
    sim.session.set_binary_frame_for_test(119);
    assert_eq!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .len(),
        2
    );
    let terrain = crate::map::resolved_terrain::test_grid(
        32,
        32,
        crate::map::resolved_terrain::test_clear_cell,
    );
    let mut file_world = sim.clone();
    file_world.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    file_world.install_resolved_terrain_for_new_map(terrain.clone());
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&file_world, 0, 0, "control links", 0);
    let saved = crate::sim::snapshot::GameSnapshot::load(&bytes).unwrap();
    assert_eq!(
        capture_link_coordinates(
            &saved.sim.substrate.entities,
            &saved.sim.interner,
            &saved.sim.terrain_objects,
            saved.sim.map.resolved_terrain.as_ref(),
            &saved.sim.map.shared_cell_dummy,
            saved.sim.session.binary_frame(),
            controller,
            &rules
        ),
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
    );
    // An exact checkpoint above preserves the visible line. An ordinary
    // player load restores the node references and expires its display timer.
    let (restored, _) = saved
        .restore_player_world(
            crate::sim::world::SnapshotProcessState::Live(&sim),
            &rules,
            terrain,
            Default::default(),
            crate::sim::snapshot::PlayerSaveCells::FixtureBaseline,
        )
        .unwrap();
    assert!(
        capture_link_coordinates(
            &restored.substrate.entities,
            &restored.interner,
            &restored.terrain_objects,
            restored.map.resolved_terrain.as_ref(),
            &restored.map.shared_cell_dummy,
            restored.session.binary_frame(),
            controller,
            &rules
        )
        .is_empty()
    );
    assert_eq!(
        restored
            .entities()
            .get(first)
            .unwrap()
            .seldom
            .mind_control
            .controller(),
        Some(controller),
    );
    sim.session.set_binary_frame_for_test(120);
    assert!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .is_empty()
    );
    sim.substrate.entities.set_selected_for_test(first, true);
    let selected = capture_link_coordinates(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        controller,
        &rules,
    );
    assert_eq!(selected.len(), 1);
    assert_eq!(
        selected[0].from.z, 20,
        "filtering must retain the original node port"
    );
    sim.substrate
        .entities
        .set_selected_for_test(controller, true);
    assert_eq!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .len(),
        2
    );
    sim.free_unit(
        controller,
        first,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .len(),
        1
    );
    sim.uninit_with_context(second, UninitContext::new(&rules));
    assert!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .is_empty()
    );
}

// --- Phobos mind-control enhancements -------------------------------------
// `MindControlSize=`, `MindControl.IgnoreSize=`, `MultiMindControl.ReleaseVictim=`,
// `MindControlLink.VisibleToHouse=`, `MindControlRangeLimit=` and the warhead
// `MindControl.Anim=` override. The stock fixture is patched only where a test
// needs the key.

fn enhanced_rules(replacements: &[(&str, &str)]) -> RuleSet {
    let mut text = RULES.to_owned();
    for (from, to) in replacements {
        assert!(text.contains(from), "fixture anchor {from:?}");
        text = text.replace(from, to);
    }
    rules_from(&text)
}

#[test]
fn mind_control_size_limits_finite_capacity_and_release_victim() {
    let rules = enhanced_rules(&[
        (
            "[HTNK]\nStrength=400\nSpeed=4\n",
            "[HTNK]\nStrength=400\nSpeed=4\nMindControlSize=2\n",
        ),
        (
            "[YAPSYT]\nStrength=1000\n",
            "[YAPSYT]\nStrength=1000\nMindControl.IgnoreSize=no\n",
        ),
    ]);
    {
        let mut sim = sim(7);
        let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 10, 10);
        let first = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
        let second = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
        let gi = spawn(&mut sim, &rules, "E1", "Americans", 13, 10);
        assert!(sim.capture_unit(tower, first, &rules, None, &mut FrameEffects::default()));
        assert_eq!(
            capture_effective_count(&sim.substrate.entities, &sim.interner, tower, &rules),
            Some(2)
        );
        assert!(
            !can_capture(
                &sim.substrate.entities,
                &sim.interner,
                sim.session.binary_frame(),
                tower,
                second,
                &rules
            ),
            "2 + 2 > 3"
        );
        assert!(
            can_capture(
                &sim.substrate.entities,
                &sim.interner,
                sim.session.binary_frame(),
                tower,
                gi,
                &rules
            ),
            "2 + 1 <= 3"
        );
        assert!(sim.capture_unit(tower, gi, &rules, None, &mut FrameEffects::default()));
        assert_eq!(
            capture_effective_count(&sim.substrate.entities, &sim.interner, tower, &rules),
            Some(3)
        );
        assert!(
            !can_capture(
                &sim.substrate.entities,
                &sim.interner,
                sim.session.binary_frame(),
                tower,
                second,
                &rules
            ),
            "full at size 3"
        );
    }

    let release = enhanced_rules(&[
        (
            "[HTNK]\nStrength=400\nSpeed=4\n",
            "[HTNK]\nStrength=400\nSpeed=4\nMindControlSize=2\n",
        ),
        (
            "[YAPSYT]\nStrength=1000\n",
            "[YAPSYT]\nStrength=1000\nMindControl.IgnoreSize=no\n\
             MultiMindControl.ReleaseVictim=yes\n",
        ),
    ]);
    let mut sim = sim(7);
    let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 10, 10);
    let first = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
    let second = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    assert!(sim.capture_unit(tower, first, &rules, None, &mut FrameEffects::default()));
    assert!(sim.capture_unit(tower, second, &release, None, &mut FrameEffects::default()));
    assert_eq!(
        victims(&sim, tower),
        vec![second],
        "ReleaseVictim frees the oldest node until the size fits"
    );
    assert_eq!(
        capture_effective_count(&sim.substrate.entities, &sim.interner, tower, &release),
        Some(2)
    );
}

#[test]
fn mind_control_range_limit_warhead_anim_and_link_visibility() {
    use crate::rules::phobos_shields::AffectedHouse;
    let rules = enhanced_rules(&[
        (
            "[CombatDamage]\nOverloadCount=3,6,10,50",
            "[Animations]\n0=MINDANIM\n[CombatDamage]\nOverloadCount=3,6,10,50",
        ),
        (
            "[Controller]\nMindControl=yes\n",
            "[Controller]\nMindControl=yes\nMindControl.Anim=MINDANIM\n",
        ),
        (
            "[MIND]\nStrength=500\n",
            "[MIND]\nStrength=500\nMindControlRangeLimit=1.5\n\
             MindControlLink.VisibleToHouse=allies\n",
        ),
    ]);
    assert_eq!(
        rules
            .warhead("Controller")
            .unwrap()
            .mind_control_anim
            .as_deref(),
        Some("MINDANIM")
    );
    let mut sim = sim(13);
    let controller = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let near = spawn(&mut sim, &rules, "E1", "Americans", 11, 10);
    let far = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let ring = rules
        .warhead("Controller")
        .unwrap()
        .mind_control_anim
        .as_deref();
    for victim in [near, far] {
        assert!(sim.capture_unit_with_ring(
            controller,
            victim,
            ring,
            0,
            &rules,
            None,
            &mut FrameEffects::default()
        ));
        assert!(
            sim.substrate
                .entities
                .get(victim)
                .unwrap()
                .seldom
                .mind_control
                .ring_anim()
                .is_some(),
            "the warhead MindControl.Anim supplies the ring"
        );
    }
    sim.apply_mind_control_range_limit(near, &rules, None, &mut FrameEffects::default());
    sim.apply_mind_control_range_limit(far, &rules, None, &mut FrameEffects::default());
    assert_eq!(
        victims(&sim, controller),
        vec![near],
        "only the victim beyond 1.5 cells is freed"
    );
    let links = capture_link_coordinates(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        controller,
        &rules,
    );
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].visible_to, AffectedHouse::ALLIES);
}

/// NPATCH #2969 (NPExt changelog item 68): an engineer capture of a
/// mind-controlled building dissolves the old controller's link, node and
/// +2CC house controller. Native TechnoChangeOwner7017A0 clears only +2E0.
fn npatch_an_engineer_capture_dissolves_a_buildings_mind_control_with(npatch: bool, fix: bool) {
    use crate::sim::command::{Command, CommandEnvelope, CommandSender};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules.clone();
    rules.set_npatch_fixes_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 79);
    let yuri = spawn(&mut sim, &rules, "YURIPR", "Americans", 10, 10);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Russians", 14, 10);
    let americans = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: yuri,
            target_id: plant,
        },
    ));
    let mut captured = false;
    for _ in 0..120 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), None, None, 67);
        if sim.entities().get(plant).unwrap().owner() == americans {
            captured = true;
            break;
        }
    }
    assert!(captured, "Yuri Prime captures the power plant");
    assert_eq!(
        sim.entities()
            .get(plant)
            .unwrap()
            .seldom
            .mind_control
            .controller(),
        Some(yuri)
    );
    assert_eq!(sim.capture_effective_count(yuri, &rules), Some(1));

    let engineer = spawn(&mut sim, &rules, "ENGINEER", "Russians", 13, 10);
    assert!(
        sim.apply_command_with_overlays(
            CommandSender::Player(None),
            "Russians",
            &Command::CaptureBuilding {
                engineer_id: engineer,
                target_building_id: plant,
            },
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_ok()
    );
    let russians = sim.interner.intern("Russians");
    let mut restored = false;
    for _ in 0..300 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), None, None, 67);
        if sim.entities().get(plant).unwrap().owner() == russians {
            restored = true;
            break;
        }
    }
    assert!(restored, "the engineer captures the building back");
    let building = sim.entities().get(plant).unwrap();
    assert_eq!(building.seldom.mind_control.controller(), None);
    assert!(building.seldom.mind_control.house_controller().is_none());
    assert_eq!(sim.capture_effective_count(yuri, &rules), Some(0));
}

#[test]
fn npatch_an_engineer_capture_dissolves_a_buildings_mind_control() {
    npatch_an_engineer_capture_dissolves_a_buildings_mind_control_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_an_engineer_capture_dissolves_a_buildings_mind_control() {
    npatch_an_engineer_capture_dissolves_a_buildings_mind_control_with(false, true);
}

#[test]
fn ra2_capture_requires_a_live_capture_manager() {
    let mut rules = rules();
    rules.set_ra2_for_test(true);
    let mut sim = sim(53);
    let controller = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let victim = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 10);
    sim.substrate
        .entities
        .get_mut(controller)
        .unwrap()
        .clear_capture_manager();

    assert!(!sim.capture_unit(
        controller,
        victim,
        &rules,
        None,
        &mut FrameEffects::default()
    ));
    assert_eq!(owner(&sim, victim), "Russians");
    assert!(
        sim.entities()
            .get(victim)
            .unwrap()
            .seldom
            .mind_control
            .controller()
            .is_none()
    );
}

/// game.exe `CaptureManagerClass::Capture @ 0x004680D1..0x004680F5` clears
/// the victim's target synchronously before queueing Guard (`vt+0x1D0(5, 1)`),
/// so a moving unit on Attack with a live target commences Guard on the
/// capture frame instead of failing `Ready_To_Commence`.
#[test]
fn ra2_capture_commences_guard_on_a_moving_attacking_victim() {
    let mut rules = rules_from(&RULES.replace(
        "[HTNK]\nStrength=400\nSpeed=4",
        "[HTNK]\nStrength=400\nSpeed=4\nROT=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}",
    ));
    rules.set_ra2_for_test(true);
    let mut sim = sim(53);
    let now = sim.session.binary_frame();
    let controller = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let victim = spawn(&mut sim, &rules, "HTNK", "Russians", 12, 10);
    let target = spawn(&mut sim, &rules, "E1", "YuriCountry", 14, 10);
    {
        let (_, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(victim)
            .unwrap();
        hot.mission_mut()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        hot.attack_target_mut()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target)));
        let body_facing = hot.body_facing_mut();
        let next = body_facing.destination().wrapping_add(0x4000);
        assert!(body_facing.set(next, now));
        assert!(body_facing.is_rotating(now));
    }

    assert!(sim.capture_unit(
        controller,
        victim,
        &rules,
        None,
        &mut FrameEffects::default()
    ));
    assert_eq!(sim.substrate.entities.attack_target_of(victim), None);
    assert_eq!(
        sim.substrate
            .entities
            .mission(victim)
            .unwrap()
            .current()
            .known(),
        Some(MissionType::Guard)
    );
}

/// game.exe `CaptureManagerClass::CanCapture @ 0x00467F80` checks only owner,
/// `ImmuneToPsionics=`, existing controller and invulnerability — omitting
/// gamemd's `Selling`/`Construction` gates in RA2 Mode.
#[test]
fn ra2_can_capture_matches_game_exe_gates() {
    let mut rules = rules();
    let mut sim = sim(53);
    let now = sim.session.binary_frame();
    let controller = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let building = spawn(&mut sim, &rules, "GAPOWR", "Russians", 14, 10);
    sim.substrate
        .entities
        .mission_mut_for_test(building)
        .unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Selling), 0);

    assert!(!can_capture(
        &sim.substrate.entities,
        &sim.interner,
        now,
        controller,
        building,
        &rules
    ));
    rules.set_ra2_for_test(true);
    assert!(can_capture(
        &sim.substrate.entities,
        &sim.interner,
        now,
        controller,
        building,
        &rules
    ));

    // Same-house, ImmuneToPsionics, already controlled, and invulnerable still refuse.
    let immune = spawn(&mut sim, &rules, "DOG", "Russians", 12, 10);
    assert!(!can_capture(
        &sim.substrate.entities,
        &sim.interner,
        now,
        controller,
        immune,
        &rules
    ));
    let friendly = spawn(&mut sim, &rules, "HTNK", "YuriCountry", 11, 10);
    assert!(!can_capture(
        &sim.substrate.entities,
        &sim.interner,
        now,
        controller,
        friendly,
        &rules
    ));
}

/// Phobos `MindControl.ThreatDelay=` (`[General]` `Valueable<int>`, default
/// 0; `[Warhead]` `Nullable<int>` falling back to the global): a newly
/// controlled victim's original side ignores it for automatic targeting until
/// `CurrentFrame + delay`, a berserk or non-allied scanner ignores the delay,
/// and a per-warhead explicit 0 suppresses a nonzero global.
#[test]
fn phobos_mind_control_threat_delay_capture_gate_and_warhead_override() {
    let capture_rules = |warhead_override: &str| {
        rules_from(
            &RULES
                .replace("[General]\n", "[General]\nMindControl.ThreatDelay=120\n")
                .replace(
                    "[Controller]\n",
                    &format!("[Controller]\n{warhead_override}"),
                ),
        )
    };
    let shoot = |rules: &RuleSet, sim: &mut Simulation, yuri: u64, victim: u64| {
        let warhead = sim.interner.intern("Controller");
        let payload = crate::sim::projectile::ProjectilePayload::new(1, warhead, None, false);
        let projectile_id = sim.substrate.allocate_stable_id();
        sim.mind_control_detonation(
            crate::sim::projectile::ProjectileDetonation {
                projectile_id,
                source_id: yuri,
                target: crate::sim::projectile::ProjectileTarget::Entity(victim),
                impact: crate::sim::projectile::ProjectileCoord::new(
                    10 * 256 + 128,
                    10 * 256 + 128,
                    0,
                ),
                payload,
                reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
            },
            rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
    };

    let rules = capture_rules("");
    assert!(rules.phobos());
    assert_eq!(rules.mind_control.mind_control_threat_delay, 120);
    assert_eq!(
        rules
            .warhead("Controller")
            .unwrap()
            .mind_control_threat_delay(),
        None
    );

    let mut sim = sim(0x7EAD);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session.set_binary_frame_for_test(1000);
    let victim = spawn(&mut sim, &rules, "E1", "Russians", 10, 10);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 30, 30);
    shoot(&rules, &mut sim, yuri, victim);
    assert_eq!(owner(&sim, victim), "YuriCountry");
    assert_eq!(
        sim.substrate
            .entities
            .get(victim)
            .unwrap()
            .seldom
            .mind_control
            .controlled_threat_frame(),
        1120
    );

    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    let victim_entity = sim.substrate.entities.get(victim).unwrap();
    assert!(
        crate::sim::combat::combat_targeting::mind_control_threat_blocked(
            &sim.substrate.entities,
            &sim.interner,
            Some(&sim.house_alliances),
            &rules,
            russians,
            false,
            victim_entity,
            1000,
        ),
        "the original owner is blocked"
    );
    assert!(
        !crate::sim::combat::combat_targeting::mind_control_threat_blocked(
            &sim.substrate.entities,
            &sim.interner,
            Some(&sim.house_alliances),
            &rules,
            americans,
            false,
            victim_entity,
            1000,
        ),
        "a non-allied scanner is not blocked"
    );
    assert!(
        !crate::sim::combat::combat_targeting::mind_control_threat_blocked(
            &sim.substrate.entities,
            &sim.interner,
            Some(&sim.house_alliances),
            &rules,
            russians,
            true,
            victim_entity,
            1000,
        ),
        "a berserk scanner is not blocked"
    );

    let local_zero = capture_rules("MindControl.ThreatDelay=0\n");
    assert_eq!(
        local_zero
            .warhead("Controller")
            .unwrap()
            .mind_control_threat_delay(),
        Some(0)
    );
    let mut zero_sim = self::sim(0x7EAE);
    crate::sim::arena_fixture::flat_ground(&mut zero_sim, &local_zero);
    zero_sim.session.set_binary_frame_for_test(1000);
    let zero_victim = spawn(&mut zero_sim, &local_zero, "E1", "Russians", 10, 10);
    let zero_yuri = spawn(&mut zero_sim, &local_zero, "YURI", "YuriCountry", 30, 30);
    shoot(&local_zero, &mut zero_sim, zero_yuri, zero_victim);
    assert_eq!(
        zero_sim
            .substrate
            .entities
            .get(zero_victim)
            .unwrap()
            .seldom
            .mind_control
            .controlled_threat_frame(),
        0,
        "a per-warhead 0 suppresses the global delay"
    );

    let mut off_rules = capture_rules("");
    off_rules.set_phobos_for_test(false);
    let mut off_sim = self::sim(0x7EAF);
    crate::sim::arena_fixture::flat_ground(&mut off_sim, &off_rules);
    off_sim.session.set_binary_frame_for_test(1000);
    let off_victim = spawn(&mut off_sim, &off_rules, "E1", "Russians", 10, 10);
    let off_yuri = spawn(&mut off_sim, &off_rules, "YURI", "YuriCountry", 30, 30);
    shoot(&off_rules, &mut off_sim, off_yuri, off_victim);
    assert_eq!(
        off_sim
            .substrate
            .entities
            .get(off_victim)
            .unwrap()
            .seldom
            .mind_control
            .controlled_threat_frame(),
        0,
        "the Phobos master switch off leaves the field untouched"
    );
}

#[test]
fn phobos_mind_control_threat_delay_does_not_hold_permanent_control() {
    let rules =
        rules_from(&RULES.replace("[General]\n", "[General]\nMindControl.ThreatDelay=120\n"));
    assert!(rules.phobos());
    let shoot = |rules: &RuleSet, sim: &mut Simulation, yuri: u64, victim: u64| {
        let warhead = sim.interner.intern("Controller");
        let payload = crate::sim::projectile::ProjectilePayload::new(1, warhead, None, false);
        let projectile_id = sim.substrate.allocate_stable_id();
        sim.mind_control_detonation(
            crate::sim::projectile::ProjectileDetonation {
                projectile_id,
                source_id: yuri,
                target: crate::sim::projectile::ProjectileTarget::Entity(victim),
                impact: crate::sim::projectile::ProjectileCoord::new(
                    10 * 256 + 128,
                    10 * 256 + 128,
                    0,
                ),
                payload,
                reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
            },
            rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
    };
    for ares in [false, true] {
        let mut rules = rules.clone();
        rules.set_ares_for_test(ares);
        let mut sim = self::sim(0x7EB0 + u64::from(ares));
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        sim.session.set_binary_frame_for_test(1000);
        let victim = spawn(&mut sim, &rules, "E1", "Russians", 10, 10);
        let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 30, 30);
        shoot(&rules, &mut sim, yuri, victim);
        let russians = sim.interner.intern("Russians");
        let yuri_owner = sim.interner.intern("YuriCountry");
        assert!(
            crate::sim::combat::combat_targeting::mind_control_threat_blocked(
                &sim.substrate.entities,
                &sim.interner,
                Some(&sim.house_alliances),
                &rules,
                russians,
                false,
                sim.substrate.entities.get(victim).unwrap(),
                1000,
            ),
            "temporary control records the threat delay first (ares={ares})"
        );
        let mut effects = crate::sim::world::FrameEffects::default();
        if ares {
            assert!(sim.ares_apply_perma_mc(victim, yuri_owner, false, &rules, None, &mut effects));
        } else {
            sim.perma_capture(victim, yuri_owner, &rules, None, &mut effects);
        }
        let entity = sim.substrate.entities.get(victim).unwrap();
        let link = &entity.seldom.mind_control;
        assert!(
            link.permanent(),
            "permanent control is recorded (ares={ares})"
        );
        assert_eq!(
            link.controller(),
            None,
            "permanent control has no controller"
        );
        assert_eq!(
            link.controlled_threat_frame(),
            0,
            "permanent control does not keep the temporary threat delay (ares={ares})"
        );
        assert!(
            !crate::sim::combat::combat_targeting::mind_control_threat_blocked(
                &sim.substrate.entities,
                &sim.interner,
                Some(&sim.house_alliances),
                &rules,
                russians,
                false,
                entity,
                1000,
            ),
            "the original owner may target a permanently controlled victim at once (ares={ares})"
        );
    }
}

#[test]
fn overload_and_convert_keys_parse_with_nullable_fallbacks() {
    let rules = enhanced_rules(&[
        ("[General]\n", "[General]\nConvert.ResetMindControl=yes\n"),
        (
            "[CombatDamage]\n",
            "[ParticleSystems]\n0=CustomSpark\n[CustomSpark]\nBehavesLike=Spark\nLifetime=5\n\
             [CombatDamage]\nOverload.ParticleSysCount=7\n",
        ),
        (
            "[MIND]\nStrength=500\n",
            "[MIND]\nStrength=500\n\
             Overload.Count=2,4\n\
             Overload.Damage=15,25\n\
             Overload.Frames=4,8\n\
             Overload.DeathSound=MindCleared\n\
             Overload.ParticleSys=CustomSpark\n\
             Overload.ParticleSysCount=3\n\
             Convert.ResetMindControl=no\n",
        ),
        (
            "[HTNK]\nStrength=400\nSpeed=4\n",
            "[HTNK]\nStrength=400\nSpeed=4\n\
             Overload.Count=<default>\n\
             Overload.DeathSound=none\n",
        ),
    ]);
    assert!(rules.phobos());
    assert!(rules.mind_control.convert_reset_mind_control);
    assert_eq!(rules.mind_control.overload_particle_system_count, 7);
    let category = crate::rules::object_type::ObjectCategory::Vehicle;
    let mind = rules.object_in_category(category, "MIND").unwrap();
    assert_eq!(mind.overload_count.as_deref(), Some([2, 4].as_slice()));
    assert_eq!(mind.overload_damage.as_deref(), Some([15, 25].as_slice()));
    assert_eq!(mind.overload_frames.as_deref(), Some([4, 8].as_slice()));
    assert_eq!(
        mind.overload_death_sound
            .as_ref()
            .and_then(Option::as_deref),
        Some("MindCleared")
    );
    assert_eq!(mind.overload_particle_sys.as_deref(), Some("CustomSpark"));
    assert_eq!(mind.overload_particle_sys_count, Some(3));
    assert_eq!(mind.convert_reset_mind_control, Some(false));
    assert_eq!(rules.overload_count_for(mind), &[2, 4]);
    assert_eq!(rules.overload_damage_for(mind), &[15, 25]);
    assert_eq!(rules.overload_frames_for(mind), &[4, 8]);
    assert_eq!(rules.overload_death_sound_for(mind), Some("MindCleared"));
    assert_eq!(
        rules.overload_particle_system_for(mind),
        Some("CustomSpark")
    );
    assert_eq!(rules.overload_particle_system_count_for(mind), 3);
    assert!(!rules.convert_reset_mind_control_for(mind));

    let htnk = rules.object_in_category(category, "HTNK").unwrap();
    assert_eq!(htnk.overload_count, None);
    assert_eq!(htnk.overload_death_sound, Some(None));
    assert_eq!(
        rules.overload_count_for(htnk),
        rules.mind_control.overload_count.as_slice()
    );
    assert_eq!(rules.overload_death_sound_for(htnk), None);
    assert_eq!(rules.overload_particle_system_count_for(htnk), 7);
    assert!(rules.convert_reset_mind_control_for(htnk));
}

#[test]
fn phobos_type_overload_uses_own_tables_sound_and_spark_count() {
    let text = RULES.replace(
        "[MIND]\nStrength=500",
        "[MIND]\nStrength=500\n\
         Overload.Count=1,2\n\
         Overload.Damage=10,20\n\
         Overload.Frames=2,3\n\
         Overload.DeathSound=MindCleared\n\
         Overload.ParticleSys=CustomSpark\n\
         Overload.ParticleSysCount=2\n",
    ) + "[ParticleSystems]\n0=CustomSpark\n[CustomSpark]\nBehavesLike=Spark\nLifetime=5\n";
    let rules = rules_from(&text);
    assert!(rules.phobos());
    let spark_type = rules
        .ps_type_id_by_name("CustomSpark")
        .expect("custom spark");
    let mut sim = sim(42);
    let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    assert_eq!(sim.substrate.entities.health(mind).unwrap().current(), 500);
    let nodes = |count: i64| -> Vec<ControlNode> {
        (0..count as u64)
            .map(|index| {
                ControlNode::new(900_000 + index, InternedId::default(), Default::default())
            })
            .collect()
    };
    let mut manager = CaptureManagerState::with_victims_for_test(3, true, &[]);
    manager.set_nodes_for_test(nodes(2));
    manager.set_overload_countdown_for_test(0);
    manager.set_overload_sound_played_for_test(false);
    sim.substrate
        .entities
        .get_mut(mind)
        .unwrap()
        .install_capture_manager(Box::new(manager));
    sim.scenario_rng = SimRng::new(77);
    let mut replay = sim.scenario_rng.clone();
    sim.capture_manager_update(
        mind,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate.entities.health(mind).unwrap().current(),
        480,
        "two captives select the second custom row (damage 20)"
    );
    let voices: Vec<Option<&str>> = sim
        .sound_events
        .iter()
        .map(|event| match event {
            SimSoundEvent::VocAt { sound_id, .. } => Some(sound_id.name_in(&rules)),
            _ => None,
        })
        .collect();
    assert_eq!(voices, vec![Some("MindCleared")]);
    let sparks: Vec<_> = sim
        .particle_systems()
        .iter()
        .map(|(_, system)| system.type_id())
        .collect();
    assert_eq!(sparks, vec![spark_type, spark_type]);
    for _ in 0..4 {
        replay.next_range_i32_inclusive(-200, 200);
    }
    // The surviving controller above row zero also draws its sideways lean.
    replay.next_range_i32_inclusive(0, 100);
    assert_eq!(
        sim.scenario_rng.state(),
        replay.state(),
        "two custom spark systems and the surviving controller's rock consume five draws"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(mind)
            .and_then(|entity| entity.capture_manager())
            .map(|manager| manager.overload_countdown()),
        Some(3)
    );
}

#[test]
fn stock_overload_without_spark_system_still_consumes_five_rng_pairs() {
    let rules = rules();
    assert!(!rules.phobos());
    let mut sim = sim(42);
    let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let nodes: Vec<ControlNode> = (0..6)
        .map(|index| ControlNode::new(900_000 + index, InternedId::default(), Default::default()))
        .collect();
    let mut manager = CaptureManagerState::with_victims_for_test(3, true, &[]);
    manager.set_nodes_for_test(nodes);
    manager.set_overload_countdown_for_test(0);
    manager.set_overload_sound_played_for_test(false);
    sim.substrate
        .entities
        .get_mut(mind)
        .unwrap()
        .install_capture_manager(Box::new(manager));
    sim.scenario_rng = SimRng::new(77);
    let mut replay = sim.scenario_rng.clone();
    sim.capture_manager_update(
        mind,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(sim.substrate.entities.health(mind).unwrap().current(), 450);
    assert!(
        sim.particle_systems().is_empty(),
        "the fixture has no spark system"
    );
    for _ in 0..10 {
        replay.next_range_i32_inclusive(-200, 200);
    }
    replay.next_range_i32_inclusive(0, 100);
    assert_eq!(
        sim.scenario_rng.state(),
        replay.state(),
        "stock overload draws five spark pairs plus the rock lean even with no spark system"
    );

    let off = rules_from(
        &RULES
            .replace("[General]\n", "[General]\nPhobos=no\n")
            .replace(
                "[CombatDamage]\n",
                "[CombatDamage]\nOverload.ParticleSysCount=7\n",
            ),
    );
    assert!(!off.phobos(), "[General] Phobos=no keeps Phobos off");
    let off_mind = off
        .object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, "MIND")
        .unwrap();
    assert_eq!(
        off.overload_particle_system_count_for(off_mind),
        5,
        "stock ignores the Phobos count while the switch is off"
    );
}

#[test]
fn new_multi_uses_runtime_phobos_ignore_size_and_allows_infinite_single_slot() {
    let stock = rules();
    assert!(!stock.phobos());
    let stock_mind = stock
        .object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, "MIND")
        .unwrap();
    let stock_facts =
        CaptureControllerFacts::new_multi(InternedId::default(), stock_mind, &stock).unwrap();
    assert!(stock_facts.ignore_size);

    let phobos = enhanced_rules(&[
        (
            "[MIND]\nStrength=500\n",
            "[MIND]\nStrength=500\nMindControl.IgnoreSize=no\n",
        ),
        (
            "[MultipleMindControlTank]\nDamage=3\nROF=10\n",
            "[MultipleMindControlTank]\nDamage=1\nROF=10\n",
        ),
    ]);
    assert!(phobos.phobos());
    let mind = phobos
        .object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, "MIND")
        .unwrap();
    let facts = CaptureControllerFacts::new_multi(InternedId::default(), mind, &phobos)
        .expect("infinite single-slot mind control stays multi-target under Phobos");
    assert_eq!(facts.max_control, 1);
    assert!(facts.infinite);
    assert!(
        !facts.ignore_size,
        "runtime MindControl.IgnoreSize=no must reach the commander facts"
    );
}

#[test]
fn control_limit_reads_runtime_phobos_range_limit() {
    let category = crate::rules::object_type::ObjectCategory::Vehicle;
    let stock = rules();
    assert!(!stock.phobos());
    let stock_mind = stock.object_in_category(category, "MIND").unwrap();
    assert_eq!(
        crate::sim::commander_bridge::control_limit(&stock, stock_mind),
        0
    );

    let off = rules_from(
        &RULES
            .replace("[General]\n", "[General]\nPhobos=no\n")
            .replace(
                "[MIND]\nStrength=500\n",
                "[MIND]\nStrength=500\nMindControlRangeLimit=1.5\n",
            ),
    );
    assert!(!off.phobos());
    let off_mind = off.object_in_category(category, "MIND").unwrap();
    assert_eq!(
        crate::sim::commander_bridge::control_limit(&off, off_mind),
        0
    );

    let on = rules_from(&RULES.replace(
        "[MIND]\nStrength=500\n",
        "[MIND]\nStrength=500\nMindControlRangeLimit=1.5\n",
    ));
    assert!(on.phobos());
    let on_mind = on.object_in_category(category, "MIND").unwrap();
    assert!(on_mind.mind_control_range_limit > 0);
    assert_eq!(
        crate::sim::commander_bridge::control_limit(&on, on_mind),
        on_mind.mind_control_range_limit
    );
}

#[test]
fn convert_reset_mind_control_rebuilds_limits_and_frees_excess() {
    let reset_rules = enhanced_rules(&[
        (
            "[MIND]\nStrength=500\n",
            "[MIND]\nStrength=500\nConvert.ResetMindControl=yes\n",
        ),
        (
            "[HTNK]\nStrength=400\nSpeed=4\n",
            "[HTNK]\nStrength=400\nSpeed=4\n\
             Secondary=MindControl\n\
             Convert.ResetMindControl=yes\n",
        ),
        (
            "[VehicleTypes]\n0=MIND\n1=HTNK\n2=AMCV\n3=TRNS\n",
            "[VehicleTypes]\n0=MIND\n1=HTNK\n2=AMCV\n3=TRNS\n4=EMPTYV\n",
        ),
        (
            "[MindControl]\n",
            "[EMPTYV]\nStrength=400\nSpeed=4\n[MindControl]\n",
        ),
    ]);
    assert!(reset_rules.phobos());
    let target = |id: &str| crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: id.to_owned(),
    };
    let build_sim = sim;
    let mut sim = build_sim(9);
    let mind = spawn(&mut sim, &reset_rules, "MIND", "YuriCountry", 10, 10);
    let victims_ids = [
        spawn(&mut sim, &reset_rules, "E1", "Americans", 11, 10),
        spawn(&mut sim, &reset_rules, "E1", "Americans", 12, 10),
        spawn(&mut sim, &reset_rules, "E1", "Americans", 13, 10),
    ];
    for victim in victims_ids {
        assert!(sim.capture_unit(
            mind,
            victim,
            &reset_rules,
            None,
            &mut FrameEffects::default()
        ));
    }
    assert_eq!(victims(&sim, mind), victims_ids.to_vec());
    assert!(sim.convert_techno_type(
        mind,
        &target("HTNK"),
        &reset_rules,
        &mut FrameEffects::default()
    ));
    let manager = sim
        .substrate
        .entities
        .get(mind)
        .and_then(|entity| entity.capture_manager())
        .expect("converted type with a mind-control weapon keeps a manager");
    assert_eq!(manager.max_control(), 1);
    assert!(!manager.infinite());
    assert_eq!(
        victims(&sim, mind),
        vec![victims_ids[0]],
        "newest excess nodes are released first"
    );
    assert!(sim.convert_techno_type(
        mind,
        &target("EMPTYV"),
        &reset_rules,
        &mut FrameEffects::default()
    ));
    assert!(
        sim.substrate
            .entities
            .get(mind)
            .and_then(|entity| entity.capture_manager())
            .is_none(),
        "a converted type without a mind-control weapon drops the manager"
    );
    assert!(victims(&sim, mind).is_empty());

    let keep_rules = enhanced_rules(&[
        (
            "[MIND]\nStrength=500\n",
            "[MIND]\nStrength=500\nConvert.ResetMindControl=no\n",
        ),
        (
            "[HTNK]\nStrength=400\nSpeed=4\n",
            "[HTNK]\nStrength=400\nSpeed=4\nSecondary=MindControl\n",
        ),
    ]);
    assert!(keep_rules.phobos());
    let mut keep_sim = build_sim(11);
    let keep_mind = spawn(&mut keep_sim, &keep_rules, "MIND", "YuriCountry", 10, 10);
    let first = spawn(&mut keep_sim, &keep_rules, "E1", "Americans", 11, 10);
    let second = spawn(&mut keep_sim, &keep_rules, "E1", "Americans", 12, 10);
    assert!(keep_sim.capture_unit(
        keep_mind,
        first,
        &keep_rules,
        None,
        &mut FrameEffects::default()
    ));
    assert!(keep_sim.capture_unit(
        keep_mind,
        second,
        &keep_rules,
        None,
        &mut FrameEffects::default()
    ));
    assert!(keep_sim.convert_techno_type(
        keep_mind,
        &target("HTNK"),
        &keep_rules,
        &mut FrameEffects::default()
    ));
    let manager = keep_sim
        .substrate
        .entities
        .get(keep_mind)
        .and_then(|entity| entity.capture_manager())
        .expect("manager stays when reset is off");
    assert_eq!(manager.max_control(), 3);
    assert!(manager.infinite());
    assert_eq!(victims(&keep_sim, keep_mind), vec![first, second]);
}

#[test]
fn phobos_overload_without_controller_type_uses_stock_semantics() {
    let phobos_rules = RULES.replace(
        "[General]\nAICaptureNormal",
        "[General]\nPhobos=yes\nAICaptureNormal",
    );
    let stock_tables = phobos_rules.clone();
    let non_monotonic = phobos_rules
        .replace("OverloadCount=3,6,10,50", "OverloadCount=10,5")
        .replace("OverloadDamage=0,50,100,500", "OverloadDamage=20,50")
        .replace("OverloadFrames=30,60,60,60", "OverloadFrames=30,60");
    for (name, text, nodes, expected_damage, expected_index, expected_frames, expected_magnitude) in [
        (
            "index 1 keeps stock rock and five spark draws",
            stock_tables,
            4usize,
            50,
            1usize,
            60,
            0x3c75_c28fu32,
        ),
        (
            "non-monotonic global counts keep the stock first-crossing row",
            non_monotonic,
            8,
            20,
            0,
            30,
            0,
        ),
    ] {
        let rules = rules_from(&text);
        assert!(rules.phobos());
        let mut sim = sim(49);
        let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
        let missing_type = sim.interner.intern("MISSINGOVERLOADTYPE");
        sim.substrate
            .entities
            .get_mut(mind)
            .unwrap()
            .set_type_ref_for_test(missing_type);
        let control_nodes: Vec<ControlNode> = (0..nodes)
            .map(|index| {
                ControlNode::new(
                    900_000 + index as u64,
                    InternedId::default(),
                    Default::default(),
                )
            })
            .collect();
        let mut manager = CaptureManagerState::with_victims_for_test(3, true, &[]);
        manager.set_nodes_for_test(control_nodes);
        manager.set_overload_countdown_for_test(0);
        manager.set_overload_sound_played_for_test(false);
        sim.substrate
            .entities
            .get_mut(mind)
            .unwrap()
            .install_capture_manager(Box::new(manager));
        sim.scenario_rng = SimRng::new(97);
        let mut replay = sim.scenario_rng.clone();
        let hit = capture_overload_hit(&mut sim.substrate, &mut sim.interner, mind, &rules)
            .expect("missing type still resolves the global overload row");
        assert_eq!(
            hit.event.damage, expected_damage,
            "{name}: stock row damage"
        );
        assert_eq!(
            hit.index, expected_index,
            "{name}: stock first-crossing row"
        );
        capture_overload_aftermath(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &sim.map,
            &mut sim.alpha_shapes,
            mind,
            hit,
            &rules,
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(mind)
                .unwrap()
                .capture_manager()
                .unwrap()
                .overload_countdown(),
            expected_frames,
            "{name}: stock frames apply"
        );
        let rate = sim
            .substrate
            .entities
            .rocking(mind)
            .map_or(0, |state| state.native_bits()[2]);
        assert_eq!(
            rate & 0x7fff_ffff,
            expected_magnitude,
            "{name}: stock rock rate"
        );
        for _ in 0..5 {
            replay.next_range_i32_inclusive(-200, 200);
            replay.next_range_i32_inclusive(-200, 200);
        }
        if expected_magnitude != 0 {
            replay.next_range_i32_inclusive(0, 100);
        }
        assert_eq!(
            sim.scenario_rng.state(),
            replay.state(),
            "{name}: stock draws five spark pairs (and a lean only with rock)"
        );
    }
}

#[test]
fn phobos_overload_uses_raw_row_and_clamps_short_tables() {
    for counts in ["1", "1,2"] {
        let text = RULES.replace(
            "[MIND]\nStrength=500",
            &format!(
                "[MIND]\nStrength=500\n\
                 Overload.Count={counts}\n\
                 Overload.Damage=10\n\
                 Overload.Frames=4\n\
                 Overload.ParticleSysCount=0\n"
            ),
        );
        let rules = rules_from(&text);
        assert!(rules.phobos());
        let mut sim = sim(43);
        let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
        let nodes: Vec<ControlNode> = (0..3)
            .map(|index| {
                ControlNode::new(900_000 + index, InternedId::default(), Default::default())
            })
            .collect();
        let mut manager = CaptureManagerState::with_victims_for_test(3, true, &[]);
        manager.set_nodes_for_test(nodes);
        manager.set_overload_countdown_for_test(0);
        manager.set_overload_sound_played_for_test(false);
        sim.substrate
            .entities
            .get_mut(mind)
            .unwrap()
            .install_capture_manager(Box::new(manager));
        sim.scenario_rng = SimRng::new(91);
        let mut replay = sim.scenario_rng.clone();
        sim.capture_manager_update(
            mind,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate.entities.health(mind).unwrap().current(),
            490,
            "{counts}: short Damage/Frames lists clamp to their last row"
        );
        let entity = sim.substrate.entities.get(mind).unwrap();
        let rate = sim
            .substrate
            .entities
            .rocking(mind)
            .map_or(0, |state| state.native_bits()[2]);
        let expected_magnitude = if counts == "1" {
            0x3cf5_c28f
        } else {
            0x3c75_c28f
        };
        assert_eq!(
            rate & 0x7fff_ffff,
            expected_magnitude,
            "{counts}: Phobos raw tier one uses 0.03; raw tier beyond the table uses 0.015"
        );
        assert_eq!(
            entity.capture_manager().unwrap().overload_countdown(),
            4,
            "{counts}: short Frames list clamps to its last row"
        );
        replay.next_range_i32_inclusive(0, 100);
        assert_eq!(
            sim.scenario_rng.state(),
            replay.state(),
            "{counts}: no particle systems, one lean draw"
        );
    }
}

#[test]
fn phobos_overload_rock_skips_limbo_and_sinking_controllers() {
    let text = RULES.replace(
        "[MIND]\nStrength=500",
        "[MIND]\nStrength=500\n\
         Overload.Count=1\n\
         Overload.Damage=10\n\
         Overload.Frames=4\n\
         Overload.ParticleSysCount=0\n",
    );
    let rules = rules_from(&text);
    assert!(rules.phobos());
    for state in ["limbo", "sinking"] {
        let mut sim = sim(47);
        let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
        let nodes: Vec<ControlNode> = (0..2)
            .map(|index| {
                ControlNode::new(900_000 + index, InternedId::default(), Default::default())
            })
            .collect();
        let mut manager = CaptureManagerState::with_victims_for_test(3, true, &[]);
        manager.set_nodes_for_test(nodes);
        manager.set_overload_countdown_for_test(0);
        manager.set_overload_sound_played_for_test(false);
        sim.substrate
            .entities
            .get_mut(mind)
            .unwrap()
            .install_capture_manager(Box::new(manager));
        match state {
            "limbo" => {
                sim.substrate
                    .entities
                    .status_mut_for_test(mind)
                    .unwrap()
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(true);
            }
            "sinking" => {
                *sim.substrate.entities.get_mut(mind).unwrap().sinking_mut() =
                    crate::sim::world::SinkingState::active_for_test();
            }
            _ => unreachable!(),
        }
        sim.scenario_rng = SimRng::new(93);
        let before = sim.scenario_rng.clone();
        sim.capture_manager_update(
            mind,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.scenario_rng.state(),
            before.state(),
            "{state}: Phobos rock guard skips the RandomRanged(0, 100) draw"
        );
        let rate = sim
            .substrate
            .entities
            .rocking(mind)
            .map_or(0, |state| state.native_bits()[2]);
        assert_eq!(
            rate & 0x7fff_ffff,
            0,
            "{state}: no sideways rock is written"
        );
    }
}

#[test]
fn convert_reset_mind_control_gates_on_effective_count_and_clears_zero_capacity() {
    let target = |id: &str| crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: id.to_owned(),
    };
    let build_sim = sim;
    let rules = enhanced_rules(&[
        (
            "[MIND]\nStrength=500",
            "[MIND]\nStrength=500\nConvert.ResetMindControl=yes",
        ),
        ("[MindControl]\nDamage=1", "[MindControl]\nDamage=2"),
        (
            "[HTNK]\nStrength=400\nSpeed=4",
            "[HTNK]\nStrength=400\nSpeed=4\nSecondary=MindControl\nMindControl.IgnoreSize=no",
        ),
        (
            "[E1]\nStrength=125",
            "[E1]\nStrength=125\nMindControlSize=0",
        ),
    ]);
    let mut sim = build_sim(17);
    let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let captured: Vec<u64> = (0..3)
        .map(|index| spawn(&mut sim, &rules, "E1", "Americans", 11 + index as u16, 10))
        .collect();
    for &victim in &captured {
        assert!(sim.capture_unit(mind, victim, &rules, None, &mut FrameEffects::default()));
    }
    assert!(sim.convert_techno_type(mind, &target("HTNK"), &rules, &mut FrameEffects::default()));
    let manager = sim
        .substrate
        .entities
        .get(mind)
        .unwrap()
        .capture_manager()
        .unwrap();
    assert_eq!(manager.max_control(), 2);
    assert!(!manager.infinite());
    assert_eq!(
        victims(&sim, mind),
        captured,
        "effective count 0 <= 2 skips the index loop even with 3 nodes"
    );

    let zero_rules = enhanced_rules(&[
        (
            "[MIND]\nStrength=500",
            "[MIND]\nStrength=500\nConvert.ResetMindControl=yes",
        ),
        (
            "[HTNK]\nStrength=400\nSpeed=4",
            "[HTNK]\nStrength=400\nSpeed=4\nSecondary=ZeroMind",
        ),
        (
            "[Controller]\nMindControl=yes",
            "[ZeroMind]\nDamage=0\nROF=10\nRange=6\nSpeed=100\n\
             InfiniteMindControl=yes\nProjectile=PsychicControl\nWarhead=Controller\n\
             [Controller]\nMindControl=yes",
        ),
    ]);
    let mut zero_sim = build_sim(19);
    let zero_mind = spawn(&mut zero_sim, &zero_rules, "MIND", "YuriCountry", 10, 10);
    let first = spawn(&mut zero_sim, &zero_rules, "E1", "Americans", 11, 10);
    let second = spawn(&mut zero_sim, &zero_rules, "E1", "Americans", 12, 10);
    for victim in [first, second] {
        assert!(zero_sim.capture_unit(
            zero_mind,
            victim,
            &zero_rules,
            None,
            &mut FrameEffects::default()
        ));
    }
    assert!(zero_sim.convert_techno_type(
        zero_mind,
        &target("HTNK"),
        &zero_rules,
        &mut FrameEffects::default()
    ));
    assert!(victims(&zero_sim, zero_mind).is_empty());
    assert!(
        zero_sim
            .substrate
            .entities
            .get(zero_mind)
            .unwrap()
            .capture_manager()
            .is_none()
    );
    assert_eq!(owner(&zero_sim, first), "Americans");
    assert_eq!(owner(&zero_sim, second), "Americans");
}

#[test]
fn convert_mind_control_capacity_reads_wasm_module_weapon_override() {
    let rules = enhanced_rules(&[(
        "[MIND]\nStrength=500",
        "[MIND]\nStrength=500\nConvert.ResetMindControl=yes",
    )]);
    assert!(rules.phobos());
    let mut sim = sim(23);
    let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    assert!(
        sim.substrate
            .entities
            .get(mind)
            .unwrap()
            .capture_manager()
            .is_some()
    );
    let module_weapon = i64::from(rules.weapon_index("MultipleMindControlTank").unwrap());
    let mut effects = FrameEffects::default();
    sim.add_module_modifier(
        &rules,
        &mut effects,
        crate::sim::ext_state::Modifier {
            target: mind,
            stat: crate::sim::ext_state::Stat::PrimaryWeapon,
            op: crate::sim::ext_state::ModifierOp::Override,
            value: module_weapon,
            expires: None,
            source: 0,
            group: 0,
            origin: crate::sim::ext_state::ModuleSource::Mod,
        },
    )
    .expect("module weapon modifier installs");
    let target = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: "HTNK".to_owned(),
    };
    assert!(sim.convert_techno_type(mind, &target, &rules, &mut effects));
    let manager = sim
        .substrate
        .entities
        .get(mind)
        .unwrap()
        .capture_manager()
        .expect("module mind-control weapon keeps the manager");
    assert_eq!(manager.max_control(), 3);
    assert!(manager.infinite());
}

#[test]
fn phobos_free_unit_sends_defeated_original_house_victim_to_neutral() {
    let rules = enhanced_rules(&[(
        "[MIND]\nStrength=500",
        "[MIND]\nStrength=500\nMindControlSize=2",
    )]);
    let mut sim = sim(53);
    let neutral = sim.interner.intern("Neutral");
    sim.houses
        .register(HouseState::new(neutral, 3, None, false, 0, 10));
    let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let victim = spawn(&mut sim, &rules, "E1", "Americans", 11, 10);
    assert!(sim.capture_unit(mind, victim, &rules, None, &mut FrameEffects::default()));
    let americans = sim.interner.get("Americans").expect("Americans");
    sim.houses
        .get_mut(&americans)
        .expect("Americans house")
        .set_is_defeated_for_test(true);
    assert!(sim.free_unit(mind, victim, &rules, None, &mut FrameEffects::default()));
    assert_eq!(owner(&sim, victim), "Neutral");
}
