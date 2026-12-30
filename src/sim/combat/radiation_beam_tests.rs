//! Ordinary retail firing and original Techno6FD620 copied mode0/1 births.
//! The native component supplies declared inputs and independent expected
//! fields; the production FLH/depth owners remain the only implementation.

use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::RetailBattleRules;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::Command;
use crate::sim::components::DriveCoord;
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
use crate::sim::rng::SimRng;
use crate::sim::vision::FogState;
use crate::sim::world::{LifecycleOutput, Simulation};
use serde_json::Value;

use super::radiation_beam::CopiedBeamMode;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

fn native() -> &'static Value {
    crate::test_fixture::json("tools/procedural_drawing_oracle/rad_beam.json")
}

fn native_chrono() -> &'static Value {
    crate::test_fixture::json("tools/procedural_drawing_oracle/chrono_beam.json")
}

fn integer(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| integer(&value[axis]))
}

fn rgb(value: &Value) -> [u8; 3] {
    std::array::from_fn(|channel| u8::try_from(integer(&value[channel])).unwrap())
}

fn coordinate(value: &Value) -> ProjectileCoord {
    let [x, y, z] = xyz(value);
    ProjectileCoord::new(x, y, z)
}

fn retail_for_map(name: &str) -> Option<RetailBattleRules> {
    let map = crate::test_fixture::checkout_root()
        .join("tools/procedural_drawing_oracle/rad_beam")
        .join(name);
    crate::rules::retail_ini_fixture::retail_battle_rules_for_map(map.to_str().unwrap())
}

fn retail() -> Option<RetailBattleRules> {
    retail_for_map("ordinary-deso-radbeam.map")
}

#[test]
fn omitted_rad_color_uses_the_original_black_constructor_default() {
    // Rules665663 zeroes EBX;6677EF/F5/FB seed the three bytes. Physical
    // stock green is an explicit Radiation/RadColor read, not this default.
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str("")).expect("default rules");
    assert_eq!(rules.radiation.color, (0, 0, 0));
    assert_eq!(
        [
            rules.radiation.color.0,
            rules.radiation.color.1,
            rules.radiation.color.2
        ],
        rgb(&native()["inputs"]["constructor"]["rad_color"]),
        "original Rules constructor"
    );
    // Only the two missing-key controls belong to this constructor-default
    // regression. Ordered retained-value histories remain a separate owner.
    for row in native()["color_controls"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        if !matches!(name, "absent_section" | "present_missing_key") {
            continue;
        }
        let rules = RuleSet::from_ini(&crate::test_fixture::ini_sections(&row["sections"]))
            .expect("declared native color input");
        assert_eq!(
            [
                rules.radiation.color.0,
                rules.radiation.color.1,
                rules.radiation.color.2
            ],
            rgb(&row["rgb"]),
            "{name} native current constructor default"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_cleg_first_attack_emits_a_copied_chrono_beam() {
    let Some(retail) = retail_for_map("ordinary-cleg-chrono.map") else {
        return;
    };
    let rules = &retail.rules;
    let cleg = rules.object("CLEG").expect("retail CLEG");
    assert_eq!(cleg.primary(), Some("NeutronRifle"));
    let weapon = rules.weapon("NeutronRifle").unwrap();
    assert!(weapon.is_rad_beam);
    assert!(!weapon.is_laser && !weapon.is_electric_bolt);
    assert!(
        rules
            .warhead(weapon.warhead.as_deref().unwrap())
            .unwrap()
            .temporal
    );

    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0xC30C_1E60);
    sim.fog = FogState::new(32, 32);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let source = sim
        .spawn_object("CLEG", "Americans", 16, 16, 64, rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 20, 16, 192, rules)
        .unwrap();
    sim.fog.mark_visible_for_owner(owner, 20, 16);
    let (actor, actor_core) = sim.substrate.entities.get_with_core(source).unwrap();
    assert_eq!(actor_core.health().current(), cleg.strength);
    assert_eq!(
        sim.substrate.entities.temporal(source).warp_target(),
        None,
        "first shot has no held target"
    );
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: source,
            target_id: target,
        },
        Some(rules)
    ));
    sim.lifecycle_outputs.clear_for_test();
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for _ in 0..32 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if let Some(shot) = sim
            .fire_events
            .iter()
            .find(|shot| shot.attacker_id == source)
        {
            assert_eq!(sim.interner.resolve(shot.weapon_id), "NeutronRifle");
            let beams: Vec<_> = sim
                .lifecycle_outputs
                .iter()
                .filter_map(|output| {
                    if let LifecycleOutput::RadiationBeamCreated(birth) = output {
                        Some(birth)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(
                beams.len(),
                1,
                "native Infantry51DF60/FireAt6FF5B7 creates mode1 on the first ordinary Temporal shot"
            );
            let beam = beams[0];
            assert_ne!(beam.from, beam.to);
            assert_eq!(
                beam.color,
                [128, 200, 255],
                "physical AudioVisual/ChronoBeamColor"
            );
            assert_eq!(beam.duration, 15);
            assert_eq!(beam.amplitude.bits(), 40.0_f64.to_bits());
            return;
        }
    }
    panic!("ordinary in-range retail CLEG did not fire within32 ticks");
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_deso_selected_readers_match_the_native_mode0_inputs() {
    let Some(retail) = retail() else {
        return;
    };
    let rules = &retail.rules;
    let expected = &native()["inputs"]["final"];
    assert_eq!(
        [
            rules.radiation.color.0,
            rules.radiation.color.1,
            rules.radiation.color.2
        ],
        rgb(&expected["rad_color"])
    );
    assert_selected_inputs(rules, "DESO", &expected["deso"], expected);
}

#[test]
fn retail_cleg_selected_readers_match_the_native_mode1_inputs() {
    let Some(retail) = retail_for_map("ordinary-cleg-chrono.map") else {
        return;
    };
    let expected = &native_chrono()["inputs"]["final"];
    let cleg = retail.rules.object("CLEG").unwrap();
    assert_eq!(
        cleg.locomotor,
        crate::rules::locomotor_type::LocomotorKind::Teleport,
        "native-read GUID selects the declared Teleport718000 component"
    );
    assert_eq!(
        cleg.teleporter,
        expected["cleg"]["teleporter"].as_bool().unwrap()
    );
    assert_eq!(
        retail.rules.general.chrono_beam_color,
        rgb(&expected["chrono_beam_color"])
    );
    assert_selected_inputs(&retail.rules, "CLEG", &expected["cleg"], expected);
}

fn assert_selected_inputs(rules: &RuleSet, actor: &str, type_fields: &Value, expected: &Value) {
    let object = rules.object(actor).unwrap();
    assert_eq!(object.primary(), type_fields["primary"].as_str());
    assert_eq!(
        object.elite_primary(),
        type_fields["elite_primary"].as_str()
    );
    assert_eq!(object.strength, integer(&type_fields["strength"]));
    let art = super::fire_coord::firer_art(rules, object).unwrap();
    assert_eq!(
        <[i32; 3]>::from(object.weapon_flh(0, false)),
        xyz(&type_fields["primary_flh"])
    );
    assert_eq!(art.turret_offset[0], integer(&type_fields["turret_offset"]));
    for (name, expected) in expected["weapons"].as_object().unwrap() {
        let weapon = rules.weapon(name).unwrap();
        assert_eq!(weapon.damage, integer(&expected["damage"]), "{name} Damage");
        assert_eq!(
            weapon.range_leptons,
            integer(&expected["range"]),
            "{name} Range"
        );
        assert_eq!(
            weapon.projectile.as_deref(),
            expected["projectile"].as_str(),
            "{name} Projectile"
        );
        assert_eq!(
            weapon.warhead.as_deref(),
            expected["warhead"].as_str(),
            "{name} Warhead"
        );
        assert_eq!(
            weapon.is_laser,
            expected["is_laser"].as_bool().unwrap(),
            "{name} IsLaser"
        );
        assert_eq!(
            weapon.is_electric_bolt,
            expected["is_electric_bolt"].as_bool().unwrap(),
            "{name} IsElectricBolt"
        );
        assert_eq!(
            weapon.is_rad_beam,
            expected["is_rad_beam"].as_bool().unwrap(),
            "{name} IsRadBeam"
        );
        assert_eq!(
            weapon.is_rad_eruption,
            expected["is_rad_eruption"].as_bool().unwrap(),
            "{name} IsRadEruption"
        );
    }
    for (name, expected) in expected["warheads"].as_object().unwrap() {
        let warhead = rules.warhead(name).unwrap();
        assert_eq!(
            warhead.temporal,
            expected["temporal"].as_bool().unwrap(),
            "{name} Temporal"
        );
        assert_eq!(
            warhead.radiation,
            expected["radiation"].as_bool().unwrap(),
            "{name} Radiation"
        );
    }
}

fn place_native_actor(
    sim: &mut Simulation,
    rules: &RuleSet,
    actor: &str,
    owner: &str,
    at: &Value,
) -> u64 {
    let [x, y, z] = xyz(at);
    let id = sim
        .spawn_object(actor, owner, (x / 256) as u16, (y / 256) as u16, 0, rules)
        .unwrap();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .position
        .put_location(DriveCoord { x, y, z });
    id
}

fn eruption_rules() -> Option<RetailBattleRules> {
    crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&IniFile::from_str(
        "[DESO]\nPrimary=RadEruptionWeapon\n\n[RadEruptionWeapon]\nIsRadEruption=yes\nAreaFire=no\n",
    ))
}

/// SpawnRadEruption @ 0x006FD800 through FireAt (`0x006FF5EE`). Retail
/// sets `IsRadEruption=no`; this map layer turns it on and makes the weapon
/// an ordinary attack, not AreaFire's own-cell shot.
#[test]
#[ignore = "slow; CI runs it"]
fn an_eruption_shot_creates_eight_kind2_beams_around_the_firer() {
    let Some(patched) = eruption_rules() else {
        return;
    };
    let rules = &patched.rules;
    let weapon = rules.weapon("RadEruptionWeapon").unwrap();
    assert!(weapon.is_rad_eruption && !weapon.is_rad_beam);
    let warhead = rules.warhead(weapon.warhead.as_deref().unwrap()).unwrap();
    assert_eq!(warhead.cell_spread_f64, 10.0);

    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0xC29D_E500);
    sim.fog = FogState::new(32, 32);
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let source = sim
        .spawn_object("DESO", "Americans", 16, 16, 64, rules)
        .unwrap();
    let target = sim
        .spawn_object("MTNK", "Russians", 18, 16, 192, rules)
        .unwrap();
    sim.fog.mark_visible_for_owner(owner, 18, 16);
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: source,
            target_id: target
        },
        Some(rules),
    ));
    sim.lifecycle_outputs.clear_for_test();
    let grid = path_grid_snapshot(&sim.map.path_grid).unwrap();
    for _ in 0..32 {
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if !sim
            .fire_events
            .iter()
            .any(|shot| shot.attacker_id == source)
        {
            continue;
        }
        let from = super::world_fire::object_get_coords(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            source,
        )
        .unwrap();
        let births: Vec<_> = sim
            .lifecycle_outputs
            .iter()
            .filter_map(|output| match output {
                LifecycleOutput::RadiationBeamCreated(birth) => Some(*birth),
                _ => None,
            })
            .collect();
        assert_eq!(births.len(), 8);
        for birth in &births {
            assert!(birth.eruption);
            assert_eq!(
                (birth.from, birth.z_adjust, birth.color),
                (from, 0, [0, 255, 0])
            );
        }
        return;
    }
    panic!("the eruption DESO did not fire within 32 ticks");
}

/// Original SpawnRadEruption @ 0x006FD800 (procedural_drawing_oracle/
/// rad_eruption): target cell order, Map/Cell centre heights including the
/// stamped dummy, Main draw order and count, and the inert 0.0 travel scale.
#[test]
#[ignore = "slow; CI runs it"]
fn native_eruption_births_and_main_draws_match_the_original() {
    let Some(patched) = eruption_rules() else {
        return;
    };
    let rules = &patched.rules;
    let weapon = rules.weapon("RadEruptionWeapon").unwrap();
    let rows =
        crate::test_fixture::json("tools/procedural_drawing_oracle/rad_eruption.json")["rows"]
            .as_array()
            .unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let warhead = rules.warhead(weapon.warhead.as_deref().unwrap()).unwrap();
        assert_eq!(
            warhead.cell_spread_f64 as i64,
            input["spread"].as_i64().unwrap()
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0xC29D_E500);
        let terrain = sim.map.resolved_terrain.as_mut().unwrap();
        for cell in input["cells"].as_array().unwrap() {
            let [x, y] = [0, 1].map(|axis| cell["xy"][axis].as_u64().unwrap() as u16);
            let cell_mut = terrain.cell_mut_for_test(x, y).unwrap();
            cell_mut.level = cell["level"].as_u64().unwrap() as u8;
            cell_mut.slope_type = cell["slope"].as_u64().unwrap() as u8;
        }
        let source = place_native_actor(&mut sim, rules, "DESO", "Americans", &input["source"]);
        sim.main_rng =
            SimRng::from_native_state_hex_for_test(row["main_rng_before"].as_str().unwrap());
        sim.lifecycle_outputs.clear_for_test();
        super::radiation_beam::erupted(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.terrain_objects,
            &mut sim.main_rng,
            &mut sim.lifecycle_outputs,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            rules,
            source,
            weapon,
        );
        let births: Vec<_> = sim
            .lifecycle_outputs
            .iter()
            .map(|output| match output {
                LifecycleOutput::RadiationBeamCreated(birth) => *birth,
                other => panic!("{name}: {other:?}"),
            })
            .collect();
        let expected = row["births"].as_array().unwrap();
        assert_eq!(births.len(), expected.len(), "{name}");
        for (birth, native) in births.iter().zip(expected) {
            assert_eq!(integer(&native["kind"]), 2);
            assert_eq!(native["travel_scale_f64_le_hex"], "0000000000000000");
            let amplitude =
                u64::from_str_radix(native["amplitude_f64_le_hex"].as_str().unwrap(), 16)
                    .unwrap()
                    .swap_bytes();
            assert_eq!(
                (birth.from, birth.to, birth.z_adjust, birth.color),
                (
                    coordinate(&native["source"]),
                    coordinate(&native["target"]),
                    integer(&native["z_adjust"]),
                    rgb(&native["rgb"]),
                ),
                "{name}"
            );
            assert_eq!(
                (birth.duration, birth.amplitude.bits(), birth.eruption),
                (integer(&native["duration"]), amplitude, true),
                "{name}"
            );
        }
        assert_eq!(
            sim.main_rng.logical_state(),
            SimRng::from_native_state_hex_for_test(row["main_rng_after"].as_str().unwrap())
                .logical_state(),
            "{name}: Main draw count and order"
        );
    }
}

/// Ares TechnoClass_FireRadBeam1/2 (Ares.dll 10056010/10056080, hooks
/// 0x6FD64A/0x6FD79C): GetFLH takes FireAt's weapon index, and Beam.Color,
/// Beam.Duration and Beam.Amplitude replace the stock colour, 15 and 40;
/// Beam.IsHouseColor keeps the firer House's colour.
#[test]
fn ares_beam_keys_and_weapon_index_shape_the_copied_beam() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[InfantryTypes]\n0=BEAMER\n1=MARK\n[BEAMER]\nPrimary=TINT\nSecondary=HOUSE\n\
             [MARK]\n[Radiation]\nRadColor=0,255,0\n\
             [TINT]\nIsRadBeam=yes\nBeam.Color=10,20,30\nBeam.Duration=7\nBeam.Amplitude=12.5\n\
             [HOUSE]\nIsRadBeam=yes\nBeam.IsHouseColor=yes\n",
        ),
        &IniFile::from_str("[BEAMER]\nPrimaryFireFLH=0,0,0\nSecondaryFireFLH=200,0,100\n"),
    )
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let source = sim
        .spawn_object("BEAMER", "Americans", 16, 16, 64, &rules)
        .unwrap();
    let target = sim
        .spawn_object("MARK", "Russians", 20, 16, 0, &rules)
        .unwrap();
    let mut birth = |index: i32, weapon: &str| {
        sim.lifecycle_outputs.clear_for_test();
        super::radiation_beam::create(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &mut sim.lifecycle_outputs,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            sim.session.binary_frame(),
            &rules,
            source,
            ProjectileTarget::Entity(target),
            CopiedBeamMode::Radiation,
            Some((index, rules.weapon(weapon).unwrap())),
        );
        let [LifecycleOutput::RadiationBeamCreated(birth)] = sim.lifecycle_outputs.as_slice()
        else {
            panic!("one copied beam");
        };
        *birth
    };
    let tinted = birth(0, "TINT");
    assert_eq!(tinted.color, [10, 20, 30]);
    assert_eq!(tinted.duration, 7);
    assert_eq!(f64::from_bits(tinted.amplitude.bits()), 12.5);
    assert_eq!(
        tinted.house_color,
        super::radiation_beam::BeamHouseColor::None
    );
    let house = birth(1, "HOUSE");
    assert_eq!((house.duration, house.color), (15, [0, 255, 0]));
    assert_eq!(
        house.house_color,
        super::radiation_beam::BeamHouseColor::House
    );
    assert_ne!(
        house.from,
        birth(0, "HOUSE").from,
        "FireAt's index picks the FLH"
    );
}

/// NPatch bug-fix item 14 (#2944): SpawnRadBeam's GetFLH reads FireAt's
/// weapon index, not the hardcoded primary. Stock keeps index 0.
fn npatch_radiation_beam_anchor_reads_the_firing_index_with(npatch: bool, fix: bool) {
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=SONIC\n\
         [SONIC]\nStrength=300\nPrimary=Ping\nSecondary=LoudPing\n\
         [WeaponTypes]\n0=Ping\n1=LoudPing\n\
         [Ping]\nDamage=0\nRange=1\n\
         [LoudPing]\nDamage=0\nRange=1\n",
    );
    let art = IniFile::from_str("[SONIC]\nPrimaryFireFLH=0,0,0\nSecondaryFireFLH=96,0,0\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules.set_npatch_fixes_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let house = sim.intern("Americans");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 1_000, 10,
        ));
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let source = sim
        .spawn_object("SONIC", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let weapon = rules.weapon("LoudPing").unwrap();
    super::radiation_beam::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        &rules,
        source,
        ProjectileTarget::Cell { rx: 14, ry: 10 },
        CopiedBeamMode::Radiation,
        Some((1, weapon)),
    );
    let birth = sim
        .lifecycle_outputs
        .as_slice()
        .iter()
        .find_map(|output| match output {
            LifecycleOutput::RadiationBeamCreated(birth) => Some(birth),
            _ => None,
        })
        .expect("the beam birth");
    let owner = sim.substrate.entities.get(source).unwrap();
    let object = sim.interner.object_type(owner.type_ref(), &rules).unwrap();
    let expected = crate::sim::combat::fire_coord::fire_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        &crate::sim::combat::fire_coord::FireSource::of_entity(
            owner,
            sim.substrate.entities.body_facing(source).unwrap(),
            sim.substrate.entities.attack_target_of(source),
        ),
        object,
        1,
        0,
        crate::rules::flh::Flh::default(),
    )
    .coord;
    assert_eq!(birth.from, expected, "the beam anchors at the firing slot");
}

#[test]
fn npatch_radiation_beam_anchor_reads_the_firing_index() {
    npatch_radiation_beam_anchor_reads_the_firing_index_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_radiation_beam_anchor_reads_the_firing_index() {
    npatch_radiation_beam_anchor_reads_the_firing_index_with(false, true);
}
